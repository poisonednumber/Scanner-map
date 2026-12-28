<script lang="ts">
  import { post } from '../lib/api'
  import { plural } from '../lib/format'
  import { problems } from '../lib/problems.svelte'
  import { ui } from '../lib/ui.svelte'
  // Asked once after an update: channels are grouped by county now, and those that exist only move when somebody says so.
  let box = $state<HTMLDialogElement>(), isLater = $state(false), busy = $state(false)
  const count = $derived(problems.channelsToMove)
  const isAsked = $derived(!!count && !isLater)
  $effect(() => { if (isAsked) box?.showModal(); else box?.close() })
  async function answer(by: 'area' | 'service') {
    busy = true
    const done = by === 'area' ? 'Moving the channels to their counties. This can take a few minutes.' : 'Channels stay grouped by police, fire and EMS.'
    if ((await ui.attempt(() => post('/discord/group-by', { by }), done)) !== undefined) isLater = true
    busy = false
    await problems.load()
  }
</script>
<dialog bind:this={box} aria-labelledby="move-title" onclose={() => (isLater = true)}>
  <div class="stack">
    <h2 id="move-title">Group Discord channels by county?</h2>
    <p>Talkgroup channels now go in a category for their county. {plural(count ?? 0, 'channel')} on your server {count === 1 ? "isn't" : "aren't"} in one yet.</p>
    <p class="dim small">Messages stay in their channels either way, and police, fire or county categories left empty are removed. Nothing moves until you choose, and you can change it later under Settings, Discord.</p>
    <button class="btn primary" disabled={busy} onclick={() => answer('area')}>Move them to their counties</button>
    <button class="btn" disabled={busy} onclick={() => answer('service')}>Group by police, fire and EMS</button>
    <button class="btn quiet" disabled={busy} onclick={() => (isLater = true)}>Ask me later</button>
  </div>
</dialog>
<style>
  dialog { width: min(420px, calc(100vw - 32px)); padding: 20px; margin: auto; background: var(--panel); color: var(--ink); border: var(--bw) solid var(--line-strong); box-shadow: var(--shadow); } dialog::backdrop { background: #000a; }
  .stack { gap: 12px; } h2 { font-size: 1.25rem; } .btn { min-height: 44px; }
</style>
