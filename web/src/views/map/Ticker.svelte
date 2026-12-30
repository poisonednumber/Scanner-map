<script lang="ts">
  import Icon from '../../components/Icon.svelte'
  import ServiceMark from '../../components/ServiceMark.svelte'
  import { headline, words } from '../../lib/call'
  import { clock } from '../../lib/format'
  import type { Call } from '../../lib/types'
  import Said from '../../components/Said.svelte'
  let { calls, open }: { calls: Call[]; open: (c: Call) => void } = $props()
  const list = $derived(calls.filter((c) => c.transcript).slice(0, 14))
</script>
<div class="ticker" role="group" aria-label="Latest calls">
  {#each list as c (c.id)}<button onclick={() => open(c)}><time class="num dim">{clock(c.startedAt)}</time><ServiceMark service={c.service} cat={c.category} size={15} /><strong>{c.placement ? c.placement.label : c.tgLabel}</strong><span class="t ellipsis">{#if headline(c)}{headline(c)}{:else}<Said text={words(c)} />{/if}</span>{#if c.placement}<Icon name="pin" size={13} />{/if}</button>
  {:else}<span class="dim">Calls will run along here as they come in.</span>{/each}
</div>
<style>
  .ticker { display: flex; align-items: stretch; height: 40px; overflow: auto hidden; overscroll-behavior-x: contain; scrollbar-width: none; background: var(--panel); border-bottom: 1px solid var(--line-strong); font-size: 0.875rem; white-space: nowrap; } .ticker > span { align-self: center; padding: 0 12px; }
  button { display: inline-flex; align-items: center; gap: 7px; flex: none; padding: 0 14px; border: 0; border-right: 1px solid var(--line); background: none; animation: arrive 0.5s var(--ease); } @media (hover: hover) { button:hover { background: var(--raised); } } button:focus-visible { outline-offset: -4px; } .t { max-width: 260px; color: var(--ink-2); }
  @keyframes arrive { from { transform: translateX(-30px); opacity: 0; } }
  @media (pointer: coarse) { .ticker { height: 44px; } }
</style>
