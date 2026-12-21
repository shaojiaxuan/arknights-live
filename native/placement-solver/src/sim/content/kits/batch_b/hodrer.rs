//! op-hodrer.js — 赫德雷 (char_4088_hodrer): S3 死境硝烟 (bot loadout); talents 及锋而试 (+ the hit riders) / 余火之氅;
//! modules CRU-X (heal taken, stage-3 物理伤害) / CRU-Y (vs blocked, first-hit stun).
use super::{allies_in_grid_of, hold_protect, mods, skill_id, skill_on};
use crate::sim::attack::{make_damage_info, DmgOpts, HealOpts};
use crate::sim::content::kits::{bat_mod, module_bb, num, rec_bb, selected_skill_id, skill_rec, stat_buff, talent_bb, talent_grid, trait_bb, up};
use crate::sim::content::Kit;
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use std::cell::RefCell;
use std::rc::Rc;

const S2: &str = "skchr_hodrer_2";
const S3: &str = "skchr_hodrer_3";
const PROTECT_IV: f64 = 0.25;
const DMG_UP_KEY: &str = "talent:hodrer:dmgUp";
const S2_PASSIVE_KEY: &str = "skill:hodrer:s2passive";
const SMOKE_IV: f64 = 1.0;
const T1_PRIORITY: f64 = 10.0;

/// held(e): under a 晕眩 or 束缚 status
fn held(b: &Battle, e: UId) -> bool { b.units[e].buffs.iter().any(|x| { let x = x.borrow(); let k = x.status.as_deref().unwrap_or(&x.key); k == "stun" || k == "bind" }) }
fn smoke_key(b: &Battle, unit: UId) -> String { format!("skill:hodrer:smoke:{}", b.units[unit].id) }
fn self_heal(b: &mut Battle, unit: UId, ratio: f64) {
    if ratio > 0.0 { let mh = b.units[unit].s().max_hp; b.heal(unit, unit, mh * ratio, HealOpts { self_: true, ..Default::default() }); }
}
type Marks = Rc<RefCell<Option<Vec<UId>>>>;

/// mark(battle, unit, e): one S3 burn per enemy for the running cast
fn mark(b: &mut Battle, unit: UId, e: UId, marks: &Marks, dmg: f64) {
    { let m = marks.borrow(); match m.as_ref() { None => return, Some(l) => if l.contains(&e) { return; } } }
    if !b.units[e].alive || b.units[e].s().flags.has("invulnerable") { return; }
    marks.borrow_mut().as_mut().unwrap().push(e);
    let mut bs = BuffSpec::new(&smoke_key(b, unit)); bs.interval = SMOKE_IV; bs.source = Some(unit); bs.tags = vec!["skill".into()];
    bs.on_tick = Some(Rc::new(move |b2: &mut Battle, target: UId, _bf: &BuffRef, _dt: f64| {
        if dmg > 0.0 {
            // dealDamage(unit, target, periodicDamage(dmg)): 无来源 (source null), credit = him
            { let t = &b2.units[target]; if !t.alive || t.removed || t.hidden || !t.deployed { return; } }
            let d = make_damage_info(&DmgOpts { amount: dmg, typ: "true".into(), can_dodge: Some(false), sourceless: true, tags: vec!["dot".into(), "periodic".into()], ..Default::default() });
            b2.resolve_damage(None, Some(unit), target, Rc::new(RefCell::new(d)));
        }
    }));
    b.add_buff(e, bs);
}

pub fn hodrer(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S3) { todo!("hodrer skill {:?}", sid); }
    let (t0, t1) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let hidden = module_bb(&chess);
    let tb = trait_bb(&chess);
    let b2 = rec_bb(skill_rec(&chess, S2).as_ref());
    let b3 = rec_bb(skill_rec(&chess, S3).as_ref());
    let marks: Marks = Rc::new(RefCell::new(None));
    let smoke: Rc<RefCell<Option<SchedRef>>> = Rc::new(RefCell::new(None));
    let (lose, heal3, burn) = (num(b3.get("attack@value"), 0.0), num(b3.get("attack@hp_ratio"), 0.0), num(b3.get("attack@damage"), 0.0));
    let s3 = SkillSpec {
        kind: Some("duration".into()),
        mods: Some(mods(&[("hpPct", num(b3.get("max_hp"), 0.0)), ("atkPct", num(b3.get("atk"), 0.0))])),
        targeting: Some(Targeting { range_extend: num(b3.get("ability_range_forward_extend"), 0.0), ..Default::default() }),
        on_start: Some({ let (marks, smoke) = (marks.clone(), smoke.clone()); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let n0 = bt.units[unit].skill.as_ref().unwrap().activations;
            *marks.borrow_mut() = Some(vec![]);
            let h = bt.every(SMOKE_IV, Rc::new(move |b2: &mut Battle, sc: &SchedRef| {
                let ok = b2.units[unit].skill.as_ref().map(|s| s.active && s.activations == n0).unwrap_or(false);
                if !ok || !up(b2, unit) { sc.borrow_mut().cancelled = true; return; }
                b2.deal_hp_lose(unit, lose, Some(unit), vec!["hodrer:smoke".into()], false);
            }), Owner::Unit(unit), false);
            *smoke.borrow_mut() = Some(h);
        }) }),
        on_attack: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| self_heal(bt, c.unit, heal3))),
        on_end: Some({ let (marks, smoke) = (marks.clone(), smoke.clone()); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            if let Some(h) = smoke.borrow_mut().take() { h.borrow_mut().cancelled = true; }
            let list = marks.borrow_mut().take().unwrap_or_default();
            let key = smoke_key(bt, unit);
            for e in list { bt.remove_buff_key(e, &key); }
        }) }),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, None, vec![(S3, s3)]);
    let first_stun = num(hidden.get("stun"), 0.0);
    let (s2_stun, s3_prob, s3_stun) = (num(b2.get("attack@stun"), 0.0), num(b3.get("attack@buff_prob"), 0.0), num(b3.get("attack@stun"), 0.0));
    let (as1, as2) = (num(t0.get("atk_scale"), 1.0), num(t0.get("atk_scale_2"), 1.0));
    let (dr, ds) = (num(t1.get("damage_resistance"), 0.0), num(t1.get("damage_scale"), 1.0));
    let grid = talent_grid(&chess, 1).unwrap_or_else(|| vec![(0.0, -1.0), (0.0, 0.0)]);
    let heal_scale = num(tb.get("heal_scale"), 1.0);
    let vs = num(tb.get("damage_scale"), 1.0);
    let s2_atk = num(b2.get("atk"), 0.0);
    let marks2 = marks.clone();
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 及锋而试 (+ the riders that precede it)
                let once: Rc<RefCell<Vec<UId>>> = Default::default();
                { let once = once.clone(); bt.on("deploy", Rc::new(move |_b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { once.borrow_mut().clear(); } }), 0.0, Owner::Unit(unit), false); }
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let d = match &c.info { Some(d) => d.clone(), None => return };
                    if c.source != Some(unit) { return; }
                    { let dd = d.borrow(); if !dd.is_attack || dd.cancel { return; } }
                    let e = match c.target { Some(e) if b2.units[e].side == Side::Enemy => e, _ => return };
                    if skill_on(b2, unit, S2) { b2.apply_status(e, "stun", StatusOpts { duration: Some(s2_stun), source: Some(unit), ..Default::default() }); }
                    if skill_on(b2, unit, S3) && b2.units[e].alive && b2.rng.chance(s3_prob) {
                        b2.apply_status(e, "stun", StatusOpts { duration: Some(s3_stun), source: Some(unit), ..Default::default() });
                    }
                    if first_stun > 0.0 && b2.units[e].alive && b2.units[e].blocked_by == Some(unit) && !once.borrow().contains(&e) {
                        once.borrow_mut().push(e);
                        b2.apply_status(e, "stun", StatusOpts { duration: Some(first_stun), source: Some(unit), ..Default::default() });
                    }
                    let f = if held(b2, e) { as1 } else { as2 };
                    d.borrow_mut().amount *= f;
                }), T1_PRIORITY, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 余火之氅
                if !(dr > 0.0) && ds == 1.0 { return; }
                let grid = grid.clone();
                let give: Rc<dyn Fn(&mut Battle)> = Rc::new(move |b2: &mut Battle| {
                    if !up(b2, unit) { return; }
                    for a in allies_in_grid_of(b2, unit, Some(&grid)) {
                        hold_protect(b2, a, dr, PROTECT_IV + 0.1, Some(unit));
                        if ds != 1.0 { b2.apply_strongest(a, DMG_UP_KEY, PROTECT_IV + 0.1, ds, Rc::new(|v: Option<f64>| Some(vec![("physDealtMul".into(), v.unwrap_or(f64::NAN))])), Some(unit)); }
                    }
                });
                let g1 = give.clone(); bt.every(PROTECT_IV, Rc::new(move |b2: &mut Battle, _s: &SchedRef| g1(b2)), Owner::Unit(unit), false);
                let g2 = give.clone(); bt.on("battleStart", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| g2(b2)), 0.0, Owner::Unit(unit), false);
                let g3 = give; bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) && b2.started { g3(b2); } }), 0.0, Owner::Unit(unit), false);
            }),
        ],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            stat_buff(bt, unit, "trait:hodrer:heal", mods(&[("healingTakenMul", heal_scale)]));
            if vs != 1.0 {
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) { return; }
                    let t = match c.target { Some(t) => t, None => return };
                    if b2.units[t].side == Side::Enemy && b2.units[t].blocked_by == Some(unit) { if let Some(d) = &c.info { d.borrow_mut().mul *= vs; } }
                }), 0.0, Owner::Unit(unit), false);
            }
            let id = skill_id(bt, unit);
            if id.as_deref() == Some(S2) { stat_buff(bt, unit, S2_PASSIVE_KEY, mods(&[("atkPct", s2_atk)])); }
            if id.as_deref() == Some(S3) {
                let marks = marks2.clone();
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if marks.borrow().is_none() { return; }
                    if c.source == Some(unit) && c.target.map(|t| b2.units[t].side == Side::Enemy).unwrap_or(false) { mark(b2, unit, c.target.unwrap(), &marks, burn); }
                    else if c.target == Some(unit) && c.source.map(|s| b2.units[s].side == Side::Enemy).unwrap_or(false) { mark(b2, unit, c.source.unwrap(), &marks, burn); }
                }), 0.0, Owner::Unit(unit), false);
            }
        })),
        ..Default::default()
    }
}
