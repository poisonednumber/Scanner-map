// Gives the site what Android's built-in web view leaves out: the player on the lock screen, a screen that stays on, sharing and saving files.
// Runs before the site's own code, and only on the server the person chose.
(() => {
  const port = window.ScannerApp
  if (window.top !== window || !port || window.scannerMapApp) return
  const say = (m) => port.postMessage(JSON.stringify(m))
  const define = (on, name, value) => { try { Object.defineProperty(on, name, { value, configurable: true }) } catch { /* the site does without */ } }

  const app = new EventTarget()
  app.version = '__VERSION__'
  app.state = JSON.parse('__STATE__')
  app.open = (page) => say({ do: 'open', page })
  define(window, 'scannerMapApp', app)
  say({ do: 'hello' })

  const actions = {}
  let meta = null, playing = 'none'
  define(window, 'MediaMetadata', class { constructor(m) { Object.assign(this, m) } })
  const session = {
    setActionHandler(name, fn) { if (fn) actions[name] = fn; else delete actions[name] },
    setPositionState(p) { say({ do: 'position', at: p?.position ?? 0, of: p?.duration ?? 0 }) },
  }
  const tell = () => say({ do: 'media', state: playing, title: meta?.title ?? '', artist: meta?.artist ?? '', album: meta?.album ?? '' })
  Object.defineProperty(session, 'metadata', { get: () => meta, set: (m) => { meta = m; tell() } })
  Object.defineProperty(session, 'playbackState', { get: () => playing, set: (s) => { if (s !== playing) { playing = s; tell() } } })
  define(navigator, 'mediaSession', session)

  let awake = 0
  define(navigator, 'wakeLock', { request: async () => {
    const lock = new EventTarget()
    let held = true
    lock.type = 'screen'
    lock.release = async () => { if (!held) return; held = false; if (!--awake) say({ do: 'awake', on: false }); lock.dispatchEvent(new Event('release')) }
    Object.defineProperty(lock, 'released', { get: () => !held })
    if (!awake++) say({ do: 'awake', on: true })
    return lock
  } })
  define(navigator, 'canShare', (d) => !d?.files)
  define(navigator, 'share', async (d) => say({ do: 'share', text: [d?.text, d?.url].filter(Boolean).join('\n'), title: d?.title ?? '' }))

  // Files the page itself made. Everything else is an ordinary download.
  const save = async (a) => {
    const blob = await (await fetch(a.href)).blob()
    const reader = new FileReader()
    reader.onload = () => say({ do: 'save', name: a.download || 'scanner-map', type: blob.type, data: String(reader.result).split(',')[1] ?? '' })
    reader.readAsDataURL(blob)
  }
  const click = HTMLAnchorElement.prototype.click
  HTMLAnchorElement.prototype.click = function () { if (this.hasAttribute('download') && this.href.startsWith('blob:')) void save(this); else click.call(this) }

  port.onmessage = (e) => {
    const m = JSON.parse(e.data)
    if (m.media) { actions[m.media]?.({ action: m.media, seekTime: m.at }); return }
    if (m.state) { app.state = m.state; app.dispatchEvent(new Event('change')); return }
    if (!m.go) return
    // The same way a tapped alert reaches an open window in a browser, so what is playing carries on.
    if (navigator.serviceWorker) navigator.serviceWorker.dispatchEvent(new MessageEvent('message', { data: { go: m.go } }))
    else location.assign(m.go)
  }
})()
