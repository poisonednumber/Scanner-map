<script lang="ts">
  import type { Stats } from '../../lib/types'
  import { category, services } from '../../lib/vocab'
  import HourChart from './HourChart.svelte'
  let { stats, hours }: { stats: Stats; hours: number } = $props()
</script>
{#snippet bars(rows: { name: string; n: number; colour?: string; to?: string }[])}
  {const m = $derived(Math.max(1, ...rows.map((r) => r.n)))}
  <ul class="bars">{#each rows as r, i (i)}<li><span class="ellipsis">{#if r.to}<a class="tap" href={r.to}>{r.name}</a>{:else}{r.name}{/if}</span><span class="track"><span style:width="{(r.n / m) * 100}%" style:background={r.colour ?? 'var(--ink-2)'}></span></span><span class="num">{r.n.toLocaleString()}</span></li>{:else}<li class="dim">Nothing yet.</li>{/each}</ul>
{/snippet}
<section class="stack">
  <h2>Calls per hour</h2>
  <HourChart perHour={stats.perHour} {hours} tall />
  <p class="dim">{stats.transcribed.toLocaleString()} of {stats.calls.toLocaleString()} calls were written down, and {stats.mapped.toLocaleString()} put on the map.</p>
</section>
<div class="grid">
  <section class="stack"><h2>Busiest channels</h2>{@render bars(stats.topTalkgroups.map((t) => ({ name: t.label, n: t.calls, colour: services[t.service]?.colour })))}</section>
  <section class="stack"><h2>What it was</h2>{@render bars(stats.categories.map((c) => ({ name: category(c.category).name, n: c.calls, to: `/calls?category=${c.category}` })))}</section>
</div>
<style>
  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 340px), 1fr)); gap: 30px 48px; margin-top: 34px; } .grid > * { min-width: 0; align-content: start; }
  .bars { list-style: none; margin: 0; padding: 0; display: grid; gap: 7px; } .bars li { display: grid; grid-template-columns: 140px 1fr 48px; gap: 10px; align-items: center; min-width: 0; } .bars li.dim { display: block; }
  .track { height: 11px; background: var(--well); } .track span { display: block; height: 100%; } .bars .num { text-align: right; }
</style>
