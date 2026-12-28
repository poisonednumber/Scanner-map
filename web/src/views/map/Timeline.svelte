<script lang="ts">
  import Icon from '../../components/Icon.svelte'
  import { clock, dateTime } from '../../lib/format'
  import { SPEEDS, slices } from '../../lib/replay'
  // Calls over time, and the controls while a period is played back.
  let { counts, from, to, at, running, speed, seek, play, setSpeed, golive }: { counts: { at: number; calls: number }[]; from: number; to: number; at: number | null; running: boolean; speed: number; seek: (at: number) => void; play: () => void; setSpeed: (s: number) => void; golive: () => void } = $props()
  let width = $state(300), box = $state<HTMLElement>()
  const n = $derived(Math.max(20, Math.min(240, Math.floor(width / 5))))
  const bars = $derived(slices(counts, from, to, n)), top = $derived(Math.max(3, ...bars))
  const long = $derived(to - from > 86_400_000), name = $derived(long ? dateTime : clock)
  const pos = $derived(at === null ? 1 : Math.max(0, Math.min(1, (at - from) / (to - from))))
  const pick = (e: PointerEvent) => { const r = box!.getBoundingClientRect(), f = Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)); if (f > 0.995) golive(); else seek(from + f * (to - from)) }
  function key(e: KeyboardEvent) {
    const step = { ArrowLeft: -1, ArrowRight: 1, PageDown: -10, PageUp: 10 }[e.key]
    if (step) { e.preventDefault(); const next = (at ?? to) + (step * (to - from)) / 100; if (next >= to) golive(); else seek(Math.max(from, next)) }
    if (e.key === 'Home') { e.preventDefault(); seek(from) }
    if (e.key === 'End') { e.preventDefault(); golive() }
  }
</script>
<div class={['line', { back: at !== null }]}>
  {#if at !== null}
    <button class="btn sm icon" aria-label={running ? 'Pause replay' : 'Play replay'} onclick={play}><Icon name={running ? 'pause' : 'play'} size={18} /></button>
    <label><span class="sr">Speed</span><select value={speed} onchange={(e) => setSpeed(Number(e.currentTarget.value))}>{#each SPEEDS as s (s)}<option value={s}>{s}x</option>{/each}</select></label>
  {/if}
  <div class="track" bind:this={box} bind:clientWidth={width} role="slider" tabindex="0" aria-label="Time. Drag back to replay." aria-valuemin={from} aria-valuemax={to} aria-valuenow={Math.round(at ?? to)} aria-valuetext={at === null ? 'Live' : dateTime(at)}
    onpointerdown={(e) => { box!.setPointerCapture(e.pointerId); pick(e) }} onpointermove={(e) => { if (e.buttons) pick(e) }} onkeydown={key}>
    <div class="bars">{#each bars as b, i (i)}<i class={{ past: (i + 1) / n <= pos }} style:transform="scaleY({b / top})"></i>{/each}</div>
    <span class="edge num"><span class={{ start: at !== null }}>{name(from)}</span>{#if at !== null}<span class="here">{dateTime(at)}</span>{/if}</span><span class="edge r num">{at === null ? 'Now' : name(to)}</span>
    <b style:left="{pos * 100}%"></b>
  </div>
  {#if at !== null}<span class="when num">{dateTime(at)}</span><button class="btn sm" onclick={golive}>Live</button>{/if}
</div>
<style>
  .line { display: flex; align-items: center; gap: 8px; height: 48px; padding: 0 10px; background: var(--panel); border-top: 1px solid var(--line-strong); }
  .back { background: var(--raised); box-shadow: inset 0 3px var(--ink-2); }
  .track { position: relative; flex: 1; min-width: 60px; height: 100%; touch-action: none; cursor: ew-resize; } .track:focus-visible { outline-offset: -3px; }
  .bars { position: absolute; inset: 6px 0 16px; display: flex; gap: 1px; align-items: end; } i { flex: 1; height: 100%; transform-origin: bottom; background: var(--line-strong); } i.past { background: var(--ink-2); }
  .edge { position: absolute; left: 0; bottom: 0; font-size: 0.6875rem; line-height: 14px; color: var(--ink-2); pointer-events: none; } .r { left: auto; right: 0; }
  b { position: absolute; top: 3px; bottom: 14px; width: 4px; margin-left: -2px; background: var(--ink); pointer-events: none; }
  select { min-height: 32px; background: var(--well); border: 1px solid var(--line-strong); } .when { white-space: nowrap; font-size: 0.8125rem; }
  @media (pointer: coarse) { .line { height: 56px; } select { min-height: 44px; } }
  .here { display: none; }
  /* One row on a phone: the time that is shown takes the place of when the line starts. */
  @media (max-width: 560px) { .line { gap: 6px; padding: 0 6px; } .when, .start { display: none; } .here { display: inline; color: var(--ink); font-weight: 600; } }
</style>
