//! 自选 医疗 / 辅助 / 重装 kits: op-cgbird.js (夜莺 S3), op-slent2.js (淬羽赫默 S3), op-jesca2.js (涤火杰西卡 S3) — with
//! their talents, traits and modules, and the kits of their board token pieces (幻影, 夜灯, 机动盾牌). The other skills
//! are todo.
use super::super::{bat_mod, body_in_range, module_bb, num, select_spec, selected_skill_id, skill_rec, talent_bb, trait_bb, up};
use super::{allies_in_grid, ally_selectable, bb_of, grid_val, hold_protect, once, sk_active, sk_on};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::professions::Heal;
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn token_of(b: &Battle, t: UId, def: &str, owner: UId) -> bool { let x = &b.units[t]; x.kind == Kind::Token && x.def_id == def && x.owner_unit == Some(owner) }

// ---------------------------------------------------------------- 夜莺 cgbird
/// op-shining.js rangeAura(battle, unit, { key, value, mods, on })
fn range_aura(b: &mut Battle, unit: UId, key: &'static str, value: f64, mods: Mods, on: Rc<dyn Fn(&Battle) -> bool>) {
    const AURA: f64 = 0.2; const AURA_DUR: f64 = 0.25;
    b.every(AURA, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
        if !up(bt, unit) || !on(bt) { return; }
        for a in allies_in_grid(bt, unit) {
            if let Some(cur) = bt.units[a].find_buff(key) {
                let c = cur.borrow();
                if c.source != Some(unit) && c.source.map(|s| bt.units[s].alive).unwrap_or(false) && c.data.get("v").and_then(|x| x.as_f64()).unwrap_or(0.0) > value && c.time_left > 0.05 { continue; }
            }
            let mut bs = BuffSpec::new(key); bs.duration = Some(AURA_DUR); bs.mods = Some(mods.clone()); bs.source = Some(unit);
            bs.data.insert("v".into(), value.into()); bs.tags = vec!["aura".into()];
            bt.add_buff(a, bs);
        }
    }), Owner::Unit(unit), true);
}
/// moduleRange(chess): RIN-X "攻击范围扩大" — the picked module's own range grid (its talentIndex −1 change)
fn module_range(chess: &Value) -> Option<Vec<(f64, f64)>> {
    let golden = crate::jsv::truthy(chess.get("isGolden"));
    let on = chess.get("module").map(|m| crate::jsv::truthy(m.get("active"))).unwrap_or(false);
    let desc = chess.get("trait").and_then(|t| t.get("moduleDesc")).and_then(|x| x.as_str()).unwrap_or("");
    if !golden || !on || !desc.contains("攻击范围扩大") { return None; }
    let id = chess.get("module").and_then(|m| m.get("id")).cloned().unwrap_or(Value::Null);
    let rec = chess.get("modules").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|m| m.is_object() && m.get("uniEquipId") == Some(&id)).cloned())?;
    let g = rec.get("talentChanges").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|t| t.is_object() && t.get("talentIndex").and_then(|x| x.as_i64()) == Some(-1)
        && t.get("rangeGrid").and_then(|g| g.as_array()).map(|g| !g.is_empty()).unwrap_or(false)).cloned())?;
    grid_val(g.get("rangeGrid"))
}
/// PRTS 转瞬即逝的幻影 备注 "幻影的持有上限为3个"; seconds between two tries of a fallen 幻影 to come back
const PHANTOM_HOLD_CAP: f64 = 3.0;
const PHANTOM_RETRY: f64 = 0.25;
pub fn cgbird(b: &mut Battle, u: UId) -> Kit {
    const S3: &str = "skchr_cgbird_3";
    const PHANTOM: &str = "token_10003_cgbird_bird";
    let chess = b.units[u].def.op().raw.clone();
    let b3 = bb_of(&chess, S3);
    let s3r = skill_rec(&chess, S3);
    let (t0, t1) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let hidden = module_bb(&chess);
    let heals = num(hidden.get("attack@max_target"), 0.0).floor();
    let grid = module_range(&chess);
    let picked = chess.get("skill").and_then(|s| s.get("skillId")).and_then(|x| x.as_str()).map(|s| s.to_string());
    let token_id = chess.get("talents").and_then(|x| x.as_array()).and_then(|a| a.iter().find_map(|t| t.get("tokenKey").and_then(|k| k.as_str()).map(|s| s.to_string()))).unwrap_or_else(|| PHANTOM.into());
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S3) { todo!("cgbird skill {:?}", sid); }
    let s3 = SkillSpec { kind: Some("duration".into()), heal: Some(true), mods: Some(vec![("atkPct".into(), num(b3.get("atk"), 0.0))]),
        targeting: s3r.as_ref().and_then(|r| r.get("rangeGrid")).filter(|g| !g.is_null()).map(|g| Targeting { range_grid: grid_val(Some(g)), ..Default::default() }), ..Default::default() };
    let skill = select_spec(b, u, None, vec![(S3, s3)]);
    let shelter = Rc::new(move |b: &mut Battle, unit: UId| {
        let (r, hs) = (num(t0.get("magic_resistance"), 0.0), num(t0.get("heal_scale"), 1.0));
        if !(r > 0.0) && hs == 1.0 { return; }
        let mut mods: Mods = vec![];
        if r != 0.0 { mods.push(("resFlat".into(), r)); }
        if hs != 1.0 { mods.push(("healingTakenMul".into(), hs)); }
        range_aura(b, unit, "talent:cgbird:res", r + (hs - 1.0) * 100.0, mods, Rc::new(|_bt: &Battle| true));
    });
    // 转瞬即逝的幻影: the 幻影's talent (dodge, 流失) at each of its deployments, her stock, a fallen 幻影's return
    let phantom = Rc::new(move |b: &mut Battle, unit: UId| {
        let cnt = crate::jsmath::max(0.0, num(t1.get("cnt"), 0.0).floor());
        if !(cnt > 0.0) { return; }
        let stock = Rc::new(Cell::new(0.0f64)); // mem.phantomStock
        let (tid, st) = (token_id.clone(), stock.clone());
        b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let x = match c.unit { Some(x) => x, None => return };
            if x == unit { st.set(crate::jsmath::min(PHANTOM_HOLD_CAP, st.get() + cnt)); return; }
            if !token_of(bt, x, &tid, unit) { return; }
            // phantomTalent(u.def): the last talent holding `prob` (a module's upgrade follows the base talent)
            let tal = bt.units[x].def.op().talents.iter().filter(|t| t.bb.get("prob").map(|v| !v.is_null()).unwrap_or(false)).last().map(|t| Value::Object(t.bb.clone())).unwrap_or(Value::Null);
            let (p, hr) = (num(tal.get("prob"), 0.0), num(tal.get("hp_ratio"), 0.0));
            if p > 0.0 { let mut bs = BuffSpec::new("cgbird:phantomDodge"); bs.mods = Some(vec![("dodgePhys".into(), p)]); bs.tags = vec!["talent".into()]; bt.add_buff(x, bs); }
            if hr > 0.0 {
                let mut bs = BuffSpec::new("cgbird:phantomDrain"); bs.interval = 1.0; bs.tags = vec!["talent".into()];
                bs.on_tick = Some(Rc::new(move |b2: &mut Battle, t: UId, _bf: &BuffRef, _dt: f64| { let v = b2.units[t].s().max_hp * hr; b2.deal_hp_lose(t, v, None, vec!["cgbird:phantom".into()], false); }));
                bt.add_buff(x, bs);
            }
        }), 0.0, Owner::Unit(unit), false);
        let tid = token_id.clone();
        b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let t = match c.unit { Some(x) => x, None => return };
            if !token_of(bt, t, &tid, unit) || c.reason.as_deref() != Some("killed") || bt.finished { return; }
            bt.units[t].removed = false; // the piece stays (redeploy accepts it; its hooks are kept)
            let at = bt.time + crate::jsmath::max(0.0, bt.units[t].base.respawn_time);
            let st = stock.clone();
            bt.every(PHANTOM_RETRY, Rc::new(move |b2: &mut Battle, sched: &SchedRef| {
                if b2.units[t].alive || b2.units[t].removed || b2.finished { sched.borrow_mut().cancelled = true; return; }
                if b2.time + 1e-9 < at || !(st.get() > 0.0) { return; }
                if b2.redeploy(t, false, None, false) { st.set(st.get() - 1.0); sched.borrow_mut().cancelled = true; }
            }), Owner::Unit(unit), false);
        }), 0.0, Owner::Unit(unit), false);
    });
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        if let Some(g) = &grid { b.units[unit].range_grid = g.clone(); b.refresh_range(unit); }
        if picked.as_deref() == Some(S3) {
            let (mr, p) = (num(b3.get("magic_resistance"), 0.0), num(b3.get("prob"), 0.0));
            if mr > 0.0 || p > 0.0 { range_aura(b, unit, "skill:cgbird:sanctuary", mr, vec![("resMul".into(), 1.0 + mr), ("dodgeArts".into(), p)], Rc::new(move |bt: &Battle| sk_active(bt, unit))); }
        }
    });
    Kit { skill, talents: vec![shelter, phantom], install: Some(install),
        trait_: if heals > 0.0 { Some(ProfileOv { heal: Some(Some(Heal { mode: "multi".into(), count: heals, ..Default::default() })), ..Default::default() }) } else { None }, ..Default::default() }
}

// ---------------------------------------------------------------- 淬羽赫默 slent2
const LAMP: &str = "token_10029_slent2_protrb";
const TALENT_IV: f64 = 0.1;
const HOLD: f64 = TALENT_IV + 0.05;
const MAXHP_KEY: &str = "slent2:maxhp";
const GRAVE_KEY: &str = "slent2:grave";
const RHINE: [&str; 12] = ["char_128_plosis", "char_135_halo", "char_242_otter", "char_108_silent", "char_249_mlyss", "char_134_ifrit",
    "char_1047_halo2", "char_248_mgllan", "char_1031_slent2", "char_4212_nasti", "char_4048_doroth", "char_202_demkni"];
fn is_rhine(b: &Battle, a: UId) -> bool {
    let x = &b.units[a];
    x.kind == Kind::Op && { let id = x.def.op().char_id.clone().unwrap_or_else(|| x.def_id.clone()); RHINE.contains(&id.as_str()) }
}
/// shelterOf(t, ally, scale)
fn shelter_of(b: &mut Battle, t: &Value, ally: UId, scale: f64) -> f64 {
    let base = num(t.get("damage_resistance_base"), 0.0) * scale;
    if !(base > 0.0) { return 0.0; }
    let step = { let s = num(t.get("hp_ratio"), 0.01); if s == 0.0 || s.is_nan() { 0.01 } else { s } };
    let lost = crate::jsmath::min(crate::jsmath::max(0.0, 1.0 - b.units[ally].hp_ratio()), crate::jsmath::max(0.0, 1.0 - num(t.get("min_hp_ratio"), 0.3)));
    let n = (lost / step + 1e-9).floor();
    crate::jsmath::min(0.95, base * (1.0 + num(t.get("resistance_scale"), 0.0) * n))
}
/// alliesOn(battle, by, keys)
fn allies_on(b: &mut Battle, by: UId, keys: &[i32]) -> Vec<UId> {
    let list: Vec<UId> = b.ally_units.iter().copied().filter(|&a| { let x = &b.units[a]; x.alive && x.deployed && !x.hidden && x.kind != Kind::Device && keys.contains(&(x.tile_r * COLS + x.tile_c)) }).collect();
    list.into_iter().filter(|&a| ally_selectable(b, a, by)).collect()
}
/// items/battle.js holdsUndying(battle, u)
fn holds_undying(b: &mut Battle, u: UId) -> bool {
    let m = &b.units[u].mem;
    if let (Some(at), Some(until)) = (m.get("undyingAt").and_then(|x| x.as_u64()), m.get("undyingUntil").and_then(|x| x.as_f64())) { if b.time < until && at == b.units[u].deploy_seq { return true; } }
    b.units[u].s().flags.has("undying")
}
/// 夜灯's area when its record carries no grid: its tile and the 8 around (x-4)
const LAMP_X4: [(f64, f64); 9] = [(1.0, -1.0), (1.0, 0.0), (1.0, 1.0), (0.0, -1.0), (0.0, 0.0), (0.0, 1.0), (-1.0, -1.0), (-1.0, 0.0), (-1.0, 1.0)];
/// lampKit(t, owner, t1): 夜灯 — untargetable (its def), no attack, no skill to cast; while it stands, every TALENT_IV s
/// the allies of its x-4 hold her T1 庇护 × damage_resistance_scale
fn lamp_kit(b: &Battle, t: UId, owner: UId, t1: &Value) -> Kit {
    let def = b.units[t].def.op_rc();
    let tal = def.talents.iter().find(|x| x.bb.get("damage_resistance_base").map(|v| !v.is_null()).unwrap_or(false)).cloned();
    let tb = tal.as_ref().map(|x| Value::Object(x.bb.clone())).unwrap_or_else(|| t1.clone());
    let grid: Vec<(f64, f64)> = tal.as_ref().and_then(|x| x.range_grid.clone()).or_else(|| if def.range_grid.is_empty() { None } else { Some(def.range_grid.clone()) }).unwrap_or_else(|| LAMP_X4.to_vec());
    let owner_bb = b.units[owner].def.op().skill.as_ref().map(|s| Value::Object(s.bb.clone())).unwrap_or(Value::Null);
    let scale = num(def.skill.as_ref().and_then(|s| s.bb.get("damage_resistance_scale")), num(owner_bb.get("damage_resistance_scale"), 1.0));
    let install = Rc::new(move |b: &mut Battle, lamp: UId| {
        let (tb, grid) = (tb.clone(), grid.clone());
        b.every(TALENT_IV, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
            if !up(bt, lamp) { return; }
            let (r, c, dir) = (bt.units[lamp].tile_r, bt.units[lamp].tile_c, bt.units[lamp].dir);
            let keys = crate::sim::queries::absolute_range_keys(&grid, r, c, dir, 0.0);
            for a in allies_on(bt, lamp, &keys) {
                let v = shelter_of(bt, &tb, a, scale);
                hold_protect(bt, a, v, HOLD, Some(lamp));
            }
        }), Owner::Unit(lamp), true);
    });
    Kit { skill: None, install: Some(install), trait_: Some(ProfileOv { no_attack: Some(true), ..Default::default() }), ..Default::default() }
}
/// withdrawLamps(battle, unit): 俯瞰视界's end or her leaving — her 夜灯 leave the field
fn withdraw_lamps(b: &mut Battle, unit: UId) {
    if let Some(m) = b.units[unit].mem.get_mut("summonStock").and_then(|m| m.as_object_mut()) { m.insert(LAMP.into(), 0.into()); }
    for t in b.ally_units.clone() { if token_of(b, t, LAMP, unit) && b.units[t].alive { b.retreat(t, "expired", true, false); } }
}
pub fn slent2(b: &mut Battle, u: UId) -> Kit {
    const S3: &str = "skchr_slent2_3";
    let chess = b.units[u].def.op().raw.clone();
    let tb = trait_bb(&chess);
    let (t1, t2) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let hidden = module_bb(&chess);
    let b3 = bb_of(&chess, S3);
    let targets = crate::jsmath::max(1.0, num(tb.get("attack@max_target"), 1.0).floor());
    let heal_attack = ProfileOv { dmg_type: Some("heal".into()), heal: Some(Some(if targets > 1.0 { Heal { mode: "multi".into(), count: targets, ..Default::default() } } else { Heal { mode: "single".into(), ..Default::default() } })),
        heal_scale: Some(num(tb.get("heal_scale"), 0.75)), projectile: Some("none".into()), ..Default::default() };
    let (regen_ratio, regen_below) = (num(t2.get("atk_to_hp_recovery_ratio"), 0.0), num(t2.get("hp_ratio"), 0.5));
    let max_hp = num(hidden.get("max_hp"), 0.0);
    let (barrier_scale, barrier_below) = (num(hidden.get("scale"), 0.0), num(hidden.get("hp_ratio"), 0.5));
    let grave_dur = num(b3.get("grave_duration"), 0.0);
    let s3_uses = crate::jsmath::max(1.0, num(b3.get("skill_max_trigger_time"), 2.0).floor());
    let talent_scale = num(b3.get("talent_scale"), 1.0);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S3) { todo!("slent2 skill {:?}", sid); }
    let grave = Rc::new(Cell::new(false)); // mem.slent2Grave
    let s3 = SkillSpec { kind: Some("duration".into()), mods: Some(vec![("atkPct".into(), num(b3.get("atk"), 0.0))]), attack: Some(heal_attack), ally_targets: Some(false),
        on_start: Some({ let g = grave.clone(); Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| g.set(true)) }),
        on_end: Some({ let g = grave.clone(); Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| g.set(false)) }), ..Default::default() };
    let skill = select_spec(b, u, None, vec![(S3, s3)]);
    let marks: Rc<RefCell<Vec<u32>>> = Default::default(); // mem.slent2Marks (ids)
    let shelter = { let marks = marks.clone(); let t1 = t1.clone(); Rc::new(move |b: &mut Battle, unit: UId| {
        let regen_key = format!("talent:slent2:regen#{}", b.units[unit].id);
        let regen: Rc<RefCell<Vec<(UId, f64)>>> = Default::default(); // ally → next trigger time
        let prev_in: Rc<RefCell<Vec<UId>>> = Default::default();
        let barrier_key = format!("slent2:barrier#{}", b.units[unit].id);
        let give_barrier = { let marks = marks.clone(); Rc::new(move |bt: &mut Battle, a: UId, c: Option<&mut Ctx>| {
            if bt.units[a].kind != Kind::Op || marks.borrow().contains(&bt.units[a].id) { return; }
            marks.borrow_mut().push(bt.units[a].id);
            let mut cap = bt.units[unit].s().max_hp * barrier_scale * if is_rhine(bt, a) { 2.0 } else { 1.0 };
            if let Some(c) = c { let took = crate::jsmath::min(cap, c.amount); c.amount -= took; cap -= took; }
            if cap > 1e-6 { let mut bs = BuffSpec::new(&barrier_key); bs.shield = Some(cap); bs.source = Some(unit); bs.visible = true; bs.tags = vec!["talent".into()]; bt.add_buff(a, bs); }
        }) };
        { let (marks, prev_in) = (marks.clone(), prev_in.clone());
          b.on("deploy", Rc::new(move |_bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { marks.borrow_mut().clear(); prev_in.borrow_mut().clear(); } }), 0.0, Owner::Unit(unit), false); }
        { let gb = give_barrier.clone(); let t1 = t1.clone();
          b.every(TALENT_IV, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
            let stop = |bt: &mut Battle, regen: &RefCell<Vec<(UId, f64)>>, a: UId, key: &str| { regen.borrow_mut().retain(|x| x.0 != a); if bt.units[a].find_buff(key).is_some() { bt.remove_buff_key(a, key); } };
            if !up(bt, unit) {
                let ks: Vec<UId> = regen.borrow().iter().map(|x| x.0).collect();
                for a in ks { stop(bt, &regen, a, &regen_key); }
                prev_in.borrow_mut().clear();
                return;
            }
            let scale = if bt.units[unit].skill.as_ref().map(|s| s.id == S3 && s.active).unwrap_or(false) { talent_scale } else { 1.0 };
            let keys = bt.units[unit].range_keys.clone();
            let allies = allies_on(bt, unit, &keys);
            for &a in &allies {
                let v = shelter_of(bt, &t1, a, scale);
                hold_protect(bt, a, v, HOLD, Some(unit));
                let mult = if is_rhine(bt, a) { 2.0 } else { 1.0 };
                if max_hp > 0.0 { bt.apply_strongest(a, MAXHP_KEY, HOLD, max_hp * mult, Rc::new(|x: Option<f64>| Some(vec![("hpPct".into(), x.unwrap_or(0.0))])), Some(unit)); }
                if regen_ratio > 0.0 && bt.units[a].hp_ratio() < regen_below - 1e-9 {
                    let t = bt.time;
                    let next = { let mut r = regen.borrow_mut(); match r.iter().find(|x| x.0 == a) { Some(x) => x.1, None => { r.push((a, t + 1.0)); t + 1.0 } } };
                    if t + 1e-9 >= next {
                        if let Some(x) = regen.borrow_mut().iter_mut().find(|x| x.0 == a) { x.1 += 1.0; }
                        let hr = bt.units[unit].s().atk * regen_ratio * mult;
                        let mut bs = BuffSpec::new(&regen_key); bs.mods = Some(vec![("hpRegen".into(), hr)]); bs.source = Some(unit); bs.tags = vec!["talent".into()];
                        bt.add_buff(a, bs);
                    }
                } else if regen.borrow().iter().any(|x| x.0 == a) { stop(bt, &regen, a, &regen_key); }
                if barrier_scale > 0.0 && !prev_in.borrow().contains(&a) && bt.units[a].hp_ratio() < barrier_below - 1e-9 { gb(bt, a, None); }
            }
            let ks: Vec<UId> = regen.borrow().iter().map(|x| x.0).collect();
            for a in ks { if !allies.contains(&a) || !bt.units[a].alive { stop(bt, &regen, a, &regen_key); } }
            *prev_in.borrow_mut() = allies;
          }), Owner::Unit(unit), true); }
        if barrier_scale > 0.0 {
            b.on("hpDamage", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let a = match c.target { Some(a) => a, None => return };
                if !up(bt, unit) || bt.units[a].side != Side::Ally || !(c.amount > 0.0) || !bt.units[unit].range_keys.contains(&(bt.units[a].tile_r * COLS + bt.units[a].tile_c)) { return; }
                let mh = bt.units[a].s().max_hp;
                if bt.units[a].hp - c.amount < mh * barrier_below - 1e-9 { give_barrier(bt, a, Some(c)); }
            }), 100.0, Owner::Unit(unit), false);
        }
    }) };
    let lamp_t1 = t1.clone();
    let lamps = Rc::new(move |b: &mut Battle, unit: UId| {
        // her placed pieces run the drone's kit (no offOwner: a piece's dock hooks must stay)
        for t in b.ally_units.clone() {
            let x = &b.units[t];
            if x.kind != Kind::Token || x.def_id != LAMP || x.owner_unit != Some(unit) || x.alive || x.deployed { continue; }
            let k = lamp_kit(b, t, unit, &lamp_t1);
            b.setup_unit_with(t, Some(k));
        }
        b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { withdraw_lamps(bt, unit); } }), 0.0, Owner::Unit(unit), false);
    });
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        if b.units[unit].skill.as_ref().map(|s| s.id.as_str()) != Some(S3) { return; }
        b.on("spGain", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit == Some(unit) { let s = bt.units[unit].skill.as_ref().unwrap(); if !s.active && s.activations as f64 >= s3_uses { c.amount = 0.0; } }
        }), 0.0, Owner::Unit(unit), false);
        let grave = grave.clone();
        b.on("fatal", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let prevented = c.extra.get("prevented").and_then(|x| x.as_bool()) == Some(true);
            if prevented || !grave.get() || !sk_active(bt, unit) || !up(bt, unit) { return; }
            let a = match c.unit { Some(a) => a, None => return };
            if bt.units[a].side != Side::Ally || bt.units[a].kind != Kind::Op || !bt.units[unit].range_keys.contains(&(bt.units[a].tile_r * COLS + bt.units[a].tile_c)) { return; }
            if c.source == Some(a) || c.credit == Some(a) || holds_undying(bt, a) { return; }
            c.extra.insert("prevented".into(), true.into());
            grave.set(false);
            let mut bs = BuffSpec::new(GRAVE_KEY); bs.duration = Some(grave_dur); bs.flags = Some(Flags::of(&["undying"])); bs.source = Some(unit); bs.visible = true; bs.tags = vec!["skill".into()];
            bt.add_buff(a, bs);
        }), crate::sim::content::items::PRIO_REVIVE - 0.5, Owner::Unit(unit), false);
        once(b, "once:slent2:grave", |b| {
            b.on("fatal", Rc::new(|bt: &mut Battle, c: &mut Ctx| {
                let prevented = c.extra.get("prevented").and_then(|x| x.as_bool()) == Some(true);
                if let Some(x) = c.unit { if !prevented && bt.units[x].find_buff(GRAVE_KEY).is_some() { c.extra.insert("prevented".into(), true.into()); } }
            }), crate::sim::content::items::PRIO_UNDYING_HELD, Owner::None, false);
        });
    });
    Kit { skill, talents: vec![shelter, lamps], install: Some(install),
        trait_: if targets > 1.0 { Some(ProfileOv { max_targets: Some(targets), ..Default::default() }) } else { None }, ..Default::default() }
}

// ---------------------------------------------------------------- 涤火杰西卡 jesca2
const SHIELD: &str = "token_10032_jesca2_jckshd";
const JESCA_S1: &str = "skchr_jesca2_1";
const JESCA_S3: &str = "skchr_jesca2_3";
/// S3 shell (PRTS 备注 / projectile_chr_jesca2_s3_bomb): flight speed (tiles / s), collision radius, blast fallback
const BOMB_SPEED: f64 = 5.0;
const BOMB_HIT_RADIUS: f64 = 0.5;
const BOMB_BLAST_FALLBACK: f64 = 1.7;
/// aura refresh period / buff life; how often a waiting shield tries to come back
const JESCA_AURA: f64 = 0.2;
const JESCA_AURA_DUR: f64 = 0.25;
const SHIELD_RETRY: f64 = 0.1;
const DEF_KEY: &str = "talent:jesca2:def";
const SHIELD_SKILL_KEY: &str = "skill:jesca2:shield";
const SHIELD_ABNORMAL_KEY: &str = "jesca2:shield:abnormal";
const TAG_BOMB: &str = "jesca2:bomb";
/// a shell in flight (fireBomb): position, end point, the launch's ATK, scale, blast radius, stun
#[derive(Clone)]
struct Shell { x: f64, y: f64, tx: f64, ty: f64, atk: f64, scale: f64, radius: f64, stun: f64 }
/// owner.mem of 涤火杰西卡: jescaBomb, jescaOldDir, jescaShells, jescaDodged
#[derive(Default)]
struct JescaMem { bomb: Cell<bool>, old_dir: Cell<Option<crate::game::Dir>>, shells: RefCell<Vec<Shell>>, dodged: RefCell<Option<Vec<UId>>> }

fn shields_of(b: &Battle, unit: UId) -> Vec<UId> { b.ally_units.iter().copied().filter(|&t| token_of(b, t, SHIELD, unit)).collect() }
/// besideOf(unit, t): `t` on one of the four tiles next to `unit`
fn beside_of(b: &Battle, unit: UId, t: UId) -> bool { (b.units[t].tile_r - b.units[unit].tile_r).abs() + (b.units[t].tile_c - b.units[unit].tile_c).abs() == 1 }
/// markOf(battle, unit): the shield of hers standing next to her
fn mark_of(b: &Battle, unit: UId) -> Option<UId> { shields_of(b, unit).into_iter().find(|&t| up(b, t) && beside_of(b, unit, t)) }
/// battle.unitAt(r, c): the raw occupancy index (no bounds of its own)
fn unit_at_raw(b: &Battle, r: i32, c: i32) -> Option<UId> {
    let k = r * COLS + c;
    if k < 0 || k as usize >= b.occ.len() { return None; }
    b.occ[k as usize].filter(|&x| b.units[x].alive)
}
/// dir.js dirFromDelta(dRow, dCol, fallback)
fn dir_from_delta(r: i32, c: i32, fallback: crate::game::Dir) -> crate::game::Dir {
    use crate::game::Dir;
    if r == 0 && c == 0 { return fallback; }
    if c.abs() >= r.abs() { return if c > 0 { Dir::Right } else { Dir::Left }; }
    if r > 0 { Dir::Up } else { Dir::Down }
}
/// turnTo(battle, unit, dir): face `dir` (the range turns with her)
fn turn_to(b: &mut Battle, unit: UId, dir: crate::game::Dir) {
    if b.units[unit].dir == dir { return; }
    b.units[unit].dir = dir;
    if b.units[unit].alive && b.units[unit].deployed { b.refresh_range(unit); }
}
/// farthestAhead(unit.liveRangeGrid): the farthest local column straight ahead (local row 0) of her current range — the
/// grid behind rangeKeys (the running skill's or her own) grown by the extend of its last refresh (targeting extendedGrid)
fn farthest_ahead(b: &Battle, u: UId) -> f64 {
    let x = &b.units[u];
    let tg = x.skill.as_ref().filter(|s| s.active).and_then(|s| s.spec.as_ref().and_then(|sp| sp.targeting.clone()));
    let own = tg.as_ref().map(|t| t.show_own_range).unwrap_or(false);
    let re = x.range_extend_seen.map(|r| r.0).unwrap_or(0.0);
    let own_grid = if x.range_grid.is_empty() { vec![(0.0, 0.0)] } else { x.range_grid.clone() };
    let (grid, ext) = if own { (own_grid, re) } else {
        (tg.as_ref().and_then(|t| t.range_grid.clone()).unwrap_or(own_grid),
         (if tg.as_ref().map(|t| t.no_range_extend).unwrap_or(false) { 0.0 } else { re }) + tg.as_ref().map(|t| t.range_extend).unwrap_or(0.0))
    };
    let row0 = grid.iter().filter(|p| p.0 == 0.0).map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    let mut n = 0.0;
    for p in &grid { if p.0 == 0.0 && p.1 > n { n = p.1; } }
    if ext > 0.0 && ext.is_finite() && row0.is_finite() {
        let k_max = crate::jsmath::min(ext, COLS as f64).floor();
        if k_max >= 1.0 && row0 + k_max > n { n = row0 + k_max; }
    }
    n
}
/// shieldKit(owner, { s1Ext }): 机动盾牌 — lifetime (its talent's duration), 禁疗 + taunt, her turn, its redeploy
fn shield_kit(owner: UId, s1_ext: f64, jm: Rc<JescaMem>) -> Kit {
    let install = Rc::new(move |b: &mut Battle, t: UId| {
        let tal = b.units[t].def.op().talents.iter().find(|x| x.bb.get("duration").map(|v| !v.is_null()).unwrap_or(false)).map(|x| Value::Object(x.bb.clone())).unwrap_or(Value::Null);
        let life = num(tal.get("duration"), 50.0);
        let taunt = num(tal.get("taunt_level"), 1.0);
        let mut bs = BuffSpec::new(SHIELD_ABNORMAL_KEY); bs.flags = Some(Flags::of(&["noHeal"])); bs.mods = Some(vec![("taunt".into(), taunt)]); bs.persist = true; bs.allow_dead = true;
        b.add_buff(t, bs);
        let life_end = Rc::new(Cell::new(0.0f64)); // t.mem.lifeEnd
        let s1_done = Rc::new(Cell::new(false));   // t.mem.s1Done
        { let (le, sd, jm) = (life_end.clone(), s1_done.clone(), jm.clone());
          b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(t) { return; }
            le.set(bt.time + life);
            sd.set(false);
            bt.units[t].mem.insert("respawnCut".into(), 0.into());
            // she turns to face it; it faces away from her
            if up(bt, owner) && beside_of(bt, owner, t) {
                let dir = dir_from_delta(bt.units[t].tile_r - bt.units[owner].tile_r, bt.units[t].tile_c - bt.units[owner].tile_c, bt.units[owner].dir);
                if jm.old_dir.get().is_none() { jm.old_dir.set(Some(bt.units[owner].dir)); }
                bt.units[t].dir = dir;
                turn_to(bt, owner, dir);
                // S3: a shield taking the field during the skill fires a shell (at most one pending)
                if sk_on(bt, owner, JESCA_S3) { jm.bomb.set(true); }
            }
          }), 0.0, Owner::Unit(t), false); }
        { let (le, sd) = (life_end.clone(), s1_done.clone());
          b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
            if !up(bt, t) { return; }
            // S1's aura gives a shield on her x-5 +s1Ext s of life, once per deployment
            if !sd.get() && s1_ext > 0.0 && sk_on(bt, owner, JESCA_S1) && up(bt, owner) && beside_of(bt, owner, t) { sd.set(true); le.set(le.get() + s1_ext); }
            if bt.time + 1e-9 >= le.get() { bt.retreat(t, "expired", true, false); }
          }), 0.0, Owner::Unit(t), false); }
        let retry: Rc<RefCell<Option<SchedRef>>> = Rc::new(RefCell::new(None)); // t.mem.retry
        let jm = jm.clone();
        b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(t) || bt.finished { return; }
            // dir_ctrl[reset]: she turns back to the direction she had when it came
            if let Some(d) = jm.old_dir.get() { turn_to(bt, owner, d); jm.old_dir.set(None); }
            // the piece stays: back on its tile once ready, while she stands
            bt.units[t].removed = false;
            let cut = num(bt.units[t].mem.get("respawnCut"), 0.0);
            let at = bt.time + crate::jsmath::max(0.0, bt.units[t].base.respawn_time - cut);
            bt.units[t].mem.insert("readyAt".into(), at.into());
            bt.units[t].mem.insert("respawnCut".into(), 0.into());
            if retry.borrow().is_some() { return; }
            let r2 = retry.clone();
            let h = bt.every(SHIELD_RETRY, Rc::new(move |b2: &mut Battle, sched: &SchedRef| {
                let stop = |s: &SchedRef| { s.borrow_mut().cancelled = true; *r2.borrow_mut() = None; };
                if b2.units[t].alive || b2.units[t].removed || b2.finished { stop(sched); return; }
                let ready = b2.units[t].mem.get("readyAt").and_then(|x| x.as_f64()).unwrap_or(f64::NAN);
                if !up(b2, owner) || b2.time + 1e-9 < ready { return; }
                if b2.redeploy(t, false, None, false) { stop(sched); }
            }), Owner::Unit(t), false);
            *retry.borrow_mut() = Some(h);
        }), -10.0, Owner::Unit(t), false);
    });
    Kit { skill: None, install: Some(install), trait_: Some(ProfileOv { no_attack: Some(true), ..Default::default() }), ..Default::default() }
}
/// fireBomb(battle, unit, b3): a shell from her tile straight ahead to the farthest tile of her current range
fn fire_bomb(b: &mut Battle, unit: UId, b3: &Value, jm: &JescaMem) {
    let (fr, fc) = b.units[unit].dir.vec();
    let k = farthest_ahead(b, unit);
    let atk = b.units[unit].s().atk;
    let (tr, tc) = (b.units[unit].tile_r as f64, b.units[unit].tile_c as f64);
    let s = Shell { x: b.units[unit].x, y: b.units[unit].y, tx: tc + fc as f64 * k, ty: tr + fr as f64 * k, atk,
        scale: num(b3.get("attack@extrabomb.atk_scale"), 2.5), radius: num(b3.get("attack@extrabomb.projectile_range"), BOMB_BLAST_FALLBACK), stun: num(b3.get("attack@extrabomb.stun"), 5.0) };
    jm.shells.borrow_mut().push(s);
    let iv = b.units[unit].s().interval;
    b.units[unit].atk_cd = iv; // the shell is her attack: the timer restarts
}
/// flyShells(battle, unit, dt): move the shells; one touching an enemy or reaching its end point explodes
fn fly_shells(b: &mut Battle, unit: UId, dt: f64, jm: &JescaMem) {
    let list = std::mem::take(&mut *jm.shells.borrow_mut());
    if list.is_empty() { return; }
    let mut keep = vec![];
    for mut s in list {
        let (dx, dy) = (s.tx - s.x, s.ty - s.y);
        let d = crate::detmath::hypot(dx, dy);
        let step = BOMB_SPEED * dt;
        let mut hit = !b.foes_in_radius(s.x, s.y, BOMB_HIT_RADIUS, false).is_empty();
        if !hit {
            if d <= step { s.x = s.tx; s.y = s.ty; hit = true; } else { s.x += (dx / d) * step; s.y += (dy / d) * step; }
            if !hit && !b.foes_in_radius(s.x, s.y, BOMB_HIT_RADIUS, false).is_empty() { hit = true; }
        }
        if hit { explode(b, unit, &s, jm); } else { keep.push(s); }
    }
    *jm.shells.borrow_mut() = keep;
}
fn explode(b: &mut Battle, unit: UId, s: &Shell, jm: &JescaMem) {
    *jm.dodged.borrow_mut() = Some(vec![]);
    for e in b.foes_in_radius(s.x, s.y, s.radius, false) {
        if !b.units[e].alive { continue; }
        b.deal_damage(Some(unit), e, crate::sim::attack::DmgOpts { amount: s.atk * s.scale, typ: "phys".into(), is_skill: true, tags: vec!["skill".into(), TAG_BOMB.into()], ..Default::default() });
        let dodged = jm.dodged.borrow().as_ref().map(|d| d.contains(&e)).unwrap_or(false);
        if b.units[e].alive && !dodged { b.apply_status(e, "stun", StatusOpts { duration: Some(s.stun), source: Some(unit), ..Default::default() }); }
    }
    *jm.dodged.borrow_mut() = None;
}
pub fn jesca2(b: &mut Battle, u: UId) -> Kit {
    const S3: &str = JESCA_S3;
    let chess = b.units[u].def.op().raw.clone();
    let (t0, t1) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let tb = trait_bb(&chess);
    let (b1, b3) = (bb_of(&chess, JESCA_S1), bb_of(&chess, S3));
    let module = chess.get("module").filter(|m| crate::jsv::truthy(m.get("active"))).and_then(|m| m.get("id")).and_then(|x| x.as_str()).map(|s| s.to_string());
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S3) { todo!("jesca2 skill {:?}", sid); }
    let jm: Rc<JescaMem> = Rc::new(JescaMem::default());
    let s3 = SkillSpec { kind: Some("ammo".into()), ammo: num(b3.get("attack@trigger_time"), 20.0),
        targeting: Some(Targeting { range_extend: num(b3.get("ability_range_forward_extend"), 1.0), ..Default::default() }),
        mods: Some(vec![("atkPct".into(), num(b3.get("atk"), 0.0)), ("defPct".into(), num(b3.get("jesca2_s_3[def].def"), 0.0)), ("batPct".into(), bat_mod(b3.get("base_attack_time"), &chess, ""))]),
        on_start: Some({ let jm = jm.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| { jm.bomb.set(mark_of(bt, c.unit).is_some()); }) }),
        on_end: Some({ let jm = jm.clone(); Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| jm.bomb.set(false)) }), ..Default::default() };
    let skill = select_spec(b, u, None, vec![(S3, s3)]);
    let s1_ext = num(b1.get("duration"), 0.0);
    let jm_f = jm.clone();
    let flexible = Rc::new(move |b: &mut Battle, unit: UId| { // 灵活应变: her shield pieces run the shield's kit
        for t in b.ally_units.clone() {
            let x = &b.units[t];
            if x.kind != Kind::Token || x.def_id != SHIELD || x.owner_unit != Some(unit) || x.alive || x.deployed { continue; }
            if b.units[t].kit.is_some() { b.off_owner(&Owner::Unit(t)); } // a piece set up before her: drop its generic kit's hooks
            b.setup_unit_with(t, Some(shield_kit(unit, s1_ext, jm_f.clone())));
        }
        // die_to_kill_token: her shields fall when she leaves; charge_token[born]: her (re)deployment readies a waiting one
        b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) { return; }
            for t in shields_of(bt, unit) { if bt.units[t].alive { bt.kill(t, None); } }
        }), 0.0, Owner::Unit(unit), false);
        b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) { return; }
            for t in shields_of(bt, unit) { if !bt.units[t].alive && !bt.units[t].removed { let now = bt.time; bt.units[t].mem.insert("readyAt".into(), now.into()); } }
        }), 0.0, Owner::Unit(unit), false);
        // she and the unit on the tile behind her DEF +def while her shield stands next to her
        let d = num(t0.get("def"), 0.0);
        if !(d > 0.0) { return; }
        let aura: Rc<dyn Fn(&mut Battle)> = Rc::new(move |bt: &mut Battle| {
            if !up(bt, unit) || mark_of(bt, unit).is_none() { return; }
            let (br, bc) = { let x = &bt.units[unit]; let (a, c) = crate::game::rotate_offset(0, -1, x.dir); (x.tile_r + a, x.tile_c + c) };
            let behind = unit_at_raw(bt, br, bc);
            for a in [Some(unit), behind] {
                let a = match a { Some(a) => a, None => continue };
                if bt.units[a].side != Side::Ally || bt.units[a].kind == Kind::Device || !bt.units[a].alive { continue; }
                if let Some(cur) = bt.units[a].find_buff(DEF_KEY) {
                    let c = cur.borrow();
                    if c.source != Some(unit) && c.data.get("v").and_then(|x| x.as_f64()).unwrap_or(0.0) > d && c.time_left > 0.05 { continue; }
                }
                let mut bs = BuffSpec::new(DEF_KEY); bs.duration = Some(JESCA_AURA_DUR); bs.mods = Some(vec![("defPct".into(), d)]); bs.source = Some(unit);
                bs.data.insert("v".into(), d.into()); bs.tags = vec!["talent".into(), "aura".into()];
                bt.add_buff(a, bs);
            }
        });
        let a1 = aura.clone();
        b.every(JESCA_AURA, Rc::new(move |bt: &mut Battle, _s: &SchedRef| a1(bt)), Owner::Unit(unit), true);
        b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.unit.map(|x| token_of(bt, x, SHIELD, unit)).unwrap_or(false) { aura(bt); } }), 0.0, Owner::Unit(unit), false);
    });
    let charge = Rc::new(move |b: &mut Battle, unit: UId| { // 蓄能释放: the shield hurt ⇒ prob: +sp SP to her (SPT-Y stage 3: its next redeploy −cut)
        let (prob, sp) = (num(t1.get("prob"), 0.0), num(t1.get("sp"), 0.0));
        let (cut, cut_max) = (num(t1.get("respawn_time"), 0.0), num(t1.get("respawn_time_max"), 0.0));
        if !(prob > 0.0) { return; }
        b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let t = match c.target { Some(t) => t, None => return };
            if !token_of(bt, t, SHIELD, unit) || !up(bt, unit) || !beside_of(bt, unit, t) { return; }
            match &c.info { None => return, Some(d) => if d.borrow().tags.iter().any(|x| x == "hpLoss") { return; } }
            if c.extra.get("type").and_then(|x| x.as_str()) == Some("element") { return; }
            if !bt.rng.chance(prob) { return; }
            super::super::give_sp(bt, unit, sp, "talent");
            if cut > 0.0 && cut_max > 0.0 { let v = crate::jsmath::min(cut_max, num(bt.units[t].mem.get("respawnCut"), 0.0) + cut.abs()); bt.units[t].mem.insert("respawnCut".into(), v.into()); }
        }), 0.0, Owner::Unit(unit), false);
    });
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        if module.as_deref() == Some("uniequip_002_jesca2") {
            // tier1.js installReveal(battle, unit, 0.2)
            b.every(0.2, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
                if !up(bt, unit) { return; }
                let keys = bt.units[unit].range_keys.clone();
                let mut __li = 0usize; while __li < bt.enemies.len() { let e = bt.enemies[__li]; __li += 1;
                    if !bt.units[e].alive || bt.units[e].hidden || !bt.units[e].s().flags.has("stealth") || !body_in_range(bt, e, &keys) { continue; }
                    bt.apply_status(e, "reveal", StatusOpts { duration: Some(0.2 + 0.1), source: Some(unit), ..Default::default() });
                }
            }), Owner::Unit(unit), false);
        }
        let ext = num(tb.get("ability_range_forward_extend"), 0.0);
        if ext > 0.0 { let mut bs = BuffSpec::new("module:jesca2:range"); bs.mods = Some(vec![("rangeExtend".into(), ext)]); bs.persist = true; bs.allow_dead = true; b.add_buff(unit, bs); }
        // S1 / S3: her shields on x-5 DEF +def while the skill runs; S3's shell; the shells in flight
        let (jm, b1, b3) = (jm.clone(), b1.clone(), b3.clone());
        let jm2 = jm.clone();
        b.on("tick", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let shield_def = (if sk_on(bt, unit, JESCA_S1) { num(b1.get("def"), 0.0) } else { 0.0 }) + (if sk_on(bt, unit, S3) { num(b3.get("jesca2_s_3_token[def].def"), 0.0) } else { 0.0 });
            for t in shields_of(bt, unit) {
                if !bt.units[t].alive { continue; }
                let want = if up(bt, unit) && beside_of(bt, unit, t) { shield_def } else { 0.0 };
                let has = bt.units[t].find_buff(SHIELD_SKILL_KEY);
                let same = has.as_ref().and_then(|h| h.borrow().mods.as_ref().and_then(|m| m.iter().find(|x| x.0 == "defPct").map(|x| x.1))) == Some(want);
                if want > 0.0 && (has.is_none() || !same) {
                    let mut bs = BuffSpec::new(SHIELD_SKILL_KEY); bs.mods = Some(vec![("defPct".into(), want)]); bs.source = Some(unit); bs.tags = vec!["skill".into()];
                    bt.add_buff(t, bs);
                } else if !(want > 0.0) && has.is_some() { bt.remove_buff_key(t, SHIELD_SKILL_KEY); }
            }
            if jm.bomb.get() && sk_on(bt, unit, S3) && bt.units[unit].can_act() && !bt.units[unit].s().flags.has("disarm") {
                jm.bomb.set(false);
                fire_bomb(bt, unit, &b3, &jm);
            }
            let dt = c.dt;
            fly_shells(bt, unit, dt, &jm);
        }), 0.0, Owner::Unit(unit), false);
        // a shell's explosion that is dodged carries no stun
        b.on("dodge", Rc::new(move |_bt: &mut Battle, c: &mut Ctx| {
            if c.source != Some(unit) { return; }
            let tagged = c.info.as_ref().map(|d| d.borrow().tags.iter().any(|x| x == TAG_BOMB)).unwrap_or(false);
            if !tagged { return; }
            if let (Some(t), Some(list)) = (c.target, jm2.dodged.borrow_mut().as_mut()) { if !list.contains(&t) { list.push(t); } }
        }), 0.0, Owner::Unit(unit), false);
    });
    Kit { skill, talents: vec![flexible, charge], install: Some(install), ..Default::default() }
}
