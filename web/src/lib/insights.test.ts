import { expect, test } from 'vitest'
import { insightsView } from './insights'

test('a link opens its part of Insights, and a strange one opens the first', () => {
  expect(['accuracy', 'earlier', null, 'nonsense'].map(insightsView)).toEqual(['accuracy', 'earlier', 'now', 'now'])
})
