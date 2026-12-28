import type { Call, Incident, Priority, Service } from './types'

export interface Newest { key: string; at: number; lat: number; lon: number; service: Service; priority: Priority | null; open: boolean }
/** The latest pins on the map, newest first: open incidents by when they opened, calls by when they were heard. */
export function newest(incidents: Incident[], calls: Call[], n: number): Newest[] {
  return [
    ...incidents.flatMap((i): Newest[] => (i.placement ? [{ key: `i${i.id}`, at: i.openedAt, lat: i.placement.lat, lon: i.placement.lon, service: i.service, priority: i.priority, open: true }] : [])),
    ...calls.flatMap((c): Newest[] => (c.placement ? [{ key: `c${c.id}`, at: c.startedAt, lat: c.placement.lat, lon: c.placement.lon, service: c.service, priority: c.priority, open: false }] : [])),
  ].sort((a, b) => b.at - a.at).slice(0, n)
}
