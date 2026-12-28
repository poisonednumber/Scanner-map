<script lang="ts">
  import { untrack } from 'svelte'
  import Accuracy from '../components/Accuracy.svelte'
  import State from '../components/State.svelte'
  import { api, message } from '../lib/api'
  import { insightsView, insightsViews } from '../lib/insights'
  import { router } from '../lib/router.svelte'
  import type { Stats } from '../lib/types'
  import Activity from './insights/Activity.svelte'
  import Earlier from './insights/Earlier.svelte'
  import Now from './insights/Now.svelte'
  const DAY = 24
  const view = $derived(insightsView(router.search.get('view')))
  const hours = $derived(router.num('hours') ?? DAY)
  let stats = $state.raw<Stats | null>(null), error = $state('')
  async function load() { const want = hours; try { const r = await api<Stats>(`/stats?hours=${want}`); if (want === hours) { stats = r; error = '' } } catch (e) { if (want === hours) error = message(e) } }
  $effect(() => { void hours; untrack(() => void load()) })
  const to = (id: string) => { const q = new URLSearchParams(); if (id !== 'now') q.set('view', id); if (hours !== DAY) q.set('hours', String(hours)); const s = q.toString(); return `/insights${s ? `?${s}` : ''}` }
</script>
<div class="page">
  <header>
    <h1>Insights</h1>
    <nav aria-label="Parts of Insights">{#each insightsViews as v (v.id)}<a href={to(v.id)} aria-current={view === v.id ? 'page' : undefined}>{v.name}</a>{/each}</nav>
    {#if view !== 'earlier'}<label><span class="sr">Period</span><select class="input" value={hours} onchange={(e) => router.set({ hours: Number(e.currentTarget.value) === DAY ? null : e.currentTarget.value })}><option value={6}>Last 6 hours</option><option value={24}>Last day</option><option value={72}>Last 3 days</option><option value={168}>Last week</option></select></label>{/if}
  </header>
  {#if view === 'accuracy'}<Accuracy {hours} />
  {:else if view === 'earlier'}<Earlier />
  {:else if !stats}<State loading={!error} {error} retry={load} />
  {:else if view === 'activity'}<Activity {stats} {hours} />
  {:else}<Now {stats} {hours} more={to('activity')} />{/if}
</div>
<style>
  header { display: flex; flex-wrap: wrap; align-items: center; gap: 12px 28px; margin-bottom: 26px; border-bottom: 1px solid var(--line-strong); }
  h1 { margin: 0; padding-bottom: 10px; min-height: 48px; display: flex; align-items: center; }
  nav { display: flex; gap: 24px; align-self: end; }
  nav a { padding: 10px 0; color: var(--ink-2); text-decoration: none; font-weight: 600; border-bottom: 3px solid transparent; margin-bottom: -1px; }
  nav a:hover { color: var(--ink); border-color: var(--line-strong); }
  nav a[aria-current] { color: var(--ink); border-color: var(--ink); }
  label { margin-left: auto; padding-bottom: 10px; }
  @media (max-width: 640px) {
    h1 { flex: 1; } label { order: 1; }
    nav { order: 2; flex: 1 0 100%; gap: 0; justify-content: space-between; } nav a { padding: 12px 2px; }
  }
</style>
