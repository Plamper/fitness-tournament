/* Auth-safe Service Worker for Fitness Tournament PWA.
 * Caches ONLY public static shell assets and serves /offline.html on navigation failure.
 * Never caches authenticated HTML pages, HTMX partials, POST/DELETE requests, or /auth/* routes.
 */
const CACHE_NAME = "ft-static-v1";
const PRECACHE_URLS = [
  "/offline.html",
  "/assets/css/style.css",
  "/assets/js/htmx.min.js",
  "/assets/js/ui.js",
  "/assets/icons/icon.svg",
  "/assets/icons/icon-192.png",
];

self.addEventListener("install", (event) => {
  event.waitUntil(
    caches
      .open(CACHE_NAME)
      .then((cache) => cache.addAll(PRECACHE_URLS))
      .then(() => self.skipWaiting())
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) =>
        Promise.all(
          keys
            .filter((k) => k.startsWith("ft-static-") && k !== CACHE_NAME)
            .map((k) => caches.delete(k))
        )
      )
      .then(() => self.clients.claim())
  );
});

self.addEventListener("fetch", (event) => {
  const req = event.request;
  if (req.method !== "GET") return;

  const url = new URL(req.url);
  if (url.origin !== self.location.origin) return;
  if (url.pathname.startsWith("/auth/") || url.pathname === "/sw.js") return;

  // Public static assets: network-first so deploys appear immediately, with cache fallback offline.
  if (url.pathname.startsWith("/assets/")) {
    event.respondWith(
      fetch(req)
        .then((res) => {
          if (res && res.ok && res.type === "basic") {
            const copy = res.clone();
            caches.open(CACHE_NAME).then((cache) => cache.put(req, copy));
          }
          return res;
        })
        .catch(() => caches.match(req))
    );
    return;
  }

  // Page navigations: always hit network (never cache private HTML); show /offline.html only when offline.
  if (req.mode === "navigate") {
    event.respondWith(
      fetch(req).catch(() =>
        caches.match("/offline.html").then(
          (cached) =>
            cached ||
            new Response("Offline — please reconnect and try again.", {
              status: 503,
              headers: { "Content-Type": "text/plain; charset=utf-8" },
            })
        )
      )
    );
  }
});
