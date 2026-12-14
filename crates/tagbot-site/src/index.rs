//! web/index.py: clasificación sin red y verificación gradual de los archivos.
use super::*;
use chrono::TimeDelta as Delta;
use render::{cover, embed_images, embed_text, src, traits};
use store::{IndexEntry, IndexOptions as Options};
const RETRY: Delta = Delta::hours(6);
fn backoff(fails: i64) -> Delta {
    Delta::days([3, 7, 14, 30][fails.clamp(0, 3) as usize])
}
impl Site {
    fn bot_viewer(&self) -> Result<Viewer> {
        let me = self.bot.cache().me();
        let uid = id(&me["id"]).unwrap_or_default();
        let member = self.guild()?.member(uid).unwrap_or_else(|| {
            Arc::new(json!({"user":if uid==0{json!({"id":"0","username":"mika"})}else{me}}))
        });
        Ok(Viewer {
            uid,
            member,
            manager: false,
        })
    }
    pub(super) async fn index_loop(self: Shared) {
        let mut prune = Instant::now();
        let mut failures = 0;
        loop {
            if self.guild().is_err() {
                sleep(Duration::from_secs(5)).await;
                continue;
            }
            let result = async {
                if prune <= Instant::now() {
                    self.scan(|s| {
                        s.db.index_prune()?;
                        s.db.prune_unfurl()?;
                        Ok(())
                    })
                    .await?;
                    prune = Instant::now() + Duration::from_secs(600)
                }
                let total = self.classify_missing().await?;
                if total > 0 {
                    let summary = self.scan(|s| Ok(s.db.index_summary(s.gid)?)).await?;
                    tracing::info!("Web: {total} tags clasificados. Índice: {summary:?}");
                }
                self.verify_due().await
            }
            .await;
            match result {
                Ok(busy) => {
                    failures = 0;
                    if busy {
                        sleep(Duration::from_millis(500)).await
                    } else {
                        let _ = timeout(Duration::from_secs(30), self.wake.notified()).await;
                    }
                }
                Err(e) => {
                    tracing::error!("Fallo al revisar los tags de la web: {e:?}");
                    failures = (failures + 1).min(20);
                    sleep(Duration::from_secs(30 * failures)).await
                }
            }
        }
    }
    pub(super) async fn classify_missing(self: &Shared) -> Result<usize> {
        let viewer = self.bot_viewer()?;
        let mut total = 0;
        loop {
            let rows = self.scan(|s| Ok(s.db.index_missing(s.gid, 500)?)).await?;
            if rows.is_empty() {
                return Ok(total);
            }
            total += rows.len();
            // Dejar al menos la mitad de los permisos libres para el feed.
            stream::iter(rows)
                .map(|tag| {
                    let v = &viewer;
                    async move {
                        if traits(&tag.content).discord {
                            return self.discord_only(&tag);
                        }
                        let shown = self.render(&tag, v, "", true).await;
                        if shown.get("error").is_some() {
                            return self.failed(&tag, &shown, false, true).map(|_| ());
                        }
                        let (kind, thumb, count) = cover(&shown);
                        self.put(
                            &tag,
                            "ok",
                            Options {
                                kind: if truth(&shown["pending"]) && count == 0 {
                                    ""
                                } else {
                                    kind
                                },
                                thumb: &thumb,
                                count,
                                again: Delta::zero(),
                                ..Default::default()
                            },
                        )
                    }
                })
                .buffer_unordered(4)
                .collect::<Vec<_>>()
                .await
                .into_iter()
                .collect::<Result<()>>()?;
        }
    }
    pub(super) async fn verify_due(self: &Shared) -> Result<bool> {
        let viewer = self.bot_viewer()?;
        let rows = self.scan(|s| Ok(s.db.index_due(s.gid, 40)?)).await?;
        if rows.is_empty() {
            return Ok(false);
        }
        for row in &rows {
            self.prefetch(&row.tag.content)
        }
        stream::iter(rows)
            .for_each_concurrent(3, |row| {
                let viewer = &viewer;
                async move {
                    if let Err(e) = self.verify(&row.tag, viewer).await {
                        tracing::error!("No se pudo comprobar el tag {}: {e:?}", row.tag.id);
                        let _ = self.db.index_postpone(&row.tag.id, row.tag.stamp(), RETRY);
                    }
                    sleep(Duration::from_millis(150)).await;
                }
            })
            .await;
        Ok(true)
    }
    fn current(&self, tag: &Tag) -> Result<Option<IndexEntry>> {
        Ok(self
            .db
            .index_get(&tag.id)?
            .filter(|i| i.stamp == tag.stamp()))
    }
    fn put(&self, tag: &Tag, status: &str, opts: Options<'_>) -> Result<()> {
        Ok(self.db.index_put(
            &tag.id,
            tag.stamp(),
            status,
            Options {
                content: Some(&tag.content),
                ..opts
            },
        )?)
    }
    fn discord_only(&self, tag: &Tag) -> Result<()> {
        self.put(
            tag,
            "discord",
            Options {
                reason: "Usa funciones que solo van en Discord.",
                again: Delta::days(365),
                ..Default::default()
            },
        )
    }
    pub(super) fn learn(&self, row: &TagRow, result: &Value) -> Result<()> {
        if row.status.is_some() && !row.kind.is_empty() {
            return Ok(());
        }
        let (kind, thumb, count) = cover(result);
        let verified = self.current(&row.tag)?.is_some_and(|i| i.verified != 0);
        self.put(
            &row.tag,
            "ok",
            Options {
                kind,
                thumb: &thumb,
                count,
                verified,
                again: if verified {
                    Delta::weeks(1)
                } else {
                    Delta::zero()
                },
                ..Default::default()
            },
        )
    }
    pub(super) fn failed(
        &self,
        tag: &Tag,
        result: &Value,
        verified: bool,
        strike: bool,
    ) -> Result<String> {
        let current = self.current(tag)?;
        let old = current.as_ref();
        let reason = string(&result["error"]);
        let keep = Options {
            kind: old.map_or("", |i| &i.kind),
            thumb: old.map_or("", |i| &i.thumb),
            count: old.map_or(0, |i| i.count),
            ..Default::default()
        };
        let fails = old.map_or(0, |i| i.fails).saturating_add(1);
        let postpone = |again| {
            if let Some(i) = old {
                self.db.index_postpone(&tag.id, tag.stamp(), again)?;
                Ok(i.status.clone())
            } else {
                self.put(
                    tag,
                    "ok",
                    Options {
                        again,
                        ..Default::default()
                    },
                )?;
                Ok("ok".into())
            }
        };
        if truth(&result["retry"]) {
            return postpone(RETRY);
        }
        let t = traits(&tag.content);
        let gone = truth(&result["gone"]);
        let limit = if gone {
            2
        } else if t.dynamic {
            3
        } else {
            1
        };
        let (status, opts) = if truth(&result["discord_only"]) {
            (
                "discord",
                Options {
                    reason,
                    verified: true,
                    again: Delta::days(1),
                    ..Default::default()
                },
            )
        } else if t.args {
            (
                "ok",
                Options {
                    kind: "text",
                    verified,
                    again: if verified {
                        Delta::weeks(1)
                    } else {
                        Delta::zero()
                    },
                    ..Default::default()
                },
            )
        } else if gone && !verified {
            return postpone(Delta::zero());
        } else if limit > 1 && !strike {
            // Abrir un reel no cuenta como otra comprobación del índice.
            let status = postpone(Delta::zero());
            self.wake.notify_one();
            return status;
        } else if fails < limit {
            (
                "ok",
                Options {
                    verified,
                    fails,
                    again: Delta::minutes(432),
                    ..keep
                },
            )
        } else if gone {
            (
                "dead",
                Options {
                    reason,
                    verified: true,
                    fails,
                    again: backoff(fails - 2),
                    ..keep
                },
            )
        } else {
            let empty = reason.contains("no generó nada");
            (
                if empty { "empty" } else { "error" },
                Options {
                    reason,
                    verified,
                    again: Delta::days(if empty { 1 } else { 3 }),
                    ..Default::default()
                },
            )
        };
        self.put(tag, status, opts)?;
        Ok(status.into())
    }
    pub(super) async fn verify(self: &Shared, tag: &Tag, v: &Viewer) -> Result<String> {
        if traits(&tag.content).discord {
            self.discord_only(tag)?;
            return Ok("discord".into());
        }
        let mut retry = true;
        loop {
            let shown = self.render(tag, v, "", false).await;
            if shown.get("error").is_some() {
                return self.failed(tag, &shown, true, true);
            }
            let verdict = self.alive(&shown).await;
            if retry && verdict == Some(false) {
                let pages: HashSet<_> = list(&shown["media"])
                    .iter()
                    .filter_map(|m| m["page"].as_str())
                    .collect();
                if !pages.is_empty() {
                    for url in pages {
                        self.forget(url)?
                    }
                    retry = false;
                    continue;
                }
            }
            let (kind, thumb, count) = cover(&shown);
            let current = self.current(tag)?;
            let old = current.as_ref();
            let fails = old.map_or(0, |i| i.fails);
            let opts = Options {
                kind,
                thumb: &thumb,
                count,
                verified: true,
                ..Default::default()
            };
            let (status, opts) = match verdict {
                Some(false) => (
                    "dead",
                    Options {
                        reason: "Sus archivos ya no existen.",
                        fails: fails.saturating_add(1),
                        again: backoff(fails),
                        ..opts
                    },
                ),
                None => {
                    let status = old.map_or("ok", |i| i.status.as_str());
                    (
                        status,
                        Options {
                            reason: old.filter(|_| status != "ok").map_or("", |i| &i.reason),
                            verified: old.is_some_and(|i| i.verified != 0),
                            fails,
                            again: RETRY,
                            ..opts
                        },
                    )
                }
                Some(true) => {
                    let jitter = getrandom::u32().unwrap_or_default() % 259200;
                    (
                        "ok",
                        Options {
                            again: Delta::weeks(1) + Delta::seconds(jitter.into()),
                            ..opts
                        },
                    )
                }
            };
            self.put(tag, status, opts)?;
            return Ok(status.into());
        }
    }
    async fn alive(self: &Shared, shown: &Value) -> Option<bool> {
        let embeds = list(&shown["embeds"]);
        if truth(&shown["text"]) || embeds.iter().any(embed_text) {
            return Some(true);
        }
        let mut probes = list(&shown["media"]).to_vec();
        probes.extend(embed_images(embeds).map(|u| json!({"type":"image","url":u})));
        let results = join_all(probes.iter().map(|m| self.probe(m))).await;
        if results.contains(&Some(true)) {
            Some(true)
        } else if results.contains(&None) {
            None
        } else {
            Some(false)
        }
    }
    async fn probe(self: &Shared, m: &Value) -> Option<bool> {
        let youtube = m["type"] == "youtube";
        let url = if youtube {
            format!(
                "https://www.youtube.com/oembed?format=json&url=https://www.youtube.com/watch?v={}",
                string(&m["id"])
            )
        } else if !matches!(string(&m["type"]), "image" | "video" | "audio" | "file") {
            return Some(true);
        } else if refresh::attachment(src(m)) {
            let (url, fresh) = self.resolve(src(m)).await;
            if !fresh {
                return None;
            } // Una firma caducada también da 404.
            url
        } else {
            string(&m["url"]).to_owned()
        };
        let mut opts = tagbot_net::FetchOptions {
            limit: 1024,
            truncate: true,
            raise_for_status: false,
            ..Default::default()
        };
        opts.headers.insert("range", "bytes=0-1023".parse().ok()?);
        let status = timeout(Duration::from_secs(20), self.fetch(&url, opts))
            .await
            .ok()?
            .ok()?
            .status;
        match status {
            200 => Some(true),
            404 | 410 => Some(false),
            400 | 401 | 403 if youtube => Some(false),
            0..400 if !youtube => Some(true),
            _ => None,
        }
    }
}
