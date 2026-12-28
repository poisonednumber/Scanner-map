<script lang="ts">
  import Pri from '../../components/Pri.svelte'
  import { api, query } from '../../lib/api'
  import { hourOnly, plural } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import type { Activity } from '../../lib/types'
  import { priorityList } from '../../lib/vocab'
  // Beside the whole area: how busy it is.
  const HOUR = 3.6e6, HOURS = 24
  let counts = $state.raw<number[]>([]), from = $state(0)
  $effect(() => {
    const get = () => { const start = Date.now() - HOURS * HOUR; api<Activity>(`/activity${query({ from: start, to: Date.now(), step: HOUR })}`).then((a) => {
      from = start
      counts = Array.from({ length: HOURS }, (_, i) => a.counts.filter((c) => Math.min(HOURS - 1, Math.floor((c.at - start) / HOUR)) === i).reduce((n, c) => n + c.calls, 0))
    }).catch(() => { /* the rest still shows */ }) }
    get()
    const t = setInterval(get, 60_000)
    return () => clearInterval(t)
  })
  const open = $derived([...live.incidents.values()].filter((i) => !i.closedAt))
  const by = $derived(Object.fromEntries(priorityList.map((p) => [p, open.filter((i) => i.priority === p).length])))
  const busy = $derived(new Set(open.flatMap((i) => i.units.filter((u) => !u.clearedAt).map((u) => u.unitId))).size)
  const total = $derived(counts.reduce((a, b) => a + b, 0)), most = $derived(Math.max(1, ...counts)), peak = $derived(counts.indexOf(most))
</script>
<section class="card" aria-label="Right now">
  <h2>Right now</h2>
  <dl><div><dt>Open incidents</dt><dd class="num">{open.length}</dd></div><div><dt>Units out</dt><dd class="num">{busy}</dd></div><div><dt>Calls this hour</dt><dd class="num">{(counts.at(-1) ?? 0).toLocaleString()}</dd></div></dl>
  {#if open.length}<ul>{#each priorityList as p (p)}{#if by[p]}<li><Pri {p} /><span class="num">{by[p]}</span></li>{/if}{/each}</ul>{:else}<p>Nothing is open. The next dispatch comes up here by itself.</p>{/if}
  {#if total}<div class="bars" role="img" aria-label="{plural(total, 'call')} in the last 24 hours">{#each counts as n, i (i)}<i style:height="{Math.max(3, (n / most) * 100)}%" class={{ last: i === HOURS - 1 }}></i>{/each}</div>
    <p class="dim">{plural(total, 'call')} in 24 hours, busiest around {hourOnly(from + (peak + 0.5) * HOUR)}</p>{/if}
</section>
<style>
  .card { position: absolute; z-index: 3; top: 62px; right: 10px; width: var(--wall-card); display: grid; gap: 16px; padding: 18px 20px; background: var(--panel); border: 1px solid var(--line-strong); border-top: 8px solid var(--live); box-shadow: var(--shadow); font-size: clamp(1rem, 1.15vw, 1.375rem); }
  h2 { font-size: clamp(1.625rem, 2.5vw, 3rem); } p { margin: 0; }
  dl { display: grid; grid-template-columns: repeat(3, 1fr); gap: 10px; margin: 0; } dl div { display: flex; flex-direction: column-reverse; justify-content: flex-end; } dt { font-size: 0.82em; color: var(--ink-2); } dd { margin: 0; font: 600 clamp(2rem, 3.2vw, 4rem)/1 var(--font-sign); }
  ul { display: flex; flex-wrap: wrap; gap: 16px; list-style: none; margin: 0; padding: 0; } li { display: flex; align-items: center; gap: 7px; font-weight: 600; }
  .bars { display: flex; align-items: flex-end; gap: 3px; height: 90px; } i { flex: 1; background: var(--line-strong); } i.last { background: var(--live); }
  @media (max-width: 760px) { .card { top: auto; left: 10px; bottom: 34px; width: auto; padding: 12px 14px; gap: 10px; } .bars { height: 46px; } }
</style>
