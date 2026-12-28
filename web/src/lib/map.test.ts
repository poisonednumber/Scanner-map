import { expect, test } from 'vitest'
import { AREA, cut, direct, type Plan, type Shot } from './director'
import { newest } from './newest'
import { inside } from './places'
import { within } from './format'
import { lastBefore, LINGER_MS, moment, slices } from './replay'
import type { Call, Incident, Replay, Unit } from './types'
const place = { lat: 1, lon: 2, label: 'Main St' }
const inc = (id: number, priority: string, updatedAt: number, extra = {}) => ({ id, priority, updatedAt, openedAt: 0, closedAt: null, placement: place, incidentType: 'x', address: null, units: [], ...extra }) as unknown as Incident
const shot = (key: string, score: number): Shot => ({ key, score, lat: 0, lon: 0, title: '', sub: '' })
test('the camera goes to a life threat before older or lesser things, and rests when quiet', () => {
  const now = 1_000_000
  expect(direct([inc(1, 'p3', now), inc(2, 'p1', now - 60_000)], [], now)?.key).toBe('i2')
  expect(direct([], [], now)).toBeNull()
  expect(direct([inc(1, 'p1', now, { placement: null })], [{ id: 9, startedAt: now, placement: place, incidentId: null, priority: null } as unknown as Call], now)?.key).toBe('c9')
})
test('when nothing is new the camera tours what is open and heard lately, and leaves for news', () => {
  const now = 100_000_000, call = (id: number, age: number, extra = {}) => ({ id, startedAt: now - age, placement: place, incidentId: null, priority: null, tgLabel: 'x', ...extra }) as unknown as Call
  const open = [inc(1, 'p3', now - 3_000_000), inc(2, 'p1', now - 2_000_000)], calls = [call(9, 1_000_000), call(8, 90_000_000), call(7, 1000, { incidentId: 1 })]
  const seen = new Map<string, number>(), stops: string[] = []
  for (let t = 1; t <= 4; t++) { const s = direct(open, calls, now, seen)!; expect(s.tour).toBe(true); seen.set(s.key, t); stops.push(s.key) }
  expect(stops).toEqual(['i2', 'i1', 'c9', 'i2'])
  const tour = { ...shot('a', 0), tour: true }
  expect(cut(tour, 0, { ...shot('b', 0), tour: true }, 15_000)).toBe(false)
  expect(cut(tour, 0, { ...shot('b', 0), tour: true }, 22_000)).toBe(true)
  expect(cut(tour, 0, shot('b', 1), 5000)).toBe(true)
})
test('the wall screen does what its settings say', () => {
  const now = 100_000_000, plan = (o: Partial<Plan>): Plan => ({ quiet: 'tour', round: false, least: 'p4', ...o })
  const old = inc(1, 'p2', now - 3_000_000), heard = { id: 9, startedAt: now - 1_000_000, placement: place, incidentId: null, priority: null, tgLabel: 'x' } as unknown as Call
  const go = (p: Partial<Plan>, current: Shot | null = null, incidents = [old]) => direct(incidents, [heard], now, new Map([['i1', 5]]), plan(p), current)?.key
  expect(go({})).toBe('c9')
  expect(go({ quiet: 'open' })).toBe('i1')
  // With the time filter at a quarter of an hour neither has a pin, so there is nowhere to go.
  expect(go({ since: now - 900_000 })).toBeUndefined()
  expect(go({ since: now - 2_000_000 }, null, [])).toBe('c9')
  expect(go({ quiet: 'open', round: true })).toBe(AREA.key)
  expect(go({ quiet: 'area' })).toBe(AREA.key)
  expect(go({ quiet: 'stay' })).toBe(AREA.key)
  expect(go({ quiet: 'stay' }, shot('i7', 3))).toBe('i7')
  const minor = inc(2, 'p3', now), serious = inc(3, 'p2', now, { placement: { ...place, lat: 5 } })
  expect(go({ quiet: 'area', least: 'p2' }, null, [minor])).toBe(AREA.key)
  expect(go({ quiet: 'area', least: 'p2' }, null, [minor, serious])).toBe('i3')
  // A lesser call by an alert place goes before a serious one elsewhere only when it weighs enough.
  const home = [{ lat: 1, lon: 2, radiusM: 500, name: 'Home', colour: '' }]
  expect(go({ near: (a, b) => inside(home, a, b) }, null, [inc(4, 'p2', now), inc(5, 'p1', now, { placement: { ...place, lat: 5 } })])).toBe('i4')
})
test('dimming runs past midnight', () => {
  expect([within(23 * 60, '22:00', '06:00'), within(300, '22:00', '06:00'), within(360, '22:00', '06:00'), within(720, '22:00', '06:00'), within(720, '09:00', '17:00')]).toEqual([true, true, false, false, true])
})
test('rings go to the newest pins, incidents and calls together', () => {
  const call = (id: number, startedAt: number, extra = {}) => ({ id, startedAt, placement: place, priority: null, service: 'fire', ...extra }) as unknown as Call
  const list = newest([inc(1, 'p1', 0, { openedAt: 50 }), inc(2, 'p2', 0, { openedAt: 10 })], [call(5, 40), call(6, 90, { placement: null }), call(7, 60)], 3)
  expect(list.map((p) => p.key)).toEqual(['c7', 'i1', 'c5'])
})
test('the camera holds a shot unless something much bigger happens', () => {
  expect(cut(shot('a', 10), 0, shot('b', 15), 6000)).toBe(false)
  expect(cut(shot('a', 10), 0, shot('b', 30), 6000)).toBe(true)
  expect(cut(shot('a', 10), 0, shot('b', 5), 15_000)).toBe(true)
  expect(cut(shot('a', 10), 0, null, 15_000)).toBe(true)
  expect(cut(null, 0, null, 15_000)).toBe(false)
})
test('replay shows calls for a while and units where they were last heard', () => {
  const r = { calls: [{ id: 1, startedAt: 1000 }, { id: 2, startedAt: 5000 }], incidents: [{ id: 1, openedAt: 2000, closedAt: 4000 }], tracks: [{ unit: { id: 7 } as Unit, points: [{ at: 1000, lat: 1 }, { at: 3000, lat: 2 }] }] } as unknown as Replay
  const a = moment(r, 3500)
  expect([a.calls.map((c) => c.id), a.incidents.length, a.units[0]?.lat]).toEqual([[1], 1, 2])
  expect(moment(r, 5000).incidents).toEqual([])
  expect(moment(r, 1000 + LINGER_MS).calls.map((c) => c.id)).toEqual([2])
  expect(moment(r, 0).units).toEqual([])
})
test('finding a moment and counting slices', () => {
  expect([0, 1, 5, 9].map((t) => lastBefore([{ at: 1 }, { at: 5 }], t))).toEqual([-1, 0, 1, 1])
  expect(slices([{ at: 0, calls: 1 }, { at: 5, calls: 3 }, { at: 9, calls: 1 }, { at: 10, calls: 7 }], 0, 10, 2)).toEqual([1, 4])
})
