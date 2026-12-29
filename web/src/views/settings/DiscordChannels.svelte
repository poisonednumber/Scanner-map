<script lang="ts">
  import { api, post } from '../../lib/api'
  import Field from '../../components/Field.svelte'
  import TgPick from '../../components/TgPick.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import { settings } from '../../lib/config.svelte'
  import { plural } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import { problems } from '../../lib/problems.svelte'
  import type { ChannelPlan, Talkgroup } from '../../lib/types'
  import { ui } from '../../lib/ui.svelte'
  import { serviceList, services } from '../../lib/vocab'
  // Which talkgroups get a Discord channel, and how those channels are kept in order.
  const d = $derived(settings.draft!.notify.discord), o = $derived(d.organize)
  let areas = $state.raw<string[]>([])
  void api<{ talkgroups: Talkgroup[] }>('/talkgroups').then((r) => (areas = [...new Set(r.talkgroups.map((t) => t.area).filter(Boolean))].toSorted()), () => {})
  const flip = (l: string[], v: string) => (l.includes(v) ? l.filter((x) => x !== v) : [...l, v])
  const isNothing = $derived(o.pick === 'some' && !o.areas.length && !o.services.length && !o.talkgroups.length)

  let plan = $state.raw<ChannelPlan | null>(null), skip = $state.raw<string[]>([]), looking = $state(false), working = $state(false)
  const ticked = $derived(plan?.changes.filter((c) => !skip.includes(c.id)) ?? [])
  const isTidy = $derived(!!plan && !plan.changes.length && !plan.reorder.length)
  async function look() { looking = true; skip = []; plan = (await ui.attempt(() => api<ChannelPlan>('/discord/organize'))) ?? null; looking = false }
  async function organize() {
    const ids = ticked.map((c) => c.id)
    working = (await ui.attempt(() => post('/discord/organize', { ids }))) !== undefined
    if (working) plan = null
  }
  $effect(() => { if (working && live.jobs.discord?.done) { working = false; if (!live.jobs.discord.error) ui.toast('Channels organized'); void problems.load() } })
  // What was shown no longer holds once a setting changes.
  $effect(() => { if (settings.dirty) plan = null })
</script>
<div class="stack">
  <Field label="Which talkgroups get a channel"><select class="input" bind:value={o.pick}><option value="all">All of them</option><option value="some">Only the ones I choose</option></select></Field>
  {#if o.pick === 'some'}
    {#if areas.length}<div class="stack t"><strong>From these areas</strong><div class="row wrap">{#each areas as a (a)}<button type="button" class="btn sm" aria-pressed={o.areas.includes(a)} onclick={() => (o.areas = flip(o.areas, a))}>{a}</button>{/each}</div></div>{/if}
    <div class="stack t"><strong>Of these services</strong><div class="row wrap">{#each serviceList as s (s)}<button type="button" class="btn sm" aria-pressed={o.services.includes(s)} onclick={() => (o.services = flip(o.services, s))}>{services[s].name}</button>{/each}</div><span class="small dim">Choose areas and services to get only what fits both.</span></div>
    <TgPick label="And always these" none="None" value={o.talkgroups} change={(v) => (o.talkgroups = v)} />
    {#if isNothing}<p class="notice small">Nothing is chosen, so no talkgroup gets a channel.</p>{/if}
    <p class="small dim">Channels that are there already stay, but get no new calls if they aren't chosen.</p>
  {/if}
  <Field label="Group those channels by" hint={d.talkgroupGroups.startsWith('area') ? 'The area each talkgroup has under Talkgroups, or its radio system if it has none. Channels you have move when you save, and groups left empty are removed.' : 'Channels you have move when you save, and groups left empty are removed.'}><select class="input" bind:value={d.talkgroupGroups}><option value="area">County or area</option><option value="service">Service: police, fire, EMS</option><option value="area_service">County and service, such as Montgomery Fire</option><option value="system">Radio system</option></select></Field>
  {#if d.talkgroupGroups === 'area' && o.order !== 'service'}<p class="small dim">Discord can't put a group inside a group. To keep police, fire and EMS together within each county, <button type="button" class="link" onclick={() => (o.order = 'service')}>order channels by service</button>.</p>{/if}
  <Field label="Channel names" hint="Used for new channels. Press Organize now to rename the ones you have."><select class="input" bind:value={o.names}><option value="label">Short name, such as fire-disp</option><option value="name">Full name, such as fire-dispatch-north</option><option value="number">Number first, such as 4005-fire-disp</option></select></Field>
  <Toggle label="Service symbol in front of the name" hint="🚒 🚓 🚑" bind:checked={o.icons} />
  <Field label="Order of channels" hint={o.order === 'off' ? '' : "Checked every hour. Channels you made yourself keep their place. With county and service groups, each county's groups are kept together."}><select class="input" bind:value={o.order}><option value="off">Leave it to me</option><option value="service">By service: police, fire, EMS</option><option value="name">By name</option><option value="number">By talkgroup number</option><option value="dispatch">Dispatch first, then by name</option></select></Field>
  <Field label="Groups to keep at the top" hint="One on each line, in the order you want. Your own groups count too, such as Rules. Checked every hour."><textarea class="input" rows="3" value={o.pinned.join('\n')} onchange={(e) => (o.pinned = e.currentTarget.value.split('\n').map((l) => l.trim()).filter(Boolean))}></textarea></Field>
  <Field label="Put quiet channels aside" hint="They wait in a group called Quiet channels and come back with their next call."><select class="input" bind:value={o.quietDays}><option value={0}>Never</option><option value={3}>After 3 days without a call</option><option value={7}>After a week</option><option value={14}>After 2 weeks</option><option value={30}>After a month</option>{#if ![0, 3, 7, 14, 30].includes(o.quietDays)}<option value={o.quietDays}>After {o.quietDays} days</option>{/if}</select></Field>

  <div class="row wrap"><button type="button" class="btn" disabled={settings.dirty || looking || working} onclick={look}>{looking ? 'Looking…' : 'Organize now'}</button><span class="small dim">{settings.dirty ? 'Save your changes first.' : 'Shows what would change. Nothing happens until you say so.'}</span></div>
  {#if isTidy}<p class="notice good" role="status">Everything is where it belongs.</p>
  {:else if plan}
    <div class="stack plan" role="region" aria-label="What would change">
      {#if plan.changes.length}<strong>{plural(plan.changes.length, 'channel')} to change</strong>
        <ul>{#each plan.changes as c (c.id)}<li><label class="row"><input type="checkbox" checked={!skip.includes(c.id)} onchange={() => (skip = flip(skip, c.id))} /><span><b>#{c.name}</b>{#if c.rename}<span class="dim as">becomes</span><b>#{c.rename}</b>{/if}{#if c.to}<span class="small dim to">{c.from ?? 'No group'} → {c.to}</span>{/if}</span></label></li>{/each}</ul>{/if}
      {#if plan.reorder.length}<p class="small">Put in order: {plan.reorder.join(', ')}</p>{/if}
      {#if plan.remove.length}<p class="small">Removed if left empty: {plan.remove.join(', ')}</p>{/if}
      <div class="row wrap"><button type="button" class="btn primary" disabled={!ticked.length && !plan.reorder.length} onclick={organize}>{ticked.length ? `Change ${plural(ticked.length, 'channel')}` : 'Put them in order'}</button><button type="button" class="btn" onclick={() => (plan = null)}>Cancel</button></div>
    </div>
  {/if}
</div>
<style>
  .t { gap: 5px; } .t strong { font-weight: 500; }
  .plan { padding-top: 12px; border-top: 1px solid var(--line); } ul { margin: 0; padding: 0; list-style: none; max-height: 340px; overflow: auto; } li { border-bottom: 1px solid var(--line); } li label { padding: 7px 0; overflow-wrap: anywhere; } .to { display: block; } .as { margin: 0 5px; } .link { padding: 0; border: 0; background: none; color: inherit; font: inherit; text-decoration: underline; text-underline-offset: 3px; }
</style>
