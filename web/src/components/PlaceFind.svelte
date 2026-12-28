<script lang="ts">
  import { api, message, query } from '../lib/api'
  import type { PlacementAlt } from '../lib/types'
  // An address or name to look up on the map. The best answer is taken at once; the others can be tapped.
  let { label = $bindable(), found, name = 'Address or name' }: { label: string; found: (p: PlacementAlt) => void; name?: string } = $props()
  const MOST = 4
  let results = $state.raw<PlacementAlt[] | null>(null), error = $state(''), busy = $state(false)
  /** The words that were last looked up, or were there to begin with. */
  let settled = $state(label)
  const take = (p: PlacementAlt) => { label = settled = p.label; found(p) }
  /** True when the map has it. */
  export async function look() {
    if (!label.trim()) return false
    busy = true; error = ''
    try { results = (await api<{ places: PlacementAlt[] }>(`/geo/search${query({ q: label.trim() })}`)).places } catch (e) { error = message(e); results = null }
    busy = false; settled = label
    if (results?.[0]) found(results[0])
    return !!results?.length
  }
  /** Typed since, and not looked up yet. */
  export const isNew = () => !!label.trim() && label !== settled
</script>
<div class="row"><label class="grow"><span class="sr">{name}</span><input class="input" placeholder={name} maxlength="200" bind:value={label} onkeydown={(e) => { if (e.key === 'Enter' && isNew()) { e.preventDefault(); void look() } }} /></label><button type="button" class="btn" disabled={busy || !label.trim()} onclick={look}>{busy ? 'Looking…' : 'Find'}</button></div>
{#if error}<p class="small bad" role="alert">{error}</p>{:else if results?.length}<p class="small dim" role="status">The pin is at the first one. Tap another if that isn't it.</p>{#each results.slice(0, MOST) as r (r.label + r.lat)}<button type="button" class="btn sm hit" onclick={() => take(r)}><span class="ellipsis">{r.label}</span></button>{/each}{:else if results}<p class="small dim" role="status">The map doesn't know that. Put the pin there yourself.</p>{/if}
<style>.hit { justify-content: start; } .bad { color: var(--bad); }</style>
