//! op-haruka.js — 遥 (char_4202_haruka): S2 幽隙栖萤 (bot loadout: heal attack, more targets / bubbles, the 2nd+ use endless
//! with ATK, every heal of hers splashes arts damage); talents 浮光泡影 (bubbles: 庇护, break after a hit → T2 heal / SP) /
//! 扶摇花火; trait (BLS-Y attack targets).
use super::{ally_selectable, mods, skill_on};
use crate::sim::attack::{DmgOpts, HealOpts};
use crate::sim::content::kits::{give_sp, num, rec_bb, selected_skill_id, skill_rec, talent_bb, trait_bb, up};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::professions::Heal;
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use serde_json::{json, Value};
use std::rc::Rc;

const S1: &str = "skchr_haruka_1";
const S2: &str = "skchr_haruka_2";
const S3: &str = "skchr_haruka_3";
pub const BUBBLE: &str = "haruka:bubble";
const BREAK_DELAY: f64 = 0.5;
const S2_RADIUS: f64 = 1.7;

/// bubbleCands(battle, by, keys, except): no bubble yet, not 孤立; the lowest HP share first
fn bubble_cands(b: &mut Battle, by: UId, keys: &[i32], except: Option<UId>) -> Vec<UId> {
    let mut out = vec![];
    for a in b.ally_units.clone() {
        { let x = &b.units[a]; if !x.alive || !x.deployed || x.hidden || x.kind == Kind::Device || Some(a) == except || !keys.contains(&(x.tile_r * COLS + x.tile_c)) || x.find_buff(BUBBLE).is_some() { continue; } }
        if ally_selectable(b, a, by) { out.push(a); }
    }
    let mut keyed: Vec<(UId, f64, f64, f64)> = out.iter().map(|&a| (a, b.units[a].hp_ratio(), b.units[a].deploy_seq as f64, b.units[a].id as f64)).collect();
    keyed.sort_by(|x, y| crate::sim::queries::js_chain(&[x.1 - y.1, x.2 - y.2, x.3 - y.3]));
    keyed.into_iter().map(|x| x.0).collect()
}

#[derive(Clone, Copy)]
struct P { shelter: f64, s3_scale: f64, bubbles: f64, s2_add: f64, t2_heal: f64, t2_prob: f64, t2_sp: f64 }
impl P {
    fn grant_count(&self, b: &Battle, u: UId) -> f64 { self.bubbles + if skill_on(b, u, S2) { crate::jsmath::max(0.0, self.s2_add) } else { 0.0 } }
    fn shelter_now(&self, b: &Battle, u: UId) -> f64 { self.shelter * if skill_on(b, u, S3) { self.s3_scale } else { 1.0 } }
}
/// bubble(battle, u, a)
fn bubble(b: &mut Battle, p: P, u: UId, a: UId) {
    let v = p.shelter_now(b, u);
    let atk = b.units[u].s().atk;
    let mut bs = BuffSpec::new(BUBBLE); bs.source = Some(u); bs.visible = true; bs.mods = Some(mods(&[("physTakenMul", 1.0 - v), ("artsTakenMul", 1.0 - v)])); bs.tags = vec!["talent".into()];
    for (k, x) in [("v", json!(v)), ("atk", json!(atk)), ("heal", json!(p.t2_heal)), ("prob", json!(p.t2_prob)), ("sp", json!(p.t2_sp)), ("boom", json!(false))] { bs.data.insert(k.into(), x); }
    b.add_buff(a, bs);
}
/// grant(battle, u): up to grantCount allies of her current range; how many got one
fn grant(b: &mut Battle, p: P, u: UId) -> f64 {
    let keys = b.units[u].range_keys.clone();
    let list = bubble_cands(b, u, &keys, None);
    let n = crate::jsmath::min(p.grant_count(b, u), list.len() as f64);
    let mut i = 0.0;
    while i < n { bubble(b, p, u, list[i as usize]); i += 1.0; }
    n
}
/// burst(battle, u, a, buff): the break — T2's heal and SP (S1's next bubble)
fn burst(b: &mut Battle, u: UId, a: UId, buff: &BuffRef) {
    b.remove_buff(a, buff);
    let d = buff.borrow().data.clone();
    let g = |k: &str| d.get(k).and_then(|x| x.as_f64()).unwrap_or(f64::NAN);
    let (heal, atk, prob, sp) = (g("heal"), g("atk"), g("prob"), g("sp"));
    if heal > 0.0 {
        b.heal(u, a, atk * heal, HealOpts::default());
        if prob > 0.0 && sp > 0.0 && b.rng.chance(prob) { give_sp(b, a, sp, "talent"); }
    }
    if skill_on(b, u, S1) && up(b, u) { todo!("haruka S1 bubble hand-over"); }
}

pub fn haruka(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S2) { todo!("haruka skill {:?}", sid); }
    let tb = trait_bb(&chess);
    let (t1, t2) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let s2 = skill_rec(&chess, S2);
    let b2 = rec_bb(s2.as_ref());
    let b3 = rec_bb(skill_rec(&chess, S3).as_ref());
    let atk_targets = crate::jsmath::max(1.0, num(tb.get("attack@max_target"), 1.0).floor());
    let heal_targets = crate::jsmath::max(1.0, num(tb.get("attack@max_target_heal"), 1.0).floor());
    let heal_scale = num(tb.get("heal_scale"), 0.75);
    let heal_attack = move |n: f64| ProfileOv {
        dmg_type: Some("heal".into()), heal: Some(Some(if n > 1.0 { Heal { mode: "multi".into(), count: n, ..Default::default() } } else { Heal { mode: "single".into(), ..Default::default() } })),
        heal_scale: Some(heal_scale), max_targets: Some(n), projectile: Some("none".into()), ..Default::default()
    };
    let p = P {
        shelter: num(t1.get("damage_resistance"), 0.3), s3_scale: num(b3.get("damage_resistance_scale"), 1.0),
        bubbles: crate::jsmath::max(1.0, num(t1.get("max_target_shield"), 1.0).floor()), s2_add: num(b2.get("max_target_shield_add"), 0.0).floor(),
        t2_heal: num(t2.get("heal_scale"), 0.0), t2_prob: num(t2.get("prob"), 0.0), t2_sp: num(t2.get("sp"), 0.0),
    };
    let break_delay = num(t1.get("interval"), BREAK_DELAY);
    let (s2_atk, s2_first) = (num(b2.get("atk"), 0.0), num(b2.get("haruka_s_2[first].atk"), 0.0));
    let s2_dur = s2.as_ref().and_then(|r| r.get("duration")).cloned();
    let sk2 = SkillSpec {
        kind: Some("duration".into()), attack: Some(heal_attack(heal_targets + crate::jsmath::max(0.0, num(b2.get("attack@max_target_heal_add"), 0.0).floor()))), ally_targets: Some(false),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let uses = num(bt.units[unit].mem.get("harukaS2Uses"), 0.0) + 1.0;
            bt.units[unit].mem.insert("harukaS2Uses".into(), json!(uses));
            let endless = uses >= 2.0;
            bt.units[unit].mem.insert("harukaS2Endless".into(), json!(endless));
            let atk = if endless { s2_atk } else { s2_first };
            if atk != 0.0 { let mut bs = BuffSpec::new("haruka:s2:atk"); bs.mods = Some(mods(&[("atkPct", atk)])); bs.tags = vec!["skill".into()]; bt.add_buff(unit, bs); }
        })),
        on_tick: Some({ let s2_dur = s2_dur.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            if bt.units[unit].mem.get("harukaS2Endless").and_then(|x| x.as_bool()) != Some(true) { return; }
            let sk = bt.units[unit].skill.as_mut().unwrap();
            // s2?.duration ?? skill.duration
            let d = match &s2_dur { Some(Value::Null) | None => sk.duration, Some(v) => v.as_f64().unwrap_or(f64::NAN) };
            sk.time_left = crate::jsmath::max(sk.time_left, d);
        }) }),
        on_end: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| {
            bt.remove_buff_key(c.unit, "haruka:s2:atk");
            bt.units[c.unit].mem.insert("harukaS2Endless".into(), json!(false));
        })),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, None, vec![(S2, sk2)]);
    let (scale_x, nx, rx) = (num(b2.get("atk_scale_extra"), 0.0), crate::jsmath::max(0.0, num(b2.get("max_target_extra"), 0.0).floor()), num(b2.get("ability_range_radius"), S2_RADIUS));
    Kit {
        skill,
        trait_: if atk_targets > 1.0 { Some(ProfileOv { max_targets: Some(atk_targets), ..Default::default() }) } else { None },
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 浮光泡影
                bt.on("attack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.attacker == Some(unit) && up(b2, unit) { grant(b2, p, unit); } }), 0.0, Owner::Unit(unit), false);
                bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                    if !up(b2, unit) || !b2.units[unit].can_act() || b2.units[unit].s().flags.has("disarm") || b2.units[unit].atk_cd > 0.0 { return; }
                    if b2.units[unit].mem.get("_hadTarget").and_then(|x| x.as_bool()) != Some(false) { return; }
                    if grant(b2, p, unit) > 0.0 { let iv = b2.units[unit].s().interval; b2.units[unit].atk_cd = crate::jsmath::max(b2.units[unit].atk_cd, iv); }
                }), 0.0, Owner::Unit(unit), false);
                bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let a = match c.target { Some(a) if b2.units[a].side == Side::Ally => a, _ => return };
                    let src = match c.source { Some(s) if b2.units[s].side == Side::Enemy => s, _ => return };
                    if !(c.amount > 0.0) || c.extra.get("type").and_then(|x| x.as_str()) == Some("element") { return; }
                    let bf = match b2.units[a].find_buff(BUBBLE) { Some(x) if x.borrow().source == Some(unit) => x, _ => return };
                    if skill_on(b2, unit, S3) && up(b2, unit) { let _ = src; todo!("haruka S3 levitate"); }
                    if bf.borrow().data.get("boom").and_then(|x| x.as_bool()) == Some(true) { return; }
                    bf.borrow_mut().data.insert("boom".into(), json!(true));
                    b2.after(break_delay, Rc::new(move |b3: &mut Battle, _s: &SchedRef| {
                        if b3.units[a].alive && b3.units[a].find_buff(BUBBLE).map(|x| Rc::ptr_eq(&x, &bf)).unwrap_or(false) { burst(b3, unit, a, &bf); }
                    }), Owner::Unit(a), false);
                }), 0.0, Owner::Unit(unit), false);
                bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.unit == Some(unit) { b2.units[unit].mem.insert("harukaS2Uses".into(), json!(0)); b2.units[unit].mem.insert("harukaS2Endless".into(), json!(false)); }
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 幽隙栖萤
                if bt.units[unit].skill.as_ref().map(|s| s.id != S2).unwrap_or(true) { return; }
                // a self-heal (opts.self: 汲取者之喙 / 之镰's lifesteal) is no heal of hers (JS 5881e607, the owner's rule of 2026-12-02;
                // counted, it was a heal → damage → lifesteal → heal cascade only the hook depth guard ended)
                // SH_DEV_FIXES=haruka (upstream f5135bb3, round 96 §37.427, GitHub #1019 group 3): only 汲取者之喙's lifesteal
                // (opts.lifesteal [ASSUMED upstream]) is left out; her other heals of herself (opts.self) splash. Off = 5881e607's
                // rule above: every self-heal left out.
                let skip_key = if crate::devfix::on(crate::devfix::HARUKA) { "lifesteal" } else { "self" };
                bt.on("heal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) || c.extra.get("regen").and_then(|x| x.as_bool()) == Some(true) || c.extra.get(skip_key).and_then(|x| x.as_bool()) == Some(true) || !skill_on(b2, unit, S2) || !(c.amount > 0.0) || !(scale_x > 0.0) || nx == 0.0 { return; }
                    let t = c.target.unwrap();
                    let (tx, ty) = (b2.units[t].x, b2.units[t].y);
                    let foes = b2.foes_in_radius(tx, ty, rx, false);
                    let mut keyed: Vec<(UId, f64, f64)> = foes.iter().map(|&e| (e, crate::detmath::hypot(b2.units[e].x - tx, b2.units[e].y - ty), b2.units[e].spawn_seq as f64)).collect();
                    keyed.sort_by(|x, y| crate::sim::queries::js_chain(&[x.1 - y.1, x.2 - y.2]));
                    let amount = c.amount * scale_x;
                    for (e, _, _) in keyed.into_iter().take(nx as usize) {
                        b2.deal_damage(Some(unit), e, DmgOpts { amount, typ: "arts".into(), is_skill: true, tags: vec!["skill".into(), "haruka:s2".into()], ..Default::default() });
                    }
                }), -1000.0, Owner::Unit(unit), false);
            }),
        ],
        ..Default::default()
    }
}
