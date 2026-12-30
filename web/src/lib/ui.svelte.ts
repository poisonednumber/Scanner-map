import { message } from './api'
import { fit } from './fit'
import { automatic, isLight, known, themes } from './themes'

export interface Toast { id: number; text: string; tone: 'good' | 'bad' | 'alert'; href?: string; undo?: () => void }
interface InstallPrompt extends Event { prompt: () => Promise<unknown> }
export type Size = 's' | 'm' | 'l' | 'xl'
export type Density = 'cosy' | 'compact'

export function saved<T>(key: string, fallback: T): T {
  try { const v = localStorage.getItem(`sm-${key}`); return v === null ? fallback : (JSON.parse(v) as T) } catch { return fallback }
}
export function save(key: string, value: unknown) {
  try { localStorage.setItem(`sm-${key}`, JSON.stringify(value)) } catch { /* private browsing */ }
}
// The theme is stored bare, not as JSON, because theme-init.js reads it before anything else runs.
const stored = (key: string) => { try { return localStorage.getItem(key) } catch { return null } }
const media = (q: string) => typeof matchMedia === 'function' && matchMedia(q).matches

class Ui {
  toasts = $state<Toast[]>([])
  /** What this person chose here, or null to follow the site. */
  choice = $state<string | null>(stored('sm-theme'))
  private siteTheme = $state<string>(stored('sm-theme-site') ?? 'auto')
  private light = $state(media('(prefers-color-scheme: light)'))
  private strong = $state(media('(prefers-contrast: more)'))
  theme = $derived.by(() => { const want = this.choice ?? this.siteTheme; return known(want) ? want : automatic(this.light, this.strong) })
  scheme = $derived<'light' | 'dark'>(isLight(this.theme) ? 'light' : 'dark')
  look = $state<{ size: Size; density: Density }>(saved('look', { size: 'm', density: 'cosy' }))
  command = $state(false)
  help = $state(false)
  /** Set while an update or restart is expected, so losing the connection isn't reported as a fault. */
  restarting = $state(false)
  /** The browser's own "install" question, when it offers one. */
  install = $state.raw<InstallPrompt | null>(null)
  private next = 1

  async runInstall() { const p = this.install; this.install = null; await p?.prompt() }

  constructor() {
    if (typeof matchMedia !== 'function') return
    matchMedia('(prefers-color-scheme: light)').addEventListener('change', (e) => { this.light = e.matches; this.paint() })
    matchMedia('(prefers-contrast: more)').addEventListener('change', (e) => { this.strong = e.matches; this.paint() })
    addEventListener('beforeinstallprompt', (e) => { e.preventDefault(); this.install = e as InstallPrompt })
    this.paint()
  }

  toast(text: string, tone: Toast['tone'] = 'good', extra: Partial<Toast> = {}) {
    const id = this.next++
    this.toasts = [...this.toasts.slice(-3), { id, text, tone, ...extra }]
    setTimeout(() => this.dismiss(id), extra.undo ? 12_000 : tone === 'good' ? 4000 : 9000)
  }
  dismiss(id: number) { this.toasts = this.toasts.filter((t) => t.id !== id) }

  setTheme(id: string | null) {
    this.choice = id
    try { if (id) localStorage.setItem('sm-theme', id); else localStorage.removeItem('sm-theme') } catch { /* private browsing */ }
    this.paint()
  }
  /** The look an admin picked for people who haven't chosen one. */
  setSiteTheme(id: string) {
    this.siteTheme = id || 'auto'
    try { localStorage.setItem('sm-theme-site', this.siteTheme) } catch { /* private browsing */ }
    this.paint()
  }
  setLook(change: Partial<{ size: Size; density: Density }>) { this.look = { ...this.look, ...change }; save('look', this.look); this.paint() }

  private paint() {
    const root = document.documentElement
    root.dataset.theme = this.theme
    root.dataset.size = this.look.size
    fit(this.look.size === 's')
    root.dataset.density = this.look.density
    root.dataset.scheme = this.scheme
    document.querySelector('meta[name=theme-color]')?.setAttribute('content', themes.find((t) => t.id === this.theme)!.bar)
  }

  /** Runs a change and says how it went. Returns undefined when it failed. */
  async attempt<T>(fn: () => Promise<T>, done?: string): Promise<T | undefined> {
    try {
      const r = await fn()
      if (done) this.toast(done)
      return r
    } catch (e) { this.toast(message(e), 'bad'); return undefined }
  }
}
export const ui = new Ui()
