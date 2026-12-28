<script lang="ts">
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import Job from '../../components/Job.svelte'
  import Restore from '../../components/Restore.svelte'
  import { post } from '../../lib/api'
  import { partNames } from '../../lib/backup'
  import { bytes, plural } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import type { BackupParts } from '../../lib/types'
  import { ui } from '../../lib/ui.svelte'
  interface Size { calls: number; recordings: number; audioBytes: number }
  let parts = $state<BackupParts>({ settings: true, accounts: true, names: true, alerts: true, calls: true, audio: true, since: null })
  let days = $state('0'), size = $state.raw<Size | null>(null), started = $state(false)
  const since = $derived(Number(days) ? Date.now() - Number(days) * 86_400_000 : null)
  $effect(() => {
    const body = { ...parts, since, dryRun: true }
    let gone = false
    post<Size>('/backup/picked', body).then((s) => { if (!gone) size = s }).catch(() => {})
    return () => { gone = true }
  })
  // Calls need their channels, and recordings their calls.
  function pick(k: (typeof partNames)[number][0], on: boolean) {
    parts = { ...parts, [k]: on, ...(k === 'calls' ? (on ? { names: true } : { audio: false }) : k === 'audio' && on ? { calls: true, names: true } : {}) }
  }
  const job = $derived(live.jobs.backup)
  const making = $derived(started && !job?.done)
  async function make() {
    live.jobs = Object.fromEntries(Object.entries(live.jobs).filter(([n]) => n !== 'backup'))
    started = (await ui.attempt(() => post('/backup/picked', { ...parts, since }))) !== undefined
  }
  const some = $derived(partNames.some(([k]) => parts[k]))
</script>
<section class="stack" id="move">
  <h2>Move to another computer</h2>
  <ol><li>Choose what to take along and make the file.</li><li>Install Scanner Map on the new computer. On its first page choose <strong>Moving from another computer?</strong> and give it the file.</li><li>Sign in there as you do here. It only asks what is different on the new computer.</li></ol>
  <div class="stack picks">{#each partNames as [k, name, hint] (k)}<label class="row pick"><input type="checkbox" checked={parts[k]} disabled={making || (k === 'names' && parts.calls)} onchange={(e) => pick(k, e.currentTarget.checked)} /><span>{name}{#if k === 'calls' && size && parts.calls}<span class="dim">, {size.calls.toLocaleString()}</span>{/if}{#if k === 'audio' && size}<span class="dim">, {plural(size.recordings, 'file')}, {bytes(size.audioBytes)}</span>{/if}<span class="small dim about">{hint}</span></span></label>{/each}</div>
  {#if parts.calls}<Field label="How far back"><select class="input" bind:value={days} disabled={making}><option value="0">All calls</option><option value="365">The last year</option><option value="90">The last 90 days</option><option value="30">The last 30 days</option><option value="7">The last week</option></select></Field>{/if}
  <div class="row wrap"><button class="btn primary" disabled={!some || making} onclick={make}>{making ? 'Making the file…' : 'Make the file'}</button>{#if started && job?.done && !job.error}<a class="btn" href="/api/backup/picked" download><Icon name="download" size={17} />Download it</a><span class="small dim" role="status">It's in the backup folder as well, as scanner-map-to-move.zip.</span>{/if}</div>
  <Job job="backup" />
  {#if parts.settings || parts.accounts}<p class="small dim">Keep the file private: it holds passwords and keys. Street data isn't in it, as the new computer fetches that by itself.</p>{/if}
  <h2>Restore a backup</h2>
  <p class="dim">Puts a backup in place on this computer. What the backup doesn't hold stays as it is, and the files from before are kept.</p>
  <Restore />
</section>
<style>h2 { margin-top: 18px; } ol { margin: 0; padding-left: 22px; max-width: 640px; } .picks { gap: 2px; } .pick { align-items: start; gap: 11px; padding: 6px 0; } .pick input { margin-top: 3px; } .about { display: block; }</style>
