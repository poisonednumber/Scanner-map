<script lang="ts">
  import Icon from '../../components/Icon.svelte'
  import Pri from '../../components/Pri.svelte'
  import UnitChip from '../../components/UnitChip.svelte'
  import { api } from '../../lib/api'
  import { clock, timer } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import { likelyThere } from '../../lib/stage'
  import { player } from '../../lib/player.svelte'
  import type { Call, Incident, IncidentEvent } from '../../lib/types'
  import StageTag from '../../components/StageTag.svelte'
  let { incident, close, calls = $bindable([]) }: { incident: Incident; close: () => void; calls?: Call[] } = $props()
  let events = $state.raw<IncidentEvent[]>([])
  const id = $derived(incident.id), stamp = $derived(incident.updatedAt)
  $effect(() => {
    const want = id
    void stamp
    let gone = false
    const t = setTimeout(() => api<{ events: IncidentEvent[]; calls: Call[] }>(`/incidents/${want}`).then((d) => { if (!gone) { events = d.events; calls = d.calls } }).catch(() => {}), 150)
    return () => { gone = true; clearTimeout(t) }
  })
</script>
<div class="focus stack">
  <div class="row"><Pri p={incident.priority} /><h2 class="grow">{incident.incidentType}</h2><button class="btn icon sm quiet" aria-label="Close" onclick={close}><Icon name="close" size={18} /></button></div>
  <p class="addr">{incident.address ?? 'No address yet'}</p><p class="row wrap"><StageTag {incident} /><span class="dim small">open {timer(live.now - incident.openedAt)}</span></p>
  <div class="row wrap">{#each incident.units as u (u.unitId)}<UnitChip id={u.unitId} name={u.name} service={u.service} status={u.status} likely={likelyThere(u, live.now)} />{/each}</div>
  <ol>{#each events.slice(-5) as e (e.id)}<li><time class="num dim">{clock(e.at)}</time><span>{e.text}</span></li>{/each}</ol>
  <div class="row wrap"><button class="btn sm" disabled={!calls.some((c) => c.hasAudio)} onclick={() => player.playAll(calls)}><Icon name="play" size={16} />Play it all</button><a class="btn sm" href="/board/{incident.id}">Open the incident</a></div>
</div>
<style>.focus { padding: 14px; background: var(--raised); border-bottom: 2px solid var(--line-strong); gap: 7px; } .addr { font-weight: 500; } ol { list-style: none; margin: 0; padding: 0; font-size: 0.875rem; } li { display: grid; grid-template-columns: 74px 1fr; padding: 2px 0; }</style>
