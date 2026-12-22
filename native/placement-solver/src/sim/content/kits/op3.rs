//! 自选 operator kits (ops/op-*.js): 曼特拉 mantra S3 (无言为真: 麻痹 cap 2, the overflow bounces as 神经 元素伤害), talents
//! 噤声限域 / 全局洞悉, module PRI-X. S1 / S2 are todo.
use super::{num, rec_bb, selected_skill_id, skill_rec, talent_bb, trait_bb, up};
use crate::sim::attack::DmgOpts;
use crate::sim::content::Kit;
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::queries::TargetRule;
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const S3: &str = "skchr_mantra_3";
const JUMP_RADIUS: f64 = 2.0;
const JUMP_SPEED: f64 = 3.2;
const S3_CAP: f64 = 2.0;
const PALSY_MAX: f64 = 3.0;
const GRANT_DELAY: f64 = 0.1;
const MARK_IV: f64 = 0.5;
const MARK: &str = "mantra:hush:";
const SPAWN_DELAY: f64 = 0.1;

#[derive(Clone, Copy)]
struct Rec { over: f64, next: f64 }
struct S3St { grants: f64, map: Vec<(UId, Rec)> }
type St = Rc<RefCell<Option<S3St>>>;
#[derive(Clone, Copy)]
struct P3 { atk_scale: f64, max_target: f64, chain_times: f64, iv: f64, per_active: f64, max_trigger: f64 }

/// the S3 states of every 曼特拉 in this battle (unit.mem.mantraS3), for givePalsy's owner search
fn registry(b: &mut Battle) -> Rc<RefCell<Vec<(UId, St)>>> {
    if let Some(r) = b.ext.get("mantra:s3").and_then(|x| x.clone().downcast::<RefCell<Vec<(UId, St)>>>().ok()) { return r; }
    let r: Rc<RefCell<Vec<(UId, St)>>> = Default::default();
    b.ext.insert("mantra:s3", r.clone());
    r
}
fn s3_on(b: &Battle, u: UId, st: &St) -> bool { b.units[u].skill.as_ref().map(|s| s.active && s.id == S3).unwrap_or(false) && st.borrow().is_some() }
fn palsy_immune(b: &Battle, e: UId) -> bool { b.units[e].def.immune_has("palsy") }
fn palsy_of(b: &Battle, e: UId) -> f64 {
    if palsy_immune(b, e) { b.units[e].mem.get("mantraPalsy").and_then(|x| x.as_f64()).unwrap_or(0.0) } else { b.units[e].find_buff("palsy").map(|x| x.borrow().stacks).unwrap_or(0.0) }
}
fn set_palsy(b: &mut Battle, e: UId, n: f64) {
    if palsy_immune(b, e) { b.units[e].mem.insert("mantraPalsy".into(), json!(n)); return; }
    let bf = match b.units[e].find_buff("palsy") { Some(x) => x, None => return };
    if n <= 0.0 { b.remove_buff(e, &bf); } else { bf.borrow_mut().stacks = n; b.units[e].mark_dirty(); }
}
/// nearestFoe(battle, unit, x, y, r, skip)
fn nearest_foe(b: &mut Battle, unit: UId, x: f64, y: f64, r: f64, skip: &[UId]) -> Option<UId> {
    let mut best: Option<UId> = None; let mut bd = f64::INFINITY;
    for e in b.enemies_in_radius(x, y, r, false) {
        if skip.contains(&e) || !b.can_target_enemy(Some(unit), e, Some(TargetRule { can_hit_fly: true, ..Default::default() })) { continue; }
        let d = crate::detmath::hypot(b.units[e].x - x, b.units[e].y - y);
        if d < bd - 1e-9 || ((d - bd).abs() <= 1e-9 && best.map(|bb| b.units[e].spawn_seq < b.units[bb].spawn_seq).unwrap_or(false)) { bd = d; best = Some(e); }
    }
    best
}
/// bounce(battle, unit, holder): one 溢出麻痹 → an 元素伤害 on the holder, then jumps to the nearest other enemies
fn bounce(b: &mut Battle, unit: UId, holder: UId, p: P3) {
    let amount = b.units[unit].s().atk * p.atk_scale;
    if !(amount > 0.0) { return; }
    let hit: Rc<RefCell<Vec<UId>>> = Rc::new(RefCell::new(vec![holder]));
    let left = Rc::new(Cell::new(crate::jsmath::max(1.0, p.max_target.floor())));
    if b.units[holder].alive && b.has_hp(holder) { elem_hit(b, unit, holder, amount); left.set(left.get() - 1.0); }
    jump(b, unit, holder, crate::jsmath::max(0.0, p.chain_times.floor()), amount, hit, left);
}
fn elem_hit(b: &mut Battle, unit: UId, t: UId, amount: f64) {
    b.deal_damage(Some(unit), t, DmgOpts { amount, typ: "elemental".into(), element: Some("neural".into()), can_dodge: Some(false), is_skill: true, tags: vec!["skill".into(), "mantraOverflow".into()], ..Default::default() });
}
fn jump(b: &mut Battle, unit: UId, from: UId, jumps: f64, amount: f64, hit: Rc<RefCell<Vec<UId>>>, left: Rc<Cell<f64>>) {
    if jumps <= 0.0 || left.get() <= 0.0 { return; }
    let (fx, fy) = (b.units[from].x, b.units[from].y);
    let skip = hit.borrow().clone();
    let next = match nearest_foe(b, unit, fx, fy, JUMP_RADIUS, &skip) { Some(n) => n, None => return };
    hit.borrow_mut().push(next);
    left.set(left.get() - 1.0);
    b.add_projectile(crate::sim::projectiles::ProjSpec { from: unit, from_xy: Some((fx, fy)), target: next, speed: JUMP_SPEED, visual: "bolt", source: Some(unit), hit_dead: false,
        on_hit: Rc::new(move |b2: &mut Battle, tg: Option<UId>, _x: f64, _y: f64| {
            if let Some(t) = tg {
                if b2.units[t].alive { elem_hit(b2, unit, t, amount); }
                jump(b2, unit, t, jumps - 1.0, amount, hit.clone(), left.clone());
            }
        }) });
}
/// overflow(battle, unit, st, e, rec, n): one of n 溢出麻痹 bounces at once, the next one interval later
fn overflow(b: &mut Battle, unit: UId, st: &St, e: UId, n: f64, p: P3) {
    if !(n > 0.0) { return; }
    let t = b.time;
    { let mut g = st.borrow_mut(); let s = match g.as_mut() { Some(s) => s, None => return }; let rec = match s.map.iter_mut().find(|x| x.0 == e) { Some(r) => &mut r.1, None => return };
      rec.over += n; rec.over -= 1.0; rec.next = t + p.iv; }
    bounce(b, unit, e, p);
}
/// flush(battle, unit, e, rec): every 溢出麻痹 left bounces at once
fn flush(b: &mut Battle, unit: UId, e: UId, mut rec: Rec, p: P3) {
    let mut guard = 0;
    while rec.over > 0.0 && guard < 64 { guard += 1; rec.over -= 1.0; bounce(b, unit, e, p); }
}
/// givePalsy(battle, unit, e, n): 真言's own 麻痹 (a 麻痹免疫 enemy keeps them in mem.mantraPalsy)
fn give_palsy(b: &mut Battle, unit: UId, e: UId, n: f64, p: P3) {
    if !b.units[e].alive || !(n > 0.0) { return; }
    if !palsy_immune(b, e) { b.apply_status(e, "palsy", StatusOpts { value: Some(n), source: Some(unit), ..Default::default() }); return; }
    let reg = registry(b);
    let order = b.ally_units.clone();
    let owner = order.into_iter().find_map(|a| reg.borrow().iter().find(|x| x.0 == a).map(|x| x.1.clone()).filter(|st| s3_on(b, a, st) && st.borrow().as_ref().map(|s| s.map.iter().any(|r| r.0 == e)).unwrap_or(false)).map(|st| (a, st)));
    let cap = if owner.is_some() { S3_CAP } else { PALSY_MAX };
    let cur = palsy_of(b, e);
    let add = crate::jsmath::min(n, crate::jsmath::max(0.0, cap - cur));
    b.units[e].mem.insert("mantraPalsy".into(), json!(cur + add));
    if let Some((a, st)) = owner { if n > add { overflow(b, a, &st, e, n - add, p); } }
}
/// grant(battle, unit): 【麻痹付与】 per_active 麻痹 to every enemy on her range (by its tile)
fn grant(b: &mut Battle, unit: UId, st: &St, p: P3) {
    if !s3_on(b, unit, st) || st.borrow().as_ref().map(|s| s.grants <= 0.0).unwrap_or(true) { return; }
    let keys = b.units[unit].range_keys.clone();
    let foes: Vec<UId> = b.enemies.iter().copied().filter(|&e| { let x = &b.units[e]; x.alive && !x.hidden && keys.contains(&(crate::jsmath::round(x.y) as i32 * COLS + crate::jsmath::round(x.x) as i32)) }).collect();
    if foes.is_empty() { return; }
    if let Some(s) = st.borrow_mut().as_mut() { s.grants -= 1.0; }
    for e in foes { give_palsy(b, unit, e, crate::jsmath::max(1.0, p.per_active.floor()), p); }
}

pub fn mantra(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S3) { todo!("mantra skill {:?}", sid); }
    let (t0, tb) = (talent_bb(&chess, 0), trait_bb(&chess));
    let s3 = skill_rec(&chess, S3);
    let b3 = rec_bb(s3.as_ref());
    let p = P3 { atk_scale: num(b3.get("atk_scale"), 0.0), max_target: num(b3.get("max_target"), 2.0), chain_times: num(b3.get("chain_times"), 1.0),
        iv: num(b3.get("interval_projectile_trigger"), 1.5), per_active: num(b3.get("per_active"), 1.0), max_trigger: num(b3.get("max_trigger_cnt"), 0.0) };
    let st: St = Default::default();
    let grid = s3.as_ref().and_then(|r| r.get("rangeGrid")).and_then(|g| g.as_array()).map(|a| a.iter().map(|x| (x[0].as_f64().unwrap_or(0.0), x[1].as_f64().unwrap_or(0.0))).collect());
    let sk = SkillSpec {
        kind: Some("duration".into()), mods: Some(vec![("atkPct".into(), num(b3.get("atk"), 0.0))]),
        targeting: Some(Targeting { range_grid: grid, max_targets: Some(num(b3.get("attack@max_target"), 1.0)), ..Default::default() }),
        on_start: Some({ let st = st.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let n = bt.units[unit].skill.as_ref().map(|s| s.activations).unwrap_or(0);
            *st.borrow_mut() = Some(S3St { grants: crate::jsmath::max(0.0, p.max_trigger.floor()), map: vec![] });
            let st2 = st.clone();
            bt.after(GRANT_DELAY, Rc::new(move |b2: &mut Battle, _h: &SchedRef| {
                if b2.units[unit].skill.as_ref().map(|s| s.activations) == Some(n) { grant(b2, unit, &st2, p); }
            }), Owner::None, false);
        }) }),
        on_tick: Some({ let st = st.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            if st.borrow().is_none() { return; }
            let keys = bt.units[unit].range_keys.clone();
            let mut seen: Vec<UId> = vec![];
            let mut __li = 0usize; while __li < bt.enemies.len() { let e = bt.enemies[__li]; __li += 1;
                if !bt.units[e].alive || bt.units[e].hidden || !super::body_in_range(bt, e, &keys) { continue; }
                seen.push(e);
                if bt.units[e].s().flags.has("stealth") { bt.apply_status(e, "reveal", StatusOpts { duration: Some(2.0 * c.dt + 0.05), source: Some(unit), ..Default::default() }); }
                let rec = match st.borrow().as_ref() { Some(s) => s.map.iter().find(|x| x.0 == e).map(|x| x.1), None => return };
                match rec {
                    None => {
                        if let Some(s) = st.borrow_mut().as_mut() { s.map.push((e, Rec { over: 0.0, next: f64::INFINITY })); }
                        let cur = palsy_of(bt, e);
                        if cur > S3_CAP { set_palsy(bt, e, S3_CAP); overflow(bt, unit, &st, e, cur - S3_CAP, p); }
                    }
                    Some(r) if r.over > 0.0 && bt.time >= r.next - 1e-9 => {
                        let t = bt.time;
                        if let Some(s) = st.borrow_mut().as_mut() { if let Some(x) = s.map.iter_mut().find(|x| x.0 == e) { x.1.over -= 1.0; x.1.next = t + p.iv; } }
                        bounce(bt, unit, e, p);
                    }
                    _ => {}
                }
            }
            let gone: Vec<(UId, Rec)> = match st.borrow().as_ref() { Some(s) => s.map.iter().filter(|x| !seen.contains(&x.0)).copied().collect(), None => vec![] };
            for (e, rec) in gone {
                if let Some(s) = st.borrow_mut().as_mut() { s.map.retain(|x| x.0 != e); }
                flush(bt, unit, e, rec, p);
            }
        }) }),
        on_end: Some({ let st = st.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let s = st.borrow_mut().take();
            if let Some(s) = s { for (e, rec) in s.map { flush(bt, c.unit, e, rec, p); } }
        }) }),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, None, vec![(S3, sk)]);
    let (scale, prob) = (num(t0.get("atk_scale"), 0.0), num(t0.get("prob"), 0.0));
    let burst = num(tb.get("damage_scale"), 0.0);
    let (st1, st2, st3, st4) = (st.clone(), st.clone(), st.clone(), st.clone());
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 噤声限域
                if !(scale > 0.0) && !(prob > 0.0) { return; }
                let st = st1.clone();
                bt.every(MARK_IV, Rc::new(move |b2: &mut Battle, _h: &SchedRef| {
                    if !up(b2, unit) { return; }
                    let all = s3_on(b2, unit, &st);
                    let mut __li = 0usize; while __li < b2.enemies.len() { let e = b2.enemies[__li]; __li += 1;
                        { let x = &b2.units[e]; if !x.alive || x.hidden || !x.deployed { continue; } }
                        let f = b2.units[e].s().flags;
                        if f.has("untargetable") { continue; }
                        if !all && (f.has("sleep") || (f.has("stealth") && b2.enemy_stealthed(e))) { continue; }
                        let key = format!("{}{}", MARK, b2.units[unit].id);
                        let mut bs = BuffSpec::new(&key); bs.duration = Some(MARK_IV + 0.1); bs.source = Some(unit);
                        bs.data.insert("scale".into(), json!(scale)); bs.data.insert("prob".into(), json!(prob));
                        b2.add_buff(e, bs);
                    }
                }), Owner::Unit(unit), true);
                if !bt.mem.contains_key("once:mantra:palsyTrigger") {
                    bt.mem.insert("once:mantra:palsyTrigger".into(), json!(true));
                    bt.on("palsyTrigger", Rc::new(|b2: &mut Battle, c: &mut Ctx| {
                        let e = match c.enemy { Some(e) => e, None => return };
                        let mut p = 0.0;
                        for m in b2.units[e].buffs.clone() {
                            let (src, sc, pr) = { let m = m.borrow(); if !m.key.starts_with(MARK) || m.data.is_empty() { continue; } (m.source, m.data.get("scale").and_then(|x| x.as_f64()).unwrap_or(0.0), m.data.get("prob").and_then(|x| x.as_f64()).unwrap_or(0.0)) };
                            let src = match src { Some(s) if up(b2, s) => s, _ => continue };
                            if sc > 0.0 && b2.has_hp(e) {
                                let atk = b2.units[src].s().atk;
                                b2.deal_damage(Some(src), e, DmgOpts { amount: atk * sc, typ: "elemental".into(), element: Some("neural".into()), can_dodge: Some(false), tags: vec!["talent".into(), "dot".into(), "mantraHush".into()], ..Default::default() });
                            }
                            p = crate::jsmath::max(p, pr);
                            if !b2.units[e].alive { return; }
                        }
                        if p > 0.0 && b2.rng.chance(p) { c.keep = true; }
                    }), 0.0, Owner::None, false);
                }
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 全局洞悉
                bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.unit != Some(unit) { return; }
                    let (ur, uc) = (b2.units[unit].tile_r, b2.units[unit].tile_c);
                    let mut best: Vec<(i32, i32)> = vec![]; let mut bd = i32::MAX;
                    for (r, cc) in b2.grid.special_tiles("start") {
                        let d = (r - ur).abs() + (cc - uc).abs();
                        if d < bd { bd = d; best = vec![(r, cc)]; } else if d == bd { best.push((r, cc)); }
                    }
                    let g = if best.len() > 1 { b2.rng.pick_idx(best.len()).map(|i| best[i]) } else { best.first().copied() };
                    b2.units[unit].mem.insert("mantraGate".into(), g.map(|(r, cc)| json!([r, cc])).unwrap_or(serde_json::Value::Null));
                }), 0.0, Owner::Unit(unit), false);
                let st = st2.clone();
                bt.on("enemySpawn", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let e = match c.enemy { Some(e) => e, None => return };
                    let g = match b2.units[unit].mem.get("mantraGate").and_then(|x| x.as_array()).map(|a| (a[0].as_i64().unwrap_or(-1) as i32, a[1].as_i64().unwrap_or(-1) as i32)) { Some(g) => g, None => return };
                    if !up(b2, unit) || crate::jsmath::round(b2.units[e].spawn_y) as i32 != g.0 || crate::jsmath::round(b2.units[e].spawn_x) as i32 != g.1 { return; }
                    let _ = &st;
                    b2.after(SPAWN_DELAY, Rc::new(move |b3: &mut Battle, _h: &SchedRef| give_palsy(b3, unit, e, 1.0, p)), Owner::None, false);
                }), 0.0, Owner::Unit(unit), false);
            }),
        ],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            reg_push(bt, unit, st3.clone());
            if burst > 1.0 { // tier5 burstDamageUp
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) { return; }
                    let t = match c.target { Some(t) if b2.units[t].side == Side::Enemy => t, _ => return };
                    let d = match &c.info { Some(d) => d.clone(), None => return };
                    if d.borrow().typ == "element" { return; }
                    if b2.units[t].s().flags.has("burstLock") { d.borrow_mut().mul *= burst; }
                }), 0.0, Owner::Unit(unit), false);
            }
            let st = st4.clone();
            bt.on("beforeStatus", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.status.as_deref() != Some("palsy") || !s3_on(b2, unit, &st) { return; }
                let t = match c.target { Some(t) if b2.units[t].side == Side::Enemy => t, _ => return };
                if !st.borrow().as_ref().map(|s| s.map.iter().any(|x| x.0 == t)).unwrap_or(false) { return; }
                let n = crate::jsmath::max(1.0, c.value.as_f64().filter(|v| v.is_finite()).unwrap_or(1.0).floor());
                let room = crate::jsmath::max(0.0, S3_CAP - palsy_of(b2, t));
                if n <= room { return; }
                if room > 0.0 { c.value = json!(room); } else { c.cancel = true; }
                overflow(b2, unit, &st, t, n - room, p);
            }), 0.0, Owner::Unit(unit), false);
            let st = st4.clone();
            bt.on("skillStart", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let u2 = match c.unit { Some(x) => x, None => return };
                if u2 == unit || b2.units[u2].kind != Kind::Op || !s3_on(b2, unit, &st) { return; }
                let k = b2.units[u2].tile_r * COLS + b2.units[u2].tile_c;
                if !b2.units[unit].range_keys.contains(&k) { return; }
                grant(b2, unit, &st, p);
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}
fn reg_push(b: &mut Battle, unit: UId, st: St) { let r = registry(b); if !r.borrow().iter().any(|x| x.0 == unit) { r.borrow_mut().push((unit, st)); } }

// ---------------------------------------------------------------- 黍 shu (S3)
const SHU_S3: &str = "skchr_shu_3";
const SOW: [(i32, i32); 5] = [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)];
const FARM_EVERY: f64 = 0.25;
const FARM_HOLD: f64 = 0.35;
const PROF_NEEDED: usize = 3;
const SUI_NEEDED: usize = 4;
const SUI: [&str; 7] = ["char_2014_nian", "char_2015_dusk", "char_2023_ling", "char_2024_chyue", "char_2025_shu", "char_2026_yu", "char_2027_wang"];
const FARM: &str = "talent:shu:farm";
const HARVEST: &str = "skill:shu:harvest";
/// the sown tiles of her current deployment (deploySeq, keys)
type Sown = Rc<RefCell<(u64, Vec<i32>)>>;
fn sown_of(b: &Battle, unit: UId, s: &Sown) -> Vec<i32> {
    let seq = b.units[unit].deploy_seq;
    let mut g = s.borrow_mut();
    if g.0 != seq { *g = (seq, vec![]); }
    g.1.clone()
}
fn on_field_ally(b: &Battle, a: UId) -> bool { let x = &b.units[a]; x.alive && x.deployed && !x.hidden && x.kind != Kind::Device }
fn tile_key(b: &Battle, u: UId) -> i32 { crate::jsmath::round(b.units[u].y) as i32 * COLS + crate::jsmath::round(b.units[u].x) as i32 }
#[derive(Clone, Copy)]
struct ShuP { hp: f64, dr: f64 }
fn farm(b: &mut Battle, unit: UId, s: &Sown, p: ShuP) {
    if !up(b, unit) { return; }
    let tiles = sown_of(b, unit, s);
    if tiles.is_empty() { return; }
    let (hp, dr) = (p.hp, p.dr); // × S2 extra_extend_scale only while S2 runs (S3 here)
    for a in b.ally_units.clone() {
        if !on_field_ally(b, a) || !tiles.contains(&(b.units[a].tile_r * COLS + b.units[a].tile_c)) || !(a == unit || !b.units[a].s().flags.has("isolated")) { continue; }
        let skip = b.units[a].find_buff(FARM).map(|c| { let c = c.borrow(); c.source != Some(unit) && c.data.get("v").and_then(|x| x.as_f64()).unwrap_or(0.0) > hp && c.time_left > 0.05 }).unwrap_or(false);
        if hp > 0.0 && !skip {
            let mut bs = BuffSpec::new(FARM); bs.duration = Some(FARM_HOLD); bs.mods = Some(vec![("hpRegen".into(), hp)]); bs.source = Some(unit); bs.data.insert("v".into(), json!(hp)); bs.tags = vec!["talent".into()];
            b.add_buff(a, bs);
        }
        if dr > 0.0 { b.apply_strongest(a, "protect", FARM_HOLD, dr, Rc::new(|v: Option<f64>| { let v = v.unwrap_or(0.0); Some(vec![("physTakenMul".into(), 1.0 - v), ("artsTakenMul".into(), 1.0 - v)]) }), Some(unit)); }
    }
}
fn sow(b: &mut Battle, unit: UId, s: &Sown, r: i32, c: i32, grid: &[(i32, i32)], p: ShuP) -> usize {
    let _ = sown_of(b, unit, s);
    let mut n = 0;
    for &(dr, dc) in grid {
        let (rr, cc) = (r + dr, c + dc);
        if !b.grid.in_rect(rr, cc) { continue; }
        let t = b.grid.tile(rr, cc);
        if t.build == "NONE" && t.pass != "ALL" { continue; }
        let k = rr * COLS + cc;
        let mut g = s.borrow_mut();
        if !g.1.contains(&k) { g.1.push(k); n += 1; }
    }
    if n > 0 { farm(b, unit, s, p); }
    n
}
/// S3: the most injured healable allied unit of her current range (`others`: not herself)
fn heal_target(b: &mut Battle, unit: UId, others: bool) -> Option<UId> {
    let keys = b.units[unit].range_keys.clone();
    let l = b.injured_allies_in_keys(&keys, unit, false);
    if others { l.into_iter().find(|&a| a != unit) } else { l.first().copied() }
}

pub fn shu(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(SHU_S3) { todo!("shu skill {:?}", sid); }
    let tb = trait_bb(&chess);
    let trec = |i: i64| chess.get("talents").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|t| t.get("index").and_then(|x| x.as_i64()) == Some(i)).cloned());
    let r0 = trec(0);
    let t0 = r0.as_ref().and_then(|t| t.get("bb").cloned()).unwrap_or(json!({}));
    let t1 = trec(1).and_then(|t| t.get("bb").cloned()).unwrap_or(json!({}));
    let born: Option<Vec<(i32, i32)>> = r0.as_ref().and_then(|t| t.get("bbStr")).and_then(|x| x.get("born_range_id")).and_then(|x| x.as_str()).filter(|x| *x == "0-1").map(|_| vec![(0, 0)]);
    let season_atk = num(trec(-1).and_then(|t| t.get("bb").cloned()).as_ref().and_then(|bb| bb.get("atk")), 0.0);
    let s3 = skill_rec(&chess, SHU_S3);
    let b3 = rec_bb(s3.as_ref());
    let x2: Vec<(f64, f64)> = vec![(2.0, -1.0), (2.0, 0.0), (2.0, 1.0), (1.0, -2.0), (1.0, -1.0), (1.0, 0.0), (1.0, 1.0), (1.0, 2.0), (0.0, -2.0), (0.0, -1.0), (0.0, 0.0), (0.0, 1.0), (0.0, 2.0),
        (-1.0, -2.0), (-1.0, -1.0), (-1.0, 0.0), (-1.0, 1.0), (-1.0, 2.0), (-2.0, -1.0), (-2.0, 0.0), (-2.0, 1.0)];
    let g3 = s3.as_ref().and_then(|r| r.get("rangeGrid")).and_then(|g| g.as_array()).filter(|a| !a.is_empty()).map(|a| a.iter().map(|x| (x[0].as_f64().unwrap_or(0.0), x[1].as_f64().unwrap_or(0.0))).collect()).unwrap_or(x2);
    let p = ShuP { hp: num(t0.get("hp_recovery_per_sec"), 0.0), dr: num(t0.get("damage_resistance"), 0.0) };
    let sown: Sown = Rc::new(RefCell::new((u64::MAX, vec![])));
    let (e_cap, e_atk, e_as, far) = (crate::jsmath::max(1.0, num(b3.get("e_max_stack_cnt"), 1.0).floor()), num(b3.get("e_atk"), 0.0), num(b3.get("e_attack_speed"), 0.0), crate::jsmath::max(1.0, num(b3.get("max_distance"), 4.0)));
    // unit.mem.shuMarks: enemy → (r, c, last tile)
    let marks: Rc<RefCell<Option<Vec<(UId, i32, i32, i32)>>>> = Default::default();
    let sk = SkillSpec {
        // (12-20 dev, §37.520) a 5-frame 前摇: the 黄条 on frame 5 of the cast
        kind: Some("duration".into()), windup: Some(crate::sim::skills::CastVal::N(5.0 / 30.0)), mods: Some(vec![("atkPct".into(), num(b3.get("atk"), 0.0))]),
        targeting: Some(Targeting { range_grid: Some(g3), ..Default::default() }),
        on_start: Some({ let m = marks.clone(); Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| { *m.borrow_mut() = Some(vec![]); }) }),
        on_attack: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            match c.targets.first() { Some(&t) if bt.units[t].side == Side::Enemy => {}, _ => return }
            if let Some(a) = heal_target(bt, unit, true) { let v = bt.units[unit].s().atk * bt.units[unit].s().atk_scale_mul; bt.heal(unit, a, v, crate::sim::attack::HealOpts::default()); }
        })),
        on_tick: Some({ let (m, sown) = (marks.clone(), sown.clone()); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            if !up(bt, unit) { return; }
            let tiles = sown_of(bt, unit, &sown);
            let mut on_sown = 0.0;
            let mut __li = 0usize; while __li < bt.enemies.len() { let e = bt.enemies[__li]; __li += 1; if bt.units[e].alive && !bt.units[e].hidden && !bt.units[e].is_flying() && tiles.contains(&tile_key(bt, e)) { on_sown += 1.0; } }
            let stacks = crate::jsmath::min(on_sown, e_cap);
            if stacks > 0.0 {
                let keys = bt.units[unit].range_keys.clone();
                for a in bt.ally_units.clone() {
                    if bt.units[a].kind != Kind::Op || !on_field_ally(bt, a) || !keys.contains(&(bt.units[a].tile_r * COLS + bt.units[a].tile_c)) { continue; }
                    let mut bs = BuffSpec::new(HARVEST); bs.duration = Some(0.1); bs.mods = Some(vec![("atkPct".into(), e_atk * stacks), ("aspd".into(), e_as * stacks)]); bs.source = Some(unit); bs.tags = vec!["skill".into()];
                    bt.add_buff(a, bs);
                }
            }
            if m.borrow().is_none() { *m.borrow_mut() = Some(vec![]); }
            let mut __li = 0usize; while __li < bt.enemies.len() { let e = bt.enemies[__li]; __li += 1;
                let have = m.borrow().as_ref().unwrap().iter().position(|x| x.0 == e);
                if !bt.units[e].alive || bt.units[e].hidden { if let Some(i) = have { m.borrow_mut().as_mut().unwrap().remove(i); } continue; }
                let k = tile_key(bt, e);
                let i = match have {
                    None => {
                        if !bt.units[e].is_flying() && tiles.contains(&k) { let (r, cc) = (crate::jsmath::round(bt.units[e].y) as i32, crate::jsmath::round(bt.units[e].x) as i32); m.borrow_mut().as_mut().unwrap().push((e, r, cc, k)); }
                        continue;
                    }
                    Some(i) => i,
                };
                let (_, mr, mc, last) = m.borrow().as_ref().unwrap()[i];
                if k == last { continue; }
                m.borrow_mut().as_mut().unwrap()[i].3 = k;
                let dist = ((k / COLS) - mr).abs() + ((k % COLS) - mc).abs();
                if (dist as f64) < far - 1e-9 { continue; }
                bt.units[e].x = mc as f64; bt.units[e].y = mr as f64;
                bt.unblock(e);
                bt.units[e].route.pts = None;
                m.borrow_mut().as_mut().unwrap()[i].3 = mr * COLS + mc;
            }
            let (cd, can) = (bt.units[unit].atk_cd, bt.units[unit].can_act());
            if cd > 0.0 || !can || bt.units[unit].s().flags.has("disarm") || bt.units[unit].profile.is_none() { return; }
            let prof = crate::sim::ai::effective_profile(bt, unit);
            if !crate::sim::ai::acquire_targets(bt, unit, &prof).is_empty() { return; }
            let a = match heal_target(bt, unit, false) { Some(a) => a, None => return };
            let mut hp = (*prof).clone();
            hp.dmg_type = "heal".into(); hp.heal = Some(crate::sim::professions::Heal { mode: "single".into(), ..Default::default() }); hp.atk_scale = Some(1.0); hp.heal_scale = Some(1.0);
            hp.projectile = "none".into(); hp.splash_radius = 0.0; hp.chain = None; hp.hits = 1.0;
            crate::sim::ai::perform_attack(bt, unit, &hp, vec![a], false);
            let iv = bt.units[unit].s().interval;
            bt.units[unit].atk_cd = crate::jsmath::max(bt.units[unit].atk_cd, iv);
        }) }),
        on_end: Some({ let m = marks.clone(); Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| { *m.borrow_mut() = None; }) }),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, None, vec![(SHU_S3, sk)]);
    let (hp_up, as_up, atk1, sp1, iv1) = (num(t1.get("max_hp"), 0.0), num(t1.get("attack_speed"), 0.0), num(t1.get("atk"), 0.0), num(t1.get("sp"), 0.0), num(t1.get("interval"), 0.0));
    let (dr_m, hs, hr) = (num(tb.get("damage_resistance"), 0.0), num(tb.get("heal_scale"), 1.0), num(tb.get("hp_ratio"), 0.0));
    let (s_a, s_b, s_c) = (sown.clone(), sown.clone(), sown.clone());
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 百谷长青
                { let s = s_a.clone();
                  bt.on("heal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) || !up(b2, unit) || c.extra.get("regen").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false) || !(c.amount > 0.0) { return; }
                    let t = match c.target { Some(t) if on_field_ally(b2, t) => t, _ => return };
                    let (r, cc) = (b2.units[t].tile_r, b2.units[t].tile_c);
                    sow(b2, unit, &s, r, cc, &SOW, p);
                  }), -20.0, Owner::Unit(unit), false); }
                { let (s, born) = (s_b.clone(), born.clone());
                  bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.unit != Some(unit) { return; }
                    let _ = sown_of(b2, unit, &s); s.borrow_mut().1.clear();
                    if let Some(g) = &born { let (r, cc) = (b2.units[unit].tile_r, b2.units[unit].tile_c); sow(b2, unit, &s, r, cc, g, p); }
                  }), 0.0, Owner::Unit(unit), false); }
                { let s = s_c.clone();
                  bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.unit != Some(unit) { return; }
                    let _ = sown_of(b2, unit, &s); s.borrow_mut().1.clear();
                    for a in b2.ally_units.clone() { if b2.units[a].find_buff(FARM).map(|x| x.borrow().source == Some(unit)).unwrap_or(false) { b2.remove_buff_key(a, FARM); } }
                  }), 0.0, Owner::Unit(unit), false); }
                let s = s_a.clone();
                bt.every(FARM_EVERY, Rc::new(move |b2: &mut Battle, _h: &SchedRef| farm(b2, unit, &s, p)), Owner::Unit(unit), true);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 天有四时
                let squad = move |b2: &Battle| -> Vec<UId> { let o = b2.units[unit].owner_id.clone(); b2.ally_units.iter().copied().filter(|&a| b2.units[a].kind == Kind::Op && b2.units[a].owner_id == o).collect() };
                let sui_n = move |b2: &Battle, l: &[UId]| l.iter().filter(|&&a| b2.units[a].def.op().v.get("charId").and_then(|x| x.as_str()).map(|c| SUI.contains(&c)).unwrap_or(false)).count();
                bt.every(FARM_EVERY, Rc::new(move |b2: &mut Battle, _h: &SchedRef| {
                    if !up(b2, unit) { return; }
                    let ops: Vec<UId> = b2.ally_units.iter().copied().filter(|&a| b2.units[a].kind == Kind::Op && on_field_ally(b2, a)).collect();
                    let mut per: Vec<(String, usize)> = vec![];
                    for &a in &ops { let pr = b2.units[a].def.op().profession.clone(); match per.iter_mut().find(|x| x.0 == pr) { Some(x) => x.1 += 1, None => per.push((pr, 1)) } }
                    let many = per.len() >= PROF_NEEDED;
                    let same = per.iter().map(|x| x.1).max().unwrap_or(0) >= PROF_NEEDED;
                    let sq = squad(b2);
                    let ready = sui_n(b2, &sq) >= SUI_NEEDED;
                    let bonus = season_atk > 0.0 && (many as i32 + same as i32 + ready as i32) >= 2;
                    for a in ops {
                        if many && hp_up != 0.0 { let mut bs = BuffSpec::new("talent:shu:seasons:hp"); bs.duration = Some(FARM_HOLD); bs.mods = Some(vec![("hpPct".into(), hp_up)]); bs.source = Some(unit); bs.tags = vec!["talent".into()]; b2.add_buff(a, bs); }
                        if same && as_up != 0.0 { let mut bs = BuffSpec::new("talent:shu:seasons:aspd"); bs.duration = Some(FARM_HOLD); bs.mods = Some(vec![("aspd".into(), as_up)]); bs.source = Some(unit); bs.tags = vec!["talent".into()]; b2.add_buff(a, bs); }
                        if bonus { let mut bs = BuffSpec::new("talent:shu:seasons:atk"); bs.duration = Some(FARM_HOLD); bs.mods = Some(vec![("atkPct".into(), season_atk)]); bs.source = Some(unit); bs.tags = vec!["talent".into()]; b2.add_buff(a, bs); }
                    }
                }), Owner::Unit(unit), true);
                let sp_buff = move |b2: &mut Battle, a: UId| {
                    if !(sp1 > 0.0 && iv1 > 0.0) { return; }
                    let mut bs = BuffSpec::new("talent:shu:suiSp"); bs.interval = iv1; bs.source = Some(unit); bs.tags = vec!["talent".into()];
                    bs.on_tick = Some(Rc::new(move |b3: &mut Battle, x: UId, _bf: &BuffRef, _dt: f64| { super::give_sp(b3, x, sp1, "talent"); }));
                    b2.add_buff(a, bs);
                };
                let apply: Rc<dyn Fn(&mut Battle)> = Rc::new(move |b2: &mut Battle| {
                    if crate::jsv::truthy(b2.units[unit].mem.get("shuSuiDone")) { return; }
                    b2.units[unit].mem.insert("shuSuiDone".into(), json!(true));
                    let sq = squad(b2);
                    if sui_n(b2, &sq) < SUI_NEEDED { return; }
                    for &a in &sq {
                        if atk1 != 0.0 { let mut bs = BuffSpec::new("talent:shu:sui"); bs.mods = Some(vec![("atkPct".into(), atk1)]); bs.persist = true; bs.allow_dead = true; bs.source = Some(unit); bs.tags = vec!["talent".into()]; b2.add_buff(a, bs); }
                        if on_field_ally(b2, a) { sp_buff(b2, a); }
                    }
                    let members = sq.clone();
                    b2.on("deploy", Rc::new(move |b3: &mut Battle, c: &mut Ctx| { if let Some(x) = c.unit { if members.contains(&x) { sp_buff(b3, x); } } }), 0.0, Owner::Unit(unit), false);
                });
                if bt.started { apply(bt); } else { let a2 = apply.clone(); bt.on("battleStart", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| a2(b2)), 0.0, Owner::Unit(unit), false); }
            }),
        ],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if dr_m > 0.0 {
                bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.unit != Some(unit) { return; }
                    let mut bs = BuffSpec::new("shu:gua-y"); bs.mods = Some(vec![("dmgTakenMul".into(), 1.0 - dr_m)]); bs.source = Some(unit); bs.tags = vec!["module".into()];
                    b2.add_buff(unit, bs);
                }), 0.0, Owner::Unit(unit), false);
            }
            if hs != 1.0 && hr > 0.0 {
                bt.on("heal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) || c.extra.get("regen").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false) { return; }
                    if let Some(t) = c.target { if b2.units[t].hp_ratio() <= hr + 1e-9 { c.amount *= hs; } }
                }), 0.0, Owner::Unit(unit), false);
            }
        })),
        ..Default::default()
    }
}
