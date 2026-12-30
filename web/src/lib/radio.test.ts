import { expect, test } from 'vitest'
import { startAt } from './listen'

test('live sound follows on without gaps, starts with a little in hand, and never falls far behind', () => {
  expect(startAt(10, 10.2)).toBe(10.2)
  expect(startAt(10, 4)).toBeCloseTo(10.3)
  expect(startAt(10, 13)).toBeNull()
})
