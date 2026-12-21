//! kits/ops/chess_char_6_06-pepe.js — 佩佩 (char_4058_pepe): S3 时光震荡, 往昔传承, 弥漫莲香, the 晴雨 module.
//! S1 / S2 are todo.
use super::chess3::{aura6, bat_of, live};
use super::num;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::Value;
use std::cell::Cell;
use std::rc::Rc;

pub fn pepe(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let bb = Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let (t0, t1) = (super::chess3::t6_pub(b, u, 0), super::chess3::t6_pub(b, u, 1));
    let tb = d.v.get("traitBb").cloned().unwrap_or(Value::Null);
    let sid = d.raw.get("skill").and_then(|s| s.get("skillId")).and_then(|x| x.as_str()).map(|s| s.to_string()).or(d.skill.as_ref().map(|s| s.id.clone()));
    if sid.as_deref() != Some("skchr_pepe_3") { todo!("pepe skill {:?}", sid); }
    let stack_atk = num(bb.get("attack@atk"), 0.0);
    let max_stack = crate::jsmath::max(0.0, num(bb.get("attack@max_stack_cnt"), 0.0).floor());
    let ext = num(bb.get("attack@ability_range_forward_extend"), 0.0);
    let stun = num(bb.get("attack@stun"), 0.0);
    let stun_main = num(bb.get("attack@stun_main"), stun);
    let kills = Rc::new(Cell::new(0.0)); // mem.pepeKills
    let stack = Rc::new(Cell::new(0.0)); // mem.pepeStack
    let r0: Rc<Cell<Option<f64>>> = Rc::new(Cell::new(None)); // mem.pepeR0
    let (sp_per, sp_max) = (num(t0.get("sp"), 0.0), num(t0.get("max_sp"), f64::INFINITY));
    let k1 = kills.clone();
    let past_sp = Rc::new(move |bt: &mut Battle, unit: UId| {
        let gain = crate::jsmath::min(sp_max, k1.get() * sp_per);
        k1.set(0.0);
        if gain > 0.0 && bt.units[unit].alive { bt.skill_gain_sp(unit, gain, "talent", false, false); }
    });
    let set_radius = |bt: &mut Battle, unit: UId, r: f64| {
        let sr = bt.units[unit].skill.as_mut().unwrap();
        let mut spec = (*sr.spec.clone().unwrap()).clone();
        if let Some(a) = spec.attack.as_mut() { a.splash_radius = Some(r); }
        sr.spec = Some(Rc::new(spec));
    };
    let (s1, k2, r1) = (stack.clone(), kills.clone(), r0.clone());
    let (s2, r2) = (stack.clone(), r0.clone());
    let (r3, ps) = (r0.clone(), past_sp.clone());
    let skill = SkillSpec {
        kind: Some("duration".into()),
        mods: Some(vec![("atkPct".into(), num(bb.get("atk"), 0.0)), ("batPct".into(), bat_of(bb.get("base_attack_time"), &d, false))]),
        attack: Some(ProfileOv { splash_radius: Some(1.0), on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            if let Some(t) = c.target { if bt.units[t].alive && stun_main > 0.0 { bt.apply_status(t, "stun", StatusOpts { duration: Some(stun_main), source: Some(c.unit), ..Default::default() }); } }
        })), ..Default::default() }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            s1.set(0.0); k2.set(0.0);
            let r = bt.units[c.unit].profile.as_ref().map(|p| p.splash_radius).unwrap_or(1.0);
            r1.set(Some(r));
            set_radius(bt, c.unit, r);
        })),
        on_attack: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            if s2.get() >= max_stack { return; }
            s2.set(s2.get() + 1.0);
            let mut bs = BuffSpec::new("pepe:tremor"); bs.mods = Some(vec![("atkPct".into(), stack_atk * s2.get())]);
            bt.add_buff(c.unit, bs);
            set_radius(bt, c.unit, r2.get().unwrap_or(f64::NAN) + ext * s2.get());
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            bt.remove_buff_key(c.unit, "pepe:tremor");
            set_radius(bt, c.unit, r3.get().unwrap_or(1.0));
            ps(bt, c.unit);
        })),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, Some(skill), vec![]);
    let k3 = kills.clone();
    let t_stun = Rc::new(move |b: &mut Battle, unit: UId| {
        b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let t = match c.target { Some(t) => t, None => return };
            let active = bt.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false);
            let splash = c.info.as_ref().map(|i| i.borrow().is_splash).unwrap_or(false);
            if c.source != Some(unit) || !active || !splash || !bt.units[t].alive || stun <= 0.0 { return; }
            bt.apply_status(t, "stun", StatusOpts { duration: Some(stun), source: Some(unit), ..Default::default() });
        }), 0.0, Owner::Unit(unit), false);
        let k4 = k3.clone();
        b.on("kill", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let active = bt.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false);
            if c.killer == Some(unit) && c.victim.map(|v| bt.units[v].side == Side::Enemy).unwrap_or(false) && active { k4.set(k4.get() + 1.0); }
        }), 0.0, Owner::Unit(unit), false);
    });
    let lotus_atk = num(t1.get("atk"), 0.0);
    let t_lotus = Rc::new(move |b: &mut Battle, unit: UId| {
        if lotus_atk == 0.0 || lotus_atk.is_nan() { return; }
        aura6(b, unit, 0.5, Rc::new(move |bt: &mut Battle| {
            for a in bt.ally_units.clone() {
                if live(bt, a) && bt.units[a].kind == Kind::Op && bt.units[a].def.op().profession == "WARRIOR" {
                    let mut bs = BuffSpec::new("pepe:lotus"); bs.mods = Some(vec![("atkPct".into(), lotus_atk)]); bs.duration = Some(0.75); bs.refresh = Some(Refresh::Replace);
                    bt.add_buff(a, bs);
                }
            }
        }));
    });
    let (sc, cnt) = (num(tb.get("atk_scale_e"), 1.0), num(tb.get("cnt"), f64::INFINITY));
    let t_mod = Rc::new(move |b: &mut Battle, unit: UId| {
        if !(sc > 1.0) { return; }
        let boost = Rc::new(Cell::new(false));
        let b1 = boost.clone();
        b.on("beforeAttack", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.attacker != Some(unit) { return; }
            let t = c.targets.first().copied();
            let r = num(c.extra.get("splashRadius"), 1.0);
            b1.set(match t { Some(t) => { let (x, y) = (bt.units[t].x, bt.units[t].y); bt.foes_in_radius(x, y, r, false).len() as f64 >= cnt } None => false });
        }), 0.0, Owner::Unit(unit), false);
        let b2 = boost.clone();
        b.on("hit", Rc::new(move |_bt: &mut Battle, c: &mut Ctx| {
            // this attack's ATK × atk_scale_e, before DEF
            if c.source == Some(unit) && b2.get() { if let Some(i) = &c.info { if i.borrow().is_attack { i.borrow_mut().amount *= sc; } } }
        }), 0.0, Owner::Unit(unit), false);
        let b3 = boost.clone();
        b.on("attack", Rc::new(move |_bt: &mut Battle, c: &mut Ctx| { if c.attacker == Some(unit) { b3.set(false); } }), -100.0, Owner::Unit(unit), false);
    });
    Kit { skill, talents: vec![t_stun, t_lotus, t_mod], ..Default::default() }
}
