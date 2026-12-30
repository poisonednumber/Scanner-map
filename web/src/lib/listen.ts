import type { Heard } from './radio.svelte'
import type { Channel } from './player.svelte'

/** Kept in hand against a line that stutters. */
const LEAD_S = 0.3
/** Further behind than this, what is late is dropped. */
const MOST_BEHIND_S = 2.5

/** When the next piece starts: after the one before, or a little later than now when that has run out. Null: too far behind, leave it out. */
export function startAt(now: number, end: number): number | null {
  if (end - now > MOST_BEHIND_S) return null
  return end > now ? end : now + LEAD_S
}

/** The channel of a live call, for the keys that hold or avoid one. */
export const channelOf = (c: Heard): Channel | null => (c.systemId === null ? null : { systemId: c.systemId, tgid: c.tgid, label: c.label })
