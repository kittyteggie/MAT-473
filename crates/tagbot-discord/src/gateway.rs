//! Arranque, presencia, sincronización y cierre de tagbot/bot.py.
use crate::{
    Backend, Bot, Builder, CancellationToken, Error, Method, Rest, Result, Value, id, json, list,
};
use futures::StreamExt;
use parking_lot::Mutex;
use std::sync::Arc;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::atomic::Ordering,
    time::Duration,
};
use tokio::sync::watch;
use tokio::time::{Instant, timeout};
use twilight_gateway::{CloseFrame, Intents, Message, Shard, ShardId, ShardState};

const QUERY_TIMEOUT: Duration = Duration::from_secs(30);
const QUERY_LIMIT: usize = 16;
const WAITER_LIMIT: usize = 64;

#[derive(Default)]
pub(crate) struct MemberQueries {
    pending: HashMap<String, Query>,
    sent: VecDeque<Instant>,
}
struct Query {
    guild: u64,
    prefix: String,
    waiters: usize,
    limit: u8,
    deadline: Instant,
    response: watch::Sender<Option<Arc<Vec<Value>>>>,
}
struct Subscription<'a> {
    queries: &'a Mutex<MemberQueries>,
    nonce: String,
    deadline: Instant,
    rx: watch::Receiver<Option<Arc<Vec<Value>>>>,
}
impl Drop for Subscription<'_> {
    fn drop(&mut self) {
        let mut queries = self.queries.lock();
        if let Some(q) = queries.pending.get_mut(&self.nonce) {
            q.waiters -= 1;
            if q.waiters == 0 {
                queries.pending.remove(&self.nonce);
            }
        }
    }
}
impl MemberQueries {
    pub fn resolve(&mut self, data: &Value) {
        if let Some(nonce) = data["nonce"].as_str()
            && let Some(query) = self.pending.get(nonce)
            && id(&data["guild_id"]) == Some(query.guild)
            && let Some(rows) = data["members"].as_array()
        {
            let rows = rows
                .iter()
                .take(usize::from(query.limit))
                .cloned()
                .collect();
            query.response.send_replace(Some(Arc::new(rows)));
            self.pending.remove(nonce);
        }
    }
}

struct CloseObserver(tokio::sync::watch::Sender<Option<u16>>);

impl Builder {
    /// Permite distinguir un cierre por token o intents sin conservar el motivo ni datos privados.
    /// No cambia la reconexión ni el resultado de run.
    pub fn watch_gateway_close(&mut self) -> tokio::sync::watch::Receiver<Option<u16>> {
        let (tx, rx) = tokio::sync::watch::channel(None);
        self.state(CloseObserver(tx));
        rx
    }

    /// Sincroniza solo el ámbito configurado. El llamador controla las señales del proceso.
    pub async fn run(self, token: String, guild: Option<u64>, stop: CancellationToken) -> Result {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let rest = Rest::discord(&token)?;
        let bot = self.build(rest)?;
        let result = bot.serve(token, guild, stop).await;
        bot.drain(Duration::from_secs(30)).await?;
        result
    }
}
struct PendingReady {
    data: Value,
    guilds: HashSet<u64>,
    deadline: Instant,
}
#[derive(Default)]
struct Session {
    disconnected: bool,
    heartbeat: Option<(Duration, Instant)>,
    pending: Option<PendingReady>,
}
impl Session {
    fn disconnect(&mut self, bot: &Bot, invalid: bool) {
        self.disconnected = true;
        self.heartbeat = None;
        if invalid {
            self.pending = None;
        }
        bot.0.ready.send_replace(false);
        bot.0.queries.lock().pending.clear();
    }
    fn ready(&mut self, bot: &Bot) {
        if let Some(r) = self.pending.take() {
            tracing::info!(
                "Bot conectado como {} ({})",
                r.data["user"]["username"],
                r.data["user"]["id"]
            );
            bot.publish("READY", r.data, None);
        }
    }
    fn receive(&mut self, bot: &Bot, text: &str) -> Result {
        let mut packet: Value = serde_json::from_str(text).map_err(Error::internal)?;
        // Twilight también considera prueba de vida cualquier despacho ordinario.
        // Si siguen llegando mensajes sin ACK, reanudar tras dos intervalos (el
        // primero incluye el jitter). Solo HELLO y ACK reinician este plazo.
        if packet["op"] == 10 {
            let ms = packet["d"]["heartbeat_interval"]
                .as_u64()
                .filter(|n| (1..=86_400_000).contains(n))
                .ok_or(Error::Input)?;
            let period = Duration::from_millis(ms * 2);
            self.heartbeat = Some((period, Instant::now() + period));
        } else if packet["op"] == 11
            && let Some((period, deadline)) = &mut self.heartbeat
        {
            *deadline = Instant::now() + *period;
        }
        if packet["op"] == 9 || packet["op"] == 7 {
            self.disconnect(bot, packet["op"] == 9 && packet["d"] == false);
        }
        if packet["op"] != 0 {
            return Ok(());
        }
        let data = packet.get_mut("d").ok_or(Error::Input)?.take();
        let event = packet["t"].as_str().ok_or(Error::Input)?;
        match event {
            "RESUMED" => {
                self.disconnected = false;
                if self.pending.is_none() {
                    bot.0.ready.send_replace(true);
                }
                bot.submit(event, data)
            }
            "READY" => {
                self.disconnected = false;
                bot.0.ready.send_replace(false);
                bot.cache().update(event, &data);
                let guilds = list(&data["guilds"])
                    .iter()
                    .filter_map(|g| id(&g["id"]))
                    .collect();
                self.pending = Some(PendingReady {
                    data,
                    guilds,
                    deadline: Instant::now() + Duration::from_secs(2),
                });
                if let Some(sender) = bot.0.gateway.lock().as_ref() {
                    let presence = json!({"op":3,"d":{"since":null,"activities":[{"name":format!("{}help",bot.prefix()),"type":3}],"status":"online","afk":false}});
                    sender.send(presence.to_string()).map_err(Error::internal)?;
                }
            }
            "GUILD_CREATE" => {
                if let Some(r) = &mut self.pending
                    && let Some(g) = id(&data["id"])
                {
                    r.guilds.remove(&g);
                    r.deadline = Instant::now() + Duration::from_secs(2);
                }
                bot.submit(event, data)
            }
            _ => bot.submit(event, data),
        }
        // El barrido de uwulock necesita canales y permisos, que aún no vienen en READY.
        if !self.disconnected && self.pending.as_ref().is_some_and(|r| r.guilds.is_empty()) {
            self.ready(bot)
        }
        Ok(())
    }
}
impl Bot {
    async fn drain(&self, grace: Duration) -> Result {
        if timeout(grace, self.shutdown()).await.is_err() {
            // Soltar el futuro de TaskTracker::wait no cancela los handlers. Esperar
            // su destrucción antes de devolver el control al cierre de SQLite.
            self.0.abort_jobs.cancel();
            self.shutdown().await;
            return Err(Error::Timeout);
        }
        Ok(())
    }
    fn gateway_closed(&self, code: Option<u16>) {
        if let Some(observer) = self.try_state::<CloseObserver>() {
            observer.0.send_replace(code);
        }
        tracing::warn!(?code, "Se cerró la conexión con Discord");
    }

    pub async fn sync(&self, app: u64, guild: Option<u64>) -> Result {
        let scope = guild.map(|g| format!("/guilds/{g}")).unwrap_or_default();
        self.rest()
            .request(
                Method::Put,
                format!("applications/{app}{scope}/commands"),
                json!(self.slash_json()),
            )
            .await?;
        Ok(())
    }
    pub async fn query_members(&self, guild: u64, query: &str, limit: u8) -> Result<Vec<Value>> {
        if query.is_empty() {
            return Ok(vec![]);
        }
        let limit = limit.clamp(1, 100);
        if let Backend::Fake(r) = &self.rest().0 {
            return Ok(r.query(guild, query, limit));
        }
        self.lookup(guild, query, limit, |payload| {
            if !*self.0.ready.borrow() {
                return Err(Error::Check);
            }
            self.0
                .gateway
                .lock()
                .as_ref()
                .ok_or(Error::Check)?
                .send(payload)
                .map_err(Error::internal)
        })
        .await
    }
    async fn lookup(
        &self,
        guild: u64,
        prefix: &str,
        limit: u8,
        send: impl FnOnce(String) -> Result,
    ) -> Result<Vec<Value>> {
        let queries = &self.0.queries;
        let mut sub = {
            let mut state = queries.lock();
            let now = Instant::now();
            if state.pending.values().map(|q| q.waiters).sum::<usize>() >= WAITER_LIMIT {
                return Err(Error::Timeout);
            }
            if let Some((nonce, q)) = state.pending.iter_mut().find(|(_, q)| {
                q.guild == guild && q.prefix == prefix && q.limit == limit && q.deadline > now
            }) {
                q.waiters += 1;
                Subscription {
                    queries,
                    nonce: nonce.clone(),
                    deadline: q.deadline,
                    rx: q.response.subscribe(),
                }
            } else {
                // El canal de salida de Twilight no retira solicitudes caducadas.
                // Limitar también las ya enviadas aunque el solicitante se cancele.
                while state
                    .sent
                    .front()
                    .is_some_and(|t| now.duration_since(*t) >= QUERY_TIMEOUT)
                {
                    state.sent.pop_front();
                }
                if state.sent.len() >= QUERY_LIMIT || state.pending.len() >= QUERY_LIMIT {
                    return Err(Error::Timeout);
                }
                let nonce = uuid::Uuid::new_v4().simple().to_string();
                let deadline = now + QUERY_TIMEOUT;
                let (response, rx) = watch::channel(None);
                let data = json!({"op":8,"d":{"guild_id":guild.to_string(),"query":prefix,"limit":limit,"nonce":nonce}});
                send(data.to_string())?;
                state.sent.push_back(now);
                state.pending.insert(
                    nonce.clone(),
                    Query {
                        guild,
                        waiters: 1,
                        prefix: prefix.into(),
                        limit,
                        deadline,
                        response,
                    },
                );
                Subscription {
                    queries,
                    nonce,
                    deadline,
                    rx,
                }
            }
        };
        tokio::select! {
            _ = self.0.stop.cancelled() => Err(Error::Timeout),
            result = tokio::time::timeout_at(sub.deadline, sub.rx.changed()) => {
                result.map_err(|_|Error::Timeout)?.map_err(|_|Error::Timeout)?;
                sub.rx.borrow().as_deref().cloned().ok_or(Error::Timeout)
            }
        }
    }
    async fn serve(&self, token: String, guild: Option<u64>, stop: CancellationToken) -> Result {
        tokio::select! {
            biased;
            _=stop.cancelled()=>return Ok(()),
            result=async{
                let me = self.rest().get("users/@me").await?;
                self.sync(id(&me["id"]).ok_or(Error::Input)?, guild).await
            }=>result?,
        }
        // Intents.default() de discord.py 2.7.1 más message_content, sin miembros ni presencias.
        let intents = Intents::from_bits_retain(53_575_421 | 32_768);
        self.gateway_loop(Shard::new(ShardId::ONE, token, intents), stop)
            .await
    }
    async fn gateway_loop(&self, mut shard: Shard, stop: CancellationToken) -> Result {
        *self.0.gateway.lock() = Some(shard.sender());
        let mut session = Session::default();
        let mut missing_hello = false;
        loop {
            // El timeout de conexión de Twilight acaba con el handshake WebSocket.
            // Detectar también un socket abierto que nunca emite HELLO, respetando
            // el backoff de conexión y la espera del cupo de IDENTIFY.
            let heartbeat = session.heartbeat.map_or_else(
                || Instant::now() + Duration::from_secs(30),
                |(_, deadline)| deadline,
            );
            let deadline = session
                .pending
                .as_ref()
                .filter(|_| !session.disconnected)
                .map(|r| r.deadline);
            tokio::select! {
                _=stop.cancelled()=>break,
                _=self.0.stop.cancelled()=>break,
                _=async{if let Some(t)=deadline{tokio::time::sleep_until(t).await}},if deadline.is_some()=>session.ready(self),
                _=tokio::time::sleep_until(heartbeat)=>{
                    if session.heartbeat.is_none() {
                        let identifying = shard.state() == ShardState::Identifying;
                        if !std::mem::replace(&mut missing_hello, identifying) || !identifying {
                            continue;
                        }
                    }
                    missing_hello = false;
                    tracing::warn!("Falta HELLO o la confirmación de los latidos, reconectando");
                    session.disconnect(self,false);
                    let mut config=twilight_gateway::ConfigBuilder::from(shard.config().clone());
                    if let Some(previous)=shard.session(){
                        config=config.session(previous.clone());
                        if let Some(url)=shard.resume_url(){config=config.resume_url(url.to_owned());}
                    }
                    shard=Shard::with_config(ShardId::ONE,config.build());
                    *self.0.gateway.lock()=Some(shard.sender());
                }
                item=shard.next()=>match item{
                    Some(Ok(Message::Text(text)))=>{
                        missing_hello = false;
                        if let Some(avg)=shard.latency().average(){self.0.latency.store(avg.as_micros() as u64,Ordering::Relaxed)}
                        if let Err(err)=session.receive(self,&text){tracing::warn!(%err,"No se pudo procesar un evento")}
                    },
                    Some(Ok(Message::Close(frame)))=>{
                        let code=frame.map(|f|f.code);
                        self.gateway_closed(code);
                        let invalid=matches!(code,Some(4007|4009));
                        session.disconnect(self,invalid);
                        if invalid {
                            // Twilight 0.18 conserva la secuencia incluso tras 4007/4009.
                            // Reutilizar la cola IDENTIFY y TLS, sin reanudar esa sesión.
                            shard=Shard::with_config(ShardId::ONE,shard.config().clone());
                            *self.0.gateway.lock()=Some(shard.sender());
                        }
                    },
                    Some(Err(err))=>{
                        missing_hello = false;
                        if matches!(shard.state(), ShardState::Disconnected { .. }) {
                            session.disconnect(self, false);
                        }
                        // Display de Deserializing imprime el evento íntegro, incluidos tokens.
                        let reason = match err.kind() {
                            twilight_gateway::error::ReceiveMessageErrorType::Deserializing { .. } => "evento inválido",
                            twilight_gateway::error::ReceiveMessageErrorType::Reconnect => "reconexión",
                            _ => "transporte",
                        };
                        tracing::warn!(reason,"Error de conexión con Discord");
                    },
                    None=>{
                        self.0.gateway.lock().take();
                        return Err(Error::Internal("Discord cerró la sesión definitivamente".into()));
                    }
                }
            }
        }
        shard.close(CloseFrame::NORMAL);
        let _ = timeout(Duration::from_secs(5), async {
            while let Some(item) = shard.next().await {
                if matches!(item, Ok(Message::Close(_))) {
                    break;
                }
            }
        })
        .await;
        self.0.gateway.lock().take();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn member_queries_match_nonce_coalesce_and_expire() -> Result {
        let (bot, _) = Builder::default().test()?;
        let sent = Mutex::new(Value::Null);
        let mut first = Box::pin(bot.lookup(200, "Ana", 1, |v| {
            *sent.lock() = serde_json::from_str(&v).map_err(Error::internal)?;
            Ok(())
        }));
        assert!(futures::poll!(&mut first).is_pending());
        let mut second = Box::pin(bot.lookup(200, "Ana", 1, |_| panic!("consulta duplicada")));
        assert!(futures::poll!(&mut second).is_pending());
        let nonce = sent.lock()["d"]["nonce"].clone();
        for _ in 0..600 {
            bot.submit("OTRO_EVENTO", Value::Null);
        }
        for (guild, key) in [(201, nonce.clone()), (200, json!("otro"))] {
            bot.submit(
                "GUILD_MEMBERS_CHUNK",
                json!({"guild_id":guild,"nonce":key,"members":[]}),
            );
            assert!(futures::poll!(&mut first).is_pending());
        }
        drop(first);
        bot.submit(
            "GUILD_MEMBERS_CHUNK",
            json!({"guild_id":"200","nonce":nonce,"members":[1,2]}),
        );
        assert_eq!(second.await?, [json!(1)]);
        assert!(bot.0.queries.lock().pending.is_empty());
        let mut abandoned = Box::pin(bot.lookup(200, "otras", 10, |_| Ok(())));
        assert!(futures::poll!(&mut abandoned).is_pending());
        drop(abandoned);
        assert!(bot.0.queries.lock().pending.is_empty());
        assert!(matches!(
            bot.lookup(200, "nadie", 10, |_| Ok(())).await,
            Err(Error::Timeout)
        ));
        assert!(bot.0.queries.lock().pending.is_empty());
        let mut pending = Vec::new();
        for i in 0..QUERY_LIMIT {
            let mut f = Box::pin(bot.lookup(200, "personas", i as u8 + 1, |_| Ok(())));
            assert!(futures::poll!(&mut f).is_pending());
            pending.push(f);
        }
        assert!(matches!(
            bot.lookup(200, "otra", 1, |_| panic!("sin cupo")).await,
            Err(Error::Timeout)
        ));
        Session::default().disconnect(&bot, false);
        for f in pending {
            assert!(matches!(f.await, Err(Error::Timeout)));
        }
        Ok(())
    }
    #[tokio::test]
    async fn gateway_close_observer() -> Result {
        let mut builder = Builder::default();
        let code = builder.watch_gateway_close();
        let (bot, _) = builder.test()?;
        assert_eq!(*code.borrow(), None);
        for value in [Some(4004), None, Some(4014)] {
            bot.gateway_closed(value);
            assert_eq!(*code.borrow(), value);
        }
        Ok(())
    }
    #[tokio::test]
    async fn ready_after_guilds() -> Result {
        let (bot, _) = Builder::default().test()?;
        let mut s = Session::default();
        s.receive(&bot, r#"{"op":0,"t":"READY","d":{"guilds":[{"id":"42"}]}}"#)?;
        assert!(!*bot.0.ready.borrow());
        s.receive(&bot, r#"{"op":0,"t":"GUILD_CREATE","d":{"id":"42"}}"#)?;
        bot.wait_until_ready().await?;
        assert!(bot.cache().guild(42).is_some());
        Ok(())
    }

    #[tokio::test]
    async fn reconnect_during_ready_and_invalid_session() -> Result {
        let (bot, _) = Builder::default().test()?;
        let mut session = Session::default();
        let ready = r#"{"op":0,"t":"READY","d":{"guilds":[{"id":"42"}]}}"#;
        session.receive(&bot, ready)?;
        session.receive(&bot, r#"{"op":7,"d":null}"#)?;
        session.receive(&bot, r#"{"op":0,"t":"GUILD_CREATE","d":{"id":"42"}}"#)?;
        assert!(!*bot.0.ready.borrow());
        session.receive(&bot, r#"{"op":0,"t":"RESUMED","d":{}}"#)?;
        assert!(*bot.0.ready.borrow());
        session.receive(&bot, ready)?;
        session.receive(&bot, r#"{"op":9,"d":false}"#)?;
        assert!(session.pending.is_none() && !*bot.0.ready.borrow());
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn drain_drops_stuck_handler_and_view() -> Result {
        let (bot, _) = Builder::default().test()?;
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        bot.attach(
            123,
            crate::ui::View::new(Duration::from_secs(60)).item("go", |_| std::future::pending()),
        );
        bot.submit("INTERACTION_CREATE", crate::testkit::click(123, "go"));
        bot.spawn(async move {
            let _guard = tx;
            std::future::pending::<()>().await;
        });
        tokio::task::yield_now().await;
        assert!(matches!(
            bot.drain(Duration::from_secs(5)).await,
            Err(Error::Timeout)
        ));
        assert!(rx.await.is_err());
        assert!(bot.0.background.is_empty());
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn messages_do_not_replace_heartbeat_ack() -> Result {
        let (bot, _) = Builder::default().test()?;
        let mut s = Session::default();
        s.receive(&bot, r#"{"op":10,"d":{"heartbeat_interval":41000}}"#)?;
        let deadline = s.heartbeat.unwrap().1;
        tokio::time::advance(Duration::from_secs(40)).await;
        s.receive(&bot, r#"{"op":0,"t":"TYPING_START","d":{}}"#)?;
        assert_eq!(deadline, s.heartbeat.unwrap().1);
        s.receive(&bot, r#"{"op":11,"d":null}"#)?;
        assert!(s.heartbeat.unwrap().1 > deadline);
        Ok(())
    }

    #[tokio::test]
    async fn twilight_identifies_resumes_reidentifies_and_stops() -> anyhow::Result<()> {
        use futures::SinkExt;
        use tokio_websockets::{CloseCode, Message as Frame, ServerBuilder};
        use twilight_gateway::{ConfigBuilder, queue::InMemoryQueue};
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let base = format!("ws://{}", socket.local_addr()?);
        let cfg = ConfigBuilder::new("local".into(), Intents::GUILDS)
            .proxy_url(base.clone())
            .queue(InMemoryQueue::new(0, 1000, Duration::from_secs(60), 1000))
            .build();
        let mut builder = Builder::default();
        let code = builder.watch_gateway_close();
        let (bot, _) = builder.test()?;
        let server = async {
            for (i, op) in [2, 6, 2].into_iter().enumerate() {
                let (stream, _) = socket.accept().await?;
                let (request, mut conn) = ServerBuilder::new().accept(stream).await?;
                assert!(
                    request
                        .uri()
                        .query()
                        .unwrap()
                        .contains("compress=zstd-stream")
                );
                // Inicio de zstd-stream y un bloque RAW sin marca final. La
                // sesión de descompresión debe reiniciarse en cada reconexión.
                let hello = br#"{"op":10,"d":{"heartbeat_interval":41000}}"#;
                let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0, 0x40];
                frame.extend_from_slice(&((hello.len() as u32) << 3).to_le_bytes()[..3]);
                frame.extend_from_slice(hello);
                conn.send(Frame::binary(frame)).await?;
                loop {
                    let frame = conn.next().await.unwrap()?;
                    let cmd: Value = serde_json::from_str(frame.as_text().unwrap())?;
                    if cmd["op"] == 1 {
                        conn.send(Frame::text(r#"{"op":11,"d":null}"#)).await?;
                        continue;
                    }
                    assert_eq!(cmd["op"], op);
                    if op == 6 {
                        assert_eq!(cmd["d"]["seq"], 17);
                        assert_eq!(cmd["d"]["session_id"], "local");
                    }
                    break;
                }
                if i == 0 {
                    conn.send(Frame::text(json!({"op":0,"t":"READY","s":17,"d":{"resume_gateway_url":base,"session_id":"local","user":{"id":"999"},"guilds":[]}}).to_string())).await?;
                    conn.send(Frame::text(r#"{"op":7,"d":null}"#)).await?;
                    while let Some(Ok(frame)) = conn.next().await {
                        if frame.is_close() {
                            break;
                        }
                    }
                    let _ = conn.close().await;
                } else {
                    conn.send(Frame::close(
                        Some(CloseCode::try_from(if i == 1 { 4009 } else { 4014 })?),
                        "test",
                    ))
                    .await?;
                    let _ = conn.next().await;
                }
            }
            anyhow::Ok(())
        };
        timeout(Duration::from_secs(10), async {
            let (result, done) = tokio::join!(
                bot.gateway_loop(
                    Shard::with_config(ShardId::ONE, cfg),
                    CancellationToken::new()
                ),
                server
            );
            done?;
            assert!(result.is_err());
            assert_eq!(*code.borrow(), Some(4014));
            anyhow::Ok(())
        })
        .await??;
        Ok(())
    }
}
