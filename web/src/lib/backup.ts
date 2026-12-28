import { plural } from './format'
import type { BackupFile, BackupParts } from './types'
export const partNames: [Exclude<keyof BackupParts, 'since'>, string, string][] = [
  ['settings', 'Settings', 'Area, recorders, speech, AI, Discord and the keys for them.'],
  ['accounts', 'Accounts and recorder keys', 'Who can sign in, and what recorders send calls with.'],
  ['names', 'Talkgroups and names', 'Channels, radios, units and places you corrected.'],
  ['alerts', 'Alert rules', 'And the phones that get them, when settings come along.'],
  ['calls', 'Calls and incidents', 'With everything that was written down.'],
  ['audio', 'Recordings', 'The sound of those calls. This is what makes the file large.'],
]
/** "Holds settings, accounts, 1,204 calls and 1,190 recordings" */
export function holds(f: Pick<BackupFile, 'parts' | 'calls' | 'audio'>): string {
  const p = f.parts
  const list = [p.settings && 'settings', p.accounts && 'accounts', p.names && 'talkgroups', p.alerts && 'alert rules', p.calls && plural(f.calls, 'call'), p.audio && plural(f.audio, 'recording')].filter((x): x is string => !!x)
  return `Holds ${list.length > 1 ? `${list.slice(0, -1).join(', ')} and ${list.at(-1)}` : (list[0] ?? 'nothing')}${p.calls && !p.audio ? ', without recordings' : ''}`
}
