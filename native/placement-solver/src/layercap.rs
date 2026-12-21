//! The battle layer-cap calculator (placement plan step 1, T1). It asks how many bond
//! layers this lineup, laid out like this, could add in this fight, and how many it actually added.
//!
//! **Log (what happened).** With a log attached (`attach`), sim/content/bonds.rs reports every in-battle layer write:
//! - add_layers: the request, the amount after the layerGain hooks (阿米娅's +1 / +2 each), what was written, the reason,
//!   the source unit, and the garrison cap key in effect.
//! - gain_layers: what a cap held back.
//!
//! With no log attached the hooks cost one map lookup. The log registers no battle hooks, so the fight is the same with or
//! without it (checked in the runner).
//!
//! **Bound (what could have happened)**, per IN_BATTLE garrison instance that adds bond layers
//! (sim/content/garrisons.rs view). The cap is the instance's own, after the stack-max raisers. Instances are grouped by
//! their event:
//! - `gar_event_useskill` (开启技能时, 华法琳's grant to the operator in front included): min(cap, n × casts) per target bond.
//!   Casts are bounded from the unit's skill: SP by time is init + rate · T; SP by attack is init + T / interval; then
//!   ÷ the SP cost.
//! - `gar_event_onstart` (部署时) and `gar_event_battlestart`: one trigger, so min(cap, n).
//! - Kills, freezes, sleep / stun, element bursts, deployments in range, being knocked out: no trigger count is modelled
//!   yet, so the bound is the cap (∞ when there is none).
//! - 阿米娅's extra (act3autochess_gar_effect_ex_bond_cnt on the unit that gains): extra × the gain events the unit can have,
//!   uncapped. Events per bond ≤ triggers, and ≤ ceil(cap / n).
//!
//! T is the fight's own length (ticks / steps per second). The bound is therefore an ex-post one: given how long this fight lasted.
//! Layer writes from other reasons (bond effects, kits, items) are listed as other sources without a bound.
//!
//! **Runner.** `sh_env layercap <out.jsonl> <games> <seed0> <net> [threads=8] [seeds=1]` plays games as
//! sh_env fachain does. Lines (`line`):
//! - `fight`: every fight the game itself plays — each normal round's field (`kind` normal), the Final Assault and the
//!   Hidden Core (final / hidden) — with a log (env.rs arms the next live fight; teach.rs attaches).
//! - `prepEnd` / `settle`: the bond layers before and after the prep end (traits that trigger there) and the normal
//!   round's settle (battle gains committed under BOND_LAYER_CAP's room, onBattleResult).
//! - `refight` (seeds > 0): at the FA and HC prep ends, the prep end on a copy, then the board as it stands on `seeds`
//!   own seeds (eval_boss's fight, the LP clock included). seeds = 0: none.
//! Report: stronghold-rl train/gen/layercap_report.py.
use crate::env::{run_game_cap, Shared};
use crate::game::*;
use crate::sim::content::garrisons::{self, GarView};
use crate::sim::Battle;
use crate::teach::{self, Plan, WaveJs};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Write;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// one written (or attempted) layer gain
#[derive(Clone, Debug)]
pub struct GainEv { pub t: f64, pub pid: String, pub bond: String, pub req: f64, pub hook: f64, pub added: f64, pub reason: String, pub src: Option<usize>, pub key: Option<String>, pub cap: f64 }
/// a gain a garrison cap cut (k0 asked, k allowed)
#[derive(Clone, Debug)]
pub struct CapEv { pub t: f64, pub bond: String, pub k0: f64, pub k: f64, pub cap: f64, pub used: f64, pub key: String, pub src: Option<usize> }
#[derive(Default, Debug)]
pub struct Log { pub gains: Vec<GainEv>, pub capped: Vec<CapEv>, pub ev: BTreeMap<String, f64>, pub sp: BTreeMap<(usize, String), f64>, pub casts0: BTreeMap<usize, u64>, pub cost_min: BTreeMap<usize, f64>, cur_key: Option<String>, cur_cap: f64, hook: Option<f64> }

fn log_of(l: &Rc<dyn std::any::Any>) -> Option<&RefCell<Log>> { l.downcast_ref::<RefCell<Log>>() }
/// attach a log to a battle (before its first step)
pub fn attach(b: &mut Battle) -> Rc<dyn std::any::Any> {
    // casts already made before the log (a skill activated on deploy while the battle was built)
    let casts0 = (0..b.units.len()).filter_map(|u| b.units[u].skill.as_ref().map(|s| (u, s.activations))).collect();
    let l: Rc<dyn std::any::Any> = Rc::new(RefCell::new(Log { cur_cap: f64::INFINITY, casts0, ..Default::default() }));
    b.ext.insert("layercap:log", l.clone());
    b.lc_on = true;
    l
}
/// hooks::emit with a log attached: the fight's trigger events, field-wide (every unit, any range) — the ex-post trigger
/// counts of the event-driven garrisons. Keys: kill:enemy / kill:ally (an operator), st:<sleep|stun|freeze|fear>:<enemy|ally>
/// (a new entry, ctx.entered), burst:enemy, deploy:ally, deploy:<u>, death:<u> (knocked out), swap:<u> (dollSwap)
pub fn note_event(b: &Battle, name: &str, c: &crate::sim::hooks::Ctx) {
    use crate::sim::{Kind, Side};
    let l = match b.ext.get("layercap:log") { Some(l) => l, None => return };
    let x = match log_of(l) { Some(x) => x, None => return };
    let side = |u: usize| -> Option<&'static str> { let w = &b.units[u]; if w.side == Side::Enemy { Some("enemy") } else if w.side == Side::Ally && w.kind == Kind::Op { Some("ally") } else { None } };
    let mut keys: Vec<String> = vec![];
    match name {
        "kill" => if let Some(s) = c.victim.and_then(side) { keys.push(format!("kill:{}", s)); },
        "statusApplied" => if c.entered { if let (Some(st), Some(s)) = (c.status.as_deref(), c.target.and_then(side)) { if matches!(st, "sleep" | "stun" | "freeze" | "fear") { keys.push(format!("st:{}:{}", st, s)); } } },
        "elementBurst" => if c.target.and_then(side) == Some("enemy") { keys.push("burst:enemy".into()); },
        "deploy" => if let Some(u) = c.unit { if side(u) == Some("ally") { keys.push("deploy:ally".into()); keys.push(format!("deploy:{}", u)); } },
        "death" => if c.reason.as_deref() == Some("killed") { if let Some(u) = c.unit { keys.push(format!("death:{}", u)); } },
        "dollSwap" => if let Some(u) = c.unit { keys.push(format!("swap:{}", u)); },
        _ => {}
    }
    if keys.is_empty() { return; }
    let mut m = x.borrow_mut();
    for k in keys { *m.ev.entry(k).or_default() += 1.0; }
}

// ---- live fights: the game's own normal / leader fights, logged while a runner collects them on this thread
thread_local! {
    static LIVE: RefCell<Option<Vec<Value>>> = const { RefCell::new(None) };
    static ARMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// start collecting on this thread (the runner, before a game)
pub fn live_begin() { LIVE.with(|v| *v.borrow_mut() = Some(vec![])); }
/// stop and take what was collected
pub fn live_end() -> Vec<Value> { ARMED.with(|a| a.set(false)); LIVE.with(|v| v.borrow_mut().take().unwrap_or_default()) }
pub fn live_on() -> bool { LIVE.with(|v| v.borrow().is_some()) }
/// the env loop arms the next live fight (the round's own normal / leader field); search copies made earlier are never armed
pub fn live_arm() { if live_on() { ARMED.with(|a| a.set(true)); } }
/// a live fight asks once: attach a log when armed (the flag is consumed)
/// (LAYERCAP_NOLOG=1: never attach — the identity check, the game lines must not move)
pub fn live_attach(b: &mut Battle) -> Option<Rc<dyn std::any::Any>> {
    if !ARMED.with(|a| a.replace(false)) { return None; }
    if std::env::var("LAYERCAP_NOLOG").map(|v| v == "1").unwrap_or(false) { return None; }
    Some(attach(b))
}
/// a live fight's line: the analysis plus the round, the kind (normal / final / hidden), the result's layer gains
pub fn live_fight(b: &mut Battle, l: &Rc<dyn std::any::Any>, ticks: usize, g: &Game, kind: &str, pp: &Value, res: &Value) {
    let mut a = analyze(b, l, ticks, "ai_0");
    let o = a.as_object_mut().unwrap();
    o.insert("line".into(), json!("fight")); o.insert("kind".into(), json!(kind)); o.insert("round".into(), json!(g.round));
    o.insert("layerGains".into(), pp.get("layerGains").cloned().unwrap_or(Value::Null));
    o.insert("tempLayerGains".into(), pp.get("tempLayerGains").cloned().unwrap_or(Value::Null));
    o.insert("res".into(), res.clone());
    live_push(a);
}
pub fn live_push(v: Value) { LIVE.with(|x| if let Some(l) = x.borrow_mut().as_mut() { l.push(v); }); }
/// the round's bond layers (every bond with layers or active): [layers, active]
pub fn layers_of(g: &Game) -> Value {
    Value::Object(g.bonds.iter().enumerate().filter_map(|(i, s)| s.map(|s| (i, s))).filter(|(_, s)| s.layers != 0.0 || s.active)
        .map(|(i, s)| (g.d.bonds[i].id.clone(), json!([jn(s.layers), s.active]))).collect())
}
pub fn note_sp(l: &Rc<dyn std::any::Any>, u: usize, reason: &str, amt: f64) { if let Some(x) = log_of(l) { *x.borrow_mut().sp.entry((u, reason.to_string())).or_default() += amt; } }
pub fn note_cost(l: &Rc<dyn std::any::Any>, u: usize, c: f64) { if let Some(x) = log_of(l) { let mut m = x.borrow_mut(); let e = m.cost_min.entry(u).or_insert(f64::INFINITY); if c > 0.0 && c < *e { *e = c; } } }
pub fn note_hook(l: &Rc<dyn std::any::Any>, n: f64) { if let Some(x) = log_of(l) { x.borrow_mut().hook = Some(n); } }
pub fn set_key(l: &Rc<dyn std::any::Any>, key: Option<&str>, cap: f64) { if let Some(x) = log_of(l) { let mut m = x.borrow_mut(); m.cur_key = key.map(|s| s.to_string()); m.cur_cap = cap; } }
#[allow(clippy::too_many_arguments)]
pub fn note_gain(b: &Battle, l: &Rc<dyn std::any::Any>, pid: &str, bond: &str, req: f64, added: f64, reason: &str, src: Option<usize>) {
    if let Some(x) = log_of(l) {
        let mut m = x.borrow_mut();
        let hook = m.hook.take().unwrap_or(req);
        let (key, cap) = (m.cur_key.clone(), m.cur_cap);
        m.gains.push(GainEv { t: b.time, pid: pid.into(), bond: bond.into(), req, hook, added, reason: reason.into(), src, key, cap });
    }
}
#[allow(clippy::too_many_arguments)]
pub fn note_capped(b: &Battle, l: &Rc<dyn std::any::Any>, _pid: &str, bond: &str, k0: f64, k: f64, cap: f64, used: f64, key: &str, src: Option<usize>) {
    if let Some(x) = log_of(l) { x.borrow_mut().capped.push(CapEv { t: b.time, bond: bond.into(), k0, k, cap, used, key: key.into(), src }); }
}

fn bb_num(v: &Value, k: &str) -> Option<f64> { v.get(k).and_then(|x| x.as_f64()) }
fn bb_str<'a>(v: &'a Value, k: &str) -> Option<&'a str> { v.get(k).and_then(|x| x.as_str()) }
fn jn(x: f64) -> Value { if x.is_finite() { teach::jn(x) } else { Value::Null } }

/// the casts the SP this fight gave the unit allows: floor((init + Σ SP gained, every reason) / cost) — the SP log, so
/// rate buffs that grow with the layers, SP from other units' abilities and items all count (None: no skill / no cost)
fn casts_bound(b: &mut Battle, u: usize, log: &Log) -> (Option<f64>, Value) {
    let (aspd, interval, rate) = { let s = b.units[u].s(); (s.aspd, s.interval, s.sp_recovery) };
    let sk = match b.units[u].skill.as_ref() { Some(s) => s, None => return (None, Value::Null) };
    let cost = sk.base_sp_cost * if sk.sp_cost_mul.is_finite() && sk.sp_cost_mul > 0.0 { sk.sp_cost_mul } else { 1.0 };
    let by: Vec<(String, f64)> = log.sp.iter().filter(|((x, _), _)| *x == u).map(|((_, r), v)| (r.clone(), *v)).collect();
    let get = |k: &str| by.iter().filter(|x| x.0 == k).map(|x| x.1).sum::<f64>();
    let gained: f64 = by.iter().filter(|x| !x.0.starts_with('@')).map(|x| x.1).sum();
    let init = if by.iter().any(|x| x.0 == "init") { 0.0 } else { sk.init_sp };
    // SP-paid casts + free activations + charges handed out directly + casts made before the log
    let before = log.casts0.get(&u).copied().unwrap_or(0) as f64;
    // the SP cost can move during the fight (cost cuts that follow the layers): the lowest paid cast's, else the end's
    let cmin = log.cost_min.get(&u).copied().filter(|c| c.is_finite()).map(|c| crate::jsmath::min(c, cost)).unwrap_or(cost);
    let bound = if cmin > 0.0 && !sk.no_skill && sk.kind != "passive" { Some(((init + gained) / cmin + 1e-6).floor() + get("@free") + get("@charge").floor() + before) } else { None };
    let info = json!({ "id": sk.id, "spType": sk.sp_type, "cost": jn(cost), "costMin": jn(cmin), "init": jn(sk.init_sp), "charges": jn(sk.max_charges), "duration": jn(sk.duration), "kind": sk.kind,
                       "manual": sk.manual, "casts": sk.activations, "aspd": jn(aspd), "interval": jn(interval), "spRate": jn(rate),
                       "sp": Value::Object(by.iter().map(|(r, v)| (r.clone(), jn((v * 10.0).round() / 10.0))).collect()), "castBound": bound.map(jn).unwrap_or(Value::Null) });
    (bound, info)
}

/// the analysis of a finished fight: units, garrison instances with bounds and actual gains, totals per bond, checks
pub fn analyze(b: &mut Battle, l: &Rc<dyn std::any::Any>, ticks: usize, pid: &str) -> Value {
    let t = ticks as f64 / b.dt.recip();
    let log = log_of(l).unwrap().borrow();
    let mine: Vec<usize> = b.ally_units.iter().copied().filter(|&u| b.units[u].owner_id.as_deref() == Some(pid) && b.units[u].kind == crate::sim::Kind::Op).collect();
    // units
    let mut units = vec![]; let mut cb: BTreeMap<usize, Option<f64>> = BTreeMap::new();
    for &u in &mine {
        let (bound, sk) = casts_bound(b, u, &log);
        cb.insert(u, bound);
        let bonds: Vec<String> = crate::sim::content::bonds::unit_bonds(b, u);
        let active: Vec<&String> = bonds.iter().filter(|x| crate::sim::content::bonds::bond_active(b, pid, x)).collect();
        units.push(json!({ "u": u, "id": b.units[u].def_id, "name": b.units[u].name, "tile": [b.units[u].tile_r, b.units[u].tile_c], "dir": b.units[u].dir.as_str(),
                           "alive": b.units[u].alive, "bonds": bonds, "active": active, "skill": sk }));
    }
    // 阿米娅's extra on a unit: extra per gain event (instances of act3autochess_gar_effect_ex_bond_cnt sit on the unit that gains)
    let views: Vec<GarView> = garrisons::view(b).into_iter().filter(|v| mine.contains(&v.unit)).collect();
    let n_enemies = b.units.iter().filter(|x| x.side == crate::sim::Side::Enemy).count() as f64;
    let extra_on = |u: usize| -> f64 { views.iter().filter(|v| v.unit == u && v.key == "act3autochess_gar_effect_ex_bond_cnt").map(|v| bb_num(&v.bb, "extra_cnt").unwrap_or(0.0)).sum() };
    let mut insts = vec![];
    let mut bound_by_bond: BTreeMap<String, f64> = BTreeMap::new();
    for v in &views {
        let ev = bb_str(&v.bb_str, "garrison_event_key").unwrap_or(v.key.as_str()).to_string();
        let gtype = bb_str(&v.bb_str, "garrison_type").unwrap_or("");
        if gtype != "garrison_add_bond" { continue; }
        let n = bb_num(&v.bb, "bond_add_count").unwrap_or(0.0).floor();
        let active_of_unit = |u: usize| -> Vec<String> { crate::sim::content::bonds::unit_bonds(b, u).into_iter().filter(|x| crate::sim::content::bonds::bond_active(b, pid, x)).collect() };
        let targets: Vec<String> = match bb_str(&v.bb_str, "bond_type") {
            Some("bond_self") => active_of_unit(v.unit),
            // 佩佩's garrison_237: the operator behind (bond_range_id), its active bonds as it stands at the end
            Some("bond_allinrange") => { let mut t: Vec<String> = garrisons::bond_range_units(b, v.unit, bb_str(&v.bb_str, "bond_range_id")).into_iter().flat_map(|w| active_of_unit(w)).collect(); t.sort(); t.dedup(); t }
            _ => bb_str(&v.bb_str, "bond_id").unwrap_or("").split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty() && crate::sim::content::bonds::bond_active(b, pid, x)).collect(),
        };
        // trigger counts: the unit's own (casts, deployments, knock-outs) or the fight's field-wide events (note_event) —
        // ex post: as if every one of this fight's events had happened in range
        let evc = |k: &str| log.ev.get(k).copied().unwrap_or(0.0);
        let per_n = crate::jsmath::max(1.0, bb_num(&v.bb, "check_cnt").unwrap_or(1.0));
        let trig: Option<f64> = match ev.as_str() {
            "gar_event_useskill" => cb.get(&v.unit).copied().flatten(),
            "gar_event_onstart" => Some(crate::jsmath::max(1.0, evc(&format!("deploy:{}", v.unit)) + evc(&format!("swap:{}", v.unit)))),
            "gar_event_battlestart" => Some(1.0),
            "gar_event_enemykilled_inrange" => Some(evc("kill:enemy")),
            "gar_event_selfkillenemy" => Some(((evc("kill:enemy") + if v.desc.contains("我方干员") { evc("kill:ally") } else { 0.0 }) / per_n).floor()),
            "gar_event_enemy_abflag_inrange" => Some(evc(if bb_num(&v.bb, "check_ab_flag") == Some(33.0) { "st:fear:enemy" } else { "st:freeze:enemy" })),
            "gar_event_allyenemy_sleepstun_inrange" => Some(evc("st:sleep:enemy") + evc("st:stun:enemy") + evc("st:sleep:ally") + evc("st:stun:ally")),
            "gar_event_enemy_epbreak_inrange" => Some(evc("burst:enemy")),
            "gar_event_onstart_inrange" => Some(evc("deploy:ally")),
            "gar_event_selfdead" => Some(evc(&format!("death:{}", v.unit)) + evc(&format!("swap:{}", v.unit))),
            _ => None,
        };
        let cap = if v.cap.is_finite() { v.cap.floor() } else { f64::INFINITY };
        let base_bound = match trig { Some(k) => crate::jsmath::min(cap, n * k), None => cap };
        let ex = extra_on(v.unit);
        let events = match trig { Some(k) => if cap.is_finite() && n > 0.0 { crate::jsmath::min(k, (cap / n).ceil()) } else { k }, None => if cap.is_finite() && n > 0.0 { (cap / n).ceil() } else { f64::INFINITY } };
        let per_bond = base_bound + ex * events;
        // actual: this instance's writes (its cap key), per bond
        let mut act: BTreeMap<String, (f64, f64, usize)> = BTreeMap::new();   // (written, of which hook extra, events)
        for g in log.gains.iter().filter(|g| g.key.as_deref() == Some(v.cap_key.as_str()) && g.src == Some(v.unit)) {
            let e = act.entry(g.bond.clone()).or_default(); e.0 += g.added; e.1 += crate::jsmath::max(0.0, g.hook - g.req); e.2 += 1;
        }
        let held: f64 = log.capped.iter().filter(|c| c.key == v.cap_key && c.src == Some(v.unit)).map(|c| c.k0 - c.k).sum();
        for bd in &targets { *bound_by_bond.entry(bd.clone()).or_default() += per_bond; }
        insts.push(json!({ "u": v.unit, "gid": v.gid, "event": ev, "desc": v.desc, "n": jn(n), "cap": jn(cap), "capKey": v.cap_key, "targets": targets,
            "triggers": trig.map(jn).unwrap_or(Value::Null), "extra": jn(ex), "boundPerBond": jn(per_bond), "heldByCap": jn(held),
            "actual": Value::Object(act.iter().map(|(k, (w, x, e))| (k.clone(), json!([jn(*w), jn(*x), e]))).collect()) }));
    }
    // ---- the layout's alternatives (the lineup bound of the position-dependent effects)
    let name = |u: usize| b.units[u].name.clone();
    let active_of = |u: usize| -> Vec<String> { crate::sim::content::bonds::unit_bonds(b, u).into_iter().filter(|x| crate::sim::content::bonds::bond_active(b, pid, x)).collect() };
    let mut alts = vec![];
    // a granted 开启技能时 trait (华法琳's to the operator in front): what each of the lineup's operators would make of it
    // granted instances: an id some other instance hands out (bbStr give_garrison_id: 华法琳 → garrison_143, 阿米娅 → garrison_235)
    let given: Vec<String> = views.iter().filter_map(|p| bb_str(&p.bb_str, "give_garrison_id").map(|s| s.to_string())).collect();
    for v in views.iter().filter(|v| given.contains(&v.gid) && bb_str(&v.bb_str, "garrison_event_key") == Some("gar_event_useskill") && bb_str(&v.bb_str, "garrison_type") == Some("garrison_add_bond")) {
        let n = bb_num(&v.bb, "bond_add_count").unwrap_or(0.0).floor();
        let base_cap = bb_num(&v.bb, "max_add_count_per_battle").unwrap_or(f64::INFINITY);
        let val = |w: usize| -> f64 { let c = cb.get(&w).copied().flatten().unwrap_or(0.0); active_of(w).len() as f64 * crate::jsmath::min(base_cap, n * c) };
        let cur = val(v.unit);
        let grantors: Vec<usize> = views.iter().filter(|p| bb_str(&p.bb_str, "give_garrison_id") == Some(v.gid.as_str())).map(|p| p.unit).collect();
        let (best, bv) = mine.iter().filter(|w| !grantors.contains(w)).map(|&w| (w, val(w))).fold((v.unit, cur), |a, x| if x.1 > a.1 + 1e-9 { x } else { a });
        alts.push(json!({ "kind": "grant_useskill", "gid": v.gid, "desc": v.desc, "to": name(v.unit), "cur": jn(cur), "best": name(best), "bestVal": jn(bv), "gain": jn(bv - cur),
                          "all": Value::Object(mine.iter().map(|&w| (format!("{}#{}", name(w), w), jn(val(w)))).collect()) }));
    }
    // 阿米娅's extra (on the operator in front): × that operator's gain events; each operator's events in this fight
    let events = |w: usize| log.gains.iter().filter(|g| g.src == Some(w) && g.key.is_some() && g.added > 0.0).count() as f64;
    for v in views.iter().filter(|v| v.key == "act3autochess_gar_effect_ex_bond_cnt") {
        let e = bb_num(&v.bb, "extra_cnt").unwrap_or(0.0);
        let cur = e * events(v.unit);
        let (best, bv) = mine.iter().map(|&w| (w, e * events(w))).fold((v.unit, cur), |a, x| if x.1 > a.1 + 1e-9 { x } else { a });
        alts.push(json!({ "kind": "extra_per_gain", "gid": v.gid, "desc": v.desc, "to": name(v.unit), "cur": jn(cur), "best": name(best), "bestVal": jn(bv), "gain": jn(bv - cur) }));
    }
    // cap raisers (Mon3tr's 8 cells, 凛御银灰's self + front, …): what each operator's capped instances would add under the raise
    for v in views.iter().filter(|v| v.key == "act3autochess_gar_effect_bondstackmax") {
        let (fac, flat) = (bb_num(&v.bb, "max_factor"), bb_num(&v.bb, "max_add"));
        let gain_if = |w: usize| -> f64 {
            insts.iter().filter(|i| i["u"].as_u64() == Some(w as u64)).map(|i| {
                let cap = i["cap"].as_f64().unwrap_or(f64::INFINITY); let held = i["heldByCap"].as_f64().unwrap_or(0.0);
                if !cap.is_finite() || held <= 0.0 { return 0.0; }
                let raised = match (fac, flat) { (Some(f), _) => (cap * (1.0 + f)).floor(), (None, Some(a)) => cap + a, _ => cap };
                crate::jsmath::min(held, raised - cap) * i["targets"].as_array().map(|a| a.len().max(1)).unwrap_or(1) as f64
            }).sum()
        };
        // only the operators its bond filters accept; those it reaches already have the raise in their cap (their cut
        // requests are what is left after it). The gain: its free reach slots filled with the operators that cut most.
        let (eligible, reached, slots) = garrisons::stack_max_reach(b, v.unit, &v.gid).unwrap_or((mine.clone(), vec![], 0));
        let mut per: Vec<(usize, f64)> = eligible.iter().filter(|w| !reached.contains(w)).map(|&w| (w, gain_if(w))).filter(|x| x.1 > 0.0).collect();
        per.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
        let free = slots.saturating_sub(reached.len());
        let gain: f64 = per.iter().take(free).map(|x| x.1).sum();
        alts.push(json!({ "kind": "cap_raise", "gid": v.gid, "desc": v.desc, "from": name(v.unit), "factor": fac.map(jn).unwrap_or(Value::Null), "flat": flat.map(jn).unwrap_or(Value::Null),
                          "reached": reached.iter().map(|&w| name(w)).collect::<Vec<_>>(), "slots": slots, "gain": jn(gain), "cur": 0,
                          "held": Value::Array(per.iter().map(|(w, g)| json!([name(*w), jn(*g)])).collect()) }));
    }
    // totals per bond: all writes, garrison writes, others
    let mut tot: BTreeMap<String, (f64, f64)> = BTreeMap::new();   // (garrison, other)
    let mut other: BTreeMap<String, f64> = BTreeMap::new();
    for g in log.gains.iter().filter(|g| g.pid == pid) {
        let e = tot.entry(g.bond.clone()).or_default();
        if g.key.is_some() { e.0 += g.added; } else { e.1 += g.added; *other.entry(format!("{}:{}", g.reason, g.src.map(|u| b.units[u].def_id.clone()).unwrap_or_default())).or_default() += g.added; }
    }
    let over: Vec<Value> = insts.iter().filter_map(|i| {
        let bound = i["boundPerBond"].as_f64().unwrap_or(f64::INFINITY);
        let worst = i["actual"].as_object().map(|o| o.values().map(|x| x[0].as_f64().unwrap_or(0.0)).fold(0.0, f64::max)).unwrap_or(0.0);
        if worst > bound + 1e-9 { Some(json!({ "gid": i["gid"], "u": i["u"], "bound": i["boundPerBond"], "actual": worst })) } else { None }
    }).collect();
    let cast_over: Vec<Value> = units.iter().filter(|x| { let c = x["skill"]["casts"].as_f64().unwrap_or(0.0); x["skill"]["castBound"].as_f64().map(|bd| c > bd).unwrap_or(false) })
        .map(|x| json!({ "u": x["u"], "id": x["id"], "casts": x["skill"]["casts"], "bound": x["skill"]["castBound"] })).collect();
    json!({ "T": jn(t), "enemies": jn(n_enemies), "events": Value::Object(log.ev.iter().map(|(k, v)| (k.clone(), jn(*v))).collect()), "units": units, "insts": insts,
        "byBond": Value::Object(tot.iter().map(|(k, (gw, ow))| (k.clone(), json!({ "garrison": jn(*gw), "other": jn(*ow), "bound": jn(bound_by_bond.get(k).copied().unwrap_or(0.0)) }))).collect()),
        "other": Value::Object(other.into_iter().map(|(k, v)| (k, jn(v))).collect()), "capped": log.capped.len(), "over": over, "castOver": cast_over, "alts": alts })
}

/// eval_boss's fight for one seed with a log attached: (res row [share, killed, s, layers, temp], the result's per-bond
/// layerGains, the analysis)
/// skillIndex overrides in a battle spec: every unit object whose chessId starts with a key gets that skill (a mechanics
/// check with another loadout than the tables', e.g. 空弦 S1)
fn patch_skills(v: &mut Value, over: &BTreeMap<String, i64>) {
    match v {
        Value::Object(o) => {
            let hit = o.get("chessId").and_then(|x| x.as_str()).and_then(|c| over.iter().find(|(k, _)| c.starts_with(k.as_str())).map(|(_, s)| *s));
            if let Some(sk) = hit { o.insert("skillIndex".into(), json!(sk)); }
            for x in o.values_mut() { patch_skills(x, over); }
        }
        Value::Array(a) => for x in a.iter_mut() { patch_skills(x, over); },
        _ => {}
    }
}

pub fn boss_fight(g: &mut Game, sim: &teach::SimCtx, wave: &WaveJs, plan: &Plan, seed: u32, hidden: bool) -> (Value, Value) { boss_fight_with(g, sim, wave, plan, seed, hidden, &BTreeMap::new()) }
pub fn boss_fight_with(g: &mut Game, sim: &teach::SimCtx, wave: &WaveJs, plan: &Plan, seed: u32, hidden: bool, skills: &BTreeMap<String, i64>) -> (Value, Value) {
    let br = sim.data.raw["game"]["bossRules"].clone();
    let lt = br["levelTime"].get(g.round.to_string()).and_then(|x| x.as_f64()).filter(|x| *x != 0.0 && !x.is_nan());
    let after = lt.unwrap_or(br["overtimeAfterReal"].as_f64().unwrap());
    let (ts, drain) = (teach::boss_time_scale(&br, g.d.is_solo()), br["overtimeDrainReal"].as_f64().unwrap());
    let due = |gt: f64| { let over = gt / ts - after; if over >= 1.0 { over.floor() * drain } else { 0.0 } };
    let lp0 = crate::jsmath::max(1.0, g.lp);
    let mut spec = teach::boss_candidate_opts(g, sim, wave, plan, hidden);
    let pool_hp = spec["boss"]["poolHp"].as_f64().unwrap();
    spec["seed"] = json!(seed);
    spec["flags"]["layerGainsEnabled"] = json!(true);
    if !skills.is_empty() { patch_skills(&mut spec, skills); }
    let mut b = Battle::with_pool(sim.data.clone(), &spec, seed, "rb:ai_0", Some(crate::sim::boss::BossPool::shared(pool_hp)));
    // LAYERCAP_NOLOG=1: the same fight without the log (the identity check: the results must not move)
    let l = if std::env::var("LAYERCAP_NOLOG").map(|v| v == "1").unwrap_or(false) { Rc::new(RefCell::new(Log { cur_cap: f64::INFINITY, ..Default::default() })) as Rc<dyn std::any::Any> } else { attach(&mut b) };
    let lost = Rc::new(std::cell::Cell::new(0.0f64));
    { let lo = lost.clone(); b.on("enemyLeak", Rc::new(move |bt: &mut Battle, c: &mut crate::sim::hooks::Ctx| { if let Some(e) = c.enemy { let r = bt.units[e].lpr; lo.set(lo.get() + if r.is_finite() && r >= 0.0 { r } else { 1.0 }); } }), -1000.0, crate::sim::hooks::Owner::Tag("pdata".into()), false); }
    { let lo = lost.clone(); b.on("lpLoss", Rc::new(move |_bt: &mut Battle, c: &mut crate::sim::hooks::Ctx| { if c.amount > 0.0 { lo.set(lo.get() + c.amount); } }), -1000.0, crate::sim::hooks::Owner::Tag("pdata".into()), false); }
    let hp = |b: &Battle| b.shared_boss.as_ref().map(|p| p.hp()).unwrap_or(0.0);
    let t = teach::step_leader_candidate(&mut b, |sec| lp0 - lost.get() - due(sec));
    let result = match &b.result { Some(r) => r.clone(), None => b.build_result() };
    let pp = result.get("perPlayer").and_then(|x| x.get("ai_0")).cloned().unwrap_or(Value::Null);
    let (h, m) = (hp(&b), b.shared_boss.as_ref().map(|p| p.max_hp()).unwrap_or(1.0));
    let sum = |v: Option<&Value>| v.and_then(|x| x.as_object()).map(|o| o.values().filter_map(|x| x.as_f64()).sum::<f64>()).unwrap_or(0.0);
    let row = json!([jn(crate::jsmath::min(1.0, 1.0 - h / m)), if h <= 0.0 { 1 } else { 0 }, crate::jsmath::round(t as f64 / b.dt.recip()), jn(sum(pp.get("layerGains"))), jn(sum(pp.get("tempLayerGains")))]);
    let mut a = analyze(&mut b, &l, t, "ai_0");
    a["res"] = row; a["layerGains"] = pp.get("layerGains").cloned().unwrap_or(Value::Null);
    (a, pp)
}

pub struct Args { pub out: String, pub games: usize, pub seed0: u32, pub net: String, pub threads: usize, pub seeds: usize }
impl Args {
    pub fn parse(a: &[String]) -> Result<Args, String> {
        let get = |i: usize| a.get(i).cloned();
        let num = |i: usize, d: usize| -> Result<usize, String> { match get(i) { Some(v) => v.parse().map_err(|_| format!("bad number {}", v)), None => Ok(d) } };
        Ok(Args { out: get(0).ok_or("out missing")?, games: num(1, 100)?, seed0: num(2, 9_400_000)? as u32, net: get(3).ok_or("net missing")?, threads: num(4, 8)?.max(1), seeds: num(5, 1)? })
    }
}

fn fight_lines(g: &Game, wave: &WaveJs, hidden: bool, seed: u32, a: &Args) -> Vec<Value> {
    let sim = crate::env::sim_ctx();
    let mut gc = g.clone();
    crate::fachain::prep_end(&mut gc);
    let plan = crate::fachain::board_plan(&gc);
    (0..a.seeds as u32).map(|i| {
        let s = seed.wrapping_mul(7919) ^ (g.round as u32).wrapping_mul(31337) ^ i.wrapping_add(1).wrapping_mul(104729) ^ 0x1A7E_CA95;
        let mut gi = gc.clone();
        let (mut an, _) = boss_fight(&mut gi, &sim, wave, &plan, s, hidden);
        let o = an.as_object_mut().unwrap();
        o.insert("line".into(), json!("refight")); o.insert("seed".into(), json!(seed)); o.insert("fightSeed".into(), json!(s)); o.insert("round".into(), json!(g.round)); o.insert("hidden".into(), json!(hidden));
        // the check that the log saw every write: Σ logged (permanent, garrison + other) per bond vs the result's layerGains
        an
    }).collect()
}

pub fn run(a: Args) {
    let cfg = match crate::fachain::cfg_for(true) { Ok(c) => Arc::new(c), Err(e) => { eprintln!("sh_env layercap: {}", e); std::process::exit(2); } };
    let sh = Arc::new(Shared::load(Some(&a.net)));
    let a = Arc::new(a);
    let out = Arc::new(Mutex::new(std::io::BufWriter::new(std::fs::File::create(&a.out).unwrap_or_else(|e| panic!("{}: {}", a.out, e)))));
    let next = Arc::new(AtomicUsize::new(0));
    let t0 = std::time::Instant::now();
    let hs: Vec<_> = (0..a.threads).map(|i| {
        let (sh, cfg, a, out, next) = (sh.clone(), cfg.clone(), a.clone(), out.clone(), next.clone());
        std::thread::Builder::new().name(format!("layercap{}", i)).stack_size(64 << 20).spawn(move || loop {
            let k = next.fetch_add(1, Ordering::SeqCst);
            if k >= a.games { break; }
            let seed = a.seed0 + k as u32;
            let mut lines: Vec<Value> = vec![];
            live_begin();
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut cb = |g: &Game<'_>, wave: &WaveJs, kind: Option<bool>, _lp: Option<f64>| { if let (Some(h), true) = (kind, a.seeds > 0) { lines.extend(fight_lines(g, wave, h, seed, &a)); } };
                let o = run_game_cap(&sh, &cfg, seed, None, Some(&mut cb));
                // the game's outcome (the identity check: LAYERCAP_NOLOG=1 must give the same lines)
                lines.push(json!({ "line": "game", "seed": seed, "rounds": o.rounds, "fin": o.fin, "real": o.real, "err": o.err, "scores": o.scores.iter().map(|x| json!([x.0, jn(x.1)])).collect::<Vec<_>>() }));
            }));
            // the game's own fights (every normal round, the FA, the HC) and the prep-end / settle ledger, in game order
            for mut v in live_end() { v.as_object_mut().unwrap().insert("seed".into(), json!(seed)); lines.push(v); }
            let mut f = out.lock().unwrap();
            match r {
                Ok(()) => for l in lines { let _ = writeln!(f, "{}", l); },
                Err(e) => { let _ = writeln!(f, "{}", json!({ "seed": seed, "err": e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_else(|| "panic".into()) })); }
            }
            let _ = f.flush();
            if (k + 1) % 10 == 0 { eprintln!("{}/{} {:.0}s", k + 1, a.games, t0.elapsed().as_secs_f64()); }
        }).unwrap()
    }).collect();
    for h in hs { let _ = h.join(); }
    eprintln!("layercap done: {} games, {:.0}s -> {}", a.games, t0.elapsed().as_secs_f64(), a.out);
}

/// `sh_env layercap-board <spec.json> <out.jsonl>`: a hand-made board in a real game's Final Assault (the mechanics check
/// of the review page). Spec: {"net", "seed": the game whose FA state is the base (its layers, bonds' starting layers,
/// wave), "board": [[chess id, "r,c", "UP|RIGHT|DOWN|LEFT", [item ids…]], …], "seeds": n}. The board replaces the FA board
/// on a copy; then recompute, the prep end, and the fight on n own seeds with the log. One line per seed, with the bonds
/// as they fight (count, active, tier, layers).
pub fn board_run(spec_path: &str, out_path: &str) {
    let spec: Value = serde_json::from_str(&std::fs::read_to_string(spec_path).unwrap_or_else(|e| panic!("{}: {}", spec_path, e))).expect("spec: bad JSON");
    let cfg = crate::fachain::cfg_for(true).unwrap_or_else(|e| { eprintln!("sh_env layercap-board: {}", e); std::process::exit(2) });
    let net = spec["net"].as_str().expect("spec.net").to_string();
    let seed = spec["seed"].as_u64().unwrap_or(9_400_000) as u32;
    let n = spec["seeds"].as_u64().unwrap_or(4) as u32;
    let skills: BTreeMap<String, i64> = spec.get("skills").and_then(|x| x.as_object()).map(|o| o.iter().filter_map(|(k, v)| v.as_i64().map(|s| (k.clone(), s))).collect()).unwrap_or_default();
    let sh = Shared::load(Some(&net));
    let mut lines: Vec<Value> = vec![];
    {
        let mut cb = |g: &Game<'_>, wave: &WaveJs, kind: Option<bool>, _lp: Option<f64>| {
            if kind != Some(false) || !lines.is_empty() { return; }
            let sim = crate::env::sim_ctx();
            let mut gc = g.clone();
            // spec.keep: the game's own FA board stays and the spec's pieces replace whatever stands on their tiles
            let base: Vec<Value> = gc.board.v.iter().map(|(k, p)| json!([gc.d.ch(p.id).id, gc.d.ch(p.id).raw.get("name"), format!("{},{}", k.0, k.1), p.dir.map(|d| d.as_str()), gc.d.ch(p.id).raw.get("position")])).collect();
            if !spec["keep"].as_bool().unwrap_or(false) { gc.board.clear(); }
            for e in spec["board"].as_array().expect("spec.board") {
                let id = e[0].as_str().expect("chess id");
                let cid = gc.d.cid(id).unwrap_or_else(|| panic!("unknown chess {}", id));
                let (r, c) = e[1].as_str().and_then(|s| s.split_once(',')).map(|(a, b)| (a.trim().parse::<i32>().unwrap(), b.trim().parse::<i32>().unwrap())).expect("tile \"r,c\"");
                let mut p = gc.new_piece(Kind::Chess, cid);
                p.dir = Some(e[2].as_str().and_then(Dir::parse).expect("dir"));
                for it in e.get(3).and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                    let iid = *gc.d.item_ix.get(it.as_str().unwrap()).unwrap_or_else(|| panic!("unknown item {}", it));
                    let ip = gc.new_piece(Kind::Item, iid);
                    p.items.push(ip);
                }
                gc.board.set((r, c), p);
            }
            gc.legality_stale = true; gc.recompute();
            crate::fachain::prep_end(&mut gc);
            let bonds: Vec<Value> = gc.bonds.iter().enumerate().filter_map(|(i, s)| s.map(|s| (i, s))).filter(|(_, s)| s.count > 0.0 || s.layers > 0.0)
                .map(|(i, s)| json!({ "bond": gc.d.bonds[i].id, "count": jn(s.count), "active": s.active, "tier": jn(s.tier as f64), "layers": jn(s.layers) })).collect();
            let plan = crate::fachain::board_plan(&gc);
            for i in 0..n {
                let s = seed.wrapping_mul(7919) ^ i.wrapping_add(1).wrapping_mul(104729) ^ 0xB0A2_D5EE;
                let mut gi = gc.clone();
                let (mut an, _) = boss_fight_with(&mut gi, &sim, wave, &plan, s, false, &skills);
                // pieces of the spec that did not make it into the fight (a tile the map does not deploy on, …)
                let present: Vec<String> = an["units"].as_array().map(|a| a.iter().filter_map(|u| u["id"].as_str().map(|x| x.to_string())).collect()).unwrap_or_default();
                let dropped: Vec<Value> = spec["board"].as_array().unwrap().iter().filter(|e| !present.iter().any(|p| Some(p.as_str()) == e[0].as_str())).cloned().collect();
                let pieces: Vec<(Key, Piece)> = gc.board.v.clone();
                let mut gl = gc.clone();
                let legal: Vec<Value> = pieces.iter().map(|(k, p)| { let ok = gl.legal(p, k.0, k.1, None); json!([gl.d.ch(p.id).id, format!("{},{}", k.0, k.1), ok]) }).collect();
                let o = an.as_object_mut().unwrap();
                o.insert("seed".into(), json!(seed)); o.insert("fightSeed".into(), json!(s)); o.insert("bondsAtStart".into(), Value::Array(bonds.clone()));
                o.insert("dropped".into(), Value::Array(dropped)); o.insert("base".into(), Value::Array(base.clone())); o.insert("legal".into(), Value::Array(legal)); o.insert("skillsOver".into(), json!(skills));
                lines.push(an);
            }
        };
        run_game_cap(&sh, &cfg, seed, None, Some(&mut cb));
    }
    let mut f = std::io::BufWriter::new(std::fs::File::create(out_path).unwrap_or_else(|e| panic!("{}: {}", out_path, e)));
    for l in &lines { let _ = writeln!(f, "{}", l); }
    eprintln!("layercap-board: {} fights -> {}", lines.len(), out_path);
}
