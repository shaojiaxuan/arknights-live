//! ver-ju.js — 矩 (char_4221_ju): S2 (bot loadout: +1 target, one extra hit on each enemy below half HP); talent 重伤
//! (op-saga.js DYING instead of a fatal blow; SP to the killer); module (heavy targets ×atk_scale); trait (heaviest
//! first, never a 重伤 enemy).
use crate::sim::attack::DmgOpts;
use crate::sim::content::kits::{enemies_in_grid, give_sp, num, pos_dur, rec_bb, selected_skill_id, skill_rec, talent_bb};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;

const S1: &str = "skchr_ju_1";
const S2: &str = "skchr_ju_2";
const EXTRA: f64 = 0.5;
/// op-saga.js DYING (重伤)
pub const DYING: &str = "saga:dying";
pub fn is_dying(b: &Battle, e: UId) -> bool { b.units[e].find_buff(DYING).is_some() }

/// applyDying(battle, ju, e, { sp, life, ms })
fn apply_dying(b: &mut Battle, ju: UId, e: UId, sp: f64, life: f64, ms: f64) {
    if !b.units[e].alive || is_dying(b, e) || b.units[e].def.immune_has("dying") { return; }
    let mut bs = BuffSpec::new(DYING); bs.source = Some(ju); bs.visible = true;
    bs.mods = Some(vec![("moveMul".into(), crate::jsmath::max(0.0, 1.0 + ms)), ("hpRegen".into(), -1e9)]);
    bs.flags = Some(Flags::of(&["unblockable", "healFree", "noHeal"]));
    bs.data.insert("sp".into(), json!(sp)); bs.data.insert("until".into(), json!(b.time + life)); bs.data.insert("hidden".into(), json!(b.units[e].hidden));
    bs.on_tick = Some(Rc::new(|b2: &mut Battle, x: UId, buff: &BuffRef, _dt: f64| {
        let (hid, until) = { let d = &buff.borrow().data; (d.get("hidden").and_then(|v| v.as_bool()).unwrap_or(false), d.get("until").and_then(|v| v.as_f64()).unwrap_or(f64::NAN)) };
        let xh = b2.units[x].hidden;
        if (hid && !xh) || (!xh && b2.time + 1e-9 >= until) { b2.kill(x, None); return; }
        buff.borrow_mut().data.insert("hidden".into(), json!(xh));
    }));
    b.add_buff(e, bs);
}

struct Q { id: u32, until: f64 }
#[derive(Default)]
struct S2St { seen: Vec<u32>, q: Vec<Q> }

pub fn ju(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S2) { todo!("ju skill {:?}", sid); }
    let t0 = talent_bb(&chess, 0);
    let rec = skill_rec(&chess, S2); let sbb = rec_bb(rec.as_ref());
    let st: Rc<RefCell<S2St>> = Default::default();
    let (gate, extra_scale) = (num(sbb.get("hp_ratio"), 0.5), num(sbb.get("atk_scale_s2_extra"), 1.0));
    let s2 = SkillSpec {
        id: Some(S2.into()), kind: Some("duration".into()), duration: pos_dur(rec.as_ref()),
        mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0))]),
        targeting: Some(Targeting { max_targets: Some(num(sbb.get("attack@max_target_s2"), 2.0)), ..Default::default() }),
        on_start: Some({ let st = st.clone(); Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| { *st.borrow_mut() = S2St::default(); }) }),
        on_tick: Some({ let st = st.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            for e in enemies_in_grid(bt, unit, None, 0, None, true, false) {
                if !bt.units[e].alive || !(bt.units[e].hp_ratio() < gate) { continue; }
                let id = bt.units[e].id;
                if st.borrow().seen.contains(&id) { continue; }
                st.borrow_mut().seen.push(id);
                let until = bt.time + EXTRA;
                st.borrow_mut().q.push(Q { id, until });
            }
            let now = bt.time;
            let in_range: Vec<u32> = enemies_in_grid(bt, unit, None, 0, None, true, false).into_iter().map(|e| bt.units[e].id).collect();
            let queue = std::mem::take(&mut st.borrow_mut().q);
            let mut left = vec![];
            for q in queue {
                if now + 1e-9 < q.until { left.push(q); continue; }
                let e = bt.enemies.iter().copied().find(|&x| bt.units[x].id == q.id && bt.units[x].alive);
                if let Some(e) = e {
                    if bt.units[e].hp_ratio() < gate && in_range.contains(&bt.units[e].id) {
                        let amount = bt.units[unit].s().atk * extra_scale;
                        bt.deal_damage_req(Some(unit), Some(unit), e, DmgOpts { amount, typ: "phys".into(), is_skill: true, tags: vec!["ju:extra".into()], ..Default::default() }, None);
                    }
                }
            }
            st.borrow_mut().q = left;
        }) }),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, None, vec![(S2, s2)]);
    let (sp, life, ms) = (num(t0.get("sp"), 0.0), num(t0.get("interval"), 10.0), num(t0.get("move_speed"), 0.0));
    let heavy = t0.get("atk_scale").and_then(|x| x.as_f64()).map(|v| v > 1.0).unwrap_or(false) && t0.get("value").map(|x| !x.is_null()).unwrap_or(false);
    let (hgate, hmul) = (num(t0.get("value"), 0.0), num(t0.get("atk_scale"), 0.0));
    Kit {
        skill,
        trait_: Some(ProfileOv { priority: Some("heaviest".into()), skip_enemy: Some(Rc::new(|b2: &mut Battle, e: UId| is_dying(b2, e))), ..Default::default() }),
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            bt.on("fatal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let e = match c.unit { Some(e) => e, None => return };
                if b2.units[e].side != Side::Enemy || b2.units[e].boss_pool || is_dying(b2, e) { return; }
                if c.source != Some(unit) && c.credit != Some(unit) { return; }
                c.extra.insert("prevented".into(), json!(true));
                apply_dying(b2, unit, e, sp, life, ms);
            }), 0.0, Owner::Unit(unit), false);
            bt.on("kill", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let v = match c.victim.or(c.unit) { Some(v) => v, None => return };
                let buff = match b2.units[v].find_buff(DYING) { Some(x) => x, None => return };
                if buff.borrow().source != Some(unit) { return; }
                let n = buff.borrow().data.get("sp").and_then(|x| x.as_f64()).unwrap_or(f64::NAN);
                if let Some(k) = c.killer { give_sp(b2, k, n, "talent"); }
            }), 0.0, Owner::Unit(unit), false);
            if heavy {
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) { return; }
                    let d = match &c.info { Some(d) if d.borrow().is_attack => d.clone(), _ => return };
                    let t = match c.target { Some(t) => t, None => return };
                    if b2.units[t].weight() >= hgate { d.borrow_mut().amount *= hmul; } // module talent raises ATK before DEF / RES
                }), 0.0, Owner::Unit(unit), false);
            }
            bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.attacker != Some(unit) { return; }
                let ok = b2.units[unit].skill.as_ref().map(|s| s.pending && s.id == S1).unwrap_or(false);
                if !ok { return; }
                let ts = c.targets.clone();
                c.targets = ts.into_iter().filter(|&e| b2.units[e].hp_ratio() <= 0.5).collect();
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}
