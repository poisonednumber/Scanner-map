// Names, icons and colours for every coded value. Icons are 24x24 stroke paths, drawn both as SVG and on map pins.
import type { GeoMethod, IncidentStatus, Priority, Role, Service, UnitStatus } from './types'

export const services: Record<Service, { name: string; colour: string; icon: string }> = {
  police: { name: 'Police', colour: 'var(--police)', icon: 'M12 3l8 3v6c0 4.500-3.200 7.700-8 9-4.800-1.300-8-4.500-8-9V6z' },
  fire: { name: 'Fire', colour: 'var(--fire)', icon: 'M12 3c1 4 6 5.500 6 11a6 6 0 0 1-12 0c0-2.500 1.500-4 2.500-5 .3 1.500 1 2.300 2 2.500C10 8 10.500 5 12 3z' },
  ems: { name: 'EMS', colour: 'var(--ems)', icon: 'M9.500 4h5v5.500H20v5h-5.500V20h-5v-5.500H4v-5h5.500z' },
  public_works: { name: 'Public works', colour: 'var(--works)', icon: 'M9 4h6l3 15H6zM7.800 10h8.400M6.900 14.500h10.200M4 19.500h16' },
  other: { name: 'Other', colour: 'var(--other)', icon: 'M12 13a1.500 1.500 0 1 0 0-3 1.500 1.500 0 0 0 0 3zM8 15.500a5.500 5.500 0 0 1 0-8M16 7.500a5.500 5.500 0 0 1 0 8M12 13v7' },
}
export const serviceList = Object.keys(services) as Service[]

export const priorities: Record<Priority, { short: string; name: string; hint: string }> = {
  p1: { short: 'P1', name: 'Life threat', hint: 'Immediate threat to life' },
  p2: { short: 'P2', name: 'Serious', hint: 'Serious or urgent' },
  p3: { short: 'P3', name: 'Minor', hint: 'Minor, needs a response' },
  p4: { short: 'P4', name: 'Routine', hint: 'Routine service' },
}
export const priorityList = Object.keys(priorities) as Priority[]

export const categories: Record<string, { name: string; icon: string }> = {
  fire: { name: 'Fire', icon: services.fire.icon },
  medical: { name: 'Medical', icon: services.ems.icon },
  crash: { name: 'Crash', icon: 'M4 15v-3l2-5h8l3 5h3v3h-2M4 15h1M9 15h5M7 17a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM16 17a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM18 3l-1 3M22 5l-3 2' },
  violence: { name: 'Violence', icon: 'M6 11V8a1.500 1.500 0 0 1 3 0M9 10V6.500a1.500 1.500 0 0 1 3 0V10M12 10V7a1.500 1.500 0 0 1 3 0v3M15 10V8.500a1.500 1.500 0 0 1 3 0V14a6 6 0 0 1-6 6 6 6 0 0 1-6-6v-3h6' },
  weapon: { name: 'Weapon', icon: 'M12 7a5 5 0 1 0 0 10 5 5 0 0 0 0-10zM12 3v5M12 16v5M3 12h5M16 12h5' },
  theft: { name: 'Theft', icon: 'M7 11V8a5 5 0 0 1 9.500-2M5 11h14v9H5zM12 14.500v2.500' },
  disturbance: { name: 'Disturbance', icon: 'M4 10v4h3l5 4V6L7 10zM15.500 9a4 4 0 0 1 0 6M18 6.500a8 8 0 0 1 0 11' },
  suspicious: { name: 'Suspicious', icon: 'M2.500 12S6 6 12 6s9.500 6 9.500 6-3.500 6-9.500 6-9.500-6-9.500-6zM12 14.500a2.500 2.500 0 1 0 0-5 2.500 2.500 0 0 0 0 5z' },
  traffic: { name: 'Traffic', icon: 'M8.500 3h7v18h-7zM12 8.500a1.300 1.300 0 1 0 0-2.600 1.300 1.300 0 0 0 0 2.600zM12 13.300a1.300 1.300 0 1 0 0-2.600 1.300 1.300 0 0 0 0 2.600zM12 18.100a1.300 1.300 0 1 0 0-2.600 1.300 1.300 0 0 0 0 2.600z' },
  alarm: { name: 'Alarm', icon: 'M6 16V11a6 6 0 0 1 12 0v5l1.500 2h-15zM10 21h4M12 5V3' },
  rescue: { name: 'Rescue', icon: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 8.500a3.500 3.500 0 1 0 0 7 3.500 3.500 0 0 0 0-7zM5.700 5.700l3.800 3.800M14.500 14.500l3.800 3.800M18.300 5.700l-3.800 3.800M9.500 14.500l-3.800 3.800' },
  hazmat: { name: 'Hazmat', icon: 'M12 2.500l9.500 9.500-9.500 9.500L2.500 12zM12 7.500v5.500M12 16v.5' },
  pursuit: { name: 'Pursuit', icon: 'M4 6l6 6-6 6M12 6l6 6-6 6' },
  missing: { name: 'Missing person', icon: 'M10 11a4 4 0 1 0 0-8 4 4 0 0 0 0 8zM3 20c0-4 3-6 7-6 1 0 2 .1 2.800.4M16 14.500a2.200 2.200 0 1 1 2.800 2.100c-.6.300-.8.700-.8 1.400M18 21v.3' },
  welfare: { name: 'Welfare check', icon: 'M12 20S4 15 4 9.300A4.300 4.300 0 0 1 12 7a4.300 4.300 0 0 1 8 2.300C20 15 12 20 12 20z' },
  animal: { name: 'Animal', icon: 'M12 12c-3 0-5 2.500-5 5 0 2 1.500 3 5 3s5-1 5-3c0-2.500-2-5-5-5zM5.500 12a1.500 2 0 1 0 0-4 1.500 2 0 0 0 0 4zM18.500 12a1.500 2 0 1 0 0-4 1.500 2 0 0 0 0 4zM9.500 8a1.500 2 0 1 0 0-4 1.500 2 0 0 0 0 4zM14.500 8a1.500 2 0 1 0 0-4 1.500 2 0 0 0 0 4z' },
  utility: { name: 'Utility', icon: 'M13 2.500L5 14h6l-1 7.500L19 10h-6z' },
  other: { name: 'Other', icon: services.other.icon },
}
export const category = (key: string | null | undefined) => categories[key ?? 'other'] ?? categories.other!

export const incidentStatuses: Record<IncidentStatus, string> = {
  pending: 'Pending', dispatched: 'Dispatched', en_route: 'En route', on_scene: 'On scene', under_control: 'Under control', closed: 'Closed',
}
/** For a unit that was sent long enough ago and never said more. */
export const LIKELY = 'Likely on scene'
export const LIKELY_WHY = 'A guess: sent more than 10 minutes ago. Most crews report arriving with a button, not by voice.'
export const unitStatuses: Record<UnitStatus, string> = {
  unknown: 'Unknown', available: 'Available', dispatched: 'Dispatched', en_route: 'En route', on_scene: 'On scene',
  transporting: 'Transporting', at_hospital: 'At hospital', out_of_service: 'Out of service',
}
/** Filled steps out of four: how far along a unit is. Shape carries it, not colour. */
export const unitStep: Record<UnitStatus, number> = { unknown: 0, available: 0, dispatched: 1, en_route: 2, on_scene: 3, transporting: 4, at_hospital: 4, out_of_service: 0 }
export const roles: Record<Role, string> = { dispatch: 'Dispatch', tactical: 'Tactical', talkaround: 'Talkaround', hospital: 'Hospital', other: 'Other' }
export const geoMethods: Record<GeoMethod, string> = {
  gps: 'GPS from the radio', manual: 'Placed by hand', address_point: 'Exact address', address_range: 'House number along the street', intersection: 'Where two streets meet',
  place: 'Named place', online: 'Online lookup', block: 'Block of the street', street: 'Somewhere on the street', area: 'General area',
}
export const locSources: Record<string, string> = { gps: 'GPS', scene: 'reported on scene', spoken: 'said where it was', hospital: 'at a hospital', station: 'at its station' }
export const kinds: Record<string, string> = { sdrtrunk: 'SDRTrunk', trunk_recorder: 'Trunk Recorder', trunk_recorder_pro: 'Trunk Recorder Pro', rdio_scanner: 'Rdio Scanner', folder: 'Folder', demo: 'Demo', other: 'Other' }
export const toneKinds: Record<string, string> = { two_tone: 'Two-tone page', long: 'Long tone', pulsed: 'Pulsed tone', hi_low: 'Hi-low alert', dtmf: 'Touch-tones' }
export const channelKinds: Record<string, { name: string; url: string; token?: string; target?: string }> = {
  discord_webhook: { name: 'Discord webhook', url: 'Webhook address' },
  ntfy: { name: 'ntfy', url: 'Topic address, like https://ntfy.sh/my-topic', token: 'Access token (optional)' },
  pushover: { name: 'Pushover', url: '', token: 'Application token', target: 'User key' },
  telegram: { name: 'Telegram', url: '', token: 'Bot token', target: 'Chat ID' },
  slack: { name: 'Slack webhook', url: 'Webhook address' },
  webhook: { name: 'Any web address', url: 'Address to send JSON to', token: 'Bearer token (optional)' },
}
