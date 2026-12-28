import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { basemap } from './basemap'
import { drawing, forgetOutage, isOut, load, NotSaved, piece } from './savedmap'

const words = (s: string) => new TextEncoder().encode(s).buffer
/** What each side answers: text, null for "not there", or undefined for no answer at all. */
let internet: (path: string) => string | null | undefined, computer: (path: string) => string | null
let asked: string[] = []
beforeEach(() => {
  vi.useFakeTimers({ now: 1_000_000 }); forgetOutage(); asked = []
  vi.stubGlobal('fetch', (url: string, init: { signal: AbortSignal }) => new Promise((done, fail) => {
    asked.push(url)
    init.signal.addEventListener('abort', () => fail(new Error('stopped')))
    const isOnline = url.startsWith('https:'), path = url.replace(/^.*?(org|offline)\//, '')
    const text = isOnline ? internet(path) : computer(path)
    if (text === undefined) return
    if (isOnline && text === null) return fail(new TypeError('no internet'))
    done(text === null ? new Response('', { status: 404 }) : new Response(words(text)))
  }))
})
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals() })
const text = (d: ArrayBuffer) => new TextDecoder().decode(d)

test('with internet, the saved map is not asked for', async () => {
  internet = () => 'new'; computer = () => 'old'
  expect(text((await piece('planet/v/1/0/0.pbf')).data)).toBe('new')
  expect(asked).toHaveLength(1)
})
test('without internet the saved piece steps in, and the next ones come from it at once', async () => {
  internet = () => null; computer = (p) => (p.includes('/9/') ? null : 'old')
  expect(await piece('planet/v/1/0/0.pbf')).toMatchObject({ saved: true })
  asked = []
  await piece('planet/v/1/0/1.pbf')
  expect(asked).toEqual(['/api/map/offline/planet/v/1/0/1.pbf'])
  await expect(piece('planet/v/9/0/1.pbf')).rejects.toBeInstanceOf(NotSaved)
  // Half a minute later the internet is back.
  internet = () => 'new'; vi.setSystemTime(1_031_000)
  expect(await piece('planet/v/1/0/0.pbf')).toMatchObject({ saved: false })
})
test('a connection that hangs is not waited for', async () => {
  internet = () => undefined; computer = () => 'old'
  const p = piece('planet/v/1/0/0.pbf')
  await vi.advanceTimersByTimeAsync(1600)
  expect(await p).toMatchObject({ saved: true })
  computer = () => null
  const none = expect(piece('planet/v/2/0/0.pbf')).rejects.toThrow()
  await vi.advanceTimersByTimeAsync(13_000)
  await none
})
test('addresses inside come back here, so tiles, symbols and letters can be saved ones too', async () => {
  internet = () => '{"tiles":["https://tiles.openfreemap.org/planet/v/{z}/{x}/{y}.pbf"]}'; computer = () => null
  expect((await load({ url: 'smap://planet', type: 'json' }, new AbortController())).data).toEqual({ sparse: true, tiles: ['smap://planet/v/{z}/{x}/{y}.pbf'] })
  expect(asked[0]).toBe('https://tiles.openfreemap.org/planet')
})
test('photos give way to the saved drawing only while the internet is out', async () => {
  const style = '{"version":8,"sources":{"openmaptiles":{"type":"vector","url":"https://tiles.openfreemap.org/planet"}},"layers":[{"id":"background","type":"background"}]}'
  const at = { lat: 41.77, lon: -72.7 }, look = (kind: 'satellite' | 'auto', own = '') => basemap(kind, own, at, () => '#000000', true)
  internet = () => null; computer = () => style
  expect(await isOut()).toBe(true)
  const out = await look('satellite')
  expect(out).toMatchObject({ ok: true, standIn: true }); expect(out.style.sources).not.toHaveProperty('photo')
  // Someone's own style that can't be reached gives way too.
  expect(await look('auto', 'https://maps.example.com/style.json')).toMatchObject({ ok: true, standIn: true })
  computer = () => null; forgetOutage()
  expect(await look('auto')).toMatchObject({ ok: false })
  internet = () => style
  const back = await look('satellite')
  expect(back.standIn).toBeFalsy(); expect(back.style.sources).toHaveProperty('photo')
  expect((await drawing('dark')).sources.openmaptiles).toMatchObject({ url: 'smap://planet' })
})
