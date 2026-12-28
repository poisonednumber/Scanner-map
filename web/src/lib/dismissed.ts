import type { Problem } from './problems.svelte'

/** What somebody closed: when it was last seen, and whether it should ever come back. */
export interface Closed { seen: number; text: string; never: boolean }
export type ClosedList = Record<string, Closed>

/** Working for this long makes the next failure a new one. Shorter is a restart or a flicker. */
const NEW_AFTER = 3_600_000

/** Closed ones stay closed while the same trouble lasts, also through restarts. */
export function stillClosed(closed: ClosedList, now: Problem[], at: number): ClosedList {
  const next = { ...closed }
  for (const p of now) {
    const c = next[p.key]
    if (!c || c.never) continue
    if (p.since - c.seen > NEW_AFTER) delete next[p.key]
    else next[p.key] = { ...c, seen: at }
  }
  return next
}
export function close(closed: ClosedList, list: Problem[], at: number, never = false): ClosedList {
  return { ...closed, ...Object.fromEntries(list.map((p) => [p.key, { seen: at, text: p.text, never: never || !!closed[p.key]?.never }])) }
}
