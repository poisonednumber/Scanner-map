import { expect, test } from 'vitest'
import { wallLayers } from './walllayers'

test('a wall screen shows the stations of the usual map, until it has its own choice', () => {
  const map = { ticker: false, fire: true, police: false }, wall = { ticker: true, fire: false, police: false }
  expect(wallLayers(wall, map, false)).toEqual({ ticker: true, fire: true, police: false })
  expect(wallLayers(wall, map, true)).toEqual(wall)
})
