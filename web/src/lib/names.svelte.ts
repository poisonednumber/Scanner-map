import { patch } from './api'
import type { CallSource } from './types'

/** Names given on this page, shown at once everywhere without asking for every call again. */
let given = $state.raw<Record<string, string>>({})
const key = (systemId: number, radioId: number) => `${systemId}:${radioId}`

export interface Speaker { name: string; radioId: number; guess: boolean }
/** The one rule for naming who speaks: alias, then the unit it is thought to be, then the radio's number, then nothing. */
export function speaker(s: Pick<CallSource, 'radioId' | 'alias' | 'unit'> | null | undefined, systemId?: number): Speaker | null {
  if (!s) return null
  const mine = systemId === undefined ? undefined : given[key(systemId, s.radioId)]
  const alias = (mine ?? s.alias ?? '').trim()
  if (alias && !/^(unknown|0+)$/i.test(alias)) return { name: alias, radioId: s.radioId, guess: false }
  const unit = (s.unit ?? '').trim()
  if (unit) return { name: unit, radioId: s.radioId, guess: true }
  return s.radioId > 0 ? { name: `Radio ${s.radioId}`, radioId: s.radioId, guess: false } : null
}
export const GUESSED = 'From what was said on the radio'

export async function nameRadio(systemId: number, radioId: number, alias: string) {
  await patch('/radios', { systemId, radioId, alias })
  given = { ...given, [key(systemId, radioId)]: alias }
}
