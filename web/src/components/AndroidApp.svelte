<script lang="ts">
  import Icon from './Icon.svelte'
  import { connectLink, isAndroid, release, type Release } from '../lib/phoneapp'
  // Where people get the Android app. The file is on GitHub; nothing is shown while the latest release has none.
  let app = $state.raw<Release | null>(null)
  void release().then((r) => (app = r))
  const here = isAndroid()
  /** Whoever followed a link to this part gets to see it, though it comes in after the page. */
  const reach = (el: HTMLElement) => { if (location.hash === '#app') el.scrollIntoView() }
</script>
{#if app}
  <section class="stack" id="app" {@attach reach}><h2>Android app</h2>
    <p class="star"><Icon name="locate" size={22} /><span><strong>It tells you when something happens near you.</strong> Drive around with your phone in your pocket, and it alerts you when crews are called to somewhere close, or when you come up on something already going on. Where you are never leaves your phone.</span></p>
    <ul><li>Alerts with the app closed, without a Google account</li><li>Listening with the screen off, with pause and skip on the lock screen</li><li>Keeps itself up to date</li></ul>
    <div class="row wrap"><a class="btn primary" href={app.url} rel="noreferrer"><Icon name="download" size={18} />Download for Android</a>{#if here}<a class="btn" href={connectLink(location.origin)}>Open in the app</a>{/if}<span class="small dim">From GitHub, {(app.size / 1e6).toFixed(1)} MB, Android 10 or newer</span></div>
    <ol class="small"><li>{here ? 'Tap Download, then open the file.' : 'Open this page on your Android phone, tap Download, then open the file.'}</li><li>Android says it doesn't come from the Play Store. Tap Settings, allow it for your browser, and go back.</li><li>Tap Install, then come back here and tap "Open in the app".</li></ol>
  </section>
{/if}
<style>
  .star { display: flex; gap: 12px; margin: 0; padding: 12px 14px; border-left: 5px solid var(--live); background: var(--panel); max-width: 620px; } .star strong { display: block; font-weight: 600; }
  ul, ol { margin: 0; padding-left: 22px; display: grid; gap: 5px; }
</style>
