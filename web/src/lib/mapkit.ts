// Everything that touches MapLibre. Loaded only when a map is on screen.
// Pins, clusters and unit labels are drawn here rather than with map fonts, so any background style works, or none.
import type * as GeoJSON from 'geojson'
import * as gl from 'maplibre-gl'
import workerUrl from 'maplibre-gl/dist/maplibre-gl-worker.mjs?url'
import 'maplibre-gl/dist/maplibre-gl.css'
import { basemap, type MapStyle } from './basemap'
import { layout, type Box, type Item } from './labels'
import { Overlay, type Pulse } from './overlay'
import { distance } from './format'
import type { Place } from './places'
import type { Call, Incident, Priority, Service, TrackPoint, Unit } from './types'
import { category, services, unitStep } from './vocab'

gl.setWorkerUrl(workerUrl)
type FC = GeoJSON.FeatureCollection
type LatLon = { lat: number; lon: number }
const empty = (): FC => ({ type: 'FeatureCollection', features: [] })
const point = (lat: number, lon: number, properties: Record<string, unknown>): GeoJSON.Feature => ({ type: 'Feature', properties, geometry: { type: 'Point', coordinates: [lon, lat] } })
const reduced = () => matchMedia('(prefers-reduced-motion: reduce)').matches
/** How big a pin's head is, by how serious it is. */
const PIN_RADIUS: Record<Priority, number> = { p1: 17, p2: 15, p3: 13, p4: 11 }
const LABEL_ZOOM = 9.5, CLUSTER_MAX = 16, STACK_MAX = 5, MAX_FLOWS = 10

/** A circle on the ground, as a polygon. */
export function ring(lat: number, lon: number, radiusM: number, n = 48): [number, number][] {
  const dLat = radiusM / 111_320, dLon = dLat / Math.cos((lat * Math.PI) / 180)
  return Array.from({ length: n + 1 }, (_, i) => { const a = (i / n) * 2 * Math.PI; return [lon + dLon * Math.cos(a), lat + dLat * Math.sin(a)] })
}
const styled = getComputedStyle(document.documentElement), token = (n: string) => styled.getPropertyValue(n).trim()
const colourOf = (s: string) => token(services[s as Service]?.colour.slice(4, -1) ?? '--other')
const labelFont = () => `600 14px ${token('--font')}`

export interface MapEvents { call?: (id: number) => void; incident?: (id: number) => void; unit?: (id: number) => void; stack?: (calls: number[]) => void; click?: (lat: number, lon: number) => void; ready?: () => void; background?: (ok: boolean) => void; /** The first piece of the background is on screen. */ drawn?: () => void; touched?: () => void }
export interface Heat { points: [number, number, number][]; strength: number; reach: number }

export class LiveMap {
  readonly map: gl.Map
  readonly overlay: Overlay
  private data: Record<string, FC> = { heat: empty(), glow: empty(), warnings: empty(), calls: empty(), fresh: empty(), open: empty(), places: empty(), placeNames: empty(), ring: empty(), units: empty(), labels: empty(), trail: empty() }
  private heat: Heat | null = null
  private radar = false
  private marker: gl.Marker | null = null
  private me: gl.Marker | null = null
  private dead = false
  private run = 0
  private dark = true
  private anchors = new Set<() => void>()
  private units: { u: Unit; label: string; w: number }[] = []
  private stacks: { incident: Incident; image: string; w: number; h: number }[] = []
  private open: Incident[] = []
  private names: { lat: number; lon: number; text: string; w: number }[] = []
  private pad = { top: 0, right: 0, bottom: 0, left: 0 }
  /** The opening view, kept in the part that can be seen until something else moves the map. */
  private home: { center: [number, number]; zoom: number } | null

  constructor(el: HTMLElement, private theme: string, private styleUrl: string, center: [number, number], zoom: number, private events: MapEvents, private kind: MapStyle = 'auto') {
    this.map = new gl.Map({ container: el, style: { version: 8, sources: {}, layers: [] }, center, zoom, attributionControl: false, dragRotate: false, pitchWithRotate: false, fadeDuration: reduced() ? 0 : 200 })
    this.home = { center, zoom }
    this.map.touchZoomRotate.disableRotation()
    this.map.addControl(new gl.AttributionControl({ compact: true }))
    if (!matchMedia('(pointer: coarse)').matches) this.map.addControl(new gl.NavigationControl({ showCompass: false }), 'bottom-right')
    this.map.addControl(new gl.ScaleControl({ unit: (navigator.language || 'en-US').endsWith('US') ? 'imperial' : 'metric' }))
    this.overlay = new Overlay(this.map)
    this.map.setMissingStyleImageResolver(async (id) => { await document.fonts.load(labelFont()).catch(() => {}); if (!this.dead) this.draw(id) })
    this.map.on('click', (e) => void this.clicked(e))
    for (const layer of ['open', 'fresh', 'pins', 'clusters', 'units', 'labels']) {
      this.map.on('mouseenter', layer, () => { this.map.getCanvas().style.cursor = 'pointer' })
      this.map.on('mouseleave', layer, () => { this.map.getCanvas().style.cursor = '' })
    }
    this.map.on('move', () => this.anchors.forEach((f) => f()))
    this.map.on('zoomend', () => this.place())
    this.map.on('moveend', () => this.place())
    for (const type of ['mousedown', 'touchstart', 'wheel'] as const) this.map.on(type, () => { this.home = null; this.events.touched?.() })
    this.map.on('error', (e) => { if ((e as { sourceId?: string }).sourceId === 'photo') this.events.background?.(false) })
    const first = (e: gl.MapSourceDataEvent) => {
      if (!e.tile || e.sourceId in this.data) return
      this.map.off('sourcedata', first)
      this.map.once('render', () => this.events.drawn?.())
    }
    this.map.on('sourcedata', first)
    void this.background()
  }

  private async background() {
    const mine = ++this.run, at = this.map.getCenter()
    const b = await basemap(this.kind, this.styleUrl, { lat: at.lat, lon: at.lng }, token, document.documentElement.dataset.scheme !== 'light')
    if (this.dead || mine !== this.run) return
    this.dark = b.dark
    this.overlay.setHalo(b.dark ? '#000000' : '#ffffff')
    this.map.setStyle(b.style, { diff: false })
    this.map.once('style.load', () => { if (this.dead || mine !== this.run) return; this.layers(); this.place(); this.events.ready?.(); this.events.background?.(b.ok); if (!b.ok) this.events.drawn?.() })
  }

  private layers() {
    const m = this.map, dark = this.dark, ink = this.kind === 'auto' && !this.styleUrl ? token('--ink') : dark ? '#ffffff' : '#101820'
    for (const [id, data] of Object.entries(this.data)) {
      if (m.getSource(id)) continue
      m.addSource(id, { type: 'geojson', data, ...(id === 'calls' ? { cluster: true, clusterRadius: 38, clusterMaxZoom: CLUSTER_MAX, clusterProperties: { top: ['min', ['get', 'rank']], fade: ['max', ['get', 'fade']] } } : {}) })
    }
    this.rain()
    m.addLayer({ id: 'glow', type: 'fill', source: 'glow', paint: { 'fill-color': ['get', 'colour'], 'fill-opacity': 0.1 } })
    m.addLayer({ id: 'glow-soft', type: 'line', source: 'glow', paint: { 'line-color': ['get', 'colour'], 'line-width': 10, 'line-blur': 9, 'line-opacity': 0.55 } })
    m.addLayer({ id: 'glow-edge', type: 'line', source: 'glow', paint: { 'line-color': ['get', 'colour'], 'line-width': 2 } })
    m.addLayer({ id: 'warnings', type: 'fill', source: 'warnings', paint: { 'fill-color': ['get', 'colour'], 'fill-opacity': 0.16 } })
    m.addLayer({ id: 'warnings-edge', type: 'line', source: 'warnings', paint: { 'line-color': ['get', 'colour'], 'line-width': 2.5 } })
    m.addLayer({ id: 'heat', type: 'heatmap', source: 'heat', paint: { 'heatmap-weight': ['get', 'w'], 'heatmap-color': ['interpolate', ['linear'], ['heatmap-density'], 0, 'rgba(0,0,0,0)', ...this.ramp()] } })
    this.warm()
    m.addLayer({ id: 'places', type: 'fill', source: 'places', paint: { 'fill-color': ['get', 'colour'], 'fill-opacity': 0.08 } })
    m.addLayer({ id: 'places-back', type: 'line', source: 'places', paint: { 'line-color': dark ? '#000000' : '#ffffff', 'line-width': 5, 'line-opacity': 0.55 } })
    m.addLayer({ id: 'places-edge', type: 'line', source: 'places', paint: { 'line-color': ['get', 'colour'], 'line-width': 2.5 } })
    m.addLayer({ id: 'places-middle', type: 'circle', source: 'placeNames', filter: ['has', 'middle'], paint: { 'circle-radius': 5, 'circle-color': ['get', 'colour'], 'circle-stroke-width': 2, 'circle-stroke-color': dark ? '#000000' : '#ffffff' } })
    m.addLayer({ id: 'places-names', type: 'symbol', source: 'placeNames', filter: ['has', 'icon'], layout: { 'icon-image': ['get', 'icon'], 'icon-allow-overlap': true, 'icon-ignore-placement': true } })
    m.addLayer({ id: 'ring', type: 'fill', source: 'ring', paint: { 'fill-color': ink, 'fill-opacity': 0.1 } })
    m.addLayer({ id: 'ring-edge', type: 'line', source: 'ring', paint: { 'line-color': ink, 'line-width': 1.5, 'line-dasharray': [2, 2] } })
    m.addLayer({ id: 'trail', type: 'line', source: 'trail', filter: ['==', ['geometry-type'], 'LineString'], layout: { 'line-join': 'round', 'line-cap': 'round' }, paint: { 'line-color': ink, 'line-width': 2.5, 'line-opacity': 0.75 } })
    m.addLayer({ id: 'trail-dots', type: 'circle', source: 'trail', filter: ['==', ['geometry-type'], 'Point'], paint: { 'circle-radius': ['case', ['get', 'now'], 8, 4], 'circle-color': ['case', ['get', 'now'], token('--live'), ink], 'circle-stroke-width': 2, 'circle-stroke-color': token('--ground') } })
    m.addLayer({ id: 'clusters', type: 'symbol', source: 'calls', filter: ['has', 'point_count'], layout: { 'icon-image': ['concat', 'cluster|', ['to-string', ['get', 'top']], '|', ['to-string', ['get', 'point_count_abbreviated']]], 'icon-allow-overlap': true, 'icon-ignore-placement': true }, paint: { 'icon-opacity': ['get', 'fade'] } })
    m.addLayer({ id: 'pins', type: 'symbol', source: 'calls', filter: ['!', ['has', 'point_count']], layout: { 'icon-image': ['get', 'icon'], 'icon-anchor': 'bottom', 'icon-allow-overlap': true, 'icon-ignore-placement': true, 'symbol-sort-key': ['-', 0, ['get', 'rank']] }, paint: { 'icon-opacity': ['get', 'fade'] } })
    m.addLayer({ id: 'fresh', type: 'symbol', source: 'fresh', layout: { 'icon-image': ['get', 'icon'], 'icon-anchor': 'bottom', 'icon-allow-overlap': true, 'icon-ignore-placement': true }, paint: { 'icon-opacity': ['get', 'fade'] } })
    m.addLayer({ id: 'units', type: 'symbol', source: 'units', layout: { 'icon-image': ['get', 'icon'], 'icon-allow-overlap': true, 'icon-ignore-placement': true }, paint: { 'icon-opacity': ['get', 'fade'] } })
    m.addLayer({ id: 'open', type: 'symbol', source: 'open', layout: { 'icon-image': ['get', 'icon'], 'icon-anchor': 'bottom', 'icon-allow-overlap': true, 'icon-ignore-placement': true, 'symbol-sort-key': ['-', 0, ['get', 'rank']] }, paint: { 'icon-opacity': ['get', 'fade'] } })
    m.addLayer({ id: 'labels', type: 'symbol', source: 'labels', layout: { 'icon-image': ['get', 'icon'], 'icon-anchor': 'left', 'icon-allow-overlap': true, 'icon-ignore-placement': true, 'icon-offset': ['get', 'offset'] }, paint: { 'icon-opacity': ['get', 'fade'] } })
  }
  private ramp(): (number | string)[] {
    const one = document.documentElement.dataset.theme
    if (this.kind === 'auto' && (one === 'red' || one === 'amber')) return [0.2, `color-mix(in srgb, ${token('--ink')} 30%, black)`, 0.6, token('--ink-2'), 1, token('--ink')].map((c) => (typeof c === 'string' ? solid(c) : c))
    return this.dark ? [0.15, '#274a63', 0.4, '#2f8a86', 0.65, '#e0a83a', 0.85, '#ef6a3a', 1, '#fff0c8'] : [0.15, '#a9cfd6', 0.4, '#5aa79a', 0.65, '#e3b04b', 0.85, '#d9632c', 1, '#8a1d12']
  }
  private warm() {
    const m = this.map, h = this.heat
    if (!m.getLayer('heat')) return
    m.setLayoutProperty('heat', 'visibility', h ? 'visible' : 'none')
    if (!h) return
    m.setPaintProperty('heat', 'heatmap-radius', ['interpolate', ['linear'], ['zoom'], 8, 12 * h.reach, 14, 38 * h.reach])
    m.setPaintProperty('heat', 'heatmap-intensity', ['interpolate', ['linear'], ['zoom'], 8, 0.5 * h.strength, 14, 1.4 * h.strength])
    m.setPaintProperty('heat', 'heatmap-opacity', 0.75)
  }
  private set(id: string, data: FC) {
    this.data[id] = data
    ;(this.map.getSource(id) as gl.GeoJSONSource | undefined)?.setData(data)
  }

  setTheme(t: string) { if (t !== this.theme) { this.theme = t; void this.background() } }
  setKind(k: MapStyle) { if (k !== this.kind) { this.kind = k; void this.background() } }
  /** Space taken by the sheet or a rail, so "in the middle" means the middle of what can be seen. */
  setPad(pad: Partial<LiveMap['pad']>) {
    this.pad = { ...this.pad, ...pad }
    if (!this.home) return
    // The zoom that comes with the site suits a view about 900 px wide.
    const wide = this.map.getContainer().clientWidth - this.pad.left - this.pad.right, less = Math.min(0, Math.max(-1.2, Math.log2(Math.max(1, wide) / 900)))
    this.map.jumpTo({ center: this.home.center, zoom: this.home.zoom + less, padding: this.room })
  }

  /** `focus` keeps one incident bright and fades the rest. The ones in `alone` are never folded into a cluster. */
  setCalls(calls: Call[], selected: number | null, now: number, hours: number, focus: number | null = null, alone: ReadonlySet<number> = new Set()) {
    const pin = (c: Call) => {
      const age = Math.max(this.heat ? 0.3 : 0.45, (this.heat ? 0.5 : 1) - Math.max(0, (now - c.startedAt) / (hours * 3.6e6)) * 0.55)
      return point(c.placement!.lat, c.placement!.lon, { id: c.id, rank: Number((c.priority ?? 'p4')[1]), icon: `pin|${c.category ?? 'other'}|${c.priority ?? 'p4'}|${c.service}|${c.id === selected ? 1 : 0}`, fade: c.id === selected ? 1 : focus !== null && c.incidentId !== focus ? 0.18 : age })
    }
    const placed = calls.filter((c) => c.placement)
    this.set('calls', { type: 'FeatureCollection', features: placed.filter((c) => !alone.has(c.id)).map(pin) })
    this.set('fresh', { type: 'FeatureCollection', features: placed.filter((c) => alone.has(c.id)).map(pin) })
  }
  /** Open incidents stand on their own, never folded into a cluster. */
  setOpen(incidents: Incident[], selected: number | null, focus: number | null = null) {
    this.open = incidents.filter((i) => i.placement)
    this.set('open', { type: 'FeatureCollection', features: this.open.map((i) => point(i.placement!.lat, i.placement!.lon, { id: i.id, rank: Number(i.priority[1]), icon: `pin|${i.category}|${i.priority}|${i.service}|${i.id === selected ? 1 : 2}`, fade: focus !== null && i.id !== focus ? 0.22 : 1 })) })
    this.place()
  }
  setRing(p: (LatLon & { radiusM: number }) | null) {
    this.set('ring', p && p.radiusM > 0 ? { type: 'FeatureCollection', features: [{ type: 'Feature', properties: {}, geometry: { type: 'Polygon', coordinates: [ring(p.lat, p.lon, p.radiusM)] } }] } : empty())
  }
  /** Circles that stay on the map: the places alerts watch, named at the top of each. */
  setPlaces(list: Place[]) {
    const one = document.documentElement.dataset.theme, plain = one === 'red' || one === 'amber'
    const all = list.map((p) => ({ ...p, colour: plain ? solid(token('--ink')) : p.colour })).toSorted((a, b) => b.radiusM - a.radiusM)
    this.set('places', { type: 'FeatureCollection', features: all.map((p) => ({ type: 'Feature', properties: { colour: p.colour }, geometry: { type: 'Polygon', coordinates: [ring(p.lat, p.lon, p.radiusM, 96)] } })) })
    const g = document.createElement('canvas').getContext('2d')!
    g.font = labelFont()
    const named = all.filter((p) => p.name).map((p) => { const text = `${p.name.replaceAll('|', ' ').slice(0, 40)}, ${distance(p.radiusM)}`; return { lat: p.lat + p.radiusM / 111_320, lon: p.lon, text, colour: p.colour, w: Math.ceil(g.measureText(text).width) + 25 } })
    this.names = named
    this.set('placeNames', { type: 'FeatureCollection', features: [...all.map((p) => point(p.lat, p.lon, { middle: 1, colour: p.colour })), ...named.map((n) => point(n.lat, n.lon, { icon: `place|${n.colour}|${n.text}` }))] })
    this.place()
  }
  /** Units on scene are listed in one plate beside their incident; the rest get a marker each. */
  setUnits(units: Unit[], o: { flows: boolean; focus?: number | null } = { flows: true }) {
    const focus = o.focus ?? null, at = new Map(this.open.map((i) => [i.id, i]))
    const fade = (u: Unit) => (focus !== null && u.incidentId !== focus ? 0.22 : 1)
    const there = new Map<number, Unit[]>(), alone: Unit[] = []
    for (const u of units) {
      if (u.lat === null || u.lon === null) continue
      if (u.status === 'on_scene' && u.locSource !== 'gps' && at.has(u.incidentId ?? -1)) there.set(u.incidentId!, [...(there.get(u.incidentId!) ?? []), u])
      else alone.push(u)
    }
    const g = document.createElement('canvas').getContext('2d')!
    g.font = labelFont()
    const width = (s: string) => Math.ceil(g.measureText(s).width)
    this.stacks = [...there].map(([id, list]) => {
      const named = list.slice(0, STACK_MAX), more = list.length - named.length
      const lines = [...named.map((u) => u.name), ...(more ? [`+${more} more`] : [])]
      return { incident: at.get(id)!, image: `stack|${fade(list[0]!)}|${[...named.map((u) => `${u.service}~${u.name}`), ...(more ? [`~+${more} more`] : [])].join(';')}`, w: Math.max(...lines.map(width)) + 22, h: lines.length * 18 + 6 }
    })
    this.units = alone.map((u) => { const label = u.locSource === 'gps' ? u.name : `≈ ${u.name}`; return { u, label, w: width(label) + 12 } })
    this.focus = focus
    this.set('units', { type: 'FeatureCollection', features: alone.map((u) => point(u.lat!, u.lon!, { id: u.id, fade: fade(u), icon: `unit|${u.service}|${u.locSource === 'gps' ? 1 : 0}|${unitStep[u.status] ?? 0}` })) })
    // More than a handful of lines is a tangle, so the units heard last get them.
    this.overlay.setFlows(!o.flows ? [] : alone.filter((u) => u.destLat !== null && u.destLon !== null && fade(u) === 1).toSorted((a, b) => (b.lastHeardAt ?? 0) - (a.lastHeardAt ?? 0)).slice(0, MAX_FLOWS).map((u) => ({ from: [u.lon!, u.lat!], to: [u.destLon!, u.destLat!], colour: colourOf(u.service), exact: u.locSource === 'gps' })))
    this.place()
  }
  private focus: number | null = null
  /** Finds room for every name at the current zoom. */
  private place() {
    if (this.dead) return
    if (this.map.getZoom() < LABEL_ZOOM) { this.set('labels', empty()); return }
    const w = this.map.getContainer().clientWidth, h = this.map.getContainer().clientHeight
    const at = (lat: number, lon: number) => this.map.project([lon, lat]), seen = (p: { x: number; y: number }) => p.x > -60 && p.y > -60 && p.x < w + 60 && p.y < h + 60
    const pins: Box[] = this.open.map((i) => at(i.placement!.lat, i.placement!.lon)).filter(seen).map((p) => ({ x: p.x - 20, y: p.y - 44, w: 40, h: 46 }))
    const marks: Box[] = this.units.map(({ u }) => at(u.lat!, u.lon!)).filter(seen).map((p) => ({ x: p.x - 9, y: p.y - 9, w: 18, h: 18 }))
    const names: Box[] = this.names.flatMap((n) => { const p = at(n.lat, n.lon); return seen(p) ? [{ x: p.x - n.w / 2, y: p.y - 10, w: n.w, h: 20 }] : [] })
    const items: Item[] = [], features = new Map<number, (o: [number, number]) => GeoJSON.Feature>()
    for (const s of this.stacks) {
      const p = at(s.incident.placement!.lat, s.incident.placement!.lon)
      if (!seen(p)) continue
      const id = -s.incident.id, fade = this.focus !== null && s.incident.id !== this.focus ? 0.22 : 1
      items.push({ id, x: p.x, y: p.y - 22, w: s.w, h: s.h, gap: 24 })
      features.set(id, ([x, y]) => point(s.incident.placement!.lat, s.incident.placement!.lon, { incident: s.incident.id, icon: s.image, fade, offset: [x, y - 22] }))
    }
    for (const { u, label, w: width } of this.units) {
      const p = at(u.lat!, u.lon!)
      if (!seen(p) || (this.focus !== null && u.incidentId !== this.focus)) continue
      items.push({ id: u.id, x: p.x, y: p.y, w: width, h: 20, gap: 12 })
      features.set(u.id, (offset) => point(u.lat!, u.lon!, { id: u.id, icon: `label|${label}`, fade: 1, offset }))
    }
    const spots = layout(items, [...pins, ...marks, ...names])
    this.set('labels', { type: 'FeatureCollection', features: items.flatMap((i) => { const s = spots.get(i.id); return s ? [features.get(i.id)!(s)] : [] }) })
  }
  /** Rings that keep coming out of these pins, newest first. */
  setPulses(pins: { lat: number; lon: number; service: Service; priority: Priority | null; open: boolean }[], reach: number) {
    this.overlay.setPulses(pins.map((p): Pulse => { const r = PIN_RADIUS[p.priority ?? 'p4'] + (p.open ? 2 : 0); return { at: [p.lon, p.lat], colour: colourOf(p.service), up: r + 8, from: r } }), reach)
  }
  setTrails(trails: { points: [number, number][]; service: Service }[]) { this.overlay.setTrails(trails.map((t) => ({ points: t.points, colour: colourOf(t.service) }))) }
  ripple(lat: number, lon: number, service: Service, strong: boolean) { this.overlay.ripple(lat, lon, colourOf(service), strong) }
  setTrail(track: TrackPoint[], at = track.length - 1) {
    const seen = track.slice(0, at + 1)
    const line: GeoJSON.Feature[] = seen.length > 1 ? [{ type: 'Feature', properties: {}, geometry: { type: 'LineString', coordinates: seen.map((p) => [p.lon, p.lat]) } }] : []
    this.set('trail', { type: 'FeatureCollection', features: [...line, ...seen.map((p, i) => point(p.lat, p.lon, { now: i === at }))] })
  }
  setHeat(h: Heat | null) {
    const same = this.heat?.points === h?.points
    this.heat = h
    if (!same) this.set('heat', { type: 'FeatureCollection', features: (h?.points ?? []).map(([lat, lon, w]) => point(lat, lon, { w })) })
    this.warm()
  }
  setRadar(on: boolean) { this.radar = on; this.rain() }
  private rain() {
    const m = this.map
    if (!m.isStyleLoaded() && !m.getSource('calls')) return
    if (m.getLayer('radar')) m.removeLayer('radar')
    if (m.getSource('radar')) m.removeSource('radar')
    if (!this.radar) return
    m.addSource('radar', { type: 'raster', tiles: [`https://mesonet.agron.iastate.edu/cache/tile.py/1.0.0/nexrad-n0q-900913/{z}/{x}/{y}.png?t=${Math.floor(Date.now() / 300_000)}`], tileSize: 256, maxzoom: 10, attribution: 'Radar: NWS NEXRAD via <a href="https://mesonet.agron.iastate.edu/" target="_blank" rel="noopener">Iowa Environmental Mesonet</a>' })
    m.addLayer({ id: 'radar', type: 'raster', source: 'radar', paint: { 'raster-opacity': 0.55, 'raster-fade-duration': 0 } }, m.getLayer('warnings') ? 'warnings' : undefined)
  }
  /** Outlines of the places whose channel is talking. */
  setGlow(lit: { shape: [number, number][][][]; service: Service }[]) {
    this.set('glow', { type: 'FeatureCollection', features: lit.map((l) => ({ type: 'Feature', properties: { colour: colourOf(l.service) }, geometry: { type: 'MultiPolygon', coordinates: l.shape } })) })
  }
  setWarnings(data: FC | null) { this.set('warnings', data ?? empty()) }

  private get room() { return { top: this.pad.top, right: this.pad.right, bottom: this.pad.bottom, left: this.pad.left } }
  fly(lat: number, lon: number, zoom = Math.max(14, this.map.getZoom())) {
    this.home = null
    const o = { center: [lon, lat] as [number, number], zoom, padding: this.room }
    if (reduced()) this.map.jumpTo(o); else this.map.flyTo({ ...o, duration: 900 })
  }
  fit(points: [number, number][], maxZoom = 15) {
    if (!points.length) return
    this.home = null
    const b = new gl.LngLatBounds()
    points.forEach(([lat, lon]) => b.extend([lon, lat]))
    const el = this.map.getContainer(), r = this.room, edge = Math.max(16, Math.min(60, (el.clientHeight - r.top - r.bottom) / 5, (el.clientWidth - r.left - r.right) / 5))
    const cam = this.map.cameraForBounds(b, { padding: { top: r.top + edge, right: r.right + edge, bottom: r.bottom + edge, left: r.left + edge }, absolutePadding: true, maxZoom })
    // Absolute: the room the map already keeps free is part of this, not on top of it.
    if (!cam?.center || !Number.isFinite(cam.zoom)) return
    const o = { center: cam.center, zoom: cam.zoom, padding: cam.padding }
    if (reduced()) this.map.jumpTo(o); else this.map.easeTo({ ...o, duration: 700 })
  }
  /** Keeps an element at a place on the map. `move` gets the spot in pixels and the size of the part that can be seen. */
  anchor(at: () => LatLon | null, move: (x: number, y: number, room: Box) => void): () => void {
    const f = () => {
      const a = at()
      if (!a) return
      const p = this.map.project([a.lon, a.lat]), el = this.map.getContainer(), r = this.room
      move(p.x, p.y, { x: r.left, y: r.top, w: el.clientWidth - r.left - r.right, h: el.clientHeight - r.top - r.bottom })
    }
    this.anchors.add(f); f()
    return () => this.anchors.delete(f)
  }
  /** A pin to drag. Pass null to take it away. */
  handle(at: LatLon | null, moved?: (lat: number, lon: number) => void) {
    if (at && this.marker?.isDraggable() === !!moved) { this.marker!.setLngLat([at.lon, at.lat]); return }
    this.marker?.remove(); this.marker = null
    if (!at) return
    const m = new gl.Marker({ draggable: !!moved, color: token('--live'), scale: moved ? 1.35 : 1 }).setLngLat([at.lon, at.lat]).addTo(this.map)
    m.on('dragend', () => { const p = m.getLngLat(); moved?.(p.lat, p.lng) })
    this.marker = m
  }
  setMe(at: LatLon | null) {
    if (!at) { this.me?.remove(); this.me = null; return }
    if (!this.me) {
      const el = document.createElement('div')
      el.className = 'me'; el.setAttribute('role', 'img'); el.setAttribute('aria-label', 'You are here')
      this.me = new gl.Marker({ element: el })
    }
    this.me.setLngLat([at.lon, at.lat]).addTo(this.map)
  }
  resize() { this.map.resize() }
  destroy() { this.dead = true; this.overlay.destroy(); this.map.remove() }

  private async clicked(e: gl.MapMouseEvent) {
    // While a pin is being moved, every tap says where it goes, also on top of something.
    if (this.marker?.isDraggable()) { this.events.click?.(e.lngLat.lat, e.lngLat.lng); return }
    const layers = ['labels', 'open', 'fresh', 'units', 'pins', 'clusters'].filter((l) => this.map.getLayer(l)), slack = matchMedia('(pointer: coarse)').matches ? 12 : 4
    const { x, y } = e.point
    const hit = this.map.queryRenderedFeatures([x, y], { layers })[0] ?? this.map.queryRenderedFeatures([[x - slack, y - slack], [x + slack, y + slack]], { layers })[0]
    if (!hit) { this.events.click?.(e.lngLat.lat, e.lngLat.lng); return }
    const id = Number(hit.properties.id)
    if (hit.properties.incident) this.events.incident?.(Number(hit.properties.incident))
    else if (hit.layer.id === 'units' || hit.layer.id === 'labels') this.events.unit?.(id)
    else if (hit.layer.id === 'open') this.events.incident?.(id)
    else if (hit.layer.id === 'pins' || hit.layer.id === 'fresh') this.events.call?.(id)
    else {
      const src = this.map.getSource('calls') as gl.GeoJSONSource, cluster = Number(hit.properties.cluster_id), zoom = await src.getClusterExpansionZoom(cluster)
      // Calls at one address never come apart by zooming, so list them.
      if (zoom > CLUSTER_MAX) this.events.stack?.((await src.getClusterLeaves(cluster, 50, 0)).map((f) => Number(f.properties?.id)))
      else this.map.easeTo({ center: (hit.geometry as GeoJSON.Point).coordinates as [number, number], zoom: zoom + 0.2, padding: this.room, duration: reduced() ? 0 : 500 })
    }
  }

  // Pins say priority by fill and size, service by the edge, category by the picture.
  private draw(id: string) {
    const [kind, a = '', b = '', c = '', d = ''] = id.split('|')
    if (this.map.hasImage(id)) return
    // A picture the background style asks for but doesn't ship.
    if (!kind || !['pin', 'cluster', 'unit', 'label', 'stack', 'place'].includes(kind)) { this.map.addImage(id, { width: 1, height: 1, data: new Uint8Array(4) }); return }
    const v = token
    const fills: Record<string, [string, string]> = { p1: [v('--p1'), v('--on-p1')], p2: [v('--p2'), v('--on-p2')], p3: [v('--raised'), v('--ink')], p4: [v('--raised'), v('--ink-2')] }
    const dpr = Math.min(3, Math.ceil(devicePixelRatio || 1)), el = document.createElement('canvas'), g = el.getContext('2d')!
    const size = (w: number, h: number) => { el.width = Math.ceil(w) * dpr; el.height = Math.ceil(h) * dpr; g.scale(dpr, dpr) }
    const plate = (x: number, y: number, w: number, h: number) => { g.fillStyle = v('--panel'); g.fillRect(x, y, w, h); g.strokeStyle = v('--line-strong'); g.lineWidth = 1; g.strokeRect(x + 0.5, y + 0.5, w - 1, h - 1) }
    if (kind === 'pin') {
      const pri = b as Priority, r = PIN_RADIUS[pri] + (d === '1' ? 5 : d === '2' ? 2 : 0), w = r * 2 + 8, [fill, ink] = fills[pri]!
      size(w, w + 4)
      const x = w / 2, y = r + 4
      g.beginPath(); g.moveTo(x - 6, y + r - 2); g.lineTo(x, y + r + 7); g.lineTo(x + 6, y + r - 2); g.closePath()
      g.fillStyle = colourOf(c); g.fill()
      g.beginPath(); g.arc(x, y, r, 0, 7); g.fillStyle = fill; g.fill()
      g.lineWidth = 3; g.strokeStyle = colourOf(c); g.stroke()
      if (d === '1') { g.beginPath(); g.arc(x, y, r + 2.5, 0, 7); g.lineWidth = 2; g.strokeStyle = v('--ink'); g.stroke() }
      const s = (r * 1.35) / 24
      g.translate(x - 12 * s, y - 12 * s); g.scale(s, s)
      g.lineWidth = 2; g.lineCap = g.lineJoin = 'round'; g.strokeStyle = ink; g.stroke(new Path2D(category(a).icon))
    } else if (kind === 'cluster') {
      const [fill] = fills[`p${a}`] ?? fills.p4!
      size(30, 26)
      // Quiet on purpose: a stack of earlier calls. The bar is the most serious one in it.
      g.beginPath(); g.roundRect(1, 1, 28, 24, 3); g.fillStyle = v('--panel'); g.fill(); g.lineWidth = 1; g.strokeStyle = v('--line-strong'); g.stroke()
      g.fillStyle = a === '1' || a === '2' ? fill : v('--line-strong'); g.fillRect(2, 20, 26, 4)
      g.fillStyle = v('--ink-2'); g.font = labelFont(); g.textAlign = 'center'; g.textBaseline = 'middle'; g.fillText(b, 15, 11)
    } else if (kind === 'unit') {
      size(28, 28)
      const step = Number(c), col = colourOf(a)
      g.beginPath(); g.arc(14, 14, 12, 0, 7); g.fillStyle = v('--panel'); g.fill()
      // A dashed edge: worked out from what was said, not measured.
      if (b !== '1') g.setLineDash([2.5, 2.5])
      g.lineWidth = 1.2; g.strokeStyle = v('--line-strong'); g.stroke(); g.setLineDash([])
      // The ring fills as the job goes on: sent, on the way, there, transporting.
      if (step) { g.beginPath(); g.arc(14, 14, 11, -Math.PI / 2, -Math.PI / 2 + (step / 4) * Math.PI * 2); g.lineWidth = 3.5; g.strokeStyle = v('--ink'); g.stroke() }
      g.lineWidth = 2.5; g.strokeStyle = g.fillStyle = col
      if (b === '1') g.fillRect(9, 9, 10, 10); else g.strokeRect(9.8, 9.8, 8.4, 8.4)
    } else if (kind === 'place') {
      g.font = labelFont()
      const w = Math.ceil(g.measureText(b).width) + 25
      size(w, 20); plate(0, 0, w, 20)
      g.fillStyle = a; g.fillRect(6, 5, 9, 10)
      g.font = labelFont(); g.fillStyle = v('--ink'); g.textBaseline = 'middle'; g.fillText(b, 20, 10.5)
    } else if (kind === 'label') {
      g.font = labelFont()
      const w = Math.ceil(g.measureText(a).width) + 12
      size(w, 20); plate(0, 0, w, 20)
      g.font = labelFont(); g.fillStyle = v('--ink'); g.textBaseline = 'middle'; g.fillText(a, 6, 10.5)
    } else {
      const lines = b.split(';').map((s) => s.split('~') as [string, string])
      g.font = labelFont()
      const w = Math.ceil(Math.max(...lines.map(([, n]) => g.measureText(n).width))) + 22, h = lines.length * 18 + 6
      size(w, h); plate(0, 0, w, h)
      g.font = labelFont(); g.textBaseline = 'middle'
      lines.forEach(([s, n], i) => { const y = 3 + i * 18; if (s) { g.fillStyle = colourOf(s); g.fillRect(6, y + 4, 4, 10) } g.fillStyle = v('--ink'); g.fillText(n, 15, y + 9.5) })
    }
    this.map.addImage(id, g.getImageData(0, 0, el.width, el.height), { pixelRatio: dpr })
  }
}
/** Turns any CSS colour into one the map understands. */
function solid(css: string): string {
  const g = document.createElement('canvas').getContext('2d')!
  g.fillStyle = css; g.fillRect(0, 0, 1, 1)
  const [r, gr, b] = g.getImageData(0, 0, 1, 1).data
  return `rgb(${r},${gr},${b})`
}
