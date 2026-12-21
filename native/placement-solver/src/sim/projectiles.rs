//! server/sim/projectiles.js: projectile flight (chasing a target's live position) and impact.
use super::hooks::Ctx;
use super::unit::UId;
use super::Battle;
use crate::detmath::hypot;
use std::rc::Rc;

pub const PROJECTILE_SPEED: f64 = 12.0;
pub fn speed_of(visual: &str) -> f64 {
    match visual { "arrow" => 14.0, "bolt" => 11.0, "bomb" => 8.0, "lob" => 8.0, "orb" => 10.0, "drone" => 16.0, "enemy" => 10.0, "boomerang" => 15.0, "droneBomb" => 5.0, _ => PROJECTILE_SPEED }
}
/// onHit(battle, target (alive, same deployment) or None, x, y)
pub type ProjHit = Rc<dyn Fn(&mut Battle, Option<UId>, f64, f64)>;
pub struct ProjSpec { pub from: UId, pub target: UId, pub speed: f64, pub source: Option<UId>, pub hit_dead: bool, pub on_hit: ProjHit, pub from_xy: Option<(f64, f64)>, pub visual: &'static str }
pub struct Projectile { pub x: f64, pub y: f64, pub target: Option<UId>, pub tseq: u64, pub tx: f64, pub ty: f64, pub speed: f64, pub on_hit: ProjHit, pub hit_dead: bool, pub age: f64, pub max_age: f64,
    pub source: Option<UId>, pub speed_changeable: bool, pub removable: bool,
    /// logos S3: (original speed, the slowing units' ids)
    pub slowed: Option<(f64, Vec<u32>)>,
    /// identity (JS: the projectile object): Battle.proj_seq at its creation
    pub seq: u64,
    /// identity of the projectile object (content keeps per-projectile state by it: 余's fire-wall WeakMap) — = seq
    pub id: u64 }

impl Battle {
    /// addProjectile({ from, target, speed, visual, source, hitDead, onHit }): `source ?? from` (a unit `from`; a bare
    /// {x, y} start — from_xy here — has no id, so no fallback)
    pub fn add_projectile(&mut self, p: ProjSpec) -> u64 {
        let (fx, fy) = p.from_xy.unwrap_or((self.units[p.from].x, self.units[p.from].y));
        let (fx, fy) = (if fx.is_finite() { fx } else { 0.0 }, if fy.is_finite() { fy } else { 0.0 });
        let t = &self.units[p.target];
        let proj = Projectile { x: fx, y: fy, target: Some(p.target), tseq: t.deploy_seq, tx: if t.x.is_finite() { t.x } else { fx }, ty: if t.y.is_finite() { t.y } else { fy },
            speed: if p.speed.is_finite() && p.speed >= 0.0 { p.speed } else { PROJECTILE_SPEED }, on_hit: p.on_hit, hit_dead: p.hit_dead, age: 0.0, max_age: 10.0,
            source: p.source.or(if p.from_xy.is_none() { Some(p.from) } else { None }), speed_changeable: p.visual != "none" && !p.visual.is_empty(), removable: p.visual != "none" && !p.visual.is_empty(), slowed: None, seq: { self.proj_seq += 1; self.proj_seq }, id: self.proj_seq };
        let seq = proj.seq;
        self.projectiles.push(proj);
        seq
    }
    /// addProjectile({ from, to: {x, y}, speed, source, visual, onHit }): a point shot (no target; 盐坨子炮)
    pub fn add_point_projectile(&mut self, from: UId, to: (f64, f64), speed: f64, source: Option<UId>, visual: &'static str, on_hit: ProjHit) -> u64 {
        let (fx, fy) = (self.units[from].x, self.units[from].y);
        let (fx, fy) = (if fx.is_finite() { fx } else { 0.0 }, if fy.is_finite() { fy } else { 0.0 });
        let proj = Projectile { x: fx, y: fy, target: None, tseq: 0, tx: if to.0.is_finite() { to.0 } else { fx }, ty: if to.1.is_finite() { to.1 } else { fy },
            speed: if speed.is_finite() && speed >= 0.0 { speed } else { PROJECTILE_SPEED }, on_hit, hit_dead: false, age: 0.0, max_age: 10.0,
            source: source.or(Some(from)), speed_changeable: visual != "none" && !visual.is_empty(), removable: visual != "none" && !visual.is_empty(), slowed: None, seq: { self.proj_seq += 1; self.proj_seq }, id: self.proj_seq };
        let seq = proj.seq;
        self.projectiles.push(proj);
        seq
    }
    /// ProjectileSystem.update(dt)
    #[inline(never)] pub fn projectiles_update(&mut self, dt: f64) {
        if self.projectiles.is_empty() { return; }
        let moving = std::mem::take(&mut self.projectiles);
        let mut keep = vec![]; let mut arrived = vec![];
        for mut p in moving {
            p.age += dt;
            if let Some(t) = p.target {
                let u = &self.units[t];
                if u.alive && !u.hidden && u.deploy_seq == p.tseq { if u.x.is_finite() { p.tx = u.x; } if u.y.is_finite() { p.ty = u.y; } }
                else if !p.hit_dead { continue; }
                else { p.target = None; }
            }
            let (dx, dy) = (p.tx - p.x, p.ty - p.y);
            let d = hypot(dx, dy);
            let step = p.speed * dt;
            let lands = d <= step || p.age >= p.max_age;
            if lands { p.x = p.tx; p.y = p.ty; } else { p.x += (dx / d) * step; p.y += (dy / d) * step; }
            if self.has_hook("projectileStep") {
                // ctx.projectile: its source, position, speed, removable and identity
                let mut c = Ctx { source: p.source, ..Default::default() };
                for (k, v) in [("pid", serde_json::json!(p.id)), ("x", p.x.into()), ("y", p.y.into()), ("speed", p.speed.into()), ("removable", p.removable.into())] { c.extra.insert(k.into(), v); }
                self.emit("projectileStep", &mut c);
                if c.cancel { continue; }
            }
            if lands { arrived.push(p); } else { keep.push(p); }
        }
        let spawned = std::mem::take(&mut self.projectiles);
        keep.extend(spawned);
        self.projectiles = keep;
        for p in arrived {
            let t = p.target.filter(|&t| self.units[t].alive && self.units[t].deploy_seq == p.tseq);
            let f = p.on_hit.clone();
            let (x, y) = (p.x, p.y);
            self.safe("projectile.onHit", |b| f(b, t, x, y));
        }
    }
    pub fn projectiles_clear(&mut self) { self.projectiles.clear(); }
}
