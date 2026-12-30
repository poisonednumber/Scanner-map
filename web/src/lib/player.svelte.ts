// The one player. Everything that makes sound goes through it, so two calls never talk over each other.
import { live } from './live.svelte'
import { radio, type Wish } from './radio.svelte'
import { speaker, type Speaker } from './names.svelte'
import { talking } from './call'
import type { Call, Stream } from './types'
import { save, saved } from './ui.svelte'

export interface Hold { systemId: number; tgid?: number; label: string }
export interface Avoid { systemId: number; tgid: number; label: string }
export type Channel = Avoid
const MAX_WAIT_MS = 5 * 60_000
/** A pause between two pieces of talk longer than this is jumped over when "Skip pauses" is on. */
const PAUSE_MS = 1300
export const sameChannel = (a: { systemId: number; tgid?: number }, b: { systemId: number; tgid?: number }) => a.systemId === b.systemId && a.tgid === b.tgid

/** What may play by itself while listening live. */
export function wants(c: Pick<Call, 'systemId' | 'tgid' | 'hasAudio' | 'encrypted' | 'durationMs' | 'service'>, hold: Hold | null, avoid: Avoid[], services: string[], only: Channel[] = []): boolean {
  if (!c.hasAudio || c.encrypted) return false
  if (hold) return c.systemId === hold.systemId && (hold.tgid === undefined || c.tgid === hold.tgid)
  if (only.length) return only.some((f) => sameChannel(f, c))
  if (services.length && !services.includes(c.service)) return false
  return !avoid.some((a) => a.systemId === c.systemId && a.tgid === c.tgid)
}

/** Where to jump to when nobody is talking for a while, or null. Calls with pager tones are left alone. */
export function pauseEnd(c: Pick<Call, 'segments' | 'tones'>, ms: number): number | null {
  if (c.tones.length) return null
  const next = c.segments.find((s) => s.startMs > ms)
  if (!next || c.segments.some((s) => ms >= s.startMs && ms < s.endMs + 250)) return null
  return next.startMs - ms > PAUSE_MS ? next.startMs - 200 : null
}

/** Five seconds of nothing. Looping it between calls keeps an iPhone from putting the page to sleep. */
function silence(): string {
  const n = 40_000, b = new DataView(new ArrayBuffer(44 + n)), put = (at: number, s: string) => [...s].forEach((c, i) => b.setUint8(at + i, c.charCodeAt(0)))
  put(0, 'RIFF'); b.setUint32(4, 36 + n, true); put(8, 'WAVEfmt '); b.setUint32(16, 16, true); b.setUint16(20, 1, true); b.setUint16(22, 1, true)
  b.setUint32(24, 8000, true); b.setUint32(28, 8000, true); b.setUint16(32, 1, true); b.setUint16(34, 8, true); put(36, 'data'); b.setUint32(40, n, true)
  for (let i = 44; i < 44 + n; i++) b.setUint8(i, 128)
  return URL.createObjectURL(new Blob([b.buffer as ArrayBuffer], { type: 'audio/wav' }))
}

class Player {
  current = $state.raw<Call | null>(null)
  queue = $state.raw<Call[]>([])
  history = $state.raw<Call[]>([])
  playing = $state(false)
  position = $state(0)
  length = $state(0)
  on = $state(false)
  hold = $state.raw<Hold | null>(null)
  avoid = $state.raw<Avoid[]>(saved('avoid', []))
  services = $state.raw<string[]>(saved('listen-services', []))
  favs = $state.raw<Channel[]>(saved('favourites', []))
  onlyFavs = $state(saved('only-favourites', false))
  skipPauses = $state(saved('skip-pauses', false))
  stream = $state.raw<Stream | null>(null)
  /** Who is speaking right now, for every place that shows it. */
  who: Speaker | null = $derived(this.current ? talking(this.current, this.position) : null)
  /** An iPhone only lets its own buttons change the volume. */
  canVolume = $state(true)
  /** Paused between two calls: what comes in is kept until someone presses play. */
  resting = $state(false)
  /** Hear people as they speak, or each call once it is finished. The second is also the backup for the first. */
  how = $state<'live' | 'calls'>(saved('listen-how', 'live'))
  /** The map goes to each call it plays, and only a finished one has a place. */
  following = false
  private unwatch: (() => void) | null = null
  private quiet = ''
  private idle = false
  /** Fetches the next stretch of a talkgroup's history when the queue runs dry. */
  private older: (() => Promise<Call[]>) | null = null
  volume = $state(saved('volume', 1))
  rate = $state(saved('rate', 1))
  problem = $state('')
  private el = new Audio()
  private frame = 0

  constructor() {
    this.el.preload = 'auto'
    this.el.volume = this.volume
    const was = this.el.volume
    this.el.volume = 0.5
    this.canVolume = this.el.volume === 0.5
    this.el.volume = was
    this.el.onplaying = () => { if (this.idle) return; this.playing = true; this.problem = ''; this.tick(); this.session() }
    this.el.onpause = () => { this.playing = false; this.session() }
    this.el.onloadedmetadata = () => { if (this.idle || this.stream) return; this.length = Number.isFinite(this.el.duration) ? this.el.duration * 1000 : (this.current?.durationMs ?? 0) }
    this.el.onended = () => void this.next()
    this.el.onerror = () => {
      if (this.stream) { this.problem = "This stream isn't playing. It may be off the air, or the address may be wrong."; this.playing = false; return }
      if (!this.current || this.idle) return
      this.problem = "This call's audio couldn't be played."
      setTimeout(() => { if (this.problem && !this.stream) void this.next() }, 1200)
    }
    radio.setVolume(this.volume)
    radio.busy = () => this.resting || !!this.current || !!this.stream
    radio.onCall = () => this.session()
    radio.onReady = () => this.forgetLive()
    radio.onQuiet = () => { if (this.on && !this.current && !this.resting && this.queue.length) void this.next(); else this.session() }
    const take = (c: Call) => { if (this.on && !this.hearsLive(c.systemId) && live.now - c.startedAt < 10 * 60_000) this.offer(c) }
    live.on('call_added', (e) => take(e.data))
    live.on('call_updated', (e) => {
      if (this.current?.id === e.data.id) { this.current = e.data; this.session() }
      const i = this.queue.findIndex((c) => c.id === e.data.id)
      if (i >= 0) this.queue = this.queue.with(i, e.data)
    })
    const ms = navigator.mediaSession
    if (ms) {
      ms.setActionHandler('play', () => this.resume())
      ms.setActionHandler('pause', () => this.pause())
      ms.setActionHandler('nexttrack', () => void this.next())
      ms.setActionHandler('previoustrack', () => this.previous())
      const jump = (d: number) => () => this.seek(Math.max(0, Math.min(this.length, this.position + d)))
      for (const [name, fn] of [['seekto', (d: MediaSessionActionDetails) => this.seek((d.seekTime ?? 0) * 1000)], ['seekbackward', jump(-5000)], ['seekforward', jump(5000)], ['stop', () => this.setLive(false)]] as [MediaSessionAction, MediaSessionActionHandler][]) {
        try { ms.setActionHandler(name, fn) } catch { /* not known to this browser */ }
      }
    }
  }

  private tick = () => {
    cancelAnimationFrame(this.frame)
    if (this.idle || this.stream) return
    this.position = this.el.currentTime * 1000
    if (this.skipPauses && this.current) { const to = pauseEnd(this.current, this.position); if (to !== null) this.seek(to) }
    if (!this.el.paused) this.frame = requestAnimationFrame(this.tick)
  }

  private shown = ''
  private session() {
    const ms = navigator.mediaSession
    if (!ms) return
    ms.playbackState = this.playing || (this.idle && this.on && !this.resting) ? 'playing' : 'paused'
    const c = this.current, r = c ? null : this.on ? radio.call : null, first = c && speaker(c.sources[0], c.systemId)
    const [title, artist, album] = this.stream ? [this.stream.name, 'Live stream', '']
      : c ? [c.tgLabel, [first?.name, c.incidentType, c.placement?.label].filter(Boolean).join(' · ') || c.transcript.slice(0, 120) || c.tgName, c.systemName]
        : r ? [r.label, r.speaker ?? '', r.systemName]
        : this.on ? [this.resting ? 'Paused' : 'Waiting for the next call', this.hold ? `Holding ${this.hold.label}` : '', live.site?.name ?? ''] : ['', '', '']
    const key = `${title}|${artist}|${album}`
    if (key !== this.shown && 'MediaMetadata' in window) {
      this.shown = key
      ms.metadata = title ? new MediaMetadata({ title, artist, album, artwork: [{ src: '/icon-512.png', sizes: '512x512', type: 'image/png' }] }) : null
    }
    try { if (c && this.length) ms.setPositionState({ duration: this.length / 1000, position: Math.min(this.length, this.position) / 1000, playbackRate: this.rate }); else ms.setPositionState() } catch { /* out of range while loading */ }
  }

  /** Nothing to play but still listening: hold the sound open so the next call can start by itself. */
  private wait() {
    this.resting = false
    this.idle = true
    this.quiet ||= silence()
    this.el.loop = true
    this.el.src = this.quiet
    void this.el.play().catch(() => {})
    this.session()
  }

  private load(c: Call, atMs = 0) {
    this.resting = false
    if (this.current && this.current.id !== c.id) this.history = [this.current, ...this.history.filter((h) => h.id !== this.current!.id)].slice(0, 30)
    this.idle = false
    this.stream = null
    this.el.loop = false
    this.current = c
    this.position = atMs
    this.length = c.durationMs
    this.problem = ''
    this.el.src = c.audioUrl ?? `/api/calls/${c.id}/audio`
    this.el.playbackRate = this.rate
    if (atMs) this.el.currentTime = atMs / 1000
    this.session()
    void this.resume()
  }

  /** Someone pressed play on this call: it goes first, and what was queued carries on after. */
  play(c: Call, atMs = 0) {
    if (this.current?.id === c.id) {
      if (atMs) { this.seek(atMs); void this.resume() } else this.toggle()
      return
    }
    this.queue = this.queue.filter((q) => q.id !== c.id)
    this.load(c, atMs)
  }
  /** Plays a set in time order, such as everything said on one incident. */
  playAll(calls: Call[], older: (() => Promise<Call[]>) | null = null) {
    this.older = older
    const list = calls.filter((c) => c.hasAudio).sort((a, b) => a.startedAt - b.startedAt)
    if (!list.length) return
    this.queue = list.slice(1)
    this.load(list[0]!)
  }
  async resume() {
    this.resting = false
    if (!this.current && !this.stream) { if (this.queue.length) void this.next(); else if (this.on) this.wait(); return }
    try { await this.el.play() } catch (e) {
      if (e instanceof DOMException && e.name === 'NotAllowedError') this.problem = 'Press play to start the sound.'
    }
  }
  pause() {
    this.resting = this.idle && this.on
    this.el.pause()
    this.session()
  }
  toggle() { if (this.resting) void this.resume(); else if (this.on && !this.current && radio.call) this.pause(); else if (!this.current && !this.stream && !this.queue.length) this.setLive(!this.on); else if (this.playing) this.pause(); else void this.resume() }
  seek(ms: number) { this.el.currentTime = ms / 1000; this.position = ms }
  async next(): Promise<void> {
    if (this.stream) { this.stopStream(); return }
    if (!this.current && radio.call && !this.queue.length) { radio.skip(); return }
    const cutoff = Date.now() - MAX_WAIT_MS
    // While listening live, skip what has gone stale so the sound stays current.
    const queue = this.on && this.queue.length > 8 ? this.queue.filter((c) => c.startedAt > cutoff || c.emergency) : this.queue
    const [first, ...rest] = queue
    this.queue = rest
    if (first) { this.load(first); return }
    if (this.older) {
      const fetchMore = this.older
      this.older = null
      const more = await fetchMore().catch(() => [])
      if (more.length) { this.playAll(more, fetchMore); return }
    }
    if (this.current) this.history = [this.current, ...this.history.filter((h) => h.id !== this.current!.id)].slice(0, 30)
    this.current = null
    this.playing = false
    this.position = 0
    if (this.on) this.wait(); else { this.el.pause(); this.session() }
  }
  previous() {
    if (this.position > 2500 || !this.history.length) { this.seek(0); return }
    const [last, ...rest] = this.history
    if (this.current) this.queue = [this.current, ...this.queue]
    this.current = null
    this.history = rest
    this.load(last!)
  }

  private get only() { return this.onlyFavs ? this.favs : [] }
  /** Whether this call would play by itself. */
  wants(c: Call) { return wants(c, this.hold, this.avoid, this.services, this.only) }
  offer(c: Call) {
    if (this.stream || !this.wants(c) || this.current?.id === c.id || this.queue.some((q) => q.id === c.id) || this.history.some((q) => q.id === c.id)) return
    if (!this.current && !this.resting && !radio.call) { this.load(c); return }
    this.queue = c.emergency ? [c, ...this.queue] : [...this.queue, c]
  }
  /** This system is heard as it speaks, so its finished calls would only repeat it. */
  hearsLive(systemId: number) { return (radio.state === 'opening' || radio.state === 'ready') && live.onAir.live.includes(systemId) }
  private get wish(): Wish {
    const plain = (l: Channel[]) => l.map(({ systemId, tgid }) => ({ systemId, tgid }))
    return { hold: this.hold && { systemId: this.hold.systemId, tgid: this.hold.tgid }, avoid: plain(this.avoid), only: plain(this.only), services: [...this.services] }
  }
  private tune() { radio.tune(this.wish) }
  /** Opens or closes the live line, whichever fits. It is open even while no recorder can be heard, so one that comes back is. */
  private lineUp() {
    if (this.on && this.how === 'live' && !this.following) {
      this.unwatch ??= live.watchAir()
      radio.start(this.wish)
    } else {
      radio.stop()
      this.unwatch?.()
      this.unwatch = null
    }
  }
  /** What waits is heard live from here on. */
  private forgetLive() { this.queue = this.queue.filter((c) => !this.hearsLive(c.systemId)) }
  setHow(how: 'live' | 'calls') {
    this.how = how
    save('listen-how', how)
    this.lineUp()
    this.forgetLive()
    if (this.on && this.current && this.hearsLive(this.current.systemId)) void this.next()
  }
  setFollowing(on: boolean) { if (this.following === on) return; this.following = on; this.lineUp() }
  setLive(on: boolean) {
    this.on = on
    this.resting = false
    if (on && this.stream) this.stopStream()
    this.lineUp()
    if (on && !this.current) {
      // Start with the newest call, inside the press that allowed sound.
      const c = live.recent.find((r) => this.wants(r) && !this.hearsLive(r.systemId) && live.now - r.startedAt < MAX_WAIT_MS)
      if (c) this.load(c); else this.wait()
    }
    if (!on) { this.queue = []; this.older = null; this.idle = false; this.pause() }
  }
  setHold(h: Hold | null) {
    this.hold = h
    this.tune()
    if (h) this.queue = this.queue.filter((c) => wants(c, h, [], []))
  }
  setAvoid(a: Avoid, on: boolean) {
    const rest = this.avoid.filter((x) => !(x.systemId === a.systemId && x.tgid === a.tgid))
    this.avoid = on ? [...rest, a] : rest
    save('avoid', this.avoid)
    this.tune()
    if (on) {
      this.queue = this.queue.filter((c) => !(c.systemId === a.systemId && c.tgid === a.tgid))
      if (this.current?.systemId === a.systemId && this.current.tgid === a.tgid) void this.next()
    }
  }
  setServices(list: string[]) { this.services = list; save('listen-services', list); this.tune(); this.queue = this.queue.filter((c) => this.wants(c)) }
  isFav(c: { systemId: number; tgid: number }) { return this.favs.some((f) => sameChannel(f, c)) }
  setFav(c: Channel, on: boolean) {
    const rest = this.favs.filter((f) => !sameChannel(f, c))
    this.favs = on ? [...rest, { systemId: c.systemId, tgid: c.tgid, label: c.label }] : rest
    save('favourites', this.favs)
    if (this.onlyFavs) this.tune()
    if (!this.favs.length) this.setOnlyFavs(false)
  }
  setOnlyFavs(on: boolean) { this.onlyFavs = on; save('only-favourites', on); this.tune(); this.queue = this.queue.filter((c) => this.wants(c)) }
  setSkipPauses(on: boolean) { this.skipPauses = on; save('skip-pauses', on) }
  playStream(s: Stream) {
    this.on = false; this.lineUp(); this.resting = false; this.queue = []; this.older = null; this.idle = false; this.problem = ''
    if (this.current) this.history = [this.current, ...this.history].slice(0, 30)
    this.current = null
    this.stream = s
    this.el.loop = false
    this.el.src = s.url
    this.el.playbackRate = 1
    void this.resume()
    this.session()
  }
  stopStream() { this.el.pause(); this.el.removeAttribute('src'); this.el.load(); this.stream = null; this.playing = false; this.problem = ''; this.session() }
  setVolume(v: number) { this.volume = v; this.el.volume = v; radio.setVolume(v); save('volume', v) }
  setRate(v: number) { this.rate = v; this.el.playbackRate = v; save('rate', v) }
}
export const player = new Player()
