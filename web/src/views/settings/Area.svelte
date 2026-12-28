<script lang="ts">
  import { onMount } from 'svelte'
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import Job from '../../components/Job.svelte'
  import MapPick from '../../components/MapPick.svelte'
  import OfflineMap from '../../components/OfflineMap.svelte'
  import { api, message, post, query } from '../../lib/api'
  import { settings } from '../../lib/config.svelte'
  import { dateTime } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import type { County, PlacementAlt } from '../../lib/types'
  import { ui } from '../../lib/ui.svelte'
  let { wizard = false }: { wizard?: boolean } = $props()
  const site = $derived(settings.draft!.site)
  const chosen = $derived(site.counties.length > 0 || site.zoom > 6)
  let q = $state(''), places = $state.raw<PlacementAlt[]>([]), nearby = $state.raw<County[]>([]), error = $state(''), busy = $state(false)
  let status = $state.raw<{ builtAt?: number | null; roads?: number; places?: number } | null>(null)
  const canLocate = 'geolocation' in navigator && isSecureContext
  const zones = Intl.supportedValuesOf('timeZone')
  const loadStatus = () => api<NonNullable<typeof status>>('/geo/status').then((s) => (status = s)).catch(() => {})
  onMount(() => { void loadStatus(); if (chosen) void around(site.lat, site.lon, false); return live.on('progress', (e) => { if (e.data.job === 'area' && e.data.done) void loadStatus() }) })
  let ask = 0
  async function around(lat: number, lon: number, preselect: boolean) {
    const mine = ++ask
    busy = true; error = ''
    try {
      const { counties } = await api<{ counties: County[] }>(`/geo/counties${query({ lat, lon })}`)
      if (mine !== ask) return
      nearby = counties
      if (preselect) site.counties = counties.slice(0, 1)
      if (!counties.length) error = 'No US county here. Calls can still be placed with online lookups.'
    } catch (e) { if (mine === ask) error = message(e) }
    if (mine === ask) busy = false
  }
  function pick(lat: number, lon: number) {
    places = []
    site.lat = Number(lat.toFixed(5)); site.lon = Number(lon.toFixed(5)); site.zoom = Math.max(site.zoom, 11)
    if (wizard || site.timezone === 'UTC') site.timezone = Intl.DateTimeFormat().resolvedOptions().timeZone
    void around(lat, lon, true)
  }
  async function find(e: SubmitEvent) { e.preventDefault(); error = ''; busy = true; try { places = (await api<{ places: PlacementAlt[] }>(`/geo/search${query({ q: q.trim() })}`)).places; if (!places.length) error = `Nothing found for "${q}". Try a town and state, or click the map.` } catch (x) { error = message(x) } busy = false }
  const locate = () => navigator.geolocation.getCurrentPosition((p) => pick(p.coords.latitude, p.coords.longitude), () => (error = "Your browser wouldn't share the location. Search for your town or click the map instead."), { timeout: 10_000 })
  const toggle = (c: County) => { site.counties = site.counties.some((x) => x.fips === c.fips) ? site.counties.filter((x) => x.fips !== c.fips) : [...site.counties, $state.snapshot(c)] }
  const listed = $derived([...nearby, ...site.counties.filter((c) => !nearby.some((n) => n.fips === c.fips))])
</script>
<div class="stack">
  <form class="row wrap" onsubmit={find}><input class="input town" aria-label="Town or ZIP code" placeholder="Your town, like Silver Spring, MD" bind:value={q} /><button class="btn" disabled={busy || !q.trim()}><Icon name="search" size={17} />Find</button>{#if canLocate}<button type="button" class="btn" onclick={locate}><Icon name="locate" size={17} />Use my location</button>{/if}</form>
  {#if places.length}<ul class="found">{#each places as p (p.label + p.lat)}<li><button onclick={() => pick(p.lat, p.lon)}><Icon name="pin" size={17} />{p.label}</button></li>{/each}</ul>{/if}
  {#if error}<p class="notice warn" role="alert">{error}</p>{/if}
  <MapPick lat={chosen ? site.lat : null} lon={chosen ? site.lon : null} zoom={site.zoom} {pick} height={wizard ? 290 : 320} />
  {#if chosen}
    <fieldset class="stack"><legend>Counties to know the streets of</legend>
      {#each listed as c (c.fips)}<label class="row"><input type="checkbox" checked={site.counties.some((x) => x.fips === c.fips)} onchange={() => toggle(c)} />{c.name}, {c.state}</label>{:else}<p class="dim">{busy ? 'Looking up counties…' : 'None nearby.'}</p>{/each}
      <p class="small dim">Tick every county your radio traffic comes from. Fewer is more accurate.</p></fieldset>
  {/if}
  {#if !wizard}
    <Field label="Time zone"><select class="input" bind:value={site.timezone}>{#if !zones.includes(site.timezone)}<option>{site.timezone}</option>{/if}{#each zones as z (z)}<option>{z}</option>{/each}</select></Field>
    <Field label="Starting zoom" hint="How close the map opens. 11 shows a county."><input class="input" type="number" min="3" max="18" step="0.5" bind:value={site.zoom} /></Field>
    <div class="row wrap"><button class="btn" disabled={settings.dirty} onclick={() => ui.attempt(() => post('/geo/build'), 'Getting fresh street data')}><Icon name="redo" size={17} />Refresh street data</button><span class="dim small">{status?.builtAt ? `From ${dateTime(status.builtAt)}${status.roads ? `, ${status.roads.toLocaleString()} streets` : ''}` : 'No street data yet'}</span></div>
    <Job job="area" />
    <h3>Map without internet</h3>
    <OfflineMap disabled={settings.dirty} />
  {/if}
</div>
<style>.town { flex: 1; min-width: 210px; max-width: 420px; } fieldset { border: 0; padding: 0; margin: 0; gap: 8px; } legend { font-weight: 500; padding: 0 0 8px; } .found { list-style: none; margin: 0; padding: 0; border: 1px solid var(--line-strong); max-width: 620px; } .found button { display: flex; gap: 8px; width: 100%; padding: 10px; border: 0; background: var(--panel); text-align: left; } .found button:hover { background: var(--raised); }</style>
