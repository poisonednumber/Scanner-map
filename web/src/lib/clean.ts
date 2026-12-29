import type { ServerChannel } from './types'
const DAY_MS = 86_400_000
/** Which channels a button ticks. Never one that somebody made, or that the bot uses for something else. */
export type Pick = 'stale' | 'empty' | 'quiet'
export function suggested(all: ServerChannel[], pick: Pick, days: number, now: number): string[] {
  const fits = (c: ServerChannel) => {
    if (pick === 'stale') return !!c.stale
    if (pick === 'empty') return c.lastPost === null
    const last = c.lastPost ?? c.made
    return last !== null && now - last > days * DAY_MS
  }
  return all.filter((c) => c.forCalls && !c.inUse && fits(c)).map((c) => c.id)
}
/** Groups that hold nothing but ticked channels: they'd be left empty. An empty one goes only when it's ticked itself. */
export function emptied(all: ServerChannel[], ticked: ReadonlySet<string>): string[] {
  return all.filter((g) => g.kind === 'group').filter((g) => {
    const inside = all.filter((c) => c.group === g.id)
    return inside.length > 0 && inside.every((c) => ticked.has(c.id) && !c.inUse)
  }).map((g) => g.id)
}
