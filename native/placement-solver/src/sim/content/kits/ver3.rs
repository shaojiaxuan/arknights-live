//! 第一期 charId kits (ops/ver-*.js, shared/version.js kitSkills): 阿米娅(医疗) amiya3 S2, 晨曦 ctrail S2, 奥斯塔 aosta S2,
//! 海沫 hbound S1 / S2, 吉星 kichi S2, 历阵锐枪芬 fang2 S2. Only the bot loadouts' skills are ported; the others todo.
use super::{allies_for, bat_mod, desc_of, enemies_in_grid, is_main_hit, module_bb, num, on_hit_by, pos_dur, rec_bb, selected_skill_id, skill_rec, talent_bb, toggle_buff, up};
use super::t1x::{make_zone, sp_time_bonus};
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::queries::TargetRule;
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

fn any() -> TargetRule { TargetRule { can_hit_fly: true, ..Default::default() } }
/// version.js gridOf(rec): the skill range, else its trigger grid
fn grid_of_v(rec: Option<&Value>) -> Option<crate::sim::defs::Grid> {
    let g = |v: Option<&Value>| v.and_then(|x| x.as_array()).filter(|a| !a.is_empty()).map(|a| a.iter().map(|p| (p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0))).collect());
    g(rec.and_then(|r| r.get("rangeGrid"))).or_else(|| g(rec.and_then(|r| r.get("trigger")).and_then(|t| t.get("customRangeGrid"))))
}
fn charge_kind_v(rec: Option<&Value>) -> String { super::charge_kind(rec) }

// ---------------------------------------------------------------- 阿米娅(医疗) amiya3 (S2)
pub fn amiya3(b: &mut Battle, u: UId) -> Kit {
    const S2: &str = "skchr_amiya3_2";
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S2) { todo!("amiya3 skill {:?}", sid); }
    let rec = skill_rec(&chess, S2); let sbb = rec_bb(rec.as_ref());
    let n = super::text_count(&desc_of(rec.as_ref()), "同时攻击", "名", 2.0);
    let no_attack = Rc::new(Cell::new(true));
    let scale = num(sbb.get("atk_scale"), 1.0);
    let deb = num(sbb.get("amiya3_s_2[debuff].duration"), 0.0);
    let deb_aspd = num(sbb.get("amiya3_s_2[debuff].attack_speed"), 0.0);
    let slow = num(sbb.get("amiya3_s_2[debuff].move_speed"), 0.0).abs();
    let (max_stack, atk_up) = (num(sbb.get("max_stack_cnt"), 0.0), num(sbb.get("atk"), 0.0));
    let s2 = SkillSpec {
        kind: Some("duration".into()), duration: pos_dur(rec.as_ref()),
        attack: Some(ProfileOv { no_attack_cell: Some(no_attack.clone()), dmg_type: Some("true".into()), max_targets: Some(n), ..Default::default() }),
        targeting: Some(Targeting { max_targets: Some(n), ..Default::default() }),
        on_start: Some({ let na = no_attack.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let mut hit = 0.0;
            let keys = bt.units[unit].range_keys.clone();
            for e in bt.enemies_in_keys(&keys, Some(unit), Some(any())) {
                if !bt.units[e].alive { continue; }
                let atk = bt.units[unit].s().atk;
                let dealt = bt.deal_damage_req(Some(unit), Some(unit), e, DmgOpts { amount: atk * scale, typ: "arts".into(), is_attack: true, is_skill: true, tags: vec!["amiya3:open".into()], ..Default::default() }, None);
                if bt.units[e].alive && deb > 0.0 {
                    let mut bs = BuffSpec::new("amiya3:s2"); bs.duration = Some(deb); bs.refresh = Some(Refresh::Replace); bs.source = Some(unit); bs.tags = vec!["skill".into()]; bs.mods = Some(vec![("aspd".into(), deb_aspd)]);
                    bt.add_buff(e, bs);
                    if slow > 0.0 { bt.apply_status(e, "slow", StatusOpts { duration: Some(deb), value: Some(slow), source: Some(unit), ..Default::default() }); }
                }
                if dealt > 0.0 { hit += 1.0; }
            }
            let stacks = crate::jsmath::min(crate::jsmath::max(0.0, max_stack.floor()), hit);
            if stacks > 0.0 && atk_up != 0.0 {
                let mut bs = BuffSpec::new("amiya3:s2atk"); bs.mods = Some(vec![("atkPct".into(), atk_up * stacks)]); bs.refresh = Some(Refresh::Replace); bs.tags = vec!["skill".into()];
                bt.add_buff(unit, bs);
            }
            let na = na.clone();
            bt.after(0.0, Rc::new(move |b2: &mut Battle, _s: &SchedRef| {
                if b2.units[unit].skill.as_ref().map(|s| s.active && s.id == S2).unwrap_or(false) { na.set(false); }
            }), Owner::Unit(unit), false);
        }) }),
        on_end: Some({ let na = no_attack.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| { na.set(true); bt.remove_buff_key(c.unit, "amiya3:s2atk"); }) }),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, None, vec![(S2, s2)]);
    let (hp, regen) = (num(t0.get("max_hp"), 0.0), num(t0.get("hp_recovery_per_sec_by_max_hp_ratio"), 0.0));
    let uses = crate::jsmath::max(1.0, num(rec_bb(skill_rec(&chess, S2).as_ref()).get("skill_max_trigger_time"), 1.0).floor());
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if hp != 0.0 || regen != 0.0 {
                // installAura({ key: 'amiya3:hope', select: all, interval: 0.25, value: hp, mods: (a) => … })
                bt.every(0.25, Rc::new(move |b2: &mut Battle, _s: &SchedRef| {
                    if !up(b2, unit) { return; }
                    for a in allies_for(b2, unit) {
                        if let Some(cur) = b2.units[a].find_buff("amiya3:hope") {
                            let c = cur.borrow();
                            if c.source != Some(unit) && c.data.get("v").and_then(|x| x.as_f64()).unwrap_or(0.0) > hp && c.time_left > 0.05 { continue; }
                        }
                        let mut m: Mods = vec![];
                        if hp != 0.0 { m.push(("hpPct".into(), hp)); }
                        if regen != 0.0 && b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) { m.push(("hpRegenRatio".into(), regen)); }
                        let mut bs = BuffSpec::new("amiya3:hope"); bs.duration = Some(0.25 + 0.1); bs.mods = Some(m); bs.source = Some(unit);
                        bs.data.insert("v".into(), hp.into()); bs.tags = vec!["aura".into()];
                        b2.add_buff(a, bs);
                    }
                }), Owner::Unit(unit), true);
            }
            bt.on("spGain", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.unit == Some(unit) && b2.units[unit].skill.as_ref().map(|s| !s.active && s.activations as f64 >= uses).unwrap_or(false) { c.amount = 0.0; }
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}

// ---------------------------------------------------------------- 晨曦 ctrail (S2)
pub fn ctrail(b: &mut Battle, u: UId) -> Kit {
    const S2: &str = "skchr_ctrail_2";
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S2) { todo!("ctrail skill {:?}", sid); }
    let s2bb = rec_bb(skill_rec(&chess, S2).as_ref());
    let max_walk = crate::jsmath::max(0.0, num(s2bb.get("attack@max_walk_target"), 2.0).floor()) as usize;
    let max_t = crate::jsmath::max(1.0, num(s2bb.get("attack@max_target"), 3.0).floor());
    let (air, ground_def) = (num(t0.get("atk_scale"), 1.0), num(t0.get("def"), 0.0));
    let rec = skill_rec(&chess, S2); let sbb = rec_bb(rec.as_ref());
    let g = grid_of_v(rec.as_ref());
    let slug = num(sbb.get("attack@sluggish"), 0.0);
    let s2 = SkillSpec {
        kind: Some("duration".into()), duration: pos_dur(rec.as_ref()), mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0))]),
        flags: Some(Flags::of(&["liftoff", "blockFly"])),
        targeting: Some(Targeting { range_grid: g, max_targets: Some(max_t), ..Default::default() }),
        attack: Some(ProfileOv { on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let t = match c.target { Some(t) if bt.units[t].alive && bt.units[t].is_flying() => t, _ => return };
            if slug > 0.0 { bt.apply_status(t, "sluggish", StatusOpts { duration: Some(slug), source: Some(c.unit), ..Default::default() }); }
        })), ..Default::default() }),
        on_start: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| bt.release_blocked(c.unit))),
        on_end: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| bt.release_blocked(c.unit))),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, None, vec![(S2, s2)]);
    Kit {
        skill,
        trait_: Some(ProfileOv { block_fly: Some(false), ..Default::default() }),
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            bt.remove_buff_key(unit, "trait:skywalker");
            bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { b2.remove_buff_key(unit, "trait:skywalker"); } }), 0.0, Owner::Unit(unit), false);
            if ground_def != 0.0 { toggle_buff(bt, unit, "ctrail:ground", Rc::new(|b2: &mut Battle, x: UId| !b2.units[x].s().flags.has("liftoff")), vec![("defPct".into(), ground_def)]); }
            if air != 1.0 {
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) || !up(b2, unit) || !b2.units[unit].s().flags.has("liftoff") { return; }
                    if let Some(d) = &c.info { if d.borrow().is_attack { d.borrow_mut().amount *= air; } } // the talent raises ATK before DEF / RES
                }), 0.0, Owner::Unit(unit), false);
            }
            bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.attacker != Some(unit) || !b2.units[unit].skill.as_ref().map(|s| s.active && s.id == S2).unwrap_or(false) { return; }
                let prof = crate::sim::ai::effective_profile(b2, unit);
                let keys = b2.units[unit].range_keys.clone();
                let mut cands = b2.enemies_in_keys(&keys, Some(unit), Some(prof.rule()));
                for e in b2.blocked_targets(unit, Some(prof.rule())) { if !cands.contains(&e) { cands.push(e); } }
                if cands.is_empty() { return; }
                b2.sort_enemy_targets(unit, &mut cands, prof.priority.as_deref());
                let mut ground = 0; let mut out: Vec<UId> = vec![];
                for e in cands {
                    if out.len() as f64 >= max_t { break; }
                    if !b2.units[e].is_flying() { if ground >= max_walk { continue; } ground += 1; }
                    out.push(e);
                }
                if !out.is_empty() { c.targets = out; }
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}

// ---------------------------------------------------------------- 奥斯塔 aosta (S2)
pub fn aosta(b: &mut Battle, u: UId) -> Kit {
    const S2: &str = "skchr_aosta_2";
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S2) { todo!("aosta skill {:?}", sid); }
    let rec = skill_rec(&chess, S2); let sbb = rec_bb(rec.as_ref());
    let frozen = num(sbb.get("attack@frozen_duration"), 0.0);
    let s2 = SkillSpec {
        kind: Some("duration".into()), duration: pos_dur(rec.as_ref()),
        mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0)), ("batPct".into(), bat_mod(sbb.get("base_attack_time"), &chess, &desc_of(rec.as_ref())))]),
        attack: Some(ProfileOv { on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            if let Some(t) = c.target { if bt.units[t].alive && frozen > 0.0 { bt.apply_status(t, "bind", StatusOpts { duration: Some(frozen), source: Some(c.unit), ..Default::default() }); } }
        })), ..Default::default() }),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, None, vec![(S2, s2)]);
    let (scale, dur) = (num(t0.get("atk_scale"), 0.0), num(t0.get("duration"), 0.0));
    let tscale = num(rec_bb(skill_rec(&chess, S2).as_ref()).get("talent_scale"), 1.0);
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if !(scale > 0.0) || !(dur > 0.0) { return; }
            on_hit_by(bt, unit, Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let d = c.info.clone().unwrap(); let t = c.target.unwrap();
                if !is_main_hit(&d.borrow()) || !b2.units[t].alive || b2.units[t].blocked_by.is_some() { return; }
                if d.borrow().tags.iter().any(|x| x == "aosta:bleed") { return; }
                let mut bs = BuffSpec::new(&format!("aosta:bleed:{}", b2.units[unit].id)); bs.duration = Some(dur); bs.interval = 1.0; bs.refresh = Some(Refresh::Replace); bs.source = Some(unit);
                bs.tags = vec!["aosta:bleed".into(), "dot".into()];
                bs.on_tick = Some(Rc::new(move |b3: &mut Battle, tgt: UId, _bf: &BuffRef, _dt: f64| {
                    if !up(b3, unit) || b3.units[tgt].blocked_by.is_some() { return; }
                    let mul = if b3.units[unit].skill.as_ref().map(|s| s.active && s.id == S2).unwrap_or(false) { tscale } else { 1.0 };
                    let atk = b3.units[unit].s().atk;
                    b3.deal_damage_req(Some(unit), Some(unit), tgt, DmgOpts { amount: atk * scale * mul, typ: "arts".into(), attack_type: Some("BUFF".into()), is_skill: true, tags: vec!["aosta:bleed".into(), "dot".into()], ..Default::default() }, None);
                }));
                b2.add_buff(t, bs);
            }), 0.0);
        })),
        ..Default::default()
    }
}

// ---------------------------------------------------------------- 海沫 hbound (S1 / S2)
#[derive(Clone)]
struct HZone { x: f64, y: f64, radius: f64, until: f64, cut: f64, heavy_cut: f64, heavy_at: f64 }
type HZones = Rc<RefCell<Vec<Rc<HZone>>>>;
/// zonesOf(battle): the battle's live zones and their miss hook (enemy ground attacks from inside one miss by chance)
fn zones_of(b: &mut Battle) -> HZones {
    if let Some(z) = b.ext.get("hbound:zones").and_then(|x| x.clone().downcast::<RefCell<Vec<Rc<HZone>>>>().ok()) { return z; }
    let list: HZones = Rc::new(RefCell::new(vec![]));
    b.ext.insert("hbound:zones", list.clone());
    let l2 = list.clone();
    let rolls: Rc<RefCell<HashMap<UId, (u64, bool)>>> = Default::default();
    b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let src = match c.source { Some(s) if bt.units[s].side == Side::Enemy => s, _ => return };
        let d = match &c.info { Some(d) => d.clone(), None => return };
        { let dd = d.borrow(); if !dd.is_attack || (dd.typ != "phys" && dd.typ != "arts") { return; } }
        if bt.units[src].is_flying() { return; }
        let mut cut = 0.0;
        let w = bt.units[src].s().mass_level;
        for z in l2.borrow().iter() {
            if bt.time > z.until + 1e-9 { continue; }
            let (dx, dy) = (bt.units[src].x - z.x, bt.units[src].y - z.y);
            if dx * dx + dy * dy > z.radius * z.radius + 1e-9 { continue; }
            let cc = if w >= z.heavy_at { z.heavy_cut } else { z.cut };
            if cc > cut { cut = cc; }
        }
        if !(cut > 0.0) { return; }
        let id = d.borrow().attack_id;
        let rec = rolls.borrow().get(&src).copied();
        let miss = match rec { Some((rid, m)) if rid == id => m, _ => { let m = bt.rng.next() < cut; rolls.borrow_mut().insert(src, (id, m)); m } };
        if miss { let mut dd = d.borrow_mut(); dd.missed = true; dd.cancel = true; }
    }), 300.0, Owner::None, false);
    list
}
pub fn hbound(b: &mut Battle, u: UId) -> Kit {
    const S1: &str = "skchr_hbound_1"; const S2: &str = "skchr_hbound_2";
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let per = num(module_bb(&chess).get("sp_recovery_per_sec"), 0.0);
    let sid = selected_skill_id(b, u);
    let id: &'static str = match sid.as_deref() { Some(S1) => S1, Some(S2) => S2, s => todo!("hbound skill {:?}", s) };
    let rec = skill_rec(&chess, id); let sbb = rec_bb(rec.as_ref());
    let heavy_skill = id == S2;
    let (delay, interval, radius) = (num(sbb.get("projectile_delay_time"), 0.0), { let v = num(sbb.get("interval"), 1.0); if v == 0.0 { 1.0 } else { v } }, num(sbb.get("projectile_range"), 1.5));
    let (cut, heavy_cut, heavy_at_t) = (num(t0.get("hitrate"), 0.0).abs(), num(t0.get("heavy_hitrate"), 0.0).abs(), num(t0.get("value"), 3.0));
    let (scale, heavy_scale, heavy_at, slow) = (num(sbb.get("atk_scale"), 0.0), if heavy_skill { num(sbb.get("heavy_atk_scale"), 0.0) } else { 0.0 }, num(sbb.get("value"), 3.0), num(sbb.get("move_speed"), 0.0).abs());
    let sk = SkillSpec {
        id: Some(id.into()), kind: Some(charge_kind_v(rec.as_ref())),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| { // throwZone
            let unit = c.unit;
            let found = enemies_in_grid(bt, unit, None, 1, None, true, true).first().copied();
            let (r, cc) = bt.units[unit].dir.vec();
            let (x, y) = match found { Some(f) => (bt.units[f].x, bt.units[f].y), None => (bt.units[unit].x + cc as f64, bt.units[unit].y + r as f64) };
            let atk = bt.units[unit].s().atk;
            let list = zones_of(bt);
            let zone = Rc::new(HZone { x, y, radius, until: bt.time + delay, cut, heavy_cut, heavy_at: heavy_at_t });
            list.borrow_mut().push(zone.clone());
            let hz = num(bt.units[unit].mem.get("hZones"), 0.0) + 1.0;
            bt.units[unit].mem.insert("hZones".into(), json!(hz));
            make_zone(bt, delay, interval, Rc::new(move |b2: &mut Battle| {
                for e in b2.foes_in_radius(x, y, radius, true) {
                    if !b2.units[e].alive || b2.units[e].is_flying() || b2.units[e].s().flags.has("untargetable") { continue; }
                    let heavy = heavy_skill && b2.units[e].s().mass_level >= heavy_at;
                    b2.deal_damage_req(None, Some(unit), e, DmgOpts { amount: atk * scale + if heavy { atk * heavy_scale } else { 0.0 }, typ: "arts".into(), attack_type: Some("BUFF".into()),
                        calculation: Some("precomputed".into()), is_skill: true, tags: vec!["dot".into(), "zone".into()], ..Default::default() }, None);
                    if (if heavy_skill { heavy } else { slow > 0.0 }) && b2.units[e].alive && slow > 0.0 {
                        b2.apply_status(e, "slow", StatusOpts { value: Some(slow), duration: Some(interval + 0.25), source: Some(unit), ..Default::default() });
                    }
                }
            }));
            bt.after(delay, Rc::new(move |b2: &mut Battle, _s: &SchedRef| {
                let i = list.borrow().iter().position(|z| Rc::ptr_eq(z, &zone));
                if let Some(i) = i { list.borrow_mut().remove(i); }
                let hz = crate::jsmath::max(0.0, num(b2.units[unit].mem.get("hZones"), 0.0) - 1.0);
                b2.units[unit].mem.insert("hZones".into(), json!(hz));
            }), Owner::None, false);
        })),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, None, vec![(id, sk)]);
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            bt.units[unit].mem.insert("hZones".into(), json!(0));
            zones_of(bt);
            sp_time_bonus(bt, unit, per, Rc::new(move |b2: &mut Battle| num(b2.units[unit].mem.get("hZones"), 0.0) > 0.0));
        })),
        ..Default::default()
    }
}

// ---------------------------------------------------------------- 吉星 kichi (S2)
pub fn kichi(b: &mut Battle, u: UId) -> Kit {
    const S2: &str = "skchr_kichi_2";
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S2) { todo!("kichi skill {:?}", sid); }
    let rec = skill_rec(&chess, S2); let sbb = rec_bb(rec.as_ref());
    let order: [(&'static str, f64); 3] = [("sluggish", num(sbb.get("attack@sluggish"), 0.0)), ("bind", num(sbb.get("attack@unmoveable"), 0.0)), ("stun", num(sbb.get("attack@stun"), 0.0))];
    let s2 = SkillSpec {
        kind: Some("duration".into()), duration: pos_dur(rec.as_ref()),
        mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0)), ("batPct".into(), bat_mod(sbb.get("base_attack_time"), &chess, &desc_of(rec.as_ref())))]),
        on_start: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| { bt.units[c.unit].mem.insert("kichiCycle".into(), json!(0)); })),
        on_attack: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let i = num(bt.units[unit].mem.get("kichiCycle"), 0.0);
            bt.units[unit].mem.insert("kichiCycle".into(), json!(i + 1.0));
            let (key, dur) = order[(i as usize) % order.len()];
            if !(dur > 0.0) { return; }
            for t in c.targets.clone() { if bt.units[t].alive && bt.units[t].side == Side::Enemy { bt.apply_status(t, key, StatusOpts { duration: Some(dur), source: Some(unit), ..Default::default() }); } }
        })),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, None, vec![(S2, s2)]);
    let (scale, max) = (num(t0.get("damage_scale"), 0.0), crate::jsmath::max(0.0, num(t0.get("max_stack_cnt"), 0.0).floor()));
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if !(scale > 0.0) || !(max > 0.0) { return; }
            let seen: Rc<RefCell<Vec<String>>> = Default::default();
            let apply: Rc<dyn Fn(&mut Battle)> = { let seen = seen.clone(); Rc::new(move |b2: &mut Battle| {
                let n = seen.borrow().len() as f64;
                if !(n > 0.0) { return; }
                let mut bs = BuffSpec::new("kichi:luck"); bs.mods = Some(vec![("dmgDealtMul".into(), 1.0 + scale * n)]); bs.persist = true; bs.allow_dead = true; bs.refresh = Some(Refresh::Replace); bs.tags = vec!["talent".into()];
                b2.add_buff(unit, bs);
            }) };
            { let apply = apply.clone(); bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { apply(b2); } }), 0.0, Owner::Unit(unit), false); }
            bt.on("kill", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let v = match (c.killer, c.victim) { (Some(k), Some(v)) if k == unit && b2.units[v].side == Side::Enemy => v, _ => return };
                let id = b2.units[v].def_id.clone();
                if id.is_empty() { return; }
                if seen.borrow().contains(&id) || seen.borrow().len() as f64 >= max { return; }
                seen.borrow_mut().push(id);
                apply(b2);
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}

// ---------------------------------------------------------------- 历阵锐枪芬 fang2 (S2)
pub fn fang2(b: &mut Battle, u: UId) -> Kit {
    const S1: &str = "skchr_fang2_1"; const S2: &str = "skchr_fang2_2";
    let chess = b.units[u].def.op().raw.clone();
    let md = module_bb(&chess);
    let ratio = if num(md.get("withdraw_cost_recover_ratio"), 0.0) > 0.0 { num(md.get("withdraw_cost_recover_ratio"), 0.0) }
        else if chess.get("trait").and_then(|t| t.get("desc")).and_then(|x| x.as_str()).map(|s| s.contains("撤退时返还")).unwrap_or(false) { 1.0 } else { 0.0 };
    let extra = num(rec_bb(skill_rec(&chess, S1).as_ref()).get("cost"), 0.0);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S2) { todo!("fang2 skill {:?}", sid); }
    let rec = skill_rec(&chess, S2); let sbb = rec_bb(rec.as_ref());
    let s2 = SkillSpec {
        id: Some(S2.into()), kind: Some("duration".into()), duration: pos_dur(rec.as_ref()), activate_on_deploy: true,
        mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0)), ("defPct".into(), num(sbb.get("def"), 0.0)), ("blockCnt".into(), num(sbb.get("block_cnt"), 0.0))]),
        attack: Some(ProfileOv { hit_all_blocked: Some(true), ..Default::default() }),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, None, vec![(S2, s2)]);
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if extra > 0.0 {
                bt.on("kill", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.killer != Some(unit) { return; }
                    if b2.units[unit].skill.as_ref().map(|s| s.active && s.id == S1).unwrap_or(false) { let o = b2.units[unit].owner_id.clone(); b2.add_dp(o.as_deref(), extra); }
                }), 0.0, Owner::Unit(unit), false);
            }
            if ratio > 0.0 {
                bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.unit != Some(unit) || c.reason.as_deref() != Some("retreat") { return; }
                    let (o, cost) = (b2.units[unit].owner_id.clone(), b2.units[unit].base.cost);
                    b2.add_dp(o.as_deref(), cost * ratio);
                }), 0.0, Owner::Unit(unit), false);
            }
        })),
        ..Default::default()
    }
}
