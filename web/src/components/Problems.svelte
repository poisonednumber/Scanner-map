<script lang="ts">
  import { isNews, problems } from '../lib/problems.svelte'
  import Icon from './Icon.svelte'
  const list = $derived(problems.shown.toSorted((a, b) => Number(isNews(a)) - Number(isNews(b)))), first = $derived(list[0])
</script>
{#if first}
  <div class={['trouble', { news: isNews(first), bad: list.some((p) => p.level === 'error') }]} role="status">
    <a href={list.length > 1 ? '/settings/health' : first.link} target={list.length === 1 && first.link.startsWith('http') ? '_blank' : undefined} rel="noreferrer">
      <span class="text">{list.length > 1 ? `${list.length} things need attention. ` : ''}{first.text}</span><span class="go">{list.length > 1 ? 'See all' : first.link.startsWith('http') ? 'Get it' : 'Fix'}</span>
    </a>
    <button aria-label="Dismiss" title="Dismiss. It stays away while this lasts." onclick={() => problems.hide(list)}><Icon name="close" size={16} /></button>
  </div>
{/if}
<style>
  .trouble { display: flex; align-items: stretch; background: var(--p2); color: var(--on-p2); font-size: 0.875rem; font-weight: 500; }
  .trouble.news { background: var(--panel); color: var(--ink); border-bottom: 1px solid var(--line-strong); }
  .trouble.bad { background: var(--p1); color: var(--on-p1); }
  a { flex: 1; min-width: 0; display: flex; align-items: center; gap: 12px; padding: 6px 0 6px 14px; color: inherit; text-decoration: none; }
  a:hover .go { text-decoration-thickness: 2px; }
  .text { flex: 1; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden; line-height: 1.3; }
  .go { text-decoration: underline; text-underline-offset: 3px; white-space: nowrap; }
  button { display: grid; place-content: center; min-width: 40px; border: 0; background: none; color: inherit; }
  @media (pointer: coarse) { button { min-width: 46px; min-height: 44px; } }
</style>
