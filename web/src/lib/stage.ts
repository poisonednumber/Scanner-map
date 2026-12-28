/** How far along an incident is, and what was said to make it so. */
import { turns } from './call'
import type { Speaker } from './names.svelte'
import type { Call, Incident, IncidentEvent, IncidentStatus, IncidentUnit } from './types'

export interface Step { key: IncidentStatus; name: string; at: number | null; state: 'done' | 'now' | 'ahead' | 'likely' }
export interface Quote { call: Call; who: Speaker | null; text: string }

const STEPS: [IncidentStatus, string, string][] = [
  ['dispatched', 'Sent', 'Units sent'], ['en_route', 'En route', 'Units en route'], ['on_scene', 'On scene', 'Units on scene'], ['under_control', 'Under control', 'Under control'],
]
const first = (list: (number | null)[]) => list.reduce<number | null>((a, b) => (b !== null && (a === null || b < a) ? b : a), null)

/** Crews mostly press a button when they arrive, and nobody hears it. Those who do say so nearly all say it sooner than this. */
export const LIKELY_AFTER_MS = 10 * 60_000
type Going = Pick<IncidentUnit, 'status' | 'dispatchedAt' | 'enRouteAt' | 'clearedAt'>

/** Whether a unit must be there by now although it never said so. A guess, and shown as one. */
export const likelyThere = (u: Going, now: number) => {
  const sent = u.dispatchedAt ?? u.enRouteAt
  return !u.clearedAt && (u.status === 'dispatched' || u.status === 'en_route') && sent !== null && now - sent >= LIKELY_AFTER_MS
}
export const someLikelyThere = (i: Pick<Incident, 'status' | 'units'>, now: number) => (i.status === 'dispatched' || i.status === 'en_route') && i.units.some((u) => likelyThere(u, now))

/** The event that brought the incident to where it is now. */
export const reached = (i: Pick<Incident, 'status'>, events: IncidentEvent[]): IncidentEvent | undefined => {
  const text = STEPS.find((s) => s[0] === i.status)?.[2]
  return text ? events.findLast((e) => e.kind === 'status' && e.text === text) : undefined
}

export function steps(i: Pick<Incident, 'status' | 'units'>, events: IncidentEvent[], now = 0): Step[] {
  const here = STEPS.findIndex((s) => s[0] === i.status), likely = someLikelyThere(i, now), closed = i.status === 'closed'
  const byUnits: Partial<Record<IncidentStatus, number | null>> = {
    dispatched: first(i.units.map((u) => u.dispatchedAt)), en_route: first(i.units.map((u) => u.enRouteAt)), on_scene: first(i.units.map((u) => u.onSceneAt)),
  }
  return STEPS.map(([key, name, text], n) => {
    const at = events.find((e) => e.kind === 'status' && e.text === text)?.at ?? byUnits[key] ?? null
    // Radio talk skips steps: "under control" can be the first thing heard after the dispatch.
    const state = closed ? (at === null ? 'ahead' : 'done') : n < here ? 'done' : n === here ? 'now' : likely && key === 'on_scene' ? 'likely' : 'ahead'
    return { key, name, at, state }
  })
}

/** What crews reported along the way, newest last. */
export const milestones = (events: IncidentEvent[]) => events.filter((e) => e.kind === 'progress')

const TELLING = /under control|knock\w*|(?:fire|fires?'?s?) (?:is )?out|extinguished|in custody|detained|secure|code (?:4|four)|\bno (?:ems|medics?|medical|ambulance|fire department)|water on/i
const SCENE = /\b(?:on|at)(?: the)? scene|arriv|side alpha|nothing (?:showing|evident)/i
const LONGEST = 220

/** The sentence that says so, with the one after it, and who said it. */
export function quote(i: Pick<Incident, 'status'>, event: IncidentEvent | undefined, calls: Call[]): Quote | null {
  const call = event?.callId ? calls.find((c) => c.id === event.callId) : undefined
  const words = i.status === 'under_control' ? TELLING : i.status === 'on_scene' ? SCENE : null
  if (!call || !words) return null
  for (const t of turns(call)) {
    const said = t.text.match(/[^.!?]+[.!?]*\s*/g) ?? [], at = said.findIndex((s) => words.test(s))
    if (at < 0) continue
    let text = said[at]!.trim()
    for (const next of said.slice(at + 1)) { if (text.length + next.length > LONGEST) break; text += ` ${next.trim()}` }
    return { call, who: t.who, text }
  }
  return null
}

/** The note the rules write only repeats the title and the address. */
export const adds = (i: Pick<Incident, 'summary' | 'incidentType' | 'summaryByAi'>) => !!i.summary && i.summary !== i.incidentType && (!!i.summaryByAi || !/^[\w ,/()-]{3,60} at \d/i.test(i.summary))
