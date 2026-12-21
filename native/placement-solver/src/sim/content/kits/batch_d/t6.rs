//! Tier-6 chess-id kits of batch d (shared/tier6.js conventions): 6_03 余 (S3), 6_10 妮芙 (S2), 6_14 流明 (S3),
//! 6_15 仇白 (S1), 6_17 耀骑士临光 (S3). Other skills are todo.
#![allow(unused_imports)]
use super::*;
use crate::sim::attack::{DmgOpts, HealOpts};
use crate::sim::content::kits::chess3::allies_in_grid;
use crate::sim::content::kits::{allies_for, body_in_range};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// tier6 elementDmg(battle, src, tgt, el, amount, tags): 元素损伤 — nothing on a target at 0 HP
pub fn element_dmg(b: &mut Battle, src: UId, tgt: UId, el: &str, amount: f64, tags: &[&str]) -> f64 {
    if amount > 0.0 && b.has_hp(tgt) {
        b.deal_damage(Some(src), tgt, DmgOpts { typ: "element".into(), element: Some(el.into()), amount, tags: tags.iter().map(|s| s.to_string()).collect(), ..Default::default() })
    } else { 0.0 }
}

// ---------------------------------------------------------------------------------------------------------------
/// 6_10 妮芙: S2 怵然震爆 (charges: splash, fear), 失魂, 窥心钥, module ×damage vs bursts
pub fn nymph(b: &mut Battle, u: UId) -> Kit {
    let bb = sel_bb(b, u);
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected6(b, u, &chess);
    if sid.as_deref() != Some("skchr_nymph_2") { todo!("nymph skill {:?}", sid); }
    let (t0, t1, tb) = (tbb(b, u, 0), tbb(b, u, 1), def_tb(b, u));
    // regulation(): this build's data is version data of the 规程 family (act3autochess@V3_1)
    const REG: bool = true;
    // 规程 module 003 restates the DoT period; the base talent has no interval key (one second)
    let soul_iv = crate::jsmath::max(0.1, num5(t0.get("nymph_t_1[ep_damage].interval"), 1.0));
    // soul(battle, unit, t, scale)
    let soul: Rc<dyn Fn(&mut Battle, UId, UId, f64)> = Rc::new(move |bt: &mut Battle, unit: UId, t: UId, scale: f64| {
        let burst = match bt.units[t].find_buff("apoptosisBurst") { Some(x) => x, None => return };
        if !(scale > 0.0) { return; }
        let key = format!("nymph:soul:{}", bt.units[unit].id);
        if let Some(cur) = bt.units[t].find_buff(&key) {
            let btl = burst.borrow().time_left;
            let mut c = cur.borrow_mut();
            let s0 = c.data.get("scale").and_then(|x| x.as_f64()).unwrap_or(f64::NAN);
            c.data.insert("scale".into(), json!(crate::jsmath::max(s0, scale)));
            c.time_left = crate::jsmath::max(c.time_left, btl);
            return;
        }
        let mut bs = BuffSpec::new(&key);
        bs.duration = Some(crate::jsmath::max(0.1, burst.borrow().time_left)); bs.interval = soul_iv; bs.source = Some(unit);
        bs.data.insert("scale".into(), json!(scale));
        bs.on_tick = Some(Rc::new(move |b2: &mut Battle, e: UId, buff: &BuffRef, _dt: f64| {
            if b2.units[e].find_buff("apoptosisBurst").is_some() {
                let sc = buff.borrow().data.get("scale").and_then(|x| x.as_f64()).unwrap_or(f64::NAN);
                let atk = b2.units[unit].s().atk;
                b2.deal_damage(Some(unit), e, DmgOpts { amount: atk * sc, typ: "elemental".into(), element: Some("apoptosis".into()), can_dodge: Some(false), tags: vec!["talent".into(), "elementDmg".into()], ..Default::default() });
            }
        }));
        bt.add_buff(t, bs);
    });
    let fear = num5(bb.get("fear"), 0.0);
    let sk = SkillSpec {
        kind: Some("charges".into()),
        attack: Some(ProfileOv {
            atk_scale: Some(num5(bb.get("atk_scale"), 1.0)), splash_radius: Some(num5(bb.get("projectile_range"), 1.5)), splash_scale: Some(1.0),
            on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                if let Some(t) = c.target { if bt.units[t].alive && fear > 0.0 { bt.apply_status(t, "fear", StatusOpts { duration: Some(fear), source: Some(c.unit), ..Default::default() }); } }
            })),
            ..Default::default()
        }),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, Some(sk), vec![]);
    let (bes, t0es, epr) = (num5(bb.get("element_atk_scale"), num5(t0.get("element_atk_scale"), 0.0)), num5(t0.get("element_atk_scale"), 0.0), num5(bb.get("ep_damage_ratio"), 0.0));
    let (s1_epr, s1_extra) = (num5(bb.get("attack@ep_damage_ratio"), 0.0), num5(bb.get("attack@extra_ep_damage_scale"), 0.0));
    let s3_sel = sid.as_deref() == Some("skchr_nymph_3");
    let (atk, max) = (num5(t1.get("atk"), 0.0), crate::jsmath::max(1.0, num5(t1.get("max_stack_cnt"), 10.0).floor()));
    let field_wide = t1.get("stack_cnt_check").map(|x| !x.is_null()).unwrap_or(false);
    let aspd = num5(t1.get("attack_speed"), 0.0);
    let ds = num5(tb.get("damage_scale"), 1.0);
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // skill apoptosis + 失魂
                let soul = soul.clone();
                bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let t = match c.target { Some(t) => t, None => return };
                    if c.source != Some(unit) || b2.units[t].side != Side::Enemy || c.extra.get("type").and_then(|x| x.as_str()) == Some("element") { return; }
                    let d = match &c.info { Some(d) => d.clone(), None => return };
                    if !d.borrow().is_attack { return; }
                    let skill_hit = d.borrow().is_skill;
                    if b2.units[t].alive { soul(b2, unit, t, if skill_hit { bes } else { t0es }); }
                    if skill_hit && b2.units[t].alive { element_dmg(b2, unit, t, "apoptosis", c.amount * epr, &["skill"]); }
                    // 规程 S1: 附带法术伤害的凋亡损伤, and extra elemental damage on a target already in a burst (keys absent on S2: no-ops)
                    if REG && skill_hit && b2.units[t].alive {
                        element_dmg(b2, unit, t, "apoptosis", c.amount * s1_epr, &["skill"]);
                        if b2.units[t].find_buff("apoptosisBurst").is_some() { let atk = b2.units[unit].s().atk; element_dmg(b2, unit, t, "apoptosis", atk * s1_extra, &["skill"]); }
                    }
                }), 0.0, Owner::Unit(unit), false);
                // 规程 S3: an attack on a target in an apoptosis burst deals elemental damage (S3 itself is todo above)
                if REG && s3_sel {
                    bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                        if c.source != Some(unit) || !b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) { return; }
                        let d = match &c.info { Some(d) if d.borrow().is_attack => d.clone(), _ => return };
                        if !c.target.map(|t| b2.units[t].find_buff("apoptosisBurst").is_some()).unwrap_or(false) { return; }
                        if d.borrow().typ != "arts" && d.borrow().typ != "phys" { return; }
                        let mut x = d.borrow_mut();
                        x.typ = "elemental".into(); x.element = Some("apoptosis".into()); x.can_dodge = false;
                    }), -10.0, Owner::Unit(unit), false);
                }
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 窥心钥
                let key: Rc<Cell<f64>> = Rc::new(Cell::new(0.0));
                let k2 = key.clone();
                bt.on("deploy", Rc::new(move |_b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { k2.set(0.0); } }), 0.0, Owner::Unit(unit), false);
                bt.on("elementBurst", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.extra.get("element").and_then(|x| x.as_str()) != Some("apoptosis") || !live(b2, unit) { return; }
                    let t = match c.target { Some(t) => t, None => return };
                    if b2.units[t].side != Side::Enemy { return; }
                    if !field_wide { let keys = b2.units[unit].range_keys.clone(); if !body_in_range(b2, t, &keys) { return; } }
                    key.set(crate::jsmath::min(max, key.get() + 1.0));
                    let n = key.get();
                    let mut bs = BuffSpec::new("nymph:key"); bs.mods = Some(vec![("atkPct".into(), atk * n), ("aspd".into(), if field_wide && n >= max { aspd } else { 0.0 })]);
                    b2.add_buff(unit, bs);
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // module ×damage vs bursts
                if ds > 1.0 {
                    bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                        if c.source != Some(unit) { return; }
                        let t = c.target.unwrap();
                        if b2.units[t].s().flags.has("burstLock") { if let Some(d) = &c.info { d.borrow_mut().mul *= ds; } }
                    }), 0.0, Owner::Unit(unit), false);
                }
            }),
        ],
        ..Default::default()
    }
}

// ---------------------------------------------------------------------------------------------------------------
/// 6_15 仇白: S1 留羽 (bind, a burst when it ends), S3 问雪 (default spec; S2 todo), 入隙 (target-held gap buff → arts ADDITION), 落英 bind chance, module rider
pub fn qiubai(b: &mut Battle, u: UId) -> Kit {
    let bb = sel_bb(b, u);
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected6(b, u, &chess);
    if sid.as_deref() == Some("skchr_qiubai_2") { todo!("qiubai skill {:?}", sid); }
    let (t0, t1, tb) = (tbb(b, u, 0), tbb(b, u, 1), def_tb(b, u));
    let has_t = t0.get("atk_scale_t").map(|x| !x.is_null()).unwrap_or(false);
    let gap_scale = if has_t { num5(t0.get("atk_scale_t"), 0.0) } else { num5(t0.get("atk_scale"), 0.0) };
    let both_mul = if has_t { num5(t0.get("value"), 1.0) } else { 1.0 };
    let mod_arts = num5(tb.get("atk_scale_m"), 0.0);
    let gap_key: &'static str = if has_t { "qiubai_e_002_t[damage]" } else { "qiubai_talent_1[damage]" };
    let first_bind = num5(t1.get("duration_advanced"), 0.0);
    let (crowd_cnt, crowd_as) = (num5(t0.get("cnt"), 0.0), num5(t0.get("attack_speed"), 0.0));
    let (dur, aoe) = (num5(bb.get("duration"), 2.0), num5(bb.get("aoe_scale"), 1.0));
    let s1 = SkillSpec {
        kind: Some("instant".into()),
        attack: Some(ProfileOv {
            on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                let unit = c.unit;
                let target = match c.target { Some(t) if bt.units[t].alive => t, _ => return };
                bt.apply_status(target, "bind", StatusOpts { duration: Some(dur), source: Some(unit), ..Default::default() });
                let seq = bt.units[unit].deploy_seq;
                bt.after(dur, Rc::new(move |b2: &mut Battle, _s: &SchedRef| {
                    if !b2.units[unit].alive || b2.units[unit].deploy_seq != seq { return; }
                    let (x, y) = (b2.units[target].x, b2.units[target].y);
                    for e in b2.foes_in_radius(x, y, 1.2, true) {
                        if b2.units[e].alive && !b2.units[e].s().flags.has("untargetable") {
                            let atk = b2.units[unit].s().atk;
                            b2.deal_damage(Some(unit), e, DmgOpts { amount: atk * aoe, typ: "arts".into(), is_skill: true, is_splash: e != target, tags: vec!["skill".into()], ..Default::default() });
                        }
                    }
                }), Owner::Unit(unit), false);
            })),
            ..Default::default()
        }),
        ..Default::default()
    };
    // S3 问雪 (the default spec): skill range, ATK +, arts, extra targets, no ranged cut (dmgMul () => 1), ASPD + per attack
    let extra = crate::sim::content::kits::text_count(&b.units[u].def.op().skill.as_ref().map(|s| s.description.clone()).unwrap_or_default(), "额外攻击", "个目标", 0.0);
    let s3_grid = b.units[u].def.op().skill.as_ref().and_then(|s| s.range_grid.clone()).filter(|g| !g.is_empty());
    let stack: Rc<Cell<f64>> = Rc::new(Cell::new(0.0));
    let (st1, st2, st3) = (stack.clone(), stack.clone(), stack);
    let (max_stack, s3_as) = (num5(bb.get("max_stack_cnt"), 0.0).floor(), num5(bb.get("attack_speed"), 0.0));
    let s3 = SkillSpec {
        kind: Some("duration".into()),
        mods: Some(vec![("atkPct".into(), num5(bb.get("atk"), 0.0))]),
        targeting: Some(Targeting { max_targets: Some(1.0 + extra), range_grid: s3_grid, ..Default::default() }),
        attack: Some(ProfileOv { dmg_type: Some("arts".into()), dmg_mul_fn: Some(Rc::new(|_: &mut Battle, _: UId, _: UId| 1.0)), ..Default::default() }),
        on_start: Some(Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| { st1.set(0.0); })),
        on_attack: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            if st2.get() >= max_stack { return; }
            st2.set(st2.get() + 1.0);
            let mut bs = BuffSpec::new("qiubai:snow"); bs.mods = Some(vec![("aspd".into(), s3_as * st2.get())]);
            bt.add_buff(c.unit, bs);
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| { bt.remove_buff_key(c.unit, "qiubai:snow"); st3.set(0.0); })),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, Some(s3), vec![("skchr_qiubai_1", s1)]);
    let (prob, t1dur) = (num5(t1.get("prob"), 0.0), num5(t1.get("duration"), 0.0));
    let talents: Vec<crate::sim::content::InstallFn> = if crowd_cnt > 0.0 && crowd_as != 0.0 && !crowd_as.is_nan() {
        vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            aura6(bt, unit, 0.25, Rc::new(move |b2: &mut Battle| {
                if enemies_in_range_any(b2, unit).len() as f64 >= crowd_cnt {
                    let mut bs = timed("qiubai:crowd", 0.4, vec![("aspd".into(), crowd_as)]); bs.refresh = Some(Refresh::Replace); b2.add_buff(unit, bs);
                }
            }));
        })]
    } else { vec![] };
    Kit {
        skill,
        talents,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            let hit_once: Rc<RefCell<HashMap<UId, u64>>> = Rc::new(RefCell::new(HashMap::new()));
            bt.on("damageCalculate", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let target = match c.target { Some(t) => t, None => return };
                if c.source != Some(unit) || !b2.has_hp(target) || b2.units[target].side != Side::Enemy { return; }
                if gap_scale > 0.0 {
                    let finish: BuffFn = Rc::new(move |b3: &mut Battle, _x: UId, _bf: &BuffRef, _dt: f64| {
                        if !b3.has_hp(target) { return; }
                        let slug = b3.units[target].find_buff("sluggish").is_some() || b3.units[target].find_buff("sluggish[inf]").is_some();
                        let bind = b3.units[target].find_buff("bind").is_some() || b3.units[target].s().flags.has("bind");
                        if !slug && !bind { return; }
                        let atk = b3.units[unit].s().atk;
                        b3.deal_damage_req(Some(unit), Some(unit), target, DmgOpts { amount: atk * gap_scale * if slug && bind { both_mul } else { 1.0 }, typ: "arts".into(),
                            attack_type: Some("ADDITION".into()), apply_way: Some("NONE".into()), calculation: Some("precomputed".into()), tags: vec!["talent".into(), "qiubai:gap".into()], ..Default::default() }, None);
                    });
                    let mut bs = BuffSpec::new(gap_key); bs.source = Some(unit); bs.refresh = Some(Refresh::Replace); bs.on_remove = Some(finish);
                    let pending = b2.add_buff(target, bs);
                    b2.after(0.1, Rc::new(move |b3: &mut Battle, _s: &SchedRef| {
                        if let (Some(cur), Some(p)) = (b3.units[target].find_buff(gap_key), pending.as_ref()) { if Rc::ptr_eq(&cur, p) { b3.remove_buff(target, p); } }
                    }), Owner::Unit(unit), false);
                }
                let seq = b2.units[unit].deploy_seq;
                if first_bind > 0.0 && hit_once.borrow().get(&target) != Some(&seq) {
                    hit_once.borrow_mut().insert(target, seq);
                    b2.apply_status(target, "bind", StatusOpts { duration: Some(first_bind), source: Some(unit), ..Default::default() });
                } else if prob > 0.0 && b2.rng.next() < prob {
                    b2.apply_status(target, "bind", StatusOpts { duration: Some(t1dur), source: Some(unit), ..Default::default() });
                }
            }), 0.0, Owner::Unit(unit), false);
            crate::sim::content::kits::install_lord_arts_addition(bt, unit, mod_arts);
        })),
        ..Default::default()
    }
}

// ---------------------------------------------------------------------------------------------------------------
/// tier6 moduleBb(chess): the hidden (index −1) talent parts, first occurrence wins
fn module_bb6(chess: &Value) -> Value {
    let mut o = serde_json::Map::new();
    if let Some(a) = chess.get("talents").and_then(|x| x.as_array()) {
        for t in a {
            if !t.is_object() || t.get("index").and_then(|x| x.as_i64()) != Some(-1) { continue; }
            if let Some(bb) = t.get("bb").and_then(|x| x.as_object()) { for (k, v) in bb { if !o.contains_key(k) { o.insert(k.clone(), v.clone()); } } }
        }
    }
    Value::Object(o)
}
/// tier6 opsOf(battle, ownerId): battle.allies(ownerId) operators
fn ops_of(b: &Battle, owner: &Option<String>) -> Vec<UId> {
    b.ally_units.iter().copied().filter(|&a| { let x = &b.units[a]; x.alive && x.deployed && x.kind != Kind::Device && (owner.is_none() || &x.owner_id == owner) && x.kind == Kind::Op }).collect()
}
/// tier1 holdProtect(battle, target, value, duration, source): the shared 庇护 (strongest holds)
fn hold_protect(b: &mut Battle, target: UId, value: f64, duration: f64, source: UId) {
    if value > 0.0 { b.apply_strongest(target, "protect", duration, value, Rc::new(|v: Option<f64>| { let v = v.unwrap_or(0.0); Some(vec![("physTakenMul".into(), 1.0 - v), ("artsTakenMul".into(), 1.0 - v)]) }), Some(source)); }
}
/// 余's fire wall: (axis is x, value, identity)
#[derive(Clone, Copy)]
struct Wall { x_axis: bool, v: f64, id: u64 }

/// 6_03 余: S3 灶里乾坤 (fire wall: burn rider on crossing arts damage, enemy bullet clearing; 闲云隐市 for all), 礼尚往来,
/// 闲云隐市, module element ×. S1 / S2 are todo.
pub fn yu(b: &mut Battle, u: UId) -> Kit {
    let bb = sel_bb(b, u);
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected6(b, u, &chess);
    if sid.as_deref() == Some("skchr_yu_1") || sid.as_deref() == Some("skchr_yu_2") { todo!("yu skill {:?}", sid); }
    let (t0, t1, md, tb) = (tbb(b, u, 0), tbb(b, u, 1), module_bb6(&chess), def_tb(b, u));
    let is_def = on_default_skill(&chess);
    let (wall_prob, wall_burn) = if is_def { (num5(bb.get("prob"), 0.0), num5(bb.get("ep_damage_ratio"), 0.0)) } else { (0.0, 0.0) };
    let wall: Rc<Cell<Option<Wall>>> = Rc::new(Cell::new(None));
    let wall_seq: Rc<Cell<u64>> = Rc::new(Cell::new(0));
    let (w1, w2) = (wall.clone(), wall.clone());
    let sk = SkillSpec {
        kind: Some("duration".into()),
        mods: Some(vec![("hpPct".into(), num5(bb.get("max_hp"), 0.0)), ("atkPct".into(), num5(bb.get("atk"), 0.0)), ("defPct".into(), num5(bb.get("def"), 0.0))]),
        ally_targets: Some(false),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let (fr, fc) = bt.units[unit].dir.vec();
            let vertical = fr == 0;
            let x = bt.units[unit].tile_c as f64 + 0.5 * fc as f64;
            let y = bt.units[unit].tile_r as f64 + 0.5 * fr as f64;
            wall_seq.set(wall_seq.get() + 1);
            w1.set(Some(Wall { x_axis: vertical, v: if vertical { x } else { y }, id: wall_seq.get() }));
        })),
        on_end: Some(Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| { w2.set(None); })),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, Some(sk), vec![]);
    let s3_on = move |bt: &Battle, unit: UId| is_def && sk_active(bt, unit);
    let dr = num5(t0.get("damage_resistance"), 0.0);
    let (sc0, er0, iv0) = (bv(&t0, "atk_scale", 0.0), bv(&t0, "ep_damage_ratio", 0.0), crate::jsmath::max(0.1, bv(&t0, "interval", 1.0)));
    let (cnt1, hr1, er1, iv1) = (num5(t1.get("cnt"), 4.0), num5(t1.get("hp_recovery_per_sec_by_max_hp_ratio"), 0.0), num5(t1.get("ep_heal_ratio"), 0.0), crate::jsmath::max(0.1, num5(t1.get("interval"), 1.0)));
    let (ep_scale, mcnt, ds) = (num5(tb.get("ep_damage_scale"), 1.0), num5(md.get("cnt"), f64::INFINITY), num5(md.get("damage_scale"), 1.0));
    let (w3, w4) = (wall.clone(), wall);
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 礼尚往来
                aura6(bt, unit, 0.1, Rc::new(move |b2: &mut Battle| { if dr > 0.0 && !b2.units[unit].blocking.is_empty() { hold_protect(b2, unit, dr, 0.2, unit); } }));
                aura6(bt, unit, iv0, Rc::new(move |b2: &mut Battle| {
                    for e in b2.units[unit].blocking.clone() {
                        if !b2.units[e].alive { continue; }
                        if er0 > 0.0 { let atk = b2.units[unit].s().atk; element_dmg(b2, unit, e, "burn", atk * er0, &["talent"]); }
                        if sc0 > 0.0 && b2.units[e].alive {
                            let atk = b2.units[unit].s().atk;
                            b2.deal_damage_req(Some(unit), Some(unit), e, DmgOpts { amount: atk * sc0, typ: "arts".into(), attack_type: Some("BUFF".into()), apply_way: Some("MELEE".into()),
                                calculation: Some("precomputed".into()), tags: vec!["talent".into(), "dot".into()], ..Default::default() }, None);
                        }
                    }
                }));
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 闲云隐市
                aura6(bt, unit, iv1, Rc::new(move |b2: &mut Battle| {
                    let owner = b2.units[unit].owner_id.clone();
                    let ops = ops_of(b2, &owner);
                    if (ops.len() as f64) < cnt1 { return; }
                    let list = if s3_on(b2, unit) { ops } else { vec![unit] };
                    for a in list {
                        if hr1 > 0.0 { let mh = b2.units[a].s().max_hp; b2.heal(unit, a, mh * hr1 * iv1, HealOpts { self_: true, silent: true, ..Default::default() }); }
                        if er1 > 0.0 { let mh = b2.units[a].s().max_hp; b2.heal_element(a, mh * er1 * iv1, None); }
                    }
                }));
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // S3 fire wall
                let w = w3.clone();
                bt.on("damageApplied", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let wl = match w.get() { Some(x) => x, None => return };
                    let d = match &c.info { Some(d) => d.clone(), None => return };
                    if !(wall_burn > 0.0) || !live(b2, unit) || d.borrow().typ != "arts" || !(c.amount > 0.0) { return; }
                    let (s, t) = match (c.source, c.target) { (Some(s), Some(t)) => (s, t), _ => return };
                    if s == unit || b2.units[s].side != Side::Ally || b2.units[t].side != Side::Enemy || !b2.units[t].alive { return; }
                    let crosses = if wl.x_axis { (b2.units[s].x - wl.v) * (b2.units[t].x - wl.v) < 0.0 } else { (b2.units[s].y - wl.v) * (b2.units[t].y - wl.v) < 0.0 };
                    if !crosses { return; }
                    let atk = b2.units[unit].s().atk;
                    element_dmg(b2, unit, t, "burn", atk * wall_burn, &["skill", "firewall"]);
                }), 0.0, Owner::Unit(unit), false);
                let w = w4.clone();
                let touching: Rc<RefCell<HashMap<u64, u64>>> = Rc::new(RefCell::new(HashMap::new()));
                bt.on("projectileStep", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let wl = w.get();
                    let src_enemy = c.source.map(|s| b2.units[s].side == Side::Enemy).unwrap_or(false);
                    let removable = c.extra.get("removable").and_then(|x| x.as_bool()).unwrap_or(false);
                    let speed = c.extra.get("speed").and_then(|x| x.as_f64()).unwrap_or(0.0);
                    if c.cancel || !(wall_prob > 0.0) || wl.is_none() || !live(b2, unit) || !src_enemy || !removable || !(speed > 0.0) { return; }
                    let wl = wl.unwrap();
                    let pid = c.extra.get("pid").and_then(|x| x.as_u64()).unwrap_or(0);
                    let (px, py) = (c.extra.get("x").and_then(|x| x.as_f64()).unwrap_or(f64::NAN), c.extra.get("y").and_then(|x| x.as_f64()).unwrap_or(f64::NAN));
                    let r = &b2.rect;
                    let inside = if wl.x_axis { py >= r.r0 as f64 - 0.5 && py <= r.r1 as f64 + 0.5 } else { px >= r.c0 as f64 - 0.5 && px <= r.c1 as f64 + 0.5 };
                    let pv = if wl.x_axis { px } else { py };
                    if !inside || (pv - wl.v).abs() > 0.15 + 1e-9 { touching.borrow_mut().remove(&pid); return; }
                    if touching.borrow().get(&pid) == Some(&wl.id) { return; }
                    touching.borrow_mut().insert(pid, wl.id);
                    if b2.rng.next() >= wall_prob { return; }
                    c.cancel = true;
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // module element ×; 闲云隐市 arts × vs burning targets
                if ep_scale > 1.0 {
                    bt.on("elementHit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                        let d = match &c.info { Some(d) => d.clone(), None => return };
                        if d.borrow().typ != "element" || c.target.is_none() { return; }
                        let f = if c.source == Some(unit) && live(b2, unit) && !b2.units[unit].blocking.is_empty() { ep_scale } else { 1.0 };
                        if f.is_finite() && f > 0.0 && f != 1.0 { d.borrow_mut().mul *= f; }
                    }), 0.0, Owner::Unit(unit), false);
                }
                if ds > 1.0 {
                    bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                        let s = match c.source { Some(s) => s, None => return };
                        let d = match &c.info { Some(d) => d.clone(), None => return };
                        let t = match c.target { Some(t) => t, None => return };
                        if d.borrow().typ != "arts" || b2.units[t].side != Side::Enemy || b2.units[t].find_buff("burnBurst").is_none() { return; }
                        if s != unit && !(b2.units[s].kind == Kind::Op && b2.units[s].owner_id == b2.units[unit].owner_id && live(b2, unit) && s3_on(b2, unit)) { return; }
                        let owner = b2.units[unit].owner_id.clone();
                        if ops_of(b2, &owner).len() as f64 >= mcnt { d.borrow_mut().mul *= ds; }
                    }), 0.0, Owner::Unit(unit), false);
                }
            }),
        ],
        ..Default::default()
    }
}
// ---------------------------------------------------------------------------------------------------------------
/// tier6 ABNORMAL (异常状态)
const ABNORMAL: [&str; 14] = ["stun", "freeze", "cold", "sleep", "silence", "fear", "attract", "tremble", "bind", "levitate", "disarm", "palsy", "sluggish", "slow"];
fn has_abnormal(b: &Battle, u: UId) -> bool { b.units[u].buffs.iter().any(|x| x.borrow().status.as_deref().map(|s| ABNORMAL.contains(&s)).unwrap_or(false)) }
/// tier6 cleanseAbnormal(battle, u): removeStatus (removeBuff by key) for every abnormal status buff of a snapshot
fn cleanse_abnormal(b: &mut Battle, u: UId) {
    let snap: Vec<Option<String>> = b.units[u].buffs.iter().map(|x| x.borrow().status.clone()).collect();
    for s in snap.into_iter().flatten() { if ABNORMAL.contains(&s.as_str()) { b.remove_buff_key(u, &s); } }
}
/// tier6 bv(bb, key, d): the exact key, else the first key ending with `.key` / `]key`
fn bv(bb: &Value, key: &str, d: f64) -> f64 {
    if let Some(v) = bb.get(key).and_then(|x| x.as_f64()).filter(|x| x.is_finite()) { return v; }
    if let Some(m) = bb.as_object() {
        for (k, v) in m { if k.ends_with(&format!(".{}", key)) || k.ends_with(&format!("]{}", key)) { if let Some(x) = v.as_f64().filter(|x| x.is_finite()) { return x; } } }
    }
    d
}
/// Battle.forceAttack(u, targets)
fn force_attack(b: &mut Battle, u: UId, targets: Vec<UId>) -> bool {
    if !b.units[u].alive || b.units[u].profile.is_none() { return false; }
    let prof = crate::sim::ai::effective_profile(b, u);
    if targets.is_empty() { return false; }
    let n0 = b.units[u].ustats.attacks;
    crate::sim::ai::perform_attack(b, u, &prof, targets, false);
    b.units[u].ustats.attacks > n0
}

/// 6_14 流明: S3 灯火不灭 (ammo: abnormal allies first, bullets only on them, cleanse), 凡人之愿 抵抗, 应急处理, module
pub fn lumen(b: &mut Battle, u: UId) -> Kit {
    let bb = sel_bb(b, u);
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected6(b, u, &chess);
    if sid.as_deref() == Some("skchr_lumen_1") || sid.as_deref() == Some("skchr_lumen_2") { todo!("lumen skill {:?}", sid); }
    let (t0, t1, tb) = (tbb(b, u, 0), tbb(b, u, 1), def_tb(b, u));
    let is_def = on_default_skill(&chess);
    let hs = num5(bb.get("heal_scale"), 1.0);
    // abnormalAllies(battle, unit)
    let abnormal_allies = |bt: &mut Battle, unit: UId| -> Vec<UId> {
        let mut l: Vec<UId> = allies_in_grid(bt, unit).into_iter().filter(|&a| has_abnormal(bt, a)).collect();
        let keyed: Vec<(UId, f64, f64)> = l.iter().map(|&a| (a, bt.units[a].hp_ratio(), bt.units[a].deploy_seq as f64)).collect();
        l.sort_by(|x, y| { let (a, b2) = (keyed.iter().find(|k| k.0 == *x).unwrap(), keyed.iter().find(|k| k.0 == *y).unwrap()); crate::sim::queries::js_chain(&[a.1 - b2.1, a.2 - b2.2]) });
        l
    };
    let abn: Rc<Cell<bool>> = Rc::new(Cell::new(false));
    let (ab1, ab2, ab3, ab4) = (abn.clone(), abn.clone(), abn.clone(), abn);
    let sk = SkillSpec {
        kind: Some("ammo".into()), heal: Some(true),
        ammo: crate::jsmath::max(1.0, num5(bb.get("attack@trigger_time"), 4.0).floor()),
        mods: Some(vec![("atkPct".into(), num5(bb.get("atk"), 0.0)), ("aspd".into(), num5(bb.get("attack_speed"), 0.0))]),
        attack: Some(ProfileOv { heal_scale: Some(1.0), ..Default::default() }),
        on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| { if ab1.get() { if let Some(t) = c.target { cleanse_abnormal(bt, t); } } })),
        on_attack: Some(Rc::new(move |_bt: &mut Battle, c: &mut SkillCtx| { if !ab2.get() { c.no_ammo = true; } ab2.set(false); })),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, Some(sk), vec![]);
    let base = bv(&t0, "status_resistance[limit]", 0.0);
    let special = num5(t0.get("lumen_t_1[special].status_resistance[limit]"), base);
    let (res, thr) = (-num5(t0.get("one_minus_status_resistance"), -0.5), num5(t0.get("hp_ratio"), 0.75));
    let (sc, cd) = (num5(t1.get("heal_scale"), 0.0), num5(t1.get("duration"), 12.0));
    let (taunt, mres) = (num5(tb.get("taunt_level"), 0.0), -num5(tb.get("one_minus_status_resistance"), 0.0));
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // S3 targeting / bullet bookkeeping
                if !is_def { return; }
                let ab = ab3.clone();
                bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.attacker != Some(unit) || !sk_active(b2, unit) { return; }
                    let l = abnormal_allies(b2, unit);
                    ab.set(!l.is_empty());
                    if !l.is_empty() { c.targets = vec![l[0]]; }
                    if c.extra.get("profileIsBase").and_then(|x| x.as_bool()) == Some(false) { c.extra.insert("healScale".into(), json!(if !l.is_empty() { hs } else { 1.0 })); }
                }), 0.0, Owner::Unit(unit), false);
                bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                    if !sk_active(b2, unit) || !b2.units[unit].can_act() || b2.units[unit].atk_cd > 0.0 || b2.units[unit].s().flags.has("disarm") { return; }
                    let keys = b2.units[unit].range_keys.clone();
                    if !b2.injured_allies_in_keys(&keys, unit, false).is_empty() { return; }
                    let l = abnormal_allies(b2, unit);
                    if l.is_empty() { return; }
                    force_attack(b2, unit, vec![l[0]]);
                    let iv = b2.units[unit].s().interval;
                    b2.units[unit].atk_cd = iv;
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 凡人之愿
                bt.on("heal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let t = match c.target { Some(t) => t, None => return };
                    if c.source != Some(unit) || crate::jsv::truthy(c.extra.get("regen")) || !(res > 0.0) || !(base > 0.0) { return; }
                    let mh = b2.units[t].s().max_hp;
                    let after = crate::jsmath::min(mh, b2.units[t].hp + c.amount);
                    b2.apply_status(t, "resist", StatusOpts { duration: Some(if after / mh > thr { special } else { base }), value: Some(crate::jsmath::min(1.0, res)), source: Some(unit), ..Default::default() });
                }), -10.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 应急处理
                let ready = Rc::new(Cell::new(f64::NEG_INFINITY));
                bt.on("statusApplied", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let t = match c.target { Some(t) => t, None => return };
                    let st = c.status.clone().unwrap_or_default();
                    if !live(b2, unit) || b2.units[t].side != Side::Ally || !ABNORMAL.contains(&st.as_str()) || b2.time < ready.get() || !(sc > 0.0) { return; }
                    if !b2.units[unit].range_keys.contains(&(b2.units[t].tile_r * COLS + b2.units[t].tile_c)) { return; }
                    ready.set(b2.time + cd);
                    let atk = b2.units[unit].s().atk;
                    b2.heal(unit, t, atk * sc, HealOpts::default());
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // module: taunt −1 and 抵抗
                if taunt != 0.0 && !taunt.is_nan() { let mut bs = BuffSpec::new("lumen:scope"); bs.mods = Some(vec![("taunt".into(), taunt)]); bs.persist = true; bs.allow_dead = true; bt.add_buff(unit, bs); }
                if mres > 0.0 {
                    let mut bs = BuffSpec::new("lumen:scopeResist"); bs.status = Some("resist".into()); bs.visible = true; bs.persist = true; bs.allow_dead = true;
                    bs.data.insert("value".into(), json!(crate::jsmath::min(1.0, mres)));
                    bt.add_buff(unit, bs);
                }
            }),
        ],
        ..Default::default()
    }
}
// ---------------------------------------------------------------------------------------------------------------
const N4: [(f64, f64); 5] = [(0.0, 0.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)];
type LastOps = Rc<RefCell<HashMap<Option<String>, UId>>>;
/// nearl2 ensureDeployTracker(battle): the last op deployed per owner (a priority −100 deploy hook, once per battle)
fn ensure_deploy_tracker(b: &mut Battle) -> LastOps {
    if let Some(m) = b.ext.get("nearl2:lastOp").cloned().and_then(|x| x.downcast::<RefCell<HashMap<Option<String>, UId>>>().ok()) { return m; }
    let m: LastOps = Rc::new(RefCell::new(HashMap::new()));
    b.ext.insert("nearl2:lastOp", m.clone());
    let m2 = m.clone();
    b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        if let Some(u) = c.unit { if bt.units[u].kind == Kind::Op { m2.borrow_mut().insert(bt.units[u].owner_id.clone(), u); } }
    }), -100.0, Owner::None, false);
    m
}
/// tier6 freeTiles(battle, unit, grid) (melee ground tiles)
fn free_tiles(b: &Battle, unit: UId, grid: &[(f64, f64)]) -> Vec<(i32, i32)> {
    let (tr, tc) = (b.units[unit].tile_r, b.units[unit].tile_c);
    let own = tr * COLS + tc;
    let mut out = vec![];
    for k in crate::sim::queries::absolute_range_keys(grid, tr, tc, b.units[unit].dir, 0.0) {
        if k == own { continue; }
        let (r, c) = (k / COLS, k % COLS);
        if !b.grid.in_rect(r, c) || b.is_reserved_tile(r, c) { continue; }
        if !b.grid.can_stand(r, c, false) { continue; }
        if !b.grid.ground_passable(r, c, true) { continue; }
        out.push((r, c));
    }
    out
}
/// tier6 bestTile(battle, tiles): the tile closest to any living enemy (the first without enemies)
fn best_tile(b: &Battle, tiles: &[(i32, i32)]) -> Option<(i32, i32)> {
    if tiles.is_empty() { return None; }
    let en: Vec<UId> = b.enemies.iter().copied().filter(|&e| b.units[e].alive && !b.units[e].hidden).collect();
    if en.is_empty() { return Some(tiles[0]); }
    let (mut best, mut bd) = (tiles[0], f64::INFINITY);
    for &t in tiles {
        let mut d = f64::INFINITY;
        for &e in &en { d = crate::jsmath::min(d, crate::detmath::hypot(b.units[e].x - t.1 as f64, b.units[e].y - t.0 as f64)); }
        if d < bd - 1e-9 { bd = d; best = t; }
    }
    Some(best)
}

/// 6_17 耀骑士临光: S3 耀阳颔首 (“耀阳” summon, true damage on units blocked by her / it), 不畏苦暗, 破晓, module
pub fn nearl2(b: &mut Battle, u: UId) -> Kit {
    let bb = sel_bb(b, u);
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let sid = selected6(b, u, &chess);
    if sid.as_deref() == Some("skchr_nearl2_1") || sid.as_deref() == Some("skchr_nearl2_2") { todo!("nearl2 skill {:?}", sid); }
    let (t0, t1, tb) = (tbb(b, u, 0), tbb(b, u, 1), def_tb(b, u));
    let t0_grid: Vec<(f64, f64)> = d.talents.first().and_then(|t| t.range_grid.clone()).filter(|g| !g.is_empty()).unwrap_or_else(|| N4.to_vec());
    let skill_grid = d.skill.as_ref().and_then(|s| s.range_grid.clone()).filter(|g| !g.is_empty());
    let tok_id: String = chess.get("tokens").and_then(|x| x.as_array()).and_then(|a| a.iter().map(|t| match t { Value::String(s) => s.clone(), o => o.to_string() }).find(|s| s.contains("nearl2_sword")))
        .unwrap_or_else(|| "token_10019_nearl2_sword".into());
    // sunBurst(battle, unit, r, c, scale, stun)
    let sun_burst = |bt: &mut Battle, unit: UId, r: i32, c: i32, scale: f64, stun: f64| {
        let keys = crate::sim::queries::absolute_range_keys(&N4, r, c, crate::game::Dir::Right, 0.0);
        let mut __li = 0usize; while __li < bt.enemies.len() { let e = bt.enemies[__li]; __li += 1;
            if !bt.units[e].alive || bt.units[e].hidden || !body_in_range(bt, e, &keys) { continue; }
            let atk = bt.units[unit].s().atk;
            bt.deal_damage(Some(unit), e, DmgOpts { amount: atk * scale, typ: "true".into(), is_skill: true, tags: vec!["skill".into()], ..Default::default() });
            if stun > 0.0 && bt.units[e].alive { bt.apply_status(e, "stun", StatusOpts { duration: Some(stun), source: Some(unit), ..Default::default() }); }
        }
    };
    let is_def = on_default_skill(&chess);
    let sun: Rc<Cell<Option<UId>>> = Rc::new(Cell::new(None));
    let (sun1, sun2, sun3) = (sun.clone(), sun.clone(), sun);
    let (v1, v2) = (num5(bb.get("value"), 0.0), num5(bb.get("value2"), 0.0));
    let tok = tok_id.clone();
    let sk = SkillSpec {
        kind: Some("duration".into()),
        mods: Some(vec![("atkPct".into(), num5(bb.get("atk"), 0.0)), ("defPct".into(), num5(bb.get("def"), 0.0))]),
        targeting: skill_grid.map(|g| Targeting { range_grid: Some(g), ..Default::default() }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let tiles = free_tiles(bt, unit, &N4);
            let tile = best_tile(bt, &tiles);
            let left = bt.units[unit].skill.as_ref().map(|s| s.time_left).unwrap_or(0.0);
            let sword = match tile { Some((r, cc)) => bt.spawn_token_with(unit, &tok, r, cc, crate::sim::summons::SpawnOpts { duration: Some(left), ..Default::default() }), None => None };
            sun1.set(sword);
            let from_tokens = sword.map(|s| bt.units[s].kit.as_ref().map(|k| k.from_tokens).unwrap_or(false)).unwrap_or(false);
            if sword.is_none() || !from_tokens {
                let (r, cc) = match sword { Some(s) => (bt.units[s].tile_r, bt.units[s].tile_c), None => (bt.units[unit].tile_r, bt.units[unit].tile_c) };
                sun_burst(bt, unit, r, cc, v1, v2);
            }
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, _c: &mut SkillCtx| {
            let s = sun2.get();
            sun2.set(None);
            if let Some(s) = s { if bt.units[s].alive { bt.retreat(s, "expired", true, false); } }
        })),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, Some(sk), vec![]);
    let (stand_val, stand_as, stand_hp) = (num5(tb.get("value"), 0.0), num5(tb.get("attack_speed"), 0.0), num5(tb.get("hp_ratio"), 1.0));
    let blocked_scale = num5(tb.get("atk_scale"), 1.0);
    let (sc, stun) = (num5(t0.get("atk_scale"), 0.0), num5(t0.get("stun"), 0.0));
    let pen = num5(t1.get("def_penetrate"), 0.0);
    let dawn_times: Rc<Cell<Option<f64>>> = Rc::new(Cell::new(None));
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if stand_val > 0.0 {
                let stood = Rc::new(Cell::new(false));
                let s2 = stood.clone();
                bt.on("deploy", Rc::new(move |_b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { s2.set(false); } }), 0.0, Owner::Unit(unit), false);
                bt.on("fatal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.unit != Some(unit) || crate::jsv::truthy(c.extra.get("prevented")) || stood.get() { return; }
                    c.extra.insert("prevented".into(), json!(true));
                    stood.set(true);
                    let mut bs = BuffSpec::new("nearl2:stand"); bs.mods = Some(vec![("hpMul".into(), crate::jsmath::max(0.05, 1.0 - stand_val)), ("aspd".into(), stand_as)]); bs.visible = true;
                    b2.add_buff(unit, bs);
                    let mh = b2.units[unit].s().max_hp;
                    b2.units[unit].hp = crate::jsmath::max(1.0, mh * stand_hp);
                    let mut c2 = Ctx { unit: Some(unit), ..Default::default() };
                    b2.emit("nearl2:knockdown", &mut c2);
                }), -60.0, Owner::Unit(unit), false);
            }
        })),
        trait_: if blocked_scale > 1.0 { Some(ProfileOv { dmg_mul_fn: Some(Rc::new(move |bt: &mut Battle, _u: UId, t: UId| if bt.units[t].blocked_by.is_some() { blocked_scale } else { 1.0 })), ..Default::default() }) } else { None },
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // S3: true damage on units blocked by her / “耀阳”
                if !is_def { return; }
                let sun = sun3.clone();
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) || !sk_active(b2, unit) { return; }
                    let d = match &c.info { Some(d) => d.clone(), None => return };
                    if !d.borrow().is_attack { return; }
                    let t = c.target.unwrap();
                    if let Some(bl) = b2.units[t].blocked_by { if bl == unit || Some(bl) == sun.get() { d.borrow_mut().typ = "true".into(); } }
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 不畏苦暗
                let last = ensure_deploy_tracker(bt);
                let grid = t0_grid.clone();
                let dawn: Rc<dyn Fn(&mut Battle, f64)> = Rc::new(move |b2: &mut Battle, times: f64| {
                    let foes = b2.units_in_grid(unit, &grid, Side::Enemy);
                    for e in foes {
                        let mut i = 0.0;
                        while i < times && b2.units[e].alive {
                            let atk = b2.units[unit].s().atk;
                            b2.deal_damage(Some(unit), e, DmgOpts { amount: atk * sc, typ: "true".into(), tags: vec!["talent".into()], ..Default::default() });
                            i += 1.0;
                        }
                        if stun > 0.0 && b2.units[e].alive { b2.apply_status(e, "stun", StatusOpts { duration: Some(stun), source: Some(unit), ..Default::default() }); }
                    }
                });
                let (d1, d2) = (dawn.clone(), dawn);
                let (dt1, dt2) = (dawn_times.clone(), dawn_times.clone());
                bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.unit != Some(unit) || !(sc > 0.0) { return; }
                    let owner = b2.units[unit].owner_id.clone();
                    let prev = last.borrow().get(&owner).copied();
                    let times = match prev { Some(p) if p != unit && b2.units[p].def.op().bonds.iter().any(|x| x == "kazimierzShip") => 2.0, _ => 1.0 };
                    dt1.set(Some(times));
                    d1(b2, times);
                }), 0.0, Owner::Unit(unit), false);
                bt.on("nearl2:knockdown", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) && sc > 0.0 { d2(b2, dt2.get().unwrap_or(1.0)); } }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 破晓
                if pen != 0.0 && !pen.is_nan() { let mut bs = BuffSpec::new("nearl2:dawn"); bs.mods = Some(vec![("defIgnorePct".into(), pen)]); bs.persist = true; bs.allow_dead = true; bt.add_buff(unit, bs); }
            }),
        ],
        ..Default::default()
    }
}
