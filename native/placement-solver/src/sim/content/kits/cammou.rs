//! kits/ops/ver-cammou.js — 卡达 (char_328_cammou, 驭械术师): talent aspd, S1 atk, S2 (range grid, atk, the drone locks
//! one enemy until it dies or the skill ends; the caster's own attacks lose the drone ramp; stun chance on hits).
use super::{grid_of, num, pos_dur, rec_bb, selected_skill_id, skill_rec, stat_buff, talent_bb, up, enemies_in_grid};
use crate::sim::content::Kit;
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::professions::DmgMulFn;
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::attack::DmgOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use std::cell::RefCell;
use std::rc::Rc;

const S1: &str = "skcom_atk_up[2]";
const S2: &str = "skchr_cammou_2";
const DRONE: &str = "cammou:drone";

fn maybe_stun(b: &mut Battle, unit: UId, t: UId, prob: f64, dur: f64) {
    if !(dur > 0.0) || !b.units[t].alive || !b.rng.chance(prob) { return; }
    b.apply_status(t, "stun", StatusOpts { duration: Some(dur), source: Some(unit), ..Default::default() });
}

/// unit.mem.cammou: { key, mul, cd, lock, scale, done }
struct Rel { funnel_key: bool, mul: Option<DmgMulFn>, mul_num: Option<f64>, cd: f64, lock: Option<UId>, scale: Option<f64>, done: bool }

pub fn kit(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let aspd = num(talent_bb(&chess, 0).get("attack_speed"), 0.0);
    let s2 = rec_bb(skill_rec(&chess, S2).as_ref());
    let prob = num(s2.get("attack@prob"), 0.0);
    let stun = num(s2.get("attack@stun"), 0.0);
    let sid = selected_skill_id(b, u);
    let build = |id: &str| -> SkillSpec {
        let rec = skill_rec(&chess, id);
        let sbb = rec_bb(rec.as_ref());
        if id == S1 { return SkillSpec { id: Some(id.into()), kind: Some("duration".into()), duration: pos_dur(rec.as_ref()), mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0))]), ..Default::default() }; }
        if id == S2 {
            let g = grid_of(rec.as_ref());
            let rel: Rc<RefCell<Option<Rel>>> = Rc::new(RefCell::new(None));
            let (r1, r2, r3) = (rel.clone(), rel.clone(), rel);
            return SkillSpec {
                id: Some(id.into()), kind: Some("duration".into()), duration: pos_dur(rec.as_ref()),
                mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0))]),
                targeting: g.map(|g| Targeting { range_grid: Some(g), ..Default::default() }),
                on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                    let unit = c.unit;
                    let mut p = (**bt.units[unit].profile.as_ref().unwrap()).clone();
                    let funnel_key = p.funnel_mul.is_some();
                    let (mul, mul_num) = if funnel_key { (p.funnel_mul.take(), None) } else { (p.dmg_mul.take(), p.dmg_mul_num.take()) };
                    p.pid = crate::sim::professions::new_pid(); bt.units[unit].profile = Some(Rc::new(p));
                    let cd = bt.units[unit].s().interval;
                    *r1.borrow_mut() = Some(Rel { funnel_key, mul, mul_num, cd, lock: None, scale: None, done: false });
                })),
                on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                    let unit = c.unit;
                    {
                        let g = r2.borrow();
                        let rel = match g.as_ref() { Some(r) => r, None => return };
                        if rel.done || !up(bt, unit) || !bt.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) { return; }
                    }
                    let lock = { let mut g = r2.borrow_mut(); let rel = g.as_mut().unwrap(); rel.cd -= c.dt; rel.lock };
                    if let Some(l) = lock { if !bt.units[l].alive {
                        let mut g = r2.borrow_mut(); let rel = g.as_mut().unwrap(); rel.done = true; rel.lock = None;
                        // SH_DEV_FIXES=kada (upstream bef1a5a6, round 107 §37.505; 「浮游单元锁敌后直至敌人被击杀或技能结束后返回干员
                        // 身边」): the drone is home at the kill — the trait multiplier saved at the skill's start goes back on
                        // the profile now (on_end writes the same one again). Off = 0.4.1: it stays off until the skill ends.
                        if crate::devfix::on(crate::devfix::KADA) {
                            if let Some(p) = bt.units[unit].profile.clone() {
                                let mut p = (*p).clone();
                                if rel.funnel_key { p.funnel_mul = rel.mul.clone(); } else { p.dmg_mul = rel.mul.clone(); p.dmg_mul_num = rel.mul_num; }
                                p.pid = crate::sim::professions::new_pid(); bt.units[unit].profile = Some(Rc::new(p));
                            }
                        }
                        return;
                    } }
                    if lock.is_none() {
                        let first = enemies_in_grid(bt, unit, None, 0, None, true, false).first().copied();
                        let mut g = r2.borrow_mut(); let rel = g.as_mut().unwrap(); rel.lock = first; rel.scale = None;
                    }
                    let (tgt, cd) = { let g = r2.borrow(); let rel = g.as_ref().unwrap(); (rel.lock, rel.cd) };
                    let tgt = match tgt { Some(t) => t, None => return };
                    if cd > 1e-9 { return; }
                    let iv = bt.units[unit].s().interval;
                    let (init, delta, max) = bt.units[unit].profile.as_ref().and_then(|p| p.funnel).unwrap_or((0.2, 0.15, 1.1));
                    let scale = { let mut g = r2.borrow_mut(); let rel = g.as_mut().unwrap(); rel.cd = iv;
                        rel.scale = Some(match rel.scale { None => init, Some(s) => crate::jsmath::min(max, s + delta) }); rel.scale.unwrap() };
                    let (atk, asm) = { let s = bt.units[unit].s(); (s.atk, s.atk_scale_mul) };
                    bt.deal_damage(Some(unit), tgt, DmgOpts { amount: atk * asm * scale, typ: "arts".into(), is_skill: true, is_attack: false, tags: vec!["skill".into(), "drone".into(), DRONE.into()], ..Default::default() });
                    maybe_stun(bt, unit, tgt, prob, stun);
                })),
                on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                    let unit = c.unit;
                    let rel = r3.borrow_mut().take();
                    if let (Some(rel), Some(p)) = (rel, bt.units[unit].profile.clone()) {
                        let mut p = (*p).clone();
                        if rel.funnel_key { p.funnel_mul = rel.mul; } else { p.dmg_mul = rel.mul; p.dmg_mul_num = rel.mul_num; }
                        p.pid = crate::sim::professions::new_pid(); bt.units[unit].profile = Some(Rc::new(p));
                    }
                })),
                ..Default::default()
            };
        }
        SkillSpec { id: Some(id.into()), kind: Some("instant".into()), ..Default::default() }
    };
    let skill = sid.as_deref().map(|id| Rc::new(build(id)));
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if aspd != 0.0 { stat_buff(bt, unit, "cammou:sync", vec![("aspd".into(), aspd)]); }
            bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.source != Some(unit) { return; }
                if !b2.units[unit].skill.as_ref().map(|s| s.id == S2 && s.active).unwrap_or(false) { return; }
                let ok = match &c.info { Some(d) => { let d = d.borrow(); d.is_attack && !d.tags.iter().any(|t| t == "drone" || t == "addition" || t == "funnel" || t == DRONE) }, None => false };
                let t = match c.target { Some(t) => t, None => return };
                if !ok { return; }
                maybe_stun(b2, unit, t, prob, stun);
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}
