import type { Call, Incident, Priority } from './types'
/** `tour`: nothing new here, shown because it is quiet. */
export interface Shot { key: string; lat: number; lon: number; title: string; sub: string; score: number; tour?: boolean }
const FRESH_MS = 90_000, BUSY_MS = 6 * 60_000, TOUR_CALLS_MS = 3 * 3.6e6, TOUR_CALLS = 8
const ofIncident = (i: Incident, score: number): Shot => ({ key: `i${i.id}`, lat: i.placement!.lat, lon: i.placement!.lon, title: i.incidentType, sub: i.address ?? i.placement!.label, score })
const ofCall = (c: Call, score: number): Shot => ({ key: `c${c.id}`, lat: c.placement!.lat, lon: c.placement!.lon, title: c.incidentType ?? c.tgLabel, sub: c.placement!.label, score })
/** The whole area, with nothing picked out. */
export const AREA: Shot = { key: 'all', lat: 0, lon: 0, title: '', sub: '', score: 0, tour: true }
export interface Plan { quiet: 'tour' | 'open' | 'area' | 'stay'; round: boolean; least: Priority; near?: (lat: number, lon: number) => boolean; since?: number }
const NEAR_TIMES = 3
export const shotOf = { incident: (i: Incident) => ofIncident(i, 0), call: (c: Call) => ofCall(c, 0) }
/** `since` is where the map's time filter starts: nothing older is visited, since there would be no pin to look at.
 * The most important thing on the map right now. When nothing is new: a tour of what is still open and the latest calls, `seen` longest ago first, or what the plan says. Null only when there is nothing at all. */
export function direct(incidents: Incident[], calls: Call[], now: number, seen: ReadonlyMap<string, number> = new Map(), plan: Plan = { quiet: 'tour', round: false, least: 'p4' }, current: Shot | null = null): Shot | null {
  const weight = { p1: 40, p2: 18, p3: 6, p4: 1 }
  const from = plan.since ?? 0
  const open = incidents.filter((i) => i.placement && !i.closedAt), ids = new Set(open.map((i) => i.id))
  const loose = calls.filter((c) => c.placement && !ids.has(c.incidentId ?? -1) && c.startedAt <= now && c.startedAt >= from)
  const news = [
    ...open.filter((i) => i.priority <= plan.least && now - i.updatedAt <= BUSY_MS).map((i) => ofIncident(i, weight[i.priority] * (1 - (now - i.updatedAt) / BUSY_MS) + Math.min(6, i.units.length))),
    ...loose.filter((c) => (c.priority ?? 'p4') <= plan.least && !c.incidentId && now - c.startedAt <= FRESH_MS).map((c) => ofCall(c, weight[c.priority ?? 'p4'] * (1 - (now - c.startedAt) / FRESH_MS))),
  ].map((s) => (plan.near?.(s.lat, s.lon) ? { ...s, score: s.score * NEAR_TIMES } : s)).sort((a, b) => b.score - a.score)
  if (news[0]) return news[0]
  if (plan.quiet === 'stay' && current) return { ...current, score: 0, tour: true }
  if (plan.quiet === 'area' || plan.quiet === 'stay') return AREA
  const recent = plan.quiet === 'open' ? [] : loose.filter((c) => now - c.startedAt <= TOUR_CALLS_MS).sort((a, b) => b.startedAt - a.startedAt).slice(0, TOUR_CALLS)
  const stops = [...open.filter((i) => i.updatedAt >= from).toSorted((a, b) => a.priority.localeCompare(b.priority) || b.updatedAt - a.updatedAt).map((i) => ofIncident(i, 0)), ...recent.map((c) => ofCall(c, 0))]
  if (plan.round && stops.length) stops.push(AREA)
  const first = stops.toSorted((a, b) => (seen.get(a.key) ?? 0) - (seen.get(b.key) ?? 0))[0]
  return first ? { ...first, tour: true } : null
}
/** Stays on a shot for a while: only something clearly bigger cuts in early. */
export function cut(current: Shot | null, since: number, best: Shot | null, now: number, hold = 14_000): boolean {
  if (!best) return current !== null && now - since > hold
  if (!current) return true
  if (best.key === current.key) return false
  if (best.tour) return now - since > hold * 1.5
  return now - since > hold || (best.score > current.score * 2 && now - since > 4000)
}
