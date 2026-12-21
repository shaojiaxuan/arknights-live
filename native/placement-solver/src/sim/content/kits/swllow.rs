//! kits/ops/ver-swllow.js — 灰喉 (char_367_swllow, 速射手): talent aspd + crit chance (trait dmgMul with the 速射手 fly
//! scale), module aspd while a ground enemy is in range, S1 (charges, N shots), S2 (atk, N-shot volleys).
use super::{charge_kind, desc_of, module_bb, num, pos_dur, rec_bb, selected_skill_id, skill_rec, stat_buff, talent_bb, text_count, up};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::Owner;
use crate::sim::skills::SkillSpec;
use crate::sim::unit::*;
use crate::sim::Battle;
use std::cell::Cell;
use std::rc::Rc;

const S1: &str = "skchr_swllow_1";
const S2: &str = "skchr_swllow_2";

pub fn kit(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let prob = num(t0.get("prob"), 0.0);
    let crit = num(t0.get("atk_scale"), 1.0);
    let sid = selected_skill_id(b, u);
    let build = |id: &str| -> SkillSpec {
        let rec = skill_rec(&chess, id);
        let sbb = rec_bb(rec.as_ref());
        if id == S1 { return SkillSpec { id: Some(id.into()), kind: Some(charge_kind(rec.as_ref())),
            attack: Some(ProfileOv { atk_scale: Some(num(sbb.get("atk_scale"), 1.0)), hits: Some(text_count(&desc_of(rec.as_ref()), "连续射击", "次", 2.0)), ..Default::default() }), ..Default::default() }; }
        if id == S2 { return SkillSpec { id: Some(id.into()), kind: Some("duration".into()), duration: pos_dur(rec.as_ref()),
            mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0))]),
            attack: Some(ProfileOv { hits: Some(text_count(&desc_of(rec.as_ref()), "", "连射", 3.0)), ..Default::default() }), ..Default::default() }; }
        SkillSpec { id: Some(id.into()), kind: Some("instant".into()), ..Default::default() }
    };
    let skill = sid.as_deref().map(|id| Rc::new(build(id)));
    let trait_ = if prob > 0.0 { Some(ProfileOv { dmg_mul_fn: Some(Rc::new(move |bt: &mut Battle, unit: UId, t: UId| {
        let fly = if bt.units[t].is_flying() { bt.units[unit].profile.as_ref().and_then(|p| p.fly_scale).unwrap_or(1.0) } else { 1.0 };
        fly * if bt.rng.chance(prob) { crit } else { 1.0 }
    })), ..Default::default() }) } else { None };
    let wind = num(t0.get("attack_speed"), 0.0);
    let ground = num(module_bb(&chess).get("attack_speed"), 0.0);
    Kit {
        skill, trait_,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            stat_buff(bt, unit, "swllow:wind", vec![("aspd".into(), wind)]);
            if !(ground > 0.0) { return; }
            let on = Rc::new(Cell::new(false));
            bt.every(0.1, Rc::new(move |b2: &mut Battle, _s| {
                let n = if up(b2, unit) {
                    let keys = b2.units[unit].range_keys.clone();
                    let list = b2.enemies_in_keys(&keys, Some(unit), Some(crate::sim::queries::TargetRule { can_hit_fly: true, ground_only: false, hit_sleep: false, doll_hits_fly: false }));
                    list.into_iter().filter(|&e| !b2.units[e].is_flying()).count()
                } else { 0 };
                let want = n >= 1;
                if want == on.get() && (!want || b2.units[unit].find_buff("swllow:ground").is_some()) { return; }
                on.set(want);
                if want { let mut bs = BuffSpec::new("swllow:ground"); bs.mods = Some(vec![("aspd".into(), ground)]); bs.tags = vec!["talent".into()]; b2.add_buff(unit, bs); }
                else { b2.remove_buff_key(unit, "swllow:ground"); }
            }), Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}
