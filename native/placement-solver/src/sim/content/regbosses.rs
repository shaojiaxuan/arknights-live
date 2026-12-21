//! server/sim/content/regulation-bosses.js: the 规程·序列Ⅰ leaders and their parts (REGULATION_BOSS_KITS) —
//! 假想敌：械 (+ 齿轮, 冲击之械), 假想敌：茧 (+ 网), 假想敌：鳍, 矩兽 / 后兽. bosses.rs on_spawn dispatches here by kit name.
use super::ekits::{allies_all, all_targets, area_allies, area_allies_in_tiles, blink_forward, can_cast, elem, hurt, hurt_with, lp_loss, nearest_ally, rsv, rtv, skb, sknum, spawn_fn, tick_fn, timed, timed_c, watch_deaths, ab_fn};
use super::enemies::{Ability, EnemyAb};
use crate::sim::attack::DmgOpts;
use crate::sim::detmath::hypot;
use crate::sim::hooks::Owner;
use crate::sim::unit::*;
use crate::sim::{Battle, Pending, COLS};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

// ---------------------------------------------------------------------------------------------------------------
// keys and [ASSUMED] constants private to regulation-bosses.js (re-check by hand after a JS change; NOTES 平衡调整清单)

const MECH: &str = "enemy_9029_acfnc";
const MECH_2: &str = "enemy_9029_acfnc_2";
const GEAR: &str = "enemy_9028_acfncb";
const ARMOR: &str = "enemy_9027_acfnca";
const WEB: &str = "enemy_9036_acweb";
const BEAST: &str = "enemy_2124_dyjsfg";
const TAIL: &str = "enemy_2123_dyjsww";
/// hidden 械 chain range; 冲击之械 contact with the mech, the slam's radius; 后兽 blink distance; 并济 splash radius
const CHAIN_RANGE: f64 = 2.5;
const ARMOR_HIT: f64 = 0.7;
const SLAM_RADIUS: f64 = 0.9;
const BLINK_DIST: f64 = 2.0;
const PUNISH_RADIUS: f64 = 1.5;

type Cond = Option<Rc<dyn Fn(&mut Battle, UId, &Rc<Ability>) -> bool>>;
fn fire(f: impl Fn(&mut Battle, UId) + 'static) -> super::enemies::AbUnitFn { Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| f(bt, e)) }
fn cond(f: impl Fn(&mut Battle, UId) -> bool + 'static) -> Cond { Some(Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| f(bt, e))) }
fn sk(ab: &EnemyAb, k: &str) -> Option<Value> { ab.sk.get(k).cloned() }
/// Math.sign
fn sign(v: f64) -> f64 { if v > 0.0 { 1.0 } else if v < 0.0 { -1.0 } else { v } }
fn mem_f(b: &Battle, u: UId, k: &str) -> Option<f64> { b.units[u].mem.get(k).and_then(|x| x.as_f64()) }
fn mem_b(b: &Battle, u: UId, k: &str) -> bool { crate::jsv::truthy(b.units[u].mem.get(k)) }
fn alive_enemies(b: &Battle) -> Vec<UId> { b.enemies.iter().copied().filter(|&o| b.units[o].alive).collect() }
/// the 'move' / 'appear' legs carry a tile (JS `L.c != null`)
fn leg_pos(l: &crate::sim::ai::Leg) -> bool { l.t == "move" || l.t == "appear" }

/// waitAt(y, x, motion)
fn wait_at(y: f64, x: f64, motion: &str) -> Value { json!({ "motion": motion, "start": [y, x], "end": [y, x], "steps": [{ "t": "wait", "s": 99999 }] }) }
/// toEnd(b, y, x, motion)
fn to_end(b: &Battle, y: f64, x: f64) -> Value {
    let end = b.grid.special_tiles("end").first().map(|p| json!([p.0, p.1])).unwrap_or(json!([crate::jsmath::round(y), crate::jsmath::round(x)]));
    json!({ "motion": "WALK", "start": [y, x], "end": end, "checkpoints": [] })
}
/// b.spawnEnemy(key, { pos, route, tag, countInTotal: false, mods: parent.mods, ownerPlayerId, sourcePlayerId }) (partOpts and the 茧's net)
fn spawn_from(b: &mut Battle, parent: UId, key: &str, pos: (f64, f64), route: Value, tag: Option<&str>) -> Option<UId> {
    let p = &b.units[parent];
    let pd = Pending { time: 0.0, enemy_key: key.to_string(), route_index: 0, route, mods: p.mods.clone(), source_player_id: p.source_player_id.clone(), bounty: Value::Null,
        tag: tag.map(|t| t.to_string()), owner_player_id: p.owner_id.clone(), pos: Some(pos), seq: 0, count_in_total: Some(false), counted: false, in_total: false, precounted: false };
    b.spawn_enemy(key, &pd, false)
}
/// livingOf(b, key, bossId)
fn living_of(b: &Battle, key: &str, boss_id: Option<u32>) -> Vec<UId> {
    alive_enemies(b).into_iter().filter(|&u| b.units[u].def_id == key && boss_id.map(|id| mem_f(b, u, "regBossId") == Some(id as f64)).unwrap_or(true)).collect()
}
/// squadTargets(b, cap): 【洪流攻势】 targets (PRTS 假想敌：械): on each player's field the ally with the most block, ties to the
/// highest 仇恨 (the later deployed: targeting.js aggro), then the lower id; at most `cap` fields (SommonSquad batch_max_target 2,
/// max_target 1 per field), in player order
fn squad_targets(b: &mut Battle, cap: f64) -> Vec<UId> {
    let mut best: Vec<(String, UId, f64)> = vec![];
    let aggro = |b: &Battle, u: UId| { let x = &b.units[u]; if x.aggro_seq != 0 { x.aggro_seq as f64 } else { x.deploy_seq as f64 } };
    for u in allies_all(b) {
        let k = b.units[u].owner_id.clone().unwrap_or_default();
        let blk = b.units[u].s().block_cnt;
        let (ag, id) = (aggro(b, u), b.units[u].id);
        match best.iter_mut().find(|x| x.0 == k) {
            None => best.push((k, u, blk)),
            Some(o) => {
                let (oa, oid) = (aggro(b, o.1), b.units[o.1].id);
                if blk > o.2 || (blk == o.2 && (ag > oa || (ag == oa && id < oid))) { o.1 = u; o.2 = blk; }
            }
        }
    }
    best.sort_by(|a, c| a.0.cmp(&c.0));
    let n = crate::jsmath::max(0.0, cap);
    best.into_iter().enumerate().filter(|(i, _)| (*i as f64) < n).map(|(_, x)| x.1).collect()
}
/// Up, right, down, left of a tile (rows grow upward on the field: tiles.js deploy order).
const SQUAD_SIDES: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

pub fn kit(b: &mut Battle, e: UId, name: &str, ab: &Rc<RefCell<EnemyAb>>) -> Option<Vec<Ability>> {
    let a = ab.borrow();
    Some(match name {
        "kitMech" => kit_mech(&a),
        "kitGear" => kit_gear(&a),
        "kitArmor" => kit_armor(&a),
        "kitSpider" => kit_spider(&a),
        "kitWeb" => kit_web(&a),
        "kitEel" => kit_eel(&a),
        "kitBeast" => kit_beast(&a),
        "kitTail" => kit_tail(&a),
        _ => { let _ = (b, e); return None; }
    }.into_iter().flatten().collect())
}

// ---------------------------------------------------------------------------------------------------------------
// 假想敌：械

fn spawn_gear(b: &mut Battle, boss: UId, at: UId, key: &str) -> Option<UId> { let (x, y) = (b.units[at].x, b.units[at].y); spawn_gear_at(b, boss, x, y, key) }
/// spawnGear(b, boss, { x, y }, key)
fn spawn_gear_at(b: &mut Battle, boss: UId, x: f64, y: f64, key: &str) -> Option<UId> {
    if key.is_empty() { return None; }
    let r = to_end(b, y, x);
    spawn_from(b, boss, key, (y, x), r, Some("part"))
}
fn spawn_armor_pair(b: &mut Battle, boss: UId) {
    for i in 0..2 {
        let dir = if i == 0 { -1.0 } else { 1.0 };
        let (y, x) = (b.units[boss].y, b.units[boss].x + dir);
        let u = match spawn_from(b, boss, ARMOR, (y, x), wait_at(y, x, "FLY"), Some("part")) { Some(u) => u, None => continue };
        let id = b.units[boss].id;
        let m = &mut b.units[u].mem;
        m.insert("regDir".into(), json!(dir)); m.insert("regPair".into(), json!(i)); m.insert("regBossId".into(), json!(id));
    }
}
fn kill_armors(b: &mut Battle, boss_id: u32) { for u in living_of(b, ARMOR, Some(boss_id)) { b.kill(u, None); } }

fn kit_gear(ab: &EnemyAb) -> Vec<Option<Ability>> {
    let scale = rtv(ab, "FirstAtkDouble.damage_scale", 2.0);
    vec![Some(Ability { hit_out: ab_fn(move |c, _bt, _e, a| {
        let d = match &c.info { Some(d) => d.clone(), None => return false };
        if a.getb("used") || !d.borrow().is_attack { return false; }
        a.set("used", true.into());
        d.borrow_mut().mul *= scale;
        false
    }), ..Default::default() })]
}

#[derive(Default)]
struct ArmorSt { flying: bool, stopped: bool, pending: f64, seen: HashMap<u32, f64>, passed: HashMap<u32, bool>, pass_n: f64, slammed: bool, dmg_acc: f64, drift_stacks: f64 }

fn kit_armor(ab: &EnemyAb) -> Vec<Option<Ability>> {
    let speed = rtv(ab, "MoveSpeed.move_speed", 5.0);
    let thresh = rtv(ab, "Init.damage_threshold", 500.0);
    let step = rtv(ab, "Init.move_step", 0.05);
    let max_off = rtv(ab, "Init.max_offset_per_second", 0.5);
    let stacks = rtv(ab, "Falldown.max_valid_stack_cnt", 5.0);
    let slam_scale = skb(ab.sk.get("FalldownImpl"), "atk_scale", 1.0);
    let bound_aspd = skb(ab.sk.get("Bound"), "attack_speed", -100.0);
    let st = Rc::new(RefCell::new(ArmorSt::default()));
    let (s1, s2) = (st.clone(), st.clone());
    vec![
        Some(Ability {
            spawn: spawn_fn(|bt, e, _a| { let mut bs = BuffSpec::new("reg:hold"); bs.persist = true; bs.flags = Some(Flags::of(&["untargetable", "noMove"])); bt.add_buff(e, bs); }),
            tick: tick_fn(move |bt, e, _a, dt| {
                if mem_b(bt, e, "regLaunch") && !s1.borrow().flying {
                    s1.borrow_mut().flying = true;
                    bt.remove_buff_key(e, "reg:hold");
                    let mut bs = BuffSpec::new("reg:flyhold"); bs.persist = true; bs.flags = Some(Flags::of(&["noMove"])); bt.add_buff(e, bs);
                }
                if !s1.borrow().flying || s1.borrow().stopped { apply_bound(bt, e, bound_aspd); return; }
                let dir = if mem_f(bt, e, "regDir") == Some(-1.0) { -1.0 } else { 1.0 };
                let mut drift = 0.0;
                {
                    let mut s = s1.borrow_mut();
                    let pend = s.pending;
                    let take = crate::jsmath::min(pend.abs(), max_off * dt);
                    if take > 0.0 { let sg = if pend > 0.0 { 1.0 } else { -1.0 }; s.pending = pend - sg * take; drift = sg * take; }
                }
                bt.units[e].x += dir * speed * dt + drift;
                let ex = bt.units[e].x;
                for u in allies_all(bt) {
                    let s = sign(ex - bt.units[u].x);
                    let id = bt.units[u].id;
                    let mut q = s1.borrow_mut();
                    let prev = match q.seen.get(&id) { None => { q.seen.insert(id, s); continue; } Some(p) => *p };
                    if s != 0.0 && prev != 0.0 && s != prev && !q.passed.get(&id).copied().unwrap_or(false) { q.passed.insert(id, true); q.pass_n += 1.0; }
                    if s != 0.0 { q.seen.insert(id, s); }
                }
                let edge = ex < 0.2 || ex > COLS as f64 - 1.2;
                let slam = { let s = s1.borrow(); !s.slammed && (s.pass_n >= stacks || edge) };
                if slam {
                    { let mut s = s1.borrow_mut(); s.slammed = true; s.stopped = true; }
                    let (x, y) = (bt.units[e].x, bt.units[e].y);
                    for u in area_allies(bt, e, x, y, SLAM_RADIUS) { let atk = bt.units[e].s().atk; hurt(bt, e, u, atk * slam_scale, "phys"); }
                }
                let bid = mem_f(bt, e, "regBossId");
                let boss = bt.enemies.iter().copied().find(|&o| bt.units[o].alive && Some(bt.units[o].id as f64) == bid && (bt.units[o].def_id == MECH || bt.units[o].def_id == MECH_2));
                if let Some(o) = boss { if hypot(bt.units[e].x - bt.units[o].x, bt.units[e].y - bt.units[o].y) < ARMOR_HIT { let id = bt.units[o].id; kill_armors(bt, id); } }
                apply_bound(bt, e, bound_aspd);
            }),
            taken: ab_fn(move |c, bt, e, _a| {
                if !s2.borrow().flying { return false; }
                let amt = if c.amount.is_finite() { c.amount } else { 0.0 };
                if !(amt > 0.0) || !(thresh > 0.0) { return false; }
                let dir = if mem_f(bt, e, "regDir") == Some(-1.0) { -1.0 } else { 1.0 };
                let mut s = s2.borrow_mut();
                s.dmg_acc += amt;
                let room = stacks - s.drift_stacks;
                let mut n = 0.0;
                while n < room && s.dmg_acc + 1e-9 >= thresh { s.dmg_acc -= thresh; s.drift_stacks += 1.0; s.pending -= dir * step; n += 1.0; }
                false
            }),
            ..Default::default()
        }),
        // own 【威光冲击】 (SP 45); the mech's LaunchArmor sets the same flag
        sp_every(sk(ab, "Launch"), fire(|bt, e| { bt.units[e].mem.insert("regLaunch".into(), json!(true)); })),
    ]
}

/// spEvery(sk, fire): every `sp` s while castable (regulation-bosses.js: no cooldown)
fn sp_every(s: Option<Value>, f: super::enemies::AbUnitFn) -> Option<Ability> {
    let s = s?;
    if !(sknum(Some(&s), "sp") > 0.0) { return None; }
    let sp = sknum(Some(&s), "sp");
    Some(Ability { tick: tick_fn(move |bt, e, a, dt| {
        if !can_cast(bt, e, false) { return; }
        let acc = a.getn("spacc") + dt; a.set("spacc", acc.into());
        if acc + 1e-9 < sp { return; }
        a.set("spacc", 0.0.into());
        f(bt, e, a);
    }), ..Default::default() })
}

/// applyBound(b, e, aspd): the lowest-id launched armor of a pair slows the allies between the two
fn apply_bound(b: &mut Battle, e: UId, aspd: f64) {
    let bid = match mem_f(b, e, "regBossId") { Some(x) => x, None => return };
    let launched: Vec<UId> = alive_enemies(b).into_iter().filter(|&u| b.units[u].def_id == ARMOR && mem_f(b, u, "regBossId") == Some(bid) && mem_b(b, u, "regLaunch")).collect();
    if launched.len() < 2 { return; }
    let (mut low, mut min_x, mut max_x) = (launched[0], b.units[launched[0]].x, b.units[launched[0]].x);
    for &u in &launched[1..] { if b.units[u].id < b.units[low].id { low = u; } if b.units[u].x < min_x { min_x = b.units[u].x; } if b.units[u].x > max_x { max_x = b.units[u].x; } }
    if low != e { return; }
    for a in allies_all(b) {
        if b.units[a].x > min_x && b.units[a].x < max_x {
            let mut bs = BuffSpec::new("reg:bound"); bs.duration = Some(0.35); bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("aspd".into(), aspd)]); b.add_buff(a, bs);
        }
    }
}

fn kit_mech(ab: &EnemyAb) -> Vec<Option<Ability>> {
    let half = ab.t.get("Armor.hp_ratio").and_then(|x| x.as_f64()).filter(|h| *h > 0.0).unwrap_or(0.0);
    let cut = rtv(ab, "Armor.damage_scale", 0.5);
    let gear_key = { let k = rsv(ab, "Summon.enemy_key"); if k.is_empty() { GEAR.to_string() } else { k } };
    let jumps = rtv(ab, "Summon.attack@hit_times", 0.0);
    let chain_scale = rtv(ab, "Summon.attack@chain.atk_scale", 0.8);
    let squad = sk(ab, "SommonSquad");
    // 【洪流攻势】 (PRTS 假想敌：械; acfnc[skill] SummonEnemiesAverageOnTilesToNearestEndPoint _summonCnt 4 = cnt): one
    // highest-block ally on each player's field (batch_max_target 2 fields, max_target 1 each), then one 量变之械 on each of
    // its four sides — up, right, down, left —, a side a walking enemy cannot stand on skipped
    let squad_sides = squad.as_ref().map(|s| crate::jsmath::min(SQUAD_SIDES.len() as f64, crate::jsmath::max(0.0, skb(Some(s), "cnt", 4.0)))).unwrap_or(0.0);
    let squad_fields = squad.as_ref().map(|s| skb(Some(s), "batch_max_target", 2.0)).unwrap_or(0.0);
    let gk = gear_key.clone();
    let squad_key = squad.as_ref().map(|s| s.get("bs").and_then(|x| x.get("enemy_key")).and_then(|x| x.as_str()).filter(|x| !x.is_empty()).map(|x| x.to_string()).unwrap_or(gear_key.clone()));
    vec![
        Some(Ability {
            // Hidden 械 (enemy_9029_acfnc_2 description): 「出场时召唤冲击之械」. The base form has Armor.hp_ratio and summons
            // only after it falls under that ratio; the hidden record has no hp_ratio.
            spawn: spawn_fn(|bt, e, _a| { if bt.units[e].def_id == MECH_2 { spawn_armor_pair(bt, e); } }),
            tick: tick_fn(move |bt, e, a, _dt| {
                if half == 0.0 || a.getb("armed") || !(bt.units[e].hp_ratio() < half) { return; }
                a.set("armed", true.into());
                spawn_armor_pair(bt, e);
            }),
            hit_in: ab_fn(move |c, bt, e, _a| {
                if !(cut > 0.0) || cut >= 1.0 { return false; }
                let s = match c.source { Some(s) => s, None => return false };
                let side = sign(bt.units[s].x - bt.units[e].x);
                if side == 0.0 { return false; }
                let id = bt.units[e].id;
                for a in living_of(bt, ARMOR, Some(id)) {
                    if sign(bt.units[a].x - bt.units[e].x) == side { if let Some(d) = &c.info { d.borrow_mut().mul *= cut; } return false; }
                }
                false
            }),
            dealt: ab_fn(move |c, bt, e, _a| {
                let t = match c.target { Some(t) => t, None => return false };
                spawn_gear(bt, e, t, &gk);
                if !(jumps > 0.0) { return false; }
                let typ = if c.info.as_ref().map(|d| d.borrow().typ == "arts").unwrap_or(false) { "arts" } else { "phys" };
                let mut from = t;
                let mut seen = vec![bt.units[t].id];
                let mut mul = chain_scale;
                let mut i = 0.0;
                while i < jumps && i < 8.0 {
                    let n = match nearest_ally(bt, e, from, CHAIN_RANGE, &seen) { Some(n) => n, None => break };
                    seen.push(bt.units[n].id);
                    let atk = bt.units[e].s().atk;
                    hurt(bt, e, n, atk * mul, typ);
                    mul *= chain_scale;
                    from = n;
                    i += 1.0;
                }
                false
            }),
            ..Default::default()
        }),
        timed(ab.sk.get("LaunchArmor"), fire(|bt, e| { let id = bt.units[e].id; for a in living_of(bt, ARMOR, Some(id)) { bt.units[a].mem.insert("regLaunch".into(), json!(true)); } }), false),
        sp_every(sk(ab, "SkSummonArmor"), fire(|bt, e| { let id = bt.units[e].id; kill_armors(bt, id); spawn_armor_pair(bt, e); })),
        timed_c(squad.as_ref(), fire(move |bt, e| {
            if !(squad_sides > 0.0) { return; }
            let key = squad_key.clone().unwrap_or_default();
            for ally in squad_targets(bt, squad_fields) {
                let (r0, c0) = (bt.units[ally].tile_r, bt.units[ally].tile_c);
                for &(dr, dc) in SQUAD_SIDES.iter().take(squad_sides as usize) {
                    let (r, c) = (r0 + dr, c0 + dc);
                    if !bt.grid.walkable_ign(r, c, false) { continue; } // 对应地块不可通行时取消该地块的召唤
                    spawn_gear_at(bt, e, c as f64, r as f64, &key);
                }
            }
        }), false, cond(move |bt, _e| !squad_targets(bt, squad_fields).is_empty())),
    ]
}

// ---------------------------------------------------------------------------------------------------------------
// 假想敌：茧

/// pickByHp(b, enemy, maxTarget, batch): per board (owner, sorted), the `maxTarget` highest-HP targets; then the `batch` highest overall
fn pick_by_hp(b: &mut Battle, e: UId, max_target: f64, batch: f64) -> Vec<UId> {
    let mut by: Vec<(String, Vec<UId>)> = vec![];
    for u in all_targets(b, e) {
        let id = b.units[u].owner_id.clone().unwrap_or_default();
        match by.iter_mut().find(|x| x.0 == id) { Some(l) => l.1.push(u), None => by.push((id, vec![u])) }
    }
    by.sort_by(|p, q| crate::data::js_str_cmp(&p.0, &q.0));
    let cmp = |b: &Battle, p: &UId, q: &UId| crate::sim::queries::js_chain(&[b.units[*q].hp - b.units[*p].hp, b.units[*p].id as f64 - b.units[*q].id as f64]);
    let mut picked = vec![];
    for (_, mut l) in by {
        l.sort_by(|p, q| cmp(b, p, q));
        let n = crate::jsmath::min(l.len() as f64, max_target);
        let mut k = 0;
        while (k as f64) < n { picked.push(l[k]); k += 1; }
    }
    if picked.len() as f64 > batch {
        picked.sort_by(|p, q| cmp(b, p, q));
        picked.truncate(batch.max(0.0) as usize);
    }
    picked
}

/// SH_COCOON_FIX=1 (2026-12-13, upstream #1094 / 0e7ad8a3, DESIGN §37.516; found comparing the training env with the latest
/// remake): 假想敌·茧's dodge only the first time its HP falls strictly below each threshold (75 / 50 / 25 %), one 15 s buff per
/// threshold (several crossed at once: one refresh); off = 0.4.1's rule, which refreshes it on every tick and hit below 75 %, so
/// the dodge never ends
fn cocoon_fix() -> bool { static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *C.get_or_init(|| std::env::var("SH_COCOON_FIX").map(|v| v == "1").unwrap_or(false)) }

fn refresh_evade(b: &mut Battle, e: UId, ratio: f64, prob: f64, dur: f64) {
    if !(ratio > 0.0) || !(prob > 0.0) { return; }
    if cocoon_fix() {
        if !b.units[e].alive || b.units[e].hp_ratio() <= 0.0 { return; }
        let steps = ((1.0 - b.units[e].hp_ratio()) / ratio - 1e-9).ceil() - 1.0;
        let done = b.units[e].mem.get("cocoonEvadeSteps").and_then(|x| x.as_f64()).unwrap_or(0.0);
        if steps <= done { return; }
        b.units[e].mem.insert("cocoonEvadeSteps".into(), serde_json::json!(steps));
    } else {
        let steps = ((1.0 - b.units[e].hp_ratio()) / ratio + 1e-9).floor();
        if steps <= 0.0 { return; }
    }
    let mut bs = BuffSpec::new("reg:evade"); bs.duration = Some(dur); bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("dodgePhys".into(), prob), ("dodgeArts".into(), prob)]);
    b.add_buff(e, bs);
}

fn kit_spider(ab: &EnemyAb) -> Vec<Option<Ability>> {
    let max_target = rtv(ab, "Passive.attack@max_target", 3.0);
    let batch = rtv(ab, "Passive.attack@batch_max_target", 6.0);
    let poison = rtv(ab, "Poison.attack@damage", 0.0);
    let poison_dur = rtv(ab, "Poison.attack@duration", 0.0);
    let ev = (rtv(ab, "Evade.hp_ratio", 0.25), rtv(ab, "Evade.prob", 0.0), rtv(ab, "Evade.duration", 15.0));
    let p_acc = Rc::new(std::cell::Cell::new(f64::INFINITY));
    let net = sk(ab, "Net");
    let acid = sk(ab, "AcidRain");
    vec![
        Some(Ability {
            spawn: spawn_fn(|bt, e, _a| { bt.units[e].eprofile.no_attack = true; }),
            tick: tick_fn(move |bt, e, _a, dt| {
                refresh_evade(bt, e, ev.0, ev.1, ev.2);
                if !can_cast(bt, e, false) { return; }
                p_acc.set(p_acc.get() + dt);
                if !(p_acc.get() >= bt.units[e].s().interval) { return; }
                let targets = pick_by_hp(bt, e, max_target, batch);
                if targets.is_empty() { return; }
                p_acc.set(0.0);
                for u in targets {
                    let atk = bt.units[e].s().atk;
                    bt.deal_damage(Some(e), u, DmgOpts { amount: atk, typ: "phys".into(), is_attack: true, ..Default::default() });
                    if poison > 0.0 && poison_dur > 0.0 && bt.units[u].alive {
                        let mut bs = BuffSpec::new("reg:poison"); bs.duration = Some(poison_dur); bs.refresh = Some(Refresh::Replace); bs.interval = 1.0; bs.visible = true;
                        bs.on_tick = Some(Rc::new(move |b2: &mut Battle, unit: UId, _bf: &crate::sim::BuffRef, _dt: f64| {
                            b2.deal_damage(Some(e), unit, DmgOpts { amount: poison, typ: "arts".into(), can_dodge: Some(false), ignore_select: true, tags: vec!["enemyAbility".into(), "poison".into()], ..Default::default() });
                        }));
                        bt.add_buff(u, bs);
                    }
                }
                bt.units[e].last_attack_at = bt.time;
                bt.units[e].ustats.attacks += 1.0;
            }),
            taken: ab_fn(move |_c, bt, e, _a| { refresh_evade(bt, e, ev.0, ev.1, ev.2); false }),
            ..Default::default()
        }),
        timed(net.as_ref(), {
            let net = net.clone();
            fire(move |bt, e| {
                let n = skb(net.as_ref(), "max_target", 2.0);
                let cap = skb(net.as_ref(), "batch_max_target", 4.0);
                let key = net.as_ref().and_then(|s| s.get("bs")).and_then(|x| x.get("enemy_key")).and_then(|x| x.as_str()).filter(|x| !x.is_empty()).unwrap_or(WEB).to_string();
                for u in pick_by_hp(bt, e, n, cap) {
                    let (x, y) = (bt.units[u].x, bt.units[u].y);
                    spawn_from(bt, e, &key, (y, x), wait_at(y, x, "WALK"), None);
                }
            })
        }, false),
        timed(acid.as_ref(), { let s = acid.clone(); fire(move |bt, e| acid_rain(bt, e, s.as_ref())) }, false),
    ]
}

/// acidRain(b, e, sk): the board with the most operators takes true damage and an attack-speed cut every `interval` s
fn acid_rain(b: &mut Battle, e: UId, s: Option<&Value>) {
    let mut boards: Vec<(String, f64)> = vec![];
    for u in allies_all(b) {
        if b.units[u].kind != Kind::Op { continue; }
        let id = b.units[u].owner_id.clone().unwrap_or_default();
        match boards.iter_mut().find(|x| x.0 == id) { Some(x) => x.1 += 1.0, None => boards.push((id, 1.0)) }
    }
    let mut best: Option<(String, f64)> = None;
    for (id, n) in boards {
        let better = match &best { None => true, Some((bi, bn)) => n > *bn || (n == *bn && crate::data::js_str_cmp(&id, bi) == std::cmp::Ordering::Less) };
        if better { best = Some((id, n)); }
    }
    let best = match best { Some((id, n)) if n > 0.0 => id, _ => return };
    let dur = skb(s, "duration", 25.0);
    let iv = crate::jsmath::max(0.05, skb(s, "interval", 0.5));
    let dmg = skb(s, "damage", 75.0);
    let aspd = skb(s, "attack_speed", -50.0);
    let h = b.every(iv, Rc::new(move |bt: &mut Battle, h: &crate::sim::hooks::SchedRef| {
        if !bt.units[e].alive { h.borrow_mut().cancelled = true; return; }
        for u in allies_all(bt) {
            if bt.units[u].owner_id.clone().unwrap_or_default() != best { continue; }
            let mut bs = BuffSpec::new("reg:acid"); bs.duration = Some(iv + 0.15); bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("aspd".into(), aspd)]); bt.add_buff(u, bs);
            hurt(bt, e, u, dmg, "true");
        }
    }), Owner::Unit(e), false);
    b.after(dur, Rc::new(move |_bt: &mut Battle, _s| { h.borrow_mut().cancelled = true; }), Owner::Unit(e), false);
}

fn kit_web(ab: &EnemyAb) -> Vec<Option<Ability>> {
    let dur = rtv(ab, "Bundling.duration", 25.0);
    let ratio = rtv(ab, "Bundling.hp_ratio", 0.04);
    let taunt = rtv(ab, "Bundling.taunt_level", 1.0);
    let key_of = |b: &Battle, e: UId| format!("reg:bind:{}", b.units[e].id);
    vec![Some(Ability {
        spawn: spawn_fn(move |bt, e, _a| {
            bt.units[e].eprofile.no_attack = true;
            let mut bs = BuffSpec::new("reg:web"); bs.persist = true; bs.flags = Some(Flags::of(&["noMove", "noDisplace"])); bs.mods = Some(vec![("taunt".into(), taunt)]); bt.add_buff(e, bs);
        }),
        tick: tick_fn(move |bt, e, a, dt| {
            let mut acc = a.getn("acc") + dt;
            if acc + 1e-9 >= 1.0 { acc -= 1.0; a.set("acc", acc.into()); let mh = bt.units[e].s().max_hp; bt.deal_hp_lose(e, mh * ratio, None, vec![], false); } else { a.set("acc", acc.into()); }
            if !bt.units[e].alive { return; }
            let bind = key_of(bt, e);
            for u in allies_all(bt) {
                if (bt.units[u].x - bt.units[e].x).abs() < 0.5 && (bt.units[u].y - bt.units[e].y).abs() < 0.5 {
                    let mut bs = BuffSpec::new(&bind); bs.duration = Some(dur); bs.refresh = Some(Refresh::Replace); bs.flags = Some(Flags::of(&["disarm", "silence"])); bs.mods = Some(vec![("blockCnt".into(), -99.0)]);
                    bt.add_buff(u, bs);
                }
            }
        }),
        death: ab_fn(move |_c, bt, e, _a| { let bind = key_of(bt, e); for u in allies_all(bt) { bt.remove_buff_key(u, &bind); } false }),
        ..Default::default()
    })]
}

// ---------------------------------------------------------------------------------------------------------------
// 假想敌：鳍

#[derive(Default)]
struct EelSt { stacks: HashMap<u32, f64>, boost: bool, weather: f64, jump: Option<(u32, f64)>, last: Option<u32> }

fn kit_eel(ab: &EnemyAb) -> Vec<Option<Ability>> {
    let ratio = rtv(ab, "Passive.attack@ep_damage_ratio", 0.4);
    let chain_scale = rtv(ab, "Charge.attack@chain.atk_scale", 0.0);
    let has_chain = chain_scale > 0.0;
    let shield = sk(ab, "ShieldGen");
    let dr = skb(shield.as_ref(), "damage_resistance", 0.4);
    let next_scale = skb(shield.as_ref(), "damage_scale", 1.5);
    let weather_iv = rtv(ab, "Weather.interval", 0.0);
    let (cap, bonus) = (rtv(ab, "Charge.max_stack_cnt", 5.0), rtv(ab, "Charge.atk", 0.2));
    let max_t = rtv(ab, "Charge.attack@chain.max_target", 2.0);
    let per = crate::jsmath::max(1.0, rtv(ab, "Charge.attack@selector.stack_per_extra", 1.0));
    let extra = rtv(ab, "Charge.attack@selector.extra_per_stack", 1.0);
    let range = rtv(ab, "Passive.attack@projectile_range", 1.5);
    let weather = (rtv(ab, "Weather.atk_scale", 1.0), rtv(ab, "Weather.ep_damage_ratio", 0.4));
    let st = Rc::new(RefCell::new(EelSt::default()));
    let (s1, s2, s3) = (st.clone(), st.clone(), st.clone());
    let dis = sk(ab, "Discharge");
    vec![
        Some(Ability {
            tick: tick_fn(move |bt, e, _a, dt| {
                if bt.units[e].blocked_by.is_some() {
                    if bt.units[e].has_buff("reg:shield") { bt.remove_buff_key(e, "reg:shield"); s1.borrow_mut().boost = true; }
                } else if !bt.units[e].has_buff("reg:shield") {
                    let m = crate::jsmath::max(0.0, 1.0 - dr);
                    let mut bs = BuffSpec::new("reg:shield"); bs.persist = true; bs.mods = Some(vec![("physTakenMul".into(), m), ("artsTakenMul".into(), m)]); bt.add_buff(e, bs);
                }
                if !(weather_iv > 0.0) { return; }
                { let mut s = s1.borrow_mut(); s.weather += dt; if s.weather + 1e-9 < weather_iv { return; } s.weather = 0.0; }
                if crate::realfix::on(crate::realfix::STORM) { strike_dense(bt, e, weather.0, weather.1); } else { strike_crowd(bt, e, weather.0, weather.1); }
            }),
            hit_out: ab_fn(move |c, bt, _e, _a| {
                let d = match &c.info { Some(d) => d.clone(), None => return false };
                let t = match c.target { Some(t) => t, None => return false };
                if !d.borrow().is_attack { return false; }
                let mut s = s2.borrow_mut();
                if s.boost { d.borrow_mut().mul *= next_scale; s.boost = false; }
                if !has_chain { return false; }
                let id = bt.units[t].id;
                // SH_REAL_FIXES=chargereset ("连续攻击同一目标时提升该次攻击造成的伤害，并增加跳跃次数"): the stacks count consecutive
                // attacks on one target, so an attack on another target starts again at 1 (only the last target is kept). Off =
                // the remake's per-target count that never resets (back on an earlier target it resumes its old count).
                let switched = s.last.is_some() && s.last != Some(id);
                if crate::realfix::on(crate::realfix::CHARGERESET) && s.last != Some(id) { s.stacks.clear(); }
                s.last = Some(id);
                let n = crate::jsmath::min(cap, s.stacks.get(&id).copied().unwrap_or(0.0) + 1.0);
                if crate::realfix::trace_on() { crate::realfix::trace(bt, json!({ "k": "charge", "fix": crate::realfix::on(crate::realfix::CHARGERESET), "tid": id, "n": n, "switched": switched })); }
                s.stacks.insert(id, n);
                d.borrow_mut().mul *= 1.0 + n * bonus;
                s.jump = Some((id, n));
                false
            }),
            dealt: ab_fn(move |c, bt, e, _a| {
                let t = match c.target { Some(t) => t, None => return false };
                let stacks = match s3.borrow().jump { Some((id, n)) if has_chain && id == bt.units[t].id => n, _ => return false };
                s3.borrow_mut().jump = None;
                let jumps = (max_t - 1.0) + (stacks / per).floor() * extra;
                let charge = 1.0 + stacks * bonus;
                let mut from = t;
                let mut seen = vec![bt.units[t].id];
                let mut i = 0.0;
                // SH_REAL_FIXES=chaindecay ("攻击会在多个我方单位间跳跃，每次跳跃伤害降低"; aceel_2 "每次传导都会衰减伤害"): the k-th jump
                // deals chain.atk_scale^k (0.75, 0.5625, …) of the first jump's base, arts and neural alike — as the remake's other
                // enemy chains (hidden 械 above, 黑巫师, 雪怪). Off = every jump at chain.atk_scale (the remake's).
                let decay = crate::realfix::on(crate::realfix::CHAINDECAY);
                let mut m = chain_scale;
                while i < jumps && i < 8.0 {
                    let n = match nearest_ally(bt, e, from, range, &seen) { Some(n) => n, None => break };
                    seen.push(bt.units[n].id);
                    let atk = bt.units[e].s().atk;
                    hurt(bt, e, n, atk * m * charge, "arts");
                    if crate::realfix::trace_on() { crate::realfix::trace(bt, json!({ "k": "jump", "fix": decay, "i": i, "stacks": stacks, "m": m, "arts": atk * m * charge, "neural": atk * ratio * m })); }
                    let atk = bt.units[e].s().atk;
                    elem(bt, e, n, "neural", atk * ratio * m);
                    if decay { m *= chain_scale; }
                    from = n;
                    i += 1.0;
                }
                false
            }),
            ..Default::default()
        }),
        if ratio > 0.0 { Some(Ability { dealt: ab_fn(move |c, bt, e, _a| { if let Some(t) = c.target { let atk = bt.units[e].s().atk; elem(bt, e, t, "neural", atk * ratio); } false }), ..Default::default() }) } else { None },
        timed(dis.as_ref(), {
            let s = dis.clone();
            fire(move |bt, e| {
                let r = skb(s.as_ref(), "range_radius", 1.5);
                let scale = skb(s.as_ref(), "atk_scale", 1.25);
                let ep = skb(s.as_ref(), "ep_damage_ratio", ratio);
                let (x, y) = (bt.units[e].x, bt.units[e].y);
                for u in area_allies(bt, e, x, y, r) {
                    let atk = bt.units[e].s().atk; hurt(bt, e, u, atk * scale, "arts");
                    if ep > 0.0 { let atk = bt.units[e].s().atk; elem(bt, e, u, "neural", atk * ep); }
                }
            })
        }, true),
    ]
}

/// strikeCrowd(b, e, ab): the most crowded tile (≥ 2 allies; ties: the lowest first id) takes arts + neural
fn strike_crowd(b: &mut Battle, e: UId, scale: f64, ep: f64) {
    let mut tiles: Vec<((i32, i32), Vec<UId>)> = vec![];
    for u in allies_all(b) {
        let k = (b.units[u].tile_r, b.units[u].tile_c);
        match tiles.iter_mut().find(|x| x.0 == k) { Some(l) => l.1.push(u), None => tiles.push((k, vec![u])) }
    }
    let mut best: Option<Vec<UId>> = None;
    for (_, l) in tiles {
        if l.len() < 2 { continue; }
        let better = match &best { None => true, Some(bl) => l.len() > bl.len() || (l.len() == bl.len() && b.units[l[0]].id < b.units[bl[0]].id) };
        if better { best = Some(l); }
    }
    if crate::realfix::trace_on() {
        let n = best.as_ref().map(|l| l.len()).unwrap_or(0);
        let who: Vec<Value> = best.iter().flatten().map(|&u| json!([b.units[u].def_id, format!("{:?}", b.units[u].kind), b.units[u].tile_r, b.units[u].tile_c])).collect();
        crate::realfix::trace(b, json!({ "k": "storm", "fix": false, "n": n, "who": who }));
    }
    for u in best.unwrap_or_default() {
        let atk = b.units[e].s().atk; hurt(b, e, u, atk * scale, "arts");
        if ep > 0.0 { let atk = b.units[e].s().atk; elem(b, e, u, "neural", atk * ep); }
    }
}

/// SH_REAL_FIXES=storm: hidden 鳍's 雷暴天气 "周期性雷击站位密集的我方单位" (Weather.interval 30, atk_scale 1, ep_damage_ratio 0.4;
/// no radius in the data). The densest 3×3 of tiles (Chebyshev 1 — the season's other blast areas, 刺胄之弹 / 剑 / 锤's
/// "周围8格", and for units on tiles the same set as a radius-1.5 circle around the centre tile) takes Weather.atk_scale ×ATK
/// arts + ep_damage_ratio ×ATK neural on each unit there, selected as the leaders' other area effects (area_allies_in_tiles:
/// no 隐匿 non-blocking or airborne one for this ground leader). Centres: every tile within 1 of one of our units, in (row,
/// col) order; the first with the most units wins; at least 2 units (a lone unit is not 站位密集) [ASSUMED: the area, the
/// minimum, the tie]. Off = strike_crowd above (two units on one tile, which placement never produces).
fn strike_dense(b: &mut Battle, e: UId, scale: f64, ep: f64) {
    let mut centres: Vec<(i32, i32)> = vec![];
    for u in allies_all(b) {
        if b.units[u].hidden { continue; }
        let (r0, c0) = (b.units[u].tile_r, b.units[u].tile_c);
        for dr in -1..=1 { for dc in -1..=1 { let k = (r0 + dr, c0 + dc); if !centres.contains(&k) { centres.push(k); } } }
    }
    centres.sort();
    let mut best: Vec<UId> = vec![];
    for (r, c) in centres {
        let l = area_allies_in_tiles(b, e, r, c, false, 1);
        if l.len() > best.len() { best = l; }
    }
    if crate::realfix::trace_on() {
        let n = best.len();
        let who: Vec<Value> = best.iter().map(|&u| json!([b.units[u].def_id, format!("{:?}", b.units[u].kind), b.units[u].tile_r, b.units[u].tile_c])).collect();
        crate::realfix::trace(b, json!({ "k": "storm", "fix": true, "n": if n >= 2 { n } else { 0 }, "who": who }));
    }
    if best.len() < 2 { return; }
    for u in best {
        if !b.units[u].alive { continue; }
        let atk = b.units[e].s().atk; hurt(b, e, u, atk * scale, "arts");
        if ep > 0.0 && b.units[u].alive { let atk = b.units[e].s().atk; elem(b, e, u, "neural", atk * ep); }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// 矩兽 / 后兽

fn kit_beast(ab: &EnemyAb) -> Vec<Option<Ability>> {
    let low = rtv(ab, "Huge.enemy_dyjsfg_low_damage_resistance.damage_resistance", 0.35);
    let high = rtv(ab, "Huge.enemy_dyjsfg_high_damage_resistance.damage_resistance", 0.9);
    let (tram_r, tram_s, tram_iv) = (rtv(ab, "Trample.range_radius", 1.6), rtv(ab, "Trample.atk_scale", 1.0), rtv(ab, "Trample.interval", 2.5));
    let love = rtv(ab, "OutOfControll.atk_scale", 2.0);
    let resist = -rtv(ab, "Huge.one_minus_status_resistance", -0.8);
    let (o_move, o_atk, o_block) = (rtv(ab, "Overload.move_speed", 2.0), rtv(ab, "Overload.atk", 0.5), rtv(ab, "Overload.block_volume", 1.0));
    let combat = sk(ab, "CombatAoe");
    vec![
        Some(Ability {
            spawn: spawn_fn(move |bt, e, _a| {
                bt.units[e].eprofile.no_attack = true;
                let v = if resist > 0.0 { crate::jsmath::min(1.0, resist) } else { 0.5 };
                // 矩兽 comes alone: level_act3autochess_h07_11 / _s name no 后兽 (enemyDbRefs, waves, branches). Spawning one here
                // (from the handbook link only) gave the field its 【自化】: every escort it touched hit all allies (全场) + 1 LP.
                bt.apply_status(e, "resist", crate::sim::status::StatusOpts { source: Some(e), value: Some(v), ..Default::default() });
            }),
            tick: tick_fn(move |bt, e, a, dt| {
                // no hp_ratio key on this record: overload once below half health [ASSUMED]
                if !a.getb("over") && bt.units[e].hp_ratio() < 0.5 {
                    a.set("over", true.into());
                    let mut bs = BuffSpec::new("reg:overload"); bs.persist = true; bs.visible = true; bs.mods = Some(vec![("moveMul".into(), o_move), ("atkPct".into(), o_atk)]); bt.add_buff(e, bs);
                    // SH_REAL_FIXES=beast: 【非命】 "自身占用阻挡数、攻击力与移动速度提升" — Overload.block_volume is added (最终攻势
                    // h07_11's weight 2 under SH_DEV_FIXES=matrix → 3; 1 → 2 without it). Off = the remake's assignment (→ 1).
                    let w0 = bt.units[e].block_weight;
                    if crate::realfix::on(crate::realfix::BEAST) { bt.units[e].block_weight += o_block; } else { bt.units[e].block_weight = o_block; }
                    if crate::realfix::trace_on() { let (w1, hr) = (bt.units[e].block_weight, bt.units[e].hp_ratio()); crate::realfix::trace(bt, json!({ "k": "beastOverload", "fix": crate::realfix::on(crate::realfix::BEAST), "before": w0, "after": w1, "hpRatio": hr })); }
                }
                let t = a.getn("tram") + dt;
                if t + 1e-9 < tram_iv { a.set("tram", t.into()); return; }
                a.set("tram", 0.0.into());
                let (x, y) = (bt.units[e].x, bt.units[e].y);
                for u in area_allies(bt, e, x, y, tram_r) { let atk = bt.units[e].s().atk; hurt(bt, e, u, atk * tram_s, "phys"); }
            }),
            hit_in: ab_fn(move |c, bt, e, _a| {
                // SH_REAL_FIXES=beast: 【明力】 "受到的物理与法术伤害大幅降低" — true damage passes uncut. Off = every type cut.
                let other = c.info.as_ref().map(|d| { let t = &d.borrow().typ; t != "phys" && t != "arts" }).unwrap_or(false);
                let pass = other && crate::realfix::on(crate::realfix::BEAST);
                let stopped = bt.units[e].blocked_by.is_some() || bt.units[e].s().flags.has("noMove") || bt.units[e].route.wait_left.map(|w| w > 0.0).unwrap_or(false);
                let dr = if stopped { low } else { high };
                if other && crate::realfix::trace_on() {
                    let (typ, amt) = c.info.as_ref().map(|d| (d.borrow().typ.clone(), d.borrow().amount)).unwrap_or_default();
                    crate::realfix::trace(bt, json!({ "k": "beastHit", "fix": pass, "typ": typ, "amount": amt, "cut": if pass { 0.0 } else { dr } }));
                }
                if pass { return false; }
                if let Some(d) = &c.info { d.borrow_mut().mul *= crate::jsmath::max(0.0, 1.0 - dr); }
                false
            }),
            death: ab_fn(move |_c, bt, e, _a| {
                for u in allies_all(bt) { if bt.units[u].alive { let atk = bt.units[e].s().atk; hurt_with(bt, e, u, atk * love, "phys", true, &[]); } }
                for o in alive_enemies(bt) {
                    if !bt.units[o].alive || o == e || bt.units[o].def_id == TAIL { continue; }
                    bt.units[o].counted = false; bt.units[o].in_total = false;
                    bt.kill(o, None);
                }
                false
            }),
            ..Default::default()
        }),
        timed_c(combat.as_ref(), {
            let s = combat.clone();
            fire(move |bt, e| {
                let r = skb(s.as_ref(), "range_radius", 1.6);
                let scale = skb(s.as_ref(), "combat_atk_scale", 2.0);
                let (x, y) = (bt.units[e].x, bt.units[e].y);
                for u in area_allies(bt, e, x, y, r) { let atk = bt.units[e].s().atk; hurt(bt, e, u, atk * scale, "phys"); }
            })
        }, false, cond(|bt, e| bt.units[e].blocked_by.is_some())),
    ]
}

/// aimAt(unit, y, x): the current leg heads for (y, x)
fn aim_at(b: &mut Battle, u: UId, y: f64, x: f64) {
    let rt = &mut b.units[u].route;
    if rt.legs.is_empty() { return; }
    let i = rt.leg_idx.min(rt.legs.len() - 1);
    let (r, c) = (crate::jsmath::round(y), crate::jsmath::round(x));
    let l = &rt.legs[i];
    if l.t == "move" && l.r == r && l.c == c { return; }
    let fin = i == rt.legs.len() - 1;
    rt.legs[i] = crate::sim::ai::Leg { t: "move", r, c, time: 0.0, fin };
    rt.pts = None;
}

fn enter_form2(b: &mut Battle, e: UId) {
    if mem_b(b, e, "regForm2") { return; }
    b.units[e].mem.insert("regForm2".into(), json!(true));
    b.remove_buff_key(e, "reg:untarget");
    let (x, y) = (b.units[e].x, b.units[e].y);
    for o in alive_enemies(b) { if o != e { aim_at(b, o, y, x); } }
}

fn kit_tail(ab: &EnemyAb) -> Vec<Option<Ability>> {
    let radius = rtv(ab, "ReturnToDust.range_radius", 1.5);
    let atk_step = rtv(ab, "ReturnToDust.atk", 0.2);
    let max_stack = rtv(ab, "ReturnToDust.max_stack_cnt", 20.0);
    let arts_scale = rtv(ab, "ReturnToDust.atk_scale", 0.5);
    let life = rtv(ab, "ReturnToDust.life_value", 1.0);
    let level_iv = rtv(ab, "LevelUp.interval", 500.0);
    let (blink, punish, doom) = (sk(ab, "Blink"), sk(ab, "Punishment"), sk(ab, "GlobalDoom"));
    let touched: Rc<RefCell<Vec<u32>>> = Rc::new(RefCell::new(vec![]));
    vec![
        Some(Ability {
            spawn: spawn_fn(|bt, e, _a| {
                bt.units[e].eprofile.no_attack = true;
                let mut bs = BuffSpec::new("reg:untarget"); bs.persist = true; bs.flags = Some(Flags::of(&["untargetable"])); bt.add_buff(e, bs);
                watch_deaths(bt, e);
            }),
            tick: tick_fn(move |bt, e, a, dt| {
                let lv = a.getn("level") + dt; a.set("level", lv.into());
                if !mem_b(bt, e, "regForm2") && lv + 1e-9 >= level_iv { enter_form2(bt, e); }
                let (x, y) = (bt.units[e].x, bt.units[e].y);
                for o in bt.enemies_in_radius(x, y, radius, false) {
                    let id = bt.units[o].id;
                    if !bt.units[o].alive || o == e || bt.units[o].def_id == BEAST || touched.borrow().contains(&id) { continue; }
                    touched.borrow_mut().push(id);
                    bt.units[o].counted = false; bt.units[o].in_total = false; bt.units[o].lpr = 0.0;
                    bt.leak(o);
                    if life > 0.0 { lp_loss(bt, life, "returnToDust", Some(e)); }
                    // 全场: every ally, hidden ones included [ASSUMED]
                    for u in allies_all(bt) { if bt.units[u].alive { let atk = bt.units[e].s().atk; hurt_with(bt, e, u, atk * arts_scale, "arts", true, &[]); } }
                    let n = crate::jsmath::min(max_stack, a.getn("stacks") + 1.0); a.set("stacks", n.into());
                    let mut bs = BuffSpec::new("reg:dust"); bs.persist = true; bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("atkPct".into(), atk_step * n)]); bt.add_buff(e, bs);
                }
            }),
            other_death: ab_fn(|c, bt, e, _a| { if let Some(u) = c.unit { if bt.units[u].def_id == BEAST { enter_form2(bt, e); } } false }),
            ..Default::default()
        }),
        timed(blink.as_ref(), { let s = blink.clone(); fire(move |bt, e| tail_blink(bt, e, s.as_ref())) }, false),
        timed(punish.as_ref(), { let s = punish.clone(); fire(move |bt, e| tail_punish(bt, e, s.as_ref())) }, false),
        timed(doom.as_ref(), {
            let s = doom.clone();
            fire(move |bt, e| {
                let loss = skb(s.as_ref(), "value", -50.0).abs();
                if loss > 0.0 { lp_loss(bt, loss, "globalDoom", Some(e)); }
                bt.units[e].counted = false; bt.units[e].in_total = false;
                bt.kill(e, None);
            })
        }, false),
    ]
}

fn tail_blink(b: &mut Battle, e: UId, s: Option<&Value>) {
    let from_x = b.units[e].x;
    if blink_forward(b, e, BLINK_DIST).is_none() { return; }
    let dx = sign(b.units[e].x - from_x);
    let ally_dur = skb(s, "enemy_dyjsww_blink_buff[ally].duration", 30.0);
    let enemy_dur = skb(s, "enemy_dyjsww_blink_buff[enemy].duration", 30.0);
    let ally_aspd = skb(s, "enemy_dyjsww_blink_buff[ally].attack_speed", -50.0);
    let enemy_move = skb(s, "enemy_dyjsww_blink_buff[enemy].move_speed", 2.0);
    if dx == 0.0 { return; }
    for u in allies_all(b) {
        let hv = match b.units[u].dir { crate::game::Dir::Right => 1.0, crate::game::Dir::Left => -1.0, _ => 0.0 };
        if hv != 0.0 && sign(hv) == -dx {
            let mut bs = BuffSpec::new("enemy_dyjsww_blink_buff[ally]"); bs.duration = Some(ally_dur); bs.mods = Some(vec![("aspd".into(), ally_aspd)]); b.add_buff(u, bs);
        }
    }
    for o in alive_enemies(b) {
        if o == e || b.units[o].def_id == BEAST { continue; }
        let rt = &b.units[o].route;
        let sg = match rt.legs.get(rt.leg_idx) { Some(l) if leg_pos(l) => sign(l.c - b.units[o].x), _ => 0.0 };
        if sg == dx {
            let mut bs = BuffSpec::new("enemy_dyjsww_blink_buff[enemy]"); bs.duration = Some(enemy_dur); bs.mods = Some(vec![("moveMul".into(), enemy_move)]); b.add_buff(o, bs);
        }
    }
}

fn tail_punish(b: &mut Battle, e: UId, s: Option<&Value>) {
    let mut best: Option<(UId, f64)> = None;
    for u in allies_all(b) {
        if (b.units[u].y - b.units[e].y).abs() >= 0.5 { continue; }
        let d = (b.units[u].x - b.units[e].x).abs();
        let better = match best { None => true, Some((o, bd)) => d < bd || (d == bd && b.units[u].id < b.units[o].id) };
        if better { best = Some((u, d)); }
    }
    let best = match best { Some(x) => x.0, None => return };
    let amount = b.units[e].s().atk * skb(s, "atk_scale", 1.0);
    let (x, y) = (b.units[best].x, b.units[best].y);
    let hit = area_allies(b, e, x, y, PUNISH_RADIUS);
    let list: Vec<UId> = if b.units[best].alive { std::iter::once(best).chain(hit.into_iter().filter(|&u| u != best)).collect() } else { hit };
    for u in list { hurt(b, e, u, amount, "arts"); }
}
