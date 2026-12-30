// People talking on made-up channels, for the pages that show who is on the air and play it.
import type { IncomingMessage } from 'node:http'
import type { Duplex } from 'node:stream'
import { WebSocketServer, type WebSocket } from 'ws'
import type { OnAirCall, OnAirNow } from '../src/lib/types'
import * as w from './world'

const SAID_MS = 40, RATE = 8000
let calls: OnAirCall[] = [], n = 0
const ends = new Map<string, number>()
const speakers = ['Engine 716', 'Medic 719', null, 'Dispatch', '4 Adam 12']
export const now = (): OnAirNow => ({ calls, live: [1] })

const wss = new WebSocketServer({ noServer: true })
interface Ear { ws: WebSocket; wish: { hold: { tgid?: number } | null; avoid: { tgid: number }[]; services: string[]; skip?: string } | null; key: string }
const ears = new Set<Ear>()
export function listen(req: IncomingMessage, socket: Duplex, head: Buffer) {
  wss.handleUpgrade(req, socket, head, (ws) => {
    const ear: Ear = { ws, wish: null, key: '' }
    ears.add(ear)
    ws.on('message', (m) => { ear.wish = JSON.parse(String(m)) as Ear['wish']; ear.key = '' })
    ws.on('close', () => ears.delete(ear))
  })
}

const takes = (e: Ear, c: OnAirCall) => !!e.wish && e.wish.skip !== c.key && (e.wish.hold ? e.wish.hold.tgid === undefined || e.wish.hold.tgid === c.tgid : !e.wish.avoid.some((a) => a.tgid === c.tgid) && (!e.wish.services.length || e.wish.services.includes(c.service)))
let at = 0
function speak() {
  const samples = new Int16Array((RATE * SAID_MS) / 1000)
  for (let i = 0; i < samples.length; i++, at++) samples[i] = 3500 * Math.max(0, Math.sin((at / RATE) * 14)) * Math.sin((at / RATE) * 6.283 * 180)
  for (const e of ears) {
    const c = calls.find((x) => x.key === e.key) ?? calls.find((x) => takes(e, x))
    if (!c) { if (e.key) { e.key = ''; e.ws.send('{"type":"quiet"}') } continue }
    if (c.key !== e.key) { e.key = c.key; e.ws.send(JSON.stringify({ type: 'call', key: c.key, systemId: c.systemId, tgid: c.tgid, call: c })) }
    e.ws.send(Buffer.from(samples.buffer))
  }
}

export function start(tell: (now: OnAirNow) => void) {
  setInterval(speak, SAID_MS)
  setInterval(() => {
    const t = Date.now(), before = calls.length
    calls = calls.filter((c) => (ends.get(c.key) ?? 0) > t)
    let changed = calls.length !== before
    const free = w.talkgroups.filter((g) => !calls.some((c) => c.tgid === g.tgid))
    if (calls.length < 3 && free.length && Math.random() < 0.7) {
      const g = free[n * 7 % free.length]!, key = `m${++n}`
      calls = [...calls, { key, systemId: 1, systemName: 'Montgomery County', tgid: g.tgid, label: g.label, service: g.service, startedAt: t, freqHz: 773_800_000, site: null, emergency: false, radioId: 7000 + n, speaker: speakers[n % speakers.length]! }]
      ends.set(key, t + 5000 + Math.random() * 9000)
      changed = true
    }
    if (changed) tell(now())
  }, 1000)
}
