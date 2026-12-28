import { expect, test } from 'vitest'
import type { Unit } from './types'
import { placed } from './whereabouts'
const now = 100_000_000, unit = (o: Partial<Unit>) => ({ lat: 1, lon: 2, locSource: 'scene', status: 'dispatched', locAt: now - 60_000, ...o }) as Unit
test('an old spot is not where a unit sent somewhere new comes from', () => {
  expect(placed(unit({}), now)).toBe(true)
  expect(placed(unit({ locAt: now - 3 * 3_600_000 }), now)).toBe(false)
  expect(placed(unit({ locAt: now - 3 * 3_600_000, status: 'en_route' }), now)).toBe(false)
  expect(placed(unit({ lat: null, locAt: null }), now)).toBe(false)
})
test('a unit that stays at a scene, or leaves it for a hospital, keeps its spot', () => {
  for (const status of ['on_scene', 'transporting'] as const) expect(placed(unit({ locAt: now - 3 * 3_600_000, status }), now)).toBe(true)
  expect(placed(unit({ locAt: now - 3 * 3_600_000, status: 'on_scene', locSource: 'gps' }), now)).toBe(false)
})
