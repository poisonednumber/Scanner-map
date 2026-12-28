<script lang="ts">
  import { live } from '../lib/live.svelte'
  import type { LiveMap } from '../lib/mapkit'
  import { ui } from '../lib/ui.svelte'
  // A small map to choose one point on, or just to show it.
  let { lat, lon, zoom = 12, radiusM = 0, colour = '', pick, height = 260 }: { lat: number | null; lon: number | null; zoom?: number; radiusM?: number; colour?: string; pick?: (lat: number, lon: number) => void; height?: number } = $props()
  let el = $state<HTMLElement>()
  let map = $state.raw<LiveMap | null>(null)
  let failed = $state(false)
  $effect(() => {
    let gone = false, made: LiveMap | null = null
    import('../lib/mapkit').then(({ LiveMap }) => {
      if (gone || !el) return
      made = new LiveMap(el, ui.theme, live.site?.mapStyleUrl ?? '', [lon ?? -98.35, lat ?? 39.5], lat === null ? 3.2 : zoom, { click: (a, b) => pick?.(a, b) })
      map = made
    }).catch(() => (failed = true))
    return () => { gone = true; made?.destroy(); map = null }
  })
  let shown = ''
  $effect(() => {
    if (!map) return
    map.setTheme(ui.theme)
    map.handle(lat === null || lon === null ? null : { lat, lon }, pick)
    const at = lat === null || lon === null || !radiusM ? null : { lat, lon, radiusM }
    map.setRing(colour ? null : at)
    map.setPlaces(colour && at ? [{ ...at, colour, name: '' }] : [])
    const key = `${lat},${lon}`
    if (lat !== null && lon !== null && shown && shown !== key) map.fly(lat, lon, Math.max(map.map.getZoom(), Math.min(zoom, 10)))
    shown = key
  })
</script>
{#if failed}<p class="notice warn">The map couldn't be loaded. You can still search for a place by name.</p>{:else}<div bind:this={el} class="map" style:height="{height}px" role="application" aria-label={pick ? 'Map. Click to choose a place.' : 'Map'}></div>{/if}
<style>.map { border: 1px solid var(--line-strong); background: var(--well); }</style>
