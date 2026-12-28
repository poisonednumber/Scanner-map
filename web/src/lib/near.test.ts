import { expect, test } from 'vitest'
import { covered, likeliest, nearby, sideOf } from './near'
import type { Areas, Call, Incident } from './types'

const me = { lat: 39, lon: -77 }, now = 1_800_000_000_000, MIN = 60_000
const at = (north: number, east: number, radiusM = 20) => ({ lat: 39 + north / 111_320, lon: -77 + east / (111_320 * Math.cos((39 * Math.PI) / 180)), label: `${north} ${east}`, radiusM })
const incident = (id: number, north: number, east: number, minutes: number, more = {}) => ({ id, incidentType: `Incident ${id}`, openedAt: now - minutes * MIN, closedAt: null, priority: 'p2', service: 'fire', placement: at(north, east), ...more }) as unknown as Incident
const call = (id: number, north: number, east: number, minutes: number, incidentId: number | null = null) => ({ id, incidentType: `Call ${id}`, startedAt: now - minutes * MIN, incidentId, priority: null, service: 'police', placement: at(north, east) }) as unknown as Call

test('lists what is around, closest first, with where to look', () => {
  const list = nearby(me, [incident(1, 3000, 0, 5), incident(2, 0, -200, 5)], [call(9, 700, 700, 20)], now)
  expect(list.map((n) => [n.key, n.side, Math.round(n.away)])).toEqual([['i2', 'west', 200], ['c9', 'northeast', 990], ['i1', 'north', 3000]])
})
test('an incident counts once, and old calls or ones without a place not at all', () => {
  const lost = { ...call(5, 0, 0, 5), placement: null } as Call
  const list = nearby(me, [incident(1, 100, 0, 5), incident(3, 1, 0, 5, { placement: null })], [call(7, 100, 0, 5, 1), call(8, 200, 0, 30, 2), call(10, 200, 0, 20, 2), call(11, 50, 0, 200), lost], now)
  expect(list.map((n) => n.key)).toEqual(['i1', 'c10'])
})
test('one event heard again and again is one line, and far away is not near', () => {
  const again = { ...call(7, 100, 0, 9), incidentType: 'Incident 1' } as Call
  expect(nearby(me, [incident(1, 100, 0, 5), incident(2, 90_000, 0, 5)], [again, call(8, 300, 0, 40), { ...call(9, 300, 0, 10), incidentType: 'Call 8' } as Call], now).map((n) => n.key)).toEqual(['i1', 'c9'])
})
test('the likeliest one in sight is still going on, not just the nearest', () => {
  const list = nearby(me, [incident(1, 450, 0, 4)], [call(9, 150, 0, 120)], now)
  expect(list[0]!.key).toBe('c9')
  expect(likeliest(list, now)!.key).toBe('i1')
  // With nothing in sight it's simply the closest.
  expect(likeliest(nearby(me, [incident(1, 9000, 0, 1)], [call(9, 5000, 0, 100)], now), now)!.key).toBe('c9')
  expect(likeliest([], now)).toBeNull()
})
test('knows which way every side is', () => {
  expect([[1, 0], [1, 1], [0, 1], [-1, 1], [-1, 0], [-1, -1], [0, -1], [1, -1]].map(([n, e]) => sideOf(me, at(n! * 500, e! * 500)))).toEqual(['north', 'northeast', 'east', 'southeast', 'south', 'southwest', 'west', 'northwest'])
})
test('tells inside the counties from outside, and says when it cannot', () => {
  const box = (x: number, y: number, s: number): [number, number][] => [[x, y], [x + s, y], [x + s, y + s], [x, y + s]]
  const areas = (kind: string) => ({ areas: [{ name: 'A', kind, rings: [box(-78, 38, 2)] }], talkgroups: {} }) as Areas
  expect(covered(areas('county'), me)).toBe(true)
  expect(covered(areas('county'), { lat: 45, lon: -77 })).toBe(false)
  expect(covered(areas('town'), me)).toBeNull()
  expect(covered(null, me)).toBeNull()
})
