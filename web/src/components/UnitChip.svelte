<script lang="ts">
  import type { Service, UnitStatus } from '../lib/types'
  import { LIKELY, LIKELY_WHY, services, unitStatuses, unitStep } from '../lib/vocab'
  let { id, name, service, status, label = false, tight = false, likely = false }: { id: number; name: string; service: Service; status: UnitStatus; label?: boolean; tight?: boolean; likely?: boolean } = $props()
  // "Paramedic Engine 715" as crews write it where room is short: "E715".
  const short: Record<string, string> = { 'paramedic engine': 'E', 'rescue engine': 'E', engine: 'E', truck: 'T', ladder: 'L', tower: 'TW', 'rescue squad': 'RS', rescue: 'R', ambulance: 'A', medic: 'M', 'battalion chief': 'BC', als: 'ALS', ems: 'EMS' }
  const said = $derived.by(() => { const m = tight ? name.match(/^(.+?) (\d+\w?)$/) : null, k = m && short[m[1]!.toLowerCase()]; return k ? k + m[2] : name })
  const step = $derived(unitStep[status] ?? 0), says = $derived(likely ? LIKELY : unitStatuses[status])
</script>
<!-- Four steps: dispatched, en route, on scene, transporting. A dashed one is a guess. Filled steps read at a glance without colour. -->
<a class={['chip', 'tap', { clear: step === 0, tight }]} href="/units/{id}" title="{name}: {says}{likely ? `. ${LIKELY_WHY}` : ''}">
  <span class="name" style:border-color={services[service]?.colour}>{said}</span>
  <span class="steps" aria-hidden="true">{#each [1, 2, 3, 4] as i (i)}<i class={{ on: i <= step, now: i === step, maybe: likely && i > step && i <= 3 }}></i>{/each}</span>
  <span class={label ? 'small dim' : 'sr'}>{says}</span>
</a>
<style>
  .chip { display: inline-flex; align-items: center; gap: 7px; min-height: 26px; padding-right: 7px; border: 1px solid var(--line); border-radius: var(--r); text-decoration: none; color: var(--ink); background: var(--ground); }
  @media (pointer: coarse) { .chip { min-height: 36px; } }
  .tight { min-height: 30px; gap: 5px; padding-right: 6px; } .tight i { height: 9px; } .tight i.now { height: 13px; }
  .chip:hover { border-color: var(--line-strong); }
  .name { padding: 2px 0 2px 7px; border-left: 3px solid; border-radius: 2px 0 0 2px; font-weight: 500; white-space: nowrap; }
  .steps { display: inline-flex; gap: 2px; }
  i { width: 5px; height: 11px; border: 1px solid var(--line-strong); }
  i.on { background: var(--ink-2); border-color: var(--ink-2); }
  i.now { background: var(--ink); border-color: var(--ink); height: 15px; margin: -2px 0; }
  i.maybe { border-style: dashed; border-color: var(--ink-2); }
  .clear .name { color: var(--ink-2); }
</style>
