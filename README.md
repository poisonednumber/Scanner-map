<div align="center">

<img src="web/public/icon-192.png" width="92" alt="">

# Scanner Map 3

**Your police and fire scanner, written down and put on a live map.**

[![Release](https://img.shields.io/github/v/release/poisonednumber/Scanner-map?include_prereleases&label=release&color=e2a33b)](https://github.com/poisonednumber/Scanner-map/releases/latest)
[![Check](https://github.com/poisonednumber/Scanner-map/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/poisonednumber/Scanner-map/actions/workflows/ci.yml)
![Windows, Linux, macOS, Docker](https://img.shields.io/badge/Windows%20·%20Linux%20·%20macOS%20·%20Docker-1f2529)
[![MIT](https://img.shields.io/badge/licence-MIT-1f2529)](LICENSE)

[![Join the Discord](https://img.shields.io/badge/Join%20the%20Discord-5865F2?style=for-the-badge&logo=discord&logoColor=white)](https://discord.gg/X7vej75zZy)

[Install](#install) · [Features](#what-it-does) · [New in 3](#new-from-the-ground-up) · [Connect your recorder](#connect-your-recorder) · [Coming from 1.0 or 2.0](#moving-from-10-or-20)

<img src="docs/images/map.webp" alt="The live map: open incidents on the left, pins, units and alert areas on the map, calls as they come in on the right">

</div>

Scanner Map listens to your radio recorder, writes down what was said, works out where it happened, and shows it as it unfolds: pins on a map,
a dispatch board with incidents and units, alerts on your phone, and Discord. It's one program that runs on your own computer, with nothing else to install on Windows and Linux.

> **Version 3 is a complete rewrite, and it's in beta.** [What's new in beta 7](docs/releases/3.0.0-beta.7.md). It has mostly been used on Windows with an NVIDIA card. Linux, macOS, Docker, and AMD and Intel
> graphics are new, so please tell us how it goes, on [Discord](https://discord.gg/X7vej75zZy) or under [issues](https://github.com/poisonednumber/Scanner-map/issues).

## Install

| | |
|---|---|
| **Windows** | Run [**ScannerMap-Setup.exe**](https://github.com/poisonednumber/Scanner-map/releases/latest/download/ScannerMap-Setup.exe). No administrator rights needed. If Windows says it doesn't know the program, choose *More info*, then *Run anyway*. |
| **Linux, macOS** | `curl -fsSL https://github.com/poisonednumber/Scanner-map/releases/latest/download/install.sh \| sh` |
| **Docker** | Get [docker-compose.yml](docker-compose.yml), then `docker compose up -d` |

On a Mac, speech to text also needs `brew install whisper-cpp`, or an online service.

Then open http://localhost:3000. The setup asks for an account and your area, looks at your hardware, and suggests a speech and AI
model that fits it. It downloads and runs those for you.

**Only want a look?** `scanner-map demo` plays made-up calls and touches nothing of yours.

## What it does

### Every call, on the map, as it happens

Pins, the units on their way, circles around the places you care about, and rings on the newest calls. Drag the timeline back and watch the last hours again:

<img src="docs/images/replay.webp" alt="Replaying a busy half hour on the map">

Addresses are checked against official street data on your own computer, and [an unsure one is never pinned](#pins-you-can-trust).

### Incidents, not just calls

Calls that belong together become one incident, with its units, what each of them is doing, how far along it is, and everything that was said. That holds when two counties are sent to the same call, too. Open one and the map goes there.

<img src="docs/images/incident.webp" alt="An open incident with its units and calls">

<table>
<tr>
<td width="50%"><img src="docs/images/board.webp" alt="The incident board"><br><b>Dispatch board.</b> What's open, how urgent, and who's on it.</td>
<td width="50%"><img src="docs/images/units.webp" alt="Units by status"><br><b>Units.</b> Who is on scene, on the way, transporting or free.</td>
</tr>
</table>

### A wall screen that runs itself

Put it on a spare monitor. It flies to new incidents, shows who is saying what, and tours the open ones when it's quiet.

<img src="docs/images/wall.webp" alt="The wall screen showing an apartment fire">

### In your pocket

Add it to your phone's home screen like an app, hear people as they speak, and get alerts for a keyword, a talkgroup, a kind of call, or anything near home.
<p align="center"><img src="docs/images/phone.webp" width="780" alt="Map, incident board and live listening on a phone"></p>

### What's going on near me?

See lights and smoke on your way home? Press the location button on the map. It shows what is happening around you, or the closest thing to you, and keeps up as you drive.

<p align="center"><img src="docs/images/near.webp" width="780" alt="What is near you, fixing a transcript, and finding talkgroups with filter buttons, on a phone"></p>

### An Android app that knows what's around you

Keep your phone in your pocket and drive. The app tells you when crews are called to somewhere close, or when you come up on something that is already going on.
You choose how close, how serious, and whether it's police, fire or medical. Where you are never leaves your phone.

It also brings alerts with the app closed, without a Google account, and listening with the screen off. To get it, open your
Scanner Map on an Android phone and go to **More**, then **Look, sounds and alerts**, or take **ScannerMap-Android.apk** from the
[latest release](https://github.com/poisonednumber/Scanner-map/releases/latest). It needs Android 10 or newer and keeps itself up to date.

### Teach it your radio

Every county has its own streets, unit names and bad reception. Switch on training, and calls get a **Fix this transcript** button, in the app and under Discord posts. You choose who may fix, and fixes from others wait for your OK.

With enough of them, a small kit trains the speech model on any computer with a good NVIDIA card. It tests the result on recordings it never learned from, and only sends the new model back if it gets fewer words wrong. It's optional and off until you want it.

<img src="docs/images/training.webp" alt="The training page: checked transcripts, the settings for training, and the result of the last one">

Already have a Whisper model you like? Use it from a file or a link.

### Look back

What happened in the last hour, the busiest channels, how accurate it's been, and a box to ask questions in plain words.

<img src="docs/images/insights.webp" alt="Insights with a summary, calls per hour and busiest channels">

### Make it yours

Ten looks, from a printed road map to a 1983 dispatch terminal, Windows 95, and red light only for a dark car.

<img src="docs/images/themes.webp" alt="Six of the ten themes">

### And also

- **Live from your recorder:** with Trunk Recorder Pro or SDRTrunk 2 you hear people while they talk and see who is on the air. Other recorders play each finished call.
- **License plates:** read out on the radio, shown as plates, and linked to earlier incidents with the same one.
- **Discord:** conversations with each talker apart and links to the audio, incidents with a map picture, a channel for every talkgroup sorted by county or service, summaries, live audio in a voice channel, commands.
- **Speech to text that shares the work:** run several transcribers side by side, or spread them over more than one computer. A helper can work all the time, or only when calls start to wait.
- **AI with a backup:** when the main one is off, the next one takes over. With none at all, built-in rules do the job.
- **AI checkup:** looks over past calls and suggests corrections. Every one can be undone.
- **Talkgroups in order:** filter by police, fire or EMS, never heard, no name yet, or how busy they are, and change many at once.
- **Fire and police stations** on the map, with their numbers.
- **A map that works without internet:** one click saves the streets around you, and the map switches to them by itself when the connection is out.
- **Put right by hand:** correct an address and the pin follows, or add, change and remove units.
- **Storage your way:** small `.m4a` files, a NAS, Amazon S3, Backblaze or MinIO, and rules for how long to keep things.
- **Open it from anywhere:** a Cloudflare Tunnel, a one-click link or Tailscale, set up from the settings page without touching your router.
- **Moving house:** put everything in one file and open it on the new computer.
- **It speaks up:** a notice on the page and your phone when speech, AI, Discord or the recorder stops working.

<sub>All calls in these pictures are made up.</sub>

## New from the ground up

Nothing was carried over from the old Scanner Map. Version 3 was written again from an empty folder, in [Rust](https://www.rust-lang.org), with the website built in.

| | 1.0 and 2.0 | **3.0** |
|---|---|---|
| **Built with** | Node.js and Python, two programs side by side | Rust, one program |
| **To install first** | Node.js, FFmpeg, Python, PyTorch, a geocoding key | **Nothing** (on a Mac, `whisper-cpp` for speech) |
| **Setup** | `.env` file in 1.0, a wizard in 2.0 | Looks at your hardware, then downloads and runs the right speech and AI models itself |
| **Finding places** | AI picks out an address, then Google or LocationIQ looks it up | Built-in rules and AI read the call, then **official street data on your computer** decides |
| **Needs AI** | Yes, for addresses | No. It helps, but everything works without it |
| **When it isn't sure** | Pinned or dropped | Shown as a suggestion you can accept or fix, and it learns from that |
| **Calls about the same thing** | Separate pins | One incident, with its units, their status and a log |
| **Units** | Not followed | Who is on scene, on the way, transporting or free, with their track on the map |
| **Graphics cards** | NVIDIA, or the processor | NVIDIA, AMD, Intel, Apple, or just the processor |
| **Speech to text** | One at a time | Several sharing the work, on one computer or many |
| **Learning your radio** | Edit the prompt | Fix transcripts, then train the speech model on them |
| **Phone** | The website | Installs like an app, with alerts, and an Android app that knows what's near you |
| **From outside** | Your own tunnel or an open port | The same, or set up for you with a few clicks |
| **Looking back** | List of calls | Replay on the map, insights, questions in plain words |
| **Updates** | `git pull` | One click, verified, and it puts the old version back if the new one won't start |

Your calls, audio, talkgroups and settings [come along](#moving-from-10-or-20).

### New techniques, old against new

**Finding the place**

| | Before | Now |
|---|---|---|
| **Who decides** | A language model writes an address, a second question to it asks "is this right?", and an online geocoder places it | The model only *reads*. A local index of streets, address ranges, crossings and landmarks, made from U.S. Census and OpenStreetMap data, *decides* |
| **Misheard names** | The geocoder has to know that "Veers Mill" is "Veirs Mill" | Names are turned into sounds and compared, and sounds that radio blurs together cost less. The match is made against streets that really exist near you. When no name fits well, it looks for a street that has that house number and that crossing |
| **Cross streets** | Thrown away when there's a house number | Used as proof: the right "Main Street" is the one that crosses the other street that was named |
| **Fire box areas** | Not used | Where a dispatcher gives one, it learns which part of the county each box is in and uses it to choose between places. Systems without them lose nothing |
| **Broken-up numbers** | Looked up as heard | "14, 520 High Rd" is read as 14520, unless that makes no sense there |
| **Choosing** | First acceptable result | Every candidate gets a score from its name, house number, crossing, town, the channel's own area and where related calls were. A close runner-up lowers the confidence |
| **Made-up addresses** | The model is asked not to | Not possible to pass on: number and street are held against the transcript, and whatever wasn't said is removed |
| **When unsure** | Pinned or dropped | A suggestion with its reasons and runners-up. Your correction is remembered |

**Hearing it right**

| | Before | Now |
|---|---|---|
| **Listening** | Once, with one fixed hint for every call | A plain first pass. If a place was named, a second one with the street names of that area, used only when it's the same sentence spelled better |
| **Who is talking** | One block of text | Split where the radio changes, at the pause between talkers, with the unit's name on each line |
| **Noise** | Silence is skipped | Also drops sentences the engine makes up from static, loops, and lists of street names that nobody read out |
| **Radio numbers** | Asked of the language model | Read by rules: "eighty six thirty", "7-9-0-8" and "one oh one" become the number that was meant, without mistaking a 10-code or a unit for a house |
| **Pager tones** | A separate Python tool | Two-tone, long, pulsed and hi-low tones found in the audio itself |

**Making sense of it**

| | Before | Now |
|---|---|---|
| **Which calls belong together** | Every call stands alone | A simulated dispatch board adds up evidence: same units, same place, same radio, the channel an incident was given, who answered whom. AI is asked only when two are about equal |
| **Units** | Text in a call | Followed by status, however they are said: "E seven sixteen", "Engine 716" and "716" are one unit |
| **What AI is for** | Required, for every address | An extra on top of rules that always run. It answers in a fixed form, and each part of the answer is checked |
| **Getting better** | Edit the prompt | Your corrections, training on your own recordings, a look back over past calls that suggests fixes, and Insights that shows how accurate it's been |

### Pins you can trust

A pin in the wrong place is worse than no pin, so this got the most work. A street of the same name two states away can't win, an address nobody said can't appear, and
an unsure place stays a suggestion until you say otherwise. **Insights** shows how it's doing on your own calls.

## Connect your recorder

**Settings > Recorders** shows the exact address and makes the key.

| Recorder | What to do |
|---|---|
| **SDRTrunk 2** | Switch on its web server, make an API token there, and enter both in Scanner Map. Calls, live sound and who is talking come along. |
| **SDRTrunk 1** | Streaming > New > *Rdio Scanner*. Paste the address and key and give it a system ID. Then add your talkgroups to the stream under its *Aliases* tab, or nothing is sent. |
| **Trunk Recorder Pro** | Enter its address in Scanner Map. Nothing to change on the recorder. Talkgroup and unit names come along, and so do live sound and who is talking. |
| **Trunk Recorder** | Use its `rdioscanner_uploader` plugin with Scanner Map's address and key. |
| **Anything that uploads to Rdio Scanner** | The same address and key. |
| **A folder of recordings** | Add the folder in Settings > Recorders. |

Talkgroups can be imported in one click from an SDRTrunk playlist or Trunk Recorder CSV found on the computer, from a Trunk Recorder Pro,
from a list you have in almost any format, or online: enter your ZIP code, pick the system, press Add. No website to visit.

Two recorders may hear the same radio system: give it the same short name in both. A call heard twice is kept once, with the clearer recording when they report bit errors.

## Transcription and AI, here or elsewhere

- **On this computer:** NVIDIA, AMD and Intel graphics, Apple, or just the processor.
- **Elsewhere:** any OpenAI-compatible service, a whisper.cpp server, iCAD, Ollama, or Anthropic.
- **Without AI:** built-in rules read addresses, place calls and sort them into incidents. AI helps with garbled wording and adds summaries
  and questions. It can't add an address nobody said, and local street data decides where the pin goes.

## Updates

Settings shows when a new version is out; one click installs it. The download is verified, the database is copied first, and if the new version
doesn't start, the old one comes back by itself. With Docker: `docker compose pull && docker compose up -d`.

## Good to know

- Unit positions are what was said on the radio, or GPS sent by the radio itself. The map always tells which. They aren't live tracking.
- Places are matched against official street data stored on your computer, so most calls never leave it.
- **Reaching it from outside:** at home it's just an address and a port. For anywhere else, forward that port, or let
  **Settings > Website and network** connect it for you without touching your router: with a
  Cloudflare Tunnel on your own domain (recommended), a quick link that needs no account, or Tailscale for just your own devices. A reverse proxy of
  your own works too. Choose "sign in to see anything" if it shouldn't be public.
- Radio traffic can contain people's private details, and rules on publishing it differ from place to place. Check yours before opening it to everyone.

## Moving from 1.0 or 2.0

The old versions are no longer here: `main` is version 3, and `git pull` in an old folder won't work any more. Install version 3 beside it and bring your data along.

During setup, open **Used Scanner Map before?** on the Recorder step (later: Settings > Storage and backups). Old copies on the computer are found by themselves; pick one and press
*Bring everything over*. Or from a terminal:

```
scanner-map import "C:\path\to\Scanner-map"
```

The same Discord bot can be used again: enter its token and server ID in Settings > Discord. Channels it made before are used again, or deleted there with one button.

This brings over calls, audio, map pins, talkgroups, keywords, recorder keys and settings. The old folder is only read. Close the old version first, and recorders keep
sending to the same port with the same key. Website accounts don't come along.

## Moving to another computer

1. On the old computer: Settings > Storage and backups > Move to another computer. Choose what to take along, make the file and copy it over.
2. Install Scanner Map on the new one, open it, and choose "Moving from another computer?" on the first page.
3. Sign in as before. A short setup asks only what can be different: the recorder's address, speech and AI, and Discord.

The file holds passwords and keys, so keep it private. Daily backups can be restored the same way, but don't hold recordings.

## Commands

| | |
|---|---|
| `scanner-map` | Start |
| `scanner-map service install` / `remove` | Start with the computer, or stop doing so |
| `scanner-map demo` | Made-up calls |
| `scanner-map reset-password NAME` | New password for an account |
| `scanner-map backup FILE.zip` | Back up settings, accounts, calls and the rest; `--audio` adds recordings |
| `scanner-map restore FILE` | Put a backup in place |
| `--data FOLDER`, `--port N` | Use another folder or port |

## Building it yourself

Rust and Node 24: `cd web && npm ci && npm run build && cd .. && cargo build --release`. How it's put together: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md),
[docs/API.md](docs/API.md). Making releases: [docs/RELEASING.md](docs/RELEASING.md).

MIT licence; what it's built from is in [THIRD-PARTY.md](THIRD-PARTY.md). Street data © OpenStreetMap contributors and the U.S. Census Bureau; map by OpenFreeMap.
