//! kits/ops/chess_char_6_11-mlyss.js — 缪尔赛思 (char_249_mlyss), tier 6 (shared/tier6.js conventions): S3 浅层非熵适应
//! (DP, ATK for her and her 流形, melee copies pull + stun every `interval` s, ranged copies refresh every 流形 and bind),
//! 净水即生命 (流形 copy on its skill start, first-deployment SP, respawn 25 s after a kill, melee steal, ranged split, the
//! 流形 as a content trigger range, the module's damage cut / taunt), 开源节流 (莱茵生命 deploy cost). Her 援军 is her 流形
//! (content/tokens.rs ensureReinforcement + the manifold token kit). S1 / S2 and the module-only parts the V3_1 records
//! never carry (TAC-D erosion rider / burst follow-up, TAC-Y 莱茵生命 SP) are todo.
#![allow(unused_imports)]
use super::*;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::skills::{SkillCtx, SkillSpec, TrigEntry};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// RHINE_REGULATION (this build's data is version data of the 规程 family): 莱茵生命 members
const RHINE: [&str; 7] = ["char_108_silent", "char_128_plosis", "char_202_demkni", "char_249_mlyss", "char_1047_halo2", "char_135_halo", "char_1031_slent2"];
const AROUND8: [(f64, f64); 8] = [(1.0, -1.0), (1.0, 0.0), (1.0, 1.0), (0.0, -1.0), (0.0, 1.0), (-1.0, -1.0), (-1.0, 0.0), (-1.0, 1.0)];
const N4_SIDES: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

fn is_rhine(b: &Battle, u: UId) -> bool { match &b.units[u].def { Def::Op(d) => d.char_id.as_deref().map(|c| RHINE.contains(&c)).unwrap_or(false), _ => false } }
/// tier6 bv(bb, key, d): the exact key, else the first key ending with `.key` / `]key`
fn bv(bb: &Value, key: &str, d: f64) -> f64 {
    if let Some(v) = bb.get(key).and_then(|x| x.as_f64()).filter(|x| x.is_finite()) { return v; }
    if let Some(o) = bb.as_object() {
        for (k, x) in o { if k.ends_with(&format!(".{}", key)) || k.ends_with(&format!("]{}", key)) { if let Some(v) = x.as_f64().filter(|v| v.is_finite()) { return v; } } }
    }
    d
}
/// tokTal(t, key): the first talent blackboard of the token's def with a number under `key`
fn tok_tal(b: &Battle, t: UId, key: &str) -> Value {
    b.units[t].def.op().talents.iter().find(|x| x.bb.get(key).map(|v| v.is_number()).unwrap_or(false)).map(|x| Value::Object(x.bb.clone())).unwrap_or(Value::Object(Default::default()))
}
fn mem_true(b: &Battle, u: UId, k: &str) -> bool { crate::jsv::truthy(b.units[u].mem.get(k)) }
/// t.mem.mlyss?.ranged
fn copy_ranged(b: &Battle, t: UId) -> Option<bool> { b.units[t].mem.get("mlyss").filter(|x| x.is_object()).map(|m| crate::jsv::truthy(m.get("ranged"))) }

struct Pend { r: i32, c: i32, tries: Cell<i64>, timer: RefCell<Option<SchedRef>> }
struct St {
    unit: UId, tok: String, bind_dur: f64, pulse_iv: f64, manifold_mods: Mods, reinf_cut: f64,
    /// unit.mem.mlyssPending / mlyssFirst / mlyssCloneOf / mlyssPulse
    pending: RefCell<Vec<Rc<Pend>>>, first: Cell<bool>, clone_of: Cell<Option<UId>>, pulse: RefCell<Option<SchedRef>>,
}
fn mine(b: &Battle, st: &St, t: UId) -> bool { let x = &b.units[t]; x.kind == Kind::Token && x.def_id == st.tok && x.owner_unit == Some(st.unit) }
/// standing(): her 流形 on the field (split clones aside)
fn standing(b: &Battle, st: &St) -> bool { b.ally_units.iter().any(|&t| mine(b, st, t) && live(b, t) && !mem_true(b, t, "mlyssClone")) }
fn cancel_pending(st: &St) { for p in st.pending.borrow_mut().drain(..) { if let Some(h) = p.timer.borrow().as_ref() { h.borrow_mut().cancelled = true; } } }
fn buff_manifold(b: &mut Battle, st: &St, t: UId, dur: f64) {
    let mut bs = BuffSpec::new("mlyss:s3"); bs.mods = Some(st.manifold_mods.clone()); bs.duration = Some(dur);
    b.add_buff(t, bs);
}

/// pickCopyTarget(battle, owner, t): the nearest (Chebyshev tiles) living operator of her player on the field, not her;
/// ties → higher base ATK → lower id
fn pick_copy_target(b: &Battle, owner: UId, t: UId) -> Option<UId> {
    let mut best: Option<(UId, [f64; 3])> = None;
    for &a in &b.ally_units {
        let x = &b.units[a];
        if x.kind != Kind::Op || !live(b, a) || a == owner || x.owner_id != b.units[owner].owner_id { continue; }
        let s = [((x.tile_r - b.units[t].tile_r).abs()).max((x.tile_c - b.units[t].tile_c).abs()) as f64, -x.base.atk, x.id as f64];
        let less = match &best { None => true, Some((_, bs)) => { let mut l = false; for i in 0..3 { if s[i] < bs[i] { l = true; break; } if s[i] > bs[i] { break; } } l } };
        if less { best = Some((a, s)); }
    }
    best.map(|x| x.0)
}

/// copyInto(battle, t, src, scale, ranged): scale × HP / ATK / DEF / RES, block count, BAT / ASPD, range and damage type
fn copy_into(b: &mut Battle, t: UId, src: UId, scale: f64, ranged: bool) {
    let sb = b.units[src].base.clone();
    {
        let x = &mut b.units[t].base;
        x.max_hp = crate::jsmath::max(1.0, (if sb.max_hp.is_finite() { sb.max_hp } else { x.max_hp }) * scale);
        if sb.atk.is_finite() { x.atk = sb.atk * scale; }
        if sb.def.is_finite() { x.def = sb.def * scale; }
        if sb.res.is_finite() { x.res = sb.res * scale; }
        if sb.block_cnt.is_finite() { x.block_cnt = sb.block_cnt; }
        if sb.bat.is_finite() { x.bat = sb.bat; }
        if sb.aspd.is_finite() { x.aspd = sb.aspd; }
    }
    let rg = b.units[src].range_grid.clone();
    if !rg.is_empty() { b.units[t].range_grid = rg; b.units[t].mem.insert("rangeCopied".into(), json!(true)); }
    let sp = b.units[src].profile.clone();
    if let (Some(p0), Some(sp)) = (b.units[t].profile.clone(), sp) {
        let mut p = (*p0).clone();
        p.attack = if ranged { "ranged".into() } else { "melee".into() };
        // (a 阵法术师 / 轰击术师's instant 'beam' is their every-enemy-in-range shape: the copy fires a plain bolt)
        p.projectile = if ranged { let j = sp.projectile.as_str(); if !j.is_empty() && j != "none" && j != "orb" && j != "beam" { j.to_string() } else { "bolt".into() } } else { "none".into() };
        p.can_hit_fly = if ranged { true } else { sp.can_hit_fly };
        if !(sp.dmg_type == "heal" || sp.dmg_type == "none" || sp.no_attack || sp.no_attack_unless_skill) { p.dmg_type = sp.dmg_type.clone(); }
        p.heal = None;
        p.no_attack = false;
        p.no_attack_unless_skill = false;
        b.units[t].profile = Some(Rc::new(p));
    }
    b.remove_buff_key(t, "mlyss:stolen");
    let from = b.units[src].id;
    b.units[t].mem.insert("mlyss".into(), json!({ "ranged": ranged, "from": from, "stolenAtk": 0.0, "stolenDef": 0.0, "attacks": 0.0 })); // "复制后重置"
    b.units[t].mark_dirty();
    let mh = b.units[t].s().max_hp; b.units[t].hp = mh;
    b.refresh_range(t); // the copied grid: current + initial range, trigger keys
}
fn is_ranged(b: &Battle, src: UId) -> bool {
    let pos = &b.units[src].def.op().position;
    if !pos.is_empty() { pos == "RANGED" } else { b.units[src].profile.as_ref().map(|p| p.attack == "ranged").unwrap_or(false) }
}
/// copyNearest(battle, unit, t): copy the nearest operator; nobody to copy: the copy skill ends and stays ready
fn copy_nearest(b: &mut Battle, st: &St, t: UId) {
    let src = match pick_copy_target(b, st.unit, t) {
        Some(s) => s,
        None => {
            if sk_active(b, t) { b.skill_end(t, "noTarget"); let c = b.skill_sp_cost(t); b.skill_gain_sp(t, c, "refund", false, false); }
            return;
        }
    };
    let scale = num5(tok_tal(b, t, "scale").get("scale"), 1.0);
    let r = is_ranged(b, src);
    copy_into(b, t, src, scale, r);
}
/// a pending respawn's spawn(): on its tile, only while she is on the field and no 流形 of hers stands; retried every 1 s
fn pend_spawn(b: &mut Battle, st: &Rc<St>, e: &Rc<Pend>) {
    { let mut p = st.pending.borrow_mut(); if let Some(i) = p.iter().position(|x| Rc::ptr_eq(x, e)) { p.remove(i); } }
    if b.finished || !live(b, st.unit) || standing(b, st) { return; }
    let n = e.tries.get(); e.tries.set(n + 1);
    if n > 120 { return; }
    if b.is_reserved_tile(e.r, e.c) || b.spawn_token(st.unit, &st.tok.clone(), e.r, e.c, None).is_none() { // its tile is taken: retry in 1 s
        let (s2, e2) = (st.clone(), e.clone());
        let h = b.after(1.0, Rc::new(move |bt: &mut Battle, _s: &SchedRef| pend_spawn(bt, &s2, &e2)), Owner::Unit(st.unit), false);
        *e.timer.borrow_mut() = Some(h);
        st.pending.borrow_mut().push(e.clone());
    }
}
/// bestTile(battle, tiles): the tile closest to any living visible enemy (the first without one)
fn best_tile(b: &Battle, tiles: &[(i32, i32)]) -> Option<(i32, i32)> {
    if tiles.is_empty() { return None; }
    let en: Vec<UId> = b.enemies.iter().copied().filter(|&e| b.units[e].alive && !b.units[e].hidden).collect();
    if en.is_empty() { return Some(tiles[0]); }
    let (mut best, mut bd) = (tiles[0], f64::INFINITY);
    for &t in tiles {
        let mut d = f64::INFINITY;
        for &e in &en { d = crate::jsmath::min(d, crate::detmath::hypot(b.units[e].x - t.1 as f64, b.units[e].y - t.0 as f64)); }
        if d < bd - 1e-9 { bd = d; best = t; }
    }
    Some(best)
}

pub fn mlyss(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let bb = sel_bb(b, u);
    let sid = selected6(b, u, &chess);
    if sid.as_deref() == Some("skchr_mlyss_1") || sid.as_deref() == Some("skchr_mlyss_2") { todo!("mlyss skill {:?}", sid); }
    let tok: String = d.talents.first().and_then(|t| t.token_key.clone()).filter(|s| !s.is_empty())
        .or_else(|| chess.get("tokens").and_then(|x| x.as_array()).and_then(|a| a.first()).and_then(|x| x.as_str()).map(|s| s.to_string()))
        .unwrap_or_else(|| "token_10030_mlyss_wtrman".into());
    // module talent parts (index −1): TAC-D's burst part (atk_scale) and the merged rest (ep_damage_ratio, sp / sp_other)
    let mod_parts: Vec<Value> = chess.get("talents").and_then(|x| x.as_array()).map(|a| a.iter().filter(|t| t.get("index").and_then(|x| x.as_i64()) == Some(-1) && t.get("bb").map(|x| x.is_object()).unwrap_or(false)).cloned().collect()).unwrap_or_default();
    if !mod_parts.is_empty() { todo!("mlyss module talent parts (TAC-D erosion rider / burst follow-up, TAC-Y 莱茵生命 SP)"); }
    let t1 = tbb(b, u, 1);
    let is_def = on_default_skill(&chess);
    // reinfCut: parseN(chess.trait.moduleDesc, /伤害降低(\d+(?:\.\d+)?)%/, 0) / 100
    let reinf_cut = chess.get("trait").and_then(|t| t.get("moduleDesc")).and_then(|x| x.as_str()).and_then(|s| {
        let i = s.find("伤害降低")? + "伤害降低".len();
        let rest = &s[i..];
        let n: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        if rest[n.len()..].starts_with('%') { n.parse::<f64>().ok() } else { None }
    }).unwrap_or(0.0) / 100.0;
    let pulse_iv = crate::jsmath::max(0.2, bv(&bb, "interval", 2.0));
    let bind_dur = if is_def { bv(&bb, "duration", 1.5) } else { 0.0 };
    let mut manifold_mods: Mods = vec![("atkPct".into(), num5(bb.get("atk"), 0.0))];
    let aspd = num5(bb.get("attack_speed"), 0.0);
    if aspd != 0.0 { manifold_mods.push(("aspd".into(), aspd)); }
    // respawnOf(t): the token talent interval, else the talent text's "N秒后自动刷新", else 25
    let desc0 = d.talents.first().map(|t| t.description.clone()).unwrap_or_default();
    let text_respawn = desc0.find("秒后自动刷新").and_then(|i| { let head = &desc0[..i]; let n: String = head.chars().rev().take_while(|c| c.is_ascii_digit() || *c == '.').collect::<Vec<_>>().into_iter().rev().collect(); n.parse::<f64>().ok() }).unwrap_or(25.0);
    let st = Rc::new(St { unit: u, tok, bind_dur, pulse_iv, manifold_mods, reinf_cut, pending: RefCell::new(vec![]), first: Cell::new(false), clone_of: Cell::new(None), pulse: RefCell::new(None) });
    let cost = num5(bb.get("cost"), 0.0);
    let (s1, s2) = (st.clone(), st.clone());
    let sk = SkillSpec {
        kind: Some("duration".into()),
        mods: Some(vec![("atkPct".into(), num5(bb.get("atk"), 0.0))]),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let oid = bt.units[unit].owner_id.clone();
            bt.add_dp(oid.as_deref(), cost);
            let left = bt.units[unit].skill.as_ref().map(|s| s.time_left).unwrap_or(0.0);
            let mut ranged = false;
            let mine_live: Vec<UId> = bt.ally_units.iter().copied().filter(|&x| mine(bt, &s1, x) && live(bt, x)).collect();
            for &t in &mine_live { buff_manifold(bt, &s1, t, left); if copy_ranged(bt, t) == Some(true) { ranged = true; } }
            if ranged { // 刷新所有流形: heal the living ones, respawn the destroyed ones now
                let again: Vec<UId> = bt.ally_units.iter().copied().filter(|&x| mine(bt, &s1, x) && live(bt, x)).collect();
                for t in again { let mh = bt.units[t].s().max_hp; bt.units[t].hp = mh; }
                let ps: Vec<Rc<Pend>> = s1.pending.borrow_mut().drain(..).collect();
                for p in ps { if let Some(h) = p.timer.borrow().as_ref() { h.borrow_mut().cancelled = true; } pend_spawn(bt, &s1, &p); }
            }
            let s3 = s1.clone();
            let h = bt.every(s1.pulse_iv, Rc::new(move |b2: &mut Battle, _s: &SchedRef| { // melee copies: pull the 8 surrounding tiles + stun blocked units
                if !sk_active(b2, unit) { return; }
                for t in b2.ally_units.clone() {
                    if !mine(b2, &s3, t) || !live(b2, t) || copy_ranged(b2, t) != Some(false) { continue; }
                    let force = num5(b2.units[t].def.op().skill.as_ref().and_then(|s| s.bb.get("force")), 0.0);
                    for e in b2.units_in_grid(t, &AROUND8, Side::Enemy) {
                        if !b2.units[e].alive { continue; }
                        let to = (b2.units[t].x, b2.units[t].y);
                        b2.pull(e, force, to, Some(t), crate::sim::displacement::PULL_STOP_RADIUS);
                    }
                    for e in b2.units[t].blocking.clone() { if b2.units[e].alive { b2.apply_status(e, "stun", StatusOpts { duration: Some(s3.pulse_iv + 0.1), source: Some(unit), ..Default::default() }); } }
                }
            }), Owner::Unit(unit), true);
            *s1.pulse.borrow_mut() = Some(h);
        })),
        on_end: Some(Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| { if let Some(h) = s2.pulse.borrow_mut().take() { h.borrow_mut().cancelled = true; } })),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, Some(sk), vec![]);
    let (cut, first_cost) = (num5(t1.get("cost"), 0.0), num5(t1.get("runtime_cost"), 0.0));
    let st0 = st.clone();
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 净水即生命: 流形 copy / respawn / melee steal / ranged split
                let st = st0.clone();
                if !bt.ext.contains_key("mlyss:robbed") { let m: Rc<RefCell<Vec<(UId, f64, f64)>>> = Rc::new(RefCell::new(vec![])); bt.ext.insert("mlyss:robbed", m); }
                let robbed = bt.ext.get("mlyss:robbed").cloned().and_then(|x| x.downcast::<RefCell<Vec<(UId, f64, f64)>>>().ok()).unwrap();
                let s = st.clone();
                bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let t = match c.unit { Some(t) if mine(b2, &s, t) => t, _ => return };
                    if let Some(origin) = s.clone_of.get() { // a split copy: same stats as its origin, never copies/splits/respawns itself
                        s.clone_of.set(None);
                        b2.units[t].mem.insert("mlyssClone".into(), json!(true));
                        b2.units[t].mem.insert("isClone".into(), json!(true));
                        copy_into(b2, t, origin, 1.0, true);
                        return;
                    }
                    cancel_pending(&s); // a 流形 stands again: no second one later
                    let (r, cc) = (b2.units[t].tile_r, b2.units[t].tile_c);
                    b2.units[t].mem.insert("mlyssHome".into(), json!([r, cc]));
                    let sp = num5(tok_tal(b2, t, "sp").get("sp"), 0.0);
                    if sp > 0.0 && !s.first.get() && b2.units[t].skill.is_some() { b2.skill_gain_sp(t, sp, "talent", false, false); } // elite: first deployment +5 SP
                    s.first.set(true);
                    let (on, left) = match b2.units[unit].skill.as_ref() { Some(k) => (k.active && k.is_timed(), k.time_left), None => (false, 0.0) };
                    if on { buff_manifold(b2, &s, t, left); }
                }), 0.0, Owner::Unit(unit), false);
                let s = st.clone();
                bt.on("skillStart", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if let Some(t) = c.unit { if mine(b2, &s, t) && !mem_true(b2, t, "mlyssClone") { copy_nearest(b2, &s, t); } }
                }), 0.0, Owner::Unit(unit), false);
                // trigger rule MLYSS_WTRMAN: an enemy inside the range of one of her copied 流形 also satisfies it
                if bt.units[unit].skill.is_some() {
                    let s = st.clone();
                    bt.skill_add_trigger_range(unit, Rc::new(move |b2: &mut Battle, _x: UId| {
                        b2.ally_units.iter().copied().filter(|&t| mine(b2, &s, t) && live(b2, t) && b2.units[t].mem.get("mlyss").map(|m| m.is_object()).unwrap_or(false)).map(TrigEntry::Unit).collect()
                    }), false);
                }
                let s = st.clone();
                bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| { // without a dedicated token kit the copy fires once ready
                    for t in b2.ally_units.clone() {
                        if !mine(b2, &s, t) || !live(b2, t) || mem_true(b2, t, "mlyssClone") || !b2.units[t].kit.as_ref().map(|k| k.generic).unwrap_or(false) { continue; }
                        todo!("mlyss 流形 without its token kit (generic)");
                    }
                }), 0.0, Owner::Unit(unit), false);
                // "其被击败后会在25秒后自动刷新": one pending respawn at a time, on its tile
                let s = st.clone();
                bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let t = match c.unit { Some(t) => t, None => return };
                    if t == unit { cancel_pending(&s); return; }
                    if !mine(b2, &s, t) || mem_true(b2, t, "mlyssClone") || c.reason.as_deref() != Some("killed") || !b2.units[t].mem.get("mlyssHome").map(|x| x.is_array()).unwrap_or(false) || standing(b2, &s) { return; }
                    cancel_pending(&s);
                    let home = b2.units[t].mem.get("mlyssHome").cloned().unwrap();
                    let e = Rc::new(Pend { r: home[0].as_i64().unwrap_or(0) as i32, c: home[1].as_i64().unwrap_or(0) as i32, tries: Cell::new(0), timer: RefCell::new(None) });
                    let delay = num5(tok_tal(b2, t, "scale").get("interval"), text_respawn);
                    let (s2, e2) = (s.clone(), e.clone());
                    let h = b2.after(delay, Rc::new(move |b3: &mut Battle, _h: &SchedRef| pend_spawn(b3, &s2, &e2)), Owner::Unit(unit), false);
                    *e.timer.borrow_mut() = Some(h);
                    s.pending.borrow_mut().push(e);
                }), 0.0, Owner::Unit(unit), false);
                let s = st.clone();
                let rb = robbed.clone();
                bt.on("attack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let t = match c.attacker { Some(t) => t, None => return };
                    if !mine(b2, &s, t) || !b2.units[t].mem.get("mlyss").map(|m| m.is_object()).unwrap_or(false) || !live(b2, t) { return; }
                    let tal = tok_tal(b2, t, "steal_atk");
                    let mut m = b2.units[t].mem.get("mlyss").cloned().unwrap();
                    if !crate::jsv::truthy(m.get("ranged")) { // melee copy: 每次攻击偷取敌方10点攻击力与防御力（最高250点）
                        let sa = num5(tal.get("steal_atk"), 0.0); let sd = num5(tal.get("steal_def"), sa);
                        let cap_a = num5(tal.get("steal_atk_max"), f64::INFINITY); let cap_d = num5(tal.get("steal_def_max"), cap_a);
                        let mut changed = false;
                        for e in c.targets.clone() {
                            if !b2.units[e].alive || b2.units[e].side != Side::Enemy { continue; }
                            let (s_a, s_d) = (m["stolenAtk"].as_f64().unwrap_or(0.0), m["stolenDef"].as_f64().unwrap_or(0.0));
                            let ga = crate::jsmath::max(0.0, crate::jsmath::min(sa, cap_a - s_a)); let gd = crate::jsmath::max(0.0, crate::jsmath::min(sd, cap_d - s_d));
                            if !(ga > 0.0 || gd > 0.0) { break; }
                            m["stolenAtk"] = json!(s_a + ga); m["stolenDef"] = json!(s_d + gd);
                            let (ra, rd) = { let mut l = rb.borrow_mut(); match l.iter_mut().find(|x| x.0 == e) { Some(x) => { x.1 += ga; x.2 += gd; (x.1, x.2) } None => { l.push((e, ga, gd)); (ga, gd) } } };
                            let mut bs = BuffSpec::new("mlyss:robbed"); bs.mods = Some(vec![("atkFlat".into(), -ra), ("defFlat".into(), -rd)]); bs.source = Some(t);
                            b2.add_buff(e, bs);
                            changed = true;
                        }
                        b2.units[t].mem.insert("mlyss".into(), m.clone());
                        if changed { let mut bs = BuffSpec::new("mlyss:stolen"); bs.mods = Some(vec![("atkFlat".into(), m["stolenAtk"].as_f64().unwrap_or(0.0)), ("defFlat".into(), m["stolenDef"].as_f64().unwrap_or(0.0))]); b2.add_buff(t, bs); }
                    } else if !mem_true(b2, t, "mlyssClone") { // ranged copy: split every N attacks (the clone lasts `interval` s)
                        let every = crate::jsmath::max(1.0, bv(&tal, "max_stack_cnt", 10.0).floor());
                        let n = m["attacks"].as_f64().unwrap_or(0.0) + 1.0;
                        m["attacks"] = json!(n);
                        b2.units[t].mem.insert("mlyss".into(), m.clone());
                        if n % every != 0.0 { return; }
                        let (tr, tc) = (b2.units[t].tile_r, b2.units[t].tile_c);
                        let tiles: Vec<(i32, i32)> = N4_SIDES.iter().map(|&(dr, dc)| (tr + dr, tc + dc)).filter(|&(r, cc)| b2.grid.in_rect(r, cc) && !b2.is_reserved_tile(r, cc) && b2.grid.can_stand(r, cc, true)).collect();
                        let tile = match best_tile(b2, &tiles) { Some(x) => x, None => return };
                        s.clone_of.set(Some(t));
                        let life = num5(tal.get("interval"), 25.0);
                        let tok = s.tok.clone();
                        b2.spawn_token_with(s.unit, &tok, tile.0, tile.1, crate::sim::summons::SpawnOpts { duration: Some(life), kit: Some(Kit::default()), ..Default::default() });
                        s.clone_of.set(None);
                    }
                }), 0.0, Owner::Unit(unit), false);
                let s = st.clone();
                bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { // S3, ranged copies: attacks bind
                    let t = match c.source { Some(t) => t, None => return };
                    if !mine(b2, &s, t) || copy_ranged(b2, t) != Some(true) || !sk_active(b2, unit) { return; }
                    if !c.info.as_ref().map(|d| d.borrow().is_attack).unwrap_or(false) { return; }
                    let tg = match c.target { Some(x) => x, None => return };
                    if !b2.units[tg].alive || !(s.bind_dur > 0.0) { return; }
                    b2.apply_status(tg, "bind", StatusOpts { duration: Some(s.bind_dur), source: Some(unit), ..Default::default() });
                }), 0.0, Owner::Unit(unit), false);
                let s = st.clone();
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { // module: 援军 / 流形 take less damage from the enemies they block
                    let (t, src) = match (c.target, c.source) { (Some(t), Some(x)) => (t, x), _ => return };
                    if b2.units[src].side != Side::Enemy || b2.units[src].blocked_by != Some(t) { return; }
                    if mine(b2, &s, t) {
                        if !b2.units[t].kit.as_ref().map(|k| k.from_tokens).unwrap_or(false) {
                            let ds = num5(tok_tal(b2, t, "damage_scale").get("damage_scale"), 1.0);
                            if ds > 0.0 && ds < 1.0 { if let Some(dm) = &c.info { dm.borrow_mut().mul *= ds; } }
                        }
                    } else if s.reinf_cut > 0.0 && Some(t) == b2.units[unit].reinforcement { if let Some(dm) = &c.info { dm.borrow_mut().mul *= 1.0 - s.reinf_cut; } }
                }), 0.0, Owner::Unit(unit), false);
                // module 落叶四季: the 流形's taunt_level part on the enemies it blocks
                let s = st.clone();
                bt.every(0.25, Rc::new(move |b2: &mut Battle, _h: &SchedRef| {
                    for t in b2.ally_units.clone() {
                        if !mine(b2, &s, t) || !live(b2, t) || b2.units[t].blocking.is_empty() { continue; }
                        let lv = num5(tok_tal(b2, t, "taunt_level").get("taunt_level"), 0.0);
                        if !(lv > 0.0) { continue; }
                        for e in b2.units[t].blocking.clone() {
                            if b2.units[e].alive { let mut bs = BuffSpec::new("mlyss:exposed"); bs.mods = Some(vec![("taunt".into(), lv)]); bs.duration = Some(0.4); bs.refresh = Some(Refresh::Replace); bs.source = Some(t); b2.add_buff(e, bs); }
                        }
                    }
                }), Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 开源节流: 莱茵生命 ops of the owner cost less DP to redeploy (once per owner)
                let oid = bt.units[unit].owner_id.clone();
                if !bt.ext.contains_key("tier6:rhine") { let m: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(vec![])); bt.ext.insert("tier6:rhine", m); }
                let set = bt.ext.get("tier6:rhine").cloned().and_then(|x| x.downcast::<RefCell<Vec<Option<String>>>>().ok()).unwrap();
                if set.borrow().contains(&oid) { return; }
                set.borrow_mut().push(oid.clone());
                bt.on("battleStart", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                    let mut rh: Vec<UId> = b2.ally_units.iter().copied().filter(|&a| b2.units[a].kind == Kind::Op && b2.units[a].owner_id == oid && is_rhine(b2, a)).collect();
                    rh.sort_by_key(|&a| b2.units[a].deploy_seq);
                    for (i, a) in rh.into_iter().enumerate() {
                        let c = b2.units[a].base.cost + cut + if i == 0 { first_cost } else { 0.0 };
                        b2.units[a].base.cost = crate::jsmath::max(0.0, c);
                    }
                }), 0.0, Owner::None, false);
            }),
        ],
        ..Default::default()
    }
}
