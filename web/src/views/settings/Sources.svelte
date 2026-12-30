<script lang="ts">
  import { onMount } from 'svelte'
  import Copy from '../../components/Copy.svelte'
  import OldCopy from '../../components/OldCopy.svelte'
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import State from '../../components/State.svelte'
  import Test from '../../components/Test.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import { api, message, post } from '../../lib/api'
  import { settings } from '../../lib/config.svelte'
  import { ago, plural } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import type { SourceInfo } from '../../lib/types'
  import { save, saved, ui } from '../../lib/ui.svelte'
  import { kinds } from '../../lib/vocab'
  let { wizard = false, received = $bindable(false) }: { wizard?: boolean; received?: boolean } = $props()
  type Kind = 'trunk_recorder_pro' | 'sdrtrunk' | 'trunk_recorder' | 'rdio_scanner' | 'folder'
  const about: Record<Kind, string> = { sdrtrunk: 'The desktop program with the waterfall', trunk_recorder: 'Command line, with a config.json', trunk_recorder_pro: 'Trunk Recorder with a web page', rdio_scanner: 'Passes on what it already gets', folder: 'Audio files appearing in a folder' }
  let sources = $state.raw<SourceInfo[]>([]), urls = $state.raw<string[]>([]), error = $state(''), loaded = $state(false)
  let kind = $state<Kind | null>(saved<Kind | null>('setup-recorder', null))
  let sameComputer = $state(/^(localhost|127\.)/.test(location.hostname))
  let key = $state(''), making = $state(false)
  // SDRTrunk 2 lets us in; older ones send calls themselves.
  let sends = $state(false), here = $state.raw<{ kind: 'trunk_recorder_pro' | 'sdrtrunk'; url: string }[]>([])
  let url = $state('http://'), token = $state(''), path = $state(''), system = $state(''), remove = $state(false)
  const started = Date.now()
  async function load() { try { const r = await api<{ sources: SourceInfo[]; uploadUrls: string[] }>('/sources'); sources = r.sources; urls = r.uploadUrls; error = ''; loaded = true; if (r.sources.some((s) => s.lastCallAt)) received = true } catch (e) { error = message(e) } }
  onMount(() => {
    void load()
    api<{ found: typeof here }>('/sources/found').then((r) => { here = r.found }).catch(() => { /* the address can still be typed */ })
    const stop = [live.on('call_added', () => { if (!received) { received = true; void load() } }), live.on('status_changed', load)], t = setInterval(load, 15_000)
    return () => { stop.forEach((f) => f()); clearInterval(t) }
  })
  const base = $derived.by(() => {
    const isLocal = (u: string) => /\/\/(localhost|127\.)/.test(u)
    // The list holds full upload addresses; most recorders add the path themselves.
    return (urls.find((u) => isLocal(u) === sameComputer) ?? urls[0] ?? location.origin).replace(/\/api\/call-upload$/, '')
  })
  const links = $derived(settings.draft ? [...settings.draft.ingest.trunkRecorderPro, ...settings.draft.ingest.sdrtrunk].map((s) => s.url) : [])
  const spotted = $derived(here.filter((h) => !links.includes(h.url)))
  async function choose(k: Kind) { const at = spotted.find((h) => h.kind === k); url = at?.url ?? 'http://'; token = ''; sends = false; kind = k; save('setup-recorder', k); key = '' }
  async function makeKey() { making = true; const r = await ui.attempt(() => post<{ key: string }>('/keys', { name: kinds[kind!] })); if (r) key = r.key; making = false }
  const addLink = () => ui.attempt(() => settings.change((c) => { c.ingest[kind === 'sdrtrunk' ? 'sdrtrunk' : 'trunkRecorderPro'].push({ enabled: true, url: url.trim().replace(/\/+$/, ''), token: token.trim() }) }), 'Connected. Calls will appear as they happen.').then(() => { url = 'http://'; token = ''; setTimeout(load, 1500) })
  const addFolder = () => ui.attempt(() => settings.change((c) => { c.ingest.folders.push({ enabled: true, path: path.trim(), systemName: system.trim(), deleteAfterImport: remove }) }), 'Watching the folder').then(() => { path = ''; setTimeout(load, 1500) })
  const trConfig = $derived(JSON.stringify({ plugins: [{ name: 'rdioscanner_uploader', library: 'librdioscanner_uploader.so', server: base, systems: [{ shortName: 'your-short-name', apiKey: key || 'your-key', systemId: 1 }] }] }, null, 2))
  const stateNames = { live: 'Receiving', idle: 'Quiet', error: 'Problem', waiting: 'Waiting for the first call' }
</script>
<div class="stack">
  {#if !wizard}
    {#if sources.length}<ul class="list">{#each sources as s, i (i)}<li><Icon name={s.state === 'error' ? 'close' : s.state === 'live' ? 'check' : 'more'} /><div class="grow"><strong>{s.name}</strong> <span class="dim">{kinds[s.kind] ?? s.kind}</span><p class="small dim">{s.detail}</p></div><div class="right"><span class={{ bad: s.state === 'error' }}>{stateNames[s.state]}</span><p class="small dim">{s.lastCallAt ? `${ago(s.lastCallAt, live.now)}, ${plural(s.callsHour, 'call')} this hour` : ''}</p></div></li>{/each}</ul>
    {:else}<State loading={!loaded && !error} {error} retry={load} title="No recorder connected yet">Choose the program that records your radio below.</State>{/if}
    <h3>Add a recorder</h3>
  {/if}
  {#if wizard}<details class="notice"><summary><strong>Used Scanner Map before?</strong> Bring your old calls and settings over</summary><OldCopy /></details>{/if}
  {#each spotted as h (h.url)}<div class="notice good row wrap"><span class="grow"><strong>{kinds[h.kind]}</strong> is running on this computer.</span><button class="btn primary" disabled={settings.saving} onclick={async () => { await choose(h.kind); if (h.kind === 'trunk_recorder_pro') void addLink() }}>{h.kind === 'sdrtrunk' ? 'Set it up' : 'Connect'}</button></div>{/each}
  <div class="kinds" role="radiogroup" aria-label="What records your radio?">
    {#each Object.keys(about) as k (k)}<button role="radio" aria-checked={kind === k} onclick={() => choose(k as Kind)}><strong>{k === 'folder' ? 'A folder of recordings' : kinds[k]}</strong><span class="small">{about[k as Kind]}</span></button>{/each}
  </div>
  {#if kind === 'trunk_recorder_pro'}
    <p>Scanner Map fetches the calls itself, so there is nothing to set up in Trunk Recorder Pro.</p>
    <ol><li>Start Trunk Recorder Pro and open its page in your browser.</li><li>Copy the address from the top of the browser, up to and including the number after the colon. On this computer it's usually <button class="link mono" onclick={() => (url = 'http://127.0.0.1:8080')}>http://127.0.0.1:8080</button>.</li><li>Paste it below, press Try it first, then Connect.</li></ol>
    <Field label="Its web address" hint="If it runs on another computer, use that computer's address, like http://192.168.1.20:8080"><input class="input" type="url" bind:value={url} /></Field>
    <Field label="Access token" hint="Only if its sign-in is on."><input class="input" type="password" autocomplete="off" bind:value={token} /></Field>
    <div class="row wrap"><button class="btn primary" disabled={url.length < 11 || settings.saving} onclick={addLink}>Connect</button><Test what="source" label="Try it first" body={() => ({ kind, enabled: true, url: url.trim(), token: token.trim() })} /></div>
  {:else if kind === 'sdrtrunk' && !sends}
    <p>Scanner Map connects to SDRTrunk's own web server and fetches the calls itself. You also get live sound and see who is talking. This needs SDRTrunk 2.</p>
    <ol><li>In SDRTrunk, open its settings. Under <b>Services</b>, choose <b>Web Server</b> and tick <b>Enable the web server</b>.</li><li>Choose <b>Web Accounts</b> below it. Press <b>New Account</b>, give it any name and the role <b>Listener</b>. It shows a temporary password.</li><li>Open SDRTrunk's own web page at the address below, sign in with that name and password, and choose a new password. Until then its token doesn't work.</li><li>Back in Web Accounts, select that account, press <b>New API Token</b> and copy the token.</li><li>Paste it below, press Try it first, then Connect.</li></ol>
    <Field label="Its web address" hint="On this computer it's usually http://127.0.0.1:8080. If SDRTrunk runs on another computer, let its web server listen on all addresses and use that computer's address."><input class="input" type="url" bind:value={url} placeholder="http://127.0.0.1:8080" /></Field>
    <Field label="API token"><input class="input" type="password" autocomplete="off" bind:value={token} /></Field>
    <div class="row wrap"><button class="btn primary" disabled={url.length < 11 || !token.trim() || settings.saving} onclick={addLink}>Connect</button><Test what="source" label="Try it first" body={() => ({ kind, enabled: true, url: url.trim(), token: token.trim() })} /></div>
    <p><button class="link" onclick={() => (sends = true)}>I have SDRTrunk 1, or it should send its calls here</button></p>
  {:else if kind === 'folder'}
    <Field label="Folder on this computer" hint="Looks for audio with Trunk Recorder details beside it, or SDRTrunk file names."><input class="input" placeholder="C:\Recordings" bind:value={path} /></Field>
    <Field label="System name" hint="Used when the files don't say."><input class="input" bind:value={system} /></Field>
    <Toggle label="Delete files once they're read" bind:checked={remove} />
    <div><button class="btn primary" disabled={!path.trim() || settings.saving} onclick={addFolder}>Watch this folder</button></div>
  {:else if kind}
    <p>{kinds[kind]} sends its calls to Scanner Map. It needs two things: an address and a key.</p>
    <Toggle label="{kinds[kind]} runs on the same computer as Scanner Map" bind:checked={sameComputer} />
    <h4>1. Get the address and key</h4>
    {#if !key}<div class="row wrap"><button class="btn primary" disabled={making} onclick={makeKey}>Make a key for it</button><span class="dim small">A key lets this recorder send calls. You can switch it off later.</span></div>
    {:else}
      <p class="notice good">Copy the key now. It isn't shown again.</p>
      {#if kind === 'sdrtrunk'}<Copy label="RdioScanner URL" value="{base}/api/call-upload" />{:else if kind === 'trunk_recorder'}<Copy label="Server" value={base} />{:else}<Copy label="URL" value={base} />{/if}<Copy label="API key" value={key} />
      {#if !sameComputer && /\/\/(localhost|127\.)/.test(base)}<p class="notice warn">Put this computer's network address in place of localhost, or the recorder won't find it.</p>{/if}
    {/if}
    {#if kind === 'sdrtrunk'}
      <p class="small"><button class="link" onclick={() => (sends = false)}>Connect to SDRTrunk 2 instead</button></p>
      <h4>2. Add Scanner Map in SDRTrunk</h4>
      <ol><li>Open the Playlist Editor and choose the <b>Streaming</b> tab.</li><li>Press <b>New</b> and choose <b>Rdio Scanner</b>. Scanner Map understands the same format.</li><li>Fill in <b>Name</b> (Scanner Map, for example), the <b>API Key</b> and the <b>RdioScanner URL</b> from step 1.</li><li><b>System ID</b> can be any number, but use a different one for each radio system.</li><li>Switch on <b>Enabled</b> and press <b>Save</b>.</li></ol>
      <h4>3. Choose what it sends</h4>
      <p class="notice">Don't skip this one: SDRTrunk sends nothing until talkgroups are added to the stream.</p>
      <ol><li>Still under Streaming, select the new stream and open the <b>Aliases</b> tab below it.</li><li>Select the talkgroups under Available and press <b>&gt;</b>, or <b>&gt;&gt;</b> for all of them, to move them to Selected.</li><li>No talkgroups there? Make them under the main Aliases tab first. One alias can cover a whole range of talkgroups.</li></ol>
    {:else if kind === 'trunk_recorder'}
      <h4>2. Add Scanner Map to config.json</h4>
      <ol><li>Open Trunk Recorder's config.json and paste this in at the top level, next to "sources" and "systems". If there is already a "plugins" list, add only the part between its square brackets.</li><li>Set <b>shortName</b> to the shortName your system already has in that file. If they differ, nothing is sent.</li><li>For more than one radio system, repeat the part inside "systems" with a different systemId.</li></ol>
      <pre class="mono">{trConfig}</pre><Copy label="The same, to copy" value={trConfig} />
      <h4>3. Restart Trunk Recorder</h4>
      <p>It reads config.json only when it starts.</p>
    {:else}
      <h4>2. Add Scanner Map in Rdio Scanner</h4>
      <ol><li>Open Rdio Scanner's admin page, then Config, then Downstreams.</li><li>Press New downstream and paste the address and the key.</li><li>Choose which systems to send, then save.</li></ol>
    {/if}
    <details><summary>Nothing arrives?</summary><ul>
      <li>Calls arrive after someone has finished talking, so wait for some radio traffic first.</li>
      <li>Is the recorder on another computer? Open {base} in a browser there. If that page doesn't load, allow Scanner Map through the firewall on this computer.</li>
      <li>Check that the key was copied whole. If you lost it, make a new one.</li>
      {#if kind === 'sdrtrunk'}<li>In SDRTrunk's Streaming tab, look at Stream Status and Last Error next to the stream.</li>{:else if kind === 'trunk_recorder'}<li>Trunk Recorder prints upload errors in its own window or log.</li>{/if}
    </ul></details>
  {/if}
  {#if wizard && kind}
    <p class={['wait', { got: received }]} role="status"><Icon name={received ? 'check' : 'listen'} />{#if received}<strong>Received! Your first call is in.</strong>{:else}Waiting for the first call… {live.now - started > 90_000 ? 'Still nothing. Is anything being said on the radio right now? You can carry on; calls will come in by themselves.' : 'This changes by itself when one arrives.'}{/if}</p>
  {/if}
  {#if !wizard && settings.draft}
    {const g = $derived(settings.draft.ingest)}
    {#if g.trunkRecorderPro.length || g.sdrtrunk.length || g.folders.length}<h3>Connections</h3>
      {#each g.trunkRecorderPro as s, i (i)}<div class="conn"><Toggle label="Trunk Recorder Pro" bind:checked={s.enabled} /><input class="input" aria-label="Address" bind:value={s.url} /><input class="input" type="password" autocomplete="off" aria-label="Access token" placeholder="Access token" bind:value={s.token} /><button class="btn icon" aria-label="Remove" onclick={() => (g.trunkRecorderPro = g.trunkRecorderPro.filter((_, n) => n !== i))}><Icon name="trash" size={17} /></button></div>{/each}
      {#each g.sdrtrunk as s, i (i)}<div class="conn"><Toggle label="SDRTrunk" bind:checked={s.enabled} /><input class="input" aria-label="Address" bind:value={s.url} /><input class="input" type="password" autocomplete="off" aria-label="API token" placeholder="API token" bind:value={s.token} /><button class="btn icon" aria-label="Remove" onclick={() => (g.sdrtrunk = g.sdrtrunk.filter((_, n) => n !== i))}><Icon name="trash" size={17} /></button></div>{/each}
      {#each g.folders as s, i (i)}<div class="conn"><Toggle label="Folder" bind:checked={s.enabled} /><input class="input" aria-label="Folder" bind:value={s.path} /><input class="input" aria-label="System name" placeholder="System name" bind:value={s.systemName} /><button class="btn icon" aria-label="Remove" onclick={() => (g.folders = g.folders.filter((_, n) => n !== i))}><Icon name="trash" size={17} /></button></div>{/each}{/if}
    <h3>Which calls to keep</h3>
    <Field label="Shortest call, in seconds"><input class="input" type="number" min="0" step="0.1" value={g.minDurationMs / 1000} onchange={(e) => (g.minDurationMs = Math.round(Number(e.currentTarget.value) * 1000))} /></Field>
    <Field label="Same call heard twice, within seconds" hint="Two recorders hearing one transmission count as one call."><input class="input" type="number" min="0" step="0.5" value={g.dedupeWindowMs / 1000} onchange={(e) => (g.dedupeWindowMs = Math.round(Number(e.currentTarget.value) * 1000))} /></Field>
  {/if}
</div>
<style>
  .kinds { display: grid; grid-template-columns: repeat(auto-fit, minmax(190px, 1fr)); gap: 8px; } .kinds button { display: grid; gap: 2px; text-align: left; padding: 12px 14px; border: 1px solid var(--line-strong); border-radius: var(--r); background: var(--panel); color: var(--ink); align-content: start; } .kinds button span { color: var(--ink-2); } .kinds button:hover { background: var(--raised); } .kinds [aria-checked='true'] { outline: 3px solid var(--ink); outline-offset: -2px; background: var(--raised); }
  h4 { margin: 10px 0 0; } .link { background: none; border: 0; padding: 0; color: inherit; text-decoration: underline; cursor: pointer; font-size: inherit; } details ul { margin: 8px 0 0; padding-left: 22px; display: grid; gap: 6px; } summary { cursor: pointer; }
  ol { margin: 0; padding-left: 22px; display: grid; gap: 6px; } pre { overflow: auto; background: var(--well); padding: 12px; margin: 0; max-width: 620px; }
  .wait { display: flex; gap: 11px; align-items: center; padding: 14px; background: var(--well); } .got { background: linear-gradient(var(--lcd), var(--lcd-2)); color: var(--lcd-ink); font-size: 1.125rem; }
  .list { list-style: none; margin: 0; padding: 0; } .list li { display: flex; gap: 12px; align-items: center; padding: 11px 0; border-bottom: 1px solid var(--line); } .right { text-align: right; } .bad { color: var(--bad); font-weight: 600; }
  .conn { display: grid; grid-template-columns: 170px 1fr 1fr auto; gap: 8px; align-items: center; } @media (max-width: 700px) { .conn { grid-template-columns: 1fr auto; } .conn .input { grid-column: 1; } }
</style>
