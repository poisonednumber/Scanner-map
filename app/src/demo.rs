//! Made-up traffic for trying things out. It takes the same way through the program as real calls.

use crate::pipeline::Pipeline;
use anyhow::Result;
use sm_core::config::County;
use sm_core::{CallSource, ConfigStore, IncomingCall, SourceKind, now_ms};
use sm_server::{App, Hub};
use std::time::Duration;

const GAP: Duration = Duration::from_secs(9);

struct Tg(i64, &'static str, &'static str, &'static str);
const FIRE: Tg = Tg(101, "FD Disp 7A", "Fire/EMS Dispatch", "Fire Dispatch");
const FIRE_TAC: Tg = Tg(105, "FD Tac 7C", "Fireground 7C", "Fire-Tac");
const POLICE: Tg = Tg(201, "PD 3D Disp", "Police 3rd District Dispatch", "Law Dispatch");
const WORKS: Tg = Tg(401, "Roads", "Highway Services", "Public Works");

/// (channel, radio, its name, what is said)
type Line = (&'static Tg, i64, &'static str, &'static str);
const SCRIPT: &[Line] = &[
    (&FIRE, 9001, "Dispatch", "Engine 716, Engine 701, Truck 706, Medic 701, Battalion Chief 701, respond for the structure fire, 8630 Fenton Street, cross of Cameron Street. Caller reports smoke from the second floor."),
    (&FIRE, 716001, "E716", "Engine 716 responding to Fenton Street."),
    (&POLICE, 9002, "Dispatch", "Charles 34, Charles 36, respond for a two car collision with injuries, Georgia Avenue and Colesville Road."),
    (&FIRE_TAC, 716001, "E716", "Engine 716 on the scene, 8630 Fenton Street, three story commercial building, smoke showing from side alpha."),
    (&POLICE, 33401, "C34", "Charles 34 en route."),
    (&FIRE, 9001, "Dispatch", "Ambulance 702, Medic 702, chest pain, 1500 Forest Glen Road, Holy Cross Hospital, main entrance."),
    (&FIRE_TAC, 701001, "BC701", "Battalion Chief 701 on scene establishing Fenton command."),
    (&POLICE, 33401, "C34", "Charles 34 on scene, two vehicles, one blocking the right lane. Start fire and rescue for one injury."),
    (&FIRE, 9001, "Dispatch", "Ambulance 719, Engine 719, collision with injury, Georgia Avenue and Colesville Road."),
    (&WORKS, 55012, "Truck 12", "Truck 12, I'm out at Sligo Avenue and Fenton Street with a tree limb in the road."),
    (&FIRE, 702001, "A702", "Ambulance 702 on scene at Holy Cross."),
    (&POLICE, 9002, "Dispatch", "David 12, suspicious vehicle, 900 block of Bonifant Street, silver sedan occupied twice."),
    (&FIRE_TAC, 701001, "BC701", "Fenton command, fire is knocked down on the second floor, primary search negative."),
    (&POLICE, 33402, "D12", "David 12 copies, en route to Bonifant."),
    (&FIRE, 719001, "A719", "Ambulance 719 transporting one patient to Holy Cross Hospital, priority 3."),
    (&POLICE, 33401, "C34", "Charles 34, roadway is clear, tow has both vehicles. Show me clear with a report."),
    (&FIRE, 9001, "Dispatch", "Engine 712, automatic fire alarm, 11160 Veirs Mill Road, Wheaton."),
    (&POLICE, 33402, "D12", "David 12, vehicle checks okay, I'm clear from Bonifant."),
    (&FIRE_TAC, 701001, "BC701", "Fenton command, fire is out. Engine 701 and Truck 706 can return to service."),
    (&FIRE, 712001, "E712", "Engine 712 on scene on Veirs Mill, nothing showing, investigating."),
    (&POLICE, 9002, "Dispatch", "Edward 21, Edward 24, theft in progress, 11160 Veirs Mill Road, male running towards the bus station, black jacket."),
    (&FIRE, 719001, "A719", "Ambulance 719 at Holy Cross Hospital."),
    (&FIRE, 712001, "E712", "Engine 712, false alarm, resetting the system. We're available."),
    (&POLICE, 33403, "E21", "Edward 21 on scene, one detained."),
    (&FIRE_TAC, 701001, "BC701", "Fenton command terminated, all units clear."),
    (&POLICE, 33403, "E21", "Edward 21, one in custody, clear for the station."),
];

pub fn settings(cfg: &ConfigStore) -> Result<()> {
    cfg.update(|c| {
        c.setup_complete = true;
        c.site.name = "Demo".into();
        (c.site.lat, c.site.lon, c.site.zoom) = (39.0, -77.03, 12.5);
        c.site.timezone = "America/New_York".into();
        c.site.counties = vec![County { fips: "24031".into(), name: "Montgomery".into(), state: "MD".into(), bbox: [-77.53, 38.93, -76.88, 39.36] }];
        c.speech.provider = "upstream".into();
        c.updates.check = false;
    }).map(drop)
}

pub async fn play(app: App, p: Pipeline) {
    if serde_json::to_value(app.geo.area_status()).is_ok_and(|s| s["roads"].as_i64().unwrap_or(0) == 0) {
        tracing::info!("Getting the street data of the demo area first");
        if let Err(e) = app.geo.build_area().await {
            tracing::warn!("The demo runs without its street data: {e:#}");
        }
    }
    loop {
        for line in SCRIPT {
            if let Err(e) = p.submit(call(line)).await {
                tracing::warn!("Demo: {e:#}");
            }
            tokio::time::sleep(GAP).await;
        }
        tokio::time::sleep(Duration::from_secs(180)).await;
    }
}

fn call((tg, radio, name, text): &Line) -> IncomingCall {
    let words = text.split_whitespace().count() as i64;
    IncomingCall {
        kind: SourceKind::Demo, system_key: "demo".into(), system_name: "Demo County".into(), tgid: tg.0, tg_label: Some(tg.1.into()), tg_name: Some(tg.2.into()), tg_tag: Some(tg.3.into()),
        started_at: now_ms() - words * 330, duration_ms: Some(words * 330), sources: vec![CallSource { radio_id: *radio, alias: Some((*name).into()), ..Default::default() }],
        upstream_transcript: Some((*text).into()), ..Default::default()
    }
}
