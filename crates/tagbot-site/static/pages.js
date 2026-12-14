"use strict";
/* mika.onl · páginas: explorar, perfiles, crear y editar, juego, actividad, ajustes y la
   portada de quien aún no ha entrado. */

function page(...children) {
  return h("div", { class: "page" }, h("div", { class: "wrap" }, ...children));
}

const KIND_ICON = { video: "video", image: "image", text: "text", audio: "music", youtube: "video", link: "link", file: "file", embed: "text" };
const KIND_LABEL = [["", "Todo"], ["video", "Vídeos"], ["image", "Imágenes"], ["text", "Texto"], ["audio", "Audio"], ["link", "Enlaces"]];

/* ---------- cuadrícula de tags */

function tile(tag, href) {
  const thumb = tag.kind !== "text" && img(tag.thumb, { class: "t-img" });
  const el = h("a", { class: "tile", href, "data-link": true, "aria-label": tag.name });
  const plain = () => { el.classList.add("plain"); el.style.background = glow(tag.name); el.style.color = tint(tag.name); };
  if (thumb) {
    thumb.addEventListener("error", () => { thumb.remove(); plain(); }, { once: true });
    el.append(thumb);
  } else plain();
  const badge = tag.count > 1 ? "layers" : (tag.kind && tag.kind !== "image" ? KIND_ICON[tag.kind] : null);
  if (badge) el.append(h("span", { class: "t-kind" }, icon(badge)));
  el.append(
    h("span", { class: "t-name", text: tag.name }),
    h("span", { class: "t-meta" }, icon("up"), short(tag.score), h("i"), icon("eye"), short(tag.views)));
  el.addEventListener("click", () => { state.handoff = tag; });
  return el;
}

const skeletons = (n) => Array.from({ length: n }, () => h("div", { class: "tile skeleton" }));

/* Una cuadrícula que va pidiendo más al llegar abajo. «source(offset)» devuelve la URL de
   la API y «href(tag, índice)» adónde lleva cada tag. */
/* «first»: la primera página ya pedida (la petición en marcha), si la hay. */
function tagGrid({ source, href, emptyState, first = null }) {
  const grid = h("div", { class: "grid" });
  const sentinel = h("div", { class: "sentinel" });
  const el = h("div", { class: "grid-wrap" }, grid, sentinel);
  let offset = 0, done = false, loading = false, count = 0, ticket = 0;
  const load = async () => {
    if (done || loading || !el.isConnected) return;
    loading = true;
    const mine = ticket;
    const placeholders = skeletons(offset ? 6 : 12);
    grid.append(...placeholders);
    try {
      const request = first && !offset ? first : api(source(offset));
      first = null;
      const data = await request;
      if (mine !== ticket) return;
      placeholders.forEach((p) => p.remove());
      data.items.forEach((tag) => { grid.append(tile(tag, href(tag, count))); count += 1; });
      if (data.next === null || data.next === undefined) {
        done = true;
        if (!count) el.replaceChildren(emptyState ? emptyState() : empty("grid", "Nada por aquí"));
      } else offset = data.next;
    } catch (error) {
      if (mine !== ticket) return;
      placeholders.forEach((p) => p.remove());
      done = true;
      el.append(empty("alert", error.message, h("button", { class: "btn", text: "Reintentar", onclick: (e) => { e.target.closest(".empty").remove(); done = false; load(); } })));
    } finally {
      if (mine === ticket) loading = false;
      // Si aún queda hueco en pantalla se pide más; nunca con la cuadrícula fuera de la página.
      if (mine === ticket && !done && sentinel.offsetParent !== null && sentinel.getBoundingClientRect().top < innerHeight * 1.5) load();
    }
  };
  const observer = new IntersectionObserver((entries) => { if (entries[0].isIntersecting) load(); }, { rootMargin: "600px" });
  observer.observe(sentinel);
  el.reload = () => {
    ticket += 1;
    offset = 0; done = false; loading = false; count = 0;
    grid.replaceChildren();
    el.replaceChildren(grid, sentinel);
    load();
  };
  el.destroy = () => { observer.disconnect(); ticket += 1; done = true; };
  return el;  // La primera página la pide el observador en cuanto la cuadrícula está en pantalla.
}

function chips(options, current, onPick, { counts = null } = {}) {
  const el = h("div", { class: "chips-row", role: "tablist" });
  const draw = (value) => el.replaceChildren(...options.filter(([key]) => !counts || !key || counts[key]).map(([key, label]) =>
    h("button", { class: "chip" + (key === value ? " on" : ""), role: "tab", "aria-selected": String(key === value), onclick: () => { draw(key); onPick(key); } },
      label, counts && key && counts[key] ? h("span", { class: "n", text: short(counts[key]) }) : null)));
  draw(current);
  el.set = draw;
  return el;
}

function personRow(person, detail, index) {
  return h("a", { class: "row", href: `/u/${person.id}`, "data-link": true },
    index !== undefined ? h("span", { class: "rank" + (index < 3 ? " top" : ""), text: index + 1 }) : null,
    avatar(person),
    h("div", { class: "body" }, h("div", { class: "t", text: person.name }), detail ? h("div", { class: "d", text: detail }) : null),
    icon("next", "muted"));
}

/* ---------- explorar */

const EXPLORE_TABS = [["trending", "Tendencias"], ["top", "Mejor votados"], ["uses", "Más usados"], ["new", "Nuevos"], ["creators", "Creadores"]];

function exploreView(params) {
  let tab = EXPLORE_TABS.some(([k]) => k === params.get("tab")) ? params.get("tab") : "trending";
  let kind = KIND_LABEL.some(([k]) => k === params.get("kind")) ? params.get("kind") : "";
  let query = (params.get("q") || "").trim();
  const input = h("input", { type: "search", placeholder: "Buscar tags o personas…", "aria-label": "Buscar", autocomplete: "off", enterkeyhint: "search", value: query });
  const clear = h("button", { class: "icon-btn", "aria-label": "Borrar búsqueda", hidden: !query, onclick: () => { input.value = ""; input.focus(); search(); } }, icon("x"));
  const totals = h("div", { class: "totals" });
  const body = h("div", { class: "explore-body" });
  let grid = null;
  let kindChips = null;

  let shown = false;
  const sync = () => {
    if (!shown) return;
    const next = new URLSearchParams();
    if (query) next.set("q", query);
    else {
      if (tab !== "trending") next.set("tab", tab);
      if (kind) next.set("kind", kind);
    }
    const text = next.toString();
    replaceUrl("/explorar" + (text ? "?" + text : ""));
  };
  const viewer = (mode, extra) => (tag, index) => `/v/${mode}?${new URLSearchParams({ ...extra, i: index, id: tag.id })}`;
  const showGrid = () => {
    if (grid) grid.destroy();
    const extra = kind ? { kind } : {};
    grid = tagGrid({
      source: (offset) => `/api/feed?${new URLSearchParams({ mode: tab, limit: 24, offset, ...extra })}`,
      href: viewer(tab, extra),
      emptyState: () => empty(tab === "trending" ? "flame" : "grid", tab === "trending" ? "Sin actividad esta semana" : "Nada de este tipo"),
    });
    return grid;
  };
  const showCreators = async () => {
    const list = h("div", { class: "list" }, spinner());
    body.append(list);
    try {
      const data = await api("/api/explore?tab=creators");
      list.replaceChildren(...data.items.map((c, i) => personRow(c.person, `${plural(c.tags, "tag", "tags")} · ${short(c.uses)} usos · ${fmt(c.score)} puntos`, i)));
    } catch (error) { list.replaceChildren(empty("alert", error.message)); }
  };
  const tabsEl = chips(EXPLORE_TABS, tab, (key) => { tab = key; sync(); browse(); });
  tabsEl.classList.add("tabs");

  const browse = () => {
    body.replaceChildren();
    if (tab === "creators") { showCreators(); return; }
    if (kindChips) body.append(kindChips);
    body.append(showGrid());
  };
  const results = async () => {
    const people = h("div", { class: "people-row" });
    const label = h("div", { class: "label", text: "Tags" });
    if (grid) grid.destroy();
    grid = tagGrid({
      source: (offset) => `/api/feed?${new URLSearchParams({ mode: "search", q: query, limit: 24, offset })}`,
      href: viewer("search", { q: query }),
      emptyState: () => empty("search", "Sin resultados"),
    });
    body.replaceChildren(people, label, grid);
    const asked = query;
    try {
      const data = await api(`/api/search?q=${encodeURIComponent(query)}`);
      if (asked !== query || !data.people.length) return;
      people.replaceChildren(h("div", { class: "label", text: "Personas" }), h("div", { class: "people" }, data.people.map((p) =>
        h("a", { class: "person", href: `/u/${p.id}`, "data-link": true }, avatar(p), h("span", { text: p.name })))));
    } catch { /* las personas son un extra */ }
  };
  const search = () => {
    if (!shown) return;
    query = input.value.trim();
    clear.hidden = !input.value;
    head.classList.toggle("searching", !!query);
    sync();
    if (query) results(); else browse();
  };
  input.addEventListener("input", debounce(search, 260));
  input.addEventListener("keydown", (e) => { if (e.key === "Enter") input.blur(); });

  const game = h("a", { class: "promo", href: "/juego", "data-link": true }, h("span", { class: "promo-ico" }, icon("dice")),
    h("span", { class: "grow" }, h("b", { text: "¿Quién hizo este tag?" })), icon("next"));
  const head = h("div", { class: "explore-head" + (query ? " searching" : "") }, totals, game, tabsEl);

  api("/api/explore?tab=totals").then((t) => {
    totals.replaceChildren(...[["tags", "tags"], ["authors", "creadores"], ["views", "vistas"], ["comments", "comentarios"]].map(([k, label]) =>
      h("div", {}, h("b", { text: short(t[k]) }), h("span", { text: label }))));
    kindChips = chips(KIND_LABEL, kind, (key) => { kind = key; sync(); browse(); }, { counts: t.kinds || {} });
    if (!query && tab !== "creators" && !body.querySelector(".chips-row")) body.prepend(kindChips);
  }).catch(() => {});

  if (query) results(); else browse();
  return {
    el: page(h("h1", { text: "Explorar" }), h("div", { class: "search" }, icon("search"), input, clear), head, body),
    show() { shown = true; },
    hide() { shown = false; },
    destroy() { shown = false; if (grid) grid.destroy(); },
  };
}

/* ---------- perfil */

const PROFILE_SORT = [["new", "Recientes"], ["top", "Mejor votados"], ["uses", "Más usados"]];

function profileView(userId) {
  const body = h("div", {}, h("div", { class: "profile-skeleton" }, h("div", { class: "avatar big skeleton" }), h("div", { class: "line skeleton" }), h("div", { class: "line short skeleton" })));
  let grid = null;
  // Los tags se piden a la vez que la persona: la cuadrícula no espera al perfil.
  let early = api(`/api/feed?${new URLSearchParams({ mode: "user", user: userId, sort: "new", limit: 24, offset: 0 })}`);
  early.catch(() => {});  // Si el perfil falla, no se usa.
  (async () => {
    let person;
    try { person = await api(`/api/users/${userId}`); }
    catch (error) { body.replaceChildren(empty("alert", error.message)); return; }
    const own = state.me && state.me.id === userId;
    document.title = `${person.name} · mika.onl`;
    const followers = h("b", { text: short(person.followers) });
    let followBtn = null;
    if (!own) {
      followBtn = h("button", { class: "btn" });
      const drawFollow = () => {
        followBtn.className = "btn " + (person.followed ? "" : "primary");
        followBtn.replaceChildren(icon(person.followed ? "check" : "userPlus"), person.followed ? "Siguiendo" : "Seguir");
      };
      drawFollow();
      followBtn.addEventListener("click", async () => {
        followBtn.disabled = true;
        try {
          Object.assign(person, await post(`/api/users/${userId}/follow`, { on: !person.followed }));
          drawFollow();
          followers.textContent = short(person.followers);
          if (person.followed) buzz();
        } catch (error) { oops(error); }
        followBtn.disabled = false;
      });
    }
    const stat = (value, label) => h("div", {}, value instanceof Node ? value : h("b", { text: short(value) }), h("span", { text: label }));
    const header = h("div", { class: "profile" },
      avatar(person, "big"),
      h("h1", { class: "pn", text: person.name }),
      person.username ? h("div", { class: "pu", text: "@" + person.username }) : null,
      person.roles.length ? h("div", { class: "roles" }, person.roles.map((r) => h("span", { class: "role", style: r.color ? { borderColor: r.color + "66", color: r.color } : null, text: r.name }))) : null,
      h("div", { class: "stats" }, stat(person.tags, "tags"), stat(person.uses, "usos"), stat(person.score, "puntos"), stat(followers, "seguidores"), stat(person.following, "siguiendo")),
      person.badges.length ? h("div", { class: "badges" }, person.badges.map((b) => h("span", { class: "badge" }, h("span", { text: b.icon }), b.label))) : null,
      h("div", { class: "actions" },
        followBtn,
        person.tags ? h("a", { class: "btn" + (own ? " primary" : ""), href: `/v/user?user=${userId}`, "data-link": true }, icon("play"), "Reels") : null,
        own ? h("a", { class: "btn", href: "/ajustes", "data-link": true }, icon("settings"), "Ajustes") : null,
        h("button", { class: "btn icon-only", "aria-label": "Copiar enlace del perfil", onclick: () => copy(`${location.origin}/u/${userId}`, "Enlace del perfil copiado") }, icon("link"))));

    const pane = h("div", { class: "pane" });
    let sort = "new";
    const showTags = () => {
      picked += 1;
      if (grid) grid.destroy();
      grid = tagGrid({
        source: (offset) => `/api/feed?${new URLSearchParams({ mode: "user", user: userId, sort, limit: 24, offset })}`,
        href: (tag, index) => `/v/user?${new URLSearchParams({ user: userId, sort, i: index, id: tag.id })}`,
        emptyState: () => empty("grid", "Sin tags", own ? h("a", { class: "btn primary", href: "/nuevo", "data-link": true, text: "Crear uno" }) : null),
        first: sort === "new" ? early : null,
      });
      early = null;
      pane.replaceChildren(person.tags > 1 ? chips(PROFILE_SORT, sort, (key) => { sort = key; showTags(); }) : null, grid);
    };
    let picked = 0;  // Qué pestaña se eligió por última vez: una respuesta tardía no la pisa.
    const showCollections = async () => {
      const mine = ++picked;
      if (grid) { grid.destroy(); grid = null; }
      pane.replaceChildren(spinner());
      try {
        const data = await api(`/api/collections?user=${userId}`);
        if (mine !== picked) return;
        pane.replaceChildren(data.items.length ? h("div", { class: "cols" }, data.items.map((c) =>
          h("a", { class: "col-card", href: `/c/${c.id}`, "data-link": true },
            h("div", { class: "col-cover", style: c.thumb ? { backgroundImage: cssUrl(c.thumb) } : { background: glow(c.name), color: tint(c.name) } }, c.thumb ? null : icon("bookmark")),
            h("div", { class: "col-name", text: c.name }), h("div", { class: "muted small", text: plural(c.size, "tag", "tags") }))))
          : empty("bookmark", "Sin colecciones"));
      } catch (error) { if (mine === picked) pane.replaceChildren(empty("alert", error.message)); }
    };
    const showLiked = () => {
      picked += 1;
      if (grid) grid.destroy();
      grid = tagGrid({
        source: (offset) => `/api/feed?${new URLSearchParams({ mode: "liked", limit: 24, offset })}`,
        href: (tag, index) => `/v/liked?${new URLSearchParams({ i: index, id: tag.id })}`,
        emptyState: () => empty("up", "Aún no has votado nada"),
      });
      pane.replaceChildren(grid);
    };
    const sections = [["tags", `Tags · ${fmt(person.tags)}`, showTags], ["cols", "Colecciones", showCollections]];
    if (own) sections.push(["liked", "Me gusta", showLiked]);
    const tabs = chips(sections.map(([key, label]) => [key, label]), "tags", (key) => sections.find(([k]) => k === key)[2]());
    tabs.classList.add("tabs", "center");
    body.replaceChildren(header, tabs, pane);
    showTags();
  })();
  return { el: page(body), destroy() { if (grid) grid.destroy(); } };
}

/* ---------- crear y editar */

const SNIPPETS = [
  ["{user}", "{user}", "Quien lo usa"],
  ["{choose:…}", "{choose:uno|dos|tres}", "Uno al azar"],
  ["{args}", "{args}", "Lo que se escribe tras el tag"],
  ["{range:…}", "{range:1|100}", "Número al azar"],
  ["embed", '{embedjson:{"title":"Título","description":"Texto","color":13828922}}', "Tarjeta"],
];

function editorView({ editId = null, remixId = null }) {
  const name = h("input", { class: "field", placeholder: "nombre-del-tag", maxlength: "64", "aria-label": "Nombre", autocomplete: "off", autocapitalize: "off", spellcheck: "false" });
  const content = h("textarea", { class: "field code", placeholder: "Texto, enlaces, {attach:url}, {choose:a|b}…", rows: "9", "aria-label": "Contenido", spellcheck: "false" });
  const file = h("input", { type: "file", accept: "image/*,video/mp4,video/webm,video/quicktime,audio/mpeg,audio/ogg", hidden: true, multiple: true });
  const uploads = h("div", { class: "uploads" });
  const previewBox = h("div", { class: "phone" }, empty("eye", "Vista previa"));
  const save = h("button", { class: "btn primary", type: "submit" }, icon(editId ? "check" : "send"), editId ? "Guardar cambios" : "Publicar");
  const del = editId ? h("button", { class: "btn danger", type: "button" }, icon("trash"), "Borrar") : null;
  const drop = h("button", { class: "drop", type: "button" }, icon("upload"), h("b", { text: "Subir imagen, GIF, vídeo o audio" }), h("span", { class: "muted small", text: "Máx. 25 MB" }));
  let original = "";
  let originalName = "";
  let uploading = 0;
  let saved = false;
  const dirty = () => !saved && (uploading > 0 || content.value !== original || name.value.trim() !== originalName);

  const insert = (text) => {
    const start = content.selectionStart ?? content.value.length;
    const before = content.value.slice(0, start);
    const glue = before && !before.endsWith("\n") && text.startsWith("{attach") ? "\n" : "";
    content.value = before + glue + text + content.value.slice(content.selectionEnd ?? start);
    const caret = (before + glue + text).length;
    content.setSelectionRange(caret, caret);
    changed();
  };
  const upload = async (files) => {
    for (const f of files) {
      if (f.size > 25 * 1024 * 1024) { toast(`${f.name}: máximo 25 MB`, { error: true }); continue; }
      const bar = h("i");
      const row = h("div", { class: "upload" }, icon("upload"), h("span", { class: "grow", text: f.name }), h("div", { class: "u-bar" }, bar));
      uploads.append(row);
      uploading += 1;  // Mientras sube no se puede publicar: el tag saldría sin el archivo.
      save.disabled = true;
      try {
        const r = await uploadFile(f, (ratio) => { bar.style.width = `${Math.round(ratio * 100)}%`; });
        insert(`{attach:${r.url}}`);
        row.replaceChildren(icon("check"), h("span", { class: "grow", text: f.name }), h("span", { class: "muted small", text: "Subido" }));
        setTimeout(() => row.remove(), 4000);
      } catch (error) { row.remove(); oops(error); }
      uploading -= 1;
      save.disabled = uploading > 0;
    }
  };
  drop.addEventListener("click", () => file.click());
  file.addEventListener("change", () => { upload([...file.files]); file.value = ""; });
  for (const target of [drop, content]) {
    target.addEventListener("dragover", (e) => { e.preventDefault(); drop.classList.add("over"); });
    target.addEventListener("dragleave", () => drop.classList.remove("over"));
    target.addEventListener("drop", (e) => {
      e.preventDefault();
      drop.classList.remove("over");
      if (e.dataTransfer.files.length) upload([...e.dataTransfer.files]);
    });
  }
  content.addEventListener("paste", (e) => {
    const files = [...((e.clipboardData && e.clipboardData.files) || [])];
    if (files.length) { e.preventDefault(); upload(files); }
  });

  let ticket = 0;
  const showPreview = async () => {
    const mine = ++ticket;
    if (!content.value.trim()) { previewBox.replaceChildren(empty("eye", "Vista previa")); return; }
    previewBox.classList.add("busy");
    try {
      const data = await post("/api/preview", { name: name.value, content: content.value });
      if (mine !== ticket) return;
      if (data.error) {
        previewBox.replaceChildren(data.discord_only ? empty("info", "Solo funciona en Discord") : empty("alert", "Error", h("p", { class: "muted", text: data.error })));
        return;
      }
      const { stage, caption } = buildStage(name.value || "preview", data, null);
      previewBox.replaceChildren(...[stage, caption ? h("div", { class: "meta" }, h("div", { class: "cap open" }, md(caption, data))) : null].filter(Boolean));
      for (const v of previewBox.querySelectorAll("video")) { v.muted = true; v.play().catch(() => {}); }
    } catch (error) {
      if (mine === ticket && error.status !== 429) previewBox.replaceChildren(empty("alert", error.message));
    } finally { if (mine === ticket) previewBox.classList.remove("busy"); }
  };
  const autoPreview = debounce(showPreview, 1100);
  const changed = () => autoPreview();
  content.addEventListener("input", changed);
  name.addEventListener("input", () => { name.value = name.value.replace(/\s+/g, "-"); });

  const form = h("form", { class: "editor" },
    h("label", {}, h("span", { text: "Nombre" }), name),
    h("label", {}, h("span", { text: "Contenido" }), content),
    h("div", { class: "snippets" }, SNIPPETS.map(([label, text, help]) => h("button", { type: "button", class: "chip", title: help, onclick: () => { insert(text); content.focus(); } }, label))),
    drop, file, uploads,
    h("div", { class: "actions" }, save, del));
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (!name.value.trim()) { toast("Ponle un nombre al tag.", { error: true }); name.focus(); return; }
    if (!content.value.trim()) { toast("El tag está vacío.", { error: true }); content.focus(); return; }
    save.disabled = true;
    try {
      const payload = { name: name.value.trim(), content: content.value };
      const r = editId ? await api(`/api/tags/${editId}`, { method: "PUT", body: payload }) : await post("/api/tags", payload);
      state.renders.delete(r.id);
      saved = true;
      forgetViews();
      if (r.note) toast(r.note);
      if (r.web) { toast(editId ? "Guardado" : "Publicado"); navigate(`/t/${encodeURIComponent(r.name)}`, { replace: true }); }
      else { toast("Guardado. Solo funciona en Discord."); navigate("/yo", { replace: true }); }
    } catch (error) { oops(error); }
    save.disabled = uploading > 0;
  });
  if (del) del.addEventListener("click", async () => {
    if (!(await confirmSheet(`¿Borrar «${name.value}»?`, `Se puede recuperar en Discord con ${state.info.prefix}tag undelete.`, "Borrar", { danger: true }))) return;
    try {
      await api(`/api/tags/${editId}`, { method: "DELETE" });
      saved = true;
      forgetViews();
      toast("Tag borrado");
      navigate("/yo", { replace: true });
    } catch (error) { oops(error); }
  });
  const source = editId || remixId;
  if (source) {
    // Hasta que llega el tag de partida no se puede escribir (lo pisaría al llegar).
    name.disabled = content.disabled = save.disabled = true;
    api(`/api/tags/${source}/source`).then((s) => {
      content.value = s.content;
      name.value = editId ? s.name : `${s.name}-remix`.slice(0, 64);
      if (editId) { original = s.content; originalName = s.name; }
      showPreview();
    }).catch(oops).finally(() => { name.disabled = content.disabled = false; save.disabled = uploading > 0; });
  }
  const heading = editId ? "Editar tag" : remixId ? "Remix" : "Crear un tag";
  return {
    el: page(h("div", { class: "editor-layout" },
      h("div", { class: "editor-main" }, h("h1", { text: heading }),
        form),
      h("aside", { class: "editor-side" }, previewBox))),
    leave: dirty,
  };
}

/* ---------- juego */

function gameView() {
  const card = h("div", { class: "game-card" }, spinner());
  const options = h("div", { class: "options" });
  const result = h("div", { class: "result" });
  const stats = h("div", { class: "stats game-stats" });
  const nextBtn = h("button", { class: "btn primary big", hidden: true }, "Siguiente", icon("next"));
  const top = h("div", { class: "list" });
  let pick = null;
  const showStats = (s) => stats.replaceChildren(
    h("div", {}, h("b", { text: fmt(s.correct) }), h("span", { text: "aciertos" })),
    h("div", {}, h("b", { text: s.total ? Math.round((100 * s.correct) / s.total) + "%" : "–" }), h("span", { text: "precisión" })),
    h("div", { class: s.streak > 1 ? "hot" : null }, h("b", { text: fmt(s.streak) }), h("span", { text: "racha" })),
    h("div", {}, h("b", { text: fmt(s.best) }), h("span", { text: "mejor" })));
  const loadTop = () => api("/api/guess/top").then((data) => top.replaceChildren(...(data.items.length
    ? data.items.map((r, i) => personRow(r.person, `${fmt(r.correct)} aciertos de ${fmt(r.total)} · mejor racha ${fmt(r.best)}`, i))
    : [empty("trophy", "Nadie ha jugado")]))).catch(() => {});
  const round = async () => {
    nextBtn.hidden = true;
    pick = null;
    result.replaceChildren();
    options.replaceChildren();
    card.replaceChildren(spinner());
    card.className = "game-card";
    try {
      const data = await api("/api/guess");
      showStats(data.stats);
      const { stage, caption } = buildStage("juego-" + data.round, data.render, () => {
        // Sus archivos no cargan: esta ronda no vale; se pasa a otra.
        card.replaceChildren(empty("alert", "No se pudo cargar"));
        options.replaceChildren();
        view.answer = null;
        nextBtn.hidden = false;
      });
      card.replaceChildren(...[stage, caption ? h("div", { class: "meta" }, h("div", { class: "cap open" }, md(caption, data.render))) : null].filter(Boolean));
      for (const v of card.querySelectorAll("video")) { v.muted = state.muted; v.play().catch(() => { v.muted = true; v.play().catch(() => {}); }); }
      const buttons = data.options.map((p, index) => {
        const button = h("button", { class: "option" }, h("kbd", { text: index + 1 }), avatar(p), h("span", { text: p.name }));
        button.addEventListener("click", () => answer(index));
        return button;
      });
      options.replaceChildren(...buttons);
      const answer = async (index) => {
        if (pick !== null) return;
        pick = index;
        buttons.forEach((b) => (b.disabled = true));
        try {
          const r = await post(`/api/guess/${data.round}`, { choice: data.options[index].id });
          showStats(r.stats);
          buttons.forEach((b, i) => {
            if (data.options[i].id === r.answer.id) b.classList.add("right");
            else if (i === index) b.classList.add("wrong");
          });
          card.classList.add(r.correct ? "win" : "lose");
          if (r.correct) buzz(20);
          result.replaceChildren(
            h("div", { class: "verdict " + (r.correct ? "ok" : "ko"), text: r.correct ? (r.stats.streak > 1 ? `¡Sí! Racha de ${r.stats.streak} 🔥` : "¡Correcto!") : `Era de ${r.answer.name}` }),
            r.tag ? h("a", { class: "muted", href: `/t/${encodeURIComponent(r.tag.name)}`, "data-link": true, text: r.tag.name }) : null);
          nextBtn.hidden = false;
          nextBtn.focus();
          loadTop();
        } catch (error) { oops(error); nextBtn.hidden = false; }
      };
      pick = null;
      view.answer = answer;
    } catch (error) {
      card.replaceChildren(empty("alert", error.message));
      nextBtn.hidden = false;
      view.answer = null;
    }
  };
  nextBtn.addEventListener("click", round);
  const keys = (e) => {
    if (e.target.closest("input, textarea") || layer.stack.length) return;
    if (/^[1-4]$/.test(e.key) && view.answer) view.answer(Number(e.key) - 1);
    else if ((e.key === "Enter" || e.key === " ") && !nextBtn.hidden) { e.preventDefault(); round(); }
  };
  const view = {
    el: page(h("div", { class: "game" },
      h("h1", { text: "¿Quién hizo este tag?" }), stats, card,
      options, result, h("div", { class: "center" }, nextBtn),
      h("h2", { text: "Ranking" }), top)),
    show() { document.addEventListener("keydown", keys); },
    hide() { document.removeEventListener("keydown", keys); for (const v of card.querySelectorAll("video, audio")) v.pause(); },
    answer: null,
  };
  loadTop();
  round();
  return view;
}

/* ---------- actividad */

function activityView() {
  const list = h("div", { class: "list activity" }, Array.from({ length: 6 }, () => h("div", { class: "row skeleton tall" })));
  const describe = (item) => {
    const tag = item.tag ? h("b", { text: item.tag.name }) : null;
    if (item.type === "comment") return [h("b", { text: item.actor.name }), " comentó en ", tag, h("div", { class: "quote", text: item.text })];
    if (item.type === "mention") return [h("b", { text: item.actor.name }), " te mencionó en ", tag, h("div", { class: "quote", text: item.text })];
    if (item.type === "follow") return [h("b", { text: item.actor.name }), " empezó a seguirte"];
    if (item.type === "vote") return [item.count === 1 ? "A alguien le gustó " : `A ${fmt(item.count)} personas les gustó `, tag];
    return [`${item.text.replace(/,/g, " ")} `, item.count === 1 ? "Una reacción en " : `${fmt(item.count)} reacciones en `, tag];
  };
  const lead = (item) => {
    if (item.actor) return avatar(item.actor);
    return h("span", { class: "avatar ph act-ico " + item.type }, icon(item.type === "vote" ? "up" : "smile"));
  };
  api("/api/activity").then((data) => {
    if (!data.items.length) {
      list.replaceChildren(empty("bell", "Sin actividad"));
      return;
    }
    list.replaceChildren(...data.items.map((item) => {
      const href = item.tag ? `/t/${encodeURIComponent(item.tag.name)}` : `/u/${item.actor.id}`;
      const thumb = item.tag && item.tag.thumb ? img(item.tag.thumb, { class: "a-thumb" }) : null;
      return h("a", { class: "row tall" + (item.unread ? " unread" : ""), href, "data-link": true }, lead(item),
        h("div", { class: "body" }, h("div", { class: "a-text" }, describe(item)), h("div", { class: "d", text: ago(item.created) })), thumb);
    }));
    if (data.unread) post("/api/activity/seen", { until: data.items[0].created }).then((r) => setUnread(r.unread)).catch(() => {});
  }).catch((error) => list.replaceChildren(empty("alert", error.message)));
  return { el: page(h("h1", { text: "Actividad" }), list) };
}

/* ---------- ajustes */

function switchRow(label, detail, checked, onChange) {
  const input = h("input", { type: "checkbox", role: "switch", checked });
  input.checked = !!checked;
  input.addEventListener("change", () => onChange(input.checked, input));
  const row = h("label", { class: "row toggle" }, h("div", { class: "body" }, h("div", { class: "t", text: label }), detail ? h("div", { class: "d", text: detail }) : null), input, h("span", { class: "switch", "aria-hidden": "true" }));
  row.input = input;
  return row;
}

function settingsView() {
  /* avisos por MD: un interruptor general y uno por tipo */
  const notices = h("div", { class: "list" }, spinner());
  const kinds = [
    ["notify_comments", "Comentarios en tus tags", null],
    ["notify_mentions", "Menciones", null],
    ["notify_votes", "Votos", "Al llegar a 5, 10, 25, 50…"],
    ["notify_follows", "Seguidores nuevos", null],
  ];
  const drawNotices = (values) => {
    const setPref = async (key, value, input) => {
      try { drawNotices(await post("/api/prefs", { key, value })); }
      catch (error) { oops(error); input.checked = !value; }
    };
    const master = switchRow("Avisos por MD", null, values.notify_all, (v, input) => setPref("notify_all", v, input));
    master.classList.add("master");
    const rows = kinds.map(([key, label, detail]) => {
      const row = switchRow(label, detail, values[key], (v, input) => setPref(key, v, input));
      row.classList.toggle("off", !values.notify_all);
      row.input.disabled = !values.notify_all;
      return row;
    });
    notices.replaceChildren(master, h("div", { class: "sub-list" }, rows));
  };
  api("/api/prefs").then(drawNotices).catch((error) => notices.replaceChildren(empty("alert", error.message)));

  /* reproducción (se guarda en este navegador) */
  const playback = h("div", { class: "list" },
    switchRow("Empezar con sonido", null, !state.muted, (v) => { state.muted = !v; prefs.write("muted", !v); prefs.write("soundHint", true); }),
    switchRow("Ahorro de datos", "Sin precargar vídeos", state.saver, (v) => { state.saver = v; prefs.write("saver", v); }));

  /* app y otros dispositivos */
  const installed = matchMedia("(display-mode: standalone)").matches;
  const ios = /iphone|ipad|ipod/i.test(navigator.userAgent);
  let install;
  if (installed) install = h("p", { class: "note" }, icon("check"), "Instalada");
  else if (state.installPrompt) {
    install = h("button", { class: "btn primary", onclick: async () => {
      state.installPrompt.prompt();
      await state.installPrompt.userChoice;
      state.installPrompt = null;
      route();
    } }, icon("phone"), "Instalar mika.onl");
  } else {
    install = h("p", { class: "note" }, icon("phone"), ios ? "Compartir → «Añadir a pantalla de inicio»" : "Menú del navegador → «Instalar aplicación»");
  }
  const deviceBox = h("div", { class: "device" });
  const deviceBtn = h("button", { class: "btn", onclick: async () => {
    try {
      const { url } = await post("/api/login-link");
      const field = h("input", { class: "field", readonly: true, value: url, "aria-label": "Enlace de acceso", onfocus: (e) => e.target.select() });
      deviceBox.replaceChildren(h("div", { class: "inline-form flat" }, field, h("button", { class: "btn primary", onclick: () => copy(url, "Enlace copiado") }, icon("copy"), "Copiar")),
        h("p", { class: "muted small", text: "Un solo uso. Caduca en 10 minutos." }));
    } catch (error) { oops(error); }
  } }, icon("link"), "Crear enlace");

  const shortcuts = [["↑ ↓", "Reel anterior / siguiente"], ["Espacio", "Pausa"], ["L", "Me gusta"], ["M", "Sonido"], ["C", "Comentarios"], ["G", "Guardar"], ["← →", "Galería"], ["/", "Buscar"]];
  return { el: page(h("div", { class: "settings" },
    h("h1", { text: "Ajustes" }),
    h("h2", { text: "Avisos" }), notices,
    h("h2", { text: "Reproducción" }), playback,
    h("h2", { text: "App" }), install,
    h("h2", { text: "Otro dispositivo" }), deviceBtn, deviceBox,
    h("div", { class: "only-desktop" }, h("h2", { text: "Atajos" }),
      h("div", { class: "shortcuts" }, shortcuts.map(([key, label]) => h("div", {}, h("kbd", { text: key }), h("span", { text: label }))))),
    h("h2", { text: "Cuenta" }),
    h("div", { class: "actions start" }, h("button", { class: "btn danger", onclick: logout }, icon("logout"), "Cerrar sesión")))) };
}

/* ---------- portada sin sesión */

function landingView(message) {
  const info = state.info || {};
  const guild = info.guild || {};
  const cmd = (info.prefix || ",") + "web";
  const discord = guild.id ? `https://discord.com/channels/${guild.id}` : null;
  return { el: h("div", { class: "landing" }, h("div", { class: "blob one" }), h("div", { class: "blob two" }), h("div", { class: "card" },
    logo(),
    h("p", { class: "tagline" }, "Los tags del servidor, ", h("b", { text: "en formato reels." })),
    message ? h("p", { class: "notice" }, icon("alert"), message) : null,
    guild.name ? h("div", { class: "guild" }, img(guild.icon) || h("span", { class: "avatar ph", text: guild.name[0] }),
      h("div", { class: "grow" }, h("b", { text: guild.name }), h("div", { class: "muted", text: `${fmt(guild.tags)} tags` }))) : null,
    h("div", { class: "steps" }, h("ol", {},
      h("li", {}, "Escribe ", h("button", { class: "cmd", title: "Copiar", onclick: () => copy(cmd, "Comando copiado") }, h("code", { text: cmd }), icon("copy")), " en el servidor"),
      h("li", {}, "Abre el enlace que te manda el bot"))),
    discord ? h("a", { class: "btn primary big", href: discord, target: "_blank", rel: "noopener" }, "Abrir Discord", icon("external")) : null)) };
}

async function logout() {
  if (!(await confirmSheet("¿Cerrar sesión?", null, "Cerrar sesión"))) return;
  try { await post("/api/logout"); }
  catch (error) {
    // Sin confirmación del servidor la sesión sigue abierta: no se finge lo contrario.
    if (error.status !== 401) { toast("No se pudo cerrar la sesión. Prueba otra vez.", { error: true }); return; }
  }
  state.me = null;
  forgetViews();
  navigate("/", { replace: true });
}
