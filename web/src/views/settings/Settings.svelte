<script lang="ts">
  import { onMount } from 'svelte'
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import State from '../../components/State.svelte'
  import TgPick from '../../components/TgPick.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import { settings } from '../../lib/config.svelte'
  import { live } from '../../lib/live.svelte'
  import { router } from '../../lib/router.svelte'
  import { ui } from '../../lib/ui.svelte'
  import Alerts from './Alerts.svelte'
  import { post } from '../../lib/api'
  import { findSettings } from '../../lib/settings-index'
  import Area from './Area.svelte'
  import Checkup from './Checkup.svelte'
  import Discord from './Discord.svelte'
  import Notify from './Notify.svelte'
  import People from './People.svelte'
  import Provider from './Provider.svelte'
  import Sources from './Sources.svelte'
  import Storage from './Storage.svelte'
  import System from './System.svelte'
  import Talkgroups from './Talkgroups.svelte'
  import Training from './Training.svelte'
  import Website from './Website.svelte'
  let { arg }: { arg?: string } = $props()
  const pages: { id: string; name: string; words: string; group: string }[] = [
    { id: 'area', name: 'Area', words: 'location map county time zone street data offline internet save', group: 'Radio' }, { id: 'sources', name: 'Recorders', words: 'sdrtrunk trunk recorder rdio scanner folder upload ingest duplicate short', group: 'Radio' }, { id: 'talkgroups', name: 'Talkgroups', words: 'import radioreference csv names channels', group: 'Radio' }, { id: 'keys', name: 'Keys', words: 'api key upload', group: 'Radio' },
    { id: 'speech', name: 'Speech to text', words: 'whisper transcription language corrections words tones vocabulary model custom own upload ggml', group: 'Understanding' }, { id: 'training', name: 'Training', words: 'learn fix transcript teach own model accuracy whisper lora fine tune examples correct', group: 'Understanding' }, { id: 'ai', name: 'AI', words: 'ollama claude openai model summary', group: 'Understanding' }, { id: 'places', name: 'Finding places', words: 'geocoding address google nominatim census confidence', group: 'Understanding' }, { id: 'incidents', name: 'Incidents and units', words: 'cad close quiet agency tracking', group: 'Understanding' }, { id: 'checkup', name: 'AI checkup', words: 'fix wrong correct clean prune mistakes review accuracy schedule', group: 'Understanding' },
    { id: 'alerts', name: 'Alerts', words: 'rules keywords near home', group: 'Telling you' }, { id: 'notify', name: 'Notifications', words: 'ntfy pushover telegram slack webhook phone', group: 'Telling you' }, { id: 'discord', name: 'Discord', words: 'bot token channel role ping quiet hours voice commands feed server', group: 'Telling you' },
    { id: 'access', name: 'Website and network', words: 'remote outside away internet tunnel cloudflare tailscale qr phone router forward connect name access public login site port address wizard setup theme look colours', group: 'This program' }, { id: 'streams', name: 'Live streams', words: 'broadcastify icecast radio listen audio url', group: 'This program' }, { id: 'users', name: 'Accounts', words: 'users password people sign in session device', group: 'This program' }, { id: 'storage', name: 'Storage and backups', words: 'new computer pc migrate transfer restore export disk audio days delete retention nas folder s3 bucket cloud compress archive move purge bulk undo space rules', group: 'This program' }, { id: 'updates', name: 'Updates', words: 'version automatic beta', group: 'This program' }, { id: 'health', name: 'Health', words: 'status problem restart queue', group: 'This program' }, { id: 'logs', name: 'Log', words: 'errors debug', group: 'This program' },
  ]
  let q = $state('')
  const shown = $derived(pages.filter((p) => `${p.name} ${p.words}`.toLowerCase().includes(q.trim().toLowerCase())))
  const hits = $derived(findSettings(q)), pageName = (id: string) => pages.find((p) => p.id === id)?.name ?? ''
  const page = $derived(pages.find((p) => p.id === arg))
  const c = $derived(settings.draft)
  onMount(() => { void settings.sync() })
  // This page stays up for a moment while the next one loads, and must not pull people back then.
  $effect(() => { if (router.path === '/settings' && innerWidth > 900) router.go('/settings/health', true) })
  // Coming from the search: go to the field and point it out.
  const find = $derived(router.search.get('find'))
  $effect(() => {
    if (!find || !c || !page) return
    const t = setTimeout(() => {
      const label = [...document.querySelectorAll<HTMLElement>('.body label')].find((l) => l.textContent?.trim().startsWith(find))
      if (!label) return
      for (let part = label.closest('details'); part; part = part.parentElement?.closest('details') ?? null) part.open = true
      label.scrollIntoView({ block: 'center' })
      label.querySelector<HTMLElement>('input, select, textarea')?.focus({ preventScroll: true })
      label.classList.add('found')
      setTimeout(() => label.classList.remove('found'), 2500)
    }, 120)
    return () => clearTimeout(t)
  })
  $effect(() => { if (page) document.querySelector('nav a[aria-current=page][href^="/settings/"]')?.scrollIntoView({ block: 'nearest' }) })
  let pausing = $state(false)
  async function pauseAi(paused: boolean) { pausing = true; if ((await ui.attempt(() => post('/ai/pause', { paused }), paused ? 'AI paused' : 'AI is working again')) !== undefined) { if (settings.dirty) settings.draft!.ai.paused = paused; else await settings.load() } pausing = false }
  const lines = (s: string) => s.split('\n').map((x) => x.trim()).filter(Boolean)
  async function apply() { const port = settings.draft!.web.port, web = JSON.stringify(settings.draft!.web); const before = live.site; if ((await ui.attempt(() => settings.save(), 'Saved')) !== undefined || !settings.dirty) { void live.boot().catch(() => {}); if (before && JSON.stringify(settings.draft!.web) === web && port !== Number(location.port || port)) ui.toast(`The port changes to ${port} after a restart. Restart from the Health page.`) } }
  const online: [string, string][] = [['census', 'US Census (free)'], ['nominatim', 'OpenStreetMap (free)'], ['locationiq', 'LocationIQ (needs a key)'], ['google', 'Google Maps (needs a key, can cost money)']]
</script>
{#if !live.admin}<div class="page"><State title="Only admins can change settings"><a href="/login">Sign in</a></State></div>{:else}
<div class={['cols', { inner: !!page }]}>
  <nav aria-label="Settings"><h1>Settings</h1><input class="input" type="search" placeholder="Find a setting" aria-label="Find a setting" bind:value={q} />
    {#if hits.length}<p class="group">Settings</p>{#each hits as h (h.page + h.label)}<a href="/settings/{h.page}?find={encodeURIComponent(h.label)}">{h.label}<span class="small dim">{pageName(h.page)}</span></a>{/each}{/if}
    {#each shown as p, i (p.id)}{#if shown[i - 1]?.group !== p.group}<p class="group">{p.group}</p>{/if}<a href="/settings/{p.id}" aria-current={p.id === arg ? 'page' : undefined}>{p.name}</a>{:else}{#if !hits.length}<p class="dim">Nothing by that name.</p>{/if}{/each}</nav>
  <div class="page body">
    {#if page}
      <a class="btn sm back" href="/settings"><Icon name="back" size={16} />Settings</a><h1>{page.name}</h1>
      {#if !c}<State loading={!settings.error} error={settings.error} retry={() => settings.load()} />{:else}
        {#key page.id}
        {#if page.id === 'area'}<Area />{:else if page.id === 'sources'}<Sources />{:else if page.id === 'talkgroups'}<Talkgroups />{:else if page.id === 'keys' || page.id === 'users'}<People part={page.id} />{:else if page.id === 'alerts'}<Alerts />{:else if page.id === 'notify'}<Notify />{:else if page.id === 'discord'}<Discord />{:else if page.id === 'access' || page.id === 'streams'}<Website part={page.id} />{:else if page.id === 'storage'}<Storage />{:else if page.id === 'checkup'}<Checkup />{:else if page.id === 'training'}<Training />{:else if page.id === 'health' || page.id === 'logs'}<System part={page.id} />
        {:else if page.id === 'speech'}<div class="stack"><Provider kind="speech" /><h3>Getting words right</h3>
          <Field label="Language" hint="Two letters, like en or es."><input class="input" maxlength="5" bind:value={c.speech.language} /></Field><Toggle label="Hint with local street and unit names" hint="Helps it spell what it hears." bind:checked={c.speech.useVocabulary} />
          <Field label="More words to expect" hint="One on each line."><textarea class="input" rows="4" value={c.speech.extraVocabulary.join('\n')} onchange={(e) => (c.speech.extraVocabulary = lines(e.currentTarget.value))}></textarea></Field><Field label="Corrections" hint="One on each line, like: Kirkendall => Kuykendahl"><textarea class="input" rows="4" value={c.speech.corrections.join('\n')} onchange={(e) => (c.speech.corrections = lines(e.currentTarget.value))}></textarea></Field>
          <h3>Pager tones</h3><Toggle label="Listen for pager tones" bind:checked={c.tones.enabled} />{#each c.tones.known as t, i (i)}<div class="tone"><input class="input" aria-label="Name" placeholder="Station 16" bind:value={t.label} /><input class="input" aria-label="Frequencies in Hz" placeholder="707.3, 953.7" value={t.freqsHz.join(', ')} onchange={(e) => (t.freqsHz = e.currentTarget.value.split(',').map(Number).filter((n) => n > 0))} /><button class="btn icon" aria-label="Remove" onclick={() => (c.tones.known = c.tones.known.filter((_, n) => n !== i))}><Icon name="trash" size={17} /></button></div>{/each}<div><button class="btn sm" onclick={() => (c.tones.known = [...c.tones.known, { label: '', freqsHz: [], toleranceHz: 8 }])}><Icon name="plus" size={15} />Name a tone</button></div></div>
        {:else if page.id === 'ai'}<div class="stack"><Provider kind="ai" /><Toggle label="Pause AI" hint={pausing ? 'One moment…' : 'Takes effect right away. Built-in rules take over until you switch it back on. Then the AI reads the calls it missed, up to a day back.'} checked={c.ai.paused} onchange={(on) => void pauseAi(on)} /><TgPick label="Talkgroups in the hourly summary" none="All of them" value={c.ai.summaryTalkgroups} change={(v) => (c.ai.summaryTalkgroups = v)} /></div>
        {:else if page.id === 'places'}<div class="stack"><p class="dim">Addresses are first looked up in street data kept on this computer. These online services are asked only when that isn't enough.</p>{#each online as [k, n] (k)}<Toggle label={n} checked={c.geo.online.includes(k)} onchange={(on) => (c.geo.online = on ? online.map((o) => o[0]).filter((o) => o === k || c.geo.online.includes(o)) : c.geo.online.filter((o) => o !== k))} />{/each}
          {#if c.geo.online.includes('locationiq')}<Field label="LocationIQ key"><input class="input" type="password" autocomplete="off" bind:value={c.geo.locationiqKey} /></Field>{/if}{#if c.geo.online.includes('google')}<Field label="Google key"><input class="input" type="password" autocomplete="off" bind:value={c.geo.googleKey} /></Field>{/if}
          <Field label="How sure before showing a pin: {Math.round(c.geo.minConfidence * 100)}%" hint="Lower shows more pins, and more wrong ones."><input type="range" min="0.3" max="0.9" step="0.05" bind:value={c.geo.minConfidence} /></Field><Field label="Refresh street data every, in days"><input class="input" type="number" min="7" bind:value={c.geo.refreshDays} /></Field></div>
        {:else if page.id === 'incidents'}<div class="stack"><p class="dim">The board turns radio calls into incidents and follows who is responding. Built-in rules decide, and AI helps where you let it below. It's a simulation from what is said on the air, not the official dispatch system.</p><Toggle label="Open incidents from radio traffic" bind:checked={c.cad.enabled} /><Toggle label="Keep track of units" bind:checked={c.cad.trackUnits} /><h3>Close an incident after this many quiet minutes</h3><div class="four">{#each ['Life threat', 'Serious', 'Minor', 'Routine'] as n, i (n)}<label>{n}<input class="input" type="number" min="1" bind:value={c.cad.idleCloseMin[i]} /></label>{/each}</div>
          <h3>Help from AI</h3><p class="dim small">Only while AI is on. It asks the AI more often, which costs a little extra with a paid service.</p>
          <Toggle label="Write what happened on each incident" hint="A short note that keeps up with the calls, marked AI. A note you type yourself stays." bind:checked={c.cad.aiNotes} />
          <Toggle label="Close incidents that sound finished" hint="Once one goes quiet and somebody said it's over. The words it went by are in the incident's log, and it opens again if it is read out again." bind:checked={c.cad.aiClose} />
          <Field label="Incidents listed twice" hint="Merging can't be undone, so asking first is safer."><select class="input" bind:value={c.cad.aiDuplicates}><option value="suggest">Point them out and let me decide</option><option value="merge">Merge them by itself</option><option value="off">Leave them</option></select></Field>
          <h3>Agency names</h3><p class="dim small">When radio names start with letters like CCFD, say who that is.</p>{#each c.cad.agencyPrefixes as p, i (i)}<div class="tone"><input class="input" aria-label="Starts with" placeholder="CCFD" bind:value={p[0]} /><input class="input" aria-label="Agency" placeholder="Cy-Creek FD" bind:value={p[1]} /><button class="btn icon" aria-label="Remove" onclick={() => (c.cad.agencyPrefixes = c.cad.agencyPrefixes.filter((_, n) => n !== i))}><Icon name="trash" size={17} /></button></div>{/each}<div><button class="btn sm" onclick={() => (c.cad.agencyPrefixes = [...c.cad.agencyPrefixes, ['', '']])}><Icon name="plus" size={15} />Add an agency</button></div></div>
        {:else if page.id === 'updates'}<div class="stack"><System part="updates" /><Toggle label="Look for updates every day" bind:checked={c.updates.check} /><Toggle label="Install them by itself" hint="At night, when no incident is open." bind:checked={c.updates.automatic} /><Field label="Which versions"><select class="input" bind:value={c.updates.channel}><option value="stable">Finished ones</option><option value="beta">Early ones too</option></select></Field></div>{/if}
        {/key}{/if}
      {#if settings.dirty}<div class="save"><span class="grow">You have changes that aren't saved.</span><button class="btn" onclick={() => settings.reset()}>Undo</button><button class="btn primary" disabled={settings.saving} onclick={apply}>{settings.saving ? 'Saving…' : 'Save'}</button></div>{/if}
    {/if}
  </div>
</div>{/if}
<style>
  .cols { display: grid; grid-template-columns: 236px minmax(0, 1fr); height: 100%; } nav { overflow: auto; padding: 22px 0 22px 18px; border-right: 1px solid var(--line); display: flex; flex-direction: column; } nav h1 { margin-bottom: 12px; } nav .input { margin: 0 14px 6px 0; width: calc(100% - 14px); }
  .group { font-size: 0.8125rem; color: var(--ink-2); padding: 13px 10px 3px; } nav a { padding: 7px 10px; color: var(--ink); text-decoration: none; } nav a:hover { background: var(--panel); } nav a span { display: block; } .body :global(.found) { outline: 3px solid var(--focus); outline-offset: 6px; }
  nav a[aria-current] { background: var(--panel); font-weight: 600; box-shadow: inset 4px 0 var(--ink); }
  .body > h1 { margin-bottom: 20px; } .back { display: none; } .tone { display: grid; grid-template-columns: 1fr 1fr auto; gap: 8px; max-width: 560px; } .four { display: grid; grid-template-columns: repeat(auto-fit, minmax(110px, 1fr)); gap: 10px; max-width: 560px; }
  .body :global(h3) { margin-top: 14px; } .save { position: sticky; bottom: -26px; display: flex; flex-wrap: wrap; gap: 9px; align-items: center; margin-top: 24px; padding: 12px 14px; background: var(--raised); border: 1px solid var(--line-strong); box-shadow: var(--shadow); }
  @media (max-width: 900px) { .cols { grid-template-columns: 1fr; } nav { border: 0; padding-right: 4px; } .inner nav, .cols:not(.inner) .body { display: none; } nav a { padding: 12px 10px; border-bottom: 1px solid var(--line); } .back { display: inline-flex; margin-bottom: 14px; } }
</style>
