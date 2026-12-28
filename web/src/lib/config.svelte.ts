import { api, message, put } from './api'
import type { Config } from './types'

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b)

/** Puts only the sections edited here on top of the newest settings, so an engine installed meanwhile isn't undone. */
export function merged(latest: Config, base: Config, draft: Config): Config {
  const keys = (Object.keys(draft) as (keyof Config)[]).filter((k) => !same(draft[k], base[k]))
  return { ...latest, ...Object.fromEntries(keys.map((k) => [k, draft[k]])) }
}

class Settings {
  draft = $state<Config | null>(null)
  private base = $state.raw<Config | null>(null)
  error = $state('')
  saving = $state(false)
  dirty = $derived(!!this.draft && !!this.base && !same($state.snapshot(this.draft), this.base))

  async load() {
    try {
      const c = await api<Config>('/config')
      this.base = c
      this.draft = structuredClone(c)
      this.error = ''
    } catch (e) { this.error = message(e) }
  }
  /** After something changed on the server: take it over unless there are edits to lose. */
  async sync() { if (!this.dirty && !this.saving) await this.load() }
  reset() { if (this.base) this.draft = structuredClone(this.base) }
  async save() {
    if (!this.draft || !this.base) return
    this.saving = true
    try {
      const next = merged(await api<Config>('/config'), this.base, $state.snapshot(this.draft) as Config)
      await put('/config', next)
      await this.load()
    } finally { this.saving = false }
  }
  /** One change, saved straight away. */
  async change(fn: (c: Config) => void) {
    if (!this.draft) await this.load()
    if (!this.draft) throw new Error(this.error)
    fn(this.draft)
    await this.save()
  }
}
export const settings = new Settings()
