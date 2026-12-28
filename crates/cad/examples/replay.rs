//! Runs recorded calls past the board again, to see what a change to the matching does:
//! `replay <copy of scanner-map.db>`. It empties the board in that file, so never give it the real one.
use sm_cad::Cad;
use sm_core::{Bus, ConfigStore, Extraction, db::{self, Db}};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).ok_or_else(|| anyhow::anyhow!("which copy?"))?;
    let dir = tempfile::tempdir()?;
    let copy = dir.path().join("t.db");
    std::fs::copy(&path, &copy)?;
    let db = Db::open(&copy)?;
    let rows: Vec<(i64, Option<i64>, String)> = db.read(|c| Ok(c.prepare("SELECT id,incident_id,COALESCE(extraction,'') FROM calls ORDER BY started_at,id")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?))?;
    db.write(|tx| Ok(tx.execute_batch("UPDATE calls SET incident_id=NULL; UPDATE radios SET unit_id=NULL,unit_confidence=NULL; DELETE FROM incidents; DELETE FROM units;")?))?;
    let cad = Cad::new(db.clone(), Bus::default(), ConfigStore::open(dir.path())?, None);
    for (id, was, ex) in rows {
        let (Ok(ex), Some(call)) = (serde_json::from_str::<Extraction>(&ex), db.read(|c| db::call(c, id))?) else { continue };
        cad.tick(call.started_at).await?;
        let now = cad.handle_at(&call, &ex, call.started_at).await?;
        let name = now.map(|n| db.read(|c| db::incidents(c, "WHERE i.id=?1", &[&n]))).transpose()?.and_then(|l| l.into_iter().next()).map(|i| format!("{} at {}", i.incident_type, i.address.unwrap_or_default()));
        println!("{id}\t{}\t{}\t{}\t{}", was.map_or("-".into(), |w| w.to_string()), now.map_or("-".into(), |n| n.to_string()), name.unwrap_or_default(), call.transcript.chars().take(160).collect::<String>().replace('\n', " "));
    }
    Ok(())
}
