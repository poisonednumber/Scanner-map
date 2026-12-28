//! Where recordings are and were. After the settings change, older recordings still play from where they are,
//! until a move has brought them over.

use crate::bucket;
use serde::{Deserialize, Serialize};
use sm_core::config::{S3, Storage};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Known {
    /// Folder and bucket used last.
    folder: Option<PathBuf>,
    bucket: Option<S3>,
    pub(crate) earlier_folders: Vec<PathBuf>,
    pub(crate) earlier_buckets: Vec<S3>,
    /// Folders that carry our mark.
    marked: Vec<PathBuf>,
}

/// Where the settings want recordings. There's always at least one of the two.
#[derive(Clone, PartialEq)]
pub(crate) struct Wanted {
    pub(crate) folder: Option<PathBuf>,
    pub(crate) bucket: Option<S3>,
}

pub(crate) fn wanted(s: &Storage, inbox: &Path) -> Wanted {
    let bucket = has_bucket(s).then(|| s.s3.clone()).filter(|_| matches!(s.place.as_str(), "s3" | "both"));
    let folder = (bucket.is_none() || s.place == "both").then(|| audio_folder(s, inbox));
    Wanted { folder, bucket }
}
pub(crate) fn has_bucket(s: &Storage) -> bool {
    !s.s3.bucket.trim().is_empty()
}
fn audio_folder(s: &Storage, inbox: &Path) -> PathBuf {
    let set = s.audio_folder.trim();
    // Only whole paths: "audio" would depend on where the program was started.
    if set.is_empty() || !Path::new(set).is_absolute() { inbox.into() } else { set.into() }
}

impl Known {
    /// Takes note of changed settings; true when there's something new to save.
    pub(crate) fn follow(&mut self, s: &Storage, inbox: &Path) -> bool {
        let before = self.clone();
        let w = wanted(s, inbox);
        let folder = w.folder.filter(|f| f != inbox);
        if self.folder != folder {
            self.earlier_folders.extend(std::mem::replace(&mut self.folder, folder.clone()));
        }
        self.earlier_folders.retain(|f| Some(f) != folder.as_ref());
        // A bucket with calls in it stays known when S3 is switched off, and its keys with it.
        let used = has_bucket(s).then(|| s.s3.clone()).filter(|_| w.bucket.is_some() || self.bucket.is_some());
        match (&self.bucket, &used) {
            (Some(old), Some(new)) if !bucket::same_place(old, new) => self.earlier_buckets.push(old.clone()),
            (Some(old), None) => self.earlier_buckets.push(old.clone()),
            _ => {}
        }
        self.earlier_buckets.retain(|b| !used.as_ref().is_some_and(|u| bucket::same_place(b, u)));
        let mut seen = std::collections::HashSet::new();
        self.earlier_buckets.retain(|b| seen.insert(bucket::id(b)));
        self.bucket = used;
        *self != before
    }
    /// The bucket in the settings, also when it isn't used for new calls any more.
    pub(crate) fn bucket(&self) -> Option<&S3> {
        self.bucket.as_ref()
    }
    pub(crate) fn is_marked(&self, f: &Path) -> bool {
        self.marked.iter().any(|m| m == f)
    }
    pub(crate) fn mark(&mut self, f: &Path) {
        if !self.is_marked(f) {
            self.marked.push(f.into());
        }
    }
    pub(crate) fn forget_earlier(&mut self) {
        self.earlier_folders.clear();
        self.earlier_buckets.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earlier_places_are_remembered_once() {
        let inbox = Path::new("inbox");
        let (a, b) = (std::env::temp_dir().join("a"), std::env::temp_dir().join("b"));
        let set = |folder: &Path, place: &str, bucket: &str| Storage { audio_folder: folder.to_string_lossy().into(), place: place.into(), s3: S3 { bucket: bucket.into(), ..Default::default() }, ..Default::default() };
        let mut k = Known::default();
        assert!(!k.follow(&Storage::default(), inbox));
        for (s, folders, buckets) in [(set(&a, "local", "x"), 0, 0), (set(&b, "both", "one"), 1, 0), (set(&a, "s3", "two"), 2, 1), (set(&b, "local", "two"), 1, 1), (set(&b, "local", ""), 1, 2), (set(&b, "s3", "one"), 2, 1)] {
            k.follow(&s, inbox);
            assert_eq!((k.earlier_folders.len(), k.earlier_buckets.len()), (folders, buckets), "{} {} {}", s.place, s.audio_folder, s.s3.bucket);
        }
        assert!(wanted(&set(&a, "s3", ""), inbox).bucket.is_none(), "without a bucket everything stays here");
        assert_eq!(wanted(&Storage { audio_folder: "relative".into(), ..Default::default() }, inbox).folder.unwrap(), inbox);
    }
}
