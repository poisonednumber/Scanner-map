import { expect, test } from 'vitest'
import { oncePerIncident } from './pins'
import type { Placement } from './types'

const call = (id: number, incidentId: number | null, lat: number | null) => ({ id, incidentId, startedAt: id * 1000, placement: lat === null ? null : ({ lat, lon: -77 } as Placement) })
const ids = (l: { id: number }[]) => l.map((c) => c.id).sort()

test('one pin for a call that is read out twice', () => {
  const calls = [call(2, 7, 39), call(1, 7, 39.0001), call(3, 7, 39.05), call(4, null, 39), call(5, null, 39), call(6, 8, 39)]
  expect(ids(oncePerIncident(calls, null))).toEqual([1, 3, 4, 5, 6])
  expect(ids(oncePerIncident(calls, 2))).toEqual([2, 3, 4, 5, 6])
})
