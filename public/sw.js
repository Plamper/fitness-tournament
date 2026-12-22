/* Auth-safe Service Worker for Fitness Tournament PWA.
 * Caches ONLY public static shell assets and serves /offline.html on navigation failure.
 * Never caches authenticated HTML pages, HTMX partials, POST/DELETE requests, or /auth/* routes.
 */
const CACHE_NAME = "ft-static-v4";
const PRECACHE_URLS = [
  "/offline.html",
  "/assets/css/style.css",
  "/assets/css/wrapped.css",
  "/assets/js/htmx.min.js",
  "/assets/js/ui.js",
  "/assets/js/wrapped.js",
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

/* Web Push notification delivery (21:30 daily win & streak reminders) */
self.addEventListener("push", (event) => {
  let data = {
    title: "Fitness Tournament",
    body: "Check today's standings and daily goal.",
    url: "/",
    tag: "ft-general",
  };
  if (event.data) {
    try {
      const parsed = event.data.json();
      if (parsed && typeof parsed === "object") {
        data = Object.assign(data, parsed);
      }
    } catch (_err) {
      try {
        data.body = event.data.text();
      } catch (_err2) {
        /* fall back to default body */
      }
    }
  }

  const tasks = [
    self.registration.showNotification(data.title, {
      body: data.body,
      icon: "/assets/icons/icon-192.png",
      badge: "/assets/icons/icon-192.png",
      tag: data.tag,
      renotify: true,
      data: { url: data.url || "/" },
    }),
  ];
  if (typeof data.badge === "number" && data.badge > 0 && self.navigator && typeof self.navigator.setAppBadge === "function") {
    tasks.push(self.navigator.setAppBadge(data.badge).catch(() => {}));
  } else if (data.badge === 0 && self.navigator && typeof self.navigator.clearAppBadge === "function") {
    tasks.push(self.navigator.clearAppBadge().catch(() => {}));
  }

  event.waitUntil(Promise.all(tasks));
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const targetPath =
    (event.notification.data && event.notification.data.url) || "/";
  const targetUrl = new URL(targetPath, self.location.origin).href;

  event.waitUntil(
    self.clients
      .matchAll({ type: "window", includeUncontrolled: true })
      .then((windowClients) => {
        for (const client of windowClients) {
          try {
            if (new URL(client.url).origin === self.location.origin) {
              if (typeof client.navigate === "function") {
                return client.navigate(targetUrl).then((navigated) => {
                  const target = navigated || client;
                  return typeof target.focus === "function" ? target.focus() : undefined;
                });
              }
              if (typeof client.focus === "function") {
                return client.focus();
              }
            }
          } catch (_err) {
            /* ignore malformed client URL */
          }
        }
        if (self.clients.openWindow) {
          return self.clients.openWindow(targetUrl);
        }
        return undefined;
      })
  );
});
