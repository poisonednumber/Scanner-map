<script lang="ts">
  import { onMount } from 'svelte'
  import Icon from '../../components/Icon.svelte'
  import Job from '../../components/Job.svelte'
  import State from '../../components/State.svelte'
  import { api, message, post } from '../../lib/api'
  import { reception } from '../../lib/call'
  import { ago, bytes, clockSec, dateTime, plural } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import type { RecorderHealth, Session, UpdateInfo } from '../../lib/types'
  import { problems } from '../../lib/problems.svelte'
  import { kinds } from '../../lib/vocab'
  import { ui } from '../../lib/ui.svelte'
  let { part }: { part: 'health' | 'updates' | 'logs' | 'backup' } = $props()
  interface Status { signal?: { name: string; lastHour: number | null; dayBefore: number | null }[]; version: string; uptimeS: number; queue: { waiting: number; oldestS: number | null }; speech: { state: string; detail: string }; ai: { state?: string; detail?: string; waiting?: number }; recorders?: { name: string; health: RecorderHealth }[]; db: { bytes: number; calls: number }; audio: { bytes: number; files: number }; disk: { freeBytes: number }; problems: { key: string; level: string; text: string; fix?: string; link?: string }[] }
  let status = $state.raw<Status | null>(null), update = $state.raw<UpdateInfo | null>(null), logs = $state.raw<{ at: number; level: string; target?: string; text?: string; message?: string }[] | null>(null)
  // Without this, a server that hangs would show "Loading" for ever.
  const ANSWER_WITHIN_MS = 20_000
  let error = $state(''), level = $state(''), busy = $state(false)
  async function load() { try { if (part === 'health') status = await api<Status>('/status', { signal: AbortSignal.timeout(ANSWER_WITHIN_MS) }); else if (part === 'updates') update = await api<UpdateInfo>('/update', { signal: AbortSignal.timeout(ANSWER_WITHIN_MS) }); else if (part === 'logs') logs = (await api<{ lines: NonNullable<typeof logs> }>(`/logs?limit=300${level ? `&level=${level}` : ''}`)).lines; error = '' } catch (e) { error = message(e) } }
  onMount(() => { void load(); if (part !== 'health' && part !== 'logs') return; const t = setInterval(load, 5000); return () => clearInterval(t) })
  const check = async () => { busy = true; const r = await ui.attempt(() => post<UpdateInfo>('/update/check')); if (r) { update = r; if (!r.available) ui.toast('You have the newest version') } busy = false }
  // The page reloads itself once the new version answers.
  async function wait(before: string) {
    ui.restarting = true
    const stop = Date.now() + 5 * 60_000
    let gone = false
    while (Date.now() < stop) {
      await new Promise((r) => setTimeout(r, 2000))
      try { const s = await api<Session>('/session'); if (gone || s.version !== before) { location.reload(); return } } catch { gone = true }
      if (live.jobs.update?.error) break
    }
    ui.restarting = false; busy = false
  }
  const install = async () => { busy = true; if ((await ui.attempt(() => post('/update/install'))) === undefined) busy = false; else void wait(live.session!.version) }
  const restart = async () => { if (!confirm('Restart Scanner Map? Calls are missed for a few seconds.')) return; busy = true; if ((await ui.attempt(() => post('/restart'))) === undefined) busy = false; else void wait('') }
  const up = (s: number) => (s < 3600 ? plural(Math.floor(s / 60), 'minute') : s < 172_800 ? plural(Math.floor(s / 3600), 'hour') : plural(Math.floor(s / 86_400), 'day'))
  const states: Record<string, string> = { running: 'Working', ready: 'Working', ok: 'Working', off: 'Off', error: 'Problem', installing: 'Downloading', starting: 'Starting', paused: 'Paused' }
</script>
<div class="stack">
  {#if part === 'health'}
    {#if status}
      {#each status.problems as p, i (i)}<div class="notice {p.level === 'error' ? 'bad' : 'warn'}"><strong>{p.text}</strong>{#if p.fix}<p>{p.fix}</p>{/if}{#if p.link}{#if p.link.startsWith('http')}<a href={p.link} target="_blank" rel="noreferrer">See what's new and download it</a>{:else if p.link !== '/settings/health'}<a href={p.link}>Open the settings for this</a>{/if}{/if}{#if !problems.closed[p.key]?.never}<button class="btn sm never" onclick={() => problems.hide([{ ...p, level: 'warn', fix: '', link: '', since: 0 }], true)}>Never show this at the top</button>{/if}</div>{:else}<p class="notice good">Everything is working.</p>{/each}
      {#each Object.entries(problems.closed).filter(([, c]) => c.never) as [key, c] (key)}<p class="row wrap small dim"><span>Never shown at the top on this device: {c.text}</span><button class="btn sm" onclick={() => problems.showAgain(key)}>Show it again</button></p>{/each}
      <table><tbody>
        <tr><th>Speech to text</th><td>{states[status.speech.state] ?? status.speech.state}</td><td class="dim">{status.speech.detail}</td></tr>
        <tr><th>AI</th><td>{states[status.ai?.state ?? 'off'] ?? status.ai.state}</td><td class="dim">{status.ai?.detail ?? ''}</td></tr>
        <tr><th>Waiting to be written down</th><td>{plural(status.queue.waiting, 'call')}</td><td class="dim">{status.queue.waiting && status.queue.oldestS ? `Longest wait ${status.queue.oldestS} seconds` : ''}</td></tr>
        {#each status.signal ?? [] as s (s.name)}<tr><th>Signal, {s.name}</th><td>{s.lastHour === null ? 'Few calls' : `${Math.round(s.lastHour)}% clear${reception(s.lastHour) ? `, ${reception(s.lastHour)}` : ''}`}</td><td class="dim">Last hour{s.dayBefore === null ? '' : `. ${Math.round(s.dayBefore)}% the day before`}</td></tr>{/each}
        <tr><th>Calls kept</th><td>{status.db.calls.toLocaleString()}</td><td class="dim">{bytes(status.db.bytes)}</td></tr><tr><th>Audio</th><td>{bytes(status.audio.bytes)}</td><td class="dim">{plural(status.audio.files, 'file')}</td></tr>
        <tr><th>Free space</th><td>{bytes(status.disk.freeBytes)}</td><td></td></tr><tr><th>Running for</th><td>{up(status.uptimeS)}</td><td class="dim">Version {status.version}</td></tr>
      </tbody></table>
      {#each status.recorders ?? [] as r (r.name)}<h3>{kinds[r.health.program] ?? 'Recorder'}</h3><p class="small dim">{r.name}{r.health.version ? `, version ${r.health.version}` : ''}</p>
        {#if r.health.receivers.length + r.health.sites.length}<table><tbody>{#each [...r.health.receivers, ...r.health.sites] as part, i (i)}<tr><th>{part.name}</th><td>{part.ok ? 'Working' : 'Problem'}</td><td class="dim">{part.detail}</td></tr>{/each}</tbody></table>{/if}
        {#each r.health.troubles.filter((t) => t.level === 'warn') as t (t.key)}<div class="notice warn"><strong>{t.text}</strong>{#if t.fix}<p>{t.fix}</p>{/if}</div>{/each}{/each}
      <div class="row wrap">{#if status.ai?.state === 'paused' || states[status.ai?.state ?? 'off'] === 'Working'}{const on = $derived(status.ai.state === 'paused')}<button class="btn" onclick={() => ui.attempt(() => post('/ai/pause', { paused: !on }), on ? 'AI is working again' : 'AI paused').then(load)}>{on ? 'Start AI again' : 'Pause AI'}</button>{/if}<a class="btn" href="/settings/logs">Show the log</a><button class="btn" disabled={busy} onclick={restart}>{busy ? 'Restarting…' : 'Restart'}</button></div>
    {:else}<State loading={!error} {error} retry={load} />{/if}
  {:else if part === 'updates'}
    {#if update}
      {#if update.available}<h3>Version {update.latest} is out</h3><p class="dim">You have {update.current}.{update.publishedAt ? ` Released ${dateTime(update.publishedAt)}.` : ''}{update.sizeBytes ? ` ${bytes(update.sizeBytes)} to download.` : ''}</p>{#if update.notes}<pre>{update.notes}</pre>{/if}
        {#if update.canInstall}<div class="row wrap"><button class="btn primary" disabled={busy} onclick={install}>{busy ? 'Updating…' : 'Update now'}</button><span class="dim small">Settings and calls stay. It restarts by itself and this page comes back.</span></div>{:else}<p class="notice warn">{update.reason ?? "This copy can't update itself. Download the new version and replace it."}</p>{/if}
      {:else}<p class="notice good">You have the newest version, {update.current}.</p>{/if}
      <Job job="update" /><div><button class="btn" disabled={busy} onclick={check}>Check again</button></div>
    {:else}<State loading={!error} {error} retry={load} />{/if}
  {:else if part === 'backup'}
    <div class="row wrap"><button class="btn" onclick={() => ui.attempt(() => post('/backup'), 'Backup made')}>Back up now</button><a class="btn" href="/api/backup/latest" download><Icon name="download" size={17} />Download the latest</a></div><p class="small dim">Holds settings, accounts, talkgroups, incidents and transcripts, but not audio. Keep it private: it can contain passwords and keys.</p>
  {:else}
    <select class="input lv" aria-label="Show" bind:value={level} onchange={load}><option value="">Everything</option><option value="warn">Warnings and errors</option><option value="error">Errors only</option></select>
    {#if logs}<div class="log mono" role="log">{#each logs as l, i (i)}<p class={l.level.toLowerCase()}><time title={ago(l.at, live.now)}>{clockSec(l.at)}</time> <b>{l.level}</b> {l.text ?? l.message}</p>{:else}<p>Nothing logged.</p>{/each}</div>{:else}<State loading={!error} {error} retry={load} />{/if}
  {/if}
</div>
<style>.never { display: block; margin-top: 9px; } th { font-size: 0.9375rem; } pre { white-space: pre-wrap; font: inherit; margin: 0; padding: 14px; background: var(--panel); border: 1px solid var(--line); } .lv { width: auto; justify-self: start; } .log { max-height: 60vh; overflow: auto; background: var(--well); padding: 12px; font-size: 0.7812rem; overflow-wrap: anywhere; } .log time { color: var(--ink-2); } .log .warn b { color: var(--fire); } .log .error { color: var(--bad); }</style>
