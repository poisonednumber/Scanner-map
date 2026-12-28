<script lang="ts">
  import { untrack } from 'svelte'
  import { api, message } from '../lib/api'
  import { plural } from '../lib/format'
  import type { Accuracy, Clarity } from '../lib/types'
  import State from './State.svelte'
  let { hours }: { hours: number } = $props()
  let a = $state.raw<Accuracy | null>(null), error = $state('')
  async function load() { const want = hours; try { const r = await api<Accuracy>(`/accuracy?hours=${hours}`); if (want === hours) { a = r; error = '' } } catch (e) { if (want === hours) error = message(e) } }
  $effect(() => { void hours; untrack(() => void load()) })
  const FOUND: [string, string][] = [['manual', 'Put there by hand'], ['gps', 'GPS from the radio'], ['address_point', 'Exact building'], ['address_range', 'Between known house numbers'], ['intersection', 'Where two streets meet'], ['place', 'Named place'], ['block', 'Block of a street'], ['online', 'Online map service'], ['street', 'Short street, no number'], ['area', 'Town only']]
  const all = (c: Clarity) => c.clear + c.fair + c.rough
  const pct = (n: number, of: number) => (of ? Math.round((n / of) * 100) : 0)
  const heard = $derived(a ? all(a.speech) : 0)
  const placed = $derived(a ? a.pinned + a.suggested : 0)
  const found = $derived(FOUND.flatMap(([key, name]) => (a?.methods[key] ? [{ name, n: a.methods[key] }] : [])))
</script>
{#snippet bar(parts: { name: string; n: number; tone: string }[])}
  {const sum = $derived(parts.reduce((t, p) => t + p.n, 0))}
  <div class="split" aria-hidden="true">{#each parts as p (p.name)}{#if p.n}<span class={p.tone} style:flex-grow={p.n}></span>{/if}{/each}</div>
  <ul class="legend">{#each parts as p (p.name)}<li><i class={p.tone}></i><span>{p.name}</span><strong class="num">{pct(p.n, sum)}%</strong><span class="dim num">{p.n.toLocaleString()}</span></li>{/each}</ul>
{/snippet}
<section class="accuracy" aria-labelledby="accuracy">
  <h2 id="accuracy">How accurate it's been</h2>
  {#if a && !heard && !placed}<p class="dim">No calls with text in this time.</p>
  {:else if a}
    <div class="cols">
      <div class="stack">
        <h3>What was said</h3>
        {#if heard}{@render bar([{ name: 'Clear', n: a.speech.clear, tone: 'good' }, { name: 'A few words may be off', n: a.speech.fair, tone: 'mid' }, { name: 'Partly guessed', n: a.speech.rough, tone: 'low' }])}{:else}<p class="dim">Your speech service doesn't say how sure it is.</p>{/if}
        {#if a.silent}<p class="small dim">{plural(a.silent, 'more call')} had nothing anyone could make out.</p>{/if}
      </div>
      <div class="stack">
        <h3>Where it was</h3>
        {#if placed}{@render bar([{ name: 'Pinned on the map', n: a.pinned, tone: 'good' }, { name: 'Only a suggestion', n: a.suggested, tone: 'mid' }])}{:else}<p class="dim">No places were named.</p>{/if}
        {#if a.incidents}<p class="small dim">{a.incidentsPlaced.toLocaleString()} of {plural(a.incidents, 'incident')} have a pin.</p>{/if}
      </div>
      {#if found.length}<div class="stack"><h3>How pins were found</h3><ul class="rows">{#each found as f (f.name)}<li><span>{f.name}</span><span class="num">{pct(f.n, a.pinned)}%</span></li>{/each}</ul></div>{/if}
      {#if a.hardest.length}<div class="stack"><h3>Hardest channels to hear</h3><ul class="rows">{#each a.hardest as c (`${c.systemId}:${c.tgid}`)}<li><span class="ellipsis">{c.label}</span><span class="num">{pct(c.rough, all(c))}% guessed</span></li>{/each}</ul></div>{/if}
      <div class="stack">
        <h3>What was put right</h3>
        <ul class="rows">
          <li><span>Texts corrected by hand</span><span class="num">{a.textsFixed.toLocaleString()}</span></li>
          <li><span>Pins moved by hand</span><span class="num">{a.pinsMoved.toLocaleString()}</span></li>
          <li><span>Suggested by the AI checkup</span><span class="num">{a.checkup.found.toLocaleString()}</span></li>
          <li><span>Of those, you accepted</span><span class="num">{a.checkup.applied.toLocaleString()}</span></li>
        </ul>
      </div>
    </div>
    <p class="small dim note">This shows how sure Scanner Map was, not a check against what was really said. A clear call can still have a wrong word in it.</p>
  {:else}<State loading={!error} {error} retry={load} />{/if}
</section>
<style>
  .accuracy { margin-bottom: 30px; } .cols { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 280px), 1fr)); gap: 22px 44px; margin-top: 12px; } .cols > * { min-width: 0; align-content: start; } h3 { margin: 0; font-size: 1rem; }
  .split { display: flex; gap: 2px; height: 16px; } .split span { flex-basis: 0; min-width: 2px; }
  .good { background: var(--ink); } .mid { background: var(--ink-2); opacity: 0.65; } .low { background: var(--p1); }
  .legend, .rows { list-style: none; margin: 0; padding: 0; } .legend li { display: grid; grid-template-columns: 11px 1fr auto 52px; gap: 9px; align-items: center; padding: 3px 0; } .legend i { width: 11px; height: 11px; } .legend .dim { text-align: right; }
  .rows li { display: flex; justify-content: space-between; gap: 12px; padding: 5px 0; border-bottom: 1px solid var(--line); } .rows li > :first-child { min-width: 0; } .rows .num { flex: none; } .note { margin-top: 14px; max-width: 70ch; }
</style>
