<script lang="ts">
  import Pri from '../../components/Pri.svelte'
  import UnitChip from '../../components/UnitChip.svelte'
  import { timer } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import { likelyThere } from '../../lib/stage'
  import type { Incident } from '../../lib/types'
  import StageTag from '../../components/StageTag.svelte'
  let { list, open, selected = null, hover, limit = 12 }: { list: Incident[]; open: (i: Incident) => void; selected?: number | null; hover?: (id: number | null) => void; limit?: number } = $props()
</script>
<ul class="rail" aria-label="Open incidents">
  {#each list.slice(0, limit) as i (i.id)}
    <li class={[i.priority, { sel: i.id === selected }]} onpointerenter={() => hover?.(i.id)} onpointerleave={() => hover?.(null)}>
      <button onclick={() => open(i)} onfocus={() => hover?.(i.id)} onblur={() => hover?.(null)} aria-pressed={i.id === selected}>
        <span class="head"><Pri p={i.priority} /><strong class="grow">{i.incidentType}</strong><time class="num" title="Time open">{timer(live.now - i.openedAt)}</time></span>
        <span class="addr ellipsis">{i.address ?? 'No address yet'}</span>
        {#if !i.units.length || i.status === 'under_control'}<span class="small"><StageTag incident={i} latest={false} /></span>{/if}
      </button>
      {#if i.units.length}<div class="units">{#each i.units.slice(0, 6) as u (u.unitId)}<UnitChip id={u.unitId} name={u.name} service={u.service} status={u.status} likely={likelyThere(u, live.now)} />{/each}{#if i.units.length > 6}<span class="small dim">+{i.units.length - 6}</span>{/if}</div>{/if}
    </li>
  {:else}<li class="none dim small">No open incidents</li>{/each}
  {#if list.length > limit}<li class="none small"><a href="/board">{list.length - limit} more on the board</a></li>{/if}
</ul>
<style>
  .rail { list-style: none; margin: 0; padding: 0; display: grid; gap: 6px; }
  li { background: var(--panel); border: 1px solid var(--line-strong); border-left-width: 5px; font-size: 0.875rem; } .p1 { border-left-color: var(--p1); } .p2 { border-left-color: var(--p2); }
  .sel { outline: 2px solid var(--ink); } .none { padding: 8px 10px; border-left-width: 1px; }
  button { display: grid; gap: 2px; width: 100%; padding: 7px 9px; border: 0; background: none; text-align: left; } @media (hover: hover) { button:hover { background: var(--raised); } }
  .head { display: flex; align-items: center; gap: 7px; } .head strong { font: 600 1rem/1.1 var(--font-sign); } .addr { max-width: 100%; }
  .units { display: flex; flex-wrap: wrap; align-items: center; gap: 4px; padding: 0 9px 8px; font-size: 0.8125rem; }
</style>
