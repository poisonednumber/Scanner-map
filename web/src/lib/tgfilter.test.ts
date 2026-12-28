import { expect, test } from 'vitest'
import { matches, noFilter, sorted, tally, type Filter } from './talkgroups'
import type { Talkgroup } from './types'

const tg = (tgid: number, more: Partial<Talkgroup> = {}): Talkgroup => ({ systemId: 1, tgid, label: `Channel ${tgid}`, name: '', tag: '', group: '', service: 'fire', role: 'dispatch', area: '', transcribe: true, map: true, cad: true, muted: false, lastCallAt: 5, calls24h: 0, ...more })
const list = [tg(1, { calls24h: 4, name: 'North Fire Dispatch' }), tg(2, { service: 'police', label: 'TG 2', transcribe: false }), tg(3, { service: 'police', lastCallAt: null, muted: true, map: false }), tg(4, { systemId: 2, calls24h: 9, lastCallAt: 90 })]
const ids = (f: Partial<Filter>) => list.filter((t) => matches(t, { ...noFilter, ...f })).map((t) => t.tgid)

test('every button narrows the list, and they add up', () => {
  expect(ids({})).toEqual([1, 2, 3, 4])
  expect(ids({ services: ['police'] })).toEqual([2, 3])
  expect(ids({ services: ['police', 'fire'] })).toEqual([1, 2, 3, 4])
  expect([ids({ look: 'heard' }), ids({ look: 'never' }), ids({ look: 'unnamed' }), ids({ look: 'silent' }), ids({ look: 'unmapped' }), ids({ look: 'hidden' })]).toEqual([[1, 4], [3], [2], [2], [3], [3]])
  expect(ids({ services: ['police'], look: 'hidden' })).toEqual([3])
  expect([ids({ system: 2 }), ids({ role: 'dispatch', system: 1 })]).toEqual([[4], [1, 2, 3]])
  expect(ids({ q: 'dispatch north' })).toEqual([1])
})
test('counts say what a button would show', () => {
  const t = tally(list, { ...noFilter, services: ['police'] })
  expect([t.services.get('fire'), t.services.get('police'), t.looks.get('hidden'), t.looks.get('heard')]).toEqual([2, 2, 1, undefined])
})
test('sorts four ways', () => {
  const order = (by: Parameters<typeof sorted>[1]) => sorted(list, by).map((t) => t.tgid)
  expect([order('busy'), order('recent'), order('number'), order('name')]).toEqual([[4, 1, 2, 3], [4, 1, 2, 3], [1, 2, 3, 4], [1, 3, 4, 2]])
})
