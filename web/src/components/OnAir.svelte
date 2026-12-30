<script lang="ts">
  import { onMount } from 'svelte'
  import { timer } from '../lib/format'
  import { live } from '../lib/live.svelte'
  import { player } from '../lib/player.svelte'
  import { radio } from '../lib/radio.svelte'
  import type { OnAirCall } from '../lib/types'
  import Icon from './Icon.svelte'
  import ServiceMark from './ServiceMark.svelte'
  // Who is talking at this moment. On a wall screen it is only looked at.
  let { wall = false, limit = 12 }: { wall?: boolean; limit?: number } = $props()
  onMount(() => live.watchAir())
  const calls = $derived(live.onAir.calls.toSorted((a, b) => Number(b.emergency) - Number(a.emergency) || a.startedAt - b.startedAt).slice(0, limit))
  const more = $derived(live.onAir.calls.length - calls.length)
  const heard = $derived(player.on && !player.current ? radio.call?.key : undefined)
  const canHear = (c: OnAirCall) => c.systemId !== null && live.onAir.live.includes(c.systemId)
  function hear(c: OnAirCall) { player.setHold({ systemId: c.systemId!, tgid: c.tgid, label: c.label }); if (!player.on) player.setLive(true) }
</script>
{#snippet about(c: OnAirCall)}
  <ServiceMark service={c.service} /><strong class="ellipsis">{c.label}</strong>{#if c.emergency}<b class="sos">Emergency</b>{/if}{#if c.speaker}<span class="ellipsis who">{c.speaker}</span>{/if}<span class="num time">{timer(Math.max(0, live.now - c.startedAt))}</span>
{/snippet}
{#if wall}
  {#if calls.length}<ul class="wall" aria-label="On the air now">{#each calls as c (c.key)}<li class={{ on: heard === c.key }}>{@render about(c)}</li>{/each}{#if more > 0}<li class="more num">+{more}</li>{/if}</ul>{/if}
{:else}
  <ul class="list">{#each calls as c (c.key)}<li><button disabled={!canHear(c)} title="Hear only this talkgroup" class={{ on: heard === c.key }} onclick={() => hear(c)}><Icon name="listen" size={15} />{@render about(c)}</button></li>{:else}<li class="dim none">Nobody is talking right now.</li>{/each}</ul>
{/if}
<style>
  ul { list-style: none; margin: 0; padding: 0; } .time { margin-left: auto; color: var(--ink-2); font-variant-numeric: tabular-nums; } .who { color: var(--ink-2); min-width: 0; } .sos { color: var(--bad); }
  .list { margin: 8px 0 24px; min-height: 48px; } .list button { width: 100%; min-height: 44px; display: flex; gap: 9px; align-items: center; padding: 8px 6px; border: 0; border-bottom: 1px solid var(--line); background: none; color: inherit; text-align: left; }
  .list button:enabled:hover { background: var(--panel); } .list button.on { background: linear-gradient(var(--lcd), var(--lcd-2)); color: var(--lcd-ink); } .list .on .time, .list .on .who, .list .on :global(.mark) { color: inherit !important; } .none { padding: 12px 6px; }
  .wall { display: flex; flex-wrap: wrap; gap: 6px; justify-content: center; font-size: clamp(0.875rem, 1vw, 1.25rem); } .wall li { display: flex; align-items: center; gap: 8px; max-width: 22em; padding: 6px 11px; background: var(--panel); border: 1px solid var(--line-strong); white-space: nowrap; } .wall li.on { border-color: var(--good); box-shadow: inset 0 -3px var(--good); }
</style>
