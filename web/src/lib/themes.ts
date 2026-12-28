export interface Theme { id: string; name: string; about: string; bar: string }
/** Every look in themes.css. `bar` colours the phone's own status bar. */
export const themes: Theme[] = [
  { id: 'dark', name: 'Night desk', about: 'Charcoal with one amber display', bar: '#1f2529' },
  { id: 'light', name: 'County atlas', about: 'A printed road map by day', bar: '#f8f9f5' },
  { id: 'oled', name: 'True black', about: 'Black pixels stay off, saves battery on phones', bar: '#000000' },
  { id: 'red', name: 'Night vision', about: 'Red light only, for a dark car or yard', bar: '#0a0000' },
  { id: 'amber', name: 'Amber terminal', about: 'A dispatch screen from 1983', bar: '#120c02' },
  { id: 'win95', name: 'Windows 95', about: 'Grey plastic and navy title bars', bar: '#c0c0c0' },
  { id: 'sign', name: 'Highway sign', about: 'White on interstate green', bar: '#005638' },
  { id: 'paper', name: 'Morning paper', about: 'Ink on newsprint, serif headlines', bar: '#f3ecdc' },
  { id: 'blueprint', name: 'Blueprint', about: 'Line work on drafting blue', bar: '#0f3a73' },
  { id: 'contrast', name: 'High contrast', about: 'Black, white and yellow with thick edges', bar: '#000000' },
]
export const known = (id: string | null | undefined): id is string => !!id && themes.some((t) => t.id === id)
/** What "Auto" means on this device right now. */
export const automatic = (light: boolean, moreContrast: boolean) => (moreContrast ? 'contrast' : light ? 'light' : 'dark')
const LIGHT = ['light', 'win95', 'paper']
export const isLight = (id: string) => LIGHT.includes(id)
