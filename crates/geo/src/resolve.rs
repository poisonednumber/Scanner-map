//! Finds a spoken location in the local street data. Every candidate is scored on everything known about it,
//! and the winner's confidence drops when another spot is nearly as good.

use crate::GeoQuery;
use crate::aid;
use crate::around::BEAT_M;
use crate::places::{self, Said};
use crate::plane::{self, Pt};
use crate::store::{Index, Road, Store};
use crate::street::{self, Name};
use crate::{grid, sound, words};
use anyhow::Result;
use regex::Regex;
use sm_core::{GeoMethod, LocationMention, Placement, PlacementAlt, Service};
use std::sync::LazyLock;

/// Names scoring below this aren't considered the same street at all.
const MIN_LIKE: f32 = 0.74;
const MAX_STREETS: usize = 8;
/// Trust in the only street of a longer name when it was said with another type.
const ONLY_ONE: f64 = 0.86;
const LONG_NAME: usize = 7;
/// The furthest apart two meetings of the same two roads are still one place.
const SAME_INTERCHANGE_M: f64 = 1500.0;
/// House fronts sit about this far from the middle of the road.
const SETBACK_M: f64 = 14.0;
/// The same house number this far apart isn't the same house.
const ANOTHER_STREET_M: f64 = 1500.0;
/// Two entries spelled alike but for a space are the same street within this distance.
const LISTED_TWICE_M: f64 = 500.0;
/// Below any sensible `geo.min_confidence`.
pub const TOSS_UP: f64 = 0.49;
/// A street that sounds alike but isn't what was said, while the street that was said exists: only ever a suggestion.
const OTHER_STREET_CAP: f64 = 0.45;
/// The name that was said with another type, where the number and the cross street both agree with it.
const TYPE_MIXED_UP: f64 = 0.8;
/// How much a name counts at a crossing when only its type was said differently: "Hartford Road and Tillery Road" for the Drive.
const TYPE_AT_CROSSING: f64 = 0.78;
/// "The interstate between Route 121 and Route 109" is a stretch, as long as it isn't longer than this.
const STRETCH_M: f64 = 12_000.0;
/// Both ends were found on the same road and near each other, which speaks for both. It still isn't one spot.
const WHOLE_STRETCH: f64 = 0.85;
/// With only one of its ends known, this far from it and this much less sure.
const HALF_A_STRETCH_M: f64 = 1500.0;
const HALF_A_STRETCH: f64 = 0.7;
/// A named place this near an address is what stands there.
const SAME_GROUNDS_M: f64 = 200.0;
/// A cross street said less clearly than this can't rule out an address by being elsewhere.
const SURE_CROSS: f64 = 0.85;
/// A misheard cross street this far off is another street altogether.
const UNRELATED_M: f64 = 5000.0;
/// A street or place named with nothing beside it must at least be the name that was said, give or take a letter.
const SAME_NAME: f64 = 0.9;
/// Speech the engine was less sure of than this doesn't carry a pin on a bare name.
const CLEAR_SPEECH: f64 = 0.55;
/// A number this far beyond every known one on a street can't be a new house there.
const NUMBER_GAP: i64 = 500;
/// This far from every known scene of the box that was read with an address, only an exact name counts.
const OUT_OF_BOX_M: f64 = 6000.0;
/// A name that also has the compass direction that was said scores above this.
const SAME_WITH_DIRECTION: f64 = 0.96;
/// House numbers don't get this long; it's more than one try at a number.
const NO_SUCH_NUMBER: i64 = 1_000_000;
/// Two names this close in likeness are equally good readings of what was said.
const NEAR_TIE: f64 = 0.12;
/// How sure a name has to be to stand on its own.
const EXACT: f64 = 0.93;
/// Trust in the cross street of an address that wasn't understood, and how vague a point on it may be.
const CROSS_ONLY: f64 = 0.75;
const CROSS_ONLY_M: f64 = 400.0;
/// From here on the address itself was found well enough.
const FOUND: f64 = 0.55;
/// Joining two words that a comma keeps apart takes a road of just that name.
const WHOLE_NAME: f64 = 0.99;
/// A house number and a street that had to be taken apart first are a little less sure.
const RUN_TOGETHER: f64 = 0.93;
/// The middle of a street this short is close to every house on it.
const SHORT_STREET_M: f64 = 600.0;
/// A street's numbers say something about a missing one only when there are a few of them.
const ENOUGH_NUMBERS: i64 = 4;

/// So few roads of a type in the area that the type narrows a name down, how far the two names must agree, and how sure that is.
const FEW_OF_A_KIND: usize = 24;
const SAME_START: usize = 3;
const LONG_ENOUGH: usize = 6;
/// Types that say nothing about the name, even in a small county with few of them.
const COMMON: &[&str] = &["st", "rd", "dr", "ln", "ave", "blvd", "ct", "cir", "pl", "way", "ter", "trl", "pkwy", "hwy", "loop"];
const ROUGHLY: f32 = 0.5;
const CLEARLY: f32 = 0.12;
const ONLY_OF_ITS_KIND: f64 = 0.84;

static EXIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bexit\s+(?:number\s+)?([a-z0-9 -]+)").expect("regex"));

/// The second road of a crossing, by its name on the map rather than as it was heard.
fn other_road(label: &str) -> &str {
    label.split_once(" & ").map_or(label, |x| x.1)
}
static NOT_QUITE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(before|past|after|between)\b").expect("regex"));
const NOT_QUITE_M: f64 = 500.0;

#[derive(Debug, Clone)]
pub struct Cand {
    pub at: Pt,
    pub label: String,
    pub score: f64,
    pub radius: f64,
    pub method: GeoMethod,
    pub reasons: Vec<String>,
    /// How alike the name is, when this is a mapped number on a street that only sounds like the one that was said.
    pub alike: Option<f64>,
    /// How sure the name is, when this is a house number on a street or a crossing. Of a crossing, the less sure street
    /// counts, unless the other one meets only this one of all that sound like it.
    pub like: Option<f64>,
    /// The name that was said, though perhaps not its type.
    pub is_same_name: bool,
}

/// A cross street that was said: its best match, and everything it could be.
struct Cross {
    label: String,
    like: f64,
    lines: Vec<Vec<Pt>>,
    maybe: Vec<(String, f64, Vec<Vec<Pt>>)>,
}

pub struct Match<'a> {
    pub road: &'a Road,
    pub like: f64,
    why: String,
    /// The street that was said exists under exactly that name, and this isn't it.
    other: bool,
    /// Set when this road was reached by another name: the road that was said. The two share only a stretch.
    alias_of: Option<i64>,
}

impl Match<'_> {
    /// The name that was said, whatever its type.
    fn is_same_name(&self, said: &str) -> bool {
        let s = street::Street::parse(said);
        s.route.is_none() && s.core.len() >= LONG_NAME && s.core == self.road.name.street.core && (s.dir.is_empty() || s.dir == self.road.name.street.dir)
    }
    fn trust_at_crossing(&self, said: &str) -> f64 {
        if self.is_same_name(said) { self.like.max(TYPE_AT_CROSSING) } else { self.like }
    }
}

pub struct Resolver<'a> {
    pub ix: &'a Index,
    pub store: &'a Store,
    pub q: &'a GeoQuery,
}

/// Name likeness to how much to trust it.
fn trust(like: f32) -> f64 {
    let points = [(0.70, 0.30), (0.78, 0.55), (0.84, 0.74), (0.90, 0.88), (0.95, 0.95), (1.0, 1.0)];
    let x = f64::from(like);
    points.windows(2).find(|w| x <= w[1].0).map_or(1.0, |w| w[0].1 + (w[1].1 - w[0].1) * ((x - w[0].0) / (w[1].0 - w[0].0)).max(0.0))
}

impl<'a> Resolver<'a> {
    pub fn streets(&self, said: &str) -> Vec<Match<'a>> {
        let names = Name::readings(said);
        if names[0].street.is_empty() {
            return vec![];
        }
        let found = self.like_these(said, &names);
        // "East Fern Avenue" for Eastfern, unless there is an East Fern. A plain Fern Avenue stays possible.
        let Some(glued) = Name::glued(said).filter(|_| found.first().is_none_or(|f| f.like < SAME_WITH_DIRECTION)) else { return found };
        let joined: Vec<Match> = self.like_these(said, &[glued]).into_iter().filter(|j| j.like >= EXACT).collect();
        let rest: Vec<Match> = found.into_iter().filter(|f| joined.iter().all(|j| j.road.id != f.road.id)).collect();
        joined.into_iter().chain(rest).collect()
    }

    fn like_these(&self, said: &str, names: &[Name]) -> Vec<Match<'a>> {
        let mut found: Vec<Match> = vec![];
        for (road, name) in self.ix.roads.iter().flat_map(|r| names.iter().map(move |n| (r, n))) {
            let like = street::likeness(name, &road.name);
            if like < MIN_LIKE {
                continue;
            }
            let (s, r) = (&name.street, &road.name.street);
            let mut t = trust(like);
            let mut why = if like >= 0.995 { String::new() } else { format!("“{}” sounds like {}", said.trim(), road.label) };
            if s.route.is_none() {
                t *= match (s.kind, r.kind) {
                    (a, b) if a == b => 1.0,
                    ("", _) => 0.97,
                    (_, "") => 0.85,
                    ("ln", "dr") | ("dr", "ln") | ("st", "ave") | ("rd", "dr") if like > 0.99 => 0.74,
                    _ => if like > 0.97 { 0.7 } else { 0.5 },
                };
                if !s.kind.is_empty() && s.kind != r.kind && why.is_empty() {
                    why = format!("the map has {} rather than “{}”", road.label, said.trim());
                }
                t *= match (s.dir, r.dir) { (a, b) if a == b => 1.0, ("", _) => 0.95, (_, "") => 0.95, _ => 0.5 };
            }
            found.push(Match { road, like: t, why, other: false, alias_of: None });
        }
        found.extend(self.only_of_its_kind(said, &names[0], &found));
        // "Copper Ridge Road" where the only Copper Ridge is a Drive: the name is what was heard, the type is easily mixed up.
        let core = names[0].street.core.as_str();
        let same: Vec<usize> = (0..found.len()).filter(|&i| found[i].road.name.street.core == core).collect();
        if let [only] = same[..] && core.len() >= LONG_NAME && found[only].road.name.street.route.is_none() && !found[only].road.name.street.kind.is_empty() {
            found[only].like = found[only].like.max(ONLY_ONE);
        }
        found.sort_by(|a, b| b.like.total_cmp(&a.like).then(a.road.class.cmp(&b.road.class)));
        let mut seen = std::collections::HashSet::new();
        found.retain(|m| seen.insert(m.road.id));
        if found.first().is_some_and(|f| f.like >= 0.93) {
            // Another name for the same road counts as that road; a sound-alike doesn't.
            for m in &mut found {
                m.other = m.like < 0.93;
            }
        }
        found.truncate(MAX_STREETS);
        let ids: Vec<i64> = found.iter().map(|m| m.road.id).collect();
        let mut more = vec![];
        for m in found.iter().filter(|m| m.like >= 0.8 && !m.other) {
            for alias in self.ix.aliases.get(&m.road.id).into_iter().flatten().filter(|a| !ids.contains(a)) {
                if let Some(road) = self.ix.roads.iter().find(|r| r.id == *alias) {
                    more.push(Match { road, like: m.like * 0.98, why: format!("{} is also {}", road.label, m.road.label), other: false, alias_of: Some(m.road.id) });
                }
            }
        }
        found.extend(more);
        found
    }

    pub fn all_lines(&self, road: i64) -> Result<Vec<Vec<Pt>>> {
        let lines = self.store.lines(road)?;
        if !lines.is_empty() {
            return Ok(lines);
        }
        Ok(self.store.ranges(road)?.into_iter().map(|r| r.line).collect())
    }

    /// Where two roads meet: (point, gap in metres), one per separate place, closest gap first.
    fn meetings(&self, a: i64, b: i64) -> Result<Vec<(Pt, f64)>> {
        const REACH_M: f64 = 120.0;
        let (la, lb) = (self.all_lines(a)?, self.all_lines(b)?);
        let boxes: Vec<_> = lb.iter().map(|l| l.iter().fold((90.0f64, 180.0f64, -90.0f64, -180.0f64), |x, p| (x.0.min(p.0), x.1.min(p.1), x.2.max(p.0), x.3.max(p.1)))).collect();
        let mut hits: Vec<(Pt, f64)> = vec![];
        for line in &la {
            for seg in line.windows(2) {
                let (lo, hi) = ((seg[0].0.min(seg[1].0) - 0.0012, seg[0].1.min(seg[1].1) - 0.0015), (seg[0].0.max(seg[1].0) + 0.0012, seg[0].1.max(seg[1].1) + 0.0015));
                for (other, _) in lb.iter().zip(&boxes).filter(|(_, b)| b.0 <= hi.0 && b.2 >= lo.0 && b.1 <= hi.1 && b.3 >= lo.1) {
                    for s2 in other.windows(2).filter(|s| s.iter().any(|p| p.0 >= lo.0 && p.0 <= hi.0 && p.1 >= lo.1 && p.1 <= hi.1) || crosses(seg, s)) {
                        let (p, d) = closest(seg, s2);
                        if d < REACH_M {
                            hits.push((p, d));
                        }
                    }
                }
            }
        }
        hits.sort_by(|x, y| x.1.total_cmp(&y.1));
        let mut out: Vec<(Pt, f64, u32)> = vec![];
        for (p, d) in hits {
            match out.iter_mut().find(|o| plane::dist(o.0, p) < 250.0) {
                // Both sides of a divided road: settle in the middle.
                Some(o) if d <= o.1 + 5.0 && plane::dist(o.0, p) < 80.0 => {
                    let n = f64::from(o.2);
                    o.0 = ((o.0.0 * n + p.0) / (n + 1.0), (o.0.1 * n + p.1) / (n + 1.0));
                    o.2 += 1;
                }
                Some(_) => {}
                None => out.push((p, d, 1)),
            }
        }
        // Where they really cross somewhere, near misses elsewhere don't count.
        if out.first().is_some_and(|o| o.1 < 25.0) {
            out.retain(|o| o.1 < 25.0);
        }
        Ok(out.into_iter().map(|o| (o.0, o.1)).collect())
    }

    /// "Marigold Pike" for Marlgate Pike: there are hundreds of roads and drives but only a handful of pikes, so the type itself says which
    /// name was meant when just one of them begins the same and sounds roughly like it.
    fn only_of_its_kind(&self, said: &str, name: &Name, found: &[Match]) -> Option<Match<'a>> {
        let (kind, core) = (name.street.kind, name.street.core.as_str());
        if kind.is_empty() || COMMON.contains(&kind) || found.iter().any(|m| m.like >= EXACT || m.road.name.street.kind == kind && m.like >= ONLY_OF_ITS_KIND) {
            return None;
        }
        let all: Vec<&Road> = self.ix.roads.iter().filter(|r| r.name.street.kind == kind).collect();
        if all.len() > FEW_OF_A_KIND {
            return None;
        }
        let begin = core.get(..SAME_START).filter(|_| core.len() >= LONG_ENOUGH)?;
        let mut alike: Vec<(f32, &Road)> = all.into_iter().filter(|r| r.name.street.core.starts_with(begin)).map(|r| (sound::roughly(&name.sound, &r.name.sound), r)).filter(|x| x.0 >= ROUGHLY).collect();
        alike.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (best, road) = *alike.first()?;
        if alike.iter().any(|(like, r)| best - like < CLEARLY && r.name.street.core != road.name.street.core) {
            return None;
        }
        Some(Match { road, like: ONLY_OF_ITS_KIND, why: format!("{} is the only one of that type that sounds like “{}”", road.label, said.trim()), other: false, alias_of: None })
    }

    fn numbered(&self, m: &LocationMention, n: i64, streets: &[Match]) -> Result<Vec<Cand>> {
        let mut out = vec![];
        for s in streets {
            let shared = match s.alias_of {
                Some(id) => self.all_lines(id)?,
                None => vec![],
            };
            let on_stretch = |at: Pt| shared.is_empty() || shared.iter().filter_map(|l| plane::nearest_on_line(at, l)).any(|n| n.1 < 100.0);
            let cap = |x: f64| if s.other { x.min(OTHER_STREET_CAP) } else { x };
            let mut add = |at, label: String, score: f64, radius, method, why: String| {
                if !on_stretch(at) {
                    return;
                }
                let mut reasons = vec![why];
                reasons.extend(Some(s.why.clone()).filter(|w| !w.is_empty()));
                if s.other {
                    reasons.push("the street that was said exists, so this one is only a suggestion".into());
                }
                let named = matches!(method, GeoMethod::AddressPoint | GeoMethod::AddressRange);
                let alike = (s.other && matches!(method, GeoMethod::AddressPoint | GeoMethod::AddressRange)).then_some(s.like);
                out.push(Cand { at, label, score: cap(score), radius, method, reasons, alike, like: Some(s.like), is_same_name: named && s.is_same_name(m.street.as_deref().unwrap_or_default()) });
            };
            if m.is_block {
                let block = n - n % 100;
                let rows = self.store.ranges(s.road.id)?;
                let mut pts: Vec<Pt> = rows.iter().filter(|r| r.a.min(r.b) <= block + 99 && r.a.max(r.b) >= block)
                    .filter_map(|r| plane::along(&r.line, frac(r.a, r.b, (block + 50).clamp(r.a.min(r.b), r.a.max(r.b))), 0.0)).collect();
                if pts.is_empty() {
                    for k in (0..100).step_by(2).flat_map(|k| [k, k + 1]) {
                        pts.extend(self.store.points(s.road.id, block + k)?);
                    }
                }
                for (at, spread) in clusters(&pts, 400.0) {
                    add(at, format!("{block} block of {}", s.road.label), 0.92 * s.like, spread.clamp(60.0, 200.0), GeoMethod::Block, format!("the {block} block of {} is here", s.road.label));
                }
                if !pts.is_empty() {
                    continue;
                }
            }
            let label = format!("{n} {}", s.road.label);
            let points = self.store.points(s.road.id, n)?;
            for (at, spread) in clusters(&points, 200.0) {
                add(at, label.clone(), 0.98 * s.like, (spread + 15.0).min(120.0), GeoMethod::AddressPoint, format!("{label} is a mapped building"));
            }
            // Buildings are mapped in some towns and not in others. The same number further off, known only
            // from the Census, is a second street of this name.
            let elsewhere = |at: Pt| points.iter().all(|p| plane::dist(*p, at) > ANOTHER_STREET_M);
            if points.is_empty() && let Some(((lo, a), (hi, b))) = self.store.beside(s.road.id, n, 60)? && plane::dist(a, b) < 400.0 {
                let f = frac(lo, hi, n);
                add((a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f), label.clone(), 0.95 * s.like, 30.0 + plane::dist(a, b) / 2.0, GeoMethod::AddressRange, format!("{n} is between the mapped buildings {lo} and {hi} on {}", s.road.label));
                continue;
            }
            let rows = self.store.ranges(s.road.id)?;
            let fits = |r: &&crate::store::RangeRow, parity: bool| r.a.min(r.b) <= n && n <= r.a.max(r.b) && (!parity || r.a % 2 != r.b % 2 || r.a % 2 == n % 2);
            let mut hits: Vec<(&crate::store::RangeRow, f64)> = rows.iter().filter(|r| fits(r, true)).map(|r| (r, 0.94)).collect();
            if hits.is_empty() {
                hits = rows.iter().filter(|r| fits(r, false)).map(|r| (r, 0.88)).collect();
            }
            let pts: Vec<Pt> = hits.iter().filter_map(|(r, _)| plane::along(&r.line, frac(r.a, r.b, n), if r.side == 1 { SETBACK_M } else { -SETBACK_M })).collect();
            // Census ranges are often rounder than the real numbers, so long stretches are less exact.
            let doubt = hits.iter().map(|(r, _)| plane::length(&r.line)).fold(0.0, f64::max) * 0.25;
            let base = hits.first().map_or(0.0, |h| h.1);
            for (at, spread) in clusters(&pts, 200.0).into_iter().filter(|c| elsewhere(c.0)) {
                add(at, label.clone(), base * s.like, spread + 45.0 + doubt.min(250.0), GeoMethod::AddressRange, format!("number {n} falls between known numbers on {}", s.road.label));
            }
            if !hits.is_empty() || !points.is_empty() {
                continue;
            }
            // Just past the last known number: probably right street, spot approximate.
            let gap = |r: &crate::store::RangeRow| (r.a.min(r.b) - n).max(n - r.a.max(r.b));
            let mut close: Vec<(i64, Pt, &crate::store::RangeRow)> = rows.iter().filter(|r| gap(r) <= 100).filter_map(|r| {
                let end = if (r.a - n).abs() < (r.b - n).abs() { 0.0 } else { 1.0 };
                Some((gap(r), plane::along(&r.line, end, 0.0)?, r))
            }).collect();
            close.sort_by_key(|c| c.0);
            // Another town's street of the same name is just as likely.
            let mut spots: Vec<(Pt, &crate::store::RangeRow)> = vec![];
            for (_, at, r) in close {
                if spots.iter().all(|s| plane::dist(s.0, at) > ANOTHER_STREET_M) {
                    spots.push((at, r));
                }
            }
            if !spots.is_empty() {
                for (at, r) in spots {
                    add(at, label.clone(), 0.72 * s.like, 180.0, GeoMethod::Block, format!("the nearest known numbers on {} are {} to {}", s.road.label, r.a, r.b));
                }
            } else if !s.other && s.alias_of.is_none() && s.road.metres > 0.0 {
                let known = self.store.numbers(s.road.id)?.map(|(lo, hi, _)| (lo, hi));
                let why = known.map_or_else(|| format!("no house numbers are known on {}", s.road.label), |(lo, hi)| format!("{} has no {n} (numbers run {lo} to {hi})", s.road.label));
                // With nothing to hold against the number, a short street said word for word is where it is.
                let sure = if known.is_none() && s.like > 0.99 && s.road.metres < SHORT_STREET_M { 0.62 } else { 0.42 };
                add(s.road.mid, s.road.label.clone(), sure * s.like, (s.road.metres / 2.0).max(150.0), GeoMethod::Street, why);
            }
        }
        Ok(out)
    }

    fn crossing(&self, a: &str, b: &str) -> Result<Vec<Cand>> {
        let mut out: Vec<Cand> = vec![];
        // Other names are left out: the road that was said has its own lines.
        let named = |s: &str| self.streets(s).into_iter().filter(|m| m.alias_of.is_none()).collect::<Vec<_>>();
        let (sa, sb) = (named(a), named(b));
        let mut sure_side = false;
        for x in &sa {
            for y in sb.iter().filter(|y| y.road.id != x.road.id) {
                let like = x.trust_at_crossing(a) * y.trust_at_crossing(b);
                // Two sound-alikes that happen to meet is still good evidence, so the cut is low here.
                if like < 0.35 {
                    continue;
                }
                for (at, gap) in self.meetings(x.road.id, y.road.id)? {
                    sure_side = x.like.max(y.like) >= EXACT;
                    let fit = if gap < 25.0 { 0.97 } else if gap < 60.0 { 0.85 } else { 0.7 };
                    // Meeting at all supports a misheard name.
                    let mut score = fit * like.powf(0.7);
                    let mut reasons = vec![if gap < 25.0 { format!("{} meets {} here", x.road.label, y.road.label) } else { format!("{} comes within {:.0} m of {} here", x.road.label, gap, y.road.label) }];
                    reasons.extend([&x.why, &y.why].into_iter().filter(|w| !w.is_empty()).cloned());
                    if x.other && y.other {
                        score = score.min(OTHER_STREET_CAP);
                    } else if x.other && !x.is_same_name(a) || y.other && !y.is_same_name(b) {
                        score *= 0.8;
                    }
                    if !out.iter().any(|o| o.score >= score && plane::dist(o.at, at) < 60.0) {
                        out.push(Cand { at, label: format!("{} & {}", x.road.label, y.road.label), score, radius: 25.0 + gap, method: GeoMethod::Intersection, reasons, alike: None, like: Some(x.like.min(y.like)), is_same_name: false });
                    }
                }
            }
        }
        // One street was understood, and of all it meets only one sounds like the other.
        if let [only] = &mut out[..] && sure_side {
            only.score = (only.score * 1.1).min(0.97);
            only.like = Some(1.0);
        }
        Ok(out)
    }

    fn place(&self, name: &str, m: &LocationMention) -> Result<Vec<Cand>> {
        let said = Said::new(name);
        let medical = matches!(self.q.service, Service::Ems | Service::Fire);
        if !said.distinctive {
            return Ok(vec![]);
        }
        let mut hits: Vec<(f32, &crate::store::PlaceRow)> = self.ix.places.iter().map(|p| (said.matches(&p.key), p)).filter(|h| h.0 >= 0.7).collect();
        hits.sort_by(|a, b| b.0.total_cmp(&a.0));
        hits.truncate(40);
        // A street said with the place picks between branches: "the McDonald's on Rockville Pike".
        let mut lines = vec![];
        for s in m.street.iter().chain(&m.cross_streets) {
            for hit in self.streets(s).into_iter().filter(|s| s.like > 0.8 && !s.other).take(2) {
                lines.push((hit.road.label.clone(), self.all_lines(hit.road.id)?));
            }
        }
        let mut out: Vec<Cand> = vec![];
        for (like, p) in hits {
            let mut score = f64::from(places::weight_of_kind(&p.kind, medical)) * trust(like) * 0.96;
            // Hospitals are few, and crews name them all day.
            let vouched = said.is_within(&p.key) || medical && p.kind == "hospital";
            let mut is_beside = false;
            let mut reasons = vec![if like > 0.97 { format!("{} is a mapped {}", p.name, p.kind.replace('_', " ")) } else { format!("“{}” is closest to {}", name.trim(), p.name) }];
            if !lines.is_empty() {
                let near = lines.iter().filter_map(|(l, g)| g.iter().filter_map(|g| plane::nearest_on_line(p.at, g)).map(|n| n.1).min_by(f64::total_cmp).map(|d| (l, d))).min_by(|a, b| a.1.total_cmp(&b.1));
                match near {
                    Some((l, d)) if d < 350.0 => { is_beside = true; reasons.push(format!("it is on or beside {l}")); }
                    _ => score *= 0.55,
                }
            }
            if !vouched && !is_beside {
                score = score.min(TOSS_UP);
                reasons.push("only a name that sounds alike was heard, so this is a suggestion".into());
            }
            if out.iter().any(|o| plane::dist(o.at, p.at) < 250.0 && o.score >= score * 0.9) {
                continue;
            }
            let label = p.address.as_ref().map_or_else(|| p.name.clone(), |a| format!("{}, {a}", p.name));
            let radius = match p.kind.as_str() { "park" | "neighborhood" | "golf_course" | "university" | "nature_reserve" => 350.0, "school" | "hospital" | "mall" | "retail" | "apartments" | "cemetery" => 120.0, _ => 50.0 };
            out.push(Cand { at: p.at, label, score, radius, method: GeoMethod::Place, reasons, alike: None, like: None, is_same_name: false });
        }
        Ok(out)
    }

    fn exit(&self, text: &str, streets: &[Match]) -> Result<Vec<Cand>> {
        let Some(c) = EXIT.captures(text) else { return Ok(vec![]) };
        let toks = words::tokens(&c[1]);
        let Some((mut num, used)) = words::read_number(&toks).or_else(|| toks.first().filter(|t| t.as_bytes()[0].is_ascii_digit()).map(|t| (t.to_uppercase(), 1))) else { return Ok(vec![]) };
        if let Some(l) = toks.get(used).filter(|t| t.len() == 1 && t.as_bytes()[0].is_ascii_alphabetic()) {
            num.push_str(&l.to_uppercase());
        }
        let bare = num.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        let mut out = vec![];
        for s in streets.iter().filter(|s| s.road.name.street.route.is_some() || s.road.class <= 2).take(2) {
            let lines = self.all_lines(s.road.id)?;
            let on = |p: Pt| lines.iter().filter_map(|l| plane::nearest_on_line(p, l)).any(|n| n.1 < 40.0);
            let exact: Vec<Pt> = self.ix.exits.iter().filter(|e| e.num == num && on(e.at)).map(|e| e.at).collect();
            let loose = if exact.is_empty() { self.ix.exits.iter().filter(|e| e.num.trim_end_matches(|c: char| c.is_ascii_alphabetic()) == bare && on(e.at)).map(|e| e.at).collect() } else { exact };
            // Both directions' ramps are one exit.
            for (at, spread) in clusters(&loose, 1500.0) {
                out.push(Cand { at, label: format!("{} at exit {num}", s.road.label), score: 0.9 * s.like, radius: spread.max(200.0), method: GeoMethod::Intersection, reasons: vec![format!("exit {num} on {} is here", s.road.label)], alike: None, like: None, is_same_name: false });
            }
        }
        Ok(out)
    }

    fn is_mumbled(&self) -> bool {
        self.q.heard.is_some_and(|h| h < CLEAR_SPEECH)
    }

    /// The separate streets behind one name, each with a point about halfway and its length: towns share street names.
    fn pieces(&self, road: &Road) -> Result<Vec<(Pt, f64)>> {
        let mut groups: Vec<Vec<Vec<Pt>>> = vec![];
        for line in self.all_lines(road.id)?.into_iter().filter(|l| !l.is_empty()) {
            let ends = |l: &[Pt]| [l[0], l[l.len() / 2], l[l.len() - 1]];
            let touches = |g: &Vec<Vec<Pt>>| g.iter().any(|o| ends(o).iter().any(|a| ends(&line).iter().any(|b| plane::dist(*a, *b) < ANOTHER_STREET_M)));
            let (near, mut far): (Vec<_>, Vec<_>) = groups.into_iter().partition(touches);
            let mut joined: Vec<Vec<Pt>> = near.into_iter().flatten().collect();
            joined.push(line);
            far.push(joined);
            groups = far;
        }
        if groups.len() < 2 {
            return Ok(vec![(road.mid, road.metres)]);
        }
        Ok(groups.into_iter().filter_map(|mut g| {
            let long = g.iter().map(|l| plane::length(l)).sum();
            g.sort_by(|a, b| plane::length(b).total_cmp(&plane::length(a)));
            Some((plane::along(&g[0], 0.5, 0.0)?, long))
        }).collect())
    }

    fn street_only(&self, said: &str, streets: &[Match]) -> Result<Vec<Cand>> {
        let name = Name::new(said).street;
        let is_bare = name.kind.is_empty() && name.route.is_none();
        let mut each = vec![];
        for s in streets.iter().filter(|s| s.road.metres > 0.0 && s.alias_of.is_none()) {
            // Which of several streets by one name was meant isn't told by their lengths, so each counts as much as all together.
            // The same goes for "Frederick Road" when there is a short South Frederick Road too.
            let n = &s.road.name.street;
            let whole = if name.dir.is_empty() && !n.dir.is_empty() { streets.iter().map(|o| o.road).filter(|o| o.name.street.core == n.core && o.name.street.kind == n.kind).map(|o| o.metres).fold(s.road.metres, f64::max) } else { s.road.metres };
            each.extend(self.pieces(s.road)?.into_iter().map(|(mid, part)| (s, mid, part, whole)));
        }
        Ok(each.into_iter().map(|(s, mid, part, len)| {
            // A short street is a useful answer; a county-long one isn't a location.
            let fit = if len < 400.0 { 0.85 } else if len < 1000.0 { 0.72 } else if len < 2000.0 { 0.56 } else { 0.35 };
            let mut reasons = vec![if len < 1000.0 { format!("{} is only {len:.0} m long", s.road.label) } else { format!("only the street was given, and {} is {:.1} km long", s.road.label, len / 1000.0) }];
            reasons.extend(Some(s.why.clone()).filter(|w| !w.is_empty()));
            // A name alone, misheard, is weak evidence.
            let mut score = fit * s.like.powi(2);
            if is_bare || s.like < SAME_NAME || self.is_mumbled() {
                score = score.min(TOSS_UP);
                reasons.push(if s.like < SAME_NAME { "only a name that sounds alike was heard, so this is a suggestion" } else if is_bare { "only a word was heard that is also a street, so this is a suggestion" } else { "only the name was heard, and not clearly, so this is a suggestion" }.into());
            }
            Cand { at: mid, label: s.road.label.clone(), score, radius: (part / 2.0).max(60.0), method: GeoMethod::Street, reasons, alike: None, like: None, is_same_name: false }
        }).collect())
    }

    /// The address came out as nothing known, but its cross street was heard and is short: the house is by it.
    fn cross_only(&self, cross: &str, m: &LocationMention) -> Result<Vec<Cand>> {
        let known: Vec<Match> = self.streets(cross).into_iter().filter(|s| s.like >= EXACT).collect();
        let mut out = self.street_only(cross, &known)?;
        for c in &mut out {
            c.score *= CROSS_ONLY;
            c.radius += 100.0;
            c.reasons.push("the address wasn't understood, so this is its cross street".into());
            self.context(c, m, &[]);
        }
        // A longer street says too little about one house on another.
        out.retain(|c| c.radius < CROSS_ONLY_M);
        Ok(out)
    }

    fn town(&self, name: &str) -> Option<&'a crate::store::Town> {
        let said = Name::new(name);
        self.ix.towns.iter().map(|t| (street::core_likeness(&said.street.core, &said.sound, &Name::new(&t.name).street.core, &Name::new(&t.name).sound) + if t.rings.is_empty() { 0.0 } else { 0.01 }, t))
            .filter(|x| x.0 >= 0.86).max_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
    }

    /// The county this address is in, where several are covered: the one the crews were told to help, or else the channel's
    /// own. And whether it was told.
    fn own_county(&self) -> Option<(&str, &Vec<Vec<Pt>>, bool)> {
        if self.ix.counties.len() > 1 && let Some(n) = aid::sent_to(&self.q.transcript, &self.q.mention.text, &self.ix.counties) && let Some(o) = self.ix.outlines.get(n) {
            return Some((&self.ix.counties[n], o, true));
        }
        let core = |s: &str| s.to_lowercase().split_whitespace().take_while(|w| !matches!(*w, "county" | "parish" | "borough")).map(str::to_string).collect::<Vec<_>>();
        let area = core(&self.q.area);
        if self.ix.counties.len() < 2 || area.is_empty() || !["county", "parish", "borough"].iter().any(|w| self.q.area.to_lowercase().contains(w)) {
            return None;
        }
        self.ix.counties.iter().zip(&self.ix.outlines).find(|(n, _)| core(n) == area).map(|(n, o)| (n.as_str(), o, false))
    }

    /// Adjusts for the spoken town, the channel's area, cross streets and recent activity nearby.
    fn context(&self, c: &mut Cand, m: &LocationMention, crosses: &[Cross]) {
        let mut is_elsewhere = None;
        if let Some(city) = m.city.as_deref().filter(|c| !c.trim().is_empty() && !is_road_only(m, c, &self.q.transcript)) {
            match self.town(city) {
                Some(t) => {
                    let d = if t.rings.is_empty() { (plane::dist(c.at, t.at) - 1500.0).max(0.0) } else { plane::dist_to_area(c.at, &t.rings) };
                    // Postal towns reach well past the town line.
                    c.score *= if d < 800.0 { 1.0 } else if d < 5000.0 { 0.95 } else if d < 9000.0 { 0.75 } else { 0.4 };
                    c.reasons.push(if d < 800.0 { format!("it is in {}, as said", t.name) } else { format!("it is {:.0} km from {}, which was said", (d / 1000.0).max(1.0), t.name) });
                }
                None if self.ix.towns.is_empty() => {}
                // "Hartford, Pike" and "Harbor Boulevard, West" were cut in two; nobody lives in a town called West.
                None if is_no_town(city) => {}
                None => is_elsewhere = Some(city.trim()),
            }
        } else if let Some(t) = Some(self.q.area.as_str()).filter(|a| !a.trim().is_empty() && !a.to_lowercase().contains("county")).and_then(|a| self.town(a)) {
            let d = if t.rings.is_empty() { plane::dist(c.at, t.at) } else { plane::dist_to_area(c.at, &t.rings) };
            c.score *= if d < 1500.0 { 1.0 } else if d < 6000.0 { 0.96 } else { 0.82 };
            if d < 1500.0 {
                c.reasons.push(format!("this channel covers {}", t.name));
            }
        }
        if let Some((county, outline, is_told)) = self.own_county() {
            if plane::dist_to_area(c.at, outline) < 1500.0 {
                c.reasons.push(if is_told { format!("the crews were sent to {county}") } else { format!("this channel covers {county}") });
            } else {
                // Crews do cross the line to help, so it can still win when nothing at home fits.
                c.score *= 0.72;
                // A name alone is too little to send them there.
                if c.method == GeoMethod::Street {
                    c.score = c.score.min(TOSS_UP);
                }
                c.reasons.push(if is_told { format!("but the crews were sent to {county}") } else { format!("but this channel covers {county}") });
            }
        }
        // A corner or a stretch was found by its cross streets already.
        if !matches!(c.method, GeoMethod::Intersection | GeoMethod::Block) {
            for Cross { label, like, lines, maybe } in crosses {
                let away = |lines: &[Vec<Pt>]| lines.iter().filter_map(|l| plane::nearest_on_line(c.at, l)).map(|n| n.1).fold(f64::INFINITY, f64::min);
                let d = away(lines);
                // "Riverview Drive, cross Riverview Court" for River Falls: the number is mapped there and the cross street,
                // misheard the same way, is around the corner. Chance doesn't line up all three.
                if d >= 350.0 && let Some(alike) = c.alike && let Some((label, like, _)) = maybe.iter().find(|x| away(&x.2) < 350.0) {
                    c.score = c.score.max(0.95 * (alike * like).sqrt().powf(0.4));
                    c.reasons.push(format!("the number exists here, and so does {label}, which sounds like the cross street"));
                    continue;
                }
                // "Hazelbern Dr" can be as close to Hazelburn as to Hazelbury. The one beside the address is the one that was meant.
                if d >= 350.0 && let Some((label, _, l)) = maybe.iter().find(|x| x.1 >= like - NEAR_TIE && away(&x.2) < 350.0) {
                    is_elsewhere = None;
                    c.score = (c.score * 1.12).min(0.98);
                    c.reasons.push(format!("{label} is {:.0} m away, as said", away(l)));
                    continue;
                }
                if d < 350.0 {
                    is_elsewhere = None;
                    c.score = (c.score * 1.12).min(0.98);
                    // "Hartford Road, cross street Tillery Court" where only Hartford Drive has the number and the court beside it.
                    if c.is_same_name && *like >= SAME_NAME {
                        c.score = c.score.max(TYPE_MIXED_UP);
                    }
                    c.reasons.push(format!("{label} is {d:.0} m away, as said"));
                } else if *like < SURE_CROSS && d > UNRELATED_M {
                    // "Fairgreen Court" misheard, and the nearest name to it is across the county: that one wasn't meant, and nothing is known.
                    c.score *= 0.95;
                } else if d.is_finite() {
                    // A cross street that was itself hardly understood says less.
                    c.score *= if d < 900.0 { 0.9 } else if *like < SURE_CROSS { 0.85 } else { 0.62 };
                    c.reasons.push(format!("but {label} is {:.1} km away", d / 1000.0));
                }
            }
        }
        // A cross street where it should be outweighs a word that was taken for a town.
        if let Some(city) = is_elsewhere {
            // Between an address that is here word for word and its cross street, it is more likely a word that was misheard.
            let is_read_out = !m.cross_streets.is_empty() && c.like.is_some_and(|l| l >= EXACT) && matches!(c.method, GeoMethod::AddressPoint | GeoMethod::AddressRange);
            c.score *= if is_read_out { 0.62 } else { 0.55 };
            c.reasons.push(format!("“{city}” isn't in the covered area"));
        }
        let near = self.q.near.iter().map(|(lat, lon, w)| w.clamp(0.0, 1.0) * (-plane::dist(c.at, (*lat, *lon)) / 2500.0).exp()).fold(0.0, f64::max);
        if near > 0.2 {
            c.reasons.push("units on this call were heard nearby".into());
        }
        c.score = (c.score * (1.0 + 0.12 * near)).min(0.98);
        match self.box_distance(c.at) {
            Some(d) if d < BEAT_M => {
                c.score = (c.score * 1.06).min(0.98);
                c.reasons.push("earlier calls in the same box area were near here".into());
            }
            Some(d) if self.q.boxed.len() > 1 && d > OUT_OF_BOX_M && (c.method == GeoMethod::Street || c.like.is_none_or(|l| l < EXACT)) => {
                c.score = c.score.min(TOSS_UP);
                c.reasons.push(format!("but earlier calls in the same box area were {:.0} km away", d / 1000.0));
            }
            _ => {}
        }
    }

    /// "231406th Street": what it can be taken apart into, where the map has just that street with just that number.
    /// That it is in the channel's own county, and nowhere else as well, is all there is to go by.
    fn run_together(&self, m: &LocationMention) -> Result<Vec<Cand>> {
        let mut out: Vec<Cand> = vec![];
        let home = self.own_county();
        for (n, street) in words::run_together(m.street.as_deref().unwrap_or_default()) {
            let known: Vec<Match> = self.streets(&street).into_iter().filter(|s| s.like >= EXACT && !s.other && s.alias_of.is_none()).collect();
            let apart = LocationMention { house_number: Some(n.to_string()), street: Some(street), ..m.clone() };
            let houses = self.numbered(&apart, n.into(), &known)?.into_iter().filter(|c| c.method != GeoMethod::Street && home.is_none_or(|(_, outline, _)| plane::dist_to_area(c.at, outline) < 1500.0));
            out.extend(houses.map(|mut c| {
                c.score *= RUN_TOGETHER;
                c.reasons.push("the house number and the street were written as one number".into());
                c
            }));
        }
        if m.cross_streets.is_empty() && out.iter().any(|c| plane::dist(c.at, out[0].at) > ANOTHER_STREET_M) {
            for c in &mut out {
                c.score = c.score.min(TOSS_UP);
                c.reasons.push("but it can be taken apart in more than one way".into());
            }
        }
        Ok(out)
    }

    /// Why a number can't be on a street: every known one is far from it.
    fn impossible(&self, n: i64, road: &Road) -> Result<Option<String>> {
        Ok(self.store.numbers(road.id)?.filter(|k| k.2 >= ENOUGH_NUMBERS && (n < k.0 - NUMBER_GAP || n > k.1 + NUMBER_GAP))
            .map(|(lo, hi, _)| format!("but {} has no {n} (numbers run {lo} to {hi})", road.label)))
    }

    /// "Hartford, Tillery Parkway": a pause was written into the name of the Hartford Tillery Parkway.
    fn whole_name(&self, said: String) -> String {
        let text = &self.q.transcript;
        let before = text.match_indices(said.as_str()).filter_map(|(at, _)| text[..at].trim_end().strip_suffix(',')?.rsplit(|c: char| !c.is_alphabetic()).next()).find(|w| !w.is_empty());
        let Some(whole) = before.map(|w| format!("{w} {said}")) else { return said };
        let is_known = |s: &str, like: f64| self.streets(s).iter().any(|m| m.like >= like && m.alias_of.is_none());
        if !is_known(&said, EXACT) && is_known(&whole, WHOLE_NAME) { whole } else { said }
    }

    pub fn run(&self) -> Result<Vec<Cand>> {
        let m = &self.q.mention;
        let text = |o: &Option<String>| o.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        let (street, place) = (text(&m.street), text(&m.place));
        // "7400 WI" is Wisconsin Avenue, where there is one.
        let street = street.map(|s| street::state_street(&s).filter(|full| self.streets(full).iter().any(|x| x.like >= EXACT)).unwrap_or(s)).map(|s| self.whole_name(s));
        let crosses: Vec<String> = m.cross_streets.iter().map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).map(|c| self.whole_name(c)).collect();
        let said = m.house_number.as_deref().and_then(words::house_number).map(i64::from);
        let number = said.filter(|n| *n < NO_SUCH_NUMBER);
        let streets = street.as_deref().map(|s| self.streets(s)).unwrap_or_default();
        let mut found = vec![];
        if let Some(p) = &place {
            found.extend(self.place(p, m)?);
        }
        if let Some(n) = number {
            found.extend(self.numbered(m, n, &streets)?);
        }
        if let Some(n) = said {
            for s in streets.iter().filter(|s| s.like >= SAME_NAME && s.alias_of.is_none()) {
                found.extend(self.stuttered(s.road, n)?);
            }
        }
        // Some farm counties do have a 1200th Street.
        if said.is_none() && streets.first().is_none_or(|s| s.like < EXACT) {
            found.extend(self.run_together(m)?);
        }
        if m.text.to_lowercase().contains("exit") {
            found.extend(self.exit(&m.text, &streets)?);
        }
        let strong = |f: &[Cand]| f.iter().any(|c| c.score > 0.6);
        if let Some(s) = street.as_ref().filter(|_| !strong(&found)) {
            let mut at = vec![];
            let is_between = m.text.to_lowercase().contains("between");
            for x in &crosses {
                let mut met = self.crossing(s, x)?;
                // "Interstate 495 between Hartwell Plague and Tillery Road": few roads meet a highway, so the name alone will do when the type was misheard too.
                if met.is_empty() && is_between && street::is_highway_name(s) && let Some((name, last)) = x.rsplit_once(' ') && street::kind_of(&last.to_lowercase()).is_none() {
                    met = self.crossing(s, name)?;
                }
                at.push(met);
            }
            // Only one end was understood: it's somewhere along there, not at that exit.
            if is_between && let [a, b] = &mut at[..] && a.is_empty() != b.is_empty() {
                for c in a.iter_mut().chain(b) {
                    c.score *= HALF_A_STRETCH;
                    c.radius = c.radius.max(HALF_A_STRETCH_M);
                    c.reasons.push("only one end of the stretch was understood".into());
                }
            }
            // "between X and Y": the middle of that stretch.
            let stretch = if is_between { self.stretch(&at, &streets)? } else { None };
            if let Some((mid, half, a, b)) = stretch {
                found.push(Cand { at: mid, label: format!("{} between {} and {}", streets[0].road.label, other_road(&a.label), other_road(&b.label)), score: a.score.min(b.score) * WHOLE_STRETCH, radius: half, method: GeoMethod::Block, reasons: vec![a.reasons[0].clone(), b.reasons[0].clone()], alike: None, like: None, is_same_name: false });
            } else if let [a, b] = &at[..] && let (Some(a), Some(b)) = (best(a), best(b)) && plane::dist(a.at, b.at) < 1500.0 {
                let mid = ((a.at.0 + b.at.0) / 2.0, (a.at.1 + b.at.1) / 2.0);
                found.push(Cand { at: mid, label: format!("{s} between {} and {}", other_road(&a.label), other_road(&b.label)), score: a.score.min(b.score) * 0.97, radius: plane::dist(a.at, b.at) / 2.0 + 30.0, method: GeoMethod::Block, reasons: vec![a.reasons[0].clone(), b.reasons[0].clone()], alike: None, like: None, is_same_name: false });
            } else {
                // With a number that can't be found, the crossing is where to look, less exactly.
                let doubt = match (number, streets.first()) { (Some(n), Some(s)) => self.impossible(n, s.road)?, _ => None };
                let fit = if doubt.is_some() { 0.6 } else if number.is_some() { 0.85 } else { 1.0 };
                found.extend(at.into_iter().flatten().map(|mut c| {
                    c.score *= fit;
                    c.radius += if number.is_some() { 150.0 } else { 0.0 };
                    c.reasons.extend(doubt.clone());
                    c
                }));
            }
        }
        // "400 South 700 East" is where those two cross.
        if let (Some(n), Some(s)) = (said.filter(|_| !strong(&found)), street.as_deref()) && let on = street::Street::parse(s) && grid::is_grid(&on.core) && !on.dir.is_empty() {
            found.extend(self.crossing(&format!("{n} {}", on.dir), &on.core)?);
        }
        if street.is_none() && let [a, b, ..] = &crosses[..] {
            found.extend(self.crossing(a, b)?);
        }
        if number.is_none() && !strong(&found) && place.is_none() {
            found.extend(self.street_only(street.as_deref().unwrap_or_default(), &streets)?);
        }
        // Speech is split wrongly now and then: a "street" can be a shop or a neighbourhood.
        if place.is_none() && number.is_none() && crosses.is_empty() && !strong(&found) && streets.first().is_none_or(|s| s.like < 0.9) && let Some(s) = street.as_ref().filter(|s| !street::is_highway_name(s)) {
            found.extend(self.place(s, &LocationMention::default())?.into_iter().map(|mut c| { c.score *= 0.9; c }));
        }
        // "Before the exit road" isn't at it, and neither is "between" two of which only one was understood.
        if NOT_QUITE.is_match(&m.text) {
            for c in found.iter_mut().filter(|c| c.method == GeoMethod::Intersection) {
                c.radius = c.radius.max(NOT_QUITE_M);
            }
        }
        let mut cross_lines = vec![];
        for x in &crosses {
            let all = self.streets(x);
            if let Some(s) = all.iter().find(|s| s.like > 0.75 && !s.other) {
                let maybe = all.iter().filter(|m| m.road.id != s.road.id && m.alias_of.is_none()).map(|m| Ok((m.road.label.clone(), m.like, self.all_lines(m.road.id)?))).collect::<Result<_>>()?;
                cross_lines.push(Cross { label: s.road.label.clone(), like: s.like, lines: self.all_lines(s.road.id)?, maybe });
            }
        }
        for c in &mut found {
            self.context(c, m, &cross_lines);
        }
        // "White Oak Apartments, 11628 Hartford Lane": a building of about that name elsewhere doesn't outweigh the address that was read out.
        let read_out = found.iter().find(|c| c.score > 0.85 && c.like.is_some_and(|l| l >= EXACT) && matches!(c.method, GeoMethod::AddressPoint | GeoMethod::AddressRange)).map(|c| c.at);
        if let Some(at) = read_out {
            for c in found.iter_mut().filter(|c| c.method == GeoMethod::Place && plane::dist(c.at, at) > SAME_GROUNDS_M) {
                c.score *= 0.75;
            }
        }
        if let (Some(n), Some(s), false) = (number.filter(|_| !m.is_block), &street, strong(&found)) {
            self.look_around(&mut found, s, n, &crosses, &streets)?;
        }
        if let (Some(_), [cross]) = (number, &crosses[..]) && found.iter().all(|c| c.score < FOUND) && streets.first().is_none_or(|s| s.like < EXACT) {
            found.extend(self.cross_only(cross, m)?);
        }
        if found.is_empty() && let Some(t) = m.city.as_deref().and_then(|c| self.town(c)) {
            found.push(Cand { at: t.at, label: t.name.clone(), score: 0.3, radius: 3000.0, method: GeoMethod::Area, reasons: vec![format!("only {} was given", t.name)], alike: None, like: None, is_same_name: false });
        }
        if let (Some(_), Some(s)) = (number, &street) {
            by_side(&mut found, s);
        }
        found.sort_by(|a, b| b.score.total_cmp(&a.score));
        Ok(found)
    }

    /// The middle of a long road between two others, on the road itself, and half the way between them. Where a road is
    /// met several times, the two meetings closest together count.
    fn stretch<'c>(&self, at: &'c [Vec<Cand>], streets: &[Match]) -> Result<Option<(Pt, f64, &'c Cand, &'c Cand)>> {
        let ([a, b], Some(road)) = (at, streets.first().map(|s| s.road)) else { return Ok(None) };
        fn sure(l: &[Cand]) -> impl Iterator<Item = &Cand> {
            let top = best(l).map_or(0.0, |c| c.score);
            l.iter().filter(move |c| c.score > 0.6 && c.score >= top - 0.05)
        }
        let Some((a, b, d)) = sure(a).flat_map(|x| sure(b).map(move |y| (x, y, plane::dist(x.at, y.at)))).min_by(|x, y| x.2.total_cmp(&y.2)) else { return Ok(None) };
        if !(1500.0..STRETCH_M).contains(&d) {
            return Ok(None);
        }
        let mid = ((a.at.0 + b.at.0) / 2.0, (a.at.1 + b.at.1) / 2.0);
        let on_road = self.all_lines(road.id)?.iter().filter_map(|l| plane::nearest_on_line(mid, l)).min_by(|x, y| x.1.total_cmp(&y.1));
        Ok(on_road.map(|(p, _)| (p, d / 2.0, a, b)))
    }

    /// Nothing fits well by name alone, so everything else that was said has its turn.
    fn look_around(&self, found: &mut Vec<Cand>, said: &str, n: i64, crosses: &[String], streets: &[Match]) -> Result<()> {
        // A cross street that points elsewhere outweighs where the crews usually go.
        for c in found.iter_mut().filter(|c| crosses.is_empty() || self.box_distance(c.at).is_some_and(|d| d < BEAT_M)) {
            self.vouch(c);
        }
        // One that exists but can't have the number is no better than one that doesn't exist.
        let exists = match streets.first().filter(|s| s.like >= EXACT) { Some(s) => self.impossible(n, s.road)?.is_none(), None => false };
        for x in crosses {
            found.extend(self.by_both(said, n, x, exists)?);
        }
        found.extend(self.cut_short(said, n)?);
        found.extend(self.in_box(said, n)?);
        for s in streets.iter().filter(|s| s.like >= SAME_NAME && s.alias_of.is_none()) {
            if self.impossible(n, s.road)?.is_some() {
                found.extend(self.lost_zero(s.road, n, crosses)?);
                found.extend(self.wrong_digit(s.road, n, crosses)?);
            }
        }
        Ok(())
    }

    /// The town a point is in, for labels.
    pub fn town_at(&self, p: Pt) -> Option<&str> {
        self.ix.towns.iter().filter(|t| !t.rings.is_empty()).find(|t| plane::inside(p, &t.rings)).map(|t| t.name.as_str())
    }

    pub fn finish(&self, found: Vec<Cand>, provider: &str) -> Option<Placement> {
        let mut distinct: Vec<Cand> = vec![];
        for c in found {
            if !distinct.iter().any(|d| plane::dist(d.at, c.at) < 150.0 + d.radius.min(300.0)) {
                distinct.push(c);
            }
        }
        let label = |c: &Cand| match self.town_at(c.at) { Some(t) if !c.label.contains(t) => format!("{}, {t}", c.label), _ => c.label.clone() };
        let first = distinct.first()?.clone();
        let mut reasons = first.reasons.clone();
        let mut confidence = first.score;
        // The corner of the street and its cross street, a few houses on, is no other place. Nor is the house, seen from the corner.
        let is_house_by = |house: &Cand, corner: &Cand| corner.method == GeoMethod::Intersection && house.method != GeoMethod::Intersection && house.like.is_some()
            && plane::dist(house.at, corner.at) < 1000.0 && corner.label.split(" & ").any(|s| house.label.ends_with(s));
        let is_same_street = |c: &Cand| is_house_by(&first, c) || is_house_by(c, &first);
        // "Maple Leaf Dr" and "Mapleleaf Drive", next to each other on the map: one street, listed twice.
        let letters = |c: &Cand| words::tokens(c.label.split(',').next().unwrap_or("")).into_iter().map(|w| street::kind_of(&w).map_or(w, str::to_string)).collect::<String>();
        let is_listed_twice = |c: &Cand| letters(c) == letters(&first) && plane::dist(c.at, first.at) < LISTED_TWICE_M;
        // Two divided highways meet in several spots, ramps and all, and it is one interchange. The pin says how wide.
        let is_same_corner = |c: &Cand| first.method == GeoMethod::Intersection && c.method == GeoMethod::Intersection && letters(c) == letters(&first) && plane::dist(c.at, first.at) < SAME_INTERCHANGE_M;
        let radius = distinct.iter().filter(|c| is_same_corner(c)).map(|c| plane::dist(c.at, first.at)).fold(first.radius, f64::max);
        if let Some(second) = distinct.iter().skip(1).find(|c| !is_same_street(c) && !is_listed_twice(c) && !is_same_corner(c)) {
            let rival = (second.score / first.score).clamp(0.0, 1.0);
            confidence *= 1.0 - 0.5 * rival.powi(8);
            // Two real places far apart and nothing to choose between them: a suggestion, however exact each one is.
            if rival > 0.92 && plane::dist(first.at, second.at) > ANOTHER_STREET_M {
                confidence = confidence.min(TOSS_UP);
            }
            if rival > 0.88 {
                reasons.push(format!("{} would fit almost as well", label(second)));
            }
        }
        Some(Placement {
            lat: round(first.at.0), lon: round(first.at.1), label: label(&first), confidence: (confidence * 100.0).round() / 100.0, radius_m: radius.round(),
            method: first.method, provider: provider.into(), reasons,
            alternatives: distinct[1..].iter().take(4).map(|c| PlacementAlt { lat: round(c.at.0), lon: round(c.at.1), label: label(c), confidence: (c.score * 100.0).round() / 100.0 }).collect(),
        })
    }
}

/// "2100 FM 1960 Road West": a highway's numbers start over on the other side of town, and the side that was said tells the
/// two apart. Only between places that fit about equally well; of two on the same side it says nothing.
fn by_side(found: &mut [Cand], said: &str) {
    const EQUAL: f64 = 0.92;
    const OTHER_SIDE: f64 = 0.8;
    const SIDES_APART_M: f64 = 5000.0;
    let road = street::Street::parse(said);
    let toward = |p: Pt| match road.dir { "n" => p.0, "s" => -p.0, "e" => p.1, _ => -p.1 };
    if road.route.is_none() || !matches!(road.dir, "n" | "s" | "e" | "w") {
        return;
    }
    let top = found.iter().map(|c| c.score).fold(0.0, f64::max);
    let is_equal = |c: &Cand| c.score >= top * EQUAL && matches!(c.method, GeoMethod::AddressPoint | GeoMethod::AddressRange);
    let Some(at) = found.iter().filter(|c| is_equal(c)).map(|c| c.at).max_by(|a, b| toward(*a).total_cmp(&toward(*b))) else { return };
    for c in found.iter_mut().filter(|c| is_equal(c) && plane::dist(c.at, at) > SIDES_APART_M) {
        c.score *= OTHER_SIDE;
    }
}

fn round(x: f64) -> f64 {
    (x * 1e6).round() / 1e6
}
fn best(c: &[Cand]) -> Option<&Cand> {
    c.iter().max_by(|a, b| a.score.total_cmp(&b.score))
}
pub fn frac(a: i64, b: i64, n: i64) -> f64 {
    if a == b { 0.5 } else { (n - a) as f64 / (b - a) as f64 }
}
/// Groups points within `reach` of the group's first; returns middle and spread.
fn clusters(pts: &[Pt], reach: f64) -> Vec<(Pt, f64)> {
    let mut groups: Vec<Vec<Pt>> = vec![];
    for p in pts {
        match groups.iter_mut().find(|g| plane::dist(g[0], *p) < reach) {
            Some(g) => g.push(*p),
            None => groups.push(vec![*p]),
        }
    }
    groups.into_iter().map(|g| {
        let n = g.len() as f64;
        let mid = (g.iter().map(|p| p.0).sum::<f64>() / n, g.iter().map(|p| p.1).sum::<f64>() / n);
        (mid, g.iter().map(|p| plane::dist(mid, *p)).fold(0.0, f64::max))
    }).collect()
}

/// A type of street or a direction, alone.
fn is_no_town(city: &str) -> bool {
    let w = city.trim().to_lowercase();
    street::kind_of(&w).is_some() || matches!(w.as_str(), "north" | "south" | "east" | "west" | "northeast" | "northwest" | "southeast" | "southwest")
}

/// "7332 Hartford Head Highway" says nothing of the town of Hartford Head, unless it is named apart from the road too.
fn is_road_only(m: &LocationMention, city: &str, transcript: &str) -> bool {
    let plain = |s: &str| format!(" {} ", words::tokens(s).join(" "));
    let city = plain(city);
    let roads: Vec<String> = m.street.iter().chain(&m.cross_streets).map(|r| plain(r)).filter(|r| r.contains(&city) && *r != city).collect();
    let rest = roads.iter().fold(plain(transcript), |t, r| t.replace(r.as_str(), "  "));
    // Written "Hwy" once and "Highway" the next time, it is a road still.
    let is_apart = rest.match_indices(&city).any(|(at, c)| rest[at + c.len()..].split_whitespace().next().is_none_or(|w| street::kind_of(w).is_none()));
    !roads.is_empty() && !is_apart
}

fn crosses(a: &[Pt], b: &[Pt]) -> bool {
    let side = |p: Pt, q: Pt, r: Pt| (q.1 - p.1) * (r.0 - p.0) - (q.0 - p.0) * (r.1 - p.1);
    side(a[0], a[1], b[0]) * side(a[0], a[1], b[1]) < 0.0 && side(b[0], b[1], a[0]) * side(b[0], b[1], a[1]) < 0.0
}
/// Closest approach of two segments: a point there and the gap.
fn closest(a: &[Pt], b: &[Pt]) -> (Pt, f64) {
    if crosses(a, b) {
        let (r, s) = (plane::offset(a[0], a[1]), plane::offset(b[0], b[1]));
        let o = plane::offset(a[0], b[0]);
        let t = (o.0 * s.1 - o.1 * s.0) / (r.0 * s.1 - r.1 * s.0);
        return (plane::shift(a[0], r.0 * t, r.1 * t), 0.0);
    }
    [(a[0], b), (a[1], b), (b[0], a), (b[1], a)].into_iter().map(|(p, s)| { let (q, d) = plane::nearest_on(p, s[0], s[1]); (((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0), d) })
        .min_by(|x, y| x.1.total_cmp(&y.1)).unwrap_or((a[0], f64::INFINITY))
}
