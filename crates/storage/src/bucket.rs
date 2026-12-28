//! S3 and everything that speaks it: Amazon, MinIO, Backblaze B2, Cloudflare R2, Wasabi.

use crate::Trouble;
use crate::paths::{is_safe, mime};
use bytes::Bytes;
use futures_util::{StreamExt, TryStreamExt, stream::BoxStream};
use object_store::aws::{AmazonS3, AmazonS3Builder};
use object_store::{Attribute, Attributes, BackoffConfig, ClientOptions, GetOptions, GetRange, ObjectStore, ObjectStoreExt, PutOptions, PutPayload, RetryConfig, path::Path};
use sm_core::config::S3;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone)]
pub(crate) struct Bucket {
    s3: Arc<AmazonS3>,
    set: Arc<S3>,
}

/// Same address, bucket and prefix, whatever the keys: the same files.
pub(crate) fn same_place(a: &S3, b: &S3) -> bool {
    id(a) == id(b)
}
pub(crate) fn id(s: &S3) -> String {
    format!("s3 {} {} {}", endpoint(s).unwrap_or_default(), s.bucket.trim(), s.prefix.trim_matches(['/', ' ']))
}
fn endpoint(s: &S3) -> Option<String> {
    let e = s.endpoint.trim().trim_end_matches('/');
    (!e.is_empty()).then(|| if e.contains("://") { e.to_string() } else { format!("https://{e}") })
}
/// Most services put it in the address, and refuse any other.
fn region(s: &S3) -> String {
    let given = s.region.trim();
    if !given.is_empty() {
        return given.into();
    }
    let host = endpoint(s).and_then(|e| Some(e.split_once("://")?.1.to_string())).unwrap_or_default();
    let parts: Vec<&str> = host.split('.').collect();
    match parts[..] {
        [.., "r2", "cloudflarestorage", "com"] => "auto".into(),
        ["s3", region, "backblazeb2" | "wasabisys" | "amazonaws", "com"] => region.into(),
        _ => "us-east-1".into(),
    }
}

impl Bucket {
    pub(crate) fn new(set: &S3) -> Result<Self, Trouble> {
        let options = ClientOptions::new().with_connect_timeout(Duration::from_secs(5)).with_timeout(Duration::from_secs(60)).with_allow_http(true);
        // The store waits and tries again itself, so requests only bridge a hiccup.
        let retry = RetryConfig { backoff: BackoffConfig { init_backoff: Duration::from_millis(200), max_backoff: Duration::from_secs(2), base: 2.0 }, max_retries: 2, retry_timeout: Duration::from_secs(15) };
        let mut b = AmazonS3Builder::new().with_bucket_name(set.bucket.trim()).with_region(region(set)).with_access_key_id(set.access_key.trim())
            .with_secret_access_key(set.secret_key.trim()).with_client_options(options).with_retry(retry)
            // Not every service knows how to delete several at once, and some say "not found" to it.
            .with_disable_bulk_delete(true);
        if let Some(e) = endpoint(set) {
            b = b.with_endpoint(e);
        }
        let s3 = b.build().map_err(|e| Trouble::Away(format!("The S3 settings don't work: {}", scrub(set, &e.to_string()))))?;
        Ok(Self { s3: Arc::new(s3), set: Arc::new(set.clone()) })
    }

    fn key(&self, rel: &str) -> Result<Path, Trouble> {
        if !is_safe(rel) {
            return Err(Trouble::Missing);
        }
        let prefix = self.set.prefix.trim_matches(['/', ' ']);
        Ok(Path::from(if prefix.is_empty() { rel.to_string() } else { format!("{prefix}/{rel}") }))
    }

    /// Stores it and asks for the size afterwards. The request is signed with the content's SHA-256,
    /// so the service refuses what was damaged on the way.
    pub(crate) async fn put(&self, rel: &str, data: Bytes) -> Result<(), Trouble> {
        let key = self.key(rel)?;
        let len = data.len() as u64;
        let attributes = Attributes::from_iter([(Attribute::ContentType, mime(rel))]);
        self.s3.put_opts(&key, PutPayload::from_bytes(data), PutOptions { attributes, ..Default::default() }).await.map_err(|e| self.trouble(e, true))?;
        let there = self.s3.head(&key).await.map_err(|e| self.trouble(e, true))?.size;
        if there == len { Ok(()) } else { Err(Trouble::Away(format!("The bucket kept {there} of {len} bytes."))) }
    }

    pub(crate) async fn size(&self, rel: &str) -> Result<u64, Trouble> {
        Ok(self.s3.head(&self.key(rel)?).await.map_err(|e| self.trouble(e, false))?.size)
    }

    /// The size, and the content when it's no longer than `most`.
    pub(crate) async fn get(&self, rel: &str, most: u64) -> Result<(u64, Option<Bytes>), Trouble> {
        let r = self.s3.get(&self.key(rel)?).await.map_err(|e| self.trouble(e, false))?;
        let size = r.meta.size;
        if size > most {
            return Ok((size, None));
        }
        Ok((size, Some(r.bytes().await.map_err(|e| self.trouble(e, false))?)))
    }

    pub(crate) async fn range(&self, rel: &str, start: u64, len: u64) -> Result<BoxStream<'static, std::io::Result<Bytes>>, Trouble> {
        let o = GetOptions { range: Some(GetRange::Bounded(start..start + len)), ..Default::default() };
        let r = self.s3.get_opts(&self.key(rel)?, o).await.map_err(|e| self.trouble(e, false))?;
        // No details: this ends up at a browser.
        Ok(r.into_stream().map_err(|_| std::io::Error::other("the storage stopped answering")).boxed())
    }

    pub(crate) async fn delete(&self, rel: &str) -> Result<(), Trouble> {
        match self.s3.delete(&self.key(rel)?).await.map_err(|e| self.trouble(e, false)) {
            Err(Trouble::Missing) => Ok(()),
            r => r,
        }
    }

    /// Everything the app will ever do there, with a small file.
    pub(crate) async fn test(&self) -> Result<Duration, Trouble> {
        let start = std::time::Instant::now();
        let rel = format!("scanner-map-test/{:08x}.wav", rand::random::<u32>());
        self.put(&rel, Bytes::from_static(b"Scanner Map test")).await?;
        let took = start.elapsed();
        let back: Bytes = self.range(&rel, 8, 3).await?.try_collect::<Vec<_>>().await.map_err(|e| Trouble::Away(e.to_string()))?.concat().into();
        let gone = match self.delete(&rel).await {
            Ok(()) => match self.size(&rel).await {
                Err(Trouble::Missing) => Ok(()),
                Ok(_) => Err(Trouble::Away("it's still there afterwards".into())),
                Err(e) => Err(e),
            },
            e => e,
        };
        if &back[..] != b"Map" {
            return Err(Trouble::Away("The bucket doesn't answer requests for part of a file, which playing in a browser needs.".into()));
        }
        gone.map_err(|e| Trouble::Away(format!("Saving works, but deleting doesn't, so old audio would stay forever. Let the key delete objects too. ({e})")))?;
        Ok(took)
    }

    /// What went wrong, in words, and without the keys.
    fn trouble(&self, e: object_store::Error, writing: bool) -> Trouble {
        let text = causes(&e);
        let s = &self.set;
        let at = endpoint(s).unwrap_or_else(|| "Amazon".into());
        if text.contains("NoSuchBucket") || (writing && matches!(e, object_store::Error::NotFound { .. })) {
            return Trouble::Away(format!("There's no bucket called \"{}\" at {at}.", s.bucket));
        }
        if matches!(e, object_store::Error::NotFound { .. }) {
            return Trouble::Missing;
        }
        let refused = matches!(e, object_store::Error::PermissionDenied { .. } | object_store::Error::Unauthenticated { .. });
        Trouble::Away(if text.contains("RequestTimeTooSkewed") {
            "The bucket refuses requests because this computer's clock is wrong.".into()
        } else if text.contains("SignatureDoesNotMatch") || text.contains("InvalidAccessKeyId") {
            "The access key or secret key is wrong.".into()
        } else if text.contains("PermanentRedirect") || text.contains("AuthorizationHeaderMalformed") || text.contains("301 Moved") {
            format!("The bucket is in another region than \"{}\".", region(s))
        } else if refused {
            "The keys were refused, or may not read, write and delete in this bucket.".into()
        } else if text.contains("error sending request") || text.contains("timed out") || text.contains("tcp connect") {
            format!("Nothing answered at {at}.")
        } else {
            format!("The bucket said no: {}", scrub(s, &text).chars().take(300).collect::<String>())
        })
    }
}

/// The whole chain, down to what the service wrote.
fn causes(e: &object_store::Error) -> String {
    let mut text = e.to_string();
    let mut next = std::error::Error::source(e);
    while let Some(s) = next {
        text = format!("{text}: {s}");
        next = s.source();
    }
    text
}
fn scrub(s: &S3, text: &str) -> String {
    [&s.secret_key, &s.access_key].into_iter().filter(|k| !k.trim().is_empty()).fold(text.to_string(), |t, k| t.replace(k.trim(), "…"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_come_from_the_address() {
        let at = |endpoint: &str, r: &str| region(&S3 { endpoint: endpoint.into(), region: r.into(), ..Default::default() });
        assert_eq!(at("https://s3.us-west-004.backblazeb2.com", ""), "us-west-004");
        assert_eq!(at("s3.eu-central-1.wasabisys.com/", ""), "eu-central-1");
        assert_eq!(at("https://abc.r2.cloudflarestorage.com", ""), "auto");
        assert_eq!((at("http://10.0.0.5:9000", ""), at("", "eu-west-1")), ("us-east-1".into(), "eu-west-1".into()));
    }

    #[test]
    fn new_keys_are_still_the_same_place() {
        let a = S3 { endpoint: "nas:9000".into(), bucket: "b".into(), prefix: "/x/".into(), access_key: "1".into(), ..Default::default() };
        let b = S3 { endpoint: "https://nas:9000/".into(), prefix: "x".into(), access_key: "2".into(), ..a.clone() };
        assert!(same_place(&a, &b) && !same_place(&a, &S3 { bucket: "c".into(), ..a.clone() }));
    }
}
