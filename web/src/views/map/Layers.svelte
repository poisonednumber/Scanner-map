<script lang="ts">
  import Icon from '../../components/Icon.svelte'
  import ServiceMark from '../../components/ServiceMark.svelte'
  import { mapStyles } from '../../lib/basemap'
  import { ago, plural } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import type { Hotspot, Service } from '../../lib/types'
  import { category, categories, priorities, priorityList, serviceList, services } from '../../lib/vocab'
  import { flags, overlays, presets, type Flag } from './overlays.svelte'
  import PulseSettings from './PulseSettings.svelte'
  let { off, toggle, least = $bindable(), kind = $bindable(), spots, goto, wall, close }: { off: Service[]; toggle: (s: Service) => void; least: string; kind: string; spots: Hotspot[] | null; goto: (s: Hotspot) => void; wall: () => void; close: () => void } = $props()
  const groups: [string, Flag[]][] = [['On the map', ['speech', 'units', 'fire', 'police', 'places', 'flows', 'trails', 'pulse', 'ripples', 'glow']], ['Around the map', ['rail', 'banner', 'ticker', 'timeline']], ['Layers', ['heat', 'radar', 'warnings']]]
  let box = $state<HTMLElement>()
  $effect(() => box?.focus())
</script>
<div class="panel stack" bind:this={box} tabindex="-1" role="dialog" aria-label="Overlays and filters">
  <div class="row"><h2 class="grow">Overlays</h2><button class="btn icon quiet" aria-label="Close" onclick={close}><Icon name="close" /></button></div>
  <div class="row wrap" role="group" aria-label="Ready-made sets">{#each Object.entries(presets) as [id, p] (id)}<button class="btn sm" aria-pressed={overlays.is(id as keyof typeof presets)} onclick={() => overlays.preset(id as keyof typeof presets)}>{p.name}</button>{/each}<button class="btn sm" onclick={wall}><Icon name="expand" size={16} />Wall screen</button></div>
  {#each groups as [name, list] (name)}
    <fieldset><legend>{name}</legend>{#each list.filter((f) => f !== 'places' || live.admin) as f (f)}<label class="opt"><input type="checkbox" checked={overlays.on[f]} onchange={() => overlays.toggle(f)} /><span>{flags[f].name}<span class="small dim">{flags[f].about}</span></span></label>
      {#if f === 'pulse' && overlays.on.pulse}<PulseSettings />{/if}
      {#if (f === 'fire' || f === 'police') && overlays.on[f] && overlays.noStations}<p class="small dim">No stations are known here. They come with the map data of your area, in Settings.</p>{/if}
      {#if f === 'glow' && overlays.on.glow && overlays.noAreas}<p class="small dim">No channel has a known county or town yet.</p>{/if}
      {#if f === 'heat' && overlays.on.heat}<div class="heat stack">
        <label>Strength<input type="range" min="0.3" max="2.5" step="0.1" value={overlays.strength} oninput={(e) => overlays.setHeat(Number(e.currentTarget.value), overlays.reach)} /></label>
        <label>Size of each spot<input type="range" min="0.4" max="2.5" step="0.1" value={overlays.reach} oninput={(e) => overlays.setHeat(overlays.strength, Number(e.currentTarget.value))} /></label>
        <div><strong>Busiest places</strong>{#if !spots}<p class="small dim">Looking…</p>{:else if !spots.length}<p class="small dim">No place has had more than one call in this time.</p>{:else}<ol>{#each spots as s (s.label + s.lat)}<li><button onclick={() => goto(s)}><ServiceMark service={s.service} cat={s.topCategory} size={16} /><span class="grow">{s.label}<span class="small dim">{plural(s.calls, 'call')}, mostly {category(s.topCategory).name.toLowerCase()}, last {ago(s.lastAt, live.now)}</span></span></button></li>{/each}</ol>{/if}</div>
      </div>{/if}{/each}</fieldset>
  {/each}
  <p class="small dim">Pins that would cover each other become one. A bright +2 on a pin means two more open incidents behind it, a dark +2 two earlier calls. A box with a number is earlier calls only. Tap to spread them out.</p>
  <fieldset><legend>Map</legend>{#each mapStyles as s (s.id)}<label class="opt"><input type="radio" name="style" checked={overlays.style === s.id} onchange={() => overlays.setStyle(s.id)} /><span>{s.name}<span class="small dim">{s.about}</span></span></label>{/each}</fieldset>
  <fieldset><legend>Show calls from</legend>{#each serviceList as s (s)}<label class="row"><input type="checkbox" checked={!off.includes(s)} onchange={() => toggle(s)} /><ServiceMark service={s} />{services[s].name}</label>{/each}</fieldset>
  <label class="f">Priority<select class="input" bind:value={least}>{#each priorityList.toReversed() as p (p)}<option value={p}>{p === 'p4' ? 'Everything' : p === 'p1' ? 'Life threats only' : `${priorities[p].name} and above`}</option>{/each}</select></label>
  <label class="f">Kind of call<select class="input" bind:value={kind}><option value="">Any</option>{#each Object.entries(categories) as [id, c] (id)}<option value={id}>{c.name}</option>{/each}</select></label>
</div>
<style>
  .panel { position: absolute; z-index: 8; top: 60px; right: 10px; width: min(310px, calc(100% - 20px)); max-height: calc(100% - 70px); overflow: auto; overscroll-behavior: contain; padding: 14px; background: var(--panel); border: var(--bw) solid var(--line-strong); box-shadow: var(--shadow); outline: none; }
  fieldset { border: 0; padding: 8px 0 0; margin: 0; border-top: 1px solid var(--line); display: grid; gap: 7px; } legend { float: left; width: 100%; font: 600 1.0625rem var(--font-sign); }
  .opt { display: flex; gap: 10px; align-items: start; } .opt span span { display: block; } .f { display: grid; gap: 4px; }
  .heat { padding: 10px; background: var(--well); } .heat label { display: grid; } ol { list-style: none; margin: 4px 0 0; padding: 0; } li button { display: flex; gap: 8px; align-items: center; width: 100%; min-height: 44px; padding: 5px 0; border: 0; border-top: 1px solid var(--line); background: none; text-align: left; } li button span span { display: block; }
</style>
