<script lang="ts">
  import { onMount } from 'svelte'
  import Icon from './Icon.svelte'
  import { api, message } from '../lib/api'
  import { live } from '../lib/live.svelte'
  import { phoneApp } from '../lib/phoneapp'
  import { push, type Blocker } from '../lib/push.svelte'
  import type { AlertRule, Priority } from '../lib/types'
  import { priorities, priorityList } from '../lib/vocab'
  // What this phone or browser is told about, the same on the device page and beside the alerts themselves.
  let { list = true }: { list?: boolean } = $props()
  const app = phoneApp()
  type Mode = 'mine' | 'both' | 'incidents'
  const why: Record<Exclude<Blocker, null>, string> = {
    insecure: 'Alerts need a secure address (https). Open Scanner Map through its https address, or set one up under Settings, Website.',
    install: 'On an iPhone or iPad, alerts work only from the Home Screen app. Tap Share, then "Add to Home Screen", open it from there, and come back to this page.',
    unsupported: "This browser can't show alerts from websites. Chrome, Edge, Firefox and Safari can.",
    server: "Scanner Map hasn't made its alert keys yet. Restart it, then reload this page.",
    denied: "Notifications for this site are blocked. Allow them in your browser's or phone's settings, then reload this page.",
  }
  const modes: [Mode, string, string][] = [['mine', 'Only my alerts', 'Nothing else reaches this device'], ['both', 'My alerts and incidents', 'Also new incidents, from the seriousness you choose'], ['incidents', 'Incidents only', 'Leaves your own alerts out']]
  const d = push.device
  let mode = $state<Mode>(d ? (!d.rules ? 'incidents' : d.maxPriority ? 'both' : 'mine') : 'both'), least = $state<Priority>(d?.maxPriority || 'p1'), muted = $state<number[]>(d?.muted ?? [])
  let mine = $state.raw<AlertRule[] | null>(null), error = $state('')
  const admin = $derived(live.session?.user?.role === 'admin')
  onMount(() => { if (list && admin) api<{ rules: AlertRule[] }>('/alert-rules').then((r) => (mine = r.rules)).catch((e) => (error = message(e))) })
  const want = () => ({ maxPriority: mode === 'mine' ? ('' as const) : least, rules: mode !== 'incidents', muted: $state.snapshot(muted) })
  const change = () => { if (push.device) void push.on(want()) }
  const flip = (id: number) => { muted = muted.includes(id) ? muted.filter((x) => x !== id) : [...muted, id]; change() }
</script>
{#if app}
  <p class="dim">This app does its own alerts, also while it's closed. It can even tell you when something happens near you.</p>
  <div><button class="btn primary" onclick={() => app.open('alerts')}><Icon name="bell" size={18} />Choose what you're told about</button></div>
{:else if push.blocked && !push.device}<p class="notice">{why[push.blocked]}</p>
{:else}
  <fieldset><legend>Tell me about</legend>
    {#each modes as [id, name, about] (id)}<label class="pick"><input type="radio" value={id} bind:group={mode} onchange={change} /><span><strong>{name}</strong><span class="small dim">{about}</span></span></label>{/each}
  </fieldset>
  {#if mode !== 'mine'}<label class="field">Which incidents<select class="input" bind:value={least} onchange={change}>{#each priorityList as p (p)}<option value={p}>{p === 'p1' ? 'Life threats only' : p === 'p4' ? 'Every incident' : `${priorities[p].name} and above`}</option>{/each}</select></label>{/if}
  {#if list && mode !== 'incidents' && admin}
    <div class="mine"><p class="name">My alerts</p>
      {#if error}<p class="notice bad" role="alert">{error}</p>{/if}
      {#each mine ?? [] as r (r.id)}<label class="pick"><input type="checkbox" checked={!!r.enabled && !muted.includes(r.id!)} disabled={!r.enabled} onchange={() => flip(r.id!)} /><span>{r.name}{#if !r.enabled}<span class="small dim">Turned off for everybody</span>{/if}</span></label>{:else}{#if mine}<p class="dim">You haven't made any yet.</p>{/if}{/each}
      <div><a class="btn sm" href="/settings/alerts"><Icon name="edit" size={16} />Add or change alerts</a></div>
    </div>
  {/if}
  <div class="row wrap">
    {#if push.device}<button class="btn" disabled={push.busy} onclick={() => push.test()}><Icon name="bell" size={18} />Send a test</button><button class="btn" disabled={push.busy} onclick={() => push.off()}>Turn off</button>
    {:else}<button class="btn primary" disabled={push.busy} onclick={() => push.on(want())}><Icon name="bell" size={18} />{push.busy ? 'One moment…' : 'Turn on alerts'}</button>{/if}
  </div>
  {#if push.error}<p class="notice bad" role="alert">{push.error}</p>{:else if push.answer}<p class="notice good" role="status">{push.answer}</p>{:else if push.device}<p class="small dim">Alerts are on for this device.</p>{/if}
{/if}
<style>
  fieldset { border: 0; margin: 0; padding: 0; display: grid; } legend { padding: 0 0 4px; font-weight: 500; }
  .pick { display: flex; gap: 12px; align-items: flex-start; padding: 9px 0; min-height: 44px; cursor: pointer; } .pick input { margin-top: 3px; flex: none; } .pick > span { display: grid; } .pick strong { font-weight: 500; }
  .field { display: grid; gap: 5px; max-width: 320px; } .mine { padding-left: 14px; border-left: 3px solid var(--line-strong); } .name { margin: 0; font-weight: 500; }
</style>
