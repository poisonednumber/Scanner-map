/**
 * Licence plates read out over the air: "Texas tag X-ray William Frank 2307" is XWF 2307.
 * crates/ai/src/rules/plates.rs reads them the same way, so that none is taken for a unit; both are held to
 * crates/ai/tests/data/plates.json.
 */
export interface Plate { start: number; end: number; plate: string; state: string | null }
/** Where else a plate was heard, as the server says. `plate` has no space in it. */
export interface HeardPlate { plate: string; state: string | null; calls: number; times: number; firstAt: number; lastAt: number; incidents?: { id: number; incidentType: string; address: string | null; openedAt: number }[] }
export type Part = { text: string } | { said: string; plate: string; state: string | null }

const LETTERS: Record<string, string> = Object.fromEntries((
  'adam alpha boy bobby baker bravo charles charlie david delta edward echo frank foxtrot george golf henry harry hotel ida india john juliet king kilo lincoln lima ' +
  'mary mike nora nancy november ocean oscar paul peter papa queen quebec robert romeo sam sierra tom tango union uniform victor william whiskey xray young yankee zebra zulu'
).split(' ').map((w) => [w, w[0]!.toUpperCase()]))
const DIGITS: Record<string, string> = { zero: '0', one: '1', two: '2', three: '3', four: '4', five: '5', six: '6', seven: '7', eight: '8', nine: '9' }
/** Sides of a building and grades of a call are read out in these, never a plate by themselves. */
const SIDES = new Set(['alpha', 'bravo', 'charlie', 'delta', 'echo'])
const TAGS = new Set(['tag', 'tags', 'plate', 'plates', 'registration', 'registrations'])
/** What "tag" is heard as after the name of a state. */
const NEARLY_TAG = new Set(['tagg', 'tack', 'tac', 'tech', 'type', 'side'])
/** What "Maryland" is heard as in front of a tag. */
const NEARLY_MARYLAND = new Set(['marilyn', 'merlin', 'marlin', 'merle', 'merrill', 'meryl', 'myrtle'])
/** Words a number is heard as. They count where a number belongs: Maryland's plates start with one. */
const NEARLY_DIGITS: Record<string, string> = { won: '1', to: '2', too: '2', free: '3', tree: '3', for: '4', ford: '4', ate: '8', hate: '8', kate: '8', non: '9', night: '9' }
const STATES = new Set((
  'alabama,alaska,arizona,arkansas,california,colorado,connecticut,delaware,florida,georgia,hawaii,idaho,illinois,indiana,iowa,kansas,kentucky,louisiana,maine,maryland,massachusetts,michigan,minnesota,' +
  'mississippi,missouri,montana,nebraska,nevada,new hampshire,new jersey,new mexico,new york,north carolina,north dakota,ohio,oklahoma,oregon,pennsylvania,rhode island,south carolina,south dakota,tennessee,' +
  'texas,utah,vermont,virginia,washington,west virginia,wisconsin,wyoming,dc,d c,district of columbia'
).split(','))
/** What is written right after one of these is the model: "Lexus GS 350". */
const MAKES = new Set((
  'acura audi benz bmw buick cadillac chevrolet chevy dodge ford genesis gmc honda hyundai infiniti infinity jaguar kia lexus mazda mercedes nissan porsche subaru tesla toyota volkswagen volvo'
).split(' '))
const MODEL = /^(?:[A-Z]{1,3}\d{2,3}[A-Z]{0,2}|\d{3}[A-Z]{1,2})$/
/** How many words after "tag" a plate may still start. */
const NEAR = 8
const LONGEST = 8

/** "4471XRAYWilliam" and "5GeorgeYoung3308": all of it in one piece, with nothing else in it. */
const GLUED_PART = `\\d+|${Object.keys(LETTERS).join('|')}`
const GLUED = new RegExp(`^(?:${GLUED_PART})+$`, 'i')

interface Word { low: string; start: number; end: number }
interface Piece { chars: string; low: string; start: number; end: number; at: number; isWord: boolean; isMixed: boolean }

function split(text: string): Word[] {
  return [...text.matchAll(/[A-Za-z0-9]+/g)].flatMap((m) => {
    const word = m[0]
    const parts = GLUED.test(word) ? [...word.matchAll(new RegExp(GLUED_PART, 'gi'))].map((p) => ({ text: p[0], at: p.index })) : []
    // Without a number in it, capitals tell "TomNora" from a tomboy.
    const isGlued = parts.length > 1 && (/\d/.test(word) || parts.every((p) => /^[A-Z]/.test(p.text)))
    return (isGlued ? parts : [{ text: word, at: 0 }]).map((p) => ({ low: p.text.toLowerCase(), start: m.index + p.at, end: m.index + p.at + p.text.length }))
  })
}

function pieceAt(words: Word[], i: number): Piece | null {
  const w = words[i]!
  const next = words[i + 1]?.low
  const piece = (chars: string, last = w, isMixed = false): Piece => ({ chars, low: w.low, start: w.start, end: last.end, at: i, isWord: w.low.length > 1 && /^[A-Z]$/.test(chars) || w.low === 'x' && last !== w, isMixed })
  if (w.low === 'x' && next === 'ray') return piece('X', words[i + 1])
  if (LETTERS[w.low]) return piece(LETTERS[w.low]!)
  // "Occupied one time" comes right after many a plate.
  if (DIGITS[w.low]) return next === 'time' || next === 'times' ? null : piece(DIGITS[w.low]!)
  if (/^\d{1,5}$/.test(w.low)) return next === 'time' || next === 'times' ? null : piece(w.low)
  if (/^[b-hj-z]$/.test(w.low)) return piece(w.low.toUpperCase())
  if (/^(?=.*\d)(?=.*[a-z])[a-z0-9]{2,7}$/.test(w.low) && !/^\d+(?:st|nd|rd|th|s)$/.test(w.low)) return piece(w.low.toUpperCase(), w, true)
  return null
}

const count = (s: string, re: RegExp) => s.match(re)?.length ?? 0
/** Shapes no unit has: two letters or more with four digits, or three letters with three. */
const isPlain = (s: string) => /^(?:\d?[A-Z]{2}\d{4}|[A-Z]{3}\d{3,4}|\d[A-Z]{2}\d{3}[A-Z])$/.test(s)
/** Shapes that count once a tag or a state is named: longer numbers, California's "7ABC441" and New Jersey's "Z44VNR". */
const isNamed = (s: string) => /^(?:[A-Z]{2}\d{5}|\d{5}[A-Z]{2}|\d[A-Z]{3}\d{3}|[A-Z]\d{2}[A-Z]{3})$/.test(s)
const isCued = (p: Piece[], s: string) => s.length >= 5 && s.length <= 7 && count(s, /\d/g) >= 2 && (count(s, /[A-Z]/g) >= 2 || p.some((x) => x.isMixed))

/** "Mary David, 1-0-2-9-3-5-5": three more digits or so after it make it a driver's licence. "10-4" is an answer. */
function goesOn(text: string, words: Word[], from: number): boolean {
  let digits = 0
  let end = from
  for (const w of words.filter((w) => w.start >= from)) {
    const count = DIGITS[w.low] ? 1 : /^\d+$/.test(w.low) ? w.low.length : 0
    if (!/^[\s,-]{0,3}$/.test(text.slice(end, w.start)) || !count || !digits && w.low === '10') break
    digits += count
    end = w.end
  }
  return digits >= 3
}

/** The first stretch of pieces that makes a plate, longest first. */
function within(run: Piece[], fits: (p: Piece[], s: string) => boolean): Piece[] | null {
  for (let a = 0; a < run.length; a++) {
    for (let b = Math.min(run.length, a + LONGEST); b > a; b--) {
      const part = run.slice(a, b)
      if (fits(part, part.map((p) => p.chars).join(''))) return part
    }
  }
  return null
}

/** A state's name that ends right before word `end`. */
function stateEnding(words: Word[], end: number): string | null {
  for (const n of [3, 2, 1]) {
    const name = end < n ? '' : words.slice(end - n, end).map((w) => w.low).join(' ')
    if (STATES.has(name)) return name === 'd c' ? 'dc' : name
  }
  return null
}
const isNearlyMaryland = (words: Word[], i: number) => NEARLY_MARYLAND.has(words[i]?.low ?? '')
const isTag = (words: Word[], k: number) => TAGS.has(words[k]!.low) || NEARLY_TAG.has(words[k]!.low) && (isNearlyMaryland(words, k - 1) || !!stateEnding(words, k))
/** "tag" within a few words before; "Tag Group 8" is a channel, misheard. */
function cueBefore(words: Word[], i: number): number {
  for (let k = i - 1; k >= Math.max(0, i - NEAR); k--) if (isTag(words, k) && !(k + 1 < i && words[k + 1]!.low === 'group')) return k
  return -1
}
/** "Maryland tag" or "tag out of Maryland": the state named last before the plate. */
function stateBefore(words: Word[], cue: number, plate: number): string | null {
  for (let i = plate - 1; i >= Math.max(0, cue - 3); i--) {
    const state = isNearlyMaryland(words, i) && (i + 1 === cue || i + 1 === plate) ? 'maryland' : stateEnding(words, i + 1)
    if (state) return state
  }
  return null
}
/** The state said right before the plate, with no "tag": "Maryland 8, Frank Paul, 4418". */
const stateRightBefore = (words: Word[], i: number) => (isNearlyMaryland(words, i - 1) ? 'maryland' : stateEnding(words, i))
/**
 * The first digit of a Maryland plate, heard as a word: "Maryland registration, non-Frank David 4418".
 * With no state named, only where a sentence starts: "I gave it to Frank" is no number.
 */
function firstDigit(text: string, words: Word[], i: number, state: string | null): string | null {
  const w = words[i - 1]
  const digit = w && Object.hasOwn(NEARLY_DIGITS, w.low) ? NEARLY_DIGITS[w.low]! : null
  if (!w || !digit || !/^[\s,-]*$/.test(text.slice(w.end, words[i]!.start))) return null
  return (state ? state === 'maryland' : /(?:^|[.?!])\s*$/.test(text.slice(0, w.start))) ? digit : null
}

export const bare = (plate: string) => plate.replaceAll(' ', '')
/** "XWF4418" as people write it: "XWF 4418". */
export const written = (plate: string) => plate.match(/^(\d?[A-Z]{2,3})(\d{3,4}[A-Z]?)$/)?.slice(1).join(' ') ?? plate

export function plates(text: string): Plate[] {
  const words = split(text)
  const out: Plate[] = []
  let i = 0
  let afterOne = -1
  while (i < words.length) {
    const first = pieceAt(words, i)
    if (!first) { i++; continue }
    // "Signal 8, John Young 4418": asking for a plate to be looked up, not its first digit.
    if (words[i - 1]?.low === 'signal' && /^\d+$/.test(first.chars)) { i++; continue }
    const cueAt = cueBefore(words, i)
    const named = stateRightBefore(words, i)
    const joins = cueAt < 0 && !named ? /^[\s,-]{0,3}$/ : /^[\s,.-]{0,3}$/
    const run = [first]
    let next = first.start === words[i]!.start && first.end === words[i]!.end ? i + 1 : i + 2
    while (next < words.length) {
      const p = pieceAt(words, next)
      if (!p || !joins.test(text.slice(run.at(-1)!.end, p.start))) break
      run.push(p)
      next += p.end === words[next]!.end ? 1 : 2
    }
    // Unasked for, it must be spelled in words: "ALS708" and "SPO2 96" have the shape as well.
    const isSpelled = (p: Piece[]) => p.filter((x) => x.isWord).length >= 2 && p.some((x) => x.isWord && !SIDES.has(x.low)) && !goesOn(text, words, p.at(-1)!.end)
    // "George Robert 4418, 5 George Robert 4418": the 5 begins the next one.
    const takesNext = (p: Piece[]) => /^\d$/.test(p.at(-1)!.chars) && !!run[run.indexOf(p.at(-1)!) + 1]?.isWord
    const plain = within(run, (p, s) => (isPlain(s) || (cueAt >= 0 || !!named) && isNamed(s) && !takesNext(p)) && (cueAt >= 0 || isSpelled(p)))
    const found = plain ?? (cueAt >= 0 && i !== afterOne && isCued(run, run.map((p) => p.chars).join('')) ? run : null)
    // Letters said as words are a plate even there: "a Lexus, Tom Nora Sam 350".
    const isModel = found?.[0] === first && MAKES.has(words[i - 1]?.low ?? '') && MODEL.test(found.map((p) => p.chars).join('')) && !found.some((p) => p.isWord)
    if (found && !isModel) {
      const at = found[0]!.at
      const state = (cueAt < 0 ? null : stateBefore(words, cueAt, at)) ?? (found[0] === first ? named : null)
      const plate = found.map((p) => p.chars).join('')
      const digit = /^[A-Z]{2}\d{4}$/.test(plate) ? firstDigit(text, words, at, state ?? stateRightBefore(words, at - 1)) : null
      out.push({ start: digit ? words[at - 1]!.start : found[0]!.start, end: found.at(-1)!.end, plate: written((digit ?? '') + plate), state })
      // What follows without a pause may be the next one, or the same again.
      i = words.findIndex((w) => w.start >= found.at(-1)!.end)
      if (i < 0) break
      afterOne = i
      continue
    }
    i = next
  }
  return out
}

/** The text in order, with each plate on its own. */
export function parts(text: string): Part[] {
  let at = 0
  const out: Part[] = []
  for (const p of plates(text)) {
    if (p.start > at) out.push({ text: text.slice(at, p.start) })
    out.push({ said: text.slice(p.start, p.end), plate: p.plate, state: p.state })
    at = p.end
  }
  return at < text.length || !out.length ? [...out, { text: text.slice(at) }] : out
}
