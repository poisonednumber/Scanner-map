<script lang="ts">
  import { onMount } from 'svelte'
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import Job from '../../components/Job.svelte'
  import OldCopy from '../../components/OldCopy.svelte'
  import State from '../../components/State.svelte'
  import Test from '../../components/Test.svelte'
  import TgPick from '../../components/TgPick.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import { api, message, post } from '../../lib/api'
  import { settings } from '../../lib/config.svelte'
  import { bytes, dateTime, plural } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import type { StorageInfo } from '../../lib/types'
  import { ui } from '../../lib/ui.svelte'
  import { serviceList, services } from '../../lib/vocab'
  import Move from './Move.svelte'
  import Purge from './Purge.svelte'
  import System from './System.svelte'
  const s = $derived(settings.draft!.storage)
  let info = $state.raw<StorageInfo | null>(null), error = $state('')
  const load = () => api<StorageInfo>('/storage').then((r) => { info = r; error = '' }).catch((e) => (error = message(e)))
  onMount(() => { void load() })
  const done = $derived(live.jobs.storage?.done)
  $effect(() => { if (done) void load() })
  const top = $derived(Math.max(1, ...(info?.perDay ?? []).map((d) => d.bytes)))
  const daily = $derived(info?.perDay.length ? info.perDay.reduce((n, d) => n + d.bytes, 0) / info.perDay.length : 0)
  const s3 = $derived(s.place !== 'local'), minio = $derived(!!s.s3.endpoint)
  const move = async () => { if (confirm('Move the audio you already have to where these settings say? It runs in the background and calls keep coming in.')) { await ui.attempt(() => post('/storage/move'), 'Moving in the background'); void load() } }
</script>
<div class="stack">
  {#if info}
    <section class="use stack" aria-label="Space used">
      <p><strong class="big num">{bytes(info.local.bytes)}</strong> of audio on this computer, {bytes(info.local.freeBytes)} free{#if info.remote}, and <strong>{bytes(info.remote.bytes)}</strong> in online storage{/if}.</p>
      {#if info.perDay.length}<div class="bars" role="img" aria-label="Audio added each day, {bytes(daily)} on average">{#each info.perDay as d (d.at)}<i title="{dateTime(d.at)}: {bytes(d.bytes)}" style:height="{(d.bytes / top) * 100}%"></i>{/each}</div>{/if}
      <p class="small dim">{[daily ? `About ${bytes(daily)} a day.` : '', info.oldestAt ? `The oldest is from ${dateTime(info.oldestAt)}.` : ''].join(' ').trim()}</p>
      {#if info.parked}<p class="notice warn">{plural(info.parked, 'file')} still {info.parked === 1 ? 'has' : 'have'} to be sent to online storage. That happens by itself once it answers.</p>{/if}
    </section>
  {:else}<State loading={!error} {error} retry={load} />{/if}

  <h3>How long to keep things</h3>
  <Field label="Keep audio for, in days" hint="0 keeps it forever."><input class="input" type="number" min="0" bind:value={s.audioDays} /></Field>
  <Toggle label="Keep the audio of incidents longer" hint="As long as the call itself is kept." bind:checked={s.keepIncidentAudio} />
  <Field label="Most space for audio, in GB" hint="0 is no limit. The oldest goes first."><input class="input" type="number" min="0" bind:value={s.maxAudioGb} /></Field>
  <Field label="Keep calls and transcripts for, in days" hint="0 keeps them forever."><input class="input" type="number" min="0" bind:value={s.callsDays} /></Field>
  <h3>Different for some channels</h3>
  {#each s.keepRules as r, i (i)}<div class="box stack"><div class="row"><strong class="grow">Rule {i + 1}</strong><button class="btn icon quiet" aria-label="Remove rule {i + 1}" onclick={() => (s.keepRules = s.keepRules.filter((_, n) => n !== i))}><Icon name="trash" size={18} /></button></div>
    <Field label="For this service"><select class="input" bind:value={r.service}><option value="">Any</option>{#each serviceList as v (v)}<option value={v}>{services[v].name}</option>{/each}</select></Field><TgPick value={r.talkgroups} change={(v) => (r.talkgroups = v)} />
    <Field label="Keep their audio for, in days" hint="0 keeps it forever."><input class="input" type="number" min="0" bind:value={r.audioDays} /></Field></div>{/each}
  <div><button class="btn sm" onclick={() => (s.keepRules = [...s.keepRules, { service: '', talkgroups: [], audioDays: 90 }])}><Icon name="plus" size={15} />Add a rule</button></div>
  {#if s.keepRules.length > 1}<p class="small dim">The first rule that fits is used.</p>{/if}

  <h3>Where audio goes</h3>
  <Field label="Keep audio in"><select class="input" bind:value={s.place}><option value="local">A folder on this computer or network</option><option value="s3">Online storage (S3)</option><option value="both">The folder first, with a copy online</option></select></Field>
  <Field label="Audio folder" hint="Leave empty for the usual one. For a NAS, use its network path, like \\nas\scanner. The account that runs Scanner Map needs to be able to write there."><input class="input mono" spellcheck="false" bind:value={s.audioFolder} /></Field>
  {#if s3}<div class="box stack">
    <p class="dim small">Works with Amazon S3, Backblaze B2, Cloudflare R2, Wasabi and MinIO.</p>
    <Field label="Server address" hint="Leave empty for Amazon."><input class="input" type="url" placeholder="https://s3.us-west-004.backblazeb2.com" bind:value={s.s3.endpoint} /></Field>
    <Field label="Region" hint={minio ? 'Often "auto" or empty.' : 'Like us-east-1.'}><input class="input" bind:value={s.s3.region} /></Field><Field label="Bucket"><input class="input" bind:value={s.s3.bucket} /></Field><Field label="Folder in the bucket"><input class="input" placeholder="scanner" bind:value={s.s3.prefix} /></Field>
    <Field label="Access key"><input class="input" autocomplete="off" bind:value={s.s3.accessKey} /></Field><Field label="Secret key"><input class="input" type="password" autocomplete="off" bind:value={s.s3.secretKey} /></Field>
  </div>{/if}
  <Test what="storage" label="Test these places" body={() => $state.snapshot(s)} />
  <Job job="storage" />
  <div class="row wrap"><button class="btn" disabled={settings.dirty || !!info?.job} onclick={move}>Move existing audio there</button>{#if settings.dirty}<span class="small dim">Save your changes first.</span>{/if}</div>

  <h3>Size of recordings</h3>
  <Field label="Keep recordings as" hint={s.audioFormat === 'm4a' ? 'About a fifth of the size of WAV. Calls are read from the original first. Recordings you already have are changed too.' : 'Exactly what your recorder sent, often large WAV files.'}><select class="input" bind:value={s.audioFormat}><option value="m4a">M4A, small</option><option value="original">The original file</option></select></Field>
  {#if s.audioFormat === 'original'}<Field label="Compress audio older than, in days" hint="0 never does. After that they become M4A, except starred ones."><input class="input" type="number" min="0" bind:value={s.compressAfterDays} /></Field>{/if}
  {#if s.audioFormat === 'm4a' || s.compressAfterDays}<Field label="Quality"><select class="input" bind:value={s.compressKbps}><option value={16}>Smallest (16 kbps)</option><option value={24}>Good for speech (24 kbps)</option><option value={32}>Better (32 kbps)</option><option value={64}>Best (64 kbps)</option></select></Field>{/if}

  <h3>Transcript archive</h3>
  <Toggle label="Also write transcripts to plain files" hint="One file a day, readable without Scanner Map." bind:checked={s.archive.enabled} />
  {#if s.archive.enabled}<Field label="Archive folder" hint="Leave empty for the usual one."><input class="input mono" spellcheck="false" bind:value={s.archive.folder} /></Field><Field label="Kind of file"><select class="input" bind:value={s.archive.format}><option value="txt">Text</option><option value="csv">Spreadsheet (CSV)</option><option value="jsonl">JSON, one call on each line</option></select></Field>{/if}

  <h3>From an older Scanner Map</h3>
  <OldCopy />
  <h3>Backups</h3>
  <Field label="Daily backups to keep"><input class="input" type="number" min="0" bind:value={s.backups} /></Field><Field label="Backup folder" hint="Best on another disk or a NAS. Leave empty for the usual one."><input class="input mono" spellcheck="false" bind:value={s.backupFolder} /></Field>
  <System part="backup" />
  <Move />
  <Purge />
</div>
<style>
  .big { font: 600 1.75rem var(--font-sign); } .use { padding: 16px; background: var(--panel); border: 1px solid var(--line); max-width: 700px; } .bars { display: flex; align-items: end; gap: 2px; height: 74px; border-bottom: 1px solid var(--line-strong); } i { flex: 1; min-height: 1px; background: var(--ink-2); }
  .box { padding: 14px; background: var(--panel); border: 1px solid var(--line); max-width: 560px; }
</style>
