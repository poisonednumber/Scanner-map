import { expect, test } from 'vitest'
import { shrinks, viewport } from './fit'

const phone = { agent: 'Android', touch: true, screenWidth: 393, screenHeight: 852, pageWidth: 393, pageHeight: 700 }

test('a phone gets a smaller page, a tablet or computer only smaller text', () => {
  expect(shrinks(phone)).toBe(true)
  expect(shrinks({ ...phone, screenWidth: 820, screenHeight: 1180, pageWidth: 820, pageHeight: 1100 })).toBe(false)
  expect(shrinks({ ...phone, touch: false })).toBe(false)
  expect(shrinks({ ...phone, screenWidth: 0, screenHeight: 0 })).toBe(false)
})

test('held sideways it is still a phone, whichever way round the screen is given', () => {
  expect(shrinks({ ...phone, pageWidth: 852, pageHeight: 340 })).toBe(true)
  expect(shrinks({ ...phone, screenWidth: 852, screenHeight: 393, pageWidth: 852, pageHeight: 340 })).toBe(true)
})

test('a browser that is zoomed out already is left alone', () => {
  expect(shrinks({ ...phone, pageWidth: 524, pageHeight: 933 })).toBe(false)
})

test('only an iPhone is told a largest size', () => {
  expect(viewport(0.75, true)).toBe('width=device-width, initial-scale=0.75, minimum-scale=0.75, maximum-scale=0.75, viewport-fit=cover')
  expect(viewport(1, false)).not.toContain('maximum')
})

test('the Android app gets it from 1.2 on', () => {
  const app = (v: string) => shrinks({ ...phone, agent: `Android ScannerMapApp/${v}` })
  expect(['1.0', '1.1', '1.2', '1.10', '2.0'].map(app)).toEqual([false, false, true, true, true])
})
