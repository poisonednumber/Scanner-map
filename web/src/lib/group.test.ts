import { expect, test } from 'vitest'
import { group, splitsAt, type Mark } from './group'

const mark = (id: number, lat: number, lon: number, o: Partial<Mark> = {}): Mark => ({ key: `c${id}`, id, open: false, fresh: false, lat, lon, priority: 'p3', at: id, incidentId: null, ...o })
const told = (l: ReturnType<typeof group>) => l.map((g) => [g.lead.id, g.all.map((m) => m.id).sort()])

test('the most serious open one stands for those it would cover', () => {
  const marks = [mark(1, 39, -77), mark(2, 39.001, -77.001, { open: true, priority: 'p2' }), mark(3, 39.002, -77, { open: true, priority: 'p1' }), mark(4, 39.4, -77.4)]
  expect(told(group(marks, 9))).toEqual([[3, [1, 2, 3]], [4, [4]]])
  expect(group(marks, 17)).toHaveLength(4)
})
test('nothing is lost and no two pins cover each other, at any zoom', () => {
  const marks = Array.from({ length: 400 }, (_, i) => mark(i + 1, 39 + ((i * 37) % 101) / 300, -77 + ((i * 53) % 97) / 300, { open: i % 9 === 0 }))
  for (const zoom of [6, 9.3, 11, 14]) {
    const groups = group(marks, zoom)
    expect(groups.flatMap((g) => g.all.map((m) => m.id)).sort((a, b) => a - b)).toEqual(marks.map((m) => m.id))
    // Measured the way the map would, by asking again with only the leads.
    expect(group(groups.map((g) => g.lead), zoom)).toHaveLength(groups.length)
  }
})
test('what is looked at stands apart', () => {
  const marks = [mark(1, 39, -77, { open: true, priority: 'p1' }), mark(2, 39, -77)]
  expect(told(group(marks, 9, (m) => m.id === 2))).toEqual([[2, [2]], [1, [1]]])
})
test('says how far to zoom', () => {
  const [g] = group([mark(1, 39, -77), mark(2, 39.001, -77)], 9), z = splitsAt(g!)
  expect(group(g!.all, z - 0.05)).toHaveLength(1)
  expect(group(g!.all, z + 0.05)).toHaveLength(2)
  expect(splitsAt(group([mark(1, 39, -77), mark(2, 39, -77)], 9)[0]!)).toBe(Infinity)
})
