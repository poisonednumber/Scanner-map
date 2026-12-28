import { del, message, post } from './api'
import { installed, isApple } from './device'
import { live } from './live.svelte'
import type { Priority } from './types'
import { save, saved } from './ui.svelte'


/** Why alerts can't be switched on here, in the order a person can fix it. */
export type Blocker = 'insecure' | 'install' | 'unsupported' | 'server' | 'denied' | null
export function blocker(e: { secure: boolean; apple: boolean; installed: boolean; push: boolean; key: boolean; permission: string }): Blocker {
  if (!e.secure) return 'insecure'
  if (e.apple && !e.installed) return 'install'
  if (!e.push) return 'unsupported'
  if (!e.key) return 'server'
  return e.permission === 'denied' ? 'denied' : null
}
export function keyBytes(key: string): Uint8Array<ArrayBuffer> {
  const raw = atob(key.replace(/-/g, '+').replace(/_/g, '/').padEnd(Math.ceil(key.length / 4) * 4, '='))
  return Uint8Array.from(raw, (c) => c.charCodeAt(0))
}
const deviceName = () => (/iPhone/.test(navigator.userAgent) ? 'iPhone' : isApple() ? 'iPad' : /Android/.test(navigator.userAgent) ? 'Android phone' : /Mac/.test(navigator.userAgent) ? 'Mac' : /Windows/.test(navigator.userAgent) ? 'Windows PC' : 'Browser')

export interface Want { maxPriority: Priority | ''; rules: boolean; muted: number[] }
interface Saved extends Want { id: number }
class Push {
  device = $state.raw<Saved | null>(saved<Saved | null>('push', null))
  busy = $state(false)
  error = $state('')
  permission = $state(typeof Notification === 'undefined' ? 'default' : Notification.permission)
  get blocked(): Blocker {
    return blocker({ secure: isSecureContext, apple: isApple(), installed: installed(), push: 'serviceWorker' in navigator && 'PushManager' in window, key: !!live.site?.pushKey, permission: this.permission })
  }
  private async run(fn: () => Promise<void>) { this.busy = true; this.error = ''; try { await fn() } catch (e) { this.error = message(e) } this.busy = false }
  private keep(d: Saved | null) { this.device = d; save('push', d) }

  /** Has to be called straight from a press: phones refuse the question otherwise. */
  on(want: Want) {
    return this.run(async () => {
      this.permission = await Notification.requestPermission()
      if (this.permission !== 'granted') throw new Error('Notifications were not allowed.')
      const reg = await Promise.race([navigator.serviceWorker.ready, new Promise<never>((_, no) => setTimeout(() => no(new Error("This browser didn't start the background helper. Reload the page and try again.")), 8000))])
      const key = keyBytes(live.site!.pushKey!)
      const old = await reg.pushManager.getSubscription()
      const same = old?.options.applicationServerKey && new Uint8Array(old.options.applicationServerKey).join() === key.join()
      if (old && !same) await old.unsubscribe()
      const sub = old && same ? old : await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: key })
      const { endpoint, keys } = sub.toJSON() as { endpoint: string; keys: { p256dh: string; auth: string } }
      const { id } = await post<{ id: number }>('/push', { endpoint, keys, name: deviceName(), ...want })
      this.keep({ id, ...want })
    })
  }
  off() {
    return this.run(async () => {
      const reg = await navigator.serviceWorker.getRegistration()
      await (await reg?.pushManager.getSubscription())?.unsubscribe()
      const id = this.device?.id
      this.keep(null)
      if (id) await del(`/push/${id}`)
    })
  }
  /** The server's own words about how it went. */
  answer = $state('')
  test() {
    return this.run(async () => {
      this.answer = ''
      const r = await post<{ ok: boolean; message: string }>(`/push/${this.device!.id}/test`, {})
      if (r.ok) this.answer = r.message; else throw new Error(r.message)
    })
  }
}
export const push = new Push()
