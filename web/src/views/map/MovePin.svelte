<script lang="ts">
  import PlaceFind from '../../components/PlaceFind.svelte'
  import type { PlacementAlt } from '../../lib/types'
  let { label = $bindable(), remember = $bindable(), room = $bindable(), found, save, cancel }: { label: string; remember: boolean; room: number; found: (p: PlacementAlt) => void; save: () => void; cancel: () => void } = $props()
  let finder = $state<ReturnType<typeof PlaceFind>>()
  // An address that was only typed hasn't moved the pin yet, so it's shown first. The next press saves.
  async function submit(e: SubmitEvent) { e.preventDefault(); if (finder?.isNew()) await finder.look(); else save() }
</script>
<form class="move stack" bind:offsetHeight={room} aria-label="Move the pin" onsubmit={submit}>
  <strong>Drag the pin, tap the right spot, or type the address</strong>
  <PlaceFind bind:this={finder} bind:label {found} />
  <label class="row small"><input type="checkbox" bind:checked={remember} />Use this spot whenever these words are heard</label>
  <div class="row"><button class="btn primary">Save</button><button type="button" class="btn" onclick={cancel}>Cancel</button></div>
</form>
<style>.move { position: absolute; z-index: 7; left: 50%; top: 60px; transform: translateX(-50%); width: min(360px, calc(100% - 20px)); padding: 12px; gap: 9px; background: var(--panel); border: var(--bw) solid var(--line-strong); box-shadow: var(--shadow); }</style>
