<script lang="ts">
  import { live } from '../lib/live.svelte'
  import { isNews, problems } from '../lib/problems.svelte'
  import { ui } from '../lib/ui.svelte'
  import { wall } from '../lib/wall.svelte'
  import Icon from './Icon.svelte'
  // The wall screen has no bars at the top, so what is wrong runs along the bottom, readable from across the room.
  const list = $derived(wall.prefs.trouble ? problems.shown.filter((p) => !isNews(p)) : [])
</script>
{#if live.link === 'offline'}
  <p class="strip bad" role="status"><span>{ui.restarting ? 'Scanner Map is restarting. This screen carries on by itself.' : 'Connection lost. What you see may be out of date. Reconnecting…'}</span></p>
{:else if list.length}
  <div class={['strip', { bad: list.some((p) => p.level === 'error') }]} role="status"><span>{list.map((p) => p.text).join(' ')}</span>
    <button aria-label="Dismiss" title="Dismiss. It stays away while this lasts." onclick={() => problems.hide(list)}><Icon name="close" /></button></div>
{:else if live.updated && !ui.restarting}
  <div class="strip calm" role="status"><span>Scanner Map was updated.</span><button class="btn" onclick={() => location.reload()}>Show the new version</button></div>
{/if}
<style>
  .strip { flex: none; display: flex; align-items: center; gap: 0.7em; margin: 0; padding: 0.15em 0.9em calc(0.15em + var(--bottom)); background: var(--p2); color: var(--on-p2); font-size: clamp(1rem, 1.35vw, 1.875rem); font-weight: 600; min-height: 2.4em; line-height: 1.3; }
  .bad { background: var(--p1); color: var(--on-p1); } .calm { background: var(--panel); color: var(--ink); border-top: 1px solid var(--line-strong); }
  span { flex: 1; } button:not(.btn) { display: grid; place-content: center; min-width: 44px; min-height: 42px; border: 0; background: none; color: inherit; transition: opacity 0.4s; }
  :global([data-idle]) button:not(.btn):not(:focus-visible) { opacity: 0; }
</style>
