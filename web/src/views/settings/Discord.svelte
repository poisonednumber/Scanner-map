<script lang="ts">
  import { onMount } from 'svelte'
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import Test from '../../components/Test.svelte'
  import TgPick from '../../components/TgPick.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import Job from '../../components/Job.svelte'
  import { api, message, post } from '../../lib/api'
  import { live } from '../../lib/live.svelte'
  import { settings } from '../../lib/config.svelte'
  import { plural } from '../../lib/format'
  import type { DiscordInfo } from '../../lib/types'
  import { ui } from '../../lib/ui.svelte'
  import { serviceList, services } from '../../lib/vocab'
  const d = $derived(settings.draft!.notify.discord)
  const links = $derived(d.audio === 'link' || d.audio === 'both'), site = $derived(settings.draft!.web.publicUrl)
  let info = $state.raw<DiscordInfo | null>(null), error = $state(''), busy = $state(false)
  async function load() { busy = true; try { info = await api<DiscordInfo>('/discord/info'); error = '' } catch (e) { error = message(e) } busy = false }
  onMount(() => { void load() })
  async function connect() { if ((await ui.attempt(async () => { await settings.save(); return true }, 'Saved')) !== undefined) await load() }
  const old = $derived(info?.old ?? [])
  let removing = $state(false)
  async function removeOld() {
    if (!confirm(`Delete ${plural(old.length, 'channel')} of the old bot, with every message in them? This can't be undone.`)) return
    removing = (await ui.attempt(() => post('/discord/remove-old', { ids: old.map((c) => c.id) }))) !== undefined
  }
  $effect(() => { if (removing && live.jobs.discord?.done) { removing = false; void load() } })
  const texts = $derived(info?.channels.filter((c) => c.kind === 'text') ?? [])
  const flip = (l: string[], v: string) => (l.includes(v) ? l.filter((x) => x !== v) : [...l, v])
  const words = (s: string) => s.split(',').map((x) => x.trim()).filter(Boolean)
  const quiet = (q: string) => { const [a = '', b = ''] = q.split('-'); return { a, b } }
</script>
{#snippet roles(value: string[], set: (v: string[]) => void, empty: string)}
  {#if info?.roles.length}<div class="row wrap">{#each info.roles as r (r.id)}<button type="button" class="btn sm" aria-pressed={value.includes(r.id)} onclick={() => set(flip(value, r.id))}>{r.name}</button>{/each}</div>{:else}<p class="small dim">{empty}</p>{/if}
{/snippet}
<div class="stack">
  <p class="dim">A bot for your own Discord server: it posts calls and incidents, answers commands and plays live audio.</p>
  <Toggle label="Use the Discord bot" bind:checked={d.enabled} />
  <h3>Connect it</h3>
  <ol class="small"><li>Open <a href="https://discord.com/developers/applications" target="_blank" rel="noopener noreferrer">Discord's developer page</a>, make a new application, and copy the token shown under Bot.</li><li>Paste it here and save.</li><li>Use the invite button that appears to add the bot to your server.</li></ol>
  <Field label="Bot token"><input class="input" type="password" autocomplete="off" bind:value={d.botToken} /></Field>
  <Field label="Server ID" hint="Turn on developer mode in Discord, right-click your server, then Copy Server ID."><input class="input" inputmode="numeric" bind:value={d.guildId} /></Field>
  <div class="row wrap">{#if settings.dirty}<button class="btn primary" disabled={settings.saving || busy} onclick={connect}>Save and connect</button>{:else}<button class="btn" disabled={busy} onclick={load}>{busy ? 'Asking Discord…' : 'Check again'}</button>{/if}<Test what="discord" body={() => $state.snapshot(d)} /></div>
  {#if error}<p class="notice bad" role="alert">{error}</p>
  {:else if info?.ok}<div class="notice good"><p>Connected as <strong>{info.bot}</strong>{info.guild ? ` in ${info.guild}` : ''}.</p>{#if info.voice}<p class="small">In the voice channel {info.voice.channel}, {plural(info.voice.listening, 'person', 'people')} listening.</p>{/if}</div>
  {:else if info?.message}<p class="notice">{info.message}</p>{/if}
  {#if info?.inviteUrl && /^https:\/\/discord\.com\//.test(info.inviteUrl)}<div><a class={['btn', { primary: !info.guild }]} href={info.inviteUrl} target="_blank" rel="noopener noreferrer">{info.guild ? 'Invite to another server' : 'Add the bot to your server'}</a></div>{/if}

  {#if old.length}
    <h3>Channels from the old bot</h3>
    <p>{plural(old.length, 'channel')} made by Scanner Map 1.0 or 2.0. The ones you still hear are used again, with their history. To start fresh, delete them all. Channels you made yourself are never touched.</p>
    <details><summary>Show them</summary><p class="small mono">{old.map((c) => `#${c.name}`).join('  ')}</p></details>
    <div><button class="btn danger" disabled={removing} onclick={removeOld}>Delete {plural(old.length, 'old channel')}</button></div>
  {/if}
  <Job job="discord" />

  {#if d.enabled}
    <h3>What it does by itself</h3>
    <Toggle label="One live message per open incident" bind:checked={d.incidentChannel} />
    {#if d.incidentChannel}<Toggle label="A thread under each incident" hint="With its calls and what units report." bind:checked={d.incidentThreads} />{/if}
    <Toggle label="Post alerts" bind:checked={d.alertsChannel} /><Toggle label="Hourly summary" bind:checked={d.summaryChannel} />
    <Toggle label="A channel for every talkgroup" hint="Posts every call. Busy systems make a lot of messages." bind:checked={d.talkgroupChannels} />
    <Field label="Audio of posted calls" hint={links && !site ? 'Links need the public address of your website, under Website. Until then the file is posted.' : links ? 'Anyone who has a link can play that clip, without an account. Nothing else opens with it.' : ''}><select class="input" bind:value={d.audio}><option value="link">A link to play it</option><option value="file">The audio file</option><option value="both">Both</option><option value="off">Neither</option></select></Field>
    <Toggle label="Add a small map picture" bind:checked={d.mapImages} />

    <h3>How messages look</h3>
    <Field label="Posted calls"><select class="input" bind:value={d.messageStyle}><option value="spaced">Each talker apart, with room between</option><option value="compact">Compact, a line for each talker</option></select></Field>
    {#if d.messageStyle !== 'compact'}<Toggle label="Time and length for each talker" bind:checked={d.showTimes} />{/if}
    <Field label="Signal quality" hint="How much of the voice came through whole. Shown when your recorder tells it."><select class="input" bind:value={d.signalNote}><option value="poor">Only when it's weak or poor</option><option value="always">Always</option><option value="off">Never</option></select></Field>
    {#if d.commands}<Toggle label="Ask AI button under posted calls" bind:checked={d.askButton} />{/if}
    {#if d.summaryChannel || d.commands}
      <Field label="Summary"><select class="input" bind:value={d.summaryStyle}><option value="full">Details, units and links</option><option value="short">Short, a line for each</option></select></Field>
      <Field label="Most things in the summary" hint="Fewer are shown when they don't all fit in one message."><select class="input" bind:value={d.summaryStories}>{#each [3, 4, 5, 6, 8, 10] as n (n)}<option value={n}>{n}</option>{/each}</select></Field>
    {/if}
    <h3>Commands and voice</h3>
    <Toggle label="Answer commands" hint="Such as /map, /units, /search and /listen." bind:checked={d.commands} /><Toggle label="Play live audio in a voice channel" bind:checked={d.voice} />
    {#if d.commands}<div class="stack t"><strong>Who may change things with commands</strong>{@render roles(d.managerRoles, (v) => (d.managerRoles = v), 'People who manage the server always can. Connect the bot to choose more roles.')}</div>{/if}

    <h3>Channels with only what fits</h3>
    <p class="dim small">For example, only fires in one channel, and only life threats in another.</p>
    {#each d.feeds as f, i (i)}{const q = $derived(quiet(f.quietHours))}
      <div class="box stack">
        <div class="row"><Toggle label={f.name || `Feed ${i + 1}`} bind:checked={f.enabled} /><span class="grow"></span><button class="btn icon quiet" aria-label="Remove {f.name || `feed ${i + 1}`}" onclick={() => (d.feeds = d.feeds.filter((_, n) => n !== i))}><Icon name="trash" size={18} /></button></div>
        <Field label="Feed name"><input class="input" bind:value={f.name} /></Field>
        {#if texts.length}<Field label="Channel"><select class="input" bind:value={f.channelId}><option value="">Choose a channel</option>{#each texts as c (c.id)}<option value={c.id}># {c.name}</option>{/each}{#if f.channelId && !texts.some((c) => c.id === f.channelId)}<option value={f.channelId}>{f.channelId}, not found</option>{/if}</select></Field>
        {:else}<Field label="Channel ID" hint="Connect the bot to pick from a list."><input class="input" inputmode="numeric" bind:value={f.channelId} /></Field>{/if}
        <Field label="Post"><select class="input" bind:value={f.what}><option value="incidents">Incidents</option><option value="calls">Calls</option><option value="both">Both</option></select></Field>
        <div class="stack t"><strong>Services</strong><div class="row wrap">{#each serviceList as s (s)}<button type="button" class="btn sm" aria-pressed={f.services.includes(s)} onclick={() => (f.services = flip(f.services, s))}>{services[s].name}</button>{/each}</div><span class="small dim">None chosen means all of them.</span></div>
        <TgPick value={f.talkgroups} change={(v) => (f.talkgroups = v)} />
        <Field label="Only when these words are said" hint="Separate with commas."><input class="input" value={f.keywords.join(', ')} onchange={(e) => (f.keywords = words(e.currentTarget.value))} /></Field>
        <Field label="Least serious to post"><select class="input" bind:value={f.maxPriority}><option value="">Anything</option><option value="p1">Life threats only</option><option value="p2">Serious or worse</option><option value="p3">Minor or worse</option></select></Field>
        <div class="stack t"><strong>Ping these roles</strong>{@render roles(f.pingRoles, (v) => (f.pingRoles = v), 'Connect the bot to choose roles.')}</div>
        {#if f.pingRoles.length}<Toggle label="No pings at night" hint="Messages still arrive, without a sound." checked={!!f.quietHours} onchange={(on) => (f.quietHours = on ? '22:00-07:00' : '')} />
          {#if f.quietHours}<div class="row wrap"><label class="row">From<input class="input time" type="time" value={q.a} onchange={(e) => (f.quietHours = `${e.currentTarget.value || '22:00'}-${q.b}`)} /></label><label class="row">to<input class="input time" type="time" value={q.b} onchange={(e) => (f.quietHours = `${q.a}-${e.currentTarget.value || '07:00'}`)} /></label></div>{/if}{/if}
      </div>{/each}
    <div><button class="btn sm" onclick={() => (d.feeds = [...d.feeds, { name: '', enabled: true, channelId: '', what: 'incidents', services: [], talkgroups: [], keywords: [], maxPriority: '', pingRoles: [], quietHours: '' }])}><Icon name="plus" size={15} />Add a channel</button></div>
  {/if}
</div>
<style>.box { padding: 14px; background: var(--panel); border: 1px solid var(--line); max-width: 600px; } .t { gap: 5px; } .t strong { font-weight: 500; } .time { width: auto; } ol { margin: 0; padding-left: 20px; display: grid; gap: 4px; }</style>
