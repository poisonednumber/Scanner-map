<script lang="ts">
  import type { Snippet } from 'svelte'
  // A panel that slides up from the bottom of a phone. Drag the handle, tap it, or use the arrow keys.
  type Stop = 'peek' | 'half' | 'full'
  let { stop = $bindable('half'), room = $bindable(0), label, head, children }: { stop?: Stop; room?: number; label: string; head?: Snippet; children: Snippet } = $props()
  const PEEK = 112, TOP = 60, order: Stop[] = ['peek', 'half', 'full'], names = { peek: 'small', half: 'half height', full: 'full height' }
  let box = $state(600), drag = $state<number | null>(null)
  const full = $derived(Math.max(PEEK, box - TOP))
  const at = $derived({ peek: Math.min(PEEK, full), half: Math.max(PEEK, Math.round(box * 0.46)), full })
  const shown = $derived(drag ?? at[stop])
  // The map only needs to know where the sheet came to rest.
  $effect(() => { if (drag === null) room = stop === 'full' ? at.half : at[stop] })
  let y0 = 0, h0 = 0, last = 0, speed = 0, moved = false, t0 = 0
  function down(e: PointerEvent) {
    if (e.button || (e.target as Element).closest('[data-nodrag]')) return
    ;(e.currentTarget as Element).setPointerCapture(e.pointerId)
    y0 = last = e.clientY; h0 = shown; speed = 0; moved = false; t0 = e.timeStamp; drag = h0
  }
  function move(e: PointerEvent) {
    if (drag === null) return
    if (Math.abs(e.clientY - y0) > 5) moved = true
    speed = (e.clientY - last) / Math.max(1, e.timeStamp - t0); last = e.clientY; t0 = e.timeStamp
    drag = Math.max(PEEK, Math.min(full, h0 + y0 - e.clientY))
  }
  function up() {
    if (drag === null) return
    const h = drag
    drag = null
    if (!moved) { stop = stop === 'half' ? 'full' : 'half'; return }
    const near = order.reduce((a, b) => (Math.abs(at[b] - h) < Math.abs(at[a] - h) ? b : a))
    // A flick goes one stop further in its direction.
    const next = speed < -0.4 ? order.find((s) => at[s] > h) : speed > 0.4 ? order.toReversed().find((s) => at[s] < h) : undefined
    stop = next ?? near
  }
  function key(e: KeyboardEvent) {
    const d = { ArrowUp: 1, ArrowDown: -1 }[e.key]
    if (d) { e.preventDefault(); stop = order[Math.max(0, Math.min(2, order.indexOf(stop) + d))]! }
    if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); stop = stop === 'half' ? 'full' : 'half' }
  }
</script>
<div class="area" bind:clientHeight={box}>
  <section class={['sheet', { dragging: drag !== null }]} aria-label={label} style:height="{full}px" style:transform="translateY({full - shown}px)">
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="top" onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up}>
      <button class="grab" aria-label="{label}, {names[stop]}. Arrow keys make it taller or shorter." onkeydown={key}><i></i></button>
      {@render head?.()}
    </div>
    <div class="scroll" style:padding-bottom="{full - at[stop]}px">{@render children()}</div>
  </section>
</div>
<style>
  .area { position: absolute; inset: 0; overflow: hidden; pointer-events: none; z-index: 4; }
  .sheet { position: absolute; inset: auto 0 0; display: flex; flex-direction: column; background: var(--ground); border-top: var(--bw) solid var(--line-strong); border-radius: 14px 14px 0 0; box-shadow: 0 -4px 18px #0005; pointer-events: auto; transition: transform 0.28s var(--ease); overflow: hidden; }
  .dragging { transition: none; }
  .top { touch-action: none; cursor: grab; user-select: none; -webkit-user-select: none; border-bottom: 1px solid var(--line); }
  .grab::after { content: ''; position: absolute; left: 0; right: 0; top: -14px; height: 44px; }
  .grab { position: relative; display: grid; place-content: center; width: 100%; height: 26px; border: 0; background: none; } .grab i { width: 44px; height: 5px; border-radius: 3px; background: var(--ink-3); } .grab:focus-visible { outline-offset: -4px; }
  .scroll { flex: 1; min-height: 0; overflow: auto; overscroll-behavior: contain; -webkit-overflow-scrolling: touch; }
</style>
