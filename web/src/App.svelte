<script lang="ts">
  import type { Component } from 'svelte'
  import Clock from './components/Clock.svelte'
  import Command from './components/Command.svelte'
  import DiscordMove from './components/DiscordMove.svelte'
  import Icon, { type IconName } from './components/Icon.svelte'
  import Player from './components/Player.svelte'
  import Problems from './components/Problems.svelte'
  import WallNotice from './components/WallNotice.svelte'
  import State from './components/State.svelte'
  import WallKeeper from './components/WallKeeper.svelte'
  import { message, post } from './lib/api'
  import { installed, isApple } from './lib/device'
  import { live } from './lib/live.svelte'
  import { isAndroid, phoneApp, release } from './lib/phoneapp'
  import { player } from './lib/player.svelte'
  import { problems } from './lib/problems.svelte'
  import { router } from './lib/router.svelte'
  import { save, saved, ui } from './lib/ui.svelte'
  import { wall } from './lib/wall.svelte'

  const nav: { to: string; name: string; icon: IconName; admin?: boolean }[] = [
    { to: '/', name: 'Map', icon: 'map' }, { to: '/board', name: 'Board', icon: 'board' }, { to: '/units', name: 'Units', icon: 'units' }, { to: '/calls', name: 'Calls', icon: 'calls' },
    { to: '/listen', name: 'Listen', icon: 'listen' }, { to: '/insights', name: 'Insights', icon: 'insights' }, { to: '/settings', name: 'Settings', icon: 'settings', admin: true },
  ]
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const views: [RegExp, () => Promise<{ default: Component<any> }>][] = [
    [/^\/$/, () => import('./views/LiveMapView.svelte')], [/^\/(?:board|incidents)(?:\/(\d+))?$/, () => import('./views/Board.svelte')], [/^\/units(?:\/(\d+))?$/, () => import('./views/Units.svelte')],
    [/^\/plates(?:\/([\w-]+))?$/, () => import('./views/Plates.svelte')], [/^\/calls$/, () => import('./views/Calls.svelte')], [/^\/listen$/, () => import('./views/Listen.svelte')], [/^\/insights$/, () => import('./views/Insights.svelte')], [/^\/device$/, () => import('./views/Device.svelte')], [/^\/s\/([\w-]+)$/, () => import('./views/Shared.svelte')],
    [/^\/settings(?:\/([\w-]+))?$/, () => import('./views/settings/Settings.svelte')], [/^\/setup(?:\/([\w-]+))?$/, () => import('./views/setup/Setup.svelte')], [/^\/login$/, () => import('./views/Login.svelte')],
  ]
  let booted = $state(false)
  let bootError = $state('')
  let signedOut = $state(false)
  let more = $state(false)

  const shared = $derived(router.path.startsWith('/s/'))
  // The one thing only the Android app can do is easy to miss, so it's pointed out once: to get the app, or to turn it on.
  const app = phoneApp()
  let near = $state(app?.state.near ?? false), appHint = $state(false)
  app?.addEventListener('change', () => (near = app.state.near))
  if (app) appHint = !saved('near-hint-off', false)
  else if (isAndroid() && !saved('app-hint-off', false)) void release().then((r) => (appHint = !!r))
  const noHint = () => { appHint = false; save(app ? 'near-hint-off' : 'app-hint-off', true) }
  let homeHint = $state(isApple() && !installed() && !saved('home-hint-off', false))
  // A tapped alert asks an open window to show its page.
  navigator.serviceWorker?.addEventListener('message', (e) => { const go = (e.data as { go?: unknown } | null)?.go; if (typeof go === 'string' && /^\/(?!\/)/.test(go)) router.go(go) })
  // After an update the page itself is old too.
  $effect(() => { if (live.updated && ui.restarting && !player.playing) location.reload() })

  async function boot() {
    try {
      await live.boot()
      booted = true; bootError = ''
      signedOut = !live.session!.user && live.session!.access === 'login' && live.session!.setupComplete && !live.session!.needsAdmin
      if (live.site) ui.setSiteTheme(live.site.defaultTheme)
      if (!shared && (live.session!.needsAdmin || !!live.session!.moved || (!live.session!.setupComplete && live.session!.setupAllowed && live.session!.user)) && !location.pathname.startsWith('/setup')) router.go('/setup', true)
      if (!signedOut && !live.session!.needsAdmin) { live.start(); problems.start(); void import('./lib/sounds.svelte').then((m) => m.startSounds()) }
    } catch (e) { bootError = message(e); setTimeout(boot, 4000) }
  }
  void boot()

  const route = $derived.by(() => {
    if (signedOut && !shared) return { load: views.at(-1)![1], arg: undefined }
    for (const [re, load] of views) { const m = router.path.match(re); if (m) return { load, arg: m[1] } }
    return null
  })
  // Alerts and Discord link to /calls/12.
  $effect(() => { const m = router.path.match(/^\/calls\/(\d+)$/); if (m) router.go(`/?call=${m[1]}`, true) })
  const loader = $derived(route?.load)
  const view = $derived(loader?.())
  const bare = $derived(signedOut || shared || router.path.startsWith('/setup') || router.path === '/login' || wall.on)
  const active = (to: string) => (to === '/' ? router.path === '/' : router.path.startsWith(to))
  const jobs = $derived(Object.values(live.jobs).filter((j) => !j.done))
  const p1 = $derived([...live.incidents.values()].filter((i) => i.priority === 'p1').length)
  $effect(() => { document.title = `${p1 ? `(${p1}) ` : ''}${[nav.find((n) => active(n.to))?.name ?? (router.path.startsWith('/setup') ? 'Set up' : ''), live.site?.name || 'Scanner Map'].filter(Boolean).join(' · ')}` })

  live.on('alert', (e) => {
    ui.toast(`${e.data.title}${e.data.body ? `: ${e.data.body}` : ''}`, 'alert', { href: e.data.incidentId ? `/board/${e.data.incidentId}` : e.data.callId ? `/?call=${e.data.callId}` : undefined })
    if (e.data.sound) void import('./lib/sounds.svelte').then((m) => m.beep())
  })
  live.on('progress', (e) => { if (e.data.error) ui.toast(e.data.error, 'bad') })

  function key(e: KeyboardEvent) {
    if (e.key === 'Escape' && more) { more = false; return }
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') { e.preventDefault(); if (!bare) ui.command = !ui.command; return }
    if (e.ctrlKey || e.metaKey || e.altKey || bare || (e.target as Element).closest('input, textarea, select, dialog, [contenteditable]')) return
    const k = e.key.toLowerCase()
    if (k === ' ' && !(e.target as Element).closest('button, a, summary')) { e.preventDefault(); player.toggle() }
    else if (k === 'n') player.next()
    else if (k === 'p') player.previous()
    else if (k === 'l') player.setLive(!player.on)
    else if (k === '/') { e.preventDefault(); ui.command = true }
    else if (k === '?') ui.help = true
    else if (/^[1-6]$/.test(k)) router.go(nav[Number(k) - 1]!.to)
  }
  addEventListener('sm-signed-out', () => { if (booted && live.session?.access === 'login' && live.session.user) signedOut = true })
  const signOut = async () => { await ui.attempt(() => post('/logout')); location.assign('/') }
  let help = $state<HTMLDialogElement>()
  $effect(() => { if (ui.help) help?.showModal() })
</script>
<svelte:window onkeydown={key} />

{#if !booted}
  <main class="boot"><h1>Scanner Map</h1>{#if bootError}<p>{bootError}</p><p class="dim">Trying again…</p>{:else}<p class="dim">Starting…</p>{/if}</main>
{:else}
  <div class={['shell', { bare }]}>
    {#if !bare}
      <a class="skip" href="#main" onclick={(e) => { e.preventDefault(); document.getElementById('main')?.focus() }}>Skip to content</a>
      <nav aria-label="Main">
        {#each nav.filter((n) => !n.admin || live.admin) as n, i (n.to)}
          <a href={n.to} class={{ extra: i > 4 }} aria-current={active(n.to) ? 'page' : undefined}><Icon name={n.icon} size={22} /><span>{n.name}</span>{#if n.admin && problems.all.length}<i class="mark"></i><span class="sr">Something needs attention</span>{/if}</a>
        {/each}
        <button class="tool search" onclick={() => (ui.command = true)} title="Search everything (Ctrl+K)"><Icon name="search" size={22} /><span>Search</span></button>
        <button class="tool morebtn" aria-expanded={more} onclick={() => (more = !more)}><Icon name="more" size={22} /><span>More</span>{#if problems.all.length}<i class="mark"></i><span class="sr">Something needs attention</span>{/if}</button>
        <span class="gap"></span>
        <a class="wide" href="/device" aria-current={active('/device') ? 'page' : undefined}><Icon name="look" size={20} /><span>My device</span></a>
        {#if live.session?.user}<button class="tool wide" onclick={signOut}><Icon name="back" size={20} /><span>Sign out</span></button>{:else}<a class="wide" href="/login"><Icon name="forward" size={20} /><span>Sign in</span></a>{/if}
      </nav>
      {#if more}
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
        <div class="sheet" onclick={() => (more = false)}>
          <a href="/insights"><Icon name="insights" />Insights</a>{#if live.admin}<a href={problems.all.length ? '/settings/health' : '/settings'}><Icon name="settings" />Settings{#if problems.all.length}<i class="mark flat"></i>{/if}</a>{/if}
          <button onclick={() => (ui.command = true)}><Icon name="search" />Search</button>
          <a href="/device"><Icon name="look" />Look, sounds and alerts</a>
          {#if live.session?.user}<button onclick={signOut}><Icon name="back" />Sign out</button>{:else}<a href="/login"><Icon name="forward" />Sign in</a>{/if}
        </div>
      {/if}
    {/if}
    <div class="content">
      {#if !bare}
        <header class="top"><strong class="site">{live.site?.name || 'Scanner Map'}</strong><Clock /><button class="btn" onclick={() => void wall.start()} title="The map or the board on the whole screen, moving by itself"><Icon name="screen" size={18} />Wall screen</button></header>
        {#if live.link === 'offline'}<p class="band warn" role="status">{ui.restarting ? 'Scanner Map is restarting. This page will carry on by itself.' : 'Connection lost. What you see may be out of date. Reconnecting…'}</p>{/if}
        {#if live.updated && !ui.restarting}<p class="band" role="status">Scanner Map was updated.<button class="btn sm" onclick={() => location.reload()}>Show the new version</button></p>{/if}
        <Problems />
        {#if appHint && !near && live.session?.setupComplete}<p class="band"><span class="grow">{app ? 'This app can tell you when something happens near you.' : 'The Android app can tell you when something happens near you.'}</span>{#if app}<button class="btn sm" onclick={() => app.open('near')}>Turn it on</button>{:else}<a href="/device#app">Get the app</a>{/if}<button class="x" aria-label="Don't show this again" onclick={noHint}><Icon name="close" size={18} /></button></p>{/if}
        {#if homeHint && live.session?.setupComplete}<p class="band"><span class="grow">Add Scanner Map to your Home Screen for a full screen and alerts.</span><a href="/device">How</a><button class="x" aria-label="Don't show this again" onclick={() => { homeHint = false; save('home-hint-off', true) }}><Icon name="close" size={16} /></button></p>{/if}
        {#if live.session?.demo}<p class="band">This is a demo with made-up calls.{#if live.admin}<a href="/setup">Set up your own</a>{/if}</p>
        {:else if live.admin && !live.session?.setupComplete}<p class="band">Setup isn't finished.<a href="/setup">Carry on with setup</a></p>{/if}
        {#each jobs as j (j.job)}<p class="band job" role="status"><span class="fill" style:transform="scaleX({j.fraction ?? 0})"></span><span>{j.label}</span><span class="num">{j.fraction === null ? '' : `${Math.round(j.fraction * 100)}%`}</span></p>{/each}
      {/if}
      <main id="main" tabindex="-1">
        {#if view}
          {#await view}<div class="page"><State loading /></div>
          {:then mod}<mod.default arg={route?.arg} />
          {:catch}<div class="page"><State error="This page couldn't be loaded. Scanner Map may have just been updated." retry={() => location.reload()} /></div>{/await}
        {:else}<div class="page"><State title="There's no page here"><a href="/">Go to the map</a></State></div>{/if}
      </main>
      {#if !bare && router.path !== '/listen'}<Player quiet={router.path === '/'} />{/if}
      {#if wall.on && !signedOut}<WallNotice />{/if}
    </div>
  </div>
  {#if wall.on && !signedOut}<WallKeeper />{/if}
  <Command />
  {#if live.admin && !bare && !wall.on}<DiscordMove />{/if}
  <dialog bind:this={help} class="help" onclose={() => (ui.help = false)}>
    <h2>Keyboard</h2>
    <dl>{#each [['Ctrl K or /', 'Search everything'], ['1 to 6', 'Switch page'], ['Space', 'Play or pause'], ['N / P', 'Next or previous call'], ['L', 'Listen live'], ['O', 'Map overlays'], ['F', 'Follow new calls on the map'], ['J / K', 'Down or up a list of calls'], ['?', 'This list']] as [k, t] (k)}<dt class="mono">{k}</dt><dd>{t}</dd>{/each}</dl>
    <form method="dialog"><button class="btn">Close</button></form>
  </dialog>
{/if}
<div class="toasts" aria-live="polite">
  {#each ui.toasts as t (t.id)}
    <div class="toast {t.tone}">{#if t.tone === 'alert'}<Icon name="bell" size={18} />{/if}{#if t.href}<a href={t.href} onclick={() => ui.dismiss(t.id)}>{t.text}</a>{:else}<span>{t.text}</span>{/if}{#if t.undo}<button class="btn sm" onclick={() => { t.undo!(); ui.dismiss(t.id) }}>Undo</button>{/if}<button class="x" aria-label="Dismiss" onclick={() => ui.dismiss(t.id)}><Icon name="close" size={16} /></button></div>
  {/each}
</div>

<style>
  :global([data-idle] *) { cursor: none !important; }
  .boot { height: 100%; display: grid; place-content: center; justify-items: center; gap: 10px; padding: 20px; text-align: center; }
  .shell { height: 100%; display: grid; grid-template-columns: calc(80px + var(--left)) 1fr; }
  .shell.bare { grid-template-columns: 1fr; }
  .content { display: flex; flex-direction: column; min-width: 0; min-height: 0; height: 100%; overflow: hidden; padding-top: var(--top); }
  main { flex: 1; min-height: 0; overflow: hidden; outline: none; }
  nav { display: flex; flex-direction: column; padding: calc(8px + var(--top)) 0 var(--bottom) var(--left); background: var(--nav-bg); color: var(--nav-ink); border-right: var(--bw) solid var(--line); overflow-y: auto; }
  nav a, nav .tool { display: grid; justify-items: center; align-content: center; gap: 3px; min-height: 56px; padding: 4px 2px; border: 0; background: none; color: inherit; text-decoration: none; text-align: center; line-height: 1.15; font-size: min(0.7812rem, 15px); }
  @media (hover: hover) { nav a:hover, nav .tool:hover { text-decoration: underline; } }
  nav a[aria-current] { color: var(--nav-on-ink); background: var(--nav-on); box-shadow: inset 4px 0 currentColor; font-weight: 600; }
  nav :focus-visible { outline-offset: -3px; }
  nav a, nav .tool { position: relative; }
  .mark { position: absolute; top: 7px; left: calc(50% + 9px); width: 10px; height: 10px; border-radius: 50%; background: var(--p1); border: 2px solid var(--nav-bg); } .mark.flat { position: static; border: 0; }
  .gap { flex: 1; }
  .morebtn { display: none !important; }
  .skip { position: absolute; left: 8px; top: -60px; z-index: 50; padding: 10px; background: var(--action); color: var(--on-action); }
  .skip:focus { top: 8px; }
  .top { display: grid; grid-template-columns: 1fr auto 1fr; align-items: center; gap: 16px; min-height: 50px; padding: 4px 14px; background: var(--nav-bg); color: var(--nav-ink); border-bottom: var(--bw) solid var(--line); }
  .top .site { font-size: 1.0625rem; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; } .top .btn { justify-self: end; }
  .band { position: relative; display: flex; gap: 12px; padding: 6px 14px; background: var(--raised); border-bottom: 1px solid var(--line); font-size: 0.875rem; overflow: hidden; }
  .band.warn { background: var(--p2); color: var(--on-p2); font-weight: 500; }
  .job span { position: relative; } .job .fill { position: absolute; inset: auto 0 0; height: 3px; background: var(--ink); transform-origin: left; transition: transform 0.3s; }
  .job .num { margin-left: auto; }
  .toasts { position: fixed; right: 14px; bottom: 66px; z-index: 40; display: grid; gap: 8px; width: min(400px, calc(100vw - 28px)); }
  .toast { display: flex; align-items: center; gap: 10px; padding: 10px 12px; background: var(--raised); border: 1px solid var(--line-strong); border-left: 5px solid var(--good); box-shadow: var(--shadow); animation: in var(--fast) var(--ease); }
  .toast > :nth-last-child(2) { flex: 1; overflow-wrap: anywhere; }
  .toast.bad { border-left-color: var(--bad); } .toast.alert { border-left-color: var(--p1); font-weight: 500; }
  .x { display: grid; place-content: center; border: 0; background: none; padding: 4px; min-width: 28px; min-height: 28px; }
  .toast a { color: inherit; }
  @keyframes in { from { transform: translateY(12px); opacity: 0; } }
  .help { border: 1px solid var(--line-strong); background: var(--panel); color: var(--ink); padding: 22px; }
  .help dl { display: grid; grid-template-columns: auto 1fr; gap: 8px 20px; } .help dd { margin: 0; }
  .sheet { display: none; }
  .band { align-items: center; }
  /* With the menu at the side, the player is what sits at the bottom edge of an iPhone or iPad. */
  .content { padding-bottom: var(--bottom); }
  @media (pointer: coarse) { .x { min-width: 44px; min-height: 44px; margin: -8px; } }
  @media (max-height: 460px) { .top { display: none; } nav a, nav .tool { min-height: 48px; } nav { padding-top: 0; } }
  @media (max-width: 560px), (max-width: 760px) and (orientation: portrait) {
    .shell, .shell.bare { display: flex; flex-direction: column-reverse; }
    .content { flex: 1; padding-bottom: 0; }
    nav { flex-direction: row; padding: 0; border: 0; border-top: var(--bw) solid var(--line); overflow: visible; }
    nav a, nav .tool { flex: 1; min-height: calc(54px + var(--bottom)); padding-bottom: calc(4px + var(--bottom)); }
    nav a[aria-current] { box-shadow: inset 0 3px currentColor; }
    .top { display: none; }
    nav .extra, nav .wide, nav .search, .gap { display: none; }
    .morebtn { display: grid !important; }
    .toasts { bottom: calc(120px + var(--bottom)); }
    .sheet { position: fixed; z-index: 30; inset: 0 0 calc(54px + var(--bottom)); display: flex; flex-direction: column; justify-content: end; background: #0008; }
    .sheet a, .sheet button { display: flex; align-items: center; gap: 14px; padding: 15px 20px; border: 0; border-top: 1px solid var(--line); background: var(--panel); color: var(--ink); text-decoration: none; font-size: 1.0625rem; }
  }
</style>
