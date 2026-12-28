import type { Role, Service, Talkgroup } from './types'
type Named = Pick<Talkgroup, 'name' | 'label' | 'lastCallAt'>
/** A recorder without a list sends only the number, or "TG 101". That isn't a name. */
export const hasName = (t: Pick<Named, 'name' | 'label'>) => !!t.name.trim() || (!!t.label.trim() && !/^(tg|talkgroup)?[\s#:-]*\d+$/i.test(t.label.trim()))
/** How many of the channels heard so far have a name. */
export function naming(list: Named[]): { heard: number; named: number; mostlyUnnamed: boolean } {
  const heard = list.filter((t) => t.lastCallAt !== null), named = heard.filter(hasName).length
  return { heard: heard.length, named, mostlyUnnamed: heard.length > 0 && named * 2 < heard.length }
}

/** Quick looks at the list, each answering "which ones do I still need to do something about?" */
export const looks = {
  heard: { name: 'Heard today', test: (t: Talkgroup) => t.calls24h > 0 },
  never: { name: 'Never heard', test: (t: Talkgroup) => t.lastCallAt === null },
  unnamed: { name: 'No name', test: (t: Talkgroup) => !hasName(t) },
  silent: { name: 'Not written down', test: (t: Talkgroup) => !t.transcribe },
  unmapped: { name: 'Not on the map', test: (t: Talkgroup) => !t.map },
  hidden: { name: 'Hidden', test: (t: Talkgroup) => t.muted },
} as const
export type Look = keyof typeof looks
export const orders = { busy: 'Busiest first', recent: 'Last heard first', number: 'By number', name: 'By name' } as const
export type Order = keyof typeof orders
export interface Filter { q: string; services: Service[]; look: Look | null; system: number | null; role: Role | null }
export const noFilter: Filter = { q: '', services: [], look: null, system: null, role: null }

export function matches(t: Talkgroup, f: Filter): boolean {
  const text = `${t.tgid} ${t.label} ${t.name} ${t.area} ${t.group} ${t.tag}`.toLowerCase()
  return (!f.services.length || f.services.includes(t.service)) && (f.system === null || t.systemId === f.system) && (f.role === null || t.role === f.role)
    && (!f.look || looks[f.look].test(t)) && f.q.toLowerCase().split(/\s+/).every((w) => text.includes(w))
}
export function sorted(list: Talkgroup[], by: Order): Talkgroup[] {
  const title = (t: Talkgroup) => t.label || t.name, number = (a: Talkgroup, b: Talkgroup) => a.systemId - b.systemId || a.tgid - b.tgid
  const compare: Record<Order, (a: Talkgroup, b: Talkgroup) => number> = { busy: (a, b) => b.calls24h - a.calls24h, recent: (a, b) => (b.lastCallAt ?? 0) - (a.lastCallAt ?? 0), number, name: (a, b) => title(a).localeCompare(title(b), undefined, { numeric: true }) }
  return list.toSorted((a, b) => compare[by](a, b) || number(a, b))
}
/** How many each button would show, with everything else that's chosen left as it is. */
export function tally(list: Talkgroup[], f: Filter): { services: Map<Service, number>; looks: Map<Look, number> } {
  const services = new Map<Service, number>(), byLook = new Map<Look, number>()
  for (const t of list.filter((x) => matches(x, { ...f, services: [] }))) services.set(t.service, (services.get(t.service) ?? 0) + 1)
  for (const t of list.filter((x) => matches(x, { ...f, look: null }))) for (const k of Object.keys(looks) as Look[]) if (looks[k].test(t)) byLook.set(k, (byLook.get(k) ?? 0) + 1)
  return { services, looks: byLook }
}
