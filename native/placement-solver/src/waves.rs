//! server/match/waves.js: the per-match setup (stage, factions, leader, the 15-round schedule and picks) and the normal
//! round composition (the economy reads its enemy counts). Only what the battle-free env needs: no previews, no routes.
use crate::data::Data;
use crate::jsv;
use crate::rng::{derive_seed, Rng};
use serde_json::Value;

const ACLOON: &str = "enemy_9012_acloon";

#[derive(Debug, Clone)]
pub struct Pick {
    pub round: i64,
    pub ty: String,
    pub key: String,
    pub normal: Option<String>,
    pub elite: Option<String>,
    pub fly: bool,
    pub first_half: bool,
}

#[derive(Debug, Clone)]
pub struct Setup {
    pub stage_id: Option<String>,
    pub factions: Vec<String>,
    pub boss_id: Option<String>,
    pub hidden_boss_id: Option<String>,
    pub type_slots: Vec<String>,
    pub picks: Vec<Option<Pick>>, // index = round (0 unused)
}

#[derive(Debug, Clone)]
pub struct Spawn {
    pub time: f64,
    pub enemy_key: String,
    pub route_index: i64,
    pub count: i64,
    pub interval: f64,
    pub action_index: usize,
    pub tag: Option<String>,
    pub count_in_total: bool,
    pub slot: String,
}

#[derive(Debug, Clone)]
pub struct Wave {
    pub template_id: Option<String>,
    pub spawns: Vec<Spawn>,
    pub time_limit: f64,
    pub pick: Option<Pick>,
}
impl Wave {
    /// rules.mjs / env_full enemiesOf: Σ (count || 1)
    pub fn enemies(&self) -> f64 { self.spawns.iter().map(|s| if s.count != 0 { s.count as f64 } else { 1.0 }).sum() }
}

/// weightedPick(rng, pairs)
pub fn weighted_pick<T: Clone>(rng: &mut Rng, pairs: &[(T, f64)]) -> Option<T> {
    let w = |x: f64| if x.is_nan() { 0.0 } else { x.max(0.0) };
    let mut total = 0.0;
    for (_, x) in pairs { total += w(*x); }
    if total <= 0.0 { return pairs.first().map(|p| p.0.clone()); }
    let mut r = rng.next() * total;
    for (id, x) in pairs { r -= w(*x); if r < 0.0 { return Some(id.clone()); } }
    pairs.last().map(|p| p.0.clone())
}

/// C# Math.Round(double): half to even
pub fn round_half_even(x: f64) -> f64 {
    let f = x.floor();
    let d = x - f;
    if d == 0.5 { return if f % 2.0 == 0.0 { f } else { f + 1.0 }; }
    (x + 0.5).floor()
}

fn factions(d: &Data) -> &Value { d.file("factions").unwrap() }
fn gen(d: &Data) -> Option<&Value> { factions(d).get("generation").filter(|v| v.is_object()) }
fn int_or(v: Option<&Value>, dflt: i64) -> i64 { jsv::pos_int_or(v, dflt) }

fn type_count(d: &Data, ty: &str) -> i64 {
    let row = factions(d).get("types").and_then(|t| t.get(ty));
    if d.is_solo() { let s = int_or(row.and_then(|r| r.get("countSingle")), 0); if s > 0 { return s; } }
    int_or(row.and_then(|r| r.get("count")), 3)
}
fn special_type_count(d: &Data) -> i64 {
    let g = gen(d);
    if d.is_solo() { let s = int_or(g.and_then(|g| g.get("specialEnemyNumSingle")), 0); if s > 0 { return s; } }
    jsv::int_of(g.and_then(|g| g.get("specialEnemyNum"))).unwrap_or(3)
}
pub fn enemy<'a>(d: &'a Data, key: &str) -> Option<&'a Value> { d.rec("enemies", key) }
pub fn is_fly_key(d: &Data, key: &str) -> bool {
    match enemy(d, key) {
        None => false,
        Some(e) => match e.get("isFlyEnemy").and_then(|x| x.as_bool()) { Some(b) => b, None => e.get("stats").and_then(|s| s.get("motion")).and_then(|m| m.as_str()) == Some("FLY") },
    }
}
fn fround(x: f64) -> f64 { x as f32 as f64 }
fn attr_power(d: &Data, key: &str) -> f64 {
    let e = match enemy(d, key) { Some(e) => e, None => return 0.0 };
    if let Some(p) = e.get("attrPower").and_then(|x| x.as_f64()) { if p.is_finite() { return p; } }
    let s = e.get("stats");
    let bf = gen(d).and_then(|g| g.get("beFactors"));
    let n = |k: &str| jsv::num_or(s.and_then(|s| s.get(k)), 0.0);
    let b = |k: &str, dd: f64| bf.and_then(|x| x.get(k)).and_then(|x| x.as_f64()).unwrap_or(dd);
    let mut p = fround(fround(fround(n("atk") * b("atk", 5.0)) + fround(n("maxHp") * b("hp", 1.0))) + fround(n("def") * b("def", 3.0)));
    p = fround(p + fround(b("res", 3.0) * n("res")));
    p
}
fn be_factor(d: &Data, key: &str) -> f64 { match enemy(d, key).and_then(|e| e.get("beFactor")).and_then(|x| x.as_f64()) { Some(v) if v.is_finite() && v > 0.0 => v, _ => 1.0 } }

pub fn replaced_count(d: &Data, tpl_key: &str, n: i64, new_key: &str) -> i64 {
    let g = gen(d);
    let mx_units = 50;
    let min = 1.max(mx_units.min(jsv::int_of(g.and_then(|g| g.get("minReplacedEnemyCount"))).unwrap_or(1)));
    let max = 1.max(mx_units.min(jsv::int_of(g.and_then(|g| g.get("maxReplacedEnemyCount"))).unwrap_or(5)));
    let origin = fround(fround(n as f64 * attr_power(d, tpl_key)) / be_factor(d, tpl_key));
    let unit = fround(attr_power(d, new_key) / be_factor(d, new_key));
    if !(unit > 0.0) { return min; }
    let ratio = fround(origin / unit);
    let r = round_half_even(ratio);
    (min as f64).max((max as f64).min(r)) as i64
}

fn first_half_max(d: &Data) -> i64 { int_or(gen(d).and_then(|g| g.get("firstHalfMaxRound")), (int_or(gen(d).and_then(|g| g.get("maxLevelCnt")), 15) as f64 / 2.0).floor() as i64) }

fn entry_list(d: &Data) -> Vec<&Value> {
    let mut e: Vec<&Value> = match factions(d).get("entries").and_then(|x| x.as_object()) {
        Some(o) => jsv::js_entries(o).into_iter().map(|(_, v)| v).filter(|x| x.get("key").and_then(|k| k.as_str()).is_some()).collect(),
        None => vec![],
    };
    e.sort_by(|a, b| { let (x, y) = (a["key"].as_str().unwrap(), b["key"].as_str().unwrap()); x.cmp(y) });
    e
}

pub fn pick_round_entry(d: &Data, rng: &mut Rng, ty: &str, round: i64) -> Option<Pick> {
    let half = round <= first_half_max(d);
    let cands: Vec<&Value> = entry_list(d).into_iter().filter(|e| {
        let key = e["key"].as_str().unwrap();
        e.get("type").and_then(|t| t.as_str()) == Some(ty) && jsv::truthy(e.get("firstHalf")) == half && key != ACLOON && enemy(d, key).is_some() && !d.inactive_enemies.iter().any(|k| k == key)
    }).collect();
    if cands.is_empty() && ty != "SPECIAL" { return pick_round_entry(d, rng, "SPECIAL", round); }
    if cands.is_empty() { return None; }
    let pairs: Vec<(usize, f64)> = cands.iter().enumerate().map(|(i, e)| (i, match e.get("weight") { None | Some(Value::Null) => 1.0, Some(w) => jsv::to_number(Some(w)) })).collect();
    let idx = weighted_pick(rng, &pairs).unwrap_or(0);
    let e = cands[idx];
    let mut pick_key = |list: Option<&Value>| -> Option<String> {
        let keys: Vec<String> = jsv::arr(list).map(|a| a.iter().filter_map(|x| if let Some(s) = x.as_str() { Some(s.to_string()) } else { x.get("key").and_then(|k| k.as_str()).map(|s| s.to_string()) }).filter(|k| enemy(d, k).is_some() && k != ACLOON).collect()).unwrap_or_default();
        if keys.is_empty() { None } else { let i = (rng.next() * keys.len() as f64).floor() as usize; Some(keys[i].clone()) }
    };
    let normal = pick_key(e.get("N"));
    let elite = pick_key(e.get("E"));
    let key = e["key"].as_str().unwrap().to_string();
    let fly = match e.get("fly").and_then(|x| x.as_bool()) { Some(b) => b, None => is_fly_key(d, &key) };
    Some(Pick { round, ty: e.get("type").and_then(|t| t.as_str()).unwrap_or("").to_string(), key, normal, elite, fly, first_half: half })
}

pub fn make_type_schedule(d: &Data, rng: &mut Rng, factions_: &[String]) -> Vec<String> {
    let g = gen(d);
    let max = 256.min(0.max(int_or(g.and_then(|g| g.get("maxLevelCnt")), 15))) as usize;
    let fill = g.and_then(|g| g.get("fillType")).and_then(|x| x.as_str()).or_else(|| g.and_then(|g| g.get("alwaysIncludedType")).and_then(|x| x.as_str())).unwrap_or("SPECIAL").to_string();
    let mut slots: Vec<String> = Vec::new();
    for t in factions_ {
        let n = type_count(d, t);
        let mut i = 0;
        while i < n && slots.len() < max { slots.push(t.clone()); i += 1; }
    }
    while slots.len() < max { slots.push(fill.clone()); }
    rng.shuffle(&mut slots);
    slots
}

pub fn setup_match_waves(d: &Data, rng: &mut Rng) -> Setup {
    let stage_ids = jsv::strs(d.mode.get("stages"));
    let pairs: Vec<(String, f64)> = stage_ids.iter().filter_map(|id| d.rec("stages", id).map(|s| (id, s))).filter(|(_, s)| s.get("active").and_then(|a| a.as_bool()) != Some(false) && jsv::to_number(s.get("weight")) > 0.0).map(|(id, s)| (id.clone(), jsv::to_number(s.get("weight")))).collect();
    // SH_STAGE_W=<stage:mult,…> (2026-12-14, the hard maps more often in training; training only via ECON_TRAIN_ONLY): each listed map's
    // weight × mult (a stage id or its short form, e.g. m09:5). The draw takes the same one random number either way.
    let pairs: Vec<(String, f64)> = pairs.into_iter().map(|(id, w)| (id.clone(), w * stage_mult(&id))).collect();
    let mut stage_id = if pairs.is_empty() { None } else { weighted_pick(rng, &pairs) };
    if stage_id.is_none() {
        let mut any: Vec<String> = d.file("stages").and_then(|s| s.as_object()).map(|o| jsv::js_keys(o).into_iter().filter(|id| d.rec("stages", id).map(|s| jsv::truthy(s.get("active"))).unwrap_or(false)).map(|s| s.to_string()).collect()).unwrap_or_default();
        any.sort();
        stage_id = any.first().cloned();
    }
    let types = factions(d).get("types").and_then(|t| t.as_object()).cloned().unwrap_or_default();
    let n = special_type_count(d);
    let mut random: Vec<String> = jsv::js_entries(&types).into_iter().map(|(_, t)| t).filter(|t| jsv::truthy(t.get("involveRandom"))).filter_map(|t| t.get("type").and_then(|x| x.as_str()).map(|s| s.to_string())).collect();
    random.sort();
    // SH_ETYPE_W=<type:mult,…> (2026-12-14, the hard enemy types more often in training — drawn at the match start, the rounds'
    // enemies then by the rules; training only via ECON_TRAIN_ONLY): the match's special enemy types are drawn one by one by weight (1 × mult) without replacement
    // instead of a uniform shuffle; the type schedule and every round's enemies then follow the rules. Unset: the shuffle.
    let chosen: Vec<String> = if etype_w_set() {
        let mut left: Vec<(String, f64)> = random.iter().map(|t| (t.clone(), etype_mult(t))).collect();
        let mut out = vec![];
        while out.len() < (n.max(0) as usize).min(random.len()) {
            let t = weighted_pick(rng, &left).unwrap(); left.retain(|x| x.0 != t); out.push(t);
        }
        out
    } else {
        let mut shuffled = random.clone();
        rng.shuffle(&mut shuffled);
        shuffled[..(n.max(0) as usize).min(shuffled.len())].to_vec()
    };
    let mut facs = chosen.clone();
    let sort_id = |t: &str| types.get(t).and_then(|r| r.get("sortId")).and_then(|x| x.as_f64()).unwrap_or(9.0);
    facs.sort_by(|a, b| { let x = sort_id(a) - sort_id(b); x.partial_cmp(&0.0).unwrap() });
    let bw = d.boss_weights(false);
    let boss_id = if bw.is_empty() { None } else { weighted_pick(rng, &bw) };
    let hw = d.boss_weights(true);
    let hidden_boss_id = if !hw.is_empty() && d.hidden_round().is_some() { weighted_pick(rng, &hw) } else { None };
    let mut srng = Rng::new(derive_seed(rng.state(), "waves:schedule"));
    let type_slots = make_type_schedule(d, &mut srng, &chosen);
    let mut picks = vec![None];
    for r in 1..=type_slots.len() { picks.push(pick_round_entry(d, &mut srng, &type_slots[r - 1], r as i64)); }
    Setup { stage_id, factions: facs, boss_id, hidden_boss_id, type_slots, picks }
}

fn placeholder(d: &Data, key: &str) -> Option<(String, String, bool)> {
    let p = gen(d).and_then(|g| g.get("placeholders")).and_then(|p| p.get(key))?;
    Some((p.get("slot").and_then(|x| x.as_str()).unwrap_or("").to_string(), p.get("cls").and_then(|x| x.as_str()).unwrap_or("").to_string(), jsv::truthy(p.get("fly"))))
}
fn class_of(d: &Data, key: &str) -> String {
    let elite = enemy(d, key).and_then(|e| e.get("rank")).and_then(|r| r.as_str()) == Some("ELITE");
    if is_fly_key(d, key) { if elite { "EF" } else { "NF" } } else if elite { "E" } else { "N" }.to_string()
}

/// templateSpawns (spawns only)
fn template_spawns(d: &Data, tpl: &Value, pick: Option<&Pick>) -> Vec<Spawn> {
    let mut out = Vec::new();
    let list = match tpl.get("spawns").and_then(|s| s.as_array()) { Some(l) => l, None => return out };
    for (i, s) in list.iter().enumerate() {
        if s.is_null() { continue; }
        if let Some(a) = s.get("action") { if jsv::truthy(Some(a)) && a.as_str().map(|x| x.to_uppercase()) != Some("SPAWN".into()) { continue; } }
        let key0 = match s.get("key").filter(|v| !v.is_null()).or_else(|| s.get("enemyKey")).and_then(|k| k.as_str()) { Some(k) => k.to_string(), None => continue };
        if key0 == ACLOON { continue; }
        let tag = s.get("tag").and_then(|t| t.as_str()).map(|t| t.to_string());
        let is_boss = tag.as_deref() == Some("boss");
        let is_part = tag.as_deref() == Some("part");
        let n = 1.max(50.min(jsv::int_of(s.get("count")).unwrap_or(1)));
        let interval = { let x = jsv::to_number(s.get("interval")); if x.is_nan() { 0.0 } else { x.max(0.0) } };
        let time = { let x = jsv::to_number(s.get("time")); if x.is_nan() { 0.0 } else { x.max(0.0) } };
        let route_index = jsv::int_of(s.get("routeIndex")).unwrap_or(0);
        let window = n as f64 * interval;
        let mut key = key0.clone();
        let mut count = n;
        let mut step = interval;
        let p = if !is_boss && !is_part { placeholder(d, &key0) } else { None };
        if let (Some((_, cls, pfly)), Some(pk)) = (&p, pick) {
            let new_key = if cls == "special" { Some(pk.key.clone()) } else if cls == "elite" { pk.elite.clone() } else { pk.normal.clone() };
            if let Some(nk) = new_key.filter(|k| enemy(d, k).is_some()) {
                if is_fly_key(d, &nk) != *pfly { continue; }
                count = replaced_count(d, &key0, n, &nk);
                step = (window / count as f64).max(0.05 * window);
                key = nk;
            }
        }
        if enemy(d, &key).is_none() { continue; }
        let slot = match s.get("slot").and_then(|x| x.as_str()) { Some(x) if !x.is_empty() => x.to_string(), _ => class_of(d, &key) };
        out.push(Spawn { time, enemy_key: key, route_index, count, interval: if count > 1 { step } else { 0.0 }, action_index: i, count_in_total: !(jsv::truthy(s.get("unharmful")) || is_part), tag, slot });
    }
    out
}

pub fn build_normal_wave(d: &Data, setup: &Setup, round: i64) -> Wave {
    let template_id = d.round_cfg(round).and_then(|rc| rc.get("template")).and_then(|t| t.as_str()).map(|s| s.to_string());
    let tpl = template_id.as_ref().and_then(|t| d.rec("waves", t));
    let time_limit = d.combat_time_limit(round);
    let tpl = match tpl { Some(t) => t, None => return Wave { template_id, spawns: vec![], time_limit, pick: None } };
    let pick = setup.picks.get(round as usize).cloned().flatten();
    let spawns = template_spawns(d, tpl, pick.as_ref());
    Wave { template_id, spawns, time_limit, pick }
}

/// buildBossWave (solo field): the template of the leader (`_s` variant) with the pick of the round's slot
pub fn build_boss_wave(d: &Data, setup: &Setup, round: i64, boss_id: &str, solo: bool) -> Wave {
    let map = d.round_cfg(round).and_then(|rc| rc.get("bossTemplates")).and_then(|m| m.as_object()).cloned().unwrap_or_default();
    let mut template_id = map.get(boss_id).and_then(|v| v.as_str()).map(|s| s.to_string());
    if template_id.is_none() { template_id = jsv::js_entries(&map).into_iter().find_map(|(_, v)| v.as_str().map(|s| s.to_string())); }
    if let Some(t) = template_id.clone() {
        if solo && !t.ends_with("_s") && d.rec("waves", &format!("{}_s", t)).is_some() { template_id = Some(format!("{}_s", t)); }
        if !solo && t.ends_with("_s") && d.rec("waves", &t[..t.len() - 2]).is_some() { template_id = Some(t[..t.len() - 2].to_string()); }
    }
    let tpl = template_id.as_ref().and_then(|t| d.rec("waves", t));
    let tpl = match tpl { Some(t) => t, None => return Wave { template_id, spawns: vec![], time_limit: f64::INFINITY, pick: None } };
    let pick = setup.picks.get(round as usize).cloned().flatten();
    let spawns = template_spawns(d, tpl, pick.as_ref());
    Wave { template_id, spawns, time_limit: f64::INFINITY, pick }
}

/// SH_STAGE_W: the weight multiplier of a stage (1 when unset or not listed); `m09` matches act3autochess_m09
fn stage_mult(id: &str) -> f64 {
    static C: std::sync::OnceLock<Vec<(String, f64)>> = std::sync::OnceLock::new();
    let v = C.get_or_init(|| std::env::var("SH_STAGE_W").ok().filter(|s| !s.trim().is_empty()).map(|s| s.split(',').map(|kv| {
        let (k, m) = kv.split_once(':').expect("SH_STAGE_W: stage:mult,…");
        (k.trim().to_string(), m.trim().parse::<f64>().expect("SH_STAGE_W: a number after the colon"))
    }).collect()).unwrap_or_default());
    v.iter().find(|(k, _)| id == k || id.ends_with(&format!("_{}", k))).map(|x| x.1).unwrap_or(1.0)
}

/// SH_ETYPE_W: the draw weight multiplier of a special enemy type (factions.types key, e.g. REBORN:3); 1 when not listed
fn etype_cfg() -> &'static Option<Vec<(String, f64)>> {
    static C: std::sync::OnceLock<Option<Vec<(String, f64)>>> = std::sync::OnceLock::new();
    C.get_or_init(|| std::env::var("SH_ETYPE_W").ok().filter(|s| !s.trim().is_empty()).map(|s| s.split(',').map(|kv| {
        let (k, m) = kv.split_once(':').expect("SH_ETYPE_W: type:mult,…");
        (k.trim().to_string(), m.trim().parse::<f64>().expect("SH_ETYPE_W: a number after the colon"))
    }).collect()))
}
fn etype_w_set() -> bool { etype_cfg().is_some() }
fn etype_mult(t: &str) -> f64 { etype_cfg().as_ref().and_then(|v| v.iter().find(|x| x.0 == t)).map(|x| x.1).unwrap_or(1.0) }
