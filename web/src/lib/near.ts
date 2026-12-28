// What is going on around a person. Worked out here, so where they are never leaves their device.
import { polygons } from './areas'
import { metres } from './places'
import type { Areas, Call, Incident, Placement, Priority, Service } from './types'

export interface Spot { lat: number; lon: number }
export interface Nearby {
  key: string; call: number | null; incident: number | null; title: string; place: string; at: number; open: boolean
  priority: Priority | null; service: Service; away: number; side: string; lat: number; lon: number
  /** The pin stands for a street or an area rather than one address. */
  rough: boolean
}
/** How far back something can have started and still be going on. */
export const RECENT_HOURS = 3
/** Close enough to be the thing somebody is looking at. */
export const IN_SIGHT_M = 800
const ROUGH_M = 300
/** Further than this isn't near by anybody's measure. */
const FAR_M = 40_000
// One that's over, or old, has to be this much closer to be the likelier answer.
const OVER_M = 500, PER_MINUTE_M = 8

const sides = ['north', 'northeast', 'east', 'southeast', 'south', 'southwest', 'west', 'northwest']
export function sideOf(me: Spot, to: Spot): string {
  const east = (to.lon - me.lon) * Math.cos((me.lat * Math.PI) / 180), north = to.lat - me.lat
  return sides[Math.round(((Math.atan2(east, north) * 180) / Math.PI + 360) / 45) % 8]!
}
/** Every open incident and recent call with a place, closest first. What was heard several times about one place is shown once. */
export function nearby(me: Spot, incidents: Incident[], calls: Call[], now: number): Nearby[] {
  const where = (p: Placement) => ({ place: p.label, away: metres(me, p), side: sideOf(me, p), lat: p.lat, lon: p.lon, rough: p.radiusM > ROUGH_M })
  const open = incidents.filter((i) => i.placement && !i.closedAt)
  const shown = new Set(open.map((i) => i.id)), ended = new Set<number>()
  const alone = calls.filter((c) => c.placement && c.startedAt > now - RECENT_HOURS * 3.6e6).toSorted((a, b) => b.startedAt - a.startedAt).filter((c) => {
    if (c.incidentId === null) return true
    if (shown.has(c.incidentId) || ended.has(c.incidentId)) return false
    ended.add(c.incidentId)
    return true
  })
  const said = new Set<string>()
  return [
    ...open.map((i): Nearby => ({ key: `i${i.id}`, call: null, incident: i.id, title: i.incidentType, at: i.openedAt, open: true, priority: i.priority, service: i.service, ...where(i.placement!) })),
    ...alone.map((c): Nearby => ({ key: `c${c.id}`, call: c.id, incident: null, title: c.incidentType || c.tgName || c.tgLabel, at: c.startedAt, open: false, priority: c.priority, service: c.service, ...where(c.placement!) })),
  ].filter((n) => {
    const same = `${n.title}|${n.place}`
    return n.away <= FAR_M && !said.has(same) && !!said.add(same)
  }).sort((a, b) => a.away - b.away)
}
/** The one somebody most likely has in front of them: close, still going on, and new. */
export function likeliest(list: Nearby[], now: number): Nearby | null {
  const score = (n: Nearby) => n.away + (n.open ? 0 : OVER_M) + (Math.max(0, now - n.at) / 60_000) * PER_MINUTE_M
  const sight = list.filter((n) => n.away <= IN_SIGHT_M)
  return sight.length ? sight.reduce((a, b) => (score(b) < score(a) ? b : a)) : (list[0] ?? null)
}
/** Whether a place lies in the counties covered; null when their outlines aren't known. */
export function covered(areas: Areas | null, me: Spot): boolean | null {
  const counties = areas?.areas.filter((a) => a.kind === 'county' && a.rings.length) ?? []
  if (!counties.length) return null
  const within = (ring: [number, number][]) => ring.reduce((odd, a, i) => { const b = ring[(i + 1) % ring.length]!; return a[1] > me.lat !== b[1] > me.lat && me.lon < ((b[0] - a[0]) * (me.lat - a[1])) / (b[1] - a[1]) + a[0] ? !odd : odd }, false)
  return counties.some((c) => polygons(c.rings).some(([outer, ...holes]) => within(outer!) && !holes.some(within)))
}
