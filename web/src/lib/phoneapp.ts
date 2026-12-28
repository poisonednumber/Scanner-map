// The Android app shows this very site, and lends it what a web page can't do. See android/.
export interface AppState { near: boolean; alerts: boolean; miles: boolean }
export interface PhoneApp extends EventTarget { version: string; state: AppState; open: (page: string) => void }
export interface Release { url: string; size: number }

/** Set only inside the app. */
export const phoneApp = (): PhoneApp | null => (globalThis as { scannerMapApp?: PhoneApp }).scannerMapApp ?? null
export const isAndroid = (agent = navigator.userAgent) => /Android/.test(agent)

const LATEST = 'https://api.github.com/repos/poisonednumber/Scanner-map/releases/latest'
/** The app among the files of a GitHub release. */
export function onGithub(v: unknown): Release | null {
  const list = (v as { assets?: { name?: unknown; size?: unknown; browser_download_url?: unknown }[] } | null)?.assets
  const a = Array.isArray(list) ? list.find((x) => x.name === 'ScannerMap-Android.apk') : null
  return typeof a?.size === 'number' && typeof a.browser_download_url === 'string' && a.browser_download_url.startsWith('https://github.com/') ? { url: a.browser_download_url, size: a.size } : null
}
/** Null when the latest release has no app, or GitHub can't be reached. */
export async function release(): Promise<Release | null> {
  try {
    const r = await fetch(LATEST, { referrerPolicy: 'no-referrer' })
    return r.ok ? onGithub(await r.json()) : null
  } catch { return null }
}
/** Opens the installed app on this very site, so nobody has to type an address on a phone. */
export const connectLink = (origin: string) => `scannermap://connect?url=${encodeURIComponent(origin)}`
