<script lang="ts">
  import { message, post } from '../lib/api'
  import { live } from '../lib/live.svelte'
  let username = $state(''), password = $state(''), error = $state(''), busy = $state(false)
  async function go(e: SubmitEvent) {
    e.preventDefault(); busy = true; error = ''
    try { await post('/login', { username, password }); location.assign(location.pathname === '/login' ? '/' : location.href) } catch (x) { error = message(x); busy = false }
  }
</script>
<div class="wrap">
  <form class="stack" onsubmit={go}>
    <h1>{live.site?.name || 'Scanner Map'}</h1>
    <label class="stack"><span>Name</span><input class="input" autocomplete="username" autocapitalize="none" required bind:value={username} /></label>
    <label class="stack"><span>Password</span><input class="input" type="password" autocomplete="current-password" required bind:value={password} /></label>
    {#if error}<p class="notice bad" role="alert">{error}</p>{/if}
    <button class="btn primary" disabled={busy}>{busy ? 'Signing in…' : 'Sign in'}</button>
    {#if live.session?.access === 'open'}<a href="/">Back to the map</a>{:else}<p class="small dim">Forgot it? Run <span class="mono">scanner-map reset-password</span> on the computer Scanner Map runs on.</p>{/if}
  </form>
</div>
<style>.wrap { height: 100%; display: grid; place-items: center; padding: 16px; } form { width: min(360px, 100%); gap: 16px; } label { gap: 5px; }</style>
