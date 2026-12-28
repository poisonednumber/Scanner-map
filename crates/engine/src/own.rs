//! Speech models that aren't on the list: brought by the person, or trained from their own fixes.

use crate::{Manager, download};
use anyhow::{Context, Result, bail, ensure};
use bytes::Bytes;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// How the settings name one: "own/county.bin".
const PREFIX: &str = "own/";
const LARGEST: u64 = 8 << 30;
/// Whisper's own models know 51,864 to 51,866 words and listen in 80 or 128 bands. Anything else is some other file.
const WORDS: std::ops::RangeInclusive<u32> = 51_864..=51_866;

/// What is known about a model beside its file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Trained {
    /// The model it began as, from the list.
    pub base: String,
    /// Share of words wrong in recordings it never learned from, 0..1.
    pub before: Option<f32>,
    pub after: Option<f32>,
    pub examples: u32,
    /// Recordings it was tested with.
    pub tested: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnModel {
    pub id: String,
    pub name: String,
    pub size_bytes: u64,
    pub at: i64,
    pub trained: Option<Trained>,
}

/// A name that is only ever a file in the folder it's meant for.
fn checked(name: &str) -> Result<&str> {
    let fine = name.len() <= 100 && name.ends_with(".bin") && !name.starts_with('.') && name.len() > 4 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    ensure!(fine, "The file has to end in .bin, and its name may only have letters, numbers, dots, dashes and underscores.");
    Ok(name)
}

/// Whether whisper.cpp can load it, judged by its first bytes.
fn is_whisper(file: &Path) -> Result<()> {
    let mut head = [0u8; 48];
    std::fs::File::open(file)?.read_exact(&mut head).context("This file is too small to be a model.")?;
    let word = |n: usize| u32::from_le_bytes([head[n * 4], head[n * 4 + 1], head[n * 4 + 2], head[n * 4 + 3]]);
    ensure!(word(0) == 0x6767_6d6c && WORDS.contains(&word(1)) && matches!(word(10), 80 | 128), "This isn't a Whisper model for whisper.cpp. Those are ggml files ending in .bin; .safetensors, .pt and .gguf files don't work here.");
    Ok(())
}

impl Manager {
    fn own_dir(&self) -> PathBuf {
        self.models().join("own")
    }
    /// The file of a model named in the settings. None when the name isn't one of these.
    pub(crate) fn own_file(&self, id: &str) -> Option<PathBuf> {
        checked(id.strip_prefix(PREFIX)?).ok().map(|n| self.own_dir().join(n))
    }

    pub fn own_models(&self) -> Vec<OwnModel> {
        let mut all: Vec<OwnModel> = std::fs::read_dir(self.own_dir()).into_iter().flatten().flatten().filter_map(|e| {
            let file = e.file_name().into_string().ok()?;
            checked(&file).ok()?;
            let m = e.metadata().ok()?;
            let at = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64;
            let trained = std::fs::read(e.path().with_extension("json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
            Some(OwnModel { id: format!("{PREFIX}{file}"), name: file.trim_end_matches(".bin").into(), size_bytes: m.len(), at, trained })
        }).collect();
        all.sort_by_key(|m| std::cmp::Reverse(m.at));
        all
    }
    /// Adds a piece that starts at `at`. A piece sent twice does no harm. Returns the model's id once all of it is here.
    pub async fn own_piece(&self, name: &str, at: u64, total: u64, data: Bytes) -> Result<Option<String>> {
        let done = self.own_dir().join(checked(name)?);
        ensure!(total <= LARGEST && at + data.len() as u64 <= total && !data.is_empty(), "This file is too large to be a speech model.");
        let _one = self.own_gate().lock().await;
        let id = format!("{PREFIX}{name}");
        tokio::task::spawn_blocking(move || {
            ensure!(!done.exists(), "There is a model by that name already. Give the file another name, or delete the old one first.");
            let part = done.with_extension("bin.part");
            if at == 0 {
                std::fs::create_dir_all(done.parent().context("no folder")?)?;
                download::check_space(done.parent().context("no folder")?, total)?;
                std::fs::write(&part, b"")?;
            }
            let have = std::fs::metadata(&part).map_or(0, |m| m.len());
            if have != at + data.len() as u64 {
                ensure!(have == at, "A piece of the file is missing. Send it again from the start.");
                std::fs::OpenOptions::new().append(true).open(&part)?.write_all(&data)?;
            }
            if at + (data.len() as u64) < total {
                return Ok(None);
            }
            finish(&part, &done)?;
            Ok(Some(id))
        }).await?
    }

    /// Fetches one from the web. Progress is told as the job "engine:own".
    pub async fn own_fetch(&self, url: &str) -> Result<String> {
        let (http, bus) = self.web();
        let result = self.fetch_own(http, url, |label, part| bus.progress("engine:own", label, part)).await;
        bus.finished("engine:own", if result.is_ok() { "Ready" } else { "Not downloaded" }, result.as_ref().err().map(|e| format!("{e:#}")));
        result
    }
    async fn fetch_own(&self, http: &reqwest::Client, url: &str, tell: impl Fn(String, Option<f32>)) -> Result<String> {
        // The page about a file on Hugging Face, instead of the file.
        let url = reqwest::Url::parse(&url.trim().replace("/blob/", "/resolve/")).context("That isn't a web address.")?;
        ensure!(matches!(url.scheme(), "https" | "http"), "The address has to start with https://.");
        let name = checked(url.path_segments().and_then(|mut s| s.next_back()).unwrap_or_default())?.to_string();
        let done = self.own_dir().join(&name);
        let _one = self.own_gate().lock().await;
        ensure!(!done.exists(), "There is a model by that name already.");
        let res = http.get(url).send().await?;
        if !res.status().is_success() {
            bail!("The website answered {}. Check that the link leads to the file itself.", res.status());
        }
        let total = res.content_length();
        ensure!(total.is_none_or(|t| t <= LARGEST), "This file is too large to be a speech model.");
        tokio::fs::create_dir_all(self.own_dir()).await?;
        download::check_space(&self.own_dir(), total.unwrap_or(2 << 30))?;
        let part = done.with_extension("bin.part");
        let mut file = tokio::fs::File::create(&part).await?;
        let (mut have, mut last, mut body) = (0u64, Instant::now(), res.bytes_stream());
        while let Some(piece) = body.next().await {
            let piece = piece.context("The download broke off. Try again.")?;
            have += piece.len() as u64;
            ensure!(have <= LARGEST, "This file is too large to be a speech model.");
            tokio::io::AsyncWriteExt::write_all(&mut file, &piece).await?;
            if last.elapsed().as_millis() > 400 {
                last = Instant::now();
                tell(format!("Downloading {name}: {} MB", have / 1_000_000), total.map(|t| have as f32 / t.max(1) as f32));
            }
        }
        ensure!(total.is_none_or(|t| t == have), "The download broke off. Try again.");
        tokio::io::AsyncWriteExt::flush(&mut file).await?;
        drop(file);
        tokio::task::spawn_blocking(move || finish(&part, &done)).await??;
        Ok(format!("{PREFIX}{name}"))
    }

    /// Notes how a trained model came about.
    pub fn own_note(&self, id: &str, t: &Trained) -> Result<()> {
        let file = self.own_file(id).filter(|f| f.is_file()).context("That model isn't here.")?;
        Ok(std::fs::write(file.with_extension("json"), serde_json::to_vec(t)?)?)
    }
    pub fn own_remove(&self, id: &str) -> Result<()> {
        let file = self.own_file(id).filter(|f| f.is_file()).context("That model isn't here any more.")?;
        std::fs::remove_file(&file).context("The model can't be deleted while it's in use.")?;
        let _ = std::fs::remove_file(file.with_extension("json"));
        Ok(())
    }
}

/// Gives a complete file its name if it's a model, and throws it away if it isn't.
fn finish(part: &Path, done: &Path) -> Result<()> {
    if let Err(e) = is_whisper(part) {
        let _ = std::fs::remove_file(part);
        return Err(e);
    }
    Ok(std::fs::rename(part, done)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::Bus;

    fn model() -> Vec<u8> {
        let mut b = vec![];
        for n in [0x6767_6d6cu32, 51864, 1500, 384, 6, 4, 448, 384, 6, 4, 80, 1] {
            b.extend(n.to_le_bytes());
        }
        b.extend([7; 100]);
        b
    }

    #[tokio::test]
    async fn a_model_arrives_in_pieces_and_nothing_else_gets_in() {
        let dir = tempfile::tempdir().unwrap();
        let m = Manager::new(dir.path(), Bus::default());
        let data = model();
        let n = data.len() as u64;
        let piece = |a: usize, b: usize| Bytes::from(data[a..b].to_vec());
        assert_eq!(m.own_piece("county.bin", 0, n, piece(0, 60)).await.unwrap(), None);
        assert!(m.own_models().is_empty(), "not whole yet");
        assert!(m.own_piece("county.bin", 90, n, piece(90, 148)).await.unwrap_err().to_string().contains("missing"));
        assert_eq!(m.own_piece("county.bin", 0, n, piece(0, 60)).await.unwrap(), None);
        assert_eq!(m.own_piece("county.bin", 60, n, piece(60, 100)).await.unwrap(), None);
        assert_eq!(m.own_piece("county.bin", 60, n, piece(60, 100)).await.unwrap(), None, "the answer got lost, so it came again");
        let id = m.own_piece("county.bin", 100, n, piece(100, 148)).await.unwrap().unwrap();
        assert_eq!((id.as_str(), std::fs::read(m.own_file(&id).unwrap()).unwrap()), ("own/county.bin", data.clone()));
        let t = Trained { base: "small.en".into(), before: Some(0.4), after: Some(0.3), examples: 90, tested: 20 };
        m.own_note(&id, &t).unwrap();
        assert_eq!((m.own_models()[0].trained.clone(), m.own_models()[0].name.as_str()), (Some(t), "county"));
        assert!(m.own_piece("county.bin", 0, n, piece(0, 60)).await.unwrap_err().to_string().contains("already"));
        assert!(m.own_piece("words.bin", 0, 60, Bytes::from(vec![b'x'; 60])).await.unwrap_err().to_string().contains("isn't a Whisper model"));
        assert!(m.is_installed(crate::EngineKind::Speech, "own/gone.bin", "cpu").await == m.is_installed(crate::EngineKind::Speech, "", "cpu").await);
        m.own_remove(&id).unwrap();
        assert!(m.own_models().is_empty() && !dir.path().join("engines/models/own/words.bin.part").exists());
    }

    #[test]
    fn a_name_never_leads_out_of_the_folder() {
        for bad in ["../x.bin", "a/b.bin", "a\\b.bin", ".bin", ".x.bin", "x.exe", "c:x.bin", "x y.bin", ""] {
            assert!(checked(bad).is_err(), "{bad}");
        }
        assert!(checked("ggml-large-v3-q5_0.bin").is_ok());
    }
}
