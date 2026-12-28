/** Pins that would cover each other become one. Plain geometry on the map's own flat plane, so moving the map never changes a group, only zooming does. */
import type { Priority } from './types'

export interface Mark { key: string; id: number; open: boolean; /** One of the newest calls, which should be seen. */ fresh: boolean; lat: number; lon: number; priority: Priority | null; at: number; /** The incident it is or belongs to. */ incidentId: number | null }
export interface Group<T extends Mark = Mark> { /** The one that is drawn. */ lead: T; all: T[] }

/** Closer than this, in pixels, two pins cover each other. */
export const APART = 46
const TILE = 512
const plane = (lat: number, lon: number, zoom: number): [number, number] => {
  const size = TILE * 2 ** zoom, s = Math.sin((lat * Math.PI) / 180)
  return [((lon + 180) / 360) * size, (0.5 - Math.log((1 + s) / (1 - s)) / (4 * Math.PI)) * size]
}
/** Open before over, the newest calls next, serious before minor, new before old. */
const order = (a: Mark, b: Mark) => Number(b.open) - Number(a.open) || Number(b.fresh) - Number(a.fresh) || (a.priority ?? 'p4').localeCompare(b.priority ?? 'p4') || b.at - a.at || b.id - a.id

export function group<T extends Mark>(marks: T[], zoom: number, /** What is being looked at stands apart from the rest. */ held: (m: T) => boolean = () => false): Group<T>[] {
  const groups: Group<T>[] = [], cells = new Map<string, { x: number; y: number; group: Group<T> }[]>()
  for (const m of marks.toSorted((a, b) => Number(held(b)) - Number(held(a)) || order(a, b))) {
    const [x, y] = plane(m.lat, m.lon, zoom), cx = Math.floor(x / APART), cy = Math.floor(y / APART), side = held(m) ? 1 : 0
    let best: Group<T> | null = null, near = APART
    for (let i = -1; i <= 1; i++) for (let j = -1; j <= 1; j++) for (const c of cells.get(`${side},${cx + i},${cy + j}`) ?? []) {
      const d = Math.hypot(c.x - x, c.y - y)
      if (d < near) { near = d; best = c.group }
    }
    if (best) { best.all.push(m); continue }
    const made = { lead: m, all: [m] }, cell = `${side},${cx},${cy}`
    groups.push(made)
    cells.set(cell, [...(cells.get(cell) ?? []), { x, y, group: made }])
  }
  return groups
}

/** The zoom at which the first of them stands on its own. Endless for one address. */
export function splitsAt(g: Group): number {
  const [x, y] = plane(g.lead.lat, g.lead.lon, 0)
  const far = Math.max(...g.all.map((m) => { const [a, b] = plane(m.lat, m.lon, 0); return Math.hypot(a - x, b - y) }))
  return far > 0 ? Math.log2(APART / far) : Infinity
}
export const short = (n: number) => (n > 999 ? `${Math.round(n / 1000)}k` : String(n))
