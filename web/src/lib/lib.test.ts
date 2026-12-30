// @vitest-environment node
import { beforeAll, describe, expect, test, vi } from 'vitest'
import { reception, turns } from './call'
import { ago, bytes, timer } from './format'
import { toCsv } from './tgcsv'
import type { Call, Config } from './types'

const store = new Map<string, string>()
class FakeAudio { preload = ''; volume = 1; playbackRate = 1; src = ''; currentTime = 0; duration = 5; paused = true; onended: (() => void) | null = null; play = async () => {}; pause = () => {} }
let player: typeof import('./player.svelte')['player'], wants: typeof import('./player.svelte')['wants'], merged: typeof import('./config.svelte')['merged'], query: typeof import('./api')['query']
beforeAll(async () => {
  const listen = { addEventListener: () => {} }
  vi.stubGlobal('localStorage', { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => store.set(k, v) })
  vi.stubGlobal('document', { ...listen, hidden: true, documentElement: { dataset: {} } })
  vi.stubGlobal('addEventListener', () => {})
  vi.stubGlobal('Audio', FakeAudio)
  vi.stubGlobal('navigator', { language: 'en-US' })
  vi.stubGlobal('window', {})
  ;({ player, wants } = await import('./player.svelte'))
  ;({ merged } = await import('./config.svelte'))
  ;({ query } = await import('./api'))
})
let n = 1
const call = (over: Partial<Call> = {}): Call => ({ id: n++, systemId: 1, tgid: 101, tgLabel: 'FD', service: 'fire', startedAt: Date.now(), durationMs: 5000, hasAudio: true, encrypted: false, emergency: false, segments: [], sources: [], transcript: '', ...over }) as Call

test('only a poor or weak signal is worth a word', () => { expect([60, 74, 75, 89, 90, 100, null].map(reception)).toEqual(['poor', 'poor', 'weak', 'weak', null, null, null]) })

describe('format', () => {
  test('timers carry into hours', () => { expect(timer(75_000)).toBe('1:15'); expect(timer(3_700_000)).toBe('1:01:40') })
  test('ages read in plain words', () => { expect(ago(0, 5000)).toBe('just now'); expect(ago(0, 360_000)).toBe('6 min ago'); expect(ago(0, 90_000_000)).toBe('yesterday') })
  test('sizes', () => { expect(bytes(500)).toBe('500 B'); expect(bytes(1.62e9)).toBe('1.5 GB') })
})
test('query repeats lists and drops empty values', () => { expect(query({ tg: ['1:101', '1:102'], q: '', mapped: true, unit: null })).toBe('?tg=1%3A101&tg=1%3A102&mapped=1') })
test('neighbouring pieces from one radio become one turn', () => {
  const seg = (radioId: number | null, text: string, startMs: number) => ({ radioId, text, startMs, endMs: startMs + 1, confidence: null })
  const t = turns(call({ segments: [seg(1, 'Engine 716', 0), seg(1, 'on scene', 1), seg(2, 'Copy', 2), seg(1, 'Clear', 3)], sources: [{ radioId: 1, alias: 'E716' } as Call['sources'][0]] }))
  expect(t.map((x) => [x.who?.name, x.slot, x.text])).toEqual([['E716', 1, 'Engine 716 on scene'], ['Radio 2', 2, 'Copy'], ['E716', 1, 'Clear']])
})
test('csv keeps commas, quotes and line breaks inside their cell', () => {
  expect(toCsv([{ tgid: 255, label: 'A "B"', name: 'x, y\nz', tag: '', group: '' }]).split('\r\n')[1]).toBe('255,ff,"A ""B""",D,"x, y z","",""')
})
test('saving keeps what the server changed in other sections', () => {
  const base = { ai: { provider: 'off' }, site: { name: 'a' } } as Config, draft = { ai: { provider: 'off' }, site: { name: 'b' } } as Config, latest = { ai: { provider: 'managed' }, site: { name: 'a' } } as Config
  expect(merged(latest, base, draft)).toEqual({ ai: { provider: 'managed' }, site: { name: 'b' } })
})
describe('player', () => {
  test('hold wins over services and avoid; encrypted never plays', () => {
    const c = call(), avoid = [{ systemId: 1, tgid: 101, label: '' }]
    expect(wants(c, null, avoid, [])).toBe(false)
    expect(wants(c, { systemId: 1, tgid: 101, label: '' }, avoid, ['police'])).toBe(true)
    expect(wants(c, { systemId: 2, label: '' }, [], [])).toBe(false)
    expect(wants(c, null, [], ['police'])).toBe(false)
    expect(wants(call({ encrypted: true }), null, [], [])).toBe(false)
  })
  test('emergencies jump the queue and avoiding a channel clears it', () => {
    const [a, b, e] = [call(), call({ tgid: 102 }), call({ tgid: 103, emergency: true })]
    player.offer(a!); player.offer(b!); player.offer(e!); player.offer(b!)
    expect(player.current?.id).toBe(a!.id)
    expect(player.queue.map((c) => c.id)).toEqual([e!.id, b!.id])
    player.setAvoid({ systemId: 1, tgid: 103, label: '' }, true)
    expect(player.queue.map((c) => c.id)).toEqual([b!.id])
    player.next()
    expect(player.current?.id).toBe(b!.id)
    player.next()
    expect(player.current).toBeNull()
  })
  test('an incident plays from its first call', () => {
    const late = call({ startedAt: 20 }), early = call({ startedAt: 10 })
    player.playAll([late, early])
    expect([player.current?.id, player.queue[0]?.id]).toEqual([early.id, late.id])
  })
})

test('a system heard live does not play again as finished calls, unless the live line is down', async () => {
  const { live } = await import('./live.svelte'), { radio } = await import('./radio.svelte')
  live.onAir = { calls: [], live: [7] }
  radio.state = 'ready'
  expect([player.hearsLive(7), player.hearsLive(8)]).toEqual([true, false])
  radio.state = 'down'
  expect(player.hearsLive(7)).toBe(false)
  live.onAir = { calls: [], live: [] }; radio.state = 'off'
})
