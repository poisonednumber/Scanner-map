<script lang="ts">
  import { dateTime, hourOnly, plural } from '../../lib/format'
  import type { Stats } from '../../lib/types'
  let { perHour, hours, tall = false }: { perHour: Stats['perHour']; hours: number; tall?: boolean } = $props()
  const LABELS = 8
  const top = $derived(Math.max(1, ...perHour.map((h) => h.calls)))
  const skip = $derived(Math.max(1, Math.ceil(perHour.length / LABELS)))
</script>
<div class={['chart', { tall }]} role="img" aria-label="Calls per hour. Busiest: {top} calls.">{#each perHour as h, i (h.at)}<div title="{dateTime(h.at)}: {plural(h.calls, 'call')}, {h.mapped} on the map"><i style:height="{(h.calls / top) * 100}%"><b style:height="{h.calls ? (h.mapped / h.calls) * 100 : 0}%"></b></i>{#if i % skip === 0}<span>{hours > 48 ? new Date(h.at).toLocaleDateString(undefined, { weekday: 'short' }) : hourOnly(h.at)}</span>{/if}</div>{/each}</div>
<p class="small dim key"><i></i>Calls per hour <b></b>Put on the map</p>
<style>
  .chart { display: flex; height: 110px; gap: 2px; border-bottom: 1px solid var(--line-strong); margin-bottom: 24px; } .tall { height: 220px; }
  .chart div { flex: 1; display: flex; align-items: end; position: relative; min-width: 0; height: 100%; } .chart div:hover { background: var(--panel); }
  .chart i, .key i { background: var(--line-strong); } .chart b, .key b { background: var(--ink); } .chart i { width: 100%; display: flex; align-items: end; } .chart b { width: 100%; }
  .chart span { position: absolute; top: calc(100% + 3px); font-size: 0.75rem; color: var(--ink-2); white-space: nowrap; }
  .key { display: flex; align-items: center; gap: 7px; margin: 0; } .key i, .key b { width: 11px; height: 11px; } .key b { margin-left: 10px; }
</style>
