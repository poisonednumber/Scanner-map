import { expect, test } from 'vitest'
import { qr } from './remote'

test('draws a code with a white edge', () => {
  const { size, path } = qr('https://scanner.example.com')
  expect(size).toBeGreaterThanOrEqual(27)
  expect(path.startsWith('M3 3h1v1h-1z')).toBe(true)
  expect(path).not.toMatch(/M[0-2] |M\d+ [0-2]h/)
})
