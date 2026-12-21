//! kits/ops/chess_char_6_18-whitw2.js — 荒芜拉普兰德 (char_1038_whitw2): S3 终幕·浩劫 (virtual drones), S2 逐猎狂飙
//! (V3_1_1's loadout, stronghold-rl ca209a9), 头狼, 叙拉古的荣幸. S1 is todo.
use super::chess3::{aura6, live};
use super::num;
use crate::detmath::{atan2, cos, hypot, sin};
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use crate::game::Dir;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const SPREAD: (f64, f64, f64) = (0.1, 1.9, 2.0); // v0, acc, max
const CHASE: (f64, f64, f64) = (2.0, 1.0, 4.0);
const REAPPEAR_SIDE: f64 = 1.5;
const ORBIT: (f64, f64) = (0.9, 1.0); // r, v

#[derive(Clone, Copy, PartialEq)]
enum Phase { Spread, Seek, Chase, Lock }
#[derive(Clone)]
struct Drone { x: f64, y: f64, hx: f64, hy: f64, v: f64, age: f64, phase: Phase, t: Option<UId>, cd: f64, ramp_id: Option<u32>, ramp: f64, orbit: Option<(f64, f64)> }

/// dir.js rotateOffset(dr, dc, d) on fractional offsets
fn rotate_f(dr: f64, dc: f64, d: Dir) -> (f64, f64) {
    match d { Dir::Up => (dc, 0.0 - dr), Dir::Left => (0.0 - dr, 0.0 - dc), Dir::Down => (0.0 - dc, dr), Dir::Right => (dr, dc) }
}
/// body.js bodyDist(u, x, y): point bodies only
fn body_dist(b: &Battle, u: UId, x: f64, y: f64) -> f64 {
    let _ = hypot; crate::sim::body::body_dist(&b.units[u], x, y)
}
fn accelerate(d: &mut Drone, lim: (f64, f64, f64), dt: f64) -> f64 {
    let v1 = crate::jsmath::min(lim.2, d.v + lim.1 * dt);
    let s = ((d.v + v1) / 2.0) * dt;
    d.v = v1;
    s
}
fn ok(b: &mut Battle, unit: UId, e: Option<UId>) -> bool {
    match e { Some(e) => b.units[e].alive && !b.units[e].hidden && b.can_target_enemy(Some(unit), e, Some(crate::sim::queries::TargetRule { can_hit_fly: true, ..Default::default() })), None => false }
}
fn pick_target(b: &mut Battle, unit: UId, d: &Drone) -> Option<UId> {
    let (mut best, mut bd, mut bh) = (None, f64::INFINITY, f64::INFINITY);
    let mut __li = 0usize; while __li < b.enemies.len() { let e = b.enemies[__li]; __li += 1;
        if !ok(b, unit, Some(e)) { continue; }
        let de = hypot(b.units[e].x - d.x, b.units[e].y - d.y);
        let dh = hypot(b.units[e].x - b.units[unit].x, b.units[e].y - b.units[unit].y);
        if de < bd - 1e-9 || (de <= bd + 1e-9 && dh < bh - 1e-9) { best = Some(e); bd = de; bh = dh; }
    }
    best
}
fn circle(d: &mut Drone, dt: f64) {
    let (r, v) = ORBIT;
    if d.orbit.is_none() { d.orbit = Some((d.x - d.hy * r, d.y + d.hx * r)); }
    let (cx, cy) = d.orbit.unwrap();
    let a = atan2(d.y - cy, d.x - cx) + (v / r) * dt;
    d.x = cx + r * cos(a); d.y = cy + r * sin(a);
    d.hx = -sin(a); d.hy = cos(a);
}

pub fn whitw2(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let bb = Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let (t0, t1) = (super::chess3::t6_pub(b, u, 0), super::chess3::t6_pub(b, u, 1));
    let sid = d.raw.get("skill").and_then(|s| s.get("skillId")).and_then(|x| x.as_str()).map(|s| s.to_string()).or(d.skill.as_ref().map(|s| s.id.clone()));
    if sid.as_deref() != Some("skchr_whitw2_3") && sid.as_deref() != Some("skchr_whitw2_2") { todo!("whitw2 skill {:?}", sid); }
    let spread_time = crate::jsmath::max(0.0, num(bb.get("attack@times"), 1.3));
    let radius = num(bb.get("attack@range_radius"), 0.9);
    let dmg_scale = num(bb.get("attack@magic_atk_scale"), 1.0);
    let fear = num(bb.get("attack@fear"), 0.0);
    let slow = num(bb.get("attack@move_speed"), 0.0);
    let cnt = num(bb.get("attack@cnt"), 0.0);
    let stage: Rc<Cell<f64>> = Rc::new(Cell::new(0.0)); // unit.mem.wolfStage
    let drones: Rc<RefCell<Option<Vec<Drone>>>> = Default::default();
    let gen = Rc::new(Cell::new(0u64));
    let acc = Rc::new(Cell::new(0.0));

    let st1 = stage.clone();
    let count = move || 1.0 + cnt.floor() + if st1.get() >= 3.0 { 1.0 } else { 0.0 };
    let release = Rc::new(move |b: &mut Battle, unit: UId, k: usize, ds: &mut Vec<Drone>| {
        let (fr, fc) = b.units[unit].dir.vec();
        let a0 = atan2(fr as f64, fc as f64);
        for i in 0..k {
            let a = a0 + (2.0 * std::f64::consts::PI * i as f64) / k as f64;
            ds.push(Drone { x: b.units[unit].x, y: b.units[unit].y, hx: cos(a), hy: sin(a), v: SPREAD.0, age: 0.0, phase: Phase::Spread, t: None, cd: 0.0, ramp_id: None, ramp: 0.0, orbit: None });
        }
    });
    let fly = move |b: &mut Battle, unit: UId, d: &mut Drone, dt: f64| {
        d.cd = crate::jsmath::max(0.0, d.cd - dt);
        if d.phase == Phase::Spread {
            let s = accelerate(d, SPREAD, dt);
            d.x += d.hx * s; d.y += d.hy * s;
            d.age += dt;
            if d.age + 1e-9 < spread_time { return; }
            d.phase = Phase::Seek;
        }
        if d.phase == Phase::Lock && !ok(b, unit, d.t) {
            let h = REAPPEAR_SIDE / 2.0;
            let dr = b.rng.range(-h, h); let dc = b.rng.range(-h, h);
            let (ar, ac) = rotate_f(dr, dc, b.units[unit].dir);
            let t = d.t.unwrap();
            d.x = b.units[t].x + ac; d.y = b.units[t].y + ar;
            d.t = None; d.phase = Phase::Seek;
        } else if d.phase == Phase::Chase && !ok(b, unit, d.t) { d.t = None; d.phase = Phase::Seek; }
        if d.phase == Phase::Seek {
            let t = match pick_target(b, unit, d) { Some(t) => t, None => { circle(d, dt); return; } };
            d.t = Some(t); d.phase = Phase::Chase; d.v = CHASE.0; d.orbit = None;
        }
        let t = d.t.unwrap();
        if d.phase == Phase::Chase {
            let s = accelerate(d, CHASE, dt);
            if body_dist(b, t, d.x, d.y) > s + 1e-9 {
                let (dx, dy) = (b.units[t].x - d.x, b.units[t].y - d.y);
                let l = hypot(dx, dy);
                if l > 1e-9 { d.hx = dx / l; d.hy = dy / l; }
                d.x += d.hx * s; d.y += d.hy * s;
                return;
            }
            d.phase = Phase::Lock;
            if fear > 0.0 { b.apply_status(t, "fear", StatusOpts { duration: Some(fear), source: Some(unit), ..Default::default() }); }
        }
        d.x = b.units[t].x; d.y = b.units[t].y;
        if d.cd > 1e-9 || !ok(b, unit, Some(t)) || !b.units[unit].alive { return; }
        d.cd = b.units[unit].s().interval;
        let f = b.units[unit].profile.as_ref().and_then(|p| p.funnel).unwrap_or((0.2, 0.15, 1.1));
        let tid = b.units[t].id;
        d.ramp = if d.ramp_id == Some(tid) { crate::jsmath::min(f.2, d.ramp + f.1) } else { f.0 };
        d.ramp_id = Some(tid);
        let s = b.units[unit].s(); let amount = s.atk * s.atk_scale_mul * d.ramp;
        b.deal_damage(Some(unit), t, DmgOpts { amount, typ: "arts".into(), tags: vec!["droneAttack".into()], ..Default::default() });
    };

    let (dr1, g1, a1, rel1, cnt1) = (drones.clone(), gen.clone(), acc.clone(), release.clone(), count.clone());
    let (dr2, g2, a2, rel2, cnt2) = (drones.clone(), gen.clone(), acc.clone(), release.clone(), count.clone());
    let (dr3, g3) = (drones.clone(), gen.clone());
    let skill = SkillSpec {
        kind: Some("duration".into()),
        mods: Some(vec![("atkPct".into(), num(bb.get("atk"), 0.0))]),
        attack: Some(ProfileOv { no_attack: Some(true), ..Default::default() }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            g1.set(g1.get() + 1);
            a1.set(0.0);
            let mut ds = vec![];
            rel1(bt, c.unit, cnt1() as usize, &mut ds);
            *dr1.borrow_mut() = Some(ds);
        })),
        on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit; let dt = c.dt;
            if dr2.borrow().is_none() { return; }
            let g0 = g2.get();
            let gone = |bt: &Battle| !bt.units[unit].alive || g2.get() != g0;
            let len = dr2.borrow().as_ref().unwrap().len();
            let add = cnt2() - len as f64;
            if add > 0.0 { let mut ds = dr2.borrow_mut().take().unwrap(); rel2(bt, unit, add as usize, &mut ds); *dr2.borrow_mut() = Some(ds); }
            let len = dr2.borrow().as_ref().unwrap().len();
            for i in 0..len {
                if gone(bt) { return; }
                let mut d = dr2.borrow().as_ref().unwrap()[i].clone();
                fly(bt, unit, &mut d, dt);
                if g2.get() == g0 { if let Some(v) = dr2.borrow_mut().as_mut() { v[i] = d; } }
            }
            if gone(bt) { return; }
            let ds = dr2.borrow().clone().unwrap();
            let mut near: Vec<UId> = vec![];
            for d in &ds { for e in bt.foes_in_radius(d.x, d.y, radius, false) { if ok(bt, unit, Some(e)) && !near.contains(&e) { near.push(e); } } }
            if slow != 0.0 && !slow.is_nan() {
                for &e in &near {
                    let mut bs = BuffSpec::new("whitw2:slow"); bs.duration = Some(0.2); bs.refresh = Some(Refresh::Replace);
                    bs.mods = Some(vec![("moveMul".into(), crate::jsmath::max(0.0, 1.0 + slow))]); bs.source = Some(unit);
                    bt.add_buff(e, bs);
                }
            }
            a2.set(a2.get() + dt);
            if a2.get() + 1e-9 >= 1.0 {
                a2.set(a2.get() - 1.0);
                for &e in &near {
                    if gone(bt) { return; }
                    if bt.units[e].alive { let atk = bt.units[unit].s().atk; bt.deal_damage(Some(unit), e, DmgOpts { amount: atk * dmg_scale, typ: "arts".into(), is_skill: true, tags: vec!["skill".into(), "drone".into(), "dot".into()], ..Default::default() }); }
                }
            }
        })),
        on_end: Some(Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| { *dr3.borrow_mut() = None; g3.set(g3.get() + 1); })),
        ..Default::default()
    };
    // ---- S2 逐猎狂飙: 浮游单元+attack@cnt, skill range, ATK +atk: every drone locks a random enemy of the range until it
    // falls (install); each drone hit ramps on its own target (trait init → max) and fears it attack@fear s with attack@prob
    // unit.mem.hunt: { locks, ramp: target id → ramp } while the skill runs
    let hunt: Rc<RefCell<Option<(Vec<UId>, Vec<(u32, f64)>)>>> = Default::default();
    let skill_grid = d.skill.as_ref().and_then(|s| s.range_grid.clone()).filter(|g| !g.is_empty());
    let (fear2, prob2) = (num(bb.get("attack@fear"), 0.0), num(bb.get("attack@prob"), 0.0));
    let (h1, h2, h3) = (hunt.clone(), hunt.clone(), hunt.clone());
    let s2 = SkillSpec {
        kind: Some("duration".into()),
        ally_targets: Some(false),
        mods: Some(vec![("atkPct".into(), num(bb.get("atk"), 0.0))]),
        targeting: skill_grid.map(|g| Targeting { range_grid: Some(g), ..Default::default() }),
        attack: Some(ProfileOv {
            hits: Some(1.0),
            // the skill names the released drones, not a second hit from her: 0 keeps the ramp inside these hits
            funnel_body_hits: Some(0.0),
            funnel_mul_fn: Some(Rc::new(move |bt: &mut Battle, unit: UId, target: UId| {
                let f = bt.units[unit].profile.as_ref().and_then(|p| p.funnel).unwrap_or((0.2, 0.15, 1.1));
                let mut g = h1.borrow_mut();
                let m = match g.as_mut() { Some(m) => m, None => return f.0 };
                let tid = bt.units[target].id;
                let v = match m.1.iter().find(|x| x.0 == tid) { Some(x) => crate::jsmath::min(f.2, x.1 + f.1), None => f.0 };
                match m.1.iter_mut().find(|x| x.0 == tid) { Some(x) => x.1 = v, None => m.1.push((tid, v)) }
                v
            })),
            on_each_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                let t = match c.target { Some(t) => t, None => return };
                if c.kind != "main" || !bt.units[t].alive || !(fear2 > 0.0) { return; }
                if bt.rng.next() < prob2 { bt.apply_status(t, "fear", StatusOpts { duration: Some(fear2), source: Some(c.unit), ..Default::default() }); }
            })),
            ..Default::default()
        }),
        on_start: Some(Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| { *h2.borrow_mut() = Some((vec![], vec![])); })),
        on_end: Some(Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| { *h3.borrow_mut() = None; })),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, Some(skill), vec![("skchr_whitw2_2", s2)]);
    // S2's install: while the skill runs her attack goes to the locks — the skill range plus the enemies she blocks
    // (Battle.blockedTargets), 1 + attack@cnt (+1 at 头狼 stage 3) of them, kept until they fall or leave, refilled at random
    let install: Option<crate::sim::content::InstallFn> = if sid.as_deref() == Some("skchr_whitw2_2") {
        let (h4, st6) = (hunt.clone(), stage.clone());
        Some(Rc::new(move |b: &mut Battle, unit: UId| {
            let (h5, st7) = (h4.clone(), st6.clone());
            b.on("beforeAttack", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.attacker != Some(unit) || !bt.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) || h5.borrow().is_none() { return; }
                // ctx.profile: the attack's (effective) profile
                let prof = crate::sim::ai::effective_profile(bt, unit);
                let keys = bt.units[unit].range_keys.clone();
                let mut cands = bt.enemies_in_keys(&keys, Some(unit), Some(prof.rule()));
                for e in bt.blocked_targets(unit, Some(prof.rule())) { if !cands.contains(&e) { cands.push(e); } }
                if cands.is_empty() { c.targets = vec![]; return; }
                // boundedCount(attack@cnt, bbCap('attack@cnt'), 0): her own value is within the official cap
                let n = (1.0 + crate::jsmath::max(0.0, cnt).floor() + if st7.get() >= 3.0 { 1.0 } else { 0.0 }) as usize;
                let mut locks = h5.borrow().as_ref().unwrap().0.clone();
                locks.retain(|&e| bt.units[e].alive && cands.contains(&e));
                locks.truncate(n);
                while locks.len() < n {
                    let free: Vec<UId> = cands.iter().copied().filter(|e| !locks.contains(e)).collect();
                    let from = if free.is_empty() { cands.clone() } else { free };
                    let i = bt.rng.pick_idx(from.len()).unwrap();
                    locks.push(from[i]);
                }
                if let Some(m) = h5.borrow_mut().as_mut() { m.0 = locks.clone(); }
                c.targets = locks;
            }), 0.0, Owner::Unit(unit), false);
        }))
    } else { None };

    // 头狼: stage 1 funnel cap × scale, stage 2 silence on damage, stage 3 one more drone / hit
    let st2 = stage.clone();
    let alpha = Rc::new(move |b: &mut Battle, unit: UId| {
        let iv = crate::jsmath::max(1.0, num(t0.get("interval"), 20.0));
        let cap = num(t0.get("scale"), 1.0);
        let sil = num(t0.get("attack@silence_duration"), 0.0);
        let base_funnel = b.units[unit].profile.as_ref().and_then(|p| p.funnel);
        let base_hits = crate::jsmath::max(1.0, b.units[unit].profile.as_ref().map(|p| p.hits).unwrap_or(1.0).floor());
        let st3 = st2.clone();
        b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) { return; }
            st3.set(0.0);
            if let Some(p0) = bt.units[unit].profile.as_ref() { let mut p = (**p0).clone(); p.hits = base_hits; if base_funnel.is_some() { p.funnel = base_funnel; } bt.units[unit].profile = Some(Rc::new(p)); }
        }), 0.0, Owner::Unit(unit), false);
        let st4 = st2.clone();
        aura6(b, unit, 1.0, Rc::new(move |bt: &mut Battle| {
            let s = crate::jsmath::min(3.0, ((bt.time - bt.units[unit].deployed_at + 1e-6) / iv).floor());
            if s <= st4.get() { return; }
            st4.set(s);
            if let Some(p0) = bt.units[unit].profile.as_ref() {
                let mut p = (**p0).clone();
                if s >= 1.0 { if let Some(bf) = base_funnel { p.funnel = Some((bf.0, bf.1, bf.2 * cap)); } }
                if s >= 3.0 { p.hits = base_hits + 1.0; }
                bt.units[unit].profile = Some(Rc::new(p));
            }
        }));
        if sil > 0.0 {
            let st5 = st2.clone();
            b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let t = match c.target { Some(t) => t, None => return };
                if c.source != Some(unit) || st5.get() < 2.0 || !bt.units[t].alive || bt.units[t].side != Side::Enemy || c.extra.get("type").and_then(|x| x.as_str()) == Some("element") { return; }
                bt.apply_status(t, "silence", StatusOpts { duration: Some(sil), source: Some(unit), ..Default::default() });
            }), 0.0, Owner::Unit(unit), false);
        }
    });

    // 叙拉古的荣幸: one team effect per player, the strongest copy's numbers
    let honor = Rc::new(move |b: &mut Battle, unit: UId| {
        type Sira = RefCell<Vec<(Option<String>, Rc<Cell<(f64, f64)>>)>>;
        let all: Rc<Sira> = match b.ext.get("whitw2:siracusa").and_then(|x| x.clone().downcast::<Sira>().ok()) { Some(s) => s, None => { let s: Rc<Sira> = Default::default(); b.ext.insert("whitw2:siracusa", s.clone()); s } };
        let oid = b.units[unit].owner_id.clone();
        let (sp, aspd) = (num(t1.get("sp"), 0.0), num(t1.get("attack_speed"), 0.0));
        let cur = all.borrow().iter().find(|x| x.0 == oid).map(|x| x.1.clone());
        if let Some(c) = cur { let (a, b2) = c.get(); c.set((crate::jsmath::max(a, sp), crate::jsmath::max(b2, aspd))); return; }
        let cfg = Rc::new(Cell::new((sp, aspd)));
        all.borrow_mut().push((oid.clone(), cfg.clone()));
        let o1 = oid.clone();
        let sira = move |bt: &Battle, x: UId| { let un = &bt.units[x]; un.kind == Kind::Op && un.owner_id == o1 && un.def.op().v.get("bonds").and_then(|v| v.as_array()).map(|a| a.iter().any(|y| y == "siracusaShip")).unwrap_or(false) };
        let (sira1, cfg1) = (sira.clone(), cfg.clone());
        b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let x = match c.unit { Some(x) => x, None => return };
            let sp = cfg1.get().0;
            if !(sp > 0.0) || !sira1(bt, x) || bt.units[x].skill.is_none() { return; }
            if c.initial && bt.units[x].carry.get("sp").and_then(|v| v.as_f64()).map(|v| v.is_finite()).unwrap_or(false) { return; }
            bt.skill_gain_sp(x, sp, "talent", false, false);
        }), 0.0, Owner::None, false);
        b.on("skillStart", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let x = match c.unit { Some(x) => x, None => return };
            let a = cfg.get().1;
            if a == 0.0 || a.is_nan() || !sira(bt, x) { return; }
            let ds = bt.units[x].deploy_seq as f64;
            if bt.units[x].mem.get("siracusaHonor").and_then(|v| v.as_f64()) == Some(ds) { return; }
            bt.units[x].mem.insert("siracusaHonor".into(), json!(ds));
            let mut bs = BuffSpec::new("whitw2:honor"); bs.mods = Some(vec![("aspd".into(), a)]);
            bt.add_buff(x, bs);
        }), 0.0, Owner::None, false);
    });
    Kit { skill, talents: vec![alpha, honor], install, ..Default::default() }
}
