<script lang="ts">
  import { live } from '../lib/live.svelte'
  let { job }: { job: string } = $props()
  const j = $derived(live.jobs[job])
</script>
{#if j && (!j.done || j.error)}
  <div class="job" role="status">{#if j.error}<p class="bad">{j.error}</p>{:else}<p class="row"><span class="grow">{j.label}</span><span class="num">{j.fraction === null ? '' : `${Math.round(j.fraction * 100)}%`}</span></p><progress max="1" value={j.fraction ?? undefined} aria-label={j.label}></progress>{/if}</div>
{/if}
<style>.job { max-width: 620px; } progress { width: 100%; height: 8px; accent-color: var(--ink); } .bad { color: var(--bad); }</style>
