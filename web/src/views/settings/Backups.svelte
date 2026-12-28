<script lang="ts">
  import { onMount } from 'svelte'
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import Test from '../../components/Test.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import { api, message, query } from '../../lib/api'
  import { settings } from '../../lib/config.svelte'
  import { bytes } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import type { AiBackup, AiSource } from '../../lib/types'
  // Other AIs that step in when the main one is off, or work beside it.
  let { models }: { models: { id: string; name: string; sizeBytes: number }[] } = $props()
  const c = $derived(settings.draft!.ai)
  let who = $state.raw<AiSource[]>([]), found = $state.raw<Record<number, string[]>>({}), note = $state('')
  // Setup has no status to look at yet.
  const load = () => api<{ ai: { sources?: AiSource[] } }>('/status').then((s) => (who = s.ai.sources ?? [])).catch(() => {})
  onMount(() => { void load(); const t = setInterval(load, 10_000), off = live.on('status_changed', load); return () => { clearInterval(t); off() } })
  const kinds = $derived([['ollama', 'Ollama'], ['openai', 'OpenAI or another service'], ['anthropic', 'Claude'], ...(c.provider === 'managed' ? [] : [['managed', 'On this computer']])] as [string, string][])
  const add = () => (c.backups = [...c.backups, { enabled: true, name: '', provider: 'ollama', url: '', apiKey: '', model: '', share: false }])
  const move = (i: number) => { const l = [...c.backups]; [l[i - 1], l[i]] = [l[i]!, l[i - 1]!]; c.backups = l; found = {} }
  function pick(b: AiBackup, kind: string) { b.provider = kind; b.url = ''; b.model = kind === 'anthropic' ? 'claude-haiku-5-5' : kind === 'managed' ? (models[0]?.id ?? '') : '' }
  async function look(b: AiBackup, i: number) { note = ''; try { const list = (await api<{ models: string[] }>(`/ollama${query({ url: b.url })}`)).models; found = { ...found, [i]: list }; if (!b.model && list[0]) b.model = list[0] } catch (e) { note = message(e) } }
  const role = { main: 'Main', share: 'Shares the work', backup: 'Backup' }
</script>
<section class="stack" aria-labelledby="backups">
  <h3 id="backups">Backup AI</h3>
  <p class="dim small intro">When the main AI doesn't answer, the next one here takes over right away, and hands back when the main one returns. Without one, built-in rules read the calls.</p>
  {#each c.backups as b, i (i)}
    <div class="box stack">
      <div class="row"><Toggle label={b.name || `Backup ${i + 1}`} bind:checked={b.enabled} /><span class="grow"></span>{#if i > 0}<button type="button" class="btn sm" onclick={() => move(i)}>Try earlier</button>{/if}<button type="button" class="btn icon quiet" aria-label="Remove {b.name || `backup ${i + 1}`}" onclick={() => { c.backups = c.backups.filter((_, n) => n !== i); found = {} }}><Icon name="trash" size={18} /></button></div>
      <Field label="Name"><input class="input" placeholder="Laptop" bind:value={b.name} /></Field>
      <Field label="What it is"><select class="input" value={b.provider} onchange={(e) => pick(b, e.currentTarget.value)}>{#each kinds as [v, n] (v)}<option value={v}>{n}</option>{/each}{#if b.provider === 'managed' && c.provider === 'managed'}<option value="managed">On this computer</option>{/if}</select></Field>
      {#if b.provider === 'managed'}
        {#if c.provider === 'managed'}<p class="notice warn small">The main AI already runs on this computer, so this one is skipped.</p>{/if}
        <Field label="Model" hint="Downloads the first time it's needed. Press Test to do that now."><select class="input" bind:value={b.model}>{#each models as m (m.id)}<option value={m.id}>{m.name} ({bytes(m.sizeBytes)})</option>{/each}</select></Field>
      {:else}
        {#if b.provider !== 'anthropic'}<Field label="Address"><input class="input" type="url" placeholder={b.provider === 'ollama' ? 'http://192.168.1.20:11434' : 'https://api.openai.com/v1'} bind:value={b.url} /></Field>{/if}
        {#if b.provider === 'ollama' && b.url}<div><button type="button" class="btn sm" onclick={() => look(b, i)}>Look for models</button></div>{/if}
        {#if b.provider !== 'ollama'}<Field label="API key" hint="Kept on this computer and never shown again."><input class="input" type="password" autocomplete="off" bind:value={b.apiKey} /></Field>{/if}
        <Field label="Model"><input class="input" list="backup-{i}" bind:value={b.model} /><datalist id="backup-{i}">{#each found[i] ?? [] as m (m)}<option value={m}></option>{/each}</datalist></Field>
      {/if}
      <Field label="When it works" hint={['openai', 'anthropic'].includes(b.provider) ? 'An online service gets the text of your calls and usually charges for it.' : undefined}><select class="input" value={b.share ? 'share' : 'backup'} onchange={(e) => (b.share = e.currentTarget.value === 'share')}><option value="backup">Only when the main AI is off</option><option value="share">All the time, sharing the work</option></select></Field>
      {#if b.model || b.provider === 'openai'}<Test what="ai" body={() => ({ ...$state.snapshot(c), provider: 'backup', backups: [$state.snapshot(b)] })} />{/if}
    </div>
  {/each}
  {#if note}<p class="notice warn" role="alert">{note}</p>{/if}
  <div><button type="button" class="btn sm" onclick={add}><Icon name="plus" size={15} />Add a backup AI</button></div>
  {#if who.length > 1}<table><thead><tr><th>AI</th><th>Answers</th><th>Each takes</th></tr></thead><tbody>
    {#each who as w, i (i)}<tr><td>{w.name}<span class="small dim">{role[w.role]}</span>{#if w.trouble}<span class="small bad">Not answering: {w.trouble}</span>{/if}</td><td class="num">{w.done}</td><td class="num">{w.done ? `${(w.avgMs / 1000).toFixed(1)} s` : 'none yet'}</td></tr>{/each}</tbody></table>{/if}
</section>
<style>.intro { max-width: 600px; } .box { padding: 14px; background: var(--panel); border: 1px solid var(--line); max-width: 600px; } table { max-width: 600px; border-collapse: collapse; } th, td { text-align: left; padding: 7px 14px 7px 0; border-bottom: 1px solid var(--line); font-weight: 400; vertical-align: top; } th { color: var(--ink-2); font-size: 0.875rem; } td span { display: block; } .bad { color: var(--bad); }</style>
