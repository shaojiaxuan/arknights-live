//! kits/ops chess_char_1_02 yak (角峰), 1_04 udflow (深巡), 1_15 pithst (盟约·辅助干员, tier6 helpers), 1_18 utage (宴).
use super::super::{num, select_spec, stat_buff, talent_bb, up, on_hit_by, on_hit_on, body_in_range};
use super::{n3, need_skill, sel_bb, tbb};
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::professions::OnHitStatus;
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::Value;
use std::rc::Rc;

/// 1_02 角峰: S2 抗寒体质 (HP / DEF / RES ×), talent 雪原卫士 RES +flat
pub fn yak(b: &mut Battle, u: UId) -> Kit {
    need_skill(b, u, "yak", &["skchr_yak_2"]);
    let chess = b.units[u].def.op().raw.clone();
    let bb = sel_bb(b, u);
    let sk = SkillSpec { kind: Some("duration".into()), mods: Some(vec![("hpPct".into(), num(bb.get("max_hp"), 0.0)), ("defPct".into(), num(bb.get("def"), 0.0)),
        ("resMul".into(), 1.0 + num(bb.get("magic_resistance"), 0.0))]), ..Default::default() };
    let skill = select_spec(b, u, Some(sk), vec![]);
    let res = num(talent_bb(&chess, 0).get("magic_resistance"), 0.0);
    Kit {
        skill,
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| { stat_buff(bt, unit, "talent:yak", vec![("resFlat".into(), res)]); })],
        ..Default::default()
    }
}

/// tier1.js installReveal(battle, unit, interval)
fn install_reveal(b: &mut Battle, unit: UId, interval: f64) {
    b.every(interval, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
        if !up(bt, unit) { return; }
        let keys = bt.units[unit].range_keys.clone();
        let mut __li = 0usize;
        while __li < bt.enemies.len() { let e = bt.enemies[__li]; __li += 1;
            if !bt.units[e].alive || bt.units[e].hidden || !bt.units[e].s().flags.has("stealth") || !body_in_range(bt, e, &keys) { continue; }
            bt.apply_status(e, "reveal", StatusOpts { duration: Some(interval + 0.1), source: Some(unit), ..Default::default() });
        }
    }), Owner::Unit(unit), false);
}

/// 1_04 深巡: S2 行动能力剥夺 (line range, ATK / ASPD, pierce + 停顿), 细胞活性抑制剂 arts DoT, SPT-X reveal
pub fn udflow(b: &mut Battle, u: UId) -> Kit {
    need_skill(b, u, "udflow", &["skchr_udflow_2"]);
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let bb = sel_bb(b, u);
    let t = talent_bb(&chess, 0);
    let sk = SkillSpec {
        kind: Some("duration".into()), mods: Some(vec![("atkPct".into(), num(bb.get("atk"), 0.0)), ("aspd".into(), num(bb.get("attack_speed"), 0.0))]),
        targeting: Some(Targeting { range_grid: d.skill.as_ref().and_then(|s| s.range_grid.clone()), max_targets: Some(num(bb.get("attack@max_target"), 1.0)), ..Default::default() }),
        attack: Some(ProfileOv { on_hit_status: Some(OnHitStatus { key: "sluggish".into(), duration: num(bb.get("attack@sluggish"), 1.0), value: None }), ..Default::default() }),
        ..Default::default()
    };
    let skill = select_spec(b, u, Some(sk), vec![]);
    let (dur, iv, dmg, dmg_sea) = (num(t.get("duration"), 0.0), num(t.get("interval"), 1.0), num(t.get("damage"), 0.0), t.get("damage_seamonster").cloned());
    let reveal = chess.get("module").map(|m| crate::jsv::truthy(m.get("active"))).unwrap_or(false) && crate::jsv::truthy(chess.get("isGolden"));
    Kit {
        skill,
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            if !(dur > 0.0) || !(dmg > 0.0) { return; }
            let dmg_sea = dmg_sea.clone();
            bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let tg = match c.target { Some(t) => t, None => return };
                let is_attack = c.info.as_ref().map(|d| d.borrow().is_attack).unwrap_or(false);
                if c.source != Some(unit) || !is_attack || b2.units[tg].side != Side::Enemy || !b2.units[tg].alive { return; }
                let sea = match &b2.units[tg].def { Def::Enemy(ed) => ed.tags.iter().any(|x| x == "seamonster"), _ => false };
                let amount = if sea { num(dmg_sea.as_ref(), dmg * 2.0) } else { dmg };
                let mut bs = BuffSpec::new(&format!("udflow:dot:{}", b2.units[unit].id)); bs.duration = Some(dur); bs.interval = iv; bs.refresh = Some(Refresh::Extend);
                bs.source = Some(unit); bs.visible = false;
                bs.on_tick = Some(Rc::new(move |b3: &mut Battle, e: UId, _bf: &BuffRef, _dt: f64| {
                    b3.deal_damage(Some(unit), e, DmgOpts { amount, typ: "arts".into(), can_dodge: Some(false), tags: vec!["dot".into()], ..Default::default() });
                }));
                b2.add_buff(tg, bs);
            }), 0.0, Owner::Unit(unit), false);
        })],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| { if reveal { install_reveal(bt, unit, 0.2); } })),
        ..Default::default()
    }
}

/// 迭代元素's elements in application order
const PITHST_ELEMENTS: [&str; 3] = ["neural", "burn", "apoptosis"];
/// tier6 elementDmg(battle, src, tgt, el, amount, tags)
fn element_dmg(b: &mut Battle, src: UId, t: UId, el: &str, amount: f64, tags: &[&str]) -> f64 {
    if !(amount > 0.0) || !b.has_hp(t) { return 0.0; }
    b.deal_damage(Some(src), t, DmgOpts { typ: "element".into(), element: Some(el.into()), amount, tags: tags.iter().map(|s| s.to_string()).collect(), ..Default::default() })
}

/// 1_15 盟约·辅助干员: S1 战术咏唱·双型 (ASPD, targets), 迭代元素 (every damage she deals adds 神经 / 灼燃 / 凋亡), notBurst first
pub fn pithst(b: &mut Battle, u: UId) -> Kit {
    need_skill(b, u, "pithst", &["skchr_pithst_1"]);
    let bb = sel_bb(b, u);
    let t0 = tbb(b, u, 0);
    let ratio = n3(t0.get("ep_damage_ratio"), 0.0);
    let ratio_boss = n3(t0.get("ep_damage_ratio_boss"), ratio);
    let sk = SkillSpec {
        kind: Some("duration".into()), mods: Some(vec![("aspd".into(), n3(bb.get("attack_speed"), 0.0))]),
        targeting: Some(Targeting { max_targets: Some(crate::jsmath::max(1.0, n3(bb.get("attack@max_target"), 1.0).floor())), ..Default::default() }),
        ..Default::default()
    };
    let skill = select_spec(b, u, Some(sk), vec![]);
    Kit {
        skill,
        trait_: Some(ProfileOv { priority: Some("notBurst".into()), ..Default::default() }),
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if !(ratio > 0.0) { return; }
            bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let t = match c.target { Some(t) => t, None => return };
                if c.source != Some(unit) || b2.units[t].side != Side::Enemy || !b2.has_hp(t) || !(c.amount > 0.0) { return; }
                let ty = c.extra.get("type").and_then(|x| x.as_str()).unwrap_or("");
                if ty == "element" || ty == "elemental" || c.info.as_ref().map(|d| d.borrow().tags.iter().any(|x| x == "burst")).unwrap_or(false) { return; }
                let elite = { let x = &b2.units[t]; x.is_boss || matches!(&x.def, Def::Enemy(d) if d.rank == "ELITE" || d.rank == "BOSS") };
                let amount = b2.units[unit].s().atk * if elite { ratio_boss } else { ratio };
                for el in PITHST_ELEMENTS { element_dmg(b2, unit, t, el, amount, &["talent", "pithst"]); }
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}
/// tier1.js holdProtect(battle, target, value, duration, source): the shared 庇护 (strongest holds)
fn hold_protect(b: &mut Battle, target: UId, value: f64, duration: f64, source: Option<UId>) {
    if value > 0.0 { b.apply_strongest(target, "protect", duration, value, Rc::new(|v: Option<f64>| { let v = v.unwrap_or(0.0); Some(vec![("physTakenMul".into(), 1.0 - v), ("artsTakenMul".into(), 1.0 - v)]) }), source); }
}

/// 1_18 宴: S2 落地斩·破门 (on deploy: lose hp_ratio of HP, ATK +, arts attacks), 认真模式 (ASPD up as HP falls), module 庇护
pub fn utage(b: &mut Battle, u: UId) -> Kit {
    need_skill(b, u, "utage", &["skchr_utage_2"]);
    let chess = b.units[u].def.op().raw.clone();
    let bb = sel_bb(b, u);
    let t = talent_bb(&chess, 0);
    let hp_ratio = num(bb.get("hp_ratio"), 0.0);
    let sk = SkillSpec {
        kind: Some("duration".into()), activate_on_deploy: true, duration: Some(num(bb.get("duration"), 0.0)), sp_cost: Some(0.0), sp_type: Some("none".into()), trigger_rule: Some("NEVER".into()),
        mods: Some(vec![("atkPct".into(), num(bb.get("atk"), 0.0))]),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let loss = bt.units[unit].hp * hp_ratio;
            if loss > 0.0 && bt.units[unit].hp - loss >= 1.0 { bt.deal_hp_lose(unit, loss, Some(unit), vec![], false); }
        })),
        ..Default::default()
    };
    let skill = select_spec(b, u, Some(sk), vec![]);
    let (max_as, min_hp) = (num(t.get("min_attack_speed"), 0.0), num(t.get("min_hp_ratio"), 0.0));
    let has = |k: &str| t.get(k).map(|x| !x.is_null()).unwrap_or(false);
    let protect = if has("damage_resistance") && has("hp_ratio") { Some((num(t.get("damage_resistance"), 0.0), num(t.get("hp_ratio"), 0.0))) } else { None };
    Kit {
        skill,
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            on_hit_by(bt, unit, Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let d = match &c.info { Some(d) => d.clone(), None => return };
                let on = b2.units[unit].skill.as_ref().map(|s| s.id == "skchr_utage_2" && s.active).unwrap_or(false);
                let mut d = d.borrow_mut();
                if d.is_attack && d.typ == "phys" && on { d.typ = "arts".into(); }
            }), 0.0);
            if max_as > 0.0 && min_hp < 1.0 {
                bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                    if !up(b2, unit) { return; }
                    let hr = b2.units[unit].hp_ratio();
                    let v = max_as * crate::jsmath::max(0.0, crate::jsmath::min(1.0, (1.0 - hr) / (1.0 - min_hp)));
                    let cur = b2.units[unit].find_buff("utage:serious");
                    if let Some(c0) = &cur { if (c0.borrow().data.get("v").and_then(|x| x.as_f64()).unwrap_or(0.0) - v).abs() < 0.5 { return; } }
                    if v < 0.5 { if cur.is_some() { b2.remove_buff_key(unit, "utage:serious"); } return; }
                    let mut bs = BuffSpec::new("utage:serious"); bs.mods = Some(vec![("aspd".into(), v)]); bs.data.insert("v".into(), v.into()); bs.tags = vec!["talent".into()];
                    b2.add_buff(unit, bs);
                }), 0.0, Owner::Unit(unit), false);
            }
            if let Some((dr, below)) = protect {
                let keep: Rc<dyn Fn(&mut Battle)> = Rc::new(move |b2: &mut Battle| { if up(b2, unit) && b2.units[unit].hp_ratio() < below { hold_protect(b2, unit, dr, 1.5 * b2.dt, Some(unit)); } });
                let k1 = keep.clone();
                bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| k1(b2)), 0.0, Owner::Unit(unit), false);
                on_hit_on(bt, unit, Rc::new(move |b2: &mut Battle, _c: &mut Ctx| keep(b2)));
            }
        })],
        ..Default::default()
    }
}
