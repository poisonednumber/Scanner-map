import { readdirSync, readFileSync } from 'node:fs'
import { expect, test } from 'vitest'
import { findSettings, nestedLabels, settingLabels } from './settings-index'
const dir = new URL('../views/settings/', import.meta.url)
const text = readdirSync(dir).filter((f) => f.endsWith('.svelte') && f !== 'Import.svelte').map((f) => readFileSync(new URL(f, dir), 'utf8')).join('\n')
const labels = [...text.matchAll(/(?<![\w-])label="([^"{]+)"/g)].map((m) => m[1]!)
const known = new Set(Object.values(settingLabels).flat())
test('every setting on the pages can be found', () => { expect([...new Set(labels)].filter((l) => !known.has(l) && !nestedLabels.has(l))).toEqual([]) })
test('nothing is listed that no longer exists', () => { expect([...known, ...nestedLabels].filter((l) => !labels.includes(l))).toEqual([]) })
test('search needs every word', () => {
  expect(findSettings('audio days').map((h) => h.label)).toContain('Keep audio for, in days')
  expect(findSettings('zebra')).toEqual([])
  expect(findSettings('a')).toEqual([])
})
