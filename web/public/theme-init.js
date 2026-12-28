// Runs before first paint so the page never flashes the wrong look. The ids match src/lib/themes.ts (a test checks).
(function () {
  var root = document.documentElement, ids = ['dark', 'light', 'oled', 'red', 'amber', 'win95', 'sign', 'paper', 'blueprint', 'contrast'], own = null, site = null, look = {}
  try {
    own = localStorage.getItem('sm-theme'); site = localStorage.getItem('sm-theme-site'); look = JSON.parse(localStorage.getItem('sm-look') || '{}') || {}
  } catch (_) { /* storage is blocked */ }
  var is = function (q) { return matchMedia(q).matches }, pick = own || site || 'auto'
  if (ids.indexOf(pick) < 0) pick = is('(prefers-contrast: more)') ? 'contrast' : is('(prefers-color-scheme: light)') ? 'light' : 'dark'
  root.dataset.theme = pick
  if (look.size) root.dataset.size = look.size
  if (look.density) root.dataset.density = look.density
})()
