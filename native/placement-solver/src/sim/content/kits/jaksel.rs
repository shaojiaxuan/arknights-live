//! kits/ops/ver-jaksel.js — 杰克 (char_347_jaksel, 斗士): talent / module physical dodge, aspd on a dodge, S1 (charges,
//! atk scale), S2 (no attack, extra dodge, a counter-attack on every dodge at most once per ratio × interval).
use super::{charge_kind, cheb, enemies_in_grid, num, rec_bb, selected_skill_id, skill_rec, talent_bb, trait_bb, up};
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::SkillSpec;
use crate::sim::unit::*;
use crate::sim::Battle;
use std::rc::Rc;

const S1: &str = "skchr_jaksel_1";
const S2: &str = "skchr_jaksel_2";

fn counter_target(b: &mut Battle, unit: UId, source: Option<UId>) -> Option<UId> {
    let in_range = enemies_in_grid(b, unit, None, 0, None, true, false);
    if let Some(s) = source { if b.units[s].side == Side::Enemy && b.units[s].alive && in_range.contains(&s) { return Some(s); } }
    let mut best: Option<UId> = None; let mut bd = f64::INFINITY;
    for i in 0..b.enemies.len() {
        let e = b.enemies[i];
        if !b.units[e].alive { continue; }
        let d = cheb(b, unit, e);
        if d < bd - 1e-9 || ((d - bd).abs() <= 1e-9 && best.map(|x| b.units[e].id < b.units[x].id).unwrap_or(false)) { bd = d; best = Some(e); }
    }
    best
}

fn is_phys_dodge(c: &Ctx, unit: UId) -> bool {
    c.target == Some(unit) && c.cancel && c.info.as_ref().map(|d| d.borrow().typ == "phys").unwrap_or(false)
}

pub fn kit(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let tb = trait_bb(&chess);
    let s2 = rec_bb(skill_rec(&chess, S2).as_ref());
    let sid = selected_skill_id(b, u);
    let build = |id: &str| -> SkillSpec {
        let rec = skill_rec(&chess, id);
        let sbb = rec_bb(rec.as_ref());
        if id == S1 { return SkillSpec { id: Some(id.into()), kind: Some(charge_kind(rec.as_ref())), attack: Some(ProfileOv { atk_scale: Some(num(sbb.get("atk_scale"), 1.0)), ..Default::default() }), ..Default::default() }; }
        if id == S2 { return SkillSpec { id: Some(id.into()), kind: Some("duration".into()), attack: Some(ProfileOv { no_attack: Some(true), ..Default::default() }),
            mods: Some(vec![("dodgePhys".into(), num(sbb.get("jaksel_skill_2[evade].prob"), 0.0))]), ..Default::default() }; }
        SkillSpec { id: Some(id.into()), kind: Some("instant".into()), ..Default::default() }
    };
    let skill = sid.as_deref().map(|id| Rc::new(build(id)));
    let talent_p = num(t0.get("prob"), 0.0);
    let module_p = num(tb.get("prob"), 0.0);
    let aspd = num(t0.get("charge_atk_speed_on_evade.attack_speed"), 0.0);
    let aspd_dur = num(t0.get("charge_atk_speed_on_evade.duration"), 0.0);
    let ratio = num(s2.get("base_attack_time"), 0.0);
    let scale = num(s2.get("attack@atk_scale"), 0.0);
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            for (key, p) in [("jaksel:talentDodge", talent_p), ("jaksel:moduleDodge", module_p)] {
                if p > 0.0 { let mut bs = BuffSpec::new(key); bs.mods = Some(vec![("dodgePhys".into(), p)]); bs.persist = true; bs.allow_dead = true; bs.tags = vec!["talent".into()]; bt.add_buff(unit, bs); }
            }
            bt.on("dodge", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if !is_phys_dodge(c, unit) { return; }
                if !(aspd > 0.0) || !(aspd_dur > 0.0) { return; }
                let mut bs = BuffSpec::new("jaksel:evadeAspd"); bs.mods = Some(vec![("aspd".into(), aspd)]); bs.duration = Some(aspd_dur); bs.refresh = Some(Refresh::Replace); bs.tags = vec!["talent".into()];
                b2.add_buff(unit, bs);
            }), 0.0, Owner::Unit(unit), false);
            bt.on("dodge", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if !is_phys_dodge(c, unit) { return; }
                if !up(b2, unit) || !b2.units[unit].skill.as_ref().map(|s| s.active && s.id == S2).unwrap_or(false) { return; }
                if !b2.units[unit].can_act() || b2.units[unit].s().flags.has("disarm") { return; }
                let ready = b2.units[unit].mem.get("jakselReady").and_then(|x| x.as_f64()).unwrap_or(0.0);
                if b2.time + 1e-9 < ready { return; }
                let target = counter_target(b2, unit, c.source);
                let next = b2.time + if ratio > 0.0 { ratio * b2.units[unit].s().interval } else { 0.0 };
                b2.units[unit].mem.insert("jakselReady".into(), next.into());
                let t = match target { Some(t) if scale > 0.0 => t, _ => return };
                let atk = b2.units[unit].s().atk;
                b2.deal_damage(Some(unit), t, DmgOpts { amount: atk * scale, typ: "phys".into(), is_skill: true, tags: vec!["skill".into(), "jaksel:counter".into()], ..Default::default() });
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}
