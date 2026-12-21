//! kits/ops/chess_char_6_01-lemuen.js — 蕾缪安 (char_4193_lemuen), tier 6 (shared/tier6.js conventions): S3 礼炮·强制追思
//! (locks, then one shell every 0.3 s after the skill ends), 跨境追缉许可 (the shared 通缉 tracker, extra range keys and a
//! content trigger range), 逃犯引渡手续 (ATK after `interval` s, ammo on skill start), module SP on hit. S1 / S2 are todo
//! (no record selects them).
#![allow(unused_imports)]
use super::*;
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::queries::TargetRule;
use crate::sim::skills::{SkillCtx, SkillSpec, TrigEntry};
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;

/// S3 bombardment: one shell every 0.3 s after the skill ends, for at most 10 s (PRTS S3 note, not in the data)
const LEMUEN_SHELL_INTERVAL: f64 = 0.3;
const LEMUEN_SHELL_WINDOW: f64 = 10.0;
/// shell flight time [ASSUMED in JS]
const LEMUEN_SHELL_FLIGHT: f64 = 0.3;

fn any() -> TargetRule { TargetRule { can_hit_fly: true, ..Default::default() } }
fn has_bond(b: &Battle, u: UId, id: &str) -> bool { match &b.units[u].def { Def::Op(d) => d.bonds.iter().any(|x| x == id), _ => false } }
fn mem_num(b: &Battle, u: UId, k: &str) -> f64 { b.units[u].mem.get(k).and_then(|x| x.as_f64()).unwrap_or(f64::NAN) }
fn rotate_f(dr: f64, dc: f64, d: crate::game::Dir) -> (f64, f64) {
    use crate::game::Dir;
    match d { Dir::Up => (dc, 0.0 - dr), Dir::Left => (0.0 - dr, 0.0 - dc), Dir::Down => (0.0 - dc, dr), Dir::Right => (dr, dc) }
}

// ---------------------------------------------------------------------------------------------------------------
// ensureWanted(battle): the per-battle 通缉 tracker (bstate(battle).wanted)

#[derive(Default)]
struct Source { time: Vec<(UId, f64)>, marks: Vec<UId> }
#[derive(Default)]
struct Wanted { lemuens: Vec<UId>, sources: Vec<(UId, Source)>, refresh: Vec<Rc<dyn Fn(&mut Battle)>> }
type WantedRef = Rc<RefCell<Wanted>>;

fn active_lem(b: &Battle, w: &WantedRef) -> Vec<UId> { w.borrow().lemuens.iter().copied().filter(|&u| live(b, u)).collect() }
fn reconcile(b: &mut Battle, w: &WantedRef) {
    for e in b.enemies.clone() {
        let marked = w.borrow().sources.iter().any(|(_, s)| s.marks.contains(&e));
        let has = b.units[e].find_buff("lemuen:wanted").is_some();
        if marked && b.units[e].alive && !has { let mut bs = BuffSpec::new("lemuen:wanted"); bs.visible = true; b.add_buff(e, bs); }
        else if !marked && has { b.remove_buff_key(e, "lemuen:wanted"); }
    }
    let list: Vec<Rc<dyn Fn(&mut Battle)>> = w.borrow().refresh.clone();
    for f in list { f(b); }
}
fn ensure_wanted(b: &mut Battle) -> WantedRef {
    if let Some(w) = b.ext.get("lemuen:wanted").cloned().and_then(|x| x.downcast::<RefCell<Wanted>>().ok()) { return w; }
    let w: WantedRef = Rc::new(RefCell::new(Wanted::default()));
    b.ext.insert("lemuen:wanted", w.clone());
    // the source leaving clears its timers and marks; another on-field Lemuen keeps her own progress
    let w1 = w.clone();
    b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let u = match c.unit { Some(u) => u, None => return };
        if !w1.borrow().lemuens.contains(&u) { return; }
        w1.borrow_mut().sources.retain(|x| x.0 != u);
        reconcile(bt, &w1);
    }), 0.0, Owner::None, false);
    let w2 = w.clone();
    b.every(0.25, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
        let lems = active_lem(bt, &w2);
        w2.borrow_mut().sources.retain(|x| lems.contains(&x.0));
        let lat: Vec<UId> = bt.ally_units.iter().copied().filter(|&a| live(bt, a) && bt.units[a].kind == Kind::Op && has_bond(bt, a, "lateranoShip")).collect();
        for &u in &lems {
            if !w2.borrow().sources.iter().any(|x| x.0 == u) { w2.borrow_mut().sources.push((u, Source::default())); }
            { let mut wb = w2.borrow_mut(); let st = &mut wb.sources.iter_mut().find(|x| x.0 == u).unwrap().1; let marks: Vec<UId> = st.marks.clone(); st.marks = marks.into_iter().filter(|&e| bt.units[e].alive).collect(); }
            let interval = mem_num(bt, u, "wantedInterval");
            for e in bt.enemies.clone() {
                let marked = w2.borrow().sources.iter().find(|x| x.0 == u).map(|x| x.1.marks.contains(&e)).unwrap_or(false);
                if !bt.units[e].alive || marked || !crate::sim::content::kits::is_elite_enemy(bt, e) { continue; }
                // starting the timer needs selectability; once attached, only its continuous stay is tested
                let in_lat = lat.iter().any(|&a| { let k = bt.units[a].range_keys.clone(); crate::sim::content::kits::body_in_range(bt, e, &k) });
                if bt.units[e].hidden || !in_lat {
                    let mut wb = w2.borrow_mut(); let st = &mut wb.sources.iter_mut().find(|x| x.0 == u).unwrap().1; st.time.retain(|x| x.0 != e);
                    continue;
                }
                let has_t = w2.borrow().sources.iter().find(|x| x.0 == u).map(|x| x.1.time.iter().any(|y| y.0 == e)).unwrap_or(false);
                if !has_t && !bt.can_target_enemy(Some(u), e, Some(any())) { continue; }
                let mut wb = w2.borrow_mut(); let st = &mut wb.sources.iter_mut().find(|x| x.0 == u).unwrap().1;
                let t = st.time.iter().find(|y| y.0 == e).map(|y| y.1).unwrap_or(0.0) + 0.25;
                if let Some(y) = st.time.iter_mut().find(|y| y.0 == e) { y.1 = t; } else { st.time.push((e, t)); }
                if t >= interval - 1e-9 && !st.marks.contains(&e) { st.marks.push(e); }
            }
        }
        reconcile(bt, &w2);
    }), Owner::None, false);
    let w3 = w.clone();
    b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let (s, t) = match (c.source, c.target) { (Some(s), Some(t)) => (s, t), _ => return };
        if bt.units[s].side != Side::Ally || bt.units[t].side != Side::Enemy || !has_bond(bt, s, "lateranoShip") { return; }
        let d = match &c.info { Some(d) => d.clone(), None => return };
        { let x = d.borrow(); if !x.is_attack && !x.is_skill { return; } }
        if bt.units[t].find_buff("lemuen:wanted").is_none() { return; }
        let lems = active_lem(bt, &w3);
        if !lems.is_empty() {
            let m = lems.iter().map(|&u| mem_num(bt, u, "wantedScale")).fold(f64::NEG_INFINITY, |a, x| if a.is_nan() || x.is_nan() { f64::NAN } else { crate::jsmath::max(a, x) });
            d.borrow_mut().mul *= m;
        }
    }), 0.0, Owner::None, false);
    w
}

// ---------------------------------------------------------------------------------------------------------------
#[derive(Clone)]
struct Lock { e: UId, x: f64, y: f64, gone: bool }
/// markOf(L): the lock mark follows its enemy while it is on the field, else stays where it left
fn mark_of(b: &Battle, l: &mut Lock) {
    let e = &b.units[l.e];
    if !l.gone && (!e.alive || !e.hidden) { l.x = e.x; l.y = e.y; if !e.alive { l.gone = true; } }
}
struct Shell { unit: UId, atk: f64, seq: u64, n: usize, spread: f64, d1: f64, d2: f64, s1: f64, s2: f64, locks: RefCell<Vec<Lock>> }
/// blast(battle, unit, atk, x, y)
fn blast(b: &mut Battle, p: &Shell, x: f64, y: f64) {
    for e in crate::sim::content::lethania::foes_in_collider_radius(b, x, y, p.d2) {
        if b.units[e].s().flags.has("untargetable") { continue; }
        let d = crate::sim::body::body_dist(&b.units[e], x, y);
        b.deal_damage(Some(p.unit), e, DmgOpts { amount: p.atk * if d <= p.d1 + 1e-9 { p.s1 } else { p.s2 }, typ: "phys".into(), is_skill: true, is_splash: true, tags: vec!["skill".into(), "bombard".into()], ..Default::default() });
    }
    // (the 铁钳号 too, like an enemy — its kit cancels the hit)
    for a in b.ally_targets_in_radius(x, y, p.d2, p.unit) {
        b.deal_damage(Some(p.unit), a, DmgOpts { amount: p.atk * p.s2, typ: "phys".into(), is_skill: true, is_splash: true, tags: vec!["skill".into(), "bombard".into()], ..Default::default() });
    }
}
/// fire(i): one shell on lock i, then the next one LEMUEN_SHELL_INTERVAL s later
fn fire(b: &mut Battle, p: Rc<Shell>, i: usize) {
    let unit = p.unit;
    // knocked out / withdrawn after the skill ended: the shells not fired yet are dropped (those in the air land)
    if !(b.units[unit].alive && b.units[unit].deployed && b.units[unit].deploy_seq == p.seq) { return; }
    let (lx, ly) = { let mut l = p.locks.borrow()[i].clone(); mark_of(b, &mut l); let r = (l.x, l.y); p.locks.borrow_mut()[i] = l; r };
    let dr = b.rng.range(-p.spread, p.spread);
    let dc = b.rng.range(-p.spread, p.spread);
    let (oy, ox) = rotate_f(dr, dc, b.units[unit].dir);
    let (x, y) = (lx + ox, ly + oy);
    let p1 = p.clone();
    b.after(LEMUEN_SHELL_FLIGHT, Rc::new(move |bt: &mut Battle, _s: &SchedRef| blast(bt, &p1, x, y)), Owner::Unit(unit), false);
    if i + 1 < p.n {
        let p2 = p.clone();
        b.after(LEMUEN_SHELL_INTERVAL, Rc::new(move |bt: &mut Battle, _s: &SchedRef| fire(bt, p2.clone(), i + 1)), Owner::Unit(unit), false);
    }
}

pub fn lemuen(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let bb = sel_bb(b, u);
    let sid = selected6(b, u, &chess);
    if sid.as_deref() == Some("skchr_lemuen_1") || sid.as_deref() == Some("skchr_lemuen_2") { todo!("lemuen skill {:?}", sid); }
    let (t0, t1, tb) = (tbb(b, u, 0), tbb(b, u, 1), def_tb(b, u));
    let num = |v: Option<&Value>, dd: f64| num5(v, dd);
    let aim = crate::jsmath::max(0.05, num(bb.get("attack@aim_interval"), 0.5));
    let d1 = num(bb.get("attack@dist_1"), 0.8);
    let d2 = num(bb.get("attack@dist_2"), num(bb.get("attack@projectile_range"), 1.5));
    let (s1, s2) = (num(bb.get("attack@proj_atk_scale_1"), 1.0), num(bb.get("attack@proj_atk_scale_2"), 1.0));
    let spread = crate::jsmath::max(0.0, num(bb.get("attack@emit_offset"), 0.2));
    // S3 礼炮·强制追思, the lock phase (mem.lemLocks / mem.lemAcc)
    let locks: Rc<RefCell<Option<Vec<Lock>>>> = Rc::new(RefCell::new(None));
    let acc: Rc<std::cell::Cell<f64>> = Rc::new(std::cell::Cell::new(0.0));
    let (l1, l2, l3) = (locks.clone(), locks.clone(), locks);
    let (a1, a2) = (acc.clone(), acc);
    let sk = SkillSpec {
        kind: Some("ammo".into()),
        ammo: crate::jsmath::max(1.0, num(bb.get("attack@trigger_time"), 5.0).floor()),
        attack: Some(ProfileOv { no_attack: Some(true), ..Default::default() }),
        ally_targets: Some(true),
        on_start: Some(Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| { *l1.borrow_mut() = Some(vec![]); a1.set(aim); })),
        on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            { let mut lb = l2.borrow_mut(); match lb.as_mut() { None => return, Some(v) => for l in v.iter_mut() { mark_of(bt, l); } } }
            if !bt.units[unit].can_act() { return; }
            a2.set(a2.get() + c.dt);
            if a2.get() + 1e-9 < aim { return; }
            // pickLock(battle, unit, locks): the least locked enemy of her range (unit.profile), then the lowest DEF
            let keys = bt.units[unit].range_keys.clone();
            let rule = bt.units[unit].profile.as_ref().map(|p| p.rule());
            let mut cands = bt.enemies_in_keys(&keys, Some(unit), rule);
            // 白铁's 铁钳号·原型机 (a registered ally target) is locked like an enemy when no enemy is in her range
            if cands.is_empty() { cands = bt.ally_targets_in_keys(&keys, unit); }
            if cands.is_empty() { a2.set(aim); return; } // nothing to lock: wait, the next lock ready the moment an enemy comes
            bt.sort_enemy_targets(unit, &mut cands, Some("lowDef"));
            let best = { let lb = l2.borrow(); let v = lb.as_ref().unwrap(); let cnt = |e: UId| v.iter().filter(|l| l.e == e).count();
                let mut best: Option<UId> = None; for &e in &cands { if best.map(|x| cnt(e) < cnt(x)).unwrap_or(true) { best = Some(e); } } best.unwrap() };
            a2.set(a2.get() - aim);
            let (ex, ey) = (bt.units[best].x, bt.units[best].y);
            l2.borrow_mut().as_mut().unwrap().push(Lock { e: best, x: ex, y: ey, gone: false });
            let left = { let s = bt.units[unit].skill.as_mut().unwrap(); s.ammo_left -= 1.0; s.ammo_left };
            let mut cx = Ctx { unit: Some(unit), ..Default::default() }; cx.extra.insert("left".into(), json!(left));
            bt.emit("ammoUsed", &mut cx);
            if sk_active(bt, unit) && bt.units[unit].skill.as_ref().map(|s| s.ammo_left <= 0.0).unwrap_or(false) { bt.skill_end(unit, "ammo"); }
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            // the shells follow one by one after the end (bombard); knocked out / withdrawn mid-lock ('death'): none
            let unit = c.unit;
            let ls = l3.borrow_mut().take().unwrap_or_default();
            if c.reason == "death" || !bt.units[unit].alive { return; }
            // bombard(battle, unit, locks)
            let n = ls.len().min((LEMUEN_SHELL_WINDOW / LEMUEN_SHELL_INTERVAL + 1e-9).floor() as usize);
            let p = Rc::new(Shell { unit, atk: bt.units[unit].s().atk, seq: bt.units[unit].deploy_seq, n, spread, d1, d2, s1, s2, locks: RefCell::new(ls) });
            if n > 0 { fire(bt, p, 0); }
        })),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, Some(sk), vec![]);
    // elite module: "攻击的敌人未被击倒时自身额外获得1点技力"
    let msp = num(tb.get("sp"), 0.0);
    let trait_ = if msp > 0.0 {
        Some(ProfileOv { after_hit: Some(Rc::new(move |bt: &mut Battle, unit: UId, target: Option<UId>, _d: f64, _x: f64, _y: f64| {
            if let Some(t) = target { if bt.units[t].alive && bt.units[unit].skill.is_some() && !sk_active(bt, unit) { bt.skill_gain_sp(unit, msp, "trait", false, false); } }
        })), ..Default::default() })
    } else { None };
    let (w_iv, w_scale) = (num(t0.get("interval"), 8.0), num(t0.get("damage_scale"), 1.0));
    let (iv, atk, add, ex_add) = (num(t1.get("interval"), 20.0), num(t1.get("atk"), 0.0), num(t1.get("add_count"), 0.0).floor(), num(t1.get("ex_add_count"), 0.0).floor());
    Kit {
        skill,
        trait_,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 跨境追缉许可
                bt.units[unit].mem.insert("wantedInterval".into(), json!(w_iv));
                bt.units[unit].mem.insert("wantedScale".into(), json!(w_scale));
                let w = ensure_wanted(bt);
                if !w.borrow().lemuens.contains(&unit) { w.borrow_mut().lemuens.push(unit); }
                let wanted_keys = |b2: &Battle| -> Vec<i32> {
                    let mut keys = vec![];
                    for &e in &b2.enemies { let x = &b2.units[e]; if x.alive && !x.hidden && x.find_buff("lemuen:wanted").is_some() { keys.extend(crate::sim::body::body_keys(x)); } }
                    keys
                };
                // #428: extra attack range also opens her skill under the existing content-trigger contract
                if bt.units[unit].skill.is_some() {
                    bt.skill_add_trigger_range(unit, Rc::new(move |b2: &mut Battle, x: UId| {
                        let rule = b2.units[x].profile.as_ref().map(|p| p.rule()).unwrap_or_default();
                        vec![TrigEntry::Prof(wanted_keys(b2), rule)]
                    }), true);
                }
                let sig: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
                let sig1 = sig.clone();
                let refresh: Rc<dyn Fn(&mut Battle)> = Rc::new(move |b2: &mut Battle| { // update immediately when the last source leaves
                    let keys = if live(b2, unit) { wanted_keys(b2) } else { vec![] };
                    let s = keys.iter().map(|k| k.to_string()).collect::<Vec<_>>().join(",");
                    if sig1.borrow().as_deref() == Some(s.as_str()) { return; }
                    *sig1.borrow_mut() = Some(s);
                    b2.set_extra_range(unit, Some(keys));
                });
                w.borrow_mut().refresh.push(refresh.clone());
                let r1 = refresh.clone();
                bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| r1(b2)), 0.0, Owner::Unit(unit), false);
                let r2 = refresh;
                bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { *sig.borrow_mut() = None; r2(b2); } }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 逃犯引渡手续
                let ready = move |b2: &Battle| live(b2, unit) && b2.time - b2.units[unit].deployed_at >= iv - 1e-6;
                bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.unit != Some(unit) { return; }
                    let seq = b2.units[unit].deploy_seq;
                    b2.after(iv, Rc::new(move |b3: &mut Battle, _s: &SchedRef| {
                        if !live(b3, unit) || b3.units[unit].deploy_seq != seq { return; }
                        if atk != 0.0 && !atk.is_nan() { let mut bs = BuffSpec::new("lemuen:extradition"); bs.mods = Some(vec![("atkPct".into(), atk)]); b3.add_buff(unit, bs); }
                    }), Owner::Unit(unit), false);
                }), 0.0, Owner::Unit(unit), false);
                bt.on("skillStart", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let x = match c.unit { Some(x) => x, None => return };
                    if !ready(b2) || b2.units[x].skill.as_ref().map(|s| s.kind != "ammo").unwrap_or(true) { return; }
                    if x == unit { if add > 0.0 { super::t5::add_ammo(b2, x, add); } }
                    else if ex_add > 0.0 && b2.units[x].side == Side::Ally && b2.units[x].kind == Kind::Op && has_bond(b2, x, "lateranoShip") { super::t5::add_ammo(b2, x, ex_add); }
                }), 0.0, Owner::Unit(unit), false);
            }),
        ],
        ..Default::default()
    }
}
