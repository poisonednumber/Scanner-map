<script lang="ts">
  import { untrack } from 'svelte'
  import CallRow from '../components/CallRow.svelte'
  import Icon from '../components/Icon.svelte'
  import Pri from '../components/Pri.svelte'
  import ServiceMark from '../components/ServiceMark.svelte'
  import State from '../components/State.svelte'
  import UnitChip from '../components/UnitChip.svelte'
  import { api, del, message, patch } from '../lib/api'
  import { ago, clock, dateTime, plural } from '../lib/format'
  import { live } from '../lib/live.svelte'
  import type { LiveMap } from '../lib/mapkit'
  import { router } from '../lib/router.svelte'
  import type { Call, Incident, Service, TrackPoint, Unit, UnitStatus } from '../lib/types'
  import { ui } from '../lib/ui.svelte'
  import { locSources, serviceList, services, unitStatuses } from '../lib/vocab'
  let { arg }: { arg?: string } = $props()
  const id = $derived(arg ? Number(arg) : null)
  let find = $state('')
  const groups: { name: string; has: UnitStatus[] }[] = [
    { name: 'On scene', has: ['on_scene'] }, { name: 'On the way', has: ['dispatched', 'en_route'] }, { name: 'Transporting', has: ['transporting', 'at_hospital'] }, { name: 'Available', has: ['available'] }, { name: 'Not known', has: ['unknown', 'out_of_service'] },
  ]
  const all = $derived([...live.units.values()].filter((u) => u.name.toLowerCase().includes(find.trim().toLowerCase())).sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true })))

  let data = $state.raw<{ unit: Unit; track: TrackPoint[]; incidents: Incident[]; calls: Call[] } | null>(null)
  let error = $state('')
  let at = $state(0)
  let running = $state(false)
  let el = $state<HTMLElement>()
  let map = $state.raw<LiveMap | null>(null)
  let naming = $state(false), name = $state(''), service = $state<Service>('other')
  async function load(want: number) {
    try { const d = await api<NonNullable<typeof data>>(`/units/${want}`); if (want !== id) return; const last = !data || at >= data.track.length - 1; data = d; error = ''; if (last) at = Math.max(0, d.track.length - 1) } catch (e) { if (want === id) error = message(e) }
  }
  $effect(() => { const want = id; void live.epoch; untrack(() => { if (data?.unit.id !== want) { data = null; error = ''; running = false; naming = false } if (want !== null) void load(want) }) })
  $effect(() => live.on('unit_updated', (e) => { if (e.data.id === id) void load(e.data.id) }))
  const hasTrack = $derived(!!data?.track.length)
  $effect(() => {
    if (!hasTrack || !el) return
    let gone = false, made: LiveMap | null = null
    const box = el
    import('../lib/mapkit').then(({ LiveMap }) => { if (gone) return; const p = untrack(() => data!.track.at(-1)!); made = new LiveMap(box, untrack(() => ui.theme), live.site?.mapStyleUrl ?? '', [p.lon, p.lat], 12, {}); map = made; made.fit(untrack(() => data!.track.map((t): [number, number] => [t.lat, t.lon])), 14) }).catch(() => {})
    return () => { gone = true; made?.destroy(); map = null }
  })
  $effect(() => map?.setTheme(ui.theme))
  $effect(() => { if (data) map?.setTrail(data.track, at) })
  $effect(() => {
    if (!running || !data) return
    const end = data.track.length - 1
    const t = setInterval(() => { if (at >= end) running = false; else at++ }, 700)
    return () => clearInterval(t)
  })
  const remove = () => { if (confirm(`Remove ${data!.unit.name}? For names that were misheard. It comes back if it's said again.`)) void ui.attempt(() => del(`/units/${id}`), 'Unit removed').then((r) => { if (r !== undefined) router.go('/units') }) }
  const saveName = async (e: SubmitEvent) => { e.preventDefault(); if ((await ui.attempt(() => patch(`/units/${id}`, { name, service }), 'Saved')) !== undefined) { naming = false; void load(id!) } }
</script>
{#if id === null}
  <div class="page">
    <header><h1>Units</h1><span class="dim grow count">{plural(all.length, 'unit')} heard lately</span><label class="find"><span class="sr">Find a unit</span><input class="input" type="search" placeholder="Find a unit" bind:value={find} /></label></header>
    {#if all.length}
      <div class="columns">
        {#each groups as g (g.name)}
          {const list = $derived(all.filter((u) => g.has.includes(u.status)))}
          <section><h2>{g.name} <span class="dim num">{list.length}</span></h2>
            <ul>{#each list as u (u.id)}
              {const inc = $derived(u.incidentId ? live.incidents.get(u.incidentId) : null)}
              <li><UnitChip id={u.id} name={u.name} service={u.service} status={u.status} />
                <span class="small">{#if inc}<a class="tap" href="/board/{inc.id}">{inc.incidentType}</a>{/if}{#if u.destLabel}<span class="dim">to {u.destLabel}</span>{/if}<span class="dim">{u.statusAt ? `since ${clock(u.statusAt)}` : u.lastHeardAt ? `heard ${ago(u.lastHeardAt, live.now)}` : ''}</span></span></li>
            {:else}<li class="dim small">None</li>{/each}</ul></section>
        {/each}
      </div>
    {:else}<State loading={!live.loaded} error={live.error} retry={() => live.refresh()} title={find ? 'No unit by that name' : 'No units yet'}>{find ? 'Try just the number.' : 'Units appear once they are named on the radio or sent on a call.'}</State>{/if}
  </div>
{:else}
  <div class="page">
    <button class="btn sm" onclick={() => router.go('/units')}><Icon name="back" size={16} />Units</button>
    {#if !data}<State loading={!error} {error} retry={() => load(id)} />
    {:else}
      {const u = $derived(data.unit)}
      {const p = $derived(data.track[at])}
      <div class="unit">
        <div class="stack">
          {#if naming}<form class="row wrap" onsubmit={saveName}><input class="input nm" aria-label="Name" required bind:value={name} /><select class="input nm" aria-label="Service" bind:value={service}>{#each serviceList as s (s)}<option value={s}>{services[s].name}</option>{/each}</select><button class="btn primary">Save</button><button type="button" class="btn" onclick={() => (naming = false)}>Cancel</button><button type="button" class="btn" onclick={remove}>Remove unit</button></form>
          {:else}<h1 class="row"><ServiceMark service={u.service} size={26} />{u.name}{#if live.admin}<button class="btn icon sm quiet" aria-label="Rename or remove" onclick={() => { name = u.name; service = u.service; naming = true }}><Icon name="edit" size={16} /></button>{/if}</h1>{/if}
          <p class="status">{unitStatuses[u.status]}{u.statusAt ? ` since ${clock(u.statusAt)}` : ''}{u.destLabel ? `, heading to ${u.destLabel}` : ''}</p>
          <p class="dim">{u.locAt ? `${u.locSource === 'gps' ? 'GPS position' : 'Last known position'} from ${ago(u.locAt, live.now)}${u.locSource && u.locSource !== 'gps' ? ` (${locSources[u.locSource] ?? u.locSource})` : ''}.` : 'It has not said where it is yet.'}{u.radioIds.length ? ` Radio ${u.radioIds.join(', ')}.` : ''}</p>
          {#if data.track.length}
            <div class="map" bind:this={el}></div>
            <div class="row"><button class="btn icon" aria-label={running ? 'Pause replay' : 'Replay where it went'} onclick={() => { if (!running && at >= data!.track.length - 1) at = 0; running = !running }}><Icon name={running ? 'pause' : 'play'} /></button>
              <input class="grow" type="range" min="0" max={data.track.length - 1} bind:value={at} aria-label="Moment" aria-valuetext={p ? `${dateTime(p.at)}, ${p.label ?? ''}` : ''} /></div>
            {#if p}<p><strong class="num">{dateTime(p.at)}</strong> {unitStatuses[p.status]}{p.label ? `, ${p.label}` : ''} <span class="dim">({p.source === 'gps' ? 'GPS' : locSources[p.source] ?? p.source})</span></p>{/if}
            <p class="small dim">Dots are places it was heard to be. The route between them isn't known.</p>
          {:else}<p class="notice">No positions yet. One is added when it reports on scene, gives its location or sends GPS.</p>{/if}
          <h2>Incidents</h2>
          <ul>{#each data.incidents as i (i.id)}<li class="row"><Pri p={i.priority} /><a class="ellipsis mini" href="/board/{i.id}">{i.incidentType}{i.address ? `, ${i.address}` : ''}</a><span class="dim small num">{dateTime(i.openedAt)}</span></li>{:else}<li class="dim">None yet.</li>{/each}</ul>
        </div>
        <section><h2>Heard on</h2>{#each data.calls as c (c.id)}<CallRow call={c} href="/?call={c.id}" />{:else}<p class="dim">No calls from its radio yet.</p>{/each}</section>
      </div>
    {/if}
  </div>
{/if}
<style>
  header { display: flex; flex-wrap: wrap; gap: 8px 14px; align-items: center; margin-bottom: 18px; } .find { width: 220px; } .count { flex: 1 0 auto; white-space: nowrap; }
  .columns { display: grid; grid-template-columns: repeat(auto-fit, minmax(230px, 1fr)); gap: 22px 28px; }
  .columns h2 { padding-bottom: 7px; border-bottom: 2px solid var(--line-strong); }
  ul { list-style: none; margin: 0; padding: 0; } li { padding: 8px 0; border-bottom: 1px solid var(--line); min-width: 0; } .columns li { display: grid; gap: 4px; justify-items: start; } .columns li .small { display: flex; flex-wrap: wrap; gap: 2px 8px; }
  .unit { display: grid; grid-template-columns: minmax(0, 1.3fr) minmax(0, 1fr); gap: 30px; margin-top: 14px; } .map { height: min(420px, 50vh); border: 1px solid var(--line-strong); position: relative; }
  .status { font-size: 1.1875rem; font-weight: 500; } .nm { width: auto; flex: 1; min-width: 140px; }
  @media (max-width: 900px) { .unit { grid-template-columns: minmax(0, 1fr); } }
</style>
