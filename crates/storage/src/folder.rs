//! Audio in a folder: on this computer, a second disk or a NAS.

use crate::Trouble;
use crate::paths::inside;
use bytes::Bytes;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

/// Left in chosen folders. Without it a disk that isn't connected looks like an empty folder,
/// and recordings would end up underneath it.
const MARK: &str = "scanner-map-audio.txt";
const MARK_TEXT: &str = "Scanner Map keeps recordings in this folder. This file tells it that the right disk is connected; please leave it here.\r\n";

/// Whether the folder is there. `known` means it has been used before, so it isn't made again.
pub(crate) fn check(root: &Path, known: bool) -> Result<(), Trouble> {
    match std::fs::metadata(root.join(MARK)) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound && !known => mark(root),
        Err(e) if e.kind() == ErrorKind::NotFound => Err(Trouble::Away(format!("{} isn't there, or its disk isn't connected. If it's the right folder, press Test in Settings > Storage.", root.display()))),
        Err(e) => Err(away(root, &e)),
    }
}
pub(crate) fn mark(root: &Path) -> Result<(), Trouble> {
    std::fs::create_dir_all(root).and_then(|()| std::fs::write(root.join(MARK), MARK_TEXT)).map_err(|e| away(root, &e))
}
fn away(root: &Path, e: &std::io::Error) -> Trouble {
    Trouble::Away(format!("{} can't be used: {e}", root.display()))
}

pub(crate) fn find(root: &Path, rel: &str) -> Result<(PathBuf, u64), Trouble> {
    let path = inside(root, rel).ok_or(Trouble::Missing)?;
    match std::fs::metadata(&path) {
        Ok(m) if m.is_file() => Ok((path, m.len())),
        Ok(_) => Err(Trouble::Missing),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Err(Trouble::Missing),
        Err(e) => Err(away(root, &e)),
    }
}

/// Written beside, then swapped in, so half a file never counts as a recording.
pub(crate) fn write(root: &Path, rel: &str, data: &[u8]) -> Result<(), Trouble> {
    put(root, rel, data, false)
}
/// For moves: on the disk for sure and read back before it counts, as the old copy is deleted afterwards.
pub(crate) fn write_verified(root: &Path, rel: &str, data: &[u8]) -> Result<(), Trouble> {
    put(root, rel, data, true)
}
fn put(root: &Path, rel: &str, data: &[u8], verify: bool) -> Result<(), Trouble> {
    let path = inside(root, rel).ok_or_else(|| Trouble::Away(format!("\"{rel}\" isn't a name for a recording")))?;
    let tmp = path.with_extension("part");
    let go = || {
        path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        if verify {
            f.sync_all()?;
            drop(f);
            if std::fs::read(&tmp)? != data {
                return Err(std::io::Error::other("it gave back something else than was written"));
            }
        }
        std::fs::rename(&tmp, &path)
    };
    go().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        away(root, &e)
    })
}

pub(crate) fn read(path: &Path) -> Result<Bytes, Trouble> {
    std::fs::read(path).map(Bytes::from).map_err(|e| if e.kind() == ErrorKind::NotFound { Trouble::Missing } else { away(path, &e) })
}

/// Fine when it's gone already. Day, month and year folders go once they're empty.
pub(crate) fn delete(root: &Path, rel: &str) -> Result<(), Trouble> {
    let Some(path) = inside(root, rel) else { return Ok(()) };
    match std::fs::remove_file(&path) {
        Err(e) if !matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => return Err(away(root, &e)),
        _ => {}
    }
    // A folder with anything in it refuses.
    path.ancestors().skip(1).take_while(|p| *p != root && p.starts_with(root)).take_while(|p| std::fs::remove_dir(p).is_ok()).for_each(drop);
    Ok(())
}

pub(crate) fn free(root: &Path) -> Option<u64> {
    let there = root.ancestors().find(|p| p.exists())?;
    fs4::available_space(there).ok()
}

/// Writes, reads and deletes a small file.
pub(crate) fn test(root: &Path) -> Result<(), Trouble> {
    let probe = root.join(format!("scanner-map-test-{:08x}.tmp", rand::random::<u32>()));
    let go = || {
        std::fs::create_dir_all(root)?;
        std::fs::write(&probe, b"test")?;
        let same = std::fs::read(&probe)? == b"test";
        std::fs::remove_file(&probe)?;
        if same { Ok(()) } else { Err(std::io::Error::other("it gave back something else than was written")) }
    };
    go().map_err(|e| away(root, &e))
}

/// Whether the same file also has a name elsewhere, as audio brought over from 2.0 does. Deleting ours frees nothing then.
pub(crate) fn has_other_names(path: &Path) -> bool {
    #[cfg(windows)]
    let names = winapi_util::Handle::from_path(path).and_then(|h| winapi_util::file::information(&h)).map(|i| i.number_of_links());
    #[cfg(unix)]
    let names = std::fs::metadata(path).map(|m| std::os::unix::fs::MetadataExt::nlink(&m));
    names.is_ok_and(|n| n > 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_that_is_not_connected_is_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let nas = dir.path().join("nas");
        check(&nas, false).unwrap();
        assert!(check(&nas, true).is_ok());
        std::fs::remove_file(nas.join(MARK)).unwrap();
        assert!(matches!(check(&nas, true), Err(Trouble::Away(_))), "the folder is there, but empty: only the mount point");
        std::fs::remove_dir(&nas).unwrap();
        assert!(check(&nas, true).is_err() && !nas.exists(), "it isn't made again");
    }

    #[test]
    fn files_come_and_go_with_their_folders() {
        let dir = tempfile::tempdir().unwrap();
        write_verified(dir.path(), "2026/01/02/a.mp3", b"abc").unwrap();
        write_verified(dir.path(), "2026/02/02/b.mp3", b"abc").unwrap();
        assert_eq!(find(dir.path(), "2026/01/02/a.mp3").unwrap().1, 3);
        delete(dir.path(), "2026/01/02/a.mp3").unwrap();
        delete(dir.path(), "2026/01/02/a.mp3").unwrap();
        assert!(!dir.path().join("2026/01").exists() && dir.path().join("2026/02/02/b.mp3").exists());
        assert!(matches!(find(dir.path(), "2026/01/02/a.mp3"), Err(Trouble::Missing)));
        assert!(write(dir.path(), "../x.mp3", b"").is_err());
        test(&dir.path().join("new")).unwrap();
    }
}
