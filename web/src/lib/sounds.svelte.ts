// Short sounds made on the spot, so there is nothing to download.
import { live } from './live.svelte'
import { player } from './player.svelte'
import type { Priority, Service } from './types'
import { save, saved } from './ui.svelte'

type Note = [hz: number, at: number, length: number, shape?: OscillatorType]
export const sounds: Record<string, { name: string; notes: Note[] }> = {
  none: { name: 'No sound', notes: [] },
  chime: { name: 'Chime', notes: [[784, 0, 0.5], [1175, 0.14, 0.7]] },
  bell: { name: 'Desk bell', notes: [[2093, 0, 0.9], [4186, 0, 0.35]] },
  page: { name: 'Pager', notes: [[707, 0, 0.32, 'triangle'], [954, 0.34, 0.5, 'triangle']] },
  blip: { name: 'Blip', notes: [[1320, 0, 0.09, 'square']] },
  knock: { name: 'Knock', notes: [[170, 0, 0.09, 'triangle'], [150, 0.16, 0.12, 'triangle']] },
  alarm: { name: 'Alarm', notes: [[880, 0, 0.16, 'square'], [660, 0.18, 0.16, 'square'], [880, 0.36, 0.16, 'square'], [660, 0.54, 0.2, 'square']] },
}
let ctx: AudioContext | undefined
function context(): AudioContext | null {
  try { ctx ??= new AudioContext(); if (ctx.state !== 'running') void ctx.resume(); return ctx } catch { return null }
}
// Browsers allow sound only after a touch or key press.
const unlock = () => context()
addEventListener('pointerdown', unlock, { once: true })
addEventListener('keydown', unlock, { once: true })

export function sound(id: string, loud = 0.14) { const s = sounds[id]; if (s?.notes.length) ring(s.notes, loud) }
function ring(notes: Note[], loud: number) {
  const c = context()
  if (!c || c.state === 'suspended' && !navigator.userActivation?.hasBeenActive) return
  for (const [hz, at, length, shape = 'sine'] of notes) {
    const o = c.createOscillator(), g = c.createGain(), t = c.currentTime + 0.02 + at
    o.type = shape; o.frequency.value = hz
    g.gain.setValueAtTime(0.0001, t); g.gain.exponentialRampToValueAtTime(shape === 'square' ? loud * 0.4 : loud, t + 0.012); g.gain.exponentialRampToValueAtTime(0.0001, t + length)
    o.connect(g).connect(c.destination); o.start(t); o.stop(t + length + 0.03)
  }
}

/** For an alert. On an iPhone only a sound source that a touch has started may play. */
export const beep = () => ring([[880, 0, 0.2], [660, 0.18, 0.34]], 0.14)
class Sounds {
  by = $state<Record<Service, string>>(saved('sounds', { police: 'none', fire: 'none', ems: 'none', public_works: 'none', other: 'none' }))
  /** Only calls at least this serious make a sound. */
  least = $state<Priority>(saved('sounds-priority', 'p4'))
  /** A new life-threat incident on the board. */
  p1 = $state<string>(saved('sound-p1', 'none'))
  set(s: Service, id: string) { this.by = { ...this.by, [s]: id }; save('sounds', this.by); sound(id) }
  setLeast(p: Priority) { this.least = p; save('sounds-priority', p) }
  setP1(id: string) { this.p1 = id; save('sound-p1', id); sound(id) }
}
export const chimes = new Sounds()

const told = new Set<number>(), seen = new Set<number>()
export function startSounds() {
  live.on('call_added', ({ data: c }) => { if (chimes.least === 'p4' && !player.playing) sound(chimes.by[c.service], 0.09) })
  live.on('call_updated', ({ data: c }) => {
    if (chimes.least === 'p4' || !c.priority || c.priority > chimes.least || told.has(c.id) || live.now - c.startedAt > 600_000) return
    told.add(c.id)
    if (!player.playing) sound(chimes.by[c.service], 0.09)
  })
  live.on('incident_updated', ({ data: i }) => {
    if (i.priority !== 'p1' || i.closedAt || seen.has(i.id) || live.now - i.openedAt > 120_000) return
    seen.add(i.id)
    sound(chimes.p1)
  })
}
