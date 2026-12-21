//! server/sim/fear.js — 恐惧 movement: the fan of reachable tiles away from the source, random checkpoints within 5
//! path steps, smoothed ground paths; a self-inflicted fear flutters in its own tile.
use super::unit::*;
use super::{Battle, COLS, MOVE_SCALE};
use crate::detmath::hypot;
use serde_json::{json, Value};

pub const FEAR_RADIUS: f64 = 10.0;
pub const FEAR_HALF_COS: f64 = std::f64::consts::FRAC_1_SQRT_2;
pub const FEAR_REACH: i32 = 5;
pub const FEAR_JITTER: f64 = 0.5;

/// e.mem.fearMove
#[derive(Clone, Debug, Default)]
pub struct FearMove { pub seq: i64, pub tiles: Vec<i32>, pub pts: Option<Vec<(f64, f64)>>, pub i: usize, pub k: i32, pub goal: (f64, f64), pub ver: u32, pub px: Option<f64>, pub py: Option<f64> }

/// stampFear(b, target, buff, source)
pub fn stamp_fear(b: &mut Battle, target: UId, buff: &BuffRef, source: Option<UId>) {
    let self_ = source.map(|s| s == target).unwrap_or(true);
    let seq = b.mem.get("_fearSeq").and_then(|x| x.as_f64()).unwrap_or(0.0) + 1.0;
    b.mem.insert("_fearSeq".into(), seq.into());
    let (tx, ty) = (b.units[target].x, b.units[target].y);
    let (sx, sy) = if self_ { (tx, ty) } else { (b.units[source.unwrap()].x, b.units[source.unwrap()].y) };
    buff.borrow_mut().data.insert("fear".into(), json!({ "seq": seq, "hx": tx, "hy": ty, "self": self_, "sx": sx, "sy": sy }));
}
fn stamp_of(b: &Battle, e: UId) -> Option<Value> {
    let mut best: Option<Value> = None;
    for bf in &b.units[e].buffs {
        let bf = bf.borrow();
        if !(bf.status.as_deref() == Some("fear") || bf.key == "fear") { continue; }
        if let Some(f) = bf.data.get("fear") { if best.as_ref().map(|x| f["seq"].as_f64() > x["seq"].as_f64()).unwrap_or(true) { best = Some(f.clone()); } }
    }
    best
}
fn goal_of(b: &Battle, e: UId) -> Option<(i32, i32)> {
    b.units[e].route.legs.iter().rev().find(|l| l.fin && (l.t == "move" || l.t == "appear")).map(|l| (l.r as i32, l.c as i32))
}
fn passable(b: &Battle, fly: bool, r: i32, c: i32) -> bool { if fly { b.grid.fly_passable(r, c) } else { b.grid.walkable_ign(r, c, true) } }
/// reachableTiles(b, e, st): tile keys of the fan, row-major
pub fn reachable_tiles(b: &Battle, e: UId, st: &Option<Value>) -> Vec<i32> {
    let st = match st { Some(s) if !s["self"].as_bool().unwrap_or(false) => s, _ => return vec![] };
    let f = |k: &str| st[k].as_f64().unwrap_or(f64::NAN);
    let (hx, hy, sx, sy) = (f("hx"), f("hy"), f("sx"), f("sy"));
    let (dx, dy) = (hx - sx, hy - sy); let d = hypot(dx, dy);
    if !(d > 1e-9) { return vec![]; }
    let (ux, uy) = (dx / d, dy / d);
    let fly = b.units[e].motion == "FLY";
    let fields = if !fly { goal_of(b, e).map(|(gr, gc)| (b.grid.flow_field(gr, gc, false), b.grid.flow_field(gr, gc, true))) } else { None };
    let (r0, r1, c0, c1) = b.grid.rect;
    let mut out = vec![];
    for r in r0..=r1 { for c in c0..=c1 {
        let (vx, vy) = (c as f64 - hx, r as f64 - hy); let l = hypot(vx, vy);
        if l > FEAR_RADIUS + 1e-9 { continue; }
        if l > 1e-9 && vx * ux + vy * uy < FEAR_HALF_COS * l - 1e-9 { continue; }
        if !passable(b, fly, r, c) || b.grid.tile(r, c).special.as_deref() == Some("end") { continue; }
        let k = r * COLS + c;
        if let Some((f1, f2)) = &fields { if f1.dist[k as usize] < 0 && f2.dist[k as usize] < 0 { continue; } }
        out.push(k);
    } }
    out
}
fn open_tile(b: &Battle, fly: bool, k: i32) -> bool { let (r, c) = (k / COLS, k % COLS); passable(b, fly, r, c) && (fly || !b.grid.is_obstacle(r, c)) }
fn steps_between(b: &Battle, e: UId, from: i32, to: i32, limit: i32) -> i32 {
    if from == to { return 0; }
    let fly = b.units[e].motion == "FLY";
    if !open_tile(b, fly, to) { return i32::MAX; }
    let mut frontier = vec![from]; let mut seen = vec![from];
    let mut d = 1;
    while d <= limit && !frontier.is_empty() {
        let mut next = vec![];
        for &k in &frontier {
            let (r, c) = (k / COLS, k % COLS);
            for (dr, dc) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
                let (rr, cc) = (r + dr, c + dc);
                if !b.grid.in_rect(rr, cc) { continue; }
                let kk = rr * COLS + cc;
                if seen.contains(&kk) { continue; }
                if kk == to { return d; }
                seen.push(kk);
                if open_tile(b, fly, kk) { next.push(kk); }
            }
        }
        frontier = next; d += 1;
    }
    i32::MAX
}
fn here_of(b: &Battle, e: UId) -> (i32, i32, i32) {
    let (r0, r1, c0, c1) = b.grid.rect;
    let r = r0.max(r1.min(crate::jsmath::round(b.units[e].y) as i32)); let c = c0.max(c1.min(crate::jsmath::round(b.units[e].x) as i32));
    (r, c, r * COLS + c)
}
fn plan_path(b: &Battle, e: UId, m: &mut FearMove) -> bool {
    let (hr, hc, hk) = here_of(b, e);
    let mut pts = vec![];
    if b.units[e].motion != "FLY" && m.k != hk {
        if !open_tile(b, false, m.k) { return false; }
        let (r, c) = (m.k / COLS, m.k % COLS);
        let wp = match b.grid.waypoints(hr, hc, r, c, false) { Some(w) => w, None => return false };
        for j in 1..wp.len().saturating_sub(1) { pts.push((wp[j].1 as f64, wp[j].0 as f64)); }
        let first = pts.first().copied().unwrap_or((c as f64, r as f64));
        let (ex, ey) = (b.units[e].x, b.units[e].y);
        if (ex != hc as f64 || ey != hr as f64) && !crate::grid::straight_clear(&b.grid, ex, ey, first.0, first.1) { pts.insert(0, (hc as f64, hr as f64)); }
    }
    pts.push(m.goal);
    m.pts = Some(pts); m.i = 0; m.ver = b.grid.version;
    true
}
fn pick_checkpoint(b: &mut Battle, e: UId, m: &mut FearMove) {
    let here = here_of(b, e).2;
    let mut k = here;
    if !m.tiles.is_empty() {
        let i = (b.rng.next() * m.tiles.len() as f64).floor() as usize;
        let cand = m.tiles[i];
        if steps_between(b, e, here, cand, FEAR_REACH) <= FEAR_REACH { k = cand; } else { m.tiles.remove(i); }
    }
    let ox = (b.rng.next() - 0.5) * FEAR_JITTER; let oy = (b.rng.next() - 0.5) * FEAR_JITTER;
    let aim = |b: &Battle, m: &mut FearMove, key: i32| -> bool { let (r, c) = (key / COLS, key % COLS); m.k = key; m.goal = (c as f64 + ox, r as f64 + oy); plan_path(b, e, m) };
    if !aim(b, m, k) { aim(b, m, here); }
}
/// moveFeared(b, e, dt)
pub fn move_feared(b: &mut Battle, e: UId, dt: f64) {
    let st = stamp_of(b, e);
    let st_seq = st.as_ref().map(|s| s["seq"].as_f64().unwrap_or(-1.0) as i64);
    let mut m = match b.units[e].fear_move.take() {
        Some(m) if !(st_seq.is_some() && Some(m.seq) != st_seq) => *m,
        _ => FearMove { seq: st_seq.unwrap_or(-1), tiles: reachable_tiles(b, e, &st), ..Default::default() },
    };
    if m.pts.is_some() && (m.ver != b.grid.version || Some(b.units[e].x) != m.px || Some(b.units[e].y) != m.py) && !plan_path(b, e, &mut m) { m.pts = None; }
    {
        let r = &mut b.units[e].route;
        if let Some(leg) = r.legs.get(r.leg_idx).cloned() {
            if leg.t == "wait" {
                if r.wait_left.is_none() { r.wait_left = Some(leg.time); }
                let wl = r.wait_left.unwrap() - dt; r.wait_left = Some(wl);
                if wl <= 1e-9 { r.wait_left = None; r.leg_idx += 1; }
            }
        }
        r.pts = None;
    }
    let speed = b.units[e].s().move_speed * MOVE_SCALE;
    let mut moved = false;
    if speed > 0.0 {
        let mut dist = speed * dt;
        let mut guard = 8;
        while dist > 1e-9 && guard > 0 {
            guard -= 1;
            if m.pts.as_ref().map(|p| m.i >= p.len()).unwrap_or(true) { pick_checkpoint(b, e, &mut m); }
            let p = m.pts.as_ref().unwrap()[m.i];
            let (ex, ey) = (b.units[e].x, b.units[e].y);
            let (dx, dy) = (p.0 - ex, p.1 - ey); let d = hypot(dx, dy);
            if d <= dist { b.units[e].x = p.0; b.units[e].y = p.1; dist -= d; m.i += 1; } else { b.units[e].x = ex + (dx / d) * dist; b.units[e].y = ey + (dy / d) * dist; dist = 0.0; }
            moved = moved || d > 1e-9;
        }
    }
    m.px = Some(b.units[e].x); m.py = Some(b.units[e].y);
    b.units[e].moving = moved;
    b.units[e].fear_move = Some(Box::new(m));
}
/// endFear(e)
pub fn end_fear(b: &mut Battle, e: UId) { b.units[e].fear_move = None; b.units[e].route.pts = None; }
