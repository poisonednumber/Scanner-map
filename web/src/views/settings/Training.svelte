<script lang="ts">
  import { onMount } from 'svelte'
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import Job from '../../components/Job.svelte'
  import State from '../../components/State.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import { api, del, message, post } from '../../lib/api'
  import { settings } from '../../lib/config.svelte'
  import { ago, plural } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import { gain } from '../../lib/training'
  import type { Example, HardwareInfo, OwnModel, TrainingInfo } from '../../lib/types'
  import { ui } from '../../lib/ui.svelte'
  import Own from './Own.svelte'
  const c = $derived(settings.draft!.speech.training)
  let info = $state.raw<TrainingInfo | null>(null), error = $state(''), models = $state.raw<OwnModel[]>([]), bases = $state.raw<[string, string][]>([])
  let shown = $state<'ready' | 'waiting'>('ready'), list = $state.raw<Example[]>([]), more = $state(false), editing = $state<number | null>(null), draft = $state(''), busy = $state(false)
  let address = $state(location.origin)
  // Only what's saved counts: the switch above may just have been flipped.
  const on = $derived(!!live.site?.training)
  const local = /^(localhost|127\.|\[::1\])/.test(location.host)
  async function load() {
    try { info = await api<TrainingInfo>('/training'); error = ''; models = (await api<{ models: OwnModel[] }>('/engines/own')).models.filter((m) => m.trained) } catch (e) { error = message(e) }
  }
  async function examples(older = false) {
    const want = shown, last = older ? list.at(-1)?.id : undefined
    try {
      const r = await api<{ examples: Example[]; more: boolean }>(`/training/examples?state=${want}${last ? `&before=${last}` : ''}`)
      if (want === shown) { list = older ? [...list, ...r.examples] : r.examples; more = r.more }
    } catch (e) { error = message(e) }
  }
  onMount(() => {
    void api<HardwareInfo>('/hardware').then((h) => (bases = h.catalog.models.filter((m) => m.kind === 'speech').map((m) => [m.id, m.name]))).catch(() => {})
    return live.on('status_changed', () => { if (on) void load(); void settings.sync() })
  })
  $effect(() => { if (on) void load() })
  $effect(() => { if (on && shown) void examples() })
  // The trainer tells how it's doing through the job; its result is part of the overview.
  $effect(() => { if (live.jobs.training?.done && on) void load() })
  async function decide(e: Example, text: string) { busy = true; if ((await ui.attempt(() => post(`/training/examples/${e.id}`, { text }), 'Saved')) !== undefined) { editing = null; await Promise.all([examples(), load()]) } busy = false }
  async function forget(e: Example) { if ((await ui.attempt(() => del(`/training/examples/${e.id}`), 'It won\'t be learned from')) !== undefined) { list = list.filter((x) => x.id !== e.id); void load() } }
  async function kit() {
    if (info?.hasKit && !confirm('Make a new kit? One you downloaded before stops working.')) return
    busy = true
    await ui.attempt(async () => {
      const r = await fetch('/api/training/kit', { method: 'POST', headers: { 'content-type': 'application/json', 'x-scanner-map': '1' }, body: JSON.stringify({ address }) })
      if (!r.ok) throw new Error(((await r.json().catch(() => null)) as { error?: string } | null)?.error ?? 'The kit could not be made.')
      const a = Object.assign(document.createElement('a'), { href: URL.createObjectURL(await r.blob()), download: 'scanner-map-trainer.zip' })
      a.click(); setTimeout(() => URL.revokeObjectURL(a.href), 10_000)
      return true
    }, 'Unzip it on the computer with the graphics card')
    busy = false; void load()
  }
  const run = $derived(info?.run)
  const baseName = $derived.by(() => { const n = c.base ? '' : bases.find((b) => b[0] === info?.base)?.[1]; return n ? `, ${n}` : '' })
</script>
<div class="stack">
  <p class="dim">Fix transcripts that are wrong, and teach the speech model from them. It gets better at your streets, your units and the sound of your radio.</p>
  <Toggle label="Learn from fixed transcripts" hint="Adds “Fix this transcript” to calls, and keeps each fix with a copy of its recording on this computer." bind:checked={c.enabled} />
  {#if c.enabled}
    <Field label="Who can fix transcripts" hint="Fixes by others wait until an admin agrees."><select class="input" bind:value={c.who}><option value="managers">Admins, and managers on Discord</option><option value="everyone">Everyone with an account, and everyone on the Discord server</option></select></Field>
    <Toggle label="Fix button under calls on Discord" hint="Needs the Discord bot with commands switched on." bind:checked={c.discord} />
    {#if !on}<p class="notice">Save to switch it on.</p>{/if}
  {/if}
  {#if on && c.enabled}
    {#if error}<State loading={false} {error} retry={() => { void load(); void examples() }} />{:else if info}
      <h2>What it can learn from</h2>
      <p><strong>{plural(info.ready, 'checked transcript')}</strong>, {plural(info.minutes, 'minute')} of radio. {info.changed} had mistakes in them; the others were right, which it learns from too.</p>
      {#if info.ready < 300}<div class="goal"><progress max="300" value={info.ready} aria-label="Checked transcripts"></progress><p class="small dim">{info.ready < info.least ? `Training starts at ${info.least}. ` : ''}Around 300 makes a clear difference, and more is better. Mix good and bad reception.</p></div>{/if}

      <h2>Train</h2>
      <p class="dim">Training runs on a computer with an NVIDIA graphics card, with roughly 6 GB of its memory for Small, 10 GB for Turbo and 16 GB for Large. It can be another computer than this one. Unzip the kit there and start Train.bat; it fetches the transcripts, learns, tests itself, and sends the new model here.</p>
      <Field label="Start from" hint="The model you use now is best, unless this one is too large for that computer."><select class="input" bind:value={c.base}><option value="">The model in use{baseName}</option>{#each bases as [id, name] (id)}<option value={id}>{name}</option>{/each}</select></Field>
      <Field label="How long to learn" hint="It stops by itself when it no longer gets better."><select class="input" bind:value={c.effort}><option value="light">Short</option><option value="normal">Normal</option><option value="thorough">Long</option></select></Field>
      <Field label="Address the trainer uses" hint={local ? 'This only works on this very computer. For another one, give the address it opens Scanner Map with.' : ''}><input class="input" type="url" bind:value={address} /></Field>
      <div class="row wrap"><button class="btn primary" disabled={busy} onclick={kit}><Icon name="download" size={16} />Download the training kit</button>{#if settings.dirty}<span class="small dim">Save your changes first, so the trainer uses them.</span>{/if}</div>
      <Job job="training" />
      {#if run && run.done && !run.error}<p class="notice">{run.step}. {gain(run.before, run.after)} <span class="small dim">{ago(run.at, live.now)}</span></p>{:else if run?.error}<p class="notice warn">The last training stopped: {run.error} <span class="small dim">{ago(run.at, live.now)}</span></p>{/if}
      {#if models.length}<h3>Trained models</h3><Own {models} adding={false} reload={load} /><p class="small dim">To go back, choose another model under <a href="/settings/speech">Speech to text</a>.</p>{/if}

      <h2>Checked transcripts</h2>
      <div class="row wrap"><button class="btn sm" aria-pressed={shown === 'ready'} onclick={() => (shown = 'ready')}>Learned from ({info.ready})</button><button class="btn sm" aria-pressed={shown === 'waiting'} onclick={() => (shown = 'waiting')}>Waiting for you ({info.waiting})</button></div>
      <ul>
        {#each list as e (e.id)}
          <li>
            <p class="row wrap"><strong class="grow">{e.label}</strong><span class="small dim">{e.who}, {ago(e.at, live.now)}</span></p>
            <audio controls preload="none" src="/api/training/examples/{e.id}/audio"></audio>
            {#if e.heard !== e.text}<p class="small dim">Heard: {e.heard || 'nothing'}</p>{/if}
            {#if editing === e.id}<textarea class="input" rows="4" aria-label="What was really said" bind:value={draft}></textarea><div class="row"><button class="btn sm primary" disabled={busy} onclick={() => decide(e, draft)}>Save</button><button class="btn sm" onclick={() => (editing = null)}>Cancel</button></div>
            {:else}<p>{e.text || 'Nobody said anything.'}</p><div class="row wrap">{#if shown === 'waiting'}<button class="btn sm primary" disabled={busy} onclick={() => decide(e, e.text)}>That's right</button>{/if}<button class="btn sm" onclick={() => { editing = e.id; draft = e.text }}>Change</button><button class="btn sm" onclick={() => forget(e)}>{shown === 'waiting' ? 'Turn down' : 'Don\'t learn from it'}</button></div>{/if}
          </li>
        {:else}<li class="dim">{shown === 'waiting' ? 'Nothing waiting for you.' : 'None yet. Open a call and press “Fix this transcript”, or “It\'s right”.'}</li>{/each}
      </ul>
      {#if more}<div><button class="btn sm" onclick={() => examples(true)}>Show more</button></div>{/if}
    {/if}
  {/if}
</div>
<style>
  h2 { margin-top: 16px; } .stack > p { max-width: 680px; } .goal { max-width: 520px; } .goal progress { width: 100%; height: 8px; accent-color: var(--ink); }
  ul { list-style: none; margin: 0; padding: 0; max-width: 760px; } li { display: grid; gap: 7px; padding: 13px 0; border-bottom: 1px solid var(--line); overflow-wrap: anywhere; } audio { width: 100%; max-width: 420px; height: 36px; }
</style>
