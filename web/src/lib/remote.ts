import { encode } from 'uqr'

export type Way = 'off' | 'cloudflare' | 'quick' | 'tailscale'
export interface RemoteState {
  status: { way: Way; state: 'off' | 'working' | 'action' | 'running' | 'error'; detail: string; url: string | null; link: string | null }
  public: boolean; hasToken: boolean; port: number; home: string | null; publicUrl: string; signIn: boolean
}
export const ways: { id: Exclude<Way, 'off'>; name: string; tag: string; about: string }[] = [
  { id: 'cloudflare', name: 'Cloudflare Tunnel', tag: 'Recommended', about: 'Your own address that always stays the same, like scanner.example.com. Free, but you need a domain name at Cloudflare. About ten minutes, once.' },
  { id: 'quick', name: 'Quick link', tag: 'Easiest', about: 'One click, no account and no domain. The address changes every time Scanner Map starts, so it is best for trying it out or for one evening.' },
  { id: 'tailscale', name: 'Tailscale', tag: 'Most private', about: 'An address that stays the same without a domain. Only for your own devices, or for everybody if you like. Needs a free Tailscale account.' },
]
/** A QR code as one SVG path, a unit square for each dark dot, with the white edge that cameras need. */
export function qr(text: string): { size: number; path: string } {
  const code = encode(text, { border: 3 })
  return { size: code.size, path: code.data.flatMap((row, y) => row.map((dark, x) => (dark ? `M${x} ${y}h1v1h-1z` : ''))).join('') }
}
