<script lang="ts">
  import Pri from '../../components/Pri.svelte'
  import State from '../../components/State.svelte'
  import { api, message, post } from '../../lib/api'
  import { ago, clock } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import type { Stats, SummaryItem } from '../../lib/types'
  import HourChart from './HourChart.svelte'
  let { stats, hours, more }: { stats: Stats; hours: number; more: string } = $props()
  let summary = $state.raw<{ at: number; ai: boolean; items: SummaryItem[] } | null>(null), sumError = $state('')
  let question = $state(''), asking = $state(false), askError = $state(''), answer = $state.raw<{ answer: string; callIds: number[]; q: string } | null>(null)
  const sum = () => api<NonNullable<typeof summary>>('/summary?hours=1').then((r) => { summary = r; sumError = '' }).catch((e) => (sumError = message(e)))
  void sum()
  async function ask(e: SubmitEvent) { e.preventDefault(); const q = question.trim(); if (!q) return; asking = true; askError = ''; try { answer = { ...(await post<{ answer: string; callIds: number[] }>('/ask', { question: q, hours })), q } } catch (x) { askError = message(x) } asking = false }
  const facts = $derived([
    { name: 'Calls', n: stats.calls, to: '/calls' }, { name: 'Incidents', n: stats.incidents, to: '/board' },
    { name: 'Put on the map', n: stats.mapped, to: '/' }, { name: 'Units busy now', n: stats.activeUnits, to: '/units' },
  ])
</script>
<ul class="facts">{#each facts as f (f.name)}<li><a href={f.to}><strong class="num">{f.n.toLocaleString()}</strong><span>{f.name}</span></a></li>{/each}</ul>
<div class="grid">
  <section class="stack">
    <h2>The last hour</h2>
    {#if summary}{#if summary.items.length}<ol class="sum">{#each summary.items as s, i (i)}<li><Pri p={s.priority} /><div><a class="tap" href={s.incidentId ? `/board/${s.incidentId}` : s.callId ? `/?call=${s.callId}` : '/board'}>{s.title}</a><p class="dim">{s.detail}</p></div><time class="dim small num">{clock(s.at)}</time></li>{/each}</ol>{:else}<p class="dim">Nothing serious in the last hour.</p>{/if}
      <p class="small dim">{summary.ai ? 'Written by AI from the radio traffic; it can be wrong.' : 'Picked by rules, without AI.'} Updated {ago(summary.at, live.now)}.</p>
    {:else}<State loading={!sumError} error={sumError} retry={sum} />{/if}
  </section>
  <div class="side">
    <section class="stack">
      <h2>Ask about the radio traffic</h2>
      {#if live.site?.aiEnabled && live.session?.user}
        <form class="row" onsubmit={ask}><input class="input" aria-label="Question" placeholder="Were there any fires in Wheaton?" bind:value={question} /><button class="btn primary" disabled={asking || !question.trim()}>{asking ? 'Thinking…' : 'Ask'}</button></form>
        {#if askError}<p class="notice bad" role="alert">{askError}</p>{/if}
        {#if answer}<div class="notice stack" aria-live="polite"><strong>{answer.q}</strong><p class="answer">{answer.answer}</p>{#if answer.callIds.length}<p class="small">From {#each answer.callIds as id, i (id)}<a class="tap" href="/?call={id}">call {id}</a>{i < answer.callIds.length - 1 ? ', ' : ''}{/each}</p>{/if}</div>{/if}
      {:else if live.site?.aiEnabled}<p class="dim"><a href="/login">Sign in</a> to ask questions.</p>
      {:else}<p class="dim">Asking questions needs an AI model.{#if live.admin}&nbsp;<a href="/settings/ai">Turn one on</a>.{/if}</p>{/if}
    </section>
    <section class="stack">
      <h2>How busy it's been</h2>
      <HourChart perHour={stats.perHour} {hours} />
      <a class="tap" href={more}>Busiest channels and kinds of call</a>
    </section>
  </div>
</div>
<style>
  .facts { list-style: none; margin: 0 0 30px; padding: 0; display: grid; grid-template-columns: repeat(4, 1fr); border-bottom: 1px solid var(--line); }
  .facts li + li { border-left: 1px solid var(--line); }
  .facts a { display: grid; gap: 2px; padding: 0 18px 20px; color: inherit; text-decoration: none; } .facts li:first-child a { padding-left: 0; }
  .facts strong { font: 600 2.5rem/1 var(--font-sign); } .facts span { color: var(--ink-2); } .facts a:hover span { color: var(--ink); text-decoration: underline; }
  .grid { display: grid; grid-template-columns: minmax(0, 3fr) minmax(0, 2fr); gap: 30px 48px; } .side { display: grid; gap: 34px; align-content: start; min-width: 0; }
  .sum { list-style: none; margin: 0; padding: 0; } .sum li { display: grid; grid-template-columns: auto 1fr auto; gap: 11px; padding: 9px 0; border-bottom: 1px solid var(--line); } .sum a { color: var(--ink); font-weight: 600; } .answer { white-space: pre-wrap; }
  @media (max-width: 860px) { .grid { grid-template-columns: minmax(0, 1fr); } }
  @media (max-width: 640px) {
    .facts { grid-template-columns: 1fr 1fr; } .facts a, .facts li:first-child a { padding: 0 0 16px; } .facts li:nth-child(even) a { padding-left: 16px; }
    .facts li:nth-child(3) { border-left: 0; } .facts strong { font-size: 2rem; }
  }
</style>
