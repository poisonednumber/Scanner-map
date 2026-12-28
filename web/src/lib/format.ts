let zone: string | undefined
export function setTimezone(tz: string) {
  try { new Intl.DateTimeFormat('en-US', { timeZone: tz }); zone = tz } catch { zone = undefined }
}
const fmt = (o: Intl.DateTimeFormatOptions) => (at: number) => new Intl.DateTimeFormat(undefined, { ...o, timeZone: zone }).format(at)
/** What a date and time picker shows for a moment, in the site's time zone like every other time here. */
export function toPicker(at: number): string {
  const p = new Intl.DateTimeFormat('en-CA', { year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hourCycle: 'h23', timeZone: zone }).formatToParts(at)
  const get = (t: string) => p.find((x) => x.type === t)?.value ?? ''
  return `${get('year')}-${get('month')}-${get('day')}T${get('hour')}:${get('minute')}`
}
/** The moment meant by a picker's "2026-03-08T14:00". NaN when it is empty. */
export function fromPicker(text: string): number {
  const said = Date.parse(`${text}Z`)
  if (Number.isNaN(said)) return NaN
  const off = (at: number) => Date.parse(`${toPicker(at)}Z`) - Math.floor(at / 60_000) * 60_000
  // Twice, as the clocks may change between the first try and the answer.
  return said - off(said - off(said))
}
export const nextDay = (d: string) => new Date(Date.parse(`${d}T00:00Z`) + 86_400_000).toISOString().slice(0, 10)
export const clock = fmt({ hour: 'numeric', minute: '2-digit' })
export const clockSec = fmt({ hour: 'numeric', minute: '2-digit', second: '2-digit' })
/** "4:43", ":07" and "AM"; the last is empty where people count to 24. */
export function clockParts(at: number): { time: string; seconds: string; half: string } {
  const p = new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit', second: '2-digit', timeZone: zone }).formatToParts(at)
  const get = (t: string) => p.find((x) => x.type === t)?.value ?? ''
  return { time: `${get('hour')}:${get('minute')}`, seconds: `:${get('second')}`, half: get('dayPeriod') }
}
export const dateTime = fmt({ month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' })
export const day = fmt({ weekday: 'long', month: 'long', day: 'numeric' })
export const shortDay = fmt({ weekday: 'short', month: 'short', day: 'numeric' })
export const hourOnly = fmt({ hour: 'numeric' })

export function ago(at: number, now: number): string {
  const s = Math.max(0, Math.round((now - at) / 1000))
  if (s < 10) return 'just now'
  if (s < 60) return `${s} sec ago`
  const m = Math.floor(s / 60)
  if (m < 60) return `${m} min ago`
  const h = Math.floor(m / 60)
  return h < 24 ? `${h} hr ago` : h < 48 ? 'yesterday' : `${Math.floor(h / 24)} days ago`
}
/** 75 -> "1:15", 3700 -> "1:01:40" */
export function timer(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000))
  const mm = Math.floor(s / 60) % 60, ss = String(s % 60).padStart(2, '0')
  return s >= 3600 ? `${Math.floor(s / 3600)}:${String(mm).padStart(2, '0')}:${ss}` : `${mm}:${ss}`
}
export function bytes(n: number): string {
  if (n < 1024) return `${n} B`
  const u = ['KB', 'MB', 'GB', 'TB']
  let i = -1
  do { n /= 1024; i++ } while (n >= 1000 && i < 3)
  return `${n < 10 ? n.toFixed(1) : Math.round(n)} ${u[i]}`
}
export const plural = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString()} ${n === 1 ? one : many}`
export const freq = (hz: number) => `${(hz / 1e6).toFixed(4)} MHz`
export function distance(m: number): string {
  const imperial = (navigator.language || 'en-US').endsWith('US')
  if (imperial) return m < 300 ? `${Math.max(10, Math.round((m * 3.281) / 10) * 10)} ft` : `${(m / 1609).toFixed(m < 1609 ? 2 : 1)} mi`
  return m < 1000 ? `${Math.round(m / 10) * 10} m` : `${(m / 1000).toFixed(1)} km`
}
export function sureness(c: number): string {
  return c >= 0.85 ? 'Very sure' : c >= 0.7 ? 'Fairly sure' : c >= 0.5 ? 'Best guess' : 'Weak guess'
}
/** Whether a time of day, in minutes, lies in a stretch that may run past midnight. */
export function within(now: number, from: string, to: string): boolean {
  const minutes = (s: string) => { const [h, m] = s.split(':').map(Number); return (h || 0) * 60 + (m || 0) }
  const a = minutes(from), b = minutes(to)
  return a <= b ? now >= a && now < b : now >= a || now < b
}
