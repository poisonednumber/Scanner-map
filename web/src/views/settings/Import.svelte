<script lang="ts">
  import { onMount } from 'svelte'
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import ServiceMark from '../../components/ServiceMark.svelte'
  import { api, message, post, query } from '../../lib/api'
  import { plural } from '../../lib/format'
  import type { ImportPreview, Service, System, Talkgroup, TgRow } from '../../lib/types'
  import { kinds, serviceList, services } from '../../lib/vocab'
  import { toCsv } from '../../lib/tgcsv'
  let { ondone }: { ondone?: () => void } = $props()
  interface Found { path: string; kind: string; system: string; count: number }
  let found = $state.raw<Found[]>([]), systems = $state.raw<System[]>([]), known = $state(0)
  let way = $state<'rr' | null>(null)
  let error = $state(''), busy = $state(''), done = $state('')
  let preview = $state.raw<ImportPreview | null>(null), source = $state.raw<{ file?: File; text?: string; path?: string; sid?: number } | null>(null)
  let target = $state(''), off = $state.raw<Service[]>([]), text = $state(''), over = $state(false)
  let rr = $state({ username: '', password: '', appKey: '', zip: '' }), counties = $state.raw<{ id: number; name: string; state?: string }[]>([]), rrSystems = $state.raw<{ sid: number; name: string; type?: string }[]>([])
  const refresh = () => Promise.all([api<{ systems: System[] }>('/systems').then((r) => (systems = r.systems)), api<{ talkgroups: Talkgroup[] }>('/talkgroups').then((r) => (known = r.talkgroups.filter((t) => t.name).length))]).catch(() => {})
  onMount(() => { void refresh(); api<{ found: Found[] }>('/import/found').then((r) => (found = r.found)).catch(() => {}); api<{ places: typeof places }>('/geo/zips').then((r) => (places = r.places)).catch(() => {}) })
  async function run<T>(what: string, fn: () => Promise<T>) { busy = what; error = ''; try { return await fn() } catch (e) { error = message(e) } finally { busy = '' } }
  function open(p: ImportPreview | undefined, from: typeof source) {
    if (!p) return
    if (!p.systems.some((s) => s.talkgroups.length)) { error = "No talkgroups were found in that. It should have a number and a name on each line."; return }
    preview = p; source = from; off = []; done = ''
    const s = p.systems[0]!
    target = String(p.match?.systemId ?? (systems.find((x) => (s.key && x.key === s.key) || (s.name && x.name === s.name)) ?? (systems.length === 1 ? systems[0] : undefined))?.id ?? '')
  }
  const file = (f: File | undefined) => f && run('Reading the file…', () => { const d = new FormData(); d.append('file', f); return api<ImportPreview>('/import/preview', { method: 'POST', body: d }) }).then((p) => open(p, { file: f }))
  interface Area { name: string; systems: { sid: number; name: string; kind: string; city: string }[] }
  let places = $state.raw<{ zip: string; county: string; state: string }[]>([]), areas = $state.raw<Area[]>([]), zip = $state('')
  /** RadioReference's list of radio systems for each county, one after another: the site asks for a slow pace. */
  const look = (zips: string[]) => run('Asking RadioReference…', async () => { areas = []; for (const z of zips) { const a = await api<Area>(`/import/online${query({ zip: z })}`); areas = [...areas, a] } if (!areas.some((a) => a.systems.length)) throw new Error('RadioReference lists no radio systems there. Try another ZIP code.') })
  const online = (sid: number) => run('Getting the talkgroups…', () => post<ImportPreview>('/import/preview', { sid })).then((p) => open(p, { sid }))
  /** The list put right, for use in other programs too. */
  function saveFixed() { const a = document.createElement('a'); a.href = URL.createObjectURL(new Blob([toCsv(rows)], { type: 'text/csv' })); a.download = 'talkgroups.csv'; a.click(); setTimeout(() => URL.revokeObjectURL(a.href), 5000) }
  /** Ctrl+V works anywhere on this screen, except in a field that wants the text itself. */
  function onpaste(e: ClipboardEvent) {
    if (preview || busy || (e.target instanceof HTMLElement && e.target.closest('input, textarea, [contenteditable]'))) return
    const files = e.clipboardData?.files
    if (files?.length) { e.preventDefault(); void file(files[0]); return }
    const pasted = e.clipboardData?.getData('text/plain') ?? ''
    if (pasted.trim()) { e.preventDefault(); text = pasted; void paste() }
  }
  const paste = () => run('Reading…', () => post<ImportPreview>('/import/preview', { text })).then((p) => open(p, { text }))
  const local = (f: Found) => run('Reading…', () => post<ImportPreview>('/import/preview', { path: f.path })).then((p) => open(p, { path: f.path }))
  const ask = <T,>(op: string, extra: object) => post<T>('/import/rr', { username: rr.username, password: rr.password, ...(rr.appKey ? { appKey: rr.appKey } : {}), op, ...extra })
  const findSystems = (countyId: number) => run('Looking up systems…', () => ask<{ systems: typeof rrSystems }>('systems', { countyId })).then((r) => { if (r) { rrSystems = r.systems; if (!r.systems.length) error = 'No trunked systems are listed for that county.' } })
  const signIn = (e: SubmitEvent) => { e.preventDefault(); rrSystems = []; void run('Signing in…', () => ask<{ counties: typeof counties }>('counties', { zip: rr.zip })).then((r) => { if (!r) return; counties = r.counties; if (r.counties.length === 1) return findSystems(r.counties[0]!.id) }) }
  const getSystem = (sid: number) => run('Getting talkgroups…', () => ask<ImportPreview>('talkgroups', { sid })).then((p) => open(p, null))
  const rows = $derived(preview?.systems.flatMap((s) => s.talkgroups) ?? [])
  const of = (r: TgRow): Service => r.service ?? 'other'
  const picked = $derived(rows.filter((r) => !off.includes(of(r))))
  async function apply() {
    const r = await run('Importing…', async () => {
      let added = 0, updated = 0
      const send = async (body: FormData | object) => { const x = await api<{ added: number; updated: number }>('/import/apply', { method: 'POST', body }); added += x.added; updated += x.updated }
      const to = target ? { systemId: Number(target) } : null
      // Everything from one source goes back as it came; a choice of rows goes as a table.
      if (source && !off.length) {
        if (source.file) { const d = new FormData(); d.append('file', source.file); if (to) d.append('systemId', target); await send(d) } else await send({ ...source, ...to })
      } else for (const s of preview!.systems) { const some = s.talkgroups.filter((t) => !off.includes(of(t))); if (some.length) await send({ text: toCsv(some), ...(to ?? (s.key ? { systemKey: s.key } : { systemName: s.name || 'My system' })) }) }
      return { added, updated }
    })
    if (r) { done = `${plural(r.added, 'talkgroup')} added, ${r.updated} updated.`; preview = null; rr.password = ''; way = null; void refresh(); ondone?.() }
  }
</script>
<svelte:window {onpaste} />
<div class="stack">
  {#if done}<p class="notice good" role="status">{done}</p>{:else if known}<p class="notice good">{plural(known, 'talkgroup')} already {known === 1 ? 'has' : 'have'} a name, sent by your recorder or imported before.</p>{/if}
  {#if error}<p class="notice bad" role="alert">{error}</p>{/if}
  {#if preview}
    <h3>{plural(rows.length, 'talkgroup')} found{preview.systems[0]?.name ? ` in ${preview.systems[0].name}` : ''}</h3>
    {#if preview.match}<p class="notice good">This is the right list: it has {preview.match.known} of the {plural(preview.match.heard, 'talkgroup')} you've received so far.</p>{:else if preview.mismatch}<p class="notice bad" role="alert">This may be another radio system's list: it has few or none of the talkgroups you've received. Check that you opened the right one.</p>{/if}
    {#if preview.notes?.length}<div class="notice"><p><strong>Put right</strong></p><ul>{#each preview.notes as n (n)}<li>{n}</li>{/each}</ul><button class="btn sm" onclick={saveFixed}>Save the corrected list</button></div>{/if}
    <fieldset><legend>Which to add</legend>{#each serviceList as s (s)}{const n = $derived(rows.filter((r) => of(r) === s).length)}{#if n}<label class="row"><input type="checkbox" checked={!off.includes(s)} onchange={() => (off = off.includes(s) ? off.filter((x) => x !== s) : [...off, s])} /><ServiceMark service={s} />{services[s].name} <span class="dim num">{n}</span></label>{/if}{/each}</fieldset>
    <Field label="Add to this radio system" hint={systems.length ? '' : 'Systems appear here once a recorder sends a call.'}><select class="input" bind:value={target}><option value="">{preview.systems[0]?.name ? `A new one: ${preview.systems[0].name}` : 'A new one'}</option>{#each systems as s (s.id)}<option value={String(s.id)}>{s.name || s.key}</option>{/each}</select></Field>
    <div class="table"><table><thead><tr><th>Number</th><th>Short name</th><th>Full name</th><th>Service</th></tr></thead><tbody>{#each picked.slice(0, 100) as r (r.tgid + r.label)}<tr><td class="num">{r.tgid}</td><td>{r.label}</td><td>{r.name}</td><td>{services[of(r)].name}</td></tr>{/each}</tbody></table></div>
    {#if picked.length > 100}<p class="small dim">and {picked.length - 100} more</p>{/if}
    <div class="row"><button class="btn primary" disabled={!!busy || !picked.length} onclick={apply}>{busy || `Add ${plural(picked.length, 'talkgroup')}`}</button><button class="btn" onclick={() => (preview = null)}>Choose another list</button></div>
  {:else}
    {#each found as f (f.path)}<div class="hit"><div class="grow"><strong>{f.system || 'Talkgroup list'}</strong>, {plural(f.count, 'talkgroup')}<p class="small dim path">Found in {kinds[f.kind] ?? 'a file'}: {f.path}</p></div><button class="btn primary" disabled={!!busy} onclick={() => local(f)}>Use this</button></div>{/each}
    <section class="box">
      <h3>{found.length ? 'Or get them from RadioReference' : 'Get them from RadioReference'}</h3>
      <div class="row wrap">
        {#if places.length}<button class="btn primary" disabled={!!busy} onclick={() => look(places.map((p) => p.zip))}>Find radio systems in {places.map((p) => `${p.county}, ${p.state}`).join(' and ')}</button>{/if}
        <form class="row" onsubmit={(e) => { e.preventDefault(); void look([zip]) }}><label class="row"><span class="dim">{places.length ? 'or by ZIP code' : 'ZIP code'}</span><input class="input zip" inputmode="numeric" pattern={'[0-9]{5}'} title="Five digits" maxlength="5" autocomplete="postal-code" required bind:value={zip} /></label><button class={['btn', { primary: !places.length }]} disabled={!!busy}>Find</button></form>
        {#if busy}<span class="dim" role="status">{busy}</span>{/if}
      </div>
      {#each areas as a (a.name)}{#if a.systems.length}<h4>{a.name}</h4><ul class="systems">{#each a.systems as s (s.sid)}<li><div class="grow"><strong>{s.name}</strong> <span class="small dim">{s.kind}{s.city && s.city !== 'Various' ? `, ${s.city}` : ''}</span></div><button class="btn sm" disabled={!!busy} aria-label="Get the talkgroups of {s.name}" onclick={() => online(s.sid)}>Get talkgroups</button></li>{/each}</ul>{/if}{/each}
    </section>
    <label class={['drop', { over }]} ondragover={(e) => { e.preventDefault(); over = true }} ondragleave={() => (over = false)} ondrop={(e) => { e.preventDefault(); over = false; void file(e.dataTransfer?.files[0]) }}><Icon name="download" size={26} /><span>Or drop in a list you have, or click to choose it</span><span class="small dim">Excel, CSV, text or an SDRTrunk playlist. If the format is off, it's put right.</span><input type="file" accept=".csv,.xml,.txt,.tsv,.xlsx,.xls,.ods,.html,.htm" onchange={(e) => { void file(e.currentTarget.files?.[0]); e.currentTarget.value = '' }} /></label>
    <details ontoggle={(e) => (way = e.currentTarget.open ? 'rr' : null)}><summary>Sign in with RadioReference premium instead</summary></details>
    {#if way === 'rr'}
      <form class="stack" onsubmit={signIn}><p class="dim">Needs a RadioReference premium account. Your sign-in is used once to get the list and isn't saved.</p>
        <Field label="RadioReference name"><input class="input" autocomplete="off" required bind:value={rr.username} /></Field><Field label="Password"><input class="input" type="password" autocomplete="off" required bind:value={rr.password} /></Field><Field label="ZIP code of the area"><input class="input" inputmode="numeric" pattern="\d{5}" title="Five digits" required bind:value={rr.zip} /></Field>
        <details><summary>I have my own app key</summary><Field label="App key"><input class="input" autocomplete="off" bind:value={rr.appKey} /></Field></details><div><button class="btn primary" disabled={!!busy}>Find systems</button></div></form>
      {#if counties.length > 1}<div class="row wrap">{#each counties as c (c.id)}<button class="btn sm" onclick={() => findSystems(c.id)}>{c.name}{c.state ? `, ${c.state}` : ''}</button>{/each}</div>{/if}
      {#each rrSystems as s (s.sid)}<div class="hit"><div class="grow"><strong>{s.name}</strong><p class="small dim">{s.type ?? ''}</p></div><button class="btn" disabled={!!busy} onclick={() => getSystem(s.sid)}>Get talkgroups</button></div>{/each}
    {/if}
  {/if}
</div>
<style>
  .zip { width: 9ch; } .notice ul { margin: 4px 0 10px; padding-left: 20px; }
  .box { display: grid; gap: 12px; padding: 18px 20px; background: var(--panel); border: 1px solid var(--line-strong); max-width: 700px; } .box h3, .box h4 { margin: 0; }
  .systems { list-style: none; margin: 0; padding: 0; } .systems li { display: flex; gap: 12px; align-items: center; padding: 8px 0; border-top: 1px solid var(--line); }
  fieldset { border: 0; margin: 0; padding: 0; display: flex; flex-wrap: wrap; gap: 8px 20px; } legend { font-weight: 500; padding: 0 0 6px; } .table { max-height: 320px; overflow: auto; border: 1px solid var(--line); padding: 0 10px; }
  .hit { display: flex; gap: 12px; align-items: center; padding: 12px 14px; background: var(--panel); border: 1px solid var(--line-strong); max-width: 700px; } .path { overflow-wrap: anywhere; }
  .drop { position: relative; display: grid; justify-items: center; gap: 5px; padding: 32px; border: 2px dashed var(--line-strong); max-width: 620px; text-align: center; } .drop.over { background: var(--raised); border-color: var(--ink); } .drop input { position: absolute; inset: 0; opacity: 0; cursor: pointer; } .drop:focus-within { outline: 2px solid var(--link); }
</style>
