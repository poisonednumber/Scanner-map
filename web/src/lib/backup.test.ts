import { expect, test } from 'vitest'
import { holds } from './backup'
const parts = { settings: true, accounts: true, names: true, alerts: false, calls: true, audio: true, since: null }
test('says what a backup holds', () => {
  expect(holds({ parts, calls: 3, audio: 1 })).toBe('Holds settings, accounts, talkgroups, 3 calls and 1 recording')
  expect(holds({ parts: { ...parts, audio: false }, calls: 1, audio: 0 })).toBe('Holds settings, accounts, talkgroups and 1 call, without recordings')
  expect(holds({ parts: { ...parts, accounts: false, names: false, calls: false, audio: false }, calls: 0, audio: 0 })).toBe('Holds settings')
})
