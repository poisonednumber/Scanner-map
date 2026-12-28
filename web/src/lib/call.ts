import { speaker, type Speaker } from './names.svelte'
import type { Call, CallSource, Segment } from './types'
import { incidentStatuses } from './vocab'

/** Below these, in percent of the voice that arrived whole, words go missing. */
const POOR = 75, WEAK = 90
export const reception = (signal: number | null | undefined): 'poor' | 'weak' | null => signal == null || signal >= WEAK ? null : signal < POOR ? 'poor' : 'weak'

type Spoken = Pick<Call, 'sources'> & Partial<Pick<Call, 'systemId'>>
export interface Turn { radioId: number | null; who: Speaker | null; slot: number; startMs: number; endMs: number; text: string }

/** Who keyed up last before this moment. */
export function sourceAt(sources: CallSource[], ms: number): CallSource | undefined {
  let best: CallSource | undefined
  for (const s of sources) if (s.posMs <= ms && (!best || s.posMs >= best.posMs)) best = s
  return best
}
/** Who is talking at this moment of the recording. */
export const talking = (c: Spoken, ms: number): Speaker | null => speaker(sourceAt(c.sources, ms) ?? c.sources[0], c.systemId)
/** Everyone heard on a call, once each, in order. */
export function speakers(c: Spoken): Speaker[] {
  const out: Speaker[] = []
  for (const s of c.sources) { const w = speaker(s, c.systemId); if (w && !out.some((x) => x.name === w.name)) out.push(w) }
  return out
}

const NEAR_MS = 400
/** Joins pieces said by the same radio, and numbers the speakers in order of appearance. */
export function turns(c: Pick<Call, 'segments' | 'sources' | 'transcript'> & Partial<Pick<Call, 'systemId' | 'durationMs'>>): Turn[] {
  const list: Segment[] = c.segments.length ? c.segments : c.transcript ? [{ startMs: 0, endMs: c.durationMs ?? 0, text: c.transcript, radioId: null, confidence: null }] : []
  const slots = new Map<number, number>()
  const radioOf = (s: Segment): number | null => {
    if (s.radioId) return s.radioId
    // Speech to text doesn't know the radio; the recorder does, unless several spoke inside this one piece.
    const inside = new Set(c.sources.filter((x) => x.radioId > 0 && x.posMs > s.startMs + NEAR_MS && x.posMs < s.endMs - NEAR_MS).map((x) => x.radioId))
    const from = sourceAt(c.sources, s.startMs + NEAR_MS)?.radioId
    return inside.size && !(inside.size === 1 && inside.has(from ?? -1)) ? null : from || null
  }
  const out: Turn[] = []
  for (const s of list) {
    const radioId = radioOf(s), last = out.at(-1)
    if (last && last.radioId === radioId) { out[out.length - 1] = { ...last, text: `${last.text} ${s.text}`, endMs: s.endMs }; continue }
    if (radioId !== null && !slots.has(radioId)) slots.set(radioId, 1 + (slots.size % 4))
    const src = radioId === null ? null : (c.sources.find((x) => x.radioId === radioId) ?? { radioId, alias: null, unit: null })
    out.push({ radioId, who: speaker(src, c.systemId), slot: radioId === null ? 0 : slots.get(radioId)!, startMs: s.startMs, endMs: s.endMs, text: s.text })
  }
  return out
}
/** What to show where the words would be. */
export function words(c: Call): string {
  if (c.transcript) return c.transcript
  if (c.encrypted) return 'Encrypted, so there is nothing to hear.'
  return { received: 'Waiting to be written down…', transcribing: 'Writing down what was said…', analyzing: 'Working out what and where…', done: 'Nothing understandable was said.', skipped: 'Not written down.', failed: "Couldn't be written down." }[c.status]
}
/** Tones and all, for one line in a list. */
export const headline = (c: Call) => c.incidentType || c.summary || ''
export const statusName = (s: keyof typeof incidentStatuses) => incidentStatuses[s]

/** The words being said at this moment, a few at a time, for a caption. */
export function caption(c: Call, ms: number, max = 11): { who: Speaker | null; text: string } | null {
  const seg = c.segments.findLast((s) => s.startMs <= ms + 120)
  if (!seg) return c.segments.length || !c.transcript ? null : { who: talking(c, ms), text: '' }
  if (ms > seg.endMs + 1500) return null
  const all = seg.text.split(/\s+/).filter(Boolean), part = Math.max(0, Math.min(0.999, (ms - seg.startMs) / Math.max(1, seg.endMs - seg.startMs)))
  const page = Math.floor((part * all.length) / max)
  const turn = turns(c).findLast((t) => t.startMs <= seg.startMs)
  return { who: turn?.who ?? talking(c, ms), text: all.slice(page * max, (page + 1) * max).join(' ') }
}
