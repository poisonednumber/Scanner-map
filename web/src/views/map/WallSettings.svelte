<script lang="ts">
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import { live } from '../../lib/live.svelte'
  import { player } from '../../lib/player.svelte'
  import { sound, sounds } from '../../lib/sounds.svelte'
  import type { Priority } from '../../lib/types'
  import { usual, wall, wallPhone, type WallPrefs } from '../../lib/wall.svelte'
  import PulseSettings from './PulseSettings.svelte'
  import { flags, overlays, type Flag } from './overlays.svelte'
  // Changes show at once behind it. `map` leaves out what only matters on the map.
  let { map = true, hours }: { map?: boolean; hours?: { list: [number, string][]; now: number | null; pick: (hours: number) => void } } = $props()
  const p = $derived(wall.prefs)
  // A phone has no room for these two, and shows what is said on the card.
  const shown: Flag[] = [...(wallPhone.current ? [] : ['rail', 'ticker'] as const), 'pulse', 'units', 'flows', 'places', 'fire', 'police', 'glow', 'heat', 'radar', 'warnings']
  const spans: [number, string][] = [[1, 'The last minute'], [5, 'The last 5 minutes'], [15, 'The last 15 minutes'], [30, 'The last 30 minutes'], [60, 'The last hour']]
  let box = $state<HTMLElement>()
  $effect(() => box?.focus())
  function reset() { wall.set(usual); overlays.resetWall() }
</script>
{#snippet pace()}
  <Toggle label="Calls per minute" hint="Next to the clock." checked={p.rate} onchange={(rate) => wall.set({ rate })} />
  <Toggle label="Average signal" hint="Shows only when your recorder sends signal quality." checked={p.signal} onchange={(signal) => wall.set({ signal })} />
  {#if p.rate || p.signal}
    <Field label="Average over"><select class="input" value={String(p.over)} onchange={(e) => wall.set({ over: Number(e.currentTarget.value) })}>{#each spans as [min, name] (min)}<option value={String(min)}>{name}</option>{/each}</select></Field>
    <Toggle label="Each system on its own" hint="Off puts all your systems together." checked={p.apart} onchange={(apart) => wall.set({ apart })} />
  {/if}
{/snippet}
<div class="panel" bind:this={box} tabindex="-1" role="dialog" aria-label="Wall screen settings">
  <div class="row"><h2 class="grow">Wall screen</h2><button class="btn icon quiet" aria-label="Close" onclick={() => (wall.tuning = false)}><Icon name="close" /></button></div>
  <p class="small dim">Kept on this screen only. Changes show right away.</p>
  {#if map}
    <h3>Camera</h3>
    {#if hours}<Field label="Show calls from" hint="The camera only goes to what is on the map."><select class="input" value={String(hours.now ?? '')} onchange={(e) => hours.pick(Number(e.currentTarget.value))}>{#if hours.now === null}<option value="">Chosen time</option>{/if}{#each hours.list as [h, name] (h)}<option value={String(h)}>{name}</option>{/each}</select></Field>{/if}
    <Field label="When nothing is new" hint="A new call always comes first."><select class="input" value={p.quiet} onchange={(e) => wall.set({ quiet: e.currentTarget.value as WallPrefs['quiet'] })}>
      <option value="tour">Go round open incidents and recent calls</option><option value="open">Go round open incidents only</option><option value="area">Show the whole area</option><option value="stay">Stay on the last one</option></select></Field>
    {#if p.quiet === 'tour' || p.quiet === 'open'}<Toggle label="Show the whole area once a round" hint="With how busy it is right now." checked={p.round} onchange={(round) => wall.set({ round })} />{/if}
    <Field label="Time on each: {p.hold} seconds"><input type="range" min="6" max="60" step="2" value={p.hold} oninput={(e) => wall.set({ hold: Number(e.currentTarget.value) })} /></Field>
    <Field label="How close"><select class="input" value={String(p.zoom)} onchange={(e) => wall.set({ zoom: Number(e.currentTarget.value) })}><option value="12">The neighborhood</option><option value="14">The streets around it</option><option value="16">The houses</option></select></Field>
    <Field label="What takes the screen"><select class="input" value={p.least} onchange={(e) => wall.set({ least: e.currentTarget.value as Priority })}><option value="p4">Every new call</option><option value="p3">Minor or worse</option><option value="p2">Serious or worse</option><option value="p1">Life threats only</option></select></Field>
    {#if live.admin}<Toggle label="Calls near my alert places first" checked={p.near} onchange={(near) => wall.set({ near })} />{/if}
    <Toggle label="Fit the units on the way in the picture" hint="Zooms out as far as it takes." checked={p.fit} onchange={(fit) => wall.set({ fit })} />
  {/if}
  <Field label="Take turns with the {map ? 'incident board' : 'map'}"><select class="input" value={String(p.board)} onchange={(e) => wall.set({ board: Number(e.currentTarget.value) })}><option value="0">Never</option><option value="2">Board for 30 seconds every 2 minutes</option><option value="5">Board for 30 seconds every 5 minutes</option><option value="15">Board for 30 seconds every 15 minutes</option></select></Field>
  {#if map}
    <h3>On the screen</h3>
    <Field label="Clock"><select class="input" value={p.clock} onchange={(e) => wall.set({ clock: e.currentTarget.value as WallPrefs['clock'] })}><option value="off">Off</option><option value="small">Small</option><option value="large">Large</option></select></Field>
    {@render pace()}
    {#if !wallPhone.current && live.onAir.live.length}<Toggle label="Who is talking now" hint="Along the bottom, while people are on the air." checked={p.air} onchange={(air) => wall.set({ air })} />{/if}
    <Toggle label="Details of what is shown" checked={p.card} onchange={(card) => wall.set({ card })} />
    {#each shown.filter((f) => f !== 'places' || live.admin) as f (f)}<Toggle label={flags[f].name} checked={overlays.on[f]} onchange={() => overlays.toggle(f)} />{#if f === 'pulse' && overlays.on.pulse}<PulseSettings />{/if}{#if (f === 'fire' || f === 'police') && overlays.on[f] && overlays.noStations}<p class="small dim">No stations are known here. They come with the map data of your area, in Settings.</p>{/if}{/each}
  {/if}
  {#if !map}{@render pace()}{/if}
  {#if live.admin}<Toggle label="Say when something stops working" hint="Along the bottom, like when the AI or a recorder doesn't answer." checked={p.trouble} onchange={(trouble) => wall.set({ trouble })} />{/if}
  <h3>Sound and light</h3>
  <Toggle label="Play calls out loud" checked={p.loud} onchange={(loud) => wall.set({ loud })} />
  {#if p.loud && player.problem}<p class="small notice warn">{player.problem} <button class="btn sm" onclick={() => void player.resume()}>Play</button></p>{/if}
  {#if map}<Field label="Sound when something new takes the screen"><select class="input" value={p.chime} onchange={(e) => { wall.set({ chime: e.currentTarget.value }); sound(e.currentTarget.value) }}>{#each Object.entries(sounds) as [id, s] (id)}<option value={id}>{s.name}</option>{/each}</select></Field>
    <Toggle label="Flash the edge for a new life threat" checked={p.flash} onchange={(flash) => wall.set({ flash })} />{/if}
  <Toggle label="Dim at night" hint="A new life threat brightens it for three minutes." checked={p.dim} onchange={(dim) => wall.set({ dim })} />
  {#if p.dim}<div class="row"><label>From <input class="input time" type="time" value={p.from} onchange={(e) => e.currentTarget.value && wall.set({ from: e.currentTarget.value })} /></label><label>to <input class="input time" type="time" value={p.to} onchange={(e) => e.currentTarget.value && wall.set({ to: e.currentTarget.value })} /></label></div>{/if}
  <Toggle label="Hide the buttons and pointer after a few seconds" hint="Move the mouse or tap to get them back. Esc leaves." checked={p.hide} onchange={(hide) => wall.set({ hide })} />
  <button class="btn" onclick={reset}>Back to the usual settings</button>
</div>
<style>
  .panel { position: absolute; z-index: 9; top: 60px; right: 10px; width: min(380px, calc(100% - 20px)); max-height: calc(100% - 70px); overflow: auto; overscroll-behavior: contain; display: grid; gap: 13px; padding: 16px; background: var(--panel); border: var(--bw) solid var(--line-strong); box-shadow: var(--shadow); outline: none; font-size: 0.9375rem; }
  h3 { padding-top: 12px; border-top: 1px solid var(--line); font-size: 1.0625rem; } p { margin: 0; } .time { width: auto; } .btn { justify-self: start; }
</style>
