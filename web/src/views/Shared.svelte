<script lang="ts">
  import Icon from '../components/Icon.svelte'
  import MapPick from '../components/MapPick.svelte'
  import Player from '../components/Player.svelte'
  import Pri from '../components/Pri.svelte'
  import Speaker from '../components/Speaker.svelte'
  import State from '../components/State.svelte'
  import { api, message } from '../lib/api'
  import { turns, words } from '../lib/call'
  import { dateTime, timer } from '../lib/format'
  import { live } from '../lib/live.svelte'
  import { player } from '../lib/player.svelte'
  import type { Call, Shared } from '../lib/types'
  import Said from '../components/Said.svelte'
  // What someone sees who was sent a link. Works without an account and shows nothing beyond the shared thing.
  let { arg }: { arg?: string } = $props()
  let data = $state.raw<Shared | null>(null), error = $state('')
  const load = () => api<Shared>(`/shared/${encodeURIComponent(arg ?? '')}`).then((r) => { data = r; error = '' }).catch((e) => (error = message(e)))
  $effect(() => { void arg; void load() })
  const calls = $derived((data?.calls?.length ? data.calls : data?.call ? [data.call] : []).map((c): Call => ({ ...c, audioUrl: `/api/shared/${encodeURIComponent(arg!)}/audio/${c.id}` })))
  const main = $derived(data?.incident ?? data?.call)
  const spot = $derived(main?.placement)
</script>
<div class="wrapper">
  <div class="page"><div class="col stack">
    {#if !data}<h1>Scanner Map</h1><State loading={!error} {error} retry={load} />
    {:else if !main}<h1>Scanner Map</h1><State title="It's no longer here">What this link showed has been deleted.</State>
    {:else}
      <header class="stack"><p class="dim">{live.site?.name || 'Scanner Map'}</p>
        <h1 class="row">{#if main.priority}<Pri p={main.priority} big />{/if}{main.incidentType || data.call?.tgLabel}</h1>
        {#if spot}<p class="at">{data.incident?.address ?? spot.label}</p>{/if}
        <p class="dim">{dateTime(data.incident?.openedAt ?? data.call!.startedAt)}</p>
        {#if main.summary}<p>{main.summary}</p>{/if}
      </header>
      {#if spot}<MapPick lat={spot.lat} lon={spot.lon} radiusM={spot.radiusM} zoom={14} height={240} />{/if}
      {#if calls.length > 1}<div><button class="btn primary" onclick={() => player.playAll(calls)}><Icon name="play" />Play it all</button></div>{/if}
      {#each calls as c (c.id)}
        {const mine = $derived(player.current?.id === c.id)}
        <article class="stack">
          <div class="row"><button class="btn icon" disabled={!c.hasAudio} aria-label={mine && player.playing ? 'Pause' : 'Play'} onclick={() => player.play(c)}><Icon name={mine && player.playing ? 'pause' : 'play'} /></button><strong class="grow">{c.tgLabel}</strong><span class="dim small num">{dateTime(c.startedAt)}, {timer(c.durationMs)}</span></div>
          {#each turns(c) as t, i (i)}<p class={{ now: mine && player.playing && player.position >= t.startMs && player.position < (turns(c)[i + 1]?.startMs ?? Infinity) }} style:--who="var(--s{t.slot})">{#if t.who}<span class="who"><Speaker who={t.who} /></span>{/if}<Said text={t.text} /></p>{:else}<p class="dim">{words(c)}</p>{/each}
        </article>
      {/each}
      <p class="dim small">Written down by a computer from radio traffic, so words and places can be wrong. This link works until {dateTime(data.expiresAt)}.</p>
    {/if}
  </div></div>
  {#if player.current}<Player bare />{/if}
</div>
<style>
  .wrapper { height: 100%; display: flex; flex-direction: column; } .page { flex: 1; } .col { max-width: 720px; margin: 0 auto; gap: 18px; } header { gap: 5px; } .at { font-size: 1.125rem; font-weight: 500; }
  article { padding: 12px 0; border-top: 1px solid var(--line); gap: 7px; } article p { border-left: 3px solid var(--who, var(--line)); padding-left: 10px; overflow-wrap: anywhere; } .who { display: block; color: var(--who); font-weight: 600; font-size: 0.8438rem; } .now { background: var(--raised); }
</style>
