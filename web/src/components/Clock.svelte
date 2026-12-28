<script lang="ts">
  import { onMount } from 'svelte'
  import { clockParts, day, shortDay } from '../lib/format'
  // `plate`: on a map, slim or for a screen across the room.
  let { plate = '' }: { plate?: '' | 'small' | 'large' } = $props()
  let now = $state(Date.now())
  // Ticks when the second changes, not somewhere in the middle of it.
  onMount(() => {
    let t: ReturnType<typeof setTimeout>
    const tick = () => { now = Date.now(); t = setTimeout(tick, 1000 - (now % 1000) + 5) }
    tick()
    return () => clearTimeout(t)
  })
  const c = $derived(clockParts(now))
</script>
<div class={['clock', plate]} role="timer" aria-label="Time" aria-live="off">
  <time class="num" datetime={new Date(now).toISOString()}>{c.time}<small>{c.seconds}</small>{#if c.half}<span class="half">{c.half}</span>{/if}</time>
  <span class="day">{plate === 'small' ? shortDay(now) : day(now)}</span>
</div>
<style>
  .clock { display: flex; align-items: baseline; gap: 14px; white-space: nowrap; line-height: 1; }
  time { font-family: var(--font-sign); font-weight: 600; font-size: 1.875rem; font-variant-numeric: tabular-nums; }
  small { font-size: 0.6em; margin-left: 0.18em; opacity: 0.75; } .half { font-size: 0.5em; margin-left: 0.35em; }
  .day { font-size: 0.9375rem; color: var(--dim, inherit); }
  .small, .large { background: var(--panel); border: 1px solid var(--line-strong); }
  .small { align-items: center; gap: 10px; height: 38px; padding: 0 12px; } .small time { font-size: 1.25rem; } .small .day { font-size: 0.875rem; }
  .large { flex-direction: column; align-items: center; gap: 0.35em; padding: 12px 22px; }
  .large time { font-size: clamp(2.5rem, 4vw, 5rem); } .large .day { font-size: clamp(1rem, 1.3vw, 1.6rem); }
</style>
