import { expect, test } from 'vitest'
import { emptied, suggested } from './clean'
import type { ServerChannel } from './types'
const now = 1_800_000_000_000, ago = (days: number) => now - days * 86_400_000
const c = (id: string, more: Partial<ServerChannel> = {}): ServerChannel => ({ id, name: id, kind: 'text', group: null, made: ago(100), lastPost: ago(1), forCalls: true, stale: null, inUse: false, ...more })
test('only channels for calls are suggested', () => {
  const all = [c('fresh'), c('old', { lastPost: ago(40) }), c('never', { lastPost: null }), c('new', { lastPost: null, made: ago(1) }), c('gone', { stale: 'gone' }),
    c('mine', { lastPost: null, forCalls: false, stale: 'gone' }), c('used', { lastPost: null, inUse: true, stale: 'gone' })]
  expect(suggested(all, 'stale', 30, now)).toEqual(['gone'])
  expect(suggested(all, 'empty', 30, now)).toEqual(['never', 'new'])
  expect(suggested(all, 'quiet', 30, now)).toEqual(['old', 'never'])
})
test('a group goes only when everything in it does', () => {
  const g = (id: string) => c(id, { kind: 'group', forCalls: false })
  const all = [g('a'), c('1', { group: 'a' }), c('2', { group: 'a' }), g('b'), c('3', { group: 'b' }), c('4', { group: 'b', inUse: true }), g('bare')]
  expect(emptied(all, new Set(['1', '2', '3', '4']))).toEqual(['a'])
  expect(emptied(all, new Set(['1']))).toEqual([])
})
