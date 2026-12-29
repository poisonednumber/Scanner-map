<script lang="ts">
  import Field from '../../components/Field.svelte'
  import { api, post } from '../../lib/api'
  import { emptied, suggested, type Pick } from '../../lib/clean'
  import { settings } from '../../lib/config.svelte'
  import { ago, plural } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import type { ProgressInfo, ServerChannel, ServerChannels } from '../../lib/types'
  import { ui } from '../../lib/ui.svelte'
  // Everything on the Discord server, to find what can go and delete it.
  let found = $state.raw<ServerChannels | null>(null), ticked = $state.raw<ReadonlySet<string>>(new Set()), looking = $state(false), deleting = $state(false)
  // The job as it was before this one, which may be a finished one.
  let before: ProgressInfo | undefined
  let text = $state(''), days = $state(30), only = $state(false), at = $state(Date.now())
  async function look() {
    looking = true
    const r = await ui.attempt(() => api<ServerChannels>('/discord/channels'))
    if (r) { found = r; ticked = new Set(); at = Date.now() }
    looking = false
  }
  const all = $derived(found?.channels ?? []), channels = $derived(all.filter((c) => c.kind !== 'group'))
  const why = { gone: 'its talkgroup is no longer in your list', unchosen: "its talkgroup isn't chosen to get a channel", double: 'another channel is used for it', unknown: 'no talkgroup has this name' }
  const fits = (c: ServerChannel, group = '') => (!only || ticked.has(c.id)) && `${c.name} ${group}`.toLowerCase().includes(text.trim().toLowerCase())
  const groups = $derived([{ id: null as string | null, name: 'In no group', inUse: false }, ...all.filter((c) => c.kind === 'group')].map((g) => ({
    id: g.id, name: g.name, isBare: g.id !== null && !channels.some((c) => c.group === g.id), shown: channels.filter((c) => c.group === g.id && fits(c, g.name)),
  })).filter((g) => g.shown.length || (g.isBare && (only ? ticked.has(g.id!) : g.name.toLowerCase().includes(text.trim().toLowerCase())))))
  const picked = $derived(channels.filter((c) => ticked.has(c.id))), going = $derived([...new Set([...emptied(all, ticked), ...all.filter((g) => g.kind === 'group' && ticked.has(g.id)).map((g) => g.id)])])
  const own = $derived(picked.filter((c) => !c.forCalls).length)
  function tick(ids: string[], on: boolean) { const next = new Set(ticked); for (const id of ids) { if (on) next.add(id); else next.delete(id) } ticked = next }
  function suggest(pick: Pick) {
    const ids = suggested(all, pick, days, at)
    tick(ids, true)
    ui.toast(ids.length ? `${plural(ids.length, 'channel')} ticked. Look them over before you delete.` : 'There are none')
  }
  async function remove() {
    const mine = own ? ` ${own === 1 ? 'One of them isn\'t' : `${own.toLocaleString()} of them aren't`} the bot's.` : ''
    const what = [picked.length && plural(picked.length, 'channel'), going.length && plural(going.length, 'group')].filter(Boolean).join(' and ')
    if (!confirm(`Delete ${what}, with every message in them?${mine} This can't be undone.`)) return
    before = live.jobs.discord
    deleting = (await ui.attempt(() => post('/discord/delete-channels', { ids: [...picked.map((c) => c.id), ...going] }))) !== undefined
  }
  $effect(() => { if (deleting && live.jobs.discord !== before && live.jobs.discord?.done) { deleting = false; if (!live.jobs.discord.error) ui.toast(live.jobs.discord.label || 'Channels deleted'); void look() } })
</script>
<div class="stack">
  <p class="small dim">Discord allows 500 channels on a server, groups included. When it's full, talkgroups without a channel can't be posted. A deleted channel is made again if its talkgroup has another call.</p>
  <div class="row wrap"><button type="button" class="btn" disabled={settings.dirty || looking || deleting} onclick={look}>{looking ? 'Asking Discord…' : found ? 'Look again' : 'Look at my channels'}</button>{#if settings.dirty}<span class="small dim">Save your changes first.</span>{:else if found}<strong>{found.used.toLocaleString()} of {found.limit.toLocaleString()} in use</strong>{/if}</div>
  {#if found}
    <div class="stack t"><strong>Tick for me</strong>
      <div class="row wrap"><button type="button" class="btn sm" onclick={() => suggest('stale')}>Out of place</button><button type="button" class="btn sm" onclick={() => suggest('empty')}>Never used</button><button type="button" class="btn sm" onclick={() => suggest('quiet')}>Quiet</button><button type="button" class="btn sm" disabled={!ticked.size} onclick={() => (ticked = new Set())}>Untick all</button></div>
      <span class="small dim">Out of place: no calls go there any more, because the talkgroup is gone, renamed, not chosen or has another channel. Your own channels are never ticked for you.</span></div>
    <Field label="Nothing posted for" hint="What the Quiet button goes by."><select class="input" bind:value={days}>{#each [7, 14, 30, 60, 90, 180] as n (n)}<option value={n}>{n} days</option>{/each}</select></Field>
    <div class="row wrap"><input class="input grow" type="search" placeholder="Search channels and groups" aria-label="Search channels and groups" bind:value={text} /><label class="row small"><input type="checkbox" bind:checked={only} />Only ticked</label></div>
    <div class="list">
      {#each groups as g (g.id)}
        {const ids = $derived(g.isBare ? [g.id!] : g.shown.filter((c) => !c.inUse).map((c) => c.id))}
        <label class="row head"><input type="checkbox" disabled={!ids.length} checked={ids.length > 0 && ids.every((id) => ticked.has(id))} onchange={(e) => tick(ids, e.currentTarget.checked)} /><strong>{g.name}</strong><span class="small dim">{g.isBare ? 'empty' : g.shown.length}</span></label>
        {#each g.shown as c (c.id)}
          <label class="row"><input type="checkbox" disabled={c.inUse} checked={ticked.has(c.id)} onchange={(e) => tick([c.id], e.currentTarget.checked)} /><span><b>{c.kind === 'voice' ? '🔊 ' : '#'}{c.name}</b><span class="small dim about">{c.inUse ? 'The bot posts here' : [c.kind === 'voice' ? '' : c.lastPost ? `Last post ${ago(c.lastPost, at)}` : 'Never used', c.stale && why[c.stale], !c.forCalls && 'not a talkgroup channel'].filter(Boolean).join(' · ')}</span></span></label>
        {/each}
      {:else}<p class="small dim">Nothing fits.</p>{/each}
    </div>
    <div class="row wrap"><button type="button" class="btn danger" disabled={deleting || looking || !(picked.length || going.length)} onclick={remove}>{deleting ? 'Deleting…' : picked.length || !going.length ? `Delete ${plural(picked.length, 'channel')}` : `Delete ${plural(going.length, 'group')}`}</button>{#if picked.length && going.length}<span class="small dim">Also {plural(going.length, 'group')} left empty.</span>{/if}</div>
  {/if}
</div>
<style>
  .t { gap: 5px; } .t strong { font-weight: 500; }
  .list { max-height: 420px; overflow: auto; border: 1px solid var(--line); } .list label { padding: 6px 10px; border-bottom: 1px solid var(--line); overflow-wrap: anywhere; } .head { position: sticky; top: 0; background: var(--well); } .about { display: block; } .grow { flex: 1; min-width: 180px; }
</style>
