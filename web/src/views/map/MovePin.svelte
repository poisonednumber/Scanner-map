<script lang="ts">
  import { api, message, query } from '../../lib/api'
  import type { PlacementAlt } from '../../lib/types'
  let { label = $bindable(), remember = $bindable(), room = $bindable(), found, save, cancel }: { label: string; remember: boolean; room: number; found: (p: PlacementAlt) => void; save: () => void; cancel: () => void } = $props()
  let results = $state.raw<PlacementAlt[] | null>(null), error = $state(''), busy = $state(false)
  async function look() {
    if (!label.trim()) return
    busy = true; error = ''
    try { results = (await api<{ places: PlacementAlt[] }>(`/geo/search${query({ q: label.trim() })}`)).places } catch (e) { error = message(e) }
    busy = false
  }
</script>
<form class="move stack" bind:offsetHeight={room} aria-label="Move the pin" onsubmit={(e) => { e.preventDefault(); save() }}>
  <strong>Drag the pin, or tap the right spot</strong>
  <div class="row"><label class="grow"><span class="sr">Address or name</span><input class="input" placeholder="Address or name" bind:value={label} onkeydown={(e) => { if (e.key === 'Enter' && !results) { e.preventDefault(); void look() } }} /></label><button type="button" class="btn" disabled={busy || !label.trim()} onclick={look}>{busy ? 'Looking…' : 'Find'}</button></div>
  {#if error}<p class="small bad" role="alert">{error}</p>{:else if results}{#each results.slice(0, 4) as r (r.label + r.lat)}<button type="button" class="btn sm hit" onclick={() => { label = r.label; found(r); results = null }}><span class="ellipsis">{r.label}</span></button>{:else}<p class="small dim">Not found. Drag the pin instead.</p>{/each}{/if}
  <label class="row small"><input type="checkbox" bind:checked={remember} />Use this spot whenever these words are heard</label>
  <div class="row"><button class="btn primary">Save</button><button type="button" class="btn" onclick={cancel}>Cancel</button></div>
</form>
<style>.move { position: absolute; z-index: 7; left: 50%; top: 60px; transform: translateX(-50%); width: min(360px, calc(100% - 20px)); padding: 12px; gap: 9px; background: var(--panel); border: var(--bw) solid var(--line-strong); box-shadow: var(--shadow); } .hit { justify-content: start; } .bad { color: var(--bad); }</style>
