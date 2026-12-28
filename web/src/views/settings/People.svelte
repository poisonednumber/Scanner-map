<script lang="ts">
  import { onMount } from 'svelte'
  import Copy from '../../components/Copy.svelte'
  import Field from '../../components/Field.svelte'
  import Icon from '../../components/Icon.svelte'
  import State from '../../components/State.svelte'
  import { api, del, message, patch, post } from '../../lib/api'
  import { ago } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import type { ApiKey, SignIn, User } from '../../lib/types'
  import { ui } from '../../lib/ui.svelte'
  import { kinds } from '../../lib/vocab'
  let { part }: { part: 'users' | 'keys' } = $props()
  let users = $state.raw<User[] | null>(null), keys = $state.raw<ApiKey[] | null>(null), error = $state('')
  let name = $state(''), password = $state(''), role = $state<User['role']>('viewer'), key = $state('')
  let signIns = $state.raw<SignIn[] | null>(null), current = $state(''), next = $state('')
  const load = async () => { try { if (part === 'users') { users = (await api<{ users: User[] }>('/users')).users; signIns = (await api<{ sessions: SignIn[] }>('/sessions')).sessions } else keys = (await api<{ keys: ApiKey[] }>('/keys')).keys; error = '' } catch (e) { error = message(e) } }
  onMount(load)
  const act = async (fn: () => Promise<unknown>, done: string) => { const r = await ui.attempt(fn, done); void load(); return r !== undefined }
  /** "Chrome on Windows" says more than the browser's own long name. */
  function agent(ua: string): string {
    const app = /Edg\//.test(ua) ? 'Edge' : /Firefox\//.test(ua) ? 'Firefox' : /Chrome\//.test(ua) ? 'Chrome' : /Safari\//.test(ua) ? 'Safari' : ''
    const os = /iPhone/.test(ua) ? 'iPhone' : /iPad/.test(ua) ? 'iPad' : /Android/.test(ua) ? 'Android' : /Windows/.test(ua) ? 'Windows' : /Mac OS/.test(ua) ? 'Mac' : /Linux/.test(ua) ? 'Linux' : ''
    return app && os ? `${app} on ${os}` : app || os || 'Unknown device'
  }
  const addUser = async (e: SubmitEvent) => { e.preventDefault(); if (await act(() => post('/users', { username: name, password, role }), 'Account added')) name = password = '' }
  const addKey = async (e: SubmitEvent) => { e.preventDefault(); const r = await ui.attempt(() => post<{ key: string }>('/keys', { name })); if (r) { key = r.key; name = ''; void load() } }
  const change = async (e: SubmitEvent) => { e.preventDefault(); if ((await ui.attempt(() => post('/password', { current, next }), 'Password changed')) !== undefined) current = next = '' }
</script>
<div class="stack">
  {#if error}<State {error} retry={load} />{/if}
  {#if part === 'users'}
    {#if users}<ul>{#each users as u (u.id)}<li><div class="grow"><strong>{u.username}</strong><p class="small dim">{u.lastLoginAt ? `Signed in ${ago(u.lastLoginAt, live.now)}` : 'Never signed in'}</p></div><select class="input" aria-label="Role of {u.username}" value={u.role} onchange={(e) => act(() => patch(`/users/${u.id}`, { role: e.currentTarget.value }), 'Saved')}><option value="viewer">Can look</option><option value="admin">Can change things</option></select><button class="btn icon quiet" aria-label="Delete {u.username}" disabled={u.id === live.session?.user?.id} onclick={() => { if (confirm(`Delete the account "${u.username}"?`)) void act(() => del(`/users/${u.id}`), 'Account deleted') }}><Icon name="trash" size={18} /></button></li>{/each}</ul>{/if}
    <h3>Add someone</h3><form class="stack" onsubmit={addUser}><Field label="Name"><input class="input" autocomplete="off" required bind:value={name} /></Field><Field label="Password" hint="At least 8 characters."><input class="input" type="password" autocomplete="new-password" minlength="8" required bind:value={password} /></Field><Field label="They"><select class="input" bind:value={role}><option value="viewer">Can look</option><option value="admin">Can change things</option></select></Field><div><button class="btn primary">Add account</button></div></form>
    {#if signIns}<h3>Signed in now</h3><ul>{#each signIns as s (s.id)}<li><div class="grow"><strong>{s.username}</strong>, {agent(s.userAgent)}<p class="small dim">{s.current ? 'This device' : `Last here ${ago(s.lastSeenAt, live.now)}`}. Signed in {ago(s.createdAt, live.now)}.</p></div>{#if !s.current}<button class="btn sm" onclick={() => act(() => del(`/sessions/${encodeURIComponent(s.id)}`), 'Signed out there')}>Sign out</button>{/if}</li>{/each}</ul>{/if}
    <h3>Change your password</h3><form class="stack" onsubmit={change}><Field label="Current password"><input class="input" type="password" autocomplete="current-password" required bind:value={current} /></Field><Field label="New password"><input class="input" type="password" autocomplete="new-password" minlength="8" required bind:value={next} /></Field><div><button class="btn">Change password</button></div></form>
  {:else}
    <p class="dim">Each recorder that sends calls uses a key. Give each its own, so you can switch one off alone.</p>
    {#if keys}<ul>{#each keys as k (k.id)}<li><div class="grow"><strong>{k.name}</strong> <span class="mono dim">…{k.hint}</span><p class="small dim">{k.lastUsedAt ? `Used ${ago(k.lastUsedAt, live.now)}${k.lastKind ? ` by ${kinds[k.lastKind] ?? k.lastKind}` : ''}` : 'Not used yet'}</p></div><button class="btn sm" onclick={() => act(() => patch(`/keys/${k.id}`, { enabled: !k.enabled }), k.enabled ? 'Key switched off' : 'Key switched on')}>{k.enabled ? 'Switch off' : 'Switch on'}</button><button class="btn icon quiet" aria-label="Delete {k.name}" onclick={() => { if (confirm(`Delete the key "${k.name}"? Its recorder can no longer send calls.`)) void act(() => del(`/keys/${k.id}`), 'Key deleted') }}><Icon name="trash" size={18} /></button></li>{:else}<li class="dim">No keys yet.</li>{/each}</ul>{/if}
    {#if key}<p class="notice good">Copy it now. It isn't shown again.</p><Copy label="New key" value={key} />{/if}
    <form class="row wrap" onsubmit={addKey}><input class="input nm" aria-label="Name for the key" placeholder="What will use it?" required bind:value={name} /><button class="btn primary">Make a key</button></form>{/if}
</div>
<style>ul { list-style: none; margin: 0; padding: 0; } li { display: flex; gap: 10px; align-items: center; padding: 10px 0; border-bottom: 1px solid var(--line); } li select { width: auto; } .nm { width: auto; flex: 1; max-width: 340px; }</style>
