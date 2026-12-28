<script lang="ts">
  import Icon from '../../components/Icon.svelte'
  import Pri from '../../components/Pri.svelte'
  import ServiceMark from '../../components/ServiceMark.svelte'
  import { api, message } from '../../lib/api'
  import { ago, distance } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import { covered, IN_SIGHT_M, likeliest, nearby, RECENT_HOURS, type Nearby } from '../../lib/near'
  import { phoneApp } from '../../lib/phoneapp'
  import { metres } from '../../lib/places'
  import type { Areas, Call } from '../../lib/types'
  let { me, open, close, found }: { me: { lat: number; lon: number; accuracy: number } | null; open: (n: Nearby) => void; close: () => void; found: (n: Nearby | null) => void } = $props()
  const app = phoneApp()
  const MOST = 15, VAGUE_M = 200, MOVED_M = 150
  let calls = $state.raw<Map<number, Call> | null>(null), areas = $state.raw<Areas | null>(null), error = $state('')
  function load() {
    error = ''
    api<{ calls: Call[] }>(`/map?hours=${RECENT_HOURS}`).then((r) => (calls = new Map(r.calls.map((c) => [c.id, c])))).catch((e) => (error = message(e)))
  }
  $effect(() => { void live.epoch; load() })
  $effect(() => { api<Areas>('/areas').then((r) => (areas = r)).catch(() => { /* then it doesn't say whether this is covered */ }) })
  $effect(() => {
    const put = (c: Call) => { if (calls) calls = new Map(calls).set(c.id, c) }
    const stop = [live.on('call_added', (e) => put(e.data)), live.on('call_updated', (e) => put(e.data)), live.on('call_removed', (e) => { if (calls) { const n = new Map(calls); n.delete(e.data.id); calls = n } })]
    return () => stop.forEach((f) => f())
  })
  const list = $derived(me && calls ? nearby(me, [...live.incidents.values()], [...calls.values()], live.now) : [])
  const top = $derived(likeliest(list, live.now)), rest = $derived(list.filter((n) => n.key !== top?.key).slice(0, MOST))
  const isInSight = $derived(!!top && top.away <= IN_SIGHT_M), isCovered = $derived(me ? covered(areas, me) : null)
  // Tells the map when there is something else to show, or the person has moved on.
  let told: { key: string | null; lat: number; lon: number } | null = null
  $effect(() => {
    if (!me || !calls || (told && told.key === (top?.key ?? null) && metres(told, me) < MOVED_M)) return
    told = { key: top?.key ?? null, lat: me.lat, lon: me.lon }
    found(top)
  })
</script>
{#snippet facts(n: Nearby)}{distance(n.away)} {n.side} of you, {n.open ? 'opened' : 'heard'} {ago(n.at, live.now)}{n.rough ? ', exact spot not known' : ''}{/snippet}

<section class="near" aria-label="Near me">
  <div class="row head"><h2 class="grow">Near me</h2><button class="btn icon sm quiet" aria-label="Close" onclick={close}><Icon name="close" size={18} /></button></div>
  {#if error}<div class="notice bad stack" role="alert"><p>{error}</p><div><button class="btn sm" onclick={load}>Try again</button></div></div>
  {:else if !me || !calls}<p class="dim" role="status">{me ? 'Looking around you…' : 'Finding where you are…'}</p>
  {:else}
    {#if isCovered === false}<p class="notice warn">You're outside the area this scanner covers, so things around you may be missing.</p>{/if}
    {#if me.accuracy > VAGUE_M}<p class="dim small">Your location is only good to about {distance(me.accuracy)} right now.</p>{/if}
    {#if top}
      <p class="lead" aria-live="polite">{isInSight ? 'This may be what you see' : 'Nothing right by you. The closest is'}</p>
      <button class="top" onclick={() => open(top)}>
        <span class="row">{#if top.priority}<Pri p={top.priority} />{:else}<ServiceMark service={top.service} />{/if}<strong class="grow">{top.title}</strong></span>
        <span>{top.place}</span><span class="away">{@render facts(top)}</span>
      </button>
      {#if rest.length}<h3>Also around</h3>
        <ul>{#each rest as n (n.key)}<li><button onclick={() => open(n)}><ServiceMark service={n.service} /><span class="grow"><strong class="ellipsis">{n.title}</strong><span class="ellipsis small">{n.place}</span><span class="dim small">{@render facts(n)}</span></span></button></li>{/each}</ul>{/if}
    {:else}<p>Nothing with a known place was heard near you in the last {RECENT_HOURS} hours.</p>{/if}
    {#if app && !app.state.near}<button class="btn" onclick={() => app.open('near')}><Icon name="bell" size={18} />Tell me by itself from now on</button>{/if}
    <p class="dim small">Follows you while this is open. Your location stays on this device. Some calls never get a place, so not everything shows here.</p>
  {/if}
</section>
<style>
  .near { display: grid; grid-template-columns: minmax(0, 1fr); gap: 10px; padding: 14px; } .head { align-items: center; }
  .lead { font-weight: 600; } h3 { margin-top: 6px; font-size: 1rem; }
  button { text-align: left; }
  .top { display: grid; grid-template-columns: minmax(0, 1fr); gap: 5px; width: 100%; padding: 14px; background: var(--raised); color: var(--ink); border: var(--bw) solid var(--line-strong); }
  .top strong { font-size: 1.25rem; line-height: 1.2; } .away { font-weight: 600; }
  .top:hover, li button:hover { border-color: var(--ink); }
  ul { list-style: none; margin: 0; padding: 0; } li { border-top: 1px solid var(--line); }
  li button { display: flex; gap: 10px; align-items: center; width: 100%; min-height: 56px; padding: 9px 2px; border: 0; background: none; color: var(--ink); } li button:hover { background: var(--raised); }
  li .grow { min-width: 0; } li .grow > * { display: block; }
</style>
