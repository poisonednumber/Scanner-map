# What's left

Everything planned for version 3 is written and tested, including against a live P25 Phase II system through Trunk Recorder Pro.

## Never tried for real
- Discord: channels, incidents, the summary, audio and registering commands work on a real server. Hearing Listen Live, using a command, how often channels may be renamed, the invite link and the *Delete old channels* button have only met a stand-in.
- Training: a whole run was only done with the smallest model, on a processor, with computer-made voices. The graphics memory given for larger models is an estimate.
- Phones: Safari on an iPhone, push messages, a screen reader. Firefox.
- Amazon S3, Backblaze, MinIO and a real NAS: only stand-ins.
- Linux, macOS, AMD and Intel graphics, the Docker image, the Windows installer, the release workflow, a one-click update.

## Before the first release
- A signing key and the settings in [RELEASING.md](RELEASING.md).
- `python packaging/third-party.py` whenever packages change.

## Known
- The daily transcript files are named `2026-12-25.txt`; a file of that name already in the chosen folder is replaced.
