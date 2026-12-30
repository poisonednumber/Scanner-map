<script lang="ts">
  import { untrack } from 'svelte'
  import CallRow from '../components/CallRow.svelte'
  import Icon from '../components/Icon.svelte'
  import Plate from '../components/Plate.svelte'
  import Pri from '../components/Pri.svelte'
  import State from '../components/State.svelte'
  import { api, message, query } from '../lib/api'
  import { dateTime, day, plural } from '../lib/format'
  import { live } from '../lib/live.svelte'
  import { written, type HeardPlate } from '../lib/plates'
  import { router } from '../lib/router.svelte'
  import type { Call, Incident } from '../lib/types'
  let { arg }: { arg?: string } = $props()
  const q = $derived(router.search.get('q') ?? ''), often = $derived(router.search.get('sort') === 'often')
  let text = $state(router.search.get('q') ?? '')
  let list = $state.raw<{ plates: HeardPlate[]; total: number } | null>(null)
  let one = $state.raw<{ heard: HeardPlate; similar: HeardPlate[]; calls: Call[]; incidents: Incident[] } | null>(null)
  let error = $state('')
  let run = 0
  async function load() {
    const mine = ++run
    try {
      const r = await api<never>(arg ? `/plates/${arg}` : `/plates${query({ q, sort: often ? 'often' : null })}`)
      if (mine !== run) return
      if (arg) one = r; else list = r
      error = ''
    } catch (e) { if (mine === run) error = message(e) }
  }
  $effect(() => { void arg; void q; void often; void live.epoch; untrack(() => { if (one && one.heard.plate !== arg) one = null; error = ''; if (live.session?.user) void load() }) })
  let wait: ReturnType<typeof setTimeout>
  const type = () => { clearTimeout(wait); wait = setTimeout(() => router.set({ q: text.trim() }), 250) }
  const back = () => (history.length > 1 ? history.back() : router.go('/plates'))
</script>
{#snippet row(p: HeardPlate)}
  <li><a href="/plates/{p.plate}"><Plate plate={written(p.plate)} state={p.state} /><span class="grow"><strong>{p.times > 1 ? `${p.times} separate occasions` : 'Heard once'}</strong><span class="dim small">{p.times > 1 ? `First ${dateTime(p.firstAt)}, last` : ''} {dateTime(p.lastAt)}{p.calls > p.times ? `, in ${plural(p.calls, 'call')}` : ''}</span></span></a></li>
{/snippet}
<div class="page">
  {#if !live.session?.user}
    <h1>License plates</h1><p class="notice"><a href="/login">Sign in</a> to look up license plates.</p>
  {:else if arg}
    <button class="btn sm" onclick={back}><Icon name="back" size={16} />Back</button>
    {#if !one}<State loading={!error} {error} retry={load} />
    {:else}
      {const h = $derived(one.heard)}
      <header class="stack one"><h1><Plate plate={written(h.plate)} state={h.state} big /></h1>
        <p class="sum">{h.times > 1 ? `Heard on ${h.times} separate occasions` : 'Heard on one occasion'}, in {plural(h.calls, 'call')}.</p>
        <p class="dim">{h.times > 1 ? `First ${dateTime(h.firstAt)}, last` : ''} {dateTime(h.lastAt)}. Written down from speech, so a letter or number can be wrong.</p></header>
      <div class="cols">
        <section><h2>Calls</h2>{#each one.calls as c, n (c.id)}{#if n === 0 || day(c.startedAt) !== day(one.calls[n - 1]!.startedAt)}<h3 class="day">{day(c.startedAt)}</h3>{/if}<CallRow call={c} href="/?call={c.id}" absolute />{/each}</section>
        <div class="stack side">
          <section><h2>Incidents</h2><ul>{#each one.incidents as i (i.id)}<li class="row"><Pri p={i.priority} /><a class="grow" href="/board/{i.id}">{i.incidentType}{i.address ? `, ${i.address}` : ''}</a><span class="dim small num">{dateTime(i.openedAt)}</span></li>{:else}<li class="dim">None. It was only heard in calls outside an incident.</li>{/each}</ul></section>
          {#if one.similar.length}<section><h2>Could be the same car</h2><p class="dim small">One letter or number apart, often just misheard.</p><ul>{#each one.similar as p (p.plate)}{@render row(p)}{/each}</ul></section>{/if}
        </div>
      </div>
    {/if}
  {:else}
    <header class="stack"><h1>License plates</h1>
      <label><span class="sr">Find a plate</span><input class="input" type="search" placeholder="Plate, or part of one" autocomplete="off" autocapitalize="characters" bind:value={text} oninput={type} /></label>
      <div class="row wrap" role="group" aria-label="Order"><button class="btn sm" aria-pressed={!often} onclick={() => router.set({ sort: null })}>Latest</button><button class="btn sm" aria-pressed={often} onclick={() => router.set({ sort: 'often' })}>Heard more than once</button>{#if list}<span class="dim small">{plural(list.total, 'plate')}{list.total > list.plates.length ? `, the first ${list.plates.length} shown` : ''}</span>{/if}</div>
    </header>
    {#if list?.plates.length}<ul class="all">{#each list.plates as p (p.plate)}{@render row(p)}{/each}</ul>
    {:else}<State loading={!list && !error} {error} retry={load} title={q ? 'No plate like that' : often ? 'None heard twice yet' : 'No plates yet'}>{q ? 'Type at least three letters or numbers. "X-ray William Frank" works too.' : 'They appear here once an officer reads one out.'}</State>{/if}
  {/if}
</div>
<style>
  header { margin-bottom: 18px; } header.one { gap: 6px; margin-top: 16px; } .sum { font-size: 1.1875rem; font-weight: 500; }
  ul { list-style: none; margin: 0; padding: 0; } li { border-bottom: 1px solid var(--line); min-width: 0; } li.row, li.dim { padding: 10px 0; }
  li > a:first-child { display: flex; gap: 14px; align-items: center; padding: 10px 0; color: inherit; text-decoration: none; } li > a:first-child :global(.plate) { font-size: 1.25rem; min-width: 132px; } li > a:first-child:hover strong { text-decoration: underline; }
  li .grow { display: grid; gap: 1px; min-width: 0; }
  .all { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(100%, 400px), 1fr)); gap: 0 34px; }
  .cols { display: grid; grid-template-columns: minmax(0, 1.4fr) minmax(0, 1fr); gap: 30px; } .side { gap: 26px; align-content: start; } h2 { margin-bottom: 6px; }
  .day { margin-top: 14px; padding-bottom: 6px; border-bottom: 1px solid var(--line-strong); }
  @media (max-width: 900px) { .cols { grid-template-columns: minmax(0, 1fr); } }
</style>
