"use strict";
/* mika.onl · núcleo: utilidades, iconos, API, markdown de Discord, medios y hojas.
   Sin dependencias. El contenido de los tags se inserta siempre como texto o como atributos
   validados (nunca innerHTML). */

const $app = document.getElementById("app");
const $nav = document.getElementById("nav");
const $layer = document.getElementById("layer");
const $toasts = document.getElementById("toasts");

const state = {
  me: null, info: null, renders: new Map(), viewed: new Set(), installPrompt: null,
  desktop: matchMedia("(min-width: 960px)"),
};

/* ---------- preferencias de este navegador */

const prefs = {
  read(key, fallback) {
    try {
      const value = localStorage.getItem("mika:" + key);
      return value === null ? fallback : JSON.parse(value);
    } catch { return fallback; }
  },
  write(key, value) {
    try { localStorage.setItem("mika:" + key, JSON.stringify(value)); } catch { /* modo privado */ }
  },
};
state.muted = prefs.read("muted", true);
state.saver = prefs.read("saver", false);
// Hay navegadores (el del iPhone) que solo dejan sonar a un vídeo si arrancó desde un toque.
// «strict» recuerda que este es uno de ellos; «voice» es el vídeo que ya tiene ese permiso
// y «lend» devuelve su sitio a quien lo tenía cuando otro reel se lo lleva.
state.strict = prefs.read("strict", false);
state.voice = null;
state.lend = null;
state.early = null;  // El primer feed, pedido al arrancar (prefetchFeed).

/* ---------- DOM */

function h(tag, attrs, ...children) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs || {})) {
    if (value === null || value === undefined || value === false) continue;
    if (key === "class") el.className = value;
    else if (key === "text") el.textContent = value;
    else if (key.startsWith("on")) el.addEventListener(key.slice(2), value);
    else if (key === "style") Object.assign(el.style, value);
    else if (key === "data") Object.assign(el.dataset, value);
    else el.setAttribute(key, value === true ? "" : value);
  }
  for (const child of children.flat(3)) {
    if (child === null || child === undefined || child === false) continue;
    el.append(child instanceof Node ? child : document.createTextNode(String(child)));
  }
  return el;
}

const SVG = "http://www.w3.org/2000/svg";
/* Iconos de trazo (24×24). Cada parte: un «d» de path, «@cx cy r» (círculo) o
   «#x y ancho alto radio» (rectángulo). «*» delante = relleno en vez de trazo. */
const ICONS = {
  reels: ["#3 3 18 18 5", "*M10 8.4v7.2a.4.4 0 0 0 .6.35l6-3.6a.4.4 0 0 0 0-.7l-6-3.6a.4.4 0 0 0-.6.35z"],
  play: ["*M7 4.6v14.8a.6.6 0 0 0 .92.5l11.6-7.4a.6.6 0 0 0 0-1L7.92 4.1A.6.6 0 0 0 7 4.6z"],
  pause: ["*M6.5 4h3.6v16H6.5zM13.9 4h3.6v16h-3.6z"],
  compass: ["@12 12 9", "M15.6 8.4l-2 5.2-5.2 2 2-5.2z"],
  search: ["@11 11 7", "M20 20l-3.6-3.6"],
  plus: ["M12 5v14M5 12h14"],
  bell: ["M6 9.5a6 6 0 0 1 12 0c0 5.5 2.5 7 2.5 7h-17S6 15 6 9.5", "M10 20a2.1 2.1 0 0 0 4 0"],
  user: ["@12 8 4", "M4 21a8 8 0 0 1 16 0"],
  users: ["@9 8 3.5", "M2.5 20a6.5 6.5 0 0 1 13 0", "M16 4.6a3.5 3.5 0 0 1 0 6.8", "M18 14.2a6.5 6.5 0 0 1 3.5 5.8"],
  up: ["M12 4l7.5 8.5h-4.2V20H8.7v-7.5H4.5z"],
  down: ["M12 20l-7.5-8.5h4.2V4h6.6v7.5h4.2z"],
  comment: ["M21 11.5a8.4 8.4 0 0 1-12.3 7.5L3 21l2-5.4A8.5 8.5 0 1 1 21 11.5z"],
  smile: ["@12 12 9", "M8.4 14.4s1.3 2.1 3.6 2.1 3.6-2.1 3.6-2.1", "M9 9.6h.01M15 9.6h.01"],
  bookmark: ["M6.5 3.5h11a1 1 0 0 1 1 1V21l-6.5-4.4L5.5 21V4.5a1 1 0 0 1 1-1z"],
  share: ["M12 15V3.5m0 0L8 7.5m4-4l4 4", "M5 12v7a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-7"],
  more: ["*@5 12 1.6", "*@12 12 1.6", "*@19 12 1.6"],
  volume: ["M11 5L6 9H3v6h3l5 4z", "M15.5 8.5a5 5 0 0 1 0 7", "M18.5 5.5a9 9 0 0 1 0 13"],
  mute: ["M11 5L6 9H3v6h3l5 4z", "M22 9l-6 6M16 9l6 6"],
  x: ["M6 6l12 12M18 6L6 18"],
  back: ["M15 5l-7 7 7 7"],
  next: ["M9 5l7 7-7 7"],
  chevronUp: ["M5 15l7-7 7 7"],
  chevronDown: ["M5 9l7 7 7-7"],
  eye: ["M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12z", "@12 12 3"],
  check: ["M5 12.5l4.5 4.5L19 7.5"],
  trash: ["M4 7h16M10 11v6M14 11v6M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 7V4h6v3"],
  edit: ["M4 20h4L19.5 8.5a2.1 2.1 0 0 0-3-3L5 17z", "M14 7l3 3"],
  copy: ["#9 9 11 11 2", "M5 15V5a2 2 0 0 1 2-2h8"],
  link: ["M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1", "M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1"],
  code: ["M8 7l-5 5 5 5M16 7l5 5-5 5"],
  dice: ["#3 3 18 18 4", "*@8.5 8.5 1.2", "*@15.5 15.5 1.2", "*@12 12 1.2", "*@15.5 8.5 1.2", "*@8.5 15.5 1.2"],
  again: ["M20 11a8 8 0 1 0-2.3 5.7", "M20 4.5V11h-6.5"],
  image: ["#3 4 18 16 3", "@8.5 9.5 1.5", "M21 16l-5-5-9 9"],
  video: ["#3 6 13 12 3", "M16 10.5l5-3v9l-5-3z"],
  text: ["M5 6.5V4h14v2.5M12 4v16M9 20h6"],
  music: ["M9 18V5l11-2v13", "@6.5 18 2.5", "@17.5 16 2.5"],
  file: ["M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z", "M14 3v5h5"],
  external: ["M14 4h6v6M20 4l-9 9", "M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4"],
  settings: ["M4 7h10M18 7h2M4 17h2M10 17h10", "@16 7 2", "@8 17 2"],
  logout: ["M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4", "M16 17l5-5-5-5M21 12H9"],
  flame: ["M12 3s5.5 4 5.5 9.6a5.5 5.5 0 0 1-11 0c0-1.9.9-3.3 2-4.4.2 1.6 1 2.8 2.1 2.8C11 9 10 6 12 3z"],
  trophy: ["M8 4h8v5a4 4 0 0 1-8 0z", "M8 6H5a3 3 0 0 0 3 4M16 6h3a3 3 0 0 1-3 4", "M12 13v4M8.5 20h7M10 17h4"],
  sparkles: ["M11 4l1.7 4.6L17.5 10l-4.8 1.4L11 16l-1.7-4.6L4.5 10l4.8-1.4z", "M18.5 15l.7 1.8 1.8.7-1.8.7-.7 1.8-.7-1.8-1.8-.7 1.8-.7z"],
  grid: ["#4 4 7 7 1.5", "#13 4 7 7 1.5", "#4 13 7 7 1.5", "#13 13 7 7 1.5"],
  layers: ["M12 3l9 5-9 5-9-5z", "M3 13l9 5 9-5"],
  upload: ["M12 16V4m0 0L8 8m4-4l4 4", "M4 16v3a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-3"],
  download: ["M12 4v12m0 0l-4-4m4 4l4-4", "M4 18v1a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-1"],
  send: ["M21 3L10.5 13.5", "M21 3l-6.5 18-4-7.5L3 9.5z"],
  info: ["@12 12 9", "M12 11v5M12 8h.01"],
  heart: ["M12 20s-7.5-4.6-7.5-10.2a4.2 4.2 0 0 1 7.5-2.6 4.2 4.2 0 0 1 7.5 2.6C19.500 15.400 12 20 12 20z"],
  clock: ["@12 12 9", "M12 7v5l3 2"],
  phone: ["#7 2 10 20 2.5", "M11 18h2"],
  keyboard: ["#2 6 20 12 2", "M6 10h.01M10 10h.01M14 10h.01M18 10h.01M7.5 14h9"],
  alert: ["M12 4l9 16H3z", "M12 10v4M12 17h.01"],
  remix: ["M4 7h3a5 5 0 0 1 5 5 5 5 0 0 0 5 5h3", "M17 14l3 3-3 3", "M4 17h3a5 5 0 0 0 3-1M20 7h-3a5 5 0 0 0-3 1", "M17 4l3 3-3 3"],
  userPlus: ["@10 8 4", "M2 21a8 8 0 0 1 13-6.2", "M19 14v6M16 17h6"],
  trending: ["M3 17l6-6 4 4 8-8", "M15 7h6v6"],
};

function icon(name, cls) {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("class", "ico" + (cls ? " " + cls : ""));
  svg.setAttribute("aria-hidden", "true");
  for (let part of ICONS[name] || []) {
    const filled = part.startsWith("*");
    if (filled) part = part.slice(1);
    let el;
    if (part.startsWith("@")) {
      const [cx, cy, r] = part.slice(1).split(" ");
      el = document.createElementNS(SVG, "circle");
      el.setAttribute("cx", cx); el.setAttribute("cy", cy); el.setAttribute("r", r);
    } else if (part.startsWith("#")) {
      const [x, y, width, height, rx] = part.slice(1).split(" ");
      el = document.createElementNS(SVG, "rect");
      for (const [k, v] of Object.entries({ x, y, width, height, rx })) el.setAttribute(k, v);
    } else {
      el = document.createElementNS(SVG, "path");
      el.setAttribute("d", part);
    }
    if (filled) el.setAttribute("class", "fill");
    svg.append(el);
  }
  return svg;
}

function safeUrl(value) {
  if (typeof value !== "string" || !value.trim()) return null;
  try {
    const url = new URL(value, location.origin);
    return url.protocol === "https:" || url.protocol === "http:" ? url.href : null;
  } catch {
    return null;
  }
}

function cssUrl(value) {
  const url = safeUrl(value);
  return url ? `url("${url.replace(/["\\\n]/g, "")}")` : "none";
}

function img(src, attrs = {}) {
  const url = safeUrl(src);
  return url ? h("img", { src: url, loading: "lazy", decoding: "async", referrerpolicy: "no-referrer", alt: "", ...attrs }) : null;
}

/* Cada tag (o persona sin foto) tiene su color, siempre el mismo: sale de su nombre. */
const TINTS = ["#d2ff3a", "#ff4f9a", "#ff8a3c", "#a78bfa", "#4fd8ff", "#ffd84a", "#ff6b5e", "#f3efe2", "#5eead4"];
function tint(text) {
  let hash = 0;
  for (const ch of String(text)) hash = (hash * 31 + ch.codePointAt(0)) >>> 0;
  return TINTS[hash % TINTS.length];
}
/* Fondo oscuro con un resplandor del color del tag (tarjetas de texto, portadas sin foto). */
function glow(text) {
  const color = tint(text);
  return `radial-gradient(120% 75% at 0% 0%, ${color}4d, transparent 62%), radial-gradient(90% 70% at 100% 100%, ${color}29, transparent 66%), #101012`;
}

const logo = (cls) => h("span", { class: "logo " + (cls || "") }, "mika", h("i", { text: ".onl" }));

function avatar(person, cls) {
  const name = (person && person.name) || "?";
  const placeholder = () => h("span", { class: "avatar ph " + (cls || ""), style: { background: tint(name) }, text: [...name][0].toUpperCase() });
  const el = person && img(person.avatar, { class: "avatar " + (cls || ""), alt: "" });
  if (!el) return placeholder();
  el.addEventListener("error", () => el.replaceWith(placeholder()), { once: true });
  return el;
}

/* ---------- formato */

const numberFmt = new Intl.NumberFormat("es");
const fmt = (n) => numberFmt.format(n || 0);
const compact = new Intl.NumberFormat("es", { notation: "compact", maximumFractionDigits: 1 });
const short = (n) => compact.format(n || 0);
const relFmt = new Intl.RelativeTimeFormat("es", { numeric: "auto" });
const plural = (n, one, many) => `${fmt(n)} ${n === 1 ? one : many}`;

function ago(iso) {
  if (!iso) return "";
  const seconds = (new Date(iso).getTime() - Date.now()) / 1000;
  const units = [["year", 31536000], ["month", 2592000], ["week", 604800], ["day", 86400], ["hour", 3600], ["minute", 60]];
  for (const [unit, size] of units) {
    if (Math.abs(seconds) >= size) return relFmt.format(Math.round(seconds / size), unit);
  }
  return "ahora";
}

function clock(seconds) {
  if (!Number.isFinite(seconds)) return "0:00";
  const s = Math.max(0, Math.floor(seconds));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const spinner = (cls) => h("div", { class: "spinner " + (cls || ""), role: "status", "aria-label": "Cargando" });
const empty = (iconName, title, ...more) => h("div", { class: "empty" }, icon(iconName), h("p", { class: "empty-title", text: title }), ...more);

function debounce(fn, ms) {
  let timer;
  return (...args) => { clearTimeout(timer); timer = setTimeout(() => fn(...args), ms); };
}

/* ---------- avisos */

function toast(message, { error = false, action = null } = {}) {
  const el = h("div", { class: "toast" + (error ? " error" : "") }, icon(error ? "alert" : "check"), h("span", { text: message }));
  if (action) el.append(h("button", { text: action.label, onclick: () => { el.remove(); action.run(); } }));
  $toasts.append(el);
  while ($toasts.children.length > 3) $toasts.firstChild.remove();
  setTimeout(() => { el.classList.add("out"); setTimeout(() => el.remove(), 220); }, action ? 5200 : 2800);
}
const oops = (error) => toast(error.message || "Algo falló. Prueba otra vez.", { error: true });

async function copy(text, message) {
  try {
    await navigator.clipboard.writeText(text);
    toast(message);
  } catch {
    toast(text);
  }
}

const buzz = (ms = 12) => { try { navigator.vibrate && navigator.vibrate(ms); } catch { /* sin vibración */ } };

/* ---------- API */

class ApiError extends Error {
  constructor(status, message) { super(message); this.status = status; }
}

async function api(path, options = {}) {
  const init = { credentials: "same-origin", headers: {}, method: options.method || "GET", signal: options.signal };
  if (options.body !== undefined) {
    init.headers["Content-Type"] = "application/json";
    init.body = JSON.stringify(options.body);
  }
  let response;
  try { response = await fetch(path, init); }
  catch (error) {
    if (error.name === "AbortError") throw error;
    throw new ApiError(0, "Sin conexión. Prueba otra vez.");
  }
  let data = null;
  try { data = await response.json(); } catch { /* sin cuerpo */ }
  if (!response.ok) {
    if (response.status === 401 && state.me) { state.me = null; route(); }
    throw new ApiError(response.status, (data && data.error) || "Algo falló. Prueba otra vez.");
  }
  return data;
}
const post = (path, body = {}) => api(path, { method: "POST", body });

/* Sube un archivo enseñando el progreso (fetch no lo permite). */
function uploadFile(file, onProgress) {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open("POST", "/api/upload");
    xhr.setRequestHeader("Content-Type", file.type || "application/octet-stream");
    xhr.responseType = "json";
    xhr.upload.addEventListener("progress", (e) => { if (e.lengthComputable) onProgress(e.loaded / e.total); });
    xhr.addEventListener("load", () => {
      if (xhr.status >= 200 && xhr.status < 300) resolve(xhr.response);
      else reject(new ApiError(xhr.status, (xhr.response && xhr.response.error) || "No se pudo subir."));
    });
    xhr.addEventListener("error", () => reject(new ApiError(0, "Sin conexión. Prueba otra vez.")));
    xhr.send(file);
  });
}

/* ---------- markdown de Discord (seguro: solo nodos de texto y elementos propios) */

const INLINE = /(`+)([\s\S]+?)\1|\|\|([\s\S]+?)\|\||\*\*([\s\S]+?)\*\*|__([\s\S]+?)__|\*(?!\s)([^*]+?)\*|\b_(?!\s)([^_]+?)_\b|~~([\s\S]+?)~~|\[([^\]\n]+)\]\(<?(https?:\/\/[^\s)>]+)>?\)|<(a?):(\w{1,32}):(\d{15,21})>|<@!?(\d{15,21})>|<@&(\d{15,21})>|<#(\d{15,21})>|<t:(-?\d{1,13})(?::([tTdDfFR]))?>|(https?:\/\/[^\s<]+[^\s<.,:;"')\]])/g;

function inline(text, ctx, depth = 0) {
  const out = [];
  if (depth > 6) return [text];
  let last = 0;
  const re = new RegExp(INLINE.source, "g");
  let m;
  while ((m = re.exec(text))) {
    if (m.index > last) out.push(text.slice(last, m.index));
    last = re.lastIndex;
    const sub = (s) => inline(s, ctx, depth + 1);
    const link = (href, children) => h("a", { href: safeUrl(href), target: "_blank", rel: "noopener noreferrer nofollow" }, children);
    if (m[2] !== undefined) out.push(h("code", { text: m[2] }));
    else if (m[3] !== undefined) {
      const el = h("span", { class: "spoiler", role: "button", tabindex: "0", "aria-label": "Spoiler: pulsa para ver" }, sub(m[3]));
      const reveal = (e) => { e.stopPropagation(); el.classList.add("shown"); el.removeAttribute("role"); el.removeAttribute("aria-label"); };
      el.addEventListener("click", reveal);
      el.addEventListener("keydown", (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); reveal(e); } });
      out.push(el);
    } else if (m[4] !== undefined) out.push(h("strong", {}, sub(m[4])));
    else if (m[5] !== undefined) out.push(h("span", { class: "u" }, sub(m[5])));
    else if (m[6] !== undefined) out.push(h("em", {}, sub(m[6])));
    else if (m[7] !== undefined) out.push(h("em", {}, sub(m[7])));
    else if (m[8] !== undefined) out.push(h("span", { class: "s" }, sub(m[8])));
    else if (m[9] !== undefined) out.push(link(m[10], sub(m[9])));
    else if (m[13] !== undefined) {
      const ext = m[11] ? "gif" : "webp";
      out.push(img(`https://cdn.discordapp.com/emojis/${m[13]}.${ext}?size=64`, { class: "emoji", alt: `:${m[12]}:`, title: `:${m[12]}:` }));
    } else if (m[14] !== undefined) {
      const name = (ctx.mentions || {})[m[14]];
      out.push(name
        ? h("a", { class: "mention", href: `/u/${m[14]}`, "data-link": true, text: "@" + name })
        : h("span", { class: "mention", text: "@usuario" }));
    } else if (m[15] !== undefined) out.push(h("span", { class: "mention", text: "@rol" }));
    else if (m[16] !== undefined) out.push(h("span", { class: "mention", text: "#canal" }));
    else if (m[17] !== undefined) out.push(h("span", { class: "ts", text: timestamp(Number(m[17]), m[18] || "f") }));
    else if (m[19] !== undefined) out.push(link(m[19], m[19].replace(/^https?:\/\/(www\.)?/, "")));
    else out.push(m[0]);
  }
  if (last < text.length) out.push(text.slice(last));
  return out;
}

function timestamp(seconds, style) {
  const date = new Date(seconds * 1000);
  if (Number.isNaN(date.getTime())) return "fecha";
  if (style === "R") return ago(date.toISOString());
  const opts = {
    t: { timeStyle: "short" }, T: { timeStyle: "medium" }, d: { dateStyle: "short" },
    D: { dateStyle: "long" }, f: { dateStyle: "long", timeStyle: "short" }, F: { dateStyle: "full", timeStyle: "short" },
  }[style];
  return new Intl.DateTimeFormat("es", opts).format(date);
}

function md(text, ctx = {}) {
  const root = h("div", { class: "md" });
  const parts = String(text || "").split(/```(?:[\w+-]{1,20}\n)?([\s\S]*?)```/);
  parts.forEach((part, index) => {
    if (index % 2 === 1) {
      root.append(h("pre", {}, h("code", { text: part.replace(/^\n|\n$/g, "") })));
      return;
    }
    const lines = part.split("\n");
    for (let i = 0; i < lines.length; i++) {
      const line = lines[i];
      let m;
      let block = null;
      if ((m = /^(#{1,3}) (.+)$/.exec(line))) block = h("div", { class: "h" + m[1].length }, inline(m[2], ctx));
      else if ((m = /^-# (.+)$/.exec(line))) block = h("div", { class: "sub" }, inline(m[1], ctx));
      else if (line.startsWith(">>> ")) {
        root.append(h("blockquote", {}, inline(lines.slice(i).join("\n").slice(4), ctx)));
        break;
      } else if ((m = /^> ?(.*)$/.exec(line))) block = h("blockquote", {}, inline(m[1], ctx));
      else if ((m = /^(\s*)[-*] (.+)$/.exec(line))) block = h("div", { class: "li" }, inline(m[2], ctx));
      if (block) root.append(block);
      else {
        root.append(...inline(line, ctx));
        if (i < lines.length - 1) root.append("\n");
      }
    }
  });
  return root;
}

/* ---------- embeds de Discord */

function embedEl(embed, ctx) {
  const color = typeof embed.color === "number" ? "#" + embed.color.toString(16).padStart(6, "0") : null;
  const main = h("div", { class: "e-main" });
  if (embed.author && embed.author.name) main.append(h("div", { class: "e-author" }, img(embed.author.icon_url), String(embed.author.name)));
  if (embed.title) {
    const url = safeUrl(embed.url);
    const title = inline(String(embed.title), ctx);
    main.append(h("div", { class: "e-title" }, url ? h("a", { href: url, target: "_blank", rel: "noopener noreferrer nofollow" }, title) : title));
  }
  if (embed.description) main.append(h("div", { class: "e-desc" }, md(embed.description, ctx)));
  if (Array.isArray(embed.fields) && embed.fields.length) {
    main.append(h("div", { class: "e-fields" }, embed.fields.map((f) =>
      h("div", { class: "e-field" + (f.inline ? " inline" : "") }, h("b", {}, inline(String(f.name || ""), ctx)), md(String(f.value || ""), ctx)))));
  }
  const el = h("div", { class: "embed", style: color ? { borderLeftColor: color } : null }, main);
  if (embed.thumbnail && embed.thumbnail.url) el.append(h("div", { class: "e-thumb" }, img(embed.thumbnail.url)));
  if (embed.image && embed.image.url) el.append(h("div", { class: "e-image" }, img(embed.image.url)));
  if (embed.footer && embed.footer.text) el.append(h("div", { class: "e-footer" }, img(embed.footer.icon_url), String(embed.footer.text)));
  return el;
}

/* ---------- capa de hojas y diálogos */

const layer = { stack: [] };

function closeSheet() {
  const top = layer.stack.pop();
  if (!top) return;
  top.el.classList.add("out");
  setTimeout(() => {
    top.el.remove();
    if (!layer.stack.length) $layer.hidden = true;
  }, 180);
  shield();
  if (top.onClose) top.onClose();
  if (top.focus && top.focus.isConnected) top.focus.focus({ preventScroll: true });
}

/* Lo que queda detrás de la hoja de arriba (la página y las hojas de debajo) no recibe ni
   foco ni clics mientras esté abierta. */
function shield() {
  const open = layer.stack.length > 0;
  $app.inert = open;
  $nav.inert = open;
  layer.stack.forEach((item, index) => { item.el.inert = index < layer.stack.length - 1; });
}

function closeAllSheets() { while (layer.stack.length) closeSheet(); }

$layer.addEventListener("click", (e) => { if (e.target.classList.contains("scrim")) closeSheet(); });
document.addEventListener("keydown", (e) => {
  // Un campo con su propia lista abierta (las menciones) se queda el Escape para cerrarla.
  if (e.key !== "Escape" || !layer.stack.length || (e.target.dataset && e.target.dataset.trap)) return;
  e.stopPropagation();
  closeSheet();
}, true);

/* Una hoja (abajo en el móvil, centrada en pantallas grandes). Devuelve su panel. */
function openSheet(title, content, { cls = "", onClose = null } = {}) {
  const panel = h("div", { class: "panel " + cls, role: "dialog", "aria-modal": "true", "aria-label": title },
    h("div", { class: "grab", "aria-hidden": "true" }),
    h("header", {}, h("h2", { text: title }), h("button", { class: "icon-btn", "aria-label": "Cerrar", onclick: closeSheet }, icon("x"))),
    ...[content].flat());
  const scrim = h("div", { class: "scrim" }, panel);
  // Arrastrar hacia abajo desde la cabecera cierra la hoja.
  let startY = null;
  const head = panel.querySelector("header");
  const grab = panel.querySelector(".grab");
  for (const zone of [head, grab]) {
    zone.addEventListener("pointerdown", (e) => { if (!e.target.closest("button")) { startY = e.clientY; zone.setPointerCapture(e.pointerId); } });
    zone.addEventListener("pointermove", (e) => {
      if (startY === null) return;
      panel.style.transform = `translateY(${Math.max(0, e.clientY - startY)}px)`;
    });
    const end = (e) => {
      if (startY === null) return;
      const moved = e.clientY - startY;
      startY = null;
      panel.style.transform = "";
      if (moved > 90) closeSheet();
    };
    zone.addEventListener("pointerup", end);
    zone.addEventListener("pointercancel", end);
  }
  layer.stack.push({ el: scrim, onClose, focus: document.activeElement });
  $layer.append(scrim);
  $layer.hidden = false;
  shield();
  panel.tabIndex = -1;
  panel.focus({ preventScroll: true });  // El foco entra en la hoja (quien la abre puede moverlo).
  // El foco se queda dentro de la hoja.
  panel.addEventListener("keydown", (e) => {
    if (e.key !== "Tab") return;
    const items = [...panel.querySelectorAll("a[href], button:not([disabled]), input, textarea, [tabindex='0']")].filter((el) => el.offsetParent !== null);
    if (!items.length) return;
    const first = items[0], last = items[items.length - 1];
    if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
    else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
  });
  return panel;
}

/* Un «¿seguro?» propio en vez del confirm() del navegador. */
function confirmSheet(title, message, okLabel, { danger = false } = {}) {
  return new Promise((resolve) => {
    let answer = false;
    const ok = h("button", { class: "btn " + (danger ? "danger" : "primary"), text: okLabel, onclick: () => { answer = true; closeSheet(); } });
    openSheet(title, [message ? h("p", { class: "sheet-text", text: message }) : null,
      h("div", { class: "sheet-actions" }, h("button", { class: "btn", text: "Cancelar", onclick: closeSheet }), ok)],
    { cls: "compact dialog", onClose: () => resolve(answer) });
    ok.focus();
  });
}

function menuItem(iconName, label, run, { danger = false, detail = null } = {}) {
  return h("button", { class: "menu-item" + (danger ? " danger" : ""), onclick: run }, icon(iconName),
    h("span", { class: "grow" }, label), detail ? h("span", { class: "muted small", text: detail }) : null);
}
