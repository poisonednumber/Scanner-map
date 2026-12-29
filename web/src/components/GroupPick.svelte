<script lang="ts">
  import { moved, pinRows } from '../lib/pinned'
  // Discord groups to tick, with the ticked ones on top in the order they get.
  let { value, change, groups, label, hint = '' }: { value: string[]; change: (v: string[]) => void; groups: string[] | null; label: string; hint?: string } = $props()
  const rows = $derived(pinRows(value, groups))
</script>
<div class="stack p" role="group" aria-label={label}><span class="name">{label}</span>
  {#if rows.length}<ul>{#each rows as r, i (r.name)}<li><label class="row"><input type="checkbox" checked={r.pinned} onchange={() => change(r.pinned ? value.filter((v) => v !== r.name) : [...value, r.name])} /><span>{r.name}{#if r.missing}<span class="small dim"> isn't on your server</span>{/if}</span></label>
    {#if r.pinned && value.length > 1}<button type="button" class="btn sm" disabled={i === 0} aria-label="Move {r.name} up" onclick={() => change(moved(value, i, -1))}>↑</button><button type="button" class="btn sm" disabled={i === value.length - 1} aria-label="Move {r.name} down" onclick={() => change(moved(value, i, 1))}>↓</button>{/if}</li>{/each}</ul>{/if}
  {#if !groups?.length}<p class="small dim">{groups ? 'Your server has no groups yet.' : 'Connect the bot to see your groups.'}</p>{/if}
  {#if hint}<span class="small dim">{hint}</span>{/if}
</div>
<style>
  .p { gap: 5px; max-width: 520px; } .name { font-weight: 500; }
  ul { margin: 0; padding: 0; list-style: none; max-height: 300px; overflow: auto; border: 1px solid var(--line); } li { display: flex; align-items: center; gap: 6px; min-height: 40px; padding: 3px 8px; border-bottom: 1px solid var(--line); } li:last-child { border-bottom: 0; } li label { flex: 1; min-width: 0; overflow-wrap: anywhere; }
</style>
