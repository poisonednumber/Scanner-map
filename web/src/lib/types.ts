import type { HeardPlate } from './plates'
// Mirrors crates/core/src/model.rs, events.rs, config.rs and docs/API.md.
export type Service = 'police' | 'fire' | 'ems' | 'public_works' | 'other'
export type Priority = 'p1' | 'p2' | 'p3' | 'p4'
export type IncidentStatus = 'pending' | 'dispatched' | 'en_route' | 'on_scene' | 'under_control' | 'closed'
export type UnitStatus = 'unknown' | 'available' | 'dispatched' | 'en_route' | 'on_scene' | 'transporting' | 'at_hospital' | 'out_of_service'
export type Role = 'dispatch' | 'tactical' | 'talkaround' | 'hospital' | 'other'
export type CallStatus = 'received' | 'transcribing' | 'analyzing' | 'done' | 'skipped' | 'failed'
export type GeoMethod = 'gps' | 'manual' | 'address_point' | 'address_range' | 'intersection' | 'place' | 'online' | 'block' | 'street' | 'area'

export interface CallSource { radioId: number; posMs: number; alias: string | null; unit: string | null; lat: number | null; lon: number | null; emergency: boolean }
export interface Segment { startMs: number; endMs: number; text: string; radioId: number | null; confidence: number | null }
export interface Tone { kind: string; freqsHz: number[]; startMs: number; endMs: number; label: string | null }
export interface PlacementAlt { lat: number; lon: number; label: string; confidence: number }
export interface Placement extends PlacementAlt { radiusM: number; method: GeoMethod; provider: string; reasons: string[]; alternatives: PlacementAlt[] }
export interface Call {
  id: number; systemId: number; systemName: string; tgid: number; tgLabel: string; tgName: string; service: Service
  startedAt: number; durationMs: number; freqHz: number | null; emergency: boolean; encrypted: boolean; kind: string; status: CallStatus
  sources: CallSource[]; patches: number[]; transcript: string; segments: Segment[]; tones: Tone[]; keywords: string[]
  incidentType: string | null; category: string | null; priority: Priority | null; summary: string | null
  placement: Placement | null; incidentId: number | null; starred: boolean; hasAudio: boolean
  /** How much of the voice came through whole, 0 to 100, when the recorder says. */
  signal?: number | null
  /** Only on calls opened through a shared link. */
  audioUrl?: string
}
export interface CallDetail extends Call { extraction: unknown; transcriptRaw: string | null; peaks: number[]; audioUrl: string }
export interface IncidentUnit {
  unitId: number; name: string; service: Service; status: UnitStatus
  dispatchedAt: number | null; enRouteAt: number | null; onSceneAt: number | null; transportingAt: number | null; clearedAt: number | null
}
export interface Incident {
  id: number; openedAt: number; updatedAt: number; closedAt: number | null; closeReason: string | null
  incidentType: string; category: string; priority: Priority; status: IncidentStatus; service: Service
  address: string | null; placement: Placement | null; summary: string | null; talkgroups: string[]; callCount: number; units: IncidentUnit[]; pinned: boolean
  /** When the status last changed, and what crews reported along the way, oldest first. */
  statusAt?: number | null; progress?: string[]
  /** The AI wrote the summary; another incident it takes to be the same event. */
  summaryByAi?: boolean; sameAs?: number | null
}
export interface Station { kind: 'fire' | 'police'; name: string; number: string; address: string | null; lat: number; lon: number }
export interface IncidentEvent { id: number; incidentId: number; at: number; kind: string; text: string; callId: number | null }
export interface Unit {
  id: number; key: string; systemId: number; name: string; service: Service; status: UnitStatus; statusAt: number | null
  incidentId: number | null; radioIds: number[]; lat: number | null; lon: number | null; locAt: number | null; locSource: string | null
  destLat: number | null; destLon: number | null; destLabel: string | null; lastHeardAt: number | null
}
export interface TrackPoint { at: number; lat: number; lon: number; source: string; status: UnitStatus; label: string | null; incidentId: number | null; callId: number | null }
export interface Talkgroup {
  systemId: number; tgid: number; label: string; name: string; tag: string; group: string; service: Service; role: Role; area: string
  transcribe: boolean; map: boolean; cad: boolean; muted: boolean; lastCallAt: number | null; calls24h: number
}
export interface System { id: number; key: string; name: string; kind: string; lastCallAt: number | null }
export interface BackupParts { settings: boolean; accounts: boolean; names: boolean; alerts: boolean; calls: boolean; audio: boolean; since: number | null }
export interface BackupInfo { at: number; name: string; computer: string; folder: string; version: string; calls: number; audio: number; parts: BackupParts }
export interface BackupFile extends BackupInfo { path: string; bytes: number }
export interface Moved { settings: boolean; from: BackupInfo; discord: boolean; missing: string[] }
export interface CheckupRun { id: number; startedAt: number; finishedAt: number | null; from: number; to: number; scheduled: boolean; state: string; note: string | null; looked: number; found: number }
export interface CheckupInfo { running: boolean; unavailable: string | null; runs: CheckupRun[]; open: number; applied: number }
export interface CheckupFix {
  id: number; kind: 'type' | 'priority' | 'place' | 'move' | 'merge' | 'unit' | 'empty'; callId: number | null; incidentId: number | null; at: number; title: string
  was: string; becomes: string; reason: string; sure: number; state: 'open' | 'applied' | 'undone' | 'dismissed'; decidedAt: number | null
}
export interface AlertHit { id: number; at: number; ruleId: number; ruleName: string; title: string; body: string; callId: number | null; incidentId: number | null; sound: boolean }
export interface ProgressInfo { job: string; label: string; fraction: number | null; done: boolean; error: string | null }

/** A call somebody is talking on. */
export interface OnAirCall { key: string; systemId: number | null; systemName: string; tgid: number; label: string; service: Service; startedAt: number; freqHz: number | null; site: string | null; emergency: boolean; radioId: number | null; speaker: string | null }
/** `live`: the systems that can be heard as they speak. */
export interface OnAirNow { calls: OnAirCall[]; live: number[] }
export interface RecorderPart { name: string; ok: boolean; detail: string }
export interface RecorderHealth { program: string; version: string; receivers: RecorderPart[]; sites: RecorderPart[]; troubles: { key: string; level: 'info' | 'warn' | 'error'; text: string; fix: string }[] }
export type LiveEvent =
  | { type: 'call_added'; data: Call }
  | { type: 'on_air'; data: OnAirNow }
  | { type: 'call_updated'; data: Call }
  | { type: 'call_removed'; data: { id: number } }
  | { type: 'incident_removed'; data: { id: number } }
  | { type: 'incident_updated'; data: Incident }
  | { type: 'incident_log'; data: IncidentEvent }
  | { type: 'unit_updated'; data: Unit }
  | { type: 'unit_removed'; data: { id: number } }
  | { type: 'alert'; data: AlertHit }
  | { type: 'progress'; data: ProgressInfo }
  | { type: 'status_changed' }
  | { type: 'data_changed' }

export interface County { fips: string; name: string; state: string; bbox: [number, number, number, number] }
export interface Session { moved?: Moved | null;
  user: { id: number; username: string; role: 'admin' | 'viewer' } | null
  access: 'open' | 'login'; setupComplete: boolean; needsAdmin: boolean; setupAllowed: boolean; version: string; demo: boolean
}
export interface Stream { name: string; url: string }
/** The background map kept for when the internet is out, in tiles. */
export interface OfflineStatus { total: number; saved: number; due: number; bytes: number; savedAt: number | null; running: boolean }
export interface Site { name: string; lat: number; lon: number; zoom: number; timezone: string; mapStyleUrl: string; counties: County[]; aiEnabled: boolean; defaultTheme: string; streams: Stream[]; pushKey: string | null; training?: boolean; anyoneFixes?: boolean }
export interface KeepRule { service: string; talkgroups: string[]; audioDays: number }
export interface StorageConfig {
  audioDays: number; callsDays: number; maxAudioGb: number; backups: number; keepIncidentAudio: boolean; keepRules: KeepRule[]; audioFolder: string; backupFolder: string; place: string
  s3: { endpoint: string; region: string; bucket: string; prefix: string; accessKey: string; secretKey: string }; oldS3: { endpoint: string; region: string; bucket: string; prefix: string; accessKey: string; secretKey: string }; audioFormat: string; compressAfterDays: number; compressKbps: number; archive: { enabled: boolean; folder: string; format: string }
}
export interface StorageInfo { local: { bytes: number; files: number; freeBytes: number }; remote: { bytes: number; files: number } | null; parked: number; perDay: { at: number; bytes: number }[]; oldestAt: number | null; job: { done: number; total: number } | null }
export interface DiscordFeed { name: string; enabled: boolean; channelId: string; what: string; services: string[]; talkgroups: string[]; keywords: string[]; maxPriority: string; pingRoles: string[]; quietHours: string }
export interface DiscordConfig {
  enabled: boolean; botToken: string; guildId: string; talkgroupChannels: boolean; talkgroupGroups: string; organize: ChannelRules; incidentChannel: boolean; alertsChannel: boolean; summaryChannel: boolean
  commands: boolean; incidentThreads: boolean; audio: string; mapImages: boolean; voice: boolean; managerRoles: string[]; feeds: DiscordFeed[]
  messageStyle: string; showTimes: boolean; signalNote: string; askButton: boolean; summaryStyle: string; summaryStories: number
}
export interface ChannelRules { pick: string; areas: string[]; services: string[]; talkgroups: string[]; names: string; icons: boolean; order: string; pinned: string[]; quietDays: number }
export interface ChannelPlan { changes: { id: string; name: string; rename: string | null; from: string | null; to: string | null }[]; reorder: string[]; remove: string[] }
export interface ServerChannel { id: string; name: string; kind: 'text' | 'voice' | 'group'; group: string | null; made: number | null; lastPost: number | null; forCalls: boolean; stale: 'gone' | 'unchosen' | 'double' | 'unknown' | null; inUse: boolean }
export interface ServerChannels { used: number; limit: number; channels: ServerChannel[] }
export interface DiscordInfo { ok: boolean; message?: string; bot: string | null; guild: string | null; inviteUrl: string | null; channels: { id: string; name: string; kind: 'text' | 'voice' }[]; roles: { id: string; name: string }[]; voice: { channel: string; listening: number } | null; groups?: string[]; old?: { id: string; name: string }[] }
export interface Areas { areas: { name: string; kind: string; rings: [number, number][][] }[]; talkgroups: Record<string, number> }
export interface Activity { step: number; counts: { at: number; calls: number; mapped: number }[] }
export interface Hotspot { lat: number; lon: number; label: string; calls: number; topCategory: string; lastAt: number; service: Service }
export interface Replay { calls: Call[]; incidents: Incident[]; tracks: { unit: Unit; points: TrackPoint[] }[] }
export interface Shared { call: Call | null; incident: Incident | null; calls: Call[] | null; expiresAt: number }
export interface SignIn { id: string; username: string; userAgent: string; createdAt: number; lastSeenAt: number; current: boolean }
export interface TrpSource { enabled: boolean; url: string; token: string }
export interface FolderSource { enabled: boolean; path: string; systemName: string; deleteAfterImport: boolean }
export interface NotifyChannel { id: string; name: string; enabled: boolean; kind: string; url: string; token: string; target: string }
export interface SpeechConfig {
  provider: string; model: string; accel: string; url: string; apiKey: string; remoteModel: string; language: string
  useVocabulary: boolean; extraVocabulary: string[]; corrections: string[]; concurrency: number; copies: number; helpers: SpeechHelper[]; behindAfterS: number
  training: { enabled: boolean; who: string; discord: boolean; base: string; effort: string }
}
export interface OwnModel { id: string; name: string; sizeBytes: number; at: number; trained: { base: string; before: number | null; after: number | null; examples: number; tested: number } | null }
export interface Example { id: number; callId: number; at: number; label: string; durationMs: number; heard: string; text: string; source: string; who: string }
export interface TrainingInfo {
  ready: number; waiting: number; changed: number; minutes: number; least: number; base: string; hasKit: boolean
  run: { at: number; computer: string; step: string; part: number | null; done: boolean; error: string | null; before: number | null; after: number | null; model: string | null } | null
}
export interface SpeechHelper { enabled: boolean; when: string; name: string; provider: string; url: string; apiKey: string; remoteModel: string }
export interface MoreSpeech { copies: number; reason: string }
export interface Transcriber { name: string; done: number; tenSecondsIn: number | null; trouble: string | null }
export interface AiConfig { provider: string; model: string; accel: string; url: string; apiKey: string; contextTokens: number; concurrency: number; timeoutS: number; paused: boolean; summaryTalkgroups: string[]; backups: AiBackup[] }
export interface AiBackup { enabled: boolean; name: string; provider: string; url: string; apiKey: string; model: string; share: boolean }
export interface AiSource { name: string; role: 'main' | 'share' | 'backup'; done: number; avgMs: number; trouble: string | null }
export interface Config {
  setupComplete: boolean
  site: { name: string; lat: number; lon: number; zoom: number; timezone: string; counties: County[] }
  remote: { way: string; token: string; public: boolean }
  web: { bind: string; port: number; uploadPorts: number[]; publicUrl: string; access: string; sessionDays: number; mapStyleUrl: string; defaultTheme: string; streams: Stream[] }
  ingest: { trunkRecorderPro: TrpSource[]; sdrtrunk: TrpSource[]; folders: FolderSource[]; dedupeWindowMs: number; minDurationMs: number; liveMaxAgeMin: number }
  speech: SpeechConfig
  tones: { enabled: boolean; known: { label: string; freqsHz: number[]; toleranceHz: number }[] }
  ai: AiConfig
  geo: { online: string[]; googleKey: string; locationiqKey: string; minConfidence: number; refreshDays: number }
  cad: { enabled: boolean; idleCloseMin: [number, number, number, number]; agencyPrefixes: [string, string][]; trackUnits: boolean; aiNotes: boolean; aiClose: boolean; aiDuplicates: 'off' | 'suggest' | 'merge' }
  checkup: { schedule: 'off' | 'daily' | 'weekly'; hour: number; calls: boolean; incidents: boolean; units: boolean; empty: boolean; automatic: boolean }
  storage: StorageConfig
  notify: { discord: DiscordConfig; channels: NotifyChannel[]; problems: boolean }
  updates: { check: boolean; automatic: boolean; channel: string }
}
export interface SourceInfo { name: string; kind: string; state: 'live' | 'idle' | 'error' | 'waiting'; detail: string; lastCallAt: number | null; callsHour: number }
export interface ApiKey { id: number; name: string; hint: string; enabled: boolean; createdAt: number; lastUsedAt: number | null; lastKind: string | null }
export interface AlertRule {
  id?: number; name: string; enabled: boolean
  /** Of its circle on the map, when it watches a place. */
  colour?: string
  match: {
    keywords: string[]; categories: string[]; maxPriority?: Priority | null; services: Service[]; talkgroups: { systemId: number; tgid: number }[]
    near?: { lat: number; lon: number; radiusM: number } | null; toneOnly: boolean; emergencyOnly: boolean; units: string[]
  }
  channels: string[]; sound: boolean; cooldownMin: number
}
export interface User { id: number; username: string; role: 'admin' | 'viewer'; createdAt: number; lastLoginAt: number | null }
export interface TgRow { tgid: number; label: string; name: string; tag: string; group: string; service?: Service; role?: Role }
export interface ImportPreview { kind: string; systems: { key: string; name: string; talkgroups: TgRow[]; radios: number }[]; match?: { systemId: number; known: number; heard: number }; mismatch?: boolean; notes?: string[] }
export interface UpdateInfo { current: string; latest: string | null; available: boolean; notes: string | null; publishedAt: number | null; sizeBytes: number | null; canInstall: boolean; reason?: string | null }
export interface Stats {
  calls: number; mapped: number; transcribed: number; incidents: number; activeUnits: number
  perHour: { at: number; calls: number; mapped: number }[]; topTalkgroups: { label: string; service: Service; calls: number }[]; categories: { category: string; calls: number }[]
}
export interface Clarity { clear: number; fair: number; rough: number }
export interface Accuracy {
  speech: Clarity; silent: number; hardest: (Clarity & { label: string; systemId: number; tgid: number })[]
  pinned: number; suggested: number; methods: Partial<Record<string, number>>; incidents: number; incidentsPlaced: number
  textsFixed: number; pinsMoved: number; checkup: { looked: number; found: number; applied: number; dismissed: number }
}
export interface SummaryItem { priority: Priority; title: string; detail: string; at: number; callId: number | null; incidentId: number | null }
export interface SearchResult { places: PlacementAlt[]; calls: Call[]; incidents: Incident[]; units: Unit[]; talkgroups: Talkgroup[]; plates?: HeardPlate[] }
export interface EngineChoice { model: string; name: string; accel: string; reason: string; speed: string; sizeBytes: number; memoryMb: number }
export interface Tier { id: string; name: string; reason: string; recommended: boolean; speech: EngineChoice | null; ai: EngineChoice | null; downloadBytes: number }
export interface HardwareInfo {
  hardware: { os: string; cpu: { name: string }; ramMb: number; gpus: { name: string; vramMb: number }[] }
  recommendation: { summary: string; tiers: Tier[]; notes: string[]; moreSpeech?: MoreSpeech | null }
  catalog: { models: { kind: 'speech' | 'ai'; id: string; name: string; about: string; sizeBytes: number; memoryMb: number }[] }
}
export interface EngineStatus { kind: 'speech' | 'ai'; state: string; detail: string; model: string; accel: string }
