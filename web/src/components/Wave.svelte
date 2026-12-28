<script lang="ts">
  import { timer } from '../lib/format'
  import { ui } from '../lib/ui.svelte'
  let { peaks, lengthMs, positionMs, seek }: { peaks: number[]; lengthMs: number; positionMs: number; seek: (ms: number) => void } = $props()
  let canvas = $state<HTMLCanvasElement>()
  let width = $state(300)
  const HEIGHT = 46
  $effect(() => {
    if (!canvas) return
    void ui.theme
    const dpr = devicePixelRatio || 1, g = canvas.getContext('2d')!, css = getComputedStyle(canvas)
    canvas.width = width * dpr; canvas.height = HEIGHT * dpr
    g.scale(dpr, dpr)
    const n = Math.max(1, Math.floor(width / 4)), done = lengthMs ? positionMs / lengthMs : 0
    const past = css.getPropertyValue('--ink'), ahead = css.getPropertyValue('--line-strong')
    for (let i = 0; i < n; i++) {
      const a = Math.floor((i * peaks.length) / n), b = Math.max(a + 1, Math.floor(((i + 1) * peaks.length) / n))
      const h = Math.max(2, (Math.max(0, ...peaks.slice(a, b)) / 255) * (HEIGHT - 4))
      g.fillStyle = i / n < done ? past : ahead
      g.fillRect(i * 4, (HEIGHT - h) / 2, 2.5, h)
    }
  })
  const at = (e: PointerEvent) => { const r = canvas!.getBoundingClientRect(); seek(Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)) * lengthMs) }
  function key(e: KeyboardEvent) {
    const step = { ArrowLeft: -2000, ArrowRight: 2000 }[e.key]
    if (!step) return
    e.preventDefault(); e.stopPropagation()
    seek(Math.max(0, Math.min(lengthMs, positionMs + step)))
  }
</script>
<div bind:clientWidth={width}>
  <canvas bind:this={canvas} style:height="{HEIGHT}px" role="slider" tabindex="0" aria-label="Position in the call" aria-valuemin={0} aria-valuemax={Math.round(lengthMs / 1000)} aria-valuenow={Math.round(positionMs / 1000)} aria-valuetext="{timer(positionMs)} of {timer(lengthMs)}"
    onpointerdown={(e) => { canvas!.setPointerCapture(e.pointerId); at(e) }} onpointermove={(e) => { if (e.buttons) at(e) }} onkeydown={key}></canvas>
</div>
<style>canvas { width: 100%; display: block; cursor: pointer; touch-action: none; }</style>
