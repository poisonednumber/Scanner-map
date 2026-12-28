import { expect, test } from 'vitest'
import { layout, overlaps, type Box, type Item } from './labels'
test('sixty crowded labels never cover each other or a pin', () => {
  let seed = 3
  const rnd = () => ((seed = (seed * 16807) % 2147483647) / 2147483647)
  const pins: Box[] = Array.from({ length: 12 }, () => ({ x: rnd() * 360, y: rnd() * 500, w: 40, h: 44 }))
  const items: Item[] = Array.from({ length: 60 }, (_, id) => ({ id, x: rnd() * 390, y: rnd() * 600, w: 50 + rnd() * 60, h: 20, gap: 12 }))
  const spots = layout(items, pins)
  const boxes = items.flatMap((i): Box[] => { const s = spots.get(i.id); return s ? [{ x: i.x + s[0], y: i.y + s[1] - i.h / 2, w: i.w, h: i.h }] : [] })
  expect(boxes.length).toBeGreaterThan(25)
  boxes.forEach((a, i) => { for (const b of [...boxes.slice(i + 1), ...pins]) expect(overlaps(a, b)).toBe(false) })
})
test('a lone label sits right beside its marker', () => { expect(layout([{ id: 1, x: 100, y: 100, w: 40, h: 20, gap: 12 }], []).get(1)).toEqual([12, 0]) })
