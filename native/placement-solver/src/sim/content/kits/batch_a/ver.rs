//! 第一期 charId kits (ops/ver-*.js): 蓝毒 bluep S1, 安哲拉 cuttle S1 (skcom_atk_up[3]), 星极 astesi S2, 铸铁 sidero S1
//! (skcom_heal_self[3]), 海沫 highmo S1 / S2 — with their talents, traits and modules. The other skills are todo.
use super::super::{desc_of, install_aura, is_main_hit, module_bb, num, pos_dur, rec_bb, select_spec, selected_skill_id, skill_rec, talent_bb, trait_bb, up};
use super::{any, bb_of, hp_loss, sk_on};
use crate::sim::attack::{DmgOpts, HealOpts};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use std::cell::Cell;
use std::rc::Rc;

/// version.js extraTargets(desc)
fn extra_targets(desc: &str) -> f64 {
    let n = super::super::text_finite(desc, "额外攻击", "个目标", f64::NAN);
    if n.is_finite() { return n; }
    if desc.contains("额外攻击一个目标") { 1.0 } else { 0.0 }
}
/// version.js resistValue(v)
fn resist_value(v: Option<&serde_json::Value>) -> f64 { let n = num(v, 0.0); if n < 0.0 { crate::jsmath::min(0.95, -n) } else { 0.0 } }
fn sid_of(b: &Battle, u: UId) -> Option<String> { selected_skill_id(b, u) }

// ---------------------------------------------------------------- 蓝毒 bluep
pub fn bluep(b: &mut Battle, u: UId) -> Kit {
    const S1: &str = "skchr_bluep_1";
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let poison_dur = num(t0.get("duration"), 0.0);
    let poison_dmg = num(t0.get("poison_damage"), 0.0);
    let ground = num(module_bb(&chess).get("attack_speed"), 0.0);
    let sid = sid_of(b, u);
    if sid.as_deref() != Some(S1) { todo!("bluep skill {:?}", sid); }
    let rec = skill_rec(&chess, S1); let sbb = rec_bb(rec.as_ref());
    let extra = extra_targets(&desc_of(rec.as_ref()));
    let s1 = SkillSpec { kind: Some("instant".into()), attack: Some(ProfileOv { atk_scale: Some(num(sbb.get("atk_scale"), 1.0)), ..Default::default() }),
        targeting: if extra > 0.0 { Some(Targeting { max_targets: Some(1.0 + extra), ..Default::default() }) } else { None }, ..Default::default() };
    let skill = select_spec(b, u, None, vec![(S1, s1)]);
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        if poison_dur > 0.0 && poison_dmg > 0.0 {
            super::super::on_hit_by(b, unit, Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let t = c.target.unwrap();
                let main = c.info.as_ref().map(|d| is_main_hit(&d.borrow())).unwrap_or(false);
                if !main || !bt.has_hp(t) { return; }
                let key = format!("bluep:poison:{}", bt.units[unit].id);
                let mut bs = BuffSpec::new(&key); bs.duration = Some(poison_dur); bs.refresh = Some(Refresh::Extend); bs.interval = 1.0; bs.source = Some(unit);
                bs.tags = vec!["talent".into(), "dot".into()]; bs.data.insert("dmg".into(), poison_dmg.into());
                bs.on_tick = Some(Rc::new(move |b2: &mut Battle, tgt: UId, _bf: &BuffRef, _dt: f64| {
                    if !b2.units[tgt].alive || !b2.has_hp(tgt) { return; }
                    b2.deal_damage_req(Some(unit), Some(unit), tgt, DmgOpts { amount: poison_dmg, typ: "arts".into(), calculation: Some("precomputed".into()),
                        tags: vec!["talent".into(), "dot".into(), "bluep:poison".into()], ..Default::default() }, None);
                }));
                bt.add_buff(t, bs);
            }), 0.0);
        }
        if !(ground > 0.0) { return; }
        let on = Rc::new(Cell::new(false));
        b.every(0.1, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
            let n = { if !bt.units[unit].alive || !bt.units[unit].deployed { 0 } else {
                let keys = bt.units[unit].range_keys.clone();
                bt.enemies_in_keys(&keys, Some(unit), Some(any())).into_iter().filter(|&e| !bt.units[e].is_flying()).count() } };
            let want = n >= 1;
            if want == on.get() && (!want || bt.units[unit].find_buff("bluep:ground").is_some()) { return; }
            on.set(want);
            if want { let mut bs = BuffSpec::new("bluep:ground"); bs.mods = Some(vec![("aspd".into(), ground)]); bs.tags = vec!["talent".into()]; bt.add_buff(unit, bs); }
            else { bt.remove_buff_key(unit, "bluep:ground"); }
        }), Owner::Unit(unit), false);
    });
    Kit { skill, install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 安哲拉 cuttle
/// tier5.js isAbyssal(u): groupId 'abyssal' or the abyssalOf() charIds — the game data is version data
/// (act3autochess: isVersionData), so ABYSSAL_VERSION, 安哲拉 included
fn is_abyssal(b: &Battle, u: UId) -> bool {
    const ABYSSAL: [&str; 6] = ["char_143_ghost", "char_263_skadi", "char_474_glady", "char_4145_ulpia", "char_1023_ghost2", "char_218_cuttle"];
    match &b.units[u].def {
        Def::Op(d) => d.raw.get("groupId").and_then(|g| g.as_str()) == Some("abyssal") || d.char_id.as_deref().map(|c| ABYSSAL.contains(&c)).unwrap_or(false),
        _ => false,
    }
}
pub fn cuttle(b: &mut Battle, u: UId) -> Kit {
    const S1: &str = "skcom_atk_up[3]";
    let chess = b.units[u].def.op().raw.clone();
    let tb = trait_bb(&chess);
    let aspd = num(talent_bb(&chess, 0).get("attack_speed"), 0.0);
    let sid = sid_of(b, u);
    if sid.as_deref() != Some(S1) { todo!("cuttle skill {:?}", sid); }
    let rec = skill_rec(&chess, S1); let sbb = rec_bb(rec.as_ref());
    let s1 = SkillSpec { kind: Some("duration".into()), duration: rec.as_ref().and_then(|r| r.get("duration")).map(|d| crate::jsv::to_number(Some(d))),
        mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0))]), ..Default::default() };
    let skill = select_spec(b, u, None, vec![(S1, s1)]);
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        if aspd != 0.0 { install_aura(b, unit, "cuttle:abyss", aspd, 0.5, Rc::new(|bt: &mut Battle, a: UId| is_abyssal(bt, a)), vec![("aspd".into(), aspd)]); }
        let ds = num(tb.get("damage_scale"), 0.0);
        if ds > 0.0 && tb.get("max_dist").map(|x| !x.is_null()).unwrap_or(false) {
            let (lo, hi) = (num(tb.get("min_dist"), 0.0), num(tb.get("max_dist"), 4.0));
            b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let e = match c.target { Some(e) => e, None => return };
                if c.source != Some(unit) || bt.units[e].side != Side::Enemy || c.info.as_ref().map(|d| d.borrow().typ == "element").unwrap_or(false) || !up(bt, unit) { return; }
                let d = crate::detmath::hypot(bt.units[e].x - bt.units[unit].x, bt.units[e].y - bt.units[unit].y);
                let f = 1.0 + ds * if hi > lo { crate::jsmath::max(0.0, crate::jsmath::min(1.0, (d - lo) / (hi - lo))) } else { 1.0 };
                if let Some(dm) = &c.info { dm.borrow_mut().mul *= f; }
            }), 0.0, Owner::Unit(unit), false);
        }
    });
    Kit { skill, install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 星极 astesi
pub fn astesi(b: &mut Battle, u: UId) -> Kit {
    const S2: &str = "skchr_astesi_2";
    const FRAGILE_IV: f64 = 0.2; const FRAGILE_DUR: f64 = 0.3;
    let chess = b.units[u].def.op().raw.clone();
    let tb = trait_bb(&chess);
    let t0 = talent_bb(&chess, 0);
    let sid = sid_of(b, u);
    if sid.as_deref() != Some(S2) { todo!("astesi skill {:?}", sid); }
    let rec = skill_rec(&chess, S2); let sbb = rec_bb(rec.as_ref());
    let s2 = SkillSpec { kind: Some("duration".into()), duration: pos_dur(rec.as_ref()),
        mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0)), ("defPct".into(), num(sbb.get("def"), 0.0)), ("blockCnt".into(), num(sbb.get("block_cnt"), 0.0))]),
        attack: Some(ProfileOv { hit_all_blocked: Some(true), ..Default::default() }), ..Default::default() };
    let skill = select_spec(b, u, None, vec![(S2, s2)]);
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        let max = crate::jsmath::max(0.0, num(t0.get("max_stack_cnt"), 0.0).floor());
        let iv = num(t0.get("interval"), 0.0);
        let aspd = num(t0.get("attack_speed"), 0.0);
        if max > 0.0 && iv > 0.0 && aspd != 0.0 {
            let acc = Rc::new(Cell::new(0.0f64)); let n = Rc::new(Cell::new(0.0f64));
            let apply = move |bt: &mut Battle, k: f64| {
                let mut bs = BuffSpec::new("astesi:sky"); bs.mods = Some(vec![("aspd".into(), aspd * k)]); bs.persist = true; bs.allow_dead = true; bs.refresh = Some(Refresh::Replace); bs.tags = vec!["talent".into()];
                bt.add_buff(unit, bs);
            };
            { let (acc, n) = (acc.clone(), n.clone());
              b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                  if c.unit != Some(unit) { return; }
                  acc.set(0.0); n.set(0.0);
                  bt.remove_buff_key(unit, "astesi:sky");
              }), 0.0, Owner::Unit(unit), false); }
            b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
                if !up(bt, unit) || n.get() >= max { return; }
                acc.set(acc.get() + bt.dt);
                let mut gained = 0; let mut guard = 0;
                while acc.get() + 1e-9 >= iv && n.get() < max && { guard += 1; guard <= 8 } {
                    acc.set(acc.get() - iv); n.set(n.get() + 1.0); gained += 1;
                }
                if gained > 0 { apply(bt, n.get()); }
            }), 0.0, Owner::Unit(unit), false);
        }
        let scale = num(tb.get("damage_scale"), 0.0);
        if scale > 1.0 {
            let value = scale - 1.0;
            b.every(FRAGILE_IV, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
                if !up(bt, unit) { return; }
                for e in bt.units[unit].blocking.clone() {
                    if bt.units[e].alive { bt.apply_status(e, "artsFragile", StatusOpts { duration: Some(FRAGILE_DUR), value: Some(value), source: Some(unit), ..Default::default() }); }
                }
            }), Owner::Unit(unit), false);
        }
    });
    Kit { skill, install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 铸铁 sidero
pub fn sidero(b: &mut Battle, u: UId) -> Kit {
    const S1: &str = "skcom_heal_self[3]";
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let tb = trait_bb(&chess);
    let times = num(t0.get("times"), 0.0);
    let aspd = num(t0.get("attack_speed"), 0.0);
    let resist = resist_value(t0.get("one_minus_status_resistance"));
    let sid = sid_of(b, u);
    if sid.as_deref() != Some(S1) { todo!("sidero skill {:?}", sid); }
    let sbb = bb_of(&chess, S1);
    let hs = num(sbb.get("heal_scale"), 0.0);
    let s1 = SkillSpec { kind: Some("instant".into()), on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
        let unit = c.unit; let mh = bt.units[unit].s().max_hp;
        bt.heal(unit, unit, mh * hs, HealOpts::default());
    })), ..Default::default() };
    let skill = select_spec(b, u, None, vec![(S1, s1)]);
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        let kills = Rc::new(Cell::new(0.0f64)); let done = Rc::new(Cell::new(false));
        let reset = { let (kills, done) = (kills.clone(), done.clone()); Rc::new(move |bt: &mut Battle| { kills.set(0.0); done.set(false); bt.remove_buff_key(unit, "sidero:kills"); }) };
        reset(b);
        { let reset = reset.clone(); b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { reset(bt); } }), 0.0, Owner::Unit(unit), false); }
        if times > 0.0 {
            b.on("kill", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.killer != Some(unit) || c.victim.map(|v| bt.units[v].side != Side::Enemy).unwrap_or(true) || !up(bt, unit) || done.get() { return; }
                kills.set(kills.get() + 1.0);
                if kills.get() < times { return; }
                done.set(true);
                if aspd != 0.0 { let mut bs = BuffSpec::new("sidero:kills"); bs.mods = Some(vec![("aspd".into(), aspd)]); bs.tags = vec!["talent".into()]; bt.add_buff(unit, bs); }
                if resist > 0.0 { bt.apply_status(unit, "resist", StatusOpts { value: Some(resist), source: Some(unit), ..Default::default() }); }
            }), 0.0, Owner::Unit(unit), false);
        }
        if tb.get("damage_scale").map(|x| !x.is_null()).unwrap_or(false) {
            let fragile = num(tb.get("damage_scale"), 1.0) - 1.0;
            if fragile > 0.0 {
                b.every(0.25, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
                    if !up(bt, unit) || bt.units[unit].blocking.is_empty() { return; }
                    for e in bt.units[unit].blocking.clone() {
                        if bt.units[e].blocked_by == Some(unit) && bt.units[e].alive {
                            bt.apply_status(e, "artsFragile", StatusOpts { value: Some(fragile), duration: Some(0.4), source: Some(unit), ..Default::default() });
                        }
                    }
                }), Owner::Unit(unit), false);
            }
        }
    });
    Kit { skill, install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 海沫 highmo
/// textCount(desc, /连续攻击(两|\d+)次/, 2, 'highmo-s1'): the first match ("两" is 2), capped at 64
fn combo_hits(desc: &str) -> f64 {
    let mut idx = 0;
    while let Some(i) = desc[idx..].find("连续攻击") {
        let rest = &desc[idx + i + "连续攻击".len()..];
        if rest.starts_with("两次") { return 2.0; }
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() && rest[digits.len()..].starts_with('次') { let n: f64 = digits.parse().unwrap_or(f64::INFINITY); return if n.is_finite() { n.min(64.0) } else { 64.0 }; }
        idx += i + "连续攻击".len();
    }
    2.0
}
pub fn highmo(b: &mut Battle, u: UId) -> Kit {
    const S1: &str = "skchr_highmo_1";
    const S2: &str = "skchr_highmo_2";
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let sid = sid_of(b, u);
    if sid.as_deref() != Some(S2) && sid.as_deref() != Some(S1) { todo!("highmo skill {:?}", sid); }
    // S1: next attack atk_scale × ATK, textCount(desc, /连续攻击(两|\d+)次/, 2) hits
    let rec1 = skill_rec(&chess, S1); let sbb1 = rec_bb(rec1.as_ref());
    let s1 = SkillSpec { kind: Some("instant".into()),
        attack: Some(ProfileOv { atk_scale: Some(num(sbb1.get("atk_scale"), 1.0)), hits: Some(combo_hits(&desc_of(rec1.as_ref()))), ..Default::default() }), ..Default::default() };
    let rec = skill_rec(&chess, S2); let sbb = rec_bb(rec.as_ref());
    let s2 = SkillSpec { kind: Some("duration".into()), duration: pos_dur(rec.as_ref()),
        mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0)), ("dodgePhys".into(), num(sbb.get("prob"), 0.0))]), ..Default::default() };
    let skill = select_spec(b, u, None, vec![(S1, s1), (S2, s2)]);
    let ratio = num(bb_of(&chess, S2).get("hp_ratio"), 0.0);
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        let heal_n = num(t0.get("value"), 0.0);
        if heal_n > 0.0 {
            let st = Rc::new(Cell::new((f64::NEG_INFINITY, 0.0f64, 0.0f64))); // windowEnd, accepted, limit
            b.on("damageOutput", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let t = match c.target { Some(t) => t, None => return };
                if c.source != Some(unit) || !up(bt, unit) || bt.units[t].side != Side::Enemy || !(c.amount > 0.0) { return; }
                let d = match &c.info { Some(d) => d.clone(), None => return };
                { let d = d.borrow(); if !d.is_attack || hp_loss(&d) || d.typ == "element" { return; } }
                let (mut we, mut acc, mut lim) = st.get();
                if bt.time + 1e-9 >= we {
                    lim = crate::jsmath::max(0.0, bt.units[unit].s().block_cnt.floor());
                    if lim == 0.0 { st.set((we, acc, lim)); return; }
                    we = bt.time + 0.05;
                    acc = 0.0;
                }
                if acc >= lim { st.set((we, acc, lim)); return; }
                acc += 1.0;
                st.set((we, acc, lim));
                bt.heal_element(unit, heal_n, None);
            }), 0.0, Owner::Unit(unit), false);
        }
        if !(ratio > 0.0) { return; }
        b.on("kill", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let v = match c.victim { Some(v) => v, None => return };
            if !up(bt, unit) || bt.units[v].side != Side::Enemy { return; }
            if !sk_on(bt, unit, S2) { return; }
            let keys = bt.units[unit].range_keys.clone();
            if !bt.enemies_in_keys(&keys, Some(unit), Some(any())).contains(&v) { return; }
            let mh = bt.units[unit].s().max_hp;
            bt.heal(unit, unit, mh * ratio, HealOpts { self_: true, ..Default::default() });
        }), 0.0, Owner::Unit(unit), false);
    });
    Kit { skill, install: Some(install), ..Default::default() }
}
