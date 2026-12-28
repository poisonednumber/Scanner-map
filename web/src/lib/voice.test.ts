import { expect, test, vi } from 'vitest'
import { caption, speakers, talking, turns } from './call'
import { speaker } from './names.svelte'
import { pauseEnd, wants } from './player.svelte'
import { blocker, keyBytes } from './push.svelte'
import type { Call, CallSource } from './types'

// The player makes its audio element as soon as it loads.
vi.hoisted(() => { vi.stubGlobal('Audio', class extends EventTarget { volume = 1; setAttribute() { /* nothing to set here */ } }) })
vi.mock('./live.svelte', () => ({ live: { recent: [], now: 0, on: () => () => {} } }))
const src = (radioId: number, posMs = 0, alias: string | null = null, unit: string | null = null) => ({ radioId, posMs, alias, unit }) as CallSource
const seg = (startMs: number, endMs: number, text: string) => ({ startMs, endMs, text, radioId: null, confidence: null })
const call = (o: Partial<Call>) => ({ id: 1, systemId: 1, tgid: 5, hasAudio: true, encrypted: false, durationMs: 9000, service: 'fire', sources: [], segments: [], transcript: '', tones: [], ...o }) as unknown as Call

test('a speaker is named by alias, then unit, then number, then not at all', () => {
  expect(speaker(src(12, 0, 'Engine 7', 'Medic 1'))).toEqual({ name: 'Engine 7', radioId: 12, guess: false })
  expect(speaker(src(12, 0, null, 'Medic 1'))).toEqual({ name: 'Medic 1', radioId: 12, guess: true })
  expect(speaker(src(1234567))?.name).toBe('Radio 1234567')
  expect(speaker(src(12, 0, 'Unknown'))?.name).toBe('Radio 12')
  expect(speaker(src(0))).toBeNull()
  expect(speaker(src(0, 0, '0'))).toBeNull()
  expect(speaker(undefined)).toBeNull()
})
test('who is talking follows the recording', () => {
  const c = call({ sources: [src(1, 0, 'Dispatch'), src(2, 4000, 'Engine 7'), src(1, 7000, 'Dispatch')] })
  expect([0, 4500, 8000].map((ms) => talking(c, ms)?.name)).toEqual(['Dispatch', 'Engine 7', 'Dispatch'])
  expect(speakers(c).map((s) => s.name)).toEqual(['Dispatch', 'Engine 7'])
})
test('lines are split by speaker', () => {
  const c = call({ sources: [src(1, 0, 'Dispatch'), src(2, 4000)], segments: [seg(0, 1500, 'Engine 7.'), seg(1500, 3500, 'Main Street.'), seg(4000, 6000, 'Copy.')] as Call['segments'] })
  expect(turns(c).map((t) => [t.who?.name, t.text])).toEqual([['Dispatch', 'Engine 7. Main Street.'], ['Radio 2', 'Copy.']])
})
test('the caption shows the words of the moment', () => {
  const c = call({ sources: [src(1, 0, 'Dispatch')], segments: [seg(0, 4000, 'one two three four five six')] as Call['segments'] })
  expect(caption(c, 100, 3)?.text).toBe('one two three')
  expect(caption(c, 3000, 3)?.text).toBe('four five six')
  expect(caption(c, 9000, 3)).toBeNull()
  expect(caption(call({}), 0)).toBeNull()
})
test('listening respects hold, avoid, services and favourites', () => {
  const c = call({}), here = { systemId: 1, tgid: 5, label: '' }, other = { systemId: 1, tgid: 6, label: '' }
  expect(wants(c, null, [], [])).toBe(true)
  expect(wants(call({ hasAudio: false }), null, [], [])).toBe(false)
  expect(wants(c, other, [], [])).toBe(false)
  expect(wants(c, null, [here], [])).toBe(false)
  expect(wants(c, null, [], ['police'])).toBe(false)
  expect([wants(c, null, [], [], [here]), wants(c, null, [], [], [other])]).toEqual([true, false])
})
test('only real silence is skipped', () => {
  const c = call({ segments: [seg(0, 1000, 'a'), seg(6000, 7000, 'b')] as Call['segments'] })
  expect(pauseEnd(c, 500)).toBeNull()
  const to = pauseEnd(c, 2500)!
  expect(to).toBeGreaterThan(4000)
  expect(to).toBeLessThanOrEqual(6000)
  expect(pauseEnd(call({}), 100)).toBeNull()
})
test('alerts explain what stands in the way, first things first', () => {
  const ok = { secure: true, apple: true, installed: true, push: true, key: true, permission: 'default' }
  expect(blocker(ok)).toBeNull()
  expect(blocker({ ...ok, secure: false, installed: false })).toBe('insecure')
  expect(blocker({ ...ok, installed: false, push: false })).toBe('install')
  expect(blocker({ ...ok, apple: false, push: false })).toBe('unsupported')
  expect(blocker({ ...ok, key: false })).toBe('server')
  expect(blocker({ ...ok, permission: 'denied' })).toBe('denied')
  expect([...keyBytes('-_8')]).toEqual([251, 255])
})
