<script lang="ts">
  import { live } from '../lib/live.svelte'
  import { wall } from '../lib/wall.svelte'
  import Clock from './Clock.svelte'
  import Pace from './Pace.svelte'
  import WallButtons from './WallButtons.svelte'
  // The top of the wall screen on a phone, the same over the map and over the board. The date gives way to the buttons while somebody is there.
  const p = $derived(wall.prefs)
</script>
<header>
  <div class="line">
    {#if p.clock !== 'off'}<Clock />{/if}
    <div class="buttons"><WallButtons slim /></div>
  </div>
  {#if live.link !== 'live'}<p class="lost">Connection lost</p>{:else if p.rate || p.signal}<Pace calls={p.rate} signal={p.signal} over={p.over} apart={p.apart} />{/if}
</header>
<style>
  header { flex: none; display: grid; gap: 8px; padding: calc(8px + var(--clear)) 12px 10px; background: var(--panel); border-bottom: 1px solid var(--line-strong); }
  .line { position: relative; display: flex; align-items: center; min-height: 44px; }
  .buttons { position: absolute; right: 0; display: flex; gap: 6px; background: var(--panel); transition: opacity 0.4s; } :global([data-idle]) .buttons:not(:focus-within) { opacity: 0; }
  .line :global(.clock) { flex: 1; justify-content: space-between; } .line :global(small) { display: none; } .line :global(time) { font-size: 2rem; }
  .lost { margin: 0; font-weight: 600; color: var(--bad); }
  /* Tight, so that two systems share a line. */
  header :global(.group) { justify-content: space-between; gap: 6px 12px; } header :global(.pace) { gap: 6px; } header :global(.one) { gap: 3px; }
  header :global(.pace strong) { font-size: 1.0625rem; } header :global(.name), header :global(.what) { font-size: 0.75rem; } header :global(.pace svg) { height: 0.6875rem; } header :global(.dot) { display: none; }
</style>
