import type { Talkgroup } from './types'
type Named = Pick<Talkgroup, 'name' | 'label' | 'lastCallAt'>
/** A recorder without a list sends only the number, or "TG 101". That isn't a name. */
export const hasName = (t: Pick<Named, 'name' | 'label'>) => !!t.name.trim() || (!!t.label.trim() && !/^(tg|talkgroup)?[\s#:-]*\d+$/i.test(t.label.trim()))
/** How many of the channels heard so far have a name. */
export function naming(list: Named[]): { heard: number; named: number; mostlyUnnamed: boolean } {
  const heard = list.filter((t) => t.lastCallAt !== null), named = heard.filter(hasName).length
  return { heard: heard.length, named, mostlyUnnamed: heard.length > 0 && named * 2 < heard.length }
}
