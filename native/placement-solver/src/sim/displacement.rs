//! battle/displacement.js: 受力等级 (force − weight), push (radial / directional), pull, the raw mover `displace`, who can
//! be moved at all, and the 失衡 state they leave.
use super::detmath::hypot;
use super::unit::{Side, UId};
use super::{Battle, COLS};

/// constants.js PUSH_TILES / PUSH_TILES_EFFECT (受力等级 −2 … 3), PUSH_UNBALANCE, the pull constants
const PUSH_TILES: [f64; 6] = [0.12, 0.44, 1.7, 2.14, 2.96, 3.53];
const PUSH_TILES_EFFECT: [f64; 6] = [0.085, 0.374, 1.562, 1.987, 2.773, 3.331];
const PUSH_UNBALANCE: [f64; 6] = [0.2, 0.4, 0.8, 0.9, 32.0 / 30.0, 35.0 / 30.0];
pub const PULL_WEAK_SHARE: f64 = 0.35;
pub const PULL_CRAWL: f64 = 0.03;
pub const PULL_ORIGIN: f64 = 0.5;
pub const PULL_STOP_RADIUS: f64 = 0.6708;
pub const PUSH_DIRECTIONAL_MIN_DIST: f64 = 0.25;
pub const PULL_UNBALANCE: f64 = 1.0;
pub const PULL_UNBALANCE_WEAK: f64 = 0.5;
pub const UNBALANCE_MIN: f64 = 0.1;

fn fin(v: f64, d: f64) -> f64 { if v.is_finite() { v } else { d } }
fn lvl(level: f64) -> i64 { crate::jsmath::round(fin(level, -99.0)) as i64 }
/// pushTiles(level, effect)
pub fn push_tiles(level: f64, effect: bool) -> f64 {
    let l = lvl(level);
    if l <= -3 { return 0.0; }
    let i = (l.min(3) + 2) as usize;
    if effect { PUSH_TILES_EFFECT[i] } else { PUSH_TILES[i] }
}
/// pushUnbalance(level)
pub fn push_unbalance(level: f64) -> f64 { let l = lvl(level); if l <= -3 { 0.0 } else { PUSH_UNBALANCE[(l.min(3) + 2) as usize] } }
/// pullUnbalance(level)
pub fn pull_unbalance(level: f64) -> f64 { let l = lvl(level); if l <= -3 { 0.0 } else if l < -1 { PULL_UNBALANCE_WEAK } else { PULL_UNBALANCE } }

/// push(e, force, { from, dir, fixed, fixedAngle, inward, effect })
#[derive(Default, Clone, Copy)]
pub struct PushOpts { pub from: Option<UId>, pub dir: Option<(f64, f64)>, pub fixed: bool, pub fixed_angle: bool, pub inward: bool, pub effect: bool }

impl Battle {
    /// forceLevel(e, force): round(force) − its current 重量等级
    pub fn force_level(&mut self, e: UId, force: f64) -> f64 { crate::jsmath::round(fin(force, 0.0)) - self.units[e].s().mass_level }

    /// _displaceable(e): a living enemy, not a leader, not 失衡免疫 (noDisplace), not a 静态刚体
    pub fn displaceable(&mut self, e: UId) -> bool {
        let u = &self.units[e];
        if !u.alive || u.side != Side::Enemy || u.is_boss { return false; }
        let sb = match &u.def { super::unit::Def::Enemy(d) => d.static_body, _ => false };
        !self.units[e].s().flags.has("noDisplace") && !sb
    }

    /// _staticForce(e, force, pull): a 静态刚体 enters 失衡 for the force's time (no movement)
    fn static_force(&mut self, e: UId, force: f64, pull: bool) {
        let u = &self.units[e];
        let sb = match &u.def { super::unit::Def::Enemy(d) => d.static_body, _ => false };
        if !(u.alive && u.side == Side::Enemy && !u.is_boss && sb) || self.units[e].s().flags.has("noDisplace") { return; }
        let level = self.force_level(e, force);
        if level >= -2.0 { self.unbalance(e, if pull { crate::jsmath::max(UNBALANCE_MIN, pull_unbalance(level)) } else { UNBALANCE_MIN }); }
    }

    /// _unbalance(e, dur): the 失衡 state until now + dur (a longer running one is kept)
    pub fn unbalance(&mut self, e: UId, dur: f64) {
        if !(dur > 0.0) || !self.units[e].alive { return; }
        let until = self.time + dur;
        if !(self.units[e].unbalance_until >= until) { self.units[e].unbalance_until = until; }
        self.cut_attack_stand(e);
        self.units[e].atk_stand_until = f64::NEG_INFINITY;
    }

    /// push(e, force, opts): the official distance of its 受力等级, radial or directional; returns the tiles moved
    pub fn push(&mut self, e: UId, force: f64, o: PushOpts) -> f64 {
        if !self.displaceable(e) { self.static_force(e, force, false); return 0.0; }
        let mut level = self.force_level(e, force);
        let (ex, ey) = (self.units[e].x, self.units[e].y);
        let (fx0, fy0) = o.from.map(|f| (fin(self.units[f].x, ex), fin(self.units[f].y, ey))).unwrap_or((ex, ey));
        let (vx, vy) = (ex - fx0, ey - fy0); let d = hypot(vx, vy);
        let (mut ux, mut uy) = (0.0, 0.0);
        let (dir_x, dir_y) = o.dir.map(|(x, y)| (fin(x, 0.0), fin(y, 0.0))).unwrap_or((0.0, 0.0));
        let dl = hypot(dir_x, dir_y);
        if dl > 0.0 {
            ux = dir_x / dl; uy = dir_y / dl;
            if o.from.is_some() && !o.fixed && (d < PUSH_DIRECTIONAL_MIN_DIST || (!o.fixed_angle && vx * ux + vy * uy < d * std::f64::consts::FRAC_1_SQRT_2)) {
                level -= 2.0;
                if d > 1e-6 { ux = vx / d; uy = vy / d; }
            }
        } else if d > 1e-6 { ux = vx / d; uy = vy / d; }
        else if let (false, Some(f)) = (o.inward, o.from) { let (r, c) = self.units[f].dir.vec(); ux = c as f64; uy = r as f64; }
        else { return 0.0; }
        let mut dist = push_tiles(level, o.effect);
        if o.inward && !(dl > 0.0) { ux = -ux; uy = -uy; dist = crate::jsmath::min(dist, crate::jsmath::max(0.0, d - PULL_STOP_RADIUS)); }
        let hold = push_unbalance(level);
        let moved = self.displace(e, (ux, uy), dist);
        if hold > 0.0 { self.unbalance(e, if moved > 0.0 { hold } else { UNBALANCE_MIN }); }
        moved
    }

    /// pull(e, force, { to, center, stop }): towards `to`, until within `stop` of `center` (急停); returns the tiles moved
    pub fn pull(&mut self, e: UId, force: f64, to: (f64, f64), center: Option<UId>, stop: f64) -> f64 {
        if let Some(c) = center { if self.units[c].side == Side::Ally && self.units[e].blocked_by == Some(c) { return 0.0; } }
        if !self.displaceable(e) { self.static_force(e, force, true); return 0.0; }
        let level = self.force_level(e, force);
        let hold = pull_unbalance(level);
        if !(hold > 0.0) { return 0.0; }
        let (ex, ey) = (self.units[e].x, self.units[e].y);
        let (tx, ty) = (fin(to.0, ex), fin(to.1, ey));
        let (dx, dy) = (tx - ex, ty - ey); let d0 = hypot(dx, dy);
        if !(d0 > 1e-6) { self.unbalance(e, hold); return 0.0; }
        let (ux, uy) = (dx / d0, dy / d0);
        let mut full = d0;
        let (cx, cy) = center.map(|c| (fin(self.units[c].x, tx), fin(self.units[c].y, ty))).unwrap_or((tx, ty));
        let r = crate::jsmath::max(0.0, fin(stop, 0.0));
        let (wx, wy) = (ex - cx, ey - cy); let (wu, w2) = (wx * ux + wy * uy, wx * wx + wy * wy);
        if w2 <= r * r { full = 0.0; }
        else { let disc = wu * wu - w2 + r * r; if disc >= 0.0 { let t = -wu - disc.sqrt(); if t >= 0.0 { full = crate::jsmath::min(full, t); } } }
        let dist = if level >= 0.0 { full } else if level == -1.0 { crate::jsmath::min(full, PULL_WEAK_SHARE * d0) } else { crate::jsmath::min(full, PULL_CRAWL) };
        let moved = if dist > 1e-6 { self.displace(e, (ux, uy), dist) } else { 0.0 };
        self.unbalance(e, hold);
        moved
    }

    /// pullToFront(e, unit, force): "至面前" — the 拉力起点 PULL_ORIGIN tiles ahead of the ally, 急停 around its centre
    pub fn pull_to_front(&mut self, e: UId, unit: UId, force: f64) -> f64 {
        let (r, c) = self.units[unit].dir.vec();
        let to = (self.units[unit].x + c as f64 * PULL_ORIGIN, self.units[unit].y + r as f64 * PULL_ORIGIN);
        self.pull(e, force, to, Some(unit), PULL_STOP_RADIUS)
    }

    /// displace(e, dir, distance): the raw mover, 0.1-tile steps over the tiles its motion may cross
    pub fn displace(&mut self, e: UId, dir: (f64, f64), distance: f64) -> f64 {
        if !self.displaceable(e) { return 0.0; }
        let (dxv, dyv) = (fin(dir.0, 0.0), fin(dir.1, 0.0));
        let len = hypot(dxv, dyv);
        if !(len > 0.0) { return 0.0; }
        let eff = crate::jsmath::min(fin(distance, 0.0), 2.0 * COLS as f64);
        if !(eff > 0.0) { return 0.0; }
        let (ux, uy) = (dxv / len, dyv / len);
        let mut moved = 0.0;
        while moved + 1e-9 < eff {
            let s = crate::jsmath::min(0.1, eff - moved);
            let (nx, ny) = (self.units[e].x + ux * s, self.units[e].y + uy * s);
            let (r, c) = (crate::jsmath::round(ny) as i32, crate::jsmath::round(nx) as i32);
            let ok = if self.units[e].motion == "FLY" { self.grid.in_rect(r, c) } else { self.grid.ground_passable(r, c, false) };
            if !ok { break; }
            self.units[e].x = nx; self.units[e].y = ny; moved += s;
        }
        if moved > 0.0 {
            self.unblock(e);
            self.cut_attack_stand(e);
            self.units[e].atk_stand_until = f64::NEG_INFINITY;
            self.units[e].route.pts = None;
        }
        moved
    }
}
