<script lang="ts">
  import { live } from '../lib/live.svelte'
  import { someLikelyThere } from '../lib/stage'
  import { clock } from '../lib/format'
  import type { Incident } from '../lib/types'
  import { incidentStatuses, LIKELY, LIKELY_WHY } from '../lib/vocab'
  import Icon from './Icon.svelte'
  /** Where an incident stands, small enough for a list. The latest report from the crews goes beside it. */
  let { incident, latest = true }: { incident: Incident; latest?: boolean } = $props()
  const last = $derived(latest ? incident.progress?.at(-1) : undefined)
  const likely = $derived(someLikelyThere(incident, live.now))
</script>
<span class="line"><strong class={['tag', incident.status]} title={likely ? LIKELY_WHY : undefined}>{#if incident.status === 'under_control'}<Icon name="check" size={15} />{/if}{likely ? LIKELY : incidentStatuses[incident.status]}</strong>{#if incident.status === 'under_control' && incident.statusAt}<span class="dim">since {clock(incident.statusAt)}</span>{/if}{#if last}<span class="last">{last}</span>{/if}</span>
<style>
  .line { display: inline-flex; flex-wrap: wrap; align-items: center; gap: 2px 8px; }
  .tag { display: inline-flex; align-items: center; gap: 4px; font-weight: 600; }
  .under_control { background: var(--good); color: var(--ground); padding: 1px 8px 1px 5px; border-radius: var(--r); }
  .last { color: var(--ink-2); font-size: 0.92em; }
</style>
