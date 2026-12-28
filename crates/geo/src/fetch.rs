//! Downloads for the local street data: Census TIGER files and OpenStreetMap extracts.

use anyhow::{Context, Result, bail};
use std::io::{Seek, Write};
use std::time::Duration;

pub const TIGER_YEARS: [u32; 2] = [2026, 2025];
const OVERPASS: [&str; 3] = [
    "https://overpass-api.de/api/interpreter",
    "https://overpass.kumi.systems/api/interpreter",
    "https://overpass.private.coffee/api/interpreter",
];
/// A tile is split in four at most this many times when a server finds it too big.
const MAX_SPLITS: u32 = 2;

pub fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("scanner-map/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(120))
        .build()
        .unwrap_or_default()
}

/// Fetches `<layer>/tl_<year>_<area>_<layer>.zip` into a temporary file, newest year first.
pub async fn tiger(http: &reqwest::Client, layer: &str, area: &str) -> Result<std::fs::File> {
    let mut last = None;
    for year in TIGER_YEARS {
        let url = format!("https://www2.census.gov/geo/tiger/TIGER{year}/{}/tl_{year}_{area}_{}.zip", layer.to_uppercase(), layer.to_lowercase());
        for attempt in 0..3u64 {
            match save(http, &url).await {
                Ok(Some(f)) => return Ok(f),
                Ok(None) => break,
                Err(e) => last = Some(e),
            }
            tokio::time::sleep(Duration::from_secs(2 + attempt * 5)).await;
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("the Census has no {layer} file for {area}"))).context("couldn't download street data from the Census; check the internet connection and try again")
}

/// None when the file doesn't exist.
async fn save(http: &reqwest::Client, url: &str) -> Result<Option<std::fs::File>> {
    let mut res = http.get(url).send().await?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    res = res.error_for_status()?;
    let (want, mut got) = (res.content_length(), 0u64);
    let mut f = tempfile::tempfile()?;
    while let Some(chunk) = res.chunk().await? {
        got += chunk.len() as u64;
        f.write_all(&chunk)?;
    }
    if want.is_some_and(|w| w != got) {
        bail!("the download stopped early");
    }
    f.rewind()?;
    Ok(Some(f))
}

/// Runs an Overpass query over [w, s, e, n], splitting the box when it is too much for the servers.
/// `{b}` in the body is replaced by the box. Returns one answer per tile.
pub async fn overpass(http: &reqwest::Client, header: &str, body: &str, bbox: [f64; 4]) -> Result<Vec<String>> {
    let mut todo = vec![(bbox, 0)];
    let mut out = vec![];
    while let Some((b, splits)) = todo.pop() {
        let q = format!("{header}{}", body.replace("{b}", &format!("{:.5},{:.5},{:.5},{:.5}", b[1], b[0], b[3], b[2])));
        match ask(http, &q).await {
            Ok(text) => out.push(text),
            Err(e) if splits < MAX_SPLITS => {
                tracing::info!("map data tile was refused ({e:#}); trying smaller ones");
                let (x, y) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
                todo.extend([[b[0], b[1], x, y], [x, b[1], b[2], y], [b[0], y, x, b[3]], [x, y, b[2], b[3]]].map(|t| (t, splits + 1)));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

async fn ask(http: &reqwest::Client, query: &str) -> Result<String> {
    let mut last = anyhow::anyhow!("no map data server answered");
    for round in 0..2u64 {
        for url in OVERPASS {
            match try_one(http, url, query).await {
                Ok(t) => return Ok(t),
                Err(e) => last = e,
            }
        }
        tokio::time::sleep(Duration::from_secs(5 + 15 * round)).await;
    }
    Err(last)
}

async fn try_one(http: &reqwest::Client, url: &str, query: &str) -> Result<String> {
    let res = http.post(url).timeout(Duration::from_secs(300)).form(&[("data", query)]).send().await?;
    if !res.status().is_success() {
        bail!("{} from {url}", res.status());
    }
    let text = res.text().await?;
    // Overpass reports running out of time or memory inside a normal answer.
    let tail = &text[text.floor_char_boundary(text.len().saturating_sub(600))..];
    if tail.contains("runtime error") || text.trim_start().starts_with('<') {
        bail!("{url} ran out of time");
    }
    Ok(text)
}
