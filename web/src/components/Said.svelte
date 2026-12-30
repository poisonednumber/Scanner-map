<script lang="ts">
  import { parts } from '../lib/plates'
  import Plate from './Plate.svelte'
  // What was said over the air. Every place that shows it uses this, so a license plate looks like one everywhere.
  let { text }: { text: string } = $props()
  const list = $derived(parts(text))
  /** The comma after a plate stays beside it. */
  const stop = (i: number) => { const next = list[i]; return next && 'text' in next ? (/^[.,;:!?)]+/.exec(next.text)?.[0] ?? '') : '' }
</script>
{#each list as p, i (i)}{#if 'plate' in p}<span class="keep"><Plate plate={p.plate} state={p.state} title="Said: “{p.said}”" />{stop(i + 1)}</span>{:else}{i ? p.text.slice(stop(i).length) : p.text}{/if}{/each}
<style>
  .keep { white-space: nowrap; }
</style>
