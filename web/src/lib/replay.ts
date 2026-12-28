import type { Call, Incident, Replay, TrackPoint, Unit } from './types'
/** How long a call stays on the map while a period is played back. */
export const LINGER_MS = 20 * 60_000
export const SPEEDS = [10, 30, 60, 120, 300]
/** Index of the last point at or before a moment, or -1. */
export function lastBefore(points: { at: number }[], at: number): number {
  let lo = 0, hi = points.length
  while (lo < hi) { const mid = (lo + hi) >> 1; if (points[mid]!.at <= at) lo = mid + 1; else hi = mid }
  return lo - 1
}
/** What the map looked like at one moment. */
export function moment(r: Replay, at: number): { calls: Call[]; incidents: Incident[]; units: Unit[] } {
  const units = r.tracks.flatMap(({ unit, points }): Unit[] => {
    const p: TrackPoint | undefined = points[lastBefore(points, at)]
    if (!p || at - p.at > 3 * LINGER_MS) return []
    return [{ ...unit, lat: p.lat, lon: p.lon, locAt: p.at, locSource: p.source, status: p.status, incidentId: p.incidentId, destLat: null, destLon: null, destLabel: null }]
  })
  return { calls: r.calls.filter((c) => c.startedAt <= at && c.startedAt > at - LINGER_MS), incidents: r.incidents.filter((i) => i.openedAt <= at && (i.closedAt ?? Infinity) > at), units }
}
/** Calls counted into equal slices of time, for the timeline. */
export function slices(counts: { at: number; calls: number }[], from: number, to: number, n: number): number[] {
  const out = new Array<number>(n).fill(0)
  for (const { at, calls } of counts) if (at >= from && at < to) out[Math.floor(((at - from) / (to - from)) * n)]! += calls
  return out
}
