// Live sound straight from the recorder, a moment after it is spoken. When this can't work, the player falls back to finished calls.
import { startAt } from './listen'
import { live } from './live.svelte'
import type { OnAirCall } from './types'

/** The recorder's sound: 16-bit, one channel. */
const RATE = 8000
const OPEN_WITHIN_MS = 6000
const AGAIN_MS = 3000

export interface Wish { hold: { systemId: number; tgid?: number } | null; avoid: { systemId: number; tgid: number }[]; only: { systemId: number; tgid: number }[]; services: string[]; skip?: string }
/** What is known about a call the moment it is first heard. */
export type Heard = Pick<OnAirCall, 'key' | 'systemId' | 'tgid' | 'label' | 'systemName' | 'service' | 'startedAt'> & Partial<OnAirCall>
interface Told { type: 'call' | 'quiet'; key: string; systemId: number; tgid: number; call: OnAirCall | null }

class Radio {
  /** 'down': it was asked for and doesn't work, so finished calls are played. */
  state = $state<'off' | 'opening' | 'ready' | 'down'>('off')
  private key = $state('')
  private first = $state.raw<Heard | null>(null)
  /** What is heard now, with the newest that is known about it. */
  call = $derived<Heard | null>(this.key ? (live.onAir.calls.find((c) => c.key === this.key) ?? this.first) : null)
  /** Asked before every piece: true while something else is playing. */
  busy: () => boolean = () => false
  onQuiet: () => void = () => {}
  onCall: () => void = () => {}
  onReady: () => void = () => {}
  private ctx: AudioContext | null = null
  private gain: GainNode | null = null
  private ws: WebSocket | null = null
  private wish: Wish | null = null
  private end = 0
  private volume = 1
  private timer: ReturnType<typeof setTimeout> | undefined

  /** Call it from a press: browsers only allow sound after one. */
  start(wish: Wish) {
    this.wish = wish
    if (!this.ctx) {
      try {
        const session = (navigator as Navigator & { audioSession?: { type: string } }).audioSession
        // Without this an iPhone's silent switch mutes it.
        if (session) session.type = 'playback'
        this.ctx = new AudioContext()
        // Its clock starts at zero, so what the last one had planned means nothing here.
        this.end = 0
      } catch { this.state = 'down'; return }
      this.gain = this.ctx.createGain()
      this.gain.gain.value = this.volume
      this.gain.connect(this.ctx.destination)
      // A phone may stop it when the screen goes off; finished calls carry on then.
      this.ctx.onstatechange = () => this.settle()
    }
    void this.ctx.resume().catch(() => {})
    if (this.state === 'off' || this.state === 'down') this.open()
  }
  stop() {
    this.wish = null
    clearTimeout(this.timer)
    this.close()
    this.state = 'off'
    void this.ctx?.close().catch(() => {})
    this.ctx = null
  }
  tune(wish: Wish) {
    if (!this.wish) return
    this.wish = wish
    this.key = ''
    this.end = 0
    this.tell()
  }
  /** On to whoever else is talking. */
  skip() { if (this.wish && this.key) this.tune({ ...this.wish, skip: this.key }) }
  setVolume(v: number) { this.volume = v; if (this.gain) this.gain.gain.value = v }

  private tell() { if (this.wish && this.ws?.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify(this.wish)) }
  private close() { const ws = this.ws; this.ws = null; ws?.close(); this.key = '' }
  private settle() {
    if (!this.wish) return
    if (this.ws?.readyState === WebSocket.OPEN && this.ctx?.state === 'running') { if (this.state !== 'ready') { this.state = 'ready'; this.onReady() } return }
    if (this.state === 'ready') { this.state = 'down'; this.key = '' }
    // Back on the page: try to have the sound again.
    if (!document.hidden && this.ctx && this.ctx.state !== 'running') void this.ctx.resume().catch(() => {})
  }
  private open() {
    clearTimeout(this.timer)
    if (this.state !== 'down') this.state = 'opening'
    const ws = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/api/ws/listen`)
    this.ws = ws
    ws.binaryType = 'arraybuffer'
    this.timer = setTimeout(() => { if (this.state === 'opening') this.state = 'down' }, OPEN_WITHIN_MS)
    ws.onopen = () => { this.tell(); this.settle() }
    ws.onmessage = (m) => { if (this.ws !== ws) return; if (typeof m.data === 'string') this.told(JSON.parse(m.data) as Told); else this.hear(m.data as ArrayBuffer) }
    ws.onclose = () => {
      if (this.ws !== ws) return
      this.close()
      this.state = 'down'
      this.timer = setTimeout(() => { if (this.wish) this.open() }, AGAIN_MS)
    }
  }
  private told(t: Told) {
    if (t.type === 'quiet') { this.key = ''; this.onQuiet(); return }
    this.first = t.call ?? { key: t.key, systemId: t.systemId, tgid: t.tgid, label: `Talkgroup ${t.tgid}`, systemName: '', service: 'other', startedAt: Date.now() }
    this.key = t.key
    this.onCall()
  }
  private hear(data: ArrayBuffer) {
    const ctx = this.ctx
    if (!ctx || !this.gain || ctx.state !== 'running' || this.busy()) return
    const from = new Int16Array(data), at = startAt(ctx.currentTime, this.end)
    if (!from.length || at === null) return
    const buffer = ctx.createBuffer(1, from.length, RATE), to = buffer.getChannelData(0)
    for (let i = 0; i < from.length; i++) to[i] = from[i]! / 32768
    const source = ctx.createBufferSource()
    source.buffer = buffer
    source.connect(this.gain)
    source.start(at)
    this.end = at + buffer.duration
  }
}
export const radio = new Radio()
