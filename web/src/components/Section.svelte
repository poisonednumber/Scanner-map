<script lang="ts">
  import type { Snippet } from 'svelte'
  import Icon from './Icon.svelte'
  // A part of a long settings page: its name and how it's set, and everything in it once it's opened.
  let { title, now = '', open = $bindable(false), children }: { title: string; now?: string; open?: boolean; children: Snippet } = $props()
</script>
<details bind:open>
  <summary><span class="grow"><span class="title">{title}</span>{#if now}<span class="small dim">{now}</span>{/if}</span><span class="mark"><Icon name="forward" size={18} /></span></summary>
  <div class="stack in">{@render children()}</div>
</details>
<style>
  details { max-width: 640px; border: 1px solid var(--line); background: var(--panel); } details[open] { border-color: var(--line-strong); }
  summary { display: flex; align-items: center; gap: 12px; min-height: 58px; padding: 10px 14px; cursor: pointer; list-style: none; } summary::-webkit-details-marker { display: none; } summary:hover { background: var(--well); }
  .grow { flex: 1; min-width: 0; } .title { display: block; font-weight: 600; } .mark { display: grid; color: var(--ink-2); transition: transform 0.15s; } [open] > summary .mark { transform: rotate(90deg); }
  .in { padding: 14px; border-top: 1px solid var(--line); }
  @media (prefers-reduced-motion: reduce) { .mark { transition: none; } }
</style>
