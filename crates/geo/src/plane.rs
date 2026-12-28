//! Small-area geometry in metres. Points are (lat, lon).

pub type Pt = (f64, f64);

/// Metres east and north of `from`.
pub fn offset(from: Pt, to: Pt) -> (f64, f64) {
    ((to.1 - from.1) * 111_320.0 * from.0.to_radians().cos(), (to.0 - from.0) * 110_540.0)
}
pub fn shift(from: Pt, east: f64, north: f64) -> Pt {
    (from.0 + north / 110_540.0, from.1 + east / (111_320.0 * from.0.to_radians().cos()))
}
pub fn dist(a: Pt, b: Pt) -> f64 {
    let (x, y) = offset(a, b);
    x.hypot(y)
}

/// Nearest point on segment a-b to p, and its distance.
pub fn nearest_on(p: Pt, a: Pt, b: Pt) -> (Pt, f64) {
    let (ax, ay) = offset(p, a);
    let (bx, by) = offset(p, b);
    let (dx, dy) = (bx - ax, by - ay);
    let t = if dx == 0.0 && dy == 0.0 { 0.0 } else { (-(ax * dx + ay * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0) };
    let (x, y) = (ax + t * dx, ay + t * dy);
    (shift(p, x, y), x.hypot(y))
}
pub fn nearest_on_line(p: Pt, line: &[Pt]) -> Option<(Pt, f64)> {
    line.windows(2).map(|w| nearest_on(p, w[0], w[1])).min_by(|a, b| a.1.total_cmp(&b.1))
}

pub fn length(line: &[Pt]) -> f64 {
    line.windows(2).map(|w| dist(w[0], w[1])).sum()
}

/// The point `t` (0..1) along the line, moved `side` metres to its right (negative: left).
pub fn along(line: &[Pt], t: f64, side: f64) -> Option<Pt> {
    let mut left = length(line) * t.clamp(0.0, 1.0);
    for w in line.windows(2) {
        let d = dist(w[0], w[1]);
        if d <= 0.0 {
            continue;
        }
        if left <= d || std::ptr::eq(w, line.windows(2).last()?) {
            let (x, y) = offset(w[0], w[1]);
            let f = (left / d).min(1.0);
            return Some(shift(w[0], x * f + y / d * side, y * f - x / d * side));
        }
        left -= d;
    }
    line.first().copied()
}

/// Even-odd test over all rings.
pub fn inside(p: Pt, rings: &[Vec<Pt>]) -> bool {
    rings.iter().flat_map(|r| r.windows(2)).filter(|w| (w[0].0 > p.0) != (w[1].0 > p.0) && p.1 < (w[1].1 - w[0].1) * (p.0 - w[0].0) / (w[1].0 - w[0].0) + w[0].1).count() % 2 == 1
}
/// 0 inside, else metres to the edge.
pub fn dist_to_area(p: Pt, rings: &[Vec<Pt>]) -> f64 {
    if inside(p, rings) {
        return 0.0;
    }
    rings.iter().filter_map(|r| nearest_on_line(p, r)).map(|n| n.1).fold(f64::INFINITY, f64::min)
}

/// Lines are stored as millionths of a degree.
pub fn pack(line: &[Pt]) -> Vec<u8> {
    line.iter().flat_map(|p| [(p.0 * 1e6).round() as i32, (p.1 * 1e6).round() as i32]).flat_map(i32::to_le_bytes).collect()
}
pub fn unpack(b: &[u8]) -> Vec<Pt> {
    let n = |c: &[u8]| f64::from(i32::from_le_bytes([c[0], c[1], c[2], c[3]])) / 1e6;
    b.as_chunks::<8>().0.iter().map(|c| (n(&c[..4]), n(&c[4..]))).collect()
}

/// Drops points that move the outline less than `tol` metres.
pub fn simplify(line: &[Pt], tol: f64) -> Vec<Pt> {
    if line.len() < 3 {
        return line.to_vec();
    }
    let (a, b) = (line[0], line[line.len() - 1]);
    let far = line.iter().enumerate().skip(1).take(line.len() - 2).map(|(i, p)| (i, nearest_on(*p, a, b).1)).max_by(|x, y| x.1.total_cmp(&y.1));
    match far {
        Some((i, d)) if d > tol => {
            let mut out = simplify(&line[..=i], tol);
            out.pop();
            out.extend(simplify(&line[i..], tol));
            out
        }
        _ => vec![a, b],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn walks_a_line_and_steps_off_the_right_side() {
        let line = [(39.0, -77.0), (39.01, -77.0)]; // due north
        let p = along(&line, 0.5, 10.0).unwrap();
        assert!((p.0 - 39.005).abs() < 1e-6 && p.1 > -77.0, "{p:?}");
        assert!((dist(p, (39.005, -77.0)) - 10.0).abs() < 0.1);
        let sq = vec![vec![(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0), (0.0, 0.0)]];
        assert!(inside((0.5, 0.5), &sq) && !inside((1.5, 0.5), &sq));
        assert_eq!(unpack(&pack(&line)), line.to_vec());
    }
}
