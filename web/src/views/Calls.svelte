<script lang="ts">
  import { untrack } from 'svelte'
  import CallDetail from '../components/CallDetail.svelte'
  import CallRow from '../components/CallRow.svelte'
  import ChannelKeys from '../components/ChannelKeys.svelte'
  import Icon from '../components/Icon.svelte'
  import Speaker from '../components/Speaker.svelte'
  import State from '../components/State.svelte'
  import { api, message, patch, query } from '../lib/api'
  import { day, fromPicker, nextDay, plural } from '../lib/format'
  import { live } from '../lib/live.svelte'
  import { speaker } from '../lib/names.svelte'
  import { player } from '../lib/player.svelte'
  import { router } from '../lib/router.svelte'
  import type { Call, Talkgroup } from '../lib/types'
  import { ui } from '../lib/ui.svelte'
  import { categories, priorities, priorityList, roles, serviceList, services } from '../lib/vocab'
  const KEYS = ['q', 'service', 'category', 'priority', 'mapped', 'starred', 'radio', 'tg', 'system', 'unit', 'day'] as const
  let calls = $state.raw<Call[]>([])
  let more = $state(false), busy = $state(false), error = $state(''), fresh = $state(0)
  let tgs = $state.raw<Talkgroup[]>([])
  let text = $state(router.search.get('q') ?? '')
  let show = $state(false)
  const key = $derived(KEYS.map((k) => `${k}=${router.search.get(k) ?? ''}`).join('&'))
  const active = $derived(KEYS.filter((k) => k !== 'q' && router.search.get(k)).length)
  const open = $derived(router.num('call'))
  const tg = $derived.by(() => { const [s, t] = (router.search.get('tg') ?? '').split(':').map(Number); return tgs.find((x) => x.systemId === s && x.tgid === t) })
  const radio = $derived(router.search.get('radio'))
  // The heading for one radio uses whatever its calls say it's called.
  const heard = $derived.by(() => { for (const c of radio ? calls : []) { const s = c.sources.find((x) => x.radioId === Number(radio)); if (s) return { who: speaker(s, c.systemId), systemId: c.systemId } } return null })
  /** Plays what is listed from the oldest up, then keeps going with what came after it. */
  function playList() {
    let last = calls[0]?.startedAt ?? 0
    const played = new Set(calls.map((c) => c.id))
    const only = KEYS.filter((k) => k !== 'day').map((k) => [k, router.search.get(k)] as const)
    player.playAll(calls, async () => { const r = await api<{ calls: Call[] }>(`/calls${query({ ...Object.fromEntries(only), after: last, limit: 200 })}`); last = r.calls[0]?.startedAt ?? last; const more = r.calls.filter((c) => c.hasAudio && !played.has(c.id)); more.forEach((c) => played.add(c.id)); return more })
  }
  const formats: [string, string][] = [['csv', 'Spreadsheet (CSV)'], ['txt', 'Text'], ['json', 'JSON'], ['geojson', 'Map file (GeoJSON)']]
  function filter(extra: Record<string, number | null> = {}) {
    const q = router.search, d = q.get('day')
    const from = d ? fromPicker(`${d}T00:00`) : null, to = d ? fromPicker(`${nextDay(d)}T00:00`) : null
    return query({ ...Object.fromEntries(KEYS.filter((k) => k !== 'day').map((k) => [k, q.get(k)])), after: from, before: to, limit: 60, ...Object.fromEntries(Object.entries(extra).filter(([, v]) => v !== null)) })
  }
  const file = (format: string) => { const q = new URLSearchParams(filter()); q.delete('limit'); q.set('format', format); return `/api/export?${q}` }
  let run = 0
  async function load(add = false) {
    const mine = ++run
    busy = true
    try {
      const r = await api<{ calls: Call[]; more: boolean }>(`/calls${filter(add ? { before: calls.at(-1)?.startedAt ?? null } : {})}`)
      if (mine !== run) return
      calls = add ? [...calls, ...r.calls.filter((c) => !calls.some((x) => x.id === c.id))] : r.calls
      more = r.more; error = ''; if (!add) fresh = 0
    } catch (e) { if (mine === run) error = message(e) }
    if (mine === run) busy = false
  }
  $effect(() => { void key; void live.epoch; untrack(() => void load()) })
  $effect(() => { const stop = [live.on('call_added', () => fresh++), live.on('call_updated', (e) => { const i = calls.findIndex((c) => c.id === e.data.id); if (i >= 0) calls = calls.with(i, e.data) }), live.on('call_removed', (e) => (calls = calls.filter((c) => c.id !== e.data.id)))]; return () => stop.forEach((f) => f()) })
  const loadTgs = () => api<{ talkgroups: Talkgroup[] }>('/talkgroups').then((r) => (tgs = r.talkgroups)).catch(() => {})
  void loadTgs()
  let wait: ReturnType<typeof setTimeout>
  const type = () => { clearTimeout(wait); wait = setTimeout(() => router.set({ q: text.trim() }), 250) }
  const to = (id: number | null) => { router.set({ call: id }); if (id) requestAnimationFrame(() => document.querySelector('.list .selected')?.scrollIntoView({ block: 'nearest' })) }
  function keys(e: KeyboardEvent) {
    if ((e.target as Element).closest('input, textarea, select, dialog') || e.ctrlKey || e.metaKey) return
    const step = { j: 1, k: -1 }[e.key]
    if (step && calls.length) to(calls[Math.max(0, Math.min(calls.length - 1, calls.findIndex((c) => c.id === open) + step))]!.id)
    if (e.key === 'Escape' && open) to(null)
    if (e.key === 'Enter' && open && !(e.target as Element).closest('a, button')) { const c = calls.find((x) => x.id === open); if (c) player.play(c) }
  }
  const link = (id: number) => { const q = new URLSearchParams(router.search); q.set('call', String(id)); return `/calls?${q}` }
  const clear = () => { text = ''; router.go('/calls') }
  const setTg = async (set: Partial<Talkgroup>) => { if ((await ui.attempt(() => patch('/talkgroups', { items: [{ systemId: tg!.systemId, tgid: tg!.tgid }], set }), 'Saved')) !== undefined) void loadTgs() }
</script>
<svelte:window onkeydown={keys} />
<div class={['split', { open: !!open }]}>
  <div class="page list">
    <header class="stack">
      {#if tg}<div class="row wrap"><h1>{tg.label}</h1><span class="dim">{tg.name}</span></div>
        <p class="dim">{services[tg.service].name}, {roles[tg.role].toLowerCase()}. Talkgroup {tg.tgid}. {plural(tg.calls24h, 'call')} in the last day.</p>
        <ChannelKeys systemId={tg.systemId} tgid={tg.tgid} label={tg.label} />
        <div class="row wrap">
          {#if live.admin}<label class="row small"><input type="checkbox" checked={tg.transcribe} onchange={(e) => setTg({ transcribe: e.currentTarget.checked })} />Write down</label><label class="row small"><input type="checkbox" checked={tg.map} onchange={(e) => setTg({ map: e.currentTarget.checked })} />Put on the map</label><label class="row small"><input type="checkbox" checked={tg.cad} onchange={(e) => setTg({ cad: e.currentTarget.checked })} />Open incidents</label>{/if}</div>
      {:else}<h1>{#if radio}{#if heard}<Speaker who={heard.who} systemId={heard.systemId} edit />{:else}Radio {radio}{/if}{:else}Calls{/if}</h1>{/if}
      <div class="row"><label class="grow"><span class="sr">Search</span><input class="input" type="search" placeholder="Words said, or an address" bind:value={text} oninput={type} /></label><button class="btn" aria-expanded={show} onclick={() => (show = !show)}><Icon name="filter" size={18} />Filter{active ? ` (${active})` : ''}</button></div>
      {#if live.session?.user && !tg && !radio}<p class="small"><a href="/plates">Look up a license plate</a></p>{/if}
      {#if show || active}
        <div class="filters">
          {#snippet pick(k: string, label: string, all: string, options: [string, string][])}<label>{label}<select class="input" value={router.search.get(k) ?? ''} onchange={(e) => router.set({ [k]: e.currentTarget.value })}><option value="">{all}</option>{#each options as [v, n] (v)}<option value={v}>{n}</option>{/each}</select></label>{/snippet}
          {@render pick('service', 'Service', 'Any', serviceList.map((s) => [s, services[s].name]))}
          {@render pick('category', 'Kind', 'Any', Object.entries(categories).map(([k, c]) => [k, c.name]))}
          {@render pick('priority', 'Priority', 'Any', priorityList.map((p) => [p, `${priorities[p].short}, ${priorities[p].name.toLowerCase()}`]))}
          {@render pick('tg', 'Talkgroup', 'All', tgs.map((t) => [`${t.systemId}:${t.tgid}`, t.label]))}
          <label>Day<input class="input" type="date" value={router.search.get('day') ?? ''} onchange={(e) => router.set({ day: e.currentTarget.value })} /></label>
          <label class="row"><input type="checkbox" checked={!!router.search.get('mapped')} onchange={(e) => router.set({ mapped: e.currentTarget.checked ? 1 : null })} />On the map</label>
          <label class="row"><input type="checkbox" checked={!!router.search.get('starred')} onchange={(e) => router.set({ starred: e.currentTarget.checked ? 1 : null })} />Starred</label>
          <button class="btn sm" onclick={clear}>Clear filters</button>
        </div>
      {/if}
      <div class="row wrap"><button class="btn sm" disabled={!calls.some((c) => c.hasAudio)} onclick={playList}><Icon name="play" size={16} />Play these</button>
        <details class="save"><summary class="btn sm"><Icon name="download" size={16} />Save the list</summary><div class="menu">{#each formats as [f, n] (f)}<a href={file(f)} download>{n}</a>{/each}</div></details></div>
      {#if fresh && !busy && !router.search.get('day')}<button class="btn sm" onclick={() => load()}>{plural(fresh, 'new call')} since you looked. Refresh</button>{/if}
    </header>
    {#if error}<State {error} retry={() => load()} />{/if}
    {#each calls as c, i (c.id)}
      {#if i === 0 || day(c.startedAt) !== day(calls[i - 1]!.startedAt)}<h2 class="day">{day(c.startedAt)}</h2>{/if}
      <CallRow call={c} href={link(c.id)} selected={c.id === open} absolute />
    {:else}{#if !error}<State loading={busy} title="Nothing found">{active || text ? 'Try fewer filters or different words.' : 'Calls show up here as they are received.'}</State>{/if}{/each}
    {#if more}<div class="more"><button class="btn" disabled={busy} onclick={() => load(true)}>{busy ? 'Loading…' : 'Show older calls'}</button></div>{/if}
  </div>
  {#if open}<aside><CallDetail id={open} onclose={() => to(null)} onmove={(c) => router.go(`/?call=${c.id}&move=1`)} /></aside>{/if}
</div>
<style>
  .split { height: 100%; display: grid; grid-template-columns: minmax(0, 1fr); } .split.open { grid-template-columns: minmax(0, 1fr) minmax(360px, 460px); }
  .list > :global(*) { max-width: 900px; } header { margin-bottom: 12px; }
  aside { border-left: 1px solid var(--line); overflow: auto; padding: 18px; }
  .filters { display: grid; grid-template-columns: repeat(auto-fill, minmax(140px, 1fr)); gap: 10px; align-items: end; padding: 12px; background: var(--panel); border: 1px solid var(--line); } .filters label:not(.row) { display: grid; gap: 3px; font-size: 0.8438rem; } .filters .row { min-height: 38px; }
  .day { position: sticky; top: -23px; z-index: 1; padding: 10px 0 7px; background: var(--ground); border-bottom: 1px solid var(--line-strong); }
  .save { position: relative; } summary { list-style: none; } .menu { position: absolute; z-index: 5; top: calc(100% + 4px); left: 0; display: grid; min-width: 210px; background: var(--panel); border: var(--bw) solid var(--line-strong); box-shadow: var(--shadow); } .menu a { display: flex; align-items: center; min-height: 44px; padding: 0 14px; color: var(--ink); text-decoration: none; } .menu a:hover { background: var(--raised); }
  .more { padding: 18px 0; }
  @media (max-width: 1000px) { .split.open { grid-template-columns: 1fr; } .split.open .list { display: none; } aside { border: 0; } }
</style>
