<script lang="ts">
  // White with dark blue in every theme, like the real thing.
  let { plate, state = null, title, big = false }: { plate: string; state?: string | null; title?: string; big?: boolean } = $props()
</script>
<span class={['plate', { big }]} {title}><span class="sr">license plate{state ? ` from ${state}` : ''} </span>{#if state}<small aria-hidden="true">{state}</small>{/if}<b>{plate}</b></span>
<style>
  .plate {
    display: inline-flex; flex-direction: column; align-items: center; justify-content: center; vertical-align: middle; margin: 1px 2px; padding: 0.12em 0.5em 0.14em; white-space: nowrap; line-height: 1.05;
    color: #14284f; background: linear-gradient(#fff, #e9edf4); border: 1px solid #14284f; border-radius: 0.3em; box-shadow: inset 0 0 0 1px #fff, 0 1px 2px rgb(0 0 0 / 0.35);
  }
  small { font-size: 0.5em; font-weight: 700; letter-spacing: 0.08em; text-transform: uppercase; color: #a3182b; }
  b { font-size: 0.92em; font-weight: 800; letter-spacing: 0.07em; font-variant-numeric: tabular-nums; }
  .big { font-size: 2.25rem; padding: 0.2em 0.7em 0.24em; border-width: 2px; } .big small { font-size: 0.4em; }
</style>
