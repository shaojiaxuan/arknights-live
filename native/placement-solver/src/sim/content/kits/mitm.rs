//! kits/ops/ver-mitm.js — 渡桥 (char_4147_mitm): the 废品战车 (car / wreckage) replacing the tactician's generic
//! reinforcement, S2 承压功率 (DP over time, the car stops attacking and holds the line, then destroys itself). S1 is todo.
use super::{num, pos_dur, rec_bb, selected_skill_id, skill_rec, up};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::summons::SpawnOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::{Map, Value};
use std::cell::RefCell;
use std::rc::Rc;

const TOKEN: &str = "token_10037_mitm_trshrb";
const GENERIC: &str = "token_tactician_reinforce";
const ORTHO: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

#[derive(Default)]
struct St { gen: u64, wait: bool, leave: bool, sweep: bool, car: Option<UId>, /** the placed 樱桃三号 (a board piece, 12-20): the reinforcement */ piece: Option<UId> }
type Sr = Rc<RefCell<St>>;

fn merged_bb(b: &Battle, u: UId) -> Map<String, Value> {
    let mut o = Map::new();
    for t in &b.units[u].def.op().talents { for (k, v) in &t.bb { o.insert(k.clone(), v.clone()); } }
    o
}
fn is_wreck(b: &Battle, u: UId) -> bool { crate::jsv::truthy(b.units[u].mem.get("mitmWreck")) }
fn is_mine(b: &Battle, a: UId, owner: UId) -> bool { b.units[a].owner_unit == Some(owner) && (b.units[a].def_id == TOKEN || b.units[a].def_id == GENERIC || is_wreck(b, a)) }
fn living_car(b: &Battle, owner: UId, st: &Sr) -> Option<UId> {
    if let Some(c) = st.borrow().car { if b.units[c].alive && b.units[c].deployed && !is_wreck(b, c) { return Some(c); } }
    b.ally_units.iter().copied().find(|&a| b.units[a].alive && b.units[a].deployed && b.units[a].owner_unit == Some(owner) && b.units[a].def_id == TOKEN && !is_wreck(b, a))
}
fn sweep(b: &mut Battle, owner: UId) {
    let list: Vec<UId> = b.ally_units.iter().copied().filter(|&a| b.units[a].alive && is_mine(b, a, owner)).collect();
    for a in list { b.retreat(a, "retreat", true, false); }
}
fn wreck_kit() -> Kit {
    Kit { trait_: Some(ProfileOv { no_attack: Some(true), ..Default::default() }),
        install: Some(Rc::new(|b: &mut Battle, w: UId| { b.units[w].mem.insert("mitmWreck".into(), true.into()); })), ..Default::default() }
}
fn spawn_wrecks(b: &mut Battle, owner: UId, car: UId) {
    let bb = merged_bb(b, car);
    let (hp_f, atk_f, def_f, block) = (num(bb.get("trshrb_t_1[trash_born].max_hp"), 0.0), num(bb.get("trshrb_t_1[trash_born].atk"), 0.0), num(bb.get("trshrb_t_1[trash_born].def"), 0.0), num(bb.get("trshrb_t_1[trash_born].block_cnt"), 0.0));
    let base = b.units[car].base.clone();
    let stats = vec![("maxHp".to_string(), crate::jsmath::max(1.0, base.max_hp * (1.0 + hp_f))), ("atk".to_string(), crate::jsmath::max(0.0, base.atk * (1.0 + atk_f))),
        ("def".to_string(), crate::jsmath::max(0.0, base.def * (1.0 + def_f))), ("blockCnt".to_string(), crate::jsmath::max(0.0, block))];
    for (dr, dc) in ORTHO {
        let (r, c) = (b.units[car].tile_r + dr, b.units[car].tile_c + dc);
        if !b.grid.in_rect(r, c) || !b.grid.can_stand(r, c, false) || b.is_reserved_tile(r, c) { continue; }
        let w = b.spawn_token_with(owner, TOKEN, r, c, SpawnOpts { any_source: true, kit: Some(wreck_kit()), stats: stats.clone(), ..Default::default() });
        if let Some(w) = w { b.units[w].mem.insert("mitmWreck".into(), true.into()); }
    }
}
fn try_spawn(b: &mut Battle, owner: UId, st: &Sr) {
    { let s = st.borrow(); if !up(b, owner) || s.leave || s.wait || s.sweep { return; } }
    if living_car(b, owner, st).is_some() { return; }
    let piece = st.borrow().piece;
    let car = if let Some(car) = piece {
        // [ASSUMED upstream] a placed car waits for its own tile when it is taken
        if !b.redeploy(car, true, None, false) { return; }
        car
    } else {
        let tile = match b.find_tactical_point(owner) { Some(t) => t, None => return };
        match b.spawn_token_with(owner, TOKEN, tile.0, tile.1, SpawnOpts { any_source: true, kit: Some(car_kit(owner, st.clone())), ..Default::default() }) { Some(c) => c, None => return }
    };
    st.borrow_mut().car = Some(car);
    b.units[owner].reinforcement = Some(car);
}
fn on_car_down(b: &mut Battle, owner: UId, car: UId, st: &Sr) {
    { let s = st.borrow(); if s.sweep || s.leave || is_wreck(b, car) { return; } }
    if st.borrow().car == Some(car) { st.borrow_mut().car = None; }
    if b.units[owner].reinforcement == Some(car) { b.units[owner].reinforcement = None; }
    spawn_wrecks(b, owner, car);
    if !up(b, owner) || st.borrow().wait { return; }
    st.borrow_mut().wait = true;
    let gen = st.borrow().gen;
    let interval = crate::jsmath::max(0.05, num(merged_bb(b, car).get("interval"), 15.0));
    let st2 = st.clone();
    b.after(interval, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
        { let s = st2.borrow(); if s.gen != gen || !up(bt, owner) || s.leave { return; } }
        st2.borrow_mut().wait = false;
        try_spawn(bt, owner, &st2);
    }), Owner::Unit(owner), false);
}
fn car_kit(owner: UId, st: Sr) -> Kit {
    Kit { install: Some(Rc::new(move |b: &mut Battle, car: UId| {
        let bb = merged_bb(b, car);
        let block = num(bb.get("block_cnt"), 0.0);
        if block != 0.0 && !block.is_nan() {
            let mut bs = BuffSpec::new("mitm:block"); bs.mods = Some(vec![("blockCnt".into(), block)]); bs.persist = true; bs.allow_dead = true; bs.tags = vec!["talent".into()];
            b.add_buff(car, bs);
        }
        let taunt = num(bb.get("taunt_level"), 0.0);
        if taunt != 0.0 && !taunt.is_nan() {
            b.every(0.25, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
                if !bt.units[car].alive || !bt.units[car].deployed { return; }
                for e in bt.units[car].blocking.clone() { if bt.units[e].blocked_by == Some(car) && bt.units[e].alive { bt.apply_status(e, "taunt", StatusOpts { value: Some(taunt), duration: Some(0.4), source: Some(car), ..Default::default() }); } }
            }), Owner::Unit(car), false);
        }
        let st2 = st.clone();
        b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(car) { return; }
            if st2.borrow().piece == Some(car) {
                // the board piece and its hooks stay for its next deployment, even after a fall during S2
                bt.units[car].removed = false;
                set_no_attack(bt, car, false);
            }
            on_car_down(bt, owner, car, &st2);
        }), 0.0, Owner::Unit(car), false);
    })), ..Default::default() }
}
fn set_no_attack(b: &mut Battle, u: UId, v: bool) {
    if let Some(p0) = b.units[u].profile.as_ref() { let mut p = (**p0).clone(); p.no_attack = v; b.units[u].profile = Some(Rc::new(p)); }
}
fn apply_s2(b: &mut Battle, unit: UId, sbb: &Value, st: &Sr) {
    let car = match living_car(b, unit, st) { Some(c) => c, None => return };
    if b.units[car].find_buff("mitm:s2").is_some() { return; }
    let talent_block = num(merged_bb(b, car).get("block_cnt"), 0.0);
    let extra = num(sbb.get("mitm_s_2[to_token].block_cnt"), 0.0) - talent_block;
    let mut mods = vec![("defPct".to_string(), num(sbb.get("mitm_s_2[to_token].def"), 0.0))];
    if extra != 0.0 && !extra.is_nan() { mods.push(("blockCnt".into(), extra)); }
    let mut bs = BuffSpec::new("mitm:s2"); bs.mods = Some(mods); bs.source = Some(unit); bs.tags = vec!["skill".into()];
    b.add_buff(car, bs);
    set_no_attack(b, car, true);
}

pub fn mitm(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_mitm_2") { todo!("mitm skill {:?}", sid); }
    let rec = skill_rec(&chess, "skchr_mitm_2");
    let sbb = rec_bb(rec.as_ref());
    let st: Sr = Default::default();
    let interval = crate::jsmath::max(0.05, num(sbb.get("mitm_s_2[cost].interval"), 1.25));
    let packets = num(sbb.get("mitm_s_2[cost].display"), 12.0).floor();
    let per = num(sbb.get("mitm_s_2[cost].cost"), 1.0);
    let max_t = crate::jsmath::max(1.0, num(sbb.get("attack@max_target"), 1.0).floor());
    let dp: Rc<RefCell<Option<(f64, f64)>>> = Default::default(); // mem['mitm:dp']: acc, got
    let (d1, d2, d3) = (dp.clone(), dp.clone(), dp.clone());
    let (st1, st2, st3) = (st.clone(), st.clone(), st.clone());
    let (b1, b2) = (sbb.clone(), sbb.clone());
    let skill = SkillSpec {
        kind: Some("duration".into()), duration: pos_dur(rec.as_ref()),
        mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0))]),
        targeting: Some(Targeting { max_targets: Some(max_t), ..Default::default() }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| { *d1.borrow_mut() = Some((0.0, 0.0)); apply_s2(bt, c.unit, &b1, &st1); })),
        on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let mut pay = 0;
            if let Some((acc, got)) = d2.borrow_mut().as_mut() {
                *acc += c.dt;
                let mut guard = 0;
                while *acc + 1e-9 >= interval && *got < packets && guard < 64 { guard += 1; *acc -= interval; *got += 1.0; pay += 1; }
            }
            let oid = bt.units[c.unit].owner_id.clone();
            for _ in 0..pay { bt.add_dp(oid.as_deref(), per); }
            apply_s2(bt, c.unit, &b2, &st2);
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let m = d3.borrow_mut().take();
            if let Some((_, got)) = m { if c.reason == "duration" && got < packets { let oid = bt.units[c.unit].owner_id.clone(); bt.add_dp(oid.as_deref(), (packets - got) * per); } }
            let car = match living_car(bt, c.unit, &st3) { Some(x) => x, None => return };
            bt.remove_buff_key(car, "mitm:s2");
            set_no_attack(bt, car, false);
            bt.retreat(car, "expired", true, false);
        })),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, Some(skill), vec![]);
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        *st.borrow_mut() = St::default();
        // a placed 樱桃三号 deploys with her (not in the initial token pass), with the car's kit
        let piece = b.ally_units.iter().copied().find(|&t| b.units[t].owner_unit == Some(unit) && b.units[t].def_id == TOKEN && b.units[t].uid.is_some());
        if let Some(piece) = piece {
            b.units[piece].defer_deploy = true;
            st.borrow_mut().piece = Some(piece);
            if b.units[piece].kit.is_some() { b.off_owner(&Owner::Unit(piece)); }
            b.setup_unit_with(piece, Some(car_kit(unit, st.clone())));
        }
        let clear = { let st = st.clone(); Rc::new(move |bt: &mut Battle| {
            { let mut s = st.borrow_mut(); s.gen += 1; s.wait = false; s.sweep = true; }
            sweep(bt, unit);
            { let mut s = st.borrow_mut(); s.sweep = false; s.car = None; }
            bt.units[unit].reinforcement = None;
        }) };
        let (c1, s1) = (clear.clone(), st.clone());
        b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) { return; }
            s1.borrow_mut().leave = false;
            c1(bt);
            try_spawn(bt, unit, &s1);
        }), -1.0, Owner::Unit(unit), false);
        let (c2, s2) = (clear.clone(), st.clone());
        b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.unit != Some(unit) { return; } s2.borrow_mut().leave = true; c2(bt); }), 0.0, Owner::Unit(unit), false);
        let s3 = st.clone();
        b.every(0.5, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
            { let s = s3.borrow(); if !up(bt, unit) || s.leave || s.wait { return; } }
            if living_car(bt, unit, &s3).is_some() { return; }
            try_spawn(bt, unit, &s3);
        }), Owner::Unit(unit), false);
    });
    Kit { skill, install: Some(install), ..Default::default() }
}
