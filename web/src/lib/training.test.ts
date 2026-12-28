import { expect, test, vi } from 'vitest'
import { fileName, gain, sendModel } from './training'
test('file names become ones the server takes', () => {
  expect(fileName('County model (1).bin')).toBe('County-model-1.bin')
  expect(fileName('ggml-large-v3-q5_0.bin')).toBe('ggml-large-v3-q5_0.bin')
  expect(fileName('../../x.BIN')).toBe('x.bin')
  expect(fileName('ü.bin')).toBe('model.bin')
})
test('a model goes out in pieces that cover all of it', async () => {
  const sent: [string, number][] = []
  vi.stubGlobal('sessionStorage', { getItem: () => null })
  vi.stubGlobal('fetch', async (url: string, init: { body: Blob }) => { sent.push([url, init.body.size]); return new Response(JSON.stringify({ id: sent.length === 3 ? 'own/a.bin' : null })) })
  const size = (32 << 20) + 5
  expect(await sendModel(new File([new Uint8Array(size)], 'a.bin'), () => {})).toBe('own/a.bin')
  expect(sent.map((s) => s[1])).toEqual([16 << 20, 16 << 20, 5])
  expect(sent[2]![0]).toContain(`at=${32 << 20}&total=${size}`)
  vi.unstubAllGlobals()
})
test('better or worse is told in words wrong', () => {
  expect(gain(0.384, 0.29)).toBe('38.4% of words wrong before, 29.0% now')
  expect(gain(null, 0.2)).toBe('')
})
