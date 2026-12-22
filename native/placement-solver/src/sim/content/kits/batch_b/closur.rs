//! op-closur.js — 可露希尔 (char_4228_closur): S3 (bot loadout: gradual DP, 迟钝 stacks, +1 target every 9 attacks, her
//! 援军's ranges and the tiles of the enemies they block as extra range); talents 精准投放 (the 指挥中心 token, its 战术点形态)
//! / 极限调度 (【罗德岛】 ATK); trait (×atk_scale on an enemy one of her 援军 blocks; no engine 援军); module TAC-X.
use super::{ally_selectable, mods};
use crate::sim::content::kits::{bat_mod, module_bb, num, rec_bb, selected_skill_id, skill_rec, talent_bb, trait_bb, up};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::summons::SpawnOpts;
use crate::sim::unit::*;
use crate::sim::{Battle, COLS, FORCED_EXIT};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;

const S2: &str = "skchr_closur_2";
const S3: &str = "skchr_closur_3";
pub const BASE: &str = "token_10066_closur_ourbase";
const REFRESH_FALLBACK: f64 = 15.0;
const RETRY: f64 = 0.25;
const S3_KEY: &str = "closur:s3";
const RHODES_KEY: &str = "talent:closur:rhodes";
const SLOWDOWN: &str = "slowdown";
const STEP_PER_TICK: i32 = 8;

fn tile_key(r: i32, c: i32) -> i32 { r * COLS + c }
/// steps.js stepOf(key, value, fallback) for an official interval / cost
fn step_of(v: f64) -> f64 { if !(v > 0.0) { return v; } if v < (1.0 / 30.0) / 10.0 { todo!("stepOf below a tenth of a tick"); } v }

/// slowMods(v): 迟钝 — move ×(1 − v), attack interval ×1 / (1 − v)
fn slow_mods() -> crate::sim::status::ValMods {
    Rc::new(|v: Option<f64>| { let v = v.unwrap_or(f64::NAN); Some(vec![("moveMul".into(), crate::jsmath::max(0.0, 1.0 - v)), ("batPct".into(), if v < 0.99 { v / (1.0 - v) } else { 99.0 })]) })
}
/// slowdownStack(battle, unit, e, { step, maxStacks, cap, duration })
fn slowdown_stack(b: &mut Battle, unit: UId, e: UId, step: f64, max_stacks: f64, cap: f64, duration: f64) {
    { let x = &b.units[e]; if !x.alive || x.side != Side::Enemy || x.kind != Kind::Enemy || !(step > 0.0) || !(duration > 0.0) { return; } }
    let key = format!("closurSlow:{}", b.units[unit].id);
    let cur = b.units[e].mem.get(&key).cloned();
    let prev = match &cur { Some(Value::Object(o)) if o.get("until").and_then(|x| x.as_f64()).map(|u| u > b.time + 1e-9).unwrap_or(false) => o.get("n").and_then(|x| x.as_f64()).unwrap_or(0.0), _ => 0.0 };
    let ms = { let f = max_stacks.floor(); if f == 0.0 || f.is_nan() { 1.0 } else { f } };
    let n = crate::jsmath::min(crate::jsmath::max(1.0, ms), prev + 1.0);
    let until = b.time + duration;
    b.units[e].mem.insert(key, json!({ "n": n, "until": until }));
    let v = crate::jsmath::min(if cap > 0.0 { cap } else { f64::INFINITY }, step * n);
    b.apply_strongest(e, SLOWDOWN, duration, v, slow_mods(), Some(unit));
}

/// a skill's DP over time (closur.mem.closurDp)
struct Dp { t: f64, next: f64, given: f64, total: f64, step: f64, iv: f64 }
type DpRef = Rc<RefCell<Option<Dp>>>;
fn dp_tick(b: &mut Battle, unit: UId, dp: &DpRef, dt: f64) {
    let (iv, step) = match dp.borrow().as_ref() { Some(d) => (step_of(d.iv), step_of(d.step)), None => return };
    if !(iv > 0.0) || !(step > 0.0) { return; }
    let mut pays = 0;
    { let mut g = dp.borrow_mut(); let d = g.as_mut().unwrap(); d.t += dt;
      let mut guard = 0;
      while d.t + 1e-9 >= d.next && d.given + step <= d.total + 1e-9 && { guard += 1; guard - 1 < STEP_PER_TICK } { d.given += step; d.next += iv; pays += 1; } }
    let o = b.units[unit].owner_id.clone();
    for _ in 0..pays { b.add_dp(o.as_deref(), step); }
}
fn dp_end(b: &mut Battle, unit: UId, dp: &DpRef, reason: &str) {
    let d = match dp.borrow_mut().take() { Some(d) => d, None => return };
    let rest = d.total - d.given;
    if reason == "duration" && rest > 1e-9 { let o = b.units[unit].owner_id.clone(); b.add_dp(o.as_deref(), rest); }
}

/// reinfOf cache: (battle time, her 援军)
type Reinf = Rc<RefCell<Option<(f64, Vec<UId>)>>>;
fn bases_of(b: &Battle, unit: UId, token: &str) -> Vec<UId> {
    b.ally_units.iter().copied().filter(|&t| { let x = &b.units[t]; x.kind == Kind::Token && x.def_id == token && x.owner_unit == Some(unit) }).collect()
}
fn reinf_of(b: &mut Battle, unit: UId, token: &str, cache: &Reinf) -> Vec<UId> {
    if let Some((t, l)) = cache.borrow().as_ref() { if *t == b.time { return l.clone(); } }
    let mut set: Vec<UId> = vec![];
    for base in bases_of(b, unit, token) {
        if !up(b, base) { continue; }
        if !set.contains(&base) { set.push(base); }
        let keys = b.units[base].range_keys.clone();
        for a in b.ally_units.clone() {
            { let x = &b.units[a]; if !(x.alive && x.deployed) || x.hidden || (x.kind != Kind::Op && x.kind != Kind::Token) { continue; } }
            if !ally_selectable(b, a, unit) || !keys.contains(&tile_key(b.units[a].tile_r, b.units[a].tile_c)) { continue; }
            if !set.contains(&a) { set.push(a); }
        }
    }
    *cache.borrow_mut() = Some((b.time, set.clone()));
    set
}
/// blockedTiles(battle, unit, reinf)
fn blocked_tiles(b: &Battle, reinf: &[UId]) -> Vec<i32> {
    let mut keys = vec![];
    for &r in reinf { for &e in &b.units[r].blocking { if b.units[e].alive && b.units[e].blocked_by == Some(r) { keys.push(tile_key(crate::jsmath::round(b.units[e].y) as i32, crate::jsmath::round(b.units[e].x) as i32)); } } }
    keys
}
fn extra_keys(b: &Battle, u: UId) -> Vec<i32> { b.units[u].mem.get("_extraRangeKeys").and_then(|x| x.as_array()).map(|a| a.iter().map(|k| k.as_i64().unwrap() as i32).collect()).unwrap_or_default() }
/// setExtra(battle, unit, keys): unique, sorted; only when it changed
fn set_extra(b: &mut Battle, unit: UId, keys: Vec<i32>) {
    let cur = extra_keys(b, unit);
    let mut uniq: Vec<i32> = vec![];
    for k in keys { if !uniq.contains(&k) { uniq.push(k); } }
    uniq.sort();
    if uniq == cur { return; }
    b.set_extra_range(unit, if uniq.is_empty() { None } else { Some(uniq) });
}

/// baseKit(owner, def): no attack, 禁疗, the skill's range, its 战术点形态
fn base_kit(owner: UId, def: Option<Rc<crate::sim::defs::OpDef>>) -> Kit {
    let grid = def.as_ref().and_then(|d| d.skill.as_ref().and_then(|s| s.range_grid.clone())).or_else(|| def.as_ref().map(|d| d.range_grid.clone())).unwrap_or_else(|| vec![(0.0, 0.0)]);
    let refresh = num(def.as_ref().and_then(|d| d.talents.iter().find(|t| t.bb.get("interval").map(|x| !x.is_null()).unwrap_or(false))).and_then(|t| t.bb.get("interval")), REFRESH_FALLBACK);
    Kit {
        skill: Some(Rc::new(SkillSpec { kind: Some("passive".into()), targeting: Some(Targeting { range_grid: Some(grid), ..Default::default() }), ..Default::default() })),
        trait_: Some(ProfileOv { no_attack: Some(true), ..Default::default() }),
        install: Some(Rc::new(move |bt: &mut Battle, t: UId| {
            let mut bs = BuffSpec::new("closur:base"); bs.flags = Some(Flags::of(&["noHeal"])); bs.persist = true; bs.allow_dead = true;
            bt.add_buff(t, bs);
            bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(t) || b2.finished { return; }
                let r = c.reason.clone().unwrap_or_default();
                if !(r == "killed" || r == "retreat" || r == FORCED_EXIT) || !up(b2, owner) { return; }
                b2.units[t].removed = false;
                let seq = num(b2.units[t].mem.get("closurTacSeq"), 0.0) + 1.0;
                b2.units[t].mem.insert("closurTacSeq".into(), json!(seq));
                let until = b2.time + refresh;
                b2.units[t].mem.insert("closurTac".into(), json!({ "seq": seq, "until": until }));
                schedule_back(b2, owner, t, seq, refresh);
            }), -10.0, Owner::Unit(t), false);
        })),
        ..Default::default()
    }
}
fn schedule_back(b: &mut Battle, owner: UId, t: UId, seq: f64, delay: f64) {
    b.after(delay, Rc::new(move |b2: &mut Battle, _s: &SchedRef| {
        let tp = b2.units[t].mem.get("closurTac").cloned().filter(|x| !x.is_null());
        if tp.as_ref().and_then(|x| x.get("seq")).and_then(|x| x.as_f64()) != Some(seq) || b2.finished || b2.units[t].alive || b2.units[t].removed { return; }
        if !up(b2, owner) { b2.units[t].mem.insert("closurTac".into(), Value::Null); return; }
        if b2.redeploy(t, true, None, false) { b2.units[t].mem.insert("closurTac".into(), Value::Null); return; }
        schedule_back(b2, owner, t, seq, RETRY);
    }), Owner::Unit(t), false);
}
/// tier3.js tacticalPoint(battle, unit, prefer)
fn tactical_point(b: &mut Battle, unit: UId, prefer: Option<(i32, i32)>) -> Option<(i32, i32)> {
    if let Some((r, c)) = prefer {
        let keys = b.units[unit].base_range_keys.clone().unwrap_or_else(|| b.units[unit].range_keys.clone());
        let free = b.grid.in_rect(r, c) && !b.is_reserved_tile(r, c);
        if free && b.grid.ground_passable(r, c, false) && b.grid.can_stand(r, c, false) && keys.contains(&tile_key(r, c)) { return Some((r, c)); }
    }
    b.find_tactical_point(unit)
}

pub fn closur(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S3) { todo!("closur skill {:?}", sid); }
    let t1 = talent_bb(&chess, 1);
    let hidden = module_bb(&chess);
    let scale = num(trait_bb(&chess).get("atk_scale"), 1.5);
    let guard = num(hidden.get("damage_scale"), 1.0);
    let b2 = rec_bb(skill_rec(&chess, S2).as_ref());
    let b3 = rec_bb(skill_rec(&chess, S3).as_ref());
    let token: Rc<str> = chess.get("talents").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|t| t.is_object() && t.get("tokenKey").and_then(|x| x.as_str()).map(|s| !s.is_empty()).unwrap_or(false)))
        .and_then(|t| t.get("tokenKey")).and_then(|x| x.as_str()).unwrap_or(BASE).into();
    let cache: Reinf = Default::default();
    let dp: DpRef = Default::default();
    let q: Rc<RefCell<Option<(f64, f64)>>> = Default::default(); // closurS3 { attacks, extra }
    let (step, max_stacks, cap, sdur) = (num(b3.get("attack@slow_down"), 0.0), num(b3.get("attack@max_stack_cnt"), 10.0), num(b3.get("attack@slow_down_max"), 0.0), num(b3.get("attack@slow_down_time"), 3.0));
    let (total, dstep, iv) = (num(b3.get("cost_period"), 0.0), num(b3.get("closur_s_3[add_cost_period].cost"), 1.0), num(b3.get("closur_s_3[add_cost_period].interval"), 1.66));
    let (max_trig, trig_cnt) = (num(b3.get("max_trigger_cnt"), 6.0), num(b3.get("attack_trigger_cnt"), 9.0));
    let s3 = SkillSpec {
        kind: Some("duration".into()),
        // S3 前摇 (12-20 S3_WINDUP): the 黄条 on frame 13 of the cast
        windup: Some(crate::sim::skills::CastVal::N(13.0 / 30.0)),
        mods: Some(mods(&[("batPct", bat_mod(b3.get("base_attack_time"), &chess, ""))])),
        attack: Some(ProfileOv { atk_scale: Some(num(b3.get("attack@atk_scale"), 1.0)), on_each_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            if let Some(t) = c.target { slowdown_stack(bt, c.unit, t, step, max_stacks, cap, sdur); }
        })), ..Default::default() }),
        on_start: Some({ let (dp, q) = (dp.clone(), q.clone()); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            *dp.borrow_mut() = Some(Dp { t: 0.0, next: iv, given: 0.0, total, step: dstep, iv });
            *q.borrow_mut() = Some((0.0, 0.0));
            bt.remove_buff_key(c.unit, S3_KEY);
        }) }),
        on_attack: Some({ let q = q.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let extra = { let mut g = q.borrow_mut(); let s = match g.as_mut() { Some(s) => s, None => return }; s.0 += 1.0;
                if s.1 < max_trig && s.0 >= trig_cnt { s.0 = 0.0; s.1 += 1.0; Some(s.1) } else { None } };
            if let Some(x) = extra { let mut bs = BuffSpec::new(S3_KEY); bs.mods = Some(mods(&[("maxTargets", x)])); bs.tags = vec!["skill".into()]; bt.add_buff(c.unit, bs); }
        }) }),
        on_tick: Some({ let (dp, cache, token) = (dp.clone(), cache.clone(), token.clone()); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            dp_tick(bt, unit, &dp, c.dt);
            let reinf = reinf_of(bt, unit, &token, &cache);
            let mut keys = vec![];
            for &r in &reinf {
                let extra = extra_keys(bt, r);
                for &k in &bt.units[r].range_keys { if extra.is_empty() || !extra.contains(&k) { keys.push(k); } }
            }
            keys.extend(blocked_tiles(bt, &reinf));
            set_extra(bt, unit, keys);
        }) }),
        on_end: Some({ let (dp, q) = (dp.clone(), q.clone()); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            dp_end(bt, c.unit, &dp, &c.reason);
            *q.borrow_mut() = None;
            bt.remove_buff_key(c.unit, S3_KEY);
            bt.set_extra_range(c.unit, None);
        }) }),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, None, vec![(S3, s3)]);
    let rhodes_atk = num(t1.get("atk"), 0.0);
    let _ = b2;
    let (cache_t, token_t) = (cache.clone(), token.clone());
    Kit {
        skill,
        trait_: Some(ProfileOv {
            install: Some(Rc::new(|_bt: &mut Battle, _u: UId| {})),
            dmg_mul_fn: Some(Rc::new(move |bt: &mut Battle, unit: UId, target: UId| {
                let bl = bt.units[target].blocked_by;
                match bl { Some(bl) if reinf_of(bt, unit, &token_t, &cache_t).contains(&bl) => scale, _ => 1.0 }
            })),
            ..Default::default()
        }),
        talents: vec![
            { let (cache, token) = (cache.clone(), token.clone()); Rc::new(move |bt: &mut Battle, unit: UId| { // 精准投放
                for t in bases_of(bt, unit, &token) {
                    if bt.units[t].alive || bt.units[t].deployed { continue; }
                    if bt.units[t].kit.is_some() { bt.off_owner(&Owner::Unit(t)); }
                    let d = bt.units[t].def.op_rc();
                    bt.setup_unit_with(t, Some(base_kit(unit, Some(d))));
                }
                let tk = token.clone();
                let summon = move |b2: &mut Battle| {
                    if !up(b2, unit) { return; }
                    let ps = bases_of(b2, unit, &tk);
                    if let Some(&live) = ps.iter().find(|&&t| up(b2, t)) { b2.units[unit].reinforcement = Some(live); return; }
                    if ps.iter().any(|&t| !b2.units[t].alive && !b2.units[t].removed && crate::jsv::truthy(b2.units[t].mem.get("closurTac"))) { return; }
                    if let Some(&w) = ps.iter().find(|&&t| !b2.units[t].alive && !b2.units[t].removed) {
                        if b2.redeploy(w, true, None, false) { b2.units[unit].reinforcement = Some(w); return; }
                    }
                    let board = ps.iter().copied().find(|&t| b2.units[t].uid.is_some());
                    let prefer = board.map(|t| (b2.units[t].home_r, b2.units[t].home_c));
                    let tile = match tactical_point(b2, unit, prefer) { Some(t) => t, None => return };
                    let odef = b2.units[unit].def_id.clone();
                    let def = b2.data.get_token(&tk, Some(&odef));
                    let t = b2.spawn_token_with(unit, &tk, tile.0, tile.1, SpawnOpts { kit: Some(base_kit(unit, def)), ..Default::default() });
                    let t = match t { Some(t) => t, None => return };
                    b2.units[unit].reinforcement = Some(t);
                };
                let tk = token.clone();
                bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let d = match c.unit { Some(d) => d, None => return };
                    if d == unit { b2.units[unit].mem.insert("closurS1Uses".into(), json!(0)); summon(b2); return; }
                    if b2.units[d].kind == Kind::Token && b2.units[d].def_id == *tk && b2.units[d].owner_unit == Some(unit) { b2.units[unit].reinforcement = Some(d); }
                }), 0.0, Owner::Unit(unit), false);
                let tk = token.clone();
                bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.unit != Some(unit) { return; }
                    for t in bases_of(b2, unit, &tk) {
                        if b2.units[t].alive { b2.retreat(t, "expired", true, false); }
                        else if crate::jsv::truthy(b2.units[t].mem.get("closurTac")) { b2.units[t].mem.insert("closurTac".into(), Value::Null); }
                    }
                    b2.units[unit].reinforcement = None;
                }), 0.0, Owner::Unit(unit), false);
                if guard != 1.0 {
                    let (cache, tk) = (cache.clone(), token.clone());
                    bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                        let (tg, src) = match (c.target, c.source) { (Some(t), Some(s)) => (t, s), _ => return };
                        if b2.units[src].side != Side::Enemy || b2.units[src].blocked_by != Some(tg) || !up(b2, unit) || !reinf_of(b2, unit, &tk, &cache).contains(&tg) { return; }
                        if let Some(d) = &c.info { d.borrow_mut().mul *= guard; }
                    }), 0.0, Owner::Unit(unit), false);
                }
                if bt.units[unit].skill.as_ref().map(|s| s.id == S2).unwrap_or(false) { todo!("closur S2 cost return"); }
            }) },
            Rc::new(move |bt: &mut Battle, unit: UId| { // 极限调度: 【罗德岛】 operators ATK +atk (takeMax across the deck, every player)
                let atk = rhodes_atk;
                if !(atk > 0.0) { return; }
                let give: Rc<dyn Fn(&mut Battle)> = Rc::new(move |b2: &mut Battle| {
                    let v = crate::jsmath::max(rhodes_max(b2), atk);
                    b2.ext.insert("closurRhodesAtk", Rc::new(v));
                    for a in b2.ally_units.clone() { grant_rhodes(b2, a, v, Some(unit)); }
                });
                if bt.started { give(bt); } else { bt.on("battleStart", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| give(b2)), 0.0, Owner::Unit(unit), false); }
            }),
        ],
        ..Default::default()
    }
}

fn rhodes_max(b: &Battle) -> f64 { b.ext.get("closurRhodesAtk").and_then(|x| x.clone().downcast::<f64>().ok()).map(|x| *x).unwrap_or(0.0) }
fn nation_of(d: &crate::sim::defs::OpDef) -> String {
    d.raw.get("nationId").filter(|v| !v.is_null()).or(d.v.get("nationId")).and_then(|v| v.as_str()).unwrap_or("").to_string()
}
/// grantRhodes(battle, unit, atk, source)
fn grant_rhodes(b: &mut Battle, a: UId, atk: f64, source: Option<UId>) {
    if b.units[a].kind != Kind::Op || !(atk > 0.0) { return; }
    if nation_of(&b.units[a].def.op()) != "rhodes" { return; }
    if let Some(cur) = b.units[a].find_buff(RHODES_KEY) { if num(cur.borrow().data.get("v"), 0.0) >= atk { return; } }
    let mut bs = BuffSpec::new(RHODES_KEY); bs.mods = Some(mods(&[("atkPct", atk)])); bs.persist = true; bs.allow_dead = true; bs.source = source; bs.tags = vec!["talent".into()];
    bs.data.insert("v".into(), json!(atk));
    b.add_buff(a, bs);
}
const CLOSUR_CHAR_ID: &str = "char_4228_closur";
fn closur_atk_from_def(d: Option<&crate::sim::defs::OpDef>) -> f64 {
    match d { Some(d) if d.char_id.as_deref() == Some(CLOSUR_CHAR_ID) => num(talent_bb(&d.raw, 1).get("atk"), 0.0), _ => 0.0 }
}
/// installClosurDeckBuff(battle) (12-20): 可露希尔 on any board, any bench or carried by a co-op teammate grants the
/// 【罗德岛】 ATK bonus (client deck buff, takeMax) — the board's operators and the deck entries
pub fn install_deck_buff(b: &mut Battle) {
    let apply: Rc<dyn Fn(&mut Battle)> = Rc::new(|b2: &mut Battle| {
        let mut max_atk = 0.0f64;
        for &u in &b2.ally_units { if b2.units[u].kind != Kind::Op { continue; } let a = closur_atk_from_def(Some(&b2.units[u].def.op())); if a > max_atk { max_atk = a; } }
        let mut entries: Vec<Value> = vec![];
        for p in &b2.players {
            if let Some(a) = p.input.get("bench").and_then(|x| x.as_array()) { entries.extend(a.iter().cloned()); }
            if let Some(a) = p.input.get("contentInfo").and_then(|x| x.get("deckCarriers")).and_then(|x| x.as_array()) { entries.extend(a.iter().cloned()); }
        }
        for e in entries {
            let id = match e.get("chessId").and_then(|x| x.as_str()) { Some(x) => x.to_string(), None => continue };
            let d = b2.data.get_chess(&id, e.get("skillIndex").and_then(|x| x.as_i64()), e.get("moduleId").and_then(|x| x.as_str()));
            let a = closur_atk_from_def(d.as_deref());
            if a > max_atk { max_atk = a; }
        }
        if !(max_atk > 0.0) { return; }
        let v = crate::jsmath::max(rhodes_max(b2), max_atk);
        b2.ext.insert("closurRhodesAtk", Rc::new(v));
        for a in b2.ally_units.clone() { grant_rhodes(b2, a, v, None); }
    });
    b.on("deploy", Rc::new(|b2: &mut Battle, c: &mut Ctx| { let v = rhodes_max(b2); if v > 0.0 { if let Some(u) = c.unit { grant_rhodes(b2, u, v, None); } } }), 0.0, Owner::None, false);
    if b.started { apply(b); } else { b.on("battleStart", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| apply(b2)), 0.0, Owner::None, false); }
}
