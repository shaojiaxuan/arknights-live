//! server/sim/content/bosses.js (install, onSpawn, template resolution, branch spawns, the leader kits) and
//! regulation-bosses.js (REGULATION_BOSS_KITS). Kit dispatch is by the kit NAME the remake maps an enemy key to
//! (simdata game.jsTables.bossKits, ids.rs boss_kit): a new leader key bound to an existing kit needs no Rust change.
use super::ekits::{ab_fn, all_targets, allies_all, area_allies, can_cast, elem, hurt, hurt_with, set_hits, hit_count, sknum, skb, spawn_fn, step_toward, targets_near, tick_fn, unbalanced_now};
use super::enemies::{ab_of, ab_of_opt, attach, attack_turn_skill, AbUnitFn, Ability, EnemyAb};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::unit::*;
use crate::sim::{Battle, Pending};
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::rc::Rc;

// ---------------------------------------------------------------------------------------------------------------
// constants private to bosses.js (re-check by hand after a JS change; listed in NOTES 平衡调整清单)

/// “余音” (the 管 / 弦 summon)
const ECHO_KEY: &str = "enemy_9023_acdums";
/// 弦 (leaves with 管)
const STRING_KEY: &str = "enemy_9022_acdumm";
/// 余音 on-hit pulse radius and 合奏 radii per form; block weight; 裂管之奏 strike spacing (s)
const ECHO_PULSE_RADIUS: f64 = 1.6;
const ECHO_ENSEMBLE_GOLD: f64 = 0.8;
const ECHO_ENSEMBLE_DARK: f64 = 1.6;
const ECHO_BLOCK_WEIGHT: f64 = 2.0;
const PIPE_STRIKE_GAP: f64 = 0.4;
/// 铳: attack speed floor, charge hit radius (also 碎铳之簧's 追逐模式 trample); 盲信之誓 link half-width
const ASPD_FLOOR: f64 = 20.0;
const CHARGE_RADIUS: f64 = 0.35;
const LINK_WIDTH: f64 = 0.5;
/// the season's 补给线 effects (tokenHits: a leader token's hits without their supplyHpMul share when they exclude it)
const SUPPLY_EFFECTS: [&str; 2] = ["aceffect_enemy_2", "aceffect_enemy_2_2"];

// ---------------------------------------------------------------------------------------------------------------
// install / onSpawn

pub fn install(b: &mut Battle) {
    super::enemies::install(b);
    b.on("enemySpawn", Rc::new(|bt: &mut Battle, c: &mut Ctx| { if let Some(e) = c.enemy { on_spawn(bt, e); } }), 90.0, Owner::None, false);
    // "最终攻势中，敌方领袖不会受到侵蚀损伤": leaders ignore erosion gauge damage
    b.on("elementHit", Rc::new(|bt: &mut Battle, c: &mut Ctx| {
        if let (Some(t), Some(d)) = (c.target, &c.info) { if bt.units[t].is_boss && d.borrow().element.as_deref() == Some("erosion") { d.borrow_mut().cancel = true; } }
    }), 100.0, Owner::None, false);
}

fn on_spawn(b: &mut Battle, e: UId) {
    let key = b.units[e].def_id.clone();
    let kit = match super::ids::boss_kit(b, &key) { Some(k) => k, None => return };
    if super::ids::boss_self_bound(b, &key) {
        let mut bs = BuffSpec::new("boss:selfBound"); bs.persist = true; bs.flags = Some(Flags::of(&["noMove", "selfBound", "unblockable"])); b.add_buff(e, bs);
    } else if crate::devfix::on(crate::devfix::SELFBIND) {
        // SH_DEV_FIXES=selfbind (upstream f02c37d1, round 97 §37.436, GitHub #1022): bosses.js REGULATION_SELF_BOUND — 规程's
        // 假想敌：械 「持有自缚、不可阻挡、失衡免疫、被传送免疫」, 假想敌：茧 「持有自缚、不可阻挡、失衡免疫」 and 后兽 「自缚」 (PRTS) hold
        // noMove + selfBound and the rest of their line (失衡免疫 = noDisplace); a 自缚 unit is no teleport target (余 S2,
        // 克莱门莎's cabin, clemnt.rs cannot_carry). Kept apart from SELF_BOUND, which the bot's field layout keys on.
        // Off = 0.4.1: none of them holds 自缚 (克莱门莎's cabin could carry a 失重 械; they wait on their tile either way).
        let extra: Option<&[&str]> = match key.as_str() {
            "enemy_9029_acfnc" | "enemy_9029_acfnc_2" | "enemy_9035_acspider" | "enemy_9035_acspider_2" => Some(&["noMove", "selfBound", "unblockable", "noDisplace"]),
            "enemy_2123_dyjsww" => Some(&["noMove", "selfBound"]),
            _ => None,
        };
        if let Some(fl) = extra { let mut bs = BuffSpec::new("boss:selfBound"); bs.persist = true; bs.flags = Some(Flags::of(fl)); b.add_buff(e, bs); }
    }
    let tpl = template_of(b);
    let ab = ab_of(b, e);
    let list: Vec<Ability> = match kit.as_str() {
        "kitLucien" | "lucienCore" => super::encounters::lucien(b, e, &ab.borrow(), kit == "kitLucien"),
        "kitPipe" => kit_pipe(b, e, &ab, &tpl),
        "kitString" => kit_string(b, e, &ab, &tpl),
        "kitEcho" => kit_echo(&ab),
        "kitGun" => kit_gun(b, e, &ab),
        "kitHelm" => kit_helm(b, e, &ab, &tpl),
        "kitShell" => kit_shell(&ab),
        "kitBlade" => kit_blade(b, e, &ab, &tpl),
        "kitQuintus" => kit_quintus(b, &ab, &tpl),
        "kitLion" => kit_lion(b, e, &ab),
        "kitEquip" => kit_equip(),
        "kitDeer" => kit_deer(b, e, &ab),
        "kitSpring" => kit_spring(b, e, &ab),
        k => match super::regbosses::kit(b, e, k, &ab) { Some(l) => l, None => todo!("boss kit {} ({})", k, key) },
    };
    attach(b, e, list);
    // patrol loop for leaders / parts
    if let Some(raw) = raw_route_of(b, e, &tpl) {
        if raw.get("steps").and_then(|x| x.as_array()).map(|a| a.iter().any(|s| s.get("t").and_then(|x| x.as_str()) == Some("patrol"))).unwrap_or(false) {
            attach(b, e, vec![patrol_loop()]);
        }
    }
    // mirrored leader for 2 players (boss_battle_multi_player)
    if b.units[e].is_boss || b.units[e].tag.as_deref() == Some("boss") { mirror(b, e, &tpl); }
}

/// mirror(b, e, tpl): on a pair field (≥ 2 players) a leader of a template with a `boss_battle_multi_player` branch gets
/// its mirrored copy from that branch (铳, 卢西恩) — once per leader key, on the branch's route, with the leader's mods;
/// skipped when the field already has two of them, when versionRules.bossMirrorShare is false or opts.bossMirror false
fn mirror(b: &mut Battle, e: UId, tpl: &Tpl) {
    if b.data.raw.get("game").and_then(|g| g.get("versionRules")).and_then(|r| r.get("bossMirrorShare")) == Some(&Value::Bool(false)) { return; }
    let tplv = match tpl.as_ref() { Some(t) => t.clone(), None => return };
    let br = match tplv.get("branches").and_then(|x| x.get("boss_battle_multi_player")).and_then(|x| x.as_array()) { Some(a) if !a.is_empty() => a.clone(), _ => return };
    let key = b.units[e].def_id.clone();
    let done: Vec<String> = b.ext.get("bosses:mirrored").and_then(|x| x.clone().downcast::<Vec<String>>().ok()).map(|x| (*x).clone()).unwrap_or_default();
    if done.contains(&key) || b.opts.get("bossMirror") == Some(&Value::Bool(false)) { return; }
    if b.players.len() < 2 || b.units[e].mem.get("mirror").is_some() { return; }
    let mut done2 = done; done2.push(key.clone()); b.ext.insert("bosses:mirrored", Rc::new(done2));
    let mods = b.units[e].mods.clone();
    for s in br[0].as_array().cloned().unwrap_or_default() {
        let k = s.get("key").or_else(|| s.get("enemyKey")).and_then(|x| x.as_str()).unwrap_or("").to_string();
        if k != key { continue; }
        let t = s.get("time").and_then(|x| x.as_f64()).unwrap_or(0.0);
        let route = s.get("routeIndex").and_then(|x| x.as_u64()).and_then(|i| tplv.get("extraRoutes").and_then(|r| r.get(i as usize)).cloned()).filter(|r| !r.is_null()).unwrap_or(Value::Null);
        let (k2, mods2) = (k.clone(), mods.clone());
        let f: crate::sim::hooks::SchedFn = Rc::new(move |bt: &mut Battle, _r| {
            let n = bt.enemies.iter().filter(|&&o| bt.units[o].alive && bt.units[o].def_id == k2 && bt.units[o].is_boss).count();
            if n >= 2 { return; } // the match already did it
            if let Some(u) = spawn(bt, &k2, route.clone(), None, Some("boss".into()), None, mods2.clone()) { bt.units[u].mem.insert("mirror".into(), Value::Bool(true)); }
        });
        let dt = crate::jsmath::max(0.0, t - b.time);
        b.after(dt, f, Owner::None, false);
    }
}

fn patrol_loop() -> Ability {
    Ability { tick: tick_fn(|bt, e, _a, _dt| {
        let r = &mut bt.units[e].route;
        if r.legs.len() < 2 { return; }
        if r.leg_idx >= r.legs.len() - 1 { r.leg_idx = 0; r.pts = None; r.wait_left = None; }
    }), ..Default::default() }
}

// ---------------------------------------------------------------------------------------------------------------
// template resolution, routes, branch spawns

type Tpl = Option<Rc<Value>>;

/// templateOf(b): the wave template the battle was built from (opts.waveTemplate|template|templateId|waveId)
pub fn template_of(b: &mut Battle) -> Tpl {
    if let Some(t) = b.ext.get("bosses:tpl") { return t.clone().downcast::<Tpl>().ok().map(|x| (*x).clone()).unwrap_or(None); }
    let mut out: Tpl = None;
    for k in ["waveTemplate", "template", "templateId", "waveId"] {
        let cand = match b.opts.get(k) { Some(v) if crate::jsv::truthy(Some(v)) => v.clone(), _ => continue };
        let t = match &cand { Value::String(id) => b.data.raw.get("game").and_then(|g| g.get("waves")).and_then(|w| w.get(id)).cloned(), o => Some(o.clone()) };
        if let Some(t) = t.filter(|t| t.is_object()) { out = Some(Rc::new(t)); break; }
    }
    if out.is_none() { todo!("templateOf: inferring the template from the routes"); }
    b.ext.insert("bosses:tpl", Rc::new(out.clone()));
    out
}

/// rawRouteOf(b, e, tpl): the template route the enemy walks (matched on its compiled legs)
fn raw_route_of(b: &Battle, e: UId, tpl: &Tpl) -> Option<Value> {
    let tpl = tpl.as_ref()?;
    let legs = &b.units[e].route.legs;
    let sig = |l: &crate::sim::ai::Leg| (l.t, l.r, l.c, l.time);
    let mine: Vec<_> = legs.iter().map(sig).collect();
    let mut all: Vec<Value> = tpl.get("routes").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    all.extend(tpl.get("extraRoutes").and_then(|x| x.as_array()).cloned().unwrap_or_default());
    for r in all {
        if r.is_null() { continue; }
        let c = crate::sim::ai::compile_route(&crate::sim::ai::normalize_route(&r), Some(b.rect));
        if c.iter().map(sig).collect::<Vec<_>>() == mine { return Some(r); }
    }
    None
}

/// toGoal(b, x, y, motion): a route from (x, y) to the nearest goal
fn to_goal(b: &Battle, x: f64, y: f64) -> Value { to_goal_m(b, x, y, "WALK") }
fn to_goal_m(b: &Battle, x: f64, y: f64, motion: &str) -> Value {
    let ends = b.grid.special_tiles("end");
    let mut best = ends.first().map(|p| (p.0 as f64, p.1 as f64)).unwrap_or((crate::jsmath::round(y), crate::jsmath::round(x)));
    let mut bd = f64::INFINITY;
    for p in &ends { let d = crate::sim::detmath::hypot(p.0 as f64 - y, p.1 as f64 - x); if d < bd { bd = d; best = (p.0 as f64, p.1 as f64); } }
    json!({ "motion": motion, "start": [y, x], "end": [best.0, best.1], "checkpoints": [] })
}

/// b.spawnEnemy(key, { route, pos, tag, countInTotal, mods }) of a content spawn
fn spawn(b: &mut Battle, key: &str, route: Value, pos: Option<(f64, f64)>, tag: Option<String>, count_in_total: Option<bool>, mods: Value) -> Option<UId> {
    let p = Pending { time: 0.0, enemy_key: key.to_string(), route_index: 0, route, mods, source_player_id: None, bounty: Value::Null, tag, owner_player_id: None,
        pos, seq: 0, count_in_total, counted: false, in_total: false, precounted: false };
    b.spawn_enemy(key, &p, false)
}

/// branchSpawn(b, tpl, name, phaseIdx, { fallback, mods, at })
fn branch_spawn(b: &mut Battle, tpl: &Tpl, name: &str, phase_idx: usize, mods: &Value, at: Option<(f64, f64)>, fallback: Option<&dyn Fn(&mut Battle) -> Vec<UId>>) -> Vec<UId> {
    let br = tpl.as_ref().and_then(|t| t.get("branches")).and_then(|x| x.get(name)).and_then(|x| x.as_array()).cloned().filter(|a| !a.is_empty());
    let br = match br { Some(x) => x, None => return match fallback { Some(f) => f(b), None => vec![] } };
    let tpl = tpl.as_ref().unwrap();
    let phase = br[phase_idx.min(br.len() - 1)].as_array().cloned().unwrap_or_default();
    let mut out = vec![];
    for s in phase {
        if !s.is_object() { continue; }
        if let Some(a) = s.get("action").filter(|x| crate::jsv::truthy(Some(x))) { if a.as_str().map(|x| x.to_uppercase()) != Some("SPAWN".into()) { continue; } }
        if s.get("slot").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false) && b.opts.get("slotKeys").is_some() { todo!("branchSpawn slotKeys"); }
        let key = match s.get("key").filter(|x| crate::jsv::truthy(Some(x))).or(s.get("enemyKey")).and_then(|x| x.as_str()) { Some(k) => k.to_string(), None => continue };
        if !key.starts_with("enemy_") { continue; }
        let route = s.get("routeIndex").and_then(|i| i.as_u64()).and_then(|i| tpl.get("extraRoutes").and_then(|r| r.get(i as usize))).cloned().filter(|r| !r.is_null());
        let want = match s.get("count") { None | Some(Value::Null) => 1.0, Some(Value::Number(n)) => crate::jsmath::max(1.0, n.as_f64().unwrap()), _ => 1.0 };
        let cap = crate::jsmath::min(crate::sim::MAX_ALIVE_ENEMIES as f64, want);
        let mut i = 0.0;
        while i < cap {
            i += 1.0;
            if b.enemies.len() >= crate::sim::MAX_ALIVE_ENEMIES { todo!("branchSpawn at MAX_ALIVE_ENEMIES"); }
            let (r, pos) = match (&route, at) { (Some(r), _) => (r.clone(), None), (None, Some((x, y))) => (to_goal(b, x, y), Some((y, x))), (None, None) => (Value::Null, None) };
            let tag = s.get("tag").and_then(|x| x.as_str()).map(|x| x.to_string());
            let cit = if s.get("unharmful").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false) { Some(false) } else { None };
            match spawn(b, &key, r, pos, tag, cit, mods.clone()) { Some(u) => out.push(u), None => break }
        }
    }
    out
}

/// summonMods(b, hpRatio): the round's enemy effects for a leader's mid-fight summon
pub(super) fn summon_mods(b: &Battle, hp_ratio: Option<f64>, key: &str) -> Value {
    let s = b.flags.raw.get("enemyScale").filter(|x| x.is_object());
    let s = match s { Some(s) => s, None => return match hp_ratio { Some(h) if h != 0.0 && !h.is_nan() => json!({ "hpMul": h }), _ => Value::Null } };
    // SH_REAL_FIXES=summonexcl: under SH_ENEMY_BUFFS the round's scale carries `byKey`, the real buffs with each excluded key's own
    // enemy_exclude (teach.rs boss_flag_scale); a summon whose key is there takes its own HP / ATK multipliers (刺胄之弹 and 余音
    // skip 补给线 / 攻坚装备XXXVII / LIX's HP). Without the fix (or the key) the round's multipliers, as before.
    let own = if crate::realfix::on(crate::realfix::SUMMONEXCL) { s.get("byKey").and_then(|m| m.get(key)).filter(|x| x.is_object()) } else { None };
    let hm = own.unwrap_or(s).get("hpMul").and_then(|x| x.as_f64()).filter(|x| x.is_finite() && *x > 0.0).unwrap_or(1.0);
    let hr = hp_ratio.filter(|h| *h != 0.0 && !h.is_nan()).unwrap_or(1.0);
    // { ...s, hpMul }: every round field (aspdAdd, roundEnemyExcludeEffect, supplyHpMul …) rides along
    let mut m: Map<String, Value> = s.as_object().cloned().unwrap_or_default();
    m.insert("hpMul".into(), json!(hm * hr));
    if crate::realfix::on(crate::realfix::SUMMONEXCL) { m.remove("byKey"); }
    if let Some(a) = own.and_then(|o| o.get("atkMul")).filter(|x| x.is_number()) { m.insert("atkMul".into(), a.clone()); }
    Value::Object(m)
}

/// tokenHits(b, e2): a leader token's hits (× the round's HP, without supplyHpMul when the season's 补给线 excludes it)
fn token_hits(b: &Battle, e: UId) -> f64 {
    let s = b.units[e].mods.get("supplyHpMul").and_then(|x| x.as_f64()).unwrap_or(f64::NAN);
    let key = &b.units[e].def_id;
    let exempt = || SUPPLY_EFFECTS.iter().any(|id| {
        let rec = b.data.raw.get("game").and_then(|g| g.get("effects")).and_then(|x| x.get(*id));
        rec.and_then(|r| r.get("buffs")).and_then(|x| x.as_array()).map(|a| a.iter().any(|x| x.get("bbStr").and_then(|s| s.get("enemy_exclude")).and_then(|s| s.as_str()).unwrap_or("").split('|').any(|k| k == key))).unwrap_or(false)
    });
    if s.is_finite() && s > 0.0 && s != 1.0 && exempt() { b.units[e].base.max_hp / s } else { b.units[e].base.max_hp }
}

/// aspdFloor(b, e, extra): an enemy whose data attack speed is 0 gets the floor (or the talent stacks in `extra`); a round's
/// additive attack speed (spawns.js `base.aspd = def.aspd + aspdAdd`) stays on top of it: the buff subtracts `def.aspd`
fn aspd_floor(b: &mut Battle, e: UId, extra: f64) {
    let raw = b.units[e].def.enemy().raw.get("stats").and_then(|s| s.get("aspd")).map(|v| v.as_f64().unwrap_or(f64::NAN)).unwrap_or(f64::NAN);
    if !(raw == 0.0) { return; }
    let da = b.units[e].def.enemy().aspd;
    let def_aspd = if da.is_finite() { da } else { b.units[e].base.aspd };
    let mut bs = BuffSpec::new("boss:aspd"); bs.persist = true;
    bs.mods = Some(vec![("aspd".into(), crate::jsmath::max(ASPD_FLOOR, raw + extra) - def_aspd)]);
    b.add_buff(e, bs);
}

fn sk(ab: &EnemyAb, k: &str) -> Option<Value> { ab.sk.get(k).cloned() }
/// a cooldown ability of skill `s` with the attack-turn fields of atkSkill(e, prefabKey)
fn skill_ab(b: &Battle, e: UId, s: &Value, pk: Option<&str>, fire: AbUnitFn, cond: Option<Rc<dyn Fn(&mut Battle, UId, &Rc<Ability>) -> bool>>) -> Ability {
    let mut a = Ability { cd: Some(sknum(Some(s), "cd")), icd: sknum(Some(s), "icd"), pr: sknum(Some(s), "pr"), fire: Some(fire), cond, ..Default::default() };
    if let Some(pk) = pk { a.atk = true; a.clip = super::ids::boss_attack_skill_clip(b, &b.units[e].def_id, pk); }
    a
}

// ---------------------------------------------------------------------------------------------------------------
// shared bits + 假想敌：胄 (boss_1 / boss_8) + 刺胄之弹 + 斩胄之剑 / 破胄之锤

const SHELL_KEY: &str = "enemy_9016_acstmr";
/// share of a blade's damage taken that 胄 loses (PART_TRANSFER); 锤's attack scale; the hand of each blade (template branch names)
const BLADE_TRANSFER: f64 = 1.0;
fn blade_atk_scale(key: &str) -> Option<f64> { if key == "enemy_9015_acstmb" { Some(1.5) } else { None } }
fn blade_hand(key: &str) -> Option<&'static str> { match key { "enemy_9014_acstma" => Some("left_hand"), "enemy_9015_acstmb" => Some("right_hand"), _ => None } }

/// branchRoute(tpl, name): the extra route of a template branch's first spawn
fn branch_route(tpl: &Tpl, name: &str) -> Option<Value> {
    let t = tpl.as_ref()?;
    let s = t.get("branches")?.get(name)?.as_array()?.first()?.as_array()?.first()?.clone();
    let i = s.get("routeIndex")?.as_u64()? as usize;
    t.get("extraRoutes")?.get(i).cloned().filter(|r| crate::jsv::truthy(Some(r)))
}
fn ops_only(b: &Battle, l: Vec<UId>) -> Vec<UId> { l.into_iter().filter(|&u| b.units[u].kind == Kind::Op).collect() }
/// nearestOf(b, e, pred)
fn nearest_of(b: &Battle, e: UId, pred: impl Fn(&Battle, UId) -> bool) -> Option<UId> {
    let mut best = None; let mut bd = f64::INFINITY;
    for &o in &b.enemies { if !b.units[o].alive || o == e || !pred(b, o) { continue; } let d = crate::sim::detmath::hypot(b.units[o].x - b.units[e].x, b.units[o].y - b.units[e].y); if d < bd { bd = d; best = Some(o); } }
    best
}
/// stunBlast(b, src, by, r, c, stun, dot, dur, kind): stun + phys DoT on the 3×3 around (r, c), credited to `src`, selected by `by`
fn stun_blast(b: &mut Battle, src: UId, by: UId, r: i32, c: i32, stun: f64, dot: f64, dur: f64, kind: &'static str) {
    for u in super::ekits::area_allies_in_tiles(b, by, r, c, false, 1) {
        if stun > 0.0 { b.apply_status(u, "stun", crate::sim::status::StatusOpts { duration: Some(stun), source: Some(src), ignore_select: true, ..Default::default() }); }
        if dot > 0.0 && dur > 0.0 {
            let mut bs = BuffSpec::new(&format!("boss:{}Dot", kind)); bs.duration = Some(dur); bs.refresh = Some(Refresh::Replace); bs.interval = 1.0; bs.visible = true;
            bs.on_tick = Some(Rc::new(move |bt: &mut Battle, unit: UId, _bf: &crate::sim::BuffRef, _dt: f64| {
                bt.deal_damage(Some(src), unit, crate::sim::attack::DmgOpts { amount: dot, typ: "phys".into(), can_dodge: Some(false), ignore_select: true, tags: vec!["enemyAbility".into(), kind.into()], ..Default::default() });
            }));
            b.add_buff(u, bs);
        }
    }
}
/// list.sort((p, q) => sign * (p.s.atk − q.s.atk) || aggroCmp(p, q))[0]
fn by_atk(b: &mut Battle, l: Vec<UId>, desc: bool) -> Option<UId> {
    let mut k: Vec<(UId, f64, (f64, f64))> = l.into_iter().map(|u| { let a = b.units[u].s().atk; (u, a, aggro_key(b, u)) }).collect();
    k.sort_by(|p, q| crate::sim::queries::js_chain(&[if desc { q.1 - p.1 } else { p.1 - q.1 }, aggro_cmp(p.2, q.2)]));
    k.first().map(|x| x.0)
}

/// fireShell(b, boss, target): a 刺胄之弹 from `boss` to the target's tile
fn fire_shell(b: &mut Battle, boss: UId, target: UId) -> Option<UId> {
    let (tr, tc) = (b.units[target].tile_r, b.units[target].tile_c);
    let (bx, by) = (b.units[boss].x, b.units[boss].y);
    let route = json!({ "motion": "FLY", "start": [by, bx], "end": [tr, tc], "steps": [{ "t": "wait", "s": 99999 }] });
    let p = Pending { time: 0.0, enemy_key: SHELL_KEY.to_string(), route_index: 0, route, mods: summon_mods(b, None, SHELL_KEY), source_player_id: None, bounty: Value::Null,
        tag: Some("part".into()), owner_player_id: b.units[boss].owner_id.clone(), pos: Some((by, bx)), seq: 0, count_in_total: Some(false), counted: false, in_total: false, precounted: false };
    let sh = b.spawn_enemy(SHELL_KEY, &p, false)?;
    if let Some(ab) = ab_of_opt(b, sh) { ab.borrow_mut().mem.insert("shell".into(), json!({ "tr": tr, "tc": tc, "boss": boss })); }
    Some(sh)
}

fn kit_helm(b: &Battle, e: UId, ab: &Rc<RefCell<EnemyAb>>, tpl: &Tpl) -> Vec<Ability> {
    let a0 = ab.borrow();
    let (s1, s2) = (sk(&a0, "1"), sk(&a0, "2"));
    let (low_ratio, low_scale) = (a0.t(&["1.hp_ratio"]).unwrap_or(0.0), a0.t(&["1.damage_scale"]).unwrap_or(1.0));
    let range = move |bt: &Battle| { let r = bt.units[e].base.range_radius; if r != 0.0 && !r.is_nan() { r } else { 8.0 } };
    let shell_targets = move |bt: &mut Battle| { let r = range(bt); let l = targets_near(bt, e, r); ops_only(bt, l) };
    let mut out = vec![Ability {
        spawn: spawn_fn(|bt, e2, _a| { if let Some(x) = ab_of_opt(bt, e2) { x.borrow_mut().atk_type = Some("arts".into()); } }),
        before: ab_fn(move |c, bt, e2, _a| { let r = range(bt); let l = targets_near(bt, e2, r); if let Some(i) = bt.rng.pick_idx(l.len()) { c.targets = vec![l[i]]; } false }),
        iv: 0.25,
        tick: tick_fn(move |bt, e2, a, _dt| {
            if a.getb("low") || !(bt.units[e2].hp_ratio() < low_ratio) { return; }
            a.set("low", true.into());
            let mut bs = BuffSpec::new("boss:helmGuard"); bs.persist = true; bs.visible = true; bs.mods = Some(vec![("physTakenMul".into(), low_scale), ("artsTakenMul".into(), low_scale)]); bt.add_buff(e2, bs);
        }),
        ..Default::default()
    }];
    if let Some(s) = s1 {
        out.push(skill_ab(b, e, &s, Some("1"), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| { // 【灭顶之灾】
            let l = shell_targets(bt);
            if let Some(t) = by_atk(bt, l, true) { fire_shell(bt, e2, t); }
        }), Some(Rc::new(move |bt: &mut Battle, _e: UId, _a: &Rc<Ability>| !shell_targets(bt).is_empty()))));
    }
    if let Some(s) = s2 {
        let tpl = tpl.clone();
        let s0 = s.clone();
        out.push(skill_ab(b, e, &s0, None, Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| { // 【死亡集群】
            let hm = skb(Some(&s), "summon.hp_ratio", 0.0);
            let hp_mul = if hm > 0.0 { Some(hm) } else { None };
            let bs = s.get("bs");
            let key = bs.and_then(|x| x.get("enemy_key")).and_then(|x| x.as_str()).unwrap_or("enemy_1005_yokai").to_string();
            let branch = bs.and_then(|x| x.get("branch_id")).and_then(|x| x.as_str()).unwrap_or("boss_summon_enemy").to_string();
            let mods = summon_mods(bt, hp_mul, &key);
            let (x, y) = (bt.units[e2].x, bt.units[e2].y);
            let m2 = mods.clone();
            let fb = move |b3: &mut Battle| -> Vec<UId> { let r = to_goal_m(b3, x, y, "FLY"); let m = summon_mods(b3, hp_mul, &key); let _ = &m2; spawn(b3, &key, r, Some((y, x)), None, None, m).into_iter().collect() };
            let drones = branch_spawn(bt, &tpl, &branch, 0, &mods, Some((x, y)), Some(&fb));
            let ratio = skb(Some(&s), "hp_ratio", 0.0);
            let def_id = bt.units[e2].def_id.clone();
            for d in drones {
                let di = def_id.clone();
                attach(bt, d, vec![Ability { death: ab_fn(move |c, b3, _d, _a| {
                    if c.reason.as_deref() != Some("killed") || !(ratio > 0.0) { return false; }
                    let boss = if b3.units[e2].alive { Some(e2) } else { b3.enemies.iter().copied().find(|&o| b3.units[o].alive && b3.units[o].is_boss && b3.units[o].def_id == di) };
                    let by = c.killer.filter(|&k| b3.units[k].side == Side::Ally);
                    if let Some(bo) = boss { let base = b3.units[bo].s().max_hp; b3.deal_hp_lose_from(bo, base * ratio, by, vec![], false, true, None); }
                    false
                }), ..Default::default() }]);
            }
        }), None));
    }
    out
}

/// SH_REAL_FIXES=shellzone: one tick of 刺胄之弹's blast zone (PRTS 爆炸模式: "the blast leaves a zone over itself and the 8 tiles
/// around for killed.duration s that every second deals killed.value no-source physical damage to the operators in it, each hit
/// followed by a killed.stun stun"; acstmr talent killed.stun 2.1 / duration 10 / value 400): the units in the 3×3 now — selected
/// as stunBlast does (area_allies_in_tiles of the shell, a flying unit, so an airborne 起飞 one is in) — take `dot` physical
/// (无法闪避, ignoreSelect, credited to 胄 as the DoT was) and then a `stun` s stun
fn shell_zone_tick(b: &mut Battle, src: UId, by: UId, r: i32, c: i32, dot: f64, stun: f64, i: u64) {
    let l = super::ekits::area_allies_in_tiles(b, by, r, c, false, 1);
    if crate::realfix::trace_on() { crate::realfix::trace(b, json!({ "k": "shellTick", "i": i, "n": l.len() })); }
    for u in l {
        if !b.units[u].alive { continue; }
        if dot > 0.0 { b.deal_damage(Some(src), u, crate::sim::attack::DmgOpts { amount: dot, typ: "phys".into(), can_dodge: Some(false), ignore_select: true, tags: vec!["enemyAbility".into(), "helmShell".into()], ..Default::default() }); }
        if stun > 0.0 && b.units[u].alive { b.apply_status(u, "stun", crate::sim::status::StatusOpts { duration: Some(stun), source: Some(src), ignore_select: true, ..Default::default() }); }
    }
}
/// SH_REAL_FIXES=shellzone: the zone's ticks — at the blast and every second after while less than `dur` s have passed (duration
/// 10: ticks at 0, 1, …, 9 s, ten hits of `dot` as the old 10 s DoT; the last stun ends at 9 + killed.stun s)
fn shell_zone(b: &mut Battle, src: UId, by: UId, r: i32, c: i32, dur: f64, dot: f64, stun: f64) {
    if !(dur > 0.0) { return; }
    shell_zone_tick(b, src, by, r, c, dot, stun, 0);
    let more = ((dur - 1e-9).ceil() as i64 - 1).max(0) as u64;
    if more == 0 { return; }
    b.every(1.0, Rc::new(move |bt: &mut Battle, st: &crate::sim::hooks::SchedRef| {
        let i = st.borrow().count;
        shell_zone_tick(bt, src, by, r, c, dot, stun, i);
        if i >= more { st.borrow_mut().cancelled = true; }
    }), Owner::None, false);
}

fn kit_shell(ab: &Rc<RefCell<EnemyAb>>) -> Vec<Ability> {
    let a0 = ab.borrow();
    let (stun, dot) = (a0.t(&["killed.duration"]).unwrap_or(0.0), a0.t(&["killed.value"]).unwrap_or(0.0));
    let tick_stun = a0.t(&["killed.stun"]).unwrap_or(0.0);
    vec![Ability {
        spawn: spawn_fn(|bt, e2, _a| {
            let h = token_hits(bt, e2); set_hits(bt, e2, h); hit_count(bt, e2, true, false);
            if crate::realfix::trace_on() { let hits = bt.units[e2].base.max_hp; crate::realfix::trace(bt, json!({ "k": "shellHits", "fix": crate::realfix::on(crate::realfix::SUMMONEXCL), "hits": hits, "mods": bt.units[e2].mods.get("hpMul").cloned() })); }
            let mut bs = BuffSpec::new("boss:shellGuard"); bs.persist = true; bs.flags = Some(Flags::of(&["noDisplace"])); bt.add_buff(e2, bs);
        }),
        tick: tick_fn(move |bt, e2, a, dt| {
            let s = match ab_of_opt(bt, e2).and_then(|x| x.borrow().mem.get("shell").cloned()) { Some(s) => s, None => return };
            if a.getb("done") { return; }
            let (tr, tc) = (s["tr"].as_f64().unwrap(), s["tc"].as_f64().unwrap());
            let sp = bt.units[e2].s().move_speed * crate::sim::MOVE_SCALE * dt;
            if !step_toward(bt, e2, tc, tr, sp) { return; }
            a.set("done", true.into());
            let boss = s["boss"].as_u64().map(|x| x as UId).filter(|&o| bt.units[o].alive).unwrap_or(e2);
            if crate::realfix::on(crate::realfix::SHELLZONE) {
                shell_zone(bt, boss, e2, tr as i32, tc as i32, stun, dot, tick_stun);
            } else {
                if crate::realfix::trace_on() { let n = super::ekits::area_allies_in_tiles(bt, e2, tr as i32, tc as i32, false, 1).len(); crate::realfix::trace(bt, json!({ "k": "shellBlast", "fix": false, "n": n })); }
                stun_blast(bt, boss, e2, tr as i32, tc as i32, stun, dot, stun, "helmShell");
            }
            bt.kill(e2, None);
        }),
        ..Default::default()
    }]
}

struct BladeP { state: &'static str, home: (f64, f64), hits: f64, target: (f64, f64) }

fn kit_blade(b: &Battle, e: UId, ab: &Rc<RefCell<EnemyAb>>, tpl: &Tpl) -> Vec<Ability> {
    let a0 = ab.borrow();
    let s = sk(&a0, "1");
    let bbn = { let s = s.clone(); move |k: &str| s.as_ref().and_then(|x| x.get("bb")).and_then(|x| x.get(k)).and_then(|x| x.as_f64()) };
    let hand = blade_hand(&b.units[e].def_id);
    let p = Rc::new(RefCell::new(BladeP { state: "hover", home: (b.units[e].x, b.units[e].y), hits: 0.0, target: (0.0, 0.0) }));
    let leader = move |bt: &Battle| nearest_of(bt, e, |bt, o| bt.units[o].is_boss && bt.units[o].def_id.contains("enemy_9013_acstmk"));
    let hover = |bt: &mut Battle, e2: UId, on: bool| {
        if on { let mut bs = BuffSpec::new("boss:hover"); bs.persist = true; bs.visible = true; bs.flags = Some(Flags::of(&["invulnerable", "untargetable"])); bt.add_buff(e2, bs); }
        else { bt.remove_buff_key(e2, "boss:hover"); }
    };
    let replace: Rc<dyn Fn(&mut Battle, UId)> = { let p = p.clone(); let tpl = tpl.clone(); Rc::new(move |bt: &mut Battle, e2: UId| {
        p.borrow_mut().state = "gone";
        bt.units[e2].motion = "FLY".into();
        let origin = hand.and_then(|h| branch_route(&tpl, &format!("{}_origin", h)));
        let home = p.borrow().home;
        let (route, pos) = match origin { Some(r) => (r, None), None => (json!({ "motion": "FLY", "start": [home.1, home.0], "end": [home.1, home.0], "steps": [{ "t": "wait", "s": 99999 }] }), Some((home.1, home.0))) };
        let un = &bt.units[e2];
        let pd = Pending { time: 0.0, enemy_key: un.def_id.clone(), route_index: 0, route, mods: un.mods.clone(), source_player_id: None, bounty: Value::Null,
            tag: un.tag.clone(), owner_player_id: un.owner_id.clone(), pos, seq: 0, count_in_total: Some(false), counted: false, in_total: false, precounted: false };
        let key = un.def_id.clone();
        if let Some(n) = bt.spawn_enemy(&key, &pd, false) { let mh = bt.units[n].s().max_hp; bt.units[n].hp = crate::jsmath::min(mh, bt.units[e2].hp); }
        bt.kill(e2, None);
    }) };
    let shot_down: Rc<dyn Fn(&mut Battle, UId)> = { let p = p.clone(); let replace = replace.clone(); let bbn = bbn.clone(); Rc::new(move |bt: &mut Battle, e2: UId| {
        p.borrow_mut().state = "down";
        bt.units[e2].motion = "WALK".into();
        let stun = bbn("stun").unwrap_or(0.0);
        bt.apply_status(e2, "stun", crate::sim::status::StatusOpts { duration: Some(stun), source: None, force: true, ..Default::default() });
        let mut bs = BuffSpec::new("boss:downed"); bs.duration = Some(crate::jsmath::min(bbn("special_stun_duration").unwrap_or(stun), stun)); bs.visible = true;
        bs.mods = Some(vec![("dmgTakenMul".into(), bbn("damage_scale").unwrap_or(1.0))]);
        let (p2, r2) = (p.clone(), replace.clone());
        bs.on_expire = Some(Rc::new(move |b3: &mut Battle, _u: UId, _bf: &crate::sim::BuffRef, _dt: f64| { if b3.units[e2].alive && p2.borrow().state == "down" { r2(b3, e2); } }));
        bt.add_buff(e2, bs);
    }) };
    let (p1, p2) = (p.clone(), p.clone());
    let (bb1, bb2) = (bbn.clone(), bbn.clone());
    let rep2 = replace.clone();
    let mut out = vec![Ability {
        spawn: spawn_fn(move |bt, e2, _a| {
            hover(bt, e2, true);
            let mut bs = BuffSpec::new("boss:anchor"); bs.persist = true; bs.flags = Some(Flags::of(&["noMove", "selfBound", "unblockable", "noDisplace"])); bt.add_buff(e2, bs);
            if let Some(sc) = blade_atk_scale(&bt.units[e2].def_id) { bt.units[e2].eprofile.atk_scale = sc; }
            bt.units[e2].mem.insert("_canTarget".into(), json!("noFly"));
        }),
        before: ab_fn(|c, bt, e2, _a| {
            let r = { let r = bt.units[e2].base.range_radius; if r != 0.0 && !r.is_nan() { r } else { 1.6 } };
            let l: Vec<UId> = targets_near(bt, e2, r).into_iter().filter(|&u| !bt.units[u].is_flying()).collect();
            if !l.is_empty() { c.targets = l; }
            false
        }),
        taken: ab_fn(move |c, bt, e2, _a| {
            if c.amount > 0.0 {
                if let Some(l) = leader(bt) {
                    let src = c.source.or(c.credit).filter(|&u| bt.units[u].side == Side::Ally);
                    let from = c.info.as_ref().map(|d| d.borrow().clone());
                    bt.deal_hp_lose_from(l, c.amount * BLADE_TRANSFER, src, vec![], true, false, from.as_ref());
                }
            }
            if p1.borrow().state == "dive" && bt.units[e2].alive {
                let h = { let mut q = p1.borrow_mut(); q.hits += 1.0; q.hits };
                if h >= bb1("max_hit_cnt").unwrap_or(f64::INFINITY) { shot_down(bt, e2); }
            }
            false
        }),
        tick: tick_fn(move |bt, e2, _a, dt| {
            if p2.borrow().state != "dive" || !can_cast(bt, e2, false) { return; }
            let t = p2.borrow().target;
            let sp = bt.units[e2].s().move_speed * crate::sim::MOVE_SCALE * dt;
            if !step_toward(bt, e2, t.1, t.0, sp) { return; }
            let src = leader(bt).unwrap_or(e2);
            stun_blast(bt, src, e2, t.0 as i32, t.1 as i32, bb2("stun").unwrap_or(0.0), bb2("dot_damage").unwrap_or(0.0), bb2("dot_duration").unwrap_or(0.0), "bladeDive");
            rep2(bt, e2);
        }),
        ..Default::default()
    }];
    if let Some(sv) = s {
        let (pc, pf) = (p.clone(), p.clone());
        let tpl = tpl.clone();
        out.push(Ability { cd: Some(sknum(Some(&sv), "cd")), icd: sknum(Some(&sv), "icd"), pr: sknum(Some(&sv), "pr"),
            cond: Some(Rc::new(move |bt: &mut Battle, _e2: UId, _a: &Rc<Ability>| { if pc.borrow().state != "hover" { return false; } let l = all_targets(bt, e); !ops_only(bt, l).is_empty() })),
            fire: Some(Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| { // 【掷剑】/【掷锤】
                let l = ops_only(bt, allies_all(bt));
                let t = match by_atk(bt, l, false) { Some(t) => t, None => return };
                { let mut q = pf.borrow_mut(); q.state = "dive"; q.hits = 0.0; q.target = (bt.units[t].tile_r as f64, bt.units[t].tile_c as f64); }
                hover(bt, e2, false);
                let mut bs = BuffSpec::new("boss:sortie"); bs.persist = true; bs.flags = Some(Flags::of(&["disarm"])); bt.add_buff(e2, bs);
                if let Some(bl) = hand.and_then(|h| branch_route(&tpl, &format!("{}_blink", h))) {
                    if let Some(st) = bl.get("start").and_then(|x| x.as_array()) { bt.units[e2].x = st[1].as_f64().unwrap_or(f64::NAN); bt.units[e2].y = st[0].as_f64().unwrap_or(f64::NAN); }
                }
            })), ..Default::default() });
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// 盐风主教昆图斯 (boss_4)

/// 【断裂生殖】 stun and radius; 【崩坍】 delay and targets per form; 【物种爆发】 delay
const TENTACLE_STUN: f64 = 5.0;
const TENTACLE_RADIUS: f64 = 1.0;
const ROCKFALL_DELAY: f64 = 1.0;
const ROCKFALL_TARGETS: [usize; 3] = [2, 4, 8];
const DOOM_DELAY: f64 = 4.0;

struct QuintusP { stage: usize, t0: f64, stage_at: f64, tent: f64 }

/// list.sort((p, q) => q.s.def - p.s.def || aggroCmp(p, q))
fn by_def_desc(b: &mut Battle, l: Vec<UId>) -> Vec<UId> {
    let mut k: Vec<(UId, f64, (f64, f64))> = l.into_iter().map(|u| { let d = b.units[u].s().def; (u, d, aggro_key(b, u)) }).collect();
    k.sort_by(|p, q| crate::sim::queries::js_chain(&[q.1 - p.1, aggro_cmp(p.2, q.2)]));
    k.into_iter().map(|x| x.0).collect()
}

fn kit_quintus(b: &Battle, ab: &Rc<RefCell<EnemyAb>>, tpl: &Tpl) -> Vec<Ability> {
    let a0 = ab.borrow();
    let p = Rc::new(RefCell::new(QuintusP { stage: 0, t0: 0.0, stage_at: 0.0, tent: 0.0 }));
    let stage_skills: [&[&str]; 3] = [&["Tidewater", "Rockfall", "SummonTentac"], &["TidewaterG1", "RockfallG1", "SummonTentacG1"], &["TidewaterG2", "RockfallG2", "SummonTentacG2", "Doom"]];
    let atk_ratio = a0.t(&["epdamage.attack@ep_damage_ratio"]).unwrap_or(0.0);
    let g1 = (a0.t(&["growup1.hp_ratio"]).unwrap_or(1.0), a0.t(&["growup1.interval"]).unwrap_or(f64::INFINITY));
    let g2 = (a0.t(&["growup2.hp_ratio"]).unwrap_or(1.0), a0.t(&["growup2.interval"]).unwrap_or(f64::INFINITY));
    let atkup = [0.0, a0.t(&["atkup1.atk"]).unwrap_or(0.0), a0.t(&["atkup2.atk"]).unwrap_or(0.0)];
    let grow = { let p = p.clone(); move |bt: &mut Battle, e2: UId, n: usize| {
        { let mut q = p.borrow_mut(); q.stage = n; q.stage_at = bt.time; }
        let mut bs = BuffSpec::new("boss:grow"); bs.persist = true; bs.visible = true; bs.mods = Some(vec![("atkPct".into(), atkup[n])]); bt.add_buff(e2, bs);
        if let Some(x) = ab_of_opt(bt, e2) { for a in x.borrow().list.iter() { if a.st.borrow().get("qstage").and_then(|v| v.as_u64()) == Some(n as u64) { a.set("left", a.icd.into()); } } }
    } };
    let (p1, p2) = (p.clone(), p.clone());
    let mut list = vec![Ability {
        spawn: spawn_fn(move |bt, e2, _a| { { let mut q = p1.borrow_mut(); q.t0 = bt.time; q.stage_at = bt.time; } bt.units[e2].eprofile.max_targets = 2.0; }),
        before: ab_fn(|c, bt, e2, _a| { // 同时攻击防御最高的两个单位
            let r = { let r = bt.units[e2].base.range_radius; if r != 0.0 && !r.is_nan() { r } else { 99.0 } };
            let l = targets_near(bt, e2, r);
            let l = by_def_desc(bt, l);
            if !l.is_empty() { c.targets = l.into_iter().take(2).collect(); }
            false
        }),
        dealt: ab_fn(move |c, bt, e2, _a| { if let Some(t) = c.target { let atk = bt.units[e2].s().atk; elem(bt, e2, t, "neural", atk * atk_ratio); } false }),
        iv: 0.25,
        tick: tick_fn(move |bt, e2, _a, _dt| {
            let lost = 1.0 - bt.units[e2].hp_ratio();
            let (st, t0, sa) = { let q = p2.borrow(); (q.stage, q.t0, q.stage_at) };
            if st == 0 && (lost >= g1.0 || bt.time - t0 >= g1.1) { grow(bt, e2, 1); }
            else if st == 1 && (lost >= 2.0 * g2.0 || bt.time - sa >= g2.1) { grow(bt, e2, 2); }
        }),
        ..Default::default()
    }];
    for (stage, names) in stage_skills.iter().enumerate() {
        for name in names.iter() {
            let s = match sk(&a0, name) { Some(s) => s, None => continue };
            let kind: String = { let n = name.to_string(); if n.len() > 2 && n.as_bytes()[n.len() - 2] == b'G' && n.as_bytes()[n.len() - 1].is_ascii_digit() { n[..n.len() - 2].to_string() } else { n } };
            let phases = if kind == "SummonTentac" {
                let bid = s.get("bs").and_then(|x| x.get("branch_id")).and_then(|x| x.as_str()).unwrap_or("dslily_dstnta");
                tpl.as_ref().and_then(|t| t.get("branches")).and_then(|x| x.get(bid)).and_then(|x| x.as_array()).filter(|a| !a.is_empty()).map(|a| a.len() as f64).unwrap_or(f64::INFINITY)
            } else { f64::INFINITY };
            let (pc, pf) = (p.clone(), p.clone());
            let tpl = tpl.clone();
            let k2 = kind.clone();
            let a = Ability { cd: Some(sknum(Some(&s), "cd")), icd: sknum(Some(&s), "icd"), pr: sknum(Some(&s), "pr"), atk: true, own: kind != "Tidewater" && kind != "Rockfall",
                clip: super::ids::boss_quintus_clip(b, &kind),
                cond: Some(Rc::new(move |_bt: &mut Battle, _e: UId, _a: &Rc<Ability>| { let q = pc.borrow(); q.stage == stage && q.tent < phases })),
                fire: Some(Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| quintus_fire(bt, e2, &k2, &s, &pf, &tpl))),
                ..Default::default() };
            a.set("qstage", json!(stage));
            list.push(a);
        }
    }
    list
}

fn quintus_fire(b: &mut Battle, e: UId, kind: &str, s: &Value, p: &Rc<RefCell<QuintusP>>, tpl: &Tpl) {
    let bbv = |k: &str| skb(Some(s), k, 0.0);
    match kind {
        "Tidewater" => { // 【大潮】
            for u in super::ekits::field_allies(b, e) {
                let atk = b.units[e].s().atk; hurt(b, e, u, atk * bbv("atk_scale"), "arts");
                let atk = b.units[e].s().atk; elem(b, e, u, "neural", atk * bbv("ep_damage_ratio"));
            }
        }
        "Rockfall" => { // 【崩坍】
            let n = ROCKFALL_TARGETS[p.borrow().stage.min(ROCKFALL_TARGETS.len() - 1)];
            let l = all_targets(b, e);
            let ts: Vec<UId> = by_def_desc(b, l).into_iter().take(n).collect();
            let sc = bbv("atk_scale");
            for t in ts {
                b.after(ROCKFALL_DELAY, Rc::new(move |bt: &mut Battle, _s| { if bt.units[e].alive && bt.units[t].alive { let atk = bt.units[e].s().atk; hurt(bt, e, t, atk * sc, "phys"); } }), Owner::Unit(e), false);
            }
        }
        "SummonTentac" => { // 【断裂生殖】
            let bid = s.get("bs").and_then(|x| x.get("branch_id")).and_then(|x| x.as_str()).unwrap_or("dslily_dstnta");
            let mut spots: Vec<(f64, f64)> = vec![];
            if let Some(br) = tpl.as_ref().and_then(|t| t.get("branches")).and_then(|x| x.get(bid)).and_then(|x| x.as_array()).filter(|a| !a.is_empty()) {
                let i = (p.borrow().tent as usize).min(br.len() - 1);
                let phase = br[i].as_array().cloned().unwrap_or_default();
                let devs = tpl.as_ref().and_then(|t| t.get("devices")).and_then(|x| x.as_array()).cloned().unwrap_or_default();
                for a in phase {
                    let d = devs.iter().find(|x| x.get("alias").is_some() && x.get("alias") == a.get("key"));
                    if let Some(pos) = d.and_then(|d| d.get("pos")).and_then(|x| x.as_array()).filter(|_| true) { spots.push((pos[0].as_f64().unwrap_or(f64::NAN), pos[1].as_f64().unwrap_or(f64::NAN))); }
                }
            }
            if spots.is_empty() { let l = all_targets(b, e); if let Some(i) = b.rng.pick_idx(l.len()) { spots = vec![(b.units[l[i]].tile_r as f64, b.units[l[i]].tile_c as f64)]; } }
            p.borrow_mut().tent += 1.0;
            for (r, c) in spots {
                for u in area_allies(b, e, c, r, TENTACLE_RADIUS) { b.apply_status(u, "stun", crate::sim::status::StatusOpts { duration: Some(TENTACLE_STUN), source: Some(e), ..Default::default() }); }
            }
        }
        "Doom" => { // 【物种爆发】
            let v = bbv("value").abs();
            b.after(DOOM_DELAY, Rc::new(move |bt: &mut Battle, _s| { if bt.units[e].alive { super::ekits::lp_loss(bt, v, "speciesBurst", Some(e)); } }), Owner::Unit(e), false);
        }
        k => todo!("昆图斯 skill {}", k),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// 阿利斯泰尔，帝国余晖 (boss_6) + its equipment

/// enemy SP per second [ASSUMED]; 莫非王土 delay after each 王权号令 [ASSUMED]; the equipment keys
const ENEMY_SP_PER_SEC: f64 = 1.0;
const ANIMATE_DELAY: f64 = 2.0;
const EQUIP_KEYS: [&str; 3] = ["enemy_10028_vtswd", "enemy_10029_vtshld", "enemy_10030_vtwand"];

/// Math.sign
fn js_sign(v: f64) -> f64 { if v > 0.0 { 1.0 } else if v < 0.0 { -1.0 } else { v } }

struct LionP { sp: f64, adv: bool, next_anim: Option<f64>, wand: bool }

fn kit_lion(b: &Battle, e: UId, ab: &Rc<RefCell<EnemyAb>>) -> Vec<Ability> {
    let a0 = ab.borrow();
    let (eq, eq_a, st, st_a, su) = (sk(&a0, "equip"), sk(&a0, "equipA"), sk(&a0, "store"), sk(&a0, "storeA"), sk(&a0, "Suicide"));
    let p = Rc::new(RefCell::new(LionP { sp: 0.0, adv: false, next_anim: None, wand: false }));
    let disarm = b.data.get_enemy("enemy_10030_vtwand").and_then(|d| d.talent.get("1.disarmed_duration").and_then(|x| x.as_f64())).unwrap_or(0.0);
    let range = move |bt: &Battle| { let r = bt.units[e].base.range_radius; if r != 0.0 && !r.is_nan() { r } else { 3.4 } };
    let cost = match &eq { Some(s) => { let sp = sknum(Some(s), "sp"); if sp > 0.0 { sp } else { 25.0 } } None => f64::INFINITY };
    let equipment = |bt: &Battle| { let mut l: Vec<UId> = bt.enemies.iter().copied().filter(|&q| bt.units[q].alive && EQUIP_KEYS.contains(&bt.units[q].def_id.as_str())).collect(); l.sort_by_key(|&q| bt.units[q].spawn_seq); l };
    let atk_of = |s: &Option<Value>| s.as_ref().and_then(|x| x.get("bb")).and_then(|x| x.get("atk_scale")).and_then(|x| x.as_f64()).filter(|v| *v != 0.0 && !v.is_nan()).unwrap_or(0.0);
    let decree = { let p = p.clone(); let (eq, eq_a) = (eq.clone(), eq_a.clone()); move |bt: &mut Battle, e2: UId| -> bool { // 【王权号令】
        let skv = if p.borrow().adv && eq_a.is_some() { eq_a.clone() } else { eq.clone() };
        let r = range(bt);
        let l = targets_near(bt, e2, r);
        let t = match bt.rng.pick_idx(l.len()) { Some(i) => l[i], None => return false };
        let (r0, c0) = (bt.units[t].tile_r, bt.units[t].tile_c);
        let tiles = [(r0, c0), (r0 + 1, c0), (r0 - 1, c0), (r0, c0 + 1), (r0, c0 - 1)];
        let sc = atk_of(&skv);
        for u in super::ekits::area_allies_in_tiles(bt, e2, r0, c0, true, 1) { let atk = bt.units[e2].s().atk; hurt(bt, e2, u, atk * sc, "phys"); }
        let taken = equipment(bt);
        let free: Vec<(i32, i32)> = tiles.iter().copied().filter(|&(r, c)| bt.grid.in_rect(r, c) && bt.grid.is_low(r, c) && bt.grid.ground_passable(r, c, false) && bt.unit_at(r, c).is_none()
            && !taken.iter().any(|&q| crate::jsmath::round(bt.units[q].y) as i32 == r && crate::jsmath::round(bt.units[q].x) as i32 == c)).collect();
        if let Some(i) = bt.rng.pick_idx(free.len()) {
            let spot = free[i];
            let key = EQUIP_KEYS[bt.rng.pick_idx(EQUIP_KEYS.len()).unwrap()];
            let route = json!({ "motion": "FLY", "start": [spot.0, spot.1], "end": [spot.0, spot.1], "steps": [{ "t": "wait", "s": 99999 }] });
            let pd = Pending { time: 0.0, enemy_key: key.to_string(), route_index: 0, route, mods: Value::Null, source_player_id: None, bounty: Value::Null,
                tag: Some("part".into()), owner_player_id: bt.units[e2].owner_id.clone(), pos: Some((spot.0 as f64, spot.1 as f64)), seq: 0, count_in_total: Some(false), counted: false, in_total: false, precounted: false };
            bt.spawn_enemy(key, &pd, false);
        }
        true
    } };
    let animate = { let p = p.clone(); let (st, st_a) = (st.clone(), st_a.clone()); move |bt: &mut Battle, e2: UId| { // 【莫非王土】
        let adv = p.borrow().adv && st_a.is_some();
        let n = if adv { skb(st_a.as_ref(), "max_target", 2.0) } else { 1.0 };
        let skv = if adv { st_a.clone() } else { st.clone() };
        let l = equipment(bt);
        // equipment.slice(-n): the latest n (slice(-0) is all of them)
        let k = n.trunc();
        let start = if k == 0.0 || k.is_nan() { 0 } else if k > 0.0 { l.len().saturating_sub(k as usize) } else { (-k as usize).min(l.len()) };
        for q in l[start..].to_vec() {
            match bt.units[q].def_id.as_str() {
                "enemy_10028_vtswd" => {
                    let r = range(bt);
                    let ts = targets_near(bt, e2, r);
                    if let Some(i) = bt.rng.pick_idx(ts.len()) { let atk = bt.units[e2].s().atk; hurt(bt, e2, ts[i], atk * atk_of(&skv), "phys"); }
                }
                "enemy_10029_vtshld" => {
                    let sd = { let s = js_sign(bt.units[q].x - bt.units[e2].x); if s == 0.0 || s.is_nan() { -1.0 } else { s } };
                    let bbf = |k: &str| skv.as_ref().and_then(|x| x.get("bb")).and_then(|x| x.get(k)).and_then(|x| x.as_f64()).filter(|v| *v != 0.0 && !v.is_nan()).unwrap_or(0.0);
                    let mut bs = BuffSpec::new("boss:vest"); bs.shield = Some(bbf("dynamic")); bs.persist = true; bs.visible = true;
                    bs.data.insert("side".into(), json!(sd)); bs.data.insert("cut".into(), json!(bbf("damage_resistance")));
                    bt.add_buff(e2, bs);
                }
                _ => { p.borrow_mut().wand = true; }
            }
            bt.kill(q, None);
        }
    } };
    let (p1, p2, p3, p4, pc, pf) = (p.clone(), p.clone(), p.clone(), p.clone(), p.clone(), p.clone());
    let adv = (a0.t(&["advance.hp_ratio"]).unwrap_or(0.0), a0.t(&["advance.def"]).unwrap_or(0.0), a0.t(&["advance.magic_resistance"]).unwrap_or(0.0));
    let mut out = vec![Ability {
        tick: tick_fn(move |bt, e2, _a, dt| {
            if !p1.borrow().adv && bt.units[e2].hp_ratio() <= adv.0 {
                p1.borrow_mut().adv = true;
                let mut bs = BuffSpec::new("boss:advance"); bs.persist = true; bs.visible = true; bs.mods = Some(vec![("defPct".into(), adv.1), ("resFlat".into(), adv.2)]); bt.add_buff(e2, bs);
            }
            if !can_cast(bt, e2, false) { return; }
            p1.borrow_mut().sp += dt * ENEMY_SP_PER_SEC;
            if equipment(bt).is_empty() { p1.borrow_mut().next_anim = None; return; }
            if p1.borrow().next_anim.is_none() { p1.borrow_mut().next_anim = Some(bt.time + ANIMATE_DELAY); }
            if bt.time >= p1.borrow().next_anim.unwrap() { animate(bt, e2); p1.borrow_mut().next_anim = Some(bt.time + if cost.is_finite() { cost } else { ANIMATE_DELAY }); }
        }),
        hit_in: ab_fn(|c, bt, e2, _a| { // vest: damage from its side ×(1 − damage_resistance) while the barrier holds
            let v = match bt.units[e2].find_buff("boss:vest") { Some(v) => v, None => return false };
            let (sh, side, cut) = { let v = v.borrow(); (v.shield, v.data.get("side").and_then(|x| x.as_f64()).unwrap_or(f64::NAN), v.data.get("cut").and_then(|x| x.as_f64()).unwrap_or(0.0)) };
            if let Some(s) = c.source { if sh > 0.0 && js_sign(bt.units[s].x - bt.units[e2].x) == side { if let Some(d) = &c.info { d.borrow_mut().mul *= 1.0 - cut; } } }
            false
        }),
        hit_out: ab_fn(move |c, _bt, _e2, _a| { if p2.borrow().wand { if let Some(d) = &c.info { if d.borrow().is_attack { d.borrow_mut().typ = "arts".into(); } } } false }),
        dealt: ab_fn(move |c, bt, e2, _a| {
            if !p3.borrow().wand { return false; }
            p3.borrow_mut().wand = false;
            if disarm > 0.0 { if let Some(t) = c.target { bt.apply_status(t, "disarm", crate::sim::status::StatusOpts { duration: Some(disarm), source: Some(e2), ..Default::default() }); } }
            false
        }),
        ..Default::default()
    }];
    let _ = p4;
    if let Some(s) = &eq {
        out.push(Ability { cd: Some(0.0), icd: 0.0, pr: sknum(Some(s), "pr"), atk: true, clip: super::ids::boss_attack_skill_clip(b, &b.units[e].def_id, "equip"),
            cond: Some(Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| { if pc.borrow().sp < cost { return false; } let r = range(bt); !targets_near(bt, e2, r).is_empty() })),
            fire: Some(Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| { if decree(bt, e2) { pf.borrow_mut().sp = 0.0; } })), ..Default::default() });
    }
    if let Some(s) = su {
        let s0 = s.clone();
        out.push(skill_ab(b, e, &s0, Some("Suicide"), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| { // 【斥退】
            let sc = skb(Some(&s), "atk_scale", 0.0);
            for u in super::ekits::field_allies(bt, e2) { let atk = bt.units[e2].s().atk; hurt(bt, e2, u, atk * sc, "arts"); }
            super::ekits::lp_loss(bt, skb(Some(&s), "value", 0.0).abs(), "repel", Some(e2));
        }), None));
    }
    out
}

fn kit_equip() -> Vec<Ability> {
    vec![Ability { spawn: spawn_fn(|bt, e2, _a| { let mut bs = BuffSpec::new("boss:equip"); bs.persist = true; bs.flags = Some(Flags::of(&["invulnerable", "untargetable", "noMove"])); bt.add_buff(e2, bs); }), ..Default::default() }]
}

// ---------------------------------------------------------------------------------------------------------------
// “萨米的意志” (boss_7)

struct DeerP { low: bool, acc: f64, held_until: f64, turn: i64 }

/// fairOrder(b, e, list, P): the engine priority (one player: byPriority)
/// fairOrder(b, e, list, P): the engine's priority (blocker → taunt → latest deployed), and on a pair field the top tier taken
/// in turns between the players' units, starting with the next player each call (`turn` = P.turn) [ASSUMED fairness rule]
fn fair_order(b: &mut Battle, e: UId, l: Vec<UId>, turn: &mut i64) -> Vec<UId> {
    let l = super::ekits::by_priority(b, e, l);
    if b.players.len() < 2 || l.len() < 2 { return l; }
    let blocked_by = b.units[e].blocked_by;
    let mut key = |b: &mut Battle, u: UId| -> (i32, f64) { (if blocked_by == Some(u) { 0 } else { 1 }, { let t = b.units[u].s().taunt; if t.is_nan() { 0.0 } else { t } }) };
    let top = key(b, l[0]);
    let (mut tier, mut rest) = (vec![], vec![]);
    for &u in &l { if key(b, u) == top { tier.push(u); } else { rest.push(u); } }
    let ids: Vec<Option<String>> = b.players.iter().map(|p| Some(p.player_id.clone())).collect();
    *turn = (*turn + 1).rem_euclid(ids.len() as i64);
    let mut queues: Vec<std::collections::VecDeque<UId>> = ids.iter().map(|pid| tier.iter().copied().filter(|&u| b.units[u].owner_id == *pid).collect()).collect();
    let mut out: Vec<UId> = vec![];
    let mut k = 0usize;
    while out.len() < tier.len() && k < tier.len() * ids.len() + ids.len() {
        let q = &mut queues[(*turn as usize + k) % ids.len()];
        if let Some(u) = q.pop_front() { out.push(u); }
        k += 1;
    }
    for &u in &tier { if !out.contains(&u) { out.push(u); } }
    out.extend(rest);
    out
}

fn kit_deer(b: &Battle, e: UId, ab: &Rc<RefCell<EnemyAb>>) -> Vec<Ability> {
    let a0 = ab.borrow();
    let dr = a0.t(&["Madness.damage_resistance"]).unwrap_or(0.0);
    let atk_n = a0.t(&["Madness.enemy_smdeer_mad[attack].max_cnt"]).unwrap_or(1.0);
    let sk_n = a0.t(&["Madness.enemy_smdeer_mad[skill].max_target"]).unwrap_or(1.0);
    let (lasso, doom) = (sk(&a0, "Lasso"), sk(&a0, "Doom"));
    let p = Rc::new(RefCell::new(DeerP { low: false, acc: f64::INFINITY, held_until: 0.0, turn: -1 }));
    let (p1, p2) = (p.clone(), p.clone());
    let mut out = vec![Ability {
        spawn: spawn_fn(|bt, e2, _a| { bt.units[e2].eprofile.no_attack = true; }),
        tick: tick_fn(move |bt, e2, _a, dt| {
            if !p1.borrow().low && bt.units[e2].hp_ratio() < 0.5 {
                p1.borrow_mut().low = true;
                let mut bs = BuffSpec::new("boss:madness"); bs.persist = true; bs.visible = true; bs.mods = Some(vec![("physTakenMul".into(), 1.0 - dr), ("artsTakenMul".into(), 1.0 - dr)]); bt.add_buff(e2, bs);
            }
            if !can_cast(bt, e2, false) { return; }
            p1.borrow_mut().acc += dt;
            let iv = bt.units[e2].s().interval;
            if p1.borrow().acc < iv || bt.time < p1.borrow().held_until { return; }
            let l = all_targets(bt, e2);
            let cands = { let mut t = p1.borrow().turn; let r = fair_order(bt, e2, l, &mut t); p1.borrow_mut().turn = t; r };
            if cands.is_empty() { return; }
            p1.borrow_mut().acc = 0.0;
            if let Some(cast) = attack_turn_skill(bt, e2, false) { p1.borrow_mut().held_until = bt.time + if cast.clip > 0.0 { cast.clip } else { 0.0 }; return; }
            let want = if p1.borrow().low { atk_n } else { 1.0 };
            let mut cols: Vec<i32> = vec![];
            for t in cands { let c = bt.units[t].tile_c; if !cols.contains(&c) { cols.push(c); } if cols.len() as f64 >= want { break; } }
            for c in cols { // 【冰凌】 the whole column
                let hit: Vec<UId> = super::ekits::field_allies(bt, e2).into_iter().filter(|&u| bt.units[u].tile_c == c).collect();
                for u in hit { let atk = bt.units[e2].s().atk; bt.deal_damage(Some(e2), u, crate::sim::attack::DmgOpts { amount: atk, typ: "phys".into(), is_attack: true, ..Default::default() }); }
            }
            bt.units[e2].last_attack_at = bt.time;
            bt.units[e2].ustats.attacks += 1.0;
        }),
        ..Default::default()
    }];
    if let Some(s) = lasso {
        let s0 = s.clone();
        out.push(skill_ab(b, e, &s0, Some("Lasso"), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| { // 【自然涌动】
            let n = if p2.borrow().low { sk_n } else { skb(Some(&s), "max_target", 1.0) };
            let dur = skb(Some(&s), "projectile_life_time", 0.0);
            let sc = skb(Some(&s), "atk_scale", 0.0);
            let l = all_targets(bt, e2);
            let l = { let mut t = p2.borrow().turn; let r = fair_order(bt, e2, l, &mut t); p2.borrow_mut().turn = t; r };
            let k = (n.max(0.0).floor() as usize).min(l.len());
            for t in l.into_iter().take(k) {
                bt.apply_status(t, "stun", crate::sim::status::StatusOpts { duration: Some(dur), source: Some(e2), ..Default::default() });
                let mut bs = BuffSpec::new("boss:surge"); bs.duration = Some(dur); bs.interval = 1.0; bs.visible = true;
                bs.on_tick = Some(Rc::new(move |b3: &mut Battle, unit: UId, _bf: &crate::sim::BuffRef, _dt: f64| {
                    let atk = b3.units[e2].s().atk;
                    b3.deal_damage(Some(e2), unit, crate::sim::attack::DmgOpts { amount: atk * sc, typ: "arts".into(), can_dodge: Some(false), ignore_select: true, tags: vec!["enemyAbility".into()], ..Default::default() });
                }));
                bt.add_buff(t, bs);
            }
        }), Some(Rc::new(move |bt: &mut Battle, _e2: UId, _a: &Rc<Ability>| !all_targets(bt, e).is_empty()))));
    }
    if let Some(s) = doom {
        let s0 = s.clone();
        out.push(skill_ab(b, e, &s0, Some("Doom"), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| {
            let sc = skb(Some(&s), "atk_scale", 0.0);
            for u in super::ekits::field_allies(bt, e2) { let atk = bt.units[e2].s().atk; hurt(bt, e2, u, atk * sc, "arts"); }
            super::ekits::lp_loss(bt, skb(Some(&s), "value", 0.0).abs(), "samiDoom", Some(e2));
        }), None));
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// “碎铳之簧” (法术 / 元素 / 频次护盾)

const SPRING_BOUNCE_FALLOFF: f64 = 0.85;
const SPRING_BOUNCE_RANGE: f64 = 2.0;
const SPRING_COMBO_HITS: usize = 10;
const SPRING_SHARE_TAG: &str = "springShare";
/// the share of a part's damage taken that its leader loses (PART_TRANSFER)
const PART_TRANSFER: f64 = 1.0;

struct SpringP { up: bool, down_at: Option<f64> }

/// transfer(b, c): a spring's damage taken passes to the highest-aggro gun, and split over the other springs
fn spring_transfer(b: &mut Battle, e: UId, amount: f64, cancelled: bool, dmg: &crate::sim::attack::DamageInfo, source: Option<UId>, credit: Option<UId>) {
    if !(amount > 0.0) || cancelled || dmg.tags.iter().any(|t| t == "hpLoss" || t == SPRING_SHARE_TAG) { return; }
    let credit = source.or(credit).filter(|&u| b.units[u].side == Side::Ally);
    let guns: Vec<UId> = b.enemies.iter().copied().filter(|&o| b.units[o].alive && is_gun(b, o)).collect();
    let mut k: Vec<(UId, (f64, f64))> = guns.into_iter().map(|g| (g, aggro_key(b, g))).collect();
    k.sort_by(|p, q| crate::sim::queries::js_chain(&[aggro_cmp(p.1, q.1)]));
    let amt = amount * PART_TRANSFER;
    if let Some(&(g, _)) = k.first() { b.deal_hp_lose_from(g, amt, credit, vec![], true, false, Some(dmg)); }
    let others: Vec<UId> = b.enemies.iter().copied().filter(|&o| b.units[o].alive && o != e && is_spring(b, o)).collect();
    let n = others.len() as f64;
    for t in others { b.deal_hp_lose_from(t, amt / n, credit, vec![SPRING_SHARE_TAG.to_string()], true, false, Some(dmg)); }
}

fn kit_spring(b: &Battle, e: UId, ab: &Rc<RefCell<EnemyAb>>) -> Vec<Ability> {
    let a0 = ab.borrow();
    let key = b.units[e].def_id.clone();
    let kind: &'static str = if key.contains("9018") { "arts" } else if key.contains("9019") { "element" } else { "hits" };
    let t = |k: &str, d: f64| a0.t(&[k]).unwrap_or(d);
    let (scale, regen, shield_ratio, max_hits, atk_scale, ep) = (t("1.damage_scale", 1.0), t("1.regenerate_duration", 0.0), t("1.shield_ratio", 0.0), t("1.block_damage_max_times", 0.0), t("1.atk_scale", 0.0), t("1.ep_damage_ratio", 0.0));
    let p = Rc::new(RefCell::new(SpringP { up: false, down_at: None }));
    let drop: Rc<dyn Fn(&mut Battle)> = { let p = p.clone(); Rc::new(move |bt: &mut Battle| {
        { let mut q = p.borrow_mut(); q.up = false; q.down_at = Some(bt.time); } bt.remove_buff_key(e, "boss:springShield");
        // The 9019 / 9020 regenerate buff carries SILENCED for regenerate_duration. 9018's flags are empty.
        if kind != "arts" && regen > 0.0 {
            let mut bs = BuffSpec::new("boss:springRegen"); bs.duration = Some(regen); bs.flags = Some(Flags::of(&["silence"])); bs.status = Some("silence".into()); bs.visible = true;
            bt.add_buff(e, bs);
        }
    }) };
    let raise: Rc<dyn Fn(&mut Battle)> = { let p = p.clone(); let drop = drop.clone(); Rc::new(move |bt: &mut Battle| {
        p.borrow_mut().up = true;
        let mut bs = BuffSpec::new("boss:springShield"); bs.persist = true; bs.visible = true; bs.keep_empty_shield = true;
        if kind == "arts" { let mh = bt.units[e].s().max_hp; bs.shield = Some(mh * shield_ratio); bs.shield_type = Some(json!("arts")); }
        else if kind == "hits" { bs.shield_hits = max_hits; }
        let p1 = p.clone();
        bs.injury_fn = Some(Rc::new(move |_bt: &mut Battle, ev: &mut crate::sim::attack::InjuryEvent| {
            if !p1.borrow().up { return; }
            let normal = ev.dmg.borrow().attack_type == "NORMAL";
            if (kind == "arts" && ev.typ == "phys" && normal) || (kind == "element" && (ev.typ == "phys" || ev.typ == "arts")) { ev.amount *= scale; }
        }));
        let (p2, d2) = (p.clone(), drop.clone());
        bs.observe_fn = Some(Rc::new(move |bt: &mut Battle, ev: &crate::sim::attack::ObserveEvent| {
            if !p2.borrow().up { return; }
            let (sh, shh) = { let bf = ev.buff.borrow(); (bf.shield, bf.shield_hits) };
            if (kind == "arts" && !(sh > 1e-6)) || (kind == "hits" && !(shh > 0.0)) { d2(bt); return; }
            let src = match ev.source { Some(s) if bt.units[s].alive => s, _ => return };
            if kind != "arts" || ev.typ != "phys" || ev.dmg.borrow().attack_type != "NORMAL" { return; }
            let atk = bt.units[e].s().atk;
            let rider: Rc<dyn Fn(&mut Battle)> = Rc::new(move |b3: &mut Battle| {
                if !b3.units[src].alive { return; }
                let atk = b3.units[e].s().atk;
                if !(atk * ep > 0.0) { return; }
                b3.deal_damage(Some(e), src, crate::sim::attack::DmgOpts { amount: atk * ep, typ: "element".into(), element: Some("erosion".into()), ignore_select: true, tags: vec!["enemyAbility".into(), "springCounter".into()], ..Default::default() });
            });
            bt.deal_damage_req(None, Some(e), src, crate::sim::attack::DmgOpts { amount: atk * atk_scale, typ: "phys".into(), attack_type: Some("ADDITION".into()), apply_way: Some("NONE".into()),
                calculation: Some("precomputed".into()), ignore_select: true, tags: vec!["springCounter".into()], ..Default::default() }, Some(rider));
        }));
        bt.add_buff(e, bs);
        // actrpb_t_1[renegerate] / actrpc_t_1[regenerate] ON_BUFF_FINISH ClearEnemySp. actrpa has neither.
        if kind != "arts" {
            if let Some(ab) = ab_of_opt(bt, e) { let list = ab.borrow().list.clone(); for a in list { if a.attack.is_some() { a.set("n", json!(0)); } } }
            bt.remove_buff_key(e, "boss:springRegen");
        }
    }) };
    let (p1, r1, r2, d1) = (p.clone(), raise.clone(), raise.clone(), drop.clone());
    let mut out = vec![Ability {
        spawn: spawn_fn(move |bt, e2, _a| {
            let mut bs = BuffSpec::new("boss:springUnblockable"); bs.persist = true; bs.flags = Some(Flags::of(&["unblockable"])); bt.add_buff(e2, bs);
            r1(bt);
            if kind == "arts" {
                bt.on("modifierApplied", Rc::new(move |b3: &mut Battle, c: &mut Ctx| {
                    if c.target != Some(e) { return; }
                    let d = match &c.info { Some(d) => d.borrow().clone(), None => return };
                    spring_transfer(b3, e, c.amount, false, &d, c.source, c.credit);
                }), 0.0, Owner::Unit(e2), false);
            } else {
                let mut bs = BuffSpec::new("boss:springShare"); bs.persist = true;
                bs.observe_fn = Some(Rc::new(move |b3: &mut Battle, ev: &crate::sim::attack::ObserveEvent| { let d = ev.dmg.borrow().clone(); spring_transfer(b3, e, ev.amount, ev.cancelled, &d, ev.source, ev.credit); }));
                bt.add_buff(e2, bs);
            }
        }),
        burst: ab_fn(move |_c, bt, _e2, _a| { if kind == "element" && p1.borrow().up { d1(bt); } false }),
        tick: { let p = p.clone(); tick_fn(move |bt, e2, _a, dt| {
            let regen_now = { let q = p.borrow(); !q.up && q.down_at.map(|d| bt.time - d >= regen).unwrap_or(false) };
            if regen_now { r2(bt); }
            let ab = match ab_of_opt(bt, e2) { Some(x) => x, None => return };
            let d = match ab.borrow().mem.get("dash").filter(|x| !x.is_null()).cloned() { Some(d) => d, None => return };
            if unbalanced_now(bt, e2) { return; }
            let gun = d["gun"].as_u64().map(|x| x as UId).filter(|&g| bt.units[g].alive).or_else(|| nearest_of(bt, e, |bt, o| is_gun(bt, o)));
            if let Some(g) = gun { let sp = bt.units[e2].s().move_speed * d["mul"].as_f64().unwrap_or(1.0) * crate::sim::MOVE_SCALE * dt; let (gx, gy) = (bt.units[g].x, bt.units[g].y); step_toward(bt, e2, gx, gy, sp); }
            let (x, y) = (bt.units[e2].x, bt.units[e2].y);
            for u in area_allies(bt, e2, x, y, CHARGE_RADIUS) {
                let fresh = { let mut a = ab.borrow_mut(); let h = a.mem.get_mut("dash").and_then(|d| d.get_mut("hit")).and_then(|h| h.as_array_mut()).unwrap(); if h.iter().any(|v| v.as_u64() == Some(u as u64)) { false } else { h.push(json!(u)); true } };
                if fresh { let atk = bt.units[e2].s().atk; hurt(bt, e2, u, atk, "phys"); }
            }
            if bt.time >= d["until"].as_f64().unwrap_or(f64::INFINITY) { ab.borrow_mut().mem.insert("dash".into(), Value::Null); bt.remove_buff_key(e2, "boss:dash"); bt.units[e2].route.pts = None; }
        }) },
        ..Default::default()
    }];
    if (kind == "element" || kind == "hits") && sk(&a0, "1").is_some() {
        let s = sk(&a0, "1").unwrap();
        let nth = super::ekits::nth_of(Some(&s));
        let (times, ratio, sc) = { let f = |k: &str| s.get("bb").and_then(|b| b.get(k)).and_then(|x| x.as_f64()).filter(|v| *v != 0.0 && !v.is_nan()); (f("times").unwrap_or(1.0), f("ep_damage_ratio").unwrap_or(0.0), f("atk_scale").unwrap_or(0.0)) };
        let p2 = p.clone();
        out.push(Ability { attack: ab_fn(move |c, bt, e2, a| {
            if !p2.borrow().up { return false; }
            let n = a.getn("n") + 1.0; a.set("n", n.into());
            if n % nth != 0.0 { return false; }
            let t0 = match c.targets.iter().copied().find(|&u| bt.units[u].alive) { Some(t) => t, None => return false };
            if kind == "element" { // bouncing element bullet
                let mut t = Some(t0);
                let mut hit: Vec<UId> = vec![];
                let mut k = 0.0;
                while k < times { let cur = match t { Some(x) => x, None => break };
                    hit.push(cur);
                    let atk = bt.units[e2].s().atk; elem(bt, e2, cur, "erosion", atk * ratio * crate::detmath::powi(SPRING_BOUNCE_FALLOFF, k));
                    let (px, py) = (bt.units[cur].x, bt.units[cur].y);
                    let l: Vec<UId> = area_allies(bt, e2, px, py, SPRING_BOUNCE_RANGE).into_iter().filter(|u| !hit.contains(u)).collect();
                    let mut kk: Vec<(UId, f64, (f64, f64))> = l.into_iter().map(|u| { let d = crate::sim::detmath::hypot(bt.units[u].x - px, bt.units[u].y - py); (u, d, aggro_key(bt, u)) }).collect();
                    kk.sort_by(|p, q| crate::sim::queries::js_chain(&[p.1 - q.1, aggro_cmp(p.2, q.2)]));
                    t = kk.first().map(|x| x.0);
                    k += 1.0;
                }
            } else { // 十连击
                let mut i = 0; while i < SPRING_COMBO_HITS && bt.units[t0].alive { let atk = bt.units[e2].s().atk; hurt(bt, e2, t0, atk * sc, "phys"); i += 1; }
            }
            false
        }), ..Default::default() });
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// 假想敌：管 (boss_3 / boss_10) + 假想敌：弦 + “余音”

fn ab_str(b: &Battle, e: UId, k: &str) -> Option<String> { ab_of_opt(b, e).and_then(|a| a.borrow().mem.get(k).and_then(|x| x.as_str()).map(|s| s.to_string())) }
fn echoes_of(b: &Battle, form: &str) -> Vec<UId> {
    b.enemies.iter().copied().filter(|&o| b.units[o].alive && b.units[o].def_id == ECHO_KEY && ab_str(b, o, "form").as_deref() == Some(form)).collect()
}

/// setEchoForm(b, echo, form)
pub fn set_echo_form(b: &mut Battle, echo: UId, form: &str) {
    let ab = match ab_of_opt(b, echo) { Some(a) => a, None => return };
    let mods = {
        let mut a = ab.borrow_mut();
        a.mem.insert("form".into(), json!(form)); a.mem.insert("strikes".into(), json!(0));
        if form == "gold" { vec![("aspd".to_string(), a.t(&["1.attack_speed"]).unwrap_or(0.0))] }
        else { vec![("atkPct".to_string(), a.t(&["2.atk"]).unwrap_or(0.0)), ("moveMul".to_string(), 1.0 - a.t(&["2.move_speed"]).unwrap_or(0.0))] }
    };
    let mut bs = BuffSpec::new("boss:echoForm"); bs.persist = true; bs.visible = true; bs.mods = Some(mods);
    b.add_buff(echo, bs);
}

/// echoHit(b, echo): a pulse around the echo (FIFO for pulses earned while pulsing) + the strike count
pub fn echo_hit(b: &mut Battle, echo: UId) {
    let ab = match ab_of_opt(b, echo) { Some(a) => a, None => return };
    if !b.units[echo].alive { return; }
    let atk = b.units[echo].s().atk;
    {
        let mut a = ab.borrow_mut();
        let p = a.mem.entry("pulses").or_insert(json!([]));
        p.as_array_mut().unwrap().push(json!(atk));
        if a.mem.get("pulsing").and_then(|x| x.as_bool()).unwrap_or(false) { return; }
        a.mem.insert("pulsing".into(), json!(true));
    }
    let mut i = 0;
    loop {
        let atk = match ab.borrow().mem.get("pulses").and_then(|x| x.get(i)).and_then(|x| x.as_f64()) { Some(v) => v, None => break };
        i += 1;
        let (ex, ey) = (b.units[echo].x, b.units[echo].y);
        let (sc, ep) = { let a = ab.borrow(); (a.t(&["3.atk_scale"]).unwrap_or(0.0), a.t(&["3.ep_damage_ratio"]).unwrap_or(0.0)) };
        for u in area_allies(b, echo, ex, ey, ECHO_PULSE_RADIUS) {
            hurt(b, echo, u, atk * sc, "arts");
            elem(b, echo, u, "apoptosis", atk * ep);
        }
        let (need, form) = { let a = ab.borrow(); let form = a.mem.get("form").and_then(|x| x.as_str()).unwrap_or("").to_string(); (if form == "gold" { a.t(&["1.hit_times_to_switch"]) } else { a.t(&["2.hit_times_to_switch"]) }, form) };
        let strikes = { let mut a = ab.borrow_mut(); let s = a.mem.get("strikes").and_then(|x| x.as_f64()).unwrap_or(0.0) + 1.0; a.mem.insert("strikes".into(), json!(s)); s };
        if b.units[echo].alive { if let Some(n) = need { if n > 0.0 && strikes >= n { set_echo_form(b, echo, if form == "gold" { "dark" } else { "gold" }); } } }
    }
    let mut a = ab.borrow_mut();
    a.mem.insert("pulses".into(), json!([])); a.mem.insert("pulsing".into(), json!(false));
}

fn kit_echo(ab: &Rc<RefCell<EnemyAb>>) -> Vec<Ability> {
    let a0 = ab.borrow();
    let mut out = vec![Ability {
        spawn: spawn_fn(|bt, e, _a| {
            let h = token_hits(bt, e); set_hits(bt, e, h); hit_count(bt, e, true, false);
            bt.units[e].block_weight = ECHO_BLOCK_WEIGHT;
            set_echo_form(bt, e, "dark");
        }),
        // 受到伤害时以自身为中心造成一次范围伤害
        taken: ab_fn(|c, bt, e, _a| { if let Some(s) = c.source.or(c.credit) { if bt.units[s].side == Side::Ally { echo_hit(bt, e); } } false }),
        ..Default::default()
    }];
    if let Some(s) = sk(&a0, "Skill") {
        let (pg, pd) = (a0.t(&["4.ep_damage_ratio_passion"]).unwrap_or(0.0), a0.t(&["4.ep_damage_ratio_depassion"]).unwrap_or(0.0));
        out.push(Ability { cd: Some(sknum(Some(&s), "cd")), icd: sknum(Some(&s), "icd"), pr: sknum(Some(&s), "pr"),
            fire: Some(Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| { // 合奏
                let gold = ab_str(bt, e, "form").as_deref() == Some("gold");
                let (r, ratio) = if gold { (ECHO_ENSEMBLE_GOLD, pg) } else { (ECHO_ENSEMBLE_DARK, pd) };
                let (x, y) = (bt.units[e].x, bt.units[e].y);
                for u in area_allies(bt, e, x, y, r) { let atk = bt.units[e].s().atk; hurt(bt, e, u, atk, "arts"); let atk = bt.units[e].s().atk; elem(bt, e, u, "apoptosis", atk * ratio); }
            })), ..Default::default() });
    }
    out
}

/// pipeCore(ab, e, b, tpl, { form, prefix }): the summon loop and the strikes on its own form of 余音
fn pipe_core(ab: &EnemyAb, tpl: &Tpl, form: &'static str, prefix: &str) -> Ability {
    let hi = ab.t(&[&format!("1.{}_t_1[high_hp].interval", prefix)]).unwrap_or(40.0);
    let lo = ab.t(&[&format!("1.{}_t_1[low_hp].interval", prefix)]).unwrap_or(hi);
    let thr = ab.t(&["1.hp_ratio"]).unwrap_or(0.0);
    let key = ab.t_s.get("1.enemy_key").and_then(|x| x.as_str()).map(|s| s.to_string()).unwrap_or(ECHO_KEY.to_string());
    let p = Rc::new(RefCell::new((0.0f64, f64::INFINITY, 0.0f64))); // acc, atk, heldUntil
    let tpl = tpl.clone();
    let summon = move |bt: &mut Battle, e: UId| {
        let mods = summon_mods(bt, None, &key);
        let (x, y) = (bt.units[e].x, bt.units[e].y);
        let k2 = key.clone(); let m2 = mods.clone();
        let fb = move |b3: &mut Battle| -> Vec<UId> { let r = to_goal(b3, x, y); spawn(b3, &k2, r, Some((y, x)), None, None, m2.clone()).into_iter().collect() };
        let got = branch_spawn(bt, &tpl, "summon_enemy", 0, &mods, Some((x, y)), Some(&fb));
        for u in got { if bt.units[u].def_id == ECHO_KEY && form == "gold" { set_echo_form(bt, u, "gold"); } }
    };
    Ability {
        spawn: spawn_fn(|bt, e, _a| { bt.units[e].eprofile.no_attack = true; aspd_floor(bt, e, 0.0); }),
        tick: tick_fn(move |bt, e, _a, dt| {
            p.borrow_mut().0 += dt;
            let lim = if bt.units[e].hp_ratio() < thr { lo } else { hi };
            if p.borrow().0 >= lim { p.borrow_mut().0 = 0.0; summon(bt, e); }
            if !can_cast(bt, e, false) { return; }
            p.borrow_mut().1 += dt;
            let iv = bt.units[e].s().interval;
            if p.borrow().1 < iv || bt.time < p.borrow().2 { return; }
            let l = echoes_of(bt, form);
            let t = match bt.rng.pick_idx(l.len()) { Some(i) => l[i], None => return };
            p.borrow_mut().1 = 0.0;
            if let Some(cast) = attack_turn_skill(bt, e, false) { p.borrow_mut().2 = bt.time + if cast.clip > 0.0 { cast.clip } else { 0.0 }; return; }
            bt.units[e].last_attack_at = bt.time;
            bt.units[e].ustats.attacks += 1.0;
            echo_hit(bt, t);
        }),
        ..Default::default()
    }
}

fn kit_pipe(b: &Battle, e: UId, ab: &Rc<RefCell<EnemyAb>>, tpl: &Tpl) -> Vec<Ability> {
    let a0 = ab.borrow();
    // acduml_t_1 ON_TAKE_DAMAGE: HP ratio < 0.5, then Evade PHYSICAL_AND_MAGICAL with the blackboard's `prob` (talent 1.prob)
    const EVADE_BELOW: f64 = 0.5;
    let evade_prob = a0.t(&["1.prob"]).unwrap_or(0.0);
    let mut out = vec![pipe_core(&a0, tpl, "dark", "acduml")];
    if evade_prob > 0.0 {
        out.push(Ability { tick: tick_fn(move |bt, e2, _a, _dt| {
            if bt.units[e2].hp_ratio() < EVADE_BELOW {
                if bt.units[e2].find_buff("boss:pipeEvade").is_none() {
                    let mut bs = BuffSpec::new("boss:pipeEvade"); bs.persist = true; bs.mods = Some(vec![("dodgePhys".into(), evade_prob), ("dodgeArts".into(), evade_prob)]);
                    bt.add_buff(e2, bs);
                }
            } else { bt.remove_buff_key(e2, "boss:pipeEvade"); }
        }), ..Default::default() });
    }
    // 弦 leaves with 管
    out.push(Ability { death: ab_fn(|_c, bt, _e, _a| { for o in bt.enemies.clone() { if bt.units[o].alive && bt.units[o].def_id == STRING_KEY { bt.kill(o, None); } } false }), ..Default::default() });
    if let Some(s) = sk(&a0, "1") {
        let (r, ep) = (skb(Some(&s), "range_radius", 0.0), skb(Some(&s), "ep_damage_ratio", 0.0));
        out.push(skill_ab(b, e, &s, Some("1"), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| { // 【裂管之奏】 three strikes on every dark echo
            for echo in echoes_of(bt, "dark") { for k in 0..3 {
                bt.after(k as f64 * PIPE_STRIKE_GAP, Rc::new(move |b3: &mut Battle, _s| {
                    if !b3.units[e2].alive || !b3.units[echo].alive { return; }
                    let (x, y) = (b3.units[echo].x, b3.units[echo].y);
                    for u in area_allies(b3, e2, x, y, r) { let atk = b3.units[e2].s().atk; hurt(b3, e2, u, atk, "arts"); let atk = b3.units[e2].s().atk; elem(b3, e2, u, "apoptosis", atk * ep); }
                    echo_hit(b3, echo);
                }), Owner::Unit(e2), false);
            } }
        }), Some(Rc::new(|bt: &mut Battle, _e: UId, _a: &Rc<Ability>| !echoes_of(bt, "dark").is_empty()))));
    }
    out
}

fn kit_string(b: &Battle, e: UId, ab: &Rc<RefCell<EnemyAb>>, tpl: &Tpl) -> Vec<Ability> {
    let a0 = ab.borrow();
    let mut out = vec![
        pipe_core(&a0, tpl, "gold", "acdumm"),
        Ability { spawn: spawn_fn(|bt, e2, _a| { let mut bs = BuffSpec::new("boss:eternal"); bs.persist = true; bs.flags = Some(Flags::of(&["invulnerable", "untargetable"])); bt.add_buff(e2, bs); }), ..Default::default() },
    ];
    if let Some(s) = sk(&a0, "1") {
        let (r, ep) = (skb(Some(&s), "range_radius", 0.0), skb(Some(&s), "ep_damage_ratio", 0.0));
        out.push(skill_ab(b, e, &s, Some("1"), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| { // 【断弦之奏】
            for echo in echoes_of(bt, "gold") {
                let (x, y) = (bt.units[echo].x, bt.units[echo].y);
                for u in area_allies(bt, e2, x, y, r) { let atk = bt.units[e2].s().atk; hurt(bt, e2, u, atk, "arts"); let atk = bt.units[e2].s().atk; elem(bt, e2, u, "apoptosis", atk * ep); }
                set_echo_form(bt, echo, "dark");
            }
        }), Some(Rc::new(|bt: &mut Battle, _e: UId, _a: &Rc<Ability>| !echoes_of(bt, "gold").is_empty()))));
    }
    let _ = allies_all;
    out
}

// ---------------------------------------------------------------------------------------------------------------
// 假想敌：铳 (boss_2 / boss_9) + 碎铳之簧

fn is_gun(b: &Battle, o: UId) -> bool { b.units[o].def_id.contains("enemy_9017_achunt") }
fn is_spring(b: &Battle, o: UId) -> bool { let k = &b.units[o].def_id; k.contains("enemy_9018_actrp") || k.contains("enemy_9019_actrp") || k.contains("enemy_9020_actrp") }

/// targeting.js aggroCmp(a, b): taunt (higher first), then the latest arrival
fn aggro_key(b: &mut Battle, u: UId) -> (f64, f64) { let t = b.units[u].s().taunt; let x = &b.units[u]; (if t == 0.0 { 0.0 } else { t }, if x.aggro_seq != 0 { x.aggro_seq as f64 } else { x.deploy_seq as f64 }) }
fn aggro_cmp(a: (f64, f64), c: (f64, f64)) -> f64 { if a.0 != c.0 { return c.0 - a.0; } c.1 - a.1 }
/// list.sort((p, q) => q.s.def - p.s.def || aggroCmp(p, q))[0]
fn highest_def(b: &mut Battle, l: Vec<UId>) -> Option<UId> {
    let mut k: Vec<(UId, f64, (f64, f64))> = l.into_iter().map(|u| { let d = b.units[u].s().def; (u, d, aggro_key(b, u)) }).collect();
    k.sort_by(|p, q| crate::sim::queries::js_chain(&[q.1 - p.1, aggro_cmp(p.2, q.2)]));
    k.first().map(|x| x.0)
}
/// segDist(px, py, ax, ay, bx, by)
fn seg_dist(px: f64, py: f64, ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let (dx, dy) = (bx - ax, by - ay); let l = dx * dx + dy * dy;
    let t = if l > 0.0 { crate::jsmath::max(0.0, crate::jsmath::min(1.0, ((px - ax) * dx + (py - ay) * dy) / l)) } else { 0.0 };
    crate::sim::detmath::hypot(px - (ax + t * dx), py - (ay + t * dy))
}

/// last: None = JS null (no attack yet), Some(None) = undefined (an attack without a target)
struct GunP { last: Option<Option<UId>>, n: f64, charge: Option<(f64, f64, f64, Vec<UId>)> }

fn kit_gun(_b: &Battle, e: UId, ab: &Rc<RefCell<EnemyAb>>) -> Vec<Ability> {
    let a0 = ab.borrow();
    let hidden = a0.key.ends_with("_2");
    let step = a0.t(&["2.attack_speed"]).unwrap_or(0.0); let max_n = a0.t(&["2.max_stack_cnt"]).unwrap_or(0.0);
    let ep = a0.t(&["1.ep_damage_ratio"]).unwrap_or(0.0);
    let (ms3, sc3, dur3) = (a0.t(&["3.move_speed"]).unwrap_or(0.0), a0.t(&["3.atk_scale"]).unwrap_or(1.0), a0.t(&["3.duration"]).unwrap_or(0.0));
    let p = Rc::new(RefCell::new(GunP { last: None, n: 0.0, charge: None }));
    let range = move |bt: &Battle| { let r = bt.units[e].base.range_radius; if r != 0.0 && !r.is_nan() { r } else { 2.0 } };
    let set_aspd = { let p = p.clone(); move |bt: &mut Battle| { let n = p.borrow().n; aspd_floor(bt, e, step * n); } };
    let ground_targets = |bt: &mut Battle, e2: UId| -> Vec<UId> { all_targets(bt, e2).into_iter().filter(|&u| bt.units[u].ground).collect() };
    let (sa1, sa2) = (set_aspd.clone(), set_aspd.clone());
    let (p1, p2) = (p.clone(), p.clone());
    let mut list = vec![Ability {
        spawn: spawn_fn(move |bt, e2, _a| { let mut bs = BuffSpec::new("boss:unblockable"); bs.persist = true; bs.flags = Some(Flags::of(&["unblockable"])); bt.add_buff(e2, bs); sa1(bt); }),
        // 优先攻击防御力最高的单位
        before: ab_fn(move |c, bt, e2, _a| { let l = targets_near(bt, e2, range(bt)); if !l.is_empty() { if let Some(t) = highest_def(bt, l) { c.targets = vec![t]; } } false }),
        attack: ab_fn(move |c, bt, _e2, _a| {
            let t = c.targets.first().copied();
            { let mut q = p1.borrow_mut(); if Some(t) == q.last { q.n = crate::jsmath::min(max_n, q.n + 1.0); } else { q.last = Some(t); q.n = 0.0; } }
            sa2(bt); false
        }),
        dealt: ab_fn(move |c, bt, e2, _a| { if let Some(t) = c.target { let atk = bt.units[e2].s().atk; elem(bt, e2, t, "erosion", atk * ep); } false }),
        tick: tick_fn(move |bt, e2, _a, dt| {
            let ch = match p2.borrow().charge.clone() { Some(c) => c, None => return };
            if unbalanced_now(bt, e2) { return; }
            let sp = (bt.units[e2].s().move_speed + ms3) * crate::sim::MOVE_SCALE * dt;
            let (nx, ny) = (bt.units[e2].x, bt.units[e2].y);
            let arrived = step_toward(bt, e2, ch.0, ch.1, sp);
            if !bt.grid.ground_passable(crate::jsmath::round(bt.units[e2].y) as i32, crate::jsmath::round(bt.units[e2].x) as i32, false) { bt.units[e2].x = nx; bt.units[e2].y = ny; }
            let (x, y) = (bt.units[e2].x, bt.units[e2].y);
            for u in area_allies(bt, e2, x, y, CHARGE_RADIUS) {
                let fresh = { let mut q = p2.borrow_mut(); let h = &mut q.charge.as_mut().unwrap().3; if h.contains(&u) { false } else { h.push(u); true } };
                if fresh { let atk = bt.units[e2].s().atk; hurt(bt, e2, u, atk * sc3, "phys"); }
            }
            if arrived || bt.time >= ch.2 || (bt.units[e2].x == nx && bt.units[e2].y == ny) {
                p2.borrow_mut().charge = None;
                bt.remove_buff_key(e2, "boss:charge");
                bt.units[e2].route.pts = None;
            }
        }),
        ..Default::default()
    }];
    if let Some(s1) = sk(&a0, "1") {
        let (pc, pf) = (p.clone(), p.clone());
        list.push(Ability { cd: Some(sknum(Some(&s1), "cd")), icd: sknum(Some(&s1), "icd"), pr: sknum(Some(&s1), "pr"),
            cond: Some(Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| !ground_targets(bt, e2).is_empty() && pc.borrow().charge.is_none())),
            fire: Some(Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| { // 【最终之罚】 charge at the highest-DEF ground unit
                let l = ground_targets(bt, e2);
                let t = match highest_def(bt, l) { Some(t) => t, None => return };
                pf.borrow_mut().charge = Some((bt.units[t].x, bt.units[t].y, bt.time + dur3, vec![]));
                let mut bs = BuffSpec::new("boss:charge"); bs.duration = Some(dur3); bs.visible = true; bs.flags = Some(Flags::of(&["noMove", "disarm"])); bt.add_buff(e2, bs);
            })), ..Default::default() });
    }
    if hidden {
        // 未尽的告解: another gun or spring keeps the reduction (refreshed on hit too)
        let m4 = a0.t(&["4.damage_scale"]).unwrap_or(1.0);
        let confession = Rc::new(move |bt: &mut Battle, e2: UId| {
            let other = bt.enemies.iter().any(|&o| o != e2 && bt.units[o].alive && (is_gun(bt, o) || is_spring(bt, o)));
            if other { let mut bs = BuffSpec::new("boss:confession"); bs.duration = Some(0.35); bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("physTakenMul".into(), m4), ("artsTakenMul".into(), m4)]); bt.add_buff(e2, bs); }
            else { bt.remove_buff_key(e2, "boss:confession"); }
        });
        let (c1, c2) = (confession.clone(), confession.clone());
        list.push(Ability { iv: 0.25, tick: tick_fn(move |bt, e2, _a, _dt| c1(bt, e2)), hit_in: ab_fn(move |_c, bt, e2, _a| { c2(bt, e2); false }), ..Default::default() });
        if let Some(s3) = sk(&a0, "3") {
            let iv = s3.get("bb").and_then(|x| x.get("interval")).and_then(|x| x.as_f64()).unwrap_or(1.0);
            let val = skb(Some(&s3), "value", 0.0);
            list.push(Ability { iv, tick: tick_fn(move |bt, e2, _a, _dt| { // 【盲信之誓】 links
                let mut __li = 0usize; while __li < bt.enemies.len() { let sp = bt.enemies[__li]; __li += 1;
                    if !bt.units[sp].alive || !is_spring(bt, sp) { continue; }
                    for u in allies_all(bt) {
                        let (ux, uy, ex, ey, sx, sy) = (bt.units[u].x, bt.units[u].y, bt.units[e2].x, bt.units[e2].y, bt.units[sp].x, bt.units[sp].y);
                        if seg_dist(ux, uy, ex, ey, sx, sy) <= LINK_WIDTH { hurt_with(bt, e2, u, val, "phys", true, &["faithLink"]); }
                    }
                }
            }), ..Default::default() });
        }
        if let Some(s2) = sk(&a0, "2") {
            let (dur, mul) = (skb(Some(&s2), "dog_duration", 0.0), 1.0 + skb(Some(&s2), "move_speed", 0.0));
            list.push(Ability { cd: Some(sknum(Some(&s2), "cd")), icd: sknum(Some(&s2), "icd"), pr: sknum(Some(&s2), "pr"),
                cond: Some(Rc::new(|bt: &mut Battle, _e: UId, _a: &Rc<Ability>| bt.enemies.iter().any(|&o| bt.units[o].alive && is_spring(bt, o)))),
                fire: Some(Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| { // 【末日布道】 springs chase 铳 for the whole gain
                    let mut __li = 0usize; while __li < bt.enemies.len() { let sp = bt.enemies[__li]; __li += 1;
                        if !bt.units[sp].alive || !is_spring(bt, sp) { continue; }
                        let ab = match ab_of_opt(bt, sp) { Some(x) => x, None => continue };
                        ab.borrow_mut().mem.insert("dash".into(), json!({ "until": bt.time + dur, "mul": mul, "gun": e2, "hit": [] }));
                        let mut bs = BuffSpec::new("boss:dash"); bs.duration = Some(dur); bs.visible = true; bs.flags = Some(Flags::of(&["invulnerable", "noMove", "unblockable", "disarm"])); bt.add_buff(sp, bs);
                    }
                })), ..Default::default() });
        }
    }
    list
}
