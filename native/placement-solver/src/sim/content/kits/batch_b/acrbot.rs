//! ver-acrbot.js — “暴躁铁皮” (char_618_acrbot): S1 (bot loadout: cleanse + 异常 immunity, swings at allies in range;
//! trigger DEFAULT); talents 荒蛮之心 (death burst) / chief (range, block); module UNY-X (damage from blocked enemies
//! ×damage_scale). Every attack takes up to her block count of targets (trait hitAllBlocked, GitHub #960); during S1 the
//! swing adds the other allies in range after the enemies, nearest first (ties by id), up to the same count.
use super::{allies_in_grid_of, force_attack, mods, skill_on};
use crate::sim::attack::DmgOpts;
use crate::sim::content::kits::{bat_mod, desc_of, num, pos_dur, rec_bb, selected_skill_id, skill_rec, stat_buff, talent_bb, trait_bb};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use std::rc::Rc;

const S1: &str = "skchr_acrbot_1";
/// tier6.js ABNORMAL
pub const ABNORMAL: [&str; 14] = ["stun", "freeze", "cold", "sleep", "silence", "fear", "attract", "tremble", "bind", "levitate", "disarm", "palsy", "sluggish", "slow"];
/// tier6.js cleanseAbnormal(battle, u)
pub fn cleanse_abnormal(b: &mut Battle, u: UId) -> usize {
    let mut n = 0;
    for bf in b.units[u].buffs.clone() {
        let st = bf.borrow().status.clone();
        if let Some(s) = st { if ABNORMAL.contains(&s.as_str()) { b.remove_buff_key(u, &s); n += 1; } }
    }
    n
}

/// swingCount(unit): targets one swing of hers takes (ai.js targetCount for a hitAllBlocked profile)
fn swing_count(b: &mut Battle, unit: UId) -> usize {
    let (blk, mt) = { let s = b.units[unit].s(); (s.block_cnt, s.max_targets) };
    let mt = if mt.is_nan() { 0.0 } else { mt }; // `unit.s.maxTargets || 0`
    crate::jsmath::max(1.0, (crate::jsmath::max(1.0, blk.floor()) + mt).floor()) as usize
}
/// alliesNear(battle, unit, taken): the other allies in her range, nearest first (ties by id), not already in `taken`
fn allies_near(b: &mut Battle, unit: UId, taken: &[UId]) -> Vec<UId> {
    let mut list: Vec<UId> = allies_in_grid_of(b, unit, None).into_iter().filter(|&a| a != unit && b.units[a].alive && !taken.contains(&a)).collect();
    let (ux, uy) = (b.units[unit].x, b.units[unit].y);
    let key: Vec<(UId, f64, f64)> = list.iter().map(|&a| (a, crate::detmath::hypot(b.units[a].x - ux, b.units[a].y - uy), b.units[a].id as f64)).collect();
    list.sort_by(|x, y| {
        let (kx, ky) = (key.iter().find(|k| k.0 == *x).unwrap(), key.iter().find(|k| k.0 == *y).unwrap());
        let d = kx.1 - ky.1;
        let d = if d != 0.0 && !d.is_nan() { d } else { kx.2 - ky.2 };
        if d < 0.0 { std::cmp::Ordering::Less } else if d > 0.0 { std::cmp::Ordering::Greater } else { std::cmp::Ordering::Equal }
    });
    list
}

pub fn acrbot(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S1) { todo!("acrbot skill {:?}", sid); }
    let (t0, t1) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let tb = trait_bb(&chess);
    let rec = skill_rec(&chess, S1); let sbb = rec_bb(rec.as_ref());
    let s1 = SkillSpec {
        id: Some(S1.into()), kind: Some("duration".into()), duration: pos_dur(rec.as_ref()),
        // 技能开启 with an enemy in range — the basic strategy, DEFAULT — not the data's TAKE_DAMAGE row (JS round 92)
        trigger_rule: Some("DEFAULT".into()),
        mods: Some(mods(&[("batPct", bat_mod(sbb.get("base_attack_time"), &chess, &desc_of(rec.as_ref()))), ("atkPct", num(sbb.get("atk"), 0.0)), ("hpPct", num(sbb.get("max_hp"), 0.0))])),
        on_start: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| { cleanse_abnormal(bt, c.unit); })),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, None, vec![(S1, s1)]);
    let (ext, blk) = (num(t1.get("ability_range_forward_extend"), 0.0), num(t1.get("block_cnt"), 0.0));
    let cut_key = tb.get("damage_scale").filter(|x| !x.is_null()).is_some();
    let cut = num(tb.get("damage_scale"), 0.0);
    let (scale, stun, radius) = (num(t0.get("atk_scale"), 1.0), num(t0.get("stun"), 0.0), num(t0.get("projectile_range"), 1.7));
    Kit {
        skill,
        trait_: Some(ProfileOv { hit_all_blocked: Some(true), ..Default::default() }),
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            stat_buff(bt, unit, "acrbot:chief", mods(&[("rangeExtend", ext), ("blockCnt", blk)]));
            if cut_key && cut > 0.0 && cut < 1.0 {
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.target != Some(unit) { return; }
                    let d = match &c.info { Some(d) => d.clone(), None => return };
                    let s = match c.source { Some(s) => s, None => return };
                    if !b2.units[unit].blocking.contains(&s) { return; }
                    d.borrow_mut().mul *= cut;
                }), 0.0, Owner::Unit(unit), false);
            }
            bt.on("beforeStatus", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.target != Some(unit) || !skill_on(b2, unit, S1) { return; }
                if c.status.as_deref().map(|s| ABNORMAL.contains(&s)).unwrap_or(false) { c.cancel = true; }
            }), 0.0, Owner::Unit(unit), false);
            bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.attacker != Some(unit) || !skill_on(b2, unit, S1) { return; }
                let n = swing_count(b2, unit);
                let mut next: Vec<UId> = vec![];
                for &t in c.targets.iter() { if t != unit && b2.units[t].alive && !next.contains(&t) { next.push(t); } }
                for a in allies_near(b2, unit, &next) { if next.len() >= n { break; } next.push(a); }
                if !next.is_empty() { next.truncate(n); c.targets = next; }
            }), 0.0, Owner::Unit(unit), false);
            bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                if !b2.units[unit].alive || !b2.units[unit].deployed || b2.units[unit].atk_cd != 0.0 || !b2.units[unit].can_act() || b2.units[unit].s().flags.has("disarm") { return; }
                if !skill_on(b2, unit, S1) { return; }
                let mut allies = allies_near(b2, unit, &[]);
                let n = swing_count(b2, unit);
                allies.truncate(n);
                if allies.is_empty() { return; }
                if force_attack(b2, unit, Some(allies), false) { let iv = b2.units[unit].s().interval; b2.units[unit].atk_cd = iv; }
            }), 0.0, Owner::Unit(unit), false);
            bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(unit) || c.reason.as_deref() != Some("killed") { return; }
                let amount = b2.units[unit].s().atk * scale;
                let (x, y) = (b2.units[unit].x, b2.units[unit].y);
                for e in b2.foes_in_radius(x, y, radius, true) {
                    b2.deal_damage_req(Some(unit), Some(unit), e, DmgOpts { amount, typ: "arts".into(), is_skill: true, tags: vec!["skill".into()], ..Default::default() }, None);
                    if b2.units[e].alive && stun > 0.0 { b2.apply_status(e, "stun", StatusOpts { duration: Some(stun), source: Some(unit), ..Default::default() }); }
                }
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}
