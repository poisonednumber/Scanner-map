export class ApiError extends Error {
  constructor(message: string, readonly status: number) { super(message) }
}
const setupCodeKey = 'sm-setup-code'
export const setSetupCode = (code: string) => sessionStorage.setItem(setupCodeKey, code.trim())
// The page Scanner Map opens by itself brings the code along.
const broughtCode = /^#setup=(\w{8,})$/.exec(globalThis.location?.hash ?? '')?.[1]
if (broughtCode) {
  setSetupCode(broughtCode)
  history.replaceState(history.state, '', location.pathname + location.search)
}

/** Every request goes through here: one place for the anti-forgery header and readable errors. */
export async function api<T>(path: string, init: { method?: string; body?: unknown; signal?: AbortSignal } = {}): Promise<T> {
  const headers: Record<string, string> = {}
  const method = init.method ?? (init.body === undefined ? 'GET' : 'POST')
  if (method !== 'GET') headers['x-scanner-map'] = '1'
  const code = sessionStorage.getItem(setupCodeKey)
  if (code) headers['x-setup-code'] = code
  let body: BodyInit | undefined
  if (init.body instanceof FormData || init.body instanceof Blob) body = init.body
  else if (init.body !== undefined) { headers['content-type'] = 'application/json'; body = JSON.stringify(init.body) }
  let res: Response
  try {
    res = await fetch(`/api${path}`, { method, headers, body, signal: init.signal, credentials: 'same-origin' })
  } catch (e) {
    if (e instanceof DOMException && e.name === 'AbortError') throw e
    throw new ApiError("Can't reach Scanner Map. Check that it's running and that you're on the same network.", 0)
  }
  const text = await res.text()
  let data: unknown = null
  try { data = text ? JSON.parse(text) : null } catch { /* a proxy's own error page */ }
  if (!res.ok) {
    const said = (data as { error?: unknown } | null)?.error
    if (res.status === 401) window.dispatchEvent(new Event('sm-signed-out'))
    throw new ApiError(typeof said === 'string' ? said : `Scanner Map answered with an error (${res.status}). Try again in a moment.`, res.status)
  }
  return data as T
}
export const post = <T>(path: string, body: unknown = {}) => api<T>(path, { method: 'POST', body })
export const patch = <T>(path: string, body: unknown) => api<T>(path, { method: 'PATCH', body })
export const put = <T>(path: string, body: unknown) => api<T>(path, { method: 'PUT', body })
export const del = <T>(path: string) => api<T>(path, { method: 'DELETE' })
/** A file as it is, however large, with how much of it has gone out. */
export function sendFile(path: string, file: File, tell: (part: number) => void): Promise<void> {
  return new Promise((done, fail) => {
    const r = new XMLHttpRequest()
    r.open('POST', `/api${path}`)
    r.setRequestHeader('x-scanner-map', '1')
    r.setRequestHeader('content-type', 'application/octet-stream')
    const code = sessionStorage.getItem(setupCodeKey)
    if (code) r.setRequestHeader('x-setup-code', code)
    r.upload.onprogress = (e) => tell(e.total ? e.loaded / e.total : 0)
    r.onerror = () => fail(new ApiError('The file could not be sent. Check the connection, or put it on the computer that runs Scanner Map and give its path below.', 0))
    r.onload = () => {
      if (r.status < 300) return done()
      let said = ''
      try { said = String((JSON.parse(r.responseText) as { error?: unknown }).error ?? '') } catch { /* a proxy's own error page */ }
      fail(new ApiError(said || (r.status === 413 ? 'The file is too large to send this way. Put it on the computer that runs Scanner Map and give its path below.' : `Scanner Map answered with an error (${r.status}).`), r.status))
    }
    r.send(file)
  })
}
export const message = (e: unknown) => (e instanceof Error ? e.message : 'Something went wrong.')

export function query(params: Record<string, string | number | boolean | null | undefined | string[]>): string {
  const q = new URLSearchParams()
  for (const [k, v] of Object.entries(params)) {
    if (Array.isArray(v)) v.forEach((x) => q.append(k, x))
    else if (v !== undefined && v !== null && v !== '' && v !== false) q.set(k, v === true ? '1' : String(v))
  }
  const s = q.toString()
  return s ? `?${s}` : ''
}
