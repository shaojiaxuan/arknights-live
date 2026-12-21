//! kits/ops/ver-frostl.js — 霜叶 (char_193_frostl, 领主): talent range grid + attack interval, module extra arts hit,
//! S1 (charges, atk scale, slow), S2 (aspd, slow and a bind chance on every hit).
use super::{bat_mod, charge_kind, is_main_hit, num, pos_dur, rec_bb, selected_skill_id, skill_rec, stat_buff, talent_bb, talent_grid, trait_bb, up};
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use std::rc::Rc;

const S1: &str = "skchr_frostl_1";
const S2: &str = "skchr_frostl_2";

fn slow_for(b: &mut Battle, unit: UId, t: Option<UId>, value: f64, duration: f64) {
    let t = match t { Some(t) if b.units[t].alive => t, _ => return };
    if !(value > 0.0) || !(duration > 0.0) { return; }
    b.apply_status(t, "slow", StatusOpts { value: Some(value), duration: Some(duration), source: Some(unit), ..Default::default() });
}

pub fn kit(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let tb = trait_bb(&chess);
    let grid = talent_grid(&chess, 0);
    let sid = selected_skill_id(b, u);
    let build = |id: &str| -> SkillSpec {
        let rec = skill_rec(&chess, id);
        let sbb = rec_bb(rec.as_ref());
        if id == S1 {
            let (mv, dur) = (num(sbb.get("move_speed"), 0.0).abs(), num(sbb.get("duration"), 0.0));
            return SkillSpec { id: Some(id.into()), kind: Some(charge_kind(rec.as_ref())), attack: Some(ProfileOv { atk_scale: Some(num(sbb.get("atk_scale"), 1.0)),
                on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| slow_for(bt, c.unit, c.target, mv, dur))), ..Default::default() }), ..Default::default() };
        }
        if id == S2 {
            let bind_for = num(sbb.get("debuff"), 0.0);
            let (mv, prob) = (num(sbb.get("move_speed"), 0.0).abs(), num(sbb.get("prob"), 0.0));
            return SkillSpec { id: Some(id.into()), kind: Some("duration".into()), duration: pos_dur(rec.as_ref()), mods: Some(vec![("aspd".into(), num(sbb.get("attack_speed"), 0.0))]),
                attack: Some(ProfileOv { on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                    let t = match c.target { Some(t) if bt.units[t].alive => t, _ => return };
                    slow_for(bt, c.unit, Some(t), mv, bind_for);
                    if bind_for > 0.0 && bt.rng.chance(prob) { bt.apply_status(t, "bind", StatusOpts { duration: Some(bind_for), source: Some(c.unit), ..Default::default() }); }
                })), ..Default::default() }), ..Default::default() };
        }
        SkillSpec { id: Some(id.into()), kind: Some("instant".into()), ..Default::default() }
    };
    let skill = sid.as_deref().map(|id| Rc::new(build(id)));
    let bat = bat_mod(t0.get("base_attack_time"), &chess, "");
    let module_m = tb.get("atk_scale_m").filter(|x| !x.is_null()).map(|x| num(Some(x), 0.0));
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if let Some(g) = grid.clone().filter(|g| !g.is_empty()) {
                let apply = Rc::new(move |b2: &mut Battle| { b2.units[unit].range_grid = g.clone(); b2.refresh_range(unit); });
                apply(bt);
                bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { apply(b2); } }), 0.0, Owner::Unit(unit), false);
            }
            if bat != 0.0 { stat_buff(bt, unit, "frostl:bat", vec![("batPct".into(), bat)]); }
            if let Some(m) = module_m {
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) || !c.info.as_ref().map(|d| is_main_hit(&d.borrow())).unwrap_or(false) || !(m > 0.0) { return; }
                    let t = match c.target { Some(t) if b2.units[t].alive => t, _ => return };
                    if !up(b2, unit) { return; }
                    let atk = b2.units[unit].s().atk;
                    b2.deal_damage(Some(unit), t, DmgOpts { amount: atk * m, typ: "arts".into(), tags: vec!["frostl:module".into()], ..Default::default() });
                }), 0.0, Owner::Unit(unit), false);
            }
        })),
        ..Default::default()
    }
}
