<script lang="ts">
  import { onMount } from 'svelte'
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import TgPick from '../../components/TgPick.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import { api, message, post } from '../../lib/api'
  import { ago, bytes, plural } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import { ui } from '../../lib/ui.svelte'
  import { categories, serviceList, services } from '../../lib/vocab'
  interface Size { calls: number; audioBytes: number; batch?: number | null }
  let when = $state('30'), from = $state(''), to = $state(''), tg = $state.raw<string[]>([]), service = $state(''), category = $state(''), keepStarred = $state(true)
  let found = $state.raw<{ size: Size; key: string; body: Record<string, unknown> } | null>(null), busy = $state(false), error = $state(''), undo = $state.raw<{ batch: number; at: number; calls: number } | null>(null)
  const key = $derived(JSON.stringify([when, from, to, tg, service, category, keepStarred]))
  // A count is only good for exactly what was counted.
  const size = $derived(found?.key === key ? found.size : null)
  const refresh = () => api<{ undo: typeof undo }>('/purge').then((r) => (undo = r.undo)).catch(() => {})
  onMount(() => { void refresh() })
  function body(): Record<string, unknown> {
    const time = when === 'range' ? { ...(from ? { from: new Date(from).getTime() } : {}), ...(to ? { to: new Date(to).getTime() } : {}) } : when === 'all' ? {} : { to: Date.now() - Number(when) * 86_400_000 }
    return { ...time, ...(tg.length ? { tg } : {}), ...(service ? { service } : {}), ...(category ? { category } : {}), keepStarred }
  }
  async function count() { busy = true; error = ''; const b = body(), k = key; try { found = { size: await post<Size>('/purge', { ...b, dryRun: true }), key: k, body: b } } catch (e) { error = message(e) } busy = false }
  async function bring(batch: number) { const r = await ui.attempt(() => post<{ calls: number }>('/purge/undo', { batch })); if (r) ui.toast(`${plural(r.calls, 'call')} brought back`); void refresh() }
  async function go() {
    if (!found || !size || !confirm(`Delete ${plural(size.calls, 'call')}? You can undo this for a day.`)) return
    busy = true
    const r = await ui.attempt(() => post<Size>('/purge', { ...found!.body, dryRun: false }))
    busy = false
    if (!r) return
    found = null
    const batch = r.batch
    ui.toast(`${plural(r.calls, 'call')} deleted`, 'good', batch ? { undo: () => void bring(batch) } : {})
    void refresh()
  }
</script>
<section class="stack" id="purge">
  <h3>Delete many calls at once</h3>
  {#if undo}<div class="notice row wrap"><span class="grow">{plural(undo.calls, 'call')} deleted {ago(undo.at, live.now)}.</span><button class="btn sm" onclick={() => bring(undo!.batch)}>Undo</button></div>{/if}
  <Field label="Which calls"><select class="input" bind:value={when}><option value="1">Older than a day</option><option value="7">Older than a week</option><option value="30">Older than 30 days</option><option value="365">Older than a year</option><option value="range">Between two times</option><option value="all">All of them</option></select></Field>
  {#if when === 'range'}<div class="row wrap dates"><Field label="From"><input class="input" type="datetime-local" bind:value={from} /></Field><Field label="Until"><input class="input" type="datetime-local" bind:value={to} /></Field></div>{/if}
  <TgPick value={tg} change={(v) => (tg = v)} label="Only these talkgroups" />
  <Field label="Only this service"><select class="input" bind:value={service}><option value="">Any</option>{#each serviceList as s (s)}<option value={s}>{services[s].name}</option>{/each}</select></Field>
  <Field label="Only this kind of call"><select class="input" bind:value={category}><option value="">Any</option>{#each Object.entries(categories) as [k, c] (k)}<option value={k}>{c.name}</option>{/each}</select></Field>
  <Toggle label="Leave starred calls alone" bind:checked={keepStarred} />
  {#if error}<p class="notice bad" role="alert">{error}</p>{/if}
  <div class="row wrap"><button class="btn" disabled={busy} onclick={count}>{busy ? 'One moment…' : 'Count them'}</button>{#if size}<strong role="status">{size.calls ? `${plural(size.calls, 'call')}, ${bytes(size.audioBytes)} of audio` : 'No calls match'}</strong>{#if size.calls}<button class="btn danger" disabled={busy} onclick={go}><Icon name="trash" size={17} />Delete them</button>{/if}{/if}</div>
</section>
<style>section { padding-top: 6px; } .dates > :global(*) { flex: 1 1 210px; }</style>
