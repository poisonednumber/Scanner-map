<script lang="ts">
  import { onMount, type Snippet } from 'svelte'
  import { api, post } from '../lib/api'
  import { settings } from '../lib/config.svelte'
  import { qr, ways, type RemoteState, type Way } from '../lib/remote'
  import { ui } from '../lib/ui.svelte'
  import Copy from './Copy.svelte'
  import Field from './Field.svelte'
  import Icon from './Icon.svelte'
  import Job from './Job.svelte'
  import Toggle from './Toggle.svelte'

  let { port }: { port?: Snippet } = $props()
  let now = $state<RemoteState | null>(null)
  let open = $state<Way>('off'), token = $state(''), everybody = $state(false), signIn = $state(true), busy = $state(false)
  const on = $derived(!!now && now.status.way !== 'off')
  const s = $derived(now?.status), name = $derived(ways.find((w) => w.id === s?.way)?.name ?? '')
  const code = $derived(s?.url ? qr(s.url) : null)
  const own = $derived(!!now && !on && !!now.publicUrl)

  async function look() { try { now = await api<RemoteState>('/remote') } catch { /* asked again in a moment */ } }
  onMount(() => {
    let timer = 0, gone = false
    const again = async () => { await look(); if (!gone) timer = window.setTimeout(again, s && (s.state === 'working' || s.state === 'action') ? 2000 : 8000) }
    void look().then(() => { if (now) { signIn = now.signIn; everybody = now.public } void again() })
    return () => { gone = true; clearTimeout(timer) }
  })
  async function choose(way: Way) {
    busy = true
    const strangers = way !== 'off' && (way !== 'tailscale' || everybody)
    const done = await ui.attempt(() => post('/remote', { way, token, public: way === 'tailscale' && everybody, ...(strangers ? { signIn } : {}) }), way === 'off' ? 'Closed. It works at home only now.' : undefined)
    if (done !== undefined) {
      token = ''; open = 'off'
      if (settings.dirty && strangers) settings.draft!.web.access = signIn ? 'login' : 'open'
      else await settings.sync()
      await look()
    }
    busy = false
  }
</script>
<div class="stack">
  {#if !now}<p class="dim">One moment…</p>
  {:else if on && s}
    <div class={['now', s.state]} role="status">
      {#if s.state === 'running' && s.url}
        <div class="grow stack">
          <p><strong>You can open Scanner Map from anywhere.</strong> {name}{s.way === 'tailscale' && !now.public ? ', only on your own devices with Tailscale on them' : now.signIn ? '. People have to sign in to see anything' : '. Anyone who has the address can look, and only admins can change things'}.</p>
          <Copy label="Address" value={s.url} />
          {#if s.way === 'quick'}<p class="small dim">This address is gone when Scanner Map or the computer restarts. You'll find the new one here.</p>{/if}
        </div>
        {#if code}<figure><svg viewBox="0 0 {code.size} {code.size}" role="img" aria-label="QR code for {s.url}"><rect width="100%" height="100%" fill="#fff" /><path d={code.path} fill="#000" shape-rendering="crispEdges" /></svg><figcaption class="small dim">Point your phone's camera at it</figcaption></figure>{/if}
      {:else}
        <div class="grow stack">
          <p><strong>{s.state === 'action' ? 'One more step' : s.state === 'error' ? "That isn't working yet" : 'Setting it up'}</strong> {s.detail}{s.state === 'working' ? '…' : ''}</p>
          <Job job="remote" />
          {#if s.way === 'cloudflare' && s.state === 'action'}<ol><li>Open your tunnel in the Cloudflare dashboard, under Networking, Tunnels.</li><li>Under Routes, choose <b>Add route</b>, then <b>Published application</b>.</li><li>Pick a name and your domain, and put this in as the service URL:</li></ol><Copy label="Service URL" value="http://localhost:{now.port}" />{/if}
          {#if s.link}<div><a class="btn primary" href={s.link} target="_blank" rel="noreferrer">{s.way === 'cloudflare' ? 'Open Cloudflare' : s.link.includes('/download') ? 'Get Tailscale' : 'Open Tailscale'}</a></div>{/if}
          {#if s.state !== 'error'}<p class="small dim">This page goes on by itself.</p>{/if}
        </div>
      {/if}
    </div>
    <div><button class="btn" disabled={busy} onclick={() => choose('off')}>{s.state === 'running' ? 'Close it and use just a port' : 'Stop and use just a port'}</button></div>
    {@render port?.()}
  {:else}
    <div class="ways">
      <section class="open">
        <div class="pick plain"><span class="row"><strong>Just a port</strong><span class="tag on"><Icon name="check" size={13} />In use</span></span><span class="small dim">The normal way. It works on your home network right away, and nothing else is needed.</span></div>
        <div class="stack how">
          {#if now.home}<Copy label="Address on your home network" value={now.home} />{/if}
          {@render port?.()}
          <p class="small dim">{#if own}Your outside address is set to <strong>{now.publicUrl}</strong>. <a href="/settings/access?find=Address%20for%20links%20in%20alerts">Change</a>{:else}To open it from outside this way, forward port {now.port} on your router to this computer. That connection isn't encrypted, and iPhones and web browsers only get alerts from an address with https. Any of the ways below takes care of both.{/if}</p>
        </div>
      </section>
    </div>
    <h4>Easier ways to open it from anywhere</h4>
    <p class="dim small">Optional. None of them needs a change on your router.</p>
    <div class="ways">{#each ways as w (w.id)}
      <section class={{ open: open === w.id }}>
        <button class="pick" aria-expanded={open === w.id} onclick={() => (open = open === w.id ? 'off' : w.id)}><span class="row"><strong>{w.name}</strong><span class="tag">{w.tag}</span></span><span class="small dim">{w.about}</span></button>
        {#if open === w.id}<div class="stack how">
          {#if w.id === 'cloudflare'}
            <ol>
              <li>Sign in at <a href="https://dash.cloudflare.com/" target="_blank" rel="noreferrer">Cloudflare</a>. If you have no domain there yet, buy one or bring yours.</li>
              <li>Go to <b>Networking</b>, <b>Tunnels</b>, choose <b>Create Tunnel</b> and give it any name.</li>
              <li>Copy the command under <b>Install and Run</b>. Don't run it, paste it here. Scanner Map does the installing.</li>
            </ol>
            <Field label="Command or token from Cloudflare" hint={now.hasToken ? 'One is saved from before. Leave this empty to use it again.' : 'Kept on this computer only.'}><input class="input" type="password" autocomplete="off" bind:value={token} /></Field>
          {:else if w.id === 'tailscale'}
            <fieldset><legend>Who should reach it?</legend><label class="row"><input type="radio" name="who" checked={!everybody} onchange={() => (everybody = false)} /><span>Only my own devices<span class="small dim block">Each phone needs the Tailscale app, signed in to your account.</span></span></label><label class="row"><input type="radio" name="who" checked={everybody} onchange={() => (everybody = true)} /><span>Everybody with the address<span class="small dim block">They need no app. Tailscale limits how much can go through.</span></span></label></fieldset>
            <p class="small dim">If Tailscale isn't on this computer yet, you'll get the link in the next step.</p>
          {:else}
            <p class="small dim">Scanner Map gets Cloudflare's small program (about 50 MB) and shows the address when it's ready.</p>
          {/if}
          {#if w.id !== 'tailscale' || everybody}<Toggle label="People have to sign in to see anything" hint="Make accounts for them under Accounts. Off means anyone who finds the address can look." bind:checked={signIn} />{/if}
          <div><button class="btn primary" disabled={busy || (w.id === 'cloudflare' && !token.trim() && !now.hasToken)} onclick={() => choose(w.id)}><Icon name="check" size={17} />{busy ? 'One moment…' : 'Connect'}</button></div>
        </div>{/if}
      </section>
    {/each}</div>
  {/if}
</div>
<style>
  .now { display: flex; flex-wrap: wrap; gap: 20px; padding: 16px; background: var(--panel); border-left: 5px solid var(--line-strong); max-width: 760px; } .now.running { border-color: var(--good, var(--ink)); } .now.error { border-color: var(--bad); } .now > .grow { flex: 1 1 280px; min-width: 0; }
  figure { margin: 0; display: grid; gap: 6px; justify-items: center; } svg { width: 164px; height: 164px; display: block; }
  .ways { max-width: 760px; border: 1px solid var(--line-strong); } section + section { border-top: 1px solid var(--line); } section.open { background: var(--panel); }
  .pick { all: unset; box-sizing: border-box; display: grid; gap: 3px; width: 100%; padding: 14px 16px; cursor: pointer; } .pick:hover { background: var(--panel); } .pick:focus-visible { outline: 3px solid var(--focus); outline-offset: -3px; }
  .pick.plain { cursor: default; } .tag.on { display: inline-flex; gap: 4px; align-items: center; border-color: var(--good); } h4 { margin: 8px 0 0; }
  .tag { font-size: 0.75rem; padding: 1px 7px; border: 1px solid var(--line-strong); } .how { padding: 2px 16px 18px; } ol { margin: 0; padding-left: 20px; display: grid; gap: 7px; max-width: 62ch; } fieldset { border: 0; margin: 0; padding: 0; display: grid; gap: 10px; } fieldset label { align-items: start; } .block { display: block; }
</style>
