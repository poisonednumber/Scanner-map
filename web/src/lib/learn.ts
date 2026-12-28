/** The one thing a person changed in a transcript, as a "heard => correct" rule. Null when it was more than a few words. */
export function learned(before: string, after: string): string | null {
  const a = before.trim().split(/\s+/), b = after.trim().split(/\s+/)
  const same = (x?: string, y?: string) => x !== undefined && x === y
  let from = 0, end = 0
  while (same(a[from], b[from])) from++
  while (end < Math.min(a.length, b.length) - from && same(a[a.length - 1 - end], b[b.length - 1 - end])) end++
  const bare = (words: string[]) => words.join(' ').replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, '')
  let heard = bare(a.slice(from, a.length - end)), correct = bare(b.slice(from, b.length - end))
  // "Amos 705" is a unit; Amos alone may be somebody's name. So the number stays part of the rule.
  const next = a[a.length - end]
  if (end && next && /^\d+\W*$/.test(next) && !/\d/.test(heard + correct)) { heard += ' {n}'; correct += ' {n}' }
  const fits = (s: string) => s.length > 2 && s.split(' ').length <= 5 && !/=>|\s#/.test(s)
  // Numbers differ every time, so correcting one teaches nothing.
  const numbers = (s: string) => /\d/.test(s.replace('{n}', ''))
  return fits(heard) && fits(correct) && !numbers(heard) && !numbers(correct) && heard.toLowerCase() !== correct.toLowerCase() ? `${heard} => ${correct}` : null
}
