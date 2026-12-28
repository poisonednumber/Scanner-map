<script lang="ts">
  import { player, sameChannel } from '../lib/player.svelte'
  import Icon from './Icon.svelte'
  // Favourite, hold and avoid for one talkgroup: the same three keys wherever a talkgroup is shown.
  let { systemId, tgid, label }: { systemId: number; tgid: number; label: string } = $props()
  const c = $derived({ systemId, tgid, label })
  const fav = $derived(player.isFav(c)), held = $derived(!!player.hold && sameChannel(player.hold, c)), avoided = $derived(player.avoid.some((a) => sameChannel(a, c)))
</script>
<div class="row wrap">
  <button class="btn sm" aria-pressed={fav} onclick={() => player.setFav(c, !fav)}><Icon name="star" size={16} />Favourite</button>
  <button class="btn sm" aria-pressed={held} title="Hear only this talkgroup" onclick={() => { player.setHold(held ? null : c); if (!held) player.setLive(true) }}><Icon name="hold" size={16} />Hold</button>
  <button class="btn sm" aria-pressed={avoided} title="Skip this talkgroup when listening" onclick={() => player.setAvoid(c, !avoided)}><Icon name="avoid" size={16} />Avoid</button>
</div>
