<script lang="ts">
  import { onMount } from 'svelte'
  import Icon from './Icon.svelte'
  import Job from './Job.svelte'
  import { api, del, post } from '../lib/api'
  import { bytes, dateTime } from '../lib/format'
  import { live } from '../lib/live.svelte'
  import type { OfflineStatus } from '../lib/types'
  import { ui } from '../lib/ui.svelte'
  let { disabled = false }: { disabled?: boolean } = $props()
  let s = $state.raw<OfflineStatus | null>(null)
  const look = () => api<OfflineStatus>('/map/offline').then((r) => (s = r)).catch(() => {})
  onMount(() => { void look(); return live.on('progress', (e) => { if (['map', 'area'].includes(e.data.job) && e.data.done) void look() }) })
  const running = $derived(!!s?.running || (!!live.jobs.map && !live.jobs.map.done))
  const part = $derived(s?.total ? Math.floor((s.saved / s.total) * 100) : 0)
  async function start() { if (await ui.attempt(async () => { await post('/map/offline'); return true }, 'Saving the map')) void look() }
  async function remove() { if (confirm('Delete the saved map? You can save it again any time.')) { await ui.attempt(() => del('/map/offline')); void look() } }
</script>
<div class="stack">
  <p class="dim">Pins and calls work without internet, but the streets drawn behind them come from the web. Save them here and the map keeps working when the connection is out.</p>
  <div class="row wrap">
    <button class="btn" disabled={disabled || running || !s?.total} onclick={start}><Icon name="download" size={17} />{!s?.saved ? 'Save the map' : s.due && s.saved < s.total ? 'Add more detail' : 'Save it again'}</button>
    {#if s?.saved && !running}<button class="btn quiet" onclick={remove}><Icon name="trash" size={17} />Delete</button>{/if}
    <span class="dim small">{#if !s}{:else if !s.total}Choose a county first{:else if !s.saved}Up to 50 MB{:else if s.saved < s.total}{part}% saved, {bytes(s.bytes)}. Press for more close-up detail.{:else}All saved{s.savedAt ? ` ${dateTime(s.savedAt)}` : ''}, {bytes(s.bytes)}{/if}</span>
  </div>
  <Job job="map" />
</div>
