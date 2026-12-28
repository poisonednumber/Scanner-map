<script lang="ts">
  import { live } from '../lib/live.svelte'
  import { GUESSED, nameRadio, type Speaker } from '../lib/names.svelte'
  import { ui } from '../lib/ui.svelte'
  import Icon from './Icon.svelte'
  // Every place that names who speaks uses this, so a rename or a guess looks the same everywhere.
  let { who, systemId, edit = false, link = false }: { who: Speaker | null; systemId?: number; edit?: boolean; link?: boolean } = $props()
  let editing = $state(false), draft = $state(''), field = $state<HTMLInputElement>()
  const can = $derived(edit && live.admin && systemId !== undefined && !!who && who.radioId > 0)
  $effect(() => { if (editing) field?.focus() })
  async function submit(e: SubmitEvent) {
    e.preventDefault()
    if ((await ui.attempt(() => nameRadio(systemId!, who!.radioId, draft.trim()), draft.trim() ? `Radio ${who!.radioId} is now ${draft.trim()}` : 'Name removed')) !== undefined) editing = false
  }
</script>
{#if who}
  {#if editing}
    <form class="row" onsubmit={submit}><input class="input" bind:this={field} bind:value={draft} maxlength="60" aria-label="Name for radio {who.radioId}" onkeydown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); editing = false } }} /><button class="btn sm primary">Save</button><button type="button" class="btn sm" onclick={() => (editing = false)}>Cancel</button></form>
  {:else}
    <span class="who">{#if link && who.radioId > 0}<a class={{ guess: who.guess }} title={who.guess ? GUESSED : undefined} href="/calls?radio={who.radioId}">{who.name}</a>{:else}<span class={{ guess: who.guess }} title={who.guess ? GUESSED : undefined}>{who.name}</span>{/if}{#if who.guess}<span class="sr">, {GUESSED.toLowerCase()}</span>{/if}{#if can}<button class="ed" title="Name this radio" aria-label="Name radio {who.radioId}" onclick={() => { draft = who.guess || who.name === `Radio ${who.radioId}` ? '' : who.name; editing = true }}><Icon name="edit" size={13} /></button>{/if}</span>
  {/if}
{/if}
<style>
  .who { display: inline-flex; align-items: center; min-width: 0; max-width: 100%; } .who > :first-child { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  a { color: inherit; text-decoration: none; } a:hover { text-decoration: underline; }
  .guess { font-style: italic; text-decoration: underline dotted 1px; text-underline-offset: 3px; }
  .ed { border: 0; background: none; color: inherit; padding: 4px 8px; margin: -4px 0; } .input { max-width: 200px; }
  @media (pointer: coarse) { .ed { min-width: 44px; min-height: 44px; margin: -12px 0; } }
</style>
