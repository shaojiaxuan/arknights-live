//! ver-aurora.js — 极光 (char_422_aurora): S2 (bot loadout, ammo); trait 决战者 (阻回 / module ratio); talent rest
//! (regen + disarm while SP is low); the frozen-target ATK swap.
use super::{mods, skill_on, toggle_buff_x};
use crate::sim::content::kits::{bat_mod, desc_of, num, rec_bb, selected_skill_id, skill_rec, talent_bb, text_finite, trait_bb};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use std::rc::Rc;

const S2: &str = "skchr_aurora_2";

pub fn aurora(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S2) { todo!("aurora skill {:?}", sid); }
    let tb = trait_bb(&chess);
    let t0 = talent_bb(&chess, 0);
    let rec = skill_rec(&chess, S2); let sbb = rec_bb(rec.as_ref());
    let desc = desc_of(rec.as_ref());
    // ammoInText(descOf(rec)) || 9
    let ammo = { let n = text_finite(&desc, "", "发子弹", 0.0); if n == 0.0 || n.is_nan() { 9.0 } else { n } };
    let cold = num(sbb.get("attack@cold"), 0.0);
    let s2 = SkillSpec {
        kind: Some("ammo".into()), ammo,
        mods: Some(mods(&[("atkPct", num(sbb.get("atk"), 0.0)), ("batPct", bat_mod(sbb.get("base_attack_time"), &chess, &desc))])),
        attack: Some(ProfileOv { on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let t = match c.target { Some(t) if bt.units[t].alive => t, _ => return };
            if bt.units[t].s().flags.has("freeze") { return; }
            if cold > 0.0 { bt.apply_status(t, "cold", StatusOpts { duration: Some(cold), source: Some(c.unit), ..Default::default() }); }
        })), ..Default::default() }),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, None, vec![(S2, s2)]);
    let ratio_key = tb.get("sp_recover_ratio").filter(|x| !x.is_null()).cloned();
    let ratio = num(t0.get("hp_recovery_per_sec_by_max_hp_ratio"), 0.0);
    let sp_ratio = num(t0.get("sp_ratio"), 0.5);
    let (atk, scale) = (num(sbb.get("atk"), 0.0), num(sbb.get("atk_scale"), 1.0));
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            let not_blocking: Rc<dyn Fn(&mut Battle, UId) -> bool> = Rc::new(|b2: &mut Battle, x: UId| b2.units[x].blocking.is_empty());
            match &ratio_key {
                None => toggle_buff_x(bt, unit, "aurora:duel", not_blocking, None, Some(Flags::of(&["noSp"]))),
                Some(v) => toggle_buff_x(bt, unit, "aurora:duel", not_blocking, Some(mods(&[("spRecoveryMul", crate::jsmath::max(0.0, 1.0 + num(Some(v), 0.0)))])), None),
            }
            if ratio > 0.0 {
                toggle_buff_x(bt, unit, "aurora:rest", Rc::new(move |b2: &mut Battle, x: UId| {
                    let (has, active, sp) = match b2.units[x].skill.as_ref() { Some(s) => (true, s.active, s.sp), None => (false, false, 0.0) };
                    if !has { return false; }
                    let cost = b2.skill_sp_cost(x);
                    !active && sp <= cost * sp_ratio + 1e-9
                }), Some(mods(&[("hpRegenRatio", ratio)])), Some(Flags::of(&["disarm"])));
            }
            bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.source != Some(unit) { return; }
                let d = match &c.info { Some(d) if d.borrow().is_attack => d.clone(), _ => return };
                if !skill_on(b2, unit, S2) { return; }
                let t = match c.target { Some(t) => t, None => return };
                if !b2.units[t].s().flags.has("freeze") { return; }
                let denom = 1.0 + atk;
                if denom > 1e-6 { d.borrow_mut().amount *= scale / denom; } // undo the skill ATK% before DEF
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}
