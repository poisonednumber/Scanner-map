<script lang="ts">
  import { onDestroy, onMount } from 'svelte'
  import { api, message, post, sendFile } from '../lib/api'
  import { bytes, dateTime } from '../lib/format'
  import { holds } from '../lib/backup'
  import type { BackupFile, Session } from '../lib/types'
  // During the first setup nobody is signed in, so progress is asked for instead of waited for.
  let { first = false }: { first?: boolean } = $props()
  interface Progress { running: boolean; label: string; fraction: number; error: string | null }
  let found = $state.raw<BackupFile[]>([]), path = $state(''), error = $state(''), progress = $state.raw<Progress | null>(null), sending = $state<number | null>(null), looking = $state(true)
  let gone = false
  const busy = $derived(sending !== null || !!progress?.running)
  const part = $derived(sending ?? progress?.fraction ?? 0)
  onDestroy(() => (gone = true))
  onMount(() => { api<{ found: BackupFile[]; progress: Progress }>('/restore').then((r) => { found = r.found; if (r.progress.running) { progress = r.progress; void follow() } }).catch((e) => (error = message(e))).finally(() => (looking = false)) })
  const sure = () => first || confirm('Put this backup in place of what is here now? What the backup holds replaces the same things here. The files from before are kept beside it. Scanner Map restarts.')
  async function follow() {
    let away = 0
    while (!gone) {
      await new Promise((r) => setTimeout(r, 900))
      try {
        const p = (await api<{ progress: Progress }>('/restore?progress=true')).progress
        if (p.error) { error = p.error; progress = null; return }
        if (p.running) { progress = p; continue }
      } catch { away++ }
      // Restarted: everybody is signed out, so the question above isn't answered any more.
      try { const s = await api<Session>('/session'); if (!s.user) { location.assign(s.needsAdmin ? '/setup' : '/login'); return } } catch { /* still starting */ }
      progress = { running: true, label: away > 40 ? "It doesn't come back. Look at the window where Scanner Map runs" : 'Restarting', fraction: 1, error: null }
    }
  }
  async function fromHere(at: string) {
    if (!sure()) return
    error = ''; progress = { running: true, label: 'Starting', fraction: 0, error: null }
    try { await post('/restore', { path: at }); void follow() } catch (e) { error = message(e); progress = null }
  }
  async function send(file: File | undefined) {
    if (!file || !sure()) return
    error = ''; sending = 0
    try { await sendFile('/restore/upload', file, (part) => (sending = part)); sending = null; void follow() } catch (e) { error = message(e); sending = null }
  }
</script>
<div class="stack">
  {#if busy}
    <div role="status"><p class="row"><span class="grow">{sending !== null ? 'Sending the file' : progress?.label}</span><span class="num">{Math.round(part * 100)}%</span></p><progress max="1" value={part} aria-label="Restoring"></progress></div>
    <p class="small dim">Leave this page open. It goes on by itself, and you sign in with the name and password from the old computer.</p>
  {:else}
    {#each found as f (f.path)}<div class="row lying"><span class="grow path"><strong>{f.name || 'Scanner Map'}, {dateTime(f.at)}</strong><br /><span class="small dim">{holds(f)}. {bytes(f.bytes)}<br /><span class="mono">{f.path}</span></span></span><button class="btn sm" onclick={() => fromHere(f.path)}>Use this one</button></div>
    {:else}{#if looking}<p class="dim small">Looking for backups on this computer…</p>{/if}{/each}
    <div class="row wrap"><label class="btn primary pick">Choose a backup file<input type="file" accept=".zip,.db" onchange={(e) => { void send(e.currentTarget.files?.[0]); e.currentTarget.value = '' }} /></label><span class="small dim">A .zip from Settings, Storage and backups. Older .db backups work too.</span></div>
    <details><summary>It's a large file on the computer that runs Scanner Map</summary><form class="row" onsubmit={(e) => { e.preventDefault(); void fromHere(path) }}><input class="input mono" aria-label="Whole path of the file" placeholder="E:\scanner-map-to-move.zip" bind:value={path} /><button class="btn" disabled={!path.trim()}>Use it</button></form></details>
  {/if}
  {#if error}<p class="notice bad" role="alert">{error}</p>{/if}
</div>
<style>.stack { max-width: 700px; } progress { width: 100%; height: 8px; accent-color: var(--ink); } .lying { padding: 10px 0; border-bottom: 1px solid var(--line); gap: 12px; } .path { min-width: 0; overflow-wrap: anywhere; } .pick { position: relative; } .pick input { position: absolute; inset: 0; opacity: 0; width: 100%; cursor: pointer; } .pick:focus-within { outline: 3px solid var(--focus); outline-offset: 2px; } form { margin-top: 8px; } form .input { flex: 1; }</style>
