<script lang="ts">
  import type { Snippet } from 'svelte'
  let { label, hint = '', children }: { label: string; hint?: string; children: Snippet } = $props()
</script>
<label class="field"><span class="name">{label}</span>{@render children()}{#if hint}<span class="small dim">{hint}</span>{/if}</label>
<style>.field { display: grid; gap: 4px; max-width: 520px; } .name { font-weight: 500; }</style>
