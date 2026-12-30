// Stands in for the Rust server while working on the interface: `npm run dev:mock`.
// `/api/mock/fresh` starts it over as a new install, `/api/mock/ready` ends that.
import type { IncomingMessage, ServerResponse } from 'node:http'
import type { Plugin } from 'vite'
import { WebSocketServer } from 'ws'
import type { AlertRule, ApiKey, Config, LiveEvent, User } from '../src/lib/types'
import * as air from './air'
import * as x3 from './extra'
import * as w from './world'

const county = (fips: string, name: string, state: string, bbox: [number, number, number, number]) => ({ fips, name, state, bbox })
const counties = [county('24031', 'Montgomery County', 'MD', [-77.528, 38.934, -76.888, 39.354]), county('24033', "Prince George's County", 'MD', [-77.086, 38.536, -76.670, 39.131]), county('24021', 'Frederick County', 'MD', [-77.678, 39.220, -77.105, 39.720]), county('11001', 'District of Columbia', 'DC', [-77.120, 38.792, -76.909, 38.996])]
const config = (): Config => ({
  setupComplete: true, site: { name: 'County Scanner', lat: 39.04, lon: -77.08, zoom: 11, timezone: 'America/New_York', counties: [counties[0]!] },
  remote: { way: 'off', token: '', public: false },
  web: { bind: '0.0.0.0', port: 3000, uploadPorts: [], publicUrl: '', access: 'open', sessionDays: 30, mapStyleUrl: '', defaultTheme: 'auto', streams: [{ name: 'Montgomery County Fire (test tone)', url: '/api/calls/1/audio' }, { name: 'County feed on Broadcastify', url: 'https://www.broadcastify.com/listen/feed/1' }] },
  ingest: { trunkRecorderPro: [{ enabled: true, url: 'http://192.168.1.20:8080', token: '' }], sdrtrunk: [], folders: [], dedupeWindowMs: 2500, minDurationMs: 400, liveMaxAgeMin: 10 },
  speech: { provider: 'managed', model: '', accel: 'auto', url: '', apiKey: '', remoteModel: '', language: 'en', useVocabulary: true, extraVocabulary: [], corrections: ['Kirkendall => Kuykendahl'], concurrency: 0, copies: 2, behindAfterS: 15, helpers: [{ enabled: true, when: 'behind', name: 'Office PC', provider: 'whisper_server', url: 'http://192.168.1.20:8080', apiKey: '', remoteModel: '' }], training: { enabled: true, who: 'everyone', discord: true, base: '', effort: 'normal' } },
  tones: { enabled: true, known: [{ label: 'Station 16', freqsHz: [707.300, 953.700], toleranceHz: 8 }] },
  ai: { provider: 'managed', model: '', accel: 'auto', url: '', apiKey: '', contextTokens: 8192, concurrency: 0, timeoutS: 45, paused: false, summaryTalkgroups: [], backups: [{ enabled: true, name: 'Claude', provider: 'anthropic', url: '', apiKey: '••••••••', model: 'claude-haiku-5-5', share: false }] },
  geo: { online: ['census', 'nominatim'], googleKey: '', locationiqKey: '', minConfidence: 0.55, refreshDays: 60 },
  cad: { enabled: true, idleCloseMin: [60, 45, 30, 20], agencyPrefixes: [], trackUnits: true, aiNotes: true, aiClose: true, aiDuplicates: 'suggest' }, checkup: { schedule: 'off', hour: 4, calls: true, incidents: true, units: true, empty: true, automatic: false }, storage: { audioDays: 30, callsDays: 0, maxAudioGb: 0, backups: 7, keepIncidentAudio: true, keepRules: [], audioFolder: '', backupFolder: '', place: 'local', s3: { endpoint: '', region: '', bucket: '', prefix: '', accessKey: '', secretKey: '' }, oldS3: { endpoint: '', region: '', bucket: '', prefix: '', accessKey: '', secretKey: '' }, audioFormat: 'm4a', compressAfterDays: 0, compressKbps: 24, archive: { enabled: false, folder: '', format: 'txt' } },
  notify: { problems: true, discord: { enabled: false, botToken: '', guildId: '', talkgroupChannels: false, talkgroupGroups: 'area', organize: { pick: 'all', areas: [], services: [], talkgroups: [], names: 'label', icons: false, order: 'off', pinned: [], quietDays: 0 }, incidentChannel: true, alertsChannel: true, summaryChannel: false, commands: true, incidentThreads: false, audio: 'link', mapImages: true, voice: false, managerRoles: [], messageStyle: 'spaced', showTimes: true, signalNote: 'poor', askButton: true, summaryStyle: 'full', summaryStories: 6, feeds: [] }, channels: [] },
  updates: { check: true, automatic: false, channel: 'stable' },
})
let cfg = config()
const SETUP_CODE = 'MOCK4821'
let channelsToMove: number | null = null
let admin = true, signedIn = true, down = false, version = '3.0.0-mock'
let offline = 0, sources = 1, builtAt: number | null = Date.now() - 86_400_000
let rules: AlertRule[] = [{ id: 1, name: 'Life threats', enabled: true, match: { keywords: [], categories: [], maxPriority: 'p1', services: [], talkgroups: [], near: null, toneOnly: false, emergencyOnly: false, units: [] }, channels: [], sound: true, cooldownMin: 5 },
  ...([['Near my home', 39.0021, -77.0189, 1600], ['School', 39.0402, -77.0505, 2400], ['Work', 39.0838, -77.1527, 3200]] as const).map(([name, lat, lon, radiusM], i) => ({ id: i + 2, name, enabled: true, match: { keywords: [], categories: [], maxPriority: null, services: [], talkgroups: [], near: { lat, lon, radiusM }, toneOnly: false, emergencyOnly: false, units: [] }, channels: [], sound: true, cooldownMin: 5 }))]
let users: User[] = [{ id: 1, username: 'admin', role: 'admin', createdAt: Date.now() - 9e8, lastLoginAt: Date.now() - 6e6 }]
let keys: ApiKey[] = [{ id: 1, name: 'SDRTrunk', hint: 'a91f', enabled: true, createdAt: Date.now() - 9e8, lastUsedAt: Date.now() - 6e4, lastKind: 'sdrtrunk' }]
let send: (e: LiveEvent) => void = () => {}

function job(name: string, label: string, ms: number, then?: () => void) {
  const t0 = Date.now()
  const t = setInterval(() => {
    const f = Math.min(1, (Date.now() - t0) / ms)
    if (f >= 1) { clearInterval(t); then?.() }
    send({ type: 'progress', data: { job: name, label: f >= 1 ? 'Ready' : label, fraction: f, done: f >= 1, error: null } })
  }, 400)
}
const body = (req: IncomingMessage) => new Promise<Buffer>((ok) => { const b: Buffer[] = []; req.on('data', (c: Buffer) => b.push(c)); req.on('end', () => ok(Buffer.concat(b))) })
const tgRows = (list = w.talkgroups) => list.map(({ tgid, label, name, tag, group, service, role }) => ({ tgid, label, name, tag, group, service, role }))
const light = (c: import('../src/lib/types').Call) => ({ ...c, segments: [] })

let hangUp = () => {}
/** Drops every connection and answers nothing for a few seconds, the way a real restart looks from outside. */
function restart(next: string) { setTimeout(() => { down = true; hangUp(); setTimeout(() => { down = false; version = next }, 5000) }, 300) }

async function handle(req: IncomingMessage, res: ServerResponse) {
  const url = new URL(req.url!, 'http://x'), p = url.pathname.slice(4), q = url.searchParams, m = req.method!
  const reply = (data: unknown, status = 200) => { res.statusCode = status; res.setHeader('content-type', 'application/json'); res.end(JSON.stringify(data)) }
  const fail = (error: string, status = 400) => reply({ error }, status)
  const is = (method: string, re: RegExp) => (m === method ? p.match(re) : null)
  const raw = m === 'GET' ? Buffer.alloc(0) : await body(req)
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  let b: any = {}
  try { b = JSON.parse(raw.toString() || '{}') } catch { b = { text: raw.toString() } }
  const allCalls = () => [...w.calls.values()].sort((x, y) => y.startedAt - x.startedAt)
  let a: RegExpMatchArray | null

  if (p === '/mock/fresh') { admin = false; signedIn = false; sources = 0; builtAt = null; cfg = { ...config(), setupComplete: false, site: { ...config().site, counties: [], name: 'Scanner Map', lat: 39.5, lon: -98.35, zoom: 4 }, ingest: { ...config().ingest, trunkRecorderPro: [] }, ai: { ...config().ai, provider: 'off' } }; return reply({ ok: true }) }
  if (p === '/mock/visitor') { signedIn = false; return reply({ ok: true }) }
  if (p === '/mock/crowd') { w.crowd(+(q.get('pins') ?? 500), +(q.get('units') ?? 60)); return reply({ ok: true }) }
  if (p === '/mock/restart') { restart(version); return reply({ ok: true }) }
  if (p === '/mock/ready') { admin = true; signedIn = true; sources = 1; builtAt = Date.now(); cfg = config(); return reply({ ok: true }) }
  if (p === '/session') return reply({ user: signedIn ? { id: 1, username: 'admin', role: 'admin' } : null, access: cfg.web.access, setupComplete: cfg.setupComplete, moved: signedIn && process.env.MOVED ? x3.moved : null, needsAdmin: !admin, setupAllowed: admin || req.headers['x-setup-code'] === SETUP_CODE, version, demo: false })
  if (p === '/site') return reply({ ...cfg.site, mapStyleUrl: cfg.web.mapStyleUrl, aiEnabled: cfg.ai.provider !== 'off', training: cfg.speech.training.enabled, anyoneFixes: cfg.speech.training.who === 'everyone', defaultTheme: cfg.web.defaultTheme, streams: cfg.web.streams, pushKey: 'BEl62iUYgUivxIkv69yViEuiBIa-Ib9-SkvMeAtA3LFgDzkrxZJjSgSnfckjBJuBkr3qBUYIHBQFLXYp5Nksh8U' })
  if (p === '/login') { if (b.password === 'wrong') return fail('That name and password don\'t match.', 401); signedIn = true; return reply({}) }
  if (p === '/logout') { signedIn = false; return reply({}) }
  if (p === '/setup/admin' && req.headers['x-setup-code'] !== SETUP_CODE) return fail("Enter the setup code first. It's in the window where Scanner Map runs, and in setup-code.txt in its data folder.", 403)
  if (p === '/setup/admin') { admin = signedIn = true; return reply({}) }
  if (p === '/setup/finish') { cfg.setupComplete = true; return reply({}) }

  if (m === 'GET' && p === '/calls') {
    const l = x3.filter(q)
    const lim = Number(q.get('limit')) || 50
    return reply({ calls: l.slice(0, lim), more: l.length > lim })
  }
  if ((a = is('GET', /^\/calls\/(\d+)$/))) { const c = w.calls.get(+a[1]!); return c ? reply({ ...c, extraction: null, transcriptRaw: c.transcript, peaks: c.hasAudio ? w.peaks(c) : [], audioUrl: `/api/calls/${c.id}/audio` }) : fail('That call is no longer here.', 404) }
  if ((a = is('GET', /^\/calls\/(\d+)\/audio$/) ?? is('GET', /^\/shared\/\w+\/audio\/(\d+)$/))) {
    const c = w.calls.get(+a[1]!)
    if (!c) return fail('No audio', 404)
    const buf = w.wav(c), r = /bytes=(\d+)-(\d*)/.exec(req.headers.range ?? '')
    res.setHeader('content-type', 'audio/wav'); res.setHeader('accept-ranges', 'bytes')
    if (!r) { res.setHeader('content-length', buf.length); return res.end(buf) }
    const s = +r[1]!, e = r[2] ? +r[2] : buf.length - 1
    res.statusCode = 206; res.setHeader('content-range', `bytes ${s}-${e}/${buf.length}`); return res.end(buf.subarray(s, e + 1))
  }
  if ((a = p.match(/^\/calls\/(\d+)(?:\/(\w+))?$/)) && m !== 'GET') {
    const c = w.calls.get(+a[1]!)
    if (!c) return fail('That call is no longer here.', 404)
    if (m === 'DELETE' && !a[2]) { w.calls.delete(c.id); send({ type: 'call_removed', data: { id: c.id } }); return reply({}) }
    if (a[2] === 'star') c.starred = b.on
    if (a[2] === 'transcript') { c.transcript = b.text; send({ type: 'call_updated', data: { ...c } }); return reply({ said: cfg.speech.training.enabled ? 'learned' : 'saved' }) }
    if (a[2] === 'incident') c.incidentId = b.incidentId
    if (a[2] === 'place') c.placement = m === 'DELETE' ? null : { lat: b.lat, lon: b.lon, label: b.label, confidence: 1, radiusM: 5, method: 'manual', provider: 'manual', reasons: ['Placed by hand'], alternatives: [] }
    send({ type: 'call_updated', data: { ...c } })
    return reply({})
  }
  if (p === '/map') { const [from, to] = x3.span(q, 12); return reply({ calls: allCalls().filter((c) => c.placement && c.startedAt >= from && c.startedAt < to).map(light) }) }
  if (p === '/hotspots') return reply(x3.hotspots(q))
  if (p === '/areas') return reply(x3.areas())
  if (p === '/stations') return reply(x3.stations())
  if (p === '/activity') return reply(x3.activity(q))
  if (p === '/replay') return reply(x3.replay(q))
  if (p === '/export') { const f = x3.exported(q); res.setHeader('content-type', f.type); res.setHeader('content-disposition', `attachment; filename="scanner-map-calls.${q.get('format') ?? 'csv'}"`); return res.end(f.body) }
  if (p === '/purge') { if (m === 'GET') return reply(x3.purged()); const r = x3.purge(b); if (r.batch) send({ type: 'data_changed' }); return reply(r) }
  if (p === '/purge/undo') { const r = x3.restore(b.batch); if (!r) return fail("These calls can't be brought back any more."); send({ type: 'data_changed' }); return reply(r) }
  if (p === '/checkup') { if (m === 'GET') return reply(x3.checkup()); if (b.dryRun) return reply(x3.checkupSize(b)); x3.checkupRuns(true); job('checkup', 'Reading calls', 6000, () => x3.checkupRuns(false)); return reply({}) }
  if (p === '/training') return reply(x3.training())
  if (p === '/training/examples') return reply(x3.examples(q.get('state') ?? 'ready'))
  if (p.startsWith('/training/examples/')) return reply({})
  if (p === '/engines/own') return reply(m === 'GET' ? x3.ownModels() : {})
  if (p === '/checkup/stop') return reply({})
  if (p === '/checkup/fixes') return reply(x3.checkupFixes(q.get('state') ?? 'open'))
  if (p === '/checkup/decide') return reply(x3.checkupDecide(b))
  if (p === '/backup/picked') { if (m === 'GET') { res.setHeader('content-disposition', 'attachment; filename="scanner-map-to-move.zip"'); return res.end('PK') } if (b.dryRun) return reply({ calls: b.since ? 21_400 : 182_330, recordings: b.since ? 21_020 : 180_112, audioBytes: b.since ? 4.9e9 : 41.2e9 }); job('backup', 'Adding recordings', 5000); return reply({}) }
  if (p.startsWith('/restore')) return reply(x3.restoreState(m, q.get('progress') !== null))
  if (p === '/sessions') return reply(x3.sessions())
  if ((a = is('DELETE', /^\/sessions\/(\w+)$/))) { x3.endSession(a[1]!); return reply({}) }
  if (p === '/share') return reply(x3.share(b))
  if ((a = is('GET', /^\/shared\/(\w+)$/))) { const s = x3.shared(a[1]!); return s ? reply(s) : fail('This link has expired or was never right.', 404) }
  if (p === '/remote') {
    if (m === 'POST') { cfg.remote = { way: b.way, token: b.way === 'cloudflare' ? 'x' : '', public: b.public }; if (b.signIn !== undefined) cfg.web.access = b.signIn ? 'login' : 'open'; return reply({ ok: true }) }
    const running = { quick: 'https://bright-river-sample-words.trycloudflare.com', tailscale: 'https://scanner.tail1234.ts.net' }[cfg.remote.way as string] ?? null
    const state = cfg.remote.way === 'off' ? 'off' : running ? 'running' : 'action'
    return reply({ status: { way: cfg.remote.way, state, detail: state === 'action' ? 'The tunnel is connected. Now give it an address: add a route to http://localhost:3000.' : '', url: running, link: state === 'action' ? 'https://dash.cloudflare.com/' : null }, public: cfg.remote.public, hasToken: false, port: 3000, home: 'http://192.168.1.20:3000', publicUrl: cfg.web.publicUrl, signIn: cfg.web.access === 'login' })
  }
  if (p === '/ai/pause') { cfg.ai.paused = b.paused; send({ type: 'status_changed' }); return reply({}) }
  if (p === '/push') return reply({ id: 77 })
  if (/^\/push\/\d+/.test(p)) return reply(p.endsWith('/test') ? { ok: true, message: 'Sent. It should show up within a few seconds.' } : {})
  if (p === '/storage') return reply(x3.storage(cfg.storage.place))
  if (p === '/storage/move') { x3.setMoving({ done: 0, total: 182_330 }); job('storage', 'Moving audio', 9000, () => x3.setMoving(null)); return reply({}) }
  if (p === '/discord/info') return reply(x3.discord(cfg.notify.discord.botToken))
  if (p === '/radios') { w.nameRadio(b.systemId, b.radioId, b.alias); return reply({}) }
  if (p === '/heat') return reply({ points: Array.from({ length: 900 }, (_, i) => { const c = [[38.996, -77.027], [39.038, -77.055], [39.084, -77.152], [39.175, -77.262], [38.983, -77.095], [39.14, -77.2]][i % 6]!; const r = Math.sqrt(-2 * Math.log(Math.random() || 0.1)) * 0.012, t = Math.random() * 6.28; return [c[0]! + r * Math.sin(t), c[1]! + r * Math.cos(t), Math.random()] }) })
  if (m === 'GET' && p === '/incidents') { let l = [...w.incidents.values()].sort((x, y) => y.openedAt - x.openedAt); if (q.get('open')) l = l.filter((i) => !i.closedAt); if (q.get('before')) l = l.filter((i) => i.openedAt < +q.get('before')!); const lim = +(q.get('limit') ?? 50); return reply({ incidents: l.slice(0, lim), more: l.length > lim }) }
  if ((a = is('GET', /^\/incidents\/(\d+)$/))) { const i = w.incidents.get(+a[1]!); return i ? reply({ incident: i, events: w.events.filter((e) => e.incidentId === i.id), calls: allCalls().filter((c) => c.incidentId === i.id).reverse() }) : fail('That incident is no longer here.', 404) }
  if ((a = is('POST', /^\/incidents\/(\d+)(\/merge)?$/))) {
    const i = w.incidents.get(+a[1]!)
    if (!i) return fail('That incident is no longer here.', 404)
    if (a[2]) { for (const c of w.calls.values()) if (c.incidentId === i.id) c.incidentId = b.into; w.incidents.delete(i.id); send({ type: 'incident_removed', data: { id: i.id } }); return reply(w.incidents.get(b.into)) }
    const { close, reopen, notSame, ...set } = b
    if (notSame) for (const x of [i, w.incidents.get(notSame)]) if (x) x.sameAs = null
    Object.assign(i, set)
    if (close) { i.closedAt = Date.now(); i.closeReason = 'manual'; i.status = 'closed' }
    if (reopen) { i.closedAt = null; i.status = 'dispatched' }
    send({ type: 'incident_updated', data: { ...i } }); return reply(i)
  }
  if (p === '/units') return reply({ units: [...w.units.values()] })
  if ((a = is('GET', /^\/units\/(\d+)$/))) { const u = w.units.get(+a[1]!); return u ? reply({ unit: u, track: w.tracks.get(u.id) ?? [], incidents: [...w.incidents.values()].filter((i) => i.units.some((x) => x.unitId === u.id)).reverse(), calls: allCalls().filter((c) => c.sources.some((s) => u.radioIds.includes(s.radioId))).slice(0, 60) }) : fail('That unit is no longer here.', 404) }
  if ((a = is('PATCH', /^\/units\/(\d+)$/))) { Object.assign(w.units.get(+a[1]!)!, b); return reply({}) }
  if (p === '/systems') return reply({ systems: w.systems })
  if (p === '/talkgroups') { if (m === 'PATCH') for (const i of b.items) Object.assign(w.talkgroups.find((t) => t.systemId === i.systemId && t.tgid === i.tgid) ?? {}, b.set); return reply(m === 'PATCH' ? {} : { talkgroups: w.talkgroups }) }
  if (p === '/pace') return reply({ systems: [{ id: 1, name: 'Montgomery County', calls: 3, signal: 97, told: 3, tells: true }, { id: 2, name: 'Prince George\'s County', calls: 12, signal: 78, told: 12, tells: true }] })
  if (p === '/stats') {
    const h = +(q.get('hours') ?? 24), now = Math.floor(Date.now() / 3.6e6), l = allCalls()
    const cat = new Map<string, number>()
    l.forEach((c) => c.category && cat.set(c.category, (cat.get(c.category) ?? 0) + 1))
    return reply({ calls: l.length, mapped: l.filter((c) => c.placement).length, transcribed: l.filter((c) => c.transcript).length, incidents: w.incidents.size, activeUnits: [...w.units.values()].filter((u) => u.incidentId).length,
      perHour: Array.from({ length: h }, (_, i) => { const at = (now - h + 1 + i) * 3.6e6, x = l.filter((c) => c.startedAt >= at && c.startedAt < at + 3.6e6); return { at, calls: x.length, mapped: x.filter((c) => c.placement).length } }),
      topTalkgroups: [...w.talkgroups].sort((x, y) => y.calls24h - x.calls24h).slice(0, 8).map((t) => ({ label: t.label, service: t.service, calls: t.calls24h })), categories: [...cat].map(([category, calls]) => ({ category, calls })).sort((x, y) => y.calls - x.calls) })
  }
  if (p === '/accuracy') return reply({ speech: { clear: 412, fair: 231, rough: 148 }, silent: 37, hardest: w.talkgroups.slice(0, 5).map((t, i) => ({ label: t.label, systemId: t.systemId, tgid: t.tgid, clear: 20, fair: 12, rough: 21 - i * 3 })),
    pinned: 184, suggested: 71, methods: { address_point: 112, address_range: 27, intersection: 21, place: 14, street: 8, manual: 2 }, incidents: 63, incidentsPlaced: 55, textsFixed: 3, pinsMoved: 2, checkup: { looked: 120, found: 9, applied: 6, dismissed: 2 } })
  if (p === '/alerts') return reply({ alerts: w.alerts })
  if (p === '/summary') return reply({ at: Date.now(), ai: true, items: [...w.incidents.values()].slice(-6).reverse().map((i) => ({ priority: i.priority, title: `${i.incidentType}, ${i.address}`, detail: i.summary, at: i.openedAt, callId: null, incidentId: i.id })) })
  if (p === '/ask' && !signedIn) return fail('Sign in to do that.', 401)
  if (p === '/ask') return setTimeout(() => reply({ answer: `Two fire calls stand out. The apartment fire on Georgia Avenue had five units assigned, and the first engine reported smoke on the third floor.\n\nNothing else came close in the last ${b.hours} hours.`, callIds: allCalls().filter((c) => c.placement).slice(0, 3).map((c) => c.id) }), 900)
  if (p === '/plates') return reply(x3.plateList(q))
  if ((a = is('GET', /^\/plates\/(\w+)$/))) { const r = x3.plateOne(a[1]!); return r ? reply(r) : fail('That plate is no longer here.', 404) }
  if (p === '/search') { const s = q.get('q')!.toLowerCase(), has = (t: string) => t.toLowerCase().includes(s); return reply({ places: allCalls().filter((c) => c.placement && has(c.placement.label)).slice(0, 3).map((c) => c.placement), calls: allCalls().filter((c) => has(c.transcript)).slice(0, 5), incidents: [...w.incidents.values()].filter((i) => has(`${i.incidentType} ${i.address}`)).slice(-5), units: [...w.units.values()].filter((u) => has(u.name)).slice(0, 5), talkgroups: w.talkgroups.filter((t) => has(`${t.label} ${t.name}`)).slice(0, 5) }) }

  if (p === '/config') { if (m === 'PUT') { cfg = b; send({ type: 'status_changed' }) } return reply(cfg) }
  if (p === '/hardware') return reply({ hardware: { os: 'windows', arch: 'x86_64', cpu: { name: 'Intel Core i9-12900K', cores: 16, threads: 24 }, ramMb: 65536, gpus: [{ vendor: 'nvidia', name: 'NVIDIA GeForce RTX 5090', vramMb: 32607 }] },
    recommendation: { summary: 'This computer has a very strong graphics card, so everything can run here.', notes: ['Speech and AI share the graphics card.'], moreSpeech: { copies: 2, reason: 'Your graphics card has room for a second transcriber. On a big or busy system, the two share the calls and get through a rush about a sixth faster.' }, tiers: [
      { id: 'best', name: 'Best quality', reason: 'The most accurate models this computer runs with ease.', recommended: true, downloadBytes: 9.16e9, speech: { model: 'large-v3-turbo', name: 'Whisper large v3 turbo', accel: 'cuda', reason: '', speed: 'A 10-second call in under a second', sizeBytes: 2.36e9, memoryMb: 2100 }, ai: { model: 'qwen3.5-9b', name: 'Qwen 3.5 9B', accel: 'cuda', reason: '', speed: 'About a second per call', sizeBytes: 6.8e9, memoryMb: 8200 } },
      { id: 'speech_only', name: 'Speech only', reason: 'Written calls, with built-in rules in place of AI.', recommended: false, downloadBytes: 2.36e9, speech: { model: 'large-v3-turbo', name: 'Whisper large v3 turbo', accel: 'cuda', reason: '', speed: 'A 10-second call in under a second', sizeBytes: 2.36e9, memoryMb: 2100 }, ai: null }] },
    catalog: { models: [{ id: 'large-v3-turbo', kind: 'speech', name: 'Whisper large v3 turbo', sizeBytes: 1.62e9, memoryMb: 2100, about: 'Best accuracy' }, { id: 'small.en', kind: 'speech', name: 'Whisper small, English', sizeBytes: 4.88e8, memoryMb: 900, about: 'Good on most computers' }, { id: 'qwen3.5-9b', kind: 'ai', name: 'Qwen 3.5 9B', sizeBytes: 5.7e9, memoryMb: 8200, about: 'Careful with addresses' }] } })
  if (p === '/engines/install') { job(`engine:${b.kind}`, b.kind === 'speech' ? 'Downloading the speech engine' : 'Downloading the AI model', 14_000); return reply({}) }
  if (p === '/engines') return reply({ engines: [{ kind: 'speech', state: 'running', model: 'large-v3-turbo', accel: 'cuda', detail: 'Ready', installed: true }, { kind: 'ai', state: 'running', model: 'qwen3.5-9b', accel: 'cuda', detail: 'Ready', installed: true }], transcribers: [{ name: 'This computer', done: 412, tenSecondsIn: 0.4, trouble: null }, { name: 'This computer, number 2', done: 233, tenSecondsIn: 0.5, trouble: null }, { name: 'Office PC', done: 18, tenSecondsIn: 1.2, trouble: 'Couldn\'t reach the speech service at 192.168.1.20' }] })
  if (/^\/engines\/\w+\/restart$/.test(p)) return reply({})
  if (p.startsWith('/test/')) return setTimeout(() => reply(b.url?.includes('bad') ? { ok: false, message: 'Nothing answered at that address. Check the address and that the program is running.' } : { ok: true, message: p.endsWith('source') ? 'Connected to Trunk Recorder Pro 1.8, 2 systems.' : 'Working. The test took 0.8 seconds.' }), 700)
  if (p === '/ollama') return reply({ models: ['qwen3.5:9b', 'gemma4:12b'] })
  if (p === '/geo/zips') return reply({ places: [{ zip: '20850', county: 'Montgomery', state: 'MD' }] })
  if (p === '/import/online') return reply({ name: 'Montgomery County, Maryland', systems: [{ sid: 1, name: 'Montgomery County', kind: 'Project 25 Phase II', city: 'Various' }] })
  if (p === '/geo/counties') return reply({ counties })
  if (p === '/geo/status') return reply({ counties: cfg.site.counties.map((c) => ({ fips: c.fips, name: c.name, state: 'ready', roads: 14210, places: 3120, builtAt })), roads: builtAt ? 14210 : 0, places: builtAt ? 3120 : 0, builtAt })
  if (p === '/map/offline') { if (m === 'DELETE') offline = 0; if (m === 'POST') job('map', 'Saving the map, 31 MB', 8000, () => { offline = Math.min(1400, offline + 900) }); return reply({ total: 1400, saved: offline, due: 1400 - offline, bytes: offline * 52_000, savedAt: offline ? Date.now() - 6e4 : null, running: false }) }
  if (p === '/geo/build') { job('area', 'Downloading street data', 9000, () => { builtAt = Date.now() }); return reply({}) }
  if (p === '/geo/search') return reply({ places: [{ lat: 39.0840, lon: -77.1528, label: `${q.get('q')}, Rockville, MD`, confidence: 0.9 }, { lat: 38.9907, lon: -77.0261, label: `${q.get('q')}, Silver Spring, MD`, confidence: 0.6 }] })
  if (p === '/keys') { if (m === 'POST') { const k = { id: keys.length + 1, name: b.name, hint: '7c2e', enabled: true, createdAt: Date.now(), lastUsedAt: null, lastKind: null }; keys = [...keys, k]; if (!sources) setTimeout(() => { sources = 1; send({ type: 'status_changed' }) }, 9000); return reply({ id: k.id, name: k.name, key: 'sm_mock_4f1c9a7be2d84c06b51d7c2e' }) } return reply({ keys }) }
  if ((a = p.match(/^\/keys\/(\d+)$/))) { keys = m === 'DELETE' ? keys.filter((k) => k.id !== +a![1]!) : keys.map((k) => (k.id === +a![1]! ? { ...k, ...b } : k)); return reply({}) }
  if (p === '/on-air') return reply(air.now())
  if (p === '/sources/found') return reply({ found: [{ kind: 'sdrtrunk', url: 'http://127.0.0.1:8080' }] })
  if (p === '/sources') return reply({ sources: sources ? [{ name: 'Montgomery County P25', kind: 'trunk_recorder_pro', state: 'live', detail: 'Connected to http://192.168.1.20:8080', lastCallAt: Date.now() - 4000, callsHour: 212 }, { name: 'SDRTrunk', kind: 'sdrtrunk', state: 'idle', detail: 'Uploads with the key "SDRTrunk"', lastCallAt: Date.now() - 2.4e6, callsHour: 3 }] : [], uploadUrls: ['http://192.168.1.15:3000', 'http://localhost:3000'] })
  if (p === '/import/found') return reply({ found: [{ path: 'C:\\Users\\you\\SDRTrunk\\playlist\\default.xml', kind: 'sdrtrunk', system: 'Montgomery', count: 184 }] })
  if (p === '/import/preview') return reply({ kind: 'radioreference_csv', systems: [{ key: '', name: '', talkgroups: tgRows(w.talkgroups.filter((t) => t.systemId === 1)), radios: 12 }] })
  if (p === '/import/apply') return reply({ added: 6, updated: 2 })
  if (p === '/import/rr') return reply(b.op === 'counties' ? { counties: [{ id: 1, name: 'Montgomery', state: 'MD' }, { id: 2, name: 'Frederick', state: 'MD' }] } : b.op === 'systems' ? { systems: [{ sid: 6789, name: 'Montgomery County', type: 'P25 Phase II' }, { sid: 6793, name: 'Maryland FiRST', type: 'P25 Phase II' }] } : { kind: 'radioreference', systems: [{ key: '', name: 'Montgomery County', talkgroups: tgRows(), radios: 0 }] })
  if (p === '/alert-rules') { if (m === 'POST') rules = [...rules, { ...b, id: rules.length + 1 }]; return reply({ rules }) }
  if ((a = p.match(/^\/alert-rules\/(\d+)$/))) { rules = m === 'DELETE' ? rules.filter((r) => r.id !== +a![1]!) : rules.map((r) => (r.id === +a![1]! ? { ...b, id: r.id } : r)); return reply({}) }
  if (p === '/users') { if (m === 'POST') users = [...users, { id: users.length + 1, username: b.username, role: b.role, createdAt: Date.now(), lastLoginAt: null }]; return reply({ users }) }
  if ((a = p.match(/^\/users\/(\d+)$/))) { users = m === 'DELETE' ? users.filter((u) => u.id !== +a![1]!) : users.map((u) => (u.id === +a![1]! ? { ...u, ...b } : u)); return reply({}) }
  if (p === '/discord/channels') return reply(x3.serverChannels)
  if (p === '/discord/organize') return reply(m === 'GET' ? x3.channelPlan : {})
  if (p === '/discord/group-by') { cfg.notify.discord.talkgroupGroups = b.by; channelsToMove = null; return reply({}) }
  if (p === '/problems') return reply({ channelsToMove, problems: [{ key: 'update-rec-0.9.1', level: 'warn', text: 'Trunk Recorder Pro 0.9.1 is out. The recorder at http://192.168.1.20:8080 has 0.9.0.', fix: 'Update it when it suits you: calls are missed while it restarts.', link: 'https://github.com/TrunkRecorder/trunk-recorder-pro/releases/latest', since: Date.now() - 600_000 }, { key: 'signal-1', level: 'warn', text: 'Montgomery County has a poor signal: 64% clear in the last hour. Words may be missing.', fix: 'Check the antenna and its cable, move it higher or near a window, or adjust the recorder\'s gain.', link: '/settings/sources', since: Date.now() - 600_000 }, { key: 'map-locationiq', level: 'warn', text: 'LocationIQ doesn\'t accept the key.', fix: 'Enter a working key, or remove it. Addresses are still found with the street data here.', link: '/settings/places', since: Date.now() - 600_000 }] })
  if (p === '/status') return reply({ signal: [{ name: 'Montgomery County', lastHour: 64.2, dayBefore: 97.4 }, { name: 'Prince George\'s County', lastHour: 91, dayBefore: null }], recorders: [{ name: 'http://192.168.1.20:8080', health: { program: 'trunk_recorder_pro', version: '0.9.0', receivers: [{ name: 'RTL-SDR 1', ok: true, detail: '2.4 MHz wide' }], sites: [{ name: 'Montgomery Simulcast', ok: true, detail: '39 messages a second' }], troubles: [{ key: 'clock', level: 'warn', text: "The recorder's clock is off by 4 seconds.", fix: 'Let that computer set its time by itself.' }] } }], version: '3.0.0-mock', uptimeS: 86_520, queue: { waiting: 2, oldestS: 3 }, speech: { state: 'running', detail: 'Whisper large v3 turbo on the graphics card', avgRatio: 0.017 }, ai: { state: cfg.ai.paused ? 'paused' : 'running', detail: 'Qwen 3.5 9B', waiting: 1, sources: [{ name: 'The main AI', role: 'main', done: 1240, avgMs: 900, trouble: null }, { name: 'Claude', role: 'backup', done: 37, avgMs: 2100, trouble: null }] }, engines: [], geo: { builtAt }, db: { bytes: 48_300_000, calls: w.calls.size }, audio: { bytes: 1.9e9, files: 18_233 }, disk: { freeBytes: 1.7e12 }, problems: [{ level: 'warn', text: 'SDRTrunk hasn\'t sent a call for 40 minutes.', fix: 'Check that it is running and that streaming is on for the channels you want.' }] })
  if (p === '/logs') return reply({ lines: [{ at: Date.now() - 9000, level: 'info', target: 'ingest', text: 'Connected to Trunk Recorder Pro' }, { at: Date.now() - 4000, level: 'warn', target: 'geo', text: 'No street close to "Fentin Street"' }] })
  if (p === '/backup') return reply({})
  if (p === '/update' || p === '/update/check') return reply({ current: version.replace('-mock', ''), latest: '3.1.0', available: !version.startsWith('3.1'), notes: '- Hospital status for medic units\n- Faster start on a Raspberry Pi', publishedAt: Date.now() - 2e8, sizeBytes: 31_000_000, canInstall: true })
  if (p === '/update/install') { job('update', 'Downloading version 3.1.0', 5000, () => restart('3.1.0-mock')); return reply({}) }
  if (p === '/restart') { restart(version); return reply({}) }
  if (/^\/(password|systems\/\d+)$/.test(p)) return reply({})
  return fail(`The mock has no ${m} ${p}`, 404)
}

export function mockServer(): Plugin {
  return {
    name: 'mock-server',
    configureServer(server) {
      w.start()
      const wss = new WebSocketServer({ noServer: true })
      send = (e) => { const s = JSON.stringify(e); for (const c of wss.clients) c.send(s) }
      w.onEvent(send)
      air.start((data) => send({ type: 'on_air', data }))
      hangUp = () => wss.clients.forEach((c) => c.terminate())
      server.httpServer?.on('upgrade', (req, socket, head) => { if (req.url === '/api/ws' && down) socket.destroy(); else if (req.url === '/api/ws/listen') air.listen(req, socket, head); else if (req.url === '/api/ws') wss.handleUpgrade(req, socket, head, () => {}) })
      server.middlewares.use((req, res, next) => { if (down && req.url?.startsWith('/api/')) req.socket.destroy(); else if (req.url?.startsWith('/api/')) void handle(req, res).catch((e: unknown) => { res.statusCode = 500; res.end(JSON.stringify({ error: String(e) })) }); else next() })
    },
  }
}
