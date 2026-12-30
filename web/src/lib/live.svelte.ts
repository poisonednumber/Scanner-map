// The shared picture of "now": one web socket, and the recent calls, open incidents, units and jobs it keeps current.
import { api, message } from './api'
import { setTimezone } from './format'
import type { AlertHit, Call, Incident, LiveEvent, OnAirNow, ProgressInfo, Session, Site, Unit } from './types'

type Handler<T extends LiveEvent['type']> = (e: Extract<LiveEvent, { type: T }>) => void
const RECENT = 150
/** Nothing heard for this long: ask whether that's true. A line can be dead without the browser noticing, on a screen that stays on for days. */
const SILENT_MS = 90_000
const AGAIN_MS = 5000
/** After this many failed tries to connect, ask whether the sign-in still counts. */
const TRIES_BEFORE_ASKING = 3

class Live {
  session = $state.raw<Session | null>(null)
  site = $state.raw<Site | null>(null)
  link = $state<'connecting' | 'live' | 'offline'>('connecting')
  recent = $state.raw<Call[]>([])
  incidents = $state.raw<Map<number, Incident>>(new Map())
  units = $state.raw<Map<number, Unit>>(new Map())
  alerts = $state.raw<AlertHit[]>([])
  /** Current only while somebody watches it, see watchAir. */
  onAir = $state.raw<OnAirNow>({ calls: [], live: [] })
  jobs = $state.raw<Record<string, ProgressInfo>>({})
  loaded = $state(false)
  error = $state('')
  now = $state(Date.now())
  /** Bumped after a reconnect: views holding their own lists refetch on it. */
  epoch = $state(0)
  /** The running program was replaced since this page loaded. */
  updated = $state(false)
  admin = $derived(this.session?.user?.role === 'admin')

  private ws: WebSocket | null = null
  private handlers = new Map<string, Set<(e: LiveEvent) => void>>()
  private retry = 0
  private timer: ReturnType<typeof setTimeout> | undefined
  private wanted = false
  private settle: ReturnType<typeof setTimeout> | undefined
  private everLive = false
  private airWatchers = 0
  private heardAt = Date.now()
  private asked = 0
  private again: ReturnType<typeof setTimeout> | undefined
  /** What came in while everything was being fetched, which is newer than what is fetched. */
  private meanwhile: LiveEvent[] | null = null

  constructor() {
    setInterval(() => { if (!document.hidden) this.now = Date.now() }, 1000)
    document.addEventListener('visibilitychange', () => { if (!document.hidden) { this.now = Date.now(); this.poke() } })
    addEventListener('online', () => this.poke())
    setInterval(() => void this.listenForSilence(), 30_000)
  }

  async boot() {
    this.session = await api<Session>('/session')
    try {
      this.site = await api<Site>('/site')
      setTimezone(this.site.timezone)
    } catch (e) { if (this.session.user || this.session.access === 'open') throw e }
  }

  start() {
    if (this.wanted) return
    this.wanted = true
    this.connect()
    void this.refresh()
  }
  stop() { this.wanted = false; this.ws?.close(); this.ws = null; clearTimeout(this.timer); clearTimeout(this.again) }

  on<T extends LiveEvent['type']>(type: T, fn: Handler<T>): () => void {
    const set = this.handlers.get(type) ?? new Set()
    this.handlers.set(type, set)
    set.add(fn as (e: LiveEvent) => void)
    return () => set.delete(fn as (e: LiveEvent) => void)
  }

  /** Who is talking changes all the time, so the server only tells pages that show it. */
  watchAir(): () => void {
    if (this.airWatchers++ === 0) this.say('on-air')
    let done = false
    return () => { if (done) return; done = true; if (--this.airWatchers === 0) { this.say('on-air off'); this.onAir = { ...this.onAir, calls: [] } } }
  }
  private say(what: string) { if (this.ws?.readyState === WebSocket.OPEN) this.ws.send(what) }

  private async check() {
    try {
      const s = await api<Session>('/session')
      this.updated = s.version !== this.session?.version
      this.session = { ...s, version: this.session?.version ?? s.version }
    } catch { /* the next reconnect asks again */ }
  }
  private poke() { if (this.wanted && this.link !== 'live') { clearTimeout(this.timer); this.connect() } }

  private async listenForSilence() {
    if (!this.wanted || this.link !== 'live' || document.hidden || Date.now() - this.heardAt < SILENT_MS) return
    this.heardAt = Date.now()
    const line = this.ws, newest = Math.max(0, ...this.recent.map((c) => c.id))
    try {
      const { calls } = await api<{ calls: Call[] }>('/calls?limit=1')
      if (!calls[0] || calls[0].id <= newest || this.ws !== line) return
    } catch { if (this.ws !== line) return }
    this.ws = null
    line?.close()
    this.link = 'offline'
    this.connect()
  }

  private connect() {
    if (this.ws && this.ws.readyState <= WebSocket.OPEN) return
    const ws = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/api/ws`)
    this.ws = ws
    ws.onopen = () => {
      this.link = 'live'
      this.heardAt = Date.now()
      this.retry = 0
      if (this.airWatchers) this.say('on-air')
      // A job that was running when the line broke tells of itself again.
      if (this.everLive) { this.jobs = {}; this.epoch++; void this.refresh(); void this.check() }
      this.everLive = true
    }
    ws.onmessage = (m) => {
      this.heardAt = Date.now()
      try { this.apply(JSON.parse(String(m.data)) as LiveEvent) } catch { /* one bad message must not stop the feed */ }
    }
    ws.onclose = () => {
      if (this.ws !== ws) return
      this.ws = null
      if (!this.wanted) return
      this.link = 'offline'
      if (this.retry >= TRIES_BEFORE_ASKING) void this.stillSignedIn()
      this.timer = setTimeout(() => this.connect(), Math.min(15_000, 800 * 2 ** this.retry++))
    }
  }

  private async stillSignedIn() {
    try {
      const s = await api<Session>('/session')
      if (!s.user && s.access === 'login') window.dispatchEvent(new Event('sm-signed-out'))
    } catch { /* the server is away, not the sign-in */ }
  }

  async refresh() {
    const mine = ++this.asked
    this.meanwhile = []
    clearTimeout(this.again)
    try {
      const [c, i, u, a] = await Promise.all([
        api<{ calls: Call[] }>(`/calls?limit=${RECENT}`), api<{ incidents: Incident[] }>('/incidents?open=1&limit=200'),
        api<{ units: Unit[] }>('/units?active=1'), api<{ alerts: AlertHit[] }>('/alerts?limit=50'),
      ])
      if (mine !== this.asked) return
      this.recent = c.calls
      this.incidents = new Map(i.incidents.map((x) => [x.id, x]))
      this.units = new Map(u.units.map((x) => [x.id, x]))
      this.alerts = a.alerts
      this.error = ''
      this.loaded = true
      void this.canHear()
      this.meanwhile.forEach((e) => this.keep(e))
      this.meanwhile = null
    } catch (e) {
      if (mine !== this.asked) return
      this.meanwhile = null
      this.error = message(e)
      if (this.wanted) this.again = setTimeout(() => void this.refresh(), AGAIN_MS)
    }
  }

  /** Which systems can be heard live has to be known before anyone presses Listen. */
  private async canHear() {
    try { const now = await api<OnAirNow>('/on-air'); this.onAir = this.airWatchers ? now : { calls: [], live: now.live } } catch { /* finished calls still play */ }
  }

  private apply(e: LiveEvent) {
    this.keep(e)
    this.meanwhile?.push(e)
    // Bulk deletes and undo come as this one event, so everything held is fetched again.
    if (e.type === 'data_changed') { clearTimeout(this.settle); this.settle = setTimeout(() => { this.epoch++; void this.refresh() }, 400) }
    this.handlers.get(e.type)?.forEach((fn) => fn(e))
  }
  private keep(e: LiveEvent) {
    switch (e.type) {
      case 'call_added': case 'call_updated': {
        const at = this.recent.findIndex((c) => c.id === e.data.id)
        if (at >= 0) this.recent = this.recent.with(at, e.data)
        else if (e.type === 'call_added') this.recent = [e.data, ...this.recent].sort((a, b) => b.startedAt - a.startedAt).slice(0, RECENT)
        break
      }
      case 'on_air': this.onAir = e.data; break
      case 'call_removed': this.recent = this.recent.filter((c) => c.id !== e.data.id); break
      case 'incident_updated': {
        const next = new Map(this.incidents)
        if (e.data.closedAt) next.delete(e.data.id)
        else next.set(e.data.id, e.data)
        this.incidents = next
        break
      }
      case 'incident_removed': { const next = new Map(this.incidents); next.delete(e.data.id); this.incidents = next; break }
      case 'unit_updated': this.units = new Map(this.units).set(e.data.id, e.data); break
      case 'unit_removed': { const next = new Map(this.units); next.delete(e.data.id); this.units = next; break }
      case 'alert': this.alerts = [e.data, ...this.alerts.filter((a) => a.id !== e.data.id)].slice(0, 50); break
      case 'progress': this.jobs = { ...this.jobs, [e.data.job]: e.data }; break
    }
  }
}
export const live = new Live()
