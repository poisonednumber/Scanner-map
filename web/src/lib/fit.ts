import { isApple } from './device'

/** On a phone "Small" makes the whole page smaller, buttons and gaps too, as the browser's own page zoom does. */
export const SMALL = 0.75

interface Screen { agent: string; touch: boolean; screenWidth: number; screenHeight: number; pageWidth: number; pageHeight: number }

/** A phone whose browser isn't zoomed out already: twice would be too small to read. */
export function shrinks(s: Screen): boolean {
  const side = Math.min(s.screenWidth, s.screenHeight)
  const zoomed = Math.min(s.pageWidth, s.pageHeight) > side * 1.1 || Math.max(s.pageWidth, s.pageHeight) > Math.max(s.screenWidth, s.screenHeight) * 1.1
  // The Android app before 1.2 makes the page wider without making it smaller, so the side would fall off.
  return !/ScannerMapApp\/1\.[01](?!\d)/.test(s.agent) && s.touch && side > 0 && side < 600 && !zoomed
}

/** An iPhone zooms in on a small text box when it's tapped, and stays there, unless a most is given. It lets people pinch all the same. */
export function viewport(scale: number, apple: boolean): string {
  return `width=device-width, initial-scale=${scale}, minimum-scale=${scale}${apple ? `, maximum-scale=${scale}` : ''}, viewport-fit=cover`
}

/** As the browser first showed it, before anything here changed that. */
const before = typeof matchMedia !== 'function' ? null : { agent: navigator.userAgent, touch: matchMedia('(pointer: coarse)').matches, screenWidth: screen.width, screenHeight: screen.height, pageWidth: innerWidth, pageHeight: innerHeight }
let now = false

/** `data-fit` says the page itself is smaller, so its text needn't be as well. */
export function fit(small: boolean) {
  const meta = document.querySelector('meta[name=viewport]'), root = document.documentElement
  if (!meta || !before || small === now || !shrinks(before)) return
  now = small
  meta.setAttribute('content', viewport(small ? SMALL : 1, isApple()))
  if (!small) { delete root.dataset.fit; return }
  root.dataset.fit = ''
}
