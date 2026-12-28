import type { TgRow } from './types'
/** The chosen rows as a RadioReference-style table, which is what the import reads. */
export function toCsv(rows: TgRow[]): string {
  const cell = (s: string) => `"${s.replaceAll('"', '""').replace(/[\r\n]+/g, ' ')}"`
  return ['Decimal,Hex,Alpha Tag,Mode,Description,Tag,Category', ...rows.map((r) => [r.tgid, r.tgid.toString(16), cell(r.label), 'D', cell(r.name), cell(r.tag), cell(r.group)].join(','))].join('\r\n')
}
