//! RadioReference's public pages: a county's radio systems and one system's talkgroups.
//!
//! Only what a person asks for with a click, one page at a time, no faster than their robots.txt asks, and kept for a day.
//! When the site says no, that's the answer: nothing here tries to get around it.

use super::{Parsed, TalkgroupImport, page};
use anyhow::{Context, Result, bail};
use scraper::{ElementRef, Html, Selector};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

const SITE: &str = "https://www.radioreference.com";
/// robots.txt asks for a second between pages.
const BETWEEN_PAGES: Duration = Duration::from_millis(1100);
const KEEP: Duration = Duration::from_secs(24 * 3600);
const MOST_KEPT: usize = 40;

static LAST: tokio::sync::Mutex<Option<Instant>> = tokio::sync::Mutex::const_new(None);
/// Address or ZIP code -> (when, final address, page).
type Kept = HashMap<String, (Instant, String, String)>;
static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(Mutex::default);

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebSystem {
    pub sid: i64,
    pub name: String,
    /// "Project 25 Phase II"
    pub kind: String,
    pub city: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Area {
    /// "Washington County, Maryland"
    pub name: String,
    pub systems: Vec<WebSystem>,
}

/// The radio systems of the county a ZIP code is in, likeliest first.
pub async fn area(zip: &str) -> Result<Area> {
    let zip = zip.trim();
    if zip.len() != 5 || !zip.bytes().all(|b| b.is_ascii_digit()) {
        bail!("Enter a five-digit ZIP code.");
    }
    let (address, _) = get("/db/search/", Some(zip)).await?;
    let county: i64 = address.split("/ctid/").nth(1).and_then(|r| r.split(['/', '?', '#']).next()).and_then(|n| n.parse().ok()).context("RadioReference doesn't know that ZIP code.")?;
    let (_, html) = get(&format!("/db/browse/ctid/{county}/trs"), None).await?;
    Ok(systems(&html))
}

pub async fn talkgroups(sid: i64) -> Result<TalkgroupImport> {
    let (_, html) = get(&format!("/db/sid/{sid}"), None).await?;
    let mut system = page::parse(&text_of(&html)).and_then(|p| p.systems.into_iter().next()).context("RadioReference lists no talkgroups for that system.")?;
    system.fill_areas();
    Ok(system)
}

async fn get(path: &str, zip: Option<&str>) -> Result<(String, String)> {
    let key = zip.map_or_else(|| path.to_string(), |z| format!("zip {z}"));
    let kept = || KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&key).filter(|k| k.0.elapsed() < KEEP).map(|k| (k.1.clone(), k.2.clone()));
    if let Some(k) = kept() {
        return Ok(k);
    }
    let mut last = LAST.lock().await;
    if let Some(k) = kept() {
        return Ok(k);
    }
    if let Some(wait) = last.and_then(|l| BETWEEN_PAGES.checked_sub(l.elapsed())) {
        tokio::time::sleep(wait).await;
    }
    let http = reqwest::Client::builder().user_agent(concat!("scanner-map/", env!("CARGO_PKG_VERSION"))).timeout(Duration::from_secs(30)).build()?;
    let url = format!("{SITE}{path}");
    let request = match zip { Some(z) => http.post(url).form(&[("zip", z)]), None => http.get(url) };
    let response = request.send().await;
    *last = Some(Instant::now());
    let response = response.map_err(reqwest::Error::without_url).context("Couldn't reach RadioReference. Check the internet connection")?;
    match response.status().as_u16() {
        200..=299 => {}
        404 => bail!("RadioReference has no such page."),
        code => bail!("RadioReference isn't answering Scanner Map right now ({code}). Try again later, or use a list you have."),
    }
    let address = response.url().to_string();
    let html = response.text().await.map_err(reqwest::Error::without_url).context("RadioReference's answer broke off. Try again")?;
    let mut all = KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    all.retain(|_, k| k.0.elapsed() < KEEP);
    if all.len() >= MOST_KEPT {
        all.clear();
    }
    all.insert(key, (Instant::now(), address.clone(), html.clone()));
    Ok((address, html))
}

fn select(css: &str) -> Selector {
    Selector::parse(css).expect("the selectors here are fixed")
}
fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
/// Its text without the badges in it.
fn text(e: ElementRef) -> String {
    fn collect(e: ElementRef, out: &mut String) {
        for node in e.children() {
            if let Some(t) = node.value().as_text() {
                out.push_str(t);
            } else if let Some(child) = ElementRef::wrap(node)
                && !child.value().classes().any(|c| c == "rrdb-tgbadge") && !matches!(child.value().name(), "script" | "style" | "button") {
                out.push(' ');
                collect(child, out);
                out.push(' ');
            }
        }
    }
    let mut out = String::new();
    collect(e, &mut out);
    tidy(&out)
}

fn systems(html: &str) -> Area {
    let doc = Html::parse_document(html);
    let title = doc.select(&select("title")).next().map(text).unwrap_or_default();
    let name = title.split(" (").next().unwrap_or_default().trim_end_matches("Trunked Systems").trim().to_string();
    let mut list: Vec<WebSystem> = doc.select(&select("tr")).filter_map(|row| {
        let cells: Vec<ElementRef> = row.select(&select("td")).collect();
        let link = cells.first()?.select(&select("a")).next()?;
        let sid = link.value().attr("href")?.split("/db/sid/").nth(1)?.parse().ok()?;
        let cell = |i: usize| cells.get(i).map(|c| text(*c)).unwrap_or_default();
        Some(WebSystem { sid, name: text(link), kind: cell(1), city: cell(2) })
    }).collect();
    // The county's own system, then other digital public safety ones, then taxis and shops.
    let county = name.split([',', ' ']).next().unwrap_or_default().to_lowercase();
    list.sort_by_cached_key(|s| (!s.name.to_lowercase().contains(&county), !s.kind.starts_with("Project 25"), s.name.to_lowercase()));
    Area { name, systems: list }
}

/// Any web page as lines of tab-separated cells with its headings between, as if copied from a browser.
fn text_of(html: &str) -> String {
    let doc = Html::parse_document(html);
    let named = doc.select(&select("[data-tgcname]")).next().is_some();
    let mut out = String::new();
    for e in doc.select(&select("[data-tgcname], h1, h2, h3, h4, h5, h6, caption, tr")) {
        if let Some(category) = e.value().attr("data-tgcname") {
            out.push_str(&format!("{}\tCopy\n", tidy(category)));
        } else if e.value().name() != "tr" {
            if !named {
                out.push_str(&text(e));
                out.push('\n');
            }
        } else {
            let mut cells: Vec<String> = e.children().filter_map(ElementRef::wrap).filter(|c| matches!(c.value().name(), "td" | "th")).map(text).collect();
            // Systems without a hex column show the number their own way; the row itself always has it plain.
            if let Some(id) = e.value().attr("data-tgdec").and_then(|d| d.parse::<i64>().ok())
                && !cells.get(1).is_some_and(|h| i64::from_str_radix(h, 16) == Ok(id)) && !cells.is_empty() {
                let number_cells = 1 + usize::from(cells.get(1).is_some_and(|c| c.contains('-') && c.chars().all(|c| c.is_ascii_digit() || c == '-')));
                cells.splice(..number_cells.min(cells.len()), [id.to_string(), format!("{id:x}")]);
            }
            out.push_str(&cells.join("\t"));
            out.push('\n');
        }
    }
    out
}

/// A page someone saved from their browser.
pub(super) fn parse_saved(html: &str, name: &str) -> Parsed {
    let text = text_of(html);
    page::parse(&text).unwrap_or_else(|| super::table::parse(&text, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_countys_systems_likeliest_first() {
        let row = |sid: i64, name: &str, kind: &str| format!("<tr><td><a href='/db/sid/{sid}'>{name}</a></td><td nowrap>{kind}</td><td>Various</td></tr>");
        let a = systems(&format!("<title>Sample County, Maryland (MD) Trunked Systems</title><table>{}{}{}</table>", row(1, "Acme Taxi", "LTR Standard"), row(2, "Power Co", "Project 25 Phase I"), row(3, "Sample County", "Project 25 Phase II")));
        assert_eq!((a.name.as_str(), a.systems.iter().map(|s| s.sid).collect::<Vec<_>>()), ("Sample County, Maryland", vec![3, 2, 1]));
    }

    #[test]
    fn a_systems_page() {
        let html = r#"<table><tr><th>System Name:</th><td> Sample County </td></tr></table>
            <a data-tgcname="Sheriff&#039;s Office"></a><h5>Sheriff's Office <button>Copy</button></h5><p>Meet on 101.</p>
            <table><tr><th>DEC&nbsp;</th><th>HEX</th><th>Mode</th><th>Alpha Tag</th><th>Description</th><th>Tag</th></tr>
            <tr data-tgdec="201"><td><a href="x">201</a><span class="rrdb-tgbadge x"><span class="dot"></span>Online</span></td><td>c9</td><td>D <span class="rrdb-tgbadge">Enc</span></td><td>SO Disp</td><td>Dispatch</td><td><span>Law Dispatch</span></td></tr>
            <tr data-tgdec="395"><td>03-011</td><td>D</td><td>SO Car</td><td>Car to car</td><td>Law Talk</td></tr></table>"#;
        let p = parse_saved(html, "saved.html");
        let s = &p.systems[0];
        let t: Vec<_> = s.talkgroups.iter().map(|t| (t.tgid, t.label.as_str(), t.name.as_str(), t.tag.as_str(), t.group.as_str())).collect();
        assert_eq!((s.system_name.as_str(), t), ("Sample County", vec![(201, "SO Disp", "Dispatch", "Law Dispatch", "Sheriff's Office"), (395, "SO Car", "Car to car", "Law Talk", "Sheriff's Office")]));
    }

    #[tokio::test]
    #[ignore = "asks RadioReference"]
    async fn the_real_site() {
        let a = area("21740").await.unwrap();
        println!("{} {:?}", a.name, a.systems);
        let t = talkgroups(a.systems[0].sid).await.unwrap();
        println!("{} {}", t.system_name, t.talkgroups.len());
        assert!(a.name.starts_with("Washington") && t.talkgroups.len() > 100);
        let start = Instant::now();
        talkgroups(a.systems[0].sid).await.unwrap();
        assert!(start.elapsed() < Duration::from_secs(1), "the second time it's remembered");
    }
}
