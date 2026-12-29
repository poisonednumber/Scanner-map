<script lang="ts">
  import { live } from '../lib/live.svelte'
  import { router } from '../lib/router.svelte'
  import { wall } from '../lib/wall.svelte'
  import Icon from './Icon.svelte'
  // The same on both views, so it is plain that there is one wall screen and how to get to the other half of it.
  let { slim = false }: { slim?: boolean } = $props()
  const board = $derived(router.path.startsWith('/board'))
</script>
<div class={['both', { slim }]} role="group" aria-label="What the wall screen shows">
  <button class="btn" aria-pressed={!board} onclick={() => { if (board) wall.turn('/') }}>Map</button>
  <button class="btn" aria-pressed={board} onclick={() => { if (!board) wall.turn('/board') }}>Board{#if slim && live.incidents.size}<span class="num" title="Open incidents">{live.incidents.size}</span>{/if}</button>
</div>
<button class={['btn', { icon: slim }]} aria-label="Wall screen settings" aria-expanded={wall.tuning} onclick={() => (wall.tuning = !wall.tuning)}><Icon name="settings" size={18} />{#if !slim}Settings{/if}</button>
<button class={['btn', { icon: slim }]} aria-label="Leave wall screen" onclick={() => wall.leave()}>{#if slim}<Icon name="close" size={20} />{:else}Leave wall screen{/if}</button>
<style>
  .both { display: flex; } .both .btn:first-child { border-top-right-radius: 0; border-bottom-right-radius: 0; } .both .btn:last-child { margin-left: calc(-1 * var(--bw)); border-top-left-radius: 0; border-bottom-left-radius: 0; }
  .slim .btn { padding-inline: 11px; } .num { opacity: 0.75; }
</style>
