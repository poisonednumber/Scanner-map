/** Which calls get a pin of their own. */
import { metres } from './places'
import type { Call } from './types'

const SAME_SPOT_M = 100

/** A dispatch is often read out again on the working channel. That is one incident, so one pin: the first call, or the one that is open. */
export function oncePerIncident<T extends Pick<Call, 'id' | 'incidentId' | 'placement' | 'startedAt'>>(calls: T[], open: number | null): T[] {
  const kept = new Map<number, T[]>(), out: T[] = []
  for (const c of calls.toSorted((a, b) => Number(b.id === open) - Number(a.id === open) || a.startedAt - b.startedAt || a.id - b.id)) {
    if (!c.incidentId || !c.placement) { out.push(c); continue }
    const there = kept.get(c.incidentId) ?? []
    if (there.some((k) => metres(k.placement!, c.placement!) <= SAME_SPOT_M)) continue
    kept.set(c.incidentId, [...there, c]); out.push(c)
  }
  return out
}
