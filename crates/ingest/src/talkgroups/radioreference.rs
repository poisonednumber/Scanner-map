//! RadioReference's official web service, with the person's own premium login.
//! The login is used for the request and never stored or logged.

use super::{TalkgroupImport, TgRow};
use anyhow::{Context, Result, bail};
use quick_xml::Reader;
use quick_xml::escape::escape;
use quick_xml::events::Event;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt::Write;
use std::time::Duration;

const ENDPOINT: &str = "https://api.radioreference.com/soap2/index.php";
const NAMESPACE: &str = "http://api.radioreference.com/soap2";
const UNITED_STATES: i64 = 1;

#[derive(Clone)]
pub struct RadioReference {
    http: reqwest::Client,
    username: String,
    password: String,
    app_key: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Place {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RrSystem {
    pub sid: i64,
    pub name: String,
    pub city: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Zip {
    pub city: String,
    pub state_id: i64,
    pub county_id: i64,
    pub lat: f64,
    pub lon: f64,
}

/// The key RadioReference gave this program, when it was built with one.
pub fn built_in_app_key() -> Option<&'static str> {
    option_env!("SM_RADIOREFERENCE_APP_KEY").filter(|k| !k.is_empty())
}

impl RadioReference {
    /// `app_key` empty uses the built-in one.
    pub fn new(username: &str, password: &str, app_key: &str) -> Result<Self> {
        let app_key = Some(app_key.trim()).filter(|k| !k.is_empty()).or(built_in_app_key());
        let app_key = app_key.context("RadioReference needs an application key. Request one for free on their website (Developer API) and enter it, or download the talkgroups as CSV there and import the file.")?;
        if username.trim().is_empty() || password.is_empty() {
            bail!("Enter your RadioReference user name and password. A premium account is needed.");
        }
        let http = reqwest::Client::builder().user_agent("scanner-map").timeout(Duration::from_secs(60)).build()?;
        Ok(Self { http, username: username.trim().into(), password: password.into(), app_key: app_key.into() })
    }

    pub async fn states(&self) -> Result<Vec<Place>> {
        let r = self.call("getCountryInfo", &[("coid", UNITED_STATES)]).await?;
        Ok(r.list("stateList").iter().map(|s| Place { id: s.int("stid"), name: s.text("stateName") }).collect())
    }
    pub async fn counties(&self, state_id: i64) -> Result<Vec<Place>> {
        let r = self.call("getStateInfo", &[("stid", state_id)]).await?;
        Ok(r.list("countyList").iter().map(|s| Place { id: s.int("ctid"), name: s.text("countyName") }).collect())
    }
    pub async fn zip(&self, zip: &str) -> Result<Zip> {
        let zip: i64 = zip.trim().get(..5).and_then(|z| z.parse().ok()).context("Enter a five-digit ZIP code.")?;
        let r = self.call("getZipcodeInfo", &[("zipcode", zip)]).await?;
        let found = Zip { city: r.text("city"), state_id: r.int("stid"), county_id: r.int("ctid"), lat: r.text("lat").parse().unwrap_or(0.0), lon: r.text("lon").parse().unwrap_or(0.0) };
        if found.county_id == 0 {
            bail!("RadioReference doesn't know that ZIP code.");
        }
        Ok(found)
    }
    /// Trunked systems used in a county, including statewide ones listed there.
    pub async fn systems(&self, county_id: i64) -> Result<Vec<RrSystem>> {
        let r = self.call("getCountyInfo", &[("ctid", county_id)]).await?;
        Ok(r.list("trsList").iter().map(|s| RrSystem { sid: s.int("sid"), name: s.text("sName"), city: s.text("sCity") }).collect())
    }
    pub async fn talkgroups(&self, sid: i64) -> Result<TalkgroupImport> {
        // One at a time: it is a shared service.
        let details = self.call("getTrsDetails", &[("sid", sid)]).await?;
        let categories = self.call("getTrsTalkgroupCats", &[("sid", sid)]).await?;
        let rows = self.call("getTrsTalkgroups", &[("sid", sid), ("tgCid", 0), ("tgTag", 0), ("tgDec", 0)]).await?;
        Ok(import(&details, &categories, &rows))
    }

    async fn call(&self, method: &str, args: &[(&str, i64)]) -> Result<Node> {
        let mut body = String::new();
        for (name, value) in args {
            write!(body, r#"<{name} xsi:type="xsd:int">{value}</{name}>"#)?;
        }
        body.push_str("<authInfo>");
        for (name, value) in [("username", self.username.as_str()), ("password", &self.password), ("appKey", &self.app_key), ("version", "latest"), ("style", "rpc")] {
            write!(body, r#"<{name} xsi:type="xsd:string">{}</{name}>"#, escape(value))?;
        }
        body.push_str("</authInfo>");
        let envelope = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/" xmlns:xsd="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:tns="{NAMESPACE}"><soap:Body soap:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/"><tns:{method}>{body}</tns:{method}></soap:Body></soap:Envelope>"#
        );
        let response = self.http.post(ENDPOINT).header("Content-Type", "text/xml; charset=utf-8").header("SOAPAction", format!("\"{NAMESPACE}#{method}\"")).body(envelope).send().await
            .map_err(reqwest::Error::without_url).context("Couldn't reach RadioReference. Check the internet connection")?;
        let status = response.status();
        let text = response.text().await.map_err(reqwest::Error::without_url)?;
        let Ok(root) = parse_xml(&text) else { bail!("RadioReference answered {status} with something unexpected. Try again later.") };
        if let Some(fault) = root.find("Fault") {
            bail!("RadioReference said: {}. Check the user name and password, and that the account has premium.", fault.text("faultstring").trim_end_matches('.'));
        }
        root.find("return").cloned().with_context(|| format!("RadioReference answered {status} without any data. Try again later."))
    }
}

fn import(details: &Node, categories: &Node, rows: &Node) -> TalkgroupImport {
    let names: HashMap<i64, String> = categories.children.iter().map(|c| (c.int("tgCid"), c.text("tgCname"))).collect();
    let talkgroups = rows.children.iter().filter(|r| r.int("tgDec") > 0).map(|r| {
        let tag = r.list("tags").first().map(|t| t.text("tagDescr")).unwrap_or_default();
        let (label, name) = (r.text("tgAlpha"), r.text("tgDescr"));
        TgRow::new(r.int("tgDec"), if label.is_empty() { &name } else { &label }, &name, &tag, names.get(&r.int("tgCid")).map_or("", String::as_str))
    }).collect();
    let name = details.text("sName");
    TalkgroupImport { system_key: name.clone(), system_name: name, talkgroups, radios: vec![] }
}

/// Just enough of an XML tree for these answers.
#[derive(Debug, Clone, Default)]
struct Node {
    name: String,
    value: String,
    children: Vec<Node>,
}

impl Node {
    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }
    fn text(&self, name: &str) -> String {
        self.child(name).map(|c| c.value.trim().to_string()).unwrap_or_default()
    }
    fn int(&self, name: &str) -> i64 {
        self.text(name).parse().unwrap_or(0)
    }
    fn list(&self, name: &str) -> &[Node] {
        self.child(name).map_or(&[], |c| &c.children)
    }
    fn find(&self, name: &str) -> Option<&Node> {
        if self.name == name { Some(self) } else { self.children.iter().find_map(|c| c.find(name)) }
    }
}

/// The character an entity such as &amp; stands for; nothing for unknown ones.
pub(super) fn entity(r: &quick_xml::events::BytesRef) -> String {
    let known = r.resolve_char_ref().ok().flatten().map(String::from);
    known.or_else(|| quick_xml::escape::resolve_xml_entity(&r.decode().ok()?).map(String::from)).unwrap_or_default()
}

fn parse_xml(text: &str) -> Result<Node> {
    const MAX_DEPTH: usize = 64;
    let mut reader = Reader::from_str(text);
    let mut open = vec![Node::default()];
    let local = |name: quick_xml::name::LocalName| String::from_utf8_lossy(name.as_ref()).into_owned();
    loop {
        match reader.read_event()? {
            Event::Start(e) => {
                if open.len() > MAX_DEPTH {
                    bail!("too deep");
                }
                open.push(Node { name: local(e.local_name()), ..Node::default() });
            }
            Event::Empty(e) => {
                if let Some(parent) = open.last_mut() {
                    parent.children.push(Node { name: local(e.local_name()), ..Node::default() });
                }
            }
            Event::End(_) => {
                let done = open.pop().unwrap_or_default();
                open.last_mut().context("unbalanced")?.children.push(done);
            }
            Event::Text(t) => {
                if let Some(n) = open.last_mut() {
                    n.value.push_str(&t.decode()?);
                }
            }
            Event::CData(t) => {
                if let Some(n) = open.last_mut() {
                    n.value.push_str(&t.decode()?);
                }
            }
            Event::GeneralRef(r) => {
                if let Some(n) = open.last_mut() {
                    n.value.push_str(&entity(&r));
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if open.len() != 1 {
        bail!("cut off");
    }
    Ok(open.remove(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_become_talkgroups() {
        let wrap = |s: &str| parse_xml(&format!(r#"<S:Envelope xmlns:S="x"><S:Body><r><return>{s}</return></r></S:Body></S:Envelope>"#)).unwrap().find("return").cloned().unwrap();
        let t = import(
            &wrap("<sName>Montgomery &amp; Co</sName>"),
            &wrap("<item><tgCid>9</tgCid><tgCname>Montgomery County Fire</tgCname></item>"),
            &wrap("<item><tgDec>101</tgDec><tgDescr>Dispatch</tgDescr><tgAlpha>7A &#39;D&#39;</tgAlpha><tags><item><tagId>3</tagId><tagDescr>Fire Dispatch</tagDescr></item></tags><tgCid>9</tgCid></item><item><tgDec>0</tgDec></item>"),
        );
        assert_eq!((t.system_name.as_str(), t.talkgroups.len(), t.talkgroups[0].label.as_str(), t.talkgroups[0].area.as_str(), t.talkgroups[0].role.as_str()), ("Montgomery & Co", 1, "7A 'D'", "Montgomery County", "dispatch"));
        assert!(parse_xml("<a><b></a>").is_err() && parse_xml("<a>").is_err());
        assert!(RadioReference::new("", "", "k").is_err());
    }

    /// A made-up login, to see that the service understands the request.
    #[tokio::test]
    #[ignore = "asks RadioReference"]
    async fn refuses_a_wrong_login_politely() {
        let e = RadioReference::new("nobody", "wrong", "wrong").unwrap().zip("20910").await.unwrap_err();
        println!("{e:#}");
        assert!(format!("{e:#}").starts_with("RadioReference said"));
    }
}
