// mika.onl como app: guarda la página para abrir al instante y sin conexión muestra lo último.
// La API y los archivos nunca se guardan (son personales o cambian). «__V__» es la huella de
// la versión: al cambiar cualquier archivo cambia este, y el navegador instala el nuevo.
const VERSION = "__V__";
const CACHE = "mika-" + VERSION;
const SHELL = ["/", ...["app.css", "core.js", "reels.js", "pages.js", "app.js"].map((name) => `/static/${name}?v=${VERSION}`),
  "/static/icon.svg", "/static/icon-192.png", "/static/geist-1.woff2", "/static/bricolage-1.woff2"];

self.addEventListener("install", (event) => {
  event.waitUntil(caches.open(CACHE).then((cache) => cache.addAll(SHELL)).then(() => self.skipWaiting()));
});

self.addEventListener("activate", (event) => {
  event.waitUntil(caches.keys()
    .then((keys) => Promise.all(keys.filter((key) => key.startsWith("mika-") && key !== CACHE).map((key) => caches.delete(key))))
    .then(() => self.clients.claim()));
});

self.addEventListener("fetch", (event) => {
  const url = new URL(event.request.url);
  if (event.request.method !== "GET" || url.origin !== location.origin) return;
  if (url.pathname.startsWith("/api/") || url.pathname.startsWith("/m/")) return;
  if (event.request.mode === "navigate") {
    // Primero la red (por si hay versión nueva); si no hay conexión, la página guardada.
    event.respondWith(fetch(event.request).catch(() => caches.open(CACHE).then((cache) => cache.match("/"))));
    return;
  }
  if (url.pathname.startsWith("/static/")) {
    event.respondWith(caches.open(CACHE).then((cache) => cache.match(event.request).then((hit) => hit || fetch(event.request).then((response) => {
      if (response.ok) cache.put(event.request, response.clone());
      return response;
    }))));
  }
});
