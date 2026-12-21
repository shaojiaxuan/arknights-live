//! op-mcnist.js — 机械师 (char_4230_mcnist): S3 (bot loadout: the cross attack 0.8 s after the throw, her 结构性原理 charges and
//! weakens, the enemies it blocks are her targets); talents 结构性原理 (the board pieces' kit: lifetime, 生命方程, weaken aura,
//! redeploy) / 生命方程 (her own 屏障); 超额防护 (the hit that breaks her last 屏障 on a holder is cancelled whole).
use super::mods;
use crate::sim::attack::DmgOpts;
use crate::sim::content::kits::{bat_mod, num, rec_bb, selected_skill_id, skill_rec, up};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::queries::TargetRule;
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::{Battle, COLS, ROWS};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;

const S2: &str = "skchr_mcnist_2";
const S3: &str = "skchr_mcnist_3";
pub const MCGRAF: &str = "token_10069_mcnist_mcgraf";
const T2_KEY: &str = "mcnist:t2:barrier";
const S2_KEY: &str = "mcnist:s2:barrier";
const X6: [(i32, i32); 9] = [(2, 0), (1, 0), (0, -2), (0, -1), (0, 0), (0, 1), (0, 2), (-1, 0), (-2, 0)];
const X6_DELAY: f64 = 0.8;
const CHARGE_DELAY: f64 = 0.2;
const CHARGE_SPEED: f64 = 20.0;
const AURA: f64 = 0.2;
const AURA_DUR: f64 = 0.25;
const LIFE_FALLBACK: f64 = 30.0;
const RETRY: f64 = 0.1;
const TAG_CROSS: &str = "mcnist:cross";

fn is_graf_of(b: &Battle, t: UId, unit: UId) -> bool { let x = &b.units[t]; x.kind == Kind::Token && x.def_id == MCGRAF && x.owner_unit == Some(unit) }
fn grafs_of(b: &Battle, unit: UId) -> Vec<UId> { b.ally_units.iter().copied().filter(|&t| is_graf_of(b, t, unit)).collect() }
fn skill_on(b: &Battle, u: UId, id: &str) -> bool { super::skill_on(b, u, id) }
/// tokTalent(def, key): the first talent of a normalised token def holding `key`
fn tok_talent(def: &crate::sim::defs::OpDef, key: &str) -> Option<crate::sim::defs::Bb> {
    def.talents.iter().find(|t| t.bb.get(key).map(|x| !x.is_null()).unwrap_or(false)).map(|t| t.bb.clone())
}
/// barrierLeft(holder, mcn): her 屏障 (or her token's) on `holder`
fn barrier_left(b: &Battle, holder: UId, mcn: UId) -> f64 {
    let mut s = 0.0;
    for bf in &b.units[holder].buffs { let x = bf.borrow(); if x.data.get("mcnist").and_then(|v| v.as_u64()) == Some(mcn as u64) && x.shield > 0.0 { s += x.shield; } }
    s
}
/// grantBarrier(battle, mcn, holder, key, ratio)
fn grant_barrier(b: &mut Battle, mcn: UId, holder: UId, key: &'static str, ratio: f64) {
    if !(ratio > 0.0) || !b.units[holder].alive { return; }
    b.remove_buff_key(holder, key);
    let mh = b.units[holder].s().max_hp;
    let mut bs = BuffSpec::new(key); bs.shield = Some(mh * ratio); bs.shield_type = Some(json!(["phys", "arts"])); bs.visible = true; bs.source = Some(mcn); bs.tags = vec!["barrier".into()];
    bs.data.insert("mcnist".into(), json!(mcn));
    bs.on_remove = Some(Rc::new(move |bt: &mut Battle, h: UId, bf: &BuffRef, _dt: f64| {
        if key == S2_KEY && !(bf.borrow().shield > 1e-9) { bt.units[h].mem.insert("mcnistBroken".into(), json!(true)); }
    }));
    b.add_buff(holder, bs);
}

/// chargeEnd(battle, t): the stop tile along its facing, and the landing tile
fn charge_end(b: &mut Battle, t: UId) -> ((i32, i32), (i32, i32)) {
    let (fr, fc) = b.units[t].dir.vec();
    let (tr, tc) = (b.units[t].tile_r, b.units[t].tile_c);
    let mut path = vec![(tr, tc)];
    for k in 1..32 {
        let (r, c) = (tr + fr * k, tc + fc * k);
        if !b.grid.in_rect(r, c) || !b.grid.ground_passable(r, c, false) || !b.grid.is_low(r, c) { break; }
        if b.enemies.iter().any(|&e| { let x = &b.units[e]; x.alive && !x.hidden && crate::jsmath::round(x.y) as i32 == r && crate::jsmath::round(x.x) as i32 == c }) { break; }
        path.push((r, c));
    }
    let stop = *path.last().unwrap();
    for i in (1..path.len()).rev() {
        let (r, c) = path[i];
        if !b.is_reserved_tile(r, c) && b.grid.can_stand(r, c, false) { return (stop, (r, c)); }
    }
    (stop, path[0])
}
/// scheduleReturn(battle, owner, t)
fn schedule_return(b: &mut Battle, owner: UId, t: UId) {
    let ra = b.time + crate::jsmath::max(0.0, b.units[t].base.respawn_time);
    b.units[t].mem.insert("readyAt".into(), json!(ra));
    if crate::jsv::truthy(b.units[t].mem.get("retry")) { return; }
    b.units[t].mem.insert("retry".into(), json!(true));
    b.every(RETRY, Rc::new(move |b2: &mut Battle, sched: &SchedRef| {
        let stop = |b3: &mut Battle| { sched.borrow_mut().cancelled = true; b3.units[t].mem.insert("retry".into(), Value::Null); };
        if b2.units[t].alive || b2.units[t].removed || b2.finished { stop(b2); return; }
        let ready = b2.units[t].mem.get("readyAt").and_then(|x| x.as_f64()).unwrap_or(f64::NAN);
        if !up(b2, owner) || b2.time + 1e-9 < ready { return; }
        if b2.redeploy(t, false, None, false) { stop(b2); }
    }), Owner::Unit(t), false);
}
/// chargeGraf(battle, mcn, t, b3): the charge, its strike, the new deployment on the landing tile
fn charge_graf(b: &mut Battle, mcn: UId, t: UId, scale: f64, radius: f64) {
    if !up(b, t) { return; }
    let (stop, land) = charge_end(b, t);
    let dist = crate::detmath::hypot((stop.0 - b.units[t].tile_r) as f64, (stop.1 - b.units[t].tile_c) as f64);
    b.units[t].mem.insert("charging".into(), json!(true));
    b.retreat(t, "expired", true, false);
    b.units[t].mem.insert("charging".into(), json!(false));
    let atk = b.units[mcn].s().atk;
    b.after(CHARGE_DELAY + dist / CHARGE_SPEED, Rc::new(move |b2: &mut Battle, _s: &SchedRef| {
        for e in crate::sim::content::lethania::foes_in_collider_radius(b2, stop.1 as f64, stop.0 as f64, radius) {
            if b2.units[e].alive { b2.deal_damage(Some(mcn), e, DmgOpts { amount: atk * scale, typ: "phys".into(), is_skill: true, tags: vec!["skill".into(), "mcnist:charge".into()], ..Default::default() }); }
        }
        if b2.units[t].alive || b2.units[t].removed || b2.finished { return; }
        if !up(b2, mcn) { schedule_return(b2, mcn, t); return; }
        b2.units[t].mem.insert("chargeLanding".into(), json!(true));
        if !b2.redeploy(t, true, Some(land), false) && !b2.redeploy(t, true, None, false) {
            b2.units[t].mem.insert("chargeLanding".into(), json!(false));
            schedule_return(b2, mcn, t);
        }
    }), Owner::Unit(mcn), false);
}
/// throwCross(battle, unit, r, c, atk, scale)
fn throw_cross(b: &mut Battle, unit: UId, r: i32, c: i32, atk: f64, scale: f64) {
    b.after(X6_DELAY, Rc::new(move |b2: &mut Battle, _s: &SchedRef| {
        // (the keys as the JS computes them; a key past the field has no enemy bucket)
        let keys: Vec<i32> = X6.iter().map(|&(dr, dc)| (r + dr) * COLS + (c + dc)).filter(|&k| k >= 0 && k < ROWS * COLS).collect();
        for e in b2.enemies_in_keys(&keys, Some(unit), Some(TargetRule { can_hit_fly: true, ..Default::default() })) {
            if b2.units[e].alive { b2.deal_damage(Some(unit), e, DmgOpts { amount: atk * scale, typ: "arts".into(), is_attack: true, is_skill: true, tags: vec!["skill".into(), TAG_CROSS.into()], ..Default::default() }); }
        }
    }), Owner::Unit(unit), false);
}

#[derive(Clone, Copy)]
struct Aura { start: f64, step: f64, interval: f64, radius: f64 }
/// grafKit(owner, { life, t2, b2, b3, aura })
fn graf_kit(owner: UId, life: f64, t2: f64, s2_ratio: f64, scale: f64, radius: f64, aura: Aura) -> Kit {
    Kit {
        install: Some(Rc::new(move |bt: &mut Battle, t: UId| {
            let mut bs = BuffSpec::new("mcnist:graf:abnormal"); bs.flags = Some(Flags::of(&["noHeal"])); bs.persist = true; bs.allow_dead = true;
            bt.add_buff(t, bs);
            bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(t) { return; }
                let respawned = crate::jsv::truthy(b2.units[t].mem.get("chargeLanding"));
                b2.units[t].mem.insert("chargeLanding".into(), json!(false));
                let seq = b2.units[t].deploy_seq;
                if life > 0.0 {
                    b2.after(life, Rc::new(move |b3: &mut Battle, _s: &SchedRef| { if b3.units[t].alive && b3.units[t].deploy_seq == seq { b3.retreat(t, "expired", true, false); } }), Owner::Unit(t), false);
                }
                grant_barrier(b2, owner, t, T2_KEY, t2);
                if skill_on(b2, owner, S2) { grant_barrier(b2, owner, t, S2_KEY, s2_ratio); }
                if skill_on(b2, owner, S3) {
                    let now = b2.time;
                    b2.units[t].mem.insert("weakenFrom".into(), json!(now));
                    if !respawned {
                        b2.after(0.0, Rc::new(move |b3: &mut Battle, _s: &SchedRef| {
                            if b3.units[t].alive && b3.units[t].deploy_seq == seq && skill_on(b3, owner, S3) { charge_graf(b3, owner, t, scale, radius); }
                        }), Owner::Unit(t), false);
                    }
                } else { b2.units[t].mem.insert("weakenFrom".into(), Value::Null); }
            }), 0.0, Owner::Unit(t), false);
            bt.every(AURA, Rc::new(move |b2: &mut Battle, _s: &SchedRef| {
                let from = b2.units[t].mem.get("weakenFrom").and_then(|x| x.as_f64());
                if !up(b2, t) || from.is_none() || !skill_on(b2, owner, S3) { return; }
                let steps = ((b2.time - from.unwrap()) / aura.interval + 1e-9).floor();
                let v = crate::jsmath::max(0.0, aura.start - aura.step * steps);
                if !(v > 0.0) { return; }
                let (x, y) = (b2.units[t].x, b2.units[t].y);
                for e in b2.foes_in_radius(x, y, aura.radius, true) { b2.apply_status(e, "weaken", StatusOpts { duration: Some(AURA_DUR), value: Some(v), source: Some(t), ..Default::default() }); }
            }), Owner::Unit(t), false);
            bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(t) || b2.finished { return; }
                b2.units[t].removed = false;
                if !crate::jsv::truthy(b2.units[t].mem.get("charging")) { schedule_return(b2, owner, t); }
            }), -10.0, Owner::Unit(t), false);
        })),
        ..Default::default()
    }
}

pub fn mcnist(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S3) { todo!("mcnist skill {:?}", sid); }
    let t1_ratio = num(super::talent_at_index(chess.get("talents"), 1).get("hp_ratio"), 0.0);
    let b2 = rec_bb(skill_rec(&chess, S2).as_ref());
    let b3 = rec_bb(skill_rec(&chess, S3).as_ref());
    let (cscale, cradius) = (num(b3.get("atk_scale"), 3.0), num(b3.get("projectile_range"), 1.5));
    let s2_ratio = num(b2.get("hp_ratio"), 0.0);
    let xscale = num(b3.get("attack@atk_scale"), 1.0);
    let s3 = SkillSpec {
        kind: Some("duration".into()),
        mods: Some(mods(&[("atkPct", num(b3.get("atk"), 0.0)), ("batPct", bat_mod(b3.get("base_attack_time"), &chess, ""))])),
        ally_targets: Some(false),
        attack: Some(ProfileOv { dmg_type: Some("arts".into()), hits_fn: Some(Rc::new(|_b: &mut Battle, _u: UId, _i: &crate::sim::ai::HitInfo| 0.0)), ..Default::default() }),
        on_attack: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let tg = c.targets.iter().copied().find(|&e| bt.units[e].side == Side::Enemy);
            if let Some(tg) = tg { let (r, cc) = (crate::jsmath::round(bt.units[tg].y) as i32, crate::jsmath::round(bt.units[tg].x) as i32); let atk = bt.units[c.unit].s().atk; throw_cross(bt, c.unit, r, cc, atk, xscale); }
        })),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let t = grafs_of(bt, c.unit).into_iter().find(|&t| up(bt, t));
            if let Some(t) = t { charge_graf(bt, c.unit, t, cscale, cradius); }
        })),
        on_end: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| { bt.set_extra_range(c.unit, None); })),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, None, vec![(S3, s3)]);
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 结构性原理: her pieces run the token's kit
                for t in bt.ally_units.clone() {
                    if !is_graf_of(bt, t, unit) || bt.units[t].alive || bt.units[t].deployed { continue; }
                    // raw = atPotential(rawToken(MCGRAF).variants[unit.def.tokenOwner], …): only a 自选 piece has a tokenOwner
                    if bt.units[unit].def.op().v.get("tokenOwner").map(|x| !x.is_null()).unwrap_or(false) { todo!("mcnist graf life from the raw token variant (tokenOwner)"); }
                    let td = bt.units[t].def.op_rc();
                    let merged = num(tok_talent(&td, "skill@duration").as_ref().and_then(|x| x.get("skill@duration")), f64::NAN);
                    let life = if merged > 0.0 { merged } else { LIFE_FALLBACK };
                    let w = tok_talent(&td, "atk_interval").unwrap_or_default();
                    let aura = Aura { start: num(w.get("atk"), -0.5).abs(), step: num(w.get("atk_interval"), 0.025).abs(), interval: { let v = num(w.get("interval"), 1.0); if v == 0.0 { 1.0 } else { v } }, radius: num(w.get("range_radius"), 1.5) };
                    let t2 = num(tok_talent(&td, "hp_ratio").as_ref().and_then(|x| x.get("hp_ratio")), t1_ratio);
                    if bt.units[t].kit.is_some() { bt.off_owner(&Owner::Unit(t)); }
                    bt.setup_unit_with(t, Some(graf_kit(unit, life, t2, s2_ratio, cscale, cradius, aura)));
                }
                bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.unit != Some(unit) { return; }
                    for t in grafs_of(b2, unit) { if b2.units[t].alive { b2.kill(t, None); } }
                }), 0.0, Owner::Unit(unit), false);
                bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.unit != Some(unit) { return; }
                    for t in grafs_of(b2, unit) { if !b2.units[t].alive && !b2.units[t].removed { let now = b2.time; b2.units[t].mem.insert("readyAt".into(), json!(now)); } }
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 生命方程: her own 屏障 at each deployment
                bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { grant_barrier(b2, unit, unit, T2_KEY, t1_ratio); } }), 0.0, Owner::Unit(unit), false);
            }),
        ],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            let holds = move |b2: &Battle, h: UId| h == unit || is_graf_of(b2, h, unit);
            // 超额防护: the barrier her holder had when each hit arrived (a WeakMap by DamageInfo)
            let before: Rc<RefCell<Vec<(Rc<RefCell<crate::sim::attack::DamageInfo>>, f64)>>> = Default::default();
            { let before = before.clone(); bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let h = match c.target { Some(h) if holds(b2, h) => h, _ => return };
                let d = match &c.info { Some(d) => d.clone(), None => return };
                { let dd = d.borrow(); if dd.cancel || (dd.typ != "phys" && dd.typ != "arts") { return; } }
                let v = barrier_left(b2, h, unit);
                let mut l = before.borrow_mut();
                l.retain(|x| Rc::strong_count(&x.0) > 1);
                match l.iter_mut().find(|x| Rc::ptr_eq(&x.0, &d)) { Some(x) => x.1 = v, None => l.push((d, v)) }
            }), -1000.0, Owner::Unit(unit), false); }
            bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if let Some(t) = c.target { if holds(b2, t) && crate::jsv::truthy(b2.units[t].mem.get("mcnistLock")) { if let Some(d) = &c.info { d.borrow_mut().cancel = true; } } }
            }), 1000.0, Owner::Unit(unit), false);
            { let before = before.clone(); bt.on("hpDamage", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let t = match c.target { Some(t) if holds(b2, t) => t, _ => return };
                let d = match &c.info { Some(d) => d.clone(), None => return };
                let v = before.borrow().iter().find(|x| Rc::ptr_eq(&x.0, &d)).map(|x| x.1);
                if !(v.unwrap_or(f64::NAN) > 0.0) { return; }
                if barrier_left(b2, t, unit) <= 1e-9 { c.amount = 0.0; }
            }), 0.0, Owner::Unit(unit), false); }
            // S2: a 屏障 broken while the skill runs (only S2's own barriers set mcnistBroken)
            bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let h = match c.target { Some(h) if holds(b2, h) => h, _ => return };
                if !crate::jsv::truthy(b2.units[h].mem.get("mcnistBroken")) { return; }
                todo!("mcnist S2 barrier break");
            }), -50.0, Owner::Unit(unit), false);
            // S3: the enemies her 结构性原理 blocks are her targets too
            bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                if !skill_on(b2, unit, S3) { return; }
                let mut keys: Vec<i32> = vec![];
                for t in grafs_of(b2, unit) {
                    if !up(b2, t) { continue; }
                    for &e in &b2.units[t].blocking { if b2.units[e].alive { keys.push(crate::jsmath::round(b2.units[e].y) as i32 * COLS + crate::jsmath::round(b2.units[e].x) as i32); } }
                }
                let cur: Vec<i32> = b2.units[unit].mem.get("_extraRangeKeys").and_then(|x| x.as_array()).map(|a| a.iter().map(|k| k.as_i64().unwrap() as i32).collect()).unwrap_or_default();
                if keys.len() != cur.len() || keys.iter().zip(cur.iter()).any(|(a, b)| a != b) { b2.set_extra_range(unit, if keys.is_empty() { None } else { Some(keys) }); }
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}
