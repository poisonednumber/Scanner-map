import { api, put } from './api'
const PIECE = 16 << 20
/** A file name the server takes: "County model (1).bin" becomes "County-model-1.bin". */
export const fileName = (name: string) => `${name.replace(/\.bin$/i, '').replace(/[^\w.-]+/g, '-').replace(/^[-._]+|[-._]+$/g, '').slice(0, 90) || 'model'}.bin`
/** Sends a model in pieces, because some tunnels refuse large files. Returns the model's id. */
export async function sendModel(file: File, tell: (part: number) => void): Promise<string> {
  let id: string | null = null
  for (let at = 0; at < file.size; at += PIECE) {
    const r = await put<{ id: string | null }>(`/engines/own/${encodeURIComponent(fileName(file.name))}?at=${at}&total=${file.size}`, file.slice(at, at + PIECE))
    id = r.id
    tell(Math.min(1, (at + PIECE) / file.size))
  }
  if (!id) throw new Error('The file is empty.')
  return id
}
export const useModel = (id: string, accel = 'auto') => api('/engines/install', { body: { kind: 'speech', model: id, accel } })
/** "38% of words wrong before, 29% now" */
export const gain = (before: number | null | undefined, after: number | null | undefined) =>
  before == null || after == null ? '' : `${(before * 100).toFixed(1)}% of words wrong before, ${(after * 100).toFixed(1)}% now`
