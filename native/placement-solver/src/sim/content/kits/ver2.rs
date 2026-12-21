//! 规程 / 第一期 operator kits: ver-kaitou.js (折光 S2), op-pallas.js (帕拉斯 S1 / S3 + talents), ver-pianst.js (车尔尼 S2),
//! ver-ethan.js (伊桑 S2). The other skills of each are todo.
use serde_json::Value;
use super::{enemies_in_grid, is_main_hit, module_bb, num, on_hit_by, pos_dur, rec_bb, selected_skill_id, skill_rec, stat_buff, talent_bb, toggle_buff, trait_bb, up, desc_of, allies_for};
use crate::sim::attack::{DmgOpts, HealOpts};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::queries::TargetRule;
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use std::rc::Rc;

fn any() -> TargetRule { TargetRule { can_hit_fly: true, ..Default::default() } }
/// attack.js hasHp(u)
fn has_hp(b: &Battle, u: UId) -> bool { b.has_hp(u) }
/// version.js extraTargets(desc)
fn extra_targets(desc: &str) -> f64 {
    let n = super::text_finite(desc, "额外攻击", "个目标", f64::NAN);
    if n.is_finite() { return n; }
    if desc.contains("额外攻击一个目标") { 1.0 } else { 0.0 }
}
const BURSTS: [&str; 6] = ["burnBurst", "neuralBurst", "necrosisBurst", "apoptosisBurst", "erosionBurst", "rampageBurst"];

// ---------------------------------------------------------------- 折光 kaitou (S2)
pub fn kaitou(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let warn = num(talent_bb(&chess, 0).get("atk"), 0.0);
    let scale = num(trait_bb(&chess).get("damage_scale"), 0.0);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_kaitou_2") { todo!("kaitou skill {:?}", sid); }
    let rec = skill_rec(&chess, "skchr_kaitou_2"); let sbb = rec_bb(rec.as_ref());
    let extra = extra_targets(&desc_of(rec.as_ref()));
    let s2 = SkillSpec { kind: Some("duration".into()), duration: pos_dur(rec.as_ref()), mods: Some(vec![("aspd".into(), num(sbb.get("attack_speed"), 0.0))]),
        targeting: if extra > 0.0 { Some(Targeting { max_targets: Some(1.0 + extra), ..Default::default() }) } else { None }, ..Default::default() };
    let skill = super::select_spec(b, u, Some(s2), vec![]);
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        if warn > 0.0 {
            toggle_buff(b, unit, "kaitou:warn", Rc::new(move |bt: &mut Battle, x: UId| {
                if !up(bt, x) { return false; }
                let keys = bt.units[x].range_keys.clone();
                bt.enemies_in_keys(&keys, Some(x), Some(any())).iter().any(|&e| bt.units[e].find_buff("apoptosisBurst").is_some())
            }), vec![("atkPct".into(), warn)]);
        }
        b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let t = match c.target { Some(t) => t, None => return };
            if c.source != Some(unit) || bt.units[t].side != Side::Enemy { return; }
            let d = match &c.info { Some(d) => d.clone(), None => return };
            { let dd = d.borrow(); if !dd.is_attack || (dd.typ != "arts" && dd.typ != "phys") { return; } }
            if scale > 1.0 && BURSTS.iter().any(|k| bt.units[t].find_buff(k).is_some()) { d.borrow_mut().mul *= scale; }
            if !bt.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) { return; }
            let ex = num(bt.units[unit].skill.as_ref().unwrap().bb.get("attack@extra_ep_damage_scale"), 0.0);
            if !(ex > 0.0) || bt.units[t].find_buff("apoptosisBurst").is_none() || !has_hp(bt, t) { return; }
            let atk = bt.units[unit].s().atk;
            bt.deal_damage(Some(unit), t, DmgOpts { amount: atk * ex, typ: "elemental".into(), element: Some("apoptosis".into()), is_skill: true, attack_type: Some("NORMAL".into()), tags: vec!["skill".into(), "kaitou:burst".into()], ..Default::default() });
        }), 0.0, Owner::Unit(unit), false);
        b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let t = match c.target { Some(t) => t, None => return };
            if c.source != Some(unit) || !bt.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) { return; }
            let d = match &c.info { Some(d) => d.clone(), None => return };
            { let dd = d.borrow(); if !dd.is_attack || (dd.typ != "arts" && dd.typ != "phys") { return; } }
            let ratio = num(bt.units[unit].skill.as_ref().unwrap().bb.get("attack@ep_damage_ratio"), 0.0);
            if !(ratio > 0.0) || !(c.amount > 0.0) || !has_hp(bt, t) { return; }
            bt.deal_damage(Some(unit), t, DmgOpts { amount: c.amount * ratio, typ: "element".into(), element: Some("apoptosis".into()), is_skill: true, attack_type: Some("NORMAL".into()), tags: vec!["skill".into(), "kaitou:apop".into()], ..Default::default() });
        }), 0.0, Owner::Unit(unit), false);
    });
    Kit { skill, install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 帕拉斯 pallas (S1, S3)
const PEAK_KEY: &str = "talent:pallas:peak";
type PeakFn = Rc<dyn Fn(&mut Battle, UId) -> f64>;
fn is_minos(b: &Battle, a: UId) -> bool { b.units[a].kind == Kind::Op && b.units[a].def.op().raw.get("nationId").or(b.units[a].def.op().v.get("nationId")).and_then(|x| x.as_str()) == Some("minos") }
fn ally_selectable(b: &mut Battle, a: UId, by: UId) -> bool { a == by || !b.units[a].s().flags.has("isolated") }
/// peakSources(battle): the 精力充沛 sources; the first registration installs the battle-wide tick (同类属性取最高)
fn peak_sources(b: &mut Battle) -> Rc<std::cell::RefCell<Vec<PeakFn>>> {
    type Set = std::cell::RefCell<Vec<PeakFn>>;
    if let Some(s) = b.ext.get("pallas:peaks").and_then(|x| x.clone().downcast::<Set>().ok()) { return s; }
    let set: Rc<Set> = Default::default();
    b.ext.insert("pallas:peaks", set.clone());
    let s2 = set.clone();
    b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
        for a in bt.ally_units.clone() {
            if !bt.units[a].alive || !bt.units[a].deployed || bt.units[a].kind == Kind::Device { continue; }
            let fs = s2.borrow().clone();
            let mut v: f64 = 0.0;
            for f in fs { v = crate::jsmath::max(v, f(bt, a)); }
            let cur = bt.units[a].find_buff(PEAK_KEY).map(|x| num(x.borrow().data.get("v"), 0.0)).unwrap_or(0.0);
            if cur == v { continue; }
            if v > 0.0 { let mut bs = BuffSpec::new(PEAK_KEY); bs.mods = Some(vec![("atkPct".into(), v)]); bs.data.insert("v".into(), v.into()); bs.tags = vec!["talent".into()]; bt.add_buff(a, bs); }
            else { bt.remove_buff_key(a, PEAK_KEY); }
        }
    }), 0.0, Owner::None, false);
    set
}
/// blessingHolder(battle, unit): the operator deployed on the low-ground tile in front of her (her aura may select it), else herself
fn blessing_holder(b: &mut Battle, unit: UId) -> UId {
    let (dr, dc) = b.units[unit].dir.vec();
    let (fr, fc) = (b.units[unit].tile_r + dr, b.units[unit].tile_c + dc);
    let a = if b.grid.in_rect(fr, fc) { b.unit_at(fr, fc) } else { None };
    if let Some(a) = a {
        let ok = { let x = &b.units[a]; a != unit && x.side == Side::Ally && x.kind == Kind::Op && x.deployed && x.ground };
        if ok && b.grid.is_low(fr, fc) && ally_selectable(b, a, unit) { return a; }
    }
    unit
}
pub fn pallas(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let (t0, t1) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let sid = selected_skill_id(b, u);
    if sid.as_deref() == Some("skchr_pallas_2") { todo!("pallas skill {:?}", sid); }
    let b1 = rec_bb(skill_rec(&chess, "skchr_pallas_1").as_ref());
    let s1 = SkillSpec { kind: Some("instant".into()), attack: Some(ProfileOv { atk_scale: Some(num(b1.get("atk_scale"), 1.0)), hits: Some(2.0), ..Default::default() }), ..Default::default() };
    // S3 英勇的祝福: ATK +, max targets; the holder (the low-ground operator in front, else herself) gets DEF / block here and
    // the 精力充沛 through the shared peak tick (blessingHolder / bless)
    let b3 = rec_bb(skill_rec(&chess, "skchr_pallas_3").as_ref());
    let (bless_def, bless_block) = (num(b3.get("attack@def"), 0.0), num(b3.get("attack@block_cnt"), 0.0));
    let (bless_hp, bless_atk) = (num(b3.get("attack@peak_performance.hp_ratio"), 0.8), num(b3.get("attack@peak_performance.atk"), 0.0));
    let holder: Rc<std::cell::Cell<Option<UId>>> = Rc::new(std::cell::Cell::new(None));
    let h0 = holder.clone();
    let bless: crate::sim::skills::SkillFn = Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
        let unit = c.unit;
        let on = bt.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) && up(bt, unit);
        let h = if on { Some(blessing_holder(bt, unit)) } else { None };
        if h0.get() == h { return; }
        let key = format!("skill:pallas:blessing#{}", bt.units[unit].id);
        if let Some(old) = h0.get() { bt.remove_buff_key(old, &key); }
        h0.set(h);
        if let Some(h) = h {
            let mut bs = BuffSpec::new(&key); bs.source = Some(unit); bs.mods = Some(vec![("defPct".into(), bless_def), ("blockCnt".into(), bless_block)]);
            bs.tags = vec!["skill".into()]; bs.visible = true;
            bt.add_buff(h, bs);
        }
    });
    let s3 = SkillSpec {
        kind: Some("duration".into()),
        mods: Some(vec![("atkPct".into(), num(b3.get("atk"), 0.0))]),
        targeting: Some(Targeting { max_targets: Some(crate::jsmath::max(1.0, num(b3.get("attack@max_target"), 3.0))), ..Default::default() }),
        on_start: Some(bless.clone()), on_tick: Some(bless.clone()), on_end: Some(bless),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, None, vec![("skchr_pallas_1", s1), ("skchr_pallas_3", s3)]);
    let (hp0, atk0) = (num(t0.get("peak_performance.hp_ratio"), 0.8), num(t0.get("peak_performance.atk"), 0.0));
    let birth = Rc::new(move |b: &mut Battle, unit: UId| {
        let set = peak_sources(b);
        let holder = holder.clone();
        set.borrow_mut().push(Rc::new(move |bt: &mut Battle, a: UId| {
            if !up(bt, unit) || !ally_selectable(bt, a, unit) { return 0.0; }
            let mut v = 0.0;
            if atk0 > 0.0 && is_minos(bt, a) && bt.units[a].hp_ratio() > hp0 { v = atk0; }
            if bless_atk > 0.0 && holder.get() == Some(a) && bt.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) && bt.units[a].hp_ratio() > bless_hp { v = crate::jsmath::max(v, bless_atk); }
            v
        }));
    });
    let (value, extra) = (num(t1.get("value"), 0.0), num(t1.get("pallas_e_t_2.value"), 0.0));
    let cheer = Rc::new(move |b: &mut Battle, unit: UId| {
        if !(value > 0.0) && !(extra > 0.0) { return; }
        b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let t = match c.target { Some(t) => t, None => return };
            if c.source != Some(unit) || bt.units[t].side != Side::Enemy || c.extra.get("type").and_then(|x| x.as_str()) == Some("element") || !up(bt, unit) { return; }
            if value > 0.0 {
                let g = vec![(0.0, 0.0), (0.0, 1.0)];
                let keys = { let x = &bt.units[unit]; crate::sim::queries::absolute_range_keys(&g, x.tile_r, x.tile_c, x.dir, 0.0) };
                let list: Vec<UId> = bt.ally_units.iter().copied().filter(|&a| { let x = &bt.units[a]; x.alive && x.deployed && !x.hidden && x.kind != Kind::Device && keys.contains(&(x.tile_r * COLS + x.tile_c)) }).collect();
                for a in list { if !ally_selectable(bt, a, unit) { continue; } bt.heal(unit, a, value, HealOpts { self_: a == unit, ignore_heal_free: true, ..Default::default() }); }
            }
            if extra > 0.0 { for a in allies_for(bt, unit) { if is_minos(bt, a) { bt.heal(unit, a, extra, HealOpts { self_: a == unit, ignore_heal_free: true, ..Default::default() }); } } }
        }), 0.0, Owner::Unit(unit), false);
    });
    Kit { skill, talents: vec![birth, cheer], ..Default::default() }
}

// ---------------------------------------------------------------- 车尔尼 pianst (S2)
pub fn pianst(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let echo = num(t0.get("atk_scale"), 0.0);
    let trait_scale = num(trait_bb(&chess).get("atk_scale"), 0.0);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_pianst_2") { todo!("pianst skill {:?}", sid); }
    let rec = skill_rec(&chess, "skchr_pianst_2"); let sbb = rec_bb(rec.as_ref());
    let sc = num(sbb.get("atk_scale"), 1.0);
    let s2 = SkillSpec { kind: Some("duration".into()), duration: pos_dur(rec.as_ref()),
        mods: Some(vec![("hpPct".into(), num(sbb.get("max_hp"), 0.0)), ("taunt".into(), num(sbb.get("taunt_level"), 0.0))]),
        attack: Some(ProfileOv { dmg_type: Some("arts".into()), ..Default::default() }),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let amount = bt.units[unit].s().atk * sc;
            let g3 = vec![(-1.0, -1.0), (-1.0, 0.0), (-1.0, 1.0), (0.0, -1.0), (0.0, 0.0), (0.0, 1.0), (1.0, -1.0), (1.0, 0.0), (1.0, 1.0)];
            for e in enemies_in_grid(bt, unit, Some(&g3), 0, None, true, false) {
                bt.deal_damage(Some(unit), e, DmgOpts { amount, typ: "arts".into(), is_skill: true, attack_type: Some("NORMAL".into()), tags: vec!["skill".into()], ..Default::default() });
            }
            bt.remove_buff_key(unit, "pianst:stack");
        })),
        ..Default::default() };
    let skill = super::select_spec(b, u, Some(s2), vec![]);
    let per = num(sbb.get("atk"), 0.0);
    let cap = crate::jsmath::max(1.0, num(sbb.get("max_stack_cnt"), 10.0).floor());
    let res = num(t0.get("magic_resistance"), 0.0);
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        stat_buff(b, unit, "pianst:echo", vec![("resFlat".into(), res)]);
        b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let d = match &c.info { Some(d) => d.clone(), None => return };
            if d.borrow().tags.iter().any(|t| t == "pianst:echo" || t == "pianst:trait") { return; }
            let src_enemy = c.source.map(|s| bt.units[s].side == Side::Enemy).unwrap_or(false);
            if c.target == Some(unit) && d.borrow().typ == "arts" && src_enemy && bt.units[c.source.unwrap()].alive && echo > 0.0 {
                let atk = bt.units[unit].s().atk;
                bt.deal_damage(Some(unit), c.source.unwrap(), DmgOpts { amount: atk * echo, typ: "arts".into(), is_skill: true, attack_type: Some("NORMAL".into()), tags: vec!["pianst:echo".into()], ..Default::default() });
            }
            if !(trait_scale > 0.0) { return; }
            if !bt.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) { return; }
            let mine = c.source == Some(unit) && d.borrow().is_attack;
            let taken = c.target == Some(unit) && src_enemy && d.borrow().typ != "element" && d.borrow().amount > 0.0;
            if !mine && !taken { return; }
            let other = if mine { c.target } else { c.source };
            let other = match other { Some(o) if bt.units[o].alive => o, _ => return };
            let atk = bt.units[unit].s().atk;
            bt.deal_damage(Some(unit), other, DmgOpts { amount: atk * trait_scale, typ: "arts".into(), is_skill: true, attack_type: Some("NORMAL".into()), tags: vec!["pianst:trait".into()], ..Default::default() });
        }), 0.0, Owner::Unit(unit), false);
        b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let on = bt.units[unit].skill.as_ref().map(|s| s.active && s.id == "skchr_pianst_2").unwrap_or(false);
            if c.target != Some(unit) || !on { return; }
            if !c.source.map(|s| bt.units[s].side == Side::Enemy).unwrap_or(false) || c.extra.get("type").and_then(|x| x.as_str()) == Some("element") || !(c.amount > 0.0) { return; }
            if !(per > 0.0) { return; }
            let mut bs = BuffSpec::new("pianst:stack"); bs.refresh = Some(Refresh::Stack); bs.max_stacks = Some(cap); bs.mods = Some(vec![("atkPct".into(), per)]);
            bt.add_buff(unit, bs);
        }), 0.0, Owner::Unit(unit), false);
    });
    Kit { skill, install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 伊桑 ethan (S2)
pub fn ethan(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_ethan_2") { todo!("ethan skill {:?}", sid); }
    let rec = skill_rec(&chess, "skchr_ethan_2"); let sbb = rec_bb(rec.as_ref());
    let s2 = SkillSpec { kind: Some("duration".into()), duration: rec.as_ref().and_then(|r| r.get("duration")).and_then(|x| x.as_f64()),
        mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0))]), ..Default::default() };
    let skill = super::select_spec(b, u, Some(s2), vec![]);
    let slow = num(module_bb(&chess).get("move_speed"), 0.0).abs();
    let (prob, bind) = (num(t0.get("prob"), 0.0), num(t0.get("frozen_duration"), 0.0));
    let ts = num(sbb.get("talent_scale"), 1.0);
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        // version.js installRangeSlow
        if slow > 0.0 {
            b.every(0.25, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
                if !up(bt, unit) { return; }
                let keys = bt.units[unit].range_keys.clone();
                for e in bt.enemies_in_keys(&keys, Some(unit), Some(any())) { bt.apply_status(e, "slow", StatusOpts { value: Some(slow), duration: Some(0.45), source: Some(unit), ..Default::default() }); }
            }), Owner::Unit(unit), true);
        }
        if prob > 0.0 && bind > 0.0 {
            on_hit_by(b, unit, Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let t = match c.target { Some(t) => t, None => return };
                let d = match &c.info { Some(d) => d.clone(), None => return };
                if !d.borrow().is_attack || !is_main_hit(&d.borrow()) || !bt.units[t].alive { return; }
                let mut p = prob;
                if bt.units[unit].skill.as_ref().map(|s| s.active && s.id == "skchr_ethan_2").unwrap_or(false) { p *= ts; }
                if bt.rng.chance(p) { bt.apply_status(t, "bind", StatusOpts { duration: Some(bind), source: Some(unit), ..Default::default() }); }
            }), 0.0);
        }
    });
    Kit { skill, install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 夏栎 quercu (S2)
pub fn quercu(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let scale = num(trait_bb(&chess).get("heal_scale"), 0.75);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_quercu_2") { todo!("quercu skill {:?}", sid); }
    let rec = skill_rec(&chess, "skchr_quercu_2"); let sbb = rec_bb(rec.as_ref());
    let sp = num(sbb.get("sp"), 0.0);
    let s2 = SkillSpec { kind: Some("duration".into()), duration: pos_dur(rec.as_ref()), mods: Some(vec![("aspd".into(), num(sbb.get("attack_speed"), 0.0))]),
        attack: Some(ProfileOv { dmg_type: Some("heal".into()), heal: Some(Some(crate::sim::professions::Heal { mode: "single".into(), ..Default::default() })), heal_scale: Some(scale), projectile: Some("none".into()), ..Default::default() }),
        // spec.onHit (a sibling of `attack` in the JS spec): doHeal calls it for each heal
        on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| { if let Some(t) = c.target { super::give_sp(bt, t, sp, "quercu"); } })),
        ..Default::default() };
    let skill = super::select_spec(b, u, Some(s2), vec![]);
    let (gate, cut) = (num(t0.get("hp_ratio"), 0.7), num(t0.get("damage_resistance"), 0.0));
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        if !(cut > 0.0) { return; }
        b.every(0.5, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
            if !up(bt, unit) { return; }
            let keys = bt.units[unit].range_keys.clone();
            let list: Vec<UId> = bt.ally_units.iter().copied().filter(|&a| { let x = &bt.units[a]; x.alive && x.deployed && !x.hidden && x.kind != Kind::Device && keys.contains(&(x.tile_r * COLS + x.tile_c)) }).collect();
            for a in list {
                if !ally_selectable(bt, a, unit) { continue; }
                if bt.units[a].hp_ratio() > gate { bt.apply_strongest(a, "protect", 0.75, cut, Rc::new(|v: Option<f64>| { let v = v.unwrap_or(0.0); Some(vec![("physTakenMul".into(), 1.0 - v), ("artsTakenMul".into(), 1.0 - v)]) }), Some(unit)); }
            }
        }), Owner::Unit(unit), true);
    });
    Kit { skill, install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 复奏 liesel (S2)
pub fn liesel(b: &mut Battle, u: UId) -> Kit {
    const SPLASH: f64 = 1.7;
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let has_talent = t0.get("damage_scale").map(|x| !x.is_null()).unwrap_or(false);
    let (boost, min_n) = (num(t0.get("damage_scale"), 1.0), num(t0.get("min_target_cnt"), 3.0));
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_liesel_2") { todo!("liesel skill {:?}", sid); }
    let sbb = rec_bb(skill_rec(&chess, "skchr_liesel_2").as_ref());
    let scale = num(sbb.get("atk_scale"), 1.0);
    let n = crate::jsmath::max(1.0, num(sbb.get("max_target_cnt"), 1.0).floor()) as usize;
    let dot_scale = num(sbb.get("liesel_s_2[dot].atk_scale"), 0.0);
    let dot_dur = crate::jsmath::round(num(sbb.get("liesel_s_2[dot].duration"), 0.0));
    let s2 = SkillSpec { kind: Some("instant".into()), on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
        let unit = c.unit;
        let targets = enemies_in_grid(bt, unit, None, n, None, true, false);
        let mut hit: Vec<u32> = vec![];
        for e in targets {
            if !bt.units[e].alive { continue; }
            let (x, y) = (bt.units[e].x, bt.units[e].y);
            let cluster = bt.foes_in_radius(x, y, SPLASH, true);
            let mul = if has_talent && cluster.len() as f64 >= min_n { boost } else { 1.0 };
            let amount = bt.units[unit].s().atk * scale * mul;
            bt.deal_damage(Some(unit), e, DmgOpts { amount, typ: "arts".into(), is_skill: true, tags: vec!["skill".into(), "liesel:cast".into()], ..Default::default() });
            let id = bt.units[e].id; if !hit.contains(&id) { hit.push(id); }
            for o in cluster {
                if o == e || !bt.units[o].alive { continue; }
                bt.deal_damage(Some(unit), o, DmgOpts { amount, typ: "arts".into(), is_skill: true, is_splash: true, tags: vec!["skill".into(), "liesel:cast".into()], ..Default::default() });
                let id = bt.units[o].id; if !hit.contains(&id) { hit.push(id); }
            }
        }
        if !(dot_dur > 0.0) || !(dot_scale > 0.0) || hit.is_empty() { return; }
        let snap = bt.units[unit].s().atk;
        let ticks = Rc::new(std::cell::Cell::new(0.0));
        bt.every(1.0, Rc::new(move |b2: &mut Battle, sc: &SchedRef| {
            ticks.set(ticks.get() + 1.0);
            if !up(b2, unit) || ticks.get() > dot_dur { sc.borrow_mut().cancelled = true; return; }
            let mut __li = 0usize; while __li < b2.enemies.len() { let foe = b2.enemies[__li]; __li += 1;
                if !hit.contains(&b2.units[foe].id) || !b2.units[foe].alive { continue; }
                b2.deal_damage(Some(unit), foe, DmgOpts { amount: snap * dot_scale, typ: "arts".into(), is_skill: true, tags: vec!["skill".into(), "liesel:dot".into(), "dot".into()], ..Default::default() });
            }
        }), Owner::Unit(unit), false);
    })), ..Default::default() };
    let skill = super::select_spec(b, u, Some(s2), vec![]);
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        if !has_talent { return; }
        let on = Rc::new(std::cell::Cell::new(false));
        let o1 = on.clone();
        b.on("beforeAttack", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.attacker != Some(unit) { return; }
            o1.set(false);
            let p = match c.targets.first() { Some(&p) => p, None => return };
            let r = { let a = num(c.extra.get("splashRadius"), 0.0); if a != 0.0 && !a.is_nan() { a } else { let b2 = bt.units[unit].profile.as_ref().map(|p| p.splash_radius).unwrap_or(0.0); if b2 != 0.0 && !b2.is_nan() { b2 } else { 1.1 } } };
            let (x, y) = (bt.units[p].x, bt.units[p].y);
            if bt.foes_in_radius(x, y, r, true).len() as f64 >= min_n { o1.set(true); }
        }), 0.0, Owner::Unit(unit), false);
        let o2 = on.clone();
        b.on("hit", Rc::new(move |_bt: &mut Battle, c: &mut Ctx| {
            if c.source != Some(unit) || !o2.get() { return; }
            let d = match &c.info { Some(d) => d.clone(), None => return };
            if !d.borrow().is_attack { return; }
            if d.borrow().tags.iter().any(|t| t == "dot" || t == "liesel:dot" || t == "liesel:cast") { return; }
            d.borrow_mut().mul *= boost;
        }), 0.0, Owner::Unit(unit), false);
    });
    Kit { skill, install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 格劳克斯 glassb (S2)
pub fn glassb(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_glassb_2") { todo!("glassb skill {:?}", sid); }
    let rec = skill_rec(&chess, "skchr_glassb_2"); let sbb = rec_bb(rec.as_ref());
    let s2 = SkillSpec { kind: Some("duration".into()), duration: pos_dur(rec.as_ref()), mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0))]),
        targeting: Some(Targeting { max_targets: Some(num(sbb.get("attack@max_target"), 1.0)), range_grid: super::grid_of(rec.as_ref()), ..Default::default() }), ..Default::default() };
    let skill = super::select_spec(b, u, Some(s2), vec![]);
    let (d, a) = (num(t0.get("def"), 0.0), num(t0.get("attack_speed"), 0.0));
    let install = Rc::new(move |b: &mut Battle, unit: UId| stat_buff(b, unit, "glassb:talent", vec![("defPct".into(), d), ("aspd".into(), a)]));
    Kit { skill, install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 陨星 meteo (S1)
pub fn meteo(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let (t0, tb) = (talent_bb(&chess, 0), trait_bb(&chess));
    let (prob, bonus) = (num(t0.get("prob"), 0.0), num(t0.get("atk"), 0.0));
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_meteo_1") { todo!("meteo skill {:?}", sid); }
    let rec = skill_rec(&chess, "skchr_meteo_1"); let sbb = rec_bb(rec.as_ref());
    let s1 = SkillSpec { kind: Some(super::charge_kind(rec.as_ref())), attack: Some(ProfileOv { atk_scale: Some(num(sbb.get("atk_scale"), 1.0)), splash_radius: Some(2.0), ..Default::default() }), ..Default::default() };
    let skill = super::select_spec(b, u, Some(s1), vec![]);
    let pierce = tb.get("def_penetrate_fixed").filter(|x| !x.is_null()).map(|x| num(Some(x), 0.0));
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        if let Some(p) = pierce { stat_buff(b, unit, "meteo:pierce", vec![("defIgnoreFlat".into(), p)]); }
        if !(prob > 0.0) || !(bonus > 0.0) { return; }
        let last: Rc<std::cell::Cell<Option<u64>>> = Default::default();
        let procd = Rc::new(std::cell::Cell::new(false));
        on_hit_by(b, unit, Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let d = match &c.info { Some(d) => d.clone(), None => return };
            if !d.borrow().is_attack { return; }
            let id = d.borrow().attack_id;
            if last.get() != Some(id) { last.set(Some(id)); procd.set(bt.rng.next() < prob); }
            if procd.get() { d.borrow_mut().amount *= 1.0 + bonus; }
        }), 0.0);
    });
    Kit { skill, install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 褐果 chnut (S1)
pub fn chnut(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let (t0, tb) = (talent_bb(&chess, 0), trait_bb(&chess));
    let gscale = num(t0.get("ep_heal_scale"), 1.0);
    let ratio = num(tb.get("ep_heal_ratio"), 0.5);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_chnut_1") { todo!("chnut skill {:?}", sid); }
    let rec = skill_rec(&chess, "skchr_chnut_1"); let sbb = rec_bb(rec.as_ref());
    let ts = num(sbb.get("trait_scale"), 1.0);
    let direct = Rc::new(std::cell::Cell::new(false));
    let d1 = direct.clone();
    let s1 = SkillSpec { kind: Some(super::charge_kind(rec.as_ref())), on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
        let unit = c.unit;
        let keys = bt.units[unit].range_keys.clone();
        let mut list: Vec<UId> = bt.ally_units.iter().copied().filter(|&a| { let x = &bt.units[a]; x.alive && x.deployed && !x.hidden && x.kind != Kind::Device && keys.contains(&(x.tile_r * COLS + x.tile_c)) }).collect();
        list.retain(|&a| a == unit || !bt.units[a].s().flags.has("isolated"));
        let others: Vec<UId> = list.iter().copied().filter(|&a| a != unit).collect();
        if !others.is_empty() { list = others; }
        let mut best: Option<UId> = None;
        for a in list { let better = match best { None => true, Some(bb) => bt.units[a].hp_ratio() < bt.units[bb].hp_ratio() }; if better { best = Some(a); } }
        let p = match best { Some(p) => p, None => return };
        let ground = if bt.units[p].is_flying() { 1.0 } else { gscale };
        d1.set(true);
        let atk = bt.units[unit].s().atk;
        bt.heal(unit, p, atk, HealOpts::default());
        let atk = bt.units[unit].s().atk;
        // 「回复量提升至」 multiplies the trait's base ep_heal_ratio, then the ground-unit talent
        bt.heal_element(p, atk * ratio * ts * ground, None);
        d1.set(false);
    })), ..Default::default() };
    let skill = super::select_spec(b, u, Some(s1), vec![]);
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        let d2 = direct.clone();
        b.on("heal", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let t = match c.target { Some(t) => t, None => return };
            if c.source != Some(unit) || crate::jsv::truthy(c.extra.get("regen")) || d2.get() { return; }
            let applied = bt.units[unit].s().atk * ratio;
            let ground = if bt.units[t].is_flying() { 1.0 } else { gscale };
            let extra = applied * ground - applied;
            if extra > 0.0 { bt.heal_element(t, extra, None); }
        }), 0.0, Owner::Unit(unit), false);
    });
    Kit { skill, install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 克丽斯腾 christ (S2)
pub fn christ(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let (t0, tb) = (talent_bb(&chess, 0), trait_bb(&chess));
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_christ_2") { todo!("christ skill {:?}", sid); }
    let rec = skill_rec(&chess, "skchr_christ_2"); let sbb = rec_bb(rec.as_ref());
    let interval = num(sbb.get("interval"), 1.0);
    let rd = rec.as_ref().and_then(|r| r.get("duration")).and_then(|x| x.as_f64()).unwrap_or(f64::NAN);
    let total = crate::jsmath::max(1.0, crate::jsmath::round(num(sbb.get("projectile_delay_time"), rd) / crate::jsmath::max(interval, 1.0 / 30.0)));
    let (radius, arts, ep) = (num(sbb.get("projectile_range"), 1.5), num(sbb.get("atk_scale"), 0.0), num(sbb.get("atk_scale_ep"), 0.0));
    let s2 = SkillSpec { kind: Some("duration".into()), duration: pos_dur(rec.as_ref()), attack: Some(ProfileOv { no_attack: Some(true), ..Default::default() }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let anchor = match enemies_in_grid(bt, unit, None, 0, None, true, false).first() { Some(&a) => a, None => return };
            let (x, y) = (bt.units[anchor].x, bt.units[anchor].y);
            let n = Rc::new(std::cell::Cell::new(0.0));
            bt.every(interval, Rc::new(move |b2: &mut Battle, sc: &SchedRef| {
                if !up(b2, unit) || !b2.units[unit].skill.as_ref().map(|s| s.active && s.id == "skchr_christ_2").unwrap_or(false) { sc.borrow_mut().cancelled = true; return; }
                for e in b2.foes_in_radius(x, y, radius, false) {
                    if !b2.units[e].alive { continue; }
                    let atk = b2.units[unit].s().atk;
                    b2.deal_damage(Some(unit), e, DmgOpts { amount: atk * arts, typ: "arts".into(), is_skill: true, attack_type: Some("NORMAL".into()), tags: vec!["christ:spirit".into()], ..Default::default() });
                    if ep > 0.0 && b2.units[e].alive && b2.units[e].find_buff("neuralBurst").is_some() {
                        let atk = b2.units[unit].s().atk;
                        b2.deal_damage(Some(unit), e, DmgOpts { amount: atk * ep, typ: "elemental".into(), is_skill: true, attack_type: Some("NORMAL".into()), tags: vec!["christ:spirit:ep".into()], ..Default::default() });
                    }
                }
                n.set(n.get() + 1.0);
                if n.get() >= total { sc.borrow_mut().cancelled = true; }
            }), Owner::Unit(unit), false);
        })), ..Default::default() };
    let skill = super::select_spec(b, u, Some(s2), vec![]);
    let feast = num(t0.get("atk_scale"), 0.0);
    let amp = num(tb.get("damage_scale"), 0.0);
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        if feast > 0.0 {
            b.on("statusApplied", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.status.as_deref() != Some("palsy") || !c.entered || !up(bt, unit) { return; }
                let e = match c.target { Some(e) if bt.units[e].side == Side::Enemy && bt.units[e].alive => e, _ => return };
                let keys = bt.units[unit].range_keys.clone();
                if !bt.enemies_in_keys(&keys, Some(unit), Some(any())).contains(&e) { return; }
                let atk = bt.units[unit].s().atk;
                bt.deal_damage(Some(unit), e, DmgOpts { amount: atk * feast, typ: "elemental".into(), is_skill: true, attack_type: Some("NORMAL".into()), tags: vec!["christ:feast".into()], ..Default::default() });
            }), 0.0, Owner::Unit(unit), false);
        }
        if amp > 1.0 {
            on_hit_by(b, unit, Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let t = match c.target { Some(t) => t, None => return };
                if bt.units[t].s().flags.has("burstLock") { if let Some(d) = &c.info { d.borrow_mut().amount *= amp; } }
            }), 0.0);
        }
    });
    Kit { skill, install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 远牙 fartth (chess_char_4_20_a, S2)
pub fn fartth(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let (t0, t1) = (super::chess3::t6_pub(b, u, 0), super::chess3::t6_pub(b, u, 1));
    let tb = Value::Object(d.trait_bb.clone());
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_fartth_2") { todo!("fartth skill {:?}", sid); }
    let bb = Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let taunt = num(t1.get("taunt_level"), -1.0);
    let set_allied = |bt: &mut Battle, unit: UId, keys: Option<Vec<i32>>| {
        let sig = keys.as_ref().map(|k| k.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")).unwrap_or_default();
        if sig == bt.units[unit].mem.get("alliedSig").and_then(|x| x.as_str()).unwrap_or("") { return; }
        bt.units[unit].mem.insert("alliedSig".into(), sig.into());
        bt.set_extra_range(unit, keys);
    };
    let s2 = SkillSpec { kind: Some("duration".into()), mods: Some(vec![("aspd".into(), num(bb.get("attack_speed"), 0.0)), ("taunt".into(), taunt)]),
        on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let mut keys = vec![];
            let mut __li = 0usize; while __li < bt.enemies.len() { let e = bt.enemies[__li]; __li += 1; let x = &bt.units[e]; if x.alive && !x.hidden { if let Some(bl) = x.blocked_by { if bt.units[bl].side == Side::Ally && bt.units[bl].alive { keys.push(crate::jsmath::round(x.y) as i32 * COLS + crate::jsmath::round(x.x) as i32); } } } }
            keys.sort();
            set_allied(bt, c.unit, if keys.is_empty() { None } else { Some(keys) });
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| set_allied(bt, c.unit, None))),
        ..Default::default() };
    let skill = super::select_spec(b, u, None, vec![("skchr_fartth_2", s2)]);
    let (fdelay, fatk) = (num(t0.get("delay"), 10.0), num(t0.get("atk"), 0.15));
    let focus = Rc::new(move |b: &mut Battle, unit: UId| {
        let last = Rc::new(std::cell::Cell::new(f64::NEG_INFINITY));
        let l1 = last.clone();
        b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.target == Some(unit) && c.amount > 0.0 && !c.info.as_ref().map(|d| d.borrow().tags.iter().any(|t| t == "hpLoss")).unwrap_or(false) { l1.set(bt.time); }
        }), 0.0, Owner::Unit(unit), false);
        let l2 = last.clone();
        b.on("deploy", Rc::new(move |_bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { l2.set(f64::NEG_INFINITY); } }), 0.0, Owner::Unit(unit), false);
        let l3 = last.clone();
        b.every(0.1, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
            if !(bt.units[unit].alive && bt.units[unit].deployed) { return; }
            let on = bt.time - l3.get() >= fdelay - 1e-9;
            let cur = bt.units[unit].find_buff("fartth:focus").is_some();
            if on && !cur { let mut bs = BuffSpec::new("fartth:focus"); bs.mods = Some(vec![("atkPct".into(), fatk)]); bt.add_buff(unit, bs); }
            else if !on && cur { bt.remove_buff_key(unit, "fartth:focus"); }
        }), Owner::Unit(unit), false);
    });
    let breath = Rc::new(move |b: &mut Battle, unit: UId| {
        b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.source != Some(unit) || !bt.units[unit].skill.as_ref().map(|s| s.active && s.kind != "passive").unwrap_or(false) { return; }
            if let Some(d) = &c.info { if d.borrow().typ == "phys" { d.borrow_mut().can_dodge = false; } }
        }), 0.0, Owner::Unit(unit), false);
    });
    let (sp, ds, lo, hi) = (num(tb.get("sp"), 0.0), num(tb.get("damage_scale"), 0.0), num(tb.get("min_dist"), 1.0), num(tb.get("max_dist"), 4.5));
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        b.on("beforeAttack", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.attacker != Some(unit) || !bt.units[unit].skill.as_ref().map(|s| s.active && s.kind != "passive").unwrap_or(false) || !bt.units[unit].mem.contains_key("_extraRangeKeys") { return; }
            let re = bt.units[unit].s().range_extend;
            let own = { let x = &bt.units[unit]; crate::sim::queries::absolute_range_keys(&x.range_grid, x.tile_r, x.tile_c, x.dir, re) };
            let ok = |bt: &Battle, e: UId| super::body_in_range(bt, e, &own) || bt.units[e].blocked_by.map(|bl| bt.units[bl].side == Side::Ally && bt.units[bl].alive).unwrap_or(false);
            if c.targets.iter().all(|&e| ok(bt, e)) { return; }
            let prof = crate::sim::ai::effective_profile(bt, unit);
            let keys = bt.units[unit].range_keys.clone();
            let mut cands = bt.enemies_in_keys(&keys, Some(unit), Some(prof.rule()));
            for e in bt.blocked_targets(unit, Some(prof.rule())) { if !cands.contains(&e) { cands.push(e); } }
            cands.retain(|&e| ok(bt, e));
            bt.sort_enemy_targets(unit, &mut cands, prof.priority.as_deref());
            let n = std::cmp::max(1, c.targets.len()); cands.truncate(n);
            c.targets = cands;
        }), 5.0, Owner::Unit(unit), false);
        if sp > 0.0 { todo!("fartth module DEA-Y SP"); }
        b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.source != Some(unit) { return; }
            let d = match &c.info { Some(d) => d.clone(), None => return };
            if !d.borrow().is_attack { return; }
            if ds > 0.0 { let t = c.target.unwrap(); let dd = crate::detmath::hypot(bt.units[t].x - bt.units[unit].x, bt.units[t].y - bt.units[unit].y); d.borrow_mut().mul *= 1.0 + ds * crate::jsmath::max(0.0, crate::jsmath::min(1.0, (dd - lo) / crate::jsmath::max(1e-6, hi - lo))); }
        }), 0.0, Owner::Unit(unit), false);
    });
    Kit { skill, talents: vec![focus, breath], install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 棘刺 thorns (S3)
pub fn thorns(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let (t0, t1, tb) = (talent_bb(&chess, 0), talent_bb(&chess, 1), trait_bb(&chess));
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_thorns_3") { todo!("thorns skill {:?}", sid); }
    let rec3 = skill_rec(&chess, "skchr_thorns_3"); let b3 = rec_bb(rec3.as_ref());
    let r33: Vec<(f64, f64)> = vec![(1.0, 0.0), (1.0, 1.0), (1.0, 2.0), (1.0, 3.0), (0.0, 0.0), (0.0, 1.0), (0.0, 2.0), (0.0, 3.0), (-1.0, 0.0), (-1.0, 1.0), (-1.0, 2.0), (-1.0, 3.0)];
    let grid3 = rec3.as_ref().and_then(|r| r.get("rangeGrid")).and_then(|g| g.as_array()).map(|a| a.iter().map(|p| (p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0))).collect()).unwrap_or(r33);
    let lore_x = num(tb.get("atk_scale_m"), 0.0);
    let lore_d = num(tb.get("ep_damage_ratio"), 0.0);
    let max_cnt = crate::jsmath::max(1.0, num(t0.get("max_cnt"), 1.0).floor());
    let break_mul = num(t0.get("ep_break_multi"), 0.0);
    if break_mul > 0.0 || max_cnt > 1.0 || lore_d > 0.0 { todo!("thorns LOR-Δ / stacking poison"); }
    let uses = Rc::new(std::cell::Cell::new(0.0));
    let (u1, u2) = (uses.clone(), uses.clone());
    let atk1 = num(b3.get("atk"), 0.0); let asp1 = num(b3.get("attack_speed"), 0.0);
    let atk2 = num(b3.get("thorns_s_3[b].atk"), 2.0 * atk1); let asp2 = num(b3.get("thorns_s_3[b].attack_speed"), 2.0 * asp1);
    let inf2 = num(b3.get("thorns_s_3[b].duration"), -1.0) < 0.0;
    let s3 = SkillSpec { kind: Some("toggle".into()), targeting: Some(Targeting { range_grid: Some(grid3), ..Default::default() }),
        attack: Some(ProfileOv { dmg_mul_fn: Some(Rc::new(|_b: &mut Battle, _u: UId, _t: UId| 1.0)), ..Default::default() }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let n = u1.get() + 1.0; u1.set(n);
            let again = n >= 2.0;
            let mut bs = BuffSpec::new("skill:thorns:destreza"); bs.mods = Some(vec![("atkPct".into(), if again { atk2 } else { atk1 }), ("aspd".into(), if again { asp2 } else { asp1 })]); bs.tags = vec!["skill".into()];
            bt.add_buff(c.unit, bs);
            let sk = bt.units[c.unit].skill.as_mut().unwrap();
            sk.time_left = if again && inf2 { f64::INFINITY } else { crate::jsmath::max(0.01, sk.duration) };
        })),
        on_tick: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| {
            let left = { let sk = bt.units[c.unit].skill.as_mut().unwrap(); if !sk.time_left.is_finite() { return; } sk.time_left -= c.dt; sk.time_left };
            if left <= 1e-9 { bt.skill_end(c.unit, "duration"); }
        })),
        on_end: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| { bt.remove_buff_key(c.unit, "skill:thorns:destreza"); })),
        ..Default::default() };
    let skill = super::select_spec(b, u, None, vec![("skchr_thorns_3", s3)]);
    let (pdur, pnorm, pranged) = (num(t0.get("duration"), 3.0), num(t0.get("damage[normal]"), 0.0), num(t0.get("damage[ranged]"), 0.0));
    let poison_t = Rc::new(move |b: &mut Battle, unit: UId| {
        b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let t = match c.target { Some(t) => t, None => return };
            let d = match &c.info { Some(d) => d.clone(), None => return };
            if c.source != Some(unit) || bt.units[t].side != Side::Enemy || d.borrow().tags.iter().any(|x| x == "hpLoss") || c.extra.get("type").and_then(|x| x.as_str()) == Some("element") { return; }
            let is_spike = d.borrow().tags.iter().any(|x| x == "thorns:spike");
            if !(d.borrow().is_attack || is_spike) { return; }
            // poison(battle, unit, e)
            if !bt.units[t].alive || !has_hp(bt, t) { return; }
            let ranged = match &bt.units[t].def { Def::Enemy(ed) => { let w = ed.apply_way.to_uppercase(); w == "RANGED" || w == "ALL" } _ => false };
            let base = if ranged { pranged } else { pnorm };
            if !(pdur > 0.0) || !(base > 0.0) { return; }
            let key = format!("thorns:poison:{}", bt.units[unit].id);
            let mut bs = BuffSpec::new(&key); bs.duration = Some(pdur); bs.refresh = Some(Refresh::Extend); bs.interval = 1.0; bs.source = Some(unit); bs.tags = vec!["dot".into(), "talent".into()];
            bs.data.insert("base".into(), base.into()); bs.data.insert("cnt".into(), 1.0.into());
            bs.on_tick = Some(Rc::new(move |b2: &mut Battle, tgt: UId, buff: &BuffRef, _dt: f64| {
                if !b2.units[tgt].alive || !has_hp(b2, tgt) { return; }
                let amount = num(buff.borrow().data.get("base"), 0.0);
                b2.deal_damage(Some(unit), tgt, DmgOpts { amount, typ: "arts".into(), attack_type: Some("BUFF".into()), apply_way: Some("NONE".into()), calculation: Some("precomputed".into()), tags: vec!["talent".into(), "dot".into(), "thorns:poison".into()], ..Default::default() });
            }));
            bt.add_buff(t, bs);
        }), 0.0, Owner::Unit(unit), false);
    });
    let (r, delay) = (num(t1.get("hp_recovery_per_sec_by_max_hp_ratio"), 0.0), num(t1.get("delay"), 2.0));
    let tide = Rc::new(move |b: &mut Battle, unit: UId| {
        if !(r > 0.0) { return; }
        let at = Rc::new(std::cell::Cell::new(f64::NEG_INFINITY));
        let a1 = at.clone();
        b.on("deploy", Rc::new(move |_bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { a1.set(f64::NEG_INFINITY); } }), 0.0, Owner::Unit(unit), false);
        let a2 = at.clone();
        b.on("attack", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.attacker == Some(unit) { a2.set(bt.time); } }), 0.0, Owner::Unit(unit), false);
        let a3 = at.clone();
        let apply: Rc<dyn Fn(&mut Battle)> = Rc::new(move |bt: &mut Battle| {
            let want = up(bt, unit) && bt.time - a3.get() >= delay - 1e-9;
            let has = bt.units[unit].find_buff("talent:thorns:tide").is_some();
            if want && !has { let mut bs = BuffSpec::new("talent:thorns:tide"); bs.mods = Some(vec![("hpRegenRatio".into(), r)]); bs.tags = vec!["talent".into()]; bt.add_buff(unit, bs); }
            else if !want && has { bt.remove_buff_key(unit, "talent:thorns:tide"); }
        });
        let (p1, p2, p3) = (apply.clone(), apply.clone(), apply.clone());
        b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| p1(bt)), 0.0, Owner::Unit(unit), false);
        b.on("battleStart", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| p2(bt)), 0.0, Owner::Unit(unit), false);
        b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) && bt.started { p3(bt); } }), 0.0, Owner::Unit(unit), false);
    });
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        super::install_lord_arts_addition_tags(b, unit, lore_x, &["module", "addition", "thorns:lorx"]);
        let u3 = u2.clone();
        b.on("deploy", Rc::new(move |_bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { u3.set(0.0); } }), 0.0, Owner::Unit(unit), false);
    });
    Kit { skill, talents: vec![poison_t, tide], install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 光环 halo (S1)
pub fn halo(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let (t0, tb) = (talent_bb(&chess, 0), trait_bb(&chess));
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_halo_1") { todo!("halo skill {:?}", sid); }
    let rec = skill_rec(&chess, "skchr_halo_1"); let sbb = rec_bb(rec.as_ref());
    // version.js chainShape(chess, count, sluggish)
    let falloff = match tb.get("attack@chain.atk_scale").filter(|x| !x.is_null()) { Some(v) => 1.0 - num(Some(v), 1.0), None => 0.15 };
    let sl = match sbb.get("sluggish").filter(|x| !x.is_null()) { Some(v) => num(Some(v), 0.0), None => num(tb.get("attack@sluggish"), 0.5) };
    let chain = crate::sim::professions::Chain { count: num(sbb.get("chain.max_target"), 3.0), radius: 1.7, falloff, sluggish: sl };
    let s1 = SkillSpec { kind: Some(super::charge_kind(rec.as_ref())), attack: Some(ProfileOv { atk_scale: Some(num(sbb.get("atk_scale"), 1.0)), chain: Some(chain), ..Default::default() }),
        targeting: Some(Targeting { max_targets: Some(num(sbb.get("max_target"), 2.0)), ..Default::default() }), ..Default::default() };
    let skill = super::select_spec(b, u, Some(s1), vec![]);
    let (iv, step, max) = (num(t0.get("interval"), 15.0), num(t0.get("attack_speed"), 0.0), num(t0.get("max_stack_cnt"), 5.0));
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        if !(iv > 0.0) || !(step > 0.0) { return; }
        let st = Rc::new(std::cell::Cell::new((0.0f64, 0.0f64)));
        let s1 = st.clone();
        b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.unit != Some(unit) { return; } s1.set((0.0, 0.0)); bt.remove_buff_key(unit, "halo:stack"); }), 0.0, Owner::Unit(unit), false);
        let s2 = st.clone();
        b.on("tick", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if !up(bt, unit) { return; }
            let (mut t, mut n) = s2.get(); t += c.dt;
            let mut guard = 0;
            while t + 1e-9 >= iv && n < max && guard < 4 {
                guard += 1; t -= iv; n += 1.0;
                let mut bs = BuffSpec::new("halo:stack"); bs.mods = Some(vec![("aspd".into(), step * n)]); bs.refresh = Some(Refresh::Replace); bs.tags = vec!["talent".into()]; bt.add_buff(unit, bs);
            }
            s2.set((t, n));
        }), 0.0, Owner::Unit(unit), false);
    });
    Kit { skill, install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 苏苏洛? leto (S2)
fn is_student(b: &Battle, a: UId) -> bool { b.units[a].kind == Kind::Op && b.units[a].def.op().char_id.as_deref().map(|c| crate::sim::content::ids::LETO_STUDENTS.contains(&c)).unwrap_or(false) }
pub fn leto(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let aspd = num(talent_bb(&chess, 0).get("attack_speed"), 0.0);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_leto_2") { todo!("leto skill {:?}", sid); }
    let rec = skill_rec(&chess, "skchr_leto_2"); let sbb = rec_bb(rec.as_ref());
    let saved: Rc<std::cell::RefCell<Option<Rc<crate::sim::professions::Profile>>>> = Default::default();
    let (sv1, sv2) = (saved.clone(), saved.clone());
    let s2 = SkillSpec { kind: Some("duration".into()), duration: pos_dur(rec.as_ref()), mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0))]),
        targeting: Some(Targeting { max_targets: Some(crate::jsmath::max(1.0, num(sbb.get("attack@max_target"), 1.0).floor())), ..Default::default() }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let p0 = bt.units[unit].profile.clone().unwrap();
            *sv1.borrow_mut() = Some(p0.clone());
            let mut p = (*p0).clone(); p.ranged_scale = Some(1.0); p.pid = crate::sim::professions::new_pid(); bt.units[unit].profile = Some(Rc::new(p));
            for a in bt.ally_units.clone() {
                if a == unit || !is_student(bt, a) || !up(bt, a) { continue; }
                let ok = match bt.units[a].skill.as_ref() { Some(sk) => !sk.no_skill && sk.ready() && !(sk.active && sk.is_timed()), None => false };
                if !ok || bt.units[a].s().flags.has("silence") { continue; }
                bt.skill_activate(a, "leto", false);
            }
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| { if let Some(p) = sv2.borrow_mut().take() { bt.units[c.unit].profile = Some(p); } })),
        ..Default::default() };
    let skill = super::select_spec(b, u, Some(s2), vec![]);
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        if !(aspd > 0.0) { return; }
        let key = format!("leto:rush:{}", b.units[unit].id);
        b.every(0.25, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
            let on = up(bt, unit) && bt.units[unit].skill.as_ref().map(|s| s.active && s.is_timed()).unwrap_or(false);
            for a in bt.ally_units.clone() {
                if !is_student(bt, a) || !up(bt, a) { continue; }
                if on { let mut bs = BuffSpec::new(&key); bs.mods = Some(vec![("aspd".into(), aspd)]); bs.duration = Some(0.45); bs.refresh = Some(Refresh::Replace); bs.source = Some(unit); bs.tags = vec!["talent".into()]; bt.add_buff(a, bs); }
                else if bt.units[a].find_buff(&key).is_some() { bt.remove_buff_key(a, &key); }
            }
        }), Owner::Unit(unit), false);
    });
    Kit { skill, install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 深靛 indigo (chess_char_1_17_a, S2)
pub fn indigo(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let t = talent_bb(&chess, 0);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_indigo_2") { todo!("indigo skill {:?}", sid); }
    let bb = Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let d_scale = num(bb.get("indigo_s_2[damage].atk_scale"), 0.0);
    let d_iv = num(bb.get("indigo_s_2[damage].interval"), 0.5);
    let desc = d.skill.as_ref().map(|s| s.description.clone()).unwrap_or_default();
    fn bound(b: &mut Battle, e: UId) -> bool { b.units[e].s().flags.has("bind") }
    let acc = Rc::new(std::cell::Cell::new(0.0));
    let (a1, a2) = (acc.clone(), acc.clone());
    let s2 = SkillSpec { kind: Some("duration".into()), mods: Some(vec![("batPct".into(), super::bat_mod(bb.get("base_attack_time"), &chess, &desc))]),
        on_start: Some(Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| a1.set(0.0))),
        on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            if !(d_scale > 0.0) || !(d_iv > 0.0) { return; }
            a2.set(a2.get() + c.dt);
            let mut guard = 0;
            while a2.get() >= d_iv - 1e-9 && guard < 8 {
                guard += 1; a2.set(a2.get() - d_iv);
                let keys = bt.units[c.unit].range_keys.clone();
                for e in bt.enemies_in_keys(&keys, Some(c.unit), Some(any())) {
                    if bound(bt, e) { let atk = bt.units[c.unit].s().atk; bt.deal_damage(Some(c.unit), e, DmgOpts { amount: atk * d_scale, typ: "arts".into(), is_skill: true, can_dodge: Some(false), tags: vec!["dot".into()], ..Default::default() }); }
                }
            }
        })),
        ..Default::default() };
    let skill = super::select_spec(b, u, Some(s2), vec![]);
    let (prob, dur, ts) = (num(t.get("prob"), 0.0), num(t.get("duration"), 0.0), num(bb.get("talent_scale"), 1.0));
    let trait_ = ProfileOv {
        can_attack: Some(Rc::new(|bt: &mut Battle, x: UId| {
            let r = bt.units[x].profile.as_ref().map(|p| p.rule()).unwrap_or_default();
            let keys = bt.units[x].range_keys.clone();
            let a = bt.enemies_in_keys(&keys, Some(x), Some(r));
            if a.into_iter().any(|e| !bound(bt, e)) { return true; }
            let bl = bt.blocked_targets(x, Some(r));
            bl.into_iter().any(|e| !bound(bt, e))
        })),
        after_hit: Some(Rc::new(move |bt: &mut Battle, x: UId, target: Option<UId>, _dealt: f64, _px: f64, _py: f64| {
            let t = match target { Some(t) if bt.units[t].alive && bt.units[t].side == Side::Enemy => t, _ => return };
            let p = prob * if bt.units[x].skill.as_ref().map(|s| s.active).unwrap_or(false) { ts } else { 1.0 };
            if p > 0.0 && bt.rng.chance(crate::jsmath::min(1.0, p)) { bt.apply_status(t, "bind", StatusOpts { duration: Some(dur), source: Some(x), ..Default::default() }); }
        })),
        ..Default::default() };
    let talent = Rc::new(move |b: &mut Battle, unit: UId| {
        b.on("beforeAttack", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.attacker != Some(unit) { return; }
            let any_bound = { let ts2 = c.targets.clone(); ts2.into_iter().any(|e| bound(bt, e)) };
            if !any_bound { return; }
            let prof = crate::sim::ai::effective_profile(bt, unit);
            let keys = bt.units[unit].range_keys.clone();
            let mut cands = bt.enemies_in_keys(&keys, Some(unit), Some(prof.rule()));
            for e in bt.blocked_targets(unit, Some(prof.rule())) { if !cands.contains(&e) { cands.push(e); } }
            let mut keep = vec![]; for e in cands { if !bound(bt, e) { keep.push(e); } }
            bt.sort_enemy_targets(unit, &mut keep, prof.priority.as_deref());
            let n = std::cmp::max(1, c.targets.len()); keep.truncate(n);
            c.targets = keep;
        }), 0.0, Owner::Unit(unit), false);
    });
    Kit { skill, talents: vec![talent], trait_: Some(trait_), ..Default::default() }
}

// ---------------------------------------------------------------- 维娜·维多利亚 siege2 (chess_char_6_07_a, S3)
pub fn siege2(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let (t0, t1) = (super::chess3::t6_pub(b, u, 0), super::chess3::t6_pub(b, u, 1));
    let tb = Value::Object(d.trait_bb.clone());
    let md = module_bb(&chess);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_siege2_3") { todo!("siege2 skill {:?}", sid); }
    let is_def = d.v.get("loadout").and_then(|l| l.get("skillIsDefault")).and_then(|x| x.as_bool()).unwrap_or(true);
    let bb = Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let tgrid: Vec<(f64, f64)> = d.talents.first().and_then(|t| t.range_grid.clone()).filter(|g| !g.is_empty())
        .unwrap_or_else(|| vec![(1.0, -1.0), (1.0, 0.0), (1.0, 1.0), (0.0, -1.0), (0.0, 0.0), (0.0, 1.0), (-1.0, -1.0), (-1.0, 0.0), (-1.0, 1.0)]);
    let tok = chess.get("tokens").and_then(|x| x.as_array()).and_then(|a| a.iter().filter_map(|t| t.as_str()).find(|t| t.contains("vlion")).map(|s| s.to_string())).unwrap_or_else(|| "token_10040_siege2_vlion".into());
    let lions: Rc<std::cell::RefCell<Vec<UId>>> = Default::default();
    let (l1, l2) = (lions.clone(), lions.clone());
    let tg1 = tgrid.clone();
    let s3 = SkillSpec { kind: Some("duration".into()),
        mods: Some(vec![("atkPct".into(), num(bb.get("atk"), 0.0)), ("batPct".into(), super::chess3::bat_of(bb.get("base_attack_time"), &d, false))]),
        targeting: Some(Targeting { max_targets: Some(crate::jsmath::max(1.0, num(bb.get("attack@max_target"), 1.0).floor())), ..Default::default() }),
        attack: Some(ProfileOv { dmg_type: Some("true".into()), ..Default::default() }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let left = bt.units[unit].skill.as_ref().unwrap().time_left;
            // tier6 freeTiles(battle, unit, grid, { ground: false })
            let (tr, tc, dir) = (bt.units[unit].tile_r, bt.units[unit].tile_c, bt.units[unit].dir);
            let own = tr * COLS + tc;
            let mut tiles = vec![];
            for k in crate::sim::queries::absolute_range_keys(&tg1, tr, tc, dir, 0.0) {
                if k == own { continue; }
                let (r, cc) = (k / COLS, k % COLS);
                if !bt.grid.in_rect(r, cc) || bt.is_reserved_tile(r, cc) { continue; }
                if !bt.grid.can_stand(r, cc, false) { continue; }
                tiles.push((r, cc));
            }
            let mut out = vec![];
            for (r, cc) in tiles {
                let lion = bt.spawn_token_with(unit, &tok, r, cc, crate::sim::summons::SpawnOpts { duration: Some(left), ..Default::default() });
                let lion = match lion { Some(l) => l, None => continue };
                out.push(lion);
                if !bt.units[lion].kit.as_ref().map(|k| k.from_tokens).unwrap_or(false) { todo!("vlion without a token kit"); }
            }
            *l1.borrow_mut() = out;
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let list = std::mem::take(&mut *l2.borrow_mut());
            for l in list { if bt.units[l].alive { bt.retreat(l, "expired", true, false); } }
            bt.set_extra_range(c.unit, None);
        })),
        ..Default::default() };
    let skill = super::select_spec(b, u, Some(s3), vec![]);
    let frag = num(tb.get("damage_scale"), 1.0) - 1.0;
    let trem = num(md.get("damage_scale"), 1.0);
    // module 秩序圣“球”: enemies blocked by her or her summons take 脆弱 (trait); she and her summons deal ×damage_scale to 战栗 targets
    let mine = |b: &Battle, x: Option<UId>, unit: UId| match x { Some(x) => x == unit || (b.units[x].kind == Kind::Token && b.units[x].owner_unit == Some(unit)), None => false };
    let install: crate::sim::content::InstallFn = Rc::new(move |b: &mut Battle, unit: UId| {
        if frag > 0.0 {
            super::chess3::aura6(b, unit, 0.25, Rc::new(move |bt: &mut Battle| {
                let mut __li = 0usize; while __li < bt.enemies.len() { let e = bt.enemies[__li]; __li += 1;
                    if !bt.units[e].alive { continue; }
                    let by = bt.units[e].blocked_by;
                    if by.is_some() && mine(bt, by, unit) { bt.apply_status(e, "fragile", StatusOpts { duration: Some(0.4), value: Some(frag), source: Some(unit), ..Default::default() }); }
                }
            }));
        }
        if trem > 1.0 {
            b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let t = match c.target { Some(t) => t, None => return };
                if !mine(bt, c.source, unit) || bt.units[t].side != Side::Enemy || !(bt.units[t].find_buff("tremble").is_some() || bt.units[t].s().flags.has("tremble")) { return; }
                if let Some(d) = &c.info { d.borrow_mut().mul *= trem; }
            }), 0.0, Owner::Unit(unit), false);
        }
    });
    let free_aspd = num(tb.get("attack_speed"), 0.0);
    let tg2 = tgrid.clone();
    let extra = Rc::new(move |b: &mut Battle, unit: UId| {
        if !is_def { return; }
        let sig = Rc::new(std::cell::RefCell::new(String::new()));
        let tg = tg2.clone();
        b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
            if !super::chess3::live(bt, unit) || !bt.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) { *sig.borrow_mut() = String::new(); return; }
            let mut keys = vec![];
            for a in bt.units_in_grid(unit, &tg, Side::Ally) { for e in bt.units[a].blocking.clone() { if bt.units[e].alive { keys.push(crate::jsmath::round(bt.units[e].y) as i32 * COLS + crate::jsmath::round(bt.units[e].x) as i32); } } }
            let s = keys.iter().map(|k| k.to_string()).collect::<Vec<_>>().join(",");
            if s == *sig.borrow() { return; }
            *sig.borrow_mut() = s;
            bt.set_extra_range(unit, Some(keys));
        }), 0.0, Owner::Unit(unit), false);
    });
    let (dr, katk) = (num(t0.get("damage_resistance"), 0.0), num(t0.get("atk"), 0.0));
    let tg3 = tgrid.clone();
    let kings = Rc::new(move |b: &mut Battle, unit: UId| {
        let tg = tg3.clone();
        super::chess3::aura6(b, unit, 0.25, Rc::new(move |bt: &mut Battle| {
            let mut allies: Vec<UId> = vec![];
            for a in bt.units_in_grid(unit, &tg, Side::Ally) { if bt.units[a].kind != Kind::Device && ally_selectable(bt, a, unit) { allies.push(a); } }
            if !allies.contains(&unit) { allies.push(unit); }
            if dr > 0.0 { for &a in &allies { let mut bs = BuffSpec::new("siege2:sigh"); bs.mods = Some(vec![("physTakenMul".into(), 1.0 - dr)]); bs.duration = Some(0.4); bs.refresh = Some(Refresh::Replace); bt.add_buff(a, bs); } }
            let n = allies.iter().filter(|&&a| a != unit).count() as f64;
            if n > 0.0 && katk != 0.0 { let mut bs = BuffSpec::new("siege2:kings"); bs.mods = Some(vec![("atkPct".into(), katk * n)]); bs.duration = Some(0.4); bs.refresh = Some(Refresh::Replace); bt.add_buff(unit, bs); }
        }));
    });
    let dur_n = num(t1.get("not_combat_normal"), num(t1.get("not_combat"), 0.0));
    let dur_e = num(t1.get("not_combat_elite"), dur_n);
    let edge = Rc::new(move |b: &mut Battle, unit: UId| {
        let seen: Rc<std::cell::RefCell<Vec<UId>>> = Default::default();
        b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let t = match c.target { Some(t) => t, None => return };
            if c.source != Some(unit) || bt.units[t].side != Side::Enemy || seen.borrow().contains(&t) { return; }
            let dur = if super::is_elite_enemy(bt, t) { dur_e } else { dur_n };
            if !(dur > 0.0) { return; }
            seen.borrow_mut().push(t);
            if bt.units[t].alive { bt.apply_status(t, "tremble", StatusOpts { duration: Some(dur), source: Some(unit), ..Default::default() }); }
        }), 0.0, Owner::Unit(unit), false);
    });
    let free = Rc::new(move |b: &mut Battle, unit: UId| { // elite module: ASPD while not blocking
        if free_aspd == 0.0 { return; }
        super::chess3::aura6(b, unit, 0.25, Rc::new(move |bt: &mut Battle| { if bt.units[unit].blocking.is_empty() { let mut bs = BuffSpec::new("siege2:free"); bs.mods = Some(vec![("aspd".into(), free_aspd)]); bs.duration = Some(0.4); bs.refresh = Some(Refresh::Replace); bt.add_buff(unit, bs); } }));
    });
    Kit { skill, talents: vec![extra, kings, edge, free], install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 莎草 papyrs (chess_char_2_06_a, S1)
pub fn papyrs(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let t = talent_bb(&chess, 0);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_papyrs_1") { todo!("papyrs skill {:?}", sid); }
    let bb = Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let (sc, sd, boost) = (num(t.get("attack@scale"), 0.0), num(t.get("attack@shield_duration"), 8.0), num(bb.get("shield_scale_skill"), 1.0));
    let kind = if d.skill.as_ref().and_then(|s| s.v.get("maxCharges")).and_then(|x| x.as_f64()).unwrap_or(1.0) > 1.0 { "charges" } else { "instant" };
    let s1 = SkillSpec { kind: Some(kind.into()), heal: Some(true), attack: Some(ProfileOv { heal_scale: Some(num(bb.get("heal_scale"), 1.0)), ..Default::default() }), ..Default::default() };
    let skill = super::select_spec(b, u, Some(s1), vec![]);
    let talent = Rc::new(move |b: &mut Battle, unit: UId| {
        if !(sc > 0.0) { return; }
        b.on("heal", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let t = match c.target { Some(t) => t, None => return };
            if c.source != Some(unit) || (t == unit && crate::jsv::truthy(c.extra.get("regen"))) || !(c.amount > 0.0) { return; }
            let by_skill = bt.units[unit].skill.as_ref().map(|s| s.active && s.pending).unwrap_or(false);
            let atk = bt.units[unit].s().atk;
            let mut bs = BuffSpec::new("papyrs:shield"); bs.shield = Some(atk * sc * if by_skill { boost } else { 1.0 }); bs.duration = Some(sd); bs.source = Some(unit); bs.visible = true; bs.tags = vec!["talent".into()];
            bt.add_buff(t, bs);
        }), -10.0, Owner::Unit(unit), false);
    });
    Kit { skill, talents: vec![talent], ..Default::default() }
}
