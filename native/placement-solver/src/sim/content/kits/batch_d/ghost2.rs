//! kits/ops/chess_char_5_13-ghost2.js — 归溟幽灵鲨 (char_1023_ghost2), tier 5 (shared/tier5.js conventions).
#![allow(unused_imports)]
use super::*;
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::json;
use std::rc::Rc;

const AURA_IV: f64 = 0.25;
const AURA_DUR: f64 = 0.5;

/// tier5 isAbyssal(u): groupId 'abyssal' or the ABYSSAL charIds (abyssalOf(): version data, so ABYSSAL_VERSION with 安哲拉)
fn is_abyssal5(b: &Battle, u: UId) -> bool {
    const ABYSSAL: [&str; 6] = ["char_143_ghost", "char_263_skadi", "char_474_glady", "char_4145_ulpia", "char_1023_ghost2", "char_218_cuttle"];
    let d = match &b.units[u].def { Def::Op(d) => d, _ => return false };
    d.raw.get("groupId").and_then(|g| g.as_str()) == Some("abyssal") || d.v.get("charId").or(d.raw.get("charId")).and_then(|c| c.as_str()).map(|c| ABYSSAL.contains(&c)).unwrap_or(false)
}
fn doll(b: &Battle, x: UId) -> bool { crate::jsv::truthy(b.units[x].mem.get(crate::sim::professions::TRAIT_DOLL)) }
fn switching(b: &Battle, x: UId) -> bool { crate::jsv::truthy(b.units[x].mem.get("_trait_dollSwitching")) }

/// 5_13 归溟幽灵鲨 (dollkeeper): S2 生存的渴望 (不死 while it runs, the 替身 at its end), 拥抱自我 (替身 slow + arts aura),
/// 阿戈尔的深邃 (Abyssal Hunters max HP), modules (替身 ATK / max HP); kit trait dollNoAttack. S1 / S3 are todo (no record
/// selects them).
pub fn ghost2(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let bb = sel_bb(b, u);
    let sid = selected5(b, u, &chess);
    if sid.as_deref() == Some("skchr_ghost2_1") || sid.as_deref() == Some("skchr_ghost2_3") { todo!("ghost2 skill {:?}", sid); }
    let (t0, t1, tb) = (talent5(&chess, 0), talent5(&chess, 1), trait_bb5(&chess));
    let around: Grid = grid_v(chess.get("trait").and_then(|t| t.get("rangeGrid")).filter(|x| !x.is_null()))
        .unwrap_or_else(|| vec![(1.0, -1.0), (1.0, 0.0), (1.0, 1.0), (0.0, -1.0), (0.0, 0.0), (0.0, 1.0), (-1.0, -1.0), (-1.0, 0.0), (-1.0, 1.0)]);
    let sk = SkillSpec {
        kind: Some("duration".into()),
        mods: Some(mods5(&[("atkPct", num5(bb.get("atk"), 0.0)), ("aspd", num5(bb.get("attack_speed"), 0.0))])),
        // "技能结束后立刻切换为<替身>": not when it ended with her (death) or by her switch, or she already is one
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            if c.reason == "death" || c.reason == "substitute" || !bt.units[unit].alive || !bt.units[unit].deployed || doll(bt, unit) { return; }
            let mut cx = Ctx { unit: Some(unit), reason: Some("skill".into()), ..Default::default() };
            cx.extra.insert("done".into(), json!(false));
            bt.emit("dollSwitch", &mut cx);
        })),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, Some(sk), vec![]);
    let (slow, scale) = (num5(t0.get("move_speed"), 0.0), num5(t0.get("atk_scale"), 0.0));
    let abyss_hp = num5(t1.get("max_hp"), 0.0);
    let (hp_up, atk) = (num5(tb.get("max_hp"), 0.0), num5(tb.get("atk"), 0.0));
    let s2 = sid.is_none() || sid.as_deref() == Some("skchr_ghost2_2");
    let (g1, g2) = (around.clone(), around);
    Kit {
        skill,
        trait_: Some(ProfileOv { doll_no_attack: Some(true), ..Default::default() }),
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 拥抱自我 (the 替身 fighting: not during a switch animation)
                let g = g1.clone();
                while_on(bt, unit, AURA_IV, Rc::new(move |b2: &mut Battle| {
                    if !doll(b2, unit) || switching(b2, unit) || slow == 0.0 || slow.is_nan() { return; }
                    for e in b2.units_in_grid(unit, &g, Side::Enemy) {
                        if !b2.units[e].is_flying() { b2.add_buff(e, timed("ghost2:embrace", AURA_DUR, vec![("moveMul".into(), crate::jsmath::max(0.0, 1.0 + slow))])); }
                    }
                }));
                let g = g2.clone();
                while_on(bt, unit, 1.0, Rc::new(move |b2: &mut Battle| {
                    if !doll(b2, unit) || switching(b2, unit) || !(scale > 0.0) { return; }
                    for e in b2.units_in_grid(unit, &g, Side::Enemy) {
                        if !b2.units[e].is_flying() {
                            let a = b2.units[unit].s().atk;
                            b2.deal_damage(Some(unit), e, DmgOpts { amount: a * scale, typ: "arts".into(), tags: vec!["talent".into(), "embrace".into()], ..Default::default() });
                        }
                    }
                }));
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 阿戈尔的深邃
                if abyss_hp == 0.0 || abyss_hp.is_nan() { return; }
                bt.on("battleStart", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                    let list = match b2.units[unit].player { Some(p) => b2.players[p].units.clone(), None => vec![] };
                    for a in list {
                        if is_op(b2, a) && is_abyssal5(b2, a) {
                            let mut bs = BuffSpec::new("ghost2:abyss"); bs.mods = Some(vec![("hpPct".into(), abyss_hp)]); bs.persist = true; bs.allow_dead = true;
                            b2.add_buff(a, bs);
                        }
                    }
                }), 0.0, Owner::Unit(unit), false);
            }),
        ],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            // S2: HP never below 1 while it runs
            if s2 {
                bt.on("fatal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.unit == Some(unit) && sk_active(b2, unit) { c.extra.insert("prevented".into(), json!(true)); }
                }), 10.0, Owner::Unit(unit), false);
            }
            if hp_up != 0.0 && !hp_up.is_nan() { // PUM-Y: 替身…生命值提升
                while_on(bt, unit, 0.2, Rc::new(move |b2: &mut Battle| { if doll(b2, unit) { b2.add_buff(unit, timed("ghost2:moduleY", 0.3, vec![("hpPct".into(), hp_up)])); } }));
            }
            if atk != 0.0 && !atk.is_nan() {
                while_on(bt, unit, 0.2, Rc::new(move |b2: &mut Battle| { if doll(b2, unit) { b2.add_buff(unit, timed("ghost2:module", 0.3, vec![("atkPct".into(), atk)])); } }));
            }
        })),
        ..Default::default()
    }
}
