//! Chess-id kits using kits/shared/tier3.js: 3_21 archet (空弦 type).
use super::{num, select_spec, up};
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::Value;
use std::rc::Rc;

/// tier3 talentBb(d, i): the normalized def's talent i
pub fn t3_talent(b: &Battle, u: UId, i: usize) -> Value { Value::Object(b.units[u].def.op().talents.get(i).map(|t| t.bb.clone()).unwrap_or_default()) }
/// tier3 moduleTalentBb(chess): the hidden module talent's bb
pub fn module_talent_bb(chess: &Value) -> Option<Value> {
    chess.get("talents").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|t| crate::jsv::truthy(t.get("hidden")) && crate::jsv::truthy(t.get("fromModule")))).map(|t| t.get("bb").cloned().unwrap_or(Value::Object(Default::default())))
}
fn sel_bb(b: &Battle, u: UId) -> Value { Value::Object(b.units[u].def.op().skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default()) }
fn sel_charges(b: &Battle, u: UId) -> f64 { b.units[u].def.op().skill.as_ref().map(|s| s.max_charges).unwrap_or(1.0) }
fn instant_kind(b: &Battle, u: UId) -> String { if sel_charges(b, u) > 1.0 { "charges".into() } else { "instant".into() } }
/// tier3 giveSp(u, n)
pub fn give_sp3(b: &mut Battle, u: UId, n: f64, reason: &str) -> f64 {
    match b.units[u].skill.as_ref() { None => return 0.0, Some(s) => if s.no_skill || !(n > 0.0) || (s.active && s.is_timed()) { return 0.0; } }
    b.skill_gain_sp(u, n, reason, false, false)
}
/// tier3 isLeader(battle, unit, tag): the lowest-id living unit of its owner with mem[tag]
pub fn is_leader(b: &Battle, u: UId, tag: &str) -> bool {
    let o = b.units[u].owner_id.clone();
    let best = b.ally_units.iter().copied().filter(|&a| up(b, a) && b.units[a].owner_id == o && crate::jsv::truthy(b.units[a].mem.get(tag))).min_by_key(|&a| b.units[a].id);
    best == Some(u)
}
/// tier3 groundAspd(key, aspd, cnt): ASPD while a ground enemy is in range (polled every 0.1 s)
pub fn ground_aspd(b: &mut Battle, unit: UId, key: &'static str, aspd: f64, cnt: usize) {
    let on = Rc::new(std::cell::Cell::new(false));
    b.every(0.1, Rc::new(move |bt: &mut Battle, _s| {
        let n = if up(bt, unit) { let keys = bt.units[unit].range_keys.clone(); let l = bt.enemies_in_keys(&keys, Some(unit), Some(crate::sim::queries::TargetRule { can_hit_fly: true, ..Default::default() })); l.into_iter().filter(|&e| !bt.units[e].is_flying()).count() } else { 0 };
        let want = n >= cnt.max(1);
        if want == on.get() && (!want || bt.units[unit].find_buff(key).is_some()) { return; }
        on.set(want);
        if want { let mut bs = BuffSpec::new(key); bs.mods = Some(vec![("aspd".into(), aspd)]); bt.add_buff(unit, bs); } else { bt.remove_buff_key(unit, key); }
    }), Owner::Unit(unit), false);
}
fn profile_mul(b: &mut Battle, u: UId, t: UId) -> f64 {
    let p = b.units[u].profile.clone().unwrap();
    let m = if let Some(f) = &p.dmg_mul { f(b, u, t) } else { p.dmg_mul_num.unwrap_or(1.0) };
    if m.is_finite() { m } else { 1.0 }
}
/// enemiesAround(battle, unit, x, y, r, skip): targetable foes within r by body distance, then spawnSeq
fn enemies_around(b: &mut Battle, unit: UId, x: f64, y: f64, r: f64, skip: &[UId]) -> Vec<UId> {
    let list = b.foes_in_radius(x, y, r, false);
    let mut out: Vec<UId> = list.into_iter().filter(|&e| !skip.contains(&e) && b.can_target_enemy(Some(unit), e, Some(crate::sim::queries::TargetRule { can_hit_fly: true, ..Default::default() }))).collect();
    let d = |e: UId| crate::sim::body::body_dist(&b.units[e], x, y);
    out.sort_by(|&a, &c| crate::sim::queries::js_chain(&[d(a) - d(c), b.units[a].spawn_seq as f64 - b.units[c].spawn_seq as f64]));
    out
}
fn phys_hit(b: &mut Battle, u: UId, e: UId, scale: f64, tag: &str) -> f64 {
    let m = profile_mul(b, u, e);
    let atk = b.units[u].s().atk;
    b.deal_damage(Some(u), e, DmgOpts { amount: atk * scale * m, typ: "phys".into(), is_skill: true, tags: vec!["skill".into(), tag.into()], ..Default::default() })
}

pub fn archet(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let bb = sel_bb(b, u);
    let (t0, t1) = (t3_talent(b, u, 0), t3_talent(b, u, 1));
    let module = module_talent_bb(&chess);
    let mut sk = SkillSpec { kind: Some("duration".into()), mods: Some(vec![("atkPct".into(), num(bb.get("atk"), 0.0))]),
        attack: Some(ProfileOv { hits: Some(crate::jsmath::max(1.0, num(bb.get("attack@times"), 1.0).floor())), ..Default::default() }), ..Default::default() };
    let mut tg = Targeting::default(); let mut any = false;
    if num(bb.get("ability_range_forward_extend"), 0.0) > 0.0 { tg.range_extend = crate::jsmath::round(bb["ability_range_forward_extend"].as_f64().unwrap()); any = true; }
    if num(bb.get("attack@max_target"), 0.0) > 1.0 { tg.max_targets = Some(bb["attack@max_target"].as_f64().unwrap().floor()); any = true; }
    if any { sk.targeting = Some(tg); }
    let kind = instant_kind(b, u);
    // skchr_archet_1 / _2 use the selected skill's data when selected (altSkills → skillData)
    let s1 = { let more = crate::jsmath::max(0.0, num(bb.get("max_target"), 4.0).floor() - 1.0); let sc2 = num(bb.get("atk_scale_2"), 1.0);
        SkillSpec { kind: Some(kind.clone()), attack: Some(ProfileOv { atk_scale: Some(num(bb.get("atk_scale"), 1.0)), on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let (cx, cy) = match c.target { Some(t) => (bt.units[t].x, bt.units[t].y), None => (c.x, c.y) };
            if !cx.is_finite() || !cy.is_finite() || !(more > 0.0) { return; }
            let skip: Vec<UId> = c.target.into_iter().collect();
            let others: Vec<UId> = enemies_around(bt, c.unit, cx, cy, 1.5, &skip).into_iter().take(more as usize).collect();
            for e in others { phys_hit(bt, c.unit, e, sc2, "archetScatter"); }
        })), ..Default::default() }), ..Default::default() } };
    let s2 = { let times = crate::jsmath::max(1.0, num(bb.get("times"), 5.0).floor()); let sc = num(bb.get("atk_scale"), 1.0);
        SkillSpec { kind: Some(kind), on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let keys = bt.units[unit].range_keys.clone();
            let prof = bt.units[unit].profile.clone().unwrap();
            let mut list = bt.enemies_in_keys(&keys, Some(unit), Some(prof.rule()));
            bt.sort_enemy_targets(unit, &mut list, prof.priority.as_deref());
            let first = match list.first() { Some(&f) => f, None => return };
            // ab0a59f9: the ATK cached at the cast, precomputed (no MAR-X ×, no damageCalculate) for the whole chain
            let amount = bt.units[unit].s().atk * sc;
            fn fire(bt: &mut Battle, unit: UId, from: Option<(f64, f64)>, target: UId, n: f64, amount: f64, seen: Rc<std::cell::RefCell<Vec<UId>>>) {
                seen.borrow_mut().push(target);
                let s2 = seen.clone();
                bt.add_projectile(crate::sim::projectiles::ProjSpec { from: unit, from_xy: from, target, speed: 16.0, source: Some(unit), hit_dead: true, visual: "arrow",
                    on_hit: Rc::new(move |b2: &mut Battle, t: Option<UId>, x: f64, y: f64| {
                        if let Some(t) = t { if b2.units[t].alive { let mut i = 0.0; while i < n && b2.units[t].alive {
                            b2.deal_damage(Some(unit), t, DmgOpts { amount, typ: "phys".into(), is_skill: true, calculation: Some("precomputed".into()), tags: vec!["skill".into(), "archetPursuit".into()], ..Default::default() });
                            i += 1.0; } } }
                        if n <= 1.0 { return; }
                        let skip = s2.borrow().clone();
                        if let Some(&next) = enemies_around(b2, unit, x, y, 1.5, &skip).first() { fire(b2, unit, Some((x, y)), next, n - 1.0, amount, s2.clone()); }
                    }) });
            }
            fire(bt, unit, None, first, times, amount, Rc::new(std::cell::RefCell::new(vec![])));
        })), ..Default::default() } };
    let skill = select_spec(b, u, Some(sk), vec![("skchr_archet_1", s1), ("skchr_archet_2", s2)]);
    let (iv, sp0, sp1) = (num(t0.get("interval"), 2.5), num(t0.get("sp"), 1.0), num(t1.get("sp"), 0.0));
    let ga = module.map(|m| num(m.get("attack_speed"), 0.0)).filter(|x| *x > 0.0);
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| {
                bt.units[unit].mem.insert("archetTactics".into(), true.into());
                bt.every(iv, Rc::new(move |b2: &mut Battle, _s| {
                    if !up(b2, unit) || !is_leader(b2, unit, "archetTactics") { return; }
                    let o = b2.units[unit].owner_id.clone();
                    let allies: Vec<UId> = b2.ally_units.iter().copied().filter(|&a| { let x = &b2.units[a]; x.alive && x.deployed && x.kind != Kind::Device && x.owner_id == o }).collect();
                    for a in allies {
                        if b2.units[a].kind == Kind::Op && b2.units[a].def.op().profession == "SNIPER" && b2.units[a].skill.as_ref().map(|s| s.sp_type == "attack").unwrap_or(false) { give_sp3(b2, a, sp0, "talent"); }
                    }
                }), Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| {
                bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.unit != Some(unit) { return; }
                    let mut bs = BuffSpec::new("talent:archet_shield"); bs.shield_hits = 1.0; bs.visible = true;
                    bs.on_remove = Some(Rc::new(move |b3: &mut Battle, x: UId, buff: &BuffRef, _dt: f64| {
                        if buff.borrow().shield_hits > 0.0 || !b3.units[x].alive { return; }
                        give_sp3(b3, x, sp1, "talent");
                    }));
                    b2.add_buff(unit, bs);
                }), 0.0, Owner::Unit(unit), false);
            }),
        ],
        install: ga.map(|a| -> crate::sim::content::InstallFn { Rc::new(move |bt: &mut Battle, unit: UId| ground_aspd(bt, unit, "trait:archet_ground", a, 1)) }),
        ..Default::default()
    }
}
