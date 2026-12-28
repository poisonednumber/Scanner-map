//! Just enough of ESRI shapefiles for Census TIGER: points, lines and polygons with their dBase attributes.

use anyhow::{Context, Result, ensure};
use std::collections::HashMap;
use std::io::{Read, Seek};

/// Parts of a shape as (lon, lat) in degrees.
pub type Parts = Vec<Vec<(f64, f64)>>;

pub struct Table {
    data: Vec<u8>,
    header: usize,
    row: usize,
    rows: usize,
    fields: HashMap<String, (usize, usize)>,
}

impl Table {
    pub fn get(&self, row: usize, field: &str) -> &str {
        let Some(&(off, len)) = self.fields.get(field) else { return "" };
        let at = self.header + row * self.row + off;
        self.data.get(at..at + len).and_then(|b| std::str::from_utf8(b).ok()).unwrap_or("").trim()
    }
}

pub struct ShapeFile {
    pub table: Table,
    shp: Vec<u8>,
}

fn u32le(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
}
fn f64le(b: &[u8], at: usize) -> Option<f64> {
    Some(f64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

impl ShapeFile {
    pub fn from_zip(file: impl Read + Seek) -> Result<Self> {
        let mut zip = zip::ZipArchive::new(file).context("the Census file isn't a zip")?;
        let mut part = |ext: &str| -> Result<Vec<u8>> {
            let name = zip.file_names().flatten().find(|n| n.ends_with(ext)).with_context(|| format!("no {ext} in the Census file"))?.to_string();
            let mut out = vec![];
            zip.by_name(&name)?.read_to_end(&mut out)?;
            Ok(out)
        };
        let (dbf, shp) = (part(".dbf")?, part(".shp")?);
        ensure!(dbf.len() > 32 && shp.len() >= 100, "the Census file is cut short");
        let word = |at: usize| u16::from_le_bytes([dbf[at], dbf[at + 1]]) as usize;
        let (rows, header, row) = (u32le(&dbf, 4).unwrap_or(0), word(8), word(10));
        let mut fields = HashMap::new();
        let (mut at, mut off) = (32, 1);
        while at + 32 <= dbf.len() && dbf[at] != 0x0d {
            let name = dbf[at..at + 11].split(|b| *b == 0).next().unwrap_or_default();
            let len = dbf[at + 16] as usize;
            fields.insert(String::from_utf8_lossy(name).into_owned(), (off, len));
            off += len;
            at += 32;
        }
        Ok(Self { table: Table { data: dbf, header, row, rows, fields }, shp })
    }

    /// Calls `f(row, parts)` for each record; empty shapes are skipped.
    pub fn each(&self, mut f: impl FnMut(usize, Parts)) {
        let (b, mut at, mut row) = (&self.shp, 100, 0);
        while let Some(len) = b.get(at + 4..at + 8).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]) as usize * 2) {
            if row >= self.table.rows {
                break;
            }
            let end = (at + 8 + len).min(b.len());
            if let Some(parts) = Self::shape(&b[at + 8..end]).filter(|p| !p.is_empty()) {
                f(row, parts);
            }
            at += 8 + len;
            row += 1;
        }
    }

    fn shape(b: &[u8]) -> Option<Parts> {
        match u32le(b, 0)? {
            1 => Some(vec![vec![(f64le(b, 4)?, f64le(b, 12)?)]]),
            3 | 5 => {
                let (parts, points) = (u32le(b, 36)?, u32le(b, 40)?);
                let base = 44 + parts.checked_mul(4)?;
                if b.len() < base + points.checked_mul(16)? {
                    return None;
                }
                let starts: Vec<usize> = (0..parts).filter_map(|i| u32le(b, 44 + i * 4)).chain([points]).collect();
                Some(starts.windows(2).filter(|w| w[0] < w[1] && w[1] <= points)
                    .map(|w| (w[0]..w[1]).filter_map(|i| Some((f64le(b, base + i * 16)?, f64le(b, base + i * 16 + 8)?))).collect()).collect())
            }
            _ => None,
        }
    }
}
