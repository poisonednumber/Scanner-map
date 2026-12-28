<script lang="ts">
  import { onMount } from 'svelte'
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import Test from '../../components/Test.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import { api } from '../../lib/api'
  import { settings } from '../../lib/config.svelte'
  import { live } from '../../lib/live.svelte'
  import type { MoreSpeech, Transcriber } from '../../lib/types'
  // More than one transcriber: side by side here, and on other computers.
  let { more }: { more: MoreSpeech | null } = $props()
  const c = $derived(settings.draft!.speech)
  let who = $state.raw<Transcriber[]>([])
  const load = () => api<{ transcribers?: Transcriber[] }>('/engines').then((r) => (who = r.transcribers ?? [])).catch(() => {})
  onMount(() => { void load(); const t = setInterval(load, 10_000), off = live.on('status_changed', load); return () => { clearInterval(t); off() } })
  const waits = $derived([...new Set([5, 10, 15, 30, 60, 120, c.behindAfterS])].sort((a, b) => a - b))
  const add = () => (c.helpers = [...c.helpers, { enabled: true, when: 'always', name: '', provider: 'whisper_server', url: '', apiKey: '', remoteModel: '' }])
</script>
<section class="stack" aria-labelledby="share">
  <h3 id="share">Share the work</h3>
  <p class="dim small intro">For big or busy systems. Each call goes to whichever transcriber will finish it first, and when one is off the others carry on. A helper can also be kept for busy times only.</p>
  {#if c.provider === 'managed'}
    <Field label="Transcribers on this computer" hint={more ? more.reason : 'One is the safe choice here.'}><select class="input" bind:value={c.copies}>{#each [1, 2, 3, 4] as n (n)}<option value={n}>{n}{n === (more?.copies ?? 1) ? ', suggested for a busy system' : ''}</option>{/each}</select></Field>
    {#if c.copies > (more?.copies ?? 1)}<p class="notice warn small">Each one needs its own share of memory. When the graphics card is full, two are slower than one.</p>{/if}
  {/if}
  <h4>Other computers and services</h4>
  <p class="dim small intro">A second computer with a good graphics card helps most. Run a whisper.cpp server on it, or add an online service.</p>
  {#each c.helpers as h, i (i)}
    <div class="box stack">
      <div class="row"><Toggle label={h.name || `Helper ${i + 1}`} bind:checked={h.enabled} /><span class="grow"></span><button type="button" class="btn icon quiet" aria-label="Remove {h.name || `helper ${i + 1}`}" onclick={() => (c.helpers = c.helpers.filter((_, n) => n !== i))}><Icon name="trash" size={18} /></button></div>
      <Field label="Name"><input class="input" placeholder="Office PC" bind:value={h.name} /></Field>
      <Field label="What it runs"><select class="input" bind:value={h.provider}><option value="whisper_server">whisper.cpp server</option><option value="openai">Online service, or anything that works like OpenAI</option><option value="icad">iCAD Transcribe</option></select></Field>
      <Field label="Address"><input class="input" type="url" placeholder="http://192.168.1.20:8080" bind:value={h.url} /></Field>
      <Field label="When it helps" hint={h.when === 'behind' ? 'It leaves the calls alone until they have to wait, or until the others are off.' : 'It takes part of the calls all the time.'}><select class="input" bind:value={h.when}><option value="always">Always</option><option value="behind">Only when the others get behind</option></select></Field>
      {#if h.provider !== 'whisper_server'}<Field label="API key" hint="Kept on this computer and never shown again."><input class="input" type="password" autocomplete="off" bind:value={h.apiKey} /></Field>{/if}
      {#if h.provider === 'openai'}<Field label="Model"><input class="input" placeholder="whisper-large-v3-turbo" bind:value={h.remoteModel} /></Field>{/if}
      {#if h.url}<Test what="speech" body={() => ({ ...$state.snapshot(c), provider: 'helper', helpers: [$state.snapshot(h)] })} />{/if}
    </div>
  {/each}
  {#if c.helpers.some((h) => h.when === 'behind')}<Field label="Behind means a call waits longer than"><select class="input" bind:value={c.behindAfterS}>{#each waits as n (n)}<option value={n}>{n < 60 ? `${n} seconds` : n === 60 ? '1 minute' : `${n / 60} minutes`}</option>{/each}</select></Field>{/if}
  <div><button type="button" class="btn sm" onclick={add}><Icon name="plus" size={15} />Add a computer or service</button></div>
  {#if who.length > 1}<table><thead><tr><th>Transcriber</th><th>Calls done</th><th>10-second call</th></tr></thead><tbody>
    {#each who as w (w.name)}<tr><td>{w.name}{#if w.trouble}<span class="small bad">Skipped for now: {w.trouble}</span>{/if}</td><td class="num">{w.done}</td><td class="num">{w.tenSecondsIn == null ? 'none yet' : `${w.tenSecondsIn.toFixed(1)} s`}</td></tr>{/each}</tbody></table>{/if}
</section>
<style>.intro { max-width: 600px; } h4 { margin: 6px 0 0; font-weight: 500; } .box { padding: 14px; background: var(--panel); border: 1px solid var(--line); max-width: 600px; } table { max-width: 600px; border-collapse: collapse; } th, td { text-align: left; padding: 7px 14px 7px 0; border-bottom: 1px solid var(--line); font-weight: 400; vertical-align: top; } th { color: var(--ink-2); font-size: 0.875rem; } .bad { display: block; color: var(--bad); }</style>
