<script lang="ts">
  import { message, post } from '../lib/api'
  import Copy from './Copy.svelte'
  import Icon from './Icon.svelte'
  let { callId, incidentId }: { callId?: number; incidentId?: number } = $props()
  let box = $state<HTMLDialogElement>(), days = $state(7), url = $state(''), error = $state(''), busy = $state(false)
  const what = $derived(callId ? 'call' : 'incident')
  async function make() {
    busy = true; error = ''
    try { url = (await post<{ url: string }>('/share', { callId, incidentId, days })).url } catch (e) { error = message(e) }
    busy = false
  }
  const send = () => navigator.share({ url }).catch(() => { /* closed without sending */ })
</script>
<button class="btn sm" onclick={() => { url = ''; error = ''; box?.showModal() }}><Icon name="share" size={16} />Share</button>
<dialog bind:this={box} aria-label="Share this {what}">
  <div class="stack">
    <h2>Share this {what}</h2>
    {#if url}
      <Copy label="Link" value={url} />
      <div class="row wrap">{#if 'share' in navigator}<button class="btn sm" onclick={send}><Icon name="share" size={16} />Send…</button>{/if}</div>
      {#if /\/\/(localhost|127\.|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)/.test(url)}<p class="notice warn small">This address works only on your own network. To share with others, set the website's public address under Settings, Website.</p>{/if}
    {:else}
      <p class="dim">Anyone with the link can see and hear it, without signing in. They see nothing else.</p>
      <label class="f">Works for<select class="input" bind:value={days}>{#each [[1, '1 day'], [7, '7 days'], [30, '30 days'], [365, '1 year']] as [d, n] (d)}<option value={d}>{n}</option>{/each}</select></label>
      {#if error}<p class="notice bad" role="alert">{error}</p>{/if}
      <div><button class="btn primary" disabled={busy} onclick={make}>{busy ? 'Making…' : 'Make a link'}</button></div>
    {/if}
    <form method="dialog"><button class="btn">Close</button></form>
  </div>
</dialog>
<style>dialog { width: min(420px, calc(100vw - 24px)); padding: 20px; background: var(--panel); color: var(--ink); border: var(--bw) solid var(--line-strong); box-shadow: var(--shadow); } dialog::backdrop { background: #0008; } .f { display: grid; gap: 4px; }</style>
