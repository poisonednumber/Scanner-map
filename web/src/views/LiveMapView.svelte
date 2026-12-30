<script lang="ts">
  import { untrack } from 'svelte'
  import CallDetail from '../components/CallDetail.svelte'
  import CallRow from '../components/CallRow.svelte'
  import Clock from '../components/Clock.svelte'
  import OnAir from '../components/OnAir.svelte'
  import Pace from '../components/Pace.svelte'
  import Icon from '../components/Icon.svelte'
  import Pri from '../components/Pri.svelte'
  import ServiceMark from '../components/ServiceMark.svelte'
  import Sheet from '../components/Sheet.svelte'
  import State from '../components/State.svelte'
  import WallBar from '../components/WallBar.svelte'
  import WallButtons from '../components/WallButtons.svelte'
  import { api, message, post, query } from '../lib/api'
  import { headline, words } from '../lib/call'
  import { AREA, cut, direct, shotOf, type Shot } from '../lib/director'
  import { ago, dateTime, fromPicker, plural, toPicker } from '../lib/format'
  import { live } from '../lib/live.svelte'
  import type { LiveMap } from '../lib/mapkit'
  import type { Nearby } from '../lib/near'
  import { newest } from '../lib/newest'
  import { player } from '../lib/player.svelte'
  import { light, polygons, type Lit } from '../lib/areas'
  import { moment } from '../lib/replay'
  import { router } from '../lib/router.svelte'
  import { placed } from '../lib/whereabouts'
  import { inside, placesOf, type Place } from '../lib/places'
  import type { Activity, AlertRule, Areas, Call, Hotspot, Incident, Replay, Service, Station, TrackPoint, Unit } from '../lib/types'
  import { save, saved, ui } from '../lib/ui.svelte'
  import { oncePerIncident } from '../lib/pins'
  import { locSources, serviceList, unitStatuses } from '../lib/vocab'
  import { sound } from '../lib/sounds.svelte'
  import { wall as big } from '../lib/wall.svelte'
  import Caption from './map/Caption.svelte'
  import IncidentCard from './map/IncidentCard.svelte'
  import Layers from './map/Layers.svelte'
  import MovePin from './map/MovePin.svelte'
  import NearMe from './map/NearMe.svelte'
  import { overlays } from './map/overlays.svelte'
  import StationCard from './map/StationCard.svelte'
  import Rail from './map/Rail.svelte'
  import Ticker from './map/Ticker.svelte'
  import Timeline from './map/Timeline.svelte'
  import WallCard from './map/WallCard.svelte'
  import WallNow from './map/WallNow.svelte'
  import WallSettings from './map/WallSettings.svelte'

  const HOUR = 3.6e6, WEEK = 168, COUNT_STEPS = 1200, BANNER_MS = 8000, RAIL = 262
  let el = $state<HTMLElement>(), map = $state.raw<LiveMap | null>(null)
  let noMap = $state(''), noBackground = $state(false), drawn = $state(false)
  let mapped = $state.raw<Map<number, Call>>(new Map())
  let picked = $state.raw<Call | null>(null)
  let hours = $state(saved('map-hours', 12)), asking = $state(false), ask = $state({ from: '', to: '' })
  let off = $state.raw<Service[]>(saved('map-off', [])), least = $state<string>(saved('map-priority', 'p4')), kind = $state('')
  let panel = $state(false), stack = $state.raw<{ calls: number[]; incidents: number[] } | null>(null), hovered = $state<number | null>(null)
  let moving = $state.raw<{ call: Call; lat: number; lon: number } | null>(null), label = $state(''), remember = $state(true), moveRoom = $state(0)
  let trail = $state.raw<TrackPoint[]>([]), incCalls = $state.raw<Call[]>([])
  let phone = $state(false), low = $state(false), stop = $state<'peek' | 'half' | 'full'>('half'), sheetRoom = $state(0), tab = $state<'calls' | 'incidents'>('calls')
  let spots = $state.raw<Hotspot[] | null>(null), heatPoints = $state.raw<[number, number, number][] | null>(null)

  $effect(() => {
    const m = matchMedia('(max-width: 560px), (max-width: 760px) and (orientation: portrait)'), l = matchMedia('(max-height: 500px)'), set = () => { phone = m.matches; low = l.matches }
    set(); m.addEventListener('change', set); l.addEventListener('change', set)
    return () => { m.removeEventListener('change', set); l.removeEventListener('change', set) }
  })
  $effect(() => save('map-priority', least))
  const wall = $derived(big.on)
  const callId = $derived(router.num('call'))
  const incident = $derived(live.incidents.get(router.num('incident') ?? -1))
  const unit = $derived(live.units.get(router.num('unit') ?? -1))
  const place = $derived.by(() => { const [a, b] = (router.search.get('at') ?? '').split(',').map(Number); return Number.isFinite(a) && Number.isFinite(b) ? { lat: a!, lon: b! } : null })
  // A chosen period lives in the address, so it can be shared.
  // Compared as text, so opening a call in it isn't a new period.
  const spanKey = $derived.by(() => { const from = router.num('from'), to = router.num('to'); return from && to && to > from ? `${from}:${to}` : '' })
  const span = $derived.by(() => { if (!spanKey) return null; const [from, to] = spanKey.split(':').map(Number); return { from: from!, to: to! } })
  const passes = (c: { service: Service; priority: string | null; category: string | null }) => !off.includes(c.service) && (least === 'p4' || (c.priority ?? 'p4') <= least) && (!kind || c.category === kind)
  const minute = $derived(Math.floor(live.now / 60_000) * 60_000)
  const range = $derived(span ?? { from: minute - hours * HOUR, to: minute + 60_000 })

  // Playing back a period. `at` is the moment on screen.
  let replay = $state.raw<{ data: Replay; from: number; to: number } | null>(null), at = $state<number | null>(null), running = $state(false), speed = $state(saved('replay-speed', 60)), wanted = 0, fetching = false
  async function seek(to: number) {
    at = to
    if (replay && replay.from <= to && replay.to >= Math.min(range.to, to + HOUR)) return
    // A week at a time, around the moment that was asked for.
    const mine = ++wanted, end = Math.min(range.to, to + (WEEK * HOUR) / 2), from = Math.max(range.from - HOUR / 2, end - WEEK * HOUR)
    fetching = true
    try { const data = await api<Replay>(`/replay${query({ from: Math.round(from), to: Math.round(end) })}`); if (mine === wanted && at !== null) replay = { data, from, to: end } } catch (e) { if (mine === wanted) { golive(); ui.toast(message(e), 'bad') } }
    if (mine === wanted) fetching = false
  }
  function golive() { if (span) refit = true; at = null; running = false; replay = null; wanted++; if (span) router.set({ from: null, to: null }) }
  $effect(() => {
    if (!running) return
    let last = performance.now(), frame = 0
    // Ten steps a second is smooth enough for pins and easy on a phone.
    const t = setInterval(() => {
      if (document.hidden) { last = performance.now(); return }
      cancelAnimationFrame(frame)
      frame = requestAnimationFrame(() => { const n = performance.now(); if (at !== null) at += (n - last) * speed; last = n; if (at !== null && at >= range.to) { running = false; at = range.to } else if (at !== null && replay && !fetching && replay.to < range.to && at > replay.to - HOUR / 2) void seek(at) })
    }, 100)
    return () => { clearInterval(t); cancelAnimationFrame(frame) }
  })
  const then = $derived(at !== null && replay ? moment(replay.data, at) : null)

  const openNow = $derived([...live.incidents.values()].filter(passes).sort((a, b) => a.priority.localeCompare(b.priority) || b.openedAt - a.openedAt))
  const opened = $derived((then ? then.incidents.filter(passes) : span ? [] : openNow).filter((i) => i.placement))
  const pins = $derived.by(() => {
    if (then) { const ids = new Set(then.incidents.map((i) => i.id)); return oncePerIncident(then.calls.filter((c) => passes(c) && !ids.has(c.incidentId ?? -1)), callId) }
    const l = [...mapped.values()].filter((c) => c.startedAt >= range.from && c.startedAt < range.to && passes(c) && (span || !(c.incidentId && live.incidents.get(c.incidentId)?.placement)))
    if (picked?.placement && !live.incidents.get(picked.incidentId ?? -1)?.placement && !l.some((c) => c.id === picked!.id)) l.push(picked)
    return oncePerIncident(l, callId)
  })
  const fresh = $derived(overlays.on.pulse ? newest(opened, pins, overlays.pulses) : [])
  const freshCalls = $derived(new Set(fresh.filter((f) => !f.open).map((f) => Number(f.key.slice(1)))))
  const units = $derived(!overlays.on.units ? [] : then ? then.units.filter((u) => !off.includes(u.service)) : span ? [] : [...live.units.values()].filter((u) => !off.includes(u.service) && placed(u, minute) && (u.incidentId !== null || u.locSource === 'gps' || u.id === unit?.id)))
  const feed = $derived(live.recent.filter(passes))
  const shownStack = $derived(stack ? stack.calls.flatMap((id) => { const c = mapped.get(id); return c ? [c] : [] }).sort((a, b) => b.startedAt - a.startedAt) : null)
  const stackOpen = $derived(stack ? stack.incidents.flatMap((id) => { const i = live.incidents.get(id); return i ? [i] : [] }) : [])
  const old = $derived(span || hours > 12)
  const list = $derived(shownStack ?? (incident && incCalls.length ? incCalls.toReversed() : span ? pins.toSorted((a, b) => b.startedAt - a.startedAt).slice(0, 200) : feed))

  async function load() {
    const want = span ? query({ from: span.from, to: span.to }) : `?hours=${hours}`, mine = ++loading
    try {
      const { calls } = await api<{ calls: Call[] }>(`/map${want}`)
      if (mine !== loading) return // the filter changed again meanwhile
      mapped = new Map(calls.map((c) => [c.id, c]))
      if (refit) { refit = false; if (!looking) overview() }
    } catch (e) { if (mine === loading) ui.toast(message(e), 'bad') }
  }
  // Shows every pin of the chosen time, or the whole area when there is none.
  let loading = 0, refit = false
  function overview() {
    if (!map || overlays.director) return
    const points = [...pins, ...opened].flatMap((p): [number, number][] => (p.placement ? [[p.placement.lat, p.placement.lon]] : []))
    if (points.length) map.fit(points, 14); else if (live.site) map.fly(live.site.lat, live.site.lon, live.site.zoom)
  }
  // What's near me: follows the person for as long as its list is open.
  let nearMe = $state(false), me = $state.raw<{ lat: number; lon: number; accuracy: number } | null>(null)
  // Something was open and now nothing is, however it was closed.
  const looking = $derived(callId !== null || router.num('incident') !== null || router.num('unit') !== null || !!stack || !!place || nearMe)
  let looked = false
  $effect(() => { const now = looking; if (looked && !now && !follow && !moving) untrack(overview); looked = now })
  $effect(() => { void hours; void span; void live.epoch; untrack(load) })

  // New calls: pins, ripples and the banner.
  let banner = $state.raw<Call | null>(null), bannerTimer: ReturnType<typeof setTimeout> | undefined
  $effect(() => {
    const told = new Set<number>()
    const put = (c: Call) => {
      const had = mapped.has(c.id)
      if (!c.placement && !had) return
      const next = new Map(span ? mapped : [...mapped].filter(([, m]) => m.startedAt >= range.from - HOUR))
      if (c.placement) next.set(c.id, c); else next.delete(c.id)
      mapped = next
      if (!c.placement || told.has(c.id) || had || live.now - c.startedAt > 900_000 || !passes(c) || at !== null || span) return
      told.add(c.id)
      if (overlays.on.ripples) map?.ripple(c.placement.lat, c.placement.lon, c.service, c.priority === 'p1')
      if (overlays.on.banner) { banner = c; clearTimeout(bannerTimer); bannerTimer = setTimeout(() => (banner = null), BANNER_MS) }
    }
    const stop = [live.on('call_added', (e) => put(e.data)), live.on('call_updated', (e) => { put(e.data); if (banner?.id === e.data.id) banner = e.data }), live.on('call_removed', (e) => { const n = new Map(mapped); n.delete(e.data.id); mapped = n })]
    return () => { stop.forEach((f) => f()); clearTimeout(bannerTimer) }
  })

  $effect(() => {
    let gone = false, made: LiveMap | null = null
    import('../lib/mapkit').then(({ LiveMap }) => {
      if (gone || !el) return
      const s = live.site
      made = new LiveMap(el, ui.theme, s?.mapStyleUrl ?? '', [s?.lon ?? -98.35, s?.lat ?? 39.5], s?.zoom ?? 4, {
        call: (id) => open({ call: id }), unit: (id) => open({ unit: id }), incident: (id) => open({ incident: id }), stack: (calls, incidents) => { close(); if (incidents.length === 1 && !calls.length) { open({ incident: incidents[0]! }); return } stack = { calls, incidents }; if (stop === 'peek') stop = 'half' },
        click: (lat, lon) => { if (moving) moving = { ...moving, lat, lon }; else { panel = false; stack = null; station = null } }, station: (i) => { station = shownStations[i] ?? null }, background: (ok) => (noBackground = !ok), drawn: () => (drawn = true), touched: () => { if (overlays.director) { paused = true; touchedAt = Date.now() } follow = false; isNearHeld = true },
      }, untrack(() => overlays.style))
      map = made
    }).catch(() => (noMap = "The map can't be shown on this device: it needs WebGL, which is off or not supported. Everything else works."))
    return () => { gone = true; made?.destroy(); map = null }
  })
  const open = (to: { call?: number; unit?: number; incident?: number }) => { stack = null; router.set({ call: to.call, unit: to.unit, incident: to.incident, at: null }, false); if (stop === 'peek') stop = 'half' }
  const close = () => { picked = null; stack = null; router.set({ call: null, unit: null, incident: null, at: null }, false) }
  const openCall = (c: Call) => { open({ call: c.id }); if (c.placement) map?.fly(c.placement.lat, c.placement.lon) }

  let innerWidth = $state(0), innerHeight = $state(0)
  const wallCard = $derived(Math.round(Math.max(320, Math.min(620, innerWidth * 0.3))))
  const focus = $derived(incident?.id ?? null)
  const railOn = $derived(overlays.on.rail && !phone && !(low && !wall) && at === null && !span)
  // A phone has no room for cards beside the map, so they get a tab in the list.
  // The pin to move has to be in sight, below the panel that asks for it.
  const movingId = $derived(moving?.call.id)
  $effect(() => {
    if (!movingId) return
    const t = setTimeout(() => { if (moving) map?.fly(moving.lat, moving.lon) }, 350)
    return () => clearTimeout(t)
  })
  const tabbed = $derived(phone || low)
  $effect(() => map?.setPad({ top: moving ? moveRoom + 66 : 58 + (banner ? 70 : 0), left: railOn && opened.length ? RAIL : 0, right: wall && !phone && big.prefs.card ? wallCard + 10 : 0, bottom: phone ? (wall ? innerHeight * 0.52 + 34 : sheetRoom) : 0 }))
  $effect(() => map?.setTheme(ui.theme))
  $effect(() => map?.setKind(overlays.style))
  $effect(() => map?.setCalls(pins, callId, at ?? (span ? span.to : minute), at !== null ? 0.35 : span ? (span.to - span.from) / HOUR : hours, focus, freshCalls))
  $effect(() => map?.setPulses(focus === null ? fresh : [], overlays.pulseReach))
  $effect(() => map?.setOpen(opened, incident?.id ?? picked?.incidentId ?? hovered, focus))
  $effect(() => map?.setUnits(units, { flows: at === null && (overlays.on.flows || focus !== null), focus }))
  $effect(() => {
    const h = hovered ? live.incidents.get(hovered)?.placement : null
    map?.setRing(moving ? null : callId && picked?.id === callId && picked.placement ? picked.placement : (incident?.placement ?? h ?? null))
  })
  $effect(() => map?.handle(moving ?? place, moving ? (lat, lon) => { if (moving) moving = { ...moving, lat, lon } } : undefined))
  $effect(() => { if (map && place) map.fly(place.lat, place.lon, 15) })
  $effect(() => { if (!callId) picked = null })
  let flown = 0
  $effect(() => { if (map && picked?.placement && picked.id !== flown) { flown = picked.id; map.fly(picked.placement.lat, picked.placement.lon) } })
  $effect(() => {
    if (!map || !focus) return
    untrack(() => {
      const pts = units.filter((u) => u.incidentId === focus).map((u): [number, number] => [u.lat!, u.lon!])
      if (incident?.placement) pts.push([incident.placement.lat, incident.placement.lon])
      map!.fit(pts)
    })
  })
  const unitId = $derived(unit?.id)
  $effect(() => {
    trail = []
    if (!unitId) return
    let gone = false
    api<{ unit: Unit; track: TrackPoint[] }>(`/units/${unitId}`).then((r) => { if (!gone) { trail = r.track.slice(-30); const u = r.unit, [lat, lon] = placed(u, Date.now()) ? [u.lat, u.lon] : [u.destLat, u.destLon]; if (lat !== null && lon !== null) map?.fly(lat, lon, 13) } }).catch(() => {})
    return () => { gone = true }
  })
  $effect(() => map?.setTrail(trail))

  // Fading trails for every unit shown: fetched once, then extended as units move.
  let tracks = $state.raw<Replay['tracks']>([])
  $effect(() => {
    if (!overlays.on.trails || at !== null) { tracks = []; return }
    void live.epoch
    let gone = false
    api<Replay>(`/replay${query({ from: Date.now() - HOUR, to: Date.now() })}`).then((r) => { if (!gone) tracks = r.tracks }).catch(() => {})
    const stop = live.on('unit_updated', ({ data: u }) => {
      if (u.lat === null || u.lon === null || u.locAt === null) return
      const p = { at: u.locAt, lat: u.lat, lon: u.lon } as TrackPoint, i = tracks.findIndex((t) => t.unit.id === u.id), t = tracks[i]
      if (t?.points.at(-1)?.at === p.at) return
      tracks = t ? tracks.with(i, { unit: u, points: [...t.points, p].slice(-12) }) : [...tracks, { unit: u, points: [p] }]
    })
    return () => { gone = true; stop() }
  })
  $effect(() => {
    const shown = new Set(units.map((u) => u.id)), source = then && replay ? replay.data.tracks.map((t) => ({ ...t, points: t.points.filter((p) => p.at <= at! && p.at > at! - HOUR) })) : tracks
    map?.setTrails(overlays.on.trails ? source.filter((t) => shown.has(t.unit.id) && t.points.length > 1 && (focus === null || t.unit.incidentId === focus)).map((t) => ({ service: t.unit.service, points: t.points.slice(-12).map((p): [number, number] => [p.lon, p.lat]) })) : [])
  })

  const heatKey = $derived(query({ ...(span ?? { hours: Math.max(WEEK, hours) }), service: off.length === serviceList.length - 1 ? serviceList.find((s) => !off.includes(s)) : null, category: kind, priority: least === 'p4' ? null : least }))
  $effect(() => {
    if (!overlays.on.heat) { heatPoints = spots = null; return }
    const want = heatKey
    let gone = false
    api<{ points: [number, number, number][] }>(`/heat${want}`).then((r) => { if (!gone) heatPoints = r.points }).catch((e) => { if (!gone) ui.toast(message(e), 'bad') })
    api<{ spots: Hotspot[] }>(`/hotspots${want}`).then((r) => { if (!gone) spots = r.spots }).catch(() => { if (!gone) spots = [] })
    return () => { gone = true }
  })
  $effect(() => map?.setHeat(heatPoints ? { points: heatPoints, strength: overlays.strength, reach: overlays.reach } : null))

  // The places alerts watch. Only admins may read those: one of them is often somebody's home.
  let watched = $state.raw<Place[]>([])
  $effect(() => {
    if (!(overlays.on.places || (wall && big.prefs.near)) || !live.admin) { watched = []; return }
    const get = () => { if (!document.hidden) api<{ rules: AlertRule[] }>('/alert-rules').then((r) => (watched = placesOf(r.rules))).catch(() => { /* the next try may work */ }) }
    get(); document.addEventListener('visibilitychange', get)
    const t = setInterval(get, 300_000)
    return () => { clearInterval(t); document.removeEventListener('visibilitychange', get) }
  })
  $effect(() => { void ui.theme; map?.setPlaces(overlays.on.places ? watched : []) })
  $effect(() => map?.setRadar(overlays.on.radar))

  let stations = $state.raw<Station[]>([]), station = $state.raw<Station | null>(null)
  const wantsStations = $derived(overlays.on.fire || overlays.on.police)
  $effect(() => {
    void live.epoch
    if (!wantsStations) return
    let gone = false
    api<Station[]>('/stations').then((r) => { if (!gone) { stations = r; overlays.noStations = !r.length } }).catch(() => { /* asked again when the connection is back */ })
    return () => { gone = true }
  })
  const shownStations = $derived(stations.filter((s) => overlays.on[s.kind]))
  $effect(() => { void ui.theme; map?.setStations(shownStations); untrack(() => { if (station && !shownStations.includes(station)) station = null }) })

  // The county or town a channel belongs to lights up while it talks.
  let areas = $state.raw<Areas | null>(null), lit = $state.raw<Lit[]>([])
  const glowing = $derived(overlays.on.glow && at === null && !span)
  $effect(() => {
    void live.epoch
    if (!glowing) return
    let gone = false
    api<Areas>('/areas').then((r) => { if (!gone) { areas = r; overlays.noAreas = !Object.keys(r.talkgroups).length } }).catch(() => { /* the map does fine without */ })
    return () => { gone = true }
  })
  const lightUp = (c: Call) => { if (areas && !off.includes(c.service)) lit = light(lit, areas, c, Date.now()) }
  $effect(() => { if (!glowing) return; const stop = live.on('call_added', (e) => { if (live.now - e.data.startedAt < 120_000) lightUp(e.data) }); return () => { stop(); lit = [] } })
  $effect(() => { const c = player.playing ? player.current : null; if (c && glowing && areas) untrack(() => lightUp(c)) })
  const shining = $derived(glowing && areas ? lit.filter((l) => l.until > live.now) : []), shiningKey = $derived(shining.map((l) => `${l.area}${l.service}`).sort().join())
  $effect(() => { void shiningKey; void map; untrack(() => map?.setGlow(shining.map((l) => ({ shape: polygons(areas!.areas[l.area]!.rings), service: l.service })))) })

  // Every call of the time shown, for the timeline: counted by the server, then added to as calls arrive.
  let counts = $state.raw<{ at: number; calls: number }[]>([])
  const countHour = $derived(Math.floor(minute / HOUR))
  $effect(() => {
    void live.epoch; void countHour
    if (!timelineOn) return
    const { from, to } = span ?? untrack(() => ({ from: minute - hours * HOUR, to: minute + 60_000 })), step = Math.max(1000, Math.ceil((to - from) / COUNT_STEPS))
    void hours
    let gone = false
    api<Activity>(`/activity${query({ from, to, step })}`).then((r) => { if (!gone) counts = r.counts.map((c) => ({ at: c.at + r.step / 2, calls: c.calls })) }).catch((e) => { if (!gone) ui.toast(message(e), 'bad') })
    return () => { gone = true }
  })
  $effect(() => (span || !timelineOn ? undefined : live.on('call_added', (e) => { counts = [...counts, { at: e.data.startedAt, calls: 1 }] })))
  $effect(() => { if (!overlays.on.radar || !map) return; const t = setInterval(() => { if (!document.hidden) map?.setRadar(true) }, 300_000); return () => clearInterval(t) })
  let weather = $state('')
  $effect(() => {
    if (!overlays.on.warnings || !map) { map?.setWarnings(null); weather = ''; return }
    const states = [...new Set((live.site?.counties ?? []).map((c) => c.state).filter((s) => /^[A-Z]{2}$/.test(s)))]
    if (!states.length) { weather = 'Weather warnings need a county chosen under Settings, Area.'; return }
    let gone = false
    interface Alert { geometry: unknown; properties: { event?: string; severity?: string } }
    const get = () => { if (!document.hidden) fetch(`https://api.weather.gov/alerts/active?area=${states.join(',')}`, { credentials: 'omit', referrerPolicy: 'no-referrer' }).then((r) => { if (!r.ok) throw new Error(); return r.json() as Promise<{ features: Alert[] }> }).then((d) => {
      if (gone) return
      const shaped = d.features.filter((f) => f.geometry), ink: Record<string, string> = { Extreme: '#c2185b', Severe: '#d84315', Moderate: '#f9a825' }
      map?.setWarnings({ type: 'FeatureCollection', features: shaped.map((f) => ({ type: 'Feature', geometry: f.geometry, properties: { colour: ink[f.properties.severity ?? ''] ?? '#5c8fb0' } })) } as Parameters<LiveMap['setWarnings']>[0])
      weather = shaped.length ? `${[...new Set(shaped.map((f) => String(f.properties.event ?? 'Warning')))].slice(0, 3).join(', ')}. Source: National Weather Service` : ''
    }).catch(() => { if (!gone) weather = "Weather warnings can't be reached right now." }) }
    get()
    const t = setInterval(get, 120_000)
    return () => { gone = true; clearInterval(t) }
  })

  // Follow: the player picks what comes next, the map goes along.
  let follow = $state(false), followed = 0
  function setFollow(on: boolean) { follow = on; player.setFollowing(on); if (on) { if (at !== null || span) golive(); close(); player.setLive(true); overlays.director = false } }
  $effect(() => { const c = player.current; if (follow && c && c.id !== followed) { followed = c.id; if (c.placement) map?.fly(c.placement.lat, c.placement.lon, 14.5) } })

  /** Room the wall screen's buttons take at the top right, so the clock stays clear of them. */
  const WALL_BUTTONS = 412
  // Clock and call rates float over the map only while they fit on one line. Else they get a line of their own above it.
  const ONE_LINE = 60
  let mapWidth = $state(0), statsHeight = $state(0), tight = $state(0)
  $effect(() => { void big.prefs; void big.on; untrack(() => (tight = 0)) })
  $effect(() => { if (big.prefs.clock !== 'large' && statsHeight > ONE_LINE) untrack(() => (tight = Math.max(tight, mapWidth))) })
  const stats = $derived(big.prefs.clock !== 'off' || big.prefs.rate || big.prefs.signal)
  const statsAbove = $derived(tight > 0 && mapWidth <= tight)
  // On a phone the credits would run under the card. They are read out in full first, then fold into their button.
  const CREDITS_MS = 6000
  $effect(() => {
    if (!wall || !phone || !drawn) return
    const t = setTimeout(() => el?.querySelector('.maplibregl-ctrl-attrib')?.classList.remove('maplibregl-compact-show'), CREDITS_MS)
    return () => clearTimeout(t)
  })

  // The wall screen's own camera. Touching the map stops it for a while; nobody has to be there to start it again.
  const IDLE_MS = 60_000
  let shot = $state.raw<Shot | null>(null), since = 0, touchedAt = 0, paused = $state(false)
  const seen = new Map<string, number>()
  function show(s: Shot | null) {
    const now = Date.now()
    if (shot) seen.set(shot.key, now)
    shot = s; since = now
    if (s) seen.set(s.key, now)
    aim()
  }
  function aim() {
    const s = shot, { zoom, fit } = big.prefs
    if (!s || s.key === AREA.key) { if (live.site) map?.fly(live.site.lat, live.site.lon, live.site.zoom); return }
    const id = s.key[0] === 'i' ? Number(s.key.slice(1)) : null
    const there = fit && id !== null ? [...live.units.values()].filter((u) => u.incidentId === id && placed(u, Date.now())).map((u): [number, number] => [u.lat!, u.lon!]) : []
    if (there.length) map?.fit([[s.lat, s.lon], ...there], zoom); else map?.fly(s.lat, s.lon, zoom)
  }
  $effect(() => { void big.prefs.zoom; void big.prefs.fit; untrack(() => { if (shot) aim() }) })
  // A new one taking the screen may flash and sound.
  const FLASH_MS = 7000
  let flashing = $state(false), flashTimer: ReturnType<typeof setTimeout> | undefined
  const announced = new Set<string>()
  function announce(s: Shot) {
    if (s.tour || announced.has(s.key)) return
    announced.add(s.key)
    const id = Number(s.key.slice(1)), at = s.key[0] === 'i' ? live.incidents.get(id)?.openedAt : mapped.get(id)?.startedAt
    if (!at || Date.now() - at > 120_000) return
    if (!player.playing) sound(big.prefs.chime)
    const p = s.key[0] === 'i' ? live.incidents.get(id)?.priority : mapped.get(id)?.priority
    if (big.prefs.flash && p === 'p1') { flashing = true; clearTimeout(flashTimer); flashTimer = setTimeout(() => (flashing = false), FLASH_MS) }
  }
  function resume() { paused = false; shot = null }
  $effect(() => {
    if (!overlays.director || !map) { shot = null; paused = false; return }
    const began = Date.now()
    const go = () => {
      if (document.hidden) return
      const now = Date.now()
      if (paused) { if (now - touchedAt < IDLE_MS) return; resume() }
      const p = big.prefs, plan = { quiet: p.quiet, round: p.round, least: p.least, since: range.from, near: p.near && watched.length ? (lat: number, lon: number) => inside(watched, lat, lon) : undefined }
      const best = direct(opened, pins, now, seen, plan, shot)
      if (p.board && !big.tuning && now - began > p.board * 60_000 && (!shot || shot.tour) && best?.tour && live.incidents.size) { big.turn('/board'); return }
      if (cut(shot, since, best, now, p.hold * 1000)) { show(best); if (best) announce(best) }
    }
    untrack(go)
    const t = setInterval(go, 2000)
    return () => clearInterval(t)
  })
  $effect(() => {
    if (!wall) return
    untrack(() => { panel = false; paused = false; nearMe = false; close() })
    overlays.director = true
    return () => { overlays.director = false }
  })

  function locate() {
    if (!isSecureContext || !navigator.geolocation) { ui.toast('Your location needs a secure address (https). Open Scanner Map through its https address.', 'bad'); return }
    if (at !== null || span) golive()
    close(); panel = false; follow = false; if (stop !== 'half') stop = 'half'
    if (nearMe && me) map?.fly(me.lat, me.lon, 14)
    nearMe = true; isNearHeld = false
  }
  $effect(() => {
    if (!nearMe) return
    let known = false
    const watch = navigator.geolocation.watchPosition((p) => { known = true; me = { lat: p.coords.latitude, lon: p.coords.longitude, accuracy: p.coords.accuracy }; map?.setMe(me) }, (e) => {
      // Tunnels and garages come and go; only a first try that fails is worth stopping for.
      if (known && e.code !== 1) return
      nearMe = false
      ui.toast(e.code === 1 ? "This page isn't allowed to see your location. You can allow it in the browser's settings." : "Your location couldn't be found. Try again outdoors or with Wi-Fi on.", 'bad')
    }, { enableHighAccuracy: true, timeout: 20_000, maximumAge: 10_000 })
    return () => { navigator.geolocation.clearWatch(watch); me = null }
  })
  // The map goes along with the person until they move it themselves; the button takes them back.
  let isNearHeld = false
  const showNear = (n: Nearby | null) => { if (!me || isNearHeld) return; if (n) map?.fit([[me.lat, me.lon], [n.lat, n.lon]], 15); else map?.fly(me.lat, me.lon, 13) }
  const openNear = (n: Nearby) => { open(n.incident !== null ? { incident: n.incident } : { call: n.call! }) }
  function toggle(s: Service) { off = off.includes(s) ? off.filter((x) => x !== s) : [...off, s]; save('map-off', off) }
  function pickTime(v: string) {
    if (v !== 'custom') { refit = true; hours = Number(v); save('map-hours', hours); if (at !== null || span) golive(); return }
    ask = { from: toPicker(span?.from ?? Date.now() - 3 * HOUR), to: toPicker(span?.to ?? Date.now()) }; asking = true
  }
  function useTime(e: SubmitEvent) {
    e.preventDefault()
    const from = fromPicker(ask.from), to = fromPicker(ask.to)
    if (!(to > from)) { ui.toast('The end has to be after the start.', 'bad'); return }
    asking = false; at = null; running = false; replay = null; refit = true
    router.set({ from, to, call: null, incident: null, unit: null }, false)
  }
  /** The list of answers covers part of the map; the pin belongs in what's left. */
  const ANSWERS_SHOWN_MS = 80
  function startMove(c: Call) {
    const p = c.placement ?? (map ? { lat: map.map.getCenter().lat, lon: map.map.getCenter().lng } : { lat: live.site!.lat, lon: live.site!.lon })
    moving = { call: c, lat: p.lat, lon: p.lon }; label = c.placement?.label ?? ''; remember = !!c.placement; panel = false; stop = 'peek'
  }
  async function saveMove() {
    if (!moving) return
    const m = moving
    if ((await ui.attempt(() => post(`/calls/${m.call.id}/place`, { lat: m.lat, lon: m.lon, label: label.trim() || 'Placed by hand', remember }), 'Pin moved')) !== undefined) { moving = null; stop = 'half' }
  }
  function keys(e: KeyboardEvent) {
    if ((e.target as Element).closest('input, textarea, select, dialog') || e.ctrlKey || e.metaKey || e.altKey) return
    if (e.key === 'Escape') { if (moving) moving = null; else if (panel) panel = false; else if (asking) asking = false; else if (wall && big.tuning) big.tuning = false; else if (wall) big.leave(); else if (callId || incident || unit || place || stack) close(); else if (nearMe) nearMe = false }
    if (e.key === 'o') panel = !panel
    if (e.key === 'f') setFollow(!follow)
    const step = { j: 1, k: -1 }[e.key]
    if (step && list.length) { const i = list.findIndex((c) => c.id === callId); open({ call: list[Math.max(0, Math.min(list.length - 1, i + step))]!.id }) }
  }
  const filtered = $derived(off.length + (least !== 'p4' ? 1 : 0) + (kind ? 1 : 0))
  const hoursList: [number, string][] = [[1, 'Last hour'], [4, 'Last 4 hours'], [12, 'Last 12 hours'], [24, 'Last day'], [72, 'Last 3 days'], [168, 'Last week']]
  const timelineOn = $derived((overlays.on.timeline && !wall) || at !== null || !!span)
  // On a phone the list needs the room; the timeline shows once the list is pulled down, and always while looking back.
  const timelineShown = $derived(timelineOn && !(phone && moving) && (!phone || stop === 'peek' || at !== null || !!span))
</script>
<svelte:window onkeydown={keys} bind:innerWidth bind:innerHeight />

{#snippet tabs()}
  <div class="tabs row" role="group" aria-label="What to list">
    <button aria-pressed={!nearMe && tab === 'calls'} onclick={() => { tab = 'calls'; nearMe = false; if (callId || incident || unit) close(); if (stop === 'peek') stop = 'half' }}>Calls</button>
    <button aria-pressed={!nearMe && tab === 'incidents'} onclick={() => { tab = 'incidents'; nearMe = false; if (callId || incident || unit) close(); if (stop === 'peek') stop = 'half' }}>Incidents <span class="num">{openNow.length}</span></button>
    {#if phone && !player.on && !player.current && !player.stream}<button class="hear" aria-label="Listen: play new calls as they arrive" onclick={() => player.setLive(true)}><Icon name="listen" size={20} /></button>{/if}
  </div>
{/snippet}
{#snippet side()}
  {#if callId}
    <div class="pad"><CallDetail id={callId} onclose={close} onmove={startMove} onload={(c) => { picked = c; if (router.search.get('move')) { router.set({ move: null }); startMove(c) } }} /></div>
  {:else}
    {#if incident}<IncidentCard {incident} {close} bind:calls={incCalls} />
    {:else if unit}
      <div class="focus stack">
        <div class="row"><ServiceMark service={unit.service} /><h2 class="grow">{unit.name}</h2><button class="btn icon sm quiet" aria-label="Close" onclick={close}><Icon name="close" size={18} /></button></div>
        <p>{unitStatuses[unit.status]}{unit.destLabel ? `, heading to ${unit.destLabel}` : ''}</p>
        <p class="dim small">{unit.locAt ? `${unit.locSource === 'gps' ? 'GPS' : 'Last known'}, ${ago(unit.locAt, live.now)}${unit.locSource && unit.locSource !== 'gps' ? `, ${locSources[unit.locSource] ?? unit.locSource}` : ''}${placed(unit, minute) ? '' : '. Too long ago to show on the map'}` : 'Position not heard yet'}</p>
        <a href="/units/{unit.id}">Open the unit</a>
      </div>
    {:else if shownStack}<div class="focus row"><h2 class="grow">{[stackOpen.length ? plural(stackOpen.length, 'open incident') : '', shownStack.length ? plural(shownStack.length, 'call') : ''].filter(Boolean).join(', ') || 'Nothing'} at this spot</h2><button class="btn icon sm quiet" aria-label="Close" onclick={() => (stack = null)}><Icon name="close" size={18} /></button></div>
      {#if stackOpen.length}<div class="pad"><Rail list={stackOpen} limit={60} open={(i: Incident) => open({ incident: i.id })} /></div>{/if}
    {:else if nearMe}<NearMe {me} open={openNear} found={showNear} close={() => (nearMe = false)} />
    {:else if tabbed && tab === 'incidents'}<div class="pad"><Rail list={openNow} limit={60} open={(i: Incident) => open({ incident: i.id })} /></div>{/if}
    {#if incident || unit || shownStack?.length || !(shownStack || nearMe || (tabbed && tab === 'incidents'))}
      {#each list as c (c.id)}<CallRow call={c} href="/?call={c.id}" absolute={!!old && !!span} />
      {:else}
        <div class="pad"><State loading={!live.loaded} error={live.error} retry={() => live.refresh()} title={filtered || incident ? 'Nothing matches' : 'No calls yet'}>
          {#if filtered || incident}Try showing more services or a lower priority.{:else if span}Nothing was mapped in this time.{:else if live.admin}Calls appear here a few seconds after they're heard. <a href="/settings/sources">Check your recorders</a>.{:else}Calls appear here a few seconds after they're heard.{/if}
        </State></div>
      {/each}
    {/if}
  {/if}
{/snippet}

<div class={['view', { phone, wall }]} style:--wall-card="{wallCard}px">
  <h1 class="sr">Live map</h1>
  <div class="main">
    {#if overlays.on.ticker && !(wall && phone) && at === null && !span}<Ticker calls={feed} open={(c) => { if (wall && c.placement) { paused = false; show(shotOf.call(c)) } else if (!wall) openCall(c) }} />{/if}
    {#if wall && phone}<WallBar />{:else if wall && !low && stats && statsAbove}<div class="wallstrip">{#if big.prefs.clock !== 'off'}<Clock />{/if}<Pace calls={big.prefs.rate} signal={big.prefs.signal} over={big.prefs.over} apart={big.prefs.apart} /></div>{/if}
    <section class="mapbox" aria-label="Map" bind:clientWidth={mapWidth}>
      {#if noMap}<div class="page"><p class="notice warn">{noMap}</p></div>{:else}<div class="map" bind:this={el}></div>{/if}
      {#if !noMap && !drawn}<div class="wait" role="status"><span class="grid"></span><span class="say">Drawing the map…</span></div>{/if}

      {#if flashing}<div class="flash"></div>{/if}
      {#if wall && !low && stats && !statsAbove}<div class="wallclock" bind:clientHeight={statsHeight} style:--from="{railOn && openNow.length ? RAIL : 0}px" style:--to="{Math.max(big.prefs.card ? wallCard + 10 : 0, WALL_BUTTONS)}px">{#if big.prefs.clock !== 'off'}<Clock plate={big.prefs.clock} />{/if}<Pace plate={big.prefs.clock === 'large' ? 'large' : 'small'} calls={big.prefs.rate} signal={big.prefs.signal} over={big.prefs.over} apart={big.prefs.apart} /></div>{/if}
      <div class={['tools', { fades: wall }]}>
        {#if wall}
          {#if paused}<button class="btn" onclick={resume}><Icon name="follow" size={18} />Start the camera again</button>{/if}
          {#if !phone}<WallButtons />{/if}
        {:else}
          <label><span class="sr">Show calls from</span><select class="input" value={span ? 'custom' : String(hours)} onchange={(e) => { pickTime(e.currentTarget.value); e.currentTarget.value = span ? 'custom' : String(hours) }}>{#each hoursList as [h, n] (h)}<option value={String(h)}>{n}</option>{/each}<option value="custom">{span ? 'Chosen time' : 'Choose a time…'}</option></select></label>
          <button class="btn icon" aria-expanded={panel} aria-label="Overlays and filters{filtered ? `, ${filtered} on` : ''}" title="Overlays and filters (O)" onclick={() => (panel = !panel)}><Icon name="layers" />{#if filtered}<span class="badge num">{filtered}</span>{/if}</button>
          <button class="btn icon" aria-pressed={follow} aria-label="Follow new calls" title="Go to each new call and play it (F)" onclick={() => setFollow(!follow)}><Icon name="follow" /></button>
          <button class="btn icon" aria-pressed={nearMe} aria-label="What's near me" title="What's near me" onclick={locate}><Icon name="locate" /></button>
        {/if}
      </div>
      {#if panel}<Layers {off} {toggle} bind:least bind:kind {spots} goto={(s) => { map?.fly(s.lat, s.lon, 15); if (phone) panel = false }} wall={() => void big.start()} close={() => (panel = false)} />{/if}
      {#if asking}
        <form class="ask stack" onsubmit={useTime}><strong>Show this time</strong><label>From<input class="input" type="datetime-local" required bind:value={ask.from} /></label><label>To<input class="input" type="datetime-local" required bind:value={ask.to} /></label>
          <div class="row"><button class="btn primary">Show</button><button type="button" class="btn" onclick={() => (asking = false)}>Cancel</button></div></form>
      {/if}
      {#if railOn && !panel}<div class="railbox"><Rail list={openNow} selected={focus} hover={(id) => (hovered = id)} open={(i) => { if (wall && i.placement) { paused = false; show(shotOf.incident(i)) } else if (!wall) open({ incident: i.id }) }} limit={wall ? 8 : 12} /></div>{/if}
      {#if banner && !moving && !panel && !asking && at === null}
        <div class="banner" style:left={railOn ? `${RAIL}px` : undefined} role="status"><button onclick={() => { openCall(banner!); banner = null }}>{#if banner.priority}<Pri p={banner.priority} />{/if}<span class="grow"><strong class="ellipsis">{headline(banner) || banner.tgLabel}</strong><span class="ellipsis small">{banner.placement?.label ?? words(banner)}</span></span></button>
          <button class="btn icon" disabled={!banner.hasAudio} aria-label="Play this call" onclick={() => player.play(banner!)}><Icon name="play" /></button></div>
      {/if}
      {#if moving}<MovePin bind:label bind:remember bind:room={moveRoom} found={(p) => { if (moving) { moving = { ...moving, lat: p.lat, lon: p.lon }; setTimeout(() => map?.fly(p.lat, p.lon, 16), ANSWERS_SHOWN_MS) } }} save={saveMove} cancel={() => { moving = null; stop = 'half' }} />{/if}
      {#if station && !moving && !panel && !asking}<StationCard {station} bottom={(phone && !wall ? sheetRoom : 0) + 40} close={() => (station = null)} />{/if}
      {#if map && overlays.on.speech && at === null && !moving && !panel && !asking}<Caption {map} units={overlays.on.units} />{/if}
      {#if wall && !phone && !low && big.prefs.air}<div class="onair" style:left="{railOn && openNow.length ? RAIL : 10}px" style:right="{big.prefs.card ? wallCard + 20 : 10}px"><OnAir wall limit={5} /></div>{/if}
      {#if wall && big.tuning}<WallSettings hours={{ list: hoursList, now: span ? null : hours, pick: (h) => pickTime(String(h)) }} />{/if}
      {#if wall && big.prefs.card && (!shot || shot.key === AREA.key) && !paused}<WallNow />
      {:else if shot && big.prefs.card}{#key shot.key}<WallCard {shot} calls={mapped} places={overlays.on.places ? watched : []} />{/key}
      {:else if noBackground || weather}<p class={['corner notice small', { warn: noBackground }]} style:left={railOn ? `${RAIL}px` : undefined} style:bottom="{(phone ? sheetRoom : 0) + 40}px">{noBackground ? "The background map can't be reached. Calls still show in the right places." : weather}</p>{/if}
      {#if phone && !wall}<Sheet bind:stop bind:room={sheetRoom} label="Calls and incidents" head={tabs}>{@render side()}</Sheet>{/if}
    </section>
    {#if timelineShown}<Timeline {counts} from={range.from} to={range.to} at={at ?? (span ? span.to : null)} {running} {speed} seek={(t) => void seek(t)} play={() => { if (at === null || at >= range.to) void seek(range.from); running = !running }} setSpeed={(s) => { speed = s; save('replay-speed', s) }} {golive} />{/if}
  </div>
  {#if !phone && !wall}<section class="side" aria-label="Calls">{#if low}{@render tabs()}{/if}{#if span}<p class="when small dim">{dateTime(span.from)} to {dateTime(span.to)}</p>{/if}{@render side()}</section>{/if}
</div>
<style>
  .view { height: 100%; display: grid; grid-template-columns: minmax(0, 1fr) clamp(300px, 29vw, 460px); } .view.phone, .view.wall { grid-template-columns: minmax(0, 1fr); }
  .main { display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  /* A phone has no room for the scale beside the map's credits. */ .view.phone.wall :global(.maplibregl-ctrl-scale) { display: none; }
  .mapbox { position: relative; flex: 1; min-width: 0; min-height: 0; background: var(--m-land); overflow: hidden; }
  .map { position: absolute; inset: 0; }
  .wait { position: absolute; inset: 0; z-index: 1; display: grid; place-content: center; pointer-events: none; background: var(--m-land); } .say { position: relative; padding: 8px 14px; background: var(--panel); border: 1px solid var(--line-strong); }
  /* A blank road grid that breathes until the first tiles land. */
  .grid { position: absolute; inset: 0; background: repeating-linear-gradient(78deg, transparent 0 88px, var(--m-road) 88px 92px), repeating-linear-gradient(-9deg, transparent 0 66px, var(--m-road) 66px 69px); animation: breathe 1.6s ease-in-out infinite alternate; } @keyframes breathe { from { opacity: 0.35; } to { opacity: 0.9; } }
  .side { min-height: 0; overflow: auto; overscroll-behavior: contain; border-left: var(--bw) solid var(--line); padding-right: var(--right); }
  .pad { padding: 14px; } .when { padding: 10px 14px 0; }
  .tabs { padding: 0 10px 8px; gap: 6px; } .tabs button { flex: 1; min-height: 44px; border: 0; border-bottom: 3px solid transparent; background: none; color: var(--ink-2); font-weight: 600; touch-action: none; } .tabs [aria-pressed='true'] { color: var(--ink); border-color: var(--ink); } .tabs .hear { flex: 0 0 48px; display: grid; place-content: center; }
  .wallclock { position: absolute; z-index: 2; top: 10px; left: var(--from); right: var(--to); display: flex; flex-wrap: wrap; align-items: stretch; justify-content: center; gap: 8px; pointer-events: none; }
  .onair { position: absolute; z-index: 2; bottom: 40px; pointer-events: none; }
  /* Above the map they cover nothing. */
  .wallstrip { flex: none; display: flex; flex-wrap: wrap; align-items: baseline; gap: 7px 16px; padding: 8px 12px; background: var(--panel); border-bottom: 1px solid var(--line-strong); }
  .wallstrip :global(strong) { font-size: 1.125rem; } .wallstrip :global(.name), .wallstrip :global(.what) { font-size: 0.8125rem; } .wallstrip :global(svg) { height: 0.75rem; } .wallstrip :global(time) { font-size: 1.375rem; }
  .fades { transition: opacity 0.4s; } :global([data-idle]) .fades:not(:focus-within) { opacity: 0; }
  .flash { position: absolute; inset: 0; z-index: 7; pointer-events: none; border: 14px solid var(--p1); animation: flash 0.7s ease-in-out infinite alternate; } @keyframes flash { from { opacity: 1; } to { opacity: 0.15; } } @media (prefers-reduced-motion: reduce) { .flash { animation: none; } }
  .tools label { display: grid; } .tools select { height: 100%; } .tools { position: absolute; z-index: 6; top: calc(10px + var(--clear)); right: calc(10px + var(--right) * 0); display: flex; gap: 6px; } .tools :global(.btn:not([aria-pressed='true'])), .tools select { background: var(--panel); } .tools select { width: auto; max-width: 160px; } .tools .btn { position: relative; }
  .badge { position: absolute; top: -5px; right: -5px; min-width: 18px; padding: 0 4px; background: var(--ink); color: var(--ground); font-size: 0.75rem; line-height: 18px; border-radius: 9px; }
  .ask, .corner { position: absolute; background: var(--panel); border: var(--bw) solid var(--line-strong); box-shadow: var(--shadow); } .ask { z-index: 7; top: calc(60px + var(--clear)); right: 10px; width: min(300px, calc(100% - 20px)); padding: 14px; } .ask label { display: grid; gap: 4px; }
  .corner { z-index: 2; left: 10px; max-width: min(300px, calc(100% - 20px)); }
  .railbox { position: absolute; z-index: 2; top: 10px; left: 10px; bottom: 44px; width: 244px; overflow: auto; overscroll-behavior: contain; scrollbar-width: thin; pointer-events: none; } .railbox :global(li) { pointer-events: auto; }
  .banner { position: absolute; z-index: 5; top: calc(60px + var(--clear)); left: 10px; right: 10px; max-width: 420px; display: flex; align-items: center; gap: 6px; padding: 5px; background: var(--panel); border: var(--bw) solid var(--line-strong); box-shadow: var(--shadow); animation: drop 0.3s var(--ease); } .banner > button:first-child { flex: 1; min-width: 0; display: flex; align-items: center; gap: 9px; min-height: 48px; border: 0; background: none; text-align: left; } .banner span span, .banner strong { display: block; } @keyframes drop { from { transform: translateY(-16px); opacity: 0; } }
  .focus { padding: 14px; background: var(--raised); border-bottom: 2px solid var(--line-strong); gap: 7px; }
  :global(.me) { width: 20px; height: 20px; border-radius: 50%; background: #1a73e8; border: 3px solid #fff; box-shadow: 0 0 0 2px #1a73e8, 0 1px 6px #0008; }
</style>
