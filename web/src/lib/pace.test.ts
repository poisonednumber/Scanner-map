import { expect, test } from 'vitest'
import { paces, rate, type SystemPace } from './pace'

const system = (id: number, name: string, calls: number, signal: number | null = null, told = 0): SystemPace => ({ id, name, calls, signal, told, tells: signal !== null })

test('each system has its own numbers, as an average per minute', () => {
  expect(paces([system(1, 'Hartford', 10, 97.4, 10), system(2, 'Tillery', 65, 78, 60)], 5, true)).toEqual([
    { id: 1, name: 'Hartford', perMinute: 2, signal: 97, tells: true }, { id: 2, name: 'Tillery', perMinute: 13, signal: 78, tells: true }])
})

test('together, a system counts for as many calls as it has', () => {
  expect(paces([system(1, 'Hartford', 1, 100, 1), system(2, 'Tillery', 3, 60, 3), system(3, 'Oak', 6)], 1, false)).toEqual([{ id: 0, name: '', perMinute: 10, signal: 70, tells: true }])
})

test('a single system needs no name, and one that never tells its signal has none', () => {
  expect(paces([system(1, 'Hartford', 3)], 1, true)).toEqual([{ id: 0, name: '', perMinute: 3, signal: null, tells: false }])
  expect(paces([], 1, true)).toEqual([{ id: 0, name: '', perMinute: 0, signal: null, tells: false }])
})

test('with many systems the busiest are shown', () => {
  const many = Array.from({ length: 12 }, (_, i) => system(i + 1, `S${i + 1}`, i))
  expect(paces(many, 1, true).map((p) => p.id)).toEqual([7, 8, 9, 10, 11, 12])
})

test('small rates keep a decimal', () => {
  expect([0, 0.24, 9.94, 9.96, 13.4].map(rate)).toEqual(['0', '0.2', '9.9', '10', '13'])
})
