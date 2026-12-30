<script lang="ts">
  import { clock, plural, timer } from '../lib/format'
  import { live } from '../lib/live.svelte'
  import { player } from '../lib/player.svelte'
  import { milestones, quote, reached, someLikelyThere, steps } from '../lib/stage'
  import type { Call, Incident, IncidentEvent } from '../lib/types'
  import { incidentStatuses, LIKELY, LIKELY_WHY } from '../lib/vocab'
  import Icon from './Icon.svelte'
  import Speaker from './Speaker.svelte'
  import Said from './Said.svelte'
  /** Where an incident stands, since when, and who said so. */
  let { incident, events, calls }: { incident: Incident; events: IncidentEvent[]; calls: Call[] } = $props()
  const since = $derived(reached(incident, events))
  const likely = $derived(someLikelyThere(incident, live.now))
  const said = $derived(quote(incident, since, calls))
  const done = $derived(milestones(events))
  const working = $derived(incident.units.filter((u) => !u.clearedAt).length)
  const playing = $derived(!!said && player.current?.id === said.call.id && player.playing)
  const minutes = (ms: number) => plural(Math.max(1, Math.round(ms / 60_000)), 'minute')
  const heard = (e: IncidentEvent) => calls.find((c) => c.id === e.callId && c.hasAudio)
</script>
<section class={['stage', incident.status]} aria-label="How it stands">
  <div class="top">
    {#if incident.status === 'under_control'}<span class="mark"><Icon name="check" size={26} /></span>{/if}
    <div><strong>{likely ? LIKELY : incidentStatuses[incident.status]}</strong>
      <p>{#if likely}{LIKELY_WHY}{:else if since}Since {clock(since.at)}, {minutes(since.at - incident.openedAt)} after the call came in{:else}Came in at {clock(incident.openedAt)}{/if}</p></div>
    <p class="open"><span class="num">{timer(live.now - incident.openedAt)}</span> open{#if working}<br />{plural(working, 'unit')} still on it{/if}</p>
  </div>
  <ol class="steps">{#each steps(incident, events, live.now) as s (s.key)}<li class={s.state} aria-current={s.state === 'now' ? 'step' : undefined}><span>{s.name}</span><time class="num">{s.at ? clock(s.at) : s.state === 'likely' ? 'likely' : ''}</time></li>{/each}</ol>
  {#if said}
    <blockquote><p>“<Said text={said.text} />”</p>
      <footer>{#if said.who}<Speaker who={said.who} />{/if}{#if said.call.hasAudio}<button class="btn sm" onclick={() => player.play(said.call)}><Icon name={playing ? 'pause' : 'play'} size={15} />{playing ? 'Pause' : 'Hear it'}</button>{/if}</footer></blockquote>
  {/if}
  {#if done.length}
    <ul class="done" aria-label="Reported so far">{#each done as e (e.id)}{const c = $derived(heard(e))}<li><Icon name="check" size={15} />{#if c}<button class="tap" onclick={() => player.play(c)} title="Hear it">{e.text}</button>{:else}<span>{e.text}</span>{/if}<time class="num">{clock(e.at)}</time></li>{/each}</ul>
  {/if}
</section>
<style>
  .stage { --tone: var(--line-strong); display: grid; gap: 14px; padding: 14px 16px 16px; background: var(--panel); border: 1px solid var(--line); border-top: 5px solid var(--tone); }
  .under_control { --tone: var(--good); background: color-mix(in srgb, var(--good) 9%, var(--panel)); }
  .on_scene { --tone: var(--ink); }
  .top { display: flex; align-items: center; gap: 12px; } .top > div { flex: 1; min-width: 0; } p { margin: 0; }
  .top strong { font: 600 1.75rem/1.05 var(--font-sign); letter-spacing: var(--sign-space); } .under_control .top strong { color: var(--good); }
  .top p { color: var(--ink-2); font-size: 0.9375rem; } .open { text-align: right; flex: none; } .open .num { color: var(--ink); font-weight: 600; }
  .mark { display: grid; place-items: center; width: 42px; height: 42px; flex: none; border-radius: 50%; background: var(--good); color: var(--ground); }
  .steps { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: repeat(4, 1fr); gap: 5px; font-size: 0.8125rem; }
  .steps li { display: grid; align-content: start; gap: 1px; padding-top: 6px; border-top: 4px solid var(--line); color: var(--ink-3); min-width: 0; }
  .steps .done, .steps .now { border-color: var(--tone); color: var(--ink-2); } .steps .now { color: var(--ink); font-weight: 600; }
  .steps .likely { border-top-style: dashed; border-color: var(--ink-2); color: var(--ink-2); }
  .steps time { font-weight: 400; }
  blockquote { margin: 0; display: grid; gap: 7px; padding-left: 13px; border-left: 3px solid var(--tone); } blockquote > p { font-size: 1.0625rem; line-height: 1.4; overflow-wrap: anywhere; }
  footer { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 14px; color: var(--ink-2); font-size: 0.875rem; }
  .done { margin: 0; } ul.done { list-style: none; padding: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(230px, 1fr)); gap: 3px 22px; }
  ul.done li { display: flex; align-items: center; gap: 8px; font-size: 0.9375rem; color: var(--good); min-height: 30px; } ul.done button, ul.done span { color: var(--ink); } ul.done button { border: 0; background: none; padding: 0; text-align: left; text-decoration: underline; text-decoration-color: var(--line-strong); text-underline-offset: 3px; }
  ul.done time { margin-left: auto; color: var(--ink-2); font-size: 0.8125rem; }
</style>
