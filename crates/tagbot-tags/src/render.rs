//! Contexto, ejecución y presentación de tagbot/tags.py.
use super::*;
use tagbot_app::{message_json, message_media, message_options, render_async};
use tagbot_discord::Permissions;
use tagbot_engine::{RenderResult, needs_services};
use tagbot_net::discord_media_key;

pub(super) struct Rendered {
    pub out: Out,
    pub used: Vec<Tag>,
    pub target: String,
}
pub(super) fn is_nsfw(ctx: &Context) -> bool {
    ctx.guild_id()
        .and_then(|g| ctx.bot.cache().guild(g))
        .is_some_and(|g| g.is_nsfw(ctx.channel_id()))
}
pub(super) fn check_nsfw(ctx: &Context, chain: &[Tag]) -> Result {
    if chain.iter().any(|t| t.nsfw) && !is_nsfw(ctx) {
        return Err(
            TagError::new("Este tag solo se puede mostrar en un canal marcado como NSFW.").into(),
        );
    }
    Ok(())
}
pub(super) fn upload_limit(ctx: &Context) -> usize {
    const MIB: usize = 1024 * 1024;
    ctx.guild_id()
        .and_then(|g| ctx.bot.cache().guild(g))
        .map_or(20 * MIB, |g| {
            messages::upload_limit(&g.info()).clamp(20 * MIB, 50 * MIB)
        })
}
fn context(ctx: &Context, tag: &Tag) -> Value {
    let g = tag.guild_id;
    let guild = ctx.bot.cache().guild(g);
    let channel_id = ctx.channel_id();
    let me = user_data(ctx.author(), &ctx.raw["member"], Some(g));
    let mut users = json!({});
    let mut channels = json!({});
    let mut info = Arc::<Value>::default();
    let mut channel = Arc::<Value>::default();
    if let Some(guild) = guild {
        info = guild.info();
        channel = guild.channel(channel_id).unwrap_or_default();
        for member in guild.members() {
            let user = &member["user"];
            if let Some(uid) = id(&user["id"]) {
                users[uid.to_string()] = user_data(user, &member, Some(g));
            }
        }
        for ch in guild.channels() {
            let Some(cid) = id(&ch["id"]) else { continue };
            if !matches!(ch["type"].as_u64(), Some(10..=12))
                && guild
                    .permissions(ctx.user_id(), &ctx.raw["member"], Some(cid))
                    .contains(Permissions::VIEW_CHANNEL)
            {
                channels[cid.to_string()] =
                    json!({"id":cid.to_string(),"name":ch["name"],"mention":format!("<#{cid}>")});
            }
        }
    }
    users[ctx.user_id().to_string()] = me.clone();
    let msg = ctx.message();
    for user in list(&msg["mentions"]) {
        if let Some(uid) = id(&user["id"]) {
            users[uid.to_string()] = user_data(user, &user["member"], Some(g));
        }
    }
    let count = info["member_count"].as_u64().unwrap_or_default();
    let mention = format!("<#{channel_id}>");
    let guild_name = string(&info["name"]);
    let channel_name = string(&channel["name"]);
    let reply = &msg["referenced_message"];
    let mut data = json!({
        "user":me,"guild":guild_name,"guild_id":g.to_string(),"member_count":count,
        "channel":channel_name,"channel_id":channel_id.to_string(),"channel_mention":mention,
        "prefix":ctx.bot.prefix(),"tag_id":tag.source_id.as_ref().filter(|s|!s.is_empty()).unwrap_or(&tag.id),
        "tag_name":tag.name,"tag_owner_id":tag.owner_id,"tag_content":tag.content,
        "message_content":string(&msg["content"]),"storage_tag_id":tag.id,"max_file_size":upload_limit(ctx),
        "nsfw":is_nsfw(ctx),
        "guild_json":{"id":g.to_string(),"name":guild_name,"memberCount":count},
        "channel_json":{"id":channel_id.to_string(),"name":channel_name,"mention":mention,"guildId":g.to_string()},
        "message_json":message_json(&msg),"reply_json":if reply["content"].is_string(){message_json(reply)}else{Value::Null},
        "media":message_media(&msg)
    });
    data["users"] = users;
    data["channels"] = channels;
    data
}
fn bare_attachment(source: &str) -> Option<&str> {
    let url = source.strip_prefix("{attach:")?.strip_suffix('}')?;
    (!url.contains(['{', '}', '|', '\\'])).then_some(url.trim())
}

// Un acierto de caché no necesita crear un trabajador, recorrer el servidor ni copiar
// los bytes dos veces. Los nombres que requieren interpretar cabeceras o MIME van al motor.
fn cached_attachment(
    ctx: &Context,
    url: &str,
    limit: usize,
) -> Option<(String, Arc<tagbot_net::Download>)> {
    let key = discord_media_key(url)?;
    let hit = app(ctx).ok()?.media_cache.get(&key)?;
    if hit.data.len() > limit || hit.headers.contains_key("content-disposition") {
        return None;
    }
    let parsed = url::Url::parse(&hit.url).ok()?;
    let file = parsed.path_segments()?.next_back()?;
    if !file.contains('.') || file.contains('%') {
        return None;
    }
    Some((tagbot_engine::safe_filename(file), hit))
}
fn inline(source: &str) -> bool {
    // needs_services descarta E/S, pero un script puro puede ejecutar regex o bucles.
    source.len() <= 4096
        && (!source.contains('{')
            || (source.split('{').skip(1).all(|part| {
                matches!(
                    part.split([':', '}']).next(),
                    Some(
                        "user"
                            | "userid"
                            | "nick"
                            | "args"
                            | "arg"
                            | "tagname"
                            | "channel"
                            | "guild"
                            | "prefix"
                    )
                )
            }) && !needs_services(source)))
}
pub(super) async fn render_tag(
    ctx: &Context,
    name: &str,
    arguments: &str,
    lead: Option<&str>,
) -> Result<Rendered> {
    let g = scope(ctx)?;
    if lead.is_none() {
        ctx.remember_tag(name)
    }
    let state = app(ctx)?;
    let tag = state.store.get(g, name)?;
    if lead.is_none() {
        ctx.remember_tag(&tag.name)
    }
    let mut used = if tag.alias_of.is_none() {
        vec![tag]
    } else {
        state.store.chain(&tag)?
    };
    check_nsfw(ctx, &used)?;
    let target = used.last().ok_or(Error::Input)?;
    let target_id = target.id.clone();
    let source = &target.content;
    let bare = bare_attachment(source);
    let mut cached = None;
    let result = if let Some(url) = bare
        && let Some((filename, hit)) = cached_attachment(ctx, url, upload_limit(ctx))
    {
        tagbot_engine::argument_list(arguments)?;
        cached = Some(hit);
        // La presentación necesita saber que hay un adjunto. Se le pasan los bytes al final.
        RenderResult {
            files: vec![tagbot_engine::File {
                filename,
                data: vec![],
                spoiler: false,
                description: None,
            }],
            ..Default::default()
        }
    } else if inline(source) {
        let data = if source.contains('{') {
            context(ctx, target)
        } else {
            Value::Null
        };
        Engine::new(data, arguments)?.into_result(source)?
    } else {
        let data = if bare.is_some() {
            json!({"max_file_size":upload_limit(ctx)})
        } else {
            media::prefetch_multiple(ctx, source);
            context(ctx, target)
        };
        let rendered = render_async(
            TagServices::new(ctx)?,
            data,
            arguments.to_owned(),
            source.clone(),
        )
        .await?;
        used.extend(rendered.used);
        rendered.result
    };
    let old = used.iter().any(|t| t.imported);
    let heading = lead.is_none().then(|| used[0].name.as_str());
    let mut out = if result.files.iter().any(|f| f.data.len() > 256 * 1024)
        || result.text.len() > 16000
    {
        let (heading, lead) = (heading.map(str::to_owned), lead.map(str::to_owned));
        spawn_blocking(move || message_options(&result, old, heading.as_deref(), lead.as_deref()))
            .await??
    } else {
        message_options(&result, old, heading, lead)?
    };
    if let Some(hit) = cached {
        out.files.first_mut().ok_or(Error::Input)?.data = if hit.data.len() > 256 * 1024 {
            spawn_blocking(move || Arc::from(hit.data.as_ref())).await?
        } else {
            Arc::from(hit.data.as_ref())
        };
    }
    Ok(Rendered {
        out,
        used,
        target: target_id,
    })
}
