// The county or town each channel belongs to, lit up while the channel talks.
import type { Areas, Service } from './types'

type Ring = [number, number][]
const area = (r: Ring) => r.reduce((n, p, i) => { const q = r[(i + 1) % r.length]!; return n + p[0] * q[1] - q[0] * p[1] }, 0) / 2
const inside = ([x, y]: [number, number], r: Ring) => r.reduce((odd, a, i) => { const b = r[(i + 1) % r.length]!; return a[1] > y !== b[1] > y && x < ((b[0] - a[0]) * (y - a[1])) / (b[1] - a[1]) + a[0] ? !odd : odd }, false)
/** Islands become shapes of their own and lakes become holes: the map takes every ring after the first for a hole. */
export function polygons(rings: Ring[]): Ring[][] {
  if (!rings.length) return []
  const sizes = rings.map(area), turn = Math.sign(sizes.reduce((a, b) => (Math.abs(b) > Math.abs(a) ? b : a)))
  const outer = rings.filter((_, i) => Math.sign(sizes[i]!) === turn), holes = rings.filter((_, i) => Math.sign(sizes[i]!) === -turn)
  return outer.map((o, i) => [o, ...holes.filter((h) => outer.findIndex((x) => inside(h[0]!, x)) === i)])
}

export interface Lit { area: number; service: Service; until: number }
const LEAST_MS = 5000, MOST_MS = 20_000
/** Adds a channel that has just been heard. An area keeps one light, with the colour of whoever spoke last. */
export function light(lit: Lit[], areas: Areas, c: { systemId: number; tgid: number; service: Service; durationMs: number }, now: number): Lit[] {
  const at = areas.talkgroups[`${c.systemId}:${c.tgid}`]
  if (at === undefined || !areas.areas[at]) return lit
  const was = lit.find((l) => l.area === at)
  return [...lit.filter((l) => l.area !== at && l.until > now), { area: at, service: c.service, until: Math.max(was?.until ?? 0, now + Math.min(MOST_MS, Math.max(LEAST_MS, c.durationMs))) }]
}
