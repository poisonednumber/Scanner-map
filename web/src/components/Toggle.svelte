<script lang="ts">
  let { label, hint = '', checked = $bindable(), onchange }: { label: string; hint?: string; checked: boolean; onchange?: (on: boolean) => void } = $props()
</script>
<label class="t"><input type="checkbox" bind:checked onchange={(e) => onchange?.(e.currentTarget.checked)} /><span>{label}{#if hint}<span class="small dim">{hint}</span>{/if}</span></label>
<style>.t { display: flex; gap: 11px; align-items: start; max-width: 560px; } input { margin-top: 2px; } span span { display: block; }</style>
