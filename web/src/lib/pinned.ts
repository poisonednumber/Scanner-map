/** A row in the list of groups to keep on top: the pinned ones first, in their order, then the rest as Discord has them. */
export interface PinRow { name: string; pinned: boolean; missing: boolean }
const same = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase()
/** `groups` is null until Discord has answered; then nothing is called missing. */
export function pinRows(pinned: string[], groups: string[] | null): PinRow[] {
  const all = groups ?? []
  // "Fire 2" is where "Fire" goes on when it's full, and moves along with it.
  const names = all.filter((g, i) => all.findIndex((x) => same(x, g)) === i).filter((g) => { const first = /^(.+) \d+$/.exec(g)?.[1]; return !first || !all.some((x) => same(x, first)) })
  return [...pinned.map((name) => ({ name, pinned: true, missing: groups !== null && !all.some((g) => same(g, name)) })), ...names.filter((g) => !pinned.some((p) => same(p, g))).map((name) => ({ name, pinned: false, missing: false }))]
}
export function moved(list: string[], from: number, by: number): string[] {
  const to = from + by
  if (to < 0 || to >= list.length) return list
  const next = [...list]
  next.splice(to, 0, ...next.splice(from, 1))
  return next
}
