//! Catálogo y compras de tagbot/points.py y controles de tagbot/shop.py.
use crate::{
    acquire, blocking, guild, menu,
    points::{NAME, coin, display, points, timestamp},
    reply_view, space, titled,
};
use chrono::{TimeDelta, Utc};
use std::{sync::Arc, time::Duration};
use tagbot_app::{App, LockChange, app, ports::Sealer};
use tagbot_core::{Store, StoreError, StoreResult, storage::Access};
use tagbot_discord::{
    Context, Error, Out, Permissions, Result, Value, id, json,
    messages::{code, display_name, failure, notice, success},
    ui::{button, row, select, text_input, user_select},
};
use tagbot_uwu::seal_short;
use tokio::sync::Mutex;

const MAX_FREEZES: i64 = 3;
const MAX_SHIELDS: i64 = 3;
const TITLE_LENGTH: usize = 40;

#[derive(Clone, Copy)]
enum Effect {
    Lock(&'static str, i64),
    Shield,
    Freedom,
    Freeze,
    Boost,
    Title,
}
pub(crate) struct Item {
    pub key: &'static str,
    pub emoji: &'static str,
    pub name: &'static str,
    pub price: i64,
    pub description: &'static str,
    effect: Effect,
}
impl Item {
    fn target(&self) -> bool {
        matches!(self.effect, Effect::Lock(..))
    }
}
pub(crate) const ITEMS: &[Item] = &[
    Item {
        key: "uwu",
        emoji: "🐱",
        name: "uwulock 10 min",
        price: 600,
        description: "todo lo que escriba la persona sale en uwu durante 10 minutos",
        effect: Effect::Lock("uwu", 600),
    },
    Item {
        key: "uwu1h",
        emoji: "😼",
        name: "uwulock 1 hora",
        price: 2500,
        description: "todo lo que escriba la persona sale en uwu durante una hora",
        effect: Effect::Lock("uwu", 3600),
    },
    Item {
        key: "mock",
        emoji: "🤪",
        name: "mocklock 10 min",
        price: 500,
        description: "sus mensajes salen aSí, cOmO bUrLa, durante 10 minutos",
        effect: Effect::Lock("mock", 600),
    },
    Item {
        key: "escudo",
        emoji: "🛡️",
        name: "Escudo",
        price: 750,
        description: "para el próximo lock que alguien te compre (hasta 3)",
        effect: Effect::Shield,
    },
    Item {
        key: "libre",
        emoji: "🔓",
        name: "Libertad",
        price: 1000,
        description: "te quita un lock que te compraron (los de admins no)",
        effect: Effect::Freedom,
    },
    Item {
        key: "protector",
        emoji: "🧊",
        name: "Protector de racha",
        price: 400,
        description: "si un día no llegas a la meta, tu racha sigue (hasta 3)",
        effect: Effect::Freeze,
    },
    Item {
        key: "doble",
        emoji: "⚡",
        name: "Doble puntos 24 h",
        price: 600,
        description: "los mensajes y el premio de la meta dan el doble durante un día",
        effect: Effect::Boost,
    },
    Item {
        key: "titulo",
        emoji: "🏷️",
        name: "Título",
        price: 1500,
        description: "un título en tu perfil y en los rankings",
        effect: Effect::Title,
    },
];
fn item(key: &str) -> Option<&'static Item> {
    ITEMS.iter().find(|i| i.key == key)
}

struct Purchase {
    charged: bool,
    embed: Value,
}
impl Purchase {
    fn refused(text: &str) -> Self {
        Self {
            charged: false,
            embed: notice(text),
        }
    }
    fn paid(title: &str, text: &str) -> Self {
        Self {
            charged: true,
            embed: success(title, text),
        }
    }
}
#[derive(Clone, Copy)]
struct Person {
    id: u64,
    bot: bool,
}
struct Order {
    guild: u64,
    buyer: u64,
    item: &'static Item,
    person: Person,
    title: String,
    available: bool,
    allowed: bool,
    money: String,
}

impl Order {
    fn buy(&self, state: &App) -> StoreResult<Purchase> {
        let (g, u, i) = (self.guild, self.buyer, self.item);
        let target = if i.target() {
            if !self.available {
                return Ok(Purchase::refused("Los locks no están disponibles ahora."));
            }
            let person = self.person;
            if person.bot {
                return Ok(Purchase::refused("Los bots no escriben aquí."));
            }
            if state.config.ai_admins.contains(&person.id) {
                return Ok(Purchase::refused(
                    "A un admin principal no se le compran locks.",
                ));
            }
            if !self.allowed {
                return Ok(Purchase::refused(
                    "Aquí no tengo **Gestionar mensajes** y **Gestionar webhooks**: el lock no funcionaría. No te cobro nada.",
                ));
            }
            person.id
        } else {
            u
        };
        let (purchase, _) =
            state.lock_transaction(g, target, |tx, lock| self.apply(tx, target, lock))?;
        if i.target() && purchase.charged {
            if purchase.embed["title"] == "¡Bloqueado!" {
                tracing::info!("Escudo de {target} paró un {} de {u}", i.key)
            } else {
                tracing::info!("{u} compró {} para {target} en {g}", i.key)
            }
        }
        Ok(purchase)
    }

    // El saldo, el inventario y el lock se leen en la misma transacción
    // que el cobro. Nunca consultar el Store de App desde este método.
    fn apply(
        &self,
        tx: &Store<impl Access>,
        target: u64,
        lock: Option<tagbot_app::Lock>,
    ) -> StoreResult<(Purchase, LockChange)> {
        let (g, u, i) = (self.guild, self.buyer, self.item);
        let refuse = |text: &str| Ok((Purchase::refused(text), LockChange::Keep));
        let charge = || tx.tegc_spend(g, u, i.price, &format!("tienda {}", i.key));
        let broke = || {
            refuse(&format!(
                "{} {} cuesta {} {} y tienes {}.",
                i.emoji,
                i.name,
                self.money,
                points(i.price),
                points(tx.tegc(g, u)?.balance)
            ))
        };
        match i.effect {
            Effect::Lock(mode, seconds) => {
                if let Some(current) = lock {
                    if !current.bought || current.expires.is_none() {
                        return refuse(&format!(
                            "<@{target}> ya tiene un lock puesto por un admin."
                        ));
                    }
                    if current.mode != mode {
                        return refuse(&format!(
                            "<@{target}> ya tiene otro tipo de lock; espera a que acabe."
                        ));
                    }
                }
                let shields = tx.tegc(g, target)?.shields;
                if !charge()? {
                    return broke();
                }
                if target != u && shields > 0 {
                    tx.tegc_set(g, target, &[("shields", &(shields - 1))])?;
                    let text = format!(
                        "🛡️ <@{target}> tenía un escudo y paró tu {}. Los {} {NAME} se perdieron.",
                        i.name,
                        points(i.price)
                    );
                    let embed = titled("¡Bloqueado!", &text);
                    return Ok((
                        Purchase {
                            charged: true,
                            embed,
                        },
                        LockChange::Keep,
                    ));
                }
                let now = Utc::now();
                let until = lock
                    .and_then(|l| l.expires)
                    .unwrap_or(now)
                    .max(now)
                    .checked_add_signed(TimeDelta::seconds(seconds))
                    .ok_or(StoreError::Date)?;
                let t = until.timestamp();
                let style = if mode == "mock" { "mOdO bUrLa" } else { "uwu" };
                let result = Purchase::paid(
                    &format!("{mode}lock comprado"),
                    &format!(
                        "{} <@{target}> escribe en {style} hasta <t:{t}:t> (<t:{t}:R>).",
                        i.emoji
                    ),
                );
                Ok((
                    result,
                    LockChange::Put {
                        locked_by: u,
                        expires: Some(until),
                        mode,
                        bought: true,
                    },
                ))
            }
            Effect::Freedom => {
                let Some(lock) = lock else {
                    return refuse("No tienes ningún lock.");
                };
                if !lock.bought {
                    return refuse("Ese lock lo puso un admin: no se compra la libertad.");
                }
                if !charge()? {
                    return broke();
                }
                Ok((
                    Purchase::paid("Libre", "Vuelves a escribir normal."),
                    LockChange::Remove,
                ))
            }
            Effect::Freeze | Effect::Shield => {
                let p = tx.tegc(g, u)?;
                let (field, n, max) = if matches!(i.effect, Effect::Freeze) {
                    ("freezes", p.freezes, MAX_FREEZES)
                } else {
                    ("shields", p.shields, MAX_SHIELDS)
                };
                if n >= max {
                    return refuse(&format!("Ya tienes {max}, el máximo."));
                }
                if !charge()? {
                    return broke();
                }
                tx.tegc_set(g, u, &[(field, &(n + 1))])?;
                Ok((
                    Purchase::paid(i.name, &format!("{} Tienes {} de {max}.", i.emoji, n + 1)),
                    LockChange::Keep,
                ))
            }
            Effect::Boost => {
                let until = timestamp(Utc::now()).max(tx.tegc(g, u)?.boost_until) + 86400.;
                if !charge()? {
                    return broke();
                }
                tx.tegc_set(g, u, &[("boost_until", &until)])?;
                let t = until as i64;
                Ok((
                    Purchase::paid(
                        i.name,
                        &format!("⚡ Doble puntos hasta <t:{t}:f> (<t:{t}:R>)."),
                    ),
                    LockChange::Keep,
                ))
            }
            Effect::Title => {
                let mut raw = self
                    .title
                    .split(space)
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                if let Some(l) = lock {
                    raw = seal_short(&raw, l.mode)
                }
                let title = display_name(&raw);
                if title.is_empty() {
                    return refuse("Escribe el título que quieres.");
                }
                if raw.chars().count() > TITLE_LENGTH
                    || title.contains('<')
                    || title.to_lowercase().contains("http")
                {
                    return refuse("El título tiene que ser texto de hasta 40 caracteres.");
                }
                if !charge()? {
                    return broke();
                }
                tx.tegc_set(g, u, &[("title", &title)])?;
                Ok((
                    Purchase::paid("Título nuevo", &format!("🏷️ «{title}»")),
                    LockChange::Keep,
                ))
            }
        }
    }
}

#[derive(Clone, Default)]
struct Shop {
    item: Option<&'static Item>,
    person: Option<Person>,
    revision: u64,
}
impl Shop {
    fn render(&self, ctx: &Context) -> Result<Out> {
        let g = guild(ctx)?;
        let balance = app(ctx)?.store.tegc(g, ctx.user_id())?.balance;
        let money = coin(&ctx.bot, g).text;
        let have = format!("Tienes {money} {}", points(balance));
        let Some(i) = self.item else {
            let lines = ITEMS
                .iter()
                .map(|i| {
                    format!(
                        "{} **{}** · {money} {}\n-# {}",
                        i.emoji,
                        i.name,
                        points(i.price),
                        i.description
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            let options = ITEMS
                .iter()
                .map(|i| {
                    json!({
                        "label":format!("{} · {}",i.name,points(i.price)),
                        "value":i.key, "emoji":{"name":i.emoji}, "description":i.description
                    })
                })
                .collect();
            let mut menu = select("shop:item", options);
            menu["placeholder"] = json!("¿Qué quieres comprar?");
            return Ok(Out::embed(titled(
                &format!("🛒 Tienda de {NAME}"),
                &format!("{lines}\n\n{have}"),
            ))
            .components(vec![row(vec![menu])]));
        };
        let mut chars = i.description.chars();
        let mut text = format!(
            "{}{}.",
            chars.next().unwrap_or_default().to_uppercase(),
            chars.as_str()
        );
        let mut rows = vec![];
        if i.target() {
            let mut picker = user_select("shop:person");
            picker["placeholder"] = json!("¿A quién?");
            if let Some(p) = self.person {
                text.push_str(&format!("\nPara <@{}>.", p.id));
                picker["default_values"] = json!([{"id":p.id.to_string(),"type":"user"}]);
            }
            rows.push(row(vec![picker]));
        }
        text.push_str(&format!("\n\n{have}"));
        if balance < i.price {
            text.push_str(&format!(
                " · te faltan {}",
                points(i.price.saturating_sub(balance))
            ))
        }
        let mut buy = button(
            &format!("shop:buy:{}", i.key),
            &format!("Comprar · {}", points(i.price)),
            3,
        );
        buy["disabled"] = json!(balance < i.price || i.target() && self.person.is_none());
        rows.push(row(vec![buy, button("shop:back", "Volver", 2)]));
        Ok(Out::embed(titled(&format!("{} {}", i.emoji, i.name), &text)).components(rows))
    }

    async fn purchase(&mut self, c: &Context, original: &Context, title: String) -> Result {
        let Some(i) = self.item else {
            return c.defer(false).await;
        };
        if i.target() && self.person.is_none() {
            return c.defer(false).await;
        }
        let (g, u) = (guild(original)?, original.user_id());
        let order = Order {
            guild: g,
            buyer: u,
            item: i,
            person: self.person.unwrap_or(Person { id: u, bot: false }),
            title,
            available: original.bot.try_state::<Arc<dyn Sealer>>().is_some(),
            allowed: !i.target()
                || original
                    .bot
                    .bot_permissions(g, original.channel_id())
                    .contains(Permissions::MANAGE_MESSAGES | Permissions::MANAGE_WEBHOOKS),
            money: coin(&original.bot, g).text,
        };
        let mut result = blocking(original, move |s| order.buy(s)).await?;
        if !result.charged {
            c.send(Out::embed(result.embed).ephemeral()).await?;
            return Ok(());
        }
        // El cobro ya es definitivo aunque falle la edición. Un segundo clic
        // nunca debe volver a comprar ni si el mensaje sigue mostrando el botón.
        self.clear();
        let name = display(original.author(), &original.raw["member"]);
        // El gancho de App ya aplica seal_short a author.name al enviar.
        // El título guardado sí se sella en la transacción de compra.
        result.embed["author"] = json!({"name":name});
        if let Ok(out) = self.render(original) {
            if c.update(out).await.is_err() {
                tracing::warn!("No se pudo actualizar una tienda después de comprar")
            }
        } else {
            let _ = c.defer(false).await;
        }
        if original
            .channel_send(original.channel_id(), Out::embed(result.embed))
            .await
            .is_err()
        {
            tracing::warn!(
                "No se pudo anunciar una compra en {}",
                original.channel_id()
            );
        }
        Ok(())
    }
    fn clear(&mut self) {
        self.item = None;
        self.person = None;
        self.revision = self.revision.wrapping_add(1);
    }
}
async fn shop_error(c: Context, e: Error) -> Result {
    tracing::error!(%e,"Error en la tienda");
    c.send_ephemeral(failure(
        "No se pudo completar. Abre la tienda otra vez.",
        None,
    ))
    .await;
    Ok(())
}
async fn click(c: Context, original: Context, model: Arc<Mutex<Shop>>) -> Result {
    let mut guard = acquire(&c, &model).await?;
    let mut next = guard.clone();
    match c.custom_id() {
        "shop:item" => {
            next.clear();
            next.item = Some(
                c.values()
                    .first()
                    .and_then(Value::as_str)
                    .and_then(item)
                    .ok_or(Error::Input)?,
            );
        }
        "shop:person" => {
            if !next.item.is_some_and(Item::target) {
                return c.defer(false).await;
            }
            let user = c.values().first().and_then(id).ok_or(Error::Input)?;
            let data = &c.raw["data"]["resolved"]["users"][user.to_string()];
            if id(&data["id"]) != Some(user) {
                return Err(Error::Input);
            }
            next.person = Some(Person {
                id: user,
                bot: data["bot"] == true,
            });
        }
        "shop:back" => next.clear(),
        key => {
            let Some(i) = next
                .item
                .filter(|i| key.strip_prefix("shop:buy:") == Some(i.key))
            else {
                return c.defer(false).await;
            };
            if matches!(i.effect, Effect::Title) {
                if c.responded().await {
                    return Ok(());
                }
                let weak = Arc::downgrade(&model);
                let mut input = text_input("text", "Título", false);
                input["max_length"] = json!(TITLE_LENGTH);
                input["placeholder"] = json!("El Rey Gato");
                return c
                    .open_modal(
                        "Tu título",
                        vec![input],
                        Duration::from_secs(900),
                        move |submit| {
                            let original = original.clone();
                            let model = weak.upgrade();
                            async move {
                                let Some(model) = model else {
                                    submit
                                        .send_ephemeral(notice(
                                            "Esta tienda ha caducado. Abre otra.",
                                        ))
                                        .await;
                                    return Ok(());
                                };
                                let mut shop = acquire(&submit, &model).await?;
                                if shop.revision != next.revision {
                                    return submit.defer(false).await;
                                }
                                let text = submit.input("text").unwrap_or_default().to_owned();
                                if let Err(e) = shop.purchase(&submit, &original, text).await {
                                    return shop_error(submit, e).await;
                                }
                                Ok(())
                            }
                        },
                    )
                    .await;
            }
            // Un clic retrasado puede corresponder al destinatario anterior.
            if let Some(selected) =
                id(&c.raw["message"]["components"][0]["components"][0]["default_values"][0]["id"])
                && next.person.is_none_or(|p| p.id != selected)
            {
                return c.defer(false).await;
            }
            return guard.purchase(&c, &original, String::new()).await;
        }
    }
    c.update(next.render(&original)?).await?;
    *guard = next;
    Ok(())
}

pub(crate) async fn shop(ctx: Context) -> Result {
    let model = Arc::new(Mutex::new(Shop::default()));
    let out = model.lock().await.render(&ctx)?;
    let cmd = code(&format!("{}tienda", ctx.bot.prefix()));
    let mut view = menu(
        &ctx,
        format!("Esta tienda la abrió otra persona. Abre la tuya con {cmd}."),
    )
    .on_error(shop_error);
    for key in ["shop:item", "shop:person", "shop:back"]
        .map(str::to_owned)
        .into_iter()
        .chain(ITEMS.iter().map(|i| format!("shop:buy:{}", i.key)))
    {
        let original = ctx.clone();
        let model = model.clone();
        view = view.item(&key, move |c| click(c, original.clone(), model.clone()));
    }
    reply_view(&ctx, out, view).await
}

#[cfg(test)]
#[path = "shop_tests.rs"]
mod tests;
