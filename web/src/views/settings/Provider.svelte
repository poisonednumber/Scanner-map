<script lang="ts">
  import { onMount } from 'svelte'
  import Field from '../../components/Field.svelte'
  import Job from '../../components/Job.svelte'
  import Test from '../../components/Test.svelte'
  import { api, message, post, query } from '../../lib/api'
  import { settings } from '../../lib/config.svelte'
  import { bytes } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import type { EngineStatus, HardwareInfo, OwnModel } from '../../lib/types'
  import { ui } from '../../lib/ui.svelte'
  import Backups from './Backups.svelte'
  import Own from './Own.svelte'
  import Share from './Share.svelte'
  // Speech and AI are chosen the same way: run it here, use a service, use your own, or none.
  let { kind }: { kind: 'speech' | 'ai' } = $props()
  const c = $derived(kind === 'speech' ? settings.draft!.speech : settings.draft!.ai)
  const remoteModel = $derived(kind === 'speech' ? settings.draft!.speech.remoteModel : settings.draft!.ai.model)
  const setModel = (v: string) => { if (kind === 'speech') settings.draft!.speech.remoteModel = v; else settings.draft!.ai.model = v }
  const options = $derived<[string, string, string][]>(kind === 'speech'
    ? [['managed', 'On this computer', 'Private and free. Scanner Map looks after it.'], ['openai', 'An online service', 'OpenAI, Groq or anything that works the same way. Audio leaves your home and usually costs money.'], ['whisper_server', 'My own whisper.cpp server', ''], ['icad', 'iCAD Transcribe', ''], ['upstream', "My recorder's own text", 'For recorders that already write calls down.'], ['off', 'None', 'Calls play, but nothing is written down or mapped.']]
    : [['managed', 'On this computer', 'Private and free. Scanner Map looks after it.'], ['ollama', 'Ollama', 'Free and private, if you already run it here or on another computer.'], ['anthropic', 'Claude', 'Online, needs an API key and costs money per call. Transcripts are sent to Anthropic.'], ['openai', 'OpenAI or another service', 'OpenAI, Groq, LM Studio or anything that works the same way. Online ones get your transcripts and usually cost money.'], ['off', 'None', 'Built-in rules still find addresses, call types, incidents and units. Written summaries and questions need AI.']])
  const presets: Record<string, [string, string, string][]> = {
    speech: [['OpenAI', 'https://api.openai.com/v1', 'whisper-1'], ['Groq', 'https://api.groq.com/openai/v1', 'whisper-large-v3-turbo']], ai: [['OpenAI', 'https://api.openai.com/v1', 'gpt-5-mini'], ['LM Studio', 'http://localhost:1234/v1', '']],
  }
  let hw = $state.raw<HardwareInfo | null>(null), engine = $state.raw<EngineStatus | undefined>(undefined), ollama = $state.raw<string[]>([]), note = $state(''), model = $state('')
  const load = () => api<{ engines: EngineStatus[] }>('/engines').then((r) => (engine = r.engines.find((e) => e.kind === kind))).catch(() => {})
  let own = $state.raw<OwnModel[]>([])
  const loadOwn = () => { if (kind === 'speech') api<{ models: OwnModel[] }>('/engines/own').then((r) => (own = r.models)).catch(() => {}) }
  onMount(() => { void load(); loadOwn(); api<HardwareInfo>('/hardware').then((h) => { hw = h; model = c.model || best(h)?.model || '' }).catch((e) => (note = message(e))); return live.on('status_changed', () => { void load(); loadOwn(); void settings.sync() }) })
  const best = (h: HardwareInfo) => { const t = [...h.recommendation.tiers].sort((a, b) => Number(b.recommended) - Number(a.recommended)); return t.map((x) => x[kind]).find((x) => x) }
  // A bigger model than the suggested one may not fit twice.
  const size = (id?: string) => hw?.catalog.models.find((m) => m.id === id)?.memoryMb ?? 0
  const roomy = $derived(!!hw?.recommendation.moreSpeech && size(c.model || best(hw)?.model) <= size(best(hw)?.model))
  const install = () => ui.attempt(() => post('/engines/install', { kind, model, accel: best(hw!)?.accel ?? 'auto' }), 'Downloading. You can leave this page.')
  const findOllama = async () => { note = ''; try { ollama = (await api<{ models: string[] }>(`/ollama${query({ url: c.url })}`)).models; if (!ollama.length) note = 'Ollama is running but has no models yet.'; else if (!settings.draft!.ai.model) setModel(ollama[0]!) } catch (e) { note = message(e) } }
  const pick = (p: string) => { c.provider = p; note = ''; if (p === 'anthropic' && !remoteModel.startsWith('claude')) { setModel('claude-haiku-5-5'); c.url = '' } if (p === 'ollama') { if (!c.url) c.url = 'http://127.0.0.1:11434'; void findOllama() } }
  const stateText: Record<string, string> = { off: 'Not running', installing: 'Downloading', starting: 'Starting', running: 'Running', error: 'Stopped with a problem' }
</script>
<div class="stack">
  {#if kind === 'ai'}<p class="dim intro">AI writes the summaries, answers questions about your calls, and helps when wording is garbled or a call could belong to two incidents. Addresses, the map, the incident board and unit tracking work without it.</p>{/if}
  <fieldset><legend>{kind === 'speech' ? 'Who writes down the calls?' : 'Who works out what each call is about?'}</legend>
    {#each options as [v, n, h] (v)}<label class="opt"><input type="radio" name="{kind}-provider" checked={c.provider === v} onchange={() => pick(v)} /><span><strong>{n}</strong>{#if h}<span class="small dim">{h}</span>{/if}</span></label>{/each}</fieldset>
  {#if c.provider === 'managed'}
    {#if hw}
      <p class="dim">{hw.recommendation.summary}</p>
      <Field label="Model"><select class="input" bind:value={model}>{#each hw.catalog.models.filter((m) => m.kind === kind) as m (m.id)}<option value={m.id}>{m.name} ({bytes(m.sizeBytes)}){best(hw)?.model === m.id ? ', recommended' : ''}</option>{/each}{#if own.length}<optgroup label="Your own">{#each own as m (m.id)}<option value={m.id}>{m.name} ({bytes(m.sizeBytes)})</option>{/each}</optgroup>{/if}</select></Field>
      <p class="small dim">{hw.catalog.models.find((m) => m.id === model)?.about}</p>
      <div class="row wrap"><button class="btn primary" onclick={install} disabled={!model || engine?.state === 'installing'}>{model.startsWith('own/') ? 'Use this model' : engine?.model === model && engine.state !== 'off' ? 'Install again' : 'Download and use'}</button>{#if engine}<span>{stateText[engine.state] ?? engine.state}{engine.detail ? `. ${engine.detail}` : ''}</span>{/if}</div>
    {:else if !note}<p class="dim">Looking at this computer…</p>{/if}
    <Job job="engine:{kind}" />
    {#if kind === 'speech'}<details class="own"><summary>Use a model of your own</summary><div class="stack"><Own models={own} accel={hw ? (best(hw)?.accel ?? 'auto') : 'auto'} reload={loadOwn} /></div></details>{/if}
  {:else if c.provider !== 'off' && c.provider !== 'upstream'}
    {#if c.provider === 'openai'}<div class="row wrap">{#each presets[kind]! as [n, u, m] (n)}<button type="button" class="btn sm" aria-pressed={c.url === u} onclick={() => { c.url = u; setModel(m) }}>{n}</button>{/each}</div>{/if}
    {#if c.provider !== 'anthropic'}<Field label="Address"><input class="input" type="url" placeholder="http://192.168.1.20:8080" bind:value={c.url} /></Field>{/if}
    {#if c.provider === 'ollama'}<div class="row wrap"><button type="button" class="btn sm" onclick={findOllama}>Look for models</button></div>{/if}
    {#if c.provider !== 'ollama' && c.provider !== 'whisper_server'}<Field label="API key" hint="Kept on this computer and never shown again."><input class="input" type="password" autocomplete="off" bind:value={c.apiKey} /></Field>{/if}
    {#if c.provider !== 'whisper_server' && c.provider !== 'icad'}<Field label="Model"><input class="input" list="{kind}-models" value={remoteModel} oninput={(e) => setModel(e.currentTarget.value)} /><datalist id="{kind}-models">{#each ollama as m (m)}<option value={m}></option>{/each}</datalist></Field>{/if}
    {#if kind === 'ai' && c.provider !== 'anthropic'}<Field label="Context length" hint="In tokens, as set where the model runs. In LM Studio it's the Context Length the model was loaded with. Too high here, and long questions are refused."><input class="input" type="number" min="2048" max="200000" step="1024" bind:value={settings.draft!.ai.contextTokens} /></Field>{/if}
  {/if}
  {#if note}<p class="notice warn" role="alert">{note}</p>{/if}
  {#if c.provider !== 'off' && c.provider !== 'upstream'}<Test what={kind} body={() => $state.snapshot(c)} />{/if}
  {#if kind === 'speech' && c.provider !== 'off' && c.provider !== 'upstream'}<Share more={roomy ? hw!.recommendation.moreSpeech! : null} />{/if}
  {#if kind === 'ai' && c.provider !== 'off'}<Backups models={hw?.catalog.models.filter((m) => m.kind === 'ai') ?? []} />{/if}
</div>
<style>.own summary { cursor: pointer; font-weight: 500; padding: 4px 0 10px; } .intro { max-width: 680px; } fieldset { border: 0; padding: 0; margin: 0; display: grid; gap: 9px; } legend { font-weight: 500; padding: 0 0 9px; } .opt { display: flex; gap: 11px; max-width: 600px; } .opt span span { display: block; }</style>
