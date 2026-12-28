<script lang="ts">
  import type { Service } from '../lib/types'
  import { category, services } from '../lib/vocab'
  import Icon from './Icon.svelte'
  let { service, cat = null, size = 18 }: { service: Service; cat?: string | null; size?: number } = $props()
  const s = $derived(services[service] ?? services.other)
</script>
<span class="mark" style:color={s.colour} title={cat ? `${category(cat).name}, ${s.name}` : s.name}><Icon path={cat ? category(cat).icon : s.icon} {size} /><span class="sr">{s.name}</span></span>
<style>.mark { display: inline-flex; flex: none; }</style>
