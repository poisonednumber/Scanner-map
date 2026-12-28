<script lang="ts">
  import Icon from '../components/Icon.svelte'
  import { installed, isApple } from '../lib/device'
  import { live } from '../lib/live.svelte'
  import { phoneApp } from '../lib/phoneapp'
  import { player } from '../lib/player.svelte'
  import AndroidApp from '../components/AndroidApp.svelte'
  import PhoneAlerts from '../components/PhoneAlerts.svelte'
  import { chimes, sound, sounds } from '../lib/sounds.svelte'
  import { themes } from '../lib/themes'
  import type { Priority } from '../lib/types'
  import { ui, type Density, type Size } from '../lib/ui.svelte'
  import { priorities, priorityList, serviceList, services } from '../lib/vocab'

  const sizes: [Size, string][] = [['s', 'Small'], ['m', 'Normal'], ['l', 'Large'], ['xl', 'Largest']]
  const densities: [Density, string][] = [['cosy', 'Comfortable'], ['compact', 'Compact']]
  const apple = isApple(), home = installed(), inApp = !!phoneApp()
</script>
{#snippet preview(id: string)}
  <span class="scene" data-theme={id} aria-hidden="true">
    <span class="bar">Structure fire</span>
    <span class="body"><i style:background="var(--p1)"></i><i style:background="var(--p2)"></i><i style:background="var(--police)"></i><i style:background="var(--fire)"></i><i style:background="var(--ems)"></i><b>8204 Fenton St</b></span>
    <span class="lcd">Engine 191 on scene</span>
  </span>
{/snippet}
<div class="page"><div class="col">
  <h1>This device</h1>
  <p class="dim">Everything here is remembered on this device only.</p>

  <section class="stack"><h2>Look</h2>
    <div class="looks">
      <button class="card" aria-pressed={ui.choice === 'auto'} onclick={() => ui.setTheme('auto')}><span class="pair">{@render preview('light')}{@render preview('dark')}</span><strong>Auto</strong><span class="small dim">Follows this device's light or dark setting</span></button>
      {#each themes as t (t.id)}<button class="card" aria-pressed={ui.choice === t.id} onclick={() => ui.setTheme(t.id)}>{@render preview(t.id)}<strong>{t.name}</strong><span class="small dim">{t.about}</span></button>{/each}
    </div>
    {#if ui.choice}<div><button class="btn sm" onclick={() => ui.setTheme(null)}>Use the site's own look</button></div>{:else}<p class="small dim">You're seeing the look chosen for this site.</p>{/if}
    <div class="two">
      <fieldset><legend>Text size</legend><div class="row wrap">{#each sizes as [id, name] (id)}<button class="btn" aria-pressed={ui.look.size === id} onclick={() => ui.setLook({ size: id })}>{name}</button>{/each}</div></fieldset>
      <fieldset><legend>Spacing</legend><div class="row wrap">{#each densities as [id, name] (id)}<button class="btn" aria-pressed={ui.look.density === id} onclick={() => ui.setLook({ density: id })}>{name}</button>{/each}</div></fieldset>
    </div>
  </section>

  {#if !apple && !inApp}<AndroidApp />{/if}
  {#if !home}
    <section class="stack" id="home"><h2>Put it on your Home Screen</h2>
      {#if apple}<ol><li>Open this page in Safari.</li><li>Tap the Share button <span class="ic"><Icon name="share" size={18} /></span>.</li><li>Choose "Add to Home Screen", then "Add".</li></ol><p class="dim">It then opens full screen like an app, and can send alerts.</p>
      {:else if ui.install}<div><button class="btn" onclick={() => ui.runInstall()}><Icon name="download" size={18} />Install as an app</button></div>
      {:else}<p class="dim">In Chrome or Edge, open the browser's menu and choose "Install" or "Add to Home screen".</p>{/if}
    </section>
  {/if}

  <section class="stack"><h2>Alerts</h2>
    <p class="dim">Shown by this device even when Scanner Map isn't open.</p>
    <PhoneAlerts />
  </section>

  <section class="stack"><h2>Sounds</h2>
    <p class="dim">Played while Scanner Map is open and no call is playing. A phone on silent stays silent.</p>
    <div class="sounds">
      {#snippet pick(name: string, value: string, set: (id: string) => void)}<span aria-hidden="true">{name}</span><select class="input" aria-label={name} {value} onchange={(e) => set(e.currentTarget.value)}>{#each Object.entries(sounds) as [id, s] (id)}<option value={id}>{s.name}</option>{/each}</select><button class="btn icon" aria-label="Hear it: {name}" disabled={value === 'none'} onclick={() => sound(value)}><Icon name="play" size={16} /></button>{/snippet}
      {@render pick('New life-threat incident', chimes.p1, (v) => chimes.setP1(v))}
      {#each serviceList as s (s)}{@render pick(`${services[s].name} call`, chimes.by[s], (v) => chimes.set(s, v))}{/each}
    </div>
    <label class="field">Make a sound for<select class="input" value={chimes.least} onchange={(e) => chimes.setLeast(e.currentTarget.value as Priority)}>{#each priorityList.toReversed() as p (p)}<option value={p}>{p === 'p4' ? 'Every call' : p === 'p1' ? 'Life threats only' : `${priorities[p].name} calls and above`}</option>{/each}</select></label>
  </section>

  <section class="stack"><h2>Listening</h2>
    <label class="row"><input type="checkbox" checked={player.skipPauses} onchange={(e) => player.setSkipPauses(e.currentTarget.checked)} />Skip pauses inside calls</label>
  </section>
  <p class="dim small">Scanner Map {live.session?.version ?? ''}</p>
</div></div>
<style>
  .col { max-width: 1080px; display: grid; gap: 30px; } .col > p { margin-top: -22px; }
  .looks { display: grid; grid-template-columns: repeat(auto-fill, minmax(150px, 1fr)); gap: 14px; }
  .card { display: grid; gap: 3px; align-content: start; padding: 0 0 10px; text-align: left; border: 2px solid var(--line); background: var(--panel); overflow: hidden; } .card strong, .card > .small { padding: 0 10px; } .card strong { padding-top: 7px; }
  .card[aria-pressed='true'] { border-color: var(--ink); outline: 2px solid var(--ink); }
  @media (hover: hover) { .card:hover { border-color: var(--ink-2); } }
  .scene { display: grid; background: var(--ground); color: var(--ink); height: 96px; grid-template-rows: auto 1fr auto; font-family: var(--font); overflow: hidden; }
  .bar { padding: 4px 8px; background: var(--nav-bg); color: var(--nav-ink); font: 600 15px var(--font-sign); text-transform: var(--sign-case); letter-spacing: var(--sign-space); border-bottom: var(--bw) solid var(--line); white-space: nowrap; }
  .body { display: flex; flex-wrap: wrap; align-content: center; gap: 4px; padding: 0 8px; } .body i { width: 13px; height: 13px; border-radius: var(--r); } .body b { flex-basis: 100%; font-size: 12px; font-weight: 500; white-space: nowrap; }
  .lcd { padding: 3px 8px; background: linear-gradient(var(--lcd), var(--lcd-2)); color: var(--lcd-ink); font-size: 12px; white-space: nowrap; }
  .pair { display: grid; grid-template-columns: 1fr 1fr; }
  .two { display: flex; flex-wrap: wrap; gap: 18px 40px; } fieldset { border: 0; padding: 0; margin: 0; } legend { padding: 0 0 6px; font-weight: 500; }
  .field { display: grid; gap: 5px; max-width: 320px; } .ic { display: inline-block; vertical-align: -4px; } ol { margin: 0; padding-left: 22px; display: grid; gap: 6px; }
  .sounds { display: grid; grid-template-columns: minmax(120px, auto) minmax(110px, 200px) auto; gap: 8px 12px; align-items: center; justify-content: start; }
</style>
