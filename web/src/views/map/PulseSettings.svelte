<script lang="ts">
  import { overlays } from './overlays.svelte'
</script>
<div class="box">
  <label>How many<select class="input" value={String(overlays.pulses)} onchange={(e) => overlays.setPulses(Number(e.currentTarget.value), overlays.pulseReach)}>{#each [1, 2, 3, 5, 10] as n (n)}<option value={String(n)}>{n === 1 ? 'Only the newest' : `The ${n} newest`}</option>{/each}</select></label>
  <label>Size<select class="input" value={String(overlays.pulseReach)} onchange={(e) => overlays.setPulses(overlays.pulses, Number(e.currentTarget.value))}><option value="0.6">Small</option><option value="1">Medium</option><option value="1.8">Large</option></select></label>
</div>
<style>.box { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; padding: 10px; background: var(--well); } label { display: grid; gap: 3px; font-size: 0.875rem; }</style>
