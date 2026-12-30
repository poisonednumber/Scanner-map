<script lang="ts">
  import { headline, reception, speakers, words } from '../lib/call'
  import { ago, clock, timer } from '../lib/format'
  import { live } from '../lib/live.svelte'
  import { player } from '../lib/player.svelte'
  import type { Call } from '../lib/types'
  import Icon from './Icon.svelte'
  import Pri from './Pri.svelte'
  import ServiceMark from './ServiceMark.svelte'
  import Speaker from './Speaker.svelte'
  import Said from './Said.svelte'
  let { call, href, selected = false, absolute = false }: { call: Call; href: string; selected?: boolean; absolute?: boolean } = $props()
  const mine = $derived(player.current?.id === call.id)
  const who = $derived(speakers(call))
  const now = $derived(mine && player.playing ? player.who : null)
  const old = $derived(live.now - call.startedAt > 3_600_000)
</script>
<article class={['call', { selected, mine, quiet: !call.transcript }]}>
  <button class="play" disabled={!call.hasAudio} aria-label={mine && player.playing ? 'Pause' : `Play ${call.tgLabel}`} onclick={() => player.play(call)}>
    <Icon name={mine && player.playing ? 'pause' : 'play'} size={18} />
    {#if call.durationMs}<span class="num">{timer(call.durationMs)}</span>{/if}
  </button>
  <a class="body" {href} aria-current={selected || undefined}>
    <span class="head">
      <ServiceMark service={call.service} cat={call.category} size={17} />
      <strong class="ellipsis">{call.tgLabel}</strong>
      {#if call.emergency}<span class="flag">Emergency</span>{/if}
      {#if reception(call.signal) === 'poor'}<span class="poor" title="{call.signal}% clear. Some words may be missing or wrong.">Poor signal</span>{/if}
      {#if call.starred}<Icon name="star" size={14} />{/if}
      <time class="num" datetime={new Date(call.startedAt).toISOString()}>{absolute || old ? clock(call.startedAt) : ago(call.startedAt, live.now)}</time>
    </span>
    {#if headline(call)}<span class="type">{#if call.priority}<Pri p={call.priority} />{/if}{headline(call)}</span>{/if}
    {#if who.length}<span class="who">{#each who.slice(0, 3) as w (w.name)}<span class={{ on: now?.name === w.name }}><Speaker who={w} /></span>{/each}{#if who.length > 3}<span>+{who.length - 3}</span>{/if}</span>{/if}
    <span class="text"><Said text={words(call)} /></span>
    {#if call.placement}<span class="where"><Icon name="pin" size={14} /><span class="ellipsis">{call.placement.label}</span></span>{/if}
  </a>
</article>
<style>
  .call { display: grid; grid-template-columns: 50px 1fr; border-bottom: 1px solid var(--line); position: relative; }
  .call:hover { background: var(--panel); }
  .selected { background: var(--raised) !important; box-shadow: inset 3px 0 var(--ink); }
  .play { display: grid; justify-items: center; align-content: start; gap: 4px; padding: 13px 0 0; border: 0; background: none; color: var(--ink-2); font-size: 0.75rem; }
  .play:hover:not(:disabled) { color: var(--ink); }
  .play:disabled { opacity: 0.4; }
  .mine .play { color: var(--live); }
  .body { display: grid; gap: 4px; padding: calc(3px + 7px * var(--dy)) 12px calc(4px + 7px * var(--dy)) 0; min-width: 0; color: inherit; text-decoration: none; }
  .head, .type, .where { display: flex; align-items: center; gap: 7px; min-width: 0; }
  time { margin-left: auto; flex: none; color: var(--ink-2); font-size: 0.8125rem; }
  .who { display: flex; gap: 2px 10px; flex-wrap: wrap; font-size: 0.8125rem; color: var(--ink-2); } .who .on { color: var(--ink); font-weight: 600; box-shadow: 0 2px var(--live); }
  .type { font: 600 1.0625rem/1.15 var(--font-sign); }
  .text { color: var(--ink-2); display: -webkit-box; -webkit-line-clamp: 3; line-clamp: 3; -webkit-box-orient: vertical; overflow: hidden; overflow-wrap: anywhere; }
  .quiet .text { color: var(--ink-3); font-style: italic; }
  .where { font-size: 0.8438rem; }
  .poor { flex: none; border: 1px solid var(--line); padding: 0 6px; color: var(--ink-2); font-size: 0.75rem; white-space: nowrap; }
  .flag { background: var(--p1); color: var(--on-p1); padding: 0 6px; font-size: 0.8125rem; font-weight: 600; }
</style>
