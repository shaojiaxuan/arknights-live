//! ver-turdus.js — 乌啾 (char_4224_turdus): S2 (bot loadout: HP loss, an immediate heal attack, 迷彩 + a heal over time on
//! everyone it reached); talent (a hop onto her ×atk_scale_2 and one extra hop); the chain continued by the kit.
use super::{force_attack, skill_on};
use crate::sim::ai::chain_heal_next;
use crate::sim::attack::HealOpts;
use crate::sim::content::kits::{num, rec_bb, selected_skill_id, skill_rec, talent_bb, up};
use crate::sim::content::Kit;
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::professions::Heal;
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const S1: &str = "skchr_turdus_1";
const S2: &str = "skchr_turdus_2";

/// the opts flags of the heal being made (the heal hook reads ctx.opts): turdusScaled / turdusExtra / turdusHoT
const O_SCALED: u8 = 1; const O_EXTRA: u8 = 2; const O_HOT: u8 = 4;
struct Burst { dur: f64, hit: Vec<u32> }
#[derive(Default)]
struct St { opts: Cell<u8>, chain: Cell<bool>, burst: RefCell<Option<Burst>> }

fn heal_with(b: &mut Battle, st: &St, unit: UId, to: UId, amount: f64, flags: u8) {
    let prev = st.opts.replace(flags);
    b.heal(unit, to, amount, HealOpts::default());
    st.opts.set(prev);
}
/// healBase(unit): ATK × the base profile's atkScale × healScale × atkScaleMul
fn heal_base(b: &mut Battle, unit: UId) -> f64 {
    let p = b.units[unit].profile.clone().unwrap();
    let (s, m) = { let x = b.units[unit].s(); (x.atk, x.atk_scale_mul) };
    s * p.atk_scale.unwrap_or(1.0) * p.heal_scale.unwrap_or(1.0) * m
}

pub fn turdus(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S2) { todo!("turdus skill {:?}", sid); }
    let t0 = talent_bb(&chess, 0);
    let t_scale = num(t0.get("attack@chain.atk_scale_2").filter(|x| !x.is_null()).or(t0.get("chain.atk_scale_2")), 1.0);
    let s1extra = num(rec_bb(skill_rec(&chess, S1).as_ref()).get("attack@chain.extra_value"), 0.0);
    let sbb = rec_bb(skill_rec(&chess, S2).as_ref());
    let ratio = num(sbb.get("turdus_s2[self_damage].hp_ratio"), 0.0);
    let dur = num(sbb.get("bonus_duration"), 0.0);
    let heal_scale = num(sbb.get("turdus_s2[continues_heal].heal_scale"), 0.0);
    let st: Rc<St> = Rc::new(St::default());
    let s2 = SkillSpec {
        kind: Some("instant".into()),
        on_start: Some({ let st = st.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let hp = bt.units[unit].hp;
            bt.deal_hp_lose(unit, hp * ratio, None, vec![], false);
            if !bt.units[unit].alive { return; }
            *st.burst.borrow_mut() = Some(Burst { dur, hit: vec![] });
            force_attack(bt, unit, None, false);
            let ids = st.burst.borrow_mut().take().map(|x| x.hit).unwrap_or_default();
            let ticks = crate::jsmath::max(0.0, crate::jsmath::round(dur));
            if !(ticks > 0.0) || !(heal_scale > 0.0) || ids.is_empty() { return; }
            let n = Rc::new(Cell::new(0.0));
            let st2 = st.clone();
            bt.every(1.0, Rc::new(move |b2: &mut Battle, sc: &SchedRef| {
                n.set(n.get() + 1.0);
                if !up(b2, unit) || n.get() > ticks { sc.borrow_mut().cancelled = true; return; }
                let amount = b2.units[unit].s().atk * heal_scale;
                for &id in &ids {
                    let a = b2.ally_units.iter().copied().find(|&x| b2.units[x].id == id);
                    if let Some(a) = a { if b2.units[a].alive && b2.units[a].deployed { heal_with(b2, &st2, unit, a, amount, O_HOT); } }
                }
            }), Owner::Unit(unit), false);
        }) }),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, None, vec![(S2, s2)]);
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            let h = bt.units[unit].profile.as_ref().unwrap().heal.clone().unwrap_or(Heal { count: 3.0, falloff: Some(0.25), ..Default::default() });
            let (count0, falloff) = (h.count, h.falloff.unwrap_or(0.25));
            { let mut p = (**bt.units[unit].profile.as_ref().unwrap()).clone(); p.heal = Some(Heal { mode: "single".into(), ..h.clone() }); bt.units[unit].profile = Some(Rc::new(p)); }
            let st1 = st.clone();
            let continue_chain = move |b2: &mut Battle, primary: Option<UId>| {
                let primary = match primary { Some(p) => p, None => return };
                let st = &st1;
                let mut count = count0;
                if skill_on(b2, unit, S1) { count += s1extra; }
                let base = heal_base(b2, unit);
                let mut seen: Vec<u32> = vec![b2.units[primary].id];
                let mut reached: Vec<UId> = vec![primary];
                let mut prev = primary;
                let extra_hop = |b3: &mut Battle, from: UId, amount: f64, seen: &mut Vec<u32>, reached: &mut Vec<UId>| -> Option<UId> {
                    let to = chain_heal_next(b3, unit, from, seen)?;
                    heal_with(b3, st, unit, to, amount, O_EXTRA);
                    seen.push(b3.units[to].id); reached.push(to);
                    Some(to)
                };
                if primary == unit { if let Some(to) = extra_hop(b2, primary, base * t_scale, &mut seen, &mut reached) { prev = to; } }
                let mut k = 1.0;
                while k < count {
                    let next = match chain_heal_next(b2, unit, prev, &seen) { Some(n) => n, None => break };
                    let mut amount = base * crate::detmath::powi(1.0 - falloff, k);
                    let mut flags = 0;
                    if next == unit { amount *= t_scale; flags = O_SCALED; }
                    heal_with(b2, st, unit, next, amount, flags);
                    seen.push(b2.units[next].id); reached.push(next);
                    prev = next;
                    if next == unit { if let Some(to) = extra_hop(b2, next, amount, &mut seen, &mut reached) { prev = to; } }
                    k += 1.0;
                }
                if st.burst.borrow().is_none() { return; }
                for a in reached {
                    let id = b2.units[a].id;
                    let d = { let mut g = st.burst.borrow_mut(); let bu = g.as_mut().unwrap(); if bu.hit.contains(&id) { continue; } bu.hit.push(id); bu.dur };
                    b2.apply_status(a, "camou", StatusOpts { duration: Some(d), source: Some(unit), ..Default::default() });
                }
            };
            { let st = st.clone(); bt.on("beforeAttack", Rc::new(move |_b2: &mut Battle, c: &mut Ctx| {
                if c.attacker != Some(unit) { return; }
                st.chain.set(!c.targets.is_empty());
            }), -50.0, Owner::Unit(unit), false); }
            { let st = st.clone(); bt.on("attack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.attacker != Some(unit) || !st.chain.get() { return; }
                let p = c.targets.first().copied();
                continue_chain(b2, p);
                st.chain.set(false);
            }), 0.0, Owner::Unit(unit), false); }
            { let st = st.clone(); bt.on("heal", Rc::new(move |_b2: &mut Battle, c: &mut Ctx| {
                if !st.chain.get() || c.source != Some(unit) || c.target != Some(unit) { return; }
                if st.opts.get() != 0 || c.extra.get("regen").and_then(|x| x.as_bool()) == Some(true) { return; }
                c.amount *= t_scale;
            }), 0.0, Owner::Unit(unit), false); }
        })),
        ..Default::default()
    }
}
