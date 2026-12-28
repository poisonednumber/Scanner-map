//! Unpacks engine archives into one flat folder. Only file names are used from
//! an archive, never its paths, so nothing can land outside the folder.

use anyhow::{Context, Result, ensure};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Component, Path};

/// Far above any real engine; stops an archive that never ends.
const MAX_BYTES: u64 = 8_000_000_000;

pub(crate) fn extract(archive: &Path, into: &Path) -> Result<()> {
    std::fs::create_dir_all(into)?;
    let file = File::open(archive).with_context(|| format!("couldn't open {}", archive.display()))?;
    let is_zip = archive.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    if is_zip { unzip(file, into) } else { untar(file, into) }.with_context(|| format!("couldn't unpack {}", archive.display()))
}

/// The last part of an entry's path, if every part of it is an ordinary name.
fn flat_name(path: &Path) -> Option<String> {
    if !path.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) {
        return None;
    }
    let name = path.file_name()?.to_str()?;
    // ':' would name a drive or a hidden stream on Windows.
    (!name.is_empty() && !name.contains([':', '\\', '/', '\0'])).then(|| name.to_string())
}

fn save(from: &mut impl Read, to: &Path, left: &mut u64) -> Result<()> {
    let mut out = File::create(to)?;
    let copied = io::copy(&mut from.take(*left + 1), &mut out)?;
    ensure!(copied <= *left, "the archive is larger than expected");
    *left -= copied;
    Ok(())
}

fn unzip(file: File, into: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(file)?;
    let mut left = MAX_BYTES;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        if entry.is_dir() || entry.is_symlink() {
            continue;
        }
        let Some(name) = entry.enclosed_name().as_deref().and_then(flat_name) else { continue };
        save(&mut entry, &into.join(name), &mut left)?;
    }
    Ok(())
}

fn untar(file: File, into: &Path) -> Result<()> {
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(io::BufReader::new(file)));
    let mut left = MAX_BYTES;
    for entry in tar.entries()? {
        let mut entry = entry?;
        let Some(name) = flat_name(&entry.path()?) else { continue };
        let target = into.join(&name);
        let kind = entry.header().entry_type();
        if kind.is_file() {
            // A link of that name must not be written through.
            let _ = std::fs::remove_file(&target);
            save(&mut entry, &target, &mut left)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = entry.header().mode().unwrap_or(0o644) & 0o755;
                std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode | 0o600))?;
            }
        } else if kind.is_symlink() {
            // libfoo.so -> libfoo.so.1: only to a neighbour.
            let link = entry.link_name()?.filter(|l| l.components().count() == 1).and_then(|l| flat_name(&l));
            if let Some(_link) = link {
                let _ = std::fs::remove_file(&target);
                #[cfg(unix)]
                std::os::unix::fs::symlink(_link, &target)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn listing(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    }

    #[test]
    fn zip_stays_in_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.zip");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for name in ["Release/whisper-server.exe", "../evil.txt", "/abs.txt", "C:/evil2.txt", "x/../../evil3.txt"] {
            zip.start_file(name, options).unwrap();
            zip.write_all(b"data").unwrap();
        }
        zip.finish().unwrap();
        let out = dir.path().join("out");
        extract(&path, &out).unwrap();
        assert!(listing(&out).contains(&"whisper-server.exe".to_string()));
        assert_eq!(listing(dir.path()), ["a.zip", "out"], "nothing escaped");
    }

    #[test]
    fn tar_stays_in_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.tar.gz");
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(File::create(&path).unwrap(), flate2::Compression::fast()));
        for name in ["llama-b1/llama-server", "xx/evil.txt"] {
            let mut header = tar::Header::new_gnu();
            header.set_size(4);
            header.set_mode(0o755);
            header.set_path(name).unwrap();
            if name.starts_with("xx") {
                // The library refuses to write "..", an attacker wouldn't.
                header.as_old_mut().name[..11].copy_from_slice(b"../evil.txt");
            }
            header.set_cksum();
            tar.append(&header, &b"data"[..]).unwrap();
        }
        let mut link = tar::Header::new_gnu();
        link.set_entry_type(tar::EntryType::Symlink);
        link.set_size(0);
        tar.append_link(&mut link, "llama-b1/lib.so", "../../etc/passwd").unwrap();
        tar.into_inner().unwrap().finish().unwrap();
        let out = dir.path().join("out");
        extract(&path, &out).unwrap();
        assert_eq!(listing(&out), ["llama-server"]);
        assert_eq!(listing(dir.path()), ["a.tar.gz", "out"]);
        std::fs::write(&path, b"not an archive").unwrap();
        assert!(extract(&path, &out).is_err());
    }
}
