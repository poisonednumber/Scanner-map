import { api } from './api'
import { close, stillClosed, type ClosedList } from './dismissed'
import { live } from './live.svelte'
import { save, saved } from './ui.svelte'

export interface Problem { key: string; level: 'error' | 'warn' | 'info'; text: string; fix: string; link: string; since: number }

/** Something newer is out. Good to know, but nothing is wrong. */
export const isNews = (p: Problem) => p.key.startsWith('update-')

/** What isn't working, for the people who can fix it. One that was closed stays away, see dismissed.ts. */
class Problems {
  all = $state.raw<Problem[]>([])
  /** Discord channels that wait for a yes or no before they move, see DiscordMove.svelte. */
  channelsToMove = $state<number | null>(null)
  closed = $state.raw<ClosedList>(saved('problems-closed', {}))
  shown = $derived(this.all.filter((p) => !this.closed[p.key]))

  async load() {
    if (!live.admin) { this.all = []; this.channelsToMove = null; return }
    try {
      const r = await api<{ problems: Problem[]; channelsToMove: number | null }>('/problems')
      this.all = r.problems; this.channelsToMove = r.channelsToMove
      // Another tab, or the wall screen, may have closed some.
      this.keep(stillClosed(saved('problems-closed', {}), this.all, Date.now()))
    } catch { /* the page already says when the connection is lost */ }
  }
  hide(list: Problem[], never = false) { this.keep(close(this.closed, list, Date.now(), never)) }
  showAgain(key: string) { this.keep(Object.fromEntries(Object.entries(this.closed).filter(([k]) => k !== key))) }
  private keep(closed: ClosedList) { this.closed = closed; save('problems-closed', closed) }

  start() {
    void this.load()
    live.on('status_changed', () => void this.load())
    setInterval(() => { if (!document.hidden) void this.load() }, 60_000)
    document.addEventListener('visibilitychange', () => { if (!document.hidden) void this.load() })
  }
}
export const problems = new Problems()
