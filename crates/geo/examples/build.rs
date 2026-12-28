//! Builds a county into a file: `cargo run --release --example build -- 24031 out.db`
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let t = std::time::Instant::now();
    let store = std::sync::Arc::new(sm_geo::store::Store::open(a[2].as_ref())?);
    let c = sm_core::config::County { fips: a[1].clone(), ..Default::default() };
    sm_geo::build::county(&sm_geo::fetch::client(), &store, &c, &mut Default::default(), &|f, s| println!("{:5.1}s {f:.2} {s}", t.elapsed().as_secs_f32())).await?;
    let ix = store.index()?;
    println!("{:.1}s roads {} places {} towns {} exits {} aliases {}", t.elapsed().as_secs_f32(), ix.roads.len(), ix.places.len(), ix.towns.len(), ix.exits.len(), ix.aliases.len());
    Ok(())
}
