<script lang="ts">
  import { ui } from '../lib/ui.svelte'
  import Icon from './Icon.svelte'
  let { label, value }: { label: string; value: string } = $props()
  let input = $state<HTMLInputElement>()
  let done = $state(false)
  async function copy() {
    // The clipboard API needs https; on a home network the old way still works.
    try { await navigator.clipboard.writeText(value) } catch { input?.select(); if (!document.execCommand('copy')) { ui.toast('Press Ctrl+C to copy it', 'bad'); return } }
    done = true
    setTimeout(() => (done = false), 1600)
  }
</script>
<div class="copy"><label><span class="small dim">{label}</span><input bind:this={input} class="input mono" readonly {value} onfocus={(e) => e.currentTarget.select()} /></label><button class="btn" type="button" onclick={copy}><Icon name={done ? 'check' : 'copy'} size={17} />{done ? 'Copied' : 'Copy'}<span class="sr">{label}</span></button></div>
<style>.copy { display: grid; grid-template-columns: 1fr auto; gap: 7px; align-items: end; max-width: 620px; } label { display: grid; gap: 3px; min-width: 0; } .btn { min-width: 94px; } @media (max-width: 480px) { .copy { grid-template-columns: 1fr; } }</style>
