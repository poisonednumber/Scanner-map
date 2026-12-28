/** From the server: what came in over the chosen minutes, for each system heard in the last hour. */
export interface SystemPace { id: number; name: string; calls: number; signal: number | null; told: number; tells: boolean }
export interface Pace { id: number; name: string; perMinute: number; signal: number | null; tells: boolean }

/** More don't fit next to a clock. */
const MOST = 6

/** How busy the radio is and how well it comes in, for each system or all together. */
export function paces(systems: SystemPace[], minutes: number, apart: boolean): Pace[] {
  if (apart && systems.length > 1) {
    const busiest = new Set(systems.toSorted((a, b) => b.calls - a.calls).slice(0, MOST))
    return systems.filter((s) => busiest.has(s)).map((s) => ({ id: s.id, name: s.name, perMinute: s.calls / minutes, signal: s.signal === null ? null : Math.round(s.signal), tells: s.tells }))
  }
  const sum = (of: (s: SystemPace) => number) => systems.reduce((n, s) => n + of(s), 0)
  const told = sum((s) => s.told)
  return [{ id: 0, name: '', perMinute: sum((s) => s.calls) / minutes, signal: told ? Math.round(sum((s) => (s.signal ?? 0) * s.told) / told) : null, tells: systems.some((s) => s.tells) }]
}
export const rate = (n: number) => String(n < 9.95 ? Math.round(n * 10) / 10 : Math.round(n))
