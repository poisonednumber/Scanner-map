<script lang="ts">
  import { live } from '../lib/live.svelte'
  import { words } from '../lib/call'
  import { timer } from '../lib/format'
  import { player } from '../lib/player.svelte'
  import { radio } from '../lib/radio.svelte'
  import { router } from '../lib/router.svelte'
  import Icon from './Icon.svelte'
  import Speaker from './Speaker.svelte'
  import Said from './Said.svelte'
  /** `quiet`: on a phone it's only there while there is something to hear. */
  let { bare = false, quiet = false }: { bare?: boolean; quiet?: boolean } = $props()
  const c = $derived(player.current), r = $derived(player.on && !player.current ? radio.call : null)
</script>
<!-- The radio's display. Backlit whenever something is on the air. -->
<section class={['strip', { lit: !!c || player.on || !!player.stream, quiet: quiet && !c && !player.on && !player.stream }]} aria-label="Player">
  {#if !bare}<button class={['key', { on: player.on }]} aria-pressed={player.on} onclick={() => player.setLive(!player.on)} title="Hear the radio (L)">
    <Icon name="listen" /><span>{player.on ? 'Live' : 'Listen'}</span>
  </button>{/if}
  {#if c}
    <button class="ctl" aria-label={player.playing ? 'Pause' : 'Play'} onclick={() => player.toggle()}><Icon name={player.playing ? 'pause' : 'play'} /></button>
    <a class="now" href={bare ? router.path : router.path === '/listen' ? '/listen' : `/?call=${c.id}`}>
      <strong class="ellipsis">{c.tgLabel}{#if player.who}<span class="who"><Speaker who={player.who} /></span>{/if}</strong>
      <span class="ellipsis text">{#if player.problem}{player.problem}{:else}<Said text={words(c)} />{/if}</span>
    </a>
    <span class="num time">{timer(player.position)}</span>
    <button class="ctl" aria-label="Skip" title="Skip (N)" onclick={() => player.next()}><Icon name="next" />{#if player.queue.length}<span class="q num">{player.queue.length}</span>{/if}</button>
    <span class="bar" style:transform="scaleX({player.length ? Math.min(1, player.position / player.length) : 0})"></span>
  {:else if player.stream}
    <button class="ctl" aria-label={player.playing ? 'Pause' : 'Play'} onclick={() => player.toggle()}><Icon name={player.playing ? 'pause' : 'play'} /></button>
    <a class="now" href="/listen"><strong class="ellipsis">{player.stream.name}</strong><span class="ellipsis text">{player.problem || (player.playing ? 'Live stream' : 'Connecting…')}</span></a>
    <button class="ctl" aria-label="Stop the stream" onclick={() => player.stopStream()}><Icon name="close" /></button>
  {:else if r && !player.resting}
    <span class="ctl air" title="As it is spoken"><i></i></span>
    <a class="now" href="/listen"><strong class="ellipsis">{r.label}</strong><span class="ellipsis text">{r.speaker ?? r.systemName}</span></a>
    <span class="num time">{timer(Math.max(0, live.now - r.startedAt))}</span>
    <button class="ctl" aria-label="Skip" title="Skip (N)" onclick={() => player.next()}><Icon name="next" />{#if player.queue.length}<span class="q num">{player.queue.length}</span>{/if}</button>
  {:else if player.resting}
    <button class="ctl" aria-label="Play" onclick={() => player.toggle()}><Icon name="play" /></button>
    <p class="idle ellipsis">Paused{player.queue.length ? `, ${player.queue.length} waiting` : ''}</p>
  {:else}
    <p class="idle ellipsis">{player.on ? (player.hold ? `Holding on ${player.hold.label}. Waiting for a call…` : radio.state === 'ready' && live.onAir.live.length ? 'Live. Nobody is talking…' : 'Waiting for the next call…') : 'Press Listen to hear calls as they arrive'}</p>
  {/if}
</section>
<style>
  .strip { position: relative; display: flex; align-items: stretch; height: 52px; background: var(--well); color: var(--ink-2); border-top: 1px solid var(--line); overflow: hidden; transition: background 0.3s; }
  @media (max-width: 560px), (max-width: 760px) and (orientation: portrait) { .quiet { display: none; } }
  .lit { background: linear-gradient(var(--lcd), var(--lcd-2)); color: var(--lcd-ink); box-shadow: inset 0 3px 6px #0003; border-color: transparent; }
  button { border: 0; background: none; color: inherit; display: inline-flex; align-items: center; gap: 7px; }
  button:focus-visible, a:focus-visible { outline-color: currentColor; outline-offset: -4px; }
  .key { padding: 0 16px; font-weight: 600; border-right: 1px solid var(--line); color: var(--ink); }
  .lit .key { color: inherit; border-color: var(--lcd-dim); }
  .key.on { background: var(--lcd-ink); color: var(--lcd); }
  .ctl { padding: 0 13px; min-width: 46px; justify-content: center; }
  .now { flex: 1; min-width: 0; display: grid; align-content: center; color: inherit; text-decoration: none; line-height: 1.25; }
  .now strong { font: 600 1.125rem/1.1 var(--font-sign); }
  .who { margin-left: 10px; font: 500 0.875rem var(--font); text-transform: none; letter-spacing: 0; }
  .text { font-size: 0.8438rem; }
  .time { align-self: center; font-family: var(--font-mono); font-size: 0.875rem; }
  .air i { width: 11px; height: 11px; border-radius: 50%; background: currentColor; animation: talk 1s ease-in-out infinite alternate; } @keyframes talk { from { opacity: 1; } to { opacity: 0.35; } } @media (prefers-reduced-motion: reduce) { .air i { animation: none; } }
  .q { font-weight: 600; }
  .idle { align-self: center; padding: 0 14px; }
  .bar { position: absolute; left: 0; right: 0; bottom: 0; height: 3px; background: var(--lcd-ink); transform-origin: left; }
</style>
