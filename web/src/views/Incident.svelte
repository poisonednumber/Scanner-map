<script lang="ts">
  import { untrack } from 'svelte'
  import CallRow from '../components/CallRow.svelte'
  import Icon from '../components/Icon.svelte'
  import MapPick from '../components/MapPick.svelte'
  import Pri from '../components/Pri.svelte'
  import Share from '../components/Share.svelte'
  import State from '../components/State.svelte'
  import UnitChip from '../components/UnitChip.svelte'
  import { api, message, post } from '../lib/api'
  import { clock, clockSec, dateTime, distance, plural, sureness, timer } from '../lib/format'
  import { live } from '../lib/live.svelte'
  import { player } from '../lib/player.svelte'
  import { router } from '../lib/router.svelte'
  import type { Call, Incident, IncidentEvent, IncidentStatus, Priority } from '../lib/types'
  import { ui } from '../lib/ui.svelte'
  import { incidentStatuses, priorities, priorityList } from '../lib/vocab'
  let { id, onclose }: { id: number; onclose: () => void } = $props()
  let data = $state.raw<{ incident: Incident; events: IncidentEvent[]; calls: Call[] } | null>(null)
  let error = $state('')
  let editing = $state(false)
  let form = $state({ incidentType: '', address: '', summary: '', priority: 'p3' as Priority, status: 'pending' as IncidentStatus })
  let into = $state('')

  let timerId: ReturnType<typeof setTimeout> | undefined
  async function load(want = id) {
    try { const d = await api<typeof data>(`/incidents/${want}`); if (want === id) { data = d; error = '' } } catch (e) { if (want === id) error = message(e) }
  }
  // Several events land together when a call comes in, so wait a moment and fetch once.
  const soon = () => { clearTimeout(timerId); timerId = setTimeout(() => void load(), 250) }
  $effect(() => { const want = id; void live.epoch; untrack(() => { if (data?.incident.id !== want) { data = null; error = ''; editing = false } void load(want) }) })
  $effect(() => {
    const stop = [live.on('incident_updated', (e) => { if (e.data.id === id) soon() }), live.on('incident_log', (e) => { if (e.data.incidentId === id) soon() }), live.on('incident_removed', (e) => { if (e.data.id === id) onclose() })]
    return () => { clearTimeout(timerId); stop.forEach((f) => f()) }
  })
  const change = async (body: Record<string, unknown>, done: string) => { const r = await ui.attempt(() => post(`/incidents/${id}`, body), done); if (r !== undefined) void load(); return r !== undefined }
  function edit() { const i = data!.incident; form = { incidentType: i.incidentType, address: i.address ?? '', summary: i.summary ?? '', priority: i.priority, status: i.status === 'closed' ? 'dispatched' : i.status }; editing = true }
  async function submit(e: SubmitEvent) {
    e.preventDefault()
    const i = data!.incident, body: Record<string, unknown> = {}
    // Send only what changed: a field set by hand is no longer updated from the radio.
    for (const k of ['incidentType', 'address', 'summary', 'priority', 'status'] as const) if (form[k] !== (i[k] ?? '')) body[k] = form[k]
    if (!Object.keys(body).length || (await change(body, 'Saved'))) editing = false
  }
  async function merge() {
    const to = Number(into)
    if (!to || !confirm('Move every call and unit into the other incident? This one goes away.')) return
    if ((await ui.attempt(() => post(`/incidents/${id}/merge`, { into: to }), 'Merged')) !== undefined) router.go(`/board/${to}`)
  }
  async function move(c: Call, to: string) {
    if (to) if ((await ui.attempt(() => post(`/calls/${c.id}/incident`, { incidentId: to === 'none' ? null : Number(to) }), 'Call moved')) !== undefined) void load()
  }
  const others = $derived([...live.incidents.values()].filter((i) => i.id !== id))
</script>
<div class="inc">
  {#if !data}<div class="row"><button class="btn sm" onclick={onclose}><Icon name="back" size={16} />Board</button></div><State loading={!error} {error} retry={() => load()} />
  {:else}
    {const i = $derived(data.incident)}
    <div class="stack">
      <div class="row"><button class="btn sm" onclick={onclose}><Icon name="back" size={16} />Board</button><span class="grow"></span><span class="dim small">Incident {i.id}</span></div>
      {#if editing}
        <form class="stack edit" onsubmit={submit}>
          <label>What<input class="input" required bind:value={form.incidentType} /></label>
          <label>Where<input class="input" bind:value={form.address} /></label>
          <div class="two"><label>Priority<select class="input" bind:value={form.priority}>{#each priorityList as p (p)}<option value={p}>{priorities[p].short}, {priorities[p].name.toLowerCase()}</option>{/each}</select></label>
            <label>Status<select class="input" bind:value={form.status}>{#each Object.entries(incidentStatuses).filter(([k]) => k !== 'closed') as [k, n] (k)}<option value={k}>{n}</option>{/each}</select></label></div>
          <label>Note<textarea class="input" rows="2" bind:value={form.summary}></textarea></label>
          <p class="small dim">What you change here stays as you set it, even if the radio says otherwise later.</p>
          <div class="row"><button class="btn primary">Save</button><button type="button" class="btn" onclick={() => (editing = false)}>Cancel</button></div>
        </form>
      {:else}
        <header class="stack"><h1 class="row"><Pri p={i.priority} big />{i.incidentType}</h1><p class="addr">{i.address ?? 'No address yet'}</p>{#if i.summary}<p>{i.summary}</p>{/if}
          <p class="dim">{i.closedAt ? `Closed ${dateTime(i.closedAt)}${i.closeReason === 'quiet' ? ' after going quiet' : i.closeReason === 'manual' ? ' by hand' : ''}` : `${incidentStatuses[i.status]}, open ${timer(live.now - i.openedAt)}`}. Started {clock(i.openedAt)}.</p></header>
      {/if}
      <div class="row wrap">
        <button class="btn primary" disabled={!data.calls.some((c) => c.hasAudio)} onclick={() => player.playAll(data!.calls)}><Icon name="play" size={18} />Play it all</button>
        {#if i.placement && !i.closedAt}<a class="btn" href="/?incident={i.id}"><Icon name="map" size={18} />On the map</a>{/if}
        {#if live.admin && !editing}
          <Share incidentId={id} />
          <button class="btn" onclick={edit}><Icon name="edit" size={18} />Edit</button>
          <button class="btn" aria-pressed={i.pinned} onclick={() => change({ pinned: !i.pinned }, i.pinned ? 'Unpinned' : 'Pinned to the top')}>{i.pinned ? 'Pinned' : 'Pin'}</button>
          {#if i.closedAt}<button class="btn" onclick={() => change({ reopen: true }, 'Reopened')}>Reopen</button>{:else}<button class="btn" onclick={() => change({ close: true }, 'Closed')}>Close</button>{/if}
        {/if}
      </div>

      <section class="stack"><h2>Units</h2>
        {#if i.units.length}<div class="scrollx"><table><thead><tr><th>Unit</th><th>Sent</th><th>En route</th><th>On scene</th><th>Transport</th><th>Clear</th></tr></thead><tbody>
          {#each i.units as u (u.unitId)}<tr><td><UnitChip id={u.unitId} name={u.name} service={u.service} status={u.status} /></td>{#each [u.dispatchedAt, u.enRouteAt, u.onSceneAt, u.transportingAt, u.clearedAt] as t, n (n)}<td class="num">{t ? clock(t) : ''}</td>{/each}</tr>{/each}
        </tbody></table></div>{:else}<p class="dim">No units heard yet.</p>{/if}
      </section>

      {#if i.placement}
        <section class="stack"><h2>Where</h2><MapPick lat={i.placement.lat} lon={i.placement.lon} radiusM={i.placement.radiusM} zoom={14} height={210} /><p class="small dim">{sureness(i.placement.confidence)}, within about {distance(i.placement.radiusM)}.</p></section>
      {/if}

      <section class="stack"><h2>What happened</h2>
        <ol class="log">{#each data.events as e (e.id)}<li><time class="num">{clockSec(e.at)}</time><span>{e.text}{#if e.callId}{const c = $derived(data.calls.find((x) => x.id === e.callId))}{#if c?.hasAudio}<button class="hear tap" aria-label="Play this call" onclick={() => player.play(c)}><Icon name={player.current?.id === c.id && player.playing ? 'pause' : 'play'} size={13} /></button>{/if}{/if}</span></li>{/each}</ol>
      </section>

      <section><h2>{plural(data.calls.length, 'call')}</h2>
        {#each data.calls as c (c.id)}<CallRow call={c} href="/?call={c.id}" absolute />
          {#if live.admin}<label class="mv small dim">Doesn't belong?<select class="mini" value="" onchange={(e) => { void move(c, e.currentTarget.value); e.currentTarget.value = '' }}><option value="">Move to…</option><option value="none">No incident</option>{#each others as o (o.id)}<option value={o.id}>{o.incidentType}{o.address ? `, ${o.address}` : ''}</option>{/each}</select></label>{/if}
        {/each}
      </section>
      {#if live.admin && others.length}
        <section class="stack"><h2>Same as another one?</h2><div class="row wrap"><select class="input merge" aria-label="Incident to merge into" bind:value={into}><option value="">Choose the incident to keep</option>{#each others as o (o.id)}<option value={o.id}>{o.incidentType}{o.address ? `, ${o.address}` : ''}</option>{/each}</select><button class="btn" disabled={!into} onclick={merge}>Merge</button></div></section>
      {/if}
    </div>
  {/if}
</div>
<style>
  .inc { padding: 18px clamp(14px, 2vw, 28px) 40px; } .inc > .stack { gap: 20px; }
  header { gap: 5px; } .addr { font-size: 1.125rem; font-weight: 500; }
  .edit { padding: 14px; background: var(--panel); border: 1px solid var(--line); } .edit label { display: grid; gap: 4px; } .two { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
  .scrollx { overflow-x: auto; }
  .log { list-style: none; margin: 0; padding: 0; } .log li { display: grid; grid-template-columns: 92px 1fr; padding: 5px 0; } .log time { color: var(--ink-2); }
  .hear { border: 0; background: none; padding: 2px 8px; vertical-align: -2px; }
  .mv { display: flex; gap: 8px; justify-content: end; align-items: center; padding: 3px 0; } .mv select { min-height: 32px; background: var(--well); border: 1px solid var(--line); max-width: 220px; }
  @media (pointer: coarse) { .mv select { min-height: 44px; } }
  .merge { flex: 1; min-width: 200px; }
</style>
