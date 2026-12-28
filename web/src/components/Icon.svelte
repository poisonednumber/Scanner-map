<script lang="ts" module>
  const paths = {
    map: 'M9 4L3 6.500v13.500l6-2.500 6 2.500 6-2.500V4l-6 2.500zM9 4v13.500M15 6.500V20', board: 'M4 5h16v4H4zM4 10.500h16v4H4zM4 16h16v3.500H4z',
    units: 'M3 7h11v9H3zM14 10h4l3 3v3h-7M7 18.500a1.800 1.800 0 1 0 0-3.600 1.800 1.800 0 0 0 0 3.600zM17 18.500a1.800 1.800 0 1 0 0-3.600 1.800 1.800 0 0 0 0 3.600z',
    calls: 'M4 12h2l2-6 4 13 3-10 1.500 3H20', listen: 'M4 14v-2a8 8 0 0 1 16 0v2M4 14h3.500v6H5a1 1 0 0 1-1-1zM20 14h-3.500v6H19a1 1 0 0 0 1-1z', insights: 'M5 20V11M12 20V4M19 20v-6',
    settings: 'M4 7h9M17 7h3M4 17h3M11 17h9M15 9.500a2.500 2.500 0 1 0 0-5 2.500 2.500 0 0 0 0 5zM9 19.500a2.500 2.500 0 1 0 0-5 2.500 2.500 0 0 0 0 5z',
    play: 'M7 4.500l12 7.500-12 7.500z', pause: 'M7 5h3.500v14H7zM13.500 5H17v14h-3.500z', next: 'M5 5l9 7-9 7zM17 5v14', prev: 'M19 5l-9 7 9 7zM7 5v14', search: 'M10.500 17a6.500 6.500 0 1 0 0-13 6.500 6.500 0 0 0 0 13zM15.500 15.500L20 20',
    close: 'M6 6l12 12M18 6L6 18', back: 'M14 6l-6 6 6 6', forward: 'M10 6l6 6-6 6', down: 'M6 9.500l6 6 6-6', up: 'M6 14.500l6-6 6 6', star: 'M12 4l2.500 5.200 5.700.700-4.200 3.900 1.100 5.600L12 16.600l-5.100 2.800 1.100-5.600-4.200-3.900 5.700-.7z',
    pin: 'M12 21s-6-6-6-11a6 6 0 0 1 12 0c0 5-6 11-6 11zM12 12a2 2 0 1 0 0-4 2 2 0 0 0 0 4z', filter: 'M4 6h16M7 12h10M10 18h4', heat: 'M12 3c1 4 6 5.500 6 11a6 6 0 0 1-12 0c0-2.500 1.500-4 2.500-5 .3 1.500 1 2.300 2 2.500C10 8 10.500 5 12 3z',
    sun: 'M12 16a4 4 0 1 0 0-8 4 4 0 0 0 0 8zM12 2.500v2.500M12 19v2.500M2.500 12H5M19 12h2.500M5.300 5.300L7 7M17 17l1.700 1.700M18.700 5.300L17 7M7 17l-1.700 1.700', moon: 'M19.500 14.500A8 8 0 0 1 9.500 4.500a8 8 0 1 0 10 10z',
    copy: 'M9 9h11v11H9zM5 15H4V4h11v1', check: 'M5 12.500l4.500 4.500L19 7', download: 'M12 4v11M7.500 11l4.500 4.500 4.500-4.500M5 20h14', trash: 'M5 7h14M9 7V4.500h6V7M7 7l1 13h8l1-13', plus: 'M12 5v14M5 12h14',
    hold: 'M7 11V8a5 5 0 0 1 10 0v3M5 11h14v9H5z', avoid: 'M12 20a8 8 0 1 0 0-16 8 8 0 0 0 0 16zM6.500 6.500l11 11', edit: 'M5 19h3.500L19 8.500 15.500 5 5 15.500z', expand: 'M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5', bell: 'M6 16v-5a6 6 0 0 1 12 0v5l1.500 2h-15zM10 21h4',
    look: 'M12 4a8 8 0 1 0 0 16c1.500 0 2-1 1.500-2.200-.6-1.500.2-2.800 1.800-2.800H18a2 2 0 0 0 2-2c0-5-3.600-9-8-9zM8 12.500h.01M10 8.500h.01M14.500 8.500h.01', share: 'M12 15V4M8 7.500L12 4l4 3.500M7 11H5v9h14v-9h-2', layers: 'M12 4l9 5-9 5-9-5zM3.500 13l8.500 4.700 8.500-4.700', follow: 'M4 12L20 4l-5 16-3.500-6.500z', clock: 'M12 20a8 8 0 1 0 0-16 8 8 0 0 0 0 16zM12 7.500V12l3 2',
    screen: 'M3 5h18v11.500H3zM8.500 20h7M12 16.500V20',
    more: 'M6 12h.01M12 12h.01M18 12h.01', redo: 'M19 8V4M19 8h-4M19 8a8 8 0 1 0 1 6', locate: 'M12 7a5 5 0 1 0 0 10 5 5 0 0 0 0-10zM12 3v4M12 17v4M3 12h4M17 12h4', volume: 'M4 10v4h3l5 4V6L7 10zM15.500 9a4 4 0 0 1 0 6',
  }
  export type IconName = keyof typeof paths
</script>
<script lang="ts">
  let { name, path, size = 20 }: { name?: IconName; path?: string; size?: number } = $props()
</script>
<svg width={size} height={size} viewBox="0 0 24 24" fill={name === 'play' || name === 'pause' ? 'currentColor' : 'none'} stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d={path ?? paths[name!]} /></svg>
<style>svg { flex: none; display: block; }</style>
