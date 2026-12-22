//! ver-taraxa.js — 风絮 (char_4222_taraxa): S2 (bot loadout: 起飞, an extra 起飞 ally target, splash heals); talent (庇护 and
//! block for the 起飞 allies of her range).
use super::{allies_in_grid_of, ally_selectable, hold_protect, mods, skill_on};
use crate::sim::attack::HealOpts;
use crate::sim::content::kits::{cheb, num, pos_dur, rec_bb, selected_skill_id, skill_rec, talent_bb, up};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::unit::*;
use crate::sim::Battle;
use std::rc::Rc;

const S2: &str = "skchr_taraxa_2";
const SPLASH_R: f64 = 1.0;

fn airborne(b: &mut Battle, a: UId) -> bool { b.units[a].s().flags.has("liftoff") || b.units[a].is_flying() }

/// splashHeal(battle, unit, target, scale, n)
fn splash_heal(b: &mut Battle, unit: UId, target: Option<UId>, scale: f64, n: f64) {
    let target = match target { Some(t) if n > 0.0 && scale > 0.0 => t, _ => return };
    let mut near: Vec<UId> = vec![];
    for a in b.ally_units.clone() {
        if !up(b, a) || b.units[a].kind == Kind::Device || a == target || cheb(b, target, a) > SPLASH_R { continue; }
        if !ally_selectable(b, a, unit) { continue; }
        near.push(a);
    }
    let mut keyed: Vec<(UId, f64, f64)> = near.iter().map(|&a| (a, b.units[a].hp_ratio(), b.units[a].deploy_seq as f64)).collect();
    keyed.sort_by(|x, y| crate::sim::queries::js_chain(&[x.1 - y.1, x.2 - y.2]));
    let amount = b.units[unit].s().atk * scale;
    for (a, _, _) in keyed.into_iter().take(n as usize) { b.heal(unit, a, amount, HealOpts::default()); }
}

pub fn taraxa(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S2) { todo!("taraxa skill {:?}", sid); }
    let t0 = talent_bb(&chess, 0);
    let (resist, block) = (num(t0.get("damage_resistance"), 0.0), num(t0.get("block_cnt"), 0.0));
    let rec = skill_rec(&chess, S2); let sbb = rec_bb(rec.as_ref());
    let (hs2, sn) = (num(sbb.get("attack@heal_scale_2"), 0.0), num(sbb.get("attack@splash_num"), 0.0).floor());
    let s2 = SkillSpec {
        kind: Some("duration".into()), duration: pos_dur(rec.as_ref()),
        flags: Some(Flags::of(&["liftoff", "blockFly"])),
        mods: Some(mods(&[("atkPct", num(sbb.get("attack@atk"), 0.0))])),
        attack: Some(ProfileOv { heal_scale: Some(num(sbb.get("attack@heal_scale"), 1.0)), ..Default::default() }),
        on_start: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| bt.release_blocked(c.unit))),
        on_end: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| bt.release_blocked(c.unit))),
        on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| splash_heal(bt, c.unit, c.target, hs2, sn))),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, None, vec![(S2, s2)]);
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.attacker != Some(unit) || !b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) { return; }
                if b2.units[unit].skill.as_ref().map(|s| s.id == "skchr_taraxa_1").unwrap_or(false) { todo!("taraxa S1 target pick"); }
                if !skill_on(b2, unit, S2) { return; }
                let keys = b2.units[unit].range_keys.clone();
                let injured = b2.injured_allies_in_keys(&keys, unit, false);
                let first = injured.first().copied();
                let mut targets = vec![];
                if let Some(f) = first { targets.push(f); }
                // 12-20: the most injured airborne ally (then deploy order), herself eligible
                let mut cands: Vec<(UId, f64, f64)> = vec![];
                for a in allies_in_grid_of(b2, unit, None) { if Some(a) != first && airborne(b2, a) { cands.push((a, b2.units[a].hp_ratio(), b2.units[a].deploy_seq as f64)); } }
                cands.sort_by(|x, y| crate::sim::queries::js_chain(&[x.1 - y.1, x.2 - y.2]));
                let extra = cands.first().map(|x| x.0);
                if let Some(e) = extra { targets.push(e); }
                if !targets.is_empty() { c.targets = targets; }
            }), 0.0, Owner::Unit(unit), false);
            if !(resist > 0.0) && !(block > 0.0) { return; }
            let key = format!("taraxa:block:{}", bt.units[unit].id);
            bt.every(0.25, Rc::new(move |b2: &mut Battle, _s: &SchedRef| {
                if !up(b2, unit) { return; }
                for a in allies_in_grid_of(b2, unit, None) {
                    if !airborne(b2, a) { continue; }
                    if resist > 0.0 { hold_protect(b2, a, resist, 0.5, Some(unit)); }
                    if block > 0.0 {
                        let mut bs = BuffSpec::new(&key); bs.mods = Some(mods(&[("blockCnt", block)])); bs.duration = Some(0.5); bs.refresh = Some(Refresh::Replace); bs.source = Some(unit); bs.tags = vec!["talent".into()];
                        b2.add_buff(a, bs);
                    }
                }
            }), Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}
