<script lang="ts">
  import { untrack } from 'svelte'
  import { api, del, message, post } from '../lib/api'
  import { reception, turns, words } from '../lib/call'
  import { settings } from '../lib/config.svelte'
  import { learned } from '../lib/learn'
  import { dateTime, distance, freq, sureness, timer } from '../lib/format'
  import { live } from '../lib/live.svelte'
  import { player } from '../lib/player.svelte'
  import type { Call, CallDetail, PlacementAlt } from '../lib/types'
  import { ui } from '../lib/ui.svelte'
  import { category, geoMethods, kinds, priorities, toneKinds } from '../lib/vocab'
  import ChannelKeys from './ChannelKeys.svelte'
  import Icon from './Icon.svelte'
  import Pri from './Pri.svelte'
  import Share from './Share.svelte'
  import Speaker from './Speaker.svelte'
  import State from './State.svelte'
  import Wave from './Wave.svelte'
  import PlateLinks from './PlateLinks.svelte'
  import Said from './Said.svelte'
  let { id, onmove, onload, onclose }: { id: number; onmove?: (c: Call) => void; onload?: (c: Call) => void; onclose?: () => void } = $props()
  let call = $state.raw<CallDetail | null>(null)
  let error = $state('')
  let editing = $state(false)
  let draft = $state('')
  let rule = $state<string | null>(null)
  async function saveWords(e: SubmitEvent) {
    e.preventDefault()
    const heard = call!.transcript
    if (!(await say(draft))) return
    editing = false; rule = live.admin ? learned(heard, draft) : null
  }
  const mayFix = $derived(live.admin || (!!live.site?.anyoneFixes && !!live.session?.user))
  const thanks: Record<string, string> = { saved: 'Transcript saved', learned: 'Saved, and kept to learn from', waiting: 'Thank you! An admin looks at it before it counts.' }
  async function say(text: string) {
    const r = await ui.attempt(() => post<{ said: string }>(`/calls/${id}/transcript`, { text }))
    if (r) ui.toast(thanks[r.said] ?? thanks.saved!)
    return !!r
  }
  async function always() {
    const r = rule!
    if ((await ui.attempt(async () => { await settings.change((c) => { if (!c.speech.corrections.includes(r)) c.speech.corrections.push(r) }); return true }, 'From now on this is corrected by itself')) !== undefined) rule = null
  }

  async function load(want = id) {
    try {
      const c = await api<CallDetail>(`/calls/${want}`)
      if (want !== id) return
      call = c; error = ''
      onload?.(c)
    } catch (e) { if (want === id) error = message(e) }
  }
  $effect(() => { const want = id; untrack(() => { call = null; error = ''; editing = false; rule = null; void load(want) }) })
  $effect(() => live.on('call_updated', (e) => { if (e.data.id === id) void load() }))

  const mine = $derived(player.current?.id === id)
  const position = $derived(mine ? player.position : 0)
  const place = (a: PlacementAlt) => ui.attempt(() => post(`/calls/${id}/place`, { lat: a.lat, lon: a.lon, label: a.label, remember: true }), 'Moved. The same words will land here next time.')
  const remove = () => { if (confirm('Delete this call and its audio? This can\'t be undone.')) void ui.attempt(() => del(`/calls/${id}`), 'Call deleted').then((r) => { if (r !== undefined) onclose?.() }) }
</script>

{#if !call}<State loading={!error} {error} retry={() => load()} />
{:else}
  {const p = $derived(call.placement)}
  <article class="stack">
    <header class="stack tight">
      <div class="row top">
        <div class="grow">
          <a class="tg" href="/calls?tg={call.systemId}:{call.tgid}">{call.tgLabel}</a>
          <p class="dim small">{call.tgName ? `${call.tgName}, ` : ''}{call.systemName}</p>
        </div>
        {#if live.admin}<button class="btn icon quiet" aria-pressed={call.starred} aria-label="Star this call" title="Star" onclick={() => ui.attempt(() => post(`/calls/${id}/star`, { on: !call!.starred }))}><Icon name="star" /></button>{/if}
        {#if onclose}<button class="btn icon quiet" aria-label="Close" onclick={onclose}><Icon name="close" /></button>{/if}
      </div>
      {#if call.incidentType}<h2 class="row">{#if call.priority}<Pri p={call.priority} />{/if}{call.incidentType}</h2>{/if}
      {#if call.incidentId}<a href="/board/{call.incidentId}">Part of incident {call.incidentId}</a>{/if}
    </header>

    {#if call.hasAudio}
      <div class="audio">
        <button class="btn icon primary" aria-label={mine && player.playing ? 'Pause' : 'Play'} onclick={() => player.play(call!)}><Icon name={mine && player.playing ? 'pause' : 'play'} /></button>
        <div class="grow"><Wave peaks={call.peaks} lengthMs={call.durationMs} positionMs={position} seek={(ms) => player.play(call!, ms || 1)} /></div>
        <span class="num small dim">{timer(mine ? position : call.durationMs)}</span>
      </div>
    {/if}

    {#each call.tones as t (t.startMs)}
      <p class="tone"><Icon name="bell" size={16} /><strong>{t.label ?? toneKinds[t.kind] ?? 'Tone'}</strong><span class="mono dim">{t.freqsHz.map((f) => f.toFixed(0)).join(' / ')} Hz</span></p>
    {/each}

    {#if rule}
      {const [heard, correct] = $derived(rule.replaceAll('{n}', '(number)').split(' => '))}
      <div class="notice stack"><p>Always write <strong>{correct}</strong> when it hears <strong>{heard}</strong>?</p><div class="row"><button class="btn primary sm" onclick={always}>Always</button><button class="btn sm" onclick={() => (rule = null)}>Just this once</button></div></div>
    {/if}
    {#if editing}
      <form class="stack" onsubmit={saveWords}>
        <label class="stack tight"><span class="small dim">What was really said</span><textarea class="input" rows="5" bind:value={draft}></textarea></label>
        <div class="row"><button class="btn primary sm">Save</button><button type="button" class="btn sm" onclick={() => (editing = false)}>Cancel</button></div>
      </form>
    {:else if call.transcript}
      {#if reception(call.signal) === 'poor'}<p class="small dim">Poor signal, {call.signal}% clear. Some words may be missing or wrong.</p>{/if}
      <ol class="turns">
        {#each turns(call) as t, i (i)}
          {const now = $derived(mine && position >= t.startMs && position < (turns(call)[i + 1]?.startMs ?? Infinity))}
          <li style:--who="var(--s{t.slot})" class={{ now }}>
            {#if t.who}<div class="who"><Speaker who={t.who} systemId={call.systemId} edit link />{#if now && player.playing}<span class="talk">talking now</span>{/if}</div>{/if}
            {#if call.hasAudio}<button class="say" title="Play from here" onclick={() => player.play(call!, t.startMs || 1)}><Said text={t.text} /></button>{:else}<span class="say"><Said text={t.text} /></span>{/if}
          </li>
        {/each}
      </ol>
    {:else}<p class="dim">{words(call)}</p>{/if}
    <PlateLinks calls={[call]} incidentId={call.incidentId} />

    {#if p}
      <section class="where stack tight" aria-label="Location">
        <h3 class="row"><Icon name="pin" />{p.label}</h3>
        <p class="small">{sureness(p.confidence)}, within about {distance(p.radiusM)}. {geoMethods[p.method]}.</p>
        <details><summary>Why here?</summary><ul>{#each p.reasons as r (r)}<li>{r}</li>{/each}</ul></details>
        {#if live.admin}
          {#if p.alternatives.length}
            <p class="small dim">Not right? It could also be:</p>
            {#each p.alternatives as a (a.label + a.lat)}<button class="btn sm alt" onclick={() => place(a)}><span class="ellipsis">{a.label}</span></button>{/each}
          {/if}
          <div class="row wrap">
            {#if onmove}<button class="btn sm" onclick={() => onmove(call!)}><Icon name="locate" size={16} />Move the pin</button>{/if}
            <button class="btn sm" onclick={() => ui.attempt(() => del(`/calls/${id}/place`), 'Taken off the map')}>Take off the map</button>
          </div>
        {/if}
      </section>
    {:else if live.admin && onmove && call.transcript}
      <div><button class="btn sm" onclick={() => onmove(call!)}><Icon name="pin" size={16} />Put it on the map</button></div>
    {/if}

    <ChannelKeys systemId={call.systemId} tgid={call.tgid} label={call.tgLabel} />
    <details class="facts"><summary>Details</summary>
      <dl>
        <dt>Time</dt><dd>{dateTime(call.startedAt)}</dd>
        <dt>Received from</dt><dd>{kinds[call.kind] ?? call.kind}</dd>
        {#if call.freqHz}<dt>Frequency</dt><dd class="num">{freq(call.freqHz)}</dd>{/if}
        {#if call.signal != null}<dt>Signal</dt><dd>{call.signal}% clear{reception(call.signal) ? `, ${reception(call.signal)}` : ''}</dd>{/if}
        {#if call.category}<dt>Kind</dt><dd>{category(call.category).name}{call.priority ? `, ${priorities[call.priority].name.toLowerCase()}` : ''}</dd>{/if}
        {#if call.patches.length}<dt>Patched with</dt><dd>{call.patches.join(', ')}</dd>{/if}
        {#if call.keywords.length}<dt>Keywords</dt><dd>{call.keywords.join(', ')}</dd>{/if}
        {#if call.transcriptRaw && call.transcriptRaw !== call.transcript}<dt>Before corrections</dt><dd>{call.transcriptRaw}</dd>{/if}
      </dl>
    </details>
    <div class="row wrap">
      {#if call.hasAudio}<a class="btn sm" href="/api/calls/{id}/audio?download=1" download><Icon name="download" size={16} />Save audio</a>{/if}
      {#if mayFix && !editing}
        <button class="btn sm" onclick={() => { draft = call!.transcript; editing = true }}><Icon name="edit" size={16} />Fix this transcript</button>
        {#if live.site?.training && call.hasAudio && call.transcript}<button class="btn sm" title="Learn that this is what was said" onclick={() => say(call!.transcript)}><Icon name="check" size={16} />It's right</button>{/if}
      {/if}
      {#if live.admin}
        <Share callId={id} />
        <button class="btn sm" onclick={() => ui.attempt(() => post(`/calls/${id}/redo`), 'Working on it again')}><Icon name="redo" size={16} />Redo</button>
        <button class="btn sm danger" onclick={remove}><Icon name="trash" size={16} />Delete</button>
      {/if}
    </div>
  </article>
{/if}
<style>
  .tight { gap: 5px; }
  .top { align-items: start; }
  .tg { font: 600 1.25rem/1.1 var(--font-sign); color: var(--ink); }
  .audio { display: flex; align-items: center; gap: 10px; padding: 8px 10px; background: var(--well); border-radius: var(--r); }
  .tone { display: flex; align-items: center; gap: 8px; padding: 6px 10px; border: 1px dashed var(--line-strong); }
  .turns { list-style: none; margin: 0; padding: 0; display: grid; gap: 9px; }
  .turns li { border-left: 3px solid var(--who); padding-left: 10px; }
  .now { background: var(--raised); }
  .who { display: flex; align-items: center; gap: 8px; color: var(--who); font-weight: 600; font-size: 0.8438rem; }
  .talk { font-weight: 500; font-size: 0.75rem; padding: 0 6px; background: var(--live); color: var(--on-live); }
  .say { all: unset; font-size: 1rem; line-height: 1.45; overflow-wrap: anywhere; }
  button.say { cursor: pointer; }
  button.say:focus-visible { outline: 2px solid var(--link); outline-offset: 2px; }
  .where { padding: 12px; background: var(--panel); border-top: 2px solid var(--line-strong); }
  .alt { justify-content: start; max-width: 100%; }
  summary { cursor: pointer; padding: 3px 0; }
  details ul { margin: 4px 0; padding-left: 20px; }
  dl { display: grid; grid-template-columns: auto 1fr; gap: 4px 14px; margin: 6px 0; }
  dt { color: var(--ink-2); } dd { margin: 0; overflow-wrap: anywhere; }
</style>
