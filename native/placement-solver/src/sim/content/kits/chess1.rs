//! Chess-id kits (kits/ops/chess_char_*.js): `(bb, chess, def) → { skill, skills, talents, install, trait }` with `bb`
//! the selected skill's blackboard. 1_11 skgoat, 1_12 estell, 2_16 whitew, 2_17 branch.
use super::{body_in_range, cheb, enemies_in_grid, install_lord_arts_addition, num, on_hit_on, select_spec, talent_bb, talent_grid, trait_bb, up, skill_rec, rec_bb};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::professions::OnHitStatus;
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::Value;
use std::rc::Rc;

fn sel_bb(b: &Battle, u: UId) -> Value { Value::Object(b.units[u].def.op().skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default()) }
fn dur(mods: Mods) -> SkillSpec { SkillSpec { kind: Some("duration".into()), mods: Some(mods), ..Default::default() } }

pub fn skgoat(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let bb = sel_bb(b, u);
    let add = num(talent_bb(&chess, 0).get("sluggish"), 0.0);
    let skill = select_spec(b, u, Some(dur(vec![("atkPct".into(), num(bb.get("atk"), 0.0))])), vec![]);
    let trait_ = if add > 0.0 { Some(ProfileOv { on_hit_status: Some(OnHitStatus { key: "sluggish".into(), duration: num(trait_bb(&chess).get("sluggish"), 0.8) + add, value: None }), ..Default::default() }) } else { None };
    Kit { skill, trait_, ..Default::default() }
}

pub fn estell(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let bb = sel_bb(b, u);
    let t = talent_bb(&chess, 0);
    let grid = talent_grid(&chess, 0);
    let tb = trait_bb(&chess);
    let mut sk = dur(vec![("atkPct".into(), num(bb.get("atk"), 0.0))]); sk.flags = Some(Flags::of(&["noHeal"]));
    let s2 = dur(vec![("atkPct".into(), num(rec_bb(skill_rec(&chess, "skcom_atk_up[2]").as_ref()).get("atk"), 0.0))]);
    // 舍身突击 is also keyed: 规程's default is the β型, so a selected S2 must still find this spec
    let skill = select_spec(b, u, Some(sk.clone()), vec![("skchr_estell_2", sk), ("skcom_atk_up[2]", s2)]);
    let hp_ratio = num(t.get("hp_ratio"), 0.0);
    let guard = tb.get("damage_resistance").filter(|x| !x.is_null()).map(|x| (num(tb.get("hp_ratio"), 0.0), num(Some(x), 0.0)));
    Kit {
        skill,
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            let g = grid.clone();
            bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let e = match c.unit { Some(e) => e, None => return };
                if b2.units[e].side != Side::Enemy || c.reason.as_deref() != Some("killed") || !up(b2, unit) { return; }
                let near = match &g { Some(g) => { let u2 = &b2.units[unit]; let keys = crate::sim::queries::absolute_range_keys(g, u2.tile_r, u2.tile_c, u2.dir, 0.0); body_in_range(b2, e, &keys) } None => cheb(b2, unit, e) <= 1.0 };
                if near { let mh = b2.units[unit].s().max_hp; b2.heal(unit, unit, mh * hp_ratio, crate::sim::attack::HealOpts { self_: true, ..Default::default() }); }
            }), 0.0, Owner::Unit(unit), false);
            if let Some((hr, cut)) = guard {
                on_hit_on(bt, unit, Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let d = match &c.info { Some(d) => d.clone(), None => return };
                    if d.borrow().typ == "phys" && b2.units[unit].hp_ratio() > hr { d.borrow_mut().mul *= 1.0 - cut; }
                }));
            }
        })],
        ..Default::default()
    }
}

pub fn whitew(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let bb = sel_bb(b, u);
    let t = talent_bb(&chess, 0);
    let tb = trait_bb(&chess);
    let sd = num(t.get("duration"), 0.0);
    let trait_ = Some(ProfileOv { on_hit_status: if sd > 0.0 { Some(OnHitStatus { key: "silence".into(), duration: sd, value: None }) } else { None }, ..Default::default() });
    let mut sk = dur(vec![("atkPct".into(), num(bb.get("atk"), 0.0))]);
    sk.targeting = Some(Targeting { max_targets: Some(2.0), ..Default::default() });
    sk.attack = Some(ProfileOv { dmg_type: Some("arts".into()), dmg_mul_fn: Some(Rc::new(|_b: &mut Battle, _u: UId, _t: UId| 1.0)), ..Default::default() });
    let s1 = SkillSpec { kind: Some("toggle".into()), mods: Some(vec![("atkPct".into(), num(bb.get("atk"), 0.0)), ("dodgePhys".into(), num(bb.get("prob"), 0.0))]), ..Default::default() };
    let skill = select_spec(b, u, Some(sk), vec![("skchr_whitew_1", s1)]);
    let m = num(tb.get("atk_scale_m"), 0.0);
    Kit { skill, trait_, install: Some(Rc::new(move |bt: &mut Battle, unit: UId| install_lord_arts_addition(bt, unit, m))), ..Default::default() }
}

pub fn branch(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let bb = sel_bb(b, u);
    let t = talent_bb(&chess, 0);
    let tb = trait_bb(&chess);
    let grid = b.units[u].def.op().skill.as_ref().and_then(|s| s.range_grid.clone());
    let not_combat = num(bb.get("not_combat"), 0.0);
    let mut sk = dur(vec![("atkPct".into(), num(bb.get("atk"), 0.0)), ("defPct".into(), num(bb.get("def"), 0.0))]);
    sk.attack = Some(ProfileOv { hit_all_blocked: Some(true), ..Default::default() });
    sk.on_start = Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
        let unit = c.unit;
        let foes = match &grid { Some(g) => enemies_in_grid(bt, unit, Some(g), 0, None, false, true), None => { let (x, y) = (bt.units[unit].x, bt.units[unit].y); bt.foes_in_radius(x, y, 1.5, false).into_iter().filter(|&e| !bt.units[e].is_flying()).collect() } };
        for e in foes { bt.apply_status(e, "tremble", StatusOpts { duration: Some(not_combat), source: Some(unit), ..Default::default() }); }
    }));
    let resist = crate::jsmath::min(0.95, crate::jsmath::max(0.0, -num(bb.get("one_minus_status_resistance"), 0.0)));
    let mut s1 = dur(vec![("defPct".into(), num(bb.get("def"), 0.0))]);
    s1.on_start = Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
        if resist > 0.0 { let tl = bt.units[c.unit].skill.as_ref().map(|s| s.time_left).unwrap_or(0.0); bt.apply_status(c.unit, "resist", StatusOpts { duration: Some(tl), value: Some(resist), source: Some(c.unit), ..Default::default() }); }
    }));
    let skill = select_spec(b, u, Some(sk), vec![("skchr_branch_1", s1)]);
    let hr = num(t.get("hp_ratio"), 0.0);
    let ds = tb.get("damage_scale").filter(|x| !x.is_null()).map(|x| num(Some(x), 1.0));
    Kit {
        skill,
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            if hr > 0.0 {
                bt.on("skillEnd", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.unit == Some(unit) && c.reason.as_deref() != Some("death") && b2.units[unit].alive { let mh = b2.units[unit].s().max_hp; b2.heal(unit, unit, mh * hr, crate::sim::attack::HealOpts { self_: true, ..Default::default() }); }
                }), 0.0, Owner::Unit(unit), false);
            }
            if let Some(ds) = ds {
                on_hit_on(bt, unit, Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if let Some(s) = c.source { if b2.units[s].blocked_by == Some(unit) { if let Some(d) = &c.info { d.borrow_mut().mul *= ds; } } }
                }));
            }
        })],
        ..Default::default()
    }
}
