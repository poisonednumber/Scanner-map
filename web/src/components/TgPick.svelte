<script lang="ts" module>
  import { api } from '../lib/api'
  import type { Talkgroup } from '../lib/types'
  let asked: Promise<Talkgroup[]> | null = null
  /** One list for every picker on the page. */
  const all = () => (asked ??= api<{ talkgroups: Talkgroup[] }>('/talkgroups').then((r) => r.talkgroups.toSorted((a, b) => a.label.localeCompare(b.label, undefined, { numeric: true })), () => { asked = null; return [] }))
</script>
<script lang="ts">
  import Icon from './Icon.svelte'
  // Any number of talkgroups, kept as "system:number".
  let { value, change, label = 'Talkgroups', none = 'Any' }: { value: string[]; change: (v: string[]) => void; label?: string; none?: string } = $props()
  let list = $state.raw<Talkgroup[]>([])
  void all().then((l) => (list = l))
  const id = (t: Talkgroup) => `${t.systemId}:${t.tgid}`
  const names = $derived(new Map(list.map((t) => [id(t), t.label])))
</script>
<div class="stack p"><span class="name">{label}</span>
  <select class="input" aria-label={label} value="" onchange={(e) => { const v = e.currentTarget.value; if (v && !value.includes(v)) change([...value, v]); e.currentTarget.value = '' }}><option value="">{value.length ? 'Add another' : none}</option>{#each list as t (id(t))}<option value={id(t)}>{t.label}{t.name ? `, ${t.name}` : ''}</option>{/each}</select>
  {#if value.length}<div class="row wrap">{#each value as v (v)}<button type="button" class="btn sm" onclick={() => change(value.filter((x) => x !== v))}>{names.get(v) ?? v}<Icon name="close" size={14} /><span class="sr">Remove</span></button>{/each}</div>{/if}
</div>
<style>.p { gap: 5px; max-width: 520px; } .name { font-weight: 500; }</style>
