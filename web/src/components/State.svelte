<script lang="ts">
  import type { Snippet } from 'svelte'
  // Loading, failed or empty: always says which, and what to do about it.
  let { loading = false, error = '', retry, title = '', children }: { loading?: boolean; error?: string; retry?: () => void; title?: string; children?: Snippet } = $props()
</script>
{#if error}
  <div class="notice bad stack" role="alert"><p>{error}</p>{#if retry}<div><button class="btn sm" onclick={retry}>Try again</button></div>{/if}</div>
{:else if loading}
  <p class="wait dim" role="status"><span class="dot"></span>Loading…</p>
{:else}
  <div class="empty">{#if title}<h3>{title}</h3>{/if}{#if children}<div class="dim">{@render children()}</div>{/if}</div>
{/if}
<style>
  .wait { display: flex; align-items: center; gap: 10px; padding: 22px 4px; }
  .dot { width: 9px; height: 9px; background: var(--ink-3); animation: blink 1s steps(2) infinite; }
  .empty { display: grid; gap: 6px; padding: 26px 4px; max-width: 46ch; }
  .notice { margin: 8px 0; }
  @keyframes blink { 50% { opacity: 0.2; } }
</style>
