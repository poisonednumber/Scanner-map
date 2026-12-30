// The mock's side of what version 3 added: replay, hot spots, bulk delete, sharing, sign-ins, storage, Discord and push.
import { bare, plates, type HeardPlate } from '../src/lib/plates'
import type { ChannelPlan, ServerChannel, ServerChannels, CheckupFix, CheckupInfo, Moved, Call, SignIn, StorageInfo } from '../src/lib/types'
import * as w from './world'

const DAY = 86_400_000
export const all = () => [...w.calls.values()].sort((x, y) => y.startedAt - x.startedAt)
export function span(q: URLSearchParams, hours: number): [number, number] {
  const to = Number(q.get('to')) || Date.now()
  return [Number(q.get('from')) || to - (Number(q.get('hours')) || hours) * 3.6e6, to]
}
export function filter(q: URLSearchParams): Call[] {
  const n = (k: string) => Number(q.get(k)), has = (k: string) => !!q.get(k)
  return all().filter((c) => (!has('before') || c.startedAt < n('before')) && (!has('after') || c.startedAt > n('after')) && (!has('from') || c.startedAt >= n('from')) && (!has('to') || c.startedAt < n('to'))
    && (!has('service') || c.service === q.get('service')) && (!has('category') || c.category === q.get('category')) && (!has('priority') || c.priority === q.get('priority')) && (!has('mapped') || !!c.placement) && (!has('starred') || c.starred)
    && (!has('radio') || c.sources.some((s) => s.radioId === n('radio'))) && (!has('incident') || c.incidentId === n('incident')) && (!has('system') || c.systemId === n('system')) && (!q.getAll('tg').length || q.getAll('tg').includes(`${c.systemId}:${c.tgid}`))
    && (!has('q') || `${c.transcript} ${c.placement?.label ?? ''}`.toLowerCase().includes(q.get('q')!.toLowerCase())))
}
function heardPlates(): HeardPlate[] {
  const by = new Map<string, HeardPlate>()
  for (const c of all().toSorted((a, b) => a.startedAt - b.startedAt)) for (const p of plates(c.transcript)) {
    const plate = bare(p.plate), h = by.get(plate) ?? { plate, state: null, calls: 0, times: 0, firstAt: c.startedAt, lastAt: 0 }
    by.set(plate, { ...h, state: p.state ?? h.state, calls: h.calls + 1, times: h.times + (c.startedAt - h.lastAt > 6 * 3_600_000 ? 1 : 0), lastAt: c.startedAt })
  }
  return [...by.values()].sort((a, b) => b.lastAt - a.lastAt)
}
export function plateList(q: URLSearchParams) {
  const only = q.get('only')?.split(','), want = bare(q.get('q') ?? '').toUpperCase()
  const l = heardPlates().filter((p) => (!only || only.includes(p.plate)) && p.plate.includes(want) && (q.get('sort') !== 'often' || p.times > 1))
  const inc = (plate: string) => { const ids = new Set(all().filter((c) => plates(c.transcript).some((p) => bare(p.plate) === plate)).map((c) => c.incidentId)); return [...w.incidents.values()].filter((i) => ids.has(i.id)).sort((a, b) => b.openedAt - a.openedAt).slice(0, 6) }
  return { plates: only ? l.map((p) => ({ ...p, incidents: inc(p.plate) })) : l, total: l.length }
}
export function plateOne(plate: string) {
  const l = heardPlates(), heard = l.find((p) => p.plate === plate)
  if (!heard) return null
  const calls = all().filter((c) => plates(c.transcript).some((p) => bare(p.plate) === plate)), ids = new Set(calls.map((c) => c.incidentId))
  return { heard, calls, incidents: [...w.incidents.values()].filter((i) => ids.has(i.id)), similar: l.filter((p) => p !== heard && p.plate.length === plate.length && [...p.plate].filter((x, n) => x !== plate[n]).length === 1) }
}
export function hotspots(q: URLSearchParams) {
  const [from, to] = span(q, 168), spots = new Map<string, Call[]>()
  for (const c of all()) if (c.placement && c.startedAt >= from && c.startedAt < to && (!q.get('service') || c.service === q.get('service')) && (!q.get('category') || c.category === q.get('category'))) spots.set(c.placement.label, [...(spots.get(c.placement.label) ?? []), c])
  return { spots: [...spots].map(([label, l]) => ({ lat: l[0]!.placement!.lat, lon: l[0]!.placement!.lon, label, calls: l.length, topCategory: l[0]!.category, lastAt: l[0]!.startedAt, service: l[0]!.service })).filter((s) => s.calls > 1).sort((a, b) => b.calls - a.calls).slice(0, 12) }
}
/** Two counties and a town with an island and a lake, so every kind of outline gets drawn. */
export function areas() {
  const round = (lon: number, lat: number, r: number, back = false): [number, number][] => { const p = Array.from({ length: 41 }, (_, i): [number, number] => [lon + r * 1.3 * Math.sin((i / 40) * 2 * Math.PI), lat + r * Math.cos((i / 40) * 2 * Math.PI)]); return back ? p.reverse() : p }
  const list = [{ name: 'Montgomery County', kind: 'county', rings: [[[-77.53, 39.13], [-77.2, 39.35], [-76.89, 39.13], [-77.0, 38.99], [-77.12, 38.94], [-77.53, 39.13]]] }, { name: 'Rockville', kind: 'town', rings: [round(-77.15, 39.084, 0.035), round(-77.15, 39.09, 0.01, true), round(-77.08, 39.12, 0.012)] }]
  return { areas: list, talkgroups: Object.fromEntries([...new Set(all().map((c) => `${c.systemId}:${c.tgid}`))].map((k, i) => [k, i % 3 ? 0 : 1])) }
}
export function activity(q: URLSearchParams) {
  const [from, to] = span(q, 12), step = Math.max(1000, Number(q.get('step')) || 60_000), by = new Map<number, { at: number; calls: number; mapped: number }>()
  for (const c of all()) if (c.startedAt >= from && c.startedAt < to) { const at = from + Math.floor((c.startedAt - from) / step) * step, was = by.get(at) ?? { at, calls: 0, mapped: 0 }; by.set(at, { at, calls: was.calls + 1, mapped: was.mapped + (c.placement ? 1 : 0) }) }
  return { step, counts: [...by.values()].sort((a, b) => a.at - b.at) }
}
export function replay(q: URLSearchParams) {
  const [from, to] = span(q, 1)
  return {
    calls: all().filter((c) => c.placement && c.startedAt >= from && c.startedAt < to).reverse().map((c) => ({ ...c, segments: [] })), incidents: [...w.incidents.values()].filter((i) => i.openedAt < to && (i.closedAt ?? i.updatedAt) >= from),
    tracks: [...w.units.values()].map((unit) => ({ unit, points: (w.tracks.get(unit.id) ?? []).filter((p) => p.at >= from && p.at < to) })).filter((t) => t.points.length),
  }
}
export function exported(q: URLSearchParams): { type: string; body: string } {
  const l = filter(q).reverse()
  if (q.get('format') === 'json') return { type: 'application/json', body: JSON.stringify(l, null, 2) }
  if (q.get('format') === 'geojson') return { type: 'application/geo+json', body: JSON.stringify({ type: 'FeatureCollection', features: l.filter((c) => c.placement).map((c) => ({ type: 'Feature', geometry: { type: 'Point', coordinates: [c.placement!.lon, c.placement!.lat] }, properties: { id: c.id } })) }) }
  if (q.get('format') === 'txt') return { type: 'text/plain', body: l.map((c) => `${new Date(c.startedAt).toISOString()}  ${c.tgLabel}\n${c.transcript}\n`).join('\n') }
  return { type: 'text/csv', body: ['id,time,talkgroup,transcript', ...l.map((c) => `${c.id},${new Date(c.startedAt).toISOString()},"${c.tgLabel}","${c.transcript.replaceAll('"', '""')}"`)].join('\r\n') }
}

let trash: { batch: number; at: number; calls: Call[] } | null = null
let batches = 0
export function purge(b: { dryRun?: boolean; from?: number; to?: number; tg?: string[]; service?: string; category?: string; keepStarred?: boolean }) {
  const hit = all().filter((c) => (!b.from || c.startedAt >= b.from) && (!b.to || c.startedAt < b.to) && (!b.tg?.length || b.tg.includes(`${c.systemId}:${c.tgid}`)) && (!b.service || c.service === b.service) && (!b.category || c.category === b.category) && !(b.keepStarred !== false && c.starred))
  const size = { calls: hit.length, audioBytes: hit.reduce((n, c) => n + c.durationMs * 2, 0) }
  if (b.dryRun || !hit.length) return { ...size, batch: null }
  trash = { batch: ++batches, at: Date.now(), calls: hit }
  hit.forEach((c) => w.calls.delete(c.id))
  return { ...size, batch: trash.batch }
}
export const purged = () => ({ undo: trash && { batch: trash.batch, at: trash.at, calls: trash.calls.length } })
export function restore(batch: number) {
  if (trash?.batch !== batch) return null
  const n = trash.calls.length
  trash.calls.forEach((c) => w.calls.set(c.id, c))
  trash = null
  return { calls: n }
}

let signIns: SignIn[] = [
  { id: 'a1b2', username: 'admin', userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/144.0.0.0 Safari/537.36', createdAt: Date.now() - 3 * DAY, lastSeenAt: Date.now() - 20_000, current: true },
  { id: 'c3d4', username: 'admin', userAgent: 'Mozilla/5.0 (iPhone; CPU iPhone OS 26_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.1 Mobile/15E148 Safari/604.1', createdAt: Date.now() - 9 * DAY, lastSeenAt: Date.now() - 5 * 3.6e6, current: false },
]
export const sessions = () => ({ sessions: signIns })
export const endSession = (id: string) => { signIns = signIns.filter((s) => s.id !== id) }

const shares = new Map<string, { callId?: number; incidentId?: number; expiresAt: number }>()
export function share(b: { callId?: number; incidentId?: number; days: number }) {
  const token = `mock${shares.size + 1}`
  shares.set(token, { ...b, expiresAt: Date.now() + b.days * DAY })
  return { url: `http://localhost:5199/s/${token}` }
}
export function shared(token: string) {
  const s = shares.get(token)
  if (!s) return null
  return { call: w.calls.get(s.callId ?? -1) ?? null, incident: w.incidents.get(s.incidentId ?? -1) ?? null, calls: s.incidentId ? all().filter((c) => c.incidentId === s.incidentId).reverse() : [], expiresAt: s.expiresAt }
}

let moving: StorageInfo['job'] = null
export const setMoving = (j: StorageInfo['job']) => { moving = j }
export const storage = (place: string): StorageInfo => ({
  local: { bytes: 41.2e9, files: 182_330, freeBytes: 1.7e12 }, remote: place === 'local' ? null : { bytes: 38.1e9, files: 169_002 }, parked: place === 'local' ? 0 : 14, oldestAt: Date.now() - 30 * DAY, job: moving,
  perDay: Array.from({ length: 30 }, (_, i) => ({ at: Date.now() - (29 - i) * DAY, bytes: 1.1e9 + 5e8 * Math.sin(i / 2) + (i % 7 > 4 ? 4e8 : 0) })),
})
export const discord = (token: string) => (token ? {
  ok: true, bot: 'Scanner Map', guild: 'MoCo Radio Club', inviteUrl: 'https://discord.com/oauth2/authorize?client_id=1&scope=bot', groups: ['Rules', 'Montgomery Police', 'Montgomery Fire', 'Montgomery Fire 2', 'Scanner Map', 'Quiet channels'], voice: { channel: 'Live radio', listening: 3 },
  channels: [{ id: '101', name: 'general', kind: 'text' }, { id: '102', name: 'fire-calls', kind: 'text' }, { id: '103', name: 'police-calls', kind: 'text' }, { id: '201', name: 'Live radio', kind: 'voice' }], roles: [{ id: '301', name: 'Members' }, { id: '302', name: 'Fire buffs' }, { id: '303', name: 'Moderators' }],
} : { ok: false, bot: null, guild: null, inviteUrl: null, channels: [], roles: [], voice: null, message: 'Add the bot token first.' })

let checking = false
export const checkupRuns = (on: boolean) => { checking = on }
let suggested: CheckupFix[] = ([
  ['type', 'FD 7A Disp', 'Structure fire', 'Fire alarm', 'The caller says only the alarm is sounding and nothing shows.', 0.94],
  ['place', 'PD Silver Spring', '800 Hertz Dr, Rockville', 'Georgia Ave & Colesville Rd, Silver Spring', 'The words "Georgia and Colesville" name the corner; 800 megahertz is the radio.', 0.91],
  ['move', 'Vehicle crash, Rockville Pike', '"Medic 723 is in quarters" is part of it', "That call isn't part of it", 'Medic 723 was never sent to the crash.', 0.86],
  ['merge', 'Vehicle crash, I-270', 'Two incidents: Vehicle crash, I-270 and Crash, I-270 northbound', 'One incident', 'Both name the same exit within four minutes, with Engine 731 on each.', 0.88],
  ['unit', 'Fenton 9', 'In the list of units', 'Taken off the list', 'Fenton is a street, and 9 is part of an address.', 0.93],
  ['empty', '37 calls without a word in them', 'Kept, with their audio', 'Deleted', 'Nothing was understood in them, and there were no tones or emergencies.', 1],
] as const).map(([kind, title, was, becomes, reason, sure], i) => ({ id: 9 - i, kind, title, was, becomes, reason, sure, callId: i < 3 ? all()[i]?.id ?? null : null, incidentId: i === 3 ? 1 : null, at: Date.now() - i * 2.2e6, state: 'open' as const, decidedAt: null }))
export const checkup = (): CheckupInfo => ({ running: checking, unavailable: null, open: suggested.filter((f) => f.state === 'open').length, applied: suggested.filter((f) => f.state === 'applied').length, runs: [{ id: 1, startedAt: Date.now() - 3.6e6, finishedAt: Date.now() - 3e6, from: Date.now() - DAY, to: Date.now(), scheduled: false, state: 'done', note: null, looked: 412, found: 6 }] })
export const checkupSize = (b: { calls: boolean; incidents: boolean; units: boolean; empty: boolean }) => ({ calls: b.calls ? 380 : 0, incidents: b.incidents ? 41 : 0, units: b.units ? 66 : 0, empty: b.empty ? 37 : 0, questions: (b.calls ? 48 : 0) + (b.incidents ? 14 : 0) + (b.units ? 3 : 0), secondsEach: 4.2 })
export const checkupFixes = (state: string) => ({ fixes: suggested.filter((f) => (f.state === 'open') === (state === 'open')), more: false })
export function checkupDecide(b: { ids: number[]; act: 'apply' | 'undo' | 'dismiss' }) {
  const state = ({ apply: 'applied', undo: 'undone', dismiss: 'dismissed' } as const)[b.act]
  suggested = suggested.map((f) => (b.ids.includes(f.id) ? { ...f, state, decidedAt: Date.now() } : f))
  return { done: b.ids, failed: [] }
}

const lying = { at: Date.now() - 5 * 3.6e6, name: 'Montgomery County', computer: 'OLD-PC', folder: 'C:\\Scanner Map', version: '3.0.0', calls: 182_330, audio: 180_112, parts: { settings: true, accounts: true, names: true, alerts: true, calls: true, audio: true, since: null } }
export const moved: Moved = { settings: true, from: { ...lying, audio: 0, parts: { ...lying.parts, audio: false } }, discord: true, missing: ['N:\\scanner audio'] }
let restoring = 0
export const restoreState = (m: string, only: boolean) => {
  if (m === 'POST') restoring = Date.now()
  const part = restoring ? (Date.now() - restoring) / 6000 : 0
  return { found: only ? [] : [{ ...lying, path: 'E:\\scanner-map-to-move.zip', bytes: 41.6e9 }], progress: { running: restoring > 0 && part < 1, label: 'Unpacking', fraction: Math.min(1, part), error: restoring && part >= 1 ? 'The demo stops here.' : null } }
}

export const training = () => ({ ready: 184, waiting: 2, changed: 121, minutes: 23, least: 50, base: 'large-v3-turbo-q5', hasKit: true, run: { at: Date.now() - 7_200_000, computer: 'OFFICE', step: 'A new model is ready', part: null, done: true, error: null, before: 0.312, after: 0.227, model: 'own/trained-large-v3-turbo-q5-20261226-1410.bin' } })
export const ownModels = () => ({ models: [
  { id: 'own/trained-large-v3-turbo-q5-20261226-1410.bin', name: 'trained-large-v3-turbo-q5-20261226-1410', sizeBytes: 574_041_195, at: Date.now() - 7_200_000, trained: { base: 'large-v3-turbo-q5', before: 0.312, after: 0.227, examples: 131, tested: 31 } },
  { id: 'own/radio-small.bin', name: 'radio-small', sizeBytes: 487_614_201, at: Date.now() - 90_000_000, trained: null },
] })
export const examples = (state: string) => ({ more: false, examples: state === 'waiting' ? [
  { id: 9, callId: 4, at: Date.now() - 600_000, label: 'Fire Dispatch', durationMs: 6200, heard: 'Medic 7 responding to Maple Heights', text: 'Medic 7 responding to Maple Height Lane', source: 'discord', who: 'Sam (Discord)' },
] : [
  { id: 8, callId: 3, at: Date.now() - 3_600_000, label: 'Fire Dispatch', durationMs: 9100, heard: 'Engine 5 truck 12 for the box alarm at 100 Sample Rode', text: 'Engine 5, Truck 12 for the box alarm at 100 Sample Road', source: 'web', who: 'admin' },
  { id: 7, callId: 2, at: Date.now() - 7_000_000, label: 'Police North', durationMs: 3100, heard: 'Copy, 10-4.', text: 'Copy, 10-4.', source: 'web', who: 'admin' },
] })

export function stations() {
  const at = (kind: 'fire' | 'police', number: string, name: string, lat: number, lon: number, address: string | null = null) => ({ kind, number, name, lat, lon, address })
  return [
    at('fire', '1', 'Silver Spring Fire Station 1', 38.9908, -77.0271, '100 Example Avenue'), at('fire', '2', 'Takoma Park Fire Station 2', 38.9775, -77.0072), at('fire', '16', 'Silver Spring Fire Station 16', 39.0175, -77.0072), at('fire', '19', 'Silver Spring Fire Station 19', 39.009, -77.0422),
    at('fire', '842', 'Fire Station 842', 39.045, -77.09), at('fire', '', 'Wheaton Rescue Squad', 39.0467, -77.0515), at('police', '3', '3rd District Police Station', 39.0453, -76.991), at('police', 'N', 'State Police, Barrack N', 39.0581, -77.11), at('police', '', 'Takoma Park Police', 38.9815, -77.0103),
  ]
}
/** What "Organize now" shows. */
export const channelPlan: ChannelPlan = {
  changes: [
    { id: '1', name: 'fd-7a-disp', rename: '🚒-fd-7a-disp', from: 'Fire', to: 'Montgomery Fire' }, { id: '2', name: 'pd-3d-disp', rename: null, from: 'Police', to: 'Montgomery Police' },
    { id: '3', name: 'tac-12', rename: '🚒-tac-12', from: null, to: 'Quiet channels' }, { id: '4', name: 'ems-hospital', rename: '🚑-ems-hospital', from: 'Montgomery EMS', to: null },
  ], reorder: ['Montgomery Fire'], remove: ['Fire', 'Police'],
}
/** What "Clean up channels" lists. */
const ch = (id: string, name: string, group: string | null, days: number | null, more: Partial<ServerChannel> = {}): ServerChannel => ({ id, name, kind: 'text', group, made: Date.now() - 200 * 86_400_000, lastPost: days === null ? null : Date.now() - days * 86_400_000, forCalls: true, stale: null, inUse: false, ...more })
export const serverChannels: ServerChannels = { used: 497, limit: 500, channels: [
  ch('g1', 'Montgomery', null, null, { kind: 'group', forCalls: false }), ch('g2', 'Old talkgroups', null, null, { kind: 'group', forCalls: false }), ch('g3', 'Scanner Map', null, null, { kind: 'group', forCalls: false }),
  ch('c1', 'fd-7a-disp', 'g1', 0.01), ch('c2', 'fd-7a-ops-2', 'g1', 45), ch('c3', 'pd-3d-disp', 'g1', null), ch('c4', 'pd-3d-disp', 'g2', 90, { stale: 'double' }), ch('c5', 'fire-old-name', 'g2', 120, { stale: 'unknown' }),
  ch('c6', 'summary', 'g3', 0.02, { forCalls: false, inUse: true }), ch('c7', 'crew-chat', null, 60, { forCalls: false }),
] }
