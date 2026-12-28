<script lang="ts">
  import { onMount, untrack } from 'svelte'
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import Job from '../../components/Job.svelte'
  import State from '../../components/State.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import { api, message, post } from '../../lib/api'
  import { settings } from '../../lib/config.svelte'
  import { ago, dateTime, plural } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import type { CheckupFix, CheckupInfo } from '../../lib/types'
  import { ui } from '../../lib/ui.svelte'
  interface Size { calls: number; incidents: number; units: number; empty: number; questions: number; secondsEach: number }
  type Act = 'apply' | 'undo' | 'dismiss'
  const c = $derived(settings.draft!.checkup)
  let info = $state.raw<CheckupInfo | null>(null), error = $state('')
  let when = $state('24'), from = $state(''), to = $state('')
  let size = $state.raw<Size | null>(null), wrong = $state('')
  let shown = $state<'open' | 'done'>('open'), fixes = $state.raw<CheckupFix[]>([]), more = $state(false), busy = $state(false)

  const what = $derived({ calls: c.calls, incidents: c.incidents, units: c.units, empty: c.empty })
  const any = $derived(c.calls || c.incidents || c.units || c.empty)
  const range = () => (when === 'range' ? { from: new Date(from).getTime(), to: to ? new Date(to).getTime() : Date.now() } : { from: Date.now() - Number(when) * 3_600_000, to: Date.now() })
  async function load() { try { info = await api<CheckupInfo>('/checkup'); error = '' } catch (e) { error = message(e) } }
  async function list(older = false) {
    const want = shown, last = older ? fixes.at(-1)?.id : undefined
    try {
      const r = await api<{ fixes: CheckupFix[]; more: boolean }>(`/checkup/fixes?state=${want}${last ? `&before=${last}` : ''}`)
      if (want === shown) { fixes = older ? [...fixes, ...r.fixes] : r.fixes; more = r.more }
    } catch (e) { error = message(e) }
  }
  onMount(() => { void load() })
  $effect(() => { void shown; untrack(() => { fixes = []; void list() }) })
  // The words of the progress line change with every suggestion found.
  const doing = $derived(live.jobs.checkup)
  let told = ''
  $effect(() => { const now = doing ? `${doing.label}${doing.done}` : ''; if (now !== told) { told = now; untrack(() => { void load(); if (shown === 'open') void list() }) } })
  // Counted anew a moment after the last change.
  $effect(() => {
    const body = { ...what, ...range(), dryRun: true }
    void when; void from; void to
    if (!any || !Number.isFinite(body.from)) { size = null; wrong = ''; return }
    let gone = false
    const t = setTimeout(() => post<Size>('/checkup', body).then((r) => { if (!gone) { size = r; wrong = '' } }).catch((e) => { if (!gone) { size = null; wrong = message(e) } }), 350)
    return () => { gone = true; clearTimeout(t) }
  })
  const lasts = $derived.by(() => {
    if (!size?.questions) return ''
    const m = Math.ceil((size.questions * (size.secondsEach || 6)) / 60)
    return m < 2 ? 'about a minute' : m < 100 ? `about ${m} minutes` : `about ${Math.round(m / 60)} hours`
  })
  const parts = $derived(size ? [size.calls && plural(size.calls, 'call'), size.incidents && plural(size.incidents, 'closed incident'), size.units && plural(size.units, 'unit name'), size.empty && plural(size.empty, 'empty call')].filter(Boolean).join(', ') : '')

  async function start() { busy = true; if ((await ui.attempt(() => post('/checkup', { ...what, ...range() }))) !== undefined) { shown = 'open'; await load() } busy = false }
  async function decide(ids: number[], act: Act) {
    busy = true
    const r = await ui.attempt(() => post<{ done: number[]; failed: { id: number; error: string }[] }>('/checkup/decide', { ids, act }))
    busy = false
    if (!r) return
    const done = new Set(r.done), words = (ids.length > 1 ? { apply: 'corrected', undo: 'put back', dismiss: 'left as they were' } : { apply: 'Corrected', undo: 'Put back', dismiss: 'Left as it was' })[act]
    fixes = act === 'undo' ? fixes.map((f) => (done.has(f.id) ? { ...f, state: 'undone' as const } : f)) : fixes.filter((f) => !done.has(f.id))
    if (r.done.length) ui.toast(ids.length > 1 ? `${r.done.length} ${words}` : words, 'good', act === 'apply' ? { undo: () => void decide(r.done, 'undo').then(() => list()) } : {})
    if (r.failed[0]) ui.toast(r.failed.length > 1 ? `${r.failed.length} couldn't be done. ${r.failed[0].error}` : r.failed[0].error, 'bad')
    void load()
  }
  const sorted = (l: CheckupFix[]) => l.filter((f) => f.kind !== 'empty' && f.kind !== 'unit' && f.kind !== 'merge')
  const states: Record<CheckupFix['state'], string> = { open: '', applied: 'Corrected', undone: 'Put back', dismissed: 'Left as it was' }
  const ends: Record<string, string> = { done: 'Finished', stopped: 'Stopped early', failed: 'Failed', running: 'Running' }
  const hours = Array.from({ length: 24 }, (_, h) => [h, new Date(2026, 0, 1, h).toLocaleTimeString([], { hour: 'numeric' })] as const)
</script>
<div class="stack">
  <p class="dim">Your AI reads what came in during a time you choose and points out what looks wrong: the wrong kind of call, a pin in the wrong place, calls that don't belong together, names that aren't units. Nothing changes until you say so, and every correction can be undone.</p>
  {#if info?.unavailable}<p class="notice warn">{info.unavailable} <a href="/settings/ai">Open the AI settings</a></p>{/if}
  <Field label="Time to check"><select class="input" bind:value={when}><option value="6">The last 6 hours</option><option value="24">The last day</option><option value="168">The last week</option><option value="720">The last 30 days</option><option value="range">Between two times</option></select></Field>
  {#if when === 'range'}<div class="row wrap dates"><Field label="From"><input class="input" type="datetime-local" bind:value={from} /></Field><Field label="Until"><input class="input" type="datetime-local" bind:value={to} /></Field></div>{/if}
  <Toggle label="Calls" hint="Kind of call, how serious, and where it was." bind:checked={c.calls} />
  <Toggle label="Closed incidents" hint="Calls that don't belong, and one event that became two incidents." bind:checked={c.incidents} />
  <Toggle label="Unit names" hint="Words that were taken for a unit but aren't one." bind:checked={c.units} />
  <Toggle label="Empty calls" hint="Offers to delete calls nothing was understood in. Needs no AI." bind:checked={c.empty} />
  <p class="small dim">What you corrected by hand, starred calls and open incidents are left alone.</p>
  {#if info?.running}
    <Job job="checkup" /><div><button class="btn" onclick={() => ui.attempt(() => post('/checkup/stop'), 'Stopping after this question')}>Stop</button></div>
  {:else}
    <div class="row wrap"><button class="btn primary" disabled={busy || !parts || (!!info?.unavailable && !!size?.questions)} onclick={start}>Check now</button><span class="dim" role="status">{wrong || (!any ? 'Choose something to check.' : size ? (parts ? `${parts}${lasts ? `. Takes ${lasts}, a little longer when much is found` : ''}.` : 'Nothing to check in that time.') : '')}</span></div>
  {/if}

  <h2>Suggestions</h2>
  <div class="row wrap"><button class="btn sm" aria-pressed={shown === 'open'} onclick={() => (shown = 'open')}>To decide{info?.open ? ` (${info.open})` : ''}</button><button class="btn sm" aria-pressed={shown === 'done'} onclick={() => (shown = 'done')}>Decided</button>
    {#if shown === 'open' && sorted(fixes).length > 1}{const some = $derived(sorted(fixes))}<span class="grow"></span><button class="btn sm" disabled={busy} title="Leaves out merging and deleting, which are worth a look one by one" onclick={() => { if (confirm(`Make these ${some.length} corrections? Each one can be undone.`)) void decide(some.map((f) => f.id), 'apply') }}>Correct all {some.length}</button>{/if}</div>
  {#if error}<State loading={false} {error} retry={() => { void load(); void list() }} />{/if}
  <ul>
    {#each fixes as f (f.id)}
      <li class="fix">
        <p class="row top"><strong class="grow">{f.title}</strong><span class="small dim">{dateTime(f.at)}</span></p>
        <p class="swap"><s>{f.was}</s><Icon name="forward" size={15} /><b>{f.becomes}</b></p>
        <p class="small">{f.reason}{#if f.kind !== 'empty'}<span class="dim sure">{Math.round(f.sure * 100)}% sure.</span>{/if}</p>
        <div class="row wrap">
          {#if f.state === 'open'}<button class="btn sm primary" disabled={busy} onclick={() => decide([f.id], 'apply')}>{f.kind === 'empty' ? 'Delete them' : f.kind === 'merge' ? 'Merge them' : f.kind === 'unit' ? 'Take it off' : 'Correct it'}</button><button class="btn sm" disabled={busy} onclick={() => decide([f.id], 'dismiss')}>Leave it</button>
          {:else}<span class="small dim">{states[f.state]}{f.decidedAt ? ` ${ago(f.decidedAt, live.now)}` : ''}</span>{#if f.state === 'applied'}<button class="btn sm" disabled={busy} onclick={() => decide([f.id], 'undo')}>Undo</button>{/if}{/if}
          {#if f.callId}<a class="btn sm quiet" href="/?call={f.callId}">Show the call</a>{:else if f.incidentId}<a class="btn sm quiet" href="/board/{f.incidentId}">Show the incident</a>{/if}
        </div>
      </li>
    {:else}<li class="dim">{shown === 'open' ? 'Nothing waiting for you.' : 'Nothing decided yet.'}</li>{/each}
  </ul>
  {#if more}<div><button class="btn sm" onclick={() => list(true)}>Show more</button></div>{/if}

  <h2>By itself</h2>
  <Field label="Run a checkup"><select class="input" bind:value={c.schedule}><option value="off">Only when I start it</option><option value="daily">Every day</option><option value="weekly">Every week</option></select></Field>
  {#if c.schedule !== 'off'}<Field label="At what time"><select class="input" bind:value={c.hour}>{#each hours as [h, n] (h)}<option value={h}>{n}</option>{/each}</select></Field>
    <Toggle label="Make sure corrections without asking" hint="Only the kind of call, how serious it is and the place, and only when it's at least 90% sure. Merging and deleting always wait for you." bind:checked={c.automatic} />{/if}

  {#if info?.runs.length}<h2>Earlier checkups</h2><table><tbody>{#each info.runs as r (r.id)}<tr><th>{dateTime(r.startedAt)}{#if r.scheduled}<span class="small dim"> by itself</span>{/if}</th><td>{ends[r.state]}, {plural(r.found, 'suggestion')}{#if r.note}<span class="small dim note">{r.note}</span>{/if}</td></tr>{/each}</tbody></table>{/if}
</div>
<style>
  .sure { margin-left: 0.5ch; }
  h2 { margin-top: 16px; } .dates > :global(*) { flex: 1 1 210px; } ul { list-style: none; margin: 0; padding: 0; max-width: 760px; }
  .fix { display: grid; gap: 6px; padding: 13px 0; border-bottom: 1px solid var(--line); } .top { align-items: baseline; }
  .swap { display: flex; flex-wrap: wrap; gap: 3px 8px; align-items: center; } s { color: var(--ink-2); text-decoration-color: var(--ink-3); overflow-wrap: anywhere; } b { font-weight: 600; } .note { display: block; } th { font-weight: 500; }
</style>
