// Everything that moves on the map: ripples where calls land, lines to where units are heading, fading trails.
// Drawn on its own canvas so the map itself doesn't have to be drawn again for every frame.
import type { Map as GlMap } from 'maplibre-gl'

export interface Flow { from: [number, number]; to: [number, number]; colour: string; exact: boolean }
export interface Trail { points: [number, number][]; colour: string }
/** A pin that keeps sending out rings. `up` is how far its middle is above the spot, `from` how big it is, both in pixels. */
export interface Pulse { at: [number, number]; colour: string; up: number; from: number }
interface Ripple { at: [number, number]; colour: string; strong: boolean; born: number }
const PULSE_MS = 2400, PULSE_REACH = 34, RIPPLE_MS = 2600, FRAME_MS = 32

export class Overlay {
  private el = document.createElement('canvas')
  private g = this.el.getContext('2d')!
  private flows: Flow[] = []
  private trails: Trail[] = []
  private ripples: Ripple[] = []
  private pulses: Pulse[] = []
  private reach = 1
  private frame = 0
  private last = 0
  private still = matchMedia('(prefers-reduced-motion: reduce)')
  private halo = '#000000'
  /** Milliseconds spent drawing, for measuring. */
  cost = 0
  frames = 0

  constructor(private map: GlMap) {
    this.el.className = 'overlay'
    this.el.style.cssText = 'position:absolute;inset:0;width:100%;height:100%;pointer-events:none'
    map.getCanvasContainer().append(this.el)
    this.size()
    map.on('resize', this.size)
    map.on('move', this.now)
    document.addEventListener('visibilitychange', this.wake)
  }
  private size = () => {
    const { clientWidth: w, clientHeight: h } = this.map.getContainer(), dpr = Math.min(2, devicePixelRatio || 1)
    this.el.width = Math.round(w * dpr); this.el.height = Math.round(h * dpr)
    this.g.setTransform(dpr, 0, 0, dpr, 0, 0)
    this.draw(performance.now())
  }
  private now = () => this.draw(performance.now())
  private get moving() { return this.ripples.length > 0 || ((this.flows.length > 0 || this.pulses.length > 0) && !this.still.matches) }
  private wake = () => { if (!document.hidden && this.moving && !this.frame) this.frame = requestAnimationFrame(this.tick) }
  private tick = (t: number) => {
    this.frame = 0
    if (document.hidden) return
    if (t - this.last >= FRAME_MS) { this.last = t; this.draw(t) }
    if (this.moving) this.frame = requestAnimationFrame(this.tick)
  }

  setHalo(c: string) { this.halo = c }
  setFlows(f: Flow[]) { this.flows = f; this.now(); this.wake() }
  /** Newest first; later ones are a little fainter and start a little later. */
  setPulses(p: Pulse[], reach: number) { this.pulses = p; this.reach = reach; this.now(); this.wake() }
  setTrails(t: Trail[]) { this.trails = t; this.now() }
  ripple(lat: number, lon: number, colour: string, strong: boolean) {
    if (document.hidden) return
    this.ripples = [...this.ripples.slice(-11), { at: [lon, lat], colour, strong, born: performance.now() }]
    this.wake()
  }

  private draw(t: number) {
    const g = this.g, t0 = performance.now(), w = this.el.clientWidth, h = this.el.clientHeight, p = (c: [number, number]) => this.map.project(c)
    g.clearRect(0, 0, w, h)
    g.lineCap = 'round'; g.lineJoin = 'round'
    for (const { points, colour } of this.trails) {
      const pts = points.map(p)
      for (let i = 1; i < pts.length; i++) {
        g.globalAlpha = 0.12 + 0.6 * (i / pts.length); g.strokeStyle = colour; g.lineWidth = 1.5 + 2 * (i / pts.length)
        g.beginPath(); g.moveTo(pts[i - 1]!.x, pts[i - 1]!.y); g.lineTo(pts[i]!.x, pts[i]!.y); g.stroke()
      }
    }
    const shift = this.still.matches ? 0 : -(t / 45) % 14
    for (const f of this.flows) {
      const a = p(f.from), b = p(f.to), dx = b.x - a.x, dy = b.y - a.y
      if ((a.x < 0 && b.x < 0) || (a.x > w && b.x > w) || (a.y < 0 && b.y < 0) || (a.y > h && b.y > h)) continue
      // Bowed on purpose: it shows where a unit is going, not the road it takes.
      const mx = (a.x + b.x) / 2 - dy * 0.14, my = (a.y + b.y) / 2 + dx * 0.14
      const line = () => { g.beginPath(); g.moveTo(a.x, a.y); g.quadraticCurveTo(mx, my, b.x, b.y); g.stroke() }
      g.setLineDash([]); g.globalAlpha = 0.45; g.strokeStyle = this.halo; g.lineWidth = 5; line()
      g.setLineDash(f.exact ? [9, 5] : [3, 11]); g.lineDashOffset = shift; g.globalAlpha = 0.95; g.strokeStyle = f.colour; g.lineWidth = 2.5; line()
    }
    g.setLineDash([])
    this.pulses.forEach((u, n) => {
      const { x, y } = p(u.at), far = PULSE_REACH * this.reach
      if (x < -far * 2 || y < -far * 2 || x > w + far * 2 || y > h + far * 2) return
      const bright = Math.max(0.45, 1 - n * 0.15)
      for (const lag of this.still.matches ? [0] : [0, 0.5]) {
        const k = this.still.matches ? 0.3 : (t / PULSE_MS + 1 - n * 0.22 + lag) % 1
        const ring = (colour: string, width: number, alpha: number) => { g.globalAlpha = alpha * bright * (1 - k); g.strokeStyle = colour; g.lineWidth = width; g.beginPath(); g.arc(x, y - u.up, u.from + (1 - (1 - k) ** 2) * far, 0, 7); g.stroke() }
        ring(this.halo, 6, 0.4); ring(u.colour, 3.5, 1)
      }
    })
    this.ripples = this.ripples.filter((r) => t - r.born < RIPPLE_MS)
    for (const r of this.ripples) {
      const { x, y } = p(r.at), age = Math.max(0, (t - r.born) / RIPPLE_MS)
      for (const lag of r.strong ? [0, 0.18, 0.36] : [0]) {
        const k = age - lag
        if (k < 0) continue
        const grow = this.still.matches ? 0.5 : 1 - (1 - k) ** 3
        g.globalAlpha = Math.max(0, 1 - k) * (r.strong ? 0.95 : 0.7); g.strokeStyle = r.colour; g.lineWidth = r.strong ? 4 : 2.5
        g.beginPath(); g.arc(x, y, 14 + grow * (r.strong ? 74 : 38), 0, 7); g.stroke()
      }
    }
    g.globalAlpha = 1
    this.cost += performance.now() - t0; this.frames++
  }
  destroy() { cancelAnimationFrame(this.frame); document.removeEventListener('visibilitychange', this.wake); this.el.remove() }
}
