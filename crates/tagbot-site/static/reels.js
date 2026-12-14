"use strict";
/* mika.onl · reels: cómo se enseña un tag (imagen, vídeo, galería, texto, audio, YouTube,
   enlaces, archivos, embeds), el reel con sus acciones y el feed que los encadena. */

/* ---------- medios */

function spoilerCover(wrap) {
  const cover = h("button", { class: "spoiler-cover", "aria-label": "Spoiler: toca para ver" }, h("span", { text: "SPOILER" }));
  cover.addEventListener("click", (e) => { e.stopPropagation(); wrap.classList.remove("spoiled"); cover.remove(); });
  wrap.classList.add("spoiled");
  wrap.append(cover);
}

function imageNode(item, onFail) {
  // «view»: la imagen fija reducida por el proxy de Discord; si falla, la original.
  let reduced = !!safeUrl(item.view);
  const image = img(reduced ? item.view : item.url, { loading: "eager", draggable: "false" });
  const wrap = h("div", { class: "media image" }, image);
  image.addEventListener("error", () => {
    if (reduced) { reduced = false; image.src = safeUrl(item.url); return; }
    if (onFail) onFail(wrap, item);
  });
  image.addEventListener("load", () => wrap.classList.add("loaded"), { once: true });
  if (item.spoiler) spoilerCover(wrap);
  return wrap;
}

function videoNode(item, onFail) {
  const video = h("video", { src: safeUrl(item.url), loop: true, playsinline: true, preload: state.saver ? "none" : "metadata", poster: safeUrl(item.poster), disablepictureinpicture: true });
  video.muted = true;  // Se ajusta al sonido elegido cuando el reel pasa a estar activo.
  const wrap = h("div", { class: "media video" }, video);
  video.addEventListener("error", () => onFail && onFail(wrap, item), { once: true });
  video.addEventListener("loadeddata", () => wrap.classList.add("loaded"), { once: true });
  if (item.spoiler) spoilerCover(wrap);
  return wrap;
}

function audioNode(item, title) {
  const audio = h("audio", { src: safeUrl(item.url), preload: "none" });
  const bar = h("div", { class: "a-fill" });
  const time = h("span", { class: "a-time", text: "0:00" });
  const button = h("button", { class: "a-play", "aria-label": "Reproducir" }, icon("play"));
  const track = h("div", { class: "a-track", role: "slider", tabindex: "0", "aria-label": "Posición del audio", "aria-valuemin": "0", "aria-valuemax": "100", "aria-valuenow": "0" }, bar);
  const wrap = h("div", { class: "media audio" },
    h("div", { class: "a-art" }, icon("music"), h("div", { class: "a-bars" }, h("i"), h("i"), h("i"), h("i"), h("i"))),
    h("div", { class: "a-name", text: title || "Audio" }),
    h("div", { class: "a-row" }, button, track, time), audio);
  const sync = () => {
    button.replaceChildren(icon(audio.paused ? "play" : "pause"));
    button.setAttribute("aria-label", audio.paused ? "Reproducir" : "Pausar");
    wrap.classList.toggle("playing", !audio.paused);
  };
  button.addEventListener("click", (e) => {
    e.stopPropagation();
    if (!audio.paused) { audio.pause(); return; }
    // Darle a reproducir un audio es querer oírlo: se activa el sonido.
    wrap.dispatchEvent(new CustomEvent("wantsound", { bubbles: true }));
    audio.muted = false;
    audio.play().catch(() => {});
  });
  audio.addEventListener("play", sync);
  audio.addEventListener("pause", sync);
  audio.addEventListener("timeupdate", () => {
    const percent = (100 * audio.currentTime) / (audio.duration || 1);
    bar.style.width = `${percent}%`;
    track.setAttribute("aria-valuenow", String(Math.round(percent)));
    time.textContent = clock(audio.currentTime);
  });
  track.addEventListener("keydown", (e) => {
    const step = { ArrowRight: 5, ArrowLeft: -5 }[e.key];
    if (!step || !audio.duration) return;
    e.preventDefault();
    e.stopPropagation();
    audio.currentTime = Math.min(audio.duration, Math.max(0, audio.currentTime + step));
  });
  audio.addEventListener("error", () => { wrap.classList.add("failed"); time.textContent = "No disponible"; }, { once: true });
  track.addEventListener("click", (e) => {
    e.stopPropagation();
    const rect = track.getBoundingClientRect();
    if (audio.duration) audio.currentTime = audio.duration * Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width));
  });
  return wrap;
}

function youtubeNode(item) {
  if (!/^[\w-]{11}$/.test(item.id)) return null;
  const wrap = h("div", { class: "media youtube" });
  const facade = () => {
    const button = h("button", { class: "yt-facade", "aria-label": "Reproducir vídeo de YouTube" },
      img(`https://i.ytimg.com/vi/${item.id}/hqdefault.jpg`), h("span", { class: "yt-play" }, icon("play")), h("span", { class: "yt-tag", text: "YouTube" }));
    button.addEventListener("click", (e) => {
      e.stopPropagation();
      wrap.replaceChildren(h("iframe", { src: `https://www.youtube-nocookie.com/embed/${item.id}?autoplay=1&playsinline=1&rel=0`, allow: "autoplay; encrypted-media; picture-in-picture; fullscreen", allowfullscreen: true, title: "YouTube", referrerpolicy: "strict-origin-when-cross-origin" }));
    });
    wrap.replaceChildren(button);
  };
  wrap.reset = facade;  // Al salir del reel se vuelve a la portada (y el vídeo se para).
  facade();
  return wrap;
}

function linkNode(item) {
  const url = safeUrl(item.url);
  if (!url) return null;
  const preview = img(item.image);
  if (preview) preview.addEventListener("error", () => preview.remove(), { once: true });
  return h("a", { class: "linkcard", href: url, target: "_blank", rel: "noopener noreferrer nofollow" },
    preview ? h("div", { class: "l-img" }, preview) : null,
    h("div", { class: "l-body" },
      h("div", { class: "l-host" }, icon("external"), new URL(url).hostname.replace(/^www\./, "")),
      item.title ? h("div", { class: "l-title", text: item.title }) : null,
      item.text ? h("div", { class: "l-text", text: item.text }) : null));
}

function fileNode(item) {
  const url = safeUrl(item.url);
  if (!url) return null;
  const name = item.name || "archivo";
  const ext = name.includes(".") ? name.split(".").pop().toUpperCase().slice(0, 5) : "";
  return h("a", { class: "filecard", href: url, target: "_blank", rel: "noopener noreferrer nofollow", download: name },
    h("div", { class: "f-ico" }, icon("file"), ext ? h("span", { text: ext }) : null),
    h("div", { class: "f-body" }, h("div", { class: "f-name", text: name })),
    icon("download"));
}

function mediaNode(item, onFail, title) {
  if (!safeUrl(item.url) && item.type !== "youtube") return null;
  if (item.type === "image") return imageNode(item, onFail);
  if (item.type === "video") return videoNode(item, onFail);
  if (item.type === "audio") return audioNode(item, title);
  if (item.type === "youtube") return youtubeNode(item);
  if (item.type === "link") return linkNode(item);
  if (item.type === "file") return fileNode(item);
  return null;
}

/* ---------- escenario: lo que ocupa el reel */

function textCard(name, text, ctx) {
  const len = [...text].length;
  const size = len < 30 ? "s1" : len < 90 ? "s2" : len < 260 ? "s3" : len < 700 ? "s4" : "s5";
  return h("div", { class: "textcard " + size, style: { background: glow(name), color: tint(name) } },
    h("div", { class: "tc-inner" }, md(text || "…", ctx)));
}

function carousel(items, onFail) {
  const track = h("div", { class: "c-track" });
  const dots = h("div", { class: "c-dots" });
  const counter = h("div", { class: "c-count" });
  const slides = [];
  for (const item of items) {
    const node = mediaNode(item, onFail);
    if (!node) continue;
    slides.push(h("div", { class: "c-slide" }, node));
  }
  track.append(...slides);
  slides.forEach(() => dots.append(h("i")));
  const el = h("div", { class: "carousel" }, track, counter, dots);
  let index = 0;
  const sync = () => {
    index = Math.round(track.scrollLeft / Math.max(1, track.clientWidth));
    [...dots.children].forEach((dot, i) => dot.classList.toggle("on", i === index));
    counter.textContent = `${index + 1}/${track.children.length}`;
    el.dispatchEvent(new CustomEvent("slide", { detail: index }));
  };
  track.addEventListener("scroll", debounce(sync, 60), { passive: true });
  const go = (step) => track.scrollTo({ left: (index + step) * track.clientWidth, behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
  const prev = h("button", { class: "c-nav prev", "aria-label": "Anterior", onclick: (e) => { e.stopPropagation(); go(-1); } }, icon("back"));
  const next = h("button", { class: "c-nav next", "aria-label": "Siguiente", onclick: (e) => { e.stopPropagation(); go(1); } }, icon("next"));
  el.append(prev, next);
  el.current = () => track.children[index];
  el.step = go;
  requestAnimationFrame(sync);
  return el;
}

/* Construye el escenario de un tag ya ejecutado. «onDead» avisa de que nada carga; «thumb»
   (la miniatura del tag) hace de portada de un vídeo que no trae la suya. */
function buildStage(name, data, onDead, thumb) {
  const ctx = { mentions: data.mentions || {} };
  const media = (data.media || []).filter((item) => item && item.type);
  const embeds = data.embeds || [];
  const text = (data.text || "").trim();
  const stage = h("div", { class: "stage" });
  const visual = media.every((item) => item.type === "image" || item.type === "video");
  let alive = media.length;
  const gone = (wrap, item) => {
    alive -= 1;
    const left = stage.querySelectorAll(".media, .linkcard, .filecard").length - 1;
    if (left <= 0 && !text && !embeds.length) { onDead && onDead(item); return; }
    const slide = wrap.closest(".c-slide");
    (slide || wrap).remove();
  };

  if (!media.length && !embeds.length) {
    stage.classList.add("full", "is-text");
    // Un tag que no dice nada hasta que le escribes algo ({args}) enseña su nombre.
    stage.append(textCard(name, text || (data.ask ? name : "…"), ctx));
    return { stage, caption: "" };
  }
  if (media.length === 1 && !embeds.length) {
    let item = media[0];
    if (item.type === "video" && !item.poster && !item.spoiler && thumb) item = { ...item, poster: thumb };
    if (item.type === "image" || item.type === "video") {
      stage.classList.add("full", "is-" + item.type);
      stage.append(mediaNode(item, (wrap) => { alive = 0; onDead && onDead(item, wrap); }));
      return { stage, caption: text };
    }
    if (item.type === "audio") {
      stage.classList.add("full", "is-audio");
      stage.append(audioNode(item, name));
      return { stage, caption: text };
    }
    if (item.type === "youtube") {
      stage.classList.add("is-youtube");
      stage.append(youtubeNode(item));
      return { stage, caption: text };
    }
  }
  if (media.length > 1 && visual && !embeds.length) {
    stage.classList.add("full", "is-gallery");
    stage.append(carousel(media, gone));
    return { stage, caption: text };
  }
  // Mezcla (texto con enlaces, embeds, archivos…): una columna que se puede desplazar.
  const column = h("div", { class: "column" });
  if (text) column.append(h("div", { class: "bubble" }, md(text, ctx)));
  for (const item of media) { const node = mediaNode(item, gone, name); if (node) column.append(node); }
  for (const embed of embeds) column.append(embedEl(embed, ctx));
  stage.classList.add("is-mixed");
  stage.append(column);
  return { stage, caption: "" };
}

/* ---------- pedir el tag ejecutado */

async function fetchRender(tag, args = "") {
  const key = tag.id;
  const cacheable = !args && !tag.random;
  if (cacheable && state.renders.has(key)) return state.renders.get(key);
  let data = { failed: true };
  for (let attempt = 0; attempt < 3; attempt++) {
    try {
      data = await api(`/api/tags/${tag.id}/render${args ? `?args=${encodeURIComponent(args)}` : ""}`);
      if (!data.retry) break;
      data = { failed: true };
    } catch (error) {
      if (error.status === 404) { data = { skip: true }; break; }
      data = { failed: true, message: error.message };
    }
    await sleep(900 * (attempt + 1));
  }
  if (cacheable && !data.failed) {
    if (state.renders.size > 400) state.renders.clear();
    state.renders.set(key, data);
  }
  return data;
}

/* ---------- reel */

const totalReactions = (tag) => Object.values(tag.reactions || {}).reduce((a, b) => a + b, 0);

function railButton(iconName, label, count) {
  const n = h("span", { class: "n", text: count === undefined ? "" : short(count) });
  const button = h("button", { class: "act", "aria-label": label, title: label }, h("span", { class: "bubble-btn" }, icon(iconName)), n);
  button.count = (value) => { n.textContent = short(value); };
  return button;
}

function createReel(tag, feed) {
  const reel = { tag, data: tag.render || null, mounted: false, active: false, dead: false, args: "", next: false };
  delete tag.render;
  if (reel.data && !tag.random) state.renders.set(tag.id, reel.data);

  const backdrop = h("div", { class: "backdrop", style: tag.thumb ? { backgroundImage: cssUrl(tag.thumb) } : { background: glow(tag.name) } });
  const slot = h("div", { class: "slot" }, spinner());
  const flash = h("div", { class: "flash", "aria-hidden": "true" });
  const seekFill = h("div", { class: "seek-fill" });
  const seekTime = h("div", { class: "seek-time" });
  const seek = h("div", { class: "seek", hidden: true, role: "slider", "aria-label": "Posición del vídeo", tabindex: "0", "aria-valuemin": "0", "aria-valuemax": "100", "aria-valuenow": "0" }, h("div", { class: "seek-bar" }, seekFill), seekTime);

  /* acciones */
  const up = railButton("up", "Me gusta");
  up.classList.add("up");
  const down = railButton("down", "No me gusta");
  down.classList.add("down");
  const score = h("div", { class: "score", text: short(tag.score), "aria-label": "Puntos" });
  const comments = railButton("comment", "Comentarios", tag.comments);
  const react = railButton("smile", "Reaccionar", totalReactions(tag));
  const save = railButton("bookmark", "Guardar");
  const more = railButton("share", "Compartir");
  const chips = h("div", { class: "chips" });

  const drawChips = () => {
    const entries = Object.entries(tag.reactions || {}).filter(([, n]) => n > 0).sort((a, b) => b[1] - a[1]).slice(0, 4);
    chips.replaceChildren(...entries.map(([emoji, count]) =>
      h("button", { class: "rchip" + ((tag.reacted || []).includes(emoji) ? " on" : ""), "aria-label": `Reacción ${emoji}`, onclick: (e) => { e.stopPropagation(); toggleReaction(emoji); } }, emoji, h("b", { text: short(count) }))));
  };
  const draw = () => {
    up.classList.toggle("on", tag.vote === 1);
    down.classList.toggle("on", tag.vote === -1);
    score.textContent = short(tag.score);
    score.classList.toggle("pos", tag.score > 0);
    score.classList.toggle("neg", tag.score < 0);
    react.count(totalReactions(tag));
    react.classList.toggle("on", (tag.reacted || []).length > 0);
    comments.count(tag.comments);
    save.classList.toggle("on", !!tag.saved);
    drawChips();
  };
  // Los cambios de un tag van de uno en uno: dos toques seguidos no se pisan al volver.
  let queue = Promise.resolve();
  const inOrder = (work) => { queue = queue.then(work, work); return queue; };
  const vote = (value) => inOrder(async () => {
    const before = { vote: tag.vote, score: tag.score };
    const next = tag.vote === value ? 0 : value;
    Object.assign(tag, { vote: next, score: tag.score - tag.vote + next });  // Al instante…
    draw();
    try { Object.assign(tag, await post(`/api/tags/${tag.id}/vote`, { value })); }  // …y lo que diga el servidor.
    catch (error) { Object.assign(tag, before); oops(error); }
    draw();
  });
  const toggleReaction = (emoji) => inOrder(async () => {
    try { Object.assign(tag, await post(`/api/tags/${tag.id}/react`, { emoji })); draw(); }
    catch (error) { oops(error); }
  });
  reel.like = () => { if (tag.vote !== 1) vote(1); };
  const stop = (fn) => (e) => { e.stopPropagation(); fn(e); };
  up.addEventListener("click", stop(() => { buzz(); vote(1); }));
  down.addEventListener("click", stop(() => vote(-1)));
  comments.addEventListener("click", stop(() => openComments(tag, draw)));
  react.addEventListener("click", stop(() => openReactions(react, tag, toggleReaction)));
  save.addEventListener("click", stop(() => openSave(tag, draw)));
  more.addEventListener("click", stop(() => openMore(tag, reel)));
  reel.openComments = () => openComments(tag, draw);
  reel.openSave = () => openSave(tag, draw);

  const owner = h("a", { class: "who", href: `/u/${tag.owner.id}`, "data-link": true, "aria-label": `Perfil de ${tag.owner.name}` }, avatar(tag.owner));
  const rail = h("div", { class: "rail" }, owner, h("div", { class: "votes" }, up, score, down), comments, react, save, more);

  /* pie: nombre, autor, texto, controles */
  const cap = h("div", { class: "cap", hidden: true });
  const tools = h("div", { class: "tools", hidden: true });
  const meta = h("div", { class: "meta" },
    h("h2", { class: "name", text: tag.name }),
    h("div", { class: "by" },
      h("a", { href: `/u/${tag.owner.id}`, "data-link": true, text: "@" + tag.owner.name }),
      h("span", { class: "dot", text: "·" }), h("span", { text: ago(tag.created) }),
      h("span", { class: "dot", text: "·" }), h("span", { text: plural(tag.uses, "uso", "usos") })),
    cap, tools, chips);

  const frame = h("div", { class: "frame" }, backdrop, slot, h("div", { class: "shade" }), meta, flash, seek);
  const box = h("div", { class: "reel-box" }, frame, rail);
  const el = h("section", { class: "reel", data: { id: tag.id }, "aria-label": `Tag ${tag.name}` }, box);
  reel.el = el;
  el.reel = reel;
  draw();

  /* vídeo actual: reproducir, pausar, barra de progreso */
  let video = null;
  let gallery = null;
  const showFlash = (name) => {
    flash.replaceChildren(icon(name));
    flash.classList.remove("go");
    void flash.offsetWidth;
    flash.classList.add("go");
  };
  const onTime = () => {
    if (!video || seek.classList.contains("dragging")) return;
    const percent = (100 * video.currentTime) / (video.duration || 1);
    seekFill.style.width = `${percent}%`;
    seek.setAttribute("aria-valuenow", String(Math.round(percent)));
    seek.setAttribute("aria-valuetext", `${clock(video.currentTime)} de ${clock(video.duration)}`);
  };
  let bound = null;  // Para soltar de golpe lo que este reel escucha de su vídeo.
  const bindVideo = (next, { autoplay = true } = {}) => {
    if (video === next) return;
    if (bound) bound.abort();
    if (video) video.pause();
    video = next;
    seek.hidden = !video;
    seekFill.style.width = "0%";
    frame.classList.remove("buffering");
    if (!video) return;
    bound = new AbortController();
    const signal = bound.signal;
    video.addEventListener("timeupdate", onTime, { signal });
    video.addEventListener("waiting", () => frame.classList.add("buffering"), { signal });
    for (const name of ["playing", "canplay", "pause"]) video.addEventListener(name, () => frame.classList.remove("buffering"), { signal });
    if (autoplay && reel.active) playVideo();
  };
  /* El vídeo de este reel pasa a ser el que tiene permiso para sonar (acaba de recibir el
     sonido desde un toque). Si otro reel se lo lleva, aquí queda una copia normal. */
  const claimVoice = () => {
    if (!video || state.voice === video) return;
    const mine = video;
    state.voice = mine;
    state.lend = () => {
      const copy = mine.cloneNode(false);
      copy.muted = true;
      mine.replaceWith(copy);
      if (video === mine) bindVideo(copy, { autoplay: false });
    };
  };
  /* En un navegador estricto, el vídeo con permiso se trae a este reel (con la dirección
     del suyo), y el propio espera fuera para volver cuando se lo lleven. */
  const adopt = () => {
    const voice = state.voice;
    if (!voice || !video || voice === video) return false;
    const own = video;
    const wrap = own.parentNode;
    if (!wrap) return false;
    if (state.lend) state.lend();
    own.pause();
    voice.pause();
    voice.src = own.currentSrc || own.src;
    if (own.poster) voice.poster = own.poster; else voice.removeAttribute("poster");
    voice.loop = true;
    own.replaceWith(voice);
    wrap.classList.add("loaded");
    bindVideo(voice, { autoplay: false });
    state.lend = () => {
      voice.replaceWith(own);
      if (video === voice) bindVideo(own, { autoplay: false });
    };
    // Si el vídeo no carga, el propio vuelve a su sitio y avisa como siempre.
    voice.addEventListener("error", () => {
      if (video !== voice) return;
      state.lend();
      state.lend = null;
      own.dispatchEvent(new Event("error"));
    }, { signal: bound.signal, once: true });
    return true;
  };
  const start = (retry) => {
    const playing = video;
    playing.muted = state.muted;
    playing.play().catch((error) => {
      // Solo cuenta que el navegador prohíba el sonido (un play() interrumpido al pasar de
      // reel no lo es). El sonido sigue elegido: se prueba con el vídeo que ya tiene
      // permiso y, si no hay, este empieza en silencio hasta el siguiente toque.
      if (error.name !== "NotAllowedError" || playing.muted || playing !== video) return;
      if (!state.strict) { state.strict = true; prefs.write("strict", true); }
      if (retry && adopt()) { start(false); return; }
      playing.muted = true;
      playing.play().catch(() => {});
      feed.soundBlocked();
    });
  };
  const playVideo = () => {
    if (!video) return;
    if (!state.muted && state.strict) adopt();
    feed.soundTip();
    start(true);
  };
  reel.setMuted = (muted) => {
    for (const media of el.querySelectorAll("video, audio")) media.muted = muted;
    if (!muted && reel.active) claimVoice();
  };
  // Devuelve el sonido al vídeo que tuvo que empezar en silencio (desde un toque).
  reel.unblock = () => {
    if (!video || state.muted) return;
    video.muted = false;
    claimVoice();
    if (video.paused) video.play().catch(() => {});
  };
  el.addEventListener("wantsound", () => feed.unmute());
  reel.togglePlay = () => {
    if (!video) return false;
    if (video.paused) { playVideo(); showFlash("play"); } else { video.pause(); showFlash("pause"); }
    return true;
  };
  const seekTo = (clientX) => {
    const rect = seek.getBoundingClientRect();
    const ratio = Math.min(1, Math.max(0, (clientX - rect.left) / rect.width));
    seekFill.style.width = `${ratio * 100}%`;
    if (video && video.duration) {
      video.currentTime = ratio * video.duration;
      seekTime.textContent = `${clock(video.currentTime)} / ${clock(video.duration)}`;
    }
  };
  seek.addEventListener("pointerdown", (e) => {
    e.stopPropagation();
    seek.setPointerCapture(e.pointerId);
    seek.classList.add("dragging");
    seekTo(e.clientX);
  });
  seek.addEventListener("pointermove", (e) => { if (seek.classList.contains("dragging")) seekTo(e.clientX); });
  const endSeek = () => seek.classList.remove("dragging");
  seek.addEventListener("pointerup", endSeek);
  seek.addEventListener("pointercancel", endSeek);
  seek.addEventListener("click", (e) => e.stopPropagation());
  seek.addEventListener("keydown", (e) => {
    const step = { ArrowRight: 5, ArrowLeft: -5 }[e.key];
    if (!step || !video || !video.duration) return;
    e.preventDefault();
    e.stopPropagation();
    video.currentTime = Math.min(video.duration, Math.max(0, video.currentTime + step));
  });

  /* montar y desmontar el contenido */
  const tombstone = (title, detail, retry) => {
    bindVideo(null);
    slot.replaceChildren(h("div", { class: "tomb" }, icon("alert"), h("b", { text: title }), detail ? h("span", { text: detail }) : null,
      retry ? h("button", { class: "btn", text: "Reintentar", onclick: stop(retry) }) : null));
  };
  const onDead = async (item, wrap) => {
    // Nada carga: el servidor lo comprueba y, si es verdad, lo quita para todo el mundo.
    let broken = false;
    try { broken = (await post(`/api/tags/${tag.id}/broken`)).broken; } catch { /* se decide aquí */ }
    state.renders.delete(tag.id);
    if (broken) {
      reel.dead = true;
      if (reel.active) tombstone("Este tag ya no funciona");
      else feed.drop(reel);
      return;
    }
    const reload = () => { reel.data = null; reel.mounted = false; reel.mount(); };
    if (item && item.type === "video" && wrap) {
      // El archivo existe. Si el navegador no entiende su formato (código 4) se dice; si fue
      // la red, basta con reintentar.
      const code = wrap.querySelector("video") && wrap.querySelector("video").error ? wrap.querySelector("video").error.code : 0;
      bindVideo(null);
      const url = safeUrl(item.url);
      const unsupported = code === 4 || code === 3;
      wrap.replaceChildren(h("div", { class: "tomb" }, icon("video"), h("b", { text: unsupported ? "Tu navegador no reproduce este vídeo" : "El vídeo no cargó" }),
        h("div", { class: "tomb-actions" }, h("button", { class: "btn", text: "Reintentar", onclick: stop(reload) }),
          url ? h("a", { class: "btn", href: url, target: "_blank", rel: "noopener noreferrer", text: "Abrir el vídeo" }) : null)));
      return;
    }
    tombstone("No se pudo cargar", null, reload);
  };
  /* El reel siguiente carga su vídeo entero por adelantado (salvo con ahorro de datos): al
     llegar a él empieza sin esperar. */
  const warm = () => {
    if (!reel.next || state.saver) return;
    for (const media of slot.querySelectorAll("video")) media.preload = "auto";
  };
  reel.prepare = (next) => { reel.next = next; warm(); };
  const build = () => {
    const data = reel.data;
    const { stage, caption } = buildStage(tag.name, data, onDead, tag.thumb);
    slot.replaceChildren(stage);
    frame.dataset.kind = [...stage.classList].find((c) => c.startsWith("is-")) || "";
    cap.hidden = !caption;
    if (caption) {
      cap.replaceChildren(md(caption, { mentions: data.mentions || {} }));
      cap.classList.remove("open");
      requestAnimationFrame(() => cap.classList.toggle("long", cap.scrollHeight > cap.clientHeight + 4));
    }
    gallery = stage.querySelector(".carousel");
    if (gallery) {
      gallery.addEventListener("slide", () => bindVideo(gallery.current() ? gallery.current().querySelector("video") : null));
      bindVideo(gallery.current() ? gallery.current().querySelector("video") : stage.querySelector("video"));
    } else bindVideo(stage.querySelector("video"));
    warm();
  };
  cap.addEventListener("click", (e) => { if (e.target.closest("a")) return; e.stopPropagation(); cap.classList.toggle("open"); });

  /* «otra vez» y texto para los tags que cambian o que usan lo que escribes */
  const rerun = async () => {
    tools.classList.add("busy");
    const data = await fetchRender(tag, reel.args);
    tools.classList.remove("busy");
    if (data.error) { toast(data.error, { error: true }); return; }
    if (data.skip || data.failed) { toast("No se pudo ejecutar. Prueba otra vez.", { error: true }); return; }
    reel.data = data;
    build();
    if (reel.active) playVideo();
  };
  if (tag.random || tag.args) {
    tools.hidden = false;
    if (tag.args) {
      const input = h("input", { class: "args", placeholder: "Escribe algo…", maxlength: "300", "aria-label": "Texto para el tag", enterkeyhint: "go" });
      const form = h("form", { class: "args-form" }, input, h("button", { class: "icon-btn", "aria-label": "Probar" }, icon("send")));
      form.addEventListener("submit", (e) => { e.preventDefault(); reel.args = input.value.trim(); input.blur(); rerun(); });
      form.addEventListener("click", (e) => e.stopPropagation());
      tools.append(form);
    }
    if (tag.random) tools.append(h("button", { class: "pill", onclick: stop(rerun) }, icon("dice"), "Otra vez"));
  }

  reel.mount = async () => {
    if (reel.mounted || reel.dead) return;
    reel.mounted = true;
    if (!reel.data) {
      slot.replaceChildren(spinner());
      const data = await fetchRender(tag);
      if (!reel.mounted) return;
      if (data.skip) { reel.dead = true; reel.active ? tombstone("Este tag ya no está disponible") : feed.drop(reel); return; }
      if (data.failed || data.error) {
        tombstone("No se pudo cargar", null, () => { reel.mounted = false; reel.mount(); });
        return;
      }
      reel.data = data;
    }
    build();
    if (reel.active) playVideo();
  };
  reel.unmount = () => {
    if (!reel.mounted || reel.active) return;
    bindVideo(null);
    slot.replaceChildren();
    reel.mounted = false;
    if (tag.random) reel.data = null;
  };
  let viewTimer;
  reel.activate = () => {
    reel.active = true;
    el.classList.add("active");
    reel.mount().then(() => { if (reel.active) playVideo(); });
    if (!state.viewed.has(tag.id)) {
      viewTimer = setTimeout(() => {
        if (!reel.active || reel.dead) return;
        state.viewed.add(tag.id);
        post(`/api/tags/${tag.id}/view`).then((r) => { tag.views = r.views; }).catch(() => {});
      }, 1500);
    }
  };
  reel.deactivate = () => {
    reel.active = false;
    el.classList.remove("active", "clean");
    clearTimeout(viewTimer);
    for (const media of el.querySelectorAll("video, audio")) media.pause();
    for (const yt of el.querySelectorAll(".youtube")) if (yt.reset && yt.querySelector("iframe")) yt.reset();
    closeReactions();
  };

  /* toques: uno = pausa (o vista limpia en una imagen); dos = me gusta */
  let lastTap = 0;
  frame.addEventListener("click", (event) => {
    if (event.target.closest("a, button, input, textarea, iframe, .rail, .cap, .spoiler, .seek, .audio, .embed, .column .media, .tomb, .tools")) return;
    const now = Date.now();
    if (now - lastTap < 280) {
      lastTap = 0;
      reel.like();
      buzz();
      const rect = frame.getBoundingClientRect();
      const burst = h("div", { class: "burst", style: { left: `${event.clientX - rect.left}px`, top: `${event.clientY - rect.top}px` } }, icon("up"));
      frame.append(burst);
      setTimeout(() => burst.remove(), 800);
      return;
    }
    lastTap = now;
    setTimeout(() => {
      if (lastTap !== now) return;
      if (!reel.togglePlay() && frame.dataset.kind !== "is-mixed") el.classList.toggle("clean");
    }, 290);
  });
  return reel;
}

/* ---------- feed */

const FEED_TABS = [["random", "Para ti"], ["following", "Siguiendo"], ["trending", "Tendencias"], ["top", "Top"], ["new", "Nuevos"]];

/* El primer lote del feed de la portada, pedido al arrancar a la vez que /api/me. */
function prefetchFeed(mode) {
  const seed = Math.floor(Math.random() * 2 ** 31);
  const request = api(`/api/feed?${new URLSearchParams({ mode, offset: 0, seed, render: 1 })}`);
  request.catch(() => {});  // Sin sesión falla: entonces no se usa.
  state.early = { mode, seed, request, at: Date.now() };
}

function feedView({ mode = "random", params = {}, first = null, title = null, start = 0 }) {
  // Si el arranque ya pidió este mismo feed, se usa esa petición (y su baraja).
  const early = state.early && state.early.mode === mode && !first && !start && !Object.keys(params).length
    && Date.now() - state.early.at < 30000 ? state.early : null;
  if (early) state.early = null;
  let pending = early ? early.request : null;
  const seed = early ? early.seed : Math.floor(Math.random() * 2 ** 31);
  const scroller = h("div", { class: "feed", tabindex: "-1" });
  const end = h("div", { class: "end" }, spinner());
  scroller.append(end);
  const reels = [];
  const seen = new Set();
  let offset = start;
  let done = false;
  let loading = null;
  let active = null;
  let shown = false;
  let destroyed = false;

  const tabs = title
    ? h("div", { class: "feed-title" }, h("span", { text: title }))
    : h("nav", { class: "feed-tabs", "aria-label": "Feeds" }, FEED_TABS.map(([key, label]) =>
      h("a", { href: key === "random" ? "/" : `/?modo=${key}`, "data-link": true, class: key === mode ? "on" : null, "aria-current": key === mode ? "page" : null, text: label })));
  const back = title ? h("button", { class: "round back", "aria-label": "Volver", onclick: () => goBack() }, icon("back")) : null;
  const mute = h("button", { class: "round mute", "aria-label": "Sonido" });
  let blocked = false;  // El navegador calló un vídeo aunque el sonido está elegido.
  const drawMute = () => {
    const silent = state.muted || blocked;
    mute.replaceChildren(icon(silent ? "mute" : "volume"));
    mute.setAttribute("aria-label", silent ? "Activar sonido" : "Silenciar");
    mute.setAttribute("aria-pressed", String(!silent));
  };
  let tipped = prefs.read("soundHint", false);
  const soundTip = () => {
    // La primera vez que un vídeo empieza en silencio, el botón del sonido late un momento.
    if (tipped || !state.muted) return;
    tipped = true;
    mute.classList.add("pulse");
    setTimeout(() => mute.classList.remove("pulse"), 4500);
  };
  const setMuted = (muted) => {
    blocked = false;
    state.muted = muted;
    prefs.write("muted", muted);
    prefs.write("soundHint", true);
    tipped = true;
    mute.classList.remove("pulse");
    drawMute();
    if (active) active.setMuted(muted);
  };
  mute.addEventListener("click", () => setMuted(blocked ? false : !state.muted));
  // Cualquier toque o tecla devuelve el sonido que el navegador bloqueó.
  const gesture = (event) => {
    if (state.muted || !shown || !blocked || (event.target.closest && event.target.closest(".mute"))) return;
    blocked = false;
    drawMute();
    if (active) active.unblock();
  };
  const GESTURES = ["pointerup", "touchend", "click", "keydown"];
  drawMute();
  const stepper = h("div", { class: "stepper" },
    h("button", { class: "round", "aria-label": "Anterior", onclick: () => step(-1) }, icon("chevronUp")),
    h("button", { class: "round", "aria-label": "Siguiente", onclick: () => step(1) }, icon("chevronDown")));
  const el = h("div", { class: "feed-wrap" }, h("div", { class: "feed-top" }, back, tabs, mute), scroller, stepper);

  const feed = {
    drop(reel) {
      const index = reels.indexOf(reel);
      if (index < 0) return;
      reels.splice(index, 1);
      observer.unobserve(reel.el);
      reel.el.remove();
      if (reels.length < 4) more();
      if (done && !reels.length) finish();
    },
    soundBlocked() { blocked = true; drawMute(); },
    unmute() { if (state.muted) setMuted(false); },
    soundTip,
  };

  const finish = () => {
    done = true;
    end.classList.add("done");
    if (reels.length) {
      end.replaceChildren(h("div", { class: "end-card" }, icon("sparkles"), h("b", { text: "Fin" }),
        mode === "random" ? h("button", { class: "btn primary", text: "Barajar otra vez", onclick: () => route({ fresh: true }) }) : null));
      return;
    }
    const empties = {
      following: ["users", "Aún no sigues a nadie", ["Ver creadores", "/explorar?tab=creators"]],
      liked: ["up", "Aún no has votado nada", ["Ver reels", "/"]],
      collection: ["bookmark", "Colección vacía", ["Ver reels", "/"]],
      trending: ["flame", "Sin actividad esta semana", ["Ver reels", "/"]],
    };
    const [ico, head, link] = empties[mode] || ["reels", "Aún no hay tags", ["Crear uno", "/nuevo"]];
    end.replaceChildren(empty(ico, head, h("a", { class: "btn primary", href: link[1], "data-link": true, text: link[0] })));
  };

  const add = (tag) => {
    if (seen.has(tag.id)) return;
    seen.add(tag.id);
    const reel = createReel(tag, feed);
    reels.push(reel);
    scroller.insertBefore(reel.el, end);
    observer.observe(reel.el);
  };

  const more = () => {
    if (destroyed || done || loading) return loading;
    const query = new URLSearchParams({ mode, offset, seed, render: 1, ...params });
    const request = pending || api(`/api/feed?${query}`);
    pending = null;
    loading = request.then((data) => {
      if (destroyed) return;
      data.items.forEach(add);
      if (data.next === null) finish();
      else {
        offset = data.next;
        if (reels.length < 3) setTimeout(more);
      }
      if (!active && reels.length && shown) setActive(reels[0]);
    }).catch((error) => {
      if (destroyed) return;
      end.replaceChildren(empty("alert", error.message, h("button", { class: "btn", text: "Reintentar", onclick: () => { end.replaceChildren(spinner()); more(); } })));
    }).finally(() => { loading = null; });
    return loading;
  };

  const setActive = (reel) => {
    if (destroyed || active === reel) return;
    if (active) active.deactivate();
    active = reel;
    if (shown) reel.activate();
    const index = reels.indexOf(reel);
    reels.forEach((other, i) => {
      const distance = i - index;
      other.prepare(distance === 1);
      if (distance >= -1 && distance <= 2) other.mount();
      else if (Math.abs(distance) > 4) other.unmount();  // Los lejanos sueltan su vídeo.
    });
    if (index >= reels.length - 5) more();
  };

  const observer = new IntersectionObserver((entries) => {
    for (const entry of entries) {
      if (entry.isIntersecting && entry.intersectionRatio >= 0.55 && entry.target.reel) setActive(entry.target.reel);
    }
  }, { root: scroller, threshold: [0.55] });
  const endObserver = new IntersectionObserver((e) => { if (e[0].isIntersecting) more(); }, { root: scroller, rootMargin: "200% 0px" });
  endObserver.observe(end);
  // Al llegar a la tarjeta del final, el último reel deja de sonar.
  const finalObserver = new IntersectionObserver((e) => {
    if (e[0].isIntersecting && e[0].intersectionRatio >= 0.55 && active) { active.deactivate(); active = null; }
  }, { root: scroller, threshold: [0.55] });
  finalObserver.observe(end);

  const calm = matchMedia("(prefers-reduced-motion: reduce)");
  const step = (direction) => scroller.scrollBy({ top: direction * scroller.clientHeight, behavior: calm.matches ? "auto" : "smooth" });
  const keys = (event) => {
    if (event.target.closest("input, textarea, select") || layer.stack.length || event.ctrlKey || event.metaKey || event.altKey) return;
    const key = event.key.length === 1 ? event.key.toLowerCase() : event.key;
    const move = { ArrowDown: 1, j: 1, PageDown: 1, ArrowUp: -1, k: -1, PageUp: -1 }[key];
    if (move) { event.preventDefault(); step(move); return; }
    if (!active) return;
    // Un botón o enlace con el foco se queda con su Espacio y su Intro.
    if ((key === " " || key === "Enter") && event.target.closest("button, a, [role='button'], [role='slider'], summary")) return;
    if (key === " ") { event.preventDefault(); active.togglePlay(); }
    else if (key === "l") active.like();
    else if (key === "m") setMuted(!state.muted);
    else if (key === "c") active.openComments();
    else if (key === "g") active.openSave();
    else if (key === "ArrowRight" || key === "ArrowLeft") {
      const gallery = active.el.querySelector(".carousel");
      if (gallery) { event.preventDefault(); gallery.step(key === "ArrowRight" ? 1 : -1); }
    }
  };
  const visibility = () => {
    if (!active) return;
    if (document.hidden) active.deactivate(); else if (shown) active.activate();
  };

  let scrollTop = 0;
  return {
    el,
    kind: "feed",
    show() {
      shown = true;
      document.addEventListener("keydown", keys);
      document.addEventListener("visibilitychange", visibility);
      for (const name of GESTURES) document.addEventListener(name, gesture, true);
      scroller.scrollTop = scrollTop;
      drawMute();
      const on = tabs.querySelector(".on");
      if (on && on.scrollIntoView) on.scrollIntoView({ block: "nearest", inline: "center" });
      // Después de montar el feed: un IntersectionObserver no avisa de elementos aún sueltos.
      requestAnimationFrame(() => {
        if (!shown || destroyed) return;
        if (!reels.length && !done) { if (first) add(first); more(); }
        if (active) { active.setMuted(state.muted); active.activate(); }
        else if (reels.length) setActive(reels[0]);
      });
    },
    hide() {
      shown = false;
      scrollTop = scroller.scrollTop;
      document.removeEventListener("keydown", keys);
      document.removeEventListener("visibilitychange", visibility);
      for (const name of GESTURES) document.removeEventListener(name, gesture, true);
      if (active) active.deactivate();
    },
    destroy() {
      if (shown) this.hide();
      destroyed = true;
      observer.disconnect();
      endObserver.disconnect();
      finalObserver.disconnect();
      for (const reel of reels) { reel.active = false; reel.unmount(); }
    },
  };
}

/* ---------- reacciones (burbuja junto al botón) */

let reactionPop = null;
function closeReactions() {
  if (reactionPop) { reactionPop.remove(); reactionPop = null; document.removeEventListener("click", closeReactions); }
}

function openReactions(anchor, tag, toggle) {
  if (reactionPop) { closeReactions(); return; }
  const pop = h("div", { class: "react-pop", role: "menu", "aria-label": "Reacciones" });
  const draw = () => pop.replaceChildren(...state.info.reactions.map((emoji) =>
    h("button", { class: (tag.reacted || []).includes(emoji) ? "on" : null, role: "menuitem", "aria-label": emoji, onclick: async (e) => { e.stopPropagation(); buzz(); await toggle(emoji); if (reactionPop === pop) draw(); } },
      h("span", { class: "e", text: emoji }), h("span", { class: "c", text: (tag.reactions || {})[emoji] ? short(tag.reactions[emoji]) : "" }))));
  draw();
  anchor.closest(".reel-box").append(pop);
  const box = anchor.closest(".reel-box").getBoundingClientRect();
  const at = anchor.getBoundingClientRect();
  pop.style.top = `${Math.max(8, at.top - box.top + at.height / 2 - 28)}px`;
  reactionPop = pop;
  setTimeout(() => document.addEventListener("click", closeReactions), 0);
}

/* ---------- guardar en colecciones */

async function openSave(tag, onChange) {
  const list = h("div", { class: "menu" }, spinner());
  const input = h("input", { class: "field", placeholder: "Nueva colección…", maxlength: "60", "aria-label": "Nombre de la colección" });
  const form = h("form", { class: "inline-form" }, input, h("button", { class: "btn primary", type: "submit", text: "Crear" }));
  openSheet("Guardar en…", [list, form], { cls: "compact" });
  const sync = (items) => { tag.saved = items.some((c) => c.has); onChange && onChange(); };
  const draw = (items) => list.replaceChildren(...(items.length ? items.map((c) => {
    const button = h("button", { class: "menu-item check" + (c.has ? " on" : ""), role: "checkbox", "aria-checked": String(!!c.has) },
      h("span", { class: "box" }, c.has ? icon("check") : null), h("span", { class: "grow", text: c.name }), h("span", { class: "muted small", text: fmt(c.size) }));
    button.addEventListener("click", async () => {
      try {
        const r = await post(`/api/collections/${c.id}/items`, { tag: tag.id });
        c.has = r.has;
        c.size += r.has ? 1 : -1;
        draw(items);
        sync(items);
        toast(r.has ? `Guardado en ${c.name}` : `Quitado de ${c.name}`);
      } catch (error) { oops(error); }
    });
    return button;
  }) : [h("p", { class: "sheet-text muted", text: "Sin colecciones todavía." })]));
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    try {
      const c = await post("/api/collections", { name: input.value || "Favoritos", tag: tag.id });
      tag.saved = true;
      onChange && onChange();
      toast(`Guardado en ${c.name}`, { action: { label: "Ver", run: () => navigate(`/c/${c.id}`) } });
      closeSheet();
    } catch (error) { oops(error); }
  });
  try {
    const items = (await api(`/api/collections?tag=${tag.id}`)).items;
    if (!items.length) input.value = "Favoritos";
    draw(items);
  } catch (error) { list.replaceChildren(h("p", { class: "sheet-text muted", text: error.message })); }
}

/* ---------- compartir, código, editar… */

function tagLink(tag) { return `${location.origin}/t/${encodeURIComponent(tag.name)}`; }

function openMore(tag, reel) {
  const link = tagLink(tag);
  const command = `${state.info.prefix}t ${tag.name}`;
  const go = (path) => () => { closeSheet(); navigate(path); };
  const head = h("div", { class: "sheet-head" }, avatar(tag.owner),
    h("div", { class: "grow" }, h("b", { text: tag.name }),
      h("div", { class: "muted small", text: `@${tag.owner.name} · ${plural(tag.uses, "uso", "usos")} · ${plural(tag.views, "vista", "vistas")} · ${ago(tag.created)}` })));
  openSheet("Compartir", [head, h("div", { class: "menu" },
    navigator.share ? menuItem("share", "Compartir…", () => { navigator.share({ title: tag.name, text: `${tag.name} en mika.onl`, url: link }).catch(() => {}); closeSheet(); }) : null,
    menuItem("link", "Copiar enlace", () => { copy(link, "Enlace copiado"); closeSheet(); }),
    menuItem("copy", "Copiar comando", () => { copy(command, "Comando copiado"); closeSheet(); }, { detail: command.length > 26 ? null : command }),
    menuItem("code", "Ver código", () => { closeSheet(); openSource(tag); }),
    menuItem("remix", "Remix", go(`/nuevo?remix=${tag.id}`)),
    tag.editable ? menuItem("edit", "Editar", go(`/editar/${tag.id}`)) : null,
    menuItem("user", `Perfil de ${tag.owner.name}`, go(`/u/${tag.owner.id}`)),
    reel ? menuItem("alert", "No carga", async () => {
      closeSheet();
      try {
        const r = await post(`/api/tags/${tag.id}/broken`);
        toast(r.broken ? "Estaba roto: ya no saldrá" : "Sus archivos existen");
      } catch (error) { oops(error); }
    }) : null)], { cls: "compact" });
}

async function openSource(tag) {
  const pre = h("pre", { class: "source" }, spinner());
  const copyBtn = h("button", { class: "btn", disabled: true }, icon("copy"), "Copiar");
  openSheet(`Código · ${tag.name}`, [pre, h("div", { class: "sheet-actions" }, copyBtn,
    h("button", { class: "btn primary", onclick: () => { closeSheet(); navigate(`/nuevo?remix=${tag.id}`); } }, icon("remix"), "Remix"))]);
  try {
    const source = await api(`/api/tags/${tag.id}/source`);
    pre.replaceChildren(h("code", { text: source.content }));
    copyBtn.disabled = false;
    copyBtn.addEventListener("click", () => copy(source.content, "Código copiado"));
  } catch (error) { pre.replaceChildren(error.message); }
}

/* ---------- comentarios */

function commentEl(item, manager, onDelete, onReply) {
  const del = (item.mine || manager) && !item.pending ? h("button", { class: "c-del", "aria-label": "Borrar comentario", onclick: onDelete }, icon("trash")) : null;
  const reply = !item.mine && !item.pending ? h("button", { class: "c-reply", text: "Responder", onclick: onReply }) : null;
  return h("div", { class: "comment" + (item.pending ? " pending" : "") },
    h("a", { href: `/u/${item.author.id}`, "data-link": true }, avatar(item.author)),
    h("div", { class: "grow" },
      h("div", { class: "c-head" }, h("a", { href: `/u/${item.author.id}`, "data-link": true, text: item.author.name }), h("span", { text: ago(item.created) }), reply),
      h("div", { class: "c-body md" }, inline(item.content, { mentions: item.mentions || {} }))), del);
}

async function openComments(tag, onChange) {
  const items = h("div", { class: "items" }, spinner());
  const input = h("textarea", { placeholder: "Comenta… @ para mencionar", maxlength: "500", rows: "1", "aria-label": "Comentario", enterkeyhint: "send", autocomplete: "off" });
  const counter = h("span", { class: "counter", hidden: true });
  const send = h("button", { type: "submit", class: "send", "aria-label": "Enviar", disabled: true }, icon("send"));
  const suggest = h("div", { class: "suggest", role: "listbox", "aria-label": "Mencionar a…", hidden: true });
  const form = h("form", { class: "comment-form" }, suggest, avatar(state.me), h("div", { class: "grow wrap" }, input, counter), send);
  const panel = openSheet("Comentarios", [items, form], { cls: "comments" });
  const heading = panel.querySelector("header h2");
  let list = [];
  let manager = false;

  /* menciones: lo que se ve es «@Nombre»; al enviar se convierte en <@id>, como en Discord */
  const picked = new Map();  // nombre → IDs elegidos con ese nombre, en orden (puede repetirse)
  let options = [];
  let chosen = 0;
  let ticket = 0;
  const token = () => /(?:^|\s)@([^\s@]{0,32})$/.exec(input.value.slice(0, input.selectionStart));
  const closeSuggest = () => { suggest.hidden = true; options = []; delete input.dataset.trap; };
  const drawSuggest = () => {
    suggest.replaceChildren(...options.map((person, index) =>
      h("button", { type: "button", role: "option", class: index === chosen ? "on" : null, "aria-selected": String(index === chosen), onpointerdown: (e) => { e.preventDefault(); pick(person); } },
        avatar(person), h("span", { class: "grow" }, h("b", { text: person.name }), person.username ? h("span", { class: "muted small", text: " @" + person.username }) : null))));
    suggest.hidden = !options.length;
    if (options.length) input.dataset.trap = "1"; else delete input.dataset.trap;
  };
  const mention = (person, start, end) => {
    picked.set(person.name, [...(picked.get(person.name) || []), person.id]);
    const text = `@${person.name} `;
    input.value = input.value.slice(0, start) + text + input.value.slice(end);
    const caret = start + text.length;
    input.focus();
    input.setSelectionRange(caret, caret);
    grow();
  };
  const pick = (person) => {
    const found = token();
    const end = input.selectionStart;
    const start = found ? end - found[1].length - 1 : end;
    closeSuggest();
    mention(person, start, end);
  };
  const lookup = debounce(async () => {
    const found = token();
    if (!found) { closeSuggest(); return; }
    const mine = ++ticket;
    try {
      const data = await api(`/api/people?q=${encodeURIComponent(found[1])}`);
      if (mine !== ticket || !token()) return;
      options = data.items;
      chosen = 0;
      drawSuggest();
    } catch { closeSuggest(); }
  }, 140);
  const encode = (text) => {
    let out = text;
    const names = {};
    for (const [name, ids] of [...picked].sort((a, b) => b[0].length - a[0].length)) {
      // Cada «@Nombre» del texto es, por orden, una de las personas elegidas con ese nombre.
      let seen = 0;
      out = out.split("@" + name).reduce((text, piece) => {
        const id = ids[Math.min(seen++, ids.length - 1)];
        names[id] = name;
        return `${text}<@${id}>${piece}`;
      });
    }
    return { content: out, mentions: names };
  };

  let loaded = false;
  const render = () => {
    // El total es el del tag (la lista trae como mucho los 200 últimos).
    const count = Math.max(tag.comments, list.filter((c) => !c.pending).length);
    heading.textContent = count ? `Comentarios · ${fmt(count)}` : "Comentarios";
    items.replaceChildren(...(list.length ? list.map((item) => commentEl(item, manager, () => remove(item), () => {
      mention(item.author, 0, 0);
    })) : [empty("comment", "Sin comentarios")]));
    onChange && onChange();
  };
  const remove = async (item) => {
    if (!(await confirmSheet("¿Borrar el comentario?", item.content.replace(/<@!?(\d+)>/g, (m, id) => "@" + ((item.mentions || {})[id] || "usuario")).slice(0, 140), "Borrar", { danger: true }))) return;
    try {
      await api(`/api/comments/${item.id}`, { method: "DELETE" });
      list = list.filter((c) => c.id !== item.id);
      tag.comments = Math.max(0, tag.comments - 1);
      render();
    } catch (error) { oops(error); }
  };
  const grow = () => {
    input.style.height = "auto";
    input.style.height = `${Math.min(120, input.scrollHeight)}px`;
    const left = 500 - encode(input.value).content.length;
    counter.hidden = left > 80;
    counter.textContent = left;
    counter.classList.toggle("over", left < 0);
    send.disabled = !loaded || !input.value.trim() || left < 0;
  };
  input.addEventListener("input", () => { grow(); lookup(); });
  input.addEventListener("click", lookup);
  input.addEventListener("blur", () => setTimeout(closeSuggest, 120));
  input.addEventListener("keydown", (e) => {
    if (options.length) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        chosen = (chosen + (e.key === "ArrowDown" ? 1 : options.length - 1)) % options.length;
        drawSuggest();
        return;
      }
      if (e.key === "Enter" || e.key === "Tab") { e.preventDefault(); pick(options[chosen]); return; }
      if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeSuggest(); return; }
    }
    if (e.key === "Enter" && !e.shiftKey && state.desktop.matches) { e.preventDefault(); form.requestSubmit(); }
  });
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const visible = input.value.trim();
    if (!visible || !loaded) return;
    const { content, mentions } = encode(visible);
    const draft = { id: "draft", content, mentions, created: new Date().toISOString(), author: state.me, mine: true, pending: true };
    list.push(draft);  // Sale al instante; si falla, se quita y el texto vuelve a la caja.
    input.value = "";
    closeSuggest();
    grow();
    render();
    items.scrollTop = items.scrollHeight;
    try {
      const saved = await post(`/api/tags/${tag.id}/comments`, { content });
      list = list.map((c) => (c === draft ? saved : c));
      tag.comments += 1;
      if (!input.value) picked.clear();
    } catch (error) {
      list = list.filter((c) => c !== draft);
      // El texto vuelve a la caja, salvo que ya se esté escribiendo otro comentario.
      if (!input.value.trim()) { input.value = visible; grow(); oops(error); }
      else toast("No se envió el comentario", { error: true, action: { label: "Recuperar", run: () => { input.value = visible; grow(); input.focus(); } } });
    }
    render();
  });
  try {
    const data = await api(`/api/tags/${tag.id}/comments`);
    list = data.items;
    manager = data.manager;
    loaded = true;
    if (list.length < 200) tag.comments = list.length;
    grow();
    render();
    items.scrollTop = items.scrollHeight;
  } catch (error) { items.replaceChildren(empty("alert", error.message)); }
  if (state.desktop.matches) input.focus();
}
