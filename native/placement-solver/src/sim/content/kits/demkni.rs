//! kits/ops/chess_char_5_11-demkni.js (kit key chess_char_5_11_a) — 塞雷娅 (char_202_demkni), tier 5: S3 钙质化 (allies in the
//! skill area heal per second; enemies there take arts ×damage_scale and move slower), T1 莱茵充能护服 (ATK / DEF stacks every
//! interval s on the field), T2 精神回复 (+SP to every ally she heals), modules GUA-X (heals on low-HP allies ×) / GUA-Y
//! (damage taken −), S1 急救 (the next attack heals an ally of the skill area at ≤ half HP). S2 is todo.
use super::num;
use crate::sim::content::Kit;
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::Value;
use std::cell::Cell;
use std::rc::Rc;

/// tier5 AURA_IV / AURA_DUR
const AURA_IV: f64 = 0.25;
const AURA_DUR: f64 = 0.5;
/// tier5 HALF_HP
const HALF_HP: f64 = 0.5;

fn talent5(chess: &Value, i: i64) -> Value {
    chess.get("talents").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|t| t.get("index").and_then(|x| x.as_i64()) == Some(i)).and_then(|t| t.get("bb").cloned())).unwrap_or(Value::Object(Default::default()))
}
/// tier5 on(u)
fn on(b: &Battle, u: UId) -> bool { let x = &b.units[u]; x.alive && x.deployed && !x.removed }

pub fn demkni(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let sid = super::selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_demkni_3") && sid.as_deref() != Some("skchr_demkni_1") { todo!("demkni skill {:?}", sid); }
    let bb = Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let (t0, t1, tb) = (talent5(&chess, 0), talent5(&chess, 1), super::trait_bb(&chess));
    let grid: Vec<(f64, f64)> = d.skill.as_ref().and_then(|s| s.range_grid.clone())
        .or_else(|| chess.get("skill").and_then(|s| s.get("rangeGrid")).and_then(|g| g.as_array()).map(|a| a.iter().map(|p| (p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0))).collect()))
        .unwrap_or(vec![(0.0, 0.0)]);
    // S1 急救 (AUTO; instant / charges): the next attack heals the lowest healable ally of the skill area at ≤ half HP
    // (trigger DEFAULT + allies, hpAtMost 0.5; a heal-mode attack override, no projectile)
    let s1 = SkillSpec {
        kind: Some(if d.skill.as_ref().map(|s| s.max_charges).unwrap_or(1.0) > 1.0 { "charges".into() } else { "instant".into() }),
        trigger_rule: Some("DEFAULT".into()), trigger_grid: Some(grid.clone()), trigger_allies: true, trigger_hp_at_most: Some(HALF_HP),
        targeting: Some(crate::sim::skills::Targeting { range_grid: Some(grid.clone()), ..Default::default() }),
        attack: Some(crate::sim::content::ProfileOv { dmg_type: Some("heal".into()), heal: Some(Some(crate::sim::professions::Heal { mode: "single".into(), hp_at_most: HALF_HP, ..Default::default() })),
            heal_scale: Some(num(bb.get("heal_scale"), 1.0)), projectile: Some("none".into()), ..Default::default() }),
        ..Default::default()
    };
    let healable = |b: &mut Battle, a: UId, unit: UId| b.units[a].kind != Kind::Device && (a == unit || !(b.units[a].s().flags.has("noHeal") || b.units[a].profile.as_ref().map(|p| p.no_heal).unwrap_or(false)));
    let (calc_acc, calc_aura) = (Rc::new(Cell::new(0.0)), Rc::new(Cell::new(0.0)));
    let (a1, u1, a2, u2) = (calc_acc.clone(), calc_aura.clone(), calc_acc.clone(), calc_aura.clone());
    let (arts_mul, move_mul, heal_scale) = (num(bb.get("demkni_s_3.damage_scale"), 1.0), crate::jsmath::max(0.0, 1.0 + num(bb.get("demkni_s_3.move_speed"), 0.0)), num(bb.get("attack@heal_scale"), 0.0));
    let s3 = SkillSpec {
        kind: Some("duration".into()),
        on_start: Some(Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| { a1.set(0.0); u1.set(AURA_IV); })),
        on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            u2.set(u2.get() + c.dt);
            if u2.get() >= AURA_IV - 1e-9 {
                u2.set(0.0);
                for e in bt.units_in_grid(unit, &grid, Side::Enemy) {
                    let mut bs = BuffSpec::new("saria:calcify"); bs.duration = Some(AURA_DUR); bs.visible = true; bs.mods = Some(vec![("artsTakenMul".into(), arts_mul), ("moveMul".into(), move_mul)]); bt.add_buff(e, bs);
                }
            }
            a2.set(a2.get() + c.dt);
            if a2.get() < 1.0 - 1e-9 { return; }
            a2.set(a2.get() - 1.0);
            let amt = bt.units[unit].s().atk * heal_scale;
            if amt > 0.0 {
                for a in bt.units_in_grid(unit, &grid, Side::Ally) {
                    if !healable(bt, a, unit) { continue; }
                    let mh = bt.units[a].s().max_hp;
                    if bt.units[a].hp < mh - 1e-6 { bt.heal(unit, a, amt, crate::sim::attack::HealOpts::default()); }
                }
            }
        })),
        ..Default::default()
    };
    let (iv, max, atk, def) = (crate::jsmath::max(1.0, num(t0.get("interval"), 20.0)), crate::jsmath::max(1.0, num(t0.get("max_stack_cnt"), 5.0)), num(t0.get("atk"), 0.0), num(t0.get("def"), 0.0));
    let suit: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| { // 莱茵充能护服
        bt.every(1.0, Rc::new(move |b2: &mut Battle, _s| {
            if !on(b2, unit) { return; }
            let n = crate::jsmath::min(max, ((b2.time - b2.units[unit].deployed_at + 1e-6) / iv).floor());
            let cur = b2.units[unit].find_buff("saria:suit").map(|x| x.borrow().stacks);
            if n > 0.0 && cur != Some(n) {
                let mut bs = BuffSpec::new("saria:suit"); bs.stacks = Some(n); bs.max_stacks = Some(max);
                let m: Mods = [("atkPct", atk), ("defPct", def)].iter().filter(|(_, v)| v.is_finite() && *v != 0.0).map(|(k, v)| (k.to_string(), *v)).collect();
                bs.mods = Some(m); b2.add_buff(unit, bs);
            }
        }), Owner::Unit(unit), false);
    });
    let sp = num(t1.get("sp"), 0.0);
    let spirit: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| { // 精神回复
        if !(sp > 0.0) { return; }
        bt.on("heal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            let t = match c.target { Some(t) => t, None => return };
            if c.source != Some(unit) || c.extra.contains_key("regen") || !(c.amount > 0.0) || b2.units[t].skill.is_none() { return; }
            b2.skill_gain_sp(t, sp, "talent", false, false);
        }), -10.0, Owner::Unit(unit), false);
    });
    let (mul, thr, dr) = (num(tb.get("heal_scale"), 0.0), num(tb.get("hp_ratio"), 0.0), num(tb.get("damage_resistance"), 0.0));
    let install: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| {
        if mul > 1.0 && thr > 0.0 { // lowHpHealUp (GUA-X): strictly below hp_ratio
            bt.on("heal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let t = match c.target { Some(t) => t, None => return };
                if c.source != Some(unit) || c.extra.contains_key("regen") || b2.units[t].side != Side::Ally { return; }
                if b2.units[t].hp_ratio() < thr { c.amount *= mul; }
            }), 0.0, Owner::Unit(unit), false);
        }
        if dr > 0.0 { let mut bs = BuffSpec::new("saria:moduleY"); bs.mods = Some(vec![("dmgTakenMul".into(), 1.0 - dr)]); bs.persist = true; bs.allow_dead = true; bt.add_buff(unit, bs); }
    });
    Kit { skill: super::select_spec(b, u, None, vec![("skchr_demkni_1", s1), ("skchr_demkni_3", s3)]), talents: vec![suit, spirit], install: Some(install), trait_: None, generic: false, from_tokens: false }
}
