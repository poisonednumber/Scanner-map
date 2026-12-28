# Making a release

People's one-click updates come from GitHub releases on this repository, so nothing reaches them until one exists.

## Once
1. Make a signing key: `cargo install rsign2`, then `rsign generate -W -E -p sm.pub -s sm.key` (the app only reads Ed25519 keys, hence `-E`). Keep `sm.key` somewhere safe and private; without it, installed copies refuse later updates.
2. In the repository's Settings > Secrets and variables > Actions, add
   - secret `MINISIGN_KEY`: the contents of `sm.key`
   - variable `SM_UPDATE_PUBLIC_KEY`: the second line of `sm.pub`
   - optional secret `SM_RADIOREFERENCE_APP_KEY`: from https://www.radioreference.com/account/api, so people only need their own login

## Every time
1. Set `version` in `Cargo.toml`, run `cargo check` so `Cargo.lock` follows, commit.
2. Write what changed in `docs/releases/<version>.md`, such as `3.0.0.md`. Without that file GitHub lists the commits.
3. `git tag v3.0.0 && git push origin v3.0.0`

A version with a dash (`3.1.0-beta.1`) becomes a pre-release and only goes to people on the beta channel. Betas of 3.0.0 are the exception: until 3.0.0 is out, everyone gets them.

## What an update does on someone's computer
Download, checksum, signature, a trial start with `--version`, a copy of the database, then the swap and a restart. If the new version
doesn't stay up, the launcher puts the old one back, along with its database if that had been upgraded.
