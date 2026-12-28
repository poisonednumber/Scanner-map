import { expect, test } from 'vitest'
import { hasName, naming } from './talkgroups'
const tg = (label: string, name = '', lastCallAt: number | null = 1) => ({ label, name, lastCallAt })
test('a bare number is not a name', () => {
  expect(['101', 'TG 101', 'Talkgroup 7', 'tg-9', ''].map((l) => hasName(tg(l)))).toEqual([false, false, false, false, false])
  expect(hasName(tg('Fire 7A1'))).toBe(true)
  expect(hasName(tg('101', 'Fire dispatch'))).toBe(true)
})
test('the import tool opens only when most channels heard have no name', () => {
  expect(naming([tg('1'), tg('2'), tg('Fire')]).mostlyUnnamed).toBe(true)
  expect(naming([tg('1'), tg('PD'), tg('Fire')]).mostlyUnnamed).toBe(false)
  expect(naming([tg('1', '', null), tg('Fire')])).toEqual({ heard: 1, named: 1, mostlyUnnamed: false })
  expect(naming([]).mostlyUnnamed).toBe(false)
})
