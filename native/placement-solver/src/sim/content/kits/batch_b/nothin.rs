//! ver-nothin.js — 乌有 (char_455_nothin): S2 (bot loadout: toggle, one random branch); talent ambush (the first hit after
//! `delay` s without one ×atk_scale + stun).
use super::mods;
use crate::sim::content::kits::{is_main_hit, num, on_hit_by, rec_bb, selected_skill_id, skill_rec, stat_buff, talent_bb, up};
use crate::sim::content::Kit;
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::{json, Value};
use std::rc::Rc;

const S1: &str = "skchr_nothin_1";
const S2: &str = "skchr_nothin_2";

pub fn nothin(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S2) { todo!("nothin skill {:?}", sid); }
    let t0 = talent_bb(&chess, 0);
    let (delay, ambush, stun) = (num(t0.get("delay"), 0.0), num(t0.get("atk_scale"), 1.0), num(t0.get("stun"), 0.0));
    let s1 = rec_bb(skill_rec(&chess, S1).as_ref());
    let s2 = rec_bb(skill_rec(&chess, S2).as_ref());
    let selected = chess.get("skill").and_then(|s| s.get("skillId")).and_then(|x| x.as_str()).map(|s| s.to_string()).or(sid.clone());
    let (aspd, prob, blk) = (num(s2.get("attack_speed"), 0.0), num(s2.get("prob"), 0.0), num(s2.get("block_cnt"), 0.0));
    let sk2 = SkillSpec {
        kind: Some("toggle".into()),
        mods: Some(mods(&[("atkPct", num(s2.get("atk"), 0.0))])),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let roll = bt.rng.int(3.0);
            bt.units[unit].mem.insert("nothinBranch".into(), json!(roll));
            if roll == 1.0 { let mut bs = BuffSpec::new("nothin:branch"); bs.mods = Some(mods(&[("aspd", aspd)])); bs.source = Some(unit); bt.add_buff(unit, bs); }
            else if roll == 2.0 { let mut bs = BuffSpec::new("nothin:branch"); bs.mods = Some(mods(&[("dodgePhys", prob), ("blockCnt", blk)])); bs.source = Some(unit); bt.add_buff(unit, bs); }
        })),
        on_end: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| {
            bt.units[c.unit].mem.insert("nothinBranch".into(), Value::Null);
            bt.remove_buff_key(c.unit, "nothin:branch");
        })),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, None, vec![(S2, sk2)]);
    let s1_block = num(s1.get("block_cnt"), 0.0);
    let slow = num(s2.get("nothin_s_2[a][attack_speed_down].attack_speed"), 0.0);
    let slow_dur = num(s2.get("nothin_s_2[a][attack_speed_down].duration"), 0.0);
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if selected.as_deref() == Some(S1) && s1_block != 0.0 { stat_buff(bt, unit, "nothin:block", mods(&[("blockCnt", s1_block)])); }
            bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { let t = b2.time; b2.units[unit].mem.insert("nothinAt".into(), json!(t)); } }), 0.0, Owner::Unit(unit), false);
            bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.attacker != Some(unit) { return; }
                let at = b2.units[unit].mem.get("nothinAt").and_then(|x| x.as_f64()).unwrap_or(b2.time);
                let v = delay > 0.0 && b2.time - at >= delay - 1e-9;
                b2.units[unit].mem.insert("nothinAmbush".into(), json!(v));
            }), 0.0, Owner::Unit(unit), false);
            on_hit_by(bt, unit, Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let d = c.info.clone().unwrap(); let t = c.target.unwrap();
                if !is_main_hit(&d.borrow()) { return; }
                if b2.units[unit].mem.get("nothinAmbush").and_then(|x| x.as_bool()).unwrap_or(false) {
                    if ambush != 1.0 { d.borrow_mut().amount *= ambush; } // 攻击力提升至 atk_scale, before DEF
                    if stun > 0.0 && b2.units[t].alive { b2.apply_status(t, "stun", StatusOpts { duration: Some(stun), source: Some(unit), ..Default::default() }); }
                    b2.units[unit].mem.insert("nothinAmbush".into(), json!(false));
                }
                let now = b2.time;
                b2.units[unit].mem.insert("nothinAt".into(), json!(now));
            }), 0.0);
            if slow != 0.0 && slow_dur > 0.0 {
                on_hit_by(bt, unit, Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let d = c.info.clone().unwrap(); let t = c.target.unwrap();
                    let on = b2.units[unit].skill.as_ref().map(|s| s.id == S2 && s.active).unwrap_or(false);
                    if !on || b2.units[unit].mem.get("nothinBranch").and_then(|x| x.as_f64()) != Some(0.0) { return; }
                    if !is_main_hit(&d.borrow()) || !b2.units[t].alive { return; }
                    let mut bs = BuffSpec::new("nothin:slow"); bs.mods = Some(mods(&[("aspd", slow)])); bs.duration = Some(slow_dur); bs.refresh = Some(Refresh::Replace); bs.source = Some(unit);
                    b2.add_buff(t, bs);
                }), 0.0);
            }
            if selected.as_deref() != Some(S1) { return; }
            let _ = up;
            todo!("nothin S1 hp trigger");
        })),
        ..Default::default()
    }
}
