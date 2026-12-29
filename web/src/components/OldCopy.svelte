<script lang="ts">
  import { onMount } from 'svelte'
  import { api, post } from '../lib/api'
  import { dateTime, plural } from '../lib/format'
  import { live } from '../lib/live.svelte'
  import { ui } from '../lib/ui.svelte'
  import Job from './Job.svelte'
  interface Found { path: string; calls: number; lastCallAt: number | null }
  let found = $state.raw<Found[]>([]), folder = $state(''), started = $state(false)
  const job = $derived(live.jobs.import)
  const running = $derived(started && !job?.done)
  onMount(() => { api<{ found: Found[] }>('/import/old').then((r) => { found = r.found; folder ||= r.found[0]?.path ?? '' }).catch(() => {}) })
  async function bring(e: SubmitEvent) {
    e.preventDefault()
    live.jobs = Object.fromEntries(Object.entries(live.jobs).filter(([name]) => name !== 'import'))
    started = (await ui.attempt(() => post('/import/old', { folder }))) !== undefined
  }
</script>
<div class="stack">
  <p>Brings over the calls, audio, map pins, talkgroups, keywords, recorder keys and settings from version 1.0 or 2.0, and incidents, radio names, transcript fixes and accounts where that version had them. The old folder is only read, so nothing there changes. Recordings kept in S3 or MinIO stay there and play from there.</p>
  {#each found as f (f.path)}<label class="row found"><input type="radio" name="old-copy" value={f.path} bind:group={folder} /><span class="path"><strong class="mono">{f.path}</strong><br /><span class="small dim">About {plural(f.calls, 'call')}{f.lastCallAt ? `, the last on ${dateTime(f.lastCallAt)}` : ''}</span></span></label>{/each}
  <form class="stack" onsubmit={bring}>
    <label class="stack tight"><span>{found.length ? 'Or another folder' : 'The old folder'}</span><input class="input mono" placeholder="C:\\Scanner-map" bind:value={folder} /><span class="small dim">The one with botdata.db in it, on the computer that runs Scanner Map.</span></label>
    <div class="row wrap"><button class="btn primary" disabled={!folder.trim() || running}>Bring everything over</button><span class="small dim">Close the old version first. You can carry on here while it works.</span></div>
  </form>
  <Job job="import" />
  {#if job?.done && !job.error}<p class="notice good">{job.label}</p>{/if}
</div>
<style>.stack { margin-top: 10px; } .found { align-items: flex-start; gap: 10px; } .path { min-width: 0; overflow-wrap: anywhere; } form { max-width: 620px; }</style>
