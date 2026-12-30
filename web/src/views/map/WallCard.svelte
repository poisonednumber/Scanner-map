<script lang="ts">
  import Icon from '../../components/Icon.svelte'
  import Pri from '../../components/Pri.svelte'
  import ServiceMark from '../../components/ServiceMark.svelte'
  import Speaker from '../../components/Speaker.svelte'
  import { api } from '../../lib/api'
  import { turns, words } from '../../lib/call'
  import type { Shot } from '../../lib/director'
  import { ago, clock, distance, timer } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import { metres, type Place } from '../../lib/places'
  import type { Call, Incident } from '../../lib/types'
  import StageTag from '../../components/StageTag.svelte'
  import { adds, likelyThere } from '../../lib/stage'
  import { LIKELY, services, unitStatuses } from '../../lib/vocab'
  import Said from '../../components/Said.svelte'
  // Everything known about what the wall screen's camera shows, kept current while it is on screen.
  let { shot, calls: known, places = [] }: { shot: Shot; calls: Map<number, Call>; places?: Place[] } = $props()
  const NEAR_MS = 5 * 60_000, COMING_MS = 90_000, LINES = 7, UNITS = 10
  const id = $derived(Number(shot.key.slice(1)))
  const call = $derived(shot.key[0] === 'c' ? (live.recent.find((c) => c.id === id) ?? known.get(id) ?? null) : null)
  // A single call can turn into an incident while it is shown. A closed one stays as it was last seen.
  let last = $state.raw<Incident | null>(null)
  const incidentId = $derived(shot.key[0] === 'i' ? id : (call?.incidentId ?? null))
  const now = $derived(incidentId === null ? undefined : live.incidents.get(incidentId))
  $effect(() => { if (now) last = now })
  const incident = $derived(now ?? (last?.id === incidentId ? last : null))
  let stored = $state.raw<Call[]>([])
  const stamp = $derived(now?.updatedAt)
  $effect(() => {
    const want = incidentId
    void stamp
    if (want === null) { stored = []; return }
    let gone = false
    const t = setTimeout(() => api<{ calls: Call[] }>(`/incidents/${want}`).then((d) => { if (!gone) stored = d.calls }).catch(() => { /* what came in live still shows */ }), 150)
    return () => { gone = true; clearTimeout(t) }
  })
  const calls = $derived.by(() => {
    const all = new Map<number, Call>()
    if (incidentId !== null) for (const c of stored) if (c.incidentId === incidentId) all.set(c.id, c)
    for (const c of live.recent) if (incidentId !== null ? c.incidentId === incidentId : call && c.systemId === call.systemId && c.tgid === call.tgid && Math.abs(c.startedAt - call.startedAt) < NEAR_MS && c.startedAt >= call.startedAt) all.set(c.id, c)
    if (call) all.set(call.id, call)
    return [...all.values()].sort((a, b) => a.startedAt - b.startedAt)
  })
  // Heard on one of its channels and not written down yet, so it isn't known where it belongs.
  const coming = $derived(live.recent.filter((c) => (c.status === 'received' || c.status === 'transcribing' || c.status === 'analyzing') && live.now - c.startedAt < COMING_MS && !calls.some((x) => x.id === c.id) && (incident ? incident.talkgroups.includes(c.tgLabel) : c.tgid === call?.tgid && c.systemId === call.systemId)))
  const lines = $derived(calls.flatMap((c) => { const t = turns(c); return t.length ? t.map((turn, n) => ({ key: `${c.id}-${n}`, at: c.startedAt + turn.startMs, who: turn.who, text: turn.text })) : [{ key: `${c.id}`, at: c.startedAt, who: null, text: words(c) }] }).slice(-LINES))
  const units = $derived(incident ? [...incident.units].sort((a, b) => Number(!!a.clearedAt) - Number(!!b.clearedAt)) : [])
  const service = $derived(incident?.service ?? call?.service ?? 'other'), priority = $derived(incident?.priority ?? call?.priority ?? null)
  const channels = $derived(incident ? incident.talkgroups.join(', ') : (call?.tgLabel ?? ''))
  // How close it comes to a place an alert watches.
  const close = $derived(places.map((p) => ({ ...p, away: metres(p, shot) })).filter((p) => p.away <= p.radiusM * 2).toSorted((a, b) => a.away - b.away)[0])
  let box = $state<HTMLElement>()
  $effect(() => { void lines; void coming.length; box?.scrollTo({ top: box.scrollHeight }) })
</script>
<section class={['card', priority]} aria-label="What the camera shows">
  <header>
    <div class="top">{#if priority}<Pri p={priority} />{/if}<ServiceMark {service} cat={incident?.category ?? call?.category ?? null} size={26} /><span class="grow">{services[service].name}</span>
      {#if incident}<time class="num" title="Time open">{incident.closedAt || !now ? 'Closed' : timer(live.now - incident.openedAt)}</time>{:else if call}<time class="num">{ago(call.startedAt, live.now)}</time>{/if}</div>
    <h2>{incident?.incidentType ?? shot.title}</h2>
    <p class="where">{incident?.address ?? shot.sub}</p>
    {#if close}<p class="close"><i style:background={close.colour}></i>{distance(close.away)} from {close.name}</p>{/if}
    <p class="dim">{#if incident}<StageTag {incident} /> · started {clock(incident.openedAt)}{:else if call}Heard at {clock(call.startedAt)}{/if}{channels ? ` · ${channels}` : ''}</p>
  </header>
  {#if units.length}
    <ul class="units" aria-label="Units">{#each units.slice(0, UNITS) as u (u.unitId)}<li class={[u.status, { gone: u.clearedAt }]}><strong>{u.name}</strong><span>{u.clearedAt ? 'Cleared' : likelyThere(u, live.now) ? LIKELY : unitStatuses[u.status]}</span></li>{/each}{#if units.length > UNITS}<li><span>+{units.length - UNITS} more</span></li>{/if}</ul>
  {/if}
  {#if incident ? adds(incident) : call?.summary}<p class="sum">{#if incident?.summaryByAi}<span class="ai" title="Written by AI from the radio calls">AI</span>{/if}{incident?.summary ?? call?.summary}</p>{/if}
  <div class="talk" bind:this={box}>
    {#each lines as l (l.key)}<p><time class="num dim">{clock(l.at)}</time><span>{#if l.who}<b class="who"><Speaker who={l.who} /></b>{/if}<Said text={l.text} /></span></p>{/each}
    {#each coming as c (c.id)}<p class="coming"><Icon name="listen" size={18} /><span><b>{c.tgLabel}</b> New radio traffic. <Said text={words(c)} /></span></p>{/each}
  </div>
</section>
<style>
  .card { position: absolute; z-index: 3; top: 62px; right: 10px; bottom: 44px; width: var(--wall-card); display: flex; flex-direction: column; gap: 14px; padding: 18px 20px; background: var(--panel); border: 1px solid var(--line-strong); border-top: 8px solid var(--line-strong); box-shadow: var(--shadow); font-size: clamp(1rem, 1.15vw, 1.375rem); line-height: 1.35; height: fit-content; max-height: calc(100% - 106px); }
  .p1 { border-top-color: var(--p1); } .p2 { border-top-color: var(--p2); }
  p { margin: 0; } header { display: grid; gap: 4px; } .top { display: flex; align-items: center; gap: 10px; } .top time { font-size: 1.25em; font-weight: 600; }
  h2 { font: 600 clamp(1.625rem, 2.5vw, 3rem)/1.05 var(--font-sign); } .where { font-size: 1.2em; font-weight: 500; }
  .close { display: flex; align-items: center; gap: 8px; font-weight: 600; } .close i { width: 0.7em; height: 0.7em; border-radius: 50%; }
  .units { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(9.5em, 1fr)); gap: 6px; } .units li { display: grid; padding: 5px 9px; background: var(--raised); border-left: 4px solid var(--line-strong); } .units span { font-size: 0.82em; color: var(--ink-2); } .units .on_scene { border-left-color: var(--p1); } .units .en_route { border-left-color: var(--p2); } .units .gone { opacity: 0.55; }
  .sum { padding-left: 12px; border-left: 3px solid var(--line-strong); } .sum .ai { margin: 0 6px 0 0; }
  .talk { min-height: 0; overflow: hidden auto; scrollbar-width: none; display: grid; gap: 8px; padding-top: 12px; border-top: 1px solid var(--line); } .talk p { display: grid; grid-template-columns: 4.6em 1fr; gap: 8px; overflow-wrap: anywhere; } .talk time { font-size: 0.85em; padding-top: 0.15em; } .talk p:last-child { font-weight: 500; }
  .who { margin-right: 0.45em; }
  .talk .coming { grid-template-columns: 18px 1fr; align-items: start; animation: pulse 1.4s ease-in-out infinite alternate; } @keyframes pulse { from { opacity: 0.55; } to { opacity: 1; } }
  @media (max-width: 760px) { .card { top: auto; left: 10px; bottom: 34px; width: auto; max-height: 52%; padding: 12px 14px; gap: 9px; } .units { display: flex; flex-wrap: wrap; } .units li { padding: 2px 8px; } .units span { display: none; } .sum { padding-left: 8px; font-size: 0.8125rem; line-height: 1.35; flex: none; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden; } .talk { min-height: 5.5em; } .talk p { grid-template-columns: 1fr; gap: 0; } .talk time { display: none; } }
  @media (prefers-reduced-motion: reduce) { .talk .coming { animation: none; } }
</style>
