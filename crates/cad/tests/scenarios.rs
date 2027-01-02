//! Whole stories over the radio.
mod common;

use common::*;
use sm_cad::{CrewEdit, IncidentEdit, Judge};
use sm_core::{Call, Event, Extraction, GeoMethod, IncidentStatus, LocationMention, Placement, Priority, UnitMention, UnitStatus, db};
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
async fn calls_read_late_go_where_they_belonged() {
    let r = Radio::new(None);
    // Half an hour without the AI. Afterwards something else is going on, and Engine 19 is on it.
    let now = r.say(1800, DISPATCH, CONSOLE, CHEST).await.unwrap();
    r.say(1900, DISPATCH, 119, "Engine 19 on scene.").await;
    // Something nobody can place, from before that, isn't about it.
    assert_eq!(r.say_behind(60, DISPATCH, 555, "We'll need a hand with the stairs, patient is conscious.").await, None);
    // The fire they missed is opened at its own time, and its crew follows.
    let fire = r.say_behind(100, DISPATCH, CONSOLE, FIRE).await.unwrap();
    assert_ne!(fire, now);
    assert_eq!(r.incident(fire).opened_at, r.t0 + 100_000);
    r.wait_until(100).await;
    assert_eq!(r.say_behind(200, DISPATCH, 101, "Engine 74 responding.").await, Some(fire));
    // What Engine 19 did before the news about it changes nothing.
    r.say_behind(300, DISPATCH, 119, "Engine 19 is in service.").await;
    assert_eq!((r.unit("E19").status, r.unit("E19").incident_id), (UnitStatus::OnScene, Some(now)));
    // The dispatch of the incident that is known already isn't a second one.
    assert_eq!(r.say_behind(1790, DISPATCH, CONSOLE, CHEST).await, Some(now));
    assert_eq!(r.open().len(), 2);
    r.wait_until(200 + 3 * 3600).await;
    assert!(r.open().is_empty());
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
async fn cpr_is_urgent_whoever_reports_it() {
    for (sent, said, want) in [
        ("Ambulance 19, sick person, 51 University Boulevard.", "Ambulance 19, CPR in progress.", ("Cardiac arrest", Priority::P1)),
        ("Ambulance 19, sick person, 51 University Boulevard.", "Ambulance 19, is CPR in progress?", ("Sick or injured person", Priority::P3)),
        ("Ambulance 19, vehicle collision, 51 University Boulevard.", "Ambulance 19, we started CPR.", ("Crash", Priority::P1)),
    ] {
        let r = Radio::new(None);
        let id = r.say(0, DISPATCH, CONSOLE, sent).await.unwrap();
        assert_eq!(r.say(200, DISPATCH, 119, said).await, Some(id));
        let i = r.incident(id);
        assert_eq!((i.incident_type.as_str(), i.priority), want, "{said}");
    }
    // Nobody named on a minor accident: it may be about the call next to it.
    let r = Radio::new(None);
    let id = r.say(0, POLICE, CONSOLE, "Charles 45, vehicle collision, 51 University Boulevard.").await.unwrap();
    r.say(20, POLICE, 700, "Charles 45 en route.").await;
    assert_eq!(r.say(200, POLICE, 700, "FD starting the CPR.").await, Some(id));
    assert_eq!((r.incident(id).incident_type.as_str(), r.incident(id).priority, r.incident(id).progress.len()), ("Crash", Priority::P3, 0));
    // What a person set stays.
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, "Ambulance 19, sick person, 51 University Boulevard.").await.unwrap();
    r.cad.edit(id, IncidentEdit { priority: Some(Priority::P2), incident_type: Some("Drill".into()), ..Default::default() }, "sam").await.unwrap();
    r.say(200, DISPATCH, 119, "Ambulance 19, CPR in progress.").await;
    assert_eq!((r.incident(id).incident_type.as_str(), r.incident(id).priority), ("Drill", Priority::P2));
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
async fn a_corrected_pin_takes_the_incident_with_it() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, CHEST).await.unwrap();
    let placed: Vec<i64> = r.db.read(|c| Ok(c.prepare("SELECT id FROM calls WHERE placement IS NOT NULL")?.query_map([], |x| x.get(0))?.collect::<rusqlite::Result<_>>()?)).unwrap();
    let call = placed[0];
    let pin = |r: &Radio, id: i64| r.db.read(|c| db::call(c, id)).unwrap().unwrap().placement;
    // The same words again on the working channel, so a second call has the wrong pin.
    r.sql(&format!("INSERT INTO calls(system_id,tgid,started_at,received_at,kind,lat,lon,placement,incident_id) SELECT system_id,2,started_at+1,received_at,kind,lat,lon,placement,{id} FROM calls WHERE id={call}"));
    let twin: i64 = r.db.read(|c| Ok(c.query_row("SELECT MAX(id) FROM calls", [], |x| x.get(0))?)).unwrap();
    let was = pin(&r, call);
    let right = Placement { lat: 39.2, lon: -77.2, label: "12 Made Up Ln".into(), confidence: 1.0, method: GeoMethod::Manual, ..Default::default() };
    let put = |p: &Placement| r.sql(&format!("UPDATE calls SET lat={},lon={},placement='{}' WHERE id={call}", p.lat, p.lon, serde_json::to_string(p).unwrap()));
    put(&right);
    r.cad.pin_moved(call, was, "sam").await.unwrap();
    let i = r.incident(id);
    assert_eq!((i.address.as_deref(), i.placement.map(|p| p.lat)), (Some("12 Made Up Ln"), Some(39.2)));
    assert_eq!(pin(&r, twin).map(|p| p.lat), Some(39.2), "the other call had the same wrong pin");

    // One about somewhere else leaves the scene alone.
    let hospital = Placement { lat: 39.4, lon: -77.4, ..right.clone() };
    put(&Placement { lat: 39.3, lon: -77.3, ..right.clone() });
    r.cad.pin_moved(call, Some(hospital), "sam").await.unwrap();
    assert_eq!(r.incident(id).placement.map(|p| p.lat), Some(39.2));

    // Taken away again.
    put(&right);
    let was = pin(&r, call);
    r.sql(&format!("UPDATE calls SET lat=NULL,lon=NULL,placement=NULL WHERE id={call}"));
    r.cad.pin_moved(call, was, "sam").await.unwrap();
    assert!(r.incident(id).placement.is_none());
}

#[tokio::test]
async fn units_are_put_right_by_hand() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, CHEST).await.unwrap();
    let on = |r: &Radio, name: &str| r.incident(id).units.into_iter().find(|u| u.name == name);
    let e19 = r.unit("E19").id;
    let set = |unit_id, status| CrewEdit { unit_id: Some(unit_id), status: Some(status), ..Default::default() };

    r.cad.crew(id, CrewEdit { name: Some("Truck 12".into()), ..Default::default() }, "sam").await.unwrap();
    assert_eq!((on(&r, "Truck 12").unwrap().status, r.unit("T12").incident_id), (UnitStatus::Dispatched, Some(id)));
    assert!(r.unit("T12").dest_lat.is_some(), "it heads there like any other");
    r.cad.crew(id, set(e19, UnitStatus::OnScene), "sam").await.unwrap();
    assert!(on(&r, "Engine 19").unwrap().on_scene_at.is_some() && r.unit("E19").lat.is_some() && r.incident(id).status == IncidentStatus::OnScene);
    r.cad.crew(id, set(e19, UnitStatus::EnRoute), "sam").await.unwrap();
    assert!(on(&r, "Engine 19").unwrap().on_scene_at.is_none(), "it wasn't there after all");
    r.cad.crew(id, set(e19, UnitStatus::Available), "sam").await.unwrap();
    assert!(on(&r, "Engine 19").unwrap().cleared_at.is_some() && r.unit("E19").incident_id.is_none());

    let m31 = r.unit("M31").id;
    r.cad.crew(id, CrewEdit { unit_id: Some(m31), remove: true, ..Default::default() }, "sam").await.unwrap();
    assert!(on(&r, "Medic 31").is_none() && r.unit("M31").incident_id.is_none());
    assert!(r.cad.crew(id, CrewEdit { unit_id: Some(m31), remove: true, ..Default::default() }, "sam").await.is_err(), "it's gone already");
    assert!(r.cad.crew(id, CrewEdit { name: Some("somebody".into()), ..Default::default() }, "sam").await.is_err());

    // Over: the record can be put right, and nobody is sent anywhere by it.
    r.cad.edit(id, IncidentEdit { close: Some(true), ..Default::default() }, "sam").await.unwrap();
    r.cad.crew(id, set(m31, UnitStatus::OnScene), "sam").await.unwrap();
    assert!(on(&r, "Medic 31").unwrap().cleared_at.is_some() && r.unit("M31").incident_id.is_none() && r.incident(id).closed_at.is_some());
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
async fn a_hold_up_alarm_and_the_robbery_it_turned_into() {
    let read = |kind: &str, category: &str, street: &str, place: Option<&str>| Extraction {
        is_incident_related: true, is_new_dispatch: true, incident_type: Some(kind.into()), category: Some(category.into()), priority: Some(Priority::P2),
        locations: vec![LocationMention { text: street.into(), street: Some(street.into()), place: place.map(Into::into), ..Default::default() }], ..Default::default()
    };
    let alarm = || read("Held up alarm", "alarm", "290", Some("Tommy Hill sugar store"));
    let robbery = || read("Robbery", "violence", "Tommy Hill", None);
    // (what came second, on which channel, how much later, whether the judge is asked)
    for (second, tgid, later, asked) in [
        (robbery(), POLICE, 50, true), (robbery(), POLICE, 11 * 60, false), (robbery(), DISPATCH, 50, false), (read("Robbery", "violence", "Tommy Lee", None), POLICE, 50, false),
        (read("Crash", "crash", "Tommy Hill", None), POLICE, 50, false),
    ] {
        for (answer, joins) in [(Some(0), asked), (None, false), (Some(99), false)] {
            let j = Arc::new(Fixed(Mutex::default(), answer));
            let r = Radio::new(Some(j.clone()));
            let id = r.say_read(0, POLICE, 0, "Hold up alarm at the Tommy Hill sugar store off of 290.", alarm()).await.unwrap();
            let got = r.say_read(later, tgid, 0, "Audible holdup, Tommy Hill.", second.clone()).await;
            assert_eq!((j.0.lock().unwrap().len(), got == Some(id)), (usize::from(asked), joins), "{second:?} {later} s later, {answer:?}");
            assert_eq!(r.open().len(), if joins { 1 } else { 2 });
        }
    }
    // A fire alarm is still no robbery, whatever the names.
    let j = Arc::new(Fixed(Mutex::default(), Some(0)));
    let r = Radio::new(Some(j.clone()));
    r.say_read(0, POLICE, 0, "Fire alarm at the Tommy Hill sugar store.", read("Fire alarm", "alarm", "290", Some("Tommy Hill sugar store"))).await.unwrap();
    r.say_read(50, POLICE, 0, "Audible holdup, Tommy Hill.", robbery()).await.unwrap();
    assert!(j.0.lock().unwrap().is_empty() && r.open().len() == 2);
}

#[tokio::test]
async fn an_officer_asks_for_a_call_that_waits() {
    let read = |street: &str, number: Option<&str>, kind: &str, category: &str| Extraction {
        is_incident_related: true, is_new_dispatch: true, incident_type: Some(kind.into()), category: Some(category.into()), priority: Some(Priority::P3),
        locations: vec![LocationMention { text: street.into(), street: Some(street.into()), house_number: number.map(Into::into), ..Default::default() }], ..Default::default()
    };
    let suspicious = |street: &str, number: Option<&str>| read(street, number, "Suspicious person or vehicle", "suspicious");
    for (said, ex, tgid, later, asked) in [
        ("Send me the suspicious person on MKS, are you on it?", suspicious("MKS", None), POLICE, 200, true),
        ("Central still holding a suspicious person on MKS.", suspicious("MKS", None), POLICE, 200, true),
        ("Suspicious person on MKS.", suspicious("MKS", None), POLICE, 200, false), ("Send me the suspicious person on MKS.", suspicious("MKS", None), DISPATCH, 200, false),
        ("Send me the suspicious person on MKS.", suspicious("MKS", None), POLICE, 61 * 60, false), ("Send me the burglary on MKS.", read("MKS", None, "Burglary", "theft"), POLICE, 200, false),
        ("Send me the suspicious person at 200 Oak Street.", suspicious("Oak Street", Some("200")), POLICE, 200, false),
    ] {
        for (answer, joins) in [(Some(0), asked), (None, false)] {
            let j = Arc::new(Fixed(Mutex::default(), answer));
            let r = Radio::new(Some(j.clone()));
            let id = r.say_read(0, POLICE, 0, "Suspicious person, 1200 MK Sample Boulevard.", suspicious("MK Sample Boulevard", Some("1200"))).await.unwrap();
            let got = r.say_read(later, tgid, 0, said, ex.clone()).await;
            assert_eq!((j.0.lock().unwrap().len(), got == Some(id)), (usize::from(asked), joins), "{said} {later} s later, {answer:?}");
        }
    }
}

#[tokio::test]
async fn a_call_offered_by_the_part_of_town() {
    let read = |place: Option<&str>, address: Option<(&str, &str)>, kind: &str, category: &str| Extraction {
        is_incident_related: true, is_new_dispatch: true, incident_type: Some(kind.into()), category: Some(category.into()), priority: Some(Priority::P3),
        locations: vec![LocationMention { text: "there".into(), place: place.map(Into::into), house_number: address.map(|a| a.0.into()), street: address.map(|a| a.1.into()), ..Default::default() }], ..Default::default()
    };
    let there = || read(None, Some(("1200", "Sample Tooth Drive")), "Disturbance", "disturbance");
    for (first, second, later, asked) in [
        (read(Some("Eastside Sampleton"), None, "Disturbance", "disturbance"), there(), 47, true), (read(Some("Eastside Sampleton"), None, "Disturbance", "disturbance"), there(), 200, false),
        (read(Some("Sampleton"), None, "Disturbance", "disturbance"), read(None, Some(("1300", "Sampleton Crossing Boulevard")), "Person with a weapon", "weapon"), 30, true),
        (read(Some("Eastside Sampleton"), None, "Crash", "crash"), there(), 47, false), (read(None, Some(("900", "Oak Street")), "Disturbance", "disturbance"), there(), 47, false),
    ] {
        for (answer, joins) in [(Some(0), asked), (None, false)] {
            let j = Arc::new(Fixed(Mutex::default(), answer));
            let r = Radio::new(Some(j.clone()));
            let id = r.say_read(0, POLICE, 0, "Eastside Sampleton family disturbance.", first.clone()).await.unwrap();
            let got = r.say_read(later, POLICE, 0, "Have you en route to this family disturbance, 1200 Sample Tooth Drive.", second.clone()).await;
            assert_eq!((j.0.lock().unwrap().len(), got == Some(id)), (usize::from(asked), joins), "{first:?} {later} s later, {answer:?}");
        }
    }
}

#[tokio::test]
async fn an_answer_that_names_its_kind_goes_there() {
    let read = |new: bool, place: &str, kind: &str, category: &str| Extraction {
        is_incident_related: true, is_new_dispatch: new, incident_type: Some(kind.into()), category: Some(category.into()),
        locations: if place.is_empty() { vec![] } else { vec![LocationMention { text: place.into(), place: Some(place.into()), ..Default::default() }] }, ..Default::default()
    };
    let r = Radio::new(None);
    let domestic = r.say_read(0, POLICE, 0, "Central Samplelock, domestic.", read(true, "Samplelock", "Domestic", "violence")).await.unwrap();
    let service = r.say_read(57, POLICE, 0, "Central Otherlock, information call.", read(true, "Otherlock", "Service call", "other")).await.unwrap();
    assert_ne!(domestic, service);
    assert_eq!(r.say_read(70, POLICE, 0, "Go ahead with that.", read(false, "", "Service call", "other")).await, Some(service), "right after, it is about the last one");
    assert_eq!(r.say_read(99, POLICE, 0, "That is clear, domestic, 405 at 1344.", read(false, "", "Domestic", "violence")).await, Some(domestic));
}

#[tokio::test]
async fn a_call_nobody_took_is_read_out_again() {
    let read = |number: &str, street: &str, kind: &str| Extraction {
        is_incident_related: true, is_new_dispatch: true, incident_type: Some(kind.into()), category: Some("theft".into()), priority: Some(Priority::P3),
        locations: vec![LocationMention { text: street.into(), house_number: Some(number.into()), street: Some(street.into()), ..Default::default() }], ..Default::default()
    };
    for (later, second, unit, same) in [
        (60, read("1201", "Maplewood Drive", "Forgery"), false, true), (60, read("1201", "Mapleville Drive", "Forgery"), false, true), (60, read("1201", "Mapleville Drive", "Burglary"), false, false),
        (60, read("1203", "Mapleville Drive", "Forgery"), false, false), (60, read("1201", "Maplewood Drive", "Forgery"), true, false), (90, read("1201", "Maplewood Drive", "Forgery"), false, false),
    ] {
        let r = Radio::new(None);
        let id = r.say_read(0, POLICE, 0, "Forgery, 1201 Maplewood Drive.", read("1201", "Maplewood Drive", "Forgery")).await.unwrap();
        if unit {
            r.cad.crew(id, CrewEdit { name: Some("Charles 45".into()), status: Some(UnitStatus::EnRoute), ..Default::default() }, "sam").await.unwrap();
        }
        r.wait_until(40 * 60).await;
        assert_eq!(r.incident(id).close_reason.as_deref(), Some("quiet"));
        let got = r.say_read(later * 60, POLICE, 0, "Forgery, once more.", second.clone()).await;
        assert_eq!(got == Some(id), same, "{second:?} after {later} min");
    }
    // Fire dispatchers name the crew they send. Where none was understood, the address may still have a second call later.
    let r = Radio::new(None);
    let fall = || Extraction { incident_type: Some("Fall".into()), category: Some("medical".into()), ..read("1201", "Maplewood Drive", "Fall") };
    let id = r.say_read(0, DISPATCH, 0, "Fall, 1201 Maplewood Drive.", fall()).await.unwrap();
    r.wait_until(40 * 60).await;
    assert_eq!(r.incident(id).close_reason.as_deref(), Some("quiet"));
    assert_ne!(r.say_read(60 * 60, DISPATCH, 0, "Fall, 1201 Maplewood Drive.", fall()).await, Some(id));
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
    // A neighbour's crew has a number of its own, whatever our own numbers look like.
    r.say(650, 20, 0, "4200 Hartford Drive, house fire, Engine 750, Anna Rundle Ambulance 21, respond.").await;
    assert_eq!((named("Ambulance 21"), r.unit("AMB21").incident_id.is_some()), (1, true));
    // Nobody is on the way for over an hour.
    r.wait_until(200 + 65 * 60).await;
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

/// The radio list says who a radio belongs to, until the crew says otherwise.
#[tokio::test]
async fn radios_change_hands() {
    let r = Radio::new(None);
    let listed = |c: &mut sm_core::Call| c.sources[0].alias = Some("E 851 OIC".into());
    let unit = || r.db.read(|c| Ok(c.query_row("SELECT u.key FROM radios r JOIN units u ON u.id=r.unit_id WHERE radio_id=4851", [], |x| x.get::<_, String>(0))?)).unwrap();
    r.say_with(0, TAC, 4851, "Engine 851 responding.", listed).await;
    assert_eq!(unit(), "E851");
    // One odd name is a slip of the tongue or of the ear.
    r.say_with(60, TAC, 4851, "Engine 822 on scene.", listed).await;
    r.say_with(90, TAC, 4851, "We're ready for water.", listed).await;
    assert_eq!(unit(), "E851");
    for t in [120, 180, 240] {
        r.say_with(t, TAC, 4851, "Engine 822 on scene.", listed).await;
    }
    assert_eq!(unit(), "E822");
    r.say_with(300, TAC, 4851, "We're ready for water.", listed).await;
    assert_eq!(unit(), "E822", "the list doesn't know better");
    // Next shift the list counts again.
    r.say_with(20 * 3600, TAC, 4851, "Radio check.", listed).await;
    assert_eq!(unit(), "E851");
}

#[tokio::test]
async fn one_crew_with_two_names() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, "House fire, 8630 Fenton Street, Engine 814, Rescue Squad 814, Battalion Chief 884.").await;
    for (radio, alias, key) in [(1, "SQ 814 OIC_N", "RS814"), (2, "CHIEF 884", "BC884")] {
        assert_eq!(r.say_with(100 + radio, TAC, radio, "We're on scene.", |c| c.sources[0].alias = Some(alias.into())).await, id, "{alias}");
        assert_eq!(r.unit(key).radio_ids, [radio]);
    }
    assert_eq!(r.count("SELECT COUNT(*) FROM units"), 3);
    // The fuller name comes later.
    r.say_with(200, TAC, 3, "Radio check.", |c| c.sources[0].alias = Some("SQ 806".into())).await;
    r.say(300, DISPATCH, CONSOLE, "House fire, 900 Thayer Avenue, Rescue Squad 806.").await;
    assert_eq!((r.unit("RS806").name.as_str(), r.unit("RS806").radio_ids.as_slice()), ("Rescue Squad 806", [3].as_slice()));
}

#[tokio::test]
async fn a_garbled_name_goes_by_the_radio() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, "Engine 851, chest pain, 900 Thayer Avenue.").await;
    assert_eq!(r.say_with(60, TAC, 4851, "Engine 81 on scene.", |c| c.sources[0].alias = Some("E 851 OIC".into())).await, id);
    assert_eq!((r.unit("E851").status, r.count("SELECT COUNT(*) FROM units")), (UnitStatus::OnScene, 1));
}

#[tokio::test]
async fn learning_from_a_conversation() {
    let r = Radio::new(None);
    r.say(0, DISPATCH, CONSOLE, "Medic 832, chest pain, 900 Thayer Avenue.").await;
    let talk = |said: &'static str| move |c: &mut sm_core::Call| {
        c.sources.push(sm_core::CallSource { radio_id: CONSOLE, ..c.sources[0].clone() });
        c.segments = vec![sm_core::Segment { text: said.into(), radio_id: Some(31401), ..Default::default() }, sm_core::Segment { text: "Copy.".into(), radio_id: Some(CONSOLE), ..Default::default() }];
    };
    let known = || r.count("SELECT COUNT(*) FROM radios WHERE radio_id=31401 AND unit_id IS NOT NULL AND unit_confidence>=0.5");
    r.say_with(60, TAC, 31401, "Medic 832 on scene. Copy.", talk("Medic 832 on scene.")).await;
    assert_eq!(known(), 0, "once may be somebody calling them");
    r.say_with(200, TAC, 31401, "Medic 832 on scene. Copy.", talk("Medic 832 on scene.")).await;
    assert_eq!(known(), 1);
}

#[tokio::test]
async fn another_address_is_no_answer() {
    let r = Radio::new(None);
    let first = r.say(0, POLICE, CONSOLE, "Baker 4, check on the welfare, Georgia Avenue and Colesville Road.").await.unwrap();
    // Somebody else, about something else, half a minute later.
    assert_eq!(r.say(30, POLICE, 700, "I'll be at 4511 Walsh Street, suspicious vehicle.").await, None);
    // The officer names a street in passing.
    r.say(40, POLICE, 704, "Baker 4 en route.").await;
    r.say(400, POLICE, 704, "Baker 4, he was last seen at 900 Thayer Avenue.").await;
    assert_eq!(r.incident(first).address.as_deref(), Some("Georgia Avenue and Colesville"));
}

#[tokio::test]
async fn what_crews_report_along_the_way() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, "Fire alarm, 8630 Fenton Street, Engine 74.").await.unwrap();
    r.say(100, DISPATCH, CONSOLE, "House fire, 8630 Fenton Street, Truck 12.").await;
    assert_eq!(r.incident(id).summary.as_deref(), Some("Structure fire at 8630 Fenton Street"), "the note keeps up with the kind");
    r.say(200, TAC, 101, "Engine 74 responding.").await;
    // Whoever describes the building is there.
    assert_eq!(r.say(300, TAC, 101, "Two story house, smoke showing.").await, Some(id));
    assert_eq!(r.unit("E74").status, UnitStatus::OnScene);
    r.say(500, TAC, 101, "Engine 74, fire is knocked down, primary is negative.").await;
    r.say(520, TAC, 101, "Engine 74, again, the primary is negative. Is the fire out?").await;
    assert_eq!(r.incident(id).progress, ["Smoke showing", "Fire knocked down", "First search clear"]);
    r.say(600, TAC, 101, "Engine 74, mark the fire under control.").await;
    let i = r.incident(id);
    assert_eq!((i.status, i.status_at), (IncidentStatus::UnderControl, Some(r.t0 + 500_000)), "knocked down already counted");
}

#[tokio::test]
async fn two_counties_on_one_call() {
    let r = Radio::new(None);
    let next = r.neighbour();
    let home = r.tune(next);
    // Theirs is misheard, but the map put both at the same house.
    let id = r.say(0, DISPATCH, CONSOLE, "3120 Perchman Drive, injured person from a fall, Engine 841, Medic 712.").await.unwrap();
    r.tune(home);
    assert_eq!(r.say(60, DISPATCH, CONSOLE, "3120 Birchmont Drive, injured person from a fall, Medic 712, respond on 8 Alpha 1.").await, Some(id));
    let names = || { let mut n: Vec<_> = r.incident(id).units.into_iter().map(|u| u.name).collect(); n.sort(); n };
    assert_eq!(names(), ["Engine 841", "Medic 712"], "one crew, whoever names it");
    // Heard at home and on the neighbours' channel, it is still the same crew.
    assert_eq!(r.say(90, DISPATCH, 712, "Medic 712 responding.").await, Some(id));
    r.tune(next);
    assert_eq!(r.say(300, TAC, 9712, "Medic 712 on scene.").await, Some(id));
    // The channel both were told to use is this incident's, though home named it.
    assert_eq!(r.say(400, TAC, 555, "Patient is conscious, we need a hand with the stairs.").await, Some(id));
    r.tune(home);
    r.say(900, DISPATCH, 712, "Medic 712 transporting one to Holy Cross Hospital.").await;
    let medic = r.incident(id).units.into_iter().find(|u| u.name == "Medic 712").unwrap();
    assert_eq!(medic.status, UnitStatus::Transporting);
    assert!(medic.en_route_at < medic.on_scene_at && medic.on_scene_at < medic.transporting_at);
    assert_eq!(names().len(), 2);
}

#[tokio::test]
async fn one_fire_that_the_map_put_in_two_towns() {
    let r = Radio::new(None);
    let next = r.neighbour();
    let at = |lat: f64| move |c: &mut Call| c.placement = Some(Placement { lat, lon: -77.0, label: "1290 Main St".into(), confidence: 0.94, radius_m: 15.0, method: GeoMethod::AddressPoint, ..Default::default() });
    let home = r.tune(next);
    let fire = r.say_with(0, DISPATCH, CONSOLE, "1290 Main Street, structure fire, Engine 849, Truck 715, Truck 814.", at(39.1)).await.unwrap();
    r.tune(home);
    assert_eq!(r.say_with(45, DISPATCH, CONSOLE, "1290 Main Street, structure fire, Truck 715.", at(39.3)).await, Some(fire));
    assert!((r.incident(fire).placement.unwrap().lat - 39.1).abs() < 0.001, "it stays where it was");
    // Other crews to the other town's Main Street: two fires.
    assert_ne!(r.say_with(90, DISPATCH, CONSOLE, "1290 Main Street, structure fire, Engine 74.", at(39.3)).await, Some(fire));
}

#[tokio::test]
async fn counties_with_the_same_unit_numbers_stay_apart() {
    let r = Radio::new(None);
    let next = r.neighbour();
    let fire = r.say(0, DISPATCH, CONSOLE, "Box alarm, house fire, 8630 Fenton Street. Engine 74, Truck 12.").await.unwrap();
    let home = r.tune(next);
    let fall = r.say(30, DISPATCH, CONSOLE, "3120 Birchmont Drive, injured person from a fall, Engine 74.").await.unwrap();
    assert_ne!(fire, fall);
    assert_eq!(r.say(60, DISPATCH, 74, "Engine 74 on scene.").await, Some(fall));
    r.tune(home);
    assert_eq!(r.say(80, DISPATCH, 101, "Engine 74 responding.").await, Some(fire));
    assert_eq!((r.incident(fire).units.len(), r.incident(fall).units.len()), (2, 1));
}

#[tokio::test]
async fn all_other_units_can_return() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, FIRE).await.unwrap();
    r.say(300, TAC, 101, "Engine 74 on scene.").await;
    let clear = |i: &sm_core::Incident| i.units.iter().filter(|u| u.cleared_at.is_some()).count();
    r.say(400, TAC, 101, "Engine 74, once we are done all other units can return in service.").await;
    assert_eq!(clear(&r.incident(id)), 0, "not yet");
    r.say(500, TAC, 101, "Engine 74 is holding here. All other units can return in service.").await;
    let i = r.incident(id);
    assert_eq!((clear(&i), i.closed_at, r.unit("E74").incident_id), (3, None, Some(id)));
    assert_eq!((r.unit("T12").status, r.unit("BC704").status), (UnitStatus::Available, UnitStatus::Available));
}

#[tokio::test]
async fn a_second_alarm_next_door_is_the_same_fire() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, "7171 Sample School Road, mutual aid to Howard County, house fire, Tanker 704.").await.unwrap();
    assert_eq!(r.say(700, DISPATCH, CONSOLE, "7167 Sample School Road, mutual aid to Howard County, second alarm on the house fire, Engine 715.").await, Some(id));
    // Two people ill in one street are two calls.
    let ill = r.say(710, DISPATCH, CONSOLE, "2210 Bel Pre Road, chest pain, Medic 25.").await.unwrap();
    assert_ne!(r.say(800, DISPATCH, CONSOLE, "2214 Bel Pre Road, chest pain, Medic 31.").await, Some(ill));
}

#[tokio::test]
async fn crews_that_press_buttons_still_give_it_away() {
    let r = Radio::new(None);
    r.sql("INSERT INTO talkgroups(system_id,tgid,label,service,role) SELECT id,40,'EMRC','ems','hospital' FROM systems");
    let id = r.say(0, DISPATCH, CONSOLE, "12401 Georgia Avenue, chest pain, Engine 719, Ambulance 731.").await.unwrap();
    assert_eq!(r.say(420, TAC, 7310, "Ambulance 731, patient side.").await, Some(id));
    assert_eq!(r.unit("AMB731").status, UnitStatus::OnScene);
    // Nobody says "transporting", but the hospital is told who is coming.
    assert_eq!(r.say(1500, 40, 7310, "EMRC, EMRC, Ambulance 731 requesting a consult with Suburban.").await, Some(id));
    assert_eq!(r.unit("AMB731").status, UnitStatus::Transporting);
    // An engine's crew riding along doesn't make the engine an ambulance.
    r.say(1510, 40, 7190, "Engine 719, we have a 60 year old male.").await;
    assert_eq!(r.unit("E719").status, UnitStatus::Dispatched);
    r.say(1800, DISPATCH, CONSOLE, "Okay, 719, 731, you've been placed in service.").await;
    assert!(r.incident(id).units.iter().all(|u| u.cleared_at.is_some()), "{:?}", r.incident(id).units);
}

#[tokio::test]
async fn one_crew_clears_and_the_rest_go_quietly() {
    let r = Radio::new(None);
    let fire = r.say(0, DISPATCH, CONSOLE, FIRE.trim_end_matches(", Medic 25, Battalion Chief 704.")).await.unwrap();
    let fall = r.say(60, DISPATCH, CONSOLE, "3120 Birchmont Drive, injured person from a fall, Engine 19, Medic 31.").await.unwrap();
    r.say(600, DISPATCH, 101, "Engine 74 is in service.").await;
    r.say(610, DISPATCH, 119, "Engine 19 is in service.").await;
    // The others still talk, so they are still there.
    assert_eq!(r.say(1000, TAC, 112, "Truck 12 is still on scene.").await, Some(fire));
    r.wait_until(1300).await;
    assert_eq!(r.incident(fire).closed_at, None);
    r.wait_until(1700).await;
    let i = r.incident(fire);
    assert_eq!((i.close_reason.as_deref(), r.unit("T12").status), (Some("quiet"), UnitStatus::Unknown), "a guess isn't told as heard");
    // The medic may well be with the patient.
    assert_eq!(r.incident(fall).closed_at, None);
}

/// The county's list still has the old channel of the same name. Crews are sent to the one that is in use,
/// and once several incidents were, chatter there without a name or a place is nobody's.
#[tokio::test]
async fn two_channels_with_one_name() {
    let r = Radio::new(None);
    r.sql("INSERT INTO talkgroups(system_id,tgid,label,name,service,role) VALUES(1,20,'7A1 Ops 1','7A1 Ops 1','fire','tactical'),(1,22,'7A1 Ops 1','7A1 Ops 1 (North)','fire','tactical')");
    r.say(0, 22, 0, "Radio check.").await;
    let mut ids = vec![];
    for (n, street) in ["12401 Georgia Avenue", "8630 Fenton Street", "900 Thayer Avenue"].iter().enumerate() {
        ids.push(r.say(100 + n as i64 * 100, DISPATCH, CONSOLE, &format!("{street}, chest pain, Medic 7{n}1, Ambulance 7{n}1, respond on 7 Alpha 1.")).await.unwrap());
    }
    assert_eq!(r.count("SELECT COUNT(*) FROM incidents WHERE json_extract(state,'$.given[1]')=22"), 3);
    assert_eq!(r.say(420, 22, 0, "Medic 721 on scene.").await, Some(ids[2]));
    assert_eq!(r.say(460, 22, 0, "I can see what's in it.").await, None);
}

#[tokio::test]
async fn read_out_again_on_the_working_channel() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, "2210 Bel Pre Road, Unit No. 3, cardiac arrest, ALS2, Paramedic Engine 719, Ambulance 742, EMS 701.").await.unwrap();
    assert_eq!(r.say(118, TAC, CONSOLE, "ALS 742 Bravo, EMS 701, responding cardiac arrest ALS 2, 2210 Bel Pre Road, Unit Number 3.").await, Some(id));
    // The flat misheard, the crews the same.
    assert_eq!(r.say(150, TAC, CONSOLE, "EMS 701, responding cardiac arrest, 2210 Bel Pre Road, Unit Number 8.").await, Some(id));
    // A number half heard, but the map knew the house.
    let fall = r.say(160, DISPATCH, CONSOLE, "3120 Birchmont Drive, injured person from a fall, Engine 19.").await.unwrap();
    assert_eq!(r.say(260, TAC, CONSOLE, "Responding to the fall, 312 Birchmont Drive.").await, Some(fall));
    for again in ["Responding, 31 pound, 20 Birchmont Drive.", "Responding to the fall, 3128 Birchmont Drive.", "Medical at 55 West Third Drive, 3120 Birchmont Drive."] {
        assert_eq!(r.say(300, TAC, CONSOLE, again).await, Some(fall), "{again}");
    }
    // Another flat and another crew is another call.
    assert_ne!(r.say(200, DISPATCH, CONSOLE, "2210 Bel Pre Road, Unit Number 12, chest pain, Medic 31.").await, Some(id));
}

#[tokio::test]
async fn read_back_with_another_flat() {
    let r = Radio::new(None);
    let sick = r.say(0, DISPATCH, CONSOLE, "Medic 40, chest pain, 900 Thayer Avenue, apartment 204.").await.unwrap();
    assert_eq!(r.say(130, TAC, 555, "Chest pain, 900 Thayer Avenue, apartment 211, medic 14 responding.").await, Some(sick));
    // Two calls in the building: the crew's channel can mean either, so the flat decides.
    let other = r.say(200, DISPATCH, CONSOLE, "Medic 41, chest pain, 900 Thayer Avenue, apartment 512.").await.unwrap();
    assert_ne!(sick, other);
    assert_eq!(r.say(240, TAC, 556, "Chest pain, 900 Thayer Avenue, apartment 512, responding.").await, Some(other));
}

#[tokio::test]
async fn crews_repeating_a_dispatch_open_nothing_new() {
    let r = Radio::new(None);
    let crash = r.say(0, DISPATCH, CONSOLE, "Engine 19, Medic 31, respond to 12401 Georgia Avenue for the personal injury accident.").await.unwrap();
    // The street came out as nonsense, but it is the same crew right after.
    assert_eq!(r.say(60, TAC, 555, "Engine 19 respond to Tillery View Drive and Marigold Park Road for the personal injury accident.").await, Some(crash));
    // Another crash for somebody else is its own.
    let other = r.say(200, DISPATCH, CONSOLE, "Engine 74, respond to 8630 Fenton Street for the personal injury accident.").await;
    assert!(other.is_some_and(|o| o != crash));
}

#[tokio::test]
async fn a_crew_never_heard_from_doesnt_keep_an_urgent_call_open() {
    let r = Radio::new(None);
    let silent = r.say(0, DISPATCH, CONSOLE, "Ambulance 716, unconscious person, 4511 Walsh Street.").await.unwrap();
    let talking = r.say(5, DISPATCH, CONSOLE, "Ambulance 742, unconscious person, 7101 Democracy Boulevard.").await.unwrap();
    assert_eq!(r.incident(silent).priority, r.incident(talking).priority);
    assert_eq!(r.say(60, DISPATCH, 742, "Ambulance 742 is on the scene.").await, Some(talking));
    r.wait_until(29 * 60).await;
    assert_eq!(r.incident(silent).closed_at, None);
    r.wait_until(33 * 60).await;
    assert_eq!(r.incident(silent).close_reason.as_deref(), Some("quiet"));
    assert_eq!(r.incident(talking).closed_at, None, "somebody is known to be there");
    // An hour later it would be about something else, but now they are still there.
    assert_eq!(r.say(36 * 60, DISPATCH, 716, "Ambulance 716 is on the scene.").await, Some(silent));
    let i = r.incident(silent);
    assert_eq!((i.closed_at, i.status, i.units[0].cleared_at), (None, IncidentStatus::OnScene, None));
}

#[tokio::test]
async fn a_crew_on_its_next_call_doesnt_bring_the_last_one_back() {
    let r = Radio::new(None);
    let first = r.say(0, DISPATCH, CONSOLE, "Ambulance 716, unconscious person, 4511 Walsh Street.").await.unwrap();
    r.wait_until(33 * 60).await;
    assert!(r.incident(first).closed_at.is_some());
    let next = r.say(35 * 60, DISPATCH, CONSOLE, "Ambulance 716, chest pain, 7101 Democracy Boulevard.").await.unwrap();
    assert_eq!(r.say(40 * 60, DISPATCH, 716, "Ambulance 716 is on the scene.").await, Some(next));
    assert!(r.incident(first).closed_at.is_some());
    // Nor does a word much later.
    let r = Radio::new(None);
    let old = r.say(0, DISPATCH, CONSOLE, "Ambulance 716, unconscious person, 4511 Walsh Street.").await.unwrap();
    r.wait_until(33 * 60).await;
    assert_eq!(r.say(70 * 60, DISPATCH, 716, "Ambulance 716 is on the scene.").await, None);
    assert!(r.incident(old).closed_at.is_some());
}

#[tokio::test]
async fn an_incident_nobody_is_known_to_be_on_doesnt_linger() {
    let r = Radio::new(None);
    let shots = r.say(0, POLICE, 700, "We've got shots fired at 4511 Walsh Street.").await.unwrap();
    assert!(r.incident(shots).units.is_empty());
    assert_eq!(r.say(60, POLICE, 700, "I'm on the way.").await, Some(shots), "right after, it is still about that");
    // Long after, the same radio signs off. That is no news of the shots.
    assert_eq!(r.say(25 * 60, POLICE, 700, "I'm out of service.").await, None);
    r.wait_until(29 * 60).await;
    assert_eq!(r.incident(shots).closed_at, None);
    r.wait_until(32 * 60).await;
    assert_eq!(r.incident(shots).close_reason.as_deref(), Some("quiet"));
}

/// Officers nobody caught the name of still say when they are done.
#[tokio::test]
async fn an_officer_nobody_can_name_clears_it() {
    let r = Radio::new(None);
    let fight = r.say(0, POLICE, 700, "We've got a fight at 4511 Walsh Street.").await.unwrap();
    assert_eq!(r.say(60, POLICE, 700, "You can show me clear.").await, Some(fight));
    assert!(r.incident(fight).units.is_empty());
    r.wait_until(10 * 60).await;
    assert_eq!(r.incident(fight).closed_at, None, "somebody may still say more");
    r.wait_until(12 * 60).await;
    assert_eq!(r.incident(fight).close_reason.as_deref(), Some("quiet"));

    // Somebody on the way after that isn't clear.
    let r = Radio::new(None);
    let fight = r.say(0, POLICE, 700, "We've got a fight at 4511 Walsh Street.").await.unwrap();
    r.say(60, POLICE, 700, "You can show me clear.").await;
    assert_eq!(r.say(90, POLICE, 700, "I'm on the way.").await, Some(fight));
    r.wait_until(13 * 60).await;
    assert_eq!(r.incident(fight).closed_at, None);
}

/// An AI that answers the same each time, and remembers what it was asked.
#[derive(Default)]
struct Helper { note: Option<&'static str>, over: Option<&'static str>, same: bool, fails: bool, asked: Mutex<Vec<String>> }
impl Helper {
    fn times(&self, what: &str) -> usize {
        self.asked.lock().unwrap().iter().filter(|a| a.starts_with(what)).count()
    }
    fn hear(&self, what: &str, story: &str) -> anyhow::Result<()> {
        self.asked.lock().unwrap().push(format!("{what} {story}"));
        anyhow::ensure!(!self.fails, "no AI");
        Ok(())
    }
}
#[async_trait::async_trait]
impl Judge for Helper {
    async fn same_incident(&self, _: &str, _: &[String]) -> anyhow::Result<Option<usize>> { Ok(None) }
    fn is_ready(&self) -> bool { true }
    async fn note(&self, story: &str) -> anyhow::Result<Option<String>> { self.hear("note", story)?; Ok(self.note.map(Into::into)) }
    async fn is_over(&self, story: &str) -> anyhow::Result<Option<(i64, String)>> { self.hear("over", story)?; Ok(self.over.map(|w| (1, w.into()))) }
    async fn same_event(&self, a: &str, b: &str) -> anyhow::Result<bool> { self.hear("same", &format!("{a} {b}"))?; Ok(self.same) }
}

#[tokio::test]
async fn the_ai_writes_what_happened_until_a_person_does() {
    let j = Arc::new(Helper { note: Some("House fire, now out."), ..Default::default() });
    let r = Radio::new(Some(j.clone()));
    let help = async |s: i64| r.cad.help(r.t0 + s * 1000).await.unwrap();
    let id = r.say(0, DISPATCH, CONSOLE, FIRE).await.unwrap();
    help(60).await;
    assert_eq!(j.times("note"), 0, "one call says no more than the title");
    r.say(70, DISPATCH, 174, "Engine 74 responding.").await;
    help(75).await;
    assert_eq!(j.times("note"), 0, "they are still talking");
    help(120).await;
    help(400).await;
    assert_eq!(j.times("note"), 1, "nothing new was said since");
    assert_eq!((r.incident(id).summary.as_deref(), r.incident(id).summary_by_ai), (Some("House fire, now out."), true));
    r.cad.edit(id, IncidentEdit { summary: Some("Chimney fire".into()), ..Default::default() }, "sam").await.unwrap();
    assert!(!r.incident(id).summary_by_ai);
    r.say(500, DISPATCH, 174, "Engine 74 on scene.").await;
    help(700).await;
    assert_eq!((j.times("note"), r.incident(id).summary.as_deref()), (1, Some("Chimney fire")));
}

#[tokio::test]
async fn the_ai_closes_what_sounds_finished_once_it_is_quiet() {
    let j = Arc::new(Helper { over: Some("all units are clear"), ..Default::default() });
    let r = Radio::new(Some(j.clone()));
    let help = async |s: i64| r.cad.help(r.t0 + s * 1000).await.unwrap();
    let kept = r.say(0, DISPATCH, CONSOLE, "Engine 7, fire alarm, 7101 Democracy Boulevard.").await.unwrap();
    r.cad.edit(kept, IncidentEdit { pinned: Some(true), ..Default::default() }, "sam").await.unwrap();
    let id = r.say(1, DISPATCH, CONSOLE, "Engine 5, fire alarm, 4511 Walsh Street.").await.unwrap();
    r.say(20, DISPATCH, 105, "Engine 5 responding.").await;
    help(500).await;
    assert_eq!(j.times("over"), 0, "not quiet long enough");
    help(950).await;
    let i = r.incident(id);
    assert_eq!((i.close_reason.as_deref(), r.incident(kept).closed_at), (Some("quiet"), None), "a pinned one stays");
    assert_eq!(r.count("SELECT COUNT(*) FROM incident_events WHERE kind='closed' AND text LIKE 'AI:%all units are clear%'"), 1);
    // A mistake puts itself right.
    assert_eq!(r.say(1000, DISPATCH, CONSOLE, "Engine 5, fire alarm again, 4511 Walsh Street.").await, Some(id));
    assert_eq!(r.incident(id).closed_at, None);
}

#[tokio::test]
async fn nobody_is_asked_twice_whether_a_quiet_incident_is_over() {
    let j = Arc::new(Helper::default());
    let r = Radio::new(Some(j.clone()));
    let id = r.say(0, DISPATCH, CONSOLE, "Engine 5, fire alarm, 4511 Walsh Street.").await.unwrap();
    r.say(20, DISPATCH, 105, "Engine 5 responding.").await;
    for s in [950, 970, 990] { r.cad.help(r.t0 + s * 1000).await.unwrap(); }
    assert_eq!((j.times("over"), r.incident(id).closed_at), (1, None));
    r.cfg.update(|c| c.cad.ai_close = false).unwrap();
    r.say(1000, DISPATCH, 105, "Engine 5 on scene.").await;
    r.cad.help(r.t0 + 2_000_000).await.unwrap();
    assert_eq!(j.times("over"), 1, "switched off");
}

const TWICE: [&str; 2] = ["Engine 5, Truck 12, house fire, 8630 Fenton Street.", "Engine 19, fire alarm, 900 Thayer Avenue."];

#[tokio::test]
async fn incidents_listed_twice_are_pointed_out() {
    let j = Arc::new(Helper { same: true, ..Default::default() });
    let r = Radio::new(Some(j.clone()));
    let help = async |s: i64| r.cad.help(r.t0 + s * 1000).await.unwrap();
    let a = r.say(0, DISPATCH, CONSOLE, TWICE[0]).await.unwrap();
    let b = r.say(60, DISPATCH, CONSOLE, TWICE[1]).await.unwrap();
    let far = r.say(61, DISPATCH, CONSOLE, "Engine 31, house fire, 15 Oak Street.").await.unwrap();
    help(90).await;
    assert_eq!((r.incident(a).same_as, r.incident(b).same_as, r.incident(far).same_as), (Some(b), Some(a), None));
    assert_eq!(j.times("same"), 1, "one that is miles away isn't asked about");
    r.cad.edit(b, IncidentEdit { not_same: Some(a), ..Default::default() }, "sam").await.unwrap();
    r.say(95, DISPATCH, 119, "Engine 19 responding.").await;
    help(120).await;
    assert_eq!((r.incident(a).same_as, r.incident(b).same_as, j.times("same")), (None, None, 1), "a person said no");
}

/// An AI that would join anything isn't asked about two that one call named, each at its own address.
#[tokio::test]
async fn two_calls_read_out_together_are_never_merged() {
    let j = Arc::new(Helper { same: true, ..Default::default() });
    let r = Radio::new(Some(j.clone()));
    r.cfg.update(|c| c.cad.ai_duplicates = "merge".into()).unwrap();
    r.say(0, DISPATCH, CONSOLE, "Engine 5, house fire, 8630 Fenton Street. Engine 19, fire alarm, 900 Thayer Avenue.").await;
    assert_eq!(r.open().len(), 2);
    r.cad.help(r.t0 + 90_000).await.unwrap();
    assert_eq!((r.open().len(), j.times("same")), (2, 0));
}

#[tokio::test]
async fn incidents_listed_twice_are_merged_when_allowed() {
    for by_hand in [false, true] {
        let r = Radio::new(Some(Arc::new(Helper { same: true, ..Default::default() })));
        r.cfg.update(|c| c.cad.ai_duplicates = "merge".into()).unwrap();
        let a = r.say(0, DISPATCH, CONSOLE, TWICE[0]).await.unwrap();
        let b = r.say(60, DISPATCH, CONSOLE, TWICE[1]).await.unwrap();
        if by_hand {
            r.cad.edit(b, IncidentEdit { priority: Some(Priority::P2), ..Default::default() }, "sam").await.unwrap();
        }
        r.cad.help(r.t0 + 90_000).await.unwrap();
        assert_eq!(r.open().len(), if by_hand { 2 } else { 1 });
        assert_eq!(r.incident(a).same_as, by_hand.then_some(b), "what a person worked on is only pointed out");
        if !by_hand { assert_eq!((r.incident(a).units.len(), r.incident(b).close_reason.as_deref()), (3, Some("merged"))); }
    }
}

/// "Gabby Lane" was put in another town, as a suggestion nobody is shown a pin for.
#[tokio::test]
async fn a_place_that_is_only_a_guess_does_not_keep_two_listings_apart() {
    const FIGHT: [&str; 2] = ["respond to 305 Plumdon Road for a male with a knife.", "respond to Gabby Lane for a male with a knife, wearing a dark jacket."];
    for (guess, later, crew, asked) in [(true, 34, false, 1), (false, 34, false, 0), (true, 700, false, 0), (true, 34, true, 0)] {
        let j = Arc::new(Helper { same: true, ..Default::default() });
        let r = Radio::new(Some(j.clone()));
        let at = |lat: f64| Some(Placement { lat, lon: -76.95, label: "Somewhere".into(), confidence: if guess { 0.4 } else { 0.9 }, radius_m: 20.0, ..Default::default() });
        let words = |n: usize| if crew { format!("Charles {}, {}", 21 + n, FIGHT[n]) } else { FIGHT[n].to_string() };
        let a = r.say_with(0, POLICE, 105, &words(0), |c| c.placement = at(38.96)).await.unwrap();
        let b = r.say_with(later, POLICE, 105, &words(1), |c| c.placement = at(39.10)).await.unwrap();
        assert_ne!(a, b);
        r.cad.help(r.t0 + (later + 30) * 1000).await.unwrap();
        assert_eq!(j.times("same"), asked, "guess {guess}, {later} s later, crews {crew}");
    }
}

#[tokio::test]
async fn an_ai_that_fails_changes_nothing() {
    let j = Arc::new(Helper { fails: true, ..Default::default() });
    let r = Radio::new(Some(j.clone()));
    let id = r.say(0, DISPATCH, CONSOLE, "Engine 5, fire alarm, 4511 Walsh Street.").await.unwrap();
    r.say(20, DISPATCH, 105, "Engine 5 responding.").await;
    for s in [950, 970] { r.cad.help(r.t0 + s * 1000).await.unwrap(); }
    assert_eq!((j.times("over"), r.incident(id).closed_at), (2, None), "asked again once it may answer");
}

#[tokio::test]
async fn a_crew_held_ready_is_done() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, "3120 Birchmont Drive, injured person from a fall, Medic 31.").await.unwrap();
    r.say(300, TAC, 131, "Medic 31 on scene.").await;
    r.say(900, TAC, 131, "Medic 31, you can hold us ready, patient refusal.").await;
    assert_eq!((r.unit("M31").status, r.unit("M31").incident_id), (UnitStatus::Available, None));
    r.wait_until(1100).await;
    assert_eq!(r.incident(id).close_reason.as_deref(), Some("radio"));
}

/// The same officers half an hour later, about cars nobody sent them to.
#[tokio::test]
async fn officers_on_something_new_dont_keep_the_last_one_open() {
    let r = Radio::new(None);
    const MIN: i64 = 60;
    let id = r.say(0, POLICE, CONSOLE, "Charles 34, Charles 35, respond for a suicidal subject, 900 Thayer Avenue.").await.unwrap();
    r.say(5 * MIN, POLICE, 134, "Charles 34 on scene.").await;
    let heard = r.incident(id).updated_at;
    // Soon after, whatever they say is about it.
    assert_eq!(r.say(15 * MIN, POLICE, 134, "Charles 34, he is speaking with us now.").await, Some(id));
    let last = r.incident(id).updated_at;
    assert!(last > heard);
    // Later it is still listed there, but doesn't count as news of it.
    r.say(40 * MIN, POLICE, 134, "Charles 34, the garage door is up and nobody answers.").await;
    assert_eq!(r.incident(id).updated_at, last);
    // The address does, as does its crew leaving.
    assert_eq!(r.say(42 * MIN, POLICE, 134, "Charles 34, back at 900 Thayer Avenue.").await, Some(id));
    assert!(r.incident(id).updated_at > last);
}

#[tokio::test]
async fn a_head_count_is_not_the_end_of_a_fire() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, FIRE).await.unwrap();
    let ai = |text: &str, says: IncidentStatus| Extraction { incident_status: Some(says), is_incident_related: true, ..sm_ai::rules::extract(&sm_ai::ExtractRequest { transcript: text.into(), service: sm_core::Service::Fire, role: sm_core::TalkgroupRole::Tactical, ..Default::default() }) };
    r.say(240, TAC, 101, "Engine 74 on scene, smoke showing.").await;
    // An AI may take these for the end. The words don't say so.
    for (at, radio, said, says) in [(300, 101, "Engine 74 to command, we have one line on the fire.", IncidentStatus::UnderControl), (400, 101, "Engine 74 has par. Par complete, 1148.", IncidentStatus::Closed), (420, 112, "Truck 12 is back in service.", IncidentStatus::Closed), (440, 101, "Engine 74, primary is complete.", IncidentStatus::Closed)] {
        assert_eq!(r.say_read(at, TAC, radio, said, ai(said, says)).await, Some(id), "{said}");
        assert_eq!((r.incident(id).closed_at, r.incident(id).status), (None, IncidentStatus::OnScene), "{said}");
    }
    let said = "Engine 74, the fire is under control.";
    r.say_read(500, TAC, 101, said, ai(said, IncidentStatus::UnderControl)).await;
    assert_eq!(r.incident(id).status, IncidentStatus::UnderControl);
    let said = "Command terminated, all units can clear.";
    r.say_read(600, TAC, 101, said, ai(said, IncidentStatus::Closed)).await;
    assert_eq!(r.incident(id).close_reason.as_deref(), Some("radio"));
}

#[tokio::test]
async fn a_fire_called_over_too_soon_comes_back() {
    let over = "Command terminated, all units can clear.";
    // Somebody new arrives on its channel.
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, FIRE).await.unwrap();
    r.say(240, TAC, 101, "Engine 74 on scene, smoke showing.").await;
    r.say(500, TAC, 112, "Truck 12 is back in service.").await;
    r.say(600, TAC, 101, over).await;
    assert!(r.incident(id).closed_at.is_some());
    assert_eq!(r.say(680, TAC, 178, "Engine 78 is on scene, ready for assignment.").await, Some(id));
    let i = r.incident(id);
    assert_eq!((i.closed_at, i.status, r.unit("E74").incident_id, r.unit("E78").incident_id), (None, IncidentStatus::OnScene, Some(id), Some(id)));
    assert_eq!(r.unit("T12").incident_id, None, "it had left before");
    // Leaving doesn't bring it back, nor does an arrival long after.
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, FIRE).await.unwrap();
    r.say(240, TAC, 101, "Engine 74 on scene, smoke showing.").await;
    r.say(600, TAC, 101, over).await;
    r.say(660, TAC, 101, "Engine 74 is in service.").await;
    assert!(r.incident(id).closed_at.is_some());
    r.say(1300, TAC, 178, "Engine 78 is on scene.").await;
    assert!(r.incident(id).closed_at.is_some());
    // A crew that is on its next call by then stays there.
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, FIRE).await.unwrap();
    r.say(240, TAC, 101, "Engine 74 on scene.").await;
    r.say(600, TAC, 101, over).await;
    let next = r.say(660, DISPATCH, CONSOLE, "Engine 74, chest pain, 7101 Democracy Boulevard.").await.unwrap();
    assert_eq!(r.say(800, DISPATCH, 101, "Engine 74 on scene.").await, Some(next));
    assert!(r.incident(id).closed_at.is_some());
}

#[tokio::test]
async fn crews_at_a_fire_may_be_quiet_for_a_while() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, FIRE).await.unwrap();
    r.say(240, TAC, 101, "Engine 74 on scene, smoke showing.").await;
    r.say(260, TAC, 112, "Truck 12 on scene.").await;
    r.say(280, TAC, 104, "Battalion Chief 704 on scene.").await;
    r.say(300, TAC, 131, "Medic 25 is in service.").await;
    r.say(600, TAC, 112, "Truck 12 is back in service.").await;
    r.wait_until(600 + 15 * 60).await;
    assert_eq!(r.incident(id).closed_at, None, "two are still inside");
    // With one left it goes as before.
    r.say(1600, TAC, 104, "Battalion Chief 704 is in service.").await;
    r.wait_until(1600 + 11 * 60).await;
    assert_eq!(r.incident(id).close_reason.as_deref(), Some("quiet"));
}

#[tokio::test]
async fn letting_one_crew_go_does_not_end_it_for_who_stays() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, "Engine 19, Medic 31, personal injury collision, Georgia Avenue and Colesville Road.").await.unwrap();
    let over = || Extraction { incident_status: Some(IncidentStatus::Closed), is_incident_related: true, by: "ai".into(), ..Default::default() };
    r.say_read(120, DISPATCH, 119, "Two vehicles, minor damage. We will be out investigating. You can cancel the medic and put them back in service.", over()).await;
    assert_eq!(r.incident(id).closed_at, None);
    r.say(130, DISPATCH, 119, "Engine 19 on scene.").await;
    assert_eq!(r.say_read(400, DISPATCH, 119, "Engine 19, no more help needed, you can close this one out.", over()).await, Some(id));
    assert_eq!(r.incident(id).close_reason.as_deref(), Some("radio"));
}

#[tokio::test]
async fn that_is_clear_does_not_end_anything() {
    let r = Radio::new(None);
    let id = r.say(0, POLICE, CONSOLE, "Charles 45, respond to 51 University Boulevard for a disturbance.").await.unwrap();
    r.say(20, POLICE, 700, "Charles 45 en route.").await;
    // An AI takes the answer for the end, of the incident and of the unit's part in it.
    let done = |unit: &str| Extraction { incident_status: Some(IncidentStatus::Closed), units: vec![UnitMention { name: unit.into(), status: Some(UnitStatus::Available) }], is_incident_related: true, by: "ai".into(), ..Default::default() };
    assert_eq!(r.say_read(60, POLICE, 700, "Charles 45, that's clear, eyes on the vehicle.", done("Charles 45")).await, Some(id));
    r.wait_until(60 + 5 * 60).await;
    assert_eq!((r.incident(id).closed_at, r.unit("C-45").status), (None, UnitStatus::EnRoute));
    // Its own "clear" is about the unit, and with nobody left it closes by itself.
    r.say_read(400, POLICE, 700, "Charles 45, I'm clear.", done("Charles 45")).await;
    assert_eq!(r.incident(id).closed_at, None);
    r.wait_until(400 + 4 * 60).await;
    assert_eq!(r.incident(id).close_reason.as_deref(), Some("radio"));
    // Said in so many words, it is over at once.
    let id = r.say(1000, POLICE, CONSOLE, "Charles 45, vehicle collision, 51 University Boulevard.").await.unwrap();
    r.say_read(1100, POLICE, 700, "Charles 45, that's clear, no wreckers needed.", done("Charles 45")).await;
    assert_eq!(r.incident(id).close_reason.as_deref(), Some("radio"));
}

#[tokio::test]
async fn a_crew_that_takes_over_keeps_it_open() {
    for relieved in [true, false] {
        let r = Radio::new(None);
        let id = r.say(0, DISPATCH, CONSOLE, if relieved { "Engine 19, 12401 Georgia Avenue, injured person from a fall." } else { "Engine 19, Truck 12, 12401 Georgia Avenue, injured person from a fall." }).await.unwrap();
        if relieved {
            r.say(100, DISPATCH, CONSOLE, "Engine 19 is back in service, Truck 12 is en route.").await;
        } else {
            r.say(100, DISPATCH, 112, "Truck 12 is en route.").await;
            r.say(110, DISPATCH, 119, "Engine 19 is back in service.").await;
        }
        r.wait_until(110 + 11 * 60).await;
        assert_eq!(r.incident(id).closed_at.is_none(), relieved);
        if relieved {
            r.say(1200, DISPATCH, 112, "Truck 12 is back in service.").await;
            r.wait_until(1200 + 4 * 60).await;
            assert_eq!(r.incident(id).close_reason.as_deref(), Some("radio"));
        }
    }
}

#[tokio::test]
async fn a_paged_crew_answers_minutes_later() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, "12401 Georgia Avenue, chest pain, Box Area 1901.").await.unwrap();
    assert_eq!(r.say(240, DISPATCH, 101, "Engine 74 responding.").await, Some(id));
    assert_eq!(r.unit("E74").incident_id, Some(id));
    // With two of them waiting nobody can tell which one a crew goes to.
    let r = Radio::new(None);
    r.say(0, DISPATCH, CONSOLE, "12401 Georgia Avenue, chest pain, Box Area 1901.").await.unwrap();
    r.say(60, DISPATCH, CONSOLE, "7101 Democracy Boulevard, fall, Box Area 2001.").await.unwrap();
    assert_eq!(r.say(300, DISPATCH, 101, "Engine 74 responding.").await, None);
    // And much later it is something nobody heard.
    let r = Radio::new(None);
    r.say(0, DISPATCH, CONSOLE, "12401 Georgia Avenue, chest pain, Box Area 1901.").await.unwrap();
    assert_eq!(r.say(900, DISPATCH, 101, "Engine 74 responding.").await, None);
}

#[tokio::test]
async fn an_ambulance_on_its_way_to_hospital_doesnt_keep_it_open() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, CHEST).await.unwrap();
    r.say(600, DISPATCH, 119, "Engine 19 is in service.").await;
    r.say(660, DISPATCH, 131, "Medic 31 transporting to Holy Cross Hospital.").await;
    r.wait_until(660 + 29 * 60).await;
    assert_eq!(r.incident(id).closed_at, None);
    r.wait_until(660 + 31 * 60).await;
    assert_eq!(r.incident(id).close_reason.as_deref(), Some("quiet"));
}

#[tokio::test]
async fn small_talk_on_a_police_channel_doesnt_keep_a_stop_open() {
    let r = Radio::new(None);
    r.sql(&format!("UPDATE talkgroups SET service='police',role='dispatch' WHERE tgid={TAC}"));
    let id = r.say(0, TAC, 334, "We've got a fight at 4511 Walsh Street.").await.unwrap();
    r.sql(&format!("UPDATE talkgroups SET role='tactical' WHERE tgid={TAC}"));
    assert_eq!(r.say(120, TAC, 334, "He's reaching over to the side.").await, Some(id));
    let mut last = None;
    for n in 1..30 {
        last = r.say(120 + n * 180, TAC, 334, "Anybody want something to eat?").await;
    }
    assert_eq!(last, None);
    r.wait_until(120 + 30 * 180).await;
    assert!(r.incident(id).closed_at.is_some());
}

#[tokio::test]
async fn the_neighbours_heard_the_number_or_the_street_differently() {
    for (theirs, lat) in [("4922 Sampleton Road", 39.101), ("4929 Example Road", 39.1005)] {
        let r = Radio::new(None);
        let next = r.neighbour();
        let at = |lat: f64| move |c: &mut Call| c.placement = Some(Placement { lat, lon: -77.0, label: "there".into(), confidence: 0.94, radius_m: 15.0, method: GeoMethod::AddressPoint, ..Default::default() });
        let id = r.say_with(0, DISPATCH, CONSOLE, "4922 Example Road, sick person, Medic 712.", at(39.1)).await.unwrap();
        r.tune(next);
        assert_eq!(r.say_with(90, DISPATCH, CONSOLE, &format!("{theirs}, sick person, Medic 712, respond on 8 Alpha 1."), at(lat)).await, Some(id));
        assert_ne!(r.say_with(120, DISPATCH, CONSOLE, &format!("{theirs}, sick person, Medic 31, respond on 8 Alpha 1."), at(39.2)).await, Some(id));
    }
}

#[tokio::test]
async fn a_second_page_by_street_name_joins_the_house_fire() {
    let r = Radio::new(None);
    let id = r.say(0, DISPATCH, CONSOLE, "Engine 19, Engine 23, house fire, 1200 Sample Ton Lane at Example Drive.").await.unwrap();
    let street = |unit: &str, name: &str| Extraction {
        is_incident_related: true, is_new_dispatch: true, incident_type: Some("Structure fire".into()), category: Some("fire".into()), priority: Some(Priority::P1), by: "ai".into(),
        locations: vec![LocationMention { text: name.into(), street: Some(name.into()), ..Default::default() }], units: vec![UnitMention { name: unit.into(), status: Some(UnitStatus::Dispatched) }], ..Default::default()
    };
    assert_eq!(r.say_read(240, TAC, 700, "Engine 20, can you respond to the structure fire on Sampleton?", street("Engine 20", "Sampleton")).await, Some(id));
    assert_eq!(r.incident(id).units.len(), 3);
    // Another street is another fire.
    assert_ne!(r.say_read(300, TAC, 700, "Engine 21, respond to the structure fire on Oakmont.", street("Engine 21", "Oakmont")).await, Some(id));
}

#[tokio::test]
async fn an_officer_out_on_fireworks_is_on_the_board() {
    for said in ["Charles 45, put me out at 51 University Boulevard for fireworks.", "Charles 45, show me out 51 University Boulevard, firework."] {
        let r = Radio::new(None);
        let id = r.say(0, POLICE, 700, said).await.expect(said);
        let i = r.incident(id);
        assert_eq!((i.incident_type.as_str(), i.priority, i.status, r.unit("C-45").status), ("Fireworks", Priority::P3, IncidentStatus::OnScene, UnitStatus::OnScene), "{said}");
    }
    let r = Radio::new(None);
    // Sent there before, he only says that he has arrived.
    let id = r.say(0, POLICE, CONSOLE, "Charles 45, disturbance fireworks, 51 University Boulevard.").await.unwrap();
    assert_eq!(r.say(200, POLICE, 700, "Charles 45, put me out at 51 University Boulevard on the fireworks.").await, Some(id));
    // No new one from somebody on the way, or out on something else.
    for said in ["Charles 46, show me en route to the fireworks.", "Charles 46, put me out at 600 Hungerford Drive."] {
        assert!(r.say(900, POLICE, 701, said).await.is_none_or(|x| x == id), "{said}");
    }
    assert_eq!(r.open().len(), 1);
}
