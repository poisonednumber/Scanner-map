# HTTP API

JSON, camelCase, times in Unix ms. Types are the structs in `crates/core/src/model.rs`, `events.rs` and `config.rs`.
Errors: a 4xx/5xx status with `{"error":"plain sentence"}`. Sign-in is an HttpOnly cookie `sm_session`.
Changing requests need header `x-scanner-map: 1` (keeps other sites from sending them).
Access: **V** viewer (everyone when `web.access` is "open"), **A** admin. Until an admin exists, setup routes need the
setup code (`x-setup-code`), also on this computer. It's printed in the console and kept in `setup-code.txt` in the data folder;
the page the program opens brings it along as `#setup=CODE`.

## Live
`GET /api/ws` (V) every `Event` as `{type,data}`. After reconnecting, refetch.

## Reading (V)
- `GET /api/session` -> `{user:{id,username,role}|null, access, setupComplete, needsAdmin, setupAllowed, version, demo}`
- `GET /api/site` -> `{name,lat,lon,zoom,timezone,mapStyleUrl,counties,aiEnabled}`
- `GET /api/calls?before&after&limit(50,max 500)&system&tgid&service&category&priority&mapped=1&starred=1&radio&unit&incident&q` -> `{calls:Call[], more:bool}` newest first; `system`+`tgid` may repeat as `tg=1:101`
- `GET /api/calls/{id}` -> Call plus `{extraction, transcriptRaw, peaks:number[], audioUrl}`
- `GET /api/calls/{id}/audio` range requests; `?download=1`
- `GET /api/map?hours=12` -> `{calls:Call[]}` pinned calls only, light (no segments)
- `GET /api/heat?hours=168&category&service` -> `{points:[[lat,lon,weight]]}`
- `GET /api/incidents?open=1&before&limit&q` -> `{incidents:Incident[], more}`; `GET /api/incidents/{id}` -> `{incident, events:IncidentEvent[], calls:Call[]}`
- `GET /api/units?active=1` -> `{units:Unit[]}`; `GET /api/units/{id}` -> `{unit, track:TrackPoint[], incidents:Incident[], calls:Call[]}`
- `GET /api/systems` -> `{systems:System[]}`; `GET /api/talkgroups` -> `{talkgroups:Talkgroup[]}`
- `GET /api/stats?hours=24` -> `{calls,mapped,transcribed,incidents,activeUnits,perHour:[{at,calls,mapped}],topTalkgroups:[{label,service,calls}],categories:[{category,calls}]}`
- `GET /api/alerts?limit` -> `{alerts:AlertHit[]}`
- `GET /api/summary?hours=1` -> `{at, ai:bool, overview?, items:[{priority,title,detail,at,callId,incidentId}]}`
- `POST /api/ask` `{question, hours}` -> `{answer, callIds:number[]}`; needs an account even when viewing is open
- `GET /api/search?q` -> `{places:PlacementAlt[], calls:Call[], incidents:Incident[], units:Unit[], talkgroups:Talkgroup[]}` (the command bar)

## Sign-in
`POST /api/login {username,password}` · `POST /api/logout` · `POST /api/password {current,next}`

## Changing (A)
- `POST /api/calls/{id}/place` `{lat,lon,label,remember}` pin by hand · `DELETE /api/calls/{id}/place` · `POST /api/calls/{id}/star {on}` · `POST /api/calls/{id}/transcript {text}` · `POST /api/calls/{id}/redo` · `DELETE /api/calls/{id}`
- `POST /api/incidents/{id}` `{incidentType?,priority?,status?,address?,lat?,lon?,summary?,pinned?,close?,reopen?}` (an `address` without a point is looked up; the pin moves when the map is sure) · `POST /api/incidents/{id}/units {unitId?,name?,status?,remove?}` · `POST /api/incidents/{id}/merge {into}` · `POST /api/calls/{id}/incident {incidentId|null}`
- `PATCH /api/talkgroups` `{items:[{systemId,tgid}], set:{label?,name?,service?,role?,area?,transcribe?,map?,cad?,muted?}}` · `PATCH /api/systems/{id} {name}`
- `PATCH /api/radios` `{systemId,radioId,alias}` · `PATCH /api/units/{id} {name?,service?}`

## Settings and setup (A)
- `GET /api/config` -> Config with secrets shown as `••••••••` · `PUT /api/config` the whole Config back (masked secrets are kept)
- `POST /api/setup/admin {username,password}` first account, signs in · `POST /api/setup/finish`
- `GET /api/hardware` -> `{hardware, recommendation, catalog}` · `POST /api/engines/install {kind:"speech"|"ai", model, accel}` · `GET /api/engines` -> `{engines:EngineStatus[], transcribers:[{name,done,tenSecondsIn,trouble}]}` · `POST /api/engines/{kind}/restart`
- `POST /api/test/speech|ai|discord|notify|source` body is that part of Config -> `{ok, message}`; speech with `provider:"helper"` tries `helpers[0]`, ai with `provider:"backup"` tries `backups[0]`
- `GET /api/ollama?url=` -> `{models:string[]}`
- `GET /api/geo/counties?lat&lon` -> `{counties:County[]}` · `GET /api/geo/status` · `POST /api/geo/build` · `GET /api/geo/search?q` -> `{places:PlacementAlt[]}`
- `GET /api/keys` · `POST /api/keys {name}` -> `{id,name,key}` (shown once) · `PATCH /api/keys/{id} {enabled}` · `DELETE /api/keys/{id}`
- `GET /api/sources` -> `{sources:[{name,kind,state:"live"|"idle"|"error"|"waiting",detail,lastCallAt,callsHour}], uploadUrls:string[]}`
- Talkgroups: `GET /api/import/found` lists files found on this computer `{found:[{path,kind,system,count}]}` · `POST /api/import/preview` multipart `file` or JSON `{text}|{path}` -> `{kind, systems:[{key,name,talkgroups:TgRow[],radios:number}], match?:{systemId,known,heard}}` (text may be a whole copied RadioReference page; `match` is the system whose heard talkgroups are mostly in the list) · `POST /api/import/apply` same body plus `systemId|systemKey|systemName` -> `{added,updated}` · RadioReference: `POST /api/import/rr {username,password,appKey?,op:"counties"|"systems"|"talkgroups",stateId?,countyId?,zip?,sid?}`; the login is used for the request and not stored
- `GET /api/geo/zips` -> `{places:[{zip,county,state}]}`, a ZIP code in each chosen county
- `GET /api/import/online?zip` -> `{name,systems:[{sid,name,kind,city}]}` from RadioReference's pages; `preview` and `apply` then take `{sid}`. `preview` also gives `notes:string[]`, what was repaired or left out
- `POST /api/discord/group-by {by: area|service|area_service|system}` -> `{}` answers whether existing talkgroup channels move (`channelsToMove` in `/api/problems`)
- `GET /api/discord/organize` -> `{changes:{id,name,rename?,from?,to?}[], reorder:string[], remove:string[]}` what tidying the talkgroup channels would change; `POST /api/discord/organize {ids}` does it for those channels; job `discord`
- `GET /api/discord/channels` (A) -> `{used,limit,channels:{id,name,kind:"text"|"voice"|"group",group?,made?,lastPost?,forCalls,stale?:"gone"|"unchosen"|"double"|"unknown",inUse}[]}` everything on the server; `POST /api/discord/delete-channels {ids}` -> `{}` deletes these with their messages, except what is `inUse` and groups that still hold a channel; job `discord`
- `POST /api/discord/remove-old {ids}` -> `{}` deletes channels made by the bot of version 1.x or 2.0 (`old` in `/api/discord/info`), never others; job `discord`
- `GET /api/import/old` -> `{found:[{path,calls,lastCallAt}]}` copies of Scanner Map 1.x and 2.0 on this computer
- `POST /api/import/old {folder}` -> `{}` starts bringing one over; progress comes as the job `import`. The old folder is only read
- `GET /api/alert-rules` · `POST /api/alert-rules` · `PUT|DELETE /api/alert-rules/{id}`; rule: `{name,enabled,colour? of its circle on the map,match:{keywords[],categories[],maxPriority?,services[],talkgroups:[{systemId,tgid}],near?:{lat,lon,radiusM},toneOnly,emergencyOnly,units[]},channels:string[],sound:bool,cooldownMin}`
- `GET /api/users` · `POST /api/users {username,password,role}` · `PATCH|DELETE /api/users/{id}`
- `GET /api/status` -> `{version,uptimeS,queue:{waiting,oldestS},speech:{state,detail,avgRatio},ai:AiStatus,engines,geo,db:{bytes,calls},audio:{bytes,files},disk:{freeBytes},problems:[{key,level,text,fix,link,since}]}`
- `GET /api/problems` (A) -> `{problems}` the same without `info`, only what has lasted at least 45 seconds
- `GET /api/logs?limit&level` -> `{lines:[{at,level,target,text}]}` · `POST /api/backup` · `GET /api/backup/latest` (a zip with settings, keys and the database)
- `GET /api/update` -> `{current,latest,available,notes,publishedAt,sizeBytes,canInstall,reason?}` · `POST /api/update/check` · `POST /api/update/install` (Progress job "update", then restarts) · `POST /api/restart`

## Version 3 additions
Settings structs: `Web.defaultTheme`, `Web.streams[]`, all of `Storage`, all of `Discord` in `crates/core/src/config.rs`.
- `GET /api/site` also has `defaultTheme`, `streams:[{name,url}]`, `pushKey:string|null`
- `GET /api/map`, `/api/calls`, `/api/heat` (V) also take `from`, `to` (ms); `heat` also takes `priority` (this or more urgent)
- `GET /api/activity?from&to&step` (V) -> `{step, counts:[{at,calls,mapped}]}`: calls per step of `step` ms, at most 1500 steps; steps without calls are left out
- `GET /api/areas` (V) -> `{areas:[{name,kind,rings}], talkgroups:{"<systemId>:<tgid>": index into areas}}`: the county or town each talkgroup belongs to; rings are `[lon,lat]`
- `GET /api/map/offline` (A, or the setup code) -> `{total,saved,due,bytes,savedAt,running}`: the background map kept for when the internet is out, in tiles. `POST` saves the next part, or renews it when complete (Progress job "map"); the map service wants every download started by a person, so don't call it by a timer. `DELETE` (A) removes it
- `GET /api/map/offline/{path}` (V) -> one saved piece, by its path on tiles.openfreemap.org
- `GET /api/stations` (V) -> `[{kind,name,number,address,lat,lon}]`: the fire and police stations in the chosen counties; `number` is empty when the name has none
- `GET /api/hotspots?hours|from&to&service&category` (V) -> `{spots:[{lat,lon,label,calls,topCategory,lastAt,service}]}`, busiest first, at most 12
- `GET /api/replay?from&to` (V) -> `{calls:Call[] mapped light, incidents:Incident[], tracks:[{unit:Unit, points:TrackPoint[]}]}` for playing back a period on the map
- `GET /api/export?format=csv|json|txt|geojson` plus the filters of `/api/calls` (V) -> a download of up to 50,000 calls
- `POST /api/purge {dryRun, from?, to?, tg?:string[], service?, category?, keepStarred}` (A) -> `{calls, audioBytes, batch?}`; `GET /api/purge` -> `{undo:null|{batch,at,calls}}`; `POST /api/purge/undo {batch}` -> `{calls}`; kept a day
- `GET|POST /api/checkup` (A) `{from,to,calls,incidents,units,empty,dryRun}` lets the AI look for mistakes (Progress job "checkup"); `POST /api/checkup/stop`; `GET /api/checkup/fixes?state=open|done&before`; `POST /api/checkup/decide {ids, act:"apply"|"undo"|"dismiss"}`
- `POST /api/backup/picked {settings,accounts,names,alerts,calls,audio,since?,dryRun}` (A): with `dryRun` -> `{calls,recordings,audioBytes}`, else starts the Progress job "backup"; `GET /api/backup/picked` downloads the file
- `GET /api/restore` (A, or the setup code while there's no account) -> `{found:[{path,bytes,at,name,computer,version,calls,audio,parts}], progress:{running,label,fraction,error}}`; `?progress=true` leaves `found` empty. `POST /api/restore {path}` or `POST /api/restore/upload` (the file as the body) puts a backup in place and restarts
- `GET /api/session` has `moved` after a restore on another computer, until `POST /api/setup/finish`
- Live event `data_changed`: many things changed at once, so load again what is shown
- `GET /api/sessions` (A) -> `{sessions:[{id,username,userAgent,createdAt,lastSeenAt,current}]}`; `DELETE /api/sessions/{id}`
- `POST /api/share {callId|incidentId, days}` (A) -> `{url}`; `GET /api/shared/{token}` (nobody has to sign in) -> `{call?, incident?, calls?, expiresAt}`; `GET /api/shared/{token}/audio/{callId}`. Page: `/s/{token}`
- `GET /clip/{ids}/{signature}.m4a` (nobody has to sign in): the audio of just those calls, ids joined by `-`, with range requests. Links are signed with `clips.key` in the data folder and made for Discord posts
- `POST /api/calls/{id}/transcript {text}` -> `{said:"saved"|"learned"|"waiting"}`. Admins, and with `speech.training.who = "everyone"` anyone signed in, whose fixes wait for an admin. `learned` means it was kept with a copy of the recording: training is on, and the call has audio of 30 s or less
- `GET /api/training` (A) -> `{ready,waiting,changed,minutes,least,base,hasKit,run}`; `GET /api/training/examples?state=ready|waiting&before` (A) -> `{examples:[{id,callId,at,label,durationMs,heard,text,source,who}],more}`; `POST /api/training/examples/{id} {text}` (A) changes or agrees to one; `DELETE` it; `GET .../audio`
- `POST /api/training/kit {address}` (A) -> a zip with the trainer and a new key; the last kit's key ends. The trainer sends that key as `x-training-key` to `GET /api/trainer/plan`, `GET /api/trainer/examples/{id}`, `POST /api/trainer/progress` and `PUT|POST /api/trainer/model/{name}`, and it opens nothing else
- `GET /api/engines/own` (A) -> `{models:[{id:"own/x.bin",name,sizeBytes,at,trained}]}`; `PUT /api/engines/own/{name}?at&total` one piece (32 MB at most) of a ggml file; `POST /api/engines/own {url}` downloads one (Progress job "engine:own"); `DELETE /api/engines/own {id}`. Use one with `POST /api/engines/install {kind:"speech",model:"own/x.bin"}`
- `Storage.audioFormat`: `m4a` (default) or `original`. `Discord.audio`: `link` (default), `file`, `both` or `off`; without a public address a file is posted instead of a link
- `POST /api/ai/pause {paused}` (A)
- `POST /api/push {endpoint,keys:{p256dh,auth},name,maxPriority,rules,muted:number[]}` (V; `muted` are alert rule ids this device leaves out) -> `{id}`; `DELETE /api/push/{id}`; `POST /api/push/{id}/test`
- `POST /api/test/storage` body `Storage` (A) -> `{ok,message}`; `GET /api/storage` (A) -> `{local:{bytes,files,freeBytes},remote:{bytes,files}|null,parked,perDay:[{at,bytes}],oldestAt,job:null|{done,total}}`; `POST /api/storage/move` starts moving existing audio to where the settings say (Progress job "storage")
- `GET /api/discord/info` (A) -> `{ok,message?,problems?:[text],bot,guild,inviteUrl,channels:[{id,name,kind:"text"|"voice"}],roles:[{id,name}],voice:null|{channel,listening},groups:[text]}`

## Uploads (API key, no cookie)
`POST /api/call-upload` and `POST /api/trunk-recorder-call-upload`, Rdio Scanner compatible. Replies are plain text: `Call imported successfully.`,
`duplicate call rejected`, `Incomplete call data: no talkgroup` (SDRTrunk's connection test looks for this one), 401 `Invalid API key.`
When two recorders send the same call, the clearer recording is kept if both sent error counts; the second one still gets `duplicate call rejected`.
`GET /healthz` -> `ok`
