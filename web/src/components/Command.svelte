<script lang="ts">
  import { api, message, query } from '../lib/api'
  import { clock, dateTime, plural } from '../lib/format'
  import { live } from '../lib/live.svelte'
  import { written } from '../lib/plates'
  import { router } from '../lib/router.svelte'
  import type { SearchResult } from '../lib/types'
  import { ui } from '../lib/ui.svelte'
  import { incidentStatuses, unitStatuses } from '../lib/vocab'
  import Icon, { type IconName } from './Icon.svelte'
  interface Item { group: string; icon: IconName; title: string; detail: string; to: string }
  let dialog = $state<HTMLDialogElement>()
  let text = $state('')
  let found = $state.raw<SearchResult | null>(null)
  let busy = $state(false)
  let error = $state('')
  let at = $state(0)
  const pages: Item[] = ([
    ['map', 'Live map', '/'], ['board', 'Incident board', '/board'], ['units', 'Units', '/units'], ['calls', 'Calls', '/calls'], ['calls', 'License plates', '/plates'], ['listen', 'Listen', '/listen'], ['insights', 'Insights', '/insights'],
    ['settings', 'Settings', '/settings'], ['bell', 'Alert settings', '/settings/alerts'], ['settings', 'Health', '/settings/health'], ['download', 'Updates', '/settings/updates'],
  ] as const).map(([icon, title, to]) => ({ group: 'Go to', icon, title, detail: '', to }))
  const items = $derived.by(() => {
    const t = text.trim().toLowerCase()
    const list = pages.filter((p) => (live.admin || !p.to.startsWith('/settings')) && (live.session?.user || p.to !== '/plates') && p.title.toLowerCase().includes(t))
    if (!found || !t) return list
    return [
      ...found.incidents.map((i): Item => ({ group: 'Incidents', icon: 'board', title: `${i.incidentType}${i.address ? `, ${i.address}` : ''}`, detail: `${incidentStatuses[i.status]}, ${clock(i.openedAt)}`, to: `/board/${i.id}` })),
      ...found.units.map((u): Item => ({ group: 'Units', icon: 'units', title: u.name, detail: unitStatuses[u.status], to: `/units/${u.id}` })),
      ...(found.plates ?? []).map((p): Item => ({ group: 'License plates', icon: 'calls', title: written(p.plate), detail: `Heard ${plural(p.times, 'time')}, last ${dateTime(p.lastAt)}`, to: `/plates/${p.plate}` })),
      ...found.talkgroups.map((g): Item => ({ group: 'Talkgroups', icon: 'listen', title: g.label, detail: g.name, to: `/calls?tg=${g.systemId}:${g.tgid}` })),
      ...found.places.map((p): Item => ({ group: 'Places', icon: 'pin', title: p.label, detail: 'Show on the map', to: `/?at=${p.lat.toFixed(5)},${p.lon.toFixed(5)}` })),
      ...found.calls.map((c): Item => ({ group: 'Calls', icon: 'calls', title: c.transcript, detail: `${c.tgLabel}, ${clock(c.startedAt)}`, to: `/?call=${c.id}` })),
      ...list,
    ]
  })
  $effect(() => { if (ui.command && dialog && !dialog.open) { text = ''; found = null; at = 0; dialog.showModal() } else if (!ui.command && dialog?.open) dialog.close() })
  $effect(() => {
    const q = text.trim()
    at = 0
    if (q.length < 2) { found = null; busy = false; return }
    const stop = new AbortController()
    busy = true
    const t = setTimeout(async () => {
      try { found = await api<SearchResult>(`/search${query({ q })}`, { signal: stop.signal }); error = '' } catch (e) { if (!stop.signal.aborted) error = message(e) }
      if (!stop.signal.aborted) busy = false
    }, 160)
    return () => { clearTimeout(t); stop.abort() }
  })
  function go(i: Item | undefined) { if (i) { ui.command = false; router.go(i.to) } }
  function key(e: KeyboardEvent) {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      at = (at + (e.key === 'ArrowDown' ? 1 : items.length - 1)) % Math.max(1, items.length)
      dialog?.querySelector(`#cmd-${at}`)?.scrollIntoView({ block: 'nearest' })
    } else if (e.key === 'Enter') { e.preventDefault(); go(items[at]) }
  }
</script>
<dialog bind:this={dialog} aria-label="Search everything" onclose={() => (ui.command = false)} onclick={(e) => { if (e.target === dialog) ui.command = false }}>
  <div class="box">
    <div class="field"><Icon name="search" /><input type="text" placeholder="An address, unit, talkgroup or words said" aria-label="Search" role="combobox" aria-expanded="true" aria-controls="cmd-list" aria-activedescendant="cmd-{at}" bind:value={text} onkeydown={key} /><kbd>Esc</kbd></div>
    <ul id="cmd-list" role="listbox" aria-label="Results">
      {#each items as i, n (n)}
        {#if items[n - 1]?.group !== i.group}<li class="group" role="presentation">{i.group}</li>{/if}
        <li id="cmd-{n}" role="option" aria-selected={n === at}><button tabindex="-1" onmousemove={() => (at = n)} onclick={() => go(i)}><Icon name={i.icon} size={18} /><span class="ellipsis grow">{i.title}</span><span class="dim small">{i.detail}</span></button></li>
      {:else}<li class="none dim">{error || (busy ? 'Searching…' : `Nothing matches "${text}". Try part of a street name or a unit number.`)}</li>{/each}
    </ul>
  </div>
</dialog>
<style>
  dialog { width: min(640px, calc(100vw - 24px)); margin: 10vh auto auto; padding: 0; border: 1px solid var(--line-strong); border-radius: 4px; background: var(--panel); color: var(--ink); box-shadow: var(--shadow); }
  dialog::backdrop { background: #0009; }
  .field { display: flex; align-items: center; gap: 10px; padding: 0 14px; border-bottom: 1px solid var(--line); }
  input { flex: 1; min-width: 0; height: 54px; border: 0; background: none; font-size: 1.125rem; outline: none; }
  kbd { font: 400 0.75rem var(--font-mono); color: var(--ink-2); border: 1px solid var(--line); padding: 2px 5px; }
  ul { list-style: none; margin: 0; padding: 6px; max-height: 60vh; overflow: auto; }
  .group { padding: 10px 10px 4px; font-size: 0.8125rem; color: var(--ink-2); }
  li button { width: 100%; display: flex; align-items: center; gap: 10px; padding: 9px 10px; border: 0; background: none; text-align: left; border-radius: var(--r); min-width: 0; }
  li button .small { flex: none; max-width: 45%; }
  [aria-selected='true'] button { background: var(--ink); color: var(--ground); }
  [aria-selected='true'] .dim { color: inherit; }
  .none { padding: 18px 10px; }
</style>
