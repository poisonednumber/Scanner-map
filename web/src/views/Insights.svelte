<script lang="ts">
  import { untrack } from 'svelte'
  import Accuracy from '../components/Accuracy.svelte'
  import Pri from '../components/Pri.svelte'
  import State from '../components/State.svelte'
  import { api, message, post } from '../lib/api'
  import { ago, clock, dateTime, hourOnly, plural } from '../lib/format'
  import { live } from '../lib/live.svelte'
  import type { Incident, Stats, SummaryItem } from '../lib/types'
  import { category, services } from '../lib/vocab'
  let hours = $state(24)
  let stats = $state.raw<Stats | null>(null), error = $state('')
  let summary = $state.raw<{ at: number; ai: boolean; items: SummaryItem[] } | null>(null), sumError = $state('')
  let past = $state.raw<Incident[]>([]), more = $state(false)
  let question = $state(''), asking = $state(false), askError = $state(''), answer = $state.raw<{ answer: string; callIds: number[]; q: string } | null>(null)
  async function load() { const want = hours; try { const r = await api<Stats>(`/stats?hours=${hours}`); if (want === hours) { stats = r; error = '' } } catch (e) { if (want === hours) error = message(e) } }
  $effect(() => { void hours; untrack(() => void load()) })
  const sum = () => api<NonNullable<typeof summary>>('/summary?hours=1').then((r) => { summary = r; sumError = '' }).catch((e) => (sumError = message(e)))
  const older = () => api<{ incidents: Incident[]; more: boolean }>(`/incidents?limit=15${past.length ? `&before=${past.at(-1)!.openedAt}` : ''}`).then((r) => { past = [...past, ...r.incidents]; more = r.more }).catch(() => {})
  void sum(); void older()
  async function ask(e: SubmitEvent) { e.preventDefault(); const q = question.trim(); if (!q) return; asking = true; askError = ''; try { answer = { ...(await post<{ answer: string; callIds: number[] }>('/ask', { question: q, hours })), q } } catch (x) { askError = message(x) } asking = false }
  const top = $derived(Math.max(1, ...(stats?.perHour.map((h) => h.calls) ?? [])))
  const skip = $derived(Math.max(1, Math.ceil((stats?.perHour.length ?? 1) / 8)))
</script>
{#snippet bars(rows: { name: string; n: number; colour?: string; to?: string }[])}
  {const m = $derived(Math.max(1, ...rows.map((r) => r.n)))}
  <ul class="bars">{#each rows as r, i (i)}<li><span class="ellipsis">{#if r.to}<a class="tap" href={r.to}>{r.name}</a>{:else}{r.name}{/if}</span><span class="track"><span style:width="{(r.n / m) * 100}%" style:background={r.colour ?? 'var(--ink-2)'}></span></span><span class="num">{r.n.toLocaleString()}</span></li>{:else}<li class="dim">Nothing yet.</li>{/each}</ul>
{/snippet}
<div class="page">
  <header><h1 class="grow">Insights</h1><label><span class="sr">Period</span><select class="input" bind:value={hours}><option value={6}>Last 6 hours</option><option value={24}>Last day</option><option value={72}>Last 3 days</option><option value={168}>Last week</option></select></label></header>
  <div class="grid">
    <section class="stack lead">
      <h2>The last hour</h2>
      {#if summary}{#if summary.items.length}<ol class="sum">{#each summary.items as s, i (i)}<li><Pri p={s.priority} /><div><a class="tap" href={s.incidentId ? `/board/${s.incidentId}` : s.callId ? `/?call=${s.callId}` : '/board'}>{s.title}</a><p class="dim">{s.detail}</p></div><time class="dim small num">{clock(s.at)}</time></li>{/each}</ol>{:else}<p class="dim">Nothing serious in the last hour.</p>{/if}
        <p class="small dim">{summary.ai ? 'Written by AI from the radio traffic; it can be wrong.' : 'Picked by rules, without AI.'} Updated {ago(summary.at, live.now)}.</p>
      {:else}<State loading={!sumError} error={sumError} retry={sum} />{/if}
      <h2>Ask about the radio traffic</h2>
      {#if live.site?.aiEnabled && live.session?.user}
        <form class="row" onsubmit={ask}><input class="input" aria-label="Question" placeholder="Were there any fires in Wheaton?" bind:value={question} /><button class="btn primary" disabled={asking || !question.trim()}>{asking ? 'Thinking…' : 'Ask'}</button></form>
        {#if askError}<p class="notice bad" role="alert">{askError}</p>{/if}
        {#if answer}<div class="notice stack" aria-live="polite"><strong>{answer.q}</strong><p class="answer">{answer.answer}</p>{#if answer.callIds.length}<p class="small">From {#each answer.callIds as id, i (id)}<a class="tap" href="/?call={id}">call {id}</a>{i < answer.callIds.length - 1 ? ', ' : ''}{/each}</p>{/if}</div>{/if}
      {:else if live.site?.aiEnabled}<p class="dim"><a href="/login">Sign in</a> to ask questions.</p>
      {:else}<p class="dim">Asking questions needs an AI model.{#if live.admin}&nbsp;<a href="/settings/ai">Turn one on</a>.{/if}</p>{/if}
    </section>
    {#if stats}
      <section class="stack">
        <h2>{plural(stats.calls, 'call')}, {plural(stats.incidents, 'incident')}</h2>
        <p class="dim">{stats.transcribed.toLocaleString()} written down, {stats.mapped.toLocaleString()} put on the map. {plural(stats.activeUnits, 'unit')} busy now.</p>
        <div class="chart" role="img" aria-label="Calls per hour. Busiest: {top} calls.">{#each stats.perHour as h, i (h.at)}<div title="{dateTime(h.at)}: {plural(h.calls, 'call')}, {h.mapped} on the map"><i style:height="{(h.calls / top) * 100}%"><b style:height="{h.calls ? (h.mapped / h.calls) * 100 : 0}%"></b></i>{#if i % skip === 0}<span>{hours > 48 ? new Date(h.at).toLocaleDateString(undefined, { weekday: 'short' }) : hourOnly(h.at)}</span>{/if}</div>{/each}</div>
        <p class="small dim key"><i></i>Calls per hour <b></b>Put on the map</p>
        <h2>Busiest channels</h2>{@render bars(stats.topTalkgroups.map((t) => ({ name: t.label, n: t.calls, colour: services[t.service]?.colour })))}
        <h2>What it was</h2>{@render bars(stats.categories.map((c) => ({ name: category(c.category).name, n: c.calls, to: `/calls?category=${c.category}` })))}
      </section>
    {:else}<State loading={!error} {error} retry={load} />{/if}
  </div>
  <Accuracy {hours} />
  <section><h2>Earlier incidents</h2><ul class="past">{#each past as i (i.id)}<li><Pri p={i.priority} /><a class="ellipsis mini" href="/board/{i.id}">{i.incidentType}{i.address ? `, ${i.address}` : ''}</a><span class="dim small num">{dateTime(i.openedAt)}{i.closedAt ? '' : ', open'}</span></li>{:else}<li class="dim">None yet.</li>{/each}</ul>{#if more}<button class="btn sm" onclick={older}>Show more</button>{/if}</section>
</div>
<style>
  header { display: flex; align-items: center; margin-bottom: 18px; } .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 380px), 1fr)); gap: 26px 44px; margin-bottom: 30px; } h2:not(:first-child) { margin-top: 12px; }
  .sum { list-style: none; margin: 0; padding: 0; } .sum li { display: grid; grid-template-columns: auto 1fr auto; gap: 11px; padding: 9px 0; border-bottom: 1px solid var(--line); } .sum a { color: var(--ink); font-weight: 600; } .answer { white-space: pre-wrap; }
  .chart { display: flex; height: 150px; gap: 2px; border-bottom: 1px solid var(--line-strong); margin-bottom: 20px; } .chart div { flex: 1; display: flex; align-items: end; position: relative; min-width: 0; } .chart div:hover { background: var(--panel); }
  .chart i, .key i { background: var(--line-strong); } .chart b, .key b { background: var(--ink); } .chart i { width: 100%; display: flex; align-items: end; } .chart b { width: 100%; } .chart span { position: absolute; top: calc(100% + 3px); font-size: 0.75rem; color: var(--ink-2); white-space: nowrap; }
  .key { display: flex; align-items: center; gap: 7px; } .key i, .key b { width: 11px; height: 11px; } .key b { margin-left: 10px; }
  .bars, .past { list-style: none; margin: 0; padding: 0; display: grid; gap: 7px; } .bars li { display: grid; grid-template-columns: 120px 1fr 48px; gap: 10px; align-items: center; } .bars li.dim { display: block; } .track { height: 11px; background: var(--well); } .track span { display: block; height: 100%; } .bars .num { text-align: right; }
  .past { margin: 10px 0; } .past li { min-width: 0; display: flex; flex-wrap: wrap; gap: 10px; align-items: center; padding: 6px 0; border-bottom: 1px solid var(--line); } .past .ellipsis { flex: 1 1 180px; min-width: 0; } .bars > li, .past, .grid > * { min-width: 0; } .past { grid-template-columns: minmax(0, 1fr); } .past .small { margin-left: auto; flex: none; }
</style>
