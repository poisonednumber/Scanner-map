// A made-up but believable shift in Montgomery County, MD. Development only; nothing here ships.
import type { AlertHit, Call, Incident, IncidentEvent, LiveEvent, Priority, Service, System, Talkgroup, TrackPoint, Unit, UnitStatus } from '../src/lib/types'

let seed = 7
const rnd = () => ((seed = (seed * 16807) % 2147483647) - 1) / 2147483646
const pick = <T>(a: readonly T[]): T => a[Math.floor(rnd() * a.length)]!
const MIN = 60_000

export const systems: System[] = [
  { id: 1, key: 'moco-p25', name: 'Montgomery County P25', kind: 'trunk_recorder_pro', lastCallAt: null },
  { id: 2, key: 'mdfirst', name: 'Maryland FiRST', kind: 'sdrtrunk', lastCallAt: null },
]
const tg = (systemId: number, tgid: number, label: string, name: string, service: Service, role: Talkgroup['role'], area = 'Montgomery County'): Talkgroup => ({
  systemId, tgid, label, name, tag: role === 'dispatch' ? 'Dispatch' : 'Tac', group: area, service, role, area, transcribe: true, map: true, cad: true, muted: false, lastCallAt: null, calls24h: 0,
})
export const talkgroups: Talkgroup[] = [
  tg(1, 101, 'FD 7A Disp', 'Fire and rescue dispatch', 'fire', 'dispatch'), tg(1, 103, 'FD 7C Ops', 'Fire operations 7C', 'fire', 'tactical'),
  tg(1, 111, 'EMS 7G', 'EMS to hospital', 'ems', 'hospital'), tg(1, 201, 'PD 3D Disp', 'Police 3rd District, Silver Spring', 'police', 'dispatch', 'Silver Spring'),
  tg(1, 202, 'PD 2D Disp', 'Police 2nd District, Bethesda', 'police', 'dispatch', 'Bethesda'), tg(1, 204, 'PD 4D Disp', 'Police 4th District, Wheaton', 'police', 'dispatch', 'Wheaton'),
  tg(1, 205, 'PD 5D Disp', 'Police 5th District, Germantown', 'police', 'dispatch', 'Germantown'), tg(1, 501, 'DOT Roads', 'County highway services', 'public_works', 'dispatch'),
  tg(2, 3021, 'MSP Rockville', 'State Police Barrack N', 'police', 'dispatch'),
]
interface Scene { type: string; cat: string; pri: Priority; service: Service; addr: string; lat: number; lon: number; units: string[]; tgid: number; note: string }
const scenes: Scene[] = [
  { type: 'Apartment fire', cat: 'fire', pri: 'p1', service: 'fire', addr: '8750 Georgia Ave, Silver Spring', lat: 38.9989, lon: -77.0277, units: ['Engine 701', 'Engine 716', 'Truck 716', 'Battalion Chief 701', 'Ambulance 701'], tgid: 101, note: 'Smoke showing from the third floor, occupants evacuating' },
  { type: 'Crash with injuries', cat: 'crash', pri: 'p2', service: 'fire', addr: 'University Blvd W and Colesville Rd, Four Corners', lat: 39.0204, lon: -77.0126, units: ['Engine 716', 'Ambulance 716'], tgid: 101, note: 'Two vehicles, one person with neck pain' },
  { type: 'Cardiac arrest', cat: 'medical', pri: 'p1', service: 'ems', addr: '11215 Oak Leaf Dr, White Oak', lat: 39.0397, lon: -76.9905, units: ['Medic 724', 'Engine 724'], tgid: 101, note: 'CPR in progress' },
  { type: 'Shoplifting in progress', cat: 'theft', pri: 'p3', service: 'police', addr: '11160 Veirs Mill Rd, Wheaton', lat: 39.0375, lon: -77.0553, units: ['4 David 12', '4 David 21'], tgid: 204, note: 'Security has one person detained' },
  { type: 'Domestic disturbance', cat: 'disturbance', pri: 'p2', service: 'police', addr: '900 block of Bonifant St, Silver Spring', lat: 38.9937, lon: -77.0253, units: ['3 Charles 14', '3 Charles 22'], tgid: 201, note: 'Caller reports yelling next door' },
  { type: 'Suspicious vehicle', cat: 'suspicious', pri: 'p3', service: 'police', addr: '7272 Wisconsin Ave, Bethesda', lat: 38.9816, lon: -77.0927, units: ['2 Baker 31'], tgid: 202, note: 'Dark sedan circling the garage' },
  { type: 'Fire alarm', cat: 'alarm', pri: 'p3', service: 'fire', addr: '12900 Middlebrook Rd, Germantown', lat: 39.1772, lon: -77.2653, units: ['Engine 729', 'Truck 734'], tgid: 101, note: 'Alarm company reports water flow' },
  { type: 'Fall', cat: 'medical', pri: 'p3', service: 'ems', addr: '15101 Interlachen Dr, Leisure World', lat: 39.0995, lon: -77.0712, units: ['Ambulance 725'], tgid: 101, note: 'Older adult, hip pain, conscious' },
  { type: 'Traffic signal out', cat: 'traffic', pri: 'p4', service: 'public_works', addr: 'Rockville Pike and Nicholson Ln, North Bethesda', lat: 39.0446, lon: -77.1128, units: ['Signal 6'], tgid: 501, note: 'Signal dark in all directions' },
  { type: 'Pursuit', cat: 'pursuit', pri: 'p1', service: 'police', addr: 'I-270 at Montrose Rd, Rockville', lat: 39.0573, lon: -77.1482, units: ['Trooper 44', 'Trooper 51'], tgid: 3021, note: 'Northbound, light traffic' },
  { type: 'Gas odor', cat: 'hazmat', pri: 'p2', service: 'fire', addr: '51 Mannakee St, Rockville', lat: 39.0966, lon: -77.1576, units: ['Engine 703', 'Hazmat 728'], tgid: 101, note: 'Odor inside the science building' },
  { type: 'Welfare check', cat: 'welfare', pri: 'p3', service: 'police', addr: '19500 Gunners Branch Rd, Germantown', lat: 39.1717, lon: -77.2466, units: ['5 Robert 11'], tgid: 205, note: 'Family has not heard from her since Tuesday' },
]
const hospital = { lat: 39.0157, lon: -77.0357, label: 'Holy Cross Hospital' }

export const calls = new Map<number, Call>()
export const incidents = new Map<number, Incident>()
export const events: IncidentEvent[] = []
export const units = new Map<number, Unit>()
export const tracks = new Map<number, TrackPoint[]>()
export const alerts: AlertHit[] = []
let nextCall = 1, nextInc = 1, nextEvent = 1
let emit: (e: LiveEvent) => void = () => {}
export const onEvent = (fn: (e: LiveEvent) => void) => { emit = fn }

const sys = (t: number) => (t === 3021 ? 2 : 1)
function unitByName(name: string, service: Service, t: number): Unit {
  for (const u of units.values()) if (u.name === name) return u
  const id = units.size + 1
  const ems = /Medic|Ambulance/.test(name)
  const u: Unit = {
    id, key: name.replace(/[a-z ]/g, ''), systemId: sys(t), name, service: ems ? 'ems' : service, status: 'available', statusAt: null, incidentId: null, radioIds: [700_000 + id * 13],
    lat: 38.99 + rnd() * 0.12, lon: -77.03 - rnd() * 0.13, locAt: null, locSource: 'station', destLat: null, destLon: null, destLabel: null, lastHeardAt: null,
  }
  units.set(id, u)
  tracks.set(id, [])
  return u
}
function log(incidentId: number, at: number, kind: string, text: string, callId: number | null) {
  const e = { id: nextEvent++, incidentId, at, kind, text, callId }
  events.push(e)
  emit({ type: 'incident_log', data: e })
}
function say(at: number, s: Scene, inc: Incident | null, lines: [Unit | null, string][], extra: Partial<Call> = {}): Call {
  const t = talkgroups.find((x) => x.tgid === s.tgid)!
  let pos = extra.tones ? 2600 : 200
  const segments = lines.map(([u, text]) => {
    const len = 700 + text.split(' ').length * 330
    const seg = { startMs: pos, endMs: pos + len, text, radioId: u ? u.radioIds[0]! : 9001, confidence: 0.7 + rnd() * 0.3 }
    pos += len + 350
    return seg
  })
  const c: Call = {
    id: nextCall++, systemId: t.systemId, systemName: systems.find((x) => x.id === t.systemId)!.name, tgid: t.tgid, tgLabel: t.label, tgName: t.name, service: t.service,
    startedAt: at, durationMs: pos, freqHz: 851_000_000 + Math.floor(rnd() * 700) * 12_500, emergency: false, encrypted: false, kind: 'trunk_recorder_pro', status: 'done',
    sources: segments.map((g, i) => ({ ...named(g.radioId, lines[i]![0]), posMs: g.startMs, lat: null, lon: null, emergency: false })),
    patches: [], transcript: lines.map((l) => l[1]).join(' '), segments, tones: [], keywords: [], incidentType: null, category: null, priority: null, summary: null,
    placement: null, incidentId: inc?.id ?? null, starred: false, hasAudio: true, signal: nextCall % 5 === 0 ? 61 : nextCall % 4 === 0 ? null : 97, ...extra,
  }
  calls.set(c.id, c)
  t.lastCallAt = at; t.calls24h++
  systems.find((x) => x.id === t.systemId)!.lastCallAt = at
  if (inc) { inc.callCount++; inc.updatedAt = at }
  return c
}
const aliases = new Map<string, string>()
/** Like real sites: some radios have a name, some only a likely unit, some neither, and some calls no radio at all. */
function named(radioId: number, u: Unit | null): { radioId: number; alias: string | null; unit: string | null } {
  if (!u) return { radioId, alias: aliases.get(`1:${radioId}`) ?? 'Dispatch', unit: null }
  if (u.systemId === 2) return { radioId: 0, alias: null, unit: null }
  const alias = aliases.get(`${u.systemId}:${radioId}`) ?? null
  return alias ? { radioId, alias, unit: null } : u.id % 4 === 0 ? { radioId, alias: null, unit: null } : u.id % 4 === 1 ? { radioId, alias: null, unit: u.name } : { radioId, alias: u.name, unit: null }
}
export function nameRadio(systemId: number, radioId: number, alias: string) {
  aliases.set(`${systemId}:${radioId}`, alias)
  for (const [id, c] of calls) if (c.systemId === systemId) calls.set(id, { ...c, sources: c.sources.map((s) => (s.radioId === radioId ? { ...s, alias: alias || null } : s)) })
}
function place(s: Scene): NonNullable<Call['placement']> {
  const cross = s.addr.includes(' and '), block = s.addr.includes('block')
  return {
    lat: s.lat, lon: s.lon, label: s.addr, confidence: block ? 0.66 : cross ? 0.9 : 0.94, radiusM: block ? 160 : cross ? 25 : 12, method: block ? 'block' : cross ? 'intersection' : 'address_range', provider: 'gazetteer',
    reasons: [`"${s.addr.split(',')[0]}" was said on the air`, cross ? 'Both roads meet at exactly one place in the county' : 'The house number falls inside the range for this street', 'The channel covers this area'],
    alternatives: [{ lat: s.lat + 0.013, lon: s.lon + 0.021, label: `${s.addr.split(',')[0]}, Takoma Park`, confidence: 0.31 }],
  }
}
const spoken = (addr: string) => addr.split(',')[0]!

interface Run { inc: Incident; scene: Scene; units: Unit[]; step: number; nextAt: number; from: Map<number, [number, number]> }
const runs: Run[] = []

function open(at: number) {
  const busy = new Set(runs.map((r) => r.scene))
  const free = scenes.filter((s) => !busy.has(s))
  if (!free.length) return
  const s = pick(free)
  const inc: Incident = {
    id: nextInc++, openedAt: at, updatedAt: at, closedAt: null, closeReason: null, incidentType: s.type, category: s.cat, priority: s.pri, status: 'dispatched', service: s.service,
    address: s.addr, placement: place(s), summary: s.note, summaryByAi: true, talkgroups: [talkgroups.find((t) => t.tgid === s.tgid)!.label], callCount: 0, units: [], pinned: false,
  }
  incidents.set(inc.id, inc)
  const list = s.units.map((n) => unitByName(n, s.service, s.tgid))
  const toned = s.service === 'fire' || s.service === 'ems'
  const c = say(at, s, inc, [[null, `${s.units.join(', ')}. ${s.type}. ${spoken(s.addr)}. ${s.note}.`], [list[0]!, `${s.units[0]} copies, ${spoken(s.addr)}.`]], {
    incidentType: s.type, category: s.cat, priority: s.pri, summary: `${s.type} at ${spoken(s.addr)}`, placement: place(s),
    tones: toned ? [{ kind: 'two_tone', freqsHz: [707.300, 953.700], startMs: 200, endMs: 2400, label: 'Station 16' }] : [],
  })
  const from = new Map<number, [number, number]>()
  for (const u of list) {
    from.set(u.id, [u.lat!, u.lon!])
    setUnit(u, inc, 'dispatched', at, s)
  }
  log(inc.id, at, 'opened', `Opened: ${s.type} at ${s.addr}`, c.id)
  runs.push({ inc, scene: s, units: list, step: 0, nextAt: at + 40_000 + rnd() * 60_000, from })
  emit({ type: 'call_added', data: c }); emit({ type: 'incident_updated', data: inc })
  if (s.pri === 'p1') {
    const hit = { id: alerts.length + 1, at, ruleId: 1, ruleName: 'Life threats', title: s.type, body: s.addr, callId: c.id, incidentId: inc.id, sound: true }
    alerts.unshift(hit)
    emit({ type: 'alert', data: hit })
  }
}
function setUnit(u: Unit, inc: Incident, status: UnitStatus, at: number, s: Scene) {
  u.status = status; u.statusAt = at; u.lastHeardAt = at
  u.incidentId = status === 'available' ? null : inc.id
  const dest = status === 'transporting' ? hospital : status === 'dispatched' || status === 'en_route' ? { ...s, label: s.addr } : null
  u.destLat = dest?.lat ?? null; u.destLon = dest?.lon ?? null; u.destLabel = dest?.label ?? null
  if (status === 'on_scene') {
    u.lat = s.lat + (rnd() - 0.5) * 0.0012; u.lon = s.lon + (rnd() - 0.5) * 0.0012; u.locAt = at; u.locSource = 'scene'
    tracks.get(u.id)!.push({ at, lat: u.lat, lon: u.lon, source: 'scene', status, label: s.addr, incidentId: inc.id, callId: null })
  }
  if (status === 'at_hospital') {
    u.lat = hospital.lat; u.lon = hospital.lon; u.locAt = at; u.locSource = 'hospital'
    tracks.get(u.id)!.push({ at, lat: u.lat, lon: u.lon, source: 'hospital', status, label: hospital.label, incidentId: inc.id, callId: null })
  }
  let iu = inc.units.find((x) => x.unitId === u.id)
  if (!iu) { iu = { unitId: u.id, name: u.name, service: u.service, status, dispatchedAt: at, enRouteAt: null, onSceneAt: null, transportingAt: null, clearedAt: null }; inc.units.push(iu) }
  iu.status = status
  if (status === 'en_route') iu.enRouteAt = at
  if (status === 'on_scene') iu.onSceneAt = at
  if (status === 'transporting') iu.transportingAt = at
  if (status === 'available') iu.clearedAt = at
  emit({ type: 'unit_updated', data: { ...u } })
}
function advance(r: Run, at: number) {
  const { inc, scene: s } = r
  const u = r.units[r.step % r.units.length]!
  const phase = Math.floor(r.step / r.units.length)
  const words: [UnitStatus, string][] = [['en_route', `${u.name} is en route.`], ['on_scene', `${u.name} on scene. ${pick(['Nothing showing from side Alpha.', 'Stand by for an update.', s.note + '.'])}`]]
  if (phase < 2) {
    const [st, text] = words[phase]!
    setUnit(u, inc, st, at, s)
    const c = say(at, s, inc, [[u, text], [null, `Copy ${u.name}, ${clock(at)}.`]])
    log(inc.id, at, 'unit', `${u.name} ${st === 'en_route' ? 'en route' : 'on scene'}`, c.id)
    inc.status = st === 'on_scene' ? 'on_scene' : inc.status === 'on_scene' ? 'on_scene' : 'en_route'
    emit({ type: 'call_added', data: c })
  } else if (phase === 2 && u.service === 'ems' && s.cat !== 'fire') {
    setUnit(u, inc, 'transporting', at, s)
    const c = say(at, s, inc, [[u, `${u.name} transporting one to Holy Cross, priority two.`]])
    log(inc.id, at, 'unit', `${u.name} transporting to ${hospital.label}`, c.id)
    emit({ type: 'call_added', data: c })
  } else {
    if (u.status === 'transporting') setUnit(u, inc, 'at_hospital', at, s)
    setUnit(u, inc, 'available', at, s)
    const c = say(at, s, inc, [[u, `${u.name} clear, in service.`]])
    log(inc.id, at, 'unit', `${u.name} cleared`, c.id)
    emit({ type: 'call_added', data: c })
  }
  // Fires get reports along the way and are under control before anyone leaves.
  if (s.service === 'fire' && s.cat !== 'medical' && phase === 1) {
    const reports = [['Smoke showing', 'Two story house, smoke showing from side Alpha.'], ['Fire knocked down', 'The fire is knocked down, checking for extension.'], ['First search clear', 'Primary search is negative.']] as const
    const next = reports[inc.progress?.length ?? 0]
    if (next) { const c = say(at + 1000, s, inc, [[u, next[1]]]); inc.progress = [...(inc.progress ?? []), next[0]]; log(inc.id, at + 1000, 'progress', next[0], c.id) }
    if (r.step % r.units.length === r.units.length - 1) {
      const c = say(at + 2000, s, inc, [[u, `Dispatch from ${u.name}.`], [null, 'Go ahead.'], [u, 'Mark the fire under control. Primary is negative, the secondary is being done. Hold two engines and the truck.']])
      inc.status = 'under_control'; inc.statusAt = at + 2000; log(inc.id, at + 2000, 'status', 'Under control', c.id)
    }
  }
  r.step++
  if (r.step >= r.units.length * 4 || r.units.every((x) => x.incidentId !== inc.id && r.step >= r.units.length * 3)) {
    inc.status = 'closed'; inc.closedAt = at; inc.closeReason = 'radio'
    log(inc.id, at, 'closed', 'Closed: every unit cleared on the radio', null)
    runs.splice(runs.indexOf(r), 1)
  }
  emit({ type: 'incident_updated', data: { ...inc, units: inc.units.map((x) => ({ ...x })) } })
  r.nextAt = at + 45_000 + rnd() * 150_000
}
const clock = (at: number) => new Date(at).toLocaleTimeString('en-US', { hour: 'numeric', minute: '2-digit' })
function chatter(at: number) {
  const t = pick(talkgroups)
  const s = { ...pick(scenes), tgid: t.tgid }
  const enc = rnd() < 0.06
  const c = say(at, s, null, enc ? [] : [[null, pick(['Go ahead with your traffic.', 'Can you call the desk when you get a chance?', '10-4, show you out at the station.', 'Radio check, loud and clear.', 'Use caution on the ramp, there is standing water.'])]],
    enc ? { encrypted: true, hasAudio: false, status: 'skipped', durationMs: 4200 } : { status: 'transcribing', transcript: '', segments: [] })
  emit({ type: 'call_added', data: c })
  if (!enc) {
    const done = { ...c, status: 'done' as const, transcript: 'Go ahead with your traffic. 10-4.', segments: [{ startMs: 200, endMs: 2400, text: 'Go ahead with your traffic. 10-4.', radioId: 9001, confidence: 0.92 }] }
    if (at < Date.now() - MIN) calls.set(c.id, done)
    else setTimeout(() => { calls.set(c.id, done); emit({ type: 'call_updated', data: done }) }, 1800)
  }
}

let simNow = Date.now() - 12 * 60 * MIN
export function step(to: number) {
  while (simNow < to) {
    simNow += 10_000
    for (const r of [...runs]) if (r.nextAt <= simNow) advance(r, simNow)
    if (runs.length < 6 && rnd() < 0.035) open(simNow)
    if (rnd() < 0.09) chatter(simNow)
  }
}
/** One made-up car, heard in three incidents and once in passing. */
function plateStory(now: number) {
  const DAY = 24 * 60 * MIN, wisconsin = scenes.find((s) => s.type === 'Suspicious vehicle')!
  const tell = (at: number, s: Scene, closed: boolean, ...lines: string[]) => {
    const u = unitByName(s.units[0]!, 'police', s.tgid)
    const inc: Incident = {
      id: nextInc++, openedAt: at, updatedAt: at, closedAt: closed ? at + 35 * MIN : null, closeReason: closed ? 'radio' : null, incidentType: s.type, category: s.cat, priority: s.pri, status: closed ? 'closed' : 'on_scene', service: 'police',
      address: s.addr, placement: place(s), summary: s.note, summaryByAi: true, talkgroups: [talkgroups.find((t) => t.tgid === s.tgid)!.label], callCount: 0, units: [], pinned: false,
    }
    incidents.set(inc.id, inc)
    const first = say(at, s, inc, [[null, `${s.units[0]}. ${s.type}. ${spoken(s.addr)}.`], [u, `${s.units[0]} copies.`]], { incidentType: s.type, category: s.cat, priority: s.pri, placement: place(s) })
    log(inc.id, at, 'opened', `Opened: ${s.type} at ${s.addr}`, first.id)
    if (!closed) setUnit(u, inc, 'on_scene', at + MIN, s)
    lines.forEach((l, n) => say(at + (n + 2) * MIN, s, inc, [[u, l], [null, 'Copy.']]))
  }
  tell(now - 9 * DAY, { ...wisconsin, type: 'Hit and run', cat: 'crash', pri: 'p2', addr: '8200 Georgia Ave, Silver Spring', lat: 38.9925, lon: -77.0266, note: 'Struck a parked car and left' }, true, 'Witness has a gray Honda, Virginia tag Tom Nora William 4418, last seen northbound.')
  tell(now - 3 * DAY, { ...wisconsin, type: 'Theft from vehicle', cat: 'theft', pri: 'p3', addr: '4800 block of Hampden Ln, Bethesda', lat: 38.9818, lon: -77.0985, note: 'Window broken, bag taken' }, true, 'Camera shows a gray Honda leaving, tag Tom Nora William 4418.')
  say(now - DAY, wisconsin, null, [[unitByName('2 Baker 31', 'police', 202), 'Can you run Virginia, Tom Nora William 4413, on a gray Honda?'], [null, 'Stand by.']])
  tell(now - 7 * MIN, { ...wisconsin, note: 'Gray Honda circling the garage, two people inside' }, false, 'Out with the vehicle. Virginia tag Tom Nora William 4418, occupied two times.')
}
export function start() {
  step(Date.now())
  while (runs.length < 5) open(Date.now() - rnd() * 6 * MIN)
  plateStory(Date.now())
  // Faster than life, so there's always something moving on screen.
  setInterval(() => {
    const now = Date.now()
    const r = runs.length ? pick(runs) : null
    const roll = rnd()
    if (roll < 0.55 && r) advance(r, now)
    else if (roll < 0.65 && runs.length < 6) open(now)
    else chatter(now)
  }, 5000)
}

/** Voice-shaped noise with pager tones, so waveforms and playback look and feel right. */
export function wav(c: Call): Buffer {
  const rate = 8000, n = Math.floor((c.durationMs / 1000) * rate)
  const b = Buffer.alloc(44 + n * 2)
  b.write('RIFF', 0); b.writeUInt32LE(36 + n * 2, 4); b.write('WAVEfmt ', 8); b.writeUInt32LE(16, 16); b.writeUInt16LE(1, 20); b.writeUInt16LE(1, 22)
  b.writeUInt32LE(rate, 24); b.writeUInt32LE(rate * 2, 28); b.writeUInt16LE(2, 32); b.writeUInt16LE(16, 34); b.write('data', 36); b.writeUInt32LE(n * 2, 40)
  for (let i = 0; i < n; i++) {
    const ms = (i / rate) * 1000, t = i / rate
    let v = (Math.sin(i * 12.9898) * 43758.5453) % 1 * 0.004
    for (const g of c.segments) if (ms >= g.startMs && ms <= g.endMs) {
      const f = 110 + ((g.radioId ?? 0) % 7) * 18
      const syl = Math.max(0, Math.sin(t * 13 + (g.radioId ?? 0))) * (0.6 + 0.4 * Math.sin(t * 2.700))
      v += syl * 0.16 * (Math.sin(6.283 * f * t) + 0.6 * Math.sin(6.283 * f * 4 * t) + 0.4 * Math.sin(6.283 * f * 7 * t))
    }
    for (const g of c.tones) if (ms >= g.startMs && ms <= g.endMs) v += 0.25 * Math.sin(6.283 * (ms < 1200 ? g.freqsHz[0]! : g.freqsHz[1]!) * t)
    b.writeInt16LE(Math.round(Math.max(-1, Math.min(1, v)) * 32000), 44 + i * 2)
  }
  return b
}
export function peaks(c: Call, buckets = 160): number[] {
  const w = wav(c), n = (w.length - 44) / 2, out: number[] = []
  for (let i = 0; i < buckets; i++) {
    let m = 0
    for (let j = Math.floor((i * n) / buckets); j < ((i + 1) * n) / buckets; j += 3) m = Math.max(m, Math.abs(w.readInt16LE(44 + j * 2)))
    out.push(Math.min(255, Math.round((m / 13000) * 255)))
  }
  return out
}

/** Many pins and units at once, for measuring speed. */
export function crowd(pins: number, count: number) {
  const now = Date.now(), base = [...calls.values()].find((c) => c.placement)!
  for (let i = 0; i < pins; i++) {
    const s = pick(scenes), lat = 38.95 + rnd() * 0.28, lon = -76.95 - rnd() * 0.4, id = nextCall++
    calls.set(id, { ...base, id, startedAt: now - rnd() * 3.6e6, service: s.service, category: s.cat, priority: s.pri, incidentType: s.type, incidentId: null, placement: { ...place(s), lat, lon } })
  }
  const inc = [...incidents.values()].findLast((i) => !i.closedAt)!
  for (let i = 0; i < count; i++) {
    const u = unitByName(`Engine ${800 + i}`, pick(['police', 'fire', 'ems'] as const), 101), s = pick(scenes)
    Object.assign(u, { status: i % 3 ? 'en_route' : 'dispatched', incidentId: inc.id, locSource: i % 5 ? 'spoken' : 'gps', locAt: now, statusAt: now, lat: 38.95 + rnd() * 0.28, lon: -76.95 - rnd() * 0.4, destLat: s.lat, destLon: s.lon, destLabel: s.addr })
    emit({ type: 'unit_updated', data: { ...u } })
  }
}
