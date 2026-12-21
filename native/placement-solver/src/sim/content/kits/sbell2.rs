//! kits/ops/chess_char_6_02-sbell2.js — 圣聆初雪 (char_1046_sbell2), tier 6: S3 群山俯首, T1 无垠的雪景 (snow layers on the
//! range, slow + arts on entering snow), T2 圣山的祝福, module 千分之一的心. S1 / S2 (霜涛覆岭's spread / freeze) are todo.
use super::chess3::{aura6, live, t6_pub};
use super::{module_bb, num, select_spec};
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::queries::TargetRule;
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// tier6 AROUND8
const AROUND8: [(i32, i32); 8] = [(1, -1), (1, 0), (1, 1), (0, -1), (0, 1), (-1, -1), (-1, 0), (-1, 1)];

fn any_rule() -> TargetRule { TargetRule { can_hit_fly: true, ..Default::default() } }
/// tier6 enemiesIn(battle, unit)
fn enemies_in(b: &mut Battle, unit: UId) -> Vec<UId> { let keys = b.units[unit].range_keys.clone(); b.enemies_in_keys(&keys, Some(unit), Some(any_rule())) }
/// tier6 keyOf(u)
fn key_of(b: &Battle, u: UId) -> i32 { crate::jsmath::round(b.units[u].y) as i32 * COLS + crate::jsmath::round(b.units[u].x) as i32 }

pub fn sbell2(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let sid = super::selected_skill_id(b, u);
    if sid.as_deref() == Some("skchr_sbell2_1") || sid.as_deref() == Some("skchr_sbell2_2") { todo!("sbell2 skill {:?}", sid); }
    let bb = Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let (t0, t1, md) = (t6_pub(b, u, 0), t6_pub(b, u, 1), module_bb(&chess));
    let skill_grid = d.skill.as_ref().and_then(|s| s.range_grid.clone()).filter(|g| !g.is_empty());
    let max_l = crate::jsmath::max(1.0, num(t0.get("max_cast_cnt"), 5.0).floor());
    let ice_id: String = chess.get("tokens").and_then(|x| x.as_array()).and_then(|a| a.iter().filter_map(|t| t.as_str()).find(|t| t.contains("icetgt")).map(|s| s.to_string())).unwrap_or("token_10058_sbell2_icetgt".into());
    let snow: Rc<RefCell<HashMap<i32, f64>>> = Rc::new(RefCell::new(HashMap::new()));
    // addSnow(battle, unit, k) — without S2 (no spread, no freeze)
    let add_snow: Rc<dyn Fn(&mut Battle, UId, i32) -> bool> = { let snow = snow.clone(); let ice_id = ice_id.clone(); Rc::new(move |bt: &mut Battle, unit: UId, k: i32| {
        let (r, c) = (k / COLS, k % COLS);
        if !bt.grid.in_rect(r, c) || !bt.grid.ground_passable(r, c, true) { return false; }
        if bt.ally_units.iter().any(|&t| { let x = &bt.units[t]; x.kind == Kind::Token && x.def_id == ice_id && x.owner_unit == Some(unit) && x.alive && x.tile_r == r && x.tile_c == c }) { return false; }
        let cur = snow.borrow().get(&k).copied().unwrap_or(0.0);
        if cur >= max_l { return false; }
        snow.borrow_mut().insert(k, cur + 1.0);
        true
    }) };
    let mut talents: Vec<crate::sim::content::InstallFn> = vec![];
    { // 无垠的雪景
        let (iv_n, slow, scale, first) = (num(t0.get("interval"), 5.5), num(t0.get("move_speed"), 0.0), num(t0.get("talent_magic_scale"), 0.0), num(t0.get("first_snow"), 0.0));
        let iv_s = num(bb.get("interval"), iv_n);
        let snow = snow.clone(); let add_snow = add_snow.clone();
        talents.push(Rc::new(move |bt: &mut Battle, unit: UId| {
            let acc = Rc::new(Cell::new(0.0));
            let last: Rc<RefCell<HashMap<UId, i32>>> = Rc::new(RefCell::new(HashMap::new()));
            let lay: Rc<dyn Fn(&mut Battle)> = { let add_snow = add_snow.clone(); Rc::new(move |b2: &mut Battle| { for k in b2.units[unit].range_keys.clone() { add_snow(b2, unit, k); } }) };
            { let (snow, acc, lay) = (snow.clone(), acc.clone(), lay.clone());
              bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.unit != Some(unit) { return; } snow.borrow_mut().clear(); acc.set(0.0); if first > 0.0 { lay(b2); } }), 0.0, Owner::Unit(unit), false); }
            let snow = snow.clone();
            bt.on("tick", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if !live(b2, unit) { return; }
                acc.set(acc.get() + c.dt);
                let active = b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false);
                if acc.get() + 1e-9 >= if active { iv_s } else { iv_n } { acc.set(0.0); lay(b2); }
                if snow.borrow().is_empty() { return; }
                let mut __li = 0usize; while __li < b2.enemies.len() { let e = b2.enemies[__li]; __li += 1;
                    if !b2.units[e].alive || b2.units[e].hidden { continue; }
                    let k = key_of(b2, e);
                    let prev = last.borrow().get(&e).copied();
                    if prev != Some(k) {
                        last.borrow_mut().insert(e, k);
                        let fly = b2.units[e].is_flying();
                        let had = prev.is_some() && !fly && snow.borrow().contains_key(&prev.unwrap());
                        if had { snow.borrow_mut().remove(&prev.unwrap()); }
                        if !fly && snow.borrow().contains_key(&k) && scale > 0.0 {
                            let atk = b2.units[unit].s().atk;
                            b2.deal_damage(Some(unit), e, DmgOpts { amount: atk * scale, typ: "arts".into(), tags: vec!["talent".into(), "snow".into()], ..Default::default() });
                        }
                    }
                    let l = snow.borrow().get(&k).copied().unwrap_or(0.0);
                    if l != 0.0 && b2.units[e].alive && slow != 0.0 {
                        let mut bs = BuffSpec::new("sbell2:snow"); bs.duration = Some(0.2); bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("moveMul".into(), crate::jsmath::max(0.0, 1.0 + slow * l))]); bs.source = Some(unit);
                        b2.add_buff(e, bs);
                    }
                }
            }), 0.0, Owner::Unit(unit), false);
        }));
    }
    { // 圣山的祝福
        let (cold, self_freeze, e_freeze, hr) = (num(t1.get("cold"), 0.0), num(t1.get("freeze"), 0.0), num(t1.get("c2e_freeze"), 0.0), num(t1.get("hp_ratio"), 1.0));
        talents.push(Rc::new(move |bt: &mut Battle, unit: UId| {
            bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { b2.units[unit].mem.insert("blessUsed".into(), json!(false)); } }), 0.0, Owner::Unit(unit), false);
            bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.target != Some(unit) || !(cold > 0.0) || c.extra.get("type").and_then(|x| x.as_str()) == Some("element") { return; }
                if let Some(s) = c.source { if b2.units[s].side == Side::Enemy && b2.units[s].alive { b2.apply_status(s, "cold", StatusOpts { duration: Some(cold), source: Some(unit), ..Default::default() }); } }
            }), 0.0, Owner::Unit(unit), false);
            bt.on("fatal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(unit) || c.extra.get("prevented").and_then(|x| x.as_bool()) == Some(true) || crate::jsv::truthy(b2.units[unit].mem.get("blessUsed")) { return; }
                c.extra.insert("prevented".into(), json!(true));
                b2.units[unit].mem.insert("blessUsed".into(), json!(true));
                let mh = b2.units[unit].s().max_hp;
                b2.units[unit].hp = crate::jsmath::max(1.0, mh * hr);
                if self_freeze > 0.0 { b2.apply_status(unit, "freeze", StatusOpts { duration: Some(self_freeze), source: Some(unit), force: true, ..Default::default() }); }
                if e_freeze > 0.0 { for e in enemies_in(b2, unit) { b2.apply_status(e, "freeze", StatusOpts { duration: Some(e_freeze), source: Some(unit), ..Default::default() }); } }
            }), -50.0, Owner::Unit(unit), false);
        }));
    }
    if num(md.get("damage_scale"), 0.0) > 0.0 { // module: +damage per enemy in range
        let per = num(md.get("damage_scale"), 0.0);
        let cap = crate::jsmath::max(1.0, num(md.get("max_valid_stack_cnt"), 5.0).floor());
        talents.push(Rc::new(move |bt: &mut Battle, unit: UId| {
            aura6(bt, unit, 0.25, Rc::new(move |b2: &mut Battle| {
                let n = crate::jsmath::min(cap, enemies_in(b2, unit).len() as f64);
                if n > 0.0 { let mut bs = BuffSpec::new("sbell2:heart"); bs.mods = Some(vec![("dmgDealtMul".into(), 1.0 + per * n)]); bs.duration = Some(0.4); bs.refresh = Some(Refresh::Replace); b2.add_buff(unit, bs); }
            }));
        }));
    }
    let attract = num(bb.get("attract_time"), 0.0);
    let sk = SkillSpec {
        kind: Some("duration".into()),
        mods: Some(vec![("atkPct".into(), num(bb.get("atk"), 0.0)), ("aspd".into(), num(bb.get("attack_speed"), 0.0)), ("resIgnoreFlat".into(), num(bb.get("magic_resist_penetrate_fixed"), 0.0))]),
        targeting: skill_grid.map(|g| Targeting { range_grid: Some(g), ..Default::default() }),
        attack: Some(ProfileOv { atk_scale: Some(num(bb.get("attack@atk_scale_s3"), 1.0)), ..Default::default() }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| { // 诱导攻击范围内的所有敌人至自身周围的可达地面
            if !(attract > 0.0) { return; }
            let unit = c.unit;
            for e in enemies_in(bt, unit) {
                if bt.units[e].is_flying() || bt.units[e].is_boss || !bt.units[e].alive { continue; }
                if let Some(g) = lure_goal(bt, unit, e) { bt.apply_status(e, "attract", StatusOpts { duration: Some(attract), source: Some(unit), point: Some(json!([g.0, g.1])), ..Default::default() }); }
            }
        })),
        ..Default::default()
    };
    Kit { skill: select_spec(b, u, Some(sk), vec![]), talents, install: None, trait_: None, generic: false, from_tokens: false }
}

/// lureGoal(battle, unit, e): the nearest ground tile around `unit` to `e`
fn lure_goal(b: &Battle, unit: UId, e: UId) -> Option<(i32, i32)> {
    let mut goal = None; let mut bd = f64::INFINITY;
    for (dr, dc) in AROUND8 {
        let (r, c) = (b.units[unit].tile_r + dr, b.units[unit].tile_c + dc);
        if !b.grid.ground_passable(r, c, false) { continue; }
        let d = crate::detmath::hypot(b.units[e].x - c as f64, b.units[e].y - r as f64);
        if d < bd - 1e-9 { bd = d; goal = Some((r, c)); }
    }
    goal
}
