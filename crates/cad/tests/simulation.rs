//! A busy day with known truth: many incidents at once, restarts in between. Measures how often a call lands where it belongs.
mod common;

use common::*;
use rand::{Rng, SeedableRng, rngs::StdRng, seq::SliceRandom};
use std::collections::HashMap;

struct Story {
    /// (seconds, channel, radio, words)
    lines: Vec<(i64, i64, i64, String)>,
}

/// One incident as it would be heard. Some units don't name themselves later on.
fn story(rng: &mut StdRng, start: i64, spot: &str, units: &[(String, i64)], police: bool) -> Story {
    let kinds = if police { ["burglar alarm", "domestic", "suspicious vehicle", "theft"] } else { ["chest pain", "fire alarm", "trouble breathing", "gas leak"] };
    let ch = if police { POLICE } else { DISPATCH };
    let names: Vec<&str> = units.iter().map(|u| u.0.as_str()).collect();
    let mut t = start;
    let mut lines = vec![(t, ch, CONSOLE, format!("{}, respond to {spot} for the {}.", names.join(", "), kinds[rng.random_range(0..4)]))];
    for (n, r) in units {
        t = start + rng.random_range(5..40);
        lines.push((t, ch, *r, [format!("{n} responding."), format!("{n}, show me en route."), format!("{n} copy, on the way.")][rng.random_range(0..3)].clone()));
        t += rng.random_range(120..400);
        lines.push((t, ch, *r, if rng.random_bool(0.7) { format!("{n} on scene.") } else { "Show us on the scene.".into() }));
        if rng.random_bool(0.3) {
            lines.push((t + 5, ch, CONSOLE, format!("Copy {n}, on scene.")));
        }
        t += rng.random_range(200..900);
        lines.push((t, ch, *r, if rng.random_bool(0.5) { format!("{n} is available.") } else { "Show us clear.".into() }));
    }
    Story { lines }
}

/// How much goes wrong between the radio and the board, as chances per call.
struct Noise {
    /// The recorder didn't say which radio it was.
    no_radio: f64,
    /// The name was lost: "... on scene."
    no_name: f64,
    /// Another unit's number was understood.
    wrong_name: f64,
    /// Talk that belongs to nothing.
    chatter: f64,
}

#[derive(Default, Debug)]
struct Score {
    dispatches: u32,
    opened: u32,
    right: u32,
    wrong: u32,
    missed: u32,
    chatter: u32,
    chatter_joined: u32,
}

#[tokio::test]
async fn a_clear_day() {
    let s = days(&Noise { no_radio: 0.0, no_name: 0.0, wrong_name: 0.0, chatter: 0.0 }).await;
    println!("clear: {s:?}");
    let follow = s.right + s.wrong + s.missed;
    assert!(s.opened * 100 >= s.dispatches * 97 && s.wrong * 100 <= follow * 2 && s.right * 100 >= follow * 93);
}

#[tokio::test]
async fn a_noisy_day() {
    let s = days(&Noise { no_radio: 0.2, no_name: 0.15, wrong_name: 0.06, chatter: 0.15 }).await;
    println!("noisy: {s:?}");
    let follow = s.right + s.wrong + s.missed;
    assert!(s.opened * 100 >= s.dispatches * 95 && s.wrong * 100 <= follow * 8 && s.right * 100 >= follow * 80 && s.chatter_joined * 100 <= s.chatter * 15);
}

async fn days(noise: &Noise) -> Score {
    let mut score = Score::default();
    let (mut right, mut wrong, mut missed, mut dispatches, mut opened) = (0, 0, 0, 0, 0);
    for seed in 0..4 {
        let mut rng = StdRng::seed_from_u64(seed);
        let mut r = Radio::new(None);
        let spots = ["8630 Fenton Street", "12401 Georgia Avenue", "4511 Walsh Street", "7101 Democracy Boulevard", "900 Thayer Avenue", "2210 Bel Pre Road", "51 University Boulevard", "600 Hungerford Drive"];
        let mut fire: Vec<(String, i64)> = (1..=12).flat_map(|n| [(format!("Engine {n}"), 100 + n), (format!("Medic {n}"), 200 + n)]).collect();
        let mut police: Vec<(String, i64)> = (1..=16).map(|n| (format!("Charles {}", n + 20), 300 + n)).collect();
        let mut heard: Vec<(i64, i64, i64, String, usize)> = vec![];
        // Waves of overlapping incidents; within a wave nobody is on two.
        let mut n = 0;
        for wave in 0..6 {
            fire.shuffle(&mut rng);
            police.shuffle(&mut rng);
            let mut order: Vec<&str> = spots.to_vec();
            order.shuffle(&mut rng);
            for (k, spot) in order.iter().take(7).enumerate() {
                let is_police = k % 3 == 2;
                let from = if is_police { &police } else { &fire };
                let units: Vec<_> = from[k * 2..k * 2 + rng.random_range(1..=2)].to_vec();
                let start = wave * 5400 + rng.random_range(0..900);
                heard.extend(story(&mut rng, start, spot, &units, is_police).lines.into_iter().map(|l| (l.0, l.1, l.2, l.3, n)));
                n += 1;
            }
        }
        heard.sort();
        let mut truth: HashMap<usize, i64> = HashMap::new();
        let mut last_tick = 0;
        for (t, ch, radio, words, who) in heard {
            while last_tick + 60 < t {
                last_tick += 60;
                r.wait_until(last_tick).await;
            }
            if rng.random_bool(0.03) {
                r.restart();
            }
            let is_first = !truth.contains_key(&who);
            let (mut radio, mut words) = (radio, words);
            if !is_first && radio != CONSOLE {
                if rng.random_bool(noise.no_name) && let Some((_, rest)) = words.split_once(char::is_whitespace).and_then(|(_, r)| r.split_once(char::is_whitespace)) && !words.starts_with("Show") {
                    words = rest.to_string();
                } else if rng.random_bool(noise.wrong_name) {
                    words = words.replacen(|c: char| c.is_ascii_digit(), ["3", "7", "2"][rng.random_range(0..3)], 1);
                }
                if rng.random_bool(noise.no_radio) {
                    radio = 0;
                }
            }
            if rng.random_bool(noise.chatter) {
                let talk = ["Can you call the tow company again?", "What was that last tag?", "I'll be at the station in ten minutes.", "Is anybody available for a transport?", "Radio check."][rng.random_range(0..5)];
                score.chatter += 1;
                score.chatter_joined += u32::from(r.say(t, ch, 700 + rng.random_range(0..9), talk).await.is_some());
            }
            let got = r.say(t, ch, radio, &words).await;
            if let Some(want) = truth.get(&who) {
                match got { Some(g) if g == *want => right += 1, Some(_) => wrong += 1, None => missed += 1 }
                if got != Some(*want) && std::env::var("SHOW").is_ok() {
                    println!("{seed} {t} {radio} \"{words}\" wanted {want}, got {got:?}");
                }
            } else {
                dispatches += 1;
                if let Some(g) = got && !truth.values().any(|v| *v == g) {
                    opened += 1;
                    truth.insert(who, g);
                } else {
                    if std::env::var("SHOW").is_ok() {
                        println!("DISPATCH {seed} {t} \"{words}\" got {got:?}: {:?}", got.map(|g| { let i = r.incident(g); (i.incident_type, i.address, (r.t0 + t * 1000 - i.opened_at) / 60_000, i.units.iter().map(|u| u.name.clone()).collect::<Vec<_>>()) }));
                    }
                    truth.insert(who, got.unwrap_or(-1));
                }
            }
        }
        r.wait_until(last_tick + 8 * 3600).await;
        assert!(r.open().is_empty());
    }
    Score { dispatches, opened, right, wrong, missed, ..score }
}

/// Anything can be said in any order; the board must stay consistent (checked after every call).
#[tokio::test]
async fn nonsense_never_breaks_the_board() {
    let mut rng = StdRng::seed_from_u64(7);
    let mut r = Radio::new(None);
    let units = ["Engine 1", "Engine 2", "Medic 1", "Charles 21", "Charles 22", "Truck 3"];
    let spots = ["8630 Fenton Street", "12401 Georgia Avenue", "4511 Walsh Street", "", "1 Nowhere Lane"];
    let mut t = 0;
    for _ in 0..700 {
        t += rng.random_range(1..240);
        let (u, v, s) = (units[rng.random_range(0..6)], units[rng.random_range(0..6)], spots[rng.random_range(0..5)]);
        let words = match rng.random_range(0..13) {
            0..=2 => format!("{u}, {v}, respond to {s} for the house fire."), 3 => format!("{u} on scene."), 4 => format!("{u} transporting to Holy Cross Hospital."), 5 => format!("{u} and {v} are available."),
            6 => "Show me clear.".into(), 7 => format!("{u} at the hospital."), 8 => format!("{u} on scene, {v} responding."), 9 => "All units clear, command terminated.".into(), 10 => format!("{u}, traffic stop, {s}."), 11 => "Fire is under control.".into(), _ => format!("{u} out of service."),
        };
        let radio = [0, CONSOLE, 101, 102, 103, 104][rng.random_range(0..6)];
        r.say(t - rng.random_range(0..60), rng.random_range(1..=3), radio, &words).await;
        match rng.random_range(0..40) {
            0 => r.restart(),
            1 | 2 => r.wait_until(t).await,
            3 => {
                let open = r.open();
                if open.len() > 1 { r.cad.merge(open[0].id, open[1].id, "sam").await.unwrap(); r.check("merge"); }
            }
            4 => if let Some(i) = r.open().first() { r.cad.edit(i.id, serde_json::from_str("{\"close\":true}").unwrap(), "sam").await.unwrap(); r.check("close"); },
            _ => {}
        }
    }
}
