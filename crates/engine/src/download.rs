//! Large downloads that survive interruptions and are checked before use.

use crate::FileRef;
use anyhow::{Context, Result, bail, ensure};
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

const ATTEMPTS: u32 = 6;
const STALL: Duration = Duration::from_secs(45);
/// Kept free on the disk beyond the download itself.
const SPARE_BYTES: u64 = 1_000_000_000;

pub(crate) fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent("scanner-map")
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(STALL)
        // The bytes are stored as published, or the check would fail.
        .no_gzip()
        .build()
        .unwrap_or_default()
}

/// Whether a finished, checked copy is there. Files get their final name only after the check.
pub(crate) fn is_complete(dir: &Path, file: &FileRef) -> bool {
    std::fs::metadata(dir.join(&file.name)).is_ok_and(|m| m.is_file() && m.len() == file.size_bytes)
}

/// Bytes of it already on disk, finished or not.
pub(crate) fn have(dir: &Path, file: &FileRef) -> u64 {
    let len = |p: PathBuf| std::fs::metadata(p).map_or(0, |m| m.len());
    if is_complete(dir, file) { file.size_bytes } else { len(part_path(dir, file)).min(file.size_bytes) }
}

fn part_path(dir: &Path, file: &FileRef) -> PathBuf {
    dir.join(format!("{}.part", file.name))
}

pub(crate) fn check_space(dir: &Path, needed: u64) -> Result<()> {
    let dir = std::path::absolute(dir)?;
    let disks = sysinfo::Disks::new_with_refreshed_list();
    let Some(disk) = disks.iter().filter(|d| dir.starts_with(d.mount_point())).max_by_key(|d| d.mount_point().as_os_str().len()) else { return Ok(()) };
    let free = disk.available_space();
    ensure!(
        free > needed + SPARE_BYTES,
        "Not enough disk space: {:.1} GB more is needed and {:.1} GB is free. Free some space or pick a smaller model.",
        needed as f64 / 1e9, free as f64 / 1e9
    );
    Ok(())
}

/// Downloads `file` into `dir`, continuing a broken download. `progress` gets the bytes so far.
pub(crate) async fn fetch(http: &reqwest::Client, dir: &Path, file: &FileRef, progress: impl Fn(u64)) -> Result<PathBuf> {
    let target = dir.join(&file.name);
    if is_complete(dir, file) {
        progress(file.size_bytes);
        return Ok(target);
    }
    tokio::fs::create_dir_all(dir).await.with_context(|| format!("couldn't create {}", dir.display()))?;
    let part = part_path(dir, file);
    let mut last = None;
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_secs(1 << attempt.min(5))).await;
        }
        match pull(http, &part, file, &progress).await {
            Ok(true) => {
                tokio::fs::rename(&part, &target).await.with_context(|| format!("couldn't save {}", target.display()))?;
                return Ok(target);
            }
            Ok(false) => {
                // Damaged on the way or on disk: start over.
                let _ = tokio::fs::remove_file(&part).await;
                last = Some(anyhow::anyhow!("the file didn't match its published checksum"));
            }
            Err(e) => {
                tracing::warn!("download of {} interrupted: {e:#}", file.name);
                last = Some(e);
            }
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("unknown error")).context(format!("Couldn't download {}. Check the internet connection and try again; it continues where it stopped", file.name)))
}

/// One attempt. True when complete and matching, false when complete but wrong.
async fn pull(http: &reqwest::Client, part: &Path, file: &FileRef, progress: &impl Fn(u64)) -> Result<bool> {
    let existing = tokio::fs::metadata(part).await.map_or(0, |m| m.len());
    if existing > file.size_bytes {
        return Ok(false);
    }
    let path = part.to_path_buf();
    let (mut hasher, mut done) = tokio::task::spawn_blocking(move || hash_existing(&path)).await??;
    progress(done);
    if done < file.size_bytes {
        let mut request = http.get(&file.url);
        if done > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={done}-"));
        }
        let response = request.send().await?;
        let status = response.status();
        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            return Ok(false);
        }
        if !status.is_success() {
            bail!("the download server answered {status}");
        }
        let resumed = status == reqwest::StatusCode::PARTIAL_CONTENT;
        if !resumed {
            (hasher, done) = (Sha256::new(), 0);
        }
        let mut out = tokio::fs::OpenOptions::new().create(true).write(true).append(resumed).truncate(!resumed).open(part).await?;
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => {
                    out.flush().await?;
                    return Err(e.into());
                }
            };
            done += chunk.len() as u64;
            if done > file.size_bytes {
                return Ok(false);
            }
            hasher.update(&chunk);
            out.write_all(&chunk).await.context("couldn't write to the disk")?;
            progress(done);
        }
        out.flush().await?;
        out.sync_all().await?;
        ensure!(done == file.size_bytes, "the connection closed early");
    }
    Ok(hex::encode(hasher.finalize()).eq_ignore_ascii_case(&file.sha256))
}

fn hash_existing(path: &Path) -> Result<(Sha256, u64)> {
    let mut hasher = Sha256::new();
    let Ok(mut f) = std::fs::File::open(path) else { return Ok((hasher, 0)) };
    let mut buffer = vec![0u8; 1 << 20];
    let mut total = 0;
    loop {
        let n = f.read(&mut buffer)?;
        if n == 0 {
            return Ok((hasher, total));
        }
        hasher.update(&buffer[..n]);
        total += n as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::AsyncReadExt;

    /// Serves `body`, dropping the first connection half-way, and records each Range asked for.
    async fn flaky_server(body: Vec<u8>, seen: Arc<Mutex<Vec<Option<usize>>>>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/model.bin", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let mut first = true;
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buffer = vec![0; 4096];
                let n = socket.read(&mut buffer).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buffer[..n]).to_lowercase();
                let from = head.lines().find_map(|l| l.strip_prefix("range: bytes=")?.trim_end_matches('-').parse::<usize>().ok());
                seen.lock().unwrap().push(from);
                let rest = &body[from.unwrap_or(0)..];
                let status = if from.is_some() { "206 Partial Content" } else { "200 OK" };
                let _ = socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", rest.len()).as_bytes()).await;
                let _ = socket.write_all(if first { &rest[..rest.len() / 2] } else { rest }).await;
                let _ = socket.flush().await;
                first = false;
            }
        });
        url
    }

    #[tokio::test]
    async fn resumes_and_checks() {
        let body: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let seen = Arc::new(Mutex::new(vec![]));
        let url = flaky_server(body.clone(), seen.clone()).await;
        let dir = tempfile::tempdir().unwrap();
        let file = FileRef { name: "model.bin".into(), url, size_bytes: body.len() as u64, sha256: hex::encode(Sha256::digest(&body)) };
        let path = fetch(&client(), dir.path(), &file, |_| {}).await.unwrap();
        assert_eq!(std::fs::read(path).unwrap(), body);
        let asked = seen.lock().unwrap().clone();
        assert!(asked.len() == 2 && asked[0].is_none() && asked[1].is_some_and(|n| n > 0), "{asked:?}");
        assert!(is_complete(dir.path(), &file));

        // A damaged leftover is noticed and replaced.
        std::fs::remove_file(dir.path().join("model.bin")).unwrap();
        std::fs::write(dir.path().join("model.bin.part"), vec![9u8; 1000]).unwrap();
        fetch(&client(), dir.path(), &file, |_| {}).await.unwrap();
        assert_eq!(std::fs::read(dir.path().join("model.bin")).unwrap(), body);
    }

    #[test]
    fn disk_space_is_checked() {
        let dir = tempfile::tempdir().unwrap();
        assert!(check_space(dir.path(), 1).is_ok());
        assert!(check_space(dir.path(), u64::MAX / 2).unwrap_err().to_string().contains("disk space"));
    }
}
