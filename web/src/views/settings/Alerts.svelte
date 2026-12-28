<script lang="ts">
  import { onMount } from 'svelte'
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import PhoneAlerts from '../../components/PhoneAlerts.svelte'
  import MapPick from '../../components/MapPick.svelte'
  import State from '../../components/State.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import { api, del, message, post, put } from '../../lib/api'
  import { settings } from '../../lib/config.svelte'
  import { distance } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import { coloursOf, nextColour, placeColours } from '../../lib/places'
  import type { AlertRule, Priority, Service, Talkgroup } from '../../lib/types'
  import { ui } from '../../lib/ui.svelte'
  import { overlays } from '../map/overlays.svelte'
  import { categories, category, priorities, serviceList, services } from '../../lib/vocab'
  let rules = $state.raw<AlertRule[] | null>(null), error = $state(''), edit = $state<AlertRule | null>(null), tgs = $state.raw<Talkgroup[]>([]), form = $state<HTMLElement>()
  const load = () => api<{ rules: AlertRule[] }>('/alert-rules').then((r) => { rules = r.rules; error = '' }).catch((e) => (error = message(e)))
  onMount(() => { void load(); api<{ talkgroups: Talkgroup[] }>('/talkgroups').then((r) => (tgs = r.talkgroups)).catch(() => {}) })
  type Match = AlertRule['match']
  const make = (name = '', match: Partial<Match> = {}): AlertRule => ({ name, enabled: true, match: { keywords: [], categories: [], maxPriority: null, services: [], talkgroups: [], near: null, toneOnly: false, emergencyOnly: false, units: [], ...match }, channels: [], sound: true, cooldownMin: 5 })
  const near = () => ({ lat: live.site?.lat ?? 39.5, lon: live.site?.lon ?? -98.35, radiusM: 1600 })
  const colours = $derived(coloursOf(rules ?? []))
  const templates: [string, () => AlertRule][] = [['Near my home', () => make('Near my home', { near: near() })], ['Life threats', () => make('Life threats', { maxPriority: 'p1' })], ['Fires', () => make('Fires', { categories: ['fire'] })], ['Certain words', () => make('Words I care about')], ['A pager tone', () => make('Pager tones', { toneOnly: true })], ['Emergency button', () => make('Emergency button', { emergencyOnly: true })]]
  const start = (r: AlertRule) => { edit = { colour: colours.get(r.id ?? -1) ?? nextColour(rules ?? []), ...structuredClone($state.snapshot(r)) as AlertRule, match: { ...make().match, ...structuredClone($state.snapshot(r.match)) as Match } }; setTimeout(() => form?.scrollIntoView({ block: 'start' })) }
  const flip = <T,>(l: T[], v: T) => (l.includes(v) ? l.filter((x) => x !== v) : [...l, v])
  const words = (s: string) => s.split(',').map((x) => x.trim()).filter(Boolean)
  function tell(r: AlertRule) {
    const m = r.match, p: string[] = []
    if (m.maxPriority) p.push(m.maxPriority === 'p1' ? 'life threats' : `${priorities[m.maxPriority].name.toLowerCase()} or worse`)
    if (m.categories?.length) p.push(m.categories.map((k) => category(k).name.toLowerCase()).join(' or '))
    if (m.services?.length) p.push(m.services.map((s) => services[s].name).join(' or '))
    if (m.keywords?.length) p.push(`"${m.keywords.join('" or "')}" is said`)
    if (m.units?.length) p.push(`unit ${m.units.join(' or ')}`)
    if (m.talkgroups?.length) p.push(m.talkgroups.map((t) => tgs.find((x) => x.systemId === t.systemId && x.tgid === t.tgid)?.label ?? t.tgid).join(' or '))
    if (m.near) p.push(`within ${distance(m.near.radiusM)} of a place`)
    if (m.toneOnly) p.push('a pager tone sounds')
    if (m.emergencyOnly) p.push('an emergency button is pressed')
    return p.length ? p.join(', and ') : 'Every call'
  }
  async function submit(e: SubmitEvent) { e.preventDefault(); const r = $state.snapshot(edit!) as AlertRule; if ((await ui.attempt(() => (r.id ? put(`/alert-rules/${r.id}`, r) : post('/alert-rules', r)), 'Alert saved')) !== undefined) { edit = null; void load() } }
  const remove = async (r: AlertRule) => { if (confirm(`Delete the alert "${r.name}"?`) && (await ui.attempt(() => del(`/alert-rules/${r.id}`))) !== undefined) void load() }
</script>
<div class="stack">
  <section class="stack here"><h2>On this device</h2><PhoneAlerts list={false} /></section>
  {#if settings.draft}<section class="here"><h2>About Scanner Map itself</h2><Toggle label="Warn admins when something stops working" hint="When speech, the AI, a map service or a recorder is down for three minutes, and again when it's back." bind:checked={settings.draft.notify.problems} /></section>{/if}
  <h2>Your alerts</h2>
  <p class="dim">Turning one off here turns it off for everybody. To leave one out on one phone only, open <a href="/device">This device</a>.</p>
  {#if !rules}<State loading={!error} {error} retry={load} />{:else}
    {#each rules as r (r.id)}<div class="rule">{#if r.match.near}<i class="dot" style:background={colours.get(r.id!)}></i>{/if}<Toggle label={r.name} hint={tell(r)} checked={r.enabled} onchange={(on) => ui.attempt(() => put(`/alert-rules/${r.id}`, { ...r, enabled: on }))} /><span class="grow"></span><button class="btn icon quiet" aria-label="Edit {r.name}" onclick={() => start(r)}><Icon name="edit" size={18} /></button><button class="btn icon quiet" aria-label="Delete {r.name}" onclick={() => remove(r)}><Icon name="trash" size={18} /></button></div>{:else}<p class="dim">No alerts yet. Start from one of these:</p>{/each}
    {#if rules.some((r) => r.match.near)}<Toggle label="Show my alert places on the map" hint="A circle around each, in its own colour, on this device. Only admins see them." checked={overlays.on.places} onchange={() => overlays.toggle('places')} />{/if}
    <div class="row wrap">{#each templates as [n, f] (n)}<button class="btn sm" onclick={() => start(f())}><Icon name="plus" size={15} />{n}</button>{/each}</div>
  {/if}
  {#if edit}
    {const m = $derived(edit.match)}
    <form class="stack edit" bind:this={form} onsubmit={submit}>
      <h3>{edit.id ? 'Change the alert' : 'New alert'}</h3>
      <Field label="Name"><input class="input" required bind:value={edit.name} /></Field>
      <p class="dim">Tell me when all of these are true. Leave out what doesn't matter.</p>
      <Field label="Any of these words is said" hint="Separate with commas."><input class="input" value={m.keywords.join(', ')} onchange={(e) => (m.keywords = words(e.currentTarget.value))} /></Field>
      <Field label="How serious"><select class="input" value={m.maxPriority ?? ''} onchange={(e) => (m.maxPriority = (e.currentTarget.value || null) as Priority | null)}><option value="">Anything</option><option value="p1">Life threats only</option><option value="p2">Serious or worse</option><option value="p3">Minor or worse</option></select></Field>
      <div><p class="name">Kind of call</p><div class="row wrap">{#each Object.entries(categories) as [k, c] (k)}<button type="button" class="btn sm" aria-pressed={m.categories.includes(k)} onclick={() => (m.categories = flip(m.categories, k))}>{c.name}</button>{/each}</div></div>
      <div><p class="name">Service</p><div class="row wrap">{#each serviceList as s (s)}<button type="button" class="btn sm" aria-pressed={m.services.includes(s)} onclick={() => (m.services = flip<Service>(m.services, s))}>{services[s].name}</button>{/each}</div></div>
      <Field label="Units" hint="Separate with commas, like Engine 716, Medic 724."><input class="input" value={m.units.join(', ')} onchange={(e) => (m.units = words(e.currentTarget.value))} /></Field>
      <Field label="Talkgroup"><select class="input" value="" onchange={(e) => { const [s, t] = e.currentTarget.value.split(':').map(Number); if (t && !m.talkgroups.some((x) => x.systemId === s && x.tgid === t)) m.talkgroups = [...m.talkgroups, { systemId: s!, tgid: t }]; e.currentTarget.value = '' }}><option value="">{m.talkgroups.length ? 'Add another' : 'Any'}</option>{#each tgs as t (`${t.systemId}:${t.tgid}`)}<option value="{t.systemId}:{t.tgid}">{t.label} {t.name}</option>{/each}</select></Field>
      {#if m.talkgroups.length}<div class="row wrap">{#each m.talkgroups as t (`${t.systemId}:${t.tgid}`)}<button type="button" class="btn sm" onclick={() => (m.talkgroups = m.talkgroups.filter((x) => x !== t))}>{tgs.find((x) => x.systemId === t.systemId && x.tgid === t.tgid)?.label ?? t.tgid}<Icon name="close" size={14} /><span class="sr">Remove</span></button>{/each}</div>{/if}
      <Toggle label="Close to a place" checked={!!m.near} onchange={(on) => (m.near = on ? near() : null)} />
      {#if m.near}<MapPick lat={m.near.lat} lon={m.near.lon} radiusM={m.near.radiusM} colour={edit.colour} zoom={12} pick={(lat, lon) => (m.near = { ...m.near!, lat, lon })} /><Field label="Within {distance(m.near.radiusM)}"><input type="range" min="200" max="16000" step="100" bind:value={m.near.radiusM} /></Field>
        <div><p class="name">Colour on the map</p><div class="row wrap">{#each placeColours as c (c.hex)}<button type="button" class="btn sm" aria-pressed={edit.colour === c.hex} onclick={() => (edit!.colour = c.hex)}><i class="dot" style:background={c.hex}></i>{c.name}</button>{/each}</div></div>{/if}
      <Toggle label="Only with a pager tone" bind:checked={m.toneOnly} /><Toggle label="Only when an emergency button is pressed" bind:checked={m.emergencyOnly} />
      <h3>Then</h3>
      <Toggle label="Play a sound on open pages" bind:checked={edit.sound} />
      {#each settings.draft?.notify.channels ?? [] as c (c.id)}<Toggle label="Send to {c.name}" checked={edit.channels.includes(c.id)} onchange={() => (edit!.channels = flip(edit!.channels, c.id))} />{:else}<p class="dim small">To get alerts on your phone, <a href="/settings/notify">add a place to send them</a>.</p>{/each}
      <Field label="Quiet time between alerts, in minutes"><input class="input" type="number" min="0" bind:value={edit.cooldownMin} /></Field>
      <div class="row"><button class="btn primary">Save alert</button><button type="button" class="btn" onclick={() => (edit = null)}>Cancel</button></div>
    </form>
  {/if}
</div>
<style>.dot { flex: none; width: 14px; height: 14px; border-radius: 50%; margin-right: 8px; } .here { padding-bottom: 22px; border-bottom: 1px solid var(--line); } .rule { display: flex; align-items: center; padding: 9px 0; border-bottom: 1px solid var(--line); } .edit { padding: 18px; background: var(--panel); border: 1px solid var(--line-strong); gap: 16px; } .name { font-weight: 500; margin-bottom: 6px; }</style>
