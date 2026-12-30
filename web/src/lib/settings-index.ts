// Every setting by the words on its label, so the search box finds the field itself and not just its page.
// A test reads the pages and fails when a label is missing here.
export const settingLabels: Record<string, string[]> = {
  area: ['Time zone', 'Starting zoom'],
  sources: ['Shortest call, in seconds', 'Same call heard twice, within seconds', "Delete files once they're read", 'Folder on this computer'],
  speech: ['Transcribers on this computer', 'When it helps', 'Behind means a call waits longer than', 'What it runs', 'Language', 'Hint with local street and unit names', 'More words to expect', 'Corrections', 'Listen for pager tones'],
  training: ['Learn from fixed transcripts', 'Who can fix transcripts', 'Fix button under calls on Discord', 'Start from', 'How long to learn'],
  ai: ['Pause AI', 'Talkgroups in the hourly summary', 'Context length', 'What it is', 'When it works'],
  places: ['LocationIQ key', 'Google key', 'Refresh street data every, in days'],
  incidents: ['Open incidents from radio traffic', 'Keep track of units', 'Write what happened on each incident', 'Close incidents that sound finished', 'Incidents listed twice'],
  checkup: ['Time to check', 'Calls', 'Closed incidents', 'Unit names', 'Empty calls', 'Run a checkup'],
  alerts: ['Warn admins when something stops working', 'Show my alert places on the map'],
  notify: [],
  discord: ['Use the Discord bot', 'Bot token', 'Server ID', 'One live message per open incident', 'A thread under each incident', 'Post alerts', 'Hourly summary', 'A channel for every talkgroup', 'Which talkgroups get a channel', 'Group those channels by', 'Channel names', 'Service symbol in front of the name', 'Order of channels', 'Groups to keep at the top', 'Put quiet channels aside', 'Nothing posted for', 'Audio of posted calls', 'Add a small map picture', 'Posted calls', 'Time and length for each talker', 'Signal quality', 'Ask AI button under posted calls', 'Summary', 'Most things in the summary', 'Answer commands', 'Play live audio in a voice channel', 'No pings at night'],
  access: ['Name shown at the top', 'Look for new visitors', 'Who can look?', 'Address for links in alerts', 'Port', 'Own map style'],
  streams: [],
  users: ['Current password', 'New password'],
  storage: ['Keep audio for, in days', 'Keep the audio of incidents longer', 'Most space for audio, in GB', 'Keep calls and transcripts for, in days', 'Keep audio in', 'Audio folder', 'Keep recordings as', 'Quality', 'Compress audio older than, in days', 'Also write transcripts to plain files', 'Daily backups to keep', 'Backup folder', 'Leave starred calls alone'],
  updates: ['Look for updates every day', 'Install them by itself', 'Which versions'],
}
/** Labels that only show inside something the person first adds, opens or switches on. Their page is found by its own words. */
export const nestedLabels = new Set([
  'How far back', 'Or a link to one', 'Address the trainer uses', 'Your own', 'At what time', 'Make sure corrections without asking',
  'API key', 'API token', 'Access token', 'Address', 'Folder', 'Its web address', 'RdioScanner URL', 'SDRTrunk', 'Server', 'System name', 'The same, to copy', 'Trunk Recorder Pro', 'Try it first', 'URL', 'Model', 'Name', 'Password', 'They', 'New key', 'Send a test',
  'Any of these words is said', 'Close to a place', 'How serious', 'Only when an emergency button is pressed', 'Only with a pager tone', 'Play a sound on open pages', 'Quiet time between alerts, in minutes', 'Talkgroup', 'Units',
  'And always these', 'Post to this channel', 'Feed name', 'Channel', 'Channel ID', 'Post', 'Only when these words are said', 'Least serious to post', 'Stream name', 'Stream address',
  'For this service', 'Keep their audio for, in days', 'Server address', 'Region', 'Bucket', 'Folder in the bucket', 'Access key', 'Secret key', 'Test these places', 'Quality', 'Archive folder', 'Kind of file', 'Which calls', 'From', 'Until', 'Only these talkgroups', 'Only this service', 'Only this kind of call',
])
export interface Hit { page: string; label: string }
/** Fields whose label has every word typed. */
export function findSettings(q: string): Hit[] {
  const words = q.toLowerCase().split(/\s+/).filter(Boolean)
  if (!words.length || q.trim().length < 2) return []
  return Object.entries(settingLabels).flatMap(([page, labels]) => labels.filter((l) => words.every((w) => l.toLowerCase().includes(w))).map((label) => ({ page, label }))).slice(0, 12)
}
