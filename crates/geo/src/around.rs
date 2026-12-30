//! Evidence beyond the name itself, looked at only when no place fits well. A misheard street is found by what
//! does fit: the house number, the cross street, and where the crews that were sent usually go.

use crate::plane::{self, Pt};
use crate::resolve::{Cand, Resolver, TOSS_UP, frac};
use crate::sound;
use crate::store::Road;
use crate::street::Name;
use anyhow::Result;
use sm_core::GeoMethod;

/// This close to the cross street counts as beside it.
const BESIDE_M: f64 = 350.0;
/// Names this far off are still worth suggesting when both have an answer in one spot.
const ROUGH: f32 = 0.5;
const WORTH_SAYING: f32 = 0.7;
/// To be believed, each name has to be this close and the two together closer still. Mixing up 500 real addresses
/// and cross streets at random gives about one of twenty a pair that fits worse than this, and hardly any that fits better.
const CLOSE: f32 = 0.66;
const BOTH: f32 = 0.8;
const WORD_FOR_WORD: f32 = 0.97;
const NEARLY: f32 = 0.6;
/// Not quite that close, but still ten times as often right as it happens by chance: worth a careful pin.
const CROSS_CLOSE: f32 = 0.75;
const BOTH_CLOSE: f32 = 0.735;
/// The same where the crews usually go.
const BOTH_ON_BEAT: f32 = 0.74;
/// By how much the best pair has to stand out.
const LEAD: f32 = 0.05;
/// With the box area known, the number and a name this close are enough, if no other name there comes near it.
const IN_BOX: f32 = 0.7;
const BOX_LEAD: f32 = 0.1;
/// Longer than any house number: several tries at one, run together.
const TOO_LONG: i64 = 100_000;
/// Crews are expected within this distance of a scene they were at before.
pub const BEAT_M: f64 = 2500.0;
/// The start of a name says little when it's shorter than this.
const LONG_START: usize = 6;
/// For an exact address reached by one plain slip: half a name, or a zero that wasn't heard.
const ONE_SLIP: f64 = 0.72;
/// The same where no building is mapped and the spot is worked out from the numbers at either end.
const ONE_SLIP_NEARBY: f64 = 0.66;
/// How exact such a spot is.
const NEARBY_M: f64 = 120.0;
/// A wrong digit further back still gives a number that could be on the street.
const LEADING: usize = 2;
/// Shorter names sound like too many others.
const ENOUGH_SOUNDS: usize = 4;
/// Short numbers exist on too many streets to tell one from another.
const LONG_NUMBER: i64 = 1000;

impl Resolver<'_> {
    pub fn on_beat(&self, at: Pt) -> bool {
        self.q.beat.iter().chain(&self.q.boxed).any(|p| plane::dist(*p, at) < BEAT_M)
    }

    /// How far a point is from the nearest known scene in the box that was read with the address.
    pub fn box_distance(&self, at: Pt) -> Option<f64> {
        self.q.boxed.iter().map(|p| plane::dist(*p, at)).min_by(f64::total_cmp)
    }

    /// The one address in the box area that sounds like what was said.
    pub fn in_box(&self, said: &str, n: i64) -> Result<Vec<Cand>> {
        let name = Name::new(said);
        if self.q.boxed.is_empty() || n < LONG_NUMBER || name.sound.len() < ENOUGH_SOUNDS {
            return Ok(vec![]);
        }
        let mut hits: Vec<(f32, Pt, &Road)> = vec![];
        for road in self.ix.roads.iter().filter(|r| r.name.street.route.is_none()) {
            let like = sound::roughly(&name.sound, &road.name.sound);
            if like < ROUGH { continue }
            if let Some(&at) = self.store.points(road.id, n)?.first() && self.box_distance(at).is_some_and(|d| d < BEAT_M) {
                hits.push((like, at, road));
            }
        }
        hits.sort_by(|a, b| b.0.total_cmp(&a.0));
        Ok(match hits[..] {
            [(like, at, road), ref rest @ ..] if like >= IN_BOX && rest.first().is_none_or(|r| like - r.0 >= BOX_LEAD) =>
                vec![self.one_slip(at, format!("{n} {}", road.label), format!("no other {n} in this box area sounds like “{}”", said.trim()))],
            _ => vec![],
        })
    }

    /// "31005, 42" for 31542: the only number on the street whose digits were all said, in that order.
    pub fn stuttered(&self, road: &Road, n: i64) -> Result<Vec<Cand>> {
        let said = n.to_string();
        if n < TOO_LONG || said.len() > 9 {
            return Ok(vec![]);
        }
        let all_said = |m: i64| { let mut left = said.chars(); m >= LONG_NUMBER && m.to_string().chars().all(|d| left.any(|s| s == d)) && said.ends_with(&m.to_string()[2..]) && said.starts_with(&m.to_string()[..1]) };
        let hits: Vec<(i64, Pt)> = self.store.mapped(road.id)?.into_iter().filter(|(m, _)| all_said(*m)).collect();
        Ok(match hits.first() {
            Some(&(m, at)) if hits.iter().all(|h| h.0 == m) => vec![self.one_slip(at, format!("{m} {}", road.label), format!("it is the only number on {} that fits “{said}”", road.label))],
            _ => vec![],
        })
    }

    /// Where a number is on a road, and whether a building is mapped there.
    fn number_on(&self, road: &Road, n: i64) -> Result<Option<(Pt, bool)>> {
        if let Some(&at) = self.store.points(road.id, n)?.first() {
            return Ok(Some((at, true)));
        }
        let rows = self.store.ranges(road.id)?;
        let fits = rows.iter().find(|r| r.a.min(r.b) <= n && n <= r.a.max(r.b) && (r.a % 2 != r.b % 2 || r.a % 2 == n % 2));
        Ok(fits.and_then(|r| plane::along(&r.line, frac(r.a, r.b, n), 0.0)).map(|at| (at, false)))
    }

    /// The address that sounds most like what was said and has a road beside it that sounds like the cross street.
    /// `exists`: there is a street of exactly the name that was said, so another one is only a suggestion.
    pub fn by_both(&self, said: &str, n: i64, cross: &str, exists: bool) -> Result<Vec<Cand>> {
        let (name, other) = (Name::new(said), Name::new(cross));
        if name.sound.len() < ENOUGH_SOUNDS || other.sound.len() < ENOUGH_SOUNDS || name.sound == other.sound && name.street.kind == other.street.kind {
            return Ok(vec![]);
        }
        let rough = |name: &Name| -> Vec<(&Road, f32)> {
            self.ix.roads.iter().filter(|r| r.name.street.route.is_none()).map(|r| (r, sound::roughly(&name.sound, &r.name.sound))).filter(|x| x.1 >= ROUGH).collect()
        };
        let beside = rough(&other);
        let mut hits: Vec<(f32, Cand)> = vec![];
        for (road, like) in rough(&name) {
            let Some((at, is_mapped)) = self.number_on(road, n)? else { continue };
            let mut best: Option<(f32, &Road)> = None;
            for &(c, x) in beside.iter().filter(|(c, _)| c.id != road.id && plane::dist(c.mid, at) < c.metres + BESIDE_M) {
                if best.is_none_or(|b| x > b.0) && self.all_lines(c.id)?.iter().filter_map(|l| plane::nearest_on_line(at, l)).any(|hit| hit.1 < BESIDE_M) {
                    best = Some((x, c));
                }
            }
            let Some((x, c)) = best else { continue };
            let both = (like * x).sqrt();
            if both < WORTH_SAYING || hits.iter().any(|h| plane::dist(h.1.at, at) < 60.0 && h.0 >= both) {
                continue;
            }
            let label = format!("{n} {}", road.label);
            let reasons = vec![format!("{label} is an address that sounds like “{}”", said.trim()), format!("{} beside it sounds like the cross street “{}”", c.label, cross.trim())];
            let enough = if self.on_beat(at) { BOTH_ON_BEAT } else { BOTH };
            let is_sure = is_mapped && !exists && like.min(x) >= CLOSE && both >= enough;
            // The cross street word for word, and beside it one street with this long number that sounds roughly like it.
            let is_beside = is_mapped && !exists && n >= LONG_NUMBER && x >= WORD_FOR_WORD && like >= NEARLY;
            let is_likely = is_mapped && !exists && like >= NEARLY && x >= CROSS_CLOSE && both >= BOTH_CLOSE;
            let score = if is_sure { (0.7 + f64::from(both - enough)).min(0.88) } else if is_beside || is_likely { 0.6 } else { TOSS_UP * f64::from(both) };
            hits.push((both, Cand { at, label, score, radius: if is_mapped { 30.0 } else { 80.0 }, method: if is_mapped { GeoMethod::AddressPoint } else { GeoMethod::AddressRange }, reasons, alike: None, like: None, is_same_name: false }));
        }
        hits.sort_by(|a, b| b.0.total_cmp(&a.0));
        if hits.get(1).is_some_and(|second| hits[0].0 - second.0 < LEAD) {
            return Ok(vec![]);
        }
        Ok(hits.into_iter().take(1).map(|h| h.1).collect())
    }

    /// "4410 Thornwick": no street of that name has the number, but one that starts with it does.
    pub fn cut_short(&self, said: &str, n: i64) -> Result<Vec<Cand>> {
        let name = Name::new(said);
        let start = name.street.core.as_str();
        if n < LONG_NUMBER || start.len() < LONG_START || !name.street.kind.is_empty() || start.bytes().any(|b| b.is_ascii_digit()) {
            return Ok(vec![]);
        }
        let mut out = vec![];
        for r in self.ix.roads.iter().filter(|r| r.name.street.core.len() > start.len() && r.name.street.core.starts_with(start)) {
            if let Some(&at) = self.store.points(r.id, n)?.first() {
                out.push(self.one_slip(at, format!("{n} {}", r.label), format!("“{}” is the start of its name", said.trim())));
            }
        }
        Ok(out)
    }

    /// "1309" for 13009: the street was heard, and the only number like it there has one more zero.
    /// Without mapped buildings, one that falls between the known numbers will do, if the cross street or the crews
    /// that were sent point there too.
    pub fn lost_zero(&self, road: &Road, n: i64, crosses: &[String]) -> Result<Vec<Cand>> {
        if n < LONG_NUMBER {
            return Ok(vec![]);
        }
        let digits = n.to_string();
        let mut longer: Vec<i64> = (1..digits.len()).filter_map(|i| format!("{}0{}", &digits[..i], &digits[i..]).parse().ok()).collect();
        longer.dedup();
        let mut out = vec![];
        for &m in &longer {
            if let Some(&at) = self.store.points(road.id, m)?.first() {
                out.push(self.one_slip(at, format!("{m} {}", road.label), format!("{} has no {n}, but it has {m}", road.label)));
            }
        }
        if out.is_empty() {
            for m in longer {
                if let Some((at, false)) = self.number_on(road, m)? && (self.on_beat(at) || self.beside(road, at, crosses)?.is_some()) {
                    out.push(self.one_slip_nearby(at, format!("{m} {}", road.label), format!("{} has no {n}, but it has numbers around {m}", road.label)));
                }
            }
        }
        Ok(if out.len() == 1 { out } else { vec![] })
    }

    /// "18731" for 19731: the street was heard and can't have the number, but with one other digit at the front it
    /// has it, right beside the cross street that was said.
    pub fn wrong_digit(&self, road: &Road, n: i64, crosses: &[String]) -> Result<Vec<Cand>> {
        if n < LONG_NUMBER {
            return Ok(vec![]);
        }
        let digits = n.to_string();
        let others = (0..LEADING).flat_map(|i| ('0'..='9').map(move |d| (i, d))).filter(|(i, d)| digits.as_bytes()[*i] != *d as u8 && (*i, *d) != (0, '0'));
        let mut hits = vec![];
        for m in others.filter_map(|(i, d)| format!("{}{d}{}", &digits[..i], &digits[i + 1..]).parse::<i64>().ok()) {
            if let Some((at, is_mapped)) = self.number_on(road, m)? {
                hits.push((m, at, is_mapped));
            }
        }
        let [(m, at, is_mapped)] = hits[..] else { return Ok(vec![]) };
        let Some(cross) = self.beside(road, at, crosses)? else { return Ok(vec![]) };
        let (label, why) = (format!("{m} {}", road.label), format!("{} has no {n}, but {m} is there, with {cross} beside it as said", road.label));
        Ok(vec![if is_mapped { self.one_slip(at, label, why) } else { self.one_slip_nearby(at, label, why) }])
    }

    /// The road beside a spot that sounds like one of the cross streets that were said.
    fn beside(&self, road: &Road, at: Pt, crosses: &[String]) -> Result<Option<&str>> {
        for name in crosses.iter().map(|x| Name::new(x)).filter(|x| x.sound.len() >= ENOUGH_SOUNDS) {
            for c in self.ix.roads.iter().filter(|c| c.id != road.id && c.name.street.route.is_none() && plane::dist(c.mid, at) < c.metres + BESIDE_M) {
                if sound::roughly(&name.sound, &c.name.sound) >= CLOSE && self.all_lines(c.id)?.iter().filter_map(|l| plane::nearest_on_line(at, l)).any(|hit| hit.1 < BESIDE_M) {
                    return Ok(Some(&c.label));
                }
            }
        }
        Ok(None)
    }

    fn one_slip_nearby(&self, at: Pt, label: String, why: String) -> Cand {
        Cand { score: ONE_SLIP_NEARBY, radius: NEARBY_M, method: GeoMethod::AddressRange, reasons: vec![why], ..self.one_slip(at, label, String::new()) }
    }

    fn one_slip(&self, at: Pt, label: String, why: String) -> Cand {
        let reasons = vec![format!("{label} is a mapped building"), why];
        Cand { at, label, score: ONE_SLIP, radius: 30.0, method: GeoMethod::AddressPoint, reasons, alike: None, like: None, is_same_name: false }
    }

    /// A mapped number on a street that sounds alike, where the crews that were sent usually work.
    pub fn vouch(&self, c: &mut Cand) {
        let Some(like) = c.like.filter(|_| c.method == GeoMethod::AddressPoint && self.on_beat(c.at)) else { return };
        let score = 0.95 * like.powf(0.45);
        if score > c.score {
            c.score = score;
            c.reasons.push("the units that were sent usually work around here".into());
        }
    }
}
