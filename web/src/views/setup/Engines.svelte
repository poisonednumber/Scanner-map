<script lang="ts">
  import { onMount } from 'svelte'
  import Job from '../../components/Job.svelte'
  import State from '../../components/State.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import { api, message, post } from '../../lib/api'
  import { settings } from '../../lib/config.svelte'
  import { bytes } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import type { HardwareInfo, Tier } from '../../lib/types'
  import { save, saved, ui } from '../../lib/ui.svelte'
  import Provider from '../settings/Provider.svelte'
  let hw = $state.raw<HardwareInfo | null>(null), error = $state(''), started = $state(saved('setup-engines', '')), own = $state(false), two = $state(false), others = $state(false), busy = $state(false)
  const load = () => api<HardwareInfo>('/hardware').then((h) => { hw = h; error = '' }).catch((e) => (error = message(e)))
  onMount(load)
  const main = $derived(hw?.recommendation.tiers.find((t) => t.recommended) ?? hw?.recommendation.tiers[0])
  async function use(t: Tier) {
    busy = true
    const ok = await ui.attempt(async () => {
      if (!t.ai) await settings.change((c) => { c.ai.provider = 'off' })
      if (t.speech && more) await settings.change((c) => { c.speech.copies = two ? more.copies : 1 })
      if (t.speech) await post('/engines/install', { kind: 'speech', model: t.speech.model, accel: t.speech.accel })
      if (t.ai) await post('/engines/install', { kind: 'ai', model: t.ai.model, accel: t.ai.accel })
      return true
    })
    busy = false
    if (ok) { started = t.id; save('setup-engines', t.id); own = false }
  }
  const more = $derived(hw?.recommendation.moreSpeech ?? null)
  const plain = $derived(hw?.recommendation.tiers.find((t) => !t.ai))
  const finished = $derived(['engine:speech', 'engine:ai'].map((k) => live.jobs[k]).filter((j) => j).every((j) => j!.done && !j!.error))
</script>
{#snippet card(t: Tier)}
  <article class={{ main: t === main }}>
    <h2>{t.name}</h2><p>{t.reason}</p>
    <dl>{#if t.speech}<dt>Speech to text</dt><dd><strong>{t.speech.name}</strong><span>{t.speech.speed}</span></dd>{/if}<dt>AI</dt><dd>{#if t.ai}<strong>{t.ai.name}</strong><span>{t.ai.speed}</span>{:else}<strong>None</strong><span>Built-in rules do the work</span>{/if}</dd></dl>
    {#if t === main && t.speech && more}<Toggle label="I have a big or busy system: run {more.copies} transcribers" hint={more.reason} bind:checked={two} />{/if}
    <div class="row wrap"><button class="btn primary" disabled={busy} onclick={() => use(t)}>{started === t.id ? 'Start again' : 'Use this'}</button>{#if t === main && t.ai && plain && started !== plain.id}<button class="btn" disabled={busy} onclick={() => use(plain!)}>Skip AI ({bytes(plain.downloadBytes)})</button>{/if}<span class="dim">{bytes(t.downloadBytes)} to download</span></div>
  </article>
{/snippet}
<div class="stack">
  {#if hw && main}
    <section class="what" aria-label="What each part does">
      <div><h2>Speech to text</h2><p>Writes down what was said. Everything else needs this: the map, incidents, search and alerts.</p></div>
      <div><h2>AI <span class="dim">optional</span></h2><p>Writes the hourly summary, answers questions like "what happened near the mall tonight?", and helps when a call was garbled.</p></div>
      <div><h2>Works without AI</h2><p>Finding addresses and pinning them, call types, the incident board and unit tracking. AI can't add an address nobody said.</p></div>
    </section>
    <p class="small dim">Not sure? Take the suggestion below. You can pause, change or remove AI at any time in Settings. On this computer it's free and nothing you hear is sent anywhere; an online service gets the text of your calls and may charge for it.</p>
    <p>Your computer: {hw.recommendation.summary}</p>
    {#if started}<div class="notice good stack"><strong>{finished ? 'Ready, or getting ready in the background.' : 'Downloading. You can carry on with setup.'}</strong><Job job="engine:speech" /><Job job="engine:ai" /></div>{/if}
    {@render card(main)}
    <p class="small dim">Big system, or a second computer with a good graphics card? It can share the transcribing, or be a backup for the AI. Add it below, or later in Settings under Speech to text.</p>
    {#each hw.recommendation.notes as n (n)}<p class="small dim">{n}</p>{/each}
    {#if hw.recommendation.tiers.length > 1}<div><button class="btn" aria-expanded={others} onclick={() => (others = !others)}>{others ? 'Hide other sizes' : 'Show other sizes'}</button></div>{#if others}{#each hw.recommendation.tiers.filter((t) => t !== main) as t (t.id)}{@render card(t)}{/each}{/if}{/if}
  {:else}<State loading={!error} {error} retry={load} />{/if}
  <div><button class="btn" aria-expanded={own} onclick={() => (own = !own)}>Use an online service, my own server or several</button></div>
  {#if own && settings.draft}<div class="two"><section class="stack"><h2>Speech to text</h2><Provider kind="speech" /></section><section class="stack"><h2>AI</h2><Provider kind="ai" /></section></div>{/if}
</div>
<style>.what { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 230px), 1fr)); gap: 18px 28px; } .what p { margin: 5px 0 0; color: var(--ink-2); } .what h2 .dim { font-weight: 400; } article { display: grid; gap: 11px; padding: 18px; background: var(--panel); border: 1px solid var(--line-strong); max-width: 680px; } .main { border-width: 2px; border-color: var(--ink); } dl { display: grid; grid-template-columns: auto 1fr; gap: 9px 18px; margin: 0; } dt { color: var(--ink-2); } dd { margin: 0; } dd span { display: block; color: var(--ink-2); font-size: 0.875rem; } .two { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 320px), 1fr)); gap: 28px; }</style>
