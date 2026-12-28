<script lang="ts">
  import Pri from '../../components/Pri.svelte'
  import State from '../../components/State.svelte'
  import { api, message } from '../../lib/api'
  import { dateTime } from '../../lib/format'
  import type { Incident } from '../../lib/types'
  const PAGE = 30
  let past = $state.raw<Incident[]>([]), more = $state(false), loaded = $state(false), error = $state('')
  async function older() {
    try {
      const r = await api<{ incidents: Incident[]; more: boolean }>(`/incidents?limit=${PAGE}${past.length ? `&before=${past.at(-1)!.openedAt}` : ''}`)
      past = [...past, ...r.incidents]; more = r.more; loaded = true; error = ''
    } catch (e) { error = message(e) }
  }
  void older()
</script>
<section class="stack">
  <h2>Earlier incidents</h2>
  {#if loaded}
    <ul>{#each past as i (i.id)}<li><Pri p={i.priority} /><a class="ellipsis tap" href="/board/{i.id}">{i.incidentType}{i.address ? `, ${i.address}` : ''}</a><span class="dim small num">{dateTime(i.openedAt)}{i.closedAt ? '' : ', open'}</span></li>{:else}<li class="dim">None yet.</li>{/each}</ul>
    {#if error}<p class="notice bad" role="alert">{error}</p>{/if}
    {#if more}<div><button class="btn" onclick={older}>Show more</button></div>{/if}
  {:else}<State loading={!error} {error} retry={older} />{/if}
</section>
<style>
  ul { list-style: none; margin: 0; padding: 0; } li { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 11px; padding: 8px 0; border-bottom: 1px solid var(--line); min-width: 0; }
  li a { flex: 1 1 200px; min-width: 0; color: var(--ink); } li .small { margin-left: auto; flex: none; }
  @media (max-width: 640px) { li { display: grid; grid-template-columns: auto minmax(0, 1fr); } li .small { grid-column: 2; margin: 0; } }
</style>
