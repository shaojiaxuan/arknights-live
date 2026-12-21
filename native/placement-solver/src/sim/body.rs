//! body.js: where a unit can be hit. A point unit is its position (+ the 0.1 collider for range tests, queries.rs);
//! a huge unit (enemy data `hitArea`) is a `w` × `h` rectangle centred on its position moved by (dx, dy).
use super::unit::Unit;
use super::{COLS, ROWS};
use super::detmath::{hypot, round_half_even};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitArea { pub w: f64, pub h: f64, pub dx: f64, pub dy: f64 }

/// normHitArea(a): the validated `{ w, h, dx, dy }` of a data record, or None for a point unit
pub fn norm_hit_area(a: &Value) -> Option<HitArea> {
    let o = a.as_object()?;
    let num = |k: &str, d: f64| match o.get(k) { None | Some(Value::Null) => d, Some(v) => v.as_f64().unwrap_or(f64::NAN) };
    let (w, h, dx, dy) = (num("w", f64::NAN), num("h", f64::NAN), num("dx", 0.0), num("dy", 0.0));
    if !(w > 0.0) || !(h > 0.0) || !w.is_finite() || !h.is_finite() || !dx.is_finite() || !dy.is_finite() { return None; }
    Some(HitArea { w, h, dx, dy })
}

/// hitRect(u): (x0, x1, y0, y1)
pub fn hit_rect(u: &Unit) -> Option<(f64, f64, f64, f64)> {
    let a = u.hit_area?;
    let (cx, cy) = (u.x + a.dx, u.y + a.dy);
    Some((cx - a.w / 2.0, cx + a.w / 2.0, cy - a.h / 2.0, cy + a.h / 2.0))
}

fn pos_key(u: &Unit) -> i32 {
    let (r, c) = (round_half_even(u.y) as i32, round_half_even(u.x) as i32);
    if r < 0 || r >= ROWS || c < 0 || c >= COLS { -1 } else { r * COLS + c }
}

/// bodyKeys(u): the tiles the unit occupies (a huge unit: every tile its rectangle overlaps)
pub fn body_keys(u: &Unit) -> Vec<i32> {
    let (x0, x1, y0, y1) = match hit_rect(u) { Some(r) => r, None => { let k = pos_key(u); return if k < 0 { vec![] } else { vec![k] }; } };
    let r0 = 0i32.max((y0 + 0.5 + 1e-9).floor() as i32); let r1 = (ROWS - 1).min((y1 - 0.5 - 1e-9).ceil() as i32);
    let c0 = 0i32.max((x0 + 0.5 + 1e-9).floor() as i32); let c1 = (COLS - 1).min((x1 - 0.5 - 1e-9).ceil() as i32);
    let mut out = vec![];
    for r in r0..=r1 { for c in c0..=c1 { out.push(r * COLS + c); } }
    out
}

/// bodyOnTile(u, r, c)
pub fn body_on_tile(u: &Unit, r: i32, c: i32) -> bool {
    match hit_rect(u) {
        None => round_half_even(u.y) as i32 == r && round_half_even(u.x) as i32 == c,
        Some((x0, x1, y0, y1)) => { let (r, c) = (r as f64, c as f64); c + 0.5 > x0 + 1e-9 && c - 0.5 < x1 - 1e-9 && r + 0.5 > y0 + 1e-9 && r - 0.5 < y1 - 1e-9 }
    }
}

/// bodyInKeys(u, keys)
pub fn body_in_keys(u: &Unit, keys: &[i32]) -> bool {
    if u.hit_area.is_none() { let k = pos_key(u); return k >= 0 && keys.contains(&k); }
    body_keys(u).iter().any(|k| keys.contains(k))
}

/// bodyDist(u, x, y): distance from the point to the unit's position, or to its rectangle (0 inside)
pub fn body_dist(u: &Unit, x: f64, y: f64) -> f64 {
    match hit_rect(u) {
        None => hypot(u.x - x, u.y - y),
        Some((x0, x1, y0, y1)) => {
            let dx = if x < x0 { x0 - x } else if x > x1 { x - x1 } else { 0.0 };
            let dy = if y < y0 { y0 - y } else if y > y1 { y - y1 } else { 0.0 };
            hypot(dx, dy)
        }
    }
}

/// bodyInRadius(u, x, y, r)
pub fn body_in_radius(u: &Unit, x: f64, y: f64, r: f64) -> bool { body_dist(u, x, y) <= r + 1e-9 }

/// bodyTileReach(u, r, c): Chebyshev reach from tile (r, c) to the unit's body
pub fn body_tile_reach(u: &Unit, r: i32, c: i32) -> i32 {
    if u.hit_area.is_none() { return (round_half_even(u.y) as i32 - r).abs().max((round_half_even(u.x) as i32 - c).abs()); }
    let mut best = i32::MAX;
    for k in body_keys(u) { let (kr, kc) = (k / COLS, k % COLS); let d = (kr - r).abs().max((kc - c).abs()); if d < best { best = d; } }
    best
}
