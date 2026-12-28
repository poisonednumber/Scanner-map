<script lang="ts">
  import Remote from '../../components/Remote.svelte'
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import { settings } from '../../lib/config.svelte'
  import { router } from '../../lib/router.svelte'
  import { themes } from '../../lib/themes'
  import { save } from '../../lib/ui.svelte'
  let { part }: { part: 'access' | 'streams' } = $props()
  const c = $derived(settings.draft!)
  const again = () => { save('setup-step', null); router.go('/setup/area') }
</script>
<div class="stack">
  {#if part === 'access'}
    <Field label="Name shown at the top"><input class="input" bind:value={c.site.name} /></Field>
    <Field label="Look for new visitors" hint="Anyone can pick another one for their own device."><select class="input" bind:value={c.web.defaultTheme}><option value="auto">Auto, light or dark like their device</option>{#each themes as t (t.id)}<option value={t.id}>{t.name}</option>{/each}</select></Field>
    <Field label="Who can look?"><select class="input" bind:value={c.web.access}><option value="open">Anyone who can open this page</option><option value="login">Only people with an account</option></select></Field>
    <Field label="Own map style" hint="Leave empty for the built-in maps."><input class="input" type="url" bind:value={c.web.mapStyleUrl} /></Field>
    <h3>Network</h3>
    <Remote>{#snippet port()}<Field label="Port" hint="Takes effect after a restart."><input class="input" type="number" min="1" max="65535" bind:value={c.web.port} /></Field>{/snippet}</Remote>
    <Field label="Address for links in alerts" hint="Where people outside open it, like https://scanner.example.com. Shared links use it too."><input class="input" type="url" bind:value={c.web.publicUrl} /></Field>
    <div><button class="btn" onclick={again}>Go through setup again</button></div>
  {:else}
    <p class="dim">Live audio people can start from the Listen page. Use the direct address of the audio, such as an Icecast or MP3 stream. A Broadcastify page opens in its own tab.</p>
    {#each c.web.streams as s, i (i)}<div class="s"><Field label="Stream name"><input class="input" placeholder="County fire" bind:value={s.name} /></Field><Field label="Stream address"><input class="input" type="url" placeholder="https://" bind:value={s.url} /></Field><button class="btn icon quiet" aria-label="Remove {s.name || 'stream'}" onclick={() => (c.web.streams = c.web.streams.filter((_, n) => n !== i))}><Icon name="trash" size={18} /></button></div>{/each}
    <div><button class="btn sm" onclick={() => (c.web.streams = [...c.web.streams, { name: '', url: '' }])}><Icon name="plus" size={15} />Add a stream</button></div>
  {/if}
</div>
<style>.s { display: flex; flex-wrap: wrap; gap: 10px; align-items: end; padding-bottom: 12px; border-bottom: 1px solid var(--line); max-width: 760px; } .s > :global(.field) { flex: 1 1 220px; }</style>
