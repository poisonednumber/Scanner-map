import type { MapStyle } from '../../lib/basemap'
import { router } from '../../lib/router.svelte'
import { save, saved } from '../../lib/ui.svelte'
import { wallLayers } from '../../lib/walllayers'

export const flags = {
  units: { name: 'Units on a call', about: 'A dashed edge means the spot is worked out from what was said' },
  speech: { name: 'Words on the map', about: 'What is being said, beside its pin' },
  rail: { name: 'Open incidents', about: 'Cards along the edge, with units and a running clock' },
  places: { name: 'My alert places', about: 'A coloured circle around each place an alert watches. Only admins see them' },
  fire: { name: 'Fire stations', about: 'With their number. Tap one for its name and address' },
  police: { name: 'Police stations', about: 'With the district or number where there is one' },
  flows: { name: 'Where units are heading', about: 'A moving line to the destination, not the road taken' },
  trails: { name: 'Where units have been', about: 'A fading line between places they were heard at' },
  ripples: { name: 'Ripples for new calls', about: 'Bigger for a life threat' },
  pulse: { name: 'Rings on the newest pins', about: 'They keep pulsing until something newer comes' },
  glow: { name: 'Channel areas', about: 'A county or town lights up while its channel talks' },
  banner: { name: 'New call banner', about: 'Shows each newly mapped call for a few seconds' },
  ticker: { name: 'Ticker', about: 'The latest calls in one line, also those with no address' },
  timeline: { name: 'Timeline', about: 'Drag back to replay, one tap returns to live' },
  heat: { name: 'Heat map', about: 'Where calls happen most' },
  radar: { name: 'Rain radar', about: 'United States only' },
  warnings: { name: 'Weather warnings', about: 'From the National Weather Service' },
} as const
export type Flag = keyof typeof flags
export type On = Record<Flag, boolean>
const set = (...on: Flag[]): On => Object.fromEntries(Object.keys(flags).map((k) => [k, on.includes(k as Flag)])) as On
const start = set('places', 'pulse', 'units', 'speech', 'rail', 'flows', 'ripples', 'timeline')
export const presets = {
  usual: { name: 'Standard', on: start },
  calm: { name: 'Calm', on: set('units', 'speech') },
  live: { name: 'Live ops', on: set('pulse', 'units', 'speech', 'rail', 'flows', 'trails', 'ripples', 'glow', 'banner', 'timeline') },
  wall: { name: 'Wall', on: set('places', 'pulse', 'units', 'speech', 'rail', 'flows', 'ripples', 'glow', 'ticker') },
} as const

class Overlays {
  private map = $state.raw<On>({ ...start, ...saved<Partial<On>>('overlays', {}) })
  /** A wall screen keeps its own, so it leaves the usual map alone. */
  private big = $state.raw<On>({ ...presets.wall.on, ...saved<Partial<On>>('overlays-wall', {}) })
  private ownStations = $state(saved('wall-stations', false))
  private wall = $derived(router.search.get('wall') === '1')
  on: On = $derived(this.wall ? wallLayers(this.big, this.map, this.ownStations) : this.map)
  style = $state<MapStyle>(saved<MapStyle>('map-style', 'auto'))
  /** The camera moves by itself, for a wall screen. */
  director = $state(false)
  /** The server knows no outline for any channel, so nothing can light up. */
  noAreas = $state(false)
  /** No map data for the area yet, or none with a station in it. */
  noStations = $state(false)
  strength = $state(saved('heat-strength', 1))
  reach = $state(saved('heat-reach', 1))
  /** How many pins send out rings, and how far those go. */
  pulses = $state(saved('pulses', 3))
  pulseReach = $state(saved('pulse-reach', 1))
  setPulses(n: number, reach: number) { this.pulses = n; this.pulseReach = reach; save('pulses', n); save('pulse-reach', reach) }
  private setOwnStations(own: boolean) { this.ownStations = own; save('wall-stations', own) }
  toggle(f: Flag) {
    const on = { ...this.on, [f]: !this.on[f] }
    if (this.wall && (f === 'fire' || f === 'police')) this.setOwnStations(true)
    this.use(on)
  }
  resetWall() { this.setOwnStations(false); this.use(presets.wall.on) }
  use(on: On) { if (this.wall) { this.big = on; save('overlays-wall', on) } else { this.map = on; save('overlays', on) } }
  setStyle(s: MapStyle) { this.style = s; save('map-style', s) }
  setHeat(strength: number, reach: number) { this.strength = strength; this.reach = reach; save('heat-strength', strength); save('heat-reach', reach) }
  /** The ready-made sets leave what stands on the map anyway as it is. */
  preset(p: keyof typeof presets) { this.use({ ...presets[p].on, places: this.on.places, fire: this.on.fire, police: this.on.police }) }
  is(p: keyof typeof presets) { return Object.entries(presets[p].on).every(([k, v]) => k === 'places' || k === 'fire' || k === 'police' || this.on[k as Flag] === v) }
}
export const overlays = new Overlays()
