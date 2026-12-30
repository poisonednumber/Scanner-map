<script lang="ts">
  import { untrack } from 'svelte'
  import CallRow from '../components/CallRow.svelte'
  import Icon from '../components/Icon.svelte'
  import MapPick from '../components/MapPick.svelte'
  import PlaceFind from '../components/PlaceFind.svelte'
  import PlateLinks from '../components/PlateLinks.svelte'
  import Pri from '../components/Pri.svelte'
  import Stage from '../components/Stage.svelte'
  import Share from '../components/Share.svelte'
  import State from '../components/State.svelte'
  import UnitChip from '../components/UnitChip.svelte'
  import { api, message, post } from '../lib/api'
  import { clock, clockSec, dateTime, distance, plural, sureness } from '../lib/format'
  import { adds, likelyThere } from '../lib/stage'
  import { live } from '../lib/live.svelte'
  import { player } from '../lib/player.svelte'
  import { router } from '../lib/router.svelte'
  import type { Call, Incident, IncidentEvent, IncidentStatus, IncidentUnit, Priority, UnitStatus } from '../lib/types'
  import { ui } from '../lib/ui.svelte'
  import { incidentStatuses, priorities, priorityList, unitStatuses } from '../lib/vocab'
  let { id, onclose }: { id: number; onclose: () => void } = $props()
  let data = $state.raw<{ incident: Incident; events: IncidentEvent[]; calls: Call[] } | null>(null)
  let error = $state('')
  let editing = $state(false)
  let form = $state({ incidentType: '', address: '', summary: '', priority: 'p3' as Priority, status: 'pending' as IncidentStatus })
  /** Where the pin was put while editing. */
  let spot = $state<{ lat: number; lon: number } | null>(null)
  let into = $state('')
  let crewing = $state(false), added = $state('')
  /** The form as it was opened: what the radio reports meanwhile is no change made by hand. */
  let before = { incidentType: '', address: '', summary: '', priority: 'p3' as Priority, status: 'pending' as IncidentStatus }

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
  function edit() { const i = data!.incident; form = { incidentType: i.incidentType, address: i.address ?? '', summary: i.summary ?? '', priority: i.priority, status: i.status === 'closed' ? 'dispatched' : i.status }; before = { ...form }; spot = null; editing = true }
  async function submit(e: SubmitEvent) {
    e.preventDefault()
    const body: Record<string, unknown> = {}
    // Send only what changed: a field set by hand is no longer updated from the radio.
    for (const k of ['incidentType', 'address', 'summary', 'priority', 'status'] as const) if (form[k] !== before[k]) body[k] = form[k]
    if (spot) Object.assign(body, spot, { address: form.address })
    if (!Object.keys(body).length) { editing = false; return }
    const saved = await ui.attempt(() => post<Incident>(`/incidents/${id}`, body), 'Saved')
    if (saved === undefined) return
    void load()
    // The server looks a typed address up. When the map doesn't have it, only a person can say where it is.
    const isLost = !!form.address.trim() && 'address' in body && saved.placement?.label !== form.address.trim()
    if (isLost) { before = { ...form }; ui.toast("The map doesn't know that address, so the pin didn't move. Tap the right spot, then Save.", 'bad') } else editing = false
  }
  const crew = async (body: Record<string, unknown>, done: string) => { const r = await ui.attempt(() => post(`/incidents/${id}/units`, body), done); if (r !== undefined) void load(); return r !== undefined }
  function setUnit(u: IncidentUnit, to: string) {
    if (to === 'remove') { if (confirm(`Take ${u.name} off this incident, as if it was never here?`)) void crew({ unitId: u.unitId, remove: true }, `${u.name} removed`) }
    else if (to) void crew({ unitId: u.unitId, status: to }, `${u.name}: ${to === 'available' ? 'clear' : unitStatuses[to as UnitStatus].toLowerCase()}`)
  }
  async function addUnit(e: SubmitEvent) {
    e.preventDefault()
    const name = added.trim(), known = [...live.units.values()].find((u) => u.name.toLowerCase() === name.toLowerCase())
    if (name && (await crew(known ? { unitId: known.id } : { name }, `${known?.name ?? name} added`))) added = ''
  }
  async function merge() {
    const to = Number(into)
    if (!to || !confirm('Move every call and unit into the other incident? This one goes away.')) return
    if ((await ui.attempt(() => post(`/incidents/${id}/merge`, { into: to }), 'Merged')) !== undefined) router.go(`/board/${to}`)
  }
  /** The one opened first stays. */
  async function join(other: number) {
    const [to, from] = [Math.min(id, other), Math.max(id, other)]
    if (!confirm(`Move every call and unit into incident ${to}? Incident ${from} goes away.`)) return
    if ((await ui.attempt(() => post(`/incidents/${from}/merge`, { into: to }), 'Merged')) === undefined) return
    if (to === id) void load(); else router.go(`/board/${to}`)
  }
  async function move(c: Call, to: string) {
    if (to) if ((await ui.attempt(() => post(`/calls/${c.id}/incident`, { incidentId: to === 'none' ? null : Number(to) }), 'Call moved')) !== undefined) void load()
  }
  const crewSteps: UnitStatus[] = ['dispatched', 'en_route', 'on_scene', 'transporting', 'at_hospital', 'available']
  /** Only the times somebody gave: five columns, mostly empty, don't fit a phone. */
  const times = $derived(([['Sent', 'dispatchedAt'], ['En route', 'enRouteAt'], ['On scene', 'onSceneAt'], ['To hospital', 'transportingAt'], ['Clear', 'clearedAt']] as const).filter(([, k], n) => n === 0 || data?.incident.units.some((u) => u[k])))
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
          <div class="stack where"><span>Where</span><PlaceFind bind:label={form.address} found={(p) => (spot = { lat: p.lat, lon: p.lon })} />
            <MapPick lat={spot?.lat ?? i.placement?.lat ?? null} lon={spot?.lon ?? i.placement?.lon ?? null} zoom={15} height={210} pick={(lat, lon) => (spot = { lat, lon })} /><p class="small dim">Tap the map or drag the pin to the right spot. Its calls move along.</p></div>
          <div class="two"><label>Priority<select class="input" bind:value={form.priority}>{#each priorityList as p (p)}<option value={p}>{priorities[p].short}, {priorities[p].name.toLowerCase()}</option>{/each}</select></label>
            <label>Status<select class="input" bind:value={form.status}>{#each Object.entries(incidentStatuses).filter(([k]) => k !== 'closed') as [k, n] (k)}<option value={k}>{n}</option>{/each}</select></label></div>
          <label>Note<textarea class="input" rows="2" bind:value={form.summary}></textarea></label>
          <p class="small dim">What you change here stays as you set it, even if the radio says otherwise later.</p>
          <div class="row"><button class="btn primary">Save</button><button type="button" class="btn" onclick={() => (editing = false)}>Cancel</button></div>
        </form>
      {:else}
        <header class="stack"><h1 class="row"><Pri p={i.priority} big />{i.incidentType}</h1><p class="addr">{i.address ?? 'No address yet'}</p>{#if adds(i)}<p>{i.summary}{#if i.summaryByAi} <span class="ai" title="Written by AI from the radio calls. It can be wrong.">AI</span>{/if}</p>{/if}
          {#if i.closedAt}<p class="dim">{`Closed ${dateTime(i.closedAt)}${i.closeReason === 'quiet' ? ' after going quiet' : i.closeReason === 'manual' ? ' by hand' : ''}`}. Started {clock(i.openedAt)}.</p>{/if}</header>
        {#if !i.closedAt}<Stage incident={i} events={data.events} calls={data.calls} />{/if}
        {#if i.sameAs}{const other = $derived(live.incidents.get(i.sameAs))}
          <div class="twice stack"><p>AI thinks this is the same event as <a href="/board/{i.sameAs}">{other ? `${other.incidentType}${other.address ? `, ${other.address}` : ''}` : `incident ${i.sameAs}`}</a>.</p>
            {#if live.admin}<div class="row"><button class="btn sm" onclick={() => void join(i.sameAs!)}>Merge them</button><button class="btn sm" onclick={() => void change({ notSame: i.sameAs }, 'Kept apart')}>Not the same</button></div>{/if}</div>{/if}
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

      <PlateLinks calls={data.calls} incidentId={id} />

      <section class="stack"><div class="row"><h2 class="grow">Units</h2>{#if live.admin}<button class="btn sm" aria-pressed={crewing} onclick={() => (crewing = !crewing)}>{crewing ? 'Done' : 'Change units'}</button>{/if}</div>
        {#if crewing}<form class="row" onsubmit={addUnit}><label class="grow"><span class="sr">Unit to add</span><input class="input" list="units-known" placeholder="Add a unit, such as Engine 5" autocomplete="off" maxlength="40" bind:value={added} /></label><button class="btn" disabled={!added.trim()}>Add</button>
          <datalist id="units-known">{#each [...live.units.values()].filter((u) => !i.units.some((x) => x.unitId === u.id)) as u (u.id)}<option value={u.name}></option>{/each}</datalist></form>{/if}
        {#if i.units.length}<div class="scrollx"><table><thead><tr><th>Unit</th>{#if crewing}<th>Set to</th>{/if}{#each times as [name] (name)}<th>{name}</th>{/each}</tr></thead><tbody>
          {#each i.units as u (u.unitId)}<tr><td><UnitChip id={u.unitId} name={u.name} service={u.service} status={u.status} likely={likelyThere(u, live.now)} /></td>{#if crewing}<td><select class="mini" aria-label="What {u.name} is doing" value="" onchange={(e) => { setUnit(u, e.currentTarget.value); e.currentTarget.value = '' }}><option value="">Change…</option>{#each crewSteps as s (s)}<option value={s}>{s === 'available' ? 'Clear' : unitStatuses[s]}</option>{/each}<option value="remove">Remove from here</option></select></td>{/if}{#each times as [name, k] (name)}<td class="num when">{u[k] ? clock(u[k]) : ''}</td>{/each}</tr>{/each}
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
  .twice { gap: 8px; padding: 10px 12px; border: 1px solid var(--line); border-left: 3px solid var(--action); background: var(--panel); }
  .inc { padding: 18px clamp(14px, 2vw, 28px) 40px; } .inc > .stack { gap: 20px; }
  header { gap: 5px; } .addr { font-size: 1.125rem; font-weight: 500; }
  .edit { padding: 14px; background: var(--panel); border: 1px solid var(--line); } .edit label { display: grid; gap: 4px; } .two { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
  .scrollx { overflow-x: auto; } .when { white-space: nowrap; }
  .log { list-style: none; margin: 0; padding: 0; } .log li { display: grid; grid-template-columns: 92px 1fr; padding: 5px 0; } .log time { color: var(--ink-2); }
  .hear { border: 0; background: none; padding: 2px 8px; vertical-align: -2px; }
  .mv { display: flex; gap: 8px; justify-content: end; align-items: center; padding: 3px 0; } .mv select { min-height: 32px; background: var(--well); border: 1px solid var(--line); max-width: 220px; }
  td .mini { min-height: 32px; background: var(--well); border: 1px solid var(--line); }
  @media (pointer: coarse) { .mv select, td .mini { min-height: 44px; } }
  .merge { flex: 1; min-width: 200px; }
</style>
