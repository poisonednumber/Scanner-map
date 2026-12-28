import { afterEach, expect, test } from 'vitest'
import { fromPicker, nextDay, setTimezone, toPicker } from './format'

afterEach(() => setTimezone('not a zone'))
test('pickers speak the time of the site', () => {
  setTimezone('America/New_York')
  expect(fromPicker('2026-01-15T08:30')).toBe(Date.UTC(2026, 0, 15, 13, 30))
  expect(fromPicker('2026-07-15T08:30')).toBe(Date.UTC(2026, 6, 15, 12, 30))
  setTimezone('Asia/Kolkata')
  expect(fromPicker('2026-01-15T08:30')).toBe(Date.UTC(2026, 0, 15, 3, 0))
  expect(toPicker(Date.UTC(2026, 0, 15, 3, 0))).toBe('2026-01-15T08:30')
  expect(fromPicker('')).toBeNaN()
})
test('a day is 23 or 25 hours long when the clocks change', () => {
  setTimezone('America/New_York')
  const hours = (d: string) => (fromPicker(`${nextDay(d)}T00:00`) - fromPicker(`${d}T00:00`)) / 3_600_000
  expect([hours('2026-03-08'), hours('2026-11-01'), hours('2026-12-31')]).toEqual([23, 25, 24])
})
