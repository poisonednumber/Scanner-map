import { expect, test } from 'vitest'
import { close, stillClosed } from './dismissed'
import type { Problem } from './problems.svelte'

const HOUR = 3_600_000
const ai = (since: number): Problem => ({ key: 'ai', level: 'warn', text: 'The AI is off.', fix: '', link: '', since })

test('a closed notice stays closed through restarts, gaps and a long outage', () => {
  let c = close({}, [ai(0)], 1000)
  c = stillClosed(c, [], 2000)
  c = stillClosed(c, [ai(60_000)], 70_000)
  for (let t = HOUR; t < 9 * HOUR; t += HOUR / 2) c = stillClosed(c, [ai(60_000)], t)
  expect(c.ai).toBeDefined()
})
test('a new failure long after shows again, unless it was closed for good', () => {
  expect(stillClosed(close({}, [ai(0)], 1000), [ai(3 * HOUR)], 3 * HOUR + 50_000).ai).toBeUndefined()
  expect(stillClosed(close({}, [ai(0)], 1000, true), [ai(300 * HOUR)], 301 * HOUR).ai).toBeDefined()
})
