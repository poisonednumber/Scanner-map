<script lang="ts">
  import Speaker from '../../components/Speaker.svelte'
  import { api } from '../../lib/api'
  import { caption } from '../../lib/call'
  import { live } from '../../lib/live.svelte'
  import { placed } from '../../lib/whereabouts'
  import type { LiveMap } from '../../lib/mapkit'
  import { player } from '../../lib/player.svelte'
  import type { CallDetail } from '../../lib/types'
  import Said from '../../components/Said.svelte'
  // One bubble at a time, for the call that is playing: beside the unit that speaks if we know where it is, else on the call's pin.
  let { map, units, still = false }: { map: LiveMap; units: boolean; still?: boolean } = $props()
  let box = $state<HTMLElement>(), full = $state.raw<CallDetail | null>(null)
  const call = $derived(player.current), id = $derived(call?.id)
  // Lists leave out the timing and the loudness, so ask once for each call played.
  $effect(() => { const want = id; full = null; if (want && !call?.audioUrl) api<CallDetail>(`/calls/${want}`).then((c) => { if (id === want) full = c }).catch(() => {}) })
  const said = $derived(call && (player.playing || player.position > 0) ? caption(full ?? call, player.position) : null)
  const speaking = $derived(units && said?.who?.radioId ? [...live.units.values()].find((u) => u.systemId === call!.systemId && placed(u, Date.now()) && u.radioIds.includes(said.who!.radioId)) : undefined)
  const spot = $derived(speaking ? { lat: speaking.lat!, lon: speaking.lon! } : call?.placement ? { lat: call.placement.lat, lon: call.placement.lon } : null)
  const shown = $derived(!!said && !!(said.text || said.who))
  const bars = $derived.by(() => {
    const p = full?.peaks
    if (!p?.length || !player.length) return []
    const at = Math.floor((player.position / player.length) * p.length)
    return Array.from({ length: 9 }, (_, i) => (p[Math.max(0, Math.min(p.length - 1, at - 8 + i))] ?? 0) / 255)
  })
  $effect(() => {
    const el = box, at = spot
    if (!el || !shown) return
    void said!.text
    return map.anchor(() => at ?? { lat: 0, lon: 0 }, (x, y, room) => {
      const w = el.offsetWidth, h = el.offsetHeight, edge = 8
      const inside = at && x > room.x - 20 && x < room.x + room.w + 20 && y > room.y - 20 && y < room.y + room.h + 60
      el.dataset.docked = inside ? '' : 'yes'
      const left = inside ? x - w / 2 : room.x + edge, top = inside ? (y - h - 58 >= room.y ? y - h - 58 : y + 18) : room.y + room.h - h - 34
      el.style.transform = `translate(${Math.round(Math.max(room.x + edge, Math.min(room.x + room.w - w - edge, left)))}px, ${Math.round(Math.max(room.y, Math.min(room.y + room.h - h - edge, top)))}px)`
    })
  })
</script>
{#if shown && call}
  <div class={['cap', { still }]} bind:this={box} aria-hidden="true">
    <span class="head"><strong class="ellipsis">{#if said!.who}<Speaker who={said!.who} />{:else}{call.tgLabel}{/if}</strong>
      <span class="wave">{#each bars as b, i (i)}<i style:transform="scaleY({Math.max(0.12, b)})"></i>{/each}</span></span>
    {#if said!.text}<span class="text"><Said text={said!.text} /></span>{/if}
  </div>
{/if}
<style>
  .cap { position: absolute; z-index: 3; top: 0; left: 0; display: grid; gap: 2px; width: max-content; max-width: min(300px, 78%); padding: 8px 12px; background: linear-gradient(var(--lcd), var(--lcd-2)); color: var(--lcd-ink); border: 2px solid var(--lcd-ink); border-radius: var(--r-lg); box-shadow: var(--shadow); pointer-events: none; }
  .head { display: flex; align-items: center; gap: 12px; justify-content: space-between; font-size: 0.875rem; } .text { font-size: 1.0625rem; line-height: 1.3; font-weight: 500; overflow-wrap: anywhere; }
  .wave { display: flex; align-items: center; gap: 2px; height: 16px; flex: none; } i { width: 3px; height: 16px; background: currentColor; transition: transform 90ms linear; }
</style>
