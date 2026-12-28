import type { Unit } from './types'
/** Heard about longer ago than this, a unit can be anywhere by now. */
export const STALE_MS = 30 * 60_000
/** Whether the last known spot still says where a unit is. At a scene or leaving it, what was said there holds, however long ago. */
export const placed = (u: Unit, now: number): boolean =>
  u.lat !== null && u.lon !== null && u.locAt !== null && (now - u.locAt < STALE_MS || (u.locSource !== 'gps' && (u.status === 'on_scene' || u.status === 'transporting' || u.status === 'at_hospital')))
