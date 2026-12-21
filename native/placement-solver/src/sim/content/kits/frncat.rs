//! kits/ops/ver-frncat.js — 慕斯 (char_185_frncat, 术战者): talent double-hit chance (trait hitsFn), module aspd while
//! blocking nothing, S1 (instant atk, debuffs the target's atk), S2 (atk/def).
use super::{num, pos_dur, rec_bb, selected_skill_id, skill_rec, talent_bb, toggle_buff, trait_bb, up};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::unit::*;
use crate::sim::Battle;
use std::rc::Rc;

const S1: &str = "skchr_frncat_1";
const S2: &str = "skchr_frncat_2";

pub fn kit(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let tb = trait_bb(&chess);
    let prob = num(talent_bb(&chess, 0).get("prob"), 0.0);
    let sid = selected_skill_id(b, u);
    let build = |id: &str| -> SkillSpec {
        let rec = skill_rec(&chess, id);
        let sbb = rec_bb(rec.as_ref());
        if id == S1 {
            let deb = num(sbb.get("frncat_s_1[debuff].atk"), 0.0);
            let dur = num(sbb.get("frncat_s_1[debuff].duration"), 0.0);
            return SkillSpec { id: Some(id.into()), kind: Some("instant".into()), mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0))]),
                attack: Some(ProfileOv { on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                    let t = match c.target { Some(t) if bt.units[t].alive => t, _ => return };
                    if deb == 0.0 || deb.is_nan() || !(dur > 0.0) { return; }
                    let mut bs = BuffSpec::new("frncat:s1"); bs.duration = Some(dur); bs.mods = Some(vec![("atkPct".into(), deb)]); bs.refresh = Some(Refresh::Replace);
                    bs.source = Some(c.unit); bs.tags = vec!["skill".into()];
                    bt.add_buff(t, bs);
                })), ..Default::default() }), ..Default::default() };
        }
        if id == S2 { return SkillSpec { id: Some(id.into()), kind: Some("duration".into()), duration: pos_dur(rec.as_ref()),
            mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0)), ("defPct".into(), num(sbb.get("def"), 0.0))]), ..Default::default() }; }
        SkillSpec { id: Some(id.into()), kind: Some("instant".into()), ..Default::default() }
    };
    let skill = sid.as_deref().map(|id| Rc::new(build(id)));
    let trait_ = if prob > 0.0 { Some(ProfileOv { hits_fn: Some(Rc::new(move |bt: &mut Battle, _u: UId, _i: &crate::sim::ai::HitInfo| if bt.rng.chance(prob) { 2.0 } else { 1.0 })), ..Default::default() }) } else { None };
    let aspd = num(tb.get("attack_speed"), 0.0);
    Kit {
        skill, trait_,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if aspd > 0.0 { toggle_buff(bt, unit, "frncat:open", Rc::new(|b2: &mut Battle, x: UId| up(b2, x) && b2.units[x].blocking.is_empty()), vec![("aspd".into(), aspd)]); }
        })),
        ..Default::default()
    }
}
