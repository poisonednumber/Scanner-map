import { describe, expect, test } from 'vitest'
import { adds, LIKELY_AFTER_MS, likelyThere, milestones, quote, reached, steps } from './stage'
import type { Call, IncidentEvent, IncidentUnit } from './types'

const event = (id: number, at: number, kind: string, text: string, callId: number | null = null): IncidentEvent => ({ id, incidentId: 1, at, kind, text, callId })
const unit = (u: Partial<IncidentUnit>): IncidentUnit => ({ unitId: 1, name: 'Truck 15', service: 'fire', status: 'dispatched', dispatchedAt: null, enRouteAt: null, onSceneAt: null, transportingAt: null, clearedAt: null, ...u })
const call = (id: number, parts: [number, string][]): Call => ({
  id, systemId: 1, transcript: parts.map((p) => p[1]).join(' '), segments: parts.map(([radioId, text], n) => ({ startMs: n * 5000, endMs: n * 5000 + 4000, text, radioId, confidence: 1 })),
  sources: parts.map(([radioId], n) => ({ radioId, posMs: n * 5000, alias: `Radio ${radioId}`, unit: null, lat: null, lon: null, emergency: false })),
}) as unknown as Call

describe('how far along an incident is', () => {
  const events = [event(1, 10, 'status', 'Units sent', 1), event(2, 50, 'progress', 'Fire knocked down', 2), event(3, 90, 'status', 'Under control', 3)]
  test('steps nobody spoke of are done all the same', () => {
    const s = steps({ status: 'under_control', units: [unit({ dispatchedAt: 10, onSceneAt: 40 })] }, events)
    expect(s.map((x) => [x.key, x.at, x.state])).toEqual([['dispatched', 10, 'done'], ['en_route', null, 'done'], ['on_scene', 40, 'done'], ['under_control', 90, 'now']])
  })
  test('a unit sent long ago is likely there, and shown as a guess', () => {
    const sent = unit({ dispatchedAt: 10 }), late = 10 + LIKELY_AFTER_MS
    expect([likelyThere(sent, late - 1), likelyThere(sent, late), likelyThere({ ...sent, clearedAt: 20 }, late), likelyThere({ ...sent, status: 'transporting' }, late)]).toEqual([false, true, false, false])
    expect(steps({ status: 'dispatched', units: [sent] }, events.slice(0, 1), late).map((x) => x.state)).toEqual(['now', 'ahead', 'likely', 'ahead'])
    expect(steps({ status: 'under_control', units: [sent] }, events, late).map((x) => x.state)).toEqual(['done', 'done', 'done', 'now'])
  })
  test('a closed one shows only what was heard', () => {
    expect(steps({ status: 'closed', units: [] }, events).map((x) => x.state)).toEqual(['done', 'ahead', 'ahead', 'done'])
  })
  test('the moment and the milestones', () => {
    expect(reached({ status: 'under_control' }, events)?.at).toBe(90)
    expect(reached({ status: 'pending' }, events)).toBeUndefined()
    expect(milestones(events).map((e) => e.text)).toEqual(['Fire knocked down'])
  })
  test('quotes the one who said it', () => {
    const c = call(3, [[7, 'Truck 15, command.'], [8, 'Go ahead.'], [7, 'Two story house. Mark the fire under control. Primary is negative.']])
    const q = quote({ status: 'under_control' }, events[2], [c])
    expect([q?.text, q?.call.id]).toEqual(['Mark the fire under control. Primary is negative.', 3])
    expect(quote({ status: 'under_control' }, event(4, 90, 'status', 'Under control'), [c])).toBeNull()
  })
  test('a note that repeats the title is left out', () => {
    expect(adds({ incidentType: 'Structure fire', summary: 'Fire alarm at 100 Sample Rd' })).toBe(false)
    expect(adds({ incidentType: 'Structure fire', summary: 'Chimney fire, everyone out' })).toBe(true)
    expect(adds({ incidentType: 'Structure fire', summary: 'Fire at 100 Sample Rd, now out', summaryByAi: true })).toBe(true)
    expect(adds({ incidentType: 'Fall', summary: null })).toBe(false)
  })
})
