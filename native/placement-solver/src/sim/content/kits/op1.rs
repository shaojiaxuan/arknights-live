//! High-frequency operator kits: op-heyak (S1, S2), op-vvana (S3), op-amgoat (S3), op-ebnhlz (S1), ver-greyy2.
//! Only the skills the V3_1 bot loadouts select are ported; the others are todo.
use super::{bat_mod, give_sp, is_elite_enemy, module_bb, num, on_hit_by, rec_bb, selected_skill_id, skill_rec, stat_buff, tagged, talent_bb, toggle_buff, trait_bb, up, allies_for, install_aura, enemies_in_grid, is_main_hit, charge_kind, pos_dur};
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::defs::Grid;
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn any_rule() -> crate::sim::queries::TargetRule { crate::sim::queries::TargetRule { can_hit_fly: true, ..Default::default() } }
fn enemies_in(b: &mut Battle, unit: UId) -> Vec<UId> { let keys = b.units[unit].range_keys.clone(); b.enemies_in_keys(&keys, Some(unit), Some(any_rule())) }
fn status(b: &mut Battle, t: UId, key: &str, duration: f64, value: Option<f64>, source: Option<UId>) { b.apply_status(t, key, StatusOpts { duration: Some(duration), value, source, ..Default::default() }); }
fn roguelike_only(chess: &Value) -> bool { chess.get("trait").and_then(|t| t.get("moduleDesc")).and_then(|x| x.as_str()).map(|s| s.contains("集成战略")).unwrap_or(false) }
fn skill_on(b: &Battle, u: UId, id: &str) -> bool { b.units[u].skill.as_ref().map(|s| s.active && s.id == id).unwrap_or(false) }
fn has_hp(b: &Battle, t: UId) -> bool { b.has_hp(t) }
fn is_elite(b: &Battle, e: UId) -> bool { let x = &b.units[e]; x.is_boss || matches!(&x.def, Def::Enemy(d) if d.rank == "ELITE" || d.rank == "BOSS") }
fn set_grid(b: &mut Battle, u: UId, g: &Grid) { if g.is_empty() || &b.units[u].range_grid == g { return; } b.units[u].range_grid = g.clone(); b.refresh_range(u); }

// ---------------------------------------------------------------- 霍尔海雅 heyak (S1, S2)
const AWAY_TAG: &str = "heyak:away";
const WEIGHTLESS_KEY: &str = "heyak:weightless";
pub fn heyak(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let (t0, t1) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let isw = roguelike_only(&chess);
    let module = if chess.get("module").map(|m| crate::jsv::truthy(m.get("active"))).unwrap_or(false) {
        let id = chess["module"].get("id").cloned();
        chess.get("modules").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|m| m.get("uniEquipId") == id.as_ref()).cloned())
    } else { None };
    let mut rider = serde_json::Map::new();
    if !isw { if let Some(m) = &module { for t in m.get("talentChanges").and_then(|x| x.as_array()).cloned().unwrap_or_default() { if t.get("talentIndex").and_then(|x| x.as_i64()) == Some(-1) { if let Some(bb) = t.get("bb").and_then(|x| x.as_object()) { for (k, v) in bb { rider.insert(k.clone(), v.clone()); } } } } } }
    let tb = if isw { Value::Object(Default::default()) } else { trait_bb(&chess) };
    let pen = num(tb.get("magic_resist_penetrate_fixed"), 0.0);
    let sid = selected_skill_id(b, u);
    let s1 = skill_rec(&chess, "skchr_heyak_1");
    let b1 = rec_bb(s1.as_ref());
    let s2r = skill_rec(&chess, "skchr_heyak_2");
    let b2 = rec_bb(s2r.as_ref());
    // shots = max(1, floor(textCount(String(s2?.desc ?? ''), /(\d+)连发/, SHOTS 9, 'burst')))
    let s2desc = match s2r.as_ref().and_then(|r| r.get("desc")) { Some(Value::String(x)) => x.clone(), None | Some(Value::Null) => String::new(), Some(v) => v.to_string() };
    let shots = crate::jsmath::max(1.0, super::text_count(&s2desc, "", "连发", 9.0).floor()) as usize;
    let (prob2, lev2) = (num(b2.get("attack@prob"), 0.0), num(b2.get("attack@levitate"), 0.0));
    let skill = match sid.as_deref() {
        Some("skchr_heyak_1") => Some(Rc::new(SkillSpec { kind: Some(if num(s1.as_ref().and_then(|r| r.get("maxChargeTime")), 1.0) > 1.0 { "charges".into() } else { "instant".into() }),
            targeting: Some(Targeting { max_targets: Some(2.0), ..Default::default() }), attack: Some(ProfileOv { atk_scale: Some(num(b1.get("atk_scale"), 1.0)), ..Default::default() }), ..Default::default() })),
        // S2 群星逶迤: attack@atk_scale × ATK per shot (the shots: beforeAttack in install)
        Some("skchr_heyak_2") => Some(Rc::new(SkillSpec { kind: Some("duration".into()), attack: Some(ProfileOv { atk_scale: Some(num(b2.get("attack@atk_scale"), 1.0)), ..Default::default() }), ..Default::default() })),
        o => todo!("heyak skill {:?}", o),
    };
    let (sc, sil, hi) = (num(t0.get("atk_scale"), 1.0), num(t0.get("silence"), 0.0), num(t1.get("hp_ratio"), 1.0));
    let fragile = (( num(rider.get("damage_scale"), 1.0) - 1.0) * 1e6).round() / 1e6; let lo = num(rider.get("hp_ratio"), 0.0);
    let sp = num(tb.get("sp"), 0.0); let lev = num(b1.get("levitate"), 0.0);
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| {
                on_hit_by(bt, unit, Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let d = c.info.clone().unwrap(); let t = c.target.unwrap();
                    if !d.borrow().is_attack || tagged(&d.borrow(), AWAY_TAG) || !b2.units[t].is_flying() { return; }
                    if sc != 1.0 { d.borrow_mut().amount *= sc; }
                    if sil > 0.0 && b2.units[t].alive { status(b2, t, "silence", sil, None, Some(unit)); }
                }), 0.0);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| {
                bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                    let on = up(b2, unit);
                    let in_range = if on { enemies_in(b2, unit) } else { vec![] };
                    let mut __li = 0usize;
                    while __li < b2.enemies.len() { let e = b2.enemies[__li]; __li += 1;
                        if !b2.units[e].alive { continue; }
                        let mine = b2.units[e].find_buff(WEIGHTLESS_KEY);
                        let want = on && in_range.contains(&e) && b2.units[e].hp_ratio() > hi + 1e-9
                            && !b2.units[e].buffs.iter().any(|x| { let x = x.borrow(); x.status.as_deref() == Some("weightless") && x.key != WEIGHTLESS_KEY });
                        if want && mine.is_none() { let mut bs = BuffSpec::new(WEIGHTLESS_KEY); bs.status = Some("weightless".into()); bs.visible = true; bs.mods = Some(vec![("massFlat".into(), -1.0)]); bs.source = Some(unit); b2.add_buff(e, bs); }
                        else if !want { if let Some(m) = mine { if m.borrow().source == Some(unit) { b2.remove_buff(e, &m); } } }
                    }
                }), 0.0, Owner::Unit(unit), false);
                if fragile > 0.0 {
                    bt.every(0.2, Rc::new(move |b2: &mut Battle, _s| {
                        if !up(b2, unit) { return; }
                        for e in enemies_in(b2, unit) { if b2.units[e].hp_ratio() < lo - 1e-9 { status(b2, e, "artsFragile", 0.3, Some(fragile), Some(unit)); } }
                    }), Owner::Unit(unit), true);
                }
            }),
        ],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if pen > 0.0 { stat_buff(bt, unit, "trait:heyak:resIgnore", vec![("resIgnoreFlat".into(), pen)]); }
            if sp > 0.0 {
                bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) { return; }
                    let d = match &c.info { Some(d) => d.clone(), None => return };
                    let ok = { let d = d.borrow(); d.is_attack && !d.is_splash && !tagged(&d, AWAY_TAG) };
                    if !ok || !c.target.map(|t| is_elite_enemy(b2, t)).unwrap_or(false) { return; }
                    give_sp(b2, unit, sp, "trait");
                }), 0.0, Owner::Unit(unit), false);
            }
            let sid_rt = bt.units[unit].skill.as_ref().map(|s| s.id.clone());
            if sid_rt.as_deref() == Some("skchr_heyak_2") {
                // 群星逶迤: the shots, each at a random enemy of her range, each rolling its 浮空 before 传承终焉
                bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.attacker != Some(unit) || !b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) || c.targets.is_empty() { return; }
                    let prof = crate::sim::ai::effective_profile(b2, unit);
                    let keys = b2.units[unit].range_keys.clone();
                    let mut cands = b2.enemies_in_keys(&keys, Some(unit), Some(prof.rule()));
                    for e in b2.blocked_targets(unit, Some(prof.rule())) { if !cands.contains(&e) { cands.push(e); } }
                    if cands.is_empty() { return; }
                    let mut out = Vec::with_capacity(shots);
                    for _ in 0..shots { let i = b2.rng.pick_idx(cands.len()).unwrap(); out.push(cands[i]); }
                    c.targets = out;
                }), 0.0, Owner::Unit(unit), false);
                on_hit_by(bt, unit, Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let d = c.info.clone().unwrap();
                    if !d.borrow().is_attack || !d.borrow().is_skill || !(prob2 > 0.0) || !(lev2 > 0.0) { return; }
                    if b2.rng.chance(prob2) { status(b2, c.target.unwrap(), "levitate", lev2, None, Some(unit)); }
                }), 10.0);
                return;
            }
            if sid_rt.as_deref() != Some("skchr_heyak_1") { return; }
            let lift: Rc<Cell<Option<UId>>> = Rc::new(Cell::new(None));
            let l2 = lift.clone();
            bt.on("beforeAttack", Rc::new(move |_b2: &mut Battle, c: &mut Ctx| {
                if c.attacker != Some(unit) || !c.is_skill { return; }
                lift.set(if c.targets.len() == 1 { Some(c.targets[0]) } else { None });
            }), -10.0, Owner::Unit(unit), false);
            on_hit_by(bt, unit, Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let d = c.info.clone().unwrap();
                if !d.borrow().is_attack || !d.borrow().is_skill || l2.get() != c.target { return; }
                l2.set(None);
                if lev > 0.0 { status(b2, c.target.unwrap(), "levitate", lev, None, Some(unit)); }
            }), 10.0);
        })),
        ..Default::default()
    }
}

// ---------------------------------------------------------------- 薇薇安娜 vvana (S3)
const RANGE_3_2: [(f64, f64); 4] = [(0.0, 0.0), (0.0, 1.0), (0.0, 2.0), (0.0, 3.0)];
const CANDLE_KEY: &str = "talent:vvana:candle";
const SHIELD_KEY: &str = "talent:vvana:shield";
const AFTD_TAG: &str = "vvanaAftD";
fn vvana_set_layers(b: &mut Battle, unit: UId, n: f64) {
    if !(n > 0.0) { b.remove_buff_key(unit, SHIELD_KEY); return; }
    if let Some(h) = b.units[unit].find_buff(SHIELD_KEY) { h.borrow_mut().data.insert("n".into(), n.into()); return; }
    let mut bs = BuffSpec::new(SHIELD_KEY); bs.data.insert("n".into(), n.into()); bs.visible = true; bs.tags = vec!["talent".into()];
    bs.injury_fn = Some(Rc::new(move |bt: &mut Battle, ev: &mut crate::sim::attack::InjuryEvent| {
        let n = ev.buff.borrow().data.get("n").and_then(|x| x.as_f64()).unwrap_or(0.0);
        if ev.source.map(|s| bt.units[s].side != Side::Enemy).unwrap_or(true) || ev.dmg.borrow().apply_way == "RANGED" || !(n > 0.0) { return; }
        if !ev.block(bt, None) { return; }
        vvana_set_layers(bt, unit, n - 1.0);
    }));
    b.add_buff(unit, bs);
}
pub fn vvana(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let (t0, t1) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let tb = trait_bb(&chess);
    let b3 = rec_bb(skill_rec(&chess, "skchr_vvana_3").as_ref());
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_vvana_3") { todo!("vvana skill {:?}", sid); }
    let casts = Rc::new(Cell::new(0.0)); let later = Rc::new(Cell::new(false));
    let own = b.units[u].def.op().range_grid.clone();
    let r32: Grid = RANGE_3_2.to_vec();
    let (c1, l1, c2, l2, l3) = (casts.clone(), later.clone(), casts.clone(), later.clone(), later.clone());
    let (g1, g2, own2) = (r32.clone(), r32.clone(), own.clone());
    let enh = b3.get("enhance_duration").cloned();
    let skill = Some(Rc::new(SkillSpec {
        kind: Some("duration".into()),
        mods: Some(vec![("batPct".into(), bat_mod(b3.get("base_attack_time"), &chess, "")), ("atkPct".into(), num(b3.get("atk"), 0.0)), ("defPct".into(), num(b3.get("def"), 0.0)), ("resFlat".into(), num(b3.get("magic_resistance"), 0.0))]),
        targeting: Some(Targeting { priority: Some("elite".into()), ..Default::default() }),
        attack: Some(ProfileOv { hits_fn: Some(Rc::new(move |_b: &mut Battle, _u: UId, _i: &crate::sim::ai::HitInfo| if l3.get() { 3.0 } else { 2.0 })), ..Default::default() }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let lat = c1.get() >= 1.0; c1.set(c1.get() + 1.0); l1.set(lat);
            if !lat { return; }
            let d = bt.units[c.unit].skill.as_ref().unwrap().duration;
            let tl = crate::jsmath::max(0.01, num(enh.as_ref(), d));
            bt.units[c.unit].skill.as_mut().unwrap().time_left = tl;
            set_grid(bt, c.unit, &g1);
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            if l2.get() { set_grid(bt, c.unit, &own2); }
            l2.set(false);
            if c2.get() >= 1.0 { bt.skill_set_trigger(c.unit, "ACTIVE_RANGE", Some(g2.clone())); }
        })),
        ..Default::default()
    }));
    let (dsm, drp, sup, ep) = (num(t0.get("damage_scale_m"), 0.0), num(t0.get("damage_resistance_pm"), 0.0), num(t0.get("super_scale"), 1.0), num(t0.get("ep_damage_ratio_m"), 0.0));
    let (p, max) = (num(t1.get("prob"), 0.0), crate::jsmath::max(1.0, num(t1.get("max_stack_cnt"), 1.0).floor()));
    let s3_scale = num(b3.get("talent_scale"), 1.0);
    let er = num(tb.get("ep_damage_ratio"), 0.0);
    let fragile = num(tb.get("damage_scale"), 1.0) - 1.0;
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| {
                let candle: Rc<Cell<Option<f64>>> = Rc::new(Cell::new(None));
                let check = { let candle = candle.clone(); Rc::new(move |b2: &mut Battle| {
                    if !up(b2, unit) { return; }
                    let elite = enemies_in(b2, unit).into_iter().any(|e| is_elite(b2, e)) || b2.units[unit].blocking.iter().any(|&e| is_elite(b2, e));
                    let f = if elite { sup } else { 1.0 };
                    if candle.get() == Some(f) && b2.units[unit].find_buff(CANDLE_KEY).is_some() { return; }
                    candle.set(Some(f));
                    let mut bs = BuffSpec::new(CANDLE_KEY); bs.mods = Some(vec![("artsDealtMul".into(), 1.0 + dsm * f), ("physTakenMul".into(), 1.0 - drp * f), ("artsTakenMul".into(), 1.0 - drp * f)]);
                    bs.data.insert("f".into(), f.into()); bs.tags = vec!["talent".into()];
                    b2.add_buff(unit, bs);
                }) };
                let (k1, k2, k3, k4) = (check.clone(), check.clone(), check.clone(), check);
                bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| k1(b2)), 0.0, Owner::Unit(unit), false);
                bt.on("battleStart", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| k2(b2)), 0.0, Owner::Unit(unit), false);
                let cd = candle.clone();
                bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { cd.set(None); k3(b2); } }), 0.0, Owner::Unit(unit), false);
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.source == Some(unit) || c.target == Some(unit) { k4(b2); } }), 100.0, Owner::Unit(unit), false);
                if ep > 0.0 { todo!("vvana candle burn (ep_damage_ratio_m)"); }
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| {
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) { return; }
                    let t = match c.target { Some(t) => t, None => return };
                    if !is_elite(b2, t) || !up(b2, unit) { return; }
                    let have = b2.units[unit].find_buff(SHIELD_KEY).and_then(|x| x.borrow().data.get("n").and_then(|v| v.as_f64())).unwrap_or(0.0);
                    if have >= max { return; }
                    let prob = p * if skill_on(b2, unit, "skchr_vvana_3") { s3_scale } else { 1.0 };
                    if !(prob > 0.0) || !b2.rng.chance(prob) { return; }
                    vvana_set_layers(b2, unit, have + 1.0);
                }), 50.0, Owner::Unit(unit), false);
            }),
        ],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            let (c3, l4, own3) = (casts.clone(), later.clone(), own.clone());
            bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(unit) { return; }
                c3.set(0.0); l4.set(false);
                set_grid(b2, unit, &own3);
                if b2.units[unit].skill.as_ref().map(|s| s.id == "skchr_vvana_3").unwrap_or(false) { b2.skill_set_trigger(unit, "DEFAULT", None); }
            }), 0.0, Owner::Unit(unit), false);
            if er > 0.0 {
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let t = match c.target { Some(t) => t, None => return };
                    if c.source != Some(unit) || b2.units[t].side != Side::Enemy || c.info.as_ref().map(|d| tagged(&d.borrow(), AFTD_TAG)).unwrap_or(false) || !has_hp(b2, t) || b2.units[t].find_buff("burnBurst").is_none() { return; }
                    let atk = b2.units[unit].s().atk;
                    // ADDITION (2026-12-11, op-vvana.js): an appended hit feeds no output riders (奥术, 伊比利亚骨刺刀 skip ADDITION);
                    // typed BUFF it fed both in a loop and solo leaders fell in under a second
                    b2.deal_damage(Some(unit), t, DmgOpts { amount: atk * er, typ: "elemental".into(), element: Some("burn".into()), can_dodge: Some(false), attack_type: Some("ADDITION".into()), apply_way: Some("NONE".into()), tags: vec![AFTD_TAG.into(), "addition".into()], ..Default::default() }); // upstream febfd553: not a dot
                }), 50.0, Owner::Unit(unit), false);
            }
            if fragile > 0.0 {
                bt.every(0.2, Rc::new(move |b2: &mut Battle, _s| {
                    if !up(b2, unit) { return; }
                    for e in b2.units[unit].blocking.clone() { if b2.units[e].alive { status(b2, e, "artsFragile", 0.3, Some(fragile), Some(unit)); } }
                }), Owner::Unit(unit), false);
            }
        })),
        ..Default::default()
    }
}

// ---------------------------------------------------------------- 艾雅法拉 amgoat (S3)
const X3: [(f64, f64); 25] = [(3.0, 0.0), (2.0, -1.0), (2.0, 0.0), (2.0, 1.0), (1.0, -2.0), (1.0, -1.0), (1.0, 0.0), (1.0, 1.0), (1.0, 2.0), (0.0, -3.0), (0.0, -2.0), (0.0, -1.0),
    (0.0, 0.0), (0.0, 1.0), (0.0, 2.0), (0.0, 3.0), (-1.0, -2.0), (-1.0, -1.0), (-1.0, 0.0), (-1.0, 1.0), (-1.0, 2.0), (-2.0, -1.0), (-2.0, 0.0), (-2.0, 1.0), (-3.0, 0.0)];
fn is_caster(b: &Battle, a: UId) -> bool { b.units[a].kind == Kind::Op && b.units[a].def.op().profession == "CASTER" }
pub fn amgoat(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let (t0, t1) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let carried = chess.get("talents").and_then(|x| x.as_array()).and_then(|a| a.iter().filter(|t| t.is_object() && t.get("index").and_then(|x| x.as_i64()) != Some(-1)).next().cloned())
        .and_then(|t| t.get("desc").and_then(|x| x.as_str()).map(|s| s.contains("携带时"))).unwrap_or(false);
    let s3 = skill_rec(&chess, "skchr_amgoat_3");
    let b3 = rec_bb(s3.as_ref());
    let max_lava = crate::jsmath::max(1.0, num(b3.get("attack@max_target"), 1.0).floor()) as usize;
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_amgoat_3") { todo!("amgoat skill {:?}", sid); }
    let grid = super::grid_of(s3.as_ref()).filter(|_| s3.as_ref().map(|r| r.get("rangeGrid").map(|g| !g.is_null()).unwrap_or(false)).unwrap_or(false));
    let grid = match s3.as_ref().and_then(|r| r.get("rangeGrid")).filter(|g| !g.is_null()) { Some(Value::Array(a)) => a.iter().map(|p| (p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0))).collect(), _ => { let _ = grid; X3.to_vec() } };
    let skill = Some(Rc::new(SkillSpec { kind: Some("duration".into()), mods: Some(vec![("atkPct".into(), num(b3.get("atk"), 0.0)), ("batPct".into(), bat_mod(b3.get("base_attack_time"), &chess, ""))]),
        targeting: Some(Targeting { range_grid: Some(grid), all_in_range: Some(true), ..Default::default() }), ..Default::default() }));
    let a = num(t0.get("atk"), 0.0);
    let (sp_lo, sp_hi, as_lo, as_hi, max_rule) = (num(t1.get("sp_min"), 0.0), num(t1.get("sp_max"), 0.0), num(t1.get("attack_speed_min"), 0.0), num(t1.get("attack_speed_max"), 0.0), num(t1.get("factor"), 0.0) > 0.0);
    let rogue = roguelike_only(&chess);
    let tb = trait_bb(&chess);
    let (pen, tsp) = (num(tb.get("magic_resist_penetrate_fixed"), 0.0), num(tb.get("sp"), 0.0));
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| {
                if !(a > 0.0) { return; }
                if carried {
                    bt.every(0.5, Rc::new(move |b2: &mut Battle, _s| {
                        for x in allies_for(b2, unit) {
                            if !is_caster(b2, x) { continue; }
                            if let Some(cur) = b2.units[x].find_buff("talent:amgoat:casters") { let c = cur.borrow(); if c.source != Some(unit) && c.data.get("v").and_then(|v| v.as_f64()).unwrap_or(0.0) > a && c.time_left > 0.05 { continue; } }
                            let mut bs = BuffSpec::new("talent:amgoat:casters"); bs.duration = Some(0.6); bs.mods = Some(vec![("atkPct".into(), a)]); bs.source = Some(unit); bs.data.insert("v".into(), a.into()); bs.tags = vec!["aura".into()];
                            b2.add_buff(x, bs);
                        }
                    }), Owner::Unit(unit), true);
                } else { install_aura(bt, unit, "talent:amgoat:casters", a, 0.5, Rc::new(|b2: &mut Battle, x: UId| is_caster(b2, x)), vec![("atkPct".into(), a)]); }
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| {
                bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.unit != Some(unit) || !b2.units[unit].alive { return; }
                    let top = max_rule && {
                        let keys = b2.units[unit].range_keys.clone();
                        let rule = b2.units[unit].profile.as_ref().map(|p| p.rule());
                        let es = b2.enemies.clone();
                        es.into_iter().any(|e| is_elite_enemy(b2, e) && b2.can_target_enemy(Some(unit), e, rule) && super::body_in_range(b2, e, &keys))
                    };
                    let mut draw = |b2: &mut Battle, lo: f64, hi: f64| if hi > lo { if top { hi.ceil() - 1.0 } else { b2.rng.range(lo, hi).floor() } } else { 0.0 };
                    let sp = draw(b2, sp_lo, sp_hi);
                    if sp > 0.0 { give_sp(b2, unit, sp, "talent"); }
                    let asp = draw(b2, as_lo, as_hi);
                    if asp > 0.0 { let mut bs = BuffSpec::new("talent:amgoat:wildfire"); bs.mods = Some(vec![("aspd".into(), asp)]); bs.tags = vec!["talent".into()]; b2.add_buff(unit, bs); }
                }), 0.0, Owner::Unit(unit), false);
            }),
        ],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if !rogue {
                if pen > 0.0 { stat_buff(bt, unit, "trait:amgoat:resIgnore", vec![("resIgnoreFlat".into(), pen)]); }
                if tsp > 0.0 {
                    bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                        if c.source != Some(unit) { return; }
                        let d = match &c.info { Some(d) => d.clone(), None => return };
                        let ok = { let d = d.borrow(); d.is_attack && !d.is_splash && !tagged(&d, "amgoat:ignite") };
                        if !ok || !c.target.map(|t| is_elite_enemy(b2, t)).unwrap_or(false) { return; }
                        give_sp(b2, unit, tsp, "trait");
                    }), 0.0, Owner::Unit(unit), false);
                }
            }
            bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.attacker != Some(unit) || !b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) || c.targets.len() <= max_lava { return; }
                let mut t = c.targets.clone(); b2.rng.shuffle(&mut t); t.truncate(max_lava); c.targets = t;
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}

// ---------------------------------------------------------------- 埃尼斯 ebnhlz (S1)
const REMNANT: &str = "token_10024_ebnhlz_rcube";
#[derive(Default, Clone, Copy)]
struct ERec { n: f64, e: f64, s1: bool, s3: bool }
#[derive(Default)]
struct Ebn { n: f64, e: f64, q: Vec<(UId, Vec<ERec>)> }
type EbnRef = Rc<RefCell<Option<Ebn>>>;
fn with_ebn<R>(st: &EbnRef, f: impl FnOnce(&mut Ebn) -> R) -> R { let mut g = st.borrow_mut(); if g.is_none() { *g = Some(Ebn::default()); } f(g.as_mut().unwrap()) }
fn elite_or_leader(b: &Battle, e: UId) -> bool { let x = &b.units[e]; x.is_boss || matches!(&x.def, Def::Enemy(d) if d.rank == "ELITE" || d.rank == "BOSS") }
/// 闪回: activation radius = effect radius; the blast lands REMNANT_DELAY s after the activation; life without talent
const REMNANT_RADIUS: f64 = 1.35;
const REMNANT_DELAY: f64 = 0.93;
const REMNANT_LIFE: f64 = 30.0;
fn ground_rule() -> crate::sim::queries::TargetRule { crate::sim::queries::TargetRule { can_hit_fly: false, ground_only: true, ..Default::default() } }
/// remnantTileOk(battle, r, c): inside the field, deployable (全部位) and free
fn remnant_tile_ok(b: &Battle, r: i32, c: i32) -> bool { b.grid.in_rect(r, c) && b.grid.can_stand(r, c, true) && !b.is_reserved_tile(r, c) }
/// hasRemnantTile(battle, unit)
fn has_remnant_tile(b: &Battle, unit: UId) -> bool { b.units[unit].range_keys.iter().any(|&k| remnant_tile_ok(b, k.div_euclid(crate::sim::COLS), k.rem_euclid(crate::sim::COLS))) }
/// remnantTiles(battle, unit): free placeable tiles of his range — those holding a selectable ground enemy first (by the best
/// of them in his target order), then by the distance to the nearest selectable ground enemy, then at random
fn remnant_tiles(b: &mut Battle, unit: UId) -> Vec<(i32, i32)> {
    let cols = crate::sim::COLS;
    let mut tiles: Vec<(i32, i32)> = vec![];
    for k in b.units[unit].range_keys.clone() { let (r, c) = (k.div_euclid(cols), k.rem_euclid(cols)); if remnant_tile_ok(b, r, c) { tiles.push((r, c)); } }
    if tiles.is_empty() { return tiles; }
    let mut foes: Vec<UId> = b.enemies.clone().into_iter().filter(|&e| b.can_target_enemy(Some(unit), e, Some(ground_rule()))).collect();
    b.sort_enemy_targets(unit, &mut foes, None);
    let mut rank: Vec<(i32, f64)> = vec![];
    for (i, &e) in foes.iter().enumerate() {
        let k = crate::jsmath::round(b.units[e].y) as i32 * cols + crate::jsmath::round(b.units[e].x) as i32;
        if !rank.iter().any(|x| x.0 == k) { rank.push((k, i as f64)); }
    }
    b.rng.shuffle(&mut tiles);
    let mut keyed: Vec<(i32, i32, f64, f64, f64)> = tiles.iter().enumerate().map(|(i, &(r, c))| {
        let on = rank.iter().find(|x| x.0 == r * cols + c).map(|x| x.1).unwrap_or(f64::INFINITY);
        let mut d = f64::INFINITY;
        for &e in &foes { d = crate::jsmath::min(d, crate::sim::detmath::hypot(b.units[e].x - c as f64, b.units[e].y - r as f64)); }
        (r, c, i as f64, on, d)
    }).collect();
    keyed.sort_by(|a, z| crate::sim::queries::js_chain(&[a.3 - z.3, a.4 - z.4, a.2 - z.2]));
    keyed.into_iter().map(|x| (x.0, x.1)).collect()
}
/// remnantKit(owner): 旧日残影 — no attack; 闪回 once (a selectable ground enemy within REMNANT_RADIUS ⇒ REMNANT_DELAY s later
/// the blast and the inward push, then it withdraws); its life
fn remnant_kit(owner: UId) -> Kit {
    Kit {
        skill: None,
        trait_: Some(ProfileOv { no_attack: Some(true), ..Default::default() }),
        install: Some(Rc::new(move |bt: &mut Battle, t: UId| {
            let (scale, force, life) = {
                let d = bt.units[t].def.op();
                let bb = d.skill.as_ref().map(|s| Value::Object(s.bb.clone())).unwrap_or(Value::Object(Default::default()));
                let life = d.talents.iter().find(|x| x.bb.get("duration").map(|v| !v.is_null()).unwrap_or(false)).and_then(|x| x.bb.get("duration").cloned());
                (num(bb.get("atk_scale"), 1.0), num(bb.get("force"), 1.0), num(life.as_ref(), REMNANT_LIFE))
            };
            let flash: Rc<Cell<bool>> = Rc::new(Cell::new(false));
            let f1 = flash.clone();
            bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(t) { return; }
                let seq = b2.units[t].deploy_seq;
                f1.set(false);
                if life > 0.0 { b2.after(life, Rc::new(move |b3: &mut Battle, _s: &crate::sim::hooks::SchedRef| { if b3.units[t].alive && b3.units[t].deploy_seq == seq { b3.retreat(t, "expired", true, false); } }), Owner::Unit(t), false); }
            }), 0.0, Owner::Unit(t), false);
            bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                if !b2.units[t].alive || flash.get() { return; }
                let (x, y) = (b2.units[t].x, b2.units[t].y);
                let near = b2.foes_in_radius(x, y, REMNANT_RADIUS, true);
                if !near.into_iter().any(|e| !b2.units[e].is_flying() && b2.can_target_enemy(Some(t), e, Some(ground_rule()))) { return; }
                flash.set(true);
                let seq = b2.units[t].deploy_seq;
                b2.after(REMNANT_DELAY, Rc::new(move |b3: &mut Battle, _s: &crate::sim::hooks::SchedRef| {
                    if !b3.units[t].alive || b3.units[t].deploy_seq != seq { return; }
                    let atk = b3.units[owner].s().atk;
                    let (x, y) = (b3.units[t].x, b3.units[t].y);
                    for e in b3.foes_in_radius(x, y, REMNANT_RADIUS, true) {
                        if b3.units[e].is_flying() || !b3.can_target_enemy(Some(t), e, Some(ground_rule())) { continue; }
                        b3.deal_damage(Some(t), e, DmgOpts { amount: atk * scale, typ: "arts".into(), is_skill: true, tags: vec!["summon".into(), "ebnhlz:flashback".into()], ..Default::default() });
                        if b3.units[e].alive { b3.push(e, force, crate::sim::displacement::PushOpts { from: Some(t), inward: true, ..Default::default() }); }
                    }
                    b3.retreat(t, "expired", true, false);
                }), Owner::Unit(t), false);
            }), 0.0, Owner::Unit(t), false);
        })),
        ..Default::default()
    }
}
pub fn ebnhlz(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let tb = trait_bb(&chess);
    let (t0, t1) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let hidden = module_bb(&chess);
    let s1 = skill_rec(&chess, "skchr_ebnhlz_1");
    let b1 = rec_bb(s1.as_ref());
    let b3 = rec_bb(skill_rec(&chess, "skchr_ebnhlz_3").as_ref());
    let n_max = crate::jsmath::max(1.0, num(tb.get("times"), 3.0).floor());
    let e_max = crate::jsmath::max(0.0, num(t0.get("times_2"), 0.0).floor());
    let energy_scale = num(t0.get("atk_scale"), 1.0);
    let s3_mult = num(b3.get("talent_scale_multiplier"), 1.0);
    let s1_scale = num(b1.get("attack@atk_scale"), 1.0);
    let (t2s, t2c, t2r, t2sp, t2e) = (num(t1.get("atk_scale"), 0.0), crate::jsmath::max(0.0, num(t1.get("cnt"), 0.0).floor()), num(t1.get("range_radius"), 1.1), num(t1.get("atk_scale_2"), 0.0), num(t1.get("element_atk_scale"), 0.0));
    let ep_ratio = num(hidden.get("ep_damage_ratio"), 0.0);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_ebnhlz_1") && sid.as_deref() != Some("skchr_ebnhlz_2") { todo!("ebnhlz skill {:?}", sid); }
    let st: EbnRef = Rc::new(RefCell::new(None));
    let skill = if sid.as_deref() == Some("skchr_ebnhlz_1") {
        let desc = super::desc_of(s1.as_ref());
        let grid = s1.as_ref().and_then(|r| match r.get("rangeGrid") { Some(Value::Array(a)) => Some(a.iter().map(|p| (p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0))).collect::<Grid>()), _ => None });
        Some(Rc::new(SkillSpec { kind: Some("duration".into()), mods: Some(vec![("batPct".into(), bat_mod(b1.get("base_attack_time"), &chess, &desc))]),
            targeting: Some(Targeting { range_grid: grid, ..Default::default() }), attack: Some(ProfileOv { atk_scale: Some(s1_scale), ..Default::default() }), ..Default::default() }))
    } else {
        // S2 荒芜回响: instant, trigger NEVER (the kit's tick casts it); spends the energies (elite first) and places
        // energies + 1 旧日残影 on the free placeable tiles of his range (remnantTiles); no tile ⇒ the charge given back
        let s0 = st.clone();
        Some(Rc::new(SkillSpec { kind: Some("instant".into()), trigger_rule: Some("NEVER".into()),
            on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                let unit = c.unit;
                let tiles = remnant_tiles(bt, unit);
                if tiles.is_empty() { bt.skill_add_charge(unit, 1.0); return; }
                let count = with_ebn(&s0, |v| {
                    let count = crate::jsmath::min(v.n + v.e + 1.0, tiles.len() as f64);
                    let mut spend = count - 1.0;
                    let from_e = crate::jsmath::min(v.e, spend);
                    v.e -= from_e; spend -= from_e;
                    v.n -= crate::jsmath::min(v.n, spend);
                    count
                }) as usize;
                for &(r, cc) in tiles.iter().take(count) { bt.spawn_token(unit, REMNANT, r, cc, Some(remnant_kit(unit))); }
            })), ..Default::default() }))
    };
    let yiyin = move |bt: &mut Battle, unit: UId, t: UId, attack_id: u64| {
        if !bt.units[t].alive { return; }
        let (tx, ty) = (bt.units[t].x, bt.units[t].y);
        let others: Vec<UId> = bt.foes_in_radius(tx, ty, t2r, true).into_iter().filter(|&e| e != t).collect();
        let atk = bt.units[unit].s().atk;
        let tags = vec!["talent".to_string(), "ebnhlz:yiyin".to_string()];
        if others.len() as f64 <= t2c { if t2s > 0.0 { bt.deal_damage(Some(unit), t, DmgOpts { amount: atk * t2s, typ: "arts".into(), attack_id, tags: tags.clone(), ..Default::default() }); } }
        else if t2sp > 0.0 { for e in others { bt.deal_damage(Some(unit), e, DmgOpts { amount: atk * t2sp, typ: "arts".into(), is_splash: true, attack_id, tags: tags.clone(), ..Default::default() }); } }
        if t2e > 0.0 && bt.units[t].alive && bt.units[t].find_buff("apoptosisBurst").is_some() { bt.deal_damage(Some(unit), t, DmgOpts { amount: atk * t2e, typ: "elemental".into(), element: Some("apoptosis".into()), attack_id, tags, ..Default::default() }); }
    };
    let (sa, sb, sc, sd, se) = (st.clone(), st.clone(), st.clone(), st.clone(), st.clone());
    let trait_ = ProfileOv {
        hits_fn: Some(Rc::new(|_b: &mut Battle, _u: UId, _i: &crate::sim::ai::HitInfo| 1.0)),
        trait_on_each_hit: Some(Rc::new(move |bt: &mut Battle, unit: UId, victim: UId, hc: &crate::sim::professions::EachHit| {
            if hc.kind != "main" || bt.units[victim].side != Side::Enemy { return; }
            let rec = with_ebn(&sa, |v| { let i = v.q.iter().position(|x| x.0 == victim); match i { Some(i) => { let r = if v.q[i].1.is_empty() { None } else { Some(v.q[i].1.remove(0)) }; if v.q[i].1.is_empty() { v.q.remove(i); } r } None => None } });
            yiyin(bt, unit, victim, hc.attack_id);
            let rec = match rec { Some(r) => r, None => return };
            let per = (if rec.s1 { s1_scale } else { 1.0 }) * energy_scale * (if rec.s3 { s3_mult } else { 1.0 });
            let mut i = 0.0;
            while i < rec.n + rec.e && bt.units[victim].alive {
                let (atk, asm) = { let s = bt.units[unit].s(); (s.atk, s.atk_scale_mul) };
                bt.deal_damage(Some(unit), victim, DmgOpts { amount: atk * per * asm, typ: "arts".into(), is_attack: true, is_skill: hc.is_skill, attack_id: hc.attack_id, tags: vec!["ebnhlz:energy".into()], ..Default::default() });
                yiyin(bt, unit, victim, hc.attack_id);
                i += 1.0;
            }
        })),
        store_energy: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            let s3 = skill_on(bt, unit, "skchr_ebnhlz_3");
            with_ebn(&sb, |v| {
                if s3 { if v.n + v.e >= n_max + e_max { return false; } v.e += 1.0; }
                else if v.n < n_max { v.n += 1.0; } else if v.e < e_max { v.e += 1.0; } else { return false; }
                true
            })
        })),
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            let s1 = sc.clone();
            bt.on("deploy", Rc::new(move |_b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { *s1.borrow_mut() = None; } }), 0.0, Owner::Unit(unit), false);
            let s2 = sc.clone();
            bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if let Some(x) = c.unit { if b2.units[x].side == Side::Enemy { with_ebn(&s2, |v| v.q.retain(|q| q.0 != x)); } } }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    };
    let aspd = num(hidden.get("attack_speed"), 0.0);
    Kit {
        skill, trait_: Some(trait_),
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            // S2 荒芜回响: cast at full SP with one free placeable tile in his range, no enemy needed
            if bt.units[unit].skill.as_ref().map(|s| s.id == "skchr_ebnhlz_2").unwrap_or(false) {
                bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                    let ok = b2.units[unit].skill.as_ref().map(|s| s.ready() && !s.active).unwrap_or(false);
                    if !ok || !up(b2, unit) || !b2.units[unit].can_act() || b2.units[unit].s().flags.has("silence") { return; }
                    if has_remnant_tile(b2, unit) { b2.skill_activate(unit, "SP_FULL", false); }
                }), 0.0, Owner::Unit(unit), false);
            }
            if aspd != 0.0 { let s = sd.clone(); toggle_buff(bt, unit, "trait:ebnhlz:stored", Rc::new(move |_b2: &mut Battle, _x: UId| with_ebn(&s, |v| v.n + v.e > 0.0)), vec![("aspd".into(), aspd)]); }
            if ep_ratio > 0.0 {
                bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let s = match c.source { Some(s) => s, None => return };
                    let t = match c.target { Some(t) => t, None => return };
                    if c.extra.get("type").and_then(|x| x.as_str()) != Some("arts") || !(c.amount > 0.0) || b2.units[t].side != Side::Enemy || !has_hp(b2, t) { return; }
                    if s != unit && !(b2.units[s].kind == Kind::Token && b2.units[s].def_id == REMNANT && b2.units[s].owner_unit == Some(unit)) { return; }
                    b2.deal_damage(Some(s), t, DmgOpts { typ: "element".into(), element: Some("apoptosis".into()), amount: c.amount * ep_ratio, tags: vec!["module".into(), "ebnhlz:decay".into()], ..Default::default() });
                }), 0.0, Owner::Unit(unit), false);
            }
            let s3 = se.clone();
            bt.on("attack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.attacker != Some(unit) || c.targets.is_empty() { return; }
                let (on1, on3) = (skill_on(b2, unit, "skchr_ebnhlz_1"), skill_on(b2, unit, "skchr_ebnhlz_3"));
                let tg = c.targets.clone();
                for (i, &t) in tg.iter().enumerate() {
                    if b2.units[t].side != Side::Enemy { continue; }
                    let elite = elite_or_leader(b2, t);
                    with_ebn(&s3, |v| {
                        let mut rec = ERec { n: 0.0, e: 0.0, s1: on1, s3: on3 };
                        if i == 0 { rec.n = v.n; v.n = 0.0; if elite { rec.e = v.e; v.e = 0.0; } }
                        match v.q.iter_mut().find(|q| q.0 == t) { Some(q) => q.1.push(rec), None => v.q.push((t, vec![rec])) }
                    });
                }
            }), 0.0, Owner::Unit(unit), false);
            bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(unit) { return; }
                let list: Vec<UId> = b2.ally_units.iter().copied().filter(|&t| b2.units[t].alive && b2.units[t].kind == Kind::Token && b2.units[t].def_id == REMNANT && b2.units[t].owner_unit == Some(unit)).collect();
                for t in list { b2.retreat(t, "expired", true, false); }
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}

// ---------------------------------------------------------------- 灰烬 greyy2 (ver-greyy2)
fn launch_ball(b: &mut Battle, unit: UId, sbb: &Value) {
    let aim = match enemies_in_grid(b, unit, None, 0, None, false, true).first() { Some(&a) => a, None => return };
    let (x, y) = (b.units[aim].x, b.units[aim].y);
    let iv = crate::jsmath::max(0.05, num(sbb.get("interval"), 1.5));
    let dur = num(sbb.get("projectile_delay_time"), 0.0);
    let (scale, prob, slow) = (num(sbb.get("atk_scale"), 0.0), num(sbb.get("prob"), 0.0), num(sbb.get("sluggish"), 0.0));
    let atk = Rc::new(Cell::new(b.units[unit].s().atk));
    let pulse = Rc::new(move |bt: &mut Battle| {
        if up(bt, unit) { atk.set(bt.units[unit].s().atk); }
        for e in bt.foes_in_radius(x, y, 1.0, true) {
            bt.deal_damage(Some(unit), e, DmgOpts { amount: atk.get() * scale, typ: "arts".into(), is_skill: true, tags: vec!["skill".into(), "greyy2:ball".into()], ..Default::default() });
            if bt.units[e].alive && slow > 0.0 && bt.rng.chance(prob) { status(bt, e, "sluggish", slow, None, Some(unit)); }
        }
    });
    pulse(b);
    if !(dur > 0.0) { return; }
    let elapsed = Rc::new(Cell::new(0.0));
    b.every(iv, Rc::new(move |bt: &mut Battle, sc: &crate::sim::hooks::SchedRef| {
        elapsed.set(elapsed.get() + iv);
        if elapsed.get() > dur + 1e-9 { sc.borrow_mut().cancelled = true; return; }
        pulse(bt);
    }), Owner::None, false);
}
pub fn greyy2(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let tb = trait_bb(&chess);
    let t0 = talent_bb(&chess, 0);
    let (slow_p, slow_d) = (num(t0.get("attack@prob"), 0.0), num(t0.get("attack@sluggish"), 0.0));
    let third = crate::jsv::truthy(tb.get("attack@enable_third_attack"));
    let sid = selected_skill_id(b, u);
    let skill = sid.as_deref().map(|id| {
        let rec = skill_rec(&chess, id);
        let sbb = rec_bb(rec.as_ref());
        Rc::new(match id {
            "skcom_quickattack[3]" => SkillSpec { id: Some(id.into()), kind: Some("duration".into()), duration: pos_dur(rec.as_ref()), mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0)), ("aspd".into(), num(sbb.get("attack_speed"), 0.0))]), ..Default::default() },
            "skchr_greyy2_2" => SkillSpec { id: Some(id.into()), kind: Some(charge_kind(rec.as_ref())), on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| launch_ball(bt, c.unit, &sbb))), ..Default::default() },
            _ => SkillSpec { id: Some(id.into()), kind: Some("instant".into()), ..Default::default() },
        })
    });
    Kit {
        skill,
        trait_: if third { Some(ProfileOv { shock_times: Some(3.0), ..Default::default() }) } else { None },
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if !(slow_p > 0.0) || !(slow_d > 0.0) { return; }
            on_hit_by(bt, unit, Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let t = c.target.unwrap();
                if !c.info.as_ref().map(|d| is_main_hit(&d.borrow())).unwrap_or(false) || !b2.units[t].alive { return; }
                if !b2.rng.chance(slow_p) { return; }
                status(b2, t, "sluggish", slow_d, None, Some(unit));
            }), 0.0);
        })),
        ..Default::default()
    }
}
