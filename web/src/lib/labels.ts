// Places name labels beside their markers so none covers another. Plain geometry, in screen pixels.
export interface Box { x: number; y: number; w: number; h: number }
export interface Item { id: number; x: number; y: number; w: number; h: number; /** How far from the marker's middle. */ gap: number }
export const overlaps = (a: Box, b: Box) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
/** Offsets of each label's left edge and middle from its marker, or null where there is no room. Earlier items win. */
export function layout(items: Item[], fixed: Box[]): Map<number, [number, number] | null> {
  const CELL = 120, grid = new Map<string, Box[]>(), out = new Map<number, [number, number] | null>()
  const cells = (b: Box) => { const l: string[] = []; for (let i = Math.floor(b.x / CELL); i <= Math.floor((b.x + b.w) / CELL); i++) for (let j = Math.floor(b.y / CELL); j <= Math.floor((b.y + b.h) / CELL); j++) l.push(`${i},${j}`); return l }
  const add = (b: Box) => cells(b).forEach((k) => { const l = grid.get(k); if (l) l.push(b); else grid.set(k, [b]) })
  const free = (b: Box) => cells(b).every((k) => !grid.get(k)?.some((o) => overlaps(o, b)))
  fixed.forEach(add)
  for (const it of items) {
    const { w, h, gap: g } = it, up = -h / 2 - g, down = h / 2 + g
    const spots: [number, number][] = [[g, 0], [-g - w, 0], [g * 0.6, up], [g * 0.6, down], [-w - g * 0.6, up], [-w - g * 0.6, down], [-w / 2, up - 4], [-w / 2, down + 4], [g, up - h], [g, down + h]]
    const spot = spots.find(([dx, dy]) => free({ x: it.x + dx, y: it.y + dy - h / 2, w, h }))
    out.set(it.id, spot ?? null)
    if (spot) add({ x: it.x + spot[0], y: it.y + spot[1] - h / 2, w, h })
  }
  return out
}
