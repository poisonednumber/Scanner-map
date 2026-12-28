import { expect, test } from 'vitest'
import { learned } from './learn'

test('one changed word becomes a rule', () => {
  expect(learned('Good Hill Road, Riedy Drive, copy.', 'Good Hill Road, Reedie Drive, copy.')).toBe('Riedy => Reedie')
  expect(learned('BLS routine, Amos 705, proceed', 'BLS routine, Ambulance 705, proceed')).toBe('Amos {n} => Ambulance {n}')
  expect(learned('for the chess payne.', 'for the chest pain.')).toBe('chess payne => chest pain')
})
test('no rule from rewrites, numbers, additions or nothing', () => {
  expect(learned('one two three four five six seven', 'an entirely different text with many other words')).toBeNull()
  expect(learned('at 7231 Main', 'at 7213 Main')).toBeNull()
  expect(learned('Engine responding', 'Engine 5 is responding')).toBeNull()
  expect(learned('same words', 'same words')).toBeNull()
  expect(learned('', 'something')).toBeNull()
})
