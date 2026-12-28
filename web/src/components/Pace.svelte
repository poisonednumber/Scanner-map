<script lang="ts">
  import { api } from '../lib/api'
  import { reception } from '../lib/call'
  import { live } from '../lib/live.svelte'
  import { paces, rate, type SystemPace } from '../lib/pace'
  // `over`: minutes. `plate`: on a map, slim or for a screen across the room.
  let { calls = true, signal = true, over = 1, apart = true, plate = '' }: { calls?: boolean; signal?: boolean; over?: number; apart?: boolean; plate?: '' | 'small' | 'large' } = $props()
  const EVERY_MS = 5000
  let got = $state.raw<{ systems: SystemPace[]; minutes: number } | null>(null)
  $effect(() => {
    if (!calls && !signal) return
    const minutes = over
    let gone = false
    const ask = async () => {
      if (document.hidden) return
      try { const r = await api<{ systems: SystemPace[] }>(`/pace?minutes=${minutes}`); if (!gone) got = { systems: r.systems, minutes } } catch { if (!gone) got = null }
    }
    void ask()
    const t = setInterval(() => void ask(), EVERY_MS)
    return () => { gone = true; clearInterval(t) }
  })
  const up = $derived(got !== null && live.link === 'live')
  const list = $derived(paces(got?.systems ?? [], got?.minutes ?? 1, apart))
  /** The newest call of each system, so its dot blinks when one comes in. */
  const newest = $derived.by(() => {
    const ids: Record<number, number> = { 0: 0 }
    for (const c of live.recent) { ids[0] = Math.max(ids[0]!, c.id); ids[c.systemId] = Math.max(ids[c.systemId] ?? 0, c.id) }
    return ids
  })
  const span = $derived(over === 1 ? 'the last minute' : over === 60 ? 'the last hour' : `the last ${over} minutes`)
  /** Several next to each other: the title says the rest. */
  const short = $derived(list.length > 1 && plate !== 'large')
  const lit = (s: number | null) => (s === null ? 0 : { poor: 1, weak: 3, good: 4 }[reception(s) ?? 'good'])
</script>
<div class={['group', plate]}>
{#each list as p (p.id)}
  {#if calls || (signal && up && p.tells)}
    <div class={['pace', plate]}>
      {#if p.name}<span class="name" title={p.name}>{short ? p.name.replace(/ county$/i, '') : p.name}</span>{/if}
      {#if calls}<span class="one" title="Calls per minute, averaged over {span}">{#key newest[p.id]}<i class={['dot', { up }]}></i>{/key}<strong class="num">{up ? rate(p.perMinute) : '–'}</strong><span class="what">{short ? '/min' : 'calls/min'}</span></span>{/if}
      {#if signal && up && p.tells}<span class="one" title="How much of the voices came through whole, over {span}"><svg class={reception(p.signal) ?? 'good'} viewBox="0 0 18 14" aria-hidden="true">{#each [4, 7, 10.5, 14] as h, i (h)}<rect class={{ lit: i < lit(p.signal) }} x={i * 4.8} y={14 - h} width="3.4" height={h} rx="0.8" />{/each}</svg><strong class="num">{p.signal === null ? '–' : `${p.signal}%`}</strong>{#if !short}<span class="what">signal</span>{/if}</span>{/if}
    </div>
  {/if}
{/each}
</div>
<style>
  .group { display: flex; flex-wrap: wrap; gap: 6px 28px; } .group.small, .group.large { justify-content: center; gap: 8px; align-items: stretch; }
  .pace { display: flex; align-items: center; gap: 16px; white-space: nowrap; line-height: 1; }
  .name { font-size: 1.0625rem; font-weight: 600; max-width: 14em; overflow: hidden; text-overflow: ellipsis; line-height: 1.3; }
  .one { display: flex; align-items: center; gap: 7px; }
  strong { font-family: var(--font-sign); font-weight: 600; font-size: 1.75rem; font-variant-numeric: tabular-nums; }
  .what { font-size: 1.0625rem; color: var(--dim, inherit); }
  .dot { width: 0.5rem; height: 0.5rem; border-radius: 50%; background: var(--dim); }
  .dot.up { background: var(--good); animation: heard 1.2s ease-out; }
  @keyframes heard { from { transform: scale(2); opacity: 0.35; } to { transform: none; opacity: 1; } }
  svg { height: 1.125rem; width: auto; } rect { fill: var(--line-strong); }
  .good .lit { fill: var(--good); } .weak .lit { fill: var(--p2); } .poor .lit { fill: var(--bad); }
  .pace.small, .pace.large { background: var(--panel); border: 1px solid var(--line-strong); }
  .pace.small { height: 38px; padding: 0 12px; gap: 12px; } .small strong { font-size: 1.25rem; } .small .name, .small .what { font-size: 0.875rem; } .small svg { height: 0.875rem; }
  .pace.large { flex-direction: column; align-items: flex-start; justify-content: center; gap: 0.6em; padding: 12px 22px; }
  .large strong { font-size: clamp(1.5rem, 2vw, 2.5rem); } .large .name, .large .what { font-size: clamp(1rem, 1.3vw, 1.6rem); } .large svg { height: clamp(1rem, 1.3vw, 1.6rem); }
  @media (prefers-reduced-motion: reduce) { .dot.up { animation: none; } }
</style>
