<script lang="ts">
  import Icon from '../../components/Icon.svelte'
  import ServiceMark from '../../components/ServiceMark.svelte'
  import type { Station } from '../../lib/types'
  let { station, bottom, close }: { station: Station; bottom: number; close: () => void } = $props()
</script>
<section class={['station', station.kind]} style:bottom="{bottom}px" aria-label="Station">
  <ServiceMark service={station.kind} size={24} />
  <div><strong>{station.name}</strong>{#if station.address}<p>{station.address}</p>{/if}
    <a href="https://www.google.com/maps/dir/?api=1&destination={station.lat},{station.lon}" target="_blank" rel="noopener noreferrer">Directions</a></div>
  <button class="btn icon sm quiet" aria-label="Close" onclick={close}><Icon name="close" size={18} /></button>
</section>
<style>
  .station { position: absolute; z-index: 4; left: 50%; transform: translateX(-50%); width: min(340px, calc(100% - 20px)); display: grid; grid-template-columns: auto 1fr auto; gap: 10px; align-items: start; padding: 11px 12px; background: var(--panel); border: 1px solid var(--line-strong); border-left: 5px solid var(--fire); box-shadow: var(--shadow); }
  .police { border-left-color: var(--police); } strong { font: 600 1.125rem/1.15 var(--font-sign); } p { margin: 2px 0 0; color: var(--ink-2); } a { display: inline-block; padding: 6px 0 2px; font-size: 0.9375rem; }
</style>
