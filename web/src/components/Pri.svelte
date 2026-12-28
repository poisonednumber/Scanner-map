<script lang="ts">
  import type { Priority } from '../lib/types'
  import { priorities } from '../lib/vocab'
  let { p, big = false }: { p: Priority; big?: boolean } = $props()
</script>
<span class={[`pri ${p}`, { big }]} title={priorities[p].hint}>{priorities[p].short}</span>
<style>
  .pri { display: inline-grid; place-items: center; min-width: 26px; height: 20px; padding: 0 4px; font: 600 0.9375rem/1 var(--font-sign); border: 1.5px solid var(--line-strong); border-radius: 2px; flex: none; color: var(--ink); }
  .p1 { background: var(--p1); color: var(--on-p1); border-color: var(--p1); }
  .p2 { background: var(--p2); color: var(--on-p2); border-color: var(--p2); }
  .p4 { border-style: dashed; color: var(--ink-2); }
  .big { min-width: 38px; height: 30px; font-size: 1.375rem; }
</style>
