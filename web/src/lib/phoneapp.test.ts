import { expect, test } from 'vitest'
import { connectLink, isAndroid, onGithub } from './phoneapp'

test('finds the app among the files of a release', () => {
  const url = 'https://github.com/x/y/releases/download/v1/ScannerMap-Android.apk', app = { name: 'ScannerMap-Android.apk', size: 5, browser_download_url: url }
  expect(onGithub({ assets: [{ name: 'install.sh', size: 1, browser_download_url: 'https://github.com/x' }, app] })).toEqual({ url, size: 5 })
  expect(onGithub({ assets: [] })).toBeNull()
  expect(onGithub({ assets: [{ ...app, browser_download_url: 'javascript:alert(1)' }] })).toBeNull()
  expect(onGithub(null)).toBeNull()
})
test('the link carries the whole address', () => {
  expect(connectLink('http://10.0.0.5:3000')).toBe('scannermap://connect?url=http%3A%2F%2F10.0.0.5%3A3000')
})
test('tells an Android phone from the rest', () => {
  expect(isAndroid('Mozilla/5.0 (Linux; Android 16; Pixel 9)')).toBe(true)
  expect(isAndroid('Mozilla/5.0 (iPhone; CPU iPhone OS 19_0)')).toBe(false)
})
