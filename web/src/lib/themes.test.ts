// @vitest-environment node
import { readFileSync } from 'node:fs'
import { expect, test } from 'vitest'
import { automatic, isLight, themes } from './themes'

const css = readFileSync(new URL('../themes.css', import.meta.url), 'utf8')
const tokens = (id: string) => Object.fromEntries([...(css.split(`[data-theme='${id}'] {`)[1]?.split('\n}')[0] ?? '').matchAll(/--([\w-]+): (#[0-9a-f]{6});/g)].map((m) => [m[1]!, m[2]!]))
const lum = (hex: string) => { const [r, g, b] = [1, 3, 5].map((i) => { const v = parseInt(hex.slice(i, i + 2), 16) / 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4 }); return 0.2126 * r! + 0.7152 * g! + 0.0722 * b! }
export const contrast = (a: string, b: string) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return (x! + 0.05) / (y! + 0.05) }
const text = ['ink', 'ink-2', 'ink-3', 'link', 'live', 'good', 'bad', 'police', 'fire', 'ems', 'works', 'other', 's0', 's1', 's2', 's3', 's4']
const pairs: [string, string][] = [
  ...text.flatMap((t): [string, string][] => ['ground', 'panel', 'raised', 'well'].map((s) => [t, s])),
  ['on-live', 'live'], ['on-action', 'action'], ['on-p1', 'p1'], ['on-p2', 'p2'], ['lcd-ink', 'lcd'], ['lcd-ink', 'lcd-2'], ['ink', 'bad-bg'], ['ink-2', 'bad-bg'], ['link', 'bad-bg'], ['ink', 'warn-bg'], ['ink-2', 'warn-bg'], ['link', 'warn-bg'], ['m-text', 'm-land'], ['m-text-2', 'm-land'],
]
test.each(themes.map((t) => t.id))('%s: all text meets WCAG AA', (id) => {
  const v = tokens(id)
  expect(pairs.filter(([a, b]) => !v[a] || !v[b])).toEqual([])
  expect(pairs.map(([a, b]) => [`${a} on ${b}`, Math.round(contrast(v[a]!, v[b]!) * 100) / 100] as const).filter(([, c]) => c < 4.5)).toEqual([])
})
test('edges of controls stand out from what is behind them', () => {
  expect(themes.filter((t) => contrast(tokens(t.id)['line-strong']!, tokens(t.id).ground!) < 3).map((t) => t.id)).toEqual([])
})
test('auto follows the device', () => { expect([automatic(true, false), automatic(false, false), automatic(true, true)]).toEqual(['light', 'dark', 'contrast']) })
test('the script that runs first knows the same themes', () => {
  const init = readFileSync(new URL('../../public/theme-init.js', import.meta.url), 'utf8')
  expect([...init.match(/ids = \[([^\]]+)\]/)![1]!.matchAll(/'([^']+)'/g)].map((m) => m[1])).toEqual(themes.map((t) => t.id))
})
test('light and dark match what the stylesheet says', () => {
  const css = readFileSync(new URL('../themes.css', import.meta.url), 'utf8')
  for (const t of themes) expect([t.id, css.match(new RegExp(`\\[data-theme='${t.id}'\\][^{]*\\{[^}]*?color-scheme: (\\w+)`))?.[1]]).toEqual([t.id, isLight(t.id) ? 'light' : 'dark'])
})
