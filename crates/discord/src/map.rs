//! Small map pictures, drawn from our own street data. No map service is asked, so nobody learns where
//! incidents are and no provider's rules on pictures apply; only the data's makers are named.

use ab_glyph::{Font, FontRef, Glyph, PxScale, ScaleFont, point};
use anyhow::{Context, Result};
use sm_geo::store::Store;
use std::path::Path;
use tiny_skia::{Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, PremultipliedColorU8, Rect, Stroke, Transform};

const WIDTH: u32 = 640;
const HEIGHT: u32 = 340;
/// Metres shown from the middle to the nearer edge around one place.
const CLOSE_UP: f64 = 480.0;
const FURTHEST: f64 = 40_000.0;
const MAX_ROADS: usize = 6000;
const LAND: (u8, u8, u8) = (0x23, 0x27, 0x2E);
const INK: (u8, u8, u8) = (0xE8, 0xEA, 0xED);
const FONT: &[u8] = include_bytes!("../assets/barlow-condensed-600.ttf");

#[derive(Debug, Clone, PartialEq)]
pub struct Pin {
    pub lat: f64,
    pub lon: f64,
    pub color: u32,
    /// How far off it may be.
    pub radius_m: f64,
    /// A number or unit name beside the pin.
    pub label: String,
}
struct Road {
    id: i64,
    name: String,
    class: i64,
}
struct View {
    lat: f64,
    lon: f64,
    metres_per_px: f64,
}
impl View {
    fn around(pins: &[Pin]) -> Option<Self> {
        let ends = |f: fn(&Pin) -> f64| pins.iter().map(f).fold(None, |a: Option<(f64, f64)>, x| Some(a.map_or((x, x), |(lo, hi)| (lo.min(x), hi.max(x)))));
        let ((south, north), (west, east)) = (ends(|p| p.lat)?, ends(|p| p.lon)?);
        let (lat, lon) = ((south + north) / 2.0, (west + east) / 2.0);
        if !(lat.abs() < 85.0 && lon.abs() <= 180.0) {
            return None;
        }
        let up = (north - south) * 110_540.0 / 2.0;
        let side = (east - west) * 111_320.0 * lat.to_radians().cos() / 2.0;
        // Room around the outer pins for their labels.
        let half = up.max(side * f64::from(HEIGHT) / f64::from(WIDTH)) * 1.25;
        Some(Self { lat, lon, metres_per_px: half.clamp(CLOSE_UP, FURTHEST) / (f64::from(HEIGHT) / 2.0) })
    }
    fn px(&self, (lat, lon): (f64, f64)) -> (f32, f32) {
        let east = (lon - self.lon) * 111_320.0 * self.lat.to_radians().cos();
        let north = (lat - self.lat) * 110_540.0;
        ((f64::from(WIDTH) / 2.0 + east / self.metres_per_px) as f32, (f64::from(HEIGHT) / 2.0 - north / self.metres_per_px) as f32)
    }
    fn widest_class(&self) -> i64 {
        match self.metres_per_px { m if m < 8.0 => 9, m if m < 20.0 => 6, m if m < 60.0 => 4, _ => 2 }
    }
}

/// A PNG, or None when there's no street data or nothing to show. Takes a few tens of milliseconds; not for the async threads.
pub fn draw(gazetteer: &Path, pins: &[Pin]) -> Result<Option<Vec<u8>>> {
    let Some(view) = View::around(pins).filter(|_| gazetteer.exists()) else { return Ok(None) };
    let store = Store::open(gazetteer)?;
    let (roads, osm) = nearby(&store, &view)?;
    if roads.is_empty() {
        return Ok(None);
    }
    let lines = roads.iter().map(|r| Ok(store.lines(r.id)?.into_iter().map(|l| l.into_iter().map(|p| view.px(p)).collect()).collect())).collect::<Result<Vec<Vec<Vec<(f32, f32)>>>>>()?;
    let mut pic = Pixmap::new(WIDTH, HEIGHT).context("no memory for a picture")?;
    pic.fill(Color::from_rgba8(LAND.0, LAND.1, LAND.2, 255));
    let font = FontRef::try_from_slice(FONT)?;
    // Small streets first, so main roads run over them.
    for class in (1..=9).rev() {
        for (_, line) in roads.iter().zip(&lines).filter(|(r, _)| r.class == class) {
            street(&mut pic, line, class, view.metres_per_px);
        }
    }
    let mut taken: Vec<Rect> = pins.iter().filter_map(|p| { let (x, y) = view.px((p.lat, p.lon)); Rect::from_xywh(x - 16.0, y - 16.0, 32.0, 32.0) }).collect();
    names(&mut pic, &font, &roads, &lines, &mut taken);
    for p in pins {
        pin(&mut pic, &font, p, &view);
    }
    let credit = if osm { "Streets © OpenStreetMap contributors, U.S. Census Bureau" } else { "Streets: U.S. Census Bureau" };
    write(&mut pic, &font, credit, 6.0, HEIGHT as f32 - 7.0, 12.0, (0x9A, 0xA0, 0xA8));
    Ok(Some(pic.encode_png()?))
}

/// Roads whose middle is near enough that some part may show.
fn nearby(store: &Store, v: &View) -> Result<(Vec<Road>, bool)> {
    let reach = v.metres_per_px * f64::from(WIDTH) * 0.6;
    let (lat, lon, class) = (v.lat, v.lon, v.widest_class());
    let across = 111_320.0 * lat.to_radians().cos();
    store.with(|c| {
        let osm = c.query_row("SELECT EXISTS(SELECT 1 FROM areas WHERE osm<>0)", [], |r| r.get(0))?;
        let mut q = c.prepare("SELECT id,name,class FROM roads WHERE class<=?4 AND abs(lat-?1)*110540.0<=?3+metres AND abs(lon-?2)*?5<=?3+metres ORDER BY class,metres DESC LIMIT ?6")?;
        let roads = q.query_map(rusqlite::params![lat, lon, reach, class, across, MAX_ROADS as i64], |r| Ok(Road { id: r.get(0)?, name: r.get(1)?, class: r.get::<_, i64>(2)?.clamp(1, 9) }))?.collect::<rusqlite::Result<_>>()?;
        Ok((roads, osm))
    })
}

fn seen((x, y): (f32, f32), margin: f32) -> bool {
    x > -margin && y > -margin && x < WIDTH as f32 + margin && y < HEIGHT as f32 + margin
}
fn street(pic: &mut Pixmap, lines: &[Vec<(f32, f32)>], class: i64, metres_per_px: f64) {
    let (width, shade) = match class { 1 => (6.0, (0xC9, 0x8A, 0x3C)), 2 => (5.0, (0xA8, 0x8B, 0x52)), 3 | 4 => (4.0, (0x7D, 0x86, 0x92)), 5 | 6 => (2.8, (0x5F, 0x68, 0x74)), _ => (2.0, (0x48, 0x50, 0x5B)) };
    let width = if metres_per_px > 8.0 { width * 0.5 } else { width };
    let mut path = PathBuilder::new();
    for line in lines {
        for pair in line.windows(2).filter(|p| seen(p[0], 400.0) || seen(p[1], 400.0)) {
            if path.last_point().is_none_or(|l| (l.x, l.y) != pair[0]) {
                path.move_to(pair[0].0, pair[0].1);
            }
            path.line_to(pair[1].0, pair[1].1);
        }
    }
    let Some(path) = path.finish() else { return };
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    paint.set_color_rgba8(shade.0, shade.1, shade.2, 255);
    pic.stroke_path(&path, &paint, &Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() }, Transform::identity(), None);
}

/// Names where they fit, main roads first, never over each other.
fn names(pic: &mut Pixmap, font: &FontRef, roads: &[Road], lines: &[Vec<Vec<(f32, f32)>>], taken: &mut Vec<Rect>) {
    const SIZE: f32 = 15.0;
    let middle = (WIDTH as f32 / 2.0, HEIGHT as f32 / 2.0);
    let far = |p: &(f32, f32)| (p.0 - middle.0).hypot(p.1 - middle.1);
    let mut left = 14;
    for (road, line) in roads.iter().zip(lines) {
        let shown = line.iter().flat_map(|l| l.windows(2)).map(|p| ((p[0].0 + p[1].0) / 2.0, (p[0].1 + p[1].1) / 2.0)).filter(|p| seen(*p, -30.0));
        let Some((x, y)) = shown.min_by(|a, b| far(a).total_cmp(&far(b))) else { continue };
        let wide = measure(font, &road.name, SIZE);
        let Some(area) = Rect::from_xywh(x - wide / 2.0 - 4.0, y - SIZE / 2.0 - 2.0, wide + 8.0, SIZE + 4.0) else { continue };
        let inside = area.left() > 2.0 && area.right() < WIDTH as f32 - 2.0 && area.bottom() < HEIGHT as f32 - 20.0;
        if !inside || taken.iter().any(|t| t.intersect(&area).is_some()) {
            continue;
        }
        taken.push(area);
        write(pic, font, &road.name, x - wide / 2.0, y + SIZE * 0.32, SIZE, INK);
        left -= 1;
        if left == 0 {
            return;
        }
    }
}

fn pin(pic: &mut Pixmap, font: &FontRef, p: &Pin, v: &View) {
    let (x, y) = v.px((p.lat, p.lon));
    let [_, r, g, b] = p.color.to_be_bytes();
    let mut circle = |radius: f32, rgba: (u8, u8, u8, u8)| {
        let Some(path) = PathBuilder::from_circle(x, y, radius) else { return };
        let mut paint = Paint { anti_alias: true, ..Default::default() };
        paint.set_color_rgba8(rgba.0, rgba.1, rgba.2, rgba.3);
        pic.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    };
    let unsure = (p.radius_m / v.metres_per_px) as f32;
    if unsure > 14.0 {
        circle(unsure.min(WIDTH as f32), (r, g, b, 40));
    }
    circle(15.0, (r, g, b, 90));
    circle(10.0, (255, 255, 255, 255));
    circle(7.5, (r, g, b, 255));
    if !p.label.is_empty() {
        write(pic, font, &crate::text::cut(&p.label, 24), x + 14.0, y + 6.0, 18.0, INK);
    }
}

fn measure(font: &FontRef, text: &str, size: f32) -> f32 {
    let f = font.as_scaled(PxScale::from(size));
    text.chars().map(|c| f.h_advance(f.glyph_id(c))).sum()
}
/// Text with a dark edge, readable over streets.
fn write(pic: &mut Pixmap, font: &FontRef, text: &str, x: f32, y: f32, size: f32, ink: (u8, u8, u8)) {
    let Some(mut layer) = Pixmap::new(WIDTH, HEIGHT) else { return };
    for (dx, dy) in [(-1.5, 0.0), (1.5, 0.0), (0.0, -1.5), (0.0, 1.5), (-1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (1.0, -1.0)] {
        letters(&mut layer, font, text, x + dx, y + dy, size, LAND);
    }
    letters(&mut layer, font, text, x, y, size, ink);
    pic.draw_pixmap(0, 0, layer.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
}
fn letters(pic: &mut Pixmap, font: &FontRef, text: &str, mut x: f32, y: f32, size: f32, ink: (u8, u8, u8)) {
    let scaled = font.as_scaled(PxScale::from(size));
    let width = pic.width() as i32;
    for c in text.chars() {
        let id = scaled.glyph_id(c);
        let glyph: Glyph = id.with_scale_and_position(size, point(x, y));
        x += scaled.h_advance(id);
        let Some(outline) = font.outline_glyph(glyph) else { continue };
        let corner = outline.px_bounds().min;
        let pixels = pic.pixels_mut();
        outline.draw(|gx, gy, cover| {
            let (px, py) = (corner.x as i32 + gx as i32, corner.y as i32 + gy as i32);
            if px < 0 || py < 0 || px >= width || py >= HEIGHT as i32 {
                return;
            }
            let at = &mut pixels[(py * width + px) as usize];
            let cover = cover.clamp(0.0, 1.0);
            let mix = |new: u8, old: u8| (f32::from(new) * cover + f32::from(old) * (1.0 - cover)).round() as u8;
            let alpha = mix(255, at.alpha());
            let part = |new: u8, old: u8| mix(new, old).min(alpha);
            if let Some(p) = PremultipliedColorU8::from_rgba(part(ink.0, at.red()), part(ink.1, at.green()), part(ink.2, at.blue()), alpha) {
                *at = p;
            }
        });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A few streets around one crossing. The line format belongs to sm-geo: a count, then steps.
    pub fn town(path: &Path) {
        let store = Store::open(path).unwrap();
        store.with(|c| {
            c.execute("INSERT INTO areas(fips,name,state,built_at,osm) VALUES('1','Test','TS',1,1)", [])?;
            for (id, name, class, a, b) in [(1, "Main St", 3, (39.0, -77.01), (39.0, -76.99)), (2, "Oak Ave", 8, (38.995, -77.0), (39.005, -77.0)), (3, "Far Rd", 8, (40.0, -77.0), (40.01, -77.0))] {
                c.execute("INSERT INTO roads VALUES(?1,?2,?2,?3,?4,?5,1000)", rusqlite::params![id, name, class, (a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0])?;
                c.execute("INSERT INTO lines VALUES(?1,'1',?2)", rusqlite::params![id, &sm_geo::store::pack_rings(&[vec![a, b]])[4..]])?;
            }
            Ok(())
        }).unwrap();
    }

    #[test]
    fn a_picture_shows_the_pin_in_the_middle_and_streets_around_it() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("gazetteer.db");
        let pin = Pin { lat: 39.0, lon: -77.0, color: 0xE5484D, radius_m: 100.0, label: "1".into() };
        assert!(draw(&db, std::slice::from_ref(&pin)).unwrap().is_none(), "no street data, no picture");
        assert!(!db.exists(), "and no empty file left behind");
        town(&db);
        let start = std::time::Instant::now();
        let png = draw(&db, std::slice::from_ref(&pin)).unwrap().unwrap();
        println!("{} bytes in {:?}", png.len(), start.elapsed());
        let pic = Pixmap::decode_png(&png).unwrap();
        let at = |x: u32, y: u32| { let p = pic.pixel(x, y).unwrap(); (p.red(), p.green(), p.blue()) };
        assert_eq!(at(320, 170), (0xE5, 0x48, 0x4D));
        assert_ne!(at(100, 170), LAND, "Main St runs across");
        assert_eq!(at(100, 100), LAND);
        assert!(draw(&db, &[Pin { lat: 10.0, lon: 10.0, ..pin }]).unwrap().is_none(), "nothing known there");
    }

    /// To look at: SM_STREETS is a real gazetteer.db (use a copy), SM_AT "lat,lon;lat,lon", SM_PNG where to write.
    #[test]
    #[ignore = "needs built street data"]
    fn a_real_town() {
        let env = |k: &str| std::env::var(k).unwrap();
        let pins: Vec<Pin> = env("SM_AT").split(';').enumerate().map(|(n, p)| { let (a, b) = p.split_once(',').unwrap(); Pin { lat: a.parse().unwrap(), lon: b.parse().unwrap(), color: 0xE5484D, radius_m: 120.0, label: (n + 1).to_string() } }).collect();
        let start = std::time::Instant::now();
        let png = draw(Path::new(&env("SM_STREETS")), &pins).unwrap().unwrap();
        println!("{} bytes in {:?}", png.len(), start.elapsed());
        std::fs::write(env("SM_PNG"), png).unwrap();
    }
}
