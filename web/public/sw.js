// Network first, so an update always wins; the saved copy only covers a server that is off.
// Calls, audio and settings under /api are never stored.
const CACHE = 'shell-1'
self.addEventListener('install', () => self.skipWaiting())
self.addEventListener('activate', (e) => {
  e.waitUntil(
    caches.keys().then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k)))).then(() => self.clients.claim()),
  )
})
self.addEventListener('fetch', (e) => {
  const url = new URL(e.request.url)
  if (e.request.method !== 'GET' || url.origin !== location.origin || url.pathname.startsWith('/api') || url.pathname === '/healthz') return
  const page = e.request.mode === 'navigate'
  e.respondWith(
    fetch(e.request)
      .then((res) => {
        if (res.ok) {
          const copy = res.clone()
          caches.open(CACHE).then((c) => c.put(page ? '/' : e.request, copy))
        }
        return res
      })
      .catch(async () => (await caches.match(page ? '/' : e.request)) || Response.error()),
  )
})

// Alerts on this device. The text comes from the radio, so it is only ever shown as text.
self.addEventListener('push', (e) => {
  let d = {}
  try { d = e.data ? e.data.json() : {} } catch (_) { /* shown as a plain alert */ }
  e.waitUntil(self.registration.showNotification(String(d.title || 'Scanner Map'), {
    body: String(d.body || ''), tag: d.tag ? String(d.tag) : undefined, renotify: !!d.tag, icon: '/icon-192.png', badge: '/icon-192.png', data: { url: typeof d.url === 'string' ? d.url : '/' },
  }))
})
self.addEventListener('notificationclick', (e) => {
  e.notification.close()
  let to = new URL('/', location.origin)
  try { const u = new URL(e.notification.data.url, location.origin); if (u.origin === location.origin) to = u } catch (_) { /* open the map */ }
  e.waitUntil(
    self.clients.matchAll({ type: 'window', includeUncontrolled: true }).then((list) => {
      const open = list[0]
      if (!open) return self.clients.openWindow(to.href)
      open.postMessage({ go: to.pathname + to.search })
      return open.focus()
    }),
  )
})
