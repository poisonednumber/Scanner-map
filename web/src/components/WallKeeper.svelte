<script lang="ts">
  import { untrack } from 'svelte'
  import { within } from '../lib/format'
  import { live } from '../lib/live.svelte'
  import { player } from '../lib/player.svelte'
  import { wall } from '../lib/wall.svelte'
  // Looks after a wall screen whichever page it shows: keeps it awake, plays calls, dims at night and hides the buttons.
  const IDLE_MS = 6000, URGENT_MS = 3 * 60_000
  $effect(() => {
    let lock: WakeLockSentinel | undefined, gone = false
    const get = () => { if (!document.hidden) navigator.wakeLock?.request('screen').then((l) => { if (gone) void l.release(); else lock = l }).catch(() => { /* it may still sleep */ }) }
    get(); document.addEventListener('visibilitychange', get)
    return () => { gone = true; document.removeEventListener('visibilitychange', get); void lock?.release() }
  })
  // Only the setting decides. Following the player as well would start it again each time it stops, without end.
  const loud = $derived(wall.prefs.loud)
  $effect(() => { if (!loud) return; untrack(() => { if (!player.on) player.setLive(true) }); return () => untrack(() => player.setLive(false)) })
  let idle = $state(false)
  $effect(() => {
    if (!wall.prefs.hide || wall.tuning) { idle = false; return }
    let t: ReturnType<typeof setTimeout>
    const wake = () => { idle = false; clearTimeout(t); t = setTimeout(() => (idle = true), IDLE_MS) }
    wake()
    const on = ['pointermove', 'pointerdown', 'keydown'] as const
    on.forEach((e) => addEventListener(e, wake))
    return () => { clearTimeout(t); on.forEach((e) => removeEventListener(e, wake)) }
  })
  $effect(() => { document.documentElement.toggleAttribute('data-idle', idle); return () => document.documentElement.removeAttribute('data-idle') })
  const minute = $derived.by(() => { const d = new Date(live.now); return d.getHours() * 60 + d.getMinutes() })
  const urgent = $derived([...live.incidents.values()].some((i) => i.priority === 'p1' && live.now - i.openedAt < URGENT_MS))
  const dark = $derived(wall.prefs.dim && !wall.tuning && !urgent && within(minute, wall.prefs.from, wall.prefs.to))
</script>
<div class={['shade', { dark }]}></div>
<style>.shade { position: fixed; inset: 0; z-index: 35; background: #000; opacity: 0; pointer-events: none; transition: opacity 1.5s; } .dark { opacity: 0.62; }</style>
