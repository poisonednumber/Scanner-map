// The free background map: from the internet, or when that is out, from what Scanner Map saved of it.
import type { StyleSpecification } from 'maplibre-gl'

/** Addresses on the map server are written with this, so every piece of the map comes through here. */
export const SCHEME = 'smap'
const HOME = 'https://tiles.openfreemap.org/', SAVED = '/api/map/offline/'
/** The internet gets this long before the saved piece is asked for as well. */
const HEAD_START_MS = 1500, GIVE_UP_MS = 12_000
/** After saved pieces had to step in, they are used at once for this long before the internet is tried again. */
const REST_MS = 30_000
let restUntil = 0
/** For tests. */
export const forgetOutage = () => { restUntil = 0 }

/** The internet is out and this piece isn't among the saved ones. */
export class NotSaved extends Error {}
export interface Piece { data: ArrayBuffer; cacheControl: string | null; /** From this Scanner Map and not from the internet. */ saved: boolean }
async function ask(url: string, saved: boolean, signal: AbortSignal, cache: RequestCache = 'default'): Promise<Piece> {
  const res = await fetch(url, { signal, cache, credentials: saved ? 'same-origin' : 'omit' })
  if (saved && res.status === 404) throw new NotSaved(url)
  if (!res.ok) throw new Error(`${res.status} for ${url}`)
  return { data: await res.arrayBuffer(), cacheControl: res.headers.get('cache-control'), saved }
}

/** One piece by its path on the map server. `now` asks the internet itself and not the browser's memory of it. */
export async function piece(path: string, signal?: AbortSignal, now = false): Promise<Piece> {
  const stop = new AbortController(), end = () => stop.abort()
  if (signal?.aborted) end()
  signal?.addEventListener('abort', end, { once: true })
  const timers = [setTimeout(end, GIVE_UP_MS)]
  let own: Promise<Piece> | undefined
  const saved = () => (own ??= ask(SAVED + path, true, stop.signal))
  try {
    if (!now && Date.now() < restUntil) { try { return await saved() } catch { /* not saved, so only the internet has it */ } }
    const online = ask(HOME + path, false, stop.signal, now ? 'no-store' : 'default')
    const first = await Promise.race([online.catch(() => null), new Promise<null>((done) => timers.push(setTimeout(() => done(null), HEAD_START_MS)))])
    if (first) { restUntil = 0; return first }
    stop.signal.throwIfAborted()
    const got = await Promise.any([online, saved()])
    if (got.saved) restUntil = Date.now() + REST_MS
    return got
  } catch (e) {
    throw e instanceof AggregateError ? (e.errors.find((x) => x instanceof NotSaved) ?? e.errors[0]) : e
  } finally { timers.forEach(clearTimeout); signal?.removeEventListener('abort', end); end() }
}

/** Text of a piece, with the addresses in it leading back here. */
const read = <T>(p: Piece) => JSON.parse(new TextDecoder().decode(p.data).replaceAll(HOME, `${SCHEME}://`)) as T

/** For MapLibre, which calls this for every address that starts with the scheme. */
export async function load(asked: { url: string; type?: string }, abort: AbortController): Promise<{ data: unknown; cacheControl?: string | null }> {
  const path = asked.url.slice(SCHEME.length + 3), p = await piece(path, abort.signal)
  // Sparse: where the closest tiles aren't saved, the map draws them from the next coarser ones.
  return { data: asked.type === 'json' ? (path === 'planet' ? { ...read<object>(p), sparse: true } : read(p)) : p.data, cacheControl: p.cacheControl }
}

const kept = new Map<string, StyleSpecification>()
/** One of the two drawings. A saved one isn't held on to, so the newest is looked for next time. */
export async function drawing(name: 'dark' | 'bright'): Promise<StyleSpecification> {
  const had = kept.get(name)
  if (had) return had
  const p = await piece(`styles/${name}`), style = read<StyleSpecification>(p)
  if (!p.saved) kept.set(name, style)
  return style
}

/** The internet is out and there is a saved map to show in place of photos. */
export const isOut = () => piece('planet', undefined, true).then((p) => p.saved, () => false)
