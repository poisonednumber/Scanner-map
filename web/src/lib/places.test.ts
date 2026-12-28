import { expect, test } from 'vitest'
import { coloursOf, nextColour, placeColours, placesOf } from './places'
import type { AlertRule } from './types'

const rule = (id: number, o: Partial<AlertRule> = {}, near: AlertRule['match']['near'] = { lat: 39, lon: -77, radiusM: 1600 }): AlertRule => ({
  id, name: `Place ${id}`, enabled: true, channels: [], sound: true, cooldownMin: 5, ...o,
  match: { keywords: [], categories: [], services: [], talkgroups: [], near, toneOnly: false, emergencyOnly: false, units: [] },
})
const [a, b, c] = placeColours.map((p) => p.hex) as [string, string, string]

test('every place gets a colour of its own, around the chosen ones', () => {
  expect([...coloursOf([rule(3), rule(1), rule(2, { colour: a })]).entries()].toSorted((x, y) => x[0] - y[0])).toEqual([[1, b], [2, a], [3, c]])
  expect(nextColour([rule(1), rule(2)])).toBe(c)
  expect(new Set(coloursOf(placeColours.map((_, i) => rule(i))).values()).size).toBe(placeColours.length)
})
test('colours go round when all are taken, and unknown ones are not used', () => {
  expect(nextColour(placeColours.map((_, i) => rule(i)))).toBe(a)
  expect(coloursOf([rule(1, { colour: 'url(x)' })]).get(1)).toBe(a)
})
test('only alerts that are on and watch a place are drawn, and turning one off moves no colour', () => {
  const drawn = placesOf([rule(1, { enabled: false }), rule(2), rule(3, {}, null)])
  expect(drawn).toEqual([{ lat: 39, lon: -77, radiusM: 1600, name: 'Place 2', colour: b }])
})
