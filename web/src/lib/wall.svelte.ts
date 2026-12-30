import { MediaQuery } from 'svelte/reactivity'
import { phoneApp } from './phoneapp'
import { player } from './player.svelte'
import { router } from './router.svelte'
import type { Priority } from './types'
import { save, saved } from './ui.svelte'

export interface WallPrefs {
  /** What to do when nothing is new: go round everything, only what is open, show the whole area, or keep still. */
  quiet: 'tour' | 'open' | 'area' | 'stay'
  /** Seconds on each. */
  hold: number
  zoom: number
  /** Only calls at least this serious take the screen. */
  least: Priority
  near: boolean; round: boolean; fit: boolean
  clock: 'off' | 'small' | 'large'; card: boolean
  /** Next to the clock: calls per minute, and how well they come in. */
  rate: boolean; signal: boolean
  /** Who is talking now, along the bottom. */
  air: boolean
  /** Over how many minutes, and each system on its own or all together. */
  over: number; apart: boolean
  /** Minutes on the map before the board gets a turn. 0 never does. */
  board: number
  loud: boolean; chime: string; flash: boolean
  dim: boolean; from: string; to: string
  hide: boolean
  /** Say when something stops working. */
  trouble: boolean
}
export const usual: WallPrefs = { quiet: 'tour', hold: 14, zoom: 14, least: 'p4', near: true, round: true, fit: false, clock: 'small', card: true, rate: true, signal: true, air: true, over: 1, apart: true, board: 0, loud: false, chime: 'none', flash: true, dim: false, from: '22:00', to: '06:00', hide: true, trouble: true }
export const BOARD_MS = 30_000
/** The same phones for the map and the board, or they would differ in between. */
export const wallPhone = new MediaQuery('(max-width: 560px), (max-width: 760px) and (orientation: portrait)')

class Wall {
  on = $derived(router.search.get('wall') === '1')
  prefs = $state.raw<WallPrefs>({ ...usual, ...saved<Partial<WallPrefs>>('wall', {}) })
  /** Its settings are open. */
  tuning = $state(false)
  set(change: Partial<WallPrefs>) { this.prefs = { ...this.prefs, ...change }; save('wall', this.prefs) }
  constructor() {
    // In the Android app, Back ends the full screen, and nobody expects to need it twice.
    if (phoneApp()) document.addEventListener('fullscreenchange', () => { if (!document.fullscreenElement && this.on) this.leave() })
  }
  /** The board when that is open, else the map. */
  async start() {
    // Browsers allow this only straight from a click, so it goes first.
    const full = document.documentElement.requestFullscreen?.().catch(() => { /* fine without */ })
    if (this.prefs.loud) player.setLive(true)
    router.go(router.path.startsWith('/board') ? '/board?wall=1' : '/?wall=1')
    await full
  }
  leave() {
    this.tuning = false
    router.set({ wall: null })
    if (document.fullscreenElement) void document.exitFullscreen()
  }
  /** The board and the map take turns. */
  turn(to: '/' | '/board') { router.go(`${to}?wall=1`, true) }
}
export const wall = new Wall()
