import { expect, test } from 'vitest'
import { light, polygons } from './areas'
import type { Areas } from './types'
type Ring = [number, number][]
const box = (x: number, y: number, s: number, back = false): Ring => { const r: Ring = [[x, y], [x, y + s], [x + s, y + s], [x + s, y], [x, y]]; return back ? r.toReversed() : r }
test('islands stand alone and lakes stay holes', () => {
  const land = box(0, 0, 10), lake = box(2, 2, 2, true), island = box(20, 0, 4), pond = box(21, 1, 1, true)
  expect(polygons([land, lake, island, pond])).toEqual([[land, lake], [island, pond]])
  expect(polygons([])).toEqual([])
})
test('an area lights up for as long as the call, within limits', () => {
  const areas: Areas = { areas: [{ name: 'A', kind: 'county', rings: [] }], talkgroups: { '1:5': 0, '1:7': 9 } }
  const c = { systemId: 1, tgid: 5, service: 'fire' as const, durationMs: 8000 }
  const one = light([], areas, c, 1000)
  expect(one).toEqual([{ area: 0, service: 'fire', until: 9000 }])
  expect(light([], areas, { ...c, durationMs: 100 }, 0)[0]!.until).toBe(5000)
  expect(light([], areas, { ...c, durationMs: 600_000 }, 0)[0]!.until).toBe(20_000)
  expect(light(one, areas, { ...c, service: 'ems', durationMs: 100 }, 2000)).toEqual([{ area: 0, service: 'ems', until: 9000 }])
  expect(light(one, areas, { ...c, tgid: 6 }, 2000)).toBe(one)
  expect(light(one, areas, { ...c, tgid: 7 }, 2000)).toBe(one)
})
