// Background maps. All are free without a key and credited on the map.
import type { StyleSpecification, LayerSpecification, SourceSpecification } from 'maplibre-gl'
import { drawing, isOut } from './savedmap'

export type MapStyle = 'auto' | 'street' | 'satellite' | 'terrain'
export const mapStyles: { id: MapStyle; name: string; about: string }[] = [
  { id: 'auto', name: 'Match the look', about: 'Coloured like the rest of the page' }, { id: 'street', name: 'Street', about: 'Full colour, with every street name' },
  { id: 'satellite', name: 'Satellite', about: 'Photos from above, with street names' }, { id: 'terrain', name: 'Terrain', about: 'Hills, trails and water' },
]
/** USGS covers the United States only. */
export const inUsa = (lat: number, lon: number) => (lat > 24 && lat < 50 && lon > -126 && lon < -66) || (lat > 50 && lat < 72 && lon > -170 && lon < -129) || (lat > 17 && lat < 23 && ((lon > -161 && lon < -154) || (lon > -68 && lon < -64)))

const usgs = (name: string) => ({ type: 'raster', tiles: [`https://basemap.nationalmap.gov/arcgis/rest/services/${name}/MapServer/tile/{z}/{y}/{x}`], tileSize: 256, maxzoom: 16, attribution: 'Map: <a href="https://www.usgs.gov/" target="_blank" rel="noopener">USGS The National Map</a>' }) as SourceSpecification
const world = { type: 'raster', tiles: ['https://tiles.maps.eox.at/wmts/1.0.0/s2cloudless_3857/default/g/{z}/{y}/{x}.jpg'], tileSize: 256, maxzoom: 14, attribution: '<a href="https://s2maps.eu" target="_blank" rel="noopener">Sentinel-2 cloudless</a> by EOX (contains modified Copernicus Sentinel data 2016)' } as SourceSpecification
const topo = { type: 'raster', tiles: ['https://a.tile.opentopomap.org/{z}/{x}/{y}.png', 'https://b.tile.opentopomap.org/{z}/{x}/{y}.png', 'https://c.tile.opentopomap.org/{z}/{x}/{y}.png'], tileSize: 256, maxzoom: 17, attribution: '© OpenStreetMap contributors, SRTM | © <a href="https://opentopomap.org" target="_blank" rel="noopener">OpenTopoMap</a> (CC-BY-SA)' } as SourceSpecification

const kept = new Map<string, Promise<StyleSpecification>>()
function get(url: string): Promise<StyleSpecification> {
  const had = kept.get(url)
  if (had) return had
  const p = fetch(url).then((r) => { if (!r.ok) throw new Error(String(r.status)); return r.json() as Promise<StyleSpecification> })
  kept.set(url, p)
  p.catch(() => kept.delete(url))
  return p
}

type Colour = (token: string) => string
/** One map drawing, dyed with the theme's own map colours. */
function dye(style: StyleSpecification, v: Colour): StyleSpecification {
  const rules: [RegExp, Record<string, string>][] = [
    [/^background$/, { 'background-color': v('--m-land') }], [/^water$/, { 'fill-color': v('--m-water') }], [/^waterway$/, { 'line-color': v('--m-water') }],
    [/^(landuse_park|landcover_glacier)$/, { 'fill-color': v('--m-green') }], [/^landuse_residential$/, { 'fill-color': v('--m-build') }], [/^road_area_pier|aeroway-area$/, { 'fill-color': v('--m-build') }], [/^aeroway|^road_pier/, { 'line-color': v('--m-road') }],
    [/^building$/, { 'fill-color': v('--m-build'), 'fill-outline-color': v('--m-road') }], [/^highway_(path|minor)$/, { 'line-color': v('--m-road') }], [/^highway_major_(inner|subtle)$/, { 'line-color': v('--m-main') }], [/^highway_(major|motorway)_casing$/, { 'line-color': v('--m-line') }],
    [/^highway_motorway_(inner|subtle)$/, { 'line-color': v('--m-motor') }], [/^railway.*dashline$/, { 'line-color': v('--m-land') }], [/^railway/, { 'line-color': v('--m-road') }], [/^boundary/, { 'line-color': v('--m-line') }],
    [/^highway_name/, { 'text-color': v('--m-text-2'), 'text-halo-color': v('--m-land') }], [/^place_/, { 'text-color': v('--m-text'), 'text-halo-color': v('--m-land') }], [/^water_name$/, { 'text-color': v('--m-text-2'), 'text-halo-color': v('--m-water') }],
  ]
  const layers = style.layers.filter((l) => l.id !== 'landcover_wood').map((l) => {
    const paint = rules.find(([re]) => re.test(l.id))?.[1]
    const more = /^highway_(major|motorway)_casing$/.test(l.id) ? { 'line-opacity': 0.55 } : /^(highway_name|place)/.test(l.id) ? { 'text-halo-width': 1.4, 'text-halo-blur': 0 } : {}
    return paint ? ({ ...l, paint: { ...l.paint, ...paint, ...more } } as LayerSpecification) : l
  })
  return { ...style, layers }
}
/** Street and town names from the drawn map, to go over photos. */
function names(style: StyleSpecification): { sources: StyleSpecification['sources']; layers: LayerSpecification[]; glyphs?: string; sprite?: StyleSpecification['sprite'] } {
  const layers = style.layers.filter((l) => /^(highway_name|place_)/.test(l.id)).map((l) => ({ ...l, paint: { ...l.paint, 'text-color': '#ffffff', 'text-halo-color': '#000000', 'text-halo-width': 1.6, 'text-halo-blur': 0 } }) as LayerSpecification)
  return { sources: style.sources, layers, glyphs: style.glyphs, sprite: style.sprite }
}

export interface Basemap { style: StyleSpecification; /** What our lines have to stand out from. */ dark: boolean; ok: boolean; /** The saved map, in place of one that can't be reached. */ standIn?: boolean }
export async function basemap(kind: MapStyle, own: string, at: { lat: number; lon: number }, v: Colour, darkTheme: boolean): Promise<Basemap> {
  const plain: StyleSpecification = { version: 8, sources: {}, layers: [{ id: 'ground', type: 'background', paint: { 'background-color': v('--m-land') } }] }
  const standIn = async (): Promise<Basemap> => ({ style: dye(await drawing('dark'), v), dark: darkTheme, ok: true, standIn: true })
  try {
    if (kind === 'auto') {
      if (own.includes('{z}')) return { style: { version: 8, sources: { tiles: { type: 'raster', tiles: [own], tileSize: 256, attribution: '© OpenStreetMap contributors' } }, layers: [{ id: 'tiles', type: 'raster', source: 'tiles' }] }, dark: false, ok: true }
      if (own) return await get(own).then((style) => ({ style, dark: darkTheme, ok: true }), standIn)
      return { style: dye(await drawing('dark'), v), dark: darkTheme, ok: true }
    }
    if (kind === 'street') return { style: await drawing('bright'), dark: false, ok: true }
    if (await isOut()) return await standIn()
    const us = inUsa(at.lat, at.lon)
    if (kind === 'terrain') return { style: { version: 8, sources: { photo: us ? usgs('USGSTopo') : topo }, layers: [{ id: 'photo', type: 'raster', source: 'photo' }] }, dark: false, ok: true }
    const over = await drawing('dark').then(names).catch(() => ({ sources: {}, layers: [], glyphs: undefined, sprite: undefined }))
    return { style: { version: 8, sources: { ...over.sources, photo: us ? usgs('USGSImageryOnly') : world }, layers: [{ id: 'photo', type: 'raster', source: 'photo' }, ...over.layers], ...(over.glyphs ? { glyphs: over.glyphs } : {}), ...(over.sprite ? { sprite: over.sprite } : {}) }, dark: true, ok: true }
  } catch { return { style: plain, dark: darkTheme, ok: false } }
}
