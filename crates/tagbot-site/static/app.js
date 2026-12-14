"use strict";
/* mika.onl · navegación: el menú, las rutas (con las vistas guardadas para que «atrás»
   vuelva exactamente adonde estabas) y el arranque. */

/* ---------- menú */

const NAV = [
  { tab: "reels", href: "/", label: "Inicio", icon: "reels" },
  { tab: "explorar", href: "/explorar", label: "Explorar", icon: "compass" },
  { tab: "crear", href: "/nuevo", label: "Crear", icon: "plus", create: true },
  { tab: "actividad", href: "/actividad", label: "Actividad", icon: "bell", badge: true },
  { tab: "juego", href: "/juego", label: "Juego", icon: "dice", wide: true },
  { tab: "yo", href: "/yo", label: "Perfil", me: true },
  { tab: "ajustes", href: "/ajustes", label: "Ajustes", icon: "settings", wide: true },
];

function buildNav() {
  const items = NAV.map((item) => {
    const glyph = item.me ? h("span", { class: "nav-ico" }, avatar(state.me)) : h("span", { class: "nav-ico" + (item.create ? " plus" : "") }, icon(item.icon));
    if (item.badge) glyph.append(h("span", { class: "badge-dot", hidden: true }));
    return h("a", { href: item.href, "data-link": true, "data-tab": item.tab, "aria-label": item.label, class: (item.wide ? "wide-only " : "") + (item.create ? "create" : "") }, glyph, h("span", { class: "nav-label", "aria-hidden": "true", text: item.label }));
  });
  $nav.replaceChildren(h("a", { class: "brand", href: "/", "data-link": true, "aria-label": "mika.onl" }, logo(), h("span", { class: "logo-mini", text: "m" })), ...items);
  setUnread(state.me ? state.me.unread : 0);
}

/* Cuánta gente hay ahora en la web: se pregunta cada medio minuto con la página a la vista
   (esa misma pregunta es la señal de que tú sigues aquí). */
const $online = document.getElementById("online");
function setOnline(count) {
  $online.hidden = !state.me || !count;
  $online.replaceChildren(h("i"), h("b", { text: fmt(count) }), h("span", { text: " en línea" }));
  $online.setAttribute("aria-label", `${fmt(count)} en línea`);
}
async function pulse() {
  if (!state.me || document.hidden) return;
  try { setOnline((await api("/api/online")).online); } catch { /* ya saldrá a la próxima */ }
}
setInterval(pulse, 30000);
document.addEventListener("visibilitychange", pulse);

function setUnread(count) {
  if (state.me) state.me.unread = count;
  const dot = $nav.querySelector(".badge-dot");
  if (!dot) return;
  dot.hidden = !count;
  dot.textContent = count > 9 ? "9+" : String(count || "");
  dot.parentNode.parentNode.setAttribute("aria-label", count ? `Actividad, ${count} sin ver` : "Actividad");
}

/* ---------- vistas guardadas */

const views = new Map();  // ruta → vista (las que merece la pena conservar al volver)
let current = null;       // { key, view }
const KEEP = 6;

function forgetViews() {
  for (const [key, view] of views) {
    if (current && current.key === key) continue;
    if (view.destroy) view.destroy();
    views.delete(key);
  }
  if (current) views.delete(current.key);
}

function mount(key, view, tab, keep) {
  if (current) {
    current.view.scrollY = current.view.el.scrollTop;  // Las páginas vuelven adonde estaban.
    if (current.view.hide) current.view.hide();
    if (!views.has(current.key) && current.view.destroy && current.view !== view) current.view.destroy();
  }
  if (keep) {
    views.delete(key);
    views.set(key, view);
    while (views.size > KEEP) {
      const [oldKey, old] = views.entries().next().value;
      views.delete(oldKey);
      if (old !== view && old.destroy) old.destroy();
    }
  }
  current = { key, view };
  $app.replaceChildren(view.el);
  if (view.scrollY && view.kind !== "feed") view.el.scrollTop = view.scrollY;
  const logged = !!state.me;
  $nav.hidden = !logged;
  document.body.classList.toggle("no-nav", !logged);
  document.body.classList.toggle("in-feed", view.kind === "feed");
  for (const a of $nav.querySelectorAll("a[data-tab]")) {
    const on = a.dataset.tab === tab;
    a.classList.toggle("active", on);
    if (on) a.setAttribute("aria-current", "page"); else a.removeAttribute("aria-current");
  }
  if (view.show) view.show();
}

/* ---------- rutas */

const VIEWER_TITLES = { trending: "Tendencias", top: "Mejor votados", uses: "Más usados", new: "Nuevos", liked: "Me gusta", following: "Siguiendo", random: "Para ti" };

const errorView = (message) => ({ el: page(empty("alert", message, h("a", { href: "/", "data-link": true, class: "btn primary", text: "Inicio" }))) });

async function handoff(id) {
  const tag = state.handoff && state.handoff.id === id ? state.handoff : null;
  state.handoff = null;
  if (tag) return { ...tag };
  try { return await api(`/api/tags/${encodeURIComponent(id)}`); } catch { return null; }
}

/* Decide qué enseñar en una dirección: { view, tab, keep, title }. */
async function resolve(path, params) {
  let m;
  if (path === "/") {
    const mode = FEED_TABS.some(([k]) => k === params.get("modo")) ? params.get("modo") : "random";
    return { view: feedView({ mode }), tab: "reels", keep: true };
  }
  if ((m = /^\/t\/(.+)$/.exec(path))) {
    let tag = state.handoff && state.handoff.name === m[1] ? { ...state.handoff } : null;
    state.handoff = null;
    if (!tag) {
      try { tag = await api(`/api/name/${encodeURIComponent(m[1])}`); }
      catch (error) { return { view: errorView(error.message), tab: "reels" }; }
    }
    return { view: feedView({ first: tag, title: tag.name }), tab: "reels", keep: true, title: tag.name };
  }
  if ((m = /^\/v\/(\w+)$/.exec(path))) {
    const mode = m[1];
    const extra = {};
    for (const key of ["kind", "q", "user", "sort"]) if (params.get(key)) extra[key] = params.get(key);
    const first = params.get("id") ? await handoff(params.get("id")) : null;
    let title = VIEWER_TITLES[mode] || "Tags";
    if (mode === "search") title = `«${extra.q || ""}»`;
    if (mode === "user") title = first ? `Tags de ${first.owner.name}` : "Sus tags";
    const start = Math.max(0, Number(params.get("i")) || 0);
    const tab = mode === "user" && state.me && extra.user === state.me.id ? "yo" : mode === "liked" ? "yo" : "explorar";
    return { view: feedView({ mode, params: extra, first, title, start }), tab, keep: true, title };
  }
  if ((m = /^\/c\/(\d+)$/.exec(path))) {
    try {
      const c = await api(`/api/collections/${m[1]}`);
      return { view: feedView({ mode: "collection", params: { collection: m[1] }, title: c.name }), tab: "yo", keep: true, title: c.name };
    } catch (error) { return { view: errorView(error.message) }; }
  }
  if ((m = /^\/u\/(\d+)\/reels(?:\/(.+))?$/.exec(path))) {  // Enlaces de versiones anteriores.
    history.replaceState(history.state, "", `/v/user?user=${m[1]}${m[2] ? `&id=${encodeURIComponent(m[2])}` : ""}`);
    return resolve(location.pathname, new URLSearchParams(location.search));
  }
  if ((m = /^\/u\/(\d+)$/.exec(path))) return { view: profileView(m[1]), tab: state.me.id === m[1] ? "yo" : null, keep: true };
  if (path === "/yo") return { view: profileView(state.me.id), tab: "yo", keep: true, title: "Perfil" };
  if (path === "/explorar" || path === "/buscar" || path === "/top") return { view: exploreView(params), tab: "explorar", keep: true, title: "Explorar" };
  if (path === "/nuevo") return { view: editorView({ remixId: params.get("remix") }), tab: "crear", title: "Crear" };
  if ((m = /^\/editar\/(.+)$/.exec(path))) return { view: editorView({ editId: m[1] }), tab: "crear", title: "Editar" };
  if (path === "/juego") return { view: gameView(), tab: "juego", title: "Juego" };
  if (path === "/actividad") return { view: activityView(), tab: "actividad", title: "Actividad" };
  if (path === "/ajustes") return { view: settingsView(), tab: "ajustes", title: "Ajustes" };
  return { view: errorView("Esta página no existe.") };
}

let routing = 0;
async function route({ fresh = false } = {}) {
  const ticket = ++routing;
  closeAllSheets();
  if (!state.me) {
    forgetViews();
    $online.hidden = true;
    mount("landing", landingView(state.notice), null, false);
    state.notice = null;
    return;
  }
  let path;
  try { path = decodeURIComponent(location.pathname); } catch { path = location.pathname; }
  const key = location.pathname + location.search;
  const kept = views.get(key);
  if (kept && !fresh) {
    mount(key, kept, kept.tab, true);
    document.title = kept.title ? `${kept.title} · mika.onl` : "mika.onl";
    return;
  }
  if (kept) { views.delete(key); if (kept !== (current && current.view) && kept.destroy) kept.destroy(); }
  const found = await resolve(path, new URLSearchParams(location.search));
  if (ticket !== routing) { if (found.view.destroy) found.view.destroy(); return; }
  found.view.tab = found.tab;
  found.view.title = found.title;
  document.title = found.title ? `${found.title} · mika.onl` : "mika.onl";
  // Explorar cambia su propia dirección al filtrar: se guarda con la que tenga al salir.
  mount(location.pathname + location.search, found.view, found.tab, !!found.keep);
}

async function mayLeave() {
  const guard = current && current.view.leave;
  if (!guard || !guard()) return true;
  return confirmSheet("¿Salir sin guardar?", null, "Salir", { danger: true });
}

async function navigate(path, { replace = false } = {}) {
  if (!(await mayLeave())) return;
  if (replace) history.replaceState({ n: shownDepth }, "", path);
  else history.pushState({ n: ++shownDepth }, "", path);
  shownUrl = location.pathname + location.search;
  route();
}

/* Una vista que cambia su propia dirección (los filtros de Explorar) sigue guardada con la
   nueva, para que «atrás» la encuentre. */
function replaceUrl(url) {
  history.replaceState({ n: shownDepth }, "", url);
  shownUrl = location.pathname + location.search;
  if (current && views.get(current.key) === current.view && current.key !== shownUrl) {
    views.delete(current.key);
    views.set(shownUrl, current.view);
    current.key = shownUrl;
  }
}

function goBack() {
  if (shownDepth > 0) history.back();
  else navigate("/", { replace: true });
}

// La entrada del historial que está en pantalla: su dirección y a cuántos pasos queda de
// la primera página que se abrió.
let shownUrl = location.pathname + location.search;
let shownDepth = (history.state && history.state.n) || 0;
let restoring = false;
document.addEventListener("click", (event) => {
  const link = event.target.closest("a[data-link]");
  if (!link || event.ctrlKey || event.metaKey || event.shiftKey || event.button !== 0) return;
  event.preventDefault();
  const href = link.getAttribute("href");
  if (href === location.pathname + location.search && link.closest("#nav, .feed-tabs")) {
    // Tocar la pestaña en la que ya estás: empieza de nuevo (otro mazo, arriba del todo).
    // El editor no: ahí se perdería lo escrito.
    if (!(current && current.view.leave)) route({ fresh: true });
    return;
  }
  navigate(href);
});
window.addEventListener("popstate", async () => {
  if (restoring) { restoring = false; return; }
  const depth = (history.state && history.state.n) || 0;
  if (!(await mayLeave())) {
    // Se queda donde estaba: se deshace el paso (sin perder el «adelante» del navegador).
    if (depth !== shownDepth) { restoring = true; history.go(shownDepth - depth); }
    else history.pushState({ n: shownDepth }, "", shownUrl);
    return;
  }
  shownDepth = depth;
  shownUrl = location.pathname + location.search;
  route();
});
window.addEventListener("beforeunload", (event) => {
  if (current && current.view.leave && current.view.leave()) event.preventDefault();
});
document.addEventListener("keydown", (event) => {
  if (event.key !== "/" || !state.me || layer.stack.length || event.target.closest("input, textarea")) return;
  event.preventDefault();
  if (location.pathname !== "/explorar") navigate("/explorar");
  setTimeout(() => { const input = document.querySelector(".search input"); if (input) input.focus(); }, 60);
});

/* ---------- app instalable */

window.addEventListener("beforeinstallprompt", (event) => { event.preventDefault(); state.installPrompt = event; });
if ("serviceWorker" in navigator) {
  window.addEventListener("load", () => navigator.serviceWorker.register("/sw.js").catch(() => {}));
  let controlled = !!navigator.serviceWorker.controller;
  navigator.serviceWorker.addEventListener("controllerchange", () => {
    if (controlled) toast("Versión nueva", { action: { label: "Recargar", run: () => location.reload() } });
    controlled = true;
  });
}

/* ---------- arranque */

async function boot() {
  const login = /^#login=([\w-]{20,200})$/.exec(location.hash);
  let entered = false;
  if (login) {
    history.replaceState({ n: shownDepth }, "", location.pathname + location.search);
    try { await post("/api/login", { token: login[1] }); entered = true; }
    catch (error) { state.notice = error.message; }
  }
  // El primer feed de la portada se pide a la vez que /api/me, no después: sale antes.
  if (location.pathname === "/" && !(entered && prefs.read("next", null))) {
    const modo = new URLSearchParams(location.search).get("modo");
    prefetchFeed(FEED_TABS.some(([k]) => k === modo) ? modo : "random");
  }
  try {
    state.info = await api("/api/me");
    state.me = state.info.user;
    if (!state.me) state.early = null;
  } catch (error) {
    state.early = null;
    $app.replaceChildren(h("div", { class: "landing" }, h("div", { class: "card" }, logo(),
      h("p", { class: "notice" }, icon("alert"), error.message), h("button", { class: "btn primary", text: "Reintentar", onclick: () => location.reload() }))));
    return;
  }
  const here = location.pathname + location.search;
  if (!state.me) {
    // Se recuerda adónde iba (el enlace de un tag, por ejemplo) para llevarle al entrar.
    if (here !== "/") prefs.write("next", { path: here, at: Date.now() });
  } else {
    buildNav();
    setOnline(state.info.online);
    const next = prefs.read("next", null);
    if (next) {
      prefs.write("next", null);
      if (entered && here === "/" && Date.now() - next.at < 30 * 60000 && /^\/[^/]/.test(next.path)) history.replaceState({ n: shownDepth }, "", next.path);
    }
  }
  shownUrl = location.pathname + location.search;
  route();
}

boot();
