<script lang="ts">
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import Test from '../../components/Test.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import { settings } from '../../lib/config.svelte'
  import { channelKinds } from '../../lib/vocab'
  const n = $derived(settings.draft!.notify)
  // randomUUID needs https, which a home network rarely has.
  const id = () => Array.from(crypto.getRandomValues(new Uint8Array(6)), (b) => b.toString(16).padStart(2, '0')).join('')
  const add = (kind: string) => (n.channels = [...n.channels, { id: id(), name: channelKinds[kind]!.name, enabled: true, kind, url: '', token: '', target: '' }])
</script>
<div class="stack">
  <p class="dim">Places an alert can go. Choose which alerts go where under <a href="/settings/alerts">Alerts</a>.</p>
  {#each n.channels as c (c.id)}{const k = $derived(channelKinds[c.kind])}
    <div class="ch stack"><div class="row"><Toggle label={k?.name ?? c.kind} bind:checked={c.enabled} /><span class="grow"></span><button class="btn icon quiet" aria-label="Remove {c.name}" onclick={() => (n.channels = n.channels.filter((x) => x.id !== c.id))}><Icon name="trash" size={18} /></button></div>
      <Field label="Name"><input class="input" bind:value={c.name} /></Field>
      {#if k?.url}<Field label={k.url}><input class="input" bind:value={c.url} /></Field>{/if}{#if k?.token}<Field label={k.token}><input class="input" type="password" autocomplete="off" bind:value={c.token} /></Field>{/if}{#if k?.target}<Field label={k.target}><input class="input" bind:value={c.target} /></Field>{/if}
      <Test what="notify" label="Send a test" body={() => $state.snapshot(c)} /></div>{/each}
  <div class="row wrap">{#each Object.entries(channelKinds) as [k, v] (k)}<button class="btn sm" onclick={() => add(k)}><Icon name="plus" size={15} />{v.name}</button>{/each}</div>
  <p class="dim">For a bot in your own Discord server, see <a href="/settings/discord">Discord</a>. For alerts straight to a phone or computer without another service, open <a href="/device">My device</a> there and turn on alerts.</p>
</div>
<style>.ch { padding: 14px; background: var(--panel); border: 1px solid var(--line); }</style>
