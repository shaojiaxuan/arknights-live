//! kits/ops/ver-varkis.js — 摆渡人 (char_4166_varkis): talent 永志不忘 (米诺斯 attackers ×scale on enemies at or below
//! their own HP ratio), S1 (charges, 3 hits), S2 (heal on hit, overflow → decaying barrier), trait guard.
use super::{charge_kind, num, pos_dur, selected_skill_id, skill_rec, talent_bb, toggle_buff, trait_bb, up};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::unit::*;
use crate::sim::Battle;
use std::cell::RefCell;
use std::rc::Rc;

const S1: &str = "skchr_varkis_1";
const S2: &str = "skchr_varkis_2";
const BARRIER: &str = "varkis:barrier";
const GUARD: &str = "varkis:guard";

fn is_minos(b: &Battle, a: UId) -> bool {
    let u = &b.units[a];
    u.kind == Kind::Op && { let d = u.def.op(); d.raw.get("nationId").or(d.v.get("nationId")).and_then(|x| x.as_str()) == Some("minos") }
}
fn decay_fn(rate: f64) -> BuffFn {
    Rc::new(move |bt: &mut Battle, unit: UId, buff: &BuffRef, dt: f64| {
        if !crate::jsv::truthy(bt.units[unit].mem.get("varkisDecay")) || !(rate > 0.0) { return; }
        buff.borrow_mut().shield -= rate * dt;
        if !(buff.borrow().shield > 1e-6) { bt.remove_buff(unit, buff); }
    })
}
fn pour_barrier(b: &mut Battle, unit: UId, add: f64, cap_ratio: f64) {
    if !(add > 0.0) { return; }
    let cap = b.units[unit].s().max_hp * if cap_ratio > 0.0 { cap_ratio } else { 1.0 };
    let cur = b.units[unit].find_buff(BARRIER);
    let next = cap.min(cur.as_ref().map(|c| c.borrow().shield).unwrap_or(0.0) + add);
    if let Some(c) = cur { c.borrow_mut().shield = next; return; }
    let mut bs = BuffSpec::new(BARRIER); bs.shield = Some(next);
    let buff = b.add_buff(unit, bs);
    if let Some(bf) = buff { if crate::jsv::truthy(b.units[unit].mem.get("varkisDecay")) { let rate = num(b.units[unit].mem.get("varkisRate"), 0.0); bf.borrow_mut().on_tick = Some(decay_fn(rate)); } }
}
type MinosList = RefCell<Vec<(UId, f64)>>;
fn install_minos(b: &mut Battle, unit: UId, scale: f64) {
    if !(scale > 0.0) { return; }
    let list: Rc<MinosList> = match b.ext.get("varkis:minos") { Some(x) => x.clone().downcast::<MinosList>().unwrap(), None => {
        let l: Rc<MinosList> = Rc::new(RefCell::new(vec![]));
        b.ext.insert("varkis:minos", l.clone());
        let l2 = l.clone();
        b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let atk = match c.source { Some(a) => a, None => return };
            let dmg = match &c.info { Some(d) => d.clone(), None => return };
            let t = match c.target { Some(t) => t, None => return };
            if !is_minos(bt, atk) || !dmg.borrow().is_attack || bt.units[t].side != Side::Enemy { return; }
            let mut best: f64 = 0.0;
            for &(u, s) in l2.borrow().iter() { if s > best && up(bt, u) { best = s; } }
            if !(best > 1.0) && best != 0.0 { return; }
            if !(best > 0.0) || bt.units[t].hp_ratio() > bt.units[atk].hp_ratio() { return; }
            dmg.borrow_mut().amount *= best; // the talent raises ATK before DEF / RES mitigation
        }), 0.0, Owner::None, false);
        l
    } };
    list.borrow_mut().push((unit, scale));
}

pub fn kit(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let tb = trait_bb(&chess);
    let scale = num(t0.get("talent_atk_scale"), 1.0);
    let sid = selected_skill_id(b, u);
    let build = |id: &str| -> SkillSpec {
        let rec = skill_rec(&chess, id);
        let sbb = rec.as_ref().and_then(|r| r.get("bb")).cloned().unwrap_or(serde_json::Value::Object(Default::default()));
        if id == S1 { return SkillSpec { id: Some(id.into()), kind: Some(charge_kind(rec.as_ref())), attack: Some(ProfileOv { atk_scale: Some(num(sbb.get("atk_scale"), 1.0)), hits: Some(3.0), ..Default::default() }), ..Default::default() }; }
        if id == S2 {
            let hp_ratio = num(sbb.get("attack@hp_ratio"), 0.0); let max_ratio = num(sbb.get("max_hp_ratio"), 1.0); let dec = num(sbb.get("dynamic_dec_per_sec"), 0.0);
            return SkillSpec {
                id: Some(id.into()), kind: Some("duration".into()), duration: pos_dur(rec.as_ref()),
                attack: Some(ProfileOv { atk_scale: Some(num(sbb.get("attack@s2_atk_scale"), 1.0)), on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                    let unit = c.unit;
                    if bt.units[unit].mem.get("varkisHealT").and_then(|x| x.as_f64()) == Some(bt.time) { return; }
                    let t = bt.time; bt.units[unit].mem.insert("varkisHealT".into(), t.into());
                    let mh = bt.units[unit].s().max_hp;
                    let amt = mh * hp_ratio;
                    let room = crate::jsmath::max(0.0, bt.units[unit].s().max_hp - bt.units[unit].hp);
                    bt.heal(unit, unit, amt, crate::sim::attack::HealOpts { self_: true, ..Default::default() });
                    pour_barrier(bt, unit, amt - room, max_ratio);
                })), ..Default::default() }),
                on_start: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| {
                    bt.units[c.unit].mem.insert("varkisDecay".into(), false.into());
                    if let Some(bf) = bt.units[c.unit].find_buff(BARRIER) { bf.borrow_mut().on_tick = None; }
                })),
                on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                    bt.units[c.unit].mem.insert("varkisDecay".into(), true.into());
                    bt.units[c.unit].mem.insert("varkisRate".into(), dec.into());
                    if let Some(bf) = bt.units[c.unit].find_buff(BARRIER) { bf.borrow_mut().on_tick = Some(decay_fn(dec)); }
                })),
                ..Default::default()
            };
        }
        SkillSpec { id: Some(id.into()), kind: Some("instant".into()), ..Default::default() }
    };
    let skill = sid.as_deref().map(|id| Rc::new(build(id)));
    let gate = num(tb.get("hp_ratio"), 0.0); let cut = num(tb.get("damage_resistance"), 0.0);
    let has_guard = tb.get("hp_ratio").map(|x| !x.is_null()).unwrap_or(false) && tb.get("damage_resistance").map(|x| !x.is_null()).unwrap_or(false) && cut > 0.0;
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            install_minos(bt, unit, scale);
            if has_guard { toggle_buff(bt, unit, GUARD, Rc::new(move |b2: &mut Battle, x: UId| b2.units[x].hp_ratio() > gate), vec![("physTakenMul".into(), 1.0 - cut)]); }
        })),
        ..Default::default()
    }
}
