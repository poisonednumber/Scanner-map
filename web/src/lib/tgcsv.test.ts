import { expect, test } from 'vitest'
import { toCsv } from './tgcsv'
test('names with quotes, commas and line breaks survive', () => {
  const csv = toCsv([{ tgid: 101, label: 'FD "A"', name: 'North,\nEast', tag: 'Fire Dispatch', group: 'Fire' } as Parameters<typeof toCsv>[0][number]])
  expect(csv.split('\r\n')[1]).toBe('101,65,"FD ""A""",D,"North, East","Fire Dispatch","Fire"')
})
