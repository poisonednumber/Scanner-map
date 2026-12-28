//! Whole stories over the radio.
mod common;

use common::*;
use sm_cad::{IncidentEdit, Judge};
use sm_core::{Event, IncidentStatus, Priority, UnitStatus};
use std::sync::{Arc, Mutex};

const FIRE: &str = "Box alarm, house fire, 8630 Fenton Street. Engine 74, Truck 12, Medic 25, Battalion Chief 704.";
const CHEST: &str = "Engine 19, Medic 31, respond to 12401 Georgia Avenue for the chest pain.";

#[tokio::test]
async fn a_fire_from_start_to_finish() {
    let mut r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, FIRE).await.unwrap();
    let i = r.incident(id);
    assert_eq!((i.incident_type.as_str(), i.category.as_str(), i.priority, i.status, i.units.len()), ("Structure fire", "fire", Priority::P1, IncidentStatus::Dispatched, 4));
    assert_eq!(r.unit("E74").dest_label.as_deref(), Some("8630 Fenton"));
    assert!(r.unit("E74").lat.is_none(), "being sent somewhere isn't being there");
    assert_eq!(r.say(20, DISPATCH, 101, "Engine 74 responding.").await, Some(id));
    assert_eq!(r.say(240, TAC, 101, "Engine 74 on the scene, two story house, smoke showing. Engine 74 has command.").await, Some(id));
    let e = r.unit("E74");
    assert_eq!((e.status, e.loc_source.as_deref(), e.dest_lat), (UnitStatus::OnScene, Some("scene"), None));
    assert!((e.lat.unwrap() - 38.9960).abs() < 1e-6);
    // The tactical channel is this fire's now; nobody has to say a name.
    assert_eq!(r.say(300, TAC, 555, "We have a working fire on the second floor, stretching a line.").await, Some(id));
    assert_eq!(r.say(900, TAC, 101, "Command to dispatch, the fire is under control.").await, Some(id));
    assert_eq!(r.incident(id).status, IncidentStatus::UnderControl);
    r.say(1000, TAC, 131, "Medic 25 transporting one to Holy Cross Hospital.").await;
    let m = r.unit("M25");
    assert_eq!((m.status, m.dest_label.as_deref(), m.lat), (UnitStatus::Transporting, Some("Holy Cross Hospital"), None));
    assert_eq!(r.incident(id).address.as_deref(), Some("8630 Fenton"), "the hospital isn't the scene");
    r.say(1500, TAC, 131, "Medic 25 is at the hospital.").await;
    let m = r.unit("M25");
    assert_eq!((m.status, m.loc_source.as_deref(), m.dest_lat), (UnitStatus::AtHospital, Some("hospital"), None));
    r.say(1600, DISPATCH, 101, "Engine 74 is in service.").await;
    assert_eq!((r.unit("E74").status, r.unit("E74").incident_id), (UnitStatus::Available, None));
    assert_eq!(r.incident(id).closed_at, None, "others are still there");
    r.say(1700, TAC, 104, "Battalion Chief 704, command terminated, all units can clear.").await;
    let i = r.incident(id);
    assert_eq!(i.close_reason.as_deref(), Some("radio"));
    assert!(i.units.iter().all(|u| u.cleared_at.is_some()));
    let steps = i.units.iter().find(|u| u.name == "Engine 74").unwrap();
    assert!(steps.dispatched_at < steps.en_route_at && steps.en_route_at < steps.on_scene_at && steps.on_scene_at < steps.cleared_at);
    let mut kinds = vec![];
    while let Ok(e) = r.events.try_recv() {
        kinds.push(match e { Event::IncidentUpdated(_) => "incident", Event::IncidentLog(_) => "log", Event::UnitUpdated(_) => "unit", _ => "other" });
    }
    assert!(["incident", "log", "unit"].iter().all(|k| kinds.contains(k)) && !kinds.contains(&"other"));
}

#[tokio::test]
async fn two_incidents_talked_about_in_turns() {
    let mut r = Radio::new(None);
    let fire = r.say(0, DISPATCH, CONSOLE, FIRE).await.unwrap();
    let chest = r.say(25, DISPATCH, CONSOLE, CHEST).await.unwrap();
    assert_ne!(fire, chest);
    assert_eq!(r.say(35, DISPATCH, 119, "Engine 19 responding.").await, Some(chest));
    assert_eq!(r.say(40, DISPATCH, 101, "Engine 74 en route.").await, Some(fire));
    r.restart();
    assert_eq!(r.say(200, DISPATCH, 131, "Medic 31 on scene.").await, Some(chest));
    // The dispatcher speaks of both at once: each unit keeps its own incident.
    r.say(210, DISPATCH, CONSOLE, "Copy Medic 31 on scene. Engine 74, are you on scene?").await;
    assert_eq!((r.unit("M31").incident_id, r.unit("E74").incident_id), (Some(chest), Some(fire)));
    assert_eq!(r.unit("E74").status, UnitStatus::EnRoute, "a question isn't a status");
    assert_eq!(r.say(400, DISPATCH, 131, "Medic 31 transporting to Holy Cross Hospital.").await, Some(chest));
    // Engine 19 is pulled off to the fire.
    assert_eq!(r.say(500, DISPATCH, CONSOLE, "Engine 19, respond to 8630 Fenton Street for the house fire.").await, Some(fire));
    assert_eq!(r.unit("E19").incident_id, Some(fire));
    assert!(r.incident(chest).units.iter().find(|u| u.name == "Engine 19").unwrap().cleared_at.is_some());
}

#[tokio::test]
async fn units_sent_to_a_channel_are_followed_there() {
    let r = Radio::new(None);
    r.sql(&format!("UPDATE talkgroups SET label='MCFR 7A4 Inc 10',name='7A4 Incident 10' WHERE tgid={TAC}"));
    let id = r.say(0, DISPATCH, CONSOLE, "12401 Georgia Avenue, trouble breathing, ALS 1, Paramedic Engine 719, Ambulance 719, respond on 7 Alpha 4, Box Area 1901.").await.unwrap();
    let i = r.incident(id);
    assert_eq!(i.units.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["Paramedic Engine 719", "Ambulance 719"], "a channel is no unit");
    assert_eq!(i.priority, Priority::P2);
    // The reason was garbled, but help was sent.
    let garbled = r.say(20, DISPATCH, CONSOLE, "900 Thayer Avenue, chess pane, ALS 1, Ambulance 702, respond on 7 Alpha 2.").await.unwrap();
    assert_eq!((r.incident(garbled).incident_type.as_str(), r.incident(garbled).priority), ("Medical call", Priority::P2));
    // Another incident on another channel; nobody gives a name or a place.
    r.say(30, DISPATCH, CONSOLE, "7101 Democracy Boulevard, fall, BLS, Ambulance 726, respond on 7 Alpha 1.").await.unwrap();
    assert_eq!(r.say(600, TAC, 5551, "We'll need a hand with the stairs, patient is conscious.").await, Some(id));
}

#[tokio::test]
async fn show_me_clear_goes_by_the_radio() {
    let r = Radio::new(None);
    let id = r.say(0, POLICE, CONSOLE, "Charles 34, respond for the domestic, 12401 Georgia Avenue.").await.unwrap();
    // A stranger clears: nobody is taken off anything.
    assert_eq!(r.say(300, POLICE, 777, "Show me clear.").await, None);
    assert_eq!(r.unit("C-34").incident_id, Some(id));
    r.say(360, POLICE, 334, "Charles 34 on scene.").await;
    assert_eq!(r.say(900, POLICE, 334, "Show me clear.").await, Some(id));
    assert_eq!((r.unit("C-34").status, r.unit("C-34").incident_id), (UnitStatus::Available, None));
    // Its last unit gone, the incident closes a little later, not at once.
    r.wait_until(960).await;
    assert_eq!(r.incident(id).closed_at, None);
    r.wait_until(1200).await;
    assert_eq!(r.incident(id).close_reason.as_deref(), Some("radio"));
}

#[tokio::test]
async fn acknowledgements_and_echoes() {
    let r = Radio::new(None);
    let id = r.say(0, POLICE, CONSOLE, "Charles 34, burglar alarm, 7101 Democracy Boulevard.").await.unwrap();
    assert_eq!(r.say(8, POLICE, 334, "Charles 34, that's clear.").await, Some(id));
    assert_eq!(r.unit("C-34").incident_id, Some(id), "\"that's clear\" means understood");
    // One that wasn't named offers to go.
    assert_eq!(r.say(20, POLICE, 336, "Charles 36, show me en route too.").await, Some(id));
    assert_eq!(r.unit("C-36").incident_id, Some(id));
    // Somebody unknown repeats what a unit said: that radio isn't the unit's.
    r.say(300, POLICE, 8500, "Copy, Charles 34 on scene.").await;
    assert_eq!(r.count("SELECT COUNT(*) FROM radios WHERE radio_id=8500 AND unit_id IS NOT NULL"), 0);
    // The console repeats names all day and is no unit.
    r.say(400, POLICE, CONSOLE, "Copy, Charles 34 on scene.").await;
    assert_eq!(r.count("SELECT COUNT(*) FROM radios WHERE is_console=1 AND unit_id IS NOT NULL"), 0);
}

#[tokio::test]
async fn an_unknown_console_is_found_out() {
    let r = Radio::new(None);
    for (n, (a, b)) in [("Charles 34", "12401 Georgia Avenue"), ("Charles 35", "7101 Democracy Boulevard"), ("Charles 36", "900 Thayer Avenue"), ("Charles 37", "4511 Walsh Street")].into_iter().enumerate() {
        r.say(n as i64 * 100, POLICE, 8000, &format!("{a}, respond for the burglar alarm, {b}.")).await;
        r.say(n as i64 * 100 + 50, POLICE, 8000, &format!("Copy {a}, on scene.")).await;
    }
    assert_eq!(r.count("SELECT is_console FROM radios WHERE radio_id=8000"), 1);
    assert_eq!(r.count("SELECT COUNT(*) FROM radios WHERE radio_id=8000 AND unit_id IS NOT NULL"), 0);
}

#[tokio::test]
async fn the_same_event_is_one_incident() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, "Personal injury collision, Georgia Avenue and Colesville Road, Engine 19, Ambulance 19.").await.unwrap();
    // Read out again, more units added, then the police on their own channel.
    assert_eq!(r.say(60, DISPATCH, CONSOLE, "Again, personal injury collision, Colesville Road and Georgia Avenue, Engine 19, Ambulance 19.").await, Some(id));
    assert_eq!(r.say(120, DISPATCH, CONSOLE, "Rescue Squad 742, respond to the collision with injuries, Georgia Avenue and Colesville Road.").await, Some(id));
    assert_eq!(r.say(150, POLICE, CONSOLE, "Charles 34, accident with injuries, Georgia Avenue and Colesville Road.").await, Some(id));
    assert_eq!(r.incident(id).units.len(), 4);
    // Another address is another incident, also for the same kind of thing.
    let other = r.say(200, DISPATCH, CONSOLE, "Personal injury collision, Veirs Mill Road at Randolph Road, Engine 21.").await.unwrap();
    assert_ne!(id, other);
    // Two flats in one building.
    let a = r.say(300, DISPATCH, CONSOLE, "Medic 40, chest pain, 900 Thayer Avenue, apartment 204.").await.unwrap();
    let b = r.say(360, DISPATCH, CONSOLE, "Medic 41, chest pain, 900 Thayer Avenue, apartment 512.").await.unwrap();
    assert_ne!(a, b);
}

#[tokio::test]
async fn an_address_that_went_cold_starts_afresh() {
    let r = Radio::new(None);
    let first = r.say(0, DISPATCH, CONSOLE, CHEST).await.unwrap();
    // Nobody was heard to clear, so it is still open when other units are sent there.
    let second = r.say(40 * 60, DISPATCH, CONSOLE, "Engine 7, Medic 40, respond to 12401 Georgia Avenue for the chest pain.").await.unwrap();
    assert_ne!(first, second);
    // More units for a job that is still being talked about stay with it.
    let fire = r.say(3000, DISPATCH, CONSOLE, FIRE).await.unwrap();
    for t in 1..=5 {
        assert_eq!(r.say(3000 + t * 600, TAC, 101, "Engine 74, still working on it.").await, Some(fire));
    }
    assert_eq!(r.say(6060, DISPATCH, CONSOLE, "Engine 21, respond to 8630 Fenton Street for the house fire.").await, Some(fire));
}

#[tokio::test]
async fn only_the_dispatcher_raises_priority() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, "Ambulance 19, sick person, 51 University Boulevard.").await.unwrap();
    assert_eq!(r.incident(id).priority, Priority::P3);
    r.say(200, DISPATCH, 119, "Ambulance 19 on scene, priority one, start a medic.").await;
    assert_eq!(r.incident(id).priority, Priority::P3);
    assert_eq!(r.say(230, DISPATCH, CONSOLE, "Medic 19, respond to 51 University Boulevard, cardiac arrest, CPR in progress.").await, Some(id));
    let i = r.incident(id);
    assert_eq!((i.priority, i.incident_type.as_str()), (Priority::P1, "Cardiac arrest"));
}

#[tokio::test]
async fn quiet_incidents_close_and_come_back() {
    let r = Radio::new(None);
    let alarm = r.say(0, DISPATCH, CONSOLE, "Engine 5, fire alarm, 4511 Walsh Street.").await.unwrap();
    let fire = r.say(30, DISPATCH, CONSOLE, FIRE).await.unwrap();
    r.wait_until(29 * 60).await;
    assert_eq!(r.open().len(), 2);
    r.wait_until(31 * 60).await;
    assert_eq!(r.incident(alarm).close_reason.as_deref(), Some("quiet"));
    assert_eq!(r.unit("E5").status, UnitStatus::Unknown, "nobody said it was free");
    assert_eq!(r.incident(fire).closed_at, None, "serious ones stay longer");
    // The unit's late "clear" belongs to the quiet one, without opening it.
    assert_eq!(r.say(32 * 60, DISPATCH, 105, "Engine 5 is available.").await, Some(alarm));
    assert!(r.incident(alarm).closed_at.is_some());
    assert_eq!(r.say(50 * 60, DISPATCH, CONSOLE, "Engine 5, fire alarm again, 4511 Walsh Street.").await, Some(alarm));
    assert_eq!((r.incident(alarm).closed_at, r.unit("E5").incident_id), (None, Some(alarm)));
}

#[tokio::test]
async fn old_recordings_open_nothing() {
    let r = Radio::new(None);
    let late = r.t0 + 3 * 3_600_000;
    assert_eq!(r.say_late(r.t0, late, DISPATCH, CONSOLE, FIRE, |_| {}).await, None);
    assert!(r.open().is_empty());
    // Heard out of order: a newer status stands.
    let id = r.say(100, DISPATCH, CONSOLE, CHEST).await;
    r.say(400, DISPATCH, 131, "Medic 31 on scene.").await;
    r.say(200, DISPATCH, 131, "Medic 31 responding.").await;
    assert_eq!((r.unit("M31").status, r.unit("M31").incident_id), (UnitStatus::OnScene, id));
}

#[tokio::test]
async fn where_units_are_comes_from_evidence() {
    let r = Radio::new(None);
    r.say(0, POLICE, 334, "Charles 34, show me en route to 12401 Georgia Avenue.").await;
    assert!(r.unit("C-34").lat.is_none());
    r.say(100, POLICE, 334, "Charles 34, I'm out with a disabled vehicle, Veirs Mill Road at Randolph Road.").await;
    let u = r.unit("C-34");
    assert_eq!(u.loc_source.as_deref(), Some("spoken"));
    assert!((u.lat.unwrap() - 39.0570).abs() < 1e-6);
    r.say_with(110, POLICE, 334, "Copy.", |c| { c.sources[0].lat = Some(39.1); c.sources[0].lon = Some(-77.1) }).await;
    let u = r.unit("C-34");
    assert_eq!((u.loc_source.as_deref(), u.lat), (Some("gps"), Some(39.1)));
    assert_eq!(r.count("SELECT COUNT(*) FROM unit_track"), 2);
    // Radio lists that name the unit.
    r.say_with(200, DISPATCH, 4242, "Okay, we're clear.", |c| c.sources[0].alias = Some("E 74".into())).await;
    assert_eq!(r.unit("E74").radio_ids, [4242]);
}

#[tokio::test]
async fn edits_stick() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, CHEST).await.unwrap();
    let e: IncidentEdit = serde_json::from_str(r#"{"incidentType":"Fall","priority":"p4","lat":39.5,"lon":-77.5,"address":"Behind the barn"}"#).unwrap();
    let i = r.cad.edit(id, e, "sam").await.unwrap();
    assert_eq!((i.incident_type.as_str(), i.priority, i.address.as_deref()), ("Fall", Priority::P4, Some("Behind the barn")));
    r.say(60, DISPATCH, CONSOLE, "Medic 40, cardiac arrest, 12401 Georgia Avenue, Medic 31.").await;
    let i = r.incident(id);
    assert_eq!((i.incident_type.as_str(), i.priority, i.address.as_deref()), ("Fall", Priority::P4, Some("Behind the barn")));
    assert!((r.unit("M31").dest_lat.unwrap() - 39.5).abs() < 1e-9, "units head for the corrected place");
    assert!(r.cad.edit(id, IncidentEdit { lat: Some(200.0), lon: Some(0.0), ..Default::default() }, "sam").await.is_err());
    assert!(r.cad.edit(id, IncidentEdit { lat: Some(1.0), ..Default::default() }, "sam").await.is_err());
    r.cad.edit(id, IncidentEdit { pinned: Some(true), ..Default::default() }, "sam").await.unwrap();
    r.wait_until(400_000).await;
    assert_eq!(r.incident(id).closed_at, None, "kept open by hand");
    r.cad.edit(id, IncidentEdit { close: Some(true), ..Default::default() }, "sam").await.unwrap();
    assert_eq!(r.incident(id).close_reason.as_deref(), Some("manual"));
    r.cad.edit(id, IncidentEdit { reopen: Some(true), status: Some(IncidentStatus::OnScene), ..Default::default() }, "sam").await.unwrap();
    assert_eq!(r.incident(id).status, IncidentStatus::OnScene);
    r.check("edits");
}

#[tokio::test]
async fn merging_and_moving() {
    let mut r = Radio::new(None);
    let a = r.say(0, DISPATCH, CONSOLE, CHEST).await.unwrap();
    let b = r.say(100, DISPATCH, CONSOLE, "Engine 5, fire alarm, 4511 Walsh Street.").await.unwrap();
    while r.events.try_recv().is_ok() {}
    let i = r.cad.merge(b, a, "sam").await.unwrap();
    assert_eq!((i.call_count, i.units.len(), r.unit("E5").incident_id), (2, 3, Some(a)));
    r.check("merge");
    let mut removed = vec![];
    while let Ok(e) = r.events.try_recv() {
        if let Event::IncidentRemoved { id } = e { removed.push(id) }
    }
    assert_eq!(removed, [b]);
    assert!(r.cad.merge(a, a, "sam").await.is_err() && r.cad.merge(b, a, "sam").await.is_err());
    let c = r.say(200, DISPATCH, CONSOLE, FIRE).await.unwrap();
    let call = r.count("SELECT MIN(id) FROM calls");
    r.cad.move_call(call, Some(c), "sam").await.unwrap();
    assert_eq!((r.incident(a).call_count, r.incident(c).call_count), (1, 2));
    r.cad.move_call(call, None, "sam").await.unwrap();
    assert_eq!(r.incident(c).call_count, 1);
    assert!(r.cad.move_call(call, Some(9999), "sam").await.is_err());
}

struct Fixed(Mutex<Vec<(String, usize)>>, Option<usize>);
#[async_trait::async_trait]
impl Judge for Fixed {
    async fn same_incident(&self, call: &str, candidates: &[String]) -> anyhow::Result<Option<usize>> {
        self.0.lock().unwrap().push((call.into(), candidates.len()));
        if self.1 == Some(99) { anyhow::bail!("no AI") }
        Ok(self.1)
    }
}

#[tokio::test]
async fn the_judge_is_asked_only_when_unclear() {
    for (answer, joins) in [(Some(0), true), (None, false), (Some(99), false), (Some(7), false)] {
        let j = Arc::new(Fixed(Mutex::default(), answer));
        let r = Radio::new(Some(j.clone()));
        let id = r.say(0, DISPATCH, CONSOLE, CHEST).await.unwrap();
        r.say(30, DISPATCH, 131, "Medic 31 responding.").await;
        r.say(40, DISPATCH, CONSOLE, FIRE).await;
        assert!(j.0.lock().unwrap().is_empty());
        // Something else at the same address, from other units.
        let got = r.say(1300, DISPATCH, CONSOLE, "Engine 7, fire alarm, 12401 Georgia Avenue.").await;
        assert_eq!(j.0.lock().unwrap().len(), 1);
        assert_eq!(got == Some(id), joins, "{answer:?}");
    }
}

#[tokio::test]
async fn several_calls_in_one_breath() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, "Engine 5, fire alarm, 4511 Walsh Street, pull station. Ambulance 741, sick person, 900 Thayer Avenue.").await.unwrap();
    let open = r.open();
    assert_eq!(open.len(), 2);
    assert_eq!((open[0].id, open[0].units.len(), open[1].units.len()), (id, 1, 1));
    assert_eq!(open[1].incident_type, "Sick or injured person");
    // The second one is followed up like any other.
    assert_eq!(r.say(20, DISPATCH, 141, "Ambulance 741 responding.").await, Some(open[1].id));
}

/// A night in Montgomery County: all fire incidents share one working channel, and many words are misheard.
#[tokio::test]
async fn misheard_units_and_a_shared_channel() {
    let r = Radio::new(None);
    r.sql("INSERT INTO talkgroups(system_id,tgid,label,name,service,role) VALUES(1,20,'7A1 Ops 1','7A1 Ops 1','fire','tactical'),(1,21,'7H2 CNSLT 1','7H2 Consult 1','ems','hospital')");
    let mut ids = vec![];
    for (n, street) in ["12401 Georgia Avenue", "8630 Fenton Street", "900 Thayer Avenue"].iter().enumerate() {
        ids.push(r.say(n as i64 * 100, DISPATCH, CONSOLE, &format!("{street}, chest pain, Medic 7{n}1, Ambulance 7{n}1, respond on 7 Alpha 1.")).await.unwrap());
    }
    let named = |n: &str| r.db.read(|c| Ok(c.query_row("SELECT COUNT(*) FROM units WHERE name=?1", [n], |x| x.get::<_, i64>(0))?)).unwrap();
    // The dispatcher's desk is on every incident, so what it says belongs to none by that alone.
    let desk = |c: &mut sm_core::Call| c.sources.iter_mut().for_each(|s| s.alias = Some("CAD 067 PSCC".into()));
    assert_eq!(r.say_with(400, 20, 67, "Medic 701 on scene.", desk).await, Some(ids[0]));
    assert_eq!(r.say_with(500, 20, 67, "I don't know if I can see anything.", desk).await, None);
    // Channels, apartments and words that were never units.
    r.say(600, 21, 0, "Hotel 2, Hotel 2.").await;
    r.say(610, 20, 0, "Response check, Unit 655.").await;
    r.say(620, 20, 0, "Omega 955 on scene.").await;
    assert_eq!((named("Hotel 2"), named("Unit 655"), named("Omega 955")), (0, 0, 0));
    // The first digit is lost: one ambulance here ends in 11, so it is that one, and no "Ambulance 11" appears.
    for n in 0..9 {
        r.say(630 + n, 20, 0, &format!("Engine 75{n} and Truck 75{n} on scene.")).await;
    }
    r.say(640, 20, 0, "Ambulance 11 on scene.").await;
    assert_eq!((named("Ambulance 11"), r.unit("AMB711").status), (0, UnitStatus::OnScene));
    // Nobody is on the way for an hour and a half.
    r.wait_until(200 + 45 * 60).await;
    let i = r.incident(ids[2]);
    assert!(i.units.iter().all(|u| u.cleared_at.is_some()), "{:?}", i.units);
    assert_eq!((r.unit("AMB721").status, r.unit("AMB721").dest_label), (UnitStatus::Unknown, None));
}

/// The dispatcher sends two crews to two places in one transmission.
#[tokio::test]
async fn both_incidents_of_a_double_dispatch_can_be_seen_and_heard() {
    let r = Radio::new(None);
    let first = r.say(0, DISPATCH, CONSOLE, "100 Marigold Lane, Cross Street, Tanner Court, injured person from a fall, Ambulance 715, proceed 7A1, Box Area 24-4. \
        108 Lincoln Avenue, Cross Street, Center Avenue, sick person, Ambulance 702, proceed 7A1, Box Area 26.").await.unwrap();
    let open = r.db.read(|c| sm_core::db::incidents(c, "WHERE i.closed_at IS NULL ORDER BY i.id", &[])).unwrap();
    assert_eq!(open.iter().map(|i| (i.call_count, i.units.len())).collect::<Vec<_>>(), [(1, 1), (1, 1)], "{open:?}");
    assert!(open[0].id == first && open[1].address.as_deref().is_some_and(|a| a.contains("Lincoln")));
}

#[tokio::test]
async fn chatter_does_not_keep_an_incident_going() {
    let r = Radio::new(None);
    let id = r.say(0, TAC, CONSOLE, "Crash, respond to 8630 Fenton Street, two vehicles.").await;
    assert!(id.is_some());
    // Right after it, a word without a name is about it.
    assert_eq!(r.say(120, TAC, 0, "Stand by.").await, id);
    // Every few minutes somebody says something. None of it is about the crash.
    for (n, words) in ["Good morning.", "Sleep tight.", "Thank you, I got it.", "Go ahead."].iter().enumerate() {
        assert_eq!(r.say(300 + 180 * n as i64, TAC, 0, words).await, None, "{words}");
    }
}

/// The unit read the address back and the street was misheard: the number and the moment give it away.
#[tokio::test]
async fn the_same_number_on_a_misheard_street_is_the_same_call() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, "Engine 19, respond to 1957 Middlebridge Drive for the injured person from a fall.").await.unwrap();
    assert_eq!(r.say(50, TAC, 777, "Responding to an injured person, 1957 Little River Road.").await, Some(id));
    assert_eq!(r.say(60, DISPATCH, CONSOLE, "Engine 74, respond to 1957 Little River Road for the injured person from a fall.").await, Some(id), "sent again");
    assert_ne!(r.say(80, DISPATCH, CONSOLE, "Medic 31, respond to 2210 Little River Road for the injured person from a fall.").await, Some(id), "another number is another call");
    assert_ne!(r.say(3000, DISPATCH, CONSOLE, "Medic 25, respond to 1957 Little River Road for the chest pain.").await, Some(id), "much later is another call");
}

/// "Paramedic 716" right after Paramedic Engine 716 was sent is that engine, not one more crew.
#[tokio::test]
async fn a_paramedic_engine_said_short() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, "Paramedic Engine 716, respond to 8630 Fenton Street for the chest pain.").await.unwrap();
    assert_eq!(r.say(30, TAC, 777, "Paramedic 716 responding.").await, Some(id));
    let i = r.incident(id);
    assert_eq!(i.units.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["Paramedic Engine 716"]);
    assert_eq!(r.unit("E716").status, UnitStatus::EnRoute);
}
