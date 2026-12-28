import type { AlertRule } from './types'

/** Kept apart from the colours of the services and priorities, and readable on light, dark and photo maps. */
export const placeColours = [
  { name: 'Violet', hex: '#a970ff' }, { name: 'Lime', hex: '#7fbf1f' }, { name: 'Cyan', hex: '#16b8cf' },
  { name: 'Pink', hex: '#ff4f9a' }, { name: 'Tan', hex: '#c49a6c' }, { name: 'Grey', hex: '#93a1ab' },
] as const
export interface Place { lat: number; lon: number; radiusM: number; name: string; colour: string }

const METRES = 111_320
/** On the ground, close enough at the size of a county. */
export const metres = (a: { lat: number; lon: number }, b: { lat: number; lon: number }) => Math.hypot(a.lat - b.lat, (a.lon - b.lon) * Math.cos((a.lat * Math.PI) / 180)) * METRES
export const inside = (list: Place[], lat: number, lon: number) => list.some((p) => metres(p, { lat, lon }) <= p.radiusM)

const known = (c?: string) => placeColours.some((p) => p.hex === c)
/** The first colour no other place has; once all are taken they go round again. */
function free(taken: string[]): string {
  const uses = (hex: string) => taken.filter((t) => t === hex).length
  return placeColours.map((c) => c.hex).reduce((best, hex) => (uses(hex) < uses(best) ? hex : best))
}
/** The colour of every alert that watches a place, by its id. Alerts turned off keep theirs. */
export function coloursOf(rules: AlertRule[]): Map<number, string> {
  const near = rules.filter((r) => r.match.near && r.id !== undefined).toSorted((a, b) => a.id! - b.id!)
  const out = new Map(near.filter((r) => known(r.colour)).map((r) => [r.id!, r.colour!]))
  for (const r of near) if (!out.has(r.id!)) out.set(r.id!, free([...out.values()]))
  return out
}
export const nextColour = (rules: AlertRule[]) => free([...coloursOf(rules).values()])
export function placesOf(rules: AlertRule[]): Place[] {
  const colours = coloursOf(rules)
  return rules.filter((r) => r.enabled && r.match.near).map((r) => ({ ...r.match.near!, name: r.name, colour: colours.get(r.id!)! }))
}
