<script lang="ts">
  import { MediaQuery } from 'svelte/reactivity'
  import Clock from '../components/Clock.svelte'
  import Pace from '../components/Pace.svelte'
  import Icon from '../components/Icon.svelte'
  import ServiceMark from '../components/ServiceMark.svelte'
  import State from '../components/State.svelte'
  import UnitChip from '../components/UnitChip.svelte'
  import WallBar from '../components/WallBar.svelte'
  import WallButtons from '../components/WallButtons.svelte'
  import { ago, plural, timer } from '../lib/format'
  import { live } from '../lib/live.svelte'
  import { likelyThere } from '../lib/stage'
  import { router } from '../lib/router.svelte'
  import { BOARD_MS, wall as big, wallPhone } from '../lib/wall.svelte'
  import type { Service } from '../lib/types'
  import StageTag from '../components/StageTag.svelte'
  import { adds } from '../lib/stage'
  import { serviceList, services } from '../lib/vocab'
  import Incident from './Incident.svelte'
  import WallSettings from './map/WallSettings.svelte'
  const phone = new MediaQuery('max-width: 600px')
  let { arg }: { arg?: string } = $props()
  const id = $derived(arg ? Number(arg) : null)
  const wall = $derived(big.on)
  const slim = $derived(wall && wallPhone.current)
  const service = $derived(router.search.get('service') as Service | null)
  const list = $derived([...live.incidents.values()].filter((i) => !service || i.service === service).sort((a, b) => Number(b.pinned) - Number(a.pinned) || a.priority.localeCompare(b.priority) || b.openedAt - a.openedAt))
  // Taking turns with the map: back after a while, or at once for a new life threat.
  const NEW_MS = 20_000
  const news = $derived([...live.incidents.values()].some((i) => i.priority === 'p1' && live.now - i.openedAt < NEW_MS))
  $effect(() => {
    if (!wall || !big.prefs.board || big.tuning) return
    if (news) { big.turn('/'); return }
    const t = setTimeout(() => big.turn('/'), BOARD_MS)
    return () => clearTimeout(t)
  })
</script>
<svelte:window onkeydown={(e) => { if (e.key !== 'Escape' || !wall) return; if (big.tuning) big.tuning = false; else big.leave() }} />
<div class={['split', { wall, slim, open: id !== null }]}>
  {#if slim}<WallBar />{/if}
  <div class="page">
    <header class={{ sr: slim }}>
      <h1>{wall ? live.site?.name || 'Incidents' : 'Incident board'}</h1>
      {#if slim}<!-- the bar above has it -->{:else if wall}<Clock /><Pace calls={big.prefs.rate} signal={big.prefs.signal} over={big.prefs.over} apart={big.prefs.apart} /><span class="grow count">{live.link === 'live' ? plural(list.length, 'open incident') : 'Connection lost'}</span><span class="wallbtns"><WallButtons /></span>
      {:else}
        <span class="dim grow">{plural(list.length, 'open incident')}</span>
        <label><span class="sr">Service</span><select class="input" value={service ?? ''} onchange={(e) => router.set({ service: e.currentTarget.value })}><option value="">All services</option>{#each serviceList as s (s)}<option value={s}>{services[s].name}</option>{/each}</select></label>
        {#if phone.current}<button class="btn" onclick={() => void big.start()}><Icon name="screen" size={18} />Wall screen</button>{/if}
      {/if}
    </header>
    <div class="strips">
      {#each list as i (i.id)}
        <article class={[`strip ${i.priority}`, { sel: i.id === id }]}>
          <div class="tab"><strong>{i.priority.toUpperCase()}</strong><time class="num" title="Time open">{timer(live.now - i.openedAt)}</time></div>
          <div class="what">
            <h2><a class="tap" href="/board/{i.id}{router.search.size ? `?${router.search}` : ''}"><ServiceMark service={i.service} cat={i.category} size={wall && !phone.current ? 30 : 20} />{i.incidentType}</a></h2>
            <p class="addr">{i.address ?? 'No address yet'}</p>
            {#if adds(i)}<p class="dim note">{#if i.summaryByAi}<span class="ai" title="Written by AI from the radio calls">AI</span>{/if}{i.summary}</p>{/if}
            {#if i.sameAs && !wall}<p class="dim small">May be the same as incident {i.sameAs}</p>{/if}
          </div>
          <div class="units">{#each i.units as u (u.unitId)}<UnitChip id={u.unitId} name={u.name} service={u.service} status={u.status} likely={likelyThere(u, live.now)} tight={phone.current && !wall} />{:else}<span class="dim small">No units heard yet</span>{/each}</div>
          <div class="state"><StageTag incident={i} />{#if !slim}<span class="dim small">{i.talkgroups.join(', ')}</span>{/if}<span class="dim small">{plural(i.callCount, 'call')}, last {ago(i.updatedAt, live.now)}</span></div>
        </article>
      {:else}<State loading={!live.loaded} error={live.error} retry={() => live.refresh()} title="All quiet">Nothing is open right now. An incident opens here when a dispatcher sends units somewhere.</State>{/each}
    </div>
    {#if !wall}<p class="legend dim small">Bars beside a unit: dispatched, en route, on scene, transporting. <a href="/insights?view=earlier">Earlier incidents</a></p>{/if}
  </div>
  {#if wall && big.tuning}<WallSettings map={false} />{/if}
  {#if id !== null && !wall}<aside><Incident {id} onclose={() => router.go('/board')} /></aside>{/if}
</div>
<style>
  .split { height: 100%; display: grid; grid-template-columns: 1fr; } .split.open:not(.wall) { grid-template-columns: minmax(340px, 1fr) minmax(420px, 1.1fr); }
  aside { border-left: 1px solid var(--line); overflow: auto; background: var(--ground); }
  .page { container-type: inline-size; } .slim { grid-template-rows: auto minmax(0, 1fr); } .slim .page { padding-top: 12px; }
  header { display: flex; flex-wrap: wrap; align-items: center; gap: 10px 14px; margin-bottom: 18px; }
  header select { width: auto; } header .dim { white-space: nowrap; flex: 1 0 auto; }
  .strips { display: grid; gap: 7px; }
  /* Shaped like the paper strips dispatchers used to slide along a rack. */
  .strip { display: grid; grid-template-columns: 82px minmax(200px, 1.2fr) minmax(200px, 1.3fr) 170px; background: var(--panel); border: 1px solid var(--line); min-height: 78px; }
  .strip.sel { outline: 2px solid var(--ink); }
  .tab { display: grid; align-content: center; justify-items: center; gap: 2px; border-right: 1px solid var(--line); background: var(--raised); }
  .tab strong { font: 600 1.75rem/1 var(--font-sign); } .tab time { font-size: 0.875rem; }
  .p1 .tab { background: var(--p1); color: var(--on-p1); } .p2 .tab { background: var(--p2); color: var(--on-p2); } .p4 .tab { background: none; border-right-style: dashed; }
  .what, .state, .units { padding: 10px 14px; min-width: 0; }
  h2 a { color: inherit; text-decoration: none; display: flex; gap: 8px; align-items: center; } h2 a:hover { text-decoration: underline; }
  .addr { font-weight: 500; font-size: 1rem; } .note { font-size: 0.875rem; } .note .ai { margin: 0 6px 0 0; }
  .units { display: flex; flex-wrap: wrap; gap: 6px; align-content: center; } .state { display: grid; align-content: center; border-left: 1px solid var(--line); }
  .legend { margin-top: 18px; }
  @container (max-width: 860px) {
    .strip { grid-template-columns: 70px 1fr; } .units { grid-column: 2; padding-top: 0; } .state { grid-column: 2; border: 0; padding-top: 0; } .tab { grid-row: 1 / 4; align-content: start; padding-top: 12px; }
  }
  @container (max-width: 560px) {
    header { gap: 8px 12px; margin-bottom: 12px; } h1 { font-size: 1.375rem; } header select, header .btn { min-height: 38px; padding-block: 4px; }
    .strip { grid-template-columns: 1fr auto; border-left: 5px solid var(--line-strong); min-height: 0; padding: 8px 0; row-gap: 5px; }
    .strip.p1 { border-left-color: var(--p1); } .strip.p2 { border-left-color: var(--p2); }
    .tab { grid-row: 1; grid-column: 2; display: flex; align-items: center; gap: 6px; padding: 0 10px 0 0; border: 0; background: none; align-self: start; }
    .strip .tab { background: none; color: var(--ink-2); } .tab strong { font-size: 0.9375rem; padding: 1px 5px 2px; background: var(--raised); } .p1 .tab strong { background: var(--p1); color: var(--on-p1); } .p2 .tab strong { background: var(--p2); color: var(--on-p2); }
    .what { grid-row: 1; grid-column: 1; padding: 0 8px 0 10px; } h2 { font-size: 1.1875rem; } .addr { font-size: 0.9375rem; } .note { margin-top: 2px; font-size: 0.8125rem; line-height: 1.35; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden; }
    .units { grid-column: 1 / 3; padding: 0 10px; gap: 5px; } .state { grid-column: 1 / 3; padding: 0 10px; display: flex; flex-wrap: wrap; gap: 0 8px; font-size: 0.8125rem; align-items: baseline; }
  }
  .wallbtns { margin-left: auto; display: flex; gap: 6px; transition: opacity 0.4s; } :global([data-idle]) .wallbtns:not(:focus-within) { opacity: 0; }
  .wall { position: relative; font-size: clamp(1.0625rem, 1.25vw, 1.875rem); } .count { white-space: nowrap; }
  /* For reading from across the room. A phone keeps its own layout. */
  @container (min-width: 860.1px) {
    .wall :global(.clock time) { font-size: 2.6em; } .wall :global(.clock .day) { font-size: 1.1em; }
    .wall h1 { font-size: 1.900em; } .wall h2 { font-size: 1.800em; } .wall .addr { font-size: 1.300em; } .wall .small, .wall .note { font-size: 0.85em; }
    .wall .tab strong { font-size: 2.600em; } .wall .tab time { font-size: 1.150em; } .wall .strip { grid-template-columns: 7em minmax(200px, 1.3fr) minmax(200px, 1.200fr) 13em; }
    .wall .units :global(.chip) { font-size: 1.05em; min-height: 1.9em; }
  }
  @media (max-width: 1080px) { .split.open:not(.wall) { grid-template-columns: 1fr; } .split.open:not(.wall) > .page { display: none; } aside { border: 0; } }
</style>
