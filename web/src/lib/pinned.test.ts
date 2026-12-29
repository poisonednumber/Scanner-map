import { expect, test } from 'vitest'
import { moved, pinRows } from './pinned'
const names = (pinned: string[], groups: string[] | null) => pinRows(pinned, groups).map((r) => `${r.pinned ? '*' : ''}${r.name}${r.missing ? '?' : ''}`)
test('pinned groups come first, in their own order', () => {
  expect(names(['Rules', 'northcom'], ['Fire', 'Northcom', 'Rules', 'Police'])).toEqual(['*Rules', '*northcom', 'Fire', 'Police'])
  expect(names(['Gone'], ['Fire'])).toEqual(['*Gone?', 'Fire'])
  expect(names(['Rules'], null)).toEqual(['*Rules'])
})
test('the overflow of a group goes along with it', () => {
  expect(names([], ['Fire', 'Fire 2', 'District 5'])).toEqual(['Fire', 'District 5'])
})
test('one place up or down, and never off the list', () => {
  expect(moved(['a', 'b', 'c'], 2, -1)).toEqual(['a', 'c', 'b'])
  expect(moved(['a', 'b', 'c'], 0, 1)).toEqual(['b', 'a', 'c'])
  expect(moved(['a', 'b'], 0, -1)).toEqual(['a', 'b'])
})
