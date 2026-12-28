<script lang="ts">
  import { message, post } from '../lib/api'
  import Icon from './Icon.svelte'
  let { what, body, label = 'Test it' }: { what: string; body: () => unknown; label?: string } = $props()
  let busy = $state(false), result = $state.raw<{ ok: boolean; message: string } | null>(null)
  async function run() { busy = true; result = null; try { result = await post(`/test/${what}`, body()) } catch (e) { result = { ok: false, message: message(e) } } busy = false }
</script>
<div class="row wrap"><button type="button" class="btn" disabled={busy} onclick={run}>{busy ? 'Testing…' : label}</button>{#if result}<p class={result.ok ? 'ok' : 'no'} role="status"><Icon name={result.ok ? 'check' : 'close'} size={17} />{result.message}</p>{/if}</div>
<style>p { display: flex; gap: 6px; align-items: center; } .ok { color: var(--good); } .no { color: var(--bad); }</style>
