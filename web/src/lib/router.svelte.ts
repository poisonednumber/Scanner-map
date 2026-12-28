// Path routes with the filters kept in the query string, so any view can be linked.
class Router {
  path = $state(location.pathname)
  search = $state.raw(new URLSearchParams(location.search))
  constructor() {
    addEventListener('popstate', () => this.sync())
    document.addEventListener('click', (e) => {
      if (e.defaultPrevented || e.button || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return
      const a = (e.target as Element).closest?.('a')
      if (!a || a.target || a.hasAttribute('download') || a.origin !== location.origin || a.pathname.startsWith('/api')) return
      if (a.hash && a.pathname === location.pathname) return
      e.preventDefault()
      this.go(a.pathname + a.search + a.hash)
    })
  }
  private sync() { this.path = location.pathname; this.search = new URLSearchParams(location.search) }
  go(to: string, replace = false) {
    if (to === location.pathname + location.search) return
    history[replace ? 'replaceState' : 'pushState'](null, '', to)
    this.sync()
  }
  /** Changes some of the query, dropping empty values. */
  set(params: Record<string, string | number | null | undefined>, replace = true) {
    const q = new URLSearchParams(this.search)
    for (const [k, v] of Object.entries(params)) {
      if (v === null || v === undefined || v === '') q.delete(k)
      else q.set(k, String(v))
    }
    const s = q.toString()
    this.go(this.path + (s ? `?${s}` : ''), replace)
  }
  num(key: string): number | null {
    const v = Number(this.search.get(key))
    return Number.isFinite(v) && v > 0 ? v : null
  }
}
export const router = new Router()
