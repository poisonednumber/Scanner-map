<script lang="ts">
  import type { Snippet } from 'svelte'
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import Section from '../../components/Section.svelte'
  import TgPick from '../../components/TgPick.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import { settings } from '../../lib/config.svelte'
  import type { DiscordFeed, DiscordInfo } from '../../lib/types'
  import { serviceList, services } from '../../lib/vocab'
  // Channels somebody made that get only what fits.
  let { info, roles }: { info: DiscordInfo | null; roles: Snippet<[string[], (v: string[]) => void, string]> } = $props()
  const d = $derived(settings.draft!.notify.discord)
  const texts = $derived(info?.channels.filter((c) => c.kind === 'text') ?? [])
  /** The one that was just added starts open. */
  let fresh = $state(-1)
  const flip = (l: string[], v: string) => (l.includes(v) ? l.filter((x) => x !== v) : [...l, v])
  const words = (s: string) => s.split(',').map((x) => x.trim()).filter(Boolean)
  const quiet = (q: string) => { const [a = '', b = ''] = q.split('-'); return { a, b } }
  const what: Record<string, string> = { incidents: 'Incidents', calls: 'Calls', both: 'Incidents and calls' }
  const says = (f: DiscordFeed) => {
    if (!f.enabled) return 'Off'
    const room = texts.find((c) => c.id === f.channelId)?.name
    return `${what[f.what] ?? f.what}${room ? ` to #${room}` : f.channelId ? '' : ', no channel chosen yet'}`
  }
</script>
<p class="dim small">For example, only fires in one channel, and only life threats in another.</p>
{#each d.feeds as f, i (i)}{const q = $derived(quiet(f.quietHours))}
  <Section title={f.name || `Extra channel ${i + 1}`} now={says(f)} open={fresh === i}>
    <div class="row"><Toggle label="Post to this channel" bind:checked={f.enabled} /><span class="grow"></span><button class="btn icon quiet" aria-label="Remove {f.name || `extra channel ${i + 1}`}" onclick={() => { fresh = -1; d.feeds = d.feeds.filter((_, n) => n !== i) }}><Icon name="trash" size={18} /></button></div>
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
  </Section>{/each}
<div><button class="btn sm" onclick={() => { fresh = d.feeds.length; d.feeds = [...d.feeds, { name: '', enabled: true, channelId: '', what: 'incidents', services: [], talkgroups: [], keywords: [], maxPriority: '', pingRoles: [], quietHours: '' }] }}><Icon name="plus" size={15} />Add a channel</button></div>
<style>.t { gap: 5px; } .t strong { font-weight: 500; } .time { width: auto; }</style>
