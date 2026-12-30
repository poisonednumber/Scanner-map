<script lang="ts">
  import Icon from '../components/Icon.svelte'
  import ServiceMark from '../components/ServiceMark.svelte'
  import Speaker from '../components/Speaker.svelte'
  import { headline, words } from '../lib/call'
  import { ago, clock, timer } from '../lib/format'
  import { live } from '../lib/live.svelte'
  import { player } from '../lib/player.svelte'
  import type { Call } from '../lib/types'
  import { serviceList, services } from '../lib/vocab'
  import OnAir from '../components/OnAir.svelte'
  import Said from '../components/Said.svelte'
  import { channelOf } from '../lib/listen'
  import { radio } from '../lib/radio.svelte'
  const c = $derived(player.current)
  /** Heard as it is spoken; a finished call somebody plays comes first. */
  const r = $derived(player.on && !player.current && !player.resting ? radio.call : null)
  /** What the keys work on. */
  const ch = $derived(c ? { systemId: c.systemId, tgid: c.tgid, label: c.tgLabel } : r ? channelOf(r) : null)
  const system = $derived(c?.systemName ?? r?.systemName ?? '')
  const canLive = $derived(live.onAir.live.length > 0)
  const broadcast = (url: string) => { try { return /(^|\.)broadcastify\.com$/.test(new URL(url, location.origin).hostname) && !/\.(mp3|m3u8|aac)$/.test(url) } catch { return false } }
  const streams = $derived(live.site?.streams ?? [])
  let tab = $state<'recent' | 'history'>('recent')
  const held = $derived(ch && player.hold && player.hold.tgid === ch.tgid && player.hold.systemId === ch.systemId)
  const holdTg = () => player.setHold(held ? null : ch)
  const holdSys = () => player.setHold(player.hold && player.hold.tgid === undefined ? null : { systemId: ch!.systemId, label: system })
  const recent = $derived(tab === 'history' ? player.history : live.recent.filter((r) => r.hasAudio).slice(0, 12))
</script>
<div class="page">
  <h1 class="sr">Listen</h1>
  <div class="radio">
    <section class={['face', { lit: !!c || player.on || !!player.stream }]} aria-live="off">
      {#if c}
        <p class="line"><ServiceMark service={c.service} /><span class="ellipsis">{c.systemName}</span><span class="num">{clock(c.startedAt)}</span></p>
        <h2 class="ellipsis">{c.tgLabel}</h2>
        <p class="line"><span class="ellipsis">{#if player.who}<Speaker who={player.who} />{:else}{c.tgName}{/if}</span><span class="num mono">{timer(player.position)} / {timer(player.length)}</span></p>
        <div class="text">{#if headline(c)}<strong>{headline(c)}</strong>{/if}<p>{#if player.problem}{player.problem}{:else}<Said text={words(c)} />{/if}</p>{#if c.placement}<p class="line at"><Icon name="pin" size={16} />{c.placement.label}</p>{/if}</div>
      {:else if r}
        <p class="line"><ServiceMark service={r.service} /><span class="ellipsis">{r.systemName}</span><span class="live"><i></i>Live</span></p>
        <h2 class="ellipsis">{r.label}</h2>
        <p class="line"><span class="ellipsis">{r.speaker ?? (r.radioId ? `Radio ${r.radioId}` : '')}</span><span class="num mono">{timer(Math.max(0, live.now - r.startedAt))}</span></p>
        <div class="text"><p>You hear this as it is spoken. Its words come when the call is finished.</p></div>
      {:else if player.stream}<p class="line"><span>Live stream</span></p><h2 class="ellipsis">{player.stream.name}</h2><p>{player.problem || (player.playing ? 'Playing' : 'Connecting…')}</p><div class="text"></div>
      {:else}<p class="line"><span>{live.site?.name}</span></p><h2>{player.resting ? 'Paused' : player.on ? 'Scanning' : 'Off'}</h2><p>{player.resting ? 'Press play to carry on' : player.on ? radio.state === 'ready' && canLive ? 'Live. Nobody is talking right now' : 'Waiting for the next call' : 'Press Listen to start'}</p><div class="text"></div>{/if}
      <p class="line foot"><span>{player.hold ? `Hold: ${player.hold.label}` : player.avoid.length ? `Avoiding ${player.avoid.length}` : ''}</span><span>{player.queue.length ? `${player.queue.length} waiting` : ''}</span></p>
    </section>
    <div class="keys">
      <button class={['btn main', { primary: !player.on }]} aria-pressed={player.on} onclick={() => player.setLive(!player.on)}><Icon name="listen" />{player.on ? 'Listening' : 'Listen'}</button>
      <button class="btn" disabled={!c && !player.history.length} aria-label="Previous or start again" onclick={() => player.previous()}><Icon name="prev" /></button>
      <button class="btn" disabled={!c && !r && !player.stream && !player.resting} aria-label={r || player.playing ? 'Pause' : 'Play'} onclick={() => player.toggle()}><Icon name={r || player.playing ? 'pause' : 'play'} /></button>
      <button class="btn" disabled={!c && !r} aria-label="Skip" onclick={() => player.next()}><Icon name="next" /></button>
      <button class="btn" disabled={!ch && !player.hold} aria-pressed={!!held} onclick={() => (ch ? holdTg() : player.setHold(null))}><Icon name="hold" />Hold channel</button>
      <button class="btn" disabled={!ch && !player.hold} aria-pressed={!!player.hold && player.hold.tgid === undefined} onclick={() => (ch ? holdSys() : player.setHold(null))}>Hold system</button>
      <button class="btn" disabled={!ch} onclick={() => player.setAvoid(ch!, true)}><Icon name="avoid" />Avoid</button>
      <button class="btn" disabled={!ch} aria-pressed={!!ch && player.isFav(ch)} onclick={() => player.setFav(ch!, !player.isFav(ch!))}><Icon name="star" />Favourite</button>
      <button class="btn" disabled={!player.favs.length} aria-pressed={player.onlyFavs} onclick={() => player.setOnlyFavs(!player.onlyFavs)}>Favourites only</button>
    </div>
    {#if canLive}<div class="stack how"><div class="row" role="group" aria-label="What to hear">
        <button class="btn grow" aria-pressed={player.how === 'live'} onclick={() => player.setHow('live')}>Live</button>
        <button class="btn grow" aria-pressed={player.how === 'calls'} onclick={() => player.setHow('calls')}>Finished calls</button></div>
      <p class="small dim">{player.how === 'calls' ? 'Each call plays once it is over, one after the other, so none is missed.' : player.on && radio.state === 'down' ? "Live sound isn't coming through right now, so finished calls play instead." : 'Straight from the recorder as people speak. If two talk at once you hear one. Finished calls take over when live sound stops.'}</p></div>{/if}
    <div class="row knobs">{#if player.canVolume}<Icon name="volume" /><input class="grow" type="range" min="0" max="1" step="0.05" value={player.volume} aria-label="Volume" oninput={(e) => player.setVolume(Number(e.currentTarget.value))} />{:else}<span class="grow small dim">Use the phone's own volume buttons.</span>{/if}<label class="row small">Speed<select class="input" value={player.rate} onchange={(e) => player.setRate(Number(e.currentTarget.value))}>{#each [1, 1.25, 1.5, 2] as r (r)}<option value={r}>{r}x</option>{/each}</select></label></div>
    <label class="row"><input type="checkbox" checked={player.skipPauses} onchange={(e) => player.setSkipPauses(e.currentTarget.checked)} />Skip pauses inside calls</label>
    <fieldset class="row wrap"><legend class="small dim">Services{player.services.length ? '' : ' (all)'}</legend>{#each serviceList as s (s)}{const on = $derived(player.services.includes(s))}<button class="btn sm" aria-pressed={on} onclick={() => player.setServices(on ? player.services.filter((x) => x !== s) : [...player.services, s])}>{services[s].name}</button>{/each}</fieldset>
    {#if player.favs.length}<div class="stack"><h3>Favourites</h3><ul class="favs">{#each player.favs as f (`${f.systemId}:${f.tgid}`)}<li class="row"><a class="grow ellipsis mini" href="/calls?tg={f.systemId}:{f.tgid}">{f.label}</a><button class="btn sm" aria-pressed={player.hold?.tgid === f.tgid && player.hold?.systemId === f.systemId} onclick={() => { player.setHold(f); player.setLive(true) }}>Only this</button><button class="btn sm icon quiet" aria-label="Remove {f.label} from favourites" onclick={() => player.setFav(f, false)}><Icon name="close" size={16} /></button></li>{/each}</ul></div>{/if}
    {#if streams.length}<div class="stack"><h3>Live streams</h3><ul class="favs">{#each streams as s (s.url)}<li class="row"><span class="grow ellipsis">{s.name}</span>{#if broadcast(s.url)}<a class="btn sm" href={s.url} target="_blank" rel="noopener noreferrer">Open on Broadcastify</a>{:else if player.stream?.url === s.url}<button class="btn sm" onclick={() => player.stopStream()}>Stop</button>{:else}<button class="btn sm" onclick={() => player.playStream(s)}><Icon name="play" size={16} />Play</button>{/if}</li>{/each}</ul></div>{/if}
    {#if player.avoid.length}<div class="stack"><h3>Avoided channels</h3><div class="row wrap">{#each player.avoid as a (`${a.systemId}:${a.tgid}`)}<button class="btn sm" title="Hear it again" onclick={() => player.setAvoid(a, false)}>{a.label}<Icon name="close" size={14} /><span class="sr">Stop avoiding</span></button>{/each}</div></div>{/if}
  </div>
  <section class="lists">
    {#snippet rows(list: Call[])}<ul>{#each list as r (r.id)}<li><button class="mini" onclick={() => player.play(r)}><Icon name="play" size={15} /><strong class="ellipsis">{r.tgLabel}</strong><span class="ellipsis dim grow"><Said text={words(r)} /></span><span class="dim small num">{ago(r.startedAt, live.now)}</span></button></li>{/each}</ul>{/snippet}
    {#if canLive}<h2>On the air now</h2><OnAir />{/if}
    {#if player.queue.length}<h2>Up next</h2>{@render rows(player.queue)}{/if}
    <div class="row"><button class="btn sm" aria-pressed={tab === 'recent'} onclick={() => (tab = 'recent')}>Latest calls</button><button class="btn sm" aria-pressed={tab === 'history'} onclick={() => (tab = 'history')}>Just played</button></div>{@render rows(recent)}
    {#if !recent.length}<p class="dim">{tab === 'history' ? 'Nothing has been played yet.' : 'Nothing has come in yet.'}</p>{/if}
  </section>
</div>
<style>
  .page { display: grid; grid-template-columns: minmax(0, 460px) minmax(0, 1fr); gap: 34px; align-content: start; } .radio { display: grid; gap: 14px; align-content: start; }
  .radio { grid-template-columns: minmax(0, 1fr); } .face { display: grid; grid-template-columns: minmax(0, 1fr); gap: 4px; padding: 16px 18px; background: var(--well); border: 1px solid var(--line-strong); border-radius: 6px; color: var(--ink-2); transition: background 0.3s; }
  .face.lit { background: linear-gradient(var(--lcd), var(--lcd-2)); color: var(--lcd-ink); box-shadow: inset 0 4px 10px #0004; } .lit :global(.mark) { color: inherit !important; }
  .face h2 { font-size: clamp(2.125rem, 9vw, 2.875rem); }
  .line { display: flex; gap: 8px; align-items: center; justify-content: space-between; min-height: 21px; } .line > :first-child:not(:only-child) { min-width: 0; } .at { justify-content: start; font-weight: 500; }
  .text { min-height: 128px; max-height: 210px; overflow: auto; padding: 9px 0; border-block: 1px solid var(--lcd-dim); font-size: 1.0312rem; overflow-wrap: anywhere; } .text strong { font: 600 1.3125rem var(--font-sign); }
  .favs { margin: 0; } .favs li { padding: 5px 0; border-bottom: 1px solid var(--line); }
  .live { display: inline-flex; align-items: center; gap: 6px; font-weight: 600; } .live i { width: 10px; height: 10px; border-radius: 50%; background: currentColor; } .how p { margin: 0; }
  .foot { font-size: 0.875rem; font-weight: 600; }
  .keys { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 7px; } .keys .btn { min-height: 52px; } .main { grid-column: 1 / -1; min-height: 58px !important; font-size: 1.125rem; }
  .knobs select { width: auto; } fieldset { border: 0; padding: 0; margin: 0; } legend { padding: 0 0 5px; }
  ul { list-style: none; margin: 8px 0 24px; padding: 0; } section li button { width: 100%; display: flex; gap: 9px; align-items: center; padding: 10px 2px; border: 0; border-bottom: 1px solid var(--line); background: none; text-align: left; } section li button:hover { background: var(--panel); } li strong { flex: 0 1 auto; max-width: 45%; } li .small { flex: none; }
  @media (max-width: 860px) { .page { grid-template-columns: minmax(0, 1fr); gap: 22px; } }
</style>
