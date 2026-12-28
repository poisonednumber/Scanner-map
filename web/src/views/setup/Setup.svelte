<script lang="ts">
  import { onMount } from 'svelte'
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import Job from '../../components/Job.svelte'
  import Remote from '../../components/Remote.svelte'
  import Restore from '../../components/Restore.svelte'
  import State from '../../components/State.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import { api, message, post, setSetupCode } from '../../lib/api'
  import { holds } from '../../lib/backup'
  import { settings } from '../../lib/config.svelte'
  import { dateTime } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import { router } from '../../lib/router.svelte'
  import { naming } from '../../lib/talkgroups'
  import type { OfflineStatus, Talkgroup } from '../../lib/types'
  import { save, saved, ui } from '../../lib/ui.svelte'
  import Area from '../settings/Area.svelte'
  import Import from '../settings/Import.svelte'
  import Sources from '../settings/Sources.svelte'
  import Engines from './Engines.svelte'
  let { arg }: { arg?: string } = $props()
  const moved = $derived(live.session?.moved)
  const usual = [
    { id: 'account', name: 'Account', title: 'Welcome. First, an account for you', text: 'It lets you change settings and fix mistakes on the map. Anyone else can just look.' },
    { id: 'area', name: 'Area', title: 'Where are you listening?', text: 'Scanner Map learns the streets there, so "Georgia and Ellsworth" ends up in the right place.' },
    { id: 'recorder', name: 'Recorder', title: 'What records your radio?', text: 'Scanner Map gets its calls from a program that listens to your radio.' },
    { id: 'talkgroups', name: 'Talkgroups', title: 'Give the channels names', text: 'So you see "Fire dispatch" and not "101". It also tells police from fire.' },
    { id: 'speech', name: 'Speech and AI', title: 'Turn talk into text', text: 'Two parts: one writes calls down, the other is an optional helper that understands them better.' },
    { id: 'done', name: 'Done', title: "That's it", text: '' },
  ]
  // After a move nearly everything is known, so only what depends on the computer is asked.
  const steps = $derived(moved?.settings ? [usual[0]!, { id: 'back', name: 'Moved', title: 'Welcome back', text: 'Three things can be different on this computer. This takes a minute.' }, usual[2]!, usual[4]!, usual[5]!] : usual)
  const elsewhere = $derived.by(() => { const c = settings.draft; return c ? [!['off', 'managed'].includes(c.speech.provider) && c.speech.url && `speech to text at ${c.speech.url}`, !['off', 'managed'].includes(c.ai.provider) && c.ai.url && `AI at ${c.ai.url}`].filter(Boolean).join(' and ') : '' })
  const at = $derived(Math.max(0, steps.findIndex((s) => s.id === arg)))
  const step = $derived(steps[at]!)
  const needsAccount = $derived(!!live.session?.needsAdmin)
  let username = $state(''), password = $state(''), again = $state(''), code = $state(''), error = $state(''), busy = $state(false), received = $state(false), keepMap = $state(true)
  onMount(() => { if (needsAccount) { if (arg !== 'account') router.go('/setup/account', true) } else { void settings.sync(); if (live.session?.setupComplete && !moved && (!arg || arg === 'account')) router.go('/', true); else if (!arg || arg === 'account') router.go(`/setup/${moved?.settings ? 'back' : saved<string | null>('setup-step', null) ?? 'area'}`, true) } })
  $effect(() => { if (arg && arg !== 'account') save('setup-step', arg); document.querySelector('.wizard')?.scrollTo(0, 0) })
  let names = $state.raw({ heard: 0, named: 0, mostlyUnnamed: false }), listed = $state(0)
  $effect(() => { if (step.id === 'done') api<{ talkgroups: Talkgroup[] }>('/talkgroups').then((r) => { names = naming(r.talkgroups); listed = r.talkgroups.filter((t) => t.name).length }).catch(() => {}) })
  const go = (n: number) => router.go(`/setup/${steps[n]!.id}`)
  async function account(e: SubmitEvent) {
    e.preventDefault(); error = ''
    if (password !== again) { error = "The two passwords aren't the same."; return }
    busy = true
    if (code) setSetupCode(code)
    try { await post('/setup/admin', { username, password }); await live.boot(); live.start(); await settings.load(); if (live.session?.setupComplete && !live.session.moved) router.go('/', true); else go(1) } catch (x) { error = message(x) }
    busy = false
  }
  async function next() {
    if (step.id === 'area' && settings.dirty) {
      const counties = settings.draft!.site.counties.length
      busy = true
      const ok = await ui.attempt(async () => { await settings.save(); if (counties) await post('/geo/build'); await live.boot(); return true })
      busy = false
      if (!ok) return
    } else if (settings.dirty) { busy = true; const ok = await ui.attempt(async () => { await settings.save(); return true }); busy = false; if (!ok) return }
    if (['area', 'back'].includes(step.id) && keepMap && settings.draft!.site.counties.length) { busy = true; await saveMap(); busy = false }
    go(at + 1)
  }
  /** Setup goes on whatever comes of it: the map can be saved any time in Settings. */
  const saveMap = () => ui.attempt(async () => { if ((await api<OfflineStatus>('/map/offline')).due) await post('/map/offline') })
  async function skip() { settings.reset(); go(at + 1) }
  async function finish() { busy = true; const ok = await ui.attempt(async () => { await post('/setup/finish'); await live.boot(); return true }); busy = false; if (ok) { save('setup-step', null); router.go('/') } }
  const fetching = $derived(['engine:speech', 'engine:ai'].some((k) => live.jobs[k] && !live.jobs[k].done))
  const areaSet = $derived(!!settings.draft && (settings.draft.site.counties.length > 0 || settings.draft.site.zoom > 6))
</script>
{#snippet offline()}<Toggle label="Also save this map for when the internet is out" hint="Starts when you press Next. Up to 50 MB, from the free OpenFreeMap." bind:checked={keepMap} />{/snippet}
<div class="wizard">
  <header><strong class="brand">Scanner Map</strong><ol>{#each steps as s, i (s.id)}<li aria-current={i === at ? 'step' : undefined} class={{ past: i < at }}>{#if i > 0 && !needsAccount}<a href="/setup/{s.id}">{s.name}</a>{:else}<span>{s.name}</span>{/if}</li>{/each}</ol><button class="btn icon quiet" aria-label="Switch between light and dark" onclick={() => ui.setTheme(ui.scheme === 'dark' ? 'light' : 'dark')}><Icon name={ui.scheme === 'dark' ? 'sun' : 'moon'} /></button></header>
  <div class="inner stack">
    <div class="stack intro"><h1>{step.title}</h1>{#if step.text}<p class="dim">{step.text}</p>{/if}</div>
    {#if step.id === 'account'}
      {#if !live.session?.needsAdmin}<p>There's an account already.</p><div><button class="btn primary" onclick={() => go(1)}>Next</button></div>
      {:else}<form class="stack" onsubmit={account}>
        {#if !live.session.setupAllowed}<Field label="Setup code" hint="So nobody else can set this up before you. The code is in the window where Scanner Map runs, and in setup-code.txt in its data folder. On Windows that folder is %LOCALAPPDATA%\Scanner Map: paste it into the address bar of any folder."><input class="input mono" autocomplete="off" required bind:value={code} /></Field>{/if}
        <Field label="Name"><input class="input" autocomplete="username" autocapitalize="none" required bind:value={username} /></Field><Field label="Password" hint="At least 8 characters."><input class="input" type="password" autocomplete="new-password" minlength="8" required bind:value={password} /></Field><Field label="Password again"><input class="input" type="password" autocomplete="new-password" required bind:value={again} /></Field>
        {#if error}<p class="notice bad" role="alert">{error}</p>{/if}<div><button class="btn primary big" disabled={busy}>{busy ? 'One moment…' : 'Create account'}</button></div></form>{/if}
      {#if live.session?.needsAdmin}<details class="notice"><summary><strong>Moving from another computer?</strong> Bring everything over from a backup</summary><div class="stack moving">
        {#if live.session.setupAllowed || code.trim().length >= 8}<p>On the old computer, open Settings, then Storage and backups, and make a file under "Move to another computer". You don't need to create an account here.</p>{#key code}<Restore first />{/key}{:else}<p>Enter the setup code above first.</p>{/if}</div></details>{/if}
    {:else if !settings.draft}<State loading={!settings.error} error={settings.error} retry={() => settings.load()} />
    {:else}
      {#if step.id === 'back' && moved}
        <p class="big-line">Your backup of {dateTime(moved.from.at)}{moved.from.computer ? ` from ${moved.from.computer}` : ''} is in place. {holds(moved.from).replace('Holds', 'It has')}.</p>
        {#if moved.from.parts.calls && !moved.from.parts.audio}<p>Recordings weren't in the backup, so older calls can be read but not played.</p>{/if}
        {#each moved.missing as f (f)}<p class="notice">The folder <span class="mono">{f}</span> isn't on this computer, so the usual one is used. You can choose another in Settings, Storage and backups.</p>{/each}
        <p class="dim">Street data is fetched again by itself.</p><Job job="area" />
      {@render offline()}
      {:else if step.id === 'area'}<Area wizard />{#if settings.draft.site.counties.length}{@render offline()}{/if}{:else if step.id === 'recorder'}<Sources wizard bind:received />{:else if step.id === 'talkgroups'}<Import />{:else if step.id === 'speech'}{#if moved?.settings && elsewhere}<p class="notice">This uses {elsewhere}, as before. If that still runs there, press Next. To run it on this computer instead, choose below.</p>{/if}<Engines />
      {:else}
        <ul class="recap">
          <li><Icon name={areaSet ? 'check' : 'more'} /><span>{areaSet ? `Listening around ${settings.draft.site.counties.map((c) => c.name).join(', ') || 'your spot'}` : 'No area chosen yet, so calls can\'t be mapped'}</span>{#if !areaSet}<a href="/setup/area">Choose it</a>{/if}</li>
          <li><Icon name={live.recent.length ? 'check' : 'more'} /><span>{live.recent.length ? 'Calls are coming in' : 'Waiting for the first call'}</span>{#if !live.recent.length}<a href="/setup/recorder">Check the recorder</a>{/if}</li>
          <li><Icon name={listed && !names.mostlyUnnamed ? 'check' : 'more'} /><span>{names.mostlyUnnamed ? `${names.heard - names.named} of ${names.heard} channels heard have no name` : listed ? 'Channels have names' : 'Channels have no names yet'}</span><a href="/setup/talkgroups">{listed && !names.mostlyUnnamed ? 'Change' : 'Get talkgroup names'}</a></li>
          <li><Icon name={fetching || settings.draft.speech.provider === 'off' ? 'more' : 'check'} /><span>{#if fetching}Speech and AI switch on by themselves when the downloads finish{:else}{settings.draft.speech.provider === 'off' ? "Calls won't be written down" : 'Calls are written down'}{settings.draft.ai.provider === 'off' ? ', with built-in rules to understand them' : ', and AI helps understand them'}{/if}</span><a href="/setup/speech">Change</a></li>
          <li><Icon name={settings.draft.cad.enabled ? 'check' : 'more'} /><span>{settings.draft.cad.enabled ? 'The incident board is on' : 'The incident board is off'}<span class="small dim about">It turns radio calls into incidents and follows who is responding. It works without AI. It's a simulation from what is said on the air, not the official dispatch system.</span></span><a href="/settings/incidents">Change</a></li>
        </ul>
        {#if moved?.discord}<Toggle label="Use the Discord bot on this computer" hint="It was on before. Close Scanner Map on the old computer first, or both answer." bind:checked={settings.draft.notify.discord.enabled} />{/if}
        {#if moved && settings.draft.web.publicUrl}<p class="notice">{settings.draft.web.publicUrl} still leads to the old computer. Point your tunnel or router at this one, port {settings.draft.web.port}.</p>{/if}
        <Field label="Name shown at the top"><input class="input" bind:value={settings.draft.site.name} /></Field>
        <details class="notice"><summary><strong>Use it away from home?</strong> Open Scanner Map from anywhere, without touching your router</summary><div class="stack moving"><Remote /></div></details>
        <Job job="area" /><Job job="map" /><Job job="engine:speech" /><Job job="engine:ai" />
        <p class="dim">Everything here can be changed later in Settings. To get alerts on your phone, look under Notifications.</p>
        <div><button class="btn primary big" disabled={busy} onclick={async () => { if (settings.dirty) await ui.attempt(() => settings.save()); await finish() }}>Open the map</button></div>
      {/if}
      {#if step.id !== 'done'}<footer><button class="btn" onclick={() => go(at - 1)} disabled={at <= 1}>Back</button><span class="grow"></span><button class="btn quiet" onclick={skip}>Skip for now</button><button class="btn primary big" disabled={busy || (step.id === 'area' && !areaSet)} onclick={next}>{busy ? 'Saving…' : 'Next'}</button></footer>{/if}
      {#if step.id !== 'area' && step.id !== 'done'}<Job job="area" /><Job job="map" />{/if}
    {/if}
  </div>
</div>
<style>
  .about { display: block; } .moving { margin-top: 10px; } .big-line { font-size: 1.125rem; } .wizard { height: 100%; overflow: auto; padding: var(--top) var(--right) 0 var(--left); } header { display: flex; align-items: center; gap: 20px; padding: 10px clamp(14px, 3vw, 34px); border-bottom: 1px solid var(--line); background: var(--panel); } .brand { font: 600 1.3125rem var(--font-sign); white-space: nowrap; }
  ol { flex: 1; display: flex; justify-content: center; gap: 4px; list-style: none; margin: 0; padding: 0; } ol li { padding: 5px 12px; border-bottom: 3px solid var(--line); color: var(--ink-2); font-size: 0.875rem; } ol .past { border-color: var(--ink-2); } ol [aria-current] { border-color: var(--ink); color: var(--ink); font-weight: 600; } ol a { color: inherit; text-decoration: none; }
  .inner { max-width: 820px; margin: 0 auto; padding: clamp(22px, 5vh, 54px) 18px 60px; gap: 22px; } .intro { gap: 7px; } h1 { font-size: clamp(1.875rem, 6vw, 2.625rem); } .intro p { font-size: 1.0625rem; max-width: 60ch; } .big { min-height: 46px; padding-inline: 24px; font-size: 1rem; } form { gap: 16px; }
  footer { position: sticky; bottom: 0; padding-bottom: calc(14px + var(--bottom)) !important; display: flex; gap: 9px; align-items: center; padding: 14px 0; background: var(--ground); border-top: 1px solid var(--line); } .recap { list-style: none; margin: 0; padding: 0; } .recap li > span { flex: 0 1 auto; max-width: calc(100% - 40px); } .recap li { display: flex; flex-wrap: wrap; gap: 11px; padding: 12px 0; border-bottom: 1px solid var(--line); font-size: 1.0625rem; }
  @media (max-width: 760px) { ol { gap: 3px; } ol li { flex: 1; padding: 5px 0 0; font-size: 0; } ol li * { font-size: 0; } header { gap: 14px; } }
</style>
