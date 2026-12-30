<script lang="ts">
  import { api } from '../lib/api'
  import { dateTime } from '../lib/format'
  import { live } from '../lib/live.svelte'
  import { bare, plates, written, type HeardPlate } from '../lib/plates'
  import type { Call } from '../lib/types'
  import Plate from './Plate.svelte'
  // The plates in these calls, and whether each was heard on another occasion.
  let { calls, incidentId = null }: { calls: Call[]; incidentId?: number | null } = $props()
  const found = $derived([...new Map(calls.flatMap((c) => plates(c.transcript)).map((p) => [bare(p.plate), p])).values()])
  const key = $derived(found.map((p) => bare(p.plate)).sort().join())
  let known = $state.raw<Record<string, HeardPlate>>({})
  $effect(() => {
    if (!key || !live.session?.user) return
    const stop = new AbortController()
    // Without an answer the plates still show, just not where else they were heard.
    const ask = () => api<{ plates: HeardPlate[] }>(`/plates?only=${key}`, { signal: stop.signal }).then((r) => (known = Object.fromEntries(r.plates.map((p) => [p.plate, p])))).catch(() => {})
    void ask()
    // A call that just came in is read a few seconds later.
    const again = setTimeout(ask, 8000)
    return () => { stop.abort(); clearTimeout(again) }
  })
</script>
{#if found.length && live.session?.user}
  <section class="stack plates" aria-label="License plates">
    <h3>{found.length === 1 ? 'License plate' : 'License plates'}</h3>
    <ul>
      {#each found as p (p.plate)}
        {const k = $derived(known[bare(p.plate)])}
        {const others = $derived((k?.incidents ?? []).filter((i) => i.id !== incidentId))}
        <li><a href="/plates/{bare(p.plate)}" aria-label="Look up {written(p.plate)}"><Plate plate={p.plate} state={p.state ?? k?.state} /></a>
          {#if k && (k.times > 1 || others.length)}<span><strong>{k.times > 1 ? `Heard on ${k.times} separate occasions` : 'Heard in another incident'}</strong>
              {#each others.slice(0, 3) as i (i.id)}<span class="ev"><a href="/board/{i.id}">{i.incidentType}{i.address ? `, ${i.address}` : ''}</a> <span class="dim small num">{dateTime(i.openedAt)}</span></span>{/each}
              <span class="small"><a href="/plates/{k.plate}">See every call</a><span class="dim">, first {dateTime(k.firstAt)}</span></span></span>
          {:else}<span class="dim">{k ? 'Not heard before' : 'Look it up'}</span>{/if}</li>
      {/each}
    </ul>
  </section>
{/if}
<style>
  .plates { gap: 8px; } ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 8px; }
  li { display: flex; gap: 12px; align-items: start; min-width: 0; } li > a { font-size: 1.125rem; text-decoration: none; padding: 5px 0; } li > span { display: grid; gap: 3px; min-width: 0; align-self: center; }
</style>
