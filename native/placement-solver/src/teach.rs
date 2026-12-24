//! The ECON_TEACH path of env_full.mjs (stronghold-rl/exp/teacher2.mjs): battle options built from the economy state
//! exactly as the remake's Match builds them (match/combat.js _normalOpts, player/round.js battleInput, waves.js
//! withBounties, preview.js previewPlayer, the global onBattleStart handler support/meta.js contentb_info), the teacher's
//! placement search with real battles in the Rust sim (`crate::sim`), and its pdata records.
use crate::data::{BId, CId, Data};
use crate::game::{key_str, Board, Game, Key, Kind, Piece};
use crate::jsv;
use serde_json::{json, Map, Value};

/// a JS number as JSON: integral values as integers (JSON.stringify prints 24, not 24.0)
pub fn jn(x: f64) -> Value {
    if x.is_finite() && x.fract() == 0.0 && x.abs() < 9007199254740992.0 { json!(x as i64) } else if x.is_finite() { json!(x) } else { Value::Null }
}

// ---------------------------------------------------------------------------------------------------------------
// waves.js: the round's wave object as the Match holds it (templateSpawns with mods / preview, routes, overrides, actions)

/// shared/constants.js gateOf(start, leader)
fn gate_of(start: Option<&Value>, leader: Option<bool>) -> &'static str {
    let r = match start.and_then(|s| s.get(0)).and_then(|x| x.as_f64()) { Some(r) if r.is_finite() => r, _ => return "lower" };
    let lead = leader.unwrap_or(r <= 8.0);
    let target = r + if lead { 13.0 } else { 6.0 };
    if target >= 18.0 { "upper" } else { "lower" }
}
/// SH_ENEMY_BLEND=<mode>:<lo>-<hi> (a training curriculum: a harder branch, interpolated per game): each game
/// draws t in [lo, hi] from its seed (BlendGuard, set for the game's thread by env::run_game_cap) and the normal rounds' enemy
/// HP, ATK, move speed and attack-speed multipliers move t of the way (linearly) from this mode's (规程 20) toward <mode>'s (e.g.
/// mode_multi_abyss, 终极模拟). Leader rounds (bossRound and later: the Final Assault and the hidden cores) are unchanged, and so
/// are supplyHp and the other mode's excludeEffect (its five event enemies get the blended multipliers too). Unset: off.
fn blend_cfg() -> &'static Option<(String, f64, f64)> {
    static C: std::sync::OnceLock<Option<(String, f64, f64)>> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let v = std::env::var("SH_ENEMY_BLEND").ok().filter(|s| !s.is_empty())?;
        let (mode, range) = v.split_once(':').expect("SH_ENEMY_BLEND=<mode>:<lo>-<hi>");
        let (lo, hi) = range.split_once('-').map(|(a, b)| (a.parse::<f64>().unwrap(), b.parse::<f64>().unwrap())).unwrap_or_else(|| { let x = range.parse::<f64>().unwrap(); (x, x) });
        assert!((0.0..=1.0).contains(&lo) && (lo..=1.0).contains(&hi), "SH_ENEMY_BLEND range {}", range);
        Some((mode.to_string(), lo, hi))
    })
}
thread_local! { static BLEND_T: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) }; }
/// the game's blend position t (SH_ENEMY_BLEND) for this thread while it lives
pub struct BlendGuard;
impl BlendGuard {
    pub fn new(seed: u32) -> BlendGuard {
        let t = match blend_cfg() {
            Some((_, lo, hi)) => { let u = (crate::rng::derive_seed(seed, "enemy-blend") as f64) / 4294967296.0; lo + (hi - lo) * u }
            None => 0.0,
        };
        BLEND_T.with(|b| b.set(t)); BlendGuard
    }
    /// this thread's t (0 = off)
    pub fn t() -> f64 { BLEND_T.with(|b| b.get()) }
}
impl Drop for BlendGuard { fn drop(&mut self) { BLEND_T.with(|b| b.set(0.0)); } }

/// SH_ENEMY_BUFFS=<file> (the official game's enemy buffs differ from the remake's table): the real game's enemy
/// buffs. The file maps each round to its cumulative global effect list as the official game applies it
/// (`{"rounds": {"1": ["aceffect_enemy_7"], …}}`, a later round without an entry keeps the last listed). An enemy's HP / ATK
/// multiplier is then the product of the listed effects' enemy_attribute_mul buffs whose enemy_exclude does not name it (each
/// effect has its own exclusion: 攻坚装备 spares five event enemies, 补给线 also the 器物). Move speed stays the mode table's
/// (×1.3 from R3: the replays of 99 real rounds matched the real LP loss with it, 88 vs 86, and not without, 67); no attack
/// speed is added. Normal and leader rounds alike (the leader's HP pool keeps bloodPoint). Exclusive with SH_ENEMY_BLEND.
fn load_buffs(var: &str) -> Option<Vec<(i64, Vec<String>)>> {
    let p = std::env::var(var).ok().filter(|s| !s.is_empty())?;
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{} {}: {}", var, p, e))).unwrap_or_else(|_| panic!("{} json", var));
    let mut out: Vec<(i64, Vec<String>)> = v.get("rounds").and_then(|r| r.as_object()).unwrap_or_else(|| panic!("{}: rounds", var)).iter()
        .map(|(k, l)| (k.parse::<i64>().expect("round"), l.as_array().expect("list").iter().map(|x| x.as_str().expect("effect id").to_string()).collect()))
        .collect();
    out.sort_by_key(|x| x.0);
    Some(out)
}
fn real_buffs() -> &'static Option<Vec<(i64, Vec<String>)>> {
    static C: std::sync::OnceLock<Option<Vec<(i64, Vec<String>)>>> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let b = load_buffs("SH_ENEMY_BUFFS")?;
        assert!(blend_cfg().is_none(), "SH_ENEMY_BUFFS and SH_ENEMY_BLEND are exclusive");
        Some(b)
    })
}
/// ECON_GEN_LABEL_HARD=<file> (2026-12-13: when the enemies are too weak for the generator's layouts to differ, label with
/// stronger ones, the 终极模拟 multipliers): a second buff table in SH_ENEMY_BUFFS's format (econ/full/enemy_buffs_multi_abyss.json: the real 终极模拟 list),
/// used while a HardGuard lives on the thread — gen_label re-fights a state's candidates with it when none of them lost LP
fn hard_buffs() -> &'static Option<Vec<(i64, Vec<String>)>> {
    static C: std::sync::OnceLock<Option<Vec<(i64, Vec<String>)>>> = std::sync::OnceLock::new();
    C.get_or_init(|| load_buffs("ECON_GEN_LABEL_HARD"))
}
thread_local! { static HARD_ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
/// ECON_GEN_LABEL_HARD's table for this thread while it lives
struct HardGuard;
impl HardGuard { fn new() -> HardGuard { HARD_ON.with(|h| h.set(true)); HardGuard } }
impl Drop for HardGuard { fn drop(&mut self) { HARD_ON.with(|h| h.set(false)); } }
/// (hpMul, atkMul) of enemy `key` in round r under SH_ENEMY_BUFFS ("" = an enemy no effect excludes), None when unset
fn real_mul(d: &Data, r: i64, key: &str) -> Option<(f64, f64)> {
    let list = real_effect_list(r)?;
    let effs = d.raw.get("effects").expect("effects.json");
    Some(crate::sim::enemy_stats::product(effs, list, key))
}
/// round r's SH_ENEMY_BUFFS effect list (the thread's ECON_GEN_LABEL_HARD table while a HardGuard lives), None when unset — for
/// the battle side, which multiplies the effects' buffs from its own data (SH_REAL_FIXES=childexcl, sim/content/ekits.rs)
pub fn real_effect_list(r: i64) -> Option<&'static [String]> {
    let sched = if HARD_ON.with(|h| h.get()) { hard_buffs().as_ref().or(real_buffs().as_ref())? } else { real_buffs().as_ref()? };
    Some(sched.iter().rev().find(|(k, _)| *k <= r).map(|(_, l)| l.as_slice()).unwrap_or_default())
}
/// SH_ENEMY_BUFFS: a spawn's own HP / ATK multipliers (its key's exclusions); the leader keeps its pool (no hpMul)
fn real_override(d: &Data, r: i64, key: &str, is_boss: bool, mods: &mut Map<String, Value>) {
    if let Some((hp, atk)) = real_mul(d, r, key) {
        if !is_boss { mods.insert("hpMul".into(), jn(hp)); }
        mods.insert("atkMul".into(), jn(atk));
    }
}
/// Both the teacher and layer analysis bound each candidate to 900 game seconds.
/// The legacy evaluator samples LP twice per second. In step mode check on each field tick,
/// like run_final, so a dead team cannot get an extra attack before the next sample.
pub(crate) fn step_leader_candidate(b: &mut crate::sim::Battle, remaining: impl Fn(f64) -> f64) -> usize {
    let cap = (900.0 / b.dt).ceil() as usize;
    let check = if b.dt == crate::sim::TICK { 15 } else { 1 };
    let mut ticks = 0;
    while ticks < cap && !b.finished && b.shared_boss.as_ref().is_some_and(|p| p.hp() > 0.0) {
        b.step();
        ticks += 1;
        if ticks % check == 0 && remaining(if b.dt == crate::sim::TICK { ticks as f64 / 30.0 } else { ticks as f64 * b.dt }) <= 0.0 { break; }
    }
    ticks
}

/// the solo leader fight's clock: game seconds per real second (bossRules.timeScale, the remake's 2×; SH_REAL_FIXES=bossclock:
/// realfix::BOSS_CLOCK_SCALE, measured on live captures — see realfix.rs). run_final and eval_boss read it.
pub fn boss_time_scale(br: &Value, solo: bool) -> f64 {
    boss_time_scale_for(br, solo && crate::realfix::on(crate::realfix::BOSSCLOCK))
}
fn boss_time_scale_for(br: &Value, fix: bool) -> f64 { if fix { crate::realfix::BOSS_CLOCK_SCALE } else { br["timeScale"].as_f64().filter(|x| *x > 0.0).unwrap_or(2.0) } }
#[cfg(test)]
mod boss_clock_tests {
    #[test]
    fn clock_scale_off_is_data_on_is_measured() {
        let br = serde_json::json!({ "timeScale": 2 });
        assert_eq!(super::boss_time_scale_for(&br, false), 2.0);
        assert_eq!(super::boss_time_scale_for(&br, true), 1.5);
        // The countdown and step switches are independent. 120 real seconds × 1.5 = 180 simulated seconds.
        assert_eq!((120.0 * super::boss_time_scale_for(&br, true) / crate::sim::TICK).round(), 5400.0);
        assert_eq!((120.0 * super::boss_time_scale_for(&br, true) / crate::sim::BOSS_TICK).round(), 3600.0);
    }
}
/// a leader field's flags.enemyScale (bossRules, the round's scale for mid-fight summons) under SH_ENEMY_BUFFS
pub fn boss_flag_scale(d: &Data, br: &Value, r: i64) -> Value {
    let base = br["enemyScale"][r.to_string()].clone();
    match real_mul(d, r, "") {
        Some((hp, atk)) => {
            let mut v = json!({ "hpMul": hp, "atkMul": atk, "speedMul": base.get("speedMul").cloned().unwrap_or(json!(1)) });
            // SH_REAL_FIXES=summonexcl: `byKey` = the multipliers of every key some listed effect excludes (real_mul with that key),
            // so a mid-fight summon takes its own (bosses.rs summon_mods): the official buffs spare 刺胄之弹 / 余音 from 补给线 /
            // 攻坚装备XXXVII / LIX's HP as they spare them on the wave spawns (real_override). Off = the round's list with no exclusion.
            if crate::realfix::on(crate::realfix::SUMMONEXCL) {
                let mut by = Map::new();
                for k in real_excluded_keys(d, r) { if let Some((h, a)) = real_mul(d, r, &k) { by.insert(k, json!({ "hpMul": h, "atkMul": a })); } }
                v.as_object_mut().unwrap().insert("byKey".into(), Value::Object(by));
            }
            v
        }
        None => base,
    }
}
/// the keys some effect of round r's SH_ENEMY_BUFFS list excludes (bbStr.enemy_exclude of its enemy_attribute_mul buffs), in
/// first-seen order
fn real_excluded_keys(d: &Data, r: i64) -> Vec<String> {
    let Some(list) = real_effect_list(r) else { return vec![] };
    let effs = d.raw.get("effects").expect("effects.json");
    let mut out: Vec<String> = vec![];
    for id in list {
        for b in effs.get(id.as_str()).and_then(|rec| rec.get("buffs")).and_then(|x| x.as_array()).into_iter().flatten() {
            let excl = b.get("bbStr").and_then(|s| s.get("enemy_exclude")).and_then(|s| s.as_str()).unwrap_or("");
            for k in excl.split('|').map(|x| x.trim()).filter(|x| !x.is_empty()) { if !out.iter().any(|o| o == k) { out.push(k.to_string()); } }
        }
    }
    out
}

/// gamedata baseEnemyScale(r): { hpMul, atkMul, speedMul, supplyHpMul?, aspdAdd? (≠ 0), roundEnemyExcludeEffect? } (0.4.1)
/// the round's enemy scale exactly as arknights-live's forecast resolved it (its sim host: the server's per-round enemy effects,
/// else the remake table); sh_place sets it from the input's "enemyScale" so the shortlist fights the forecast's enemies
static SCALE_OVERRIDE: std::sync::Mutex<Option<(i64, Map<String, Value>)>> = std::sync::Mutex::new(None);
pub fn set_scale_override(round: i64, scale: Option<Map<String, Value>>) {
    *SCALE_OVERRIDE.lock().unwrap() = scale.map(|m| (round, m));
}
fn enemy_scale(d: &Data, r: i64) -> Map<String, Value> {
    if let Some((rr, m)) = SCALE_OVERRIDE.lock().unwrap().as_ref() {
        if *rr == r {
            let mut out = Map::new();
            for k in ["hpMul", "atkMul", "speedMul", "supplyHpMul", "aspdAdd", "roundEnemyExcludeEffect"] {
                if let Some(v) = m.get(k).filter(|v| !v.is_null()) { out.insert(k.into(), v.clone()); }
            }
            for (k, def) in [("hpMul", 1.0), ("atkMul", 1.0), ("speedMul", 1.0)] { out.entry(k.to_string()).or_insert(json!(def)); }
            return out;
        }
    }
    let e = d.mode.get("enemyScale").and_then(|x| x.get(r.to_string())).filter(|x| x.is_object());
    let mut m = Map::new();
    let e = match e { Some(e) => e, None => { m.insert("hpMul".into(), json!(1)); m.insert("atkMul".into(), json!(1)); m.insert("speedMul".into(), json!(1)); return m; } };
    let n = |k: &str| jsv::num_or(e.get(k), 1.0);
    // SH_ENEMY_BUFFS: the real game's buffs (per enemy in real_override); the table's move speed only
    if let Some((hp, atk)) = real_mul(d, r, "") {
        m.insert("hpMul".into(), jn(hp)); m.insert("atkMul".into(), jn(atk));
        m.insert("speedMul".into(), jn(crate::jsmath::max(0.01, n("speed"))));
        return m;
    }
    // SH_ENEMY_BLEND: t of the way toward the other mode's multipliers on the normal rounds
    let t = BlendGuard::t();
    let other = if t > 0.0 && r < jsv::int_of(d.mode.get("bossRound")).unwrap_or(14) {
        blend_cfg().as_ref().and_then(|(mode, _, _)| d.raw.get("config").and_then(|c| c.get("modes")).and_then(|ms| ms.get(mode.as_str())))
            .and_then(|om| om.get("enemyScale")).and_then(|x| x.get(r.to_string())).filter(|x| x.is_object())
    } else { None };
    let mix = |k: &str, def: f64| { let a = jsv::num_or(e.get(k), def); match other { Some(o) => a + t * (jsv::num_or(o.get(k), def) - a), None => a } };
    m.insert("hpMul".into(), jn(crate::jsmath::max(0.01, mix("hp", 1.0))));
    m.insert("atkMul".into(), jn(crate::jsmath::max(0.0, mix("atk", 1.0))));
    m.insert("speedMul".into(), jn(crate::jsmath::max(0.01, mix("speed", 1.0))));
    let supply = n("supplyHp");
    if supply > 0.0 && supply != 1.0 { m.insert("supplyHpMul".into(), jn(supply)); }
    let aspd = mix("aspdAdd", 0.0);
    if aspd != 0.0 { m.insert("aspdAdd".into(), jn(aspd)); }
    if let Some(x) = e.get("excludeEffect").filter(|x| x.is_string()) { m.insert("roundEnemyExcludeEffect".into(), x.clone()); }
    m
}
/// waves.js roundMods(scale, isBoss): the leader keeps everything but hpMul / supplyHpMul; the others get hpMul first and
/// supplyHpMul last (0.4.1)
fn round_mods(scale: &Map<String, Value>, is_boss: bool) -> Map<String, Value> {
    let mut m = Map::new();
    if !is_boss { if let Some(h) = scale.get("hpMul") { m.insert("hpMul".into(), h.clone()); } }
    for (k, v) in scale { if k != "hpMul" && k != "supplyHpMul" { m.insert(k.clone(), v.clone()); } }
    if !is_boss { if let Some(sh) = scale.get("supplyHpMul").filter(|x| !x.is_null()) { m.insert("supplyHpMul".into(), sh.clone()); } }
    m
}
fn enemy_rank(d: &Data, key: &str) -> Option<String> { crate::waves::enemy(d, key).and_then(|e| e.get("rank")).and_then(|x| x.as_str()).map(|s| s.to_string()) }
/// previewInfo(gd, key, route, boss, leader)
pub fn preview_info(d: &Data, key: &str, route: Option<&Value>, boss: bool, leader: Option<bool>) -> Value {
    let start = route.and_then(|r| r.get("start")).and_then(|s| s.as_array()).map(|a| Value::Array(a.iter().take(2).cloned().collect()));
    let elite = enemy_rank(d, key).map(|r| !r.is_empty() && r != "NORMAL").unwrap_or(false);
    json!({ "gate": gate_of(start.as_ref(), leader), "start": start.clone().unwrap_or(Value::Null), "fly": crate::waves::is_fly_key(d, key), "elite": elite, "boss": boss })
}
pub fn class_of(d: &Data, key: &str) -> String {
    let elite = enemy_rank(d, key).as_deref() == Some("ELITE");
    if crate::waves::is_fly_key(d, key) { if elite { "EF" } else { "NF" } } else if elite { "E" } else { "N" }.to_string()
}

/// one action of a template (waves.js templateSpawns `actions`)
#[derive(Clone, Debug)]
pub struct Action { pub index: usize, pub count: i64, pub valid: bool, pub server: bool }
/// the Match's wave object (the parts the battle options read)
#[derive(Clone, Debug)]
pub struct WaveJs { pub template_id: Option<String>, pub spawns: Vec<Value>, pub routes: Value, pub time_limit: f64, pub overrides: Value, pub actions: Vec<Action>, pub leader: bool }

/// templateSpawns(gd, tpl, round, pick)
fn template_spawns(d: &Data, tpl: &Value, round: i64, pick: Option<&crate::waves::Pick>) -> (Vec<Value>, Vec<Action>) {
    let scale = enemy_scale(d, round);
    let routes = tpl.get("routes").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let leader = matches!(tpl.get("kind").and_then(|x| x.as_str()), Some("boss") | Some("hidden"));
    let ph = d.file("factions").and_then(|f| f.get("generation")).and_then(|g| g.get("placeholders"));
    let mut spawns = vec![]; let mut actions = vec![];
    let list = tpl.get("spawns").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    for (i, s) in list.iter().enumerate() {
        if s.is_null() || !s.is_object() { continue; }
        if let Some(a) = s.get("action") { if jsv::truthy(Some(a)) && a.as_str().map(|x| x.to_uppercase()).unwrap_or_default() != "SPAWN" { continue; } }
        let key0 = match s.get("key").filter(|v| !v.is_null()).or_else(|| s.get("enemyKey")).and_then(|k| k.as_str()) { Some(k) => k.to_string(), None => continue };
        if key0 == "enemy_9012_acloon" { continue; }
        let tag = s.get("tag").and_then(|t| t.as_str()).map(|t| t.to_string());
        let is_boss = tag.as_deref() == Some("boss");
        let is_part = tag.as_deref() == Some("part");
        let n = 1.max(50.min(jsv::int_of(s.get("count")).unwrap_or(1)));
        let interval = { let x = jsv::to_number(s.get("interval")); if x.is_nan() { 0.0 } else { crate::jsmath::max(0.0, x) } };
        let time = { let x = jsv::to_number(s.get("time")); if x.is_nan() { 0.0 } else { crate::jsmath::max(0.0, x) } };
        let route_index = jsv::int_of(s.get("routeIndex")).unwrap_or(0);
        let window = n as f64 * interval;
        let (mut key, mut count, mut step) = (key0.clone(), n, interval);
        let p = if !is_boss && !is_part { ph.and_then(|p| p.get(&key0)).filter(|x| x.is_object()) } else { None };
        if let (Some(p), Some(pk)) = (p, pick) {
            let cls = p.get("cls").and_then(|x| x.as_str()).unwrap_or("");
            let new_key = if cls == "special" { Some(pk.key.clone()) } else if cls == "elite" { pk.elite.clone() } else { pk.normal.clone() };
            if let Some(nk) = new_key.filter(|k| crate::waves::enemy(d, k).is_some()) {
                if crate::waves::is_fly_key(d, &nk) != jsv::truthy(p.get("fly")) {
                    actions.push(Action { index: i, count: 0, valid: false, server: false });
                    continue;
                }
                count = crate::waves::replaced_count(d, &key0, n, &nk);
                step = crate::jsmath::max(window / count as f64, 0.05 * window);
                key = nk;
            }
        }
        if crate::waves::enemy(d, &key).is_none() { continue; }
        let slot = match s.get("slot") { Some(x) if jsv::truthy(Some(x)) => x.clone(), _ => json!(class_of(d, &key)) };
        let mut mods = round_mods(&scale, is_boss);
        real_override(d, round, &key, is_boss, &mut mods);
        mods.insert("slot".into(), slot);
        let mut spec = Map::new();
        spec.insert("time".into(), jn(time)); spec.insert("enemyKey".into(), json!(key)); spec.insert("routeIndex".into(), json!(route_index));
        spec.insert("count".into(), json!(count)); spec.insert("interval".into(), jn(if count > 1 { step } else { 0.0 }));
        spec.insert("mods".into(), Value::Object(mods)); spec.insert("actionIndex".into(), json!(i));
        spec.insert("preview".into(), preview_info(d, &key, routes.get(route_index.max(0) as usize).filter(|_| route_index >= 0), is_boss, Some(leader)));
        if let Some(t) = &tag { spec.insert("tag".into(), json!(t)); }
        if jsv::truthy(s.get("unharmful")) || is_part { spec.insert("countInTotal".into(), json!(false)); }
        spawns.push(Value::Object(spec));
        actions.push(Action { index: i, count, valid: true, server: !is_boss && !jsv::truthy(s.get("group")) });
    }
    (spawns, actions)
}

/// buildNormalWave(gd, rng, setup, round) with the setup's pick of the round
pub fn normal_wave(d: &Data, setup: &crate::waves::Setup, round: i64) -> WaveJs {
    let template_id = d.round_cfg(round).and_then(|rc| rc.get("template")).and_then(|t| t.as_str()).map(|s| s.to_string());
    let tpl = template_id.as_ref().and_then(|t| d.rec("waves", t));
    let time_limit = d.combat_time_limit(round);
    let tpl = match tpl { Some(t) => t, None => return WaveJs { template_id, spawns: vec![], routes: json!([]), time_limit, overrides: json!({}), actions: vec![], leader: false } };
    let pick = setup.picks.get(round as usize).cloned().flatten();
    let (spawns, actions) = template_spawns(d, tpl, round, pick.as_ref());
    let overrides = dev_overrides(template_id.as_deref(), tpl.get("overrides").filter(|x| x.is_object()).cloned().unwrap_or(json!({})));
    WaveJs { template_id, spawns, routes: tpl.get("routes").filter(|x| x.is_array()).cloned().unwrap_or(json!([])), time_limit,
        overrides, actions, leader: matches!(tpl.get("kind").and_then(|x| x.as_str()), Some("boss") | Some("hidden")) }
}

/// arknights-live's live wave: the server's actions on the round's template (template spawn index, enemy key, count), built as
/// sim-spec-builder.mjs buildSpecFromSnapshot does (the template's time / route / slot, the action's key and count spread over
/// the template's window, step at least 5% of it). Returns the wave and the keys it could not place.
pub fn live_wave(d: &Data, round: i64, acts: &[(usize, String, i64)]) -> (WaveJs, Vec<String>) {
    let template_id = d.round_cfg(round).and_then(|rc| rc.get("template")).and_then(|t| t.as_str()).map(|s| s.to_string());
    let time_limit = d.combat_time_limit(round);
    let tpl = template_id.as_ref().and_then(|t| d.rec("waves", t));
    let tpl = match tpl { Some(t) => t, None => return (WaveJs { template_id, spawns: vec![], routes: json!([]), time_limit, overrides: json!({}), actions: vec![], leader: false }, acts.iter().map(|a| a.1.clone()).collect()) };
    let scale = enemy_scale(d, round);
    let routes = tpl.get("routes").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let leader = matches!(tpl.get("kind").and_then(|x| x.as_str()), Some("boss") | Some("hidden"));
    let list = tpl.get("spawns").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let (mut spawns, mut actions, mut missing) = (vec![], vec![], vec![]);
    for (i, key, cnt) in acts {
        let s = match list.get(*i).filter(|s| s.is_object()) { Some(s) => s, None => { missing.push(key.clone()); continue } };
        if crate::waves::enemy(d, key).is_none() { missing.push(key.clone()); continue; }
        let tag = s.get("tag").and_then(|t| t.as_str()).map(|t| t.to_string());
        let is_boss = tag.as_deref() == Some("boss");
        let is_part = tag.as_deref() == Some("part");
        let n = 1.max(jsv::int_of(s.get("count")).unwrap_or(1));
        let interval = { let x = jsv::to_number(s.get("interval")); if x.is_nan() { 0.0 } else { crate::jsmath::max(0.0, x) } };
        let time = { let x = jsv::to_number(s.get("time")); if x.is_nan() { 0.0 } else { crate::jsmath::max(0.0, x) } };
        let route_index = jsv::int_of(s.get("routeIndex")).unwrap_or(0);
        let window = n as f64 * interval;
        let count = 1.max(50.min(*cnt));
        let step = if count > 1 { crate::jsmath::max(window / count as f64, 0.05 * window) } else { 0.0 };
        let slot = match s.get("slot") { Some(x) if jsv::truthy(Some(x)) => x.clone(), _ => json!(class_of(d, key)) };
        let mut mods = round_mods(&scale, is_boss);
        real_override(d, round, key, is_boss, &mut mods);
        mods.insert("slot".into(), slot);
        let mut spec = Map::new();
        spec.insert("time".into(), jn(time)); spec.insert("enemyKey".into(), json!(key)); spec.insert("routeIndex".into(), json!(route_index));
        spec.insert("count".into(), json!(count)); spec.insert("interval".into(), jn(step));
        spec.insert("mods".into(), Value::Object(mods)); spec.insert("actionIndex".into(), json!(i));
        spec.insert("preview".into(), preview_info(d, key, routes.get(route_index.max(0) as usize).filter(|_| route_index >= 0), is_boss, Some(leader)));
        if let Some(t) = &tag { spec.insert("tag".into(), json!(t)); }
        if jsv::truthy(s.get("unharmful")) || is_part { spec.insert("countInTotal".into(), json!(false)); }
        spawns.push(Value::Object(spec));
        actions.push(Action { index: *i, count, valid: true, server: !is_boss && !jsv::truthy(s.get("group")) });
    }
    let overrides = dev_overrides(template_id.as_deref(), tpl.get("overrides").filter(|x| x.is_object()).cloned().unwrap_or(json!({})));
    (WaveJs { template_id, spawns, routes: json!(routes), time_limit, overrides, actions, leader }, missing)
}

/// buildBossWave(gd, rng, setup, round, { bossId, solo: true })
pub fn boss_wave(d: &Data, setup: &crate::waves::Setup, round: i64, boss_id: &str) -> WaveJs { boss_wave_solo(d, setup, round, boss_id, true) }
/// buildBossWave(gd, rng, setup, round, { bossId, solo }): a pair field (联合模拟, solo false) takes the full template, a single
/// seat its `_s` variant
pub fn boss_wave_solo(d: &Data, setup: &crate::waves::Setup, round: i64, boss_id: &str, solo: bool) -> WaveJs {
    let map = d.round_cfg(round).and_then(|rc| rc.get("bossTemplates")).and_then(|m| m.as_object()).cloned().unwrap_or_default();
    let mut template_id = map.get(boss_id).and_then(|v| v.as_str()).map(|s| s.to_string());
    if template_id.is_none() { template_id = jsv::js_entries(&map).into_iter().find_map(|(_, v)| v.as_str().map(|s| s.to_string())); }
    if let Some(t) = template_id.clone() {
        if solo && !t.ends_with("_s") && d.rec("waves", &format!("{}_s", t)).is_some() { template_id = Some(format!("{}_s", t)); }
        else if !solo && t.ends_with("_s") && d.rec("waves", t.trim_end_matches("_s")).is_some() { template_id = Some(t.trim_end_matches("_s").to_string()); }
    }
    let tpl = template_id.as_ref().and_then(|t| d.rec("waves", t));
    let tpl = match tpl { Some(t) => t, None => return WaveJs { template_id, spawns: vec![], routes: json!([]), time_limit: f64::INFINITY, overrides: json!({}), actions: vec![], leader: false } };
    let pick = setup.picks.get(round as usize).cloned().flatten();
    let (spawns, actions) = template_spawns(d, tpl, round, pick.as_ref());
    let overrides = dev_overrides(template_id.as_deref(), tpl.get("overrides").filter(|x| x.is_object()).cloned().unwrap_or(json!({})));
    WaveJs { template_id, spawns, routes: tpl.get("routes").filter(|x| x.is_array()).cloned().unwrap_or(json!([])), time_limit: f64::INFINITY,
        overrides, actions, leader: matches!(tpl.get("kind").and_then(|x| x.as_str()), Some("boss") | Some("hidden")) }
}

/// SH_DEV_FIXES=matrix (upstream ce624082, r100 §37.454): tools/build-data.mjs now reads the official `blockVolume` (占用阻挡数)
/// like blockCnt, and level_act3autochess_h07_11 / _s (矩兽's 最终攻势 fields, boss_17) override it to 2 (PRTS 2026-11-06
/// 「占用阻挡数变为2」), so 矩兽 takes two block slots — a blocker of block count 1 cannot stop it — until its 【过载】 drops
/// it to 1 (regbosses.rs kit_beast, Overload.block_volume). Our waves.json comes from the pinned remake, whose import dropped it: the
/// override's `stats.blockCnt: 2` is added here (spawns.rs reads it into the block weight). Off = 0.4.1's data: weight 1.
fn dev_overrides(template_id: Option<&str>, mut ov: Value) -> Value {
    if crate::devfix::on(crate::devfix::MATRIX) && matches!(template_id, Some("act3autochess_h07_11") | Some("act3autochess_h07_11_s")) {
        if let Some(e) = ov.get_mut("enemy_2124_dyjsfg").and_then(|e| e.as_object_mut()) {
            let st = e.entry("stats").or_insert_with(|| json!({}));
            if let Some(st) = st.as_object_mut() { st.insert("blockCnt".into(), json!(2)); }
        }
    }
    ov
}

/// routeByMotion(routes, fly, side)
pub fn route_by_motion(routes: &[Value], fly: bool, side: Option<&str>) -> i64 {
    let ok = |r: &Value| { let m = r.get("motion").and_then(|x| x.as_str()); if fly { m == Some("FLY") } else { m != Some("FLY") && m != Some("E_NUM") } };
    if let Some(sd) = side.filter(|s| *s == "L" || *s == "R") {
        if let Some(j) = routes.iter().position(|r| ok(r) && r.get("end").and_then(|e| e.get(1)).and_then(|x| x.as_f64()).map(|c| if sd == "R" { c > 10.0 } else { c < 10.0 }).unwrap_or(false)) { return j as i64; }
    }
    routes.iter().position(|r| ok(r)).map(|i| i as i64).unwrap_or(0)
}
/// hostAction(gd, wave, { fly }): (template action index, the template spawn)
pub fn host_action(d: &Data, wave: &WaveJs, fly: bool) -> Option<(usize, Value)> {
    let tpl = wave.template_id.as_ref().and_then(|t| d.rec("waves", t))?;
    let list = tpl.get("spawns").and_then(|x| x.as_array())?;
    let ts = d.file("factions").and_then(|f| f.get("templateSlots"));
    let want = ts.and_then(|t| t.get(if fly { "NF" } else { "N" })).and_then(|x| x.as_str());
    let mut first: Option<usize> = None;
    for (i, s) in list.iter().enumerate() {
        if !s.is_object() { continue; }
        if let Some(a) = s.get("action") { if jsv::truthy(Some(a)) && a.as_str().map(|x| x.to_uppercase()).unwrap_or_default() != "SPAWN" { continue; } }
        if first.is_none() { first = Some(i); }
        if want.is_some() && s.get("key").filter(|v| !v.is_null()).or_else(|| s.get("enemyKey")).and_then(|x| x.as_str()) == want { return Some((i, s.clone())); }
    }
    first.map(|i| (i, list[i].clone()))
}

/// withBounties(gd, round, wave, bounties, playerId): the wave's specs (host actions re-timed around the bounty units) + bounty specs
pub fn with_bounties(d: &Data, round: i64, wave: &WaveJs, bounties: &[crate::game::Bounty], pid: &str) -> Vec<Value> { with_bounties_side(d, round, wave, bounties, pid, None) }
/// withBounties(gd, round, wave, bounties, playerId, { side })
pub fn with_bounties_side(d: &Data, round: i64, wave: &WaveJs, bounties: &[crate::game::Bounty], pid: &str, side: Option<&str>) -> Vec<Value> {
    let (specs, retime) = bounty_plan(d, round, wave, bounties, pid, side);
    let mut out = vec![];
    for s in &wave.spawns {
        let rt = if s.get("tag").and_then(|x| x.as_str()) != Some("bounty") { s.get("actionIndex").and_then(|x| x.as_u64()).and_then(|ai| retime.iter().find(|r| r.0 == ai as usize)) } else { None };
        let rt = match rt { Some(r) => r, None => { out.push(s.clone()); continue; } };
        for &(start, len) in &rt.3 {
            let mut x = s.as_object().unwrap().clone();
            x.insert("time".into(), jn(rt.1 + start as f64 * rt.2)); x.insert("count".into(), json!(len)); x.insert("interval".into(), jn(if len > 1 { rt.2 } else { 0.0 }));
            out.push(Value::Object(x));
        }
    }
    out.extend(specs);
    out
}
/// bossFieldSpawns(gd, round, wave, [the solo seat]): the one-seat leader field's spawn list (the boss rehearsal and the field).
/// SH_DEV_FIXES=bossbounty (upstream 9b60d899, PR #1071): a one-seat leader field inserts the bounties with battles left like a
/// normal round — withBounties on the left half: the host action's own units (the template's first walker / flyer action, a
/// server-sent escort) split into runs and re-timed around the inserted bounty units, the bounty specs themselves unchanged
/// and still after the wave's. Off = 0.4.1: the wave's specs as they are, the bounty specs appended (the host action keeps
/// its own spacing, not the client's). In 规程20 solo no bounty lasts into R14 / R15 (drafts at R3 / R9 / R11, at most 2
/// battles), so this only fires on a field that carries one. The commit's other half, the prep preview (views.js nextEnemies
/// from withBounties), has no counterpart here: the engine builds no preview.
pub fn boss_field_spawns(d: &Data, round: i64, wave: &WaveJs, bounties: &[crate::game::Bounty], pid: &str) -> Vec<Value> {
    if crate::devfix::on(crate::devfix::BOSSBOUNTY) { return with_bounties_side(d, round, wave, bounties, pid, Some("L")); }
    let mut spawns: Vec<Value> = wave.spawns.clone();
    spawns.extend(bounty_spawns(d, round, wave, bounties, pid, Some("L")));
    spawns
}
/// bountySpawns(gd, round, wave, bounties, playerId, { side }): the bounty specs alone
pub fn bounty_spawns(d: &Data, round: i64, wave: &WaveJs, bounties: &[crate::game::Bounty], pid: &str, side: Option<&str>) -> Vec<Value> { bounty_plan(d, round, wave, bounties, pid, side).0 }
type Retime = Vec<(usize, f64, f64, Vec<(usize, usize)>)>;
/// bountyPlan(gd, round, wave, bounties, playerId, side): (specs, retime)
fn bounty_plan(d: &Data, round: i64, wave: &WaveJs, bounties: &[crate::game::Bounty], pid: &str, side: Option<&str>) -> (Vec<Value>, Retime) {
    let scale = enemy_scale(d, round);
    let routes = wave.routes.as_array().cloned().unwrap_or_default();
    // groups: host action index → (host, items)
    let mut groups: Vec<(i64, Option<(usize, Value)>, Vec<(&crate::game::Bounty, Value, bool, i64)>)> = vec![];
    for b in bounties {
        let c = if b.card.is_object() { b.card.clone() } else { json!({}) };
        let ek = match c.get("enemyKey").and_then(|x| x.as_str()) { Some(k) if crate::waves::enemy(d, k).is_some() => k.to_string(), _ => continue };
        let fly = crate::waves::is_fly_key(d, &ek);
        let host = host_action(d, wave, fly);
        let key = host.as_ref().map(|h| h.0 as i64).unwrap_or(-1);
        let n = 1.max(20.min(jsv::int_of(c.get("count")).unwrap_or(1)));
        match groups.iter_mut().find(|g| g.0 == key) { Some(g) => g.2.push((b, c, fly, n)), None => groups.push((key, host, vec![(b, c, fly, n)])) }
    }
    let mut specs = vec![];
    let mut retime: Retime = vec![];
    for (_, host, items) in &groups {
        let hs = host.as_ref().map(|h| &h.1);
        let time = hs.map(|s| { let x = jsv::to_number(s.get("time")); if x.is_nan() { 0.0 } else { crate::jsmath::max(0.0, x) } }).unwrap_or(4.0);
        let window = hs.map(|s| { let c = 1.max(jsv::int_of(s.get("count")).unwrap_or(1)) as f64; let iv = jsv::to_number(s.get("interval")); c * if iv.is_nan() { 0.0 } else { crate::jsmath::max(0.0, iv) } }).unwrap_or(0.0);
        let act = host.as_ref().and_then(|h| wave.actions.iter().find(|a| a.index == h.0));
        let own = match act { Some(a) if a.valid && a.server => crate::jsmath::min(50.0, a.count as f64) as usize, _ => 0 };
        // the list: 0 = own unit, k ≥ 1 = bounty item k − 1
        let mut sp: Vec<usize> = vec![];
        for (k, it) in items.iter().enumerate() { for _ in 0..it.3 { sp.push(k + 1); } }
        let list: Vec<usize> = if own > 0 {
            let mut l = vec![0usize; own];
            for (i, &x) in sp.iter().enumerate() { let at = ((i + 1) * l.len()) / (sp.len() + 1); l.insert(at, x); }
            l
        } else { sp.clone() };
        let step = if window > 0.0 { crate::jsmath::max(window / list.len() as f64, 0.05 * window) } else { 0.0 };
        // runsOf
        let mut runs: Vec<(usize, usize, usize)> = vec![]; // (v, start, len)
        for (j, &v) in list.iter().enumerate() { match runs.last_mut() { Some(r) if r.0 == v => r.2 += 1, _ => runs.push((v, j, 1)) } }
        if let (Some(h), true) = (host, own > 0) { retime.push((h.0, time, step, runs.iter().filter(|r| r.0 == 0).map(|r| (r.1, r.2)).collect())); }
        for &(v, start, len) in &runs {
            if v == 0 { continue; }
            let (b, c, fly, _) = &items[v - 1];
            let ek = c["enemyKey"].as_str().unwrap();
            let mut route_index = hs.and_then(|s| jsv::int_of(s.get("routeIndex"))).unwrap_or_else(|| route_by_motion(&routes, *fly, side));
            let r = routes.get(route_index.max(0) as usize);
            let motion_ok = r.map(|r| { let m = r.get("motion").and_then(|x| x.as_str()); if *fly { m == Some("FLY") } else { m != Some("FLY") && m != Some("E_NUM") } }).unwrap_or(false);
            let side_ok = !matches!(side, Some("L") | Some("R")) || r.and_then(|r| r.get("end")).and_then(|e| e.get(1)).and_then(|x| x.as_f64()).map(|c| if side == Some("R") { c > 10.0 } else { c < 10.0 }).unwrap_or(false);
            if !motion_ok || !side_ok { route_index = route_by_motion(&routes, *fly, side); }
            let mut mods = round_mods(&scale, false);
            real_override(d, round, ek, false, &mut mods);
            mods.insert("slot".into(), json!(class_of(d, ek))); mods.insert("bountyId".into(), json!(b.id));
            let mut spec = Map::new();
            spec.insert("time".into(), jn(time + start as f64 * step)); spec.insert("enemyKey".into(), json!(ek)); spec.insert("routeIndex".into(), json!(route_index));
            spec.insert("count".into(), json!(len)); spec.insert("interval".into(), jn(if len > 1 { step } else { 0.0 }));
            spec.insert("mods".into(), Value::Object(mods)); spec.insert("tag".into(), json!("bounty")); spec.insert("ownerPlayerId".into(), json!(pid));
            spec.insert("preview".into(), preview_info(d, ek, routes.get(route_index.max(0) as usize), false, Some(wave.leader)));
            if let Some(h) = host { spec.insert("actionIndex".into(), json!(h.0)); }
            let coin = jsv::to_number(c.get("coin"));
            if c.get("payout").and_then(|x| x.as_str()) != Some("perfect") && coin > 0.0 { spec.insert("bounty".into(), json!({ "coins": coin.trunc() as i64, "ownerPlayerId": pid })); }
            specs.push(Value::Object(spec));
        }
    }
    (specs, retime)
}

// ---------------------------------------------------------------------------------------------------------------
// battleInput (player/round.js) of a board

/// the bot seat's loadout of a chess: (skillIndex, moduleId) from simdata `loadouts`, (potential, cultivate) from `cultivation`
pub struct SeatTables {
    pub loadout: std::collections::HashMap<String, (Value, Value)>, pub cultivation: std::collections::HashMap<String, Option<(i64, i64)>>,
    /// diyPickOf(chessId): the 自选 pick `{ charId, skillIndex, uniEquipId }` a slotted DIY slot fights as (PlayerState.diy) —
    /// empty for the env's bot seat (bots field no lobby roster: PlayerState.setDiy runs for humans only)
    pub diy: std::collections::HashMap<String, Value>,
    /// fieldsStandIn: the base chess ids this seat fields as their 补位 stand-in (PlayerState.standIns, a not-owned list) —
    /// empty for the env's bot seat
    pub stand_ins: std::collections::HashSet<String>,
}
impl SeatTables {
    pub fn from_simdata(raw: &Value) -> SeatTables {
        let mut loadout = std::collections::HashMap::new();
        for (k, v) in raw["loadouts"].as_object().unwrap() {
            let s = v.as_str().unwrap();
            let (a, b) = s.split_once('|').unwrap();
            loadout.insert(k.clone(), (a.parse::<i64>().map(|x| json!(x)).unwrap_or(Value::Null), if b.is_empty() { Value::Null } else { json!(b) }));
        }
        let mut cultivation = std::collections::HashMap::new();
        for (k, v) in raw["cultivation"].as_object().unwrap() { cultivation.insert(k.clone(), v.as_array().map(|a| (a[0].as_i64().unwrap(), a[1].as_i64().unwrap()))); }
        SeatTables { loadout, cultivation, diy: Default::default(), stand_ins: Default::default() }
    }
    /// fieldsStandIn(id): the base chess is in the seat's stand-ins and the data has its stand-in (gd.standIn)
    fn fields_stand_in(&self, g: &Game, c: CId) -> bool {
        if self.stand_ins.is_empty() { return false; }
        let rec = g.d.ch(c);
        if !self.stand_ins.contains(&g.d.ch(rec.base).id) { return false; }
        todo!("fieldsStandIn {}: gd.standIn (shared/standIn.js standInRecord) in the economy data", rec.id)
    }
    /// the loadout fields of a chess battle input / bench entry (player/round.js battleInput, regulationBench): `diy` (the
    /// slot's pick), else `standIn: true`, else the loadout's skill / module; then potential / 练度 (never a stand-in's)
    fn loadout_fields(&self, g: &Game, c: CId, u: &mut Map<String, Value>) {
        let cid = g.d.ch(c).id.as_str();
        // ECON_DIY: a slot the seat brought fights as its pick (ps.diy, crate::diy), at the operator's potential / 练度
        // (cultivationFor of its composed record; none for a prototype)
        if let (Some(p), Some(s)) = (g.diy_pick_of(c), g.diy.as_ref()) {
            let k = s.cand(&p);
            u.insert("diy".into(), json!({ "charId": k.char_id, "skillIndex": k.skill_index, "uniEquipId": k.uni_equip_id }));
            let form = &k.forms[p.si][if c == p.golden { 1 } else { 0 }];
            // ECON_POTENTIAL: the seat's ps.ops gives every owned pick that potential (练度 stays the table's default)
            if let Some((pt, cu)) = form.cult { u.insert("potential".into(), json!(econ_potential().unwrap_or(pt))); u.insert("cultivate".into(), json!(cultivate_for(g.d, &k.char_id, cu))); }
            return;
        }
        let stand_in = if let Some(pick) = self.diy.get(cid) {
            u.insert("diy".into(), json!({ "charId": pick.get("charId"), "skillIndex": pick.get("skillIndex"), "uniEquipId": pick.get("uniEquipId") }));
            false
        } else if self.fields_stand_in(g, c) { u.insert("standIn".into(), json!(true)); true }
        else {
            let lo = self.loadout.get(cid).cloned().unwrap_or((Value::Null, Value::Null));
            u.insert("skillIndex".into(), lo.0); u.insert("moduleId".into(), lo.1);
            false
        };
        if !stand_in { if let Some(Some((pt, cu))) = self.cultivation.get(cid) {
            u.insert("potential".into(), json!(pt));
            // ECON_CULTIVATE: 练度 by the character's rarity (the seat's ps.ops)
            let cu = match g.d.ch(c).char_id.as_deref() { Some(ch) => cultivate_for(g.d, ch, *cu), None => *cu };
            u.insert("cultivate".into(), json!(cu));
        } }
    }
}

fn item_progress(g: &Game, it: &Piece) -> Option<Value> {
    let rec = &g.d.it(it.id).raw;
    let has = rec.get("buffs").and_then(|x| x.as_array()).map(|a| a.iter().any(|b| matches!(b.get("key").and_then(|x| x.as_str()), Some("sell_char_count_gain_equip_owner_bond") | Some("sell_char_count_gain_equip_owner_original")))).unwrap_or(false);
    if !has { return None; }
    let c = rec.get("params").and_then(|p| p.get("count")).and_then(|x| x.as_f64()).filter(|x| x.is_finite()).unwrap_or(8.0);
    let total = crate::jsmath::max(1.0, c.trunc());
    let n = g.counters.get(&format!("pack:{}", it.uid)).and_then(|x| x.as_f64()).filter(|x| x.is_finite());
    Some(json!({ "uid": it.uid, "id": g.d.it(it.id).id, "current": jn(n.map(|x| crate::jsmath::max(0.0, x.trunc())).unwrap_or(0.0)), "total": jn(total) }))
}

/// per-operator loadout fields as arknights-live's forecast builds them (潜能 / 练度 / 技能 / 模组 / 自选 / 代打), keyed by this
/// solver's own uid; sh_place sets them from the input's "unitFields" so the shortlist fights the same operators as the forecast
static UNIT_FIELDS: std::sync::Mutex<Option<std::collections::HashMap<u32, Map<String, Value>>>> = std::sync::Mutex::new(None);
pub fn set_unit_fields(m: Option<std::collections::HashMap<u32, Map<String, Value>>>) { *UNIT_FIELDS.lock().unwrap() = m; }
fn apply_unit_fields(uid: u32, u: &mut Map<String, Value>) {
    let guard = UNIT_FIELDS.lock().unwrap();
    let Some(f) = guard.as_ref().and_then(|m| m.get(&uid)) else { return };
    for k in ["skillIndex", "moduleId", "potential", "cultivate", "diy", "standIn"] { u.remove(k); }
    for (k, v) in f { if !v.is_null() { u.insert(k.clone(), v.clone()); } }
}

fn chess_unit(g: &Game, seat: &SeatTables, p: &Piece, k: Key) -> Value {
    let cid = g.d.ch(p.id).id.clone();
    let mut u = Map::new();
    u.insert("uid".into(), json!(p.uid)); u.insert("kind".into(), json!("chess")); u.insert("chessId".into(), json!(cid));
    u.insert("row".into(), json!(k.0)); u.insert("col".into(), json!(k.1)); u.insert("dir".into(), json!(p.dir.unwrap_or(crate::game::Dir::Right).as_str()));
    u.insert("items".into(), Value::Array(p.items.iter().map(|i| json!(g.d.it(i.id).id)).collect()));
    let prog: Vec<Value> = p.items.iter().filter_map(|i| item_progress(g, i)).collect();
    if !prog.is_empty() { u.insert("itemProgress".into(), Value::Array(prog)); }
    seat.loadout_fields(g, p.id, &mut u);
    apply_unit_fields(p.uid, &mut u);
    Value::Object(u)
}

/// battleInput({ side: 'L', colOffset: 0 }) of `board` (the preview's detached board) with the preview's bonds
/// the order the operators came in (sh_place's input, arknights-live's snapshot order): set, a battle's units are listed in it,
/// so the solver and arknights-live's forecast hand the sim the same unit order for the same layout (order changes outcomes)
static INPUT_ORDER: std::sync::Mutex<Option<std::collections::HashMap<u32, usize>>> = std::sync::Mutex::new(None);
pub fn set_input_order(m: Option<std::collections::HashMap<u32, usize>>) { *INPUT_ORDER.lock().unwrap() = m; }

pub fn battle_input(g: &Game, seat: &SeatTables, board: &Board, bonds: &[Option<crate::game::BondState>]) -> Value {
    let mut ranked: Vec<(usize, usize, Value)> = vec![];
    let order = INPUT_ORDER.lock().unwrap().clone();
    let rank = |uid: Option<u32>| -> usize { match (&order, uid) { (Some(m), Some(u)) => m.get(&u).copied().unwrap_or(usize::MAX / 2), _ => 0 } };
    for (i, k) in board.order().into_iter().enumerate() {
        let p = board.get(k).unwrap();
        match p.kind {
            Kind::Chess => ranked.push((rank(Some(p.uid)).saturating_mul(2), i, chess_unit(g, seat, p, k))),
            Kind::Token => ranked.push((rank(p.owner_uid).saturating_mul(2).saturating_add(1), i, json!({ "uid": p.uid, "kind": "token", "tokenId": g.d.token_ids[p.id as usize], "row": k.0, "col": k.1, "dir": p.dir.unwrap_or(crate::game::Dir::Right).as_str(), "ownerUid": p.owner_uid }))),
            _ => {}
        }
    }
    if order.is_some() { ranked.sort_by_key(|x| (x.0, x.1)); }
    let units: Vec<Value> = ranked.into_iter().map(|x| x.2).collect();
    let mut input = Map::new();
    input.insert("playerId".into(), json!("ai_0")); input.insert("seat".into(), json!(0)); input.insert("side".into(), json!("L")); input.insert("colOffset".into(), json!(0));
    // commandBattleInput
    let cmd = g.command.as_ref().and_then(|c| c.current_effect_id.clone());
    let marks: Vec<Value> = g.command_marks.iter().filter(|m| jsv::truthy(m.get("persistent")) || m.get("round").and_then(|x| x.as_i64()) == Some(g.round)).cloned().collect();
    if !marks.is_empty() { todo!("battleInput command marks"); }
    input.insert("units".into(), Value::Array(units));
    if let Some(e) = cmd {
        input.insert("commandEffectId".into(), json!(e)); input.insert("commandMarks".into(), json!([])); input.insert("commandReserves".into(), json!([]));
        input.insert("bondEffectOverrides".into(), json!({}));
    }
    let mut bm = Map::new();
    for (i, b) in bonds.iter().enumerate() { if let Some(s) = b { bm.insert(g.d.bond(i as BId).id.clone(), json!({ "count": jn(s.count), "active": s.active, "tier": s.tier, "layers": jn(s.layers) })); } }
    input.insert("bonds".into(), Value::Object(bm));
    input.insert("bandId".into(), g.band_id.clone().map(Value::String).unwrap_or(Value::Null));
    input.insert("playerEffects".into(), Value::Array(g.effects.iter().filter(|e| e.get("battle") != Some(&json!(false))).map(|e| json!({
        "id": e.get("id").cloned().unwrap_or(Value::Null), "key": e.get("key").cloned().unwrap_or(Value::Null), "source": e.get("iconKind").cloned().unwrap_or(Value::Null),
        "params": e.get("params").cloned().unwrap_or(Value::Null), "counter": e.get("counter").cloned().unwrap_or(Value::Null), "data": e.get("data").cloned().unwrap_or(Value::Null) })).collect()));
    input.insert("deviceOverrides".into(), json!({}));
    // regulationBench(ps): the hand chess the switch garrisons may summon, when a board piece carries one
    let switch = |gid: &String| g.d.garrison(gid).map(|x| x.effect_key == "act3autochess_gar_effect_switchcharinhand[trigger]" || x.effect_key == "act3autochess_gar_effect_switchhand_triggergar").unwrap_or(false);
    let needs = board.order().into_iter().any(|k| { let p = board.get(k).unwrap(); p.kind == Kind::Chess && g.d.ch(p.id).garrisons.iter().any(|x| switch(x)) });
    if needs {
        let mut bench = vec![];
        for (i, p) in g.hand.iter().enumerate() {
            let p = match p { Some(p) if p.kind == Kind::Chess => p, _ => continue };
            let rec = g.d.ch(p.id);
            let cid = rec.id.clone();
            let mut u = Map::new();
            u.insert("uid".into(), json!(p.uid)); u.insert("kind".into(), json!("chess")); u.insert("chessId".into(), json!(cid)); u.insert("idx".into(), json!(i));
            u.insert("dir".into(), json!(p.dir.unwrap_or(crate::game::Dir::Right).as_str()));
            u.insert("items".into(), Value::Array(p.items.iter().map(|it| json!(g.d.it(it.id).id)).collect()));
            u.insert("bonds".into(), rec.raw.get("bonds").filter(|x| x.is_array()).cloned().unwrap_or(json!([])));
            let prog: Vec<Value> = p.items.iter().filter_map(|it| item_progress(g, it)).collect();
            if !prog.is_empty() { u.insert("itemProgress".into(), Value::Array(prog)); }
            // a 自选 slot's pick (`diy`) / a stand-in / the loadout, as on the board (a slot without a pick never becomes a
            // unit in the sim: Battle._createAllyFromInput)
            seat.loadout_fields(g, p.id, &mut u);
            apply_unit_fields(p.uid, &mut u);
            bench.push(Value::Object(u));
        }
        input.insert("bench".into(), Value::Array(bench));
    }
    Value::Object(input)
}

/// support/meta.js contentb_info: ev.input.contentInfo of a battle of `kind`
pub fn content_info(g: &Game, kind: &str) -> Value {
    let mut hand_pieces = vec![];
    for (slot, p) in g.hand.iter().enumerate() {
        let p = match p { Some(p) if p.kind == Kind::Chess => p, _ => continue };
        let rec = g.d.ch(p.id);
        let bonds: Vec<Value> = crate::bonds::piece_bonds(g.d, p).into_iter().map(|b| json!(g.d.bond(b).id)).collect();
        let mut hp = json!({ "slot": slot, "id": rec.id, "bonds": bonds, "position": if rec.position.is_empty() { Value::Null } else { json!(rec.position.to_uppercase()) } });
        if p.uid > 0 { hp.as_object_mut().unwrap().insert("uid".into(), json!(p.uid)); } // 0.4.1 support/meta.js (handSwitch)
        hand_pieces.push(hp);
    }
    let rc = &g.rc;
    json!({ "round": g.round, "kind": kind, "shopLevel": g.shop.level, "funds": jn(g.funds),
        "handUnits": g.hand.iter().filter(|x| x.is_some()).count(), "handChess": g.hand.iter().filter(|x| x.as_ref().map(|p| p.kind == Kind::Chess).unwrap_or(false)).count(),
        "handPieces": hand_pieces,
        "roundStats": { "refreshes": rc.refreshes, "buys": rc.buys, "sells": rc.sells, "spent": (rc.spent as i64) as i32, "gainedChess": rc.gained_chess, "arts": rc.arts },
        "matchBands": g.band_id.iter().map(|b| json!(b)).collect::<Vec<_>>(), "teammates": [] })
}

/// a board plan: (uid, key, dir) per board piece (teacher2 planOut order)
pub type Plan = Vec<(u32, Key, crate::game::Dir)>;

/// the detached preview board of a plan (previewPlayer: the board pieces moved to their planned tiles)
pub fn plan_board(g: &Game, plan: &Plan) -> Board {
    let mut b = Board::default();
    for &(u, k, dir) in plan {
        let mut p = match g.board.v.iter().find(|x| x.1.uid == u) { Some(x) => x.1.clone(), None => continue };
        p.dir = Some(dir);
        b.set(k, p);
    }
    b
}

/// Match._normalOpts(ps, { preview: true, board }) + { seed, fieldId: 'r:ai_0' }
pub fn normal_opts(g: &mut Game, seat: &SeatTables, wave: &WaveJs, plan: &Plan, seed: u32) -> Value {
    let board = plan_board(g, plan);
    // previewPlayer: the bonds of the detached board
    let live = std::mem::replace(&mut g.board, board.clone());
    let bonds = g.compute_bonds();
    g.board = live;
    let mut input = battle_input(g, seat, &board, &bonds);
    input.as_object_mut().unwrap().insert("contentInfo".into(), content_info(g, "normal"));
    let spawns: Vec<Value> = with_bounties(g.d, g.round, wave, &g.bounties, "ai_0").into_iter().map(|s| { let mut o = s.as_object().unwrap().clone(); o.insert("ownerPlayerId".into(), json!("ai_0")); Value::Object(o) }).collect();
    let spawns = sanitize_spawns(g.d, spawns, Some("ai_0"));
    let dp = g.d.config.get("dp").filter(|x| x.is_object());
    let dpn = |k: &str, dflt: f64| jn(jsv::num_or(dp.and_then(|x| x.get(k)), dflt));
    json!({
        "seed": seed, "kind": "normal", "modeId": g.d.mode_id, "round": g.round, "stageId": g.stage_id, "rect": { "r0": 9, "r1": 12, "c0": 0, "c1": 10 },
        "timeLimit": jn(wave.time_limit), "players": [input], "spawns": spawns, "routes": wave.routes, "sharedBoss": null,
        "flags": { "layerGainsEnabled": true, "dpInit": dpn("init", 10.0), "dpPerSec": dpn("perSec", 1.0), "dpMax": dpn("max", 99.0) },
        "fieldId": "r:ai_0", "enemyOverrides": wave.overrides, "waveId": wave.template_id,
    })
}

/// Match._normalOpts(ps) of the live COMBAT phase (ECON_REAL): the live board and bonds, the live onBattleStart dispatch,
/// seed deriveSeed(m.seed, `n:<round>:<seat>`), fieldId `n:ai_0`
pub fn live_normal_opts(g: &mut Game, seat: &SeatTables, wave: &WaveJs) -> Value {
    g.deploy_map_now();
    if g.legality_stale { g.recompute(); }
    let board = g.board.clone();
    let bonds = g.bonds.clone();
    let mut input = battle_input(g, seat, &board, &bonds);
    let spawns: Vec<Value> = with_bounties(g.d, g.round, wave, &g.bounties, "ai_0").into_iter().map(|s| { let mut o = s.as_object().unwrap().clone(); o.insert("ownerPlayerId".into(), json!("ai_0")); Value::Object(o) }).collect();
    let mut ev = crate::ev::Ev { round: Some(g.round), battle_kind: Some("normal"), ..Default::default() };
    g.dispatch(crate::ev::Hook::BattleStart, &mut ev);
    input.as_object_mut().unwrap().insert("contentInfo".into(), content_info(g, "normal"));
    let spawns = sanitize_spawns(g.d, spawns, Some("ai_0"));
    let dp = g.d.config.get("dp").filter(|x| x.is_object());
    let dpn = |k: &str, dflt: f64| jn(jsv::num_or(dp.and_then(|x| x.get(k)), dflt));
    let seed = crate::rng::derive_seed(g.seed, &format!("n:{}:0", g.round));
    json!({
        "seed": seed, "kind": "normal", "modeId": g.d.mode_id, "round": g.round, "stageId": g.stage_id, "rect": { "r0": 9, "r1": 12, "c0": 0, "c1": 10 },
        "timeLimit": jn(wave.time_limit), "players": [input], "spawns": spawns, "routes": wave.routes, "sharedBoss": null,
        "flags": { "layerGainsEnabled": true, "dpInit": dpn("init", 10.0), "dpPerSec": dpn("perSec", 1.0), "dpMax": dpn("max", 99.0) },
        "fieldId": "n:ai_0", "enemyOverrides": wave.overrides, "waveId": wave.template_id,
    })
}

/// fields.js emptyPerPlayer(): the stand-in result of a field that produced none
pub fn empty_per_player() -> Value {
    json!({ "killed": 0, "total": 0, "resolved": 0, "leaked": [], "perfect": true, "layerGains": {}, "coins": 0, "damageDealt": 0, "bossDamage": 0, "healingDone": 0, "deaths": 0, "unitsEnd": [], "unitStats": [] })
}

/// the live normal field of the round (ECON_REAL): _ccField → _runOnServer (HeadlessJob: stepped to its end, at most
/// HARD_CAP_SECONDS) → _finishCombat (reconcileCommandChests). Returns the player's perPlayer result.
pub fn run_normal_live(g: &mut Game, sim: &SimCtx) -> Value {
    let wave = normal_wave(g.d, &g.setup, g.round);
    let spec = live_normal_opts(g, &sim.seat, &wave);
    let seed = spec["seed"].as_u64().unwrap() as u32;
    let mut b = crate::sim::Battle::new(sim.data.clone(), &spec, seed, "n:ai_0");
    // layercap's live collection (sh_env layercap): the round's own field with a log (the log moves nothing)
    let lc = crate::layercap::live_attach(&mut b);
    let cap = (3700.0 / b.dt).ceil() as usize;
    // SH_DUMP_BATTLES=<file>: append each live normal battle (spec, seed, fieldId) for tools/synth_ref.mjs → sim_check
    if let Some(p) = std::env::var("SH_DUMP_BATTLES").ok().filter(|s| !s.is_empty()) {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
            let _ = writeln!(f, "{}", json!({"r": g.round, "game": g.seed, "seed": seed, "fieldId": "n:ai_0", "cap": cap, "spec": spec}));
        }
    }
    let mut t = 0usize;
    while !b.finished && t < cap { b.step(); t += 1; }
    if !b.finished { b.force_end("timeout"); }
    crate::tprof::battle(crate::tprof::FINAL, t);
    let pp = b.result.as_ref().and_then(|r| r.get("perPlayer")).and_then(|x| x.get("ai_0")).cloned().filter(|x| !x.is_null()).unwrap_or_else(empty_per_player);
    if let Some(l) = lc { crate::layercap::live_fight(&mut b, &l, t, g, "normal", &pp, &json!({ "leaked": pp.get("leaked").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0), "killed": pp.get("killed") })); }
    reconcile_command_chests(g, &pp);
    pp
}

/// bandCommands.js reconcileCommandChests(ps, result): a command chest that did not survive takes its mark with it
pub fn reconcile_command_chests(g: &mut Game, pp: &Value) {
    let lost: Vec<Value> = pp.get("commandChests").and_then(|x| x.as_array()).map(|a| a.iter().filter(|c| !jsv::truthy(c.get("alive"))).map(|c| c.get("id").cloned().unwrap_or(Value::Null)).collect()).unwrap_or_default();
    if !lost.is_empty() { g.command_marks.retain(|m| !lost.contains(m.get("id").unwrap_or(&Value::Null))); }
}

/// settle.js settle() for the solo bot seat after its normal field (no 联防): the LP loss, stats, bounty coins (own kills +
/// perfect payouts) into pendingFunds, bounty rounds, the IN_BATTLE layer gains (layerGainRoom, onLayers 'battle'), the
/// temporary layers for the onBattleResult converters, onBattleResult, recompute, eliminateBroken. Returns the LP loss.
pub fn settle_normal(g: &mut Game, pp: &Value) -> f64 { settle_normal_ex(g, pp, None, None) }
/// settle.js settle() for one seat of a co-op match: `survivors` = the seat was a leaker of a 联防 that ran (its loss is
/// min(cap, survivors) instead of its own counted leaks), `up` = the seat's perPlayer result of the 联防 field (a helper's
/// coins, damage, kills)
pub fn settle_normal_ex(g: &mut Game, pp: &Value, survivors: Option<f64>, up: Option<&Value>) -> f64 {
    let d = g.d;
    let cap = d.lp_cap_per_round() as f64;
    let leaked: Vec<&Value> = pp.get("leaked").and_then(|x| x.as_array()).map(|a| a.iter().filter(|l| jsv::truthy(Some(l)) && l.get("counted") != Some(&json!(false))).collect()).unwrap_or_default();
    let counted = leaked.len() as f64;
    let loss = crate::jsmath::min(cap, survivors.unwrap_or(counted));
    let perfect_flag = pp.get("perfect") != Some(&json!(false));
    g.lp -= loss;
    g.stats.lp_lost += loss;
    g.stats.leaks += counted;
    g.stats.kills += jsv::to_number(pp.get("killed")).nan0();
    g.stats.dmg_dealt += jsv::to_number(pp.get("damageDealt")).nan0();
    g.stats.healing += jsv::to_number(pp.get("healingDone")).nan0();
    if perfect_flag && counted == 0.0 { g.stats.perfect_rounds += 1; }
    g.stats.perfect_streak = if loss > 0.0 || counted > 0.0 { 0 } else { g.stats.perfect_streak + 1 };
    let mut coins = crate::jsmath::max(0.0, jsv::to_number(pp.get("coins")).nan0().trunc());
    if let Some(u) = up.filter(|u| u.is_object()) {
        coins += crate::jsmath::max(0.0, jsv::to_number(u.get("coins")).nan0().trunc());
        g.stats.dmg_dealt += jsv::to_number(u.get("damageDealt")).nan0();
        g.stats.kills += jsv::to_number(u.get("killed")).nan0();
        g.credited_kills += credited_kills_of(u);
    }
    g.credited_kills += credited_kills_of(pp);
    for b in g.bounties.iter() { if b.card.get("payout").and_then(|x| x.as_str()) == Some("perfect") && counted == 0.0 && perfect_flag { coins += jsv::to_number(b.card.get("coin")); } }
    if coins > 0.0 { g.pending_funds += coins; g.stats.funds_gained += coins; }
    for b in g.bounties.iter_mut() { b.rounds_left -= 1; }
    g.bounties.retain(|b| b.rounds_left > 0);
    // common.js commitBattleLayerGains: IN_BATTLE layer gains, at most the room under BOND_LAYER_CAP (none for a 规程
    // noStack bond); the raw write, then onLayers (no recompute between)
    commit_battle_layer_gains(g, pp);
    apply_temp_layers(g, pp);
    g.battle_living_chess = living_chess(g, pp);
    let mut ev = crate::ev::Ev { lp_loss: loss, perfect: counted == 0.0 && perfect_flag, ..Default::default() };
    g.dispatch(crate::ev::Hook::BattleResult, &mut ev);
    // 0.4.1: the temp layers stay until the next onPrepStart (match/prep.js deletes them there)
    g.recompute();
    // eliminateBroken (the match then finishes: no player is left); eliminate() drops the temp layers and returns every
    // piece's pool copies (a 自选 piece's to the stock: games.json diy.stock)
    if g.lp <= 0.0 { g.lp = 0.0; g.alive = false; g.temp_layers = None; g.eliminate_copies(); }
    loss
}

/// match/common.js commitBattleLayerGains(gd, ps, layerGains, dispatch)
pub fn commit_battle_layer_gains(g: &mut Game, pp: &Value) {
    let d = g.d;
    if let Some(lg) = pp.get("layerGains").and_then(|x| x.as_object()) {
        for (bond, n) in lg {
            let bi = match d.bid(bond) { Some(b) => b, None => continue };
            if d.no_layers(bi) { continue; }
            let n = jsv::to_number(Some(n));
            if !(n > 0.0) { continue; }
            let before = g.layers_of(bi);
            let add = crate::player::layer_gain_room(before, n.floor());
            if !(add > 0.0) { continue; }
            g.set_layers(bi, before + add);
            let mut ev = crate::ev::Ev { bond_id: Some(bi), from: before, to: before + add, reason: "battle".into(), ..Default::default() };
            g.dispatch(crate::ev::Hook::Layers, &mut ev);
        }
    }
}

/// match/common.js applyTempLayers(gd, ps, result): the battle's 规程 temporary layers (not on a noStack bond, ≥ 1,
/// at most 1e4) become ps.tempLayers, or none
pub fn apply_temp_layers(g: &mut Game, pp: &Value) {
    let d = g.d;
    let mut bag: Vec<(BId, f64)> = vec![];
    if let Some(tg) = pp.get("tempLayerGains").and_then(|x| x.as_object()) {
        for (bond, n) in tg {
            let bi = match d.bid(bond) { Some(b) => b, None => continue };
            if d.no_layers(bi) { continue; }
            let n = match n.as_f64() { Some(x) if x.is_finite() && x >= 1.0 => x, _ => continue };
            bag.push((bi, crate::jsmath::min(1e4, n.floor())));
        }
    }
    g.temp_layers = if bag.is_empty() { None } else { Some(bag) };
}

/// spec.js creditedKillsOf(player)
pub fn credited_kills_of(pp: &Value) -> f64 {
    if let Some(k) = pp.get("creditedKills").and_then(|x| x.as_f64()).filter(|x| *x >= 0.0 && x.fract() == 0.0) { return k; }
    pp.get("unitStats").and_then(|x| x.as_array()).map(|a| a.iter().map(|u| u.get("kills").and_then(|k| k.as_f64()).filter(|k| k.is_finite()).map(|k| crate::jsmath::max(0.0, k.trunc())).unwrap_or(0.0)).sum()).unwrap_or(0.0)
}

/// garrisons/meta.js livingOperators: operators (chess records) alive at the battle's end
pub fn living_chess(g: &Game, pp: &Value) -> i64 {
    pp.get("unitsEnd").and_then(|x| x.as_array()).map(|a| a.iter().filter(|u| u.get("alive") == Some(&json!(true)) && u.get("defId").and_then(|d| d.as_str()).map(|d| g.d.cid(d).is_some()).unwrap_or(false)).count() as i64).unwrap_or(0)
}

/// _sanitizeSpawns(list, ownerPlayerId)
pub fn sanitize_spawns(d: &Data, list: Vec<Value>, owner: Option<&str>) -> Vec<Value> {
    let mut out = vec![];
    for s in list {
        let ek = match s.get("enemyKey").and_then(|x| x.as_str()) { Some(k) if crate::waves::enemy(d, k).is_some() => k, _ => continue };
        let _ = ek;
        let mut o = s.as_object().unwrap().clone();
        let mut mods = o.get("mods").and_then(|m| m.as_object()).cloned().unwrap_or_default();
        let coins = o.get("bounty").filter(|b| b.is_object()).map(|b| jsv::to_number(b.get("coins"))).map(|c| if c.is_nan() { 0.0 } else { c.trunc() }).unwrap_or(0.0);
        if coins > 0.0 && mods.get("bountyId").map(|x| x.is_null()).unwrap_or(true) && mods.get("bountyCoins").map(|x| x.is_null()).unwrap_or(true) { mods.insert("bountyCoins".into(), jn(coins)); }
        o.insert("mods".into(), Value::Object(mods));
        if let Some(w) = owner { if o.get("ownerPlayerId").map(|x| x.is_null()).unwrap_or(true) { o.insert("ownerPlayerId".into(), json!(w)); } }
        out.push(Value::Object(o));
    }
    out
}

pub fn key_of(k: Key) -> String { key_str(k) }

// ---------------------------------------------------------------------------------------------------------------
// teacher2.mjs

use crate::game::Dir;
use crate::sim::defs::SimData;
use std::rc::Rc;

/// W.teach: { PN, BN, BB, S, LAM, bossLowLp }
#[derive(Clone, Debug)]
pub struct TeachCfg { pub pn: f64, pub bn: usize, pub bb: usize, pub s: usize, pub lam: f64, pub boss_low_lp: f64 }
impl TeachCfg {
    pub fn from_env() -> TeachCfg {
        let n = |k: &str, d: f64| std::env::var(k).ok().filter(|v| !v.is_empty()).and_then(|v| v.parse::<f64>().ok()).filter(|x| *x != 0.0).unwrap_or(d);
        TeachCfg { pn: n("ECON_TEACH_PN", 0.4), bn: n("ECON_TEACH_BN", 24.0) as usize, bb: n("ECON_TEACH_BB", 60.0) as usize, s: n("ECON_TEACH_S", 2.0) as usize, lam: n("ECON_TEACH_LAM", 0.5),
            boss_low_lp: std::env::var("ECON_TEACH_LOWLP").ok().and_then(|v| v.parse().ok()).unwrap_or(0.5) }
    }
}
/// env_full's teacher stream: trs = (Math.imul(trs, 1664525) + 1013904223) >>> 0
pub struct TeachRng { pub s: u32 }
impl TeachRng {
    pub fn new(seed: u32) -> TeachRng { TeachRng { s: (seed ^ 0x5bd1e995).wrapping_mul(2654435761) } }
    pub fn next(&mut self) -> f64 { self.s = self.s.wrapping_mul(1664525).wrapping_add(1013904223); self.s as f64 / 4294967296.0 }
}
const DIRS: [Dir; 4] = [Dir::Right, Dir::Up, Dir::Down, Dir::Left];

/// one teacher battle (the reference's teach/<seed>.jsonl line)
pub struct TeachBattle { pub r: i64, pub kind: &'static str, pub seed: u32, pub spec: Value, pub ticks: usize, pub reason: Option<String>, pub per_player: Value }
/// the per-thread battle data and the bot seat's tables
pub struct SimCtx { pub data: Rc<SimData>, pub seat: SeatTables }
impl SimCtx {
    pub fn load(path: &str) -> SimCtx {
        let data = Rc::new(SimData::load(path));
        // ECON_POTENTIAL: the defs and `cultivation` are exported at one potential (gen_simdata --potential; absent = 6)
        let (sp, ep) = (data.raw.get("potential").and_then(|x| x.as_i64()).unwrap_or(6), econ_potential().unwrap_or(6));
        if sp != ep { panic!("{}: exported at 潜能 {}, ECON_POTENTIAL gives {} — run tools/gen_simdata.mjs with --potential {} (and the same --diy)", path, sp, ep, ep); }
        let seat = SeatTables::from_simdata(&data.raw); SimCtx { data, seat }
    }
}

fn sum_obj(v: Option<&Value>) -> f64 { v.and_then(|x| x.as_object()).map(|o| o.values().fold(0.0, |a, x| a + x.as_f64().filter(|y| !y.is_nan()).unwrap_or(0.0))).unwrap_or(0.0) }
pub fn plan_out(plan: &Plan) -> Value { Value::Array(plan.iter().map(|(u, k, d)| json!([u, key_str(*k), d.as_str()])).collect()) }
/// boardPlan(ps): the board in insertion order
fn board_plan(g: &Game) -> Plan { g.board.v.iter().map(|(k, p)| (p.uid, *k, p.dir.unwrap_or(Dir::Right))).collect() }

pub struct Teacher { pub cfg: TeachCfg, pub battles: Vec<TeachBattle>, pub keep_battles: bool }

/// evalNormal's result: (v, res rows, pos)
pub struct Eval { pub v: f64, pub res: Vec<[f64; 5]>, pub pos: f64 }

impl Teacher {
    pub fn new(cfg: TeachCfg, keep_battles: bool) -> Teacher { Teacher { cfg, battles: vec![], keep_battles } }

    /// evalNormal(m, ps, gd, pieces, plan, seeds)
    pub fn eval_normal(&mut self, g: &mut Game, sim: &SimCtx, wave: &WaveJs, plan: &Plan, seeds: &[u32]) -> Eval {
        let tp = crate::tprof::start();
        let e = self.eval_normal_run(g, sim, wave, plan, seeds);
        crate::tprof::stop(tp, crate::tprof::NORMAL);
        e
    }
    fn eval_normal_run(&mut self, g: &mut Game, sim: &SimCtx, wave: &WaveJs, plan: &Plan, seeds: &[u32]) -> Eval {
        let cap = ((if wave.time_limit != 0.0 && !wave.time_limit.is_nan() { wave.time_limit } else { 60.0 } + 5.0) * crate::sim::normal_tick().recip()).ceil() as usize;
        let lp_cap = g.d.config.get("lpCapPerRound").filter(|x| !x.is_null()).and_then(|x| x.as_f64()).unwrap_or(10.0);
        let mut res = vec![];
        for &s in seeds {
            let spec = normal_opts(g, &sim.seat, wave, plan, s);
            // SH_DUMP_EVALS=<file> (2026-12-18): append each normal rehearsal (spec, seed, cap) for tools/synth_ref.mjs → sim_check —
            // battles a test builds through `serve` (a layout with a chosen summon on the board), written before they run
            if let Some(p) = std::env::var("SH_DUMP_EVALS").ok().filter(|x| !x.is_empty()) {
                use std::io::Write;
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
                    let _ = writeln!(f, "{}", json!({"r": g.round, "game": g.seed, "seed": s, "fieldId": "r:ai_0", "cap": cap, "spec": spec}));
                }
            }
            let mut b = crate::sim::Battle::new(sim.data.clone(), &spec, s, "r:ai_0");
            let mut t = 0;
            while t < cap && !b.finished { b.step(); t += 1; }
            if !b.finished { b.force_end("timeout"); }
            crate::tprof::battle(crate::tprof::NORMAL, t);
            let pp = b.result.as_ref().and_then(|r| r.get("perPlayer")).and_then(|x| x.get("ai_0")).cloned().unwrap_or(Value::Null);
            let lk: Vec<&Value> = pp.get("leaked").and_then(|x| x.as_array()).map(|a| a.iter().filter(|l| l.is_object() && l.get("counted") != Some(&json!(false))).collect()).unwrap_or_default();
            let lp = lk.iter().fold(0.0, |a, l| a + l.get("lpr").and_then(|x| x.as_f64()).filter(|x| x.is_finite()).unwrap_or(1.0));
            res.push([crate::jsmath::min(lp_cap, lp), lk.len() as f64, sum_obj(pp.get("layerGains")), pp.get("killed").and_then(|x| x.as_f64()).filter(|x| *x != 0.0 && !x.is_nan()).unwrap_or(0.0), sum_obj(pp.get("tempLayerGains"))]);
            if self.keep_battles { self.battles.push(TeachBattle { r: g.round, kind: "normal", seed: s, spec, ticks: t, reason: b.reason.clone(), per_player: pp }); }
        }
        let pos = prep_positional(g, plan);
        let v = res.iter().fold(0.0, |a, r| a - r[0] + self.cfg.lam * (r[2] + r[4] + pos) + 0.001 * r[3]) / res.len() as f64;
        Eval { v, res, pos }
    }

    /// the evaluator of a round: evalNormal, or evalBoss (None when it has no rehearsal input)
    fn eval(&mut self, g: &mut Game, sim: &SimCtx, wave: &WaveJs, plan: &Plan, seeds: &[u32], boss: Option<bool>) -> Option<Eval> {
        match boss { None => Some(self.eval_normal(g, sim, wave, plan, seeds)), Some(hidden) => self.eval_boss(g, sim, wave, plan, seeds, hidden) }
    }

    /// evalBoss(m, ps, gd, pieces, plan, seeds): the whole leader fight with the LP clock; objective pool share + faster kill
    pub fn eval_boss(&mut self, g: &mut Game, sim: &SimCtx, wave: &WaveJs, plan: &Plan, seeds: &[u32], hidden: bool) -> Option<Eval> {
        let tp = crate::tprof::start();
        let e = self.eval_boss_run(g, sim, wave, plan, seeds, hidden);
        crate::tprof::stop(tp, crate::tprof::BOSS);
        e
    }
    fn eval_boss_run(&mut self, g: &mut Game, sim: &SimCtx, wave: &WaveJs, plan: &Plan, seeds: &[u32], hidden: bool) -> Option<Eval> {
        if plan.is_empty() { return None; }
        let br = sim.data.raw["game"]["bossRules"].clone();
        let lt = br["levelTime"].get(g.round.to_string()).and_then(|x| x.as_f64()).filter(|x| *x != 0.0 && !x.is_nan());
        let after = lt.unwrap_or(br["overtimeAfterReal"].as_f64().unwrap());
        let (ts, drain) = (boss_time_scale(&br, g.d.is_solo()), br["overtimeDrainReal"].as_f64().unwrap());
        let due = |gt: f64| { let over = gt / ts - after; if over >= 1.0 { over.floor() * drain } else { 0.0 } };
        let lp0 = crate::jsmath::max(1.0, g.lp);
        let mut res = vec![];
        for &s in seeds {
            let mut spec = boss_candidate_opts(g, sim, wave, plan, hidden);
            let pool_hp = spec["boss"]["poolHp"].as_f64().unwrap();
            spec["seed"] = json!(s);
            // patches.mjs bossLayers: the boss fields' layer gains are on
            let mut run = spec.clone();
            run["flags"]["layerGainsEnabled"] = json!(true);
            let mut b = crate::sim::Battle::with_pool(sim.data.clone(), &run, s, "rb:ai_0", Some(crate::sim::boss::BossPool::shared(pool_hp)));
            let lost = Rc::new(std::cell::Cell::new(0.0f64));
            { let l = lost.clone(); b.on("enemyLeak", Rc::new(move |bt: &mut crate::sim::Battle, c: &mut crate::sim::hooks::Ctx| { if let Some(e) = c.enemy { let r = bt.units[e].lpr; l.set(l.get() + if r.is_finite() && r >= 0.0 { r } else { 1.0 }); } }), -1000.0, crate::sim::hooks::Owner::Tag("pdata".into()), false); }
            { let l = lost.clone(); b.on("lpLoss", Rc::new(move |_bt: &mut crate::sim::Battle, c: &mut crate::sim::hooks::Ctx| { if c.amount > 0.0 { l.set(l.get() + c.amount); } }), -1000.0, crate::sim::hooks::Owner::Tag("pdata".into()), false); }
            let hp = |b: &crate::sim::Battle| b.shared_boss.as_ref().map(|p| p.hp()).unwrap_or(0.0);
            let t = step_leader_candidate(&mut b, |sec| lp0 - lost.get() - due(sec));
            crate::tprof::battle(crate::tprof::BOSS, t);
            let result = match &b.result { Some(r) => r.clone(), None => b.build_result() };
            let pp = result.get("perPlayer").and_then(|x| x.get("ai_0")).cloned().unwrap_or(Value::Null);
            let (h, m) = (hp(&b), b.shared_boss.as_ref().map(|p| p.max_hp()).unwrap_or(1.0));
            res.push([crate::jsmath::min(1.0, 1.0 - h / m), if h <= 0.0 { 1.0 } else { 0.0 }, crate::jsmath::round(t as f64 / b.dt.recip()), sum_obj(pp.get("layerGains")), sum_obj(pp.get("tempLayerGains"))]);
            if self.keep_battles { self.battles.push(TeachBattle { r: g.round, kind: if hidden { "hidden" } else { "boss" }, seed: s, spec, ticks: t, reason: b.reason.clone(), per_player: pp }); }
        }
        let v = res.iter().fold(0.0, |a, r| a + r[0] + if r[1] != 0.0 { 0.2 * crate::jsmath::max(0.0, 1.0 - r[2] / 900.0) } else { 0.0 }) / res.len() as f64;
        Some(Eval { v, res, pos: prep_positional(g, plan) })
    }

    /// teach(m, ps, rnd, boss): the hill-climb; (start, best, cands) or None
    fn teach(&mut self, g: &mut Game, sim: &SimCtx, wave: &WaveJs, trnd: &mut TeachRng, boss: Option<bool>) -> Option<(Plan, Plan, Vec<Value>)> {
        let map = g.deploy_map_now();
        let chess_on: Vec<(u32, u16)> = g.board.v.iter().filter(|x| x.1.kind == Kind::Chess).map(|x| (x.1.uid, x.1.id)).collect();
        if chess_on.is_empty() { return None; }
        let mut legal: Vec<(u32, Vec<Key>)> = vec![];
        for (u, c) in &chess_on {
            let cls = g.d.econ().chess_place_class(*c);
            let mut ks = vec![];
            for r in (crate::game::FIELD_R0..=crate::game::FIELD_R1).rev() { for col in crate::game::FIELD_C0..=crate::game::FIELD_C1 { if crate::player::can_place(&map, cls, r, col) { ks.push((r, col)); } } }
            legal.push((*u, ks));
        }
        let legal_of = |u: u32| legal.iter().find(|x| x.0 == u).map(|x| &x.1);
        let steps = if boss.is_some() { self.cfg.bb } else { self.cfg.bn };
        let mut si: u64 = 0;
        let (seed, round) = (g.seed as u64, g.round as u64);
        let s_n = self.cfg.s;
        let mut seeds_for = || -> Vec<u32> { (0..s_n).map(|_| { si += 1; ((seed * 7919) as u32) ^ ((round * 31337) as u32) ^ ((si * 104729) as u32) }).collect() };
        let mut cands: Vec<Value> = vec![];
        let mut best = board_plan(g);
        let start = best.clone();
        let eval_rec = |me: &mut Teacher, g: &mut Game, plan: &Plan, seeds: Vec<u32>, cands: &mut Vec<Value>| -> Option<Eval> {
            let e = me.eval(g, sim, wave, plan, &seeds, boss)?;
            cands.push(json!({ "plan": plan_out(plan), "seeds": seeds, "res": e.res.iter().map(|r| r.iter().map(|x| jn(*x)).collect::<Vec<_>>()).collect::<Vec<_>>(), "pos": jn(e.pos) }));
            Some(e)
        };
        let s0 = seeds_for();
        eval_rec(self, g, &best, s0, &mut cands)?;
        for _ in 0..steps {
            let mut cand = best.clone();
            let f: Vec<u32> = best.iter().map(|x| x.0).filter(|u| legal_of(*u).is_some()).collect();
            if f.is_empty() { break; }
            let u = f[(trnd.next() * f.len() as f64).floor() as usize];
            let mv = trnd.next();
            let ix = |p: &Plan, u: u32| p.iter().position(|x| x.0 == u).unwrap();
            if mv < 0.4 {
                let free: Vec<Key> = legal_of(u).unwrap().iter().copied().filter(|k| !cand.iter().any(|x| x.1 == *k)).collect();
                if free.is_empty() { continue; }
                let k = free[(trnd.next() * free.len() as f64).floor() as usize];
                let i = ix(&cand, u); cand[i].1 = k;
                if trnd.next() < 0.5 { cand[i].2 = DIRS[(trnd.next() * 4.0).floor() as usize]; }
            } else if mv < 0.7 {
                let v = f[(trnd.next() * f.len() as f64).floor() as usize];
                if v == u { continue; }
                let (iu, iv) = (ix(&cand, u), ix(&cand, v));
                let (ku, kv) = (cand[iu].1, cand[iv].1);
                if !legal_of(u).unwrap().contains(&kv) || !legal_of(v).unwrap().contains(&ku) { continue; }
                cand[iu].1 = kv; cand[iv].1 = ku;
            } else {
                let i = ix(&cand, u);
                let d: Vec<Dir> = DIRS.iter().copied().filter(|x| *x != cand[i].2).collect();
                cand[i].2 = d[(trnd.next() * d.len() as f64).floor() as usize];
            }
            let seeds = seeds_for();
            let e = eval_rec(self, g, &cand, seeds.clone(), &mut cands);
            let inc = eval_rec(self, g, &best, seeds, &mut cands);
            if let (Some(e), Some(inc)) = (e, inc) { if e.v > inc.v + 1e-9 { best = cand; } }
        }
        Some((start, best, cands))
    }

    /// label(m, ps, rnd) for a normal round: (record, lp, leaks)
    pub fn label_normal(&mut self, g: &mut Game, sim: &SimCtx, trnd: &mut TeachRng) -> (Option<Value>, Option<f64>, Option<f64>) {
        if g.wave.is_none() { return (None, None, None); }
        let wave = normal_wave(g.d, &g.setup, g.round);
        let has_board = !g.board.v.is_empty();
        if !(has_board && trnd.next() < self.cfg.pn) {
            if !has_board { return (None, None, None); }
            let seed = ((g.seed as u64 * 7919) as u32) ^ ((g.round as u64 * 31337) as u32);
            let e = self.eval_normal(g, sim, &wave, &board_plan(g), &[seed]);
            return (None, Some(e.res[0][0]), Some(e.res[0][1]));
        }
        let st = state_of(g, &wave, false);
        let (start, best, cands) = match self.teach(g, sim, &wave, trnd, None) { Some(x) => x, None => return (None, None, None) };
        let so = plan_out(&start);
        let s0: Vec<Vec<f64>> = cands.iter().filter(|c| c["plan"] == so).flat_map(|c| c["res"].as_array().unwrap().iter().map(|r| r.as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect::<Vec<f64>>()).collect::<Vec<_>>()).collect();
        let avg = |i: usize| if s0.is_empty() { None } else { Some(s0.iter().fold(0.0, |a, r| a + r[i]) / s0.len() as f64) };
        let mut rec = st;
        let o = rec.as_object_mut().unwrap();
        o.insert("start".into(), so); o.insert("best".into(), plan_out(&best)); o.insert("cands".into(), Value::Array(cands)); o.insert("src".into(), json!("econ-full2"));
        (Some(rec), avg(0), avg(1))
    }
}

impl Teacher {
    /// label(m, ps, rnd) for a boss round (Final Assault / Hidden Core): the record or None
    pub fn label_boss(&mut self, g: &mut Game, sim: &SimCtx, trnd: &mut TeachRng) -> Option<Value> {
        if g.board.v.is_empty() { return None; }
        let hidden = Some(g.round) == g.d.hidden_round() && g.round != g.d.boss_round();
        let bid = if hidden { g.setup.hidden_boss_id.clone() } else { g.boss_id.clone() }.unwrap_or_default();
        let wave = boss_wave(g.d, &g.setup, g.round, &bid);
        let st = state_of(g, &wave, true);
        let (start, best, cands) = self.teach(g, sim, &wave, trnd, Some(hidden))?;
        let mut rec = st;
        let o = rec.as_object_mut().unwrap();
        o.insert("start".into(), plan_out(&start)); o.insert("best".into(), plan_out(&best)); o.insert("cands".into(), Value::Array(cands)); o.insert("src".into(), json!("econ-full2"));
        Some(rec)
    }
}

/// apply(m, ps, plan, passes): the board into the plan (several passes — the edit picker 4, ECON_GEN 8; a move onto an
/// occupied tile swaps)
pub fn apply_plan(g: &mut Game, plan: &Value, passes: usize) -> bool {
    // (uid, the plan's tile text, Number() of its parts, dir): JS compares the board key with the plan's text (`loc.key ===
    // k`), so a plan that passed genCheck with " 3,4" moves but never counts as placed
    let rows: Vec<(u32, String, Key, Dir)> = plan.as_array().unwrap().iter().map(|x| {
        let ks = js_str(&x[1]);
        let k: Vec<i32> = ks.split(',').map(|v| jsv::str_to_number(v) as i32).collect();
        (x[0].as_f64().unwrap() as u32, ks, (k[0], k[1]), Dir::parse(x[2].as_str().unwrap()).unwrap())
    }).collect();
    let at = |g: &Game, u: u32, ks: &str, d: Dir| -> bool { g.board.v.iter().find(|x| x.1.uid == u).map(|x| key_str(x.0) == ks && x.1.dir.unwrap_or(Dir::Right) == d).unwrap_or(false) };
    for _ in 0..passes {
        let mut moved = false;
        for (u, ks, k, d) in &rows {
            if g.find(*u).is_none() { continue; }
            if at(g, *u, ks, *d) { continue; }
            if g.move_to_board(*u, k.0, k.1, *d).is_ok() { moved = true; }
        }
        if !moved { break; }
    }
    rows.iter().all(|(u, ks, _, d)| at(g, *u, ks, *d))
}

// ---------------------------------------------------------------- summons in a layout (2026-12-18)
// A layout may field the seat's summons itself: its rows are the operators (each once, as before) and then, optionally, summons —
// a row names either a summon standing on the board (at most once) or a stack waiting in the 整备区 / the overflow queue (once per
// copy it fields). A summon on the board that the layout does not name goes back to its stack. Summons never count toward the
// deploy cap. The game's own moves decide what is legal (placement class, deploy map, the summoner's range at its new place).

/// Summons the battle engine cannot fight with as board pieces (a battle with one on the board would stop with "not yet
/// implemented"): no layout may field them and bot::place_summons leaves them in the 整备区. Empty since 2026-12-18 — 狼群's
/// token kit and 白铁's 铁钳号 device were the two, found with training/train/gen/summon_kits.py and ported the same day
/// (sim/content/kits/vigil.rs wolf_piece_kit, batch_a/specials.rs crab_kit); the list stays for a kind a later version adds.
pub const SUMMON_NO_SIM: [&str; 0] = [];
pub fn summon_no_sim(d: &Data, tid: u16) -> bool { SUMMON_NO_SIM.contains(&d.token_ids[tid as usize].as_str()) }

/// the seat's summons for a layout: one entry per summon on the board ({uid, id, own: its summoner's uid | null, n: 1, at, d}) and
/// per stack in the 整备区 / the overflow queue ({uid, id, own, n: copies, at: null, loc: "hand" | "temp"}); "sim": false marks a
/// kind the battle engine cannot field (SUMMON_NO_SIM)
pub fn summon_info(g: &Game) -> Value {
    let d = g.d;
    let mut out: Vec<Value> = vec![];
    let mark = |mut v: Value, tid: u16| { if summon_no_sim(d, tid) { v["sim"] = json!(false); } v };
    for (k, p) in &g.board.v {
        if p.kind == Kind::Token { out.push(mark(json!({ "uid": p.uid, "id": d.token_ids[p.id as usize], "own": p.owner_uid, "n": 1, "at": key_str(*k), "d": p.dir.unwrap_or(Dir::Right).as_str() }), p.id)); }
    }
    for (loc, row) in [("hand", &g.hand[..]), ("temp", &g.temp[..])] {
        for p in row.iter().flatten() {
            if p.kind == Kind::Token { out.push(mark(json!({ "uid": p.uid, "id": d.token_ids[p.id as usize], "own": p.owner_uid, "n": p.count.unwrap_or(1).max(1), "at": null, "loc": loc }), p.id)); }
        }
    }
    Value::Array(out)
}

/// whether a layout changes which summons stand on the board: it names a piece that is not on the board (a stack) or leaves a
/// board summon out. Such a layout goes through realize_plan; any other is a plain board plan (apply_plan / plan_board)
pub fn summon_change(g: &Game, plan: &Plan) -> bool {
    plan.iter().any(|x| !g.board.v.iter().any(|b| b.1.uid == x.0)) || g.board.v.iter().any(|b| b.1.kind == Kind::Token && !plan.iter().any(|x| x.0 == b.1.uid))
}

/// a layout with summon rows played with the game's own moves: every summon whose summoner is on the board goes back to its
/// stack (Game::lift_summons), the operators take their tiles (apply_plan), then each summon row fields one copy from its stack
/// (move_to_board: the game's legality). Ok(the board as a plain plan) when every row stands where the layout put it; Err(why)
/// otherwise — the game is then left as far as the moves got, so call it on a copy when the layout may fail
pub fn realize_plan(g: &mut Game, plan: &Plan) -> Result<Plan, String> {
    let owners: Vec<u32> = g.board.v.iter().filter(|x| x.1.kind == Kind::Chess).map(|x| x.1.uid).collect();
    let mut chess: Plan = vec![];
    // (summoner uid, token id, tile, facing) per summon row; `fixed`: the rows of pieces the layout may not move
    let mut toks: Vec<(u32, u16, Key, Dir)> = vec![];
    let mut fixed: Plan = vec![];
    for &(u, k, dir) in plan {
        let (kind, id, own, on_board) = match g.find(u) {
            Some(l) if !matches!(l, crate::game::Loc::Equipped { .. }) => { let p = g.at(l); (p.kind, p.id, p.owner_uid, matches!(l, crate::game::Loc::Board(_))) }
            _ => return Err(format!("uid {} is not a piece of this seat", u)),
        };
        match kind {
            Kind::Chess => { if !on_board { return Err(format!("operator {} is not on the board", u)); } chess.push((u, k, dir)); }
            Kind::Token => match own.filter(|o| owners.contains(o)) {
                Some(o) => toks.push((o, id, k, dir)),
                None => { if !on_board { return Err(format!("summon {} has no summoner on the board", u)); } fixed.push((u, k, dir)); }
            },
            Kind::Item => { if !on_board { return Err(format!("item {} is not on the board", u)); } fixed.push((u, k, dir)); }
        }
    }
    for &(u, k, dir) in &fixed {
        let ok = g.board.v.iter().any(|x| x.1.uid == u && x.0 == k && x.1.dir.unwrap_or(Dir::Right) == dir);
        if !ok { return Err(format!("piece {} may not move", u)); }
    }
    for u in &owners { if !chess.iter().any(|x| x.0 == *u) { return Err(format!("operator {} is missing", u)); } }
    g.lift_summons();
    if !apply_plan(g, &plan_out(&chess), 8) { return Err("the operators did not apply".into()); }
    for &(o, tid, k, dir) in &toks {
        let name = &g.d.token_ids[tid as usize];
        let su = g.summon_stack(o, tid).ok_or_else(|| format!("no copy of {} left for {}", name, o))?;
        g.move_to_board(su, k.0, k.1, dir).map_err(|e| format!("{} of {} at {}: {}", name, o, key_str(k), e))?;
    }
    for &(u, k, dir) in &chess {
        if !g.board.v.iter().any(|x| x.1.uid == u && x.0 == k && x.1.dir.unwrap_or(Dir::Right) == dir) { return Err(format!("operator {} is not at {}", u, key_str(k))); }
    }
    for &(o, tid, k, dir) in &toks {
        let ok = matches!(g.board.get(k), Some(p) if p.kind == Kind::Token && p.owner_uid == Some(o) && p.id == tid && p.dir.unwrap_or(Dir::Right) == dir);
        if !ok { return Err(format!("{} of {} did not stay at {}", g.d.token_ids[tid as usize], o, key_str(k))); }
    }
    let want = toks.len() + fixed.iter().filter(|x| matches!(g.board.get(x.1), Some(p) if p.kind == Kind::Token)).count();
    let have = g.board.v.iter().filter(|x| x.1.kind == Kind::Token).count();
    if have != want { return Err(format!("{} summons on the board, the layout fields {}", have, want)); }
    Ok(board_plan(g))
}

/// bossCandidateOpts(m, ps, byUid, plan): one boss rehearsal input (the plan's detached board, the visible team LP, a fresh pool)
pub fn boss_candidate_opts(g: &mut Game, sim: &SimCtx, wave: &WaveJs, plan: &Plan, hidden: bool) -> Value {
    let kind = if hidden { "hidden" } else { "boss" };
    let bid = if hidden { g.setup.hidden_boss_id.clone() } else { g.boss_id.clone() }.unwrap_or_default();
    let spawns = boss_field_spawns(g.d, g.round, wave, &g.bounties, "ai_0");
    let team_lp = crate::jsmath::max(0.0, g.lp);
    let board = plan_board(g, plan);
    let live = std::mem::replace(&mut g.board, board.clone());
    let bonds = g.compute_bonds();
    g.board = live;
    let mut input = battle_input(g, &sim.seat, &board, &bonds);
    { let o = input.as_object_mut().unwrap(); o.insert("lpForBoss".into(), jn(team_lp)); o.insert("contentInfo".into(), content_info(g, kind)); }
    let br = &sim.data.raw["game"]["bossRules"];
    let hp = br["poolHp"][&bid].as_f64().unwrap();
    let hp = crate::realfix::pool_extra(hp, 1).unwrap_or(hp);
    let dp = g.d.config.get("dp").filter(|x| x.is_object());
    let dpn = |k: &str, dflt: f64| jn(jsv::num_or(dp.and_then(|x| x.get(k)), dflt));
    json!({
        "seed": crate::rng::derive_seed(0xA11CE, &format!("fa:{}:0", g.round)), "kind": kind, "modeId": g.d.mode_id, "round": g.round, "stageId": g.stage_id,
        "rect": { "r0": 0, "r1": 5, "c0": 0, "c1": 20 }, "timeLimit": null, "players": [input], "spawns": sanitize_spawns(g.d, spawns, None), "routes": wave.routes,
        "sharedBoss": { "maxHp": jn(hp), "hp": jn(hp) }, "boss": { "poolHp": jn(hp), "poolMax": jn(hp) },
        "flags": { "layerGainsEnabled": g.d.boss_layer_gains_enabled(), "dpInit": dpn("init", 10.0), "dpPerSec": dpn("perSec", 1.0), "dpMax": dpn("max", 99.0), "enemyScale": boss_flag_scale(g.d, &br, g.round) },
        "fieldId": "rb:ai_0", "enemyOverrides": wave.overrides, "waveId": wave.template_id, "bossId": bid,
    })
}

/// teacher2 stateOf diyRec: a 自选 piece (ECON_DIY) carries `rec` — the operator's bonds / position / range of the seat's
/// data view (the data file's slot record has none); train/features.py reads them over the slot's
fn with_diy_rec(d: &crate::data::Data, c: CId, mut v: Value) -> Value {
    let r = &d.ch(c).raw;
    if r.get("diyFor").map(|x| x.is_string()).unwrap_or(false) {
        v.as_object_mut().unwrap().insert("rec".into(), json!({ "bonds": r.get("bonds").filter(|x| x.is_array()).cloned().unwrap_or(json!([])),
            "position": r.get("position").cloned().unwrap_or(Value::Null), "canHitFly": jsv::truthy(r.get("canHitFly")), "rangeGrid": r.get("rangeGrid").cloned().unwrap_or(Value::Null) }));
    }
    v
}

/// stateOf(m, ps, boss)
pub fn state_of(g: &mut Game, wave: &WaveJs, boss: bool) -> Value {
    let d = g.d;
    let mut pieces = vec![];
    for (k, p) in &g.board.v {
        if p.kind == Kind::Chess { pieces.push(with_diy_rec(d, p.id, json!({ "uid": p.uid, "id": d.ch(p.id).id, "e": if d.ch(p.id).is_golden { 1 } else { 0 }, "t": d.chess_tier(p.id), "it": p.items.iter().map(|i| json!(d.it(i.id).id)).collect::<Vec<_>>(), "at": key_str(*k), "d": p.dir.unwrap_or(Dir::Right).as_str() }))); }
        else { pieces.push(json!({ "uid": p.uid, "id": if p.kind == Kind::Token { json!(d.token_ids[p.id as usize]) } else { json!(d.it(p.id).id) }, "kind": if p.kind == Kind::Token { "token" } else { "item" }, "at": key_str(*k), "d": p.dir.unwrap_or(Dir::Right).as_str() })); }
    }
    for p in g.hand.iter().flatten() { if p.kind == Kind::Chess { pieces.push(with_diy_rec(d, p.id, json!({ "uid": p.uid, "id": d.ch(p.id).id, "e": if d.ch(p.id).is_golden { 1 } else { 0 }, "t": d.chess_tier(p.id), "it": p.items.iter().map(|i| json!(d.it(i.id).id)).collect::<Vec<_>>(), "at": null }))); } }
    let mut bonds = Map::new();
    for (i, b) in g.bonds.iter().enumerate() { if let Some(s) = b { if s.count != 0.0 || s.layers != 0.0 { bonds.insert(d.bond(i as BId).id.clone(), json!([jn(s.count), s.tier, jn(s.layers)])); } } }
    let mut counts = Map::new();
    for sp in &wave.spawns { if let Some(ek) = sp.get("enemyKey").and_then(|x| x.as_str()) { let c = sp.get("count").and_then(|x| x.as_f64()).filter(|x| *x != 0.0).unwrap_or(1.0); let v = counts.get(ek).and_then(|x| x.as_f64()).unwrap_or(0.0) + c; counts.insert(ek.to_string(), jn(v)); } }
    let routes: Vec<Value> = wave.routes.as_array().cloned().unwrap_or_default().iter().map(|r| if r.is_object() {
        let mut o = Map::new();
        for (k, src) in [("m", "motion"), ("s", "start"), ("e", "end"), ("c", "checkpoints")] { if let Some(x) = r.get(src) { o.insert(k.into(), x.clone()); } }
        Value::Object(o) } else { Value::Null }).collect();
    let hidden = boss && Some(g.round) == d.hidden_round() && g.round != d.boss_round();
    let act: f64 = g.bonds.iter().flatten().filter(|s| s.active).map(|s| s.layers).sum();
    let mut layers = Map::new();
    for (b, v) in &g.layers { layers.insert(d.bond(*b).id.clone(), jn(*v)); }
    let dm: Vec<Value> = g.deploy_map_now().iter().map(|(k, m)| json!([key_str(*k), if *m { "melee" } else { "ranged" }])).collect();
    json!({ "round": g.round, "boss": boss, "hidden": hidden, "stage": g.stage_id, "bossId": if hidden { g.setup.hidden_boss_id.clone() } else { g.boss_id.clone() }, "lp": jn(g.lp), "actLayers": jn(act),
        "lvl": g.shop.level, "cap": g.deploy_cap(), "band": g.band_id, "P": null, "pieces": pieces, "bonds": bonds, "layers": layers, "deployMap": dm,
        "wave": { "id": wave.template_id, "enemies": counts, "routes": routes } })
}

/// prepPositional(ps, gd, pieces, plan): the positional prep-phase layers of a layout
pub fn prep_positional(g: &Game, plan: &Plan) -> f64 { prep_positional_x(g, plan, &[]) }
/// prep_positional with extra 休整期结束时 runs: each uid in `extra` fires its SERVER_PREP_FIN traits once more (苏苏洛 【强制休整】)
pub fn prep_positional_x(g: &Game, plan: &Plan, extra: &[u32]) -> f64 {
    let d = g.d;
    let active: Vec<BId> = g.bonds.iter().enumerate().filter(|(_, b)| b.map(|s| s.active).unwrap_or(false)).map(|(i, _)| i as BId).collect();
    // at: key → (piece, r, c, dir), plan order
    let mut at: Vec<(Key, Piece, Dir)> = vec![];
    for &(u, k, dir) in plan {
        let p = match g.board.v.iter().find(|x| x.1.uid == u) { Some(x) => x.1.clone(), None => continue };
        if p.kind != Kind::Chess { continue; }
        match at.iter_mut().find(|x| x.0 == k) { Some(x) => { x.1 = p; x.2 = dir; } None => at.push((k, p, dir)) }
    }
    let bonds_of = |p: &Piece| d.ch(p.id).bonds.iter().copied().filter(|b| active.contains(b)).count() as f64;
    let gars = |p: &Piece| -> Vec<&crate::data::Garrison> { d.ch(p.id).garrisons.iter().filter_map(|gid| d.garrison(gid)).collect() };
    let front = |k: Key, dir: Dir, n: i32| -> Option<&(Key, Piece, Dir)> { let (a, b) = dir.vec(); let t = (k.0 + a * n, k.1 + b * n); at.iter().find(|x| x.0 == t) };
    let add_bond = |g2: &crate::data::Garrison| -> f64 {
        let list: Vec<String> = g2.raw.get("bbStr").and_then(|s| s.get("bond")).and_then(|x| x.as_str()).unwrap_or("").split(',').filter(|s| !s.is_empty()).map(|s| s.to_string()).collect();
        list.iter().filter(|b| d.bid(b).map(|i| active.contains(&i)).unwrap_or(false)).count() as f64 * crate::jsv::to_number(g2.bb.get("count")).nan0()
    };
    let position = |x: &(Key, Piece, Dir), g2: &crate::data::Garrison, amount: f64| -> f64 {
        let mut n = bonds_of(&x.1) * amount;
        let dirn = if g2.raw.get("bbStr").and_then(|s| s.get("dir")).and_then(|v| v.as_str()) == Some("behind") { -1 } else { 1 };
        if let Some(o) = front(x.0, x.2, dirn) { if o.1.uid != x.1.uid { n += bonds_of(&o.1) * amount; } }
        n
    };
    let mut total = 0.0;
    for x in &at {
        for g2 in gars(&x.1) {
            let k = g2.effect_key.as_str();
            let cnt = crate::jsv::to_number(g2.bb.get("count")).nan0();
            let before = total;
            if k == "SERVER_ADD_BOND_POSITION" { total += position(x, g2, cnt); }
            else if k == "SERVER_ADD_BOND_POSITION_COUNT_SELL_PRICE" {
                let sp = d.ch(x.1.id).sell_price.filter(|v| *v != 0.0 && !v.is_nan()).unwrap_or(1.0);
                let multi = { let m = crate::jsv::to_number(g2.bb.get("multi")); if m != 0.0 && !m.is_nan() { m } else { 1.0 } };
                total += position(x, g2, sp * multi);
            } else if k == "SERVER_FRONT_SAME_EFFECT_PREP_FIN" || k == "SERVER_FRONT_SAME_EFFECT_PREP_START" {
                let ev = if k.ends_with("FIN") { "SERVER_PREP_FIN" } else { "SERVER_PREP_START" };
                let o = match front(x.0, x.2, 1) { Some(o) => o, None => continue };
                for h in gars(&o.1) {
                    if h.raw.get("eventType").and_then(|v| v.as_str()) != Some(ev) { continue; }
                    if h.effect_key == "SERVER_ADD_BOND" { total += add_bond(h); }
                    else if h.effect_key == "SERVER_ADD_BOND_POSITION" { total += position(x, h, crate::jsv::to_number(h.bb.get("count")).nan0()); }
                }
            } else if k == "SERVER_TRIGGER_ANOTHER" {
                let o = match front(x.0, x.2, 1) { Some(o) => o, None => continue };
                for h in gars(&o.1) { if h.raw.get("eventType").and_then(|v| v.as_str()) == Some("SERVER_GAIN") && h.effect_key == "SERVER_ADD_BOND" { total += add_bond(h); } }
            }
            // an extra run of this piece's 休整期结束时 traits adds the same again
            let times = extra.iter().filter(|u| **u == x.1.uid).count() as f64;
            if times > 0.0 && g2.raw.get("eventType").and_then(|v| v.as_str()) == Some("SERVER_PREP_FIN") { total += (total - before) * times; }
        }
    }
    total
}
trait Nan0 { fn nan0(self) -> f64; }
impl Nan0 for f64 { fn nan0(self) -> f64 { if self.is_nan() { 0.0 } else { self } } }

// ---------------------------------------------------------------------------------------------------------------
// the live boss rounds (bossRounds.js startFinalAssault → the server-run boss field → _finishFinal)

/// the outcome of one live boss field: (victory, the player's perPlayer result, the battle's reason)
pub struct FinalOut { pub victory: bool, pub pp: Value, pub reason: Option<String>, pub ticks: usize, pub spec: Value,
    /// the field's battle seed and the leader-pool damage per unit [name, dealt, hits, most hits at one time] (SH_FASTBOSS)
    pub bseed: u32, pub tally: Vec<Value>,
    /// the field's countdown (levelTime[round], else overtimeAfterReal) and combatTimeScale (the time bonus)
    pub lt: f64, pub scale: f64, pub elapsed_real: f64,
    /// the leader pool at the field's end: (hp, maxHp) (env_full ECON_REAL: the share of the pool depleted)
    pub pool: (f64, f64) }

/// startFinalAssault(hidden) for the solo bot seat: the boss field built from the live board (battleInput + lpForBoss +
/// onBattleStart), run as the match's FieldRunner runs a server-side client-combat field (CreditPool over the round's pool,
/// enemyLeak / lpLoss on the team LP, the overtime drain, the team-LP force end, HARD_CAP_SECONDS), with the teacher's
/// patches.mjs layer gains on
/// SH_DIG_DUMP: the full unit state (sim_check full_state's layout)
fn dig_state(b: &crate::sim::Battle) -> Vec<Value> {
    b.units.iter().map(|u| {
        let sp = u.skill.as_ref().map(|s| Value::from(s.sp)).unwrap_or(Value::Null);
        let kind = match u.kind { crate::sim::Kind::Op => "op", crate::sim::Kind::Token => "token", crate::sim::Kind::Enemy => "enemy", crate::sim::Kind::Device => "device" };
        let buffs: Vec<Value> = u.buffs.iter().map(|x| { let x = x.borrow(); json!([x.key, x.stacks, if x.time_left.is_finite() { Value::from(x.time_left) } else { Value::Null }]) }).collect();
        json!([u.id, kind, u.def_id, if u.alive { 1 } else { 0 }, if u.deployed { 1 } else { 0 }, u.x, u.y, u.hp, sp, buffs])
    }).collect()
}

pub fn run_final(g: &mut Game, sim: &SimCtx, hidden: bool, team_lp: &mut f64) -> FinalOut {
    run_final_observed(g, sim, hidden, team_lp, None)
}

/// Optional audit consumer. The field runs the same step and overtime loop in both modes.
pub trait FinalObserver {
    fn attach(&mut self, battle: &mut crate::sim::Battle);
    fn frame(&mut self, battle: &crate::sim::Battle, team_lp: f64);
}
pub fn run_final_observed(g: &mut Game, sim: &SimCtx, hidden: bool, team_lp: &mut f64, mut observer: Option<&mut dyn FinalObserver>) -> FinalOut {
    let kind = if hidden { "hidden" } else { "boss" };
    let bid = if hidden { g.setup.hidden_boss_id.clone() } else { g.boss_id.clone() }.unwrap_or_default();
    let br = sim.data.raw["game"]["bossRules"].clone();
    let max_hp = crate::jsmath::max(1.0, br["poolHp"][&bid].as_f64().unwrap());
    let max_hp = crate::realfix::pool_extra(max_hp, 1).unwrap_or(max_hp);
    let wave = boss_wave(g.d, &g.setup, g.round, &bid);
    let spawns = boss_field_spawns(g.d, g.round, &wave, &g.bounties, "ai_0");
    g.deploy_map_now();
    if g.legality_stale { g.recompute(); }
    let board = g.board.clone();
    let bonds = g.bonds.clone();
    let mut input = battle_input(g, &sim.seat, &board, &bonds);
    input.as_object_mut().unwrap().insert("lpForBoss".into(), jn(*team_lp));
    let mut ev = crate::ev::Ev { round: Some(g.round), battle_kind: Some(kind), ..Default::default() };
    g.dispatch(crate::ev::Hook::BattleStart, &mut ev);
    input.as_object_mut().unwrap().insert("contentInfo".into(), content_info(g, kind));
    let dp = g.d.config.get("dp").filter(|x| x.is_object());
    let dpn = |k: &str, dflt: f64| jn(jsv::num_or(dp.and_then(|x| x.get(k)), dflt));
    let seed = crate::rng::derive_seed(g.seed, &format!("b1:{}", g.round));
    let spec = json!({
        "fieldId": "b1", "kind": kind, "seed": seed, "modeId": g.d.mode_id, "round": g.round, "stageId": g.stage_id, "rect": { "r0": 0, "r1": 5, "c0": 0, "c1": 20 },
        "timeLimit": null, "players": [input], "spawns": sanitize_spawns(g.d, spawns, None), "routes": wave.routes,
        "flags": { "layerGainsEnabled": true, "dpInit": dpn("init", 10.0), "dpPerSec": dpn("perSec", 1.0), "dpMax": dpn("max", 99.0), "enemyScale": boss_flag_scale(g.d, &br, g.round) },
        "enemyOverrides": wave.overrides, "waveId": wave.template_id, "bossId": bid, "boss": { "poolHp": jn(max_hp), "poolMax": jn(max_hp) },
    });
    if let Some(p) = std::env::var("SH_DUMP_BATTLES").ok().filter(|s| !s.is_empty()) {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
            let _ = writeln!(f, "{}", json!({"r": g.round, "game": g.seed, "seed": seed, "fieldId": "b1", "spec": spec}));
        }
    }
    let mut b = crate::sim::Battle::with_pool(sim.data.clone(), &spec, seed, "b1", Some(crate::sim::boss::BossPool::credit(max_hp, max_hp)));
    let lc = crate::layercap::live_attach(&mut b);
    let team = Rc::new(std::cell::Cell::new(*team_lp));
    let loss = { let team = team.clone(); Rc::new(move |n: f64| { if team.get().is_nan() || !n.is_finite() || !(n > 0.0) { return; } team.set(crate::jsmath::max(0.0, team.get() - n)); }) };
    { let l = loss.clone(); b.on("enemyLeak", Rc::new(move |bt: &mut crate::sim::Battle, c: &mut crate::sim::hooks::Ctx| { if let Some(e) = c.enemy { let r = bt.units[e].lpr; l(if r.is_finite() && r >= 0.0 { r } else { 1.0 }); } }), -1000.0, crate::sim::hooks::Owner::Tag("match".into()), false); }
    { let l = loss.clone(); b.on("lpLoss", Rc::new(move |_bt: &mut crate::sim::Battle, c: &mut crate::sim::hooks::Ctx| l(c.amount)), -1000.0, crate::sim::hooks::Owner::Tag("match".into()), false); }
    let lt = br["levelTime"].get(g.round.to_string()).and_then(|x| x.as_f64()).filter(|x| *x != 0.0 && !x.is_nan());
    let start_real = lt.unwrap_or(br["overtimeAfterReal"].as_f64().unwrap());
    let (scale, drain) = (boss_time_scale(&br, g.d.is_solo()), br["overtimeDrainReal"].as_f64().unwrap());
    let cap = (3700.0 / b.dt).ceil() as usize;
    let (mut ticks, mut steps, mut applied) = (0usize, 0usize, 0.0f64);
    let pool_hp = |b: &crate::sim::Battle| b.shared_boss.as_ref().map(|p| p.hp()).unwrap_or(0.0);
    if let Some(obs) = observer.as_mut() { obs.attach(&mut b); }
    // SH_DIG_LIVE=<file> (debugging): every tick's state digest of the live leader field ("round tick digest teamLp"), and
    // with SH_DIG_DUMP=<tick> the full unit state at that tick (the `S` line, sim_check --dump's layout)
    let dig = std::env::var("SH_DIG_LIVE").ok().filter(|s| !s.is_empty());
    let dig_dump: Option<usize> = std::env::var("SH_DIG_DUMP").ok().and_then(|s| s.parse().ok());
    let mut dig_out = String::new();
    // SH_DIG_TRACE=a-b: the `damaged` events of ticks a..b (sim_check --trace's layout), on stderr
    if dig.is_some() {
        if let Some((t0, t1)) = std::env::var("SH_DIG_TRACE").ok().and_then(|s| { let v: Vec<u64> = s.split('-').filter_map(|x| x.parse().ok()).collect(); if v.len() == 2 { Some((v[0], v[1])) } else { None } }) {
            let round = g.round;
            b.on("damaged", Rc::new(move |bt: &mut crate::sim::Battle, c: &mut crate::sim::hooks::Ctx| {
                let t = bt.tick_count + 1; if t < t0 || t > t1 { return; }
                let id = |u: Option<usize>| u.map(|x| Value::from(bt.units[x].id)).unwrap_or(Value::Null);
                let typ = c.extra.get("type").cloned().unwrap_or(Value::Null);
                let tags = c.info.as_ref().map(|d| json!(d.borrow().tags)).unwrap_or(Value::Null);
                eprintln!("{}", json!(["dmg", round, t, id(c.source), id(c.credit), id(c.target), c.amount, typ, tags]));
            }), -100000.0, crate::sim::hooks::Owner::Tag("trace".into()), false);
        }
    }
    while ticks < cap {
        ticks += 1;
        if !b.finished {
            b.step(); steps += 1;
            if dig.is_some() {
                dig_out += &format!("{} {} {} {}\n", g.round, steps, b.digest(), team.get());
                if dig_dump == Some(steps) { dig_out += &format!("S {}\n", json!(dig_state(&b))); }
            }
        }
        let over = ticks as f64 * b.dt / scale - start_real;
        let due = if over >= 1.0 { over.floor() * drain } else { 0.0 };
        if due > applied { let d = due - applied; applied = due; loss(d); }
        if let Some(obs) = observer.as_mut() { obs.frame(&b, team.get()); }
        if team.get() <= 0.0 && pool_hp(&b) > 0.0 { b.force_end("forced"); break; }
        if b.finished { break; }
    }
    if let Some(p) = &dig { use std::io::Write; if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) { let _ = f.write_all(dig_out.as_bytes()); } }
    if !b.finished { b.force_end("timeout"); }
    *team_lp = team.get();
    let pp = b.result.as_ref().and_then(|r| r.get("perPlayer")).and_then(|x| x.get("ai_0")).cloned().unwrap_or(Value::Null);
    let pool = (pool_hp(&b), b.shared_boss.as_ref().map(|p| p.max_hp()).unwrap_or(max_hp));
    if let Some(l) = lc { let ph = pool_hp(&b); crate::layercap::live_fight(&mut b, &l, steps, g, if hidden { "hidden" } else { "final" }, &pp, &json!({ "victory": ph <= 0.0, "share": jn(if pool.1 > 0.0 { 1.0 - ph / pool.1 } else { 0.0 }) })); }
    let mut tl = b.leader_tally.clone(); tl.sort_by(|a, c| c.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let tally: Vec<Value> = tl.iter().map(|x| json!([b.units[x.0].name.clone(), jn(x.1.round()), x.2, x.5])).collect();
    FinalOut { victory: pool_hp(&b) <= 0.0, pp, reason: b.reason.clone(), ticks: steps, spec, pool, lt: start_real, scale, elapsed_real: steps as f64 * b.dt / scale, bseed: seed, tally }
}

/// _finishFinal for the solo bot seat (after its field): stats, the boss bounties, onBattleResult, the team LP share;
/// the teacher's patch adds the Final Assault's layer gains to hiddenLayerSum. Returns whether the Hidden Core opens.
pub fn finish_final(g: &mut Game, sim: &SimCtx, hidden: bool, out: &FinalOut, team_lp: f64) -> bool {
    let pp = &out.pp;
    if !hidden { g.hidden_layer_sum += sum_obj(pp.get("layerGains")); }
    finish_final_seat(g, out.victory, pp);
    // _syncTeamLp (solo: the whole team LP)
    let total = crate::jsmath::max(0.0, crate::jsmath::round(team_lp));
    g.lp = total;
    if hidden { return false; }
    let hc = &sim.data.raw["game"]["bossRules"]["hiddenCore"];
    let diff = sim.data.raw["game"]["bossRules"]["difficulty"].as_str().unwrap_or("");
    let ok_diff = hc["difficulties"].as_array().map(|a| a.iter().any(|x| x.as_str() == Some(diff))).unwrap_or(false);
    out.victory && g.setup.hidden_boss_id.is_some() && g.d.hidden_round().is_some() && ok_diff
        && g.hidden_layer_sum > hc["single"].as_f64().unwrap() && team_lp > hc["minTeamLpExclusive"].as_f64().unwrap()
}

/// bossRounds.js _finishFinal for one seat with its field's perPlayer result: applyTempLayers, stats, the boss bounties,
/// commitBattleLayerGains, onBattleResult, recompute
pub fn finish_final_seat(g: &mut Game, victory: bool, pp: &Value) {
    // 0.4.1 bossRounds.js: applyTempLayers(gd, ps, pp) for every seat with a player (none without a result)
    apply_temp_layers(g, pp);
    if pp.is_object() {
        g.stats.dmg_dealt += jsv::to_number(pp.get("damageDealt")).nan0();
        g.stats.kills += jsv::to_number(pp.get("killed")).nan0();
        g.credited_kills += pp.get("creditedKills").and_then(|x| x.as_f64()).filter(|x| *x >= 0.0 && x.fract() == 0.0).unwrap_or_else(|| pp.get("unitStats").and_then(|x| x.as_array()).map(|a| a.iter().map(|u| u.get("kills").and_then(|k| k.as_f64()).filter(|k| k.is_finite()).map(|k| crate::jsmath::max(0.0, k.trunc())).unwrap_or(0.0)).sum()).unwrap_or(0.0));
        // _settleBossBounties(ps, pp, perfect): perfect = the team won and the own field let no counted enemy through
        // (a real server-side result: _bossLeaksAgree holds); a perfect-payout card then pays its coin
        let perfect = victory && pp.get("perfect") == Some(&json!(true))
            && !pp.get("leaked").and_then(|x| x.as_array()).map(|a| a.iter().any(|l| crate::jsv::truthy(Some(l)) && l.get("counted") != Some(&json!(false)))).unwrap_or(false);
        let mut coins = crate::jsmath::max(0.0, jsv::to_number(pp.get("coins")).nan0().trunc());
        if perfect { for b in g.bounties.iter() { if b.card.get("payout").and_then(|x| x.as_str()) == Some("perfect") { coins += jsv::to_number(b.card.get("coin")); } } }
        if coins > 0.0 { g.pending_funds += coins; g.stats.funds_gained += coins; }
        for b in g.bounties.iter_mut() { b.rounds_left -= 1; }
        g.bounties.retain(|b| b.rounds_left > 0);
        // 0.4.1: commitBattleLayerGains (the boss fight's layers now persist), onBattleResult { result: pp, lpLoss: 0,
        // perfect: !!pp.perfect, boss: true }, recompute
        commit_battle_layer_gains(g, pp);
        g.battle_living_chess = pp.get("unitsEnd").and_then(|x| x.as_array()).map(|a| a.iter().filter(|u| u.get("alive") == Some(&json!(true)) && u.get("defId").and_then(|d| d.as_str()).map(|d| g.d.cid(d).is_some()).unwrap_or(false)).count() as i64).unwrap_or(0);
        let mut ev = crate::ev::Ev { lp_loss: 0.0, perfect: pp.get("perfect") == Some(&json!(true)), ..Default::default() };
        g.dispatch(crate::ev::Hook::BattleResult, &mut ev);
        g.recompute();
    }
}

// ---------------------------------------------------------------------------------------------------------------
// teacher2.mjs pick(..., { noEval: true }): the scorer picker of ECON_REAL training (ECON_PICK=<ports>)

/// W.pick: the scorer servers (train/serve_scorer.py), the normal-round gate, every round (ECON_REAL_PICK=all) or boss only
#[derive(Clone, Debug)]
pub struct PickCfg { pub ports: Vec<u16>, pub gate: f64, pub all: bool }
impl PickCfg {
    /// ECON_PICK=<port,port…>, ECON_PICK_GATE (0.5), ECON_REAL_PICK=all
    pub fn from_env() -> Option<PickCfg> {
        let p = std::env::var("ECON_PICK").ok().filter(|s| !s.is_empty())?;
        let ports = p.split(',').map(|x| x.trim().parse::<u16>().unwrap_or_else(|_| panic!("ECON_PICK: bad port {}", x))).collect();
        let gate = std::env::var("ECON_PICK_GATE").ok().map(|s| jsv::str_to_number(&s)).unwrap_or(0.5);
        Some(PickCfg { ports, gate, all: std::env::var("ECON_REAL_PICK").map(|v| v == "all").unwrap_or(false) })
    }
}
/// pick's result: whether the pick differs from the start layout, the pick, the scorer's values of both
pub struct PickOut { pub changed: bool, pub pick: Plan, pub v_start: f64, pub v_pick: f64 }

/// postSync(port, body): one raw HTTP POST to 127.0.0.1:port → (status, body); `tag` names the server in errors
fn post_sync(port: u16, body: &str, tag: &str) -> Result<(u16, String), String> {
    use std::io::{Read, Write};
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).map_err(|e| format!("{} :{}: {}", tag, port, e))?;
    let head = format!("POST / HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", port, body.len());
    s.write_all(head.as_bytes()).and_then(|_| s.write_all(body.as_bytes())).map_err(|e| format!("{} :{}: {}", tag, port, e))?;
    let mut buf = vec![];
    s.read_to_end(&mut buf).map_err(|e| format!("{} :{}: {}", tag, port, e))?;
    let at = buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4).unwrap_or(0);
    let status = std::str::from_utf8(&buf[..at.min(buf.len())]).ok().and_then(|h| h.split_whitespace().nth(1)).and_then(|c| c.parse().ok()).unwrap_or(0);
    Ok((status, String::from_utf8_lossy(&buf[at..]).to_string()))
}

/// scoreSync(port, state, cands, pos): POST {state, cands, pos} → obj (curl in the reference; one request per call)
fn score_sync(port: u16, body: &str) -> Result<Vec<f64>, String> {
    let (_, out) = post_sync(port, body, "scorer")?;
    let r: Value = serde_json::from_str(&out).map_err(|_| format!("scorer: {}", out.chars().take(200).collect::<String>()))?;
    match r.get("obj").and_then(|x| x.as_array()) {
        Some(a) => Ok(a.iter().map(|x| x.as_f64().unwrap_or(f64::NAN)).collect()),
        None => Err(format!("scorer: {}", out.chars().take(200).collect::<String>())),
    }
}

/// sigOf(plan): the layout's signature (sorted `uid@r,c:dir`)
fn sig_of(plan: &Plan) -> String {
    let mut v: Vec<String> = plan.iter().map(|(u, k, d)| format!("{}@{}:{}", u, key_str(*k), d.as_str())).collect();
    v.sort();
    v.join(" ")
}

/// pick(m, ps, rnd, { ...W.pick, noEval: true }): the start layout + 63 random edits (boss rounds: 1–2 edits and 3
/// refinement rounds around the top 6), scored by the server; a normal round keeps the start unless the predicted gain
/// exceeds the gate. Ok(None): nothing to pick (no wave, no board, no operator on it).
pub fn pick_noeval(g: &mut Game, trnd: &mut TeachRng, pc: &PickCfg) -> Result<Option<PickOut>, String> {
    let boss = g.wave.is_none() && g.boss_wave.is_some();
    if (!boss && g.wave.is_none()) || g.board.v.is_empty() { return Ok(None); }
    let map = g.deploy_map_now();
    let chess_on: Vec<(u32, u16)> = g.board.v.iter().filter(|x| x.1.kind == Kind::Chess).map(|x| (x.1.uid, x.1.id)).collect();
    if chess_on.is_empty() { return Ok(None); }
    let mut legal: Vec<(u32, Vec<Key>)> = vec![];
    for (u, c) in &chess_on {
        let cls = g.d.econ().chess_place_class(*c);
        let mut ks = vec![];
        for r in (crate::game::FIELD_R0..=crate::game::FIELD_R1).rev() { for col in crate::game::FIELD_C0..=crate::game::FIELD_C1 { if crate::player::can_place(&map, cls, r, col) { ks.push((r, col)); } } }
        legal.push((*u, ks));
    }
    let legal_of = |u: u32| legal.iter().find(|x| x.0 == u).map(|x| &x.1);
    let edit = |plan: &Plan, rnd: &mut TeachRng| -> Option<Plan> {
        let mut cand = plan.clone();
        let f: Vec<u32> = cand.iter().map(|x| x.0).filter(|u| legal_of(*u).is_some()).collect();
        if f.is_empty() { return None; }
        let u = f[(rnd.next() * f.len() as f64).floor() as usize];
        let mv = rnd.next();
        let ix = |p: &Plan, u: u32| p.iter().position(|x| x.0 == u).unwrap();
        if mv < 0.4 {
            let free: Vec<Key> = legal_of(u).unwrap().iter().copied().filter(|k| !cand.iter().any(|x| x.1 == *k)).collect();
            if free.is_empty() { return None; }
            let k = free[(rnd.next() * free.len() as f64).floor() as usize];
            let i = ix(&cand, u); cand[i].1 = k;
            if rnd.next() < 0.5 { cand[i].2 = DIRS[(rnd.next() * 4.0).floor() as usize]; }
        } else if mv < 0.7 {
            let v = f[(rnd.next() * f.len() as f64).floor() as usize];
            if v == u { return None; }
            let (iu, iv) = (ix(&cand, u), ix(&cand, v));
            let (ku, kv) = (cand[iu].1, cand[iv].1);
            if !legal_of(u).unwrap().contains(&kv) || !legal_of(v).unwrap().contains(&ku) { return None; }
            cand[iu].1 = kv; cand[iv].1 = ku;
        } else {
            let i = ix(&cand, u);
            let d: Vec<Dir> = DIRS.iter().copied().filter(|x| *x != cand[i].2).collect();
            cand[i].2 = d[(rnd.next() * d.len() as f64).floor() as usize];
        }
        Some(cand)
    };
    let (steps, rounds) = if boss { (2, 3) } else { (1, 0) };
    let mutate = |plan: &Plan, rnd: &mut TeachRng| -> Plan {
        let k = if steps == 1 { 1 } else if rnd.next() < 0.4 { 2 } else { 1 };
        let mut c = plan.clone();
        for _ in 0..k { if let Some(x) = edit(&c, rnd) { c = x; } }
        c
    };
    let wave = if boss {
        let hidden = Some(g.round) == g.d.hidden_round() && g.round != g.d.boss_round();
        let bid = if hidden { g.setup.hidden_boss_id.clone() } else { g.boss_id.clone() }.unwrap_or_default();
        boss_wave(g.d, &g.setup, g.round, &bid)
    } else { normal_wave(g.d, &g.setup, g.round) };
    let st = state_of(g, &wave, boss);
    let start = board_plan(g);
    let port = pc.ports[(g.seed as usize) % pc.ports.len()];
    let mut seen: std::collections::HashSet<String> = Default::default();
    let mut scored: Vec<(Plan, f64)> = vec![];
    let mut add = |plans: Vec<Plan>, scored: &mut Vec<(Plan, f64)>| -> Result<(), String> {
        let fresh: Vec<Plan> = plans.into_iter().filter(|p| seen.insert(sig_of(p))).collect();
        if fresh.is_empty() { return Ok(()); }
        let body = json!({ "state": st, "cands": fresh.iter().map(plan_out).collect::<Vec<_>>(), "pos": fresh.iter().map(|p| jn(prep_positional(g, p))).collect::<Vec<_>>() }).to_string();
        let obj = score_sync(port, &body)?;
        for (i, p) in fresh.into_iter().enumerate() { let v = obj.get(i).copied().unwrap_or(f64::NAN); scored.push((p, v)); }
        Ok(())
    };
    let mut first = vec![start.clone()];
    for _ in 0..63 { first.push(mutate(&start, trnd)); }
    add(first, &mut scored)?;
    for _ in 0..rounds {
        let mut top: Vec<&(Plan, f64)> = scored.iter().collect();
        top.sort_by(|a, b| { let d = b.1 - a.1; if d > 0.0 { std::cmp::Ordering::Greater } else if d < 0.0 { std::cmp::Ordering::Less } else { std::cmp::Ordering::Equal } });
        let parents: Vec<Plan> = top.iter().take(6).map(|x| x.0.clone()).collect();
        let mut batch = vec![];
        for p in &parents { for _ in 0..8 { batch.push(mutate(p, trnd)); } }
        add(batch, &mut scored)?;
    }
    let v0 = scored[0].1;
    let mut bi = 0;
    for i in 1..scored.len() { if scored[i].1 > scored[bi].1 { bi = i; } }
    if !boss && scored[bi].1 - v0 <= pc.gate { bi = 0; }
    let changed = sig_of(&scored[bi].0) != sig_of(&start);
    Ok(Some(PickOut { changed, pick: scored[bi].0.clone(), v_start: v0, v_pick: scored[bi].1 }))
}

// ---------------------------------------------------------------------------------------------------------------
// teacher2.mjs genPick / genCheck (stronghold-rl dc0c39a): the placement generator picks the layout (ECON_GEN=<ports>,
// train/gen/serve_gen.py) instead of ECON_PICK's edit picker

/// W.gen: the generator servers, every round (ECON_REAL_PICK=all) or boss only, ECON_GEN_MODE / ECON_GEN_K (unset: the
/// servers' defaults). ECON_GEN_RS=<bundle> (crate::gen): the generator runs in process for mode b and the search's
/// candidates, ECON_GEN optional (its servers then only serve what the port does not: mode a's v5r pick)
#[derive(Clone, Debug)]
pub struct GenCfg { pub ports: Vec<u16>, pub all: bool, pub mode: Option<String>, pub k: Option<f64> }
impl GenCfg {
    pub fn from_env() -> Option<GenCfg> {
        let rs = crate::gen::rs().is_some();
        let ports = match std::env::var("ECON_GEN").ok().filter(|s| !s.is_empty()) {
            Some(p) => p.split(',').map(|x| x.trim().parse::<u16>().unwrap_or_else(|_| panic!("ECON_GEN: bad port {}", x))).collect(),
            None if rs => vec![],
            None => return None,
        };
        Some(GenCfg { ports, all: std::env::var("ECON_REAL_PICK").map(|v| v == "all").unwrap_or(false),
            mode: std::env::var("ECON_GEN_MODE").ok().filter(|s| !s.is_empty()),
            k: std::env::var("ECON_GEN_K").ok().filter(|s| !s.is_empty()).map(|s| jsv::str_to_number(&s)) })
    }
}

/// a JSON value in a JS template string / String(v)
fn js_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => crate::jsmath::num_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::Bool(b) => b.to_string(),
        Value::Null => "null".into(),
        Value::Array(a) => a.iter().map(|x| if x.is_null() { String::new() } else { js_str(x) }).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}

/// one generator request → (status, reply body, the reply parsed): answered in process by ECON_GEN_RS when it serves the
/// request (crate::gen::GenRs::respond), else POSTed to a serve_gen server (ECON_GEN; the match seed picks the port)
/// the in-process generator that answers this prep's request: ECON_GEN_RS_NORMAL at a normal round's prep (as gen_label tells
/// one) when set, else ECON_GEN_RS
fn gen_model(g: &Game) -> Option<&'static crate::gen::GenRs> {
    let normal = g.wave.is_some() && !(g.wave.is_none() && g.boss_wave.is_some());
    if normal { crate::gen::rs_normal().or_else(crate::gen::rs) } else { crate::gen::rs() }
}
fn gen_post(g: &Game, gc: &GenCfg, body: &Value) -> Result<(u16, String, Option<Value>), String> {
    let m = gen_model(g);
    if let Some(m) = m {
        match m.respond(body) {
            Ok(v) => return Ok((200, String::new(), Some(v))),
            Err(e) if gc.ports.is_empty() => return Err(format!("gen: {} (ECON_GEN_RS without ECON_GEN servers)", e)),
            Err(_) => {}
        }
    }
    let port = gc.ports[(g.seed as usize) % gc.ports.len()];
    let (status, out) = post_sync(port, &body.to_string(), "gen")?;
    let r = serde_json::from_str(&out).ok();
    Ok((status, out, r))
}

/// genCheck(ps, plan): None when the plan puts every board piece exactly once on a tile the game lets it stand on
/// (PlayerState._legal: deploy map and placement class, 指令 marks, a summon's owner range at its owner's planned tile and
/// facing), else the reason
pub fn gen_check(g: &mut Game, plan: &[Value]) -> Option<String> {
    let board: Vec<(Key, Piece)> = g.board.v.clone();
    let by_uid = |u: &Value| -> Option<usize> { let x = u.as_f64()?; board.iter().position(|b| b.1.uid as f64 == x) };
    let mut seen: Vec<usize> = vec![];
    let mut occ: Vec<String> = vec![];
    // (board index, the plan's tile string, dir, r, c, the plan's uid as written)
    let mut wh: Vec<(usize, String, Dir, i32, i32, String)> = vec![];
    for e in plan {
        let a = match e.as_array() { Some(a) if a.len() >= 3 => a, _ => return Some("bad entry".into()) };
        let (u, k, d) = (&a[0], &a[1], &a[2]);
        let bi = match by_uid(u) { Some(i) => i, None => return Some(format!("{} not on the board", js_str(u))) };
        if seen.contains(&bi) { return Some(format!("{} twice", js_str(u))); }
        let ks = js_str(k);
        if occ.contains(&ks) { return Some(format!("{} twice", ks)); }
        let dir = match d.as_str().and_then(Dir::parse) { Some(x) => x, None => return Some(format!("bad dir {}", js_str(d))) };
        let parts: Vec<&str> = ks.split(',').collect();
        let (r, c) = (jsv::str_to_number(parts[0]), parts.get(1).map(|x| jsv::str_to_number(x)).unwrap_or(f64::NAN));
        let int = |x: f64| x.is_finite() && x.fract() == 0.0;
        if !int(r) || !int(c) { return Some(format!("bad tile {}", ks)); }
        seen.push(bi); occ.push(ks.clone()); wh.push((bi, ks, dir, r as i32, c as i32, js_str(u)));
    }
    if seen.len() != board.len() { return Some("missing pieces".into()); }
    for (bi, ks, dir, r, c, us) in &wh {
        let (bk, p) = (&board[*bi].0, &board[*bi].1);
        match p.kind {
            Kind::Chess => { if !g.legal(p, *r, *c, None) { return Some(format!("{} ({}) on {}", us, g.d.ch(p.id).id, ks)); } }
            Kind::Token => {
                let owner = p.owner_uid.and_then(|ou| board.iter().position(|b| b.1.uid == ou)).filter(|&oi| board[oi].1.kind == Kind::Chess)
                    .and_then(|oi| wh.iter().find(|w| w.0 == oi)).map(|w| ((w.3, w.4), board[w.0].1.uid, w.2));
                if !g.legal(p, *r, *c, owner) { return Some(format!("summon {} ({}) on {}", us, g.d.token_ids[p.id as usize], ks)); }
            }
            Kind::Item => { if *ks != key_str(*bk) || *dir != p.dir.unwrap_or(Dir::Right) { return Some(format!("{} ({}) moved", us, p.kind.as_str())); } }
        }
    }
    None
}

/// genPick(m, ps, W.gen): the server's layout, checked and applied (a failure keeps / puts back the built-in layout) →
/// Ok(Some(real.picks entry [round, changed, applied, v5r gain, mode, src, fallback])); Ok(None): nothing fielded
pub fn gen_pick(g: &mut Game, gc: &GenCfg) -> Result<Option<Value>, String> {
    let boss = g.wave.is_none() && g.boss_wave.is_some();
    if (!boss && g.wave.is_none()) || g.board.v.is_empty() { return Ok(None); }
    if !g.board.v.iter().any(|x| x.1.kind == Kind::Chess) { return Ok(None); }
    let wave = if boss {
        let hidden = Some(g.round) == g.d.hidden_round() && g.round != g.d.boss_round();
        let bid = if hidden { g.setup.hidden_boss_id.clone() } else { g.boss_id.clone() }.unwrap_or_default();
        boss_wave(g.d, &g.setup, g.round, &bid)
    } else { normal_wave(g.d, &g.setup, g.round) };
    let st = state_of(g, &wave, boss);
    let start = board_plan(g);
    // the request's sampling stream: per match seed and round (the Hidden Core's prep has its own round)
    let seed = (g.seed ^ 0x2545f491).wrapping_mul(2654435761) ^ (g.round as u32).wrapping_add(1).wrapping_mul(0x9e3779b9);
    let mut body = json!({ "state": st, "seed": seed });
    if let Some(m) = &gc.mode { body["mode"] = json!(m); }
    if let Some(k) = gc.k { body["K"] = jn(k); }
    // ECON_GEN_SCORER=<bundle> (2026-12-13, placement plan; stronghold-rl serve_gen.py mode a with --a-leader greedy): at a
    // normal prep the scorer picks among the built-in layout, the generator's greedy and ECON_GEN_SCORER_K (16) of its samples —
    // the best by its objective, the built-in one unless that beats it by more than ECON_GEN_SCORER_GATE (0); leader preps keep
    // the greedy layout
    // ECON_GEN_SCORER_LEADER=1 (2026-12-14): the scorer picks at leader preps too (its leader head, objective_b; the argmax, no gate)
    let scorer = if boss && !scorer_leader() { None } else { crate::gen::scorer() };
    if scorer.is_some() { body["mode"] = json!("a"); body["K"] = jn(scorer_k()); body["plans"] = json!(true); }
    // the summon phase (2026-12-18): a generator that has it gets the seat's summons with the state and answers with a layout that
    // fields them (not with the scorer's candidate pick: the scorer has no summon input)
    if scorer.is_none() && gen_model(g).map(|m| m.has_summon()).unwrap_or(false) { body["state"]["summons"] = summon_info(g); }
    let (status, out, r) = gen_post(g, gc, &body)?;
    let mut plan = match r.as_ref().filter(|_| status == 200).and_then(|r| r.get("plan")).and_then(|p| p.as_array()) {
        Some(p) => p.clone(),
        None => return Err(format!("gen: {}", out.chars().take(200).collect::<String>())),
    };
    let r = r.unwrap();
    let mut picked: Option<(f64, String)> = None;
    if let (Some(sc), Some(cands)) = (scorer, r.get("plans").and_then(|p| p.as_array())) {
        let gm = crate::gen::rs_normal().or_else(crate::gen::rs).ok_or_else(|| "ECON_GEN_SCORER needs ECON_GEN_RS".to_string())?;
        let plans: Vec<Vec<Value>> = cands.iter().map(|p| p.as_array().cloned().unwrap_or_default()).collect();
        let h = sc.heads(gm, &body["state"], &plans)?;
        let v: Vec<f32> = if boss { h.iter().map(|x| sc.objective_b(&x.1)).collect() }
            else { h.iter().zip(&plans).map(|(x, p)| sc.objective(&x.0, plan_of_json(&Value::Array(p.clone())).map(|pl| prep_positional(g, &pl)).unwrap_or(0.0))).collect() };
        let mut k = 0;
        for i in 1..v.len() { if v[i] > v[k] { k = i; } }
        if !boss && (v[k] - v[0]) as f64 <= scorer_gate() { k = 0; }
        if !plans.is_empty() { plan = plans[k].clone(); picked = Some(((v[k] - v[0]) as f64, format!("scorer:{}/{}", k, plans.len()))); }
    }
    let sig = |p: &[Value]| -> String {
        let mut v: Vec<String> = p.iter().map(|e| { let a = e.as_array().cloned().unwrap_or_default(); let f = |i: usize| a.get(i).map(js_str).unwrap_or_else(|| "undefined".into()); format!("{}@{}:{}", f(0), f(1), f(2)) }).collect();
        v.sort(); v.join(" ")
    };
    let changed = sig(&plan) != sig_of(&start);
    let truthy = |v: Option<&Value>| v.filter(|x| jsv::truthy(Some(x))).cloned();
    let mut ok = false;
    let mut fb: Value = truthy(r.get("fallback")).unwrap_or(Value::Null);
    // a layout that fields / returns summons is played on a copy with the game's own moves (realize_plan: its legality check and
    // its application at once); the copy replaces the game only when every row stands
    let sm_plan = if changed { plan_of_json(&Value::Array(plan.clone())).filter(|pl| summon_change(g, pl)) } else { None };
    if let Some(pl) = sm_plan {
        let mut c = g.clone();
        match realize_plan(&mut c, &pl) { Ok(_) => { *g = c; ok = true; } Err(bad) => fb = json!(format!("illegal: {}", bad)) }
    } else if changed {
        match gen_check(g, &plan) {
            Some(bad) => fb = json!(format!("illegal: {}", bad)),
            None => {
                ok = apply_plan(g, &Value::Array(plan.clone()), 8);
                if !ok { fb = json!(if apply_plan(g, &plan_out(&start), 8) { "apply" } else { "apply, restore failed" }); }
            }
        }
    }
    let gain = match (&picked, r.get("gain")) { (Some((gv, _)), _) => jn(crate::jsmath::fixed_num(*gv, 3)), (None, None | Some(Value::Null)) => Value::Null, (None, Some(x)) => jn(crate::jsmath::fixed_num(jsv::to_number(Some(x)), 3)) };
    let mode = truthy(r.get("mode")).or_else(|| gc.mode.as_ref().map(|m| json!(m))).unwrap_or(Value::Null);
    let src = match &picked { Some((_, s)) => json!(s), None => truthy(r.get("src")).unwrap_or(Value::Null) };
    let mut rec = json!([g.round, if changed { 1 } else { 0 }, if ok { 1 } else { 0 }, gain, mode, src, fb]);
    // SH_PLANS=1 (the remake replay, stronghold-rl demo/rl_strategy.mjs RL_REPLAY): the generator's plan as it came, 8th element
    if std::env::var("SH_PLANS").map(|v| v == "1").unwrap_or(false) { if let Some(a) = rec.as_array_mut() { a.push(Value::Array(plan)); a.push(json!(g.board.v.iter().filter(|x| x.1.kind == Kind::Token).count())); } }   // + the summons on the board after it
    Ok(Some(rec))
}

fn scorer_leader() -> bool { static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *C.get_or_init(|| std::env::var("ECON_GEN_SCORER_LEADER").map(|v| v == "1").unwrap_or(false)) }
fn scorer_k() -> f64 { static C: std::sync::OnceLock<f64> = std::sync::OnceLock::new(); *C.get_or_init(|| std::env::var("ECON_GEN_SCORER_K").ok().and_then(|x| x.parse().ok()).unwrap_or(16.0)) }
fn scorer_gate() -> f64 { static C: std::sync::OnceLock<f64> = std::sync::OnceLock::new(); *C.get_or_init(|| std::env::var("ECON_GEN_SCORER_GATE").ok().and_then(|x| x.parse().ok()).unwrap_or(0.0)) }
/// ECON_GEN_SEARCH=K:M: (K samples, M seeds) or None
pub fn gen_search_cfg() -> Option<(usize, usize)> {
    static C: std::sync::OnceLock<Option<(usize, usize)>> = std::sync::OnceLock::new();
    *C.get_or_init(|| { let v = std::env::var("ECON_GEN_SEARCH").ok()?; let (a, b) = v.split_once(':')?; Some((a.trim().parse().ok()?, b.trim().parse().ok()?)) })
}
fn plan_of_json(v: &Value) -> Option<Plan> {
    let mut out = vec![];
    for e in v.as_array()? {
        let a = e.as_array()?;
        let u = a.first()?.as_f64()? as u32;
        let ks = js_str(a.get(1)?); let (r, c) = ks.split_once(',')?;
        let d = a.get(2)?.as_str().and_then(Dir::parse)?;
        out.push((u, (r.trim().parse().ok()?, c.trim().parse().ok()?), d));
    }
    Some(out)
}
/// gen_pick, or at a leader prep with ECON_GEN_SEARCH the best of the generator's candidates by real battles. For evals and real
/// play only, never training rollouts (no search in training); a board with a 自选 piece keeps gen_pick (eval_boss
/// has no 自选 path). The JS twin is stronghold-rl exp/teacher2.mjs genSearch (the demo's RL_GEN_SEARCH).
/// ECON_GEN_MEASURE=K:Sp:Sm (2026-12-13, placement plan step 1 — how much placement leaves): measure
/// only, the game goes on unchanged. At every leader prep (the Final Assault and each Hidden Core branch) and at a share
/// ECON_GEN_MEASURE_PN (default 0.3) of normal preps, after the layout: the board as it stands (the generator's greedy) and K of
/// the generator's samples are fought on Sp pick seeds (the teacher's objective); the board and the best candidate are then
/// fought again on Sm other seeds. One JSON line per prep to ECON_GEN_MEASURE_FILE: seed, round, kind, hidden core, candidates,
/// the two pick values, the two measured result rows (normal [LP lost, leaks, battle layers, kills, temp layers]; leader
/// [progress, kill, seconds, layers, temp layers]) and values. Its seeds and the generator's sampling RNG are its own.
fn gen_measure_cfg() -> Option<(usize, usize, usize)> {
    static C: std::sync::OnceLock<Option<(usize, usize, usize)>> = std::sync::OnceLock::new();
    *C.get_or_init(|| { let v = std::env::var("ECON_GEN_MEASURE").ok()?; let p: Vec<usize> = v.split(':').filter_map(|x| x.trim().parse().ok()).collect(); if p.len() == 3 { Some((p[0], p[1], p[2])) } else { None } })
}
pub fn gen_measure_on() -> bool { gen_measure_cfg().is_some() }
pub fn gen_measure(g: &mut Game, gc: &GenCfg) {
    let (k, sp, sm) = match gen_measure_cfg() { Some(x) => x, None => return };
    if g.board.v.is_empty() || !g.board.v.iter().any(|x| x.1.kind == Kind::Chess) { return; }
    let boss = g.wave.is_none() && g.boss_wave.is_some();
    if !boss && g.wave.is_none() { return; }
    let h = (g.seed.wrapping_mul(2654435761) ^ (g.round as u32).wrapping_mul(0x9e3779b9)) as f64 / u32::MAX as f64;
    let pn: f64 = std::env::var("ECON_GEN_MEASURE_PN").ok().and_then(|x| x.parse().ok()).unwrap_or(0.3);
    if !boss && h >= pn { return; }
    if g.board.v.iter().any(|x| x.1.kind == Kind::Chess && g.d.ch(x.1.id).is_diy) { return; }
    let hidden = boss && Some(g.round) == g.d.hidden_round() && g.round != g.d.boss_round();
    let bid = if hidden { g.setup.hidden_boss_id.clone() } else { g.boss_id.clone() }.unwrap_or_default();
    let wave = if boss { boss_wave(g.d, &g.setup, g.round, &bid) } else { normal_wave(g.d, &g.setup, g.round) };
    let st = state_of(g, &wave, boss);
    let cur = board_plan(g);
    let seed = (g.seed ^ 0x6d65_6173).wrapping_mul(2654435761) ^ (g.round as u32).wrapping_add(1).wrapping_mul(0x9e3779b9);
    let body = json!({ "state": st, "seed": seed, "mode": "a", "K": k, "plans": true });
    let mut cands: Vec<Plan> = vec![cur.clone()];
    if let Ok((200, _, Some(r))) = gen_post(g, gc, &body) {
        for pv in r.get("plans").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
            if let Some(pa) = pv.as_array() { if gen_check(g, pa).is_some() { continue; } }
            if let Some(pl) = plan_of_json(&pv) { if !cands.iter().any(|c| sig_of(c) == sig_of(&pl)) { cands.push(pl); } }
        }
    }
    let mk = |base: u32, n: usize| -> Vec<u32> { (0..n as u32).map(|i| (g.seed.wrapping_mul(7919)) ^ ((g.round as u32).wrapping_mul(31337)) ^ (i.wrapping_add(base).wrapping_mul(104729)) ^ 0x4d45_4153).collect() };
    let (seeds_p, seeds_m) = (mk(1, sp), mk(1001, sm));
    let sim = crate::env::sim_ctx();
    let br = sim.data.raw["game"]["bossRules"].clone();
    let lt = br["levelTime"].get(g.round.to_string()).and_then(|x| x.as_f64()).filter(|x| *x != 0.0 && !x.is_nan()).unwrap_or(br["overtimeAfterReal"].as_f64().unwrap_or(120.0));
    let ts = boss_time_scale(&br, g.d.is_solo());
    let mut t = Teacher::new(TeachCfg { pn: 0.0, bn: 0, bb: 0, s: sp.max(sm), lam: 0.5, boss_low_lp: 0.0 }, false);
    let leader_v = |e: &Eval| e.res.iter().map(|x| x[0] + if x[1] != 0.0 { 0.5 * (1.0 - (x[2] / ts) / lt).max(0.0) } else { 0.0 }).sum::<f64>() / e.res.len().max(1) as f64;
    let mut ev = |g: &mut Game, pl: &Plan, seeds: &[u32]| -> Option<(f64, Vec<[f64; 5]>)> {
        if boss { let e = t.eval_boss(g, &sim, &wave, pl, seeds, hidden)?; Some((leader_v(&e), e.res)) } else { let e = t.eval_normal(g, &sim, &wave, pl, seeds); Some((e.v, e.res)) }
    };
    let (mut best, mut bv, mut v0) = (0usize, f64::NEG_INFINITY, f64::NAN);
    for (i, pl) in cands.iter().enumerate() {
        let v = match ev(g, pl, &seeds_p) { Some(x) => x.0, None => continue };
        if i == 0 { v0 = v; }
        if v > bv { bv = v; best = i; }
    }
    let mc = ev(g, &cands[0], &seeds_m);
    let mb = if best == 0 { mc.clone() } else { ev(g, &cands[best], &seeds_m) };
    let row = |x: &Option<(f64, Vec<[f64; 5]>)>| match x { Some((v, res)) => json!({ "v": jn(crate::jsmath::fixed_num(*v, 4)), "res": res.iter().map(|r| r.iter().map(|y| jn(crate::jsmath::fixed_num(*y, 3))).collect::<Vec<_>>()).collect::<Vec<_>>() }), None => Value::Null };
    let line = json!({ "seed": g.seed, "r": g.round, "kind": if !boss { "normal" } else if hidden { "hc" } else { "fa" }, "boss": bid, "lp": jn(g.lp),
        "n": cands.len(), "best": best, "pickCur": jn(crate::jsmath::fixed_num(v0, 4)), "pickBest": jn(crate::jsmath::fixed_num(bv, 4)), "cur": row(&mc), "bestM": row(&mb) }).to_string() + "\n";
    if let Ok(path) = std::env::var("ECON_GEN_MEASURE_FILE") {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) { let _ = f.write_all(line.as_bytes()); }
    }
}
/// ECON_GEN_LABEL=K:S (+ ECON_GEN_LABEL_FILE, ECON_GEN_LABEL_PN default 0.5; 2026-12-13, plan step 2, expert iteration):
/// label only, the game goes on unchanged. At a sampled normal prep, the board (the generator's greedy) and K of the
/// generator's samples are each fought on S seeds of their own; one JSON line per prep in the teacher's pdata format
/// (train/gen/build_data.py): the state (state_of) + start (the board) + best (by ECON_GEN_SEARCH_LPW, see gen_search_normal)
/// + cands [{plan, res per seed [LP lost, leaks, battle layers, kills, temp layers], pos, src}] + match {seed}.
fn gen_label_cfg() -> Option<(usize, usize)> {
    static C: std::sync::OnceLock<Option<(usize, usize)>> = std::sync::OnceLock::new();
    *C.get_or_init(|| { let v = std::env::var("ECON_GEN_LABEL").ok()?; let (a, b) = v.split_once(':')?; Some((a.trim().parse().ok()?, b.trim().parse().ok()?)) })
}
pub fn gen_label_on() -> bool { gen_label_cfg().is_some() }
/// ECON_GEN_LABEL_LEADER=1 (2026-12-14): every leader prep is labelled too — the Final
/// Assault and each Hidden Core prep (each SH_HC_BRANCH branch) — with eval_boss on the same K samples and S seeds: res per seed
/// [pool share, kill, seconds (sim), battle layers, temp layers], v = share + 0.5 × kill × max(0, 1 − (sec / timeScale) /
/// levelTime) (rl_gen's linear leader objective), "best" by v; the record has "boss": true (state_of), "kind" fa / hc, "lt",
/// "ts". A board with a 自选 piece is skipped (eval_boss has no 自选 path). ECON_GEN_LABEL_PN=0 then labels leader preps only.
fn gen_label_leader() -> bool { static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *C.get_or_init(|| std::env::var("ECON_GEN_LABEL_LEADER").map(|v| v == "1").unwrap_or(false)) }
fn gen_label_boss(g: &mut Game, gc: &GenCfg, k: usize, sn: usize) {
    if g.board.v.is_empty() || !g.board.v.iter().any(|x| x.1.kind == Kind::Chess) { return; }
    if g.board.v.iter().any(|x| x.1.kind == Kind::Chess && g.d.ch(x.1.id).is_diy) { return; }
    let hidden = Some(g.round) == g.d.hidden_round() && g.round != g.d.boss_round();
    let bid = if hidden { g.setup.hidden_boss_id.clone() } else { g.boss_id.clone() }.unwrap_or_default();
    let wave = boss_wave(g.d, &g.setup, g.round, &bid);
    let mut st = state_of(g, &wave, true);
    let cur = board_plan(g);
    let seed = (g.seed ^ 0x6c62_6f73).wrapping_mul(2654435761) ^ (g.round as u32).wrapping_add(1).wrapping_mul(0x9e3779b9) ^ crate::rng::derive_seed(0, &bid);
    let body = json!({ "state": st, "seed": seed, "mode": "a", "K": k, "plans": true });
    let mut cands: Vec<(Plan, &str)> = vec![(cur.clone(), "start")];
    if let Ok((200, _, Some(r))) = gen_post(g, gc, &body) {
        for pv in r.get("plans").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
            if let Some(pa) = pv.as_array() { if gen_check(g, pa).is_some() { continue; } }
            if let Some(pl) = plan_of_json(&pv) { if !cands.iter().any(|c| sig_of(&c.0) == sig_of(&pl)) { cands.push((pl, "gen")); } }
        }
    }
    let sim = crate::env::sim_ctx();
    let br = sim.data.raw["game"]["bossRules"].clone();
    let lt = br["levelTime"].get(g.round.to_string()).and_then(|x| x.as_f64()).filter(|x| *x != 0.0 && !x.is_nan()).unwrap_or(br["overtimeAfterReal"].as_f64().unwrap_or(120.0));
    let ts = boss_time_scale(&br, g.d.is_solo());
    let seeds: Vec<u32> = (0..sn as u32).map(|i| (g.seed.wrapping_mul(7919)) ^ ((g.round as u32).wrapping_mul(31337)) ^ (i.wrapping_add(1).wrapping_mul(104729)) ^ 0x4c42_4f53 ^ crate::rng::derive_seed(1, &bid)).collect();
    let mut t = Teacher::new(TeachCfg { pn: 0.0, bn: 0, bb: 0, s: sn, lam: 0.5, boss_low_lp: 0.0 }, false);
    let (mut best, mut bv) = (0usize, f64::NEG_INFINITY);
    let mut out = vec![];
    for (i, (pl, src)) in cands.iter().enumerate() {
        let e = match t.eval_boss(g, &sim, &wave, pl, &seeds, hidden) { Some(e) => e, None => continue };
        let v = e.res.iter().map(|x| x[0] + if x[1] != 0.0 { 0.5 * (1.0 - (x[2] / ts) / lt).max(0.0) } else { 0.0 }).sum::<f64>() / e.res.len().max(1) as f64;
        if v > bv { bv = v; best = out.len(); }
        let _ = i;
        out.push((pl.clone(), json!({ "plan": plan_out(pl), "res": e.res.iter().map(|r| r.iter().map(|y| jn(*y)).collect::<Vec<_>>()).collect::<Vec<_>>(), "pos": jn(e.pos), "v": jn(crate::jsmath::fixed_num(v, 4)), "src": src })));
    }
    if out.is_empty() { return; }
    if let Some(o) = st.as_object_mut() {
        o.insert("start".into(), plan_out(&cur)); o.insert("best".into(), plan_out(&out[best].0));
        o.insert("cands".into(), Value::Array(out.into_iter().map(|x| x.1).collect()));
        o.insert("seeds".into(), json!(seeds)); o.insert("kind".into(), json!(if hidden { "hc" } else { "fa" })); o.insert("lt".into(), jn(lt)); o.insert("ts".into(), jn(ts));
        o.insert("match".into(), json!({ "seed": g.seed, "hardBan": Value::Null }));
    }
    if let Ok(path) = std::env::var("ECON_GEN_LABEL_FILE") {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) { let _ = f.write_all((st.to_string() + "\n").as_bytes()); }
    }
}
pub fn gen_label(g: &mut Game, gc: &GenCfg) {
    let (k, sn) = match gen_label_cfg() { Some(x) => x, None => return };
    if g.wave.is_none() && g.boss_wave.is_some() { if gen_label_leader() { gen_label_boss(g, gc, k, sn); } return; }
    let normal = g.wave.is_some() && !(g.wave.is_none() && g.boss_wave.is_some());
    if !normal || g.board.v.is_empty() || !g.board.v.iter().any(|x| x.1.kind == Kind::Chess) { return; }
    if g.board.v.iter().any(|x| x.1.kind == Kind::Chess && g.d.ch(x.1.id).is_diy) { return; }
    let h = (g.seed.wrapping_mul(2246822519) ^ (g.round as u32).wrapping_mul(0x85eb_ca6b)) as f64 / u32::MAX as f64;
    let pn: f64 = std::env::var("ECON_GEN_LABEL_PN").ok().and_then(|x| x.parse().ok()).unwrap_or(0.5);
    if h >= pn { return; }
    let wave = normal_wave(g.d, &g.setup, g.round);
    let mut st = state_of(g, &wave, false);
    let cur = board_plan(g);
    let seed = (g.seed ^ 0x6c61_6265).wrapping_mul(2654435761) ^ (g.round as u32).wrapping_add(1).wrapping_mul(0x9e3779b9);
    let body = json!({ "state": st, "seed": seed, "mode": "a", "K": k, "plans": true });
    let mut cands: Vec<(Plan, &str)> = vec![(cur.clone(), "start")];
    if let Ok((200, _, Some(r))) = gen_post(g, gc, &body) {
        for pv in r.get("plans").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
            if let Some(pa) = pv.as_array() { if gen_check(g, pa).is_some() { continue; } }
            if let Some(pl) = plan_of_json(&pv) { if !cands.iter().any(|c| sig_of(&c.0) == sig_of(&pl)) { cands.push((pl, "gen")); } }
        }
    }
    let sim = crate::env::sim_ctx();
    let seeds: Vec<u32> = (0..sn as u32).map(|i| (g.seed.wrapping_mul(7919)) ^ ((g.round as u32).wrapping_mul(31337)) ^ (i.wrapping_add(1).wrapping_mul(104729)) ^ 0x4c41_4245).collect();
    let mut t = Teacher::new(TeachCfg { pn: 0.0, bn: 0, bb: 0, s: sn, lam: 0.5, boss_low_lp: 0.0 }, false);
    let w = gen_search_lpw();
    let (mut best, mut bv) = (0usize, f64::NEG_INFINITY);
    let mut out = vec![];
    let mut no_lp = true;
    for (i, (pl, src)) in cands.iter().enumerate() {
        let e = t.eval_normal(g, &sim, &wave, pl, &seeds);
        if e.res.iter().any(|x| x[0] > 0.0) { no_lp = false; }
        let v = e.res.iter().map(|x| -w * x[0] + 0.5 * (x[2] + x[4] + e.pos) + 0.001 * x[3]).sum::<f64>() / e.res.len().max(1) as f64;
        if v > bv { bv = v; best = i; }
        out.push(json!({ "plan": plan_out(pl), "res": e.res.iter().map(|r| r.iter().map(|y| jn(*y)).collect::<Vec<_>>()).collect::<Vec<_>>(), "pos": jn(e.pos), "v": jn(crate::jsmath::fixed_num(v, 4)), "src": src }));
    }
    // ECON_GEN_LABEL_HARD: no candidate lost LP on any seed (the enemies too weak to tell the layouts apart) → the same candidates
    // on the same seeds with the harder table; per candidate "hres" (the per-seed rows), the record gets "hard": 1. "best" stays
    // the normal fight's.
    let hard = no_lp && hard_buffs().is_some();
    if hard {
        let _hg = HardGuard::new();
        let hwave = normal_wave(g.d, &g.setup, g.round);
        for (i, (pl, _)) in cands.iter().enumerate() {
            let e = t.eval_normal(g, &sim, &hwave, pl, &seeds);
            out[i]["hres"] = json!(e.res.iter().map(|r| r.iter().map(|y| jn(*y)).collect::<Vec<_>>()).collect::<Vec<_>>());
        }
    }
    if let Some(o) = st.as_object_mut() {
        o.insert("start".into(), plan_out(&cur)); o.insert("best".into(), plan_out(&cands[best].0)); o.insert("cands".into(), Value::Array(out));
        o.insert("seeds".into(), json!(seeds)); o.insert("lpw".into(), jn(w)); o.insert("match".into(), json!({ "seed": g.seed, "hardBan": Value::Null }));
        if hard { o.insert("hard".into(), json!(1)); }
    }
    if let Ok(path) = std::env::var("ECON_GEN_LABEL_FILE") {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) { let _ = f.write_all((st.to_string() + "\n").as_bytes()); }
    }
}
/// ECON_GEN_SEARCH_NORMAL=K:M (2026-12-13, plan step 2: the normal-round placement gap is the largest, LP lost per round about
/// halves with the best of 16 samples): at a normal prep, the generator's greedy (applied as gen_pick does) and K of its samples
/// are fought on M seeds of their own; the best by −ECON_GEN_SEARCH_LPW × LP lost + 0.5 × (battle + temp layers + positional) +
/// 0.001 × kills (the teacher's objective at LPW 1) is applied. Records [round, changed, applied, gain, "nsearch", "best/n", null].
fn gen_search_normal_cfg() -> Option<(usize, usize)> {
    static C: std::sync::OnceLock<Option<(usize, usize)>> = std::sync::OnceLock::new();
    *C.get_or_init(|| { let v = std::env::var("ECON_GEN_SEARCH_NORMAL").ok()?; let (a, b) = v.split_once(':')?; Some((a.trim().parse().ok()?, b.trim().parse().ok()?)) })
}
fn gen_search_lpw() -> f64 { static C: std::sync::OnceLock<f64> = std::sync::OnceLock::new(); *C.get_or_init(|| std::env::var("ECON_GEN_SEARCH_LPW").ok().and_then(|x| x.parse().ok()).unwrap_or(1.0)) }
fn gen_search_normal(g: &mut Game, gc: &GenCfg, k: usize, m: usize) -> Result<Option<Value>, String> {
    let _ = gen_pick(g, gc)?;
    let wave = normal_wave(g.d, &g.setup, g.round);
    let st = state_of(g, &wave, false);
    let cur = board_plan(g);
    let seed = (g.seed ^ 0x6e73_7263).wrapping_mul(2654435761) ^ (g.round as u32).wrapping_add(1).wrapping_mul(0x9e3779b9);
    let body = json!({ "state": st, "seed": seed, "mode": "a", "K": k, "plans": true });
    let mut cands: Vec<Plan> = vec![cur.clone()];
    if let Ok((200, _, Some(r))) = gen_post(g, gc, &body) {
        for pv in r.get("plans").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
            if let Some(pa) = pv.as_array() { if gen_check(g, pa).is_some() { continue; } }
            if let Some(pl) = plan_of_json(&pv) { if !cands.iter().any(|c| sig_of(c) == sig_of(&pl)) { cands.push(pl); } }
        }
    }
    let sim = crate::env::sim_ctx();
    let seeds: Vec<u32> = (0..m as u32).map(|i| (g.seed.wrapping_mul(7919)) ^ ((g.round as u32).wrapping_mul(31337)) ^ (i.wrapping_add(1).wrapping_mul(104729)) ^ 0x4e53_5243).collect();
    let mut t = Teacher::new(TeachCfg { pn: 0.0, bn: 0, bb: 0, s: m, lam: 0.5, boss_low_lp: 0.0 }, false);
    let w = gen_search_lpw();
    let (mut best, mut bv, mut v0) = (0usize, f64::NEG_INFINITY, f64::NAN);
    for (i, pl) in cands.iter().enumerate() {
        let e = t.eval_normal(g, &sim, &wave, pl, &seeds);
        let v = e.res.iter().map(|x| -w * x[0] + 0.5 * (x[2] + x[4] + e.pos) + 0.001 * x[3]).sum::<f64>() / e.res.len().max(1) as f64;
        if i == 0 { v0 = v; }
        if v > bv { bv = v; best = i; }
    }
    let changed = sig_of(&cands[best]) != sig_of(&cur);
    let mut ok = false;
    if changed { ok = apply_plan(g, &plan_out(&cands[best]), 8); if !ok { apply_plan(g, &plan_out(&cur), 8); } }
    Ok(Some(json!([g.round, if changed { 1 } else { 0 }, if ok { 1 } else { 0 }, jn(crate::jsmath::fixed_num(bv - v0, 3)), "nsearch", json!(format!("{}/{}", best, cands.len())), Value::Null])))
}
pub fn gen_pick_or_search(g: &mut Game, gc: &GenCfg) -> Result<Option<Value>, String> {
    if let Some((k, m)) = gen_search_normal_cfg() {
        let normal = g.wave.is_some() && !(g.wave.is_none() && g.boss_wave.is_some());
        if normal && !g.board.v.is_empty() && g.board.v.iter().any(|x| x.1.kind == Kind::Chess) && !g.board.v.iter().any(|x| x.1.kind == Kind::Chess && g.d.ch(x.1.id).is_diy) {
            return gen_search_normal(g, gc, k, m);
        }
    }
    let (k, m) = match gen_search_cfg() { Some(x) => x, None => return gen_pick(g, gc) };
    let boss = g.wave.is_none() && g.boss_wave.is_some();
    if !boss || g.board.v.is_empty() || !g.board.v.iter().any(|x| x.1.kind == Kind::Chess) { return gen_pick(g, gc); }
    // ECON_GEN_SEARCH_DIY=1: search boards with a 自选 piece too (the game thread's 自选 data view is live, as in fachain's captures)
    let diy_ok = std::env::var("ECON_GEN_SEARCH_DIY").map(|v| v == "1").unwrap_or(false);
    if !diy_ok && g.board.v.iter().any(|x| x.1.kind == Kind::Chess && g.d.ch(x.1.id).is_diy) { return gen_pick(g, gc); }
    let hidden = Some(g.round) == g.d.hidden_round() && g.round != g.d.boss_round();
    let bid = if hidden { g.setup.hidden_boss_id.clone() } else { g.boss_id.clone() }.unwrap_or_default();
    let wave = boss_wave(g.d, &g.setup, g.round, &bid);
    let st = state_of(g, &wave, true);
    let start = board_plan(g);
    let seed = (g.seed ^ 0x2545f491).wrapping_mul(2654435761) ^ (g.round as u32).wrapping_add(1).wrapping_mul(0x9e3779b9);
    let body = json!({ "state": st, "seed": seed, "mode": "a", "K": k, "plans": true });
    let (status, out, r) = gen_post(g, gc, &body)?;
    let r: Value = r.ok_or_else(|| format!("gen: {}", out.chars().take(200).collect::<String>()))?;
    if status != 200 { return Err(format!("gen: {}", out.chars().take(200).collect::<String>())); }
    let mut cands: Vec<Plan> = vec![start.clone()];
    for pv in r.get("plans").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
        if let Some(pa) = pv.as_array() { if gen_check(g, pa).is_some() { continue; } }
        if let Some(pl) = plan_of_json(&pv) { if !cands.iter().any(|c| sig_of(c) == sig_of(&pl)) { cands.push(pl); } }
    }
    let sim = crate::env::sim_ctx();
    let br = sim.data.raw["game"]["bossRules"].clone();
    let lt = br["levelTime"].get(g.round.to_string()).and_then(|x| x.as_f64()).filter(|x| *x != 0.0 && !x.is_nan()).unwrap_or(br["overtimeAfterReal"].as_f64().unwrap_or(120.0));
    let ts = boss_time_scale(&br, g.d.is_solo());
    let seeds: Vec<u32> = (0..m as u32).map(|i| (g.seed.wrapping_mul(7919)) ^ ((g.round as u32).wrapping_mul(31337)) ^ (i.wrapping_add(1).wrapping_mul(104729)) ^ 0x5eed_1e5).collect();
    let mut t = Teacher::new(TeachCfg { pn: 0.0, bn: 0, bb: 0, s: m, lam: 0.5, boss_low_lp: 0.0 }, false);
    let (mut best, mut bv, mut v0) = (0usize, f64::NEG_INFINITY, f64::NAN);
    for (i, pl) in cands.iter().enumerate() {
        let e = match t.eval_boss(g, &sim, &wave, pl, &seeds, hidden) { Some(e) => e, None => continue };
        let v = e.res.iter().map(|x| x[0] + if x[1] != 0.0 { 0.5 * (1.0 - (x[2] / ts) / lt).max(0.0) } else { 0.0 }).sum::<f64>() / e.res.len().max(1) as f64;
        if i == 0 { v0 = v; }
        if v > bv { bv = v; best = i; }
    }
    let changed = sig_of(&cands[best]) != sig_of(&start);
    let mut ok = false;
    if changed { ok = apply_plan(g, &plan_out(&cands[best]), 8); if !ok { apply_plan(g, &plan_out(&start), 8); } }
    Ok(Some(json!([g.round, if changed { 1 } else { 0 }, if ok { 1 } else { 0 }, jn(crate::jsmath::fixed_num(bv - v0, 3)), "search", json!(format!("{}/{}", best, cands.len())), Value::Null])))
}

/// SH_PROBE=<w>[:<m>] (training shaping): (w, m) — w > 0 in reward units, m rehearsal seeds (default 1, ≤ 8);
/// None: unset or malformed
pub fn probe_cfg() -> Option<(f64, usize)> {
    static P: std::sync::OnceLock<Option<(f64, usize)>> = std::sync::OnceLock::new();
    *P.get_or_init(|| {
        let v = std::env::var("SH_PROBE").ok()?;
        let mut it = v.split(':');
        let w: f64 = it.next()?.trim().parse().ok().filter(|w: &f64| *w > 0.0 && w.is_finite())?;
        let m: usize = match it.next() { Some(s) => s.trim().parse().ok().filter(|m| (1..=8).contains(m))?, None => 1 };
        if it.next().is_some() { return None; }
        Some((w, m))
    })
}

/// The board's hidden-core strength at the end of a prep (SH_PROBE): the layout as it will fight this round, rehearsed against
/// the hidden-core boss with the hidden round's clock, enemy scale and bounties (g.round is set to the hidden round for the
/// rehearsal and put back), at the seat's current LP. Per seed: the share of the boss pool removed + 0.5 × the remaining level
/// time when it died — real_reward's Hidden Core part (hc + TB_HC · hcRem) over its weight. The mean over m seeds derived
/// from the match seed and the round (the game's own RNG streams are not drawn). None without a hidden round or boss.
pub fn probe_hidden(g: &mut Game, m: usize) -> Option<f64> {
    let hr = g.d.hidden_round()?;
    if !g.board.v.iter().any(|x| x.1.kind == Kind::Chess) { return Some(0.0); }
    let bid = g.setup.hidden_boss_id.clone()?;
    let wave = boss_wave(g.d, &g.setup, hr, &bid);
    let plan = board_plan(g);
    let sim = crate::env::sim_ctx();
    let br = sim.data.raw["game"]["bossRules"].clone();
    let lt = br["levelTime"].get(hr.to_string()).and_then(|x| x.as_f64()).filter(|x| *x != 0.0 && !x.is_nan()).unwrap_or(br["overtimeAfterReal"].as_f64().unwrap_or(120.0));
    let ts = boss_time_scale(&br, g.d.is_solo());
    let seeds: Vec<u32> = (0..m as u32).map(|i| (g.seed.wrapping_mul(2246822519)) ^ ((g.round as u32).wrapping_mul(40503)) ^ (i.wrapping_add(1).wrapping_mul(97571)) ^ 0x9b0be5).collect();
    let mut t = Teacher::new(TeachCfg { pn: 0.0, bn: 0, bb: 0, s: m, lam: 0.5, boss_low_lp: 0.0 }, false);
    let r0 = g.round;
    g.round = hr;
    let e = t.eval_boss(g, &sim, &wave, &plan, &seeds, true);
    g.round = r0;
    let e = e?;
    Some(e.res.iter().map(|x| x[0] + if x[1] != 0.0 { 0.5 * (1.0 - (x[2] / ts) / lt).max(0.0) } else { 0.0 }).sum::<f64>() / e.res.len().max(1) as f64)
}

/// ECON_POTENTIAL=<1–6> (stronghold-rl env_full d446d2d): every operator the seat owns (the season's chess and the 自选 pool)
/// fights at that 潜能 (the game's per-player ps.ops); None: unset or not 1–6 (潜能 6, the data's own)
pub fn econ_potential() -> Option<i64> {
    static P: std::sync::OnceLock<Option<i64>> = std::sync::OnceLock::new();
    *P.get_or_init(|| std::env::var("ECON_POTENTIAL").ok().filter(|v| v.len() == 1 && ('1'..='6').contains(&v.chars().next().unwrap())).map(|v| v.parse().unwrap()))
}

/// ECON_CULTIVATE=<rarity>=<0–3>,…,*=<0–3> (stronghold-rl env_full 9ad3e26; the regex `^([1-6*]=[0-3])(,[1-6*]=[0-3])*$`,
/// anything else ignored): (key, 练度) in order, the last of a key wins
pub fn econ_cultivate() -> Option<&'static Vec<(String, i64)>> {
    static C: std::sync::OnceLock<Option<Vec<(String, i64)>>> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let v = std::env::var("ECON_CULTIVATE").ok()?;
        let ok = !v.is_empty() && v.split(',').all(|e| { let b = e.as_bytes(); b.len() == 3 && (b[0] == b'*' || (b'1'..=b'6').contains(&b[0])) && b[1] == b'=' && (b'0'..=b'3').contains(&b[2]) });
        if !ok { return None; }
        Some(v.split(',').map(|e| (e[..1].to_string(), (e.as_bytes()[2] - b'0') as i64)).collect())
    }).as_ref()
}
/// the 练度 ECON_CULTIVATE gives an operator (charId): its rarity — a data.chess record's integer `rarity`, else the 自选
/// pool's (backups.diy.operators) — as an exact key, then `*`; `dflt` when unset or no key matches
pub fn cultivate_for(d: &crate::data::Data, char_id: &str, dflt: i64) -> i64 {
    let m = match econ_cultivate() { Some(m) => m, None => return dflt };
    static RAR: std::sync::OnceLock<std::collections::HashMap<String, Option<i64>>> = std::sync::OnceLock::new();
    let rar = RAR.get_or_init(|| {
        let mut r = std::collections::HashMap::new();
        for ch in &d.chess {
            if let (Some(c), Some(x)) = (ch.char_id.as_ref(), ch.raw.get("rarity").filter(|x| x.is_i64() || x.is_u64()).and_then(|x| x.as_i64())) { r.insert(c.clone(), Some(x)); }
        }
        let b = d.file("backups").and_then(|b| b.get("diy"));
        let ops = b.and_then(|x| x.get("operators"));
        for c in b.and_then(|x| x.get("ownedPool")).and_then(|x| x.as_array()).cloned().unwrap_or_default() {
            if let Some(c) = c.as_str() { if !r.contains_key(c) { r.insert(c.to_string(), ops.and_then(|o| o.get(c)).and_then(|o| o.get("rarity")).and_then(|x| x.as_i64())); } }
        }
        r
    });
    let key = match rar.get(char_id) { Some(Some(x)) => x.to_string(), Some(None) => "null".into(), None => return dflt };
    let find = |k: &str| m.iter().rev().find(|e| e.0 == k).map(|e| e.1);
    find(&key).or_else(|| find("*")).unwrap_or(dflt)
}
