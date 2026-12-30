import { readFileSync } from 'node:fs'
import { expect, test } from 'vitest'
import { parts, plates } from './plates'

const cases = JSON.parse(readFileSync(new URL('../../../crates/ai/tests/data/plates.json', import.meta.url), 'utf8')) as { said: string; plates: string[]; state?: string | null }[]

test.each(cases)('$said', ({ said, plates: want, state }) => {
  const found = plates(said)
  expect(found.map((p) => p.plate)).toEqual(want)
  if (want.length) expect(found[0]!.state).toBe(state)
})

test('the rest of the text stays as it was', () => {
  const said = 'Texas tag X-ray William Frank 4418 on a white Kia'
  const list = parts(said)
  expect(list.map((p) => ('plate' in p ? p.said : p.text)).join('')).toBe(said)
  expect(list[1]).toEqual({ said: 'X-ray William Frank 4418', plate: 'XWF 4418', state: 'texas' })
  expect(parts('Engine 74, copy')).toEqual([{ text: 'Engine 74, copy' }])
  expect(parts('')).toEqual([{ text: '' }])
})
