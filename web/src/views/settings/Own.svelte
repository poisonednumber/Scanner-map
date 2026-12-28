<script lang="ts">
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import Job from '../../components/Job.svelte'
  import { api, message, post } from '../../lib/api'
  import { settings } from '../../lib/config.svelte'
  import { bytes, dateTime } from '../../lib/format'
  import { gain, sendModel, useModel } from '../../lib/training'
  import type { OwnModel } from '../../lib/types'
  import { ui } from '../../lib/ui.svelte'
  // Speech models that aren't on the list: trained here, sent as a file, or fetched from a link.
  let { models, accel = 'auto', reload, adding = true }: { models: OwnModel[]; accel?: string; reload: () => void; adding?: boolean } = $props()
  const now = $derived(settings.draft!.speech.provider === 'managed' ? settings.draft!.speech.model : '')
  let part = $state<number | null>(null), wrong = $state(''), url = $state('')
  async function send(e: Event & { currentTarget: HTMLInputElement }) {
    const file = e.currentTarget.files?.[0]
    e.currentTarget.value = ''
    if (!file) return
    part = 0; wrong = ''
    try { await sendModel(file, (p) => (part = p)); ui.toast('The model is here. Press Use to switch to it.'); reload() } catch (x) { wrong = message(x) }
    part = null
  }
  const use = (id: string) => ui.attempt(() => useModel(id, accel), 'Switching. The next call is written down by this model.')
  const fetchIt = async () => { if ((await ui.attempt(() => post('/engines/own', { url }))) !== undefined) url = '' }
  const remove = async (m: OwnModel) => { if (confirm(`Delete the model ${m.name}? This can't be undone.`) && (await ui.attempt(() => api('/engines/own', { method: 'DELETE', body: { id: m.id } }), 'Model deleted')) !== undefined) reload() }
</script>
{#if models.length}
  <ul>
    {#each models as m (m.id)}
      <li><div class="grow"><strong>{m.name}</strong><span class="small dim">{bytes(m.sizeBytes)}, {dateTime(m.at)}</span>
        {#if m.trained}<span class="small">{#if gain(m.trained.before, m.trained.after)}{gain(m.trained.before, m.trained.after)}, tested on {m.trained.tested} recordings it never learned from.{/if} Learned from {m.trained.examples}.</span>{/if}</div>
        {#if now === m.id}<span class="used"><Icon name="check" size={16} />In use</span>{:else}<button class="btn sm" onclick={() => use(m.id)}>Use</button><button class="btn sm icon" aria-label="Delete {m.name}" title="Delete" onclick={() => remove(m)}><Icon name="trash" size={16} /></button>{/if}</li>
    {/each}
  </ul>
{/if}
{#if adding}
  <p class="small dim">Any Whisper model made for whisper.cpp works: a ggml file ending in .bin. Only use files from people you trust.</p>
  <div class="row wrap"><label class={['btn', 'sm', { off: part !== null }]}><Icon name="plus" size={15} />Choose a file<input type="file" accept=".bin" disabled={part !== null} onchange={send} /></label>
    {#if part !== null}<progress max="1" value={part} aria-label="Sending the model"></progress><span class="num small">{Math.round(part * 100)}%</span>{/if}</div>
  {#if wrong}<p class="notice warn" role="alert">{wrong}</p>{/if}
  <Field label="Or a link to one"><div class="row"><input class="input" type="url" placeholder="https://huggingface.co/…/ggml-model.bin" bind:value={url} /><button type="button" class="btn sm" disabled={!url.trim()} onclick={fetchIt}>Download</button></div></Field>
  <Job job="engine:own" />
{/if}
<style>
  ul { list-style: none; margin: 0; padding: 0; max-width: 680px; } li { display: flex; gap: 10px; align-items: center; padding: 10px 0; border-bottom: 1px solid var(--line); } li div { min-width: 0; overflow-wrap: anywhere; } li div span { display: block; }
  .used { display: inline-flex; gap: 5px; align-items: center; font-weight: 600; color: var(--good, var(--ink)); } input[type='file'] { position: absolute; opacity: 0; width: 1px; height: 1px; } label.btn { cursor: pointer; } label.btn:focus-within { outline: 2px solid var(--focus); outline-offset: 2px; } .off { opacity: 0.5; } progress { flex: 1; max-width: 300px; accent-color: var(--ink); }
</style>
