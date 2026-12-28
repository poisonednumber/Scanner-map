<script lang="ts">
  import { onMount } from 'svelte'
  import Icon from '../../components/Icon.svelte'
  import State from '../../components/State.svelte'
  import { api, message, patch } from '../../lib/api'
  import { naming } from '../../lib/talkgroups'
  import type { Role, Service, Talkgroup } from '../../lib/types'
  import { ui } from '../../lib/ui.svelte'
  import { roles, serviceList, services } from '../../lib/vocab'
  import Import from './Import.svelte'
  let list = $state.raw<Talkgroup[] | null>(null), error = $state(''), q = $state(''), picked = $state.raw<Set<string>>(new Set()), show = $state(60)
  const load = () => api<{ talkgroups: Talkgroup[] }>('/talkgroups').then((r) => { list = r.talkgroups; error = '' }).catch((e) => (error = message(e)))
  // Opens by itself when most channels heard are bare numbers; a press on the button then has the last word.
  const names = $derived(naming(list ?? []))
  let want = $state<boolean | null>(null), auto = $state<boolean | null>(null)
  $effect(() => { if (list && auto === null) auto = names.mostlyUnnamed })
  const importing = $derived(want ?? auto ?? false)
  onMount(load)
  const id = (t: Talkgroup) => `${t.systemId}:${t.tgid}`
  const rows = $derived((list ?? []).filter((t) => `${t.tgid} ${t.label} ${t.name} ${t.area} ${services[t.service].name}`.toLowerCase().includes(q.toLowerCase())).sort((a, b) => b.calls24h - a.calls24h))
  const all = $derived(rows.length > 0 && rows.every((r) => picked.has(id(r))))
  async function set(items: Talkgroup[], change: Partial<Talkgroup>) { if ((await ui.attempt(() => patch('/talkgroups', { items: items.map(({ systemId, tgid }) => ({ systemId, tgid })), set: change }), items.length > 1 ? `${items.length} talkgroups changed` : undefined)) !== undefined) void load() }
  const chosen = $derived((list ?? []).filter((t) => picked.has(id(t))))
  const flags: ['transcribe' | 'map' | 'cad' | 'muted', string][] = [['transcribe', 'Write down'], ['map', 'Map'], ['cad', 'Incidents'], ['muted', 'Hide']]
  const pick = (t: Talkgroup) => { const n = new Set(picked); if (!n.delete(id(t))) n.add(id(t)); picked = n }
</script>
<div class="stack">
  <div class="get stack">
    {#if names.mostlyUnnamed}<p>{names.heard - names.named} of the {names.heard} channels heard so far have no name. Get the list for your area, and they'll read "Fire dispatch" and not "101".</p>{/if}
    <div><button class={['btn big', { primary: !importing }]} aria-expanded={importing} aria-controls="tg-import" onclick={() => (want = !importing)}><Icon name={importing ? 'up' : 'download'} size={20} />{importing ? 'Hide this' : 'Get talkgroup names'}</button></div>
    {#if importing}<div id="tg-import"><Import ondone={load} /></div>{/if}
  </div>
  {#if !list}<State loading={!error} {error} retry={load} />{:else if !list.length}<State title="No talkgroups yet">They appear as calls come in, or get a list of names above.</State>{:else}
    <input class="input" type="search" placeholder="Find a talkgroup" aria-label="Find a talkgroup" bind:value={q} />
    {#if chosen.length}<div class="bulk row wrap"><strong>{chosen.length} chosen</strong><select class="input" aria-label="Service" value="" onchange={(e) => { void set(chosen, { service: e.currentTarget.value as Service }); e.currentTarget.value = '' }}><option value="">Set service…</option>{#each serviceList as s (s)}<option value={s}>{services[s].name}</option>{/each}</select>{#each flags as [f, n] (f)}<button class="btn sm" onclick={() => set(chosen, { [f]: !chosen.every((t) => t[f]) })}>{n}: {chosen.every((t) => t[f]) ? 'off' : 'on'}</button>{/each}<button class="btn sm" onclick={() => (picked = new Set())}>Clear</button></div>{/if}
    <div class="scrollx"><table><thead><tr><th><label class="hit"><input type="checkbox" aria-label="Choose all shown" checked={all} onchange={() => (picked = all ? new Set() : new Set(rows.map(id)))} /></label></th><th>Number</th><th>Short name</th><th>Full name</th><th>Service</th><th>Used for</th><th>Area</th>{#each flags as [f, n] (f)}<th>{n}</th>{/each}<th>Calls today</th></tr></thead><tbody>
      {#each rows.slice(0, show) as t (id(t))}<tr>
        <td><label class="hit"><input type="checkbox" aria-label="Choose {t.label}" checked={picked.has(id(t))} onchange={() => pick(t)} /></label></td><td class="num">{t.tgid}</td><td><input class="input a" aria-label="Short name" value={t.label} onchange={(e) => set([t], { label: e.currentTarget.value })} /></td><td><input class="input b" aria-label="Full name" value={t.name} onchange={(e) => set([t], { name: e.currentTarget.value })} /></td>
        <td><select class="input" aria-label="Service" value={t.service} onchange={(e) => set([t], { service: e.currentTarget.value as Service })}>{#each serviceList as s (s)}<option value={s}>{services[s].name}</option>{/each}</select></td><td><select class="input" aria-label="Used for" value={t.role} onchange={(e) => set([t], { role: e.currentTarget.value as Role })}>{#each Object.entries(roles) as [r, n] (r)}<option value={r}>{n}</option>{/each}</select></td><td><input class="input a" aria-label="Area" title="Town it covers. Helps place addresses." value={t.area} onchange={(e) => set([t], { area: e.currentTarget.value })} /></td>
        {#each flags as [f, n] (f)}<td><label class="hit"><input type="checkbox" aria-label="{n}, {t.label}" checked={t[f]} onchange={(e) => set([t], { [f]: e.currentTarget.checked })} /></label></td>{/each}<td class="num">{t.calls24h}</td></tr>{/each}</tbody></table></div>
    {#if rows.length > show}<div><button class="btn" onclick={() => (show += 100)}>Show more ({rows.length - show})</button></div>{/if}{/if}
</div>
<style>
  .hit { display: inline-grid; place-content: center; min-width: 30px; } @media (pointer: coarse) { .hit { min-width: 44px; } }.get { padding-bottom: 14px; border-bottom: 1px solid var(--line); } .big { min-height: 46px; padding-inline: 22px; font-size: 1rem; } .scrollx { overflow-x: auto; } .a { width: 125px; } .b { width: 210px; } td select { width: auto !important; } .bulk { padding: 10px; background: var(--raised); position: sticky; top: 0; z-index: 2; } .bulk select { width: auto; }</style>
