//! The sim's normalised defs (server/sim/simdata.js normalizeChess / normalizeToken / normalizeEnemy / normalizeStage),
//! read from simdata.json (tools/gen_simdata.mjs: computed by the remake's own DataSource for the bot loadout).
//! Common fields are typed; every def keeps its whole JSON in `v` for the rest (a view into the process's one parse).
use serde_json::{Map, Value};
/// the def tables are looked up by key while battles are set up: FxHasher (no iteration depends on their order)
type HashMap<K, V> = std::collections::HashMap<K, V, super::hooks::FxBuild>;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};

pub type Bb = Map<String, Value>;

/// A read-only view of a sub-tree of a shared, immutable JSON document. simdata.json is parsed once per process
/// ([`shared_doc`]) and every thread's defs point into that one tree: a def's `v`, its `raw` and its skill's `v` are views,
/// not per-thread copies (the parsed tree is ~0.1 GB; three copies of it per thread were most of a worker's memory).
/// Derefs to `Value`; `clone` is a refcount bump.
#[derive(Clone)]
pub struct Json { doc: Arc<Value>, at: *const Value }
// SAFETY: `at` points into `*doc` (or at the static NULL). The document is never mutated once it is in an Arc: the Arc is
// private to this type and only read through, so no `&mut` to the tree exists and the pointee lives as long as any clone
// of `doc`. Value is Sync, so reading it from any thread is sound.
unsafe impl Send for Json {}
unsafe impl Sync for Json {}
static NULL: Value = Value::Null;
impl Json {
    pub fn new(v: Value) -> Json { let doc = Arc::new(v); let at: *const Value = &*doc; Json { doc, at } }
    /// the view of `self[k]` (Null when it is missing or `self` is not an object, as `v.get(k).cloned().unwrap_or(Null)`)
    pub fn sub(&self, k: &str) -> Json { let at: *const Value = (**self).get(k).unwrap_or(&NULL); Json { doc: self.doc.clone(), at } }
    /// the (key, view) pairs of an object in its order (nothing for a non-object)
    pub fn entries(&self) -> impl Iterator<Item = (&String, Json)> + '_ {
        (**self).as_object().into_iter().flat_map(|m| m.iter()).map(move |(k, v)| { let at: *const Value = v; (k, Json { doc: self.doc.clone(), at }) })
    }
}
impl std::ops::Deref for Json { type Target = Value; fn deref(&self) -> &Value { unsafe { &*self.at } } }
impl std::fmt::Debug for Json { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { (**self).fmt(f) } }
impl serde::Serialize for Json { fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> { (**self).serialize(s) } }

/// simdata.json at `path`, parsed once per process and shared by every thread's SimData
pub fn shared_doc(path: &str) -> Json {
    static DOCS: OnceLock<Mutex<std::collections::HashMap<String, Json>>> = OnceLock::new();
    let mut docs = DOCS.get_or_init(Default::default).lock().unwrap();
    docs.entry(path.to_string()).or_insert_with(|| {
        let mut v: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {}", path, e))).unwrap();
        // SH_BOSSRULES=<file> (联合模拟): the mode's boss rules (tools/gen_simdata.mjs --mode <modeId>: game.bossRules — the pool
        // per player count, the co-op hidden-core gate, the mode's boss-round enemyScale) over the simdata's own; the defs are
        // the same in every mode, so one simdata serves both
        if let Some(p) = std::env::var("SH_BOSSRULES").ok().filter(|s| !s.is_empty()) {
            if v.get("game").map(|g| g.is_object()).unwrap_or(false) {
                let br: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("SH_BOSSRULES={}: {}", p, e))).unwrap_or_else(|e| panic!("SH_BOSSRULES={}: {}", p, e));
                v["game"]["bossRules"] = br;
            }
        }
        Json::new(v)
    }).clone()
}
pub type Grid = Vec<(f64, f64)>;

fn f(v: &Value, k: &str, d: f64) -> f64 { v.get(k).and_then(|x| x.as_f64()).unwrap_or(d) }
fn s(v: &Value, k: &str) -> String { v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string() }
fn os(v: &Value, k: &str) -> Option<String> { v.get(k).and_then(|x| x.as_str()).map(|x| x.to_string()) }
fn bb(v: &Value, k: &str) -> Bb { v.get(k).and_then(|x| x.as_object()).cloned().unwrap_or_default() }
pub fn grid(v: Option<&Value>) -> Option<Grid> {
    let a = v?.as_array()?;
    Some(a.iter().filter_map(|p| { let p = p.as_array()?; Some((p.first()?.as_f64()?, p.get(1)?.as_f64()?)) }).collect())
}
fn strs(v: &Value, k: &str) -> Vec<String> { v.get(k).and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default() }

#[derive(Debug, Clone)]
pub struct SkillDef {
    pub id: String, pub name: String, pub index: Option<i64>, pub skill_type: String, pub duration_type: String,
    pub duration: f64, pub sp_type: String, pub sp_cost: f64, pub init_sp: f64, pub max_charges: f64,
    pub range_grid: Option<Grid>, pub trigger_rule: String, pub trigger_grid: Option<Grid>, pub trigger_allies: bool,
    pub kind: Option<String>, pub bb: Bb, pub description: String, pub v: Json,
}
impl SkillDef {
    fn from(j: Json) -> SkillDef {
        let v: &Value = &j;
        let tr = v.get("trigger").cloned().unwrap_or(Value::Null);
        SkillDef {
            id: s(v, "id"), name: s(v, "name"), index: v.get("index").and_then(|x| x.as_i64()), skill_type: s(v, "skillType"),
            duration_type: s(v, "durationType"), duration: f(v, "duration", 0.0), sp_type: s(v, "spType"), sp_cost: f(v, "spCost", 0.0),
            init_sp: f(v, "initSp", 0.0), max_charges: f(v, "maxCharges", 1.0), range_grid: grid(v.get("rangeGrid")),
            trigger_rule: s(&tr, "rule"), trigger_grid: grid(tr.get("grid")), trigger_allies: tr.get("allies").and_then(|x| x.as_bool()).unwrap_or(false),
            kind: os(v, "kind"), bb: bb(v, "bb"), description: s(v, "description"), v: j.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct BaseStats {
    pub max_hp: f64, pub atk: f64, pub def: f64, pub res: f64, pub aspd: f64, pub bat: f64, pub block_cnt: f64, pub cost: f64,
    pub respawn_time: f64, pub sp_recovery: f64, pub taunt_level: f64, pub mass_level: f64, pub hp_recovery_per_sec: f64, pub move_speed: f64,
}
impl BaseStats {
    fn from(v: &Value) -> BaseStats {
        BaseStats {
            max_hp: f(v, "maxHp", 1.0), atk: f(v, "atk", 0.0), def: f(v, "def", 0.0), res: f(v, "res", 0.0), aspd: f(v, "aspd", 100.0),
            bat: f(v, "bat", 1.0), block_cnt: f(v, "blockCnt", 1.0), cost: f(v, "cost", 10.0), respawn_time: f(v, "respawnTime", 70.0),
            sp_recovery: f(v, "spRecovery", 1.0), taunt_level: f(v, "tauntLevel", 0.0), mass_level: f(v, "massLevel", 0.0),
            hp_recovery_per_sec: f(v, "hpRecoveryPerSec", 0.0), move_speed: f(v, "moveSpeed", 1.0),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Talent { pub name: String, pub description: String, pub bb: Bb, pub bb_str: Bb, pub range_grid: Option<Grid>, pub token_key: Option<String> }

/// OpDef (normalizeChess) or TokenDef (normalizeToken)
#[derive(Debug, Clone)]
pub struct OpDef {
    pub typ: String, pub id: String, pub base_id: String, pub golden: bool, pub name: String, pub char_id: Option<String>,
    pub tier: f64, pub rarity: f64, pub profession: String, pub sub_prof: Option<String>, pub position: String, pub bonds: Vec<String>,
    pub stats: BaseStats, pub range_grid: Grid, pub dmg_type: Option<String>, pub attack_kind: Option<String>,
    pub projectile: Option<String>, pub can_hit_fly: Value, pub target_priority: Value, pub splash_radius: Value,
    pub trait_text: String, pub trait_bb: Bb, pub immune: Vec<String>, pub skill: Option<SkillDef>, pub talents: Vec<Talent>,
    pub untargetable: bool, pub abnormal: Vec<String>, pub count: f64, pub loadout: Value, pub raw: Json, pub v: Json,
    /// the model's attack clips (simdata.js normAttackAnim / normSkillAnims, 12-20 dev): { dur, hit } — hit None = the clip has
    /// no strike frame (ai.rs ally_windup)
    pub attack_anim: Option<Anim>, pub skill_anims: Vec<(String, Anim)>,
}
pub type Anim = (f64, Option<f64>);
/// simdata.js normAttackAnim(a): { dur, hit } (hit clamped to [0, dur]; None = none), None when malformed / absent
pub fn norm_anim(a: Option<&Value>) -> Option<Anim> {
    let a = a.filter(|x| x.is_object())?;
    let dur = a.get("dur").and_then(|x| x.as_f64())?;
    if !(dur.is_finite() && dur > 0.0) { return None; }
    let hit = a.get("hit").and_then(|x| x.as_f64()).filter(|h| h.is_finite()).map(|h| dur.min(h.max(0.0)));
    Some((dur, hit))
}
impl OpDef {
    /// a def built at run time (summons, devices, inline records): its own document
    pub fn from(v: &Value) -> OpDef { OpDef::from_json(Json::new(v.clone())) }
    pub fn from_json(j: Json) -> OpDef {
        let v: &Value = &j;
        let talents = v.get("talents").and_then(|x| x.as_array()).map(|a| a.iter().map(|t| Talent {
            name: s(t, "name"), description: s(t, "description"), bb: bb(t, "bb"), bb_str: bb(t, "bbStr"), range_grid: grid(t.get("rangeGrid")), token_key: os(t, "tokenKey"),
        }).collect()).unwrap_or_default();
        OpDef {
            typ: s(v, "type"), id: s(v, "id"), base_id: s(v, "baseId"), golden: v.get("golden").and_then(|x| x.as_bool()).unwrap_or(false),
            name: s(v, "name"), char_id: os(v, "charId"), tier: f(v, "tier", 1.0), rarity: f(v, "rarity", 4.0), profession: s(v, "profession"),
            sub_prof: os(v, "subProf"), position: s(v, "position"), bonds: strs(v, "bonds"), stats: BaseStats::from(&v["stats"]),
            range_grid: grid(v.get("rangeGrid")).unwrap_or_else(|| vec![(0.0, 0.0), (0.0, 1.0)]), dmg_type: os(v, "dmgType"), attack_kind: os(v, "attackKind"),
            projectile: os(v, "projectile"), can_hit_fly: v.get("canHitFly").cloned().unwrap_or(Value::Null),
            target_priority: v.get("targetPriority").cloned().unwrap_or(Value::Null), splash_radius: v.get("splashRadius").cloned().unwrap_or(Value::Null),
            trait_text: s(v, "trait"), trait_bb: bb(v, "traitBb"), immune: strs(v, "immune"),
            skill: v.get("skill").filter(|x| x.is_object()).map(|_| SkillDef::from(j.sub("skill"))), talents,
            untargetable: v.get("untargetable").and_then(|x| x.as_bool()).unwrap_or(false), abnormal: strs(v, "abnormal"),
            count: f(v, "count", 1.0), loadout: v.get("loadout").cloned().unwrap_or(Value::Null), raw: j.sub("raw"), v: j.clone(),
            attack_anim: norm_anim(v.get("attackAnim")),
            skill_anims: v.get("skillAnims").and_then(|m| m.as_object()).map(|m| m.iter().filter_map(|(k, a)| norm_anim(Some(a)).map(|c| (k.clone(), c))).collect()).unwrap_or_default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct EnemyDef {
    pub id: String, pub key: String, pub name: String, pub rank: String, pub max_hp: f64, pub atk: f64, pub def: f64, pub res: f64,
    pub aspd: f64, pub bat: f64, pub range_radius: f64, pub move_speed: f64, pub mass_level: f64, pub lpr: f64, pub motion: String,
    pub apply_way: String, pub dmg_type: String, pub immune: Vec<String>, pub taunt_level: f64, pub block_cnt: f64,
    pub ep_resistance: f64, pub ep_damage_resistance: f64, pub hp_recovery_per_sec: f64, pub not_count_in_total: bool,
    pub hit_area: Value, pub static_body: bool, pub attack_anim: Option<(f64, Option<f64>)>, pub attack_moves: bool,
    pub tags: Vec<String>, pub talent: Value, pub raw: Json, pub v: Json,
}
impl EnemyDef {
    pub fn from(v: &Value) -> EnemyDef { EnemyDef::from_json(Json::new(v.clone())) }
    pub fn from_json(j: Json) -> EnemyDef {
        let v: &Value = &j;
        let aa = v.get("attackAnim").filter(|x| x.is_object()).map(|a| (f(a, "dur", 0.0), a.get("hit").and_then(|x| x.as_f64())));
        EnemyDef {
            id: s(v, "id"), key: s(v, "key"), name: s(v, "name"), rank: s(v, "rank"), max_hp: f(v, "maxHp", 1000.0), atk: f(v, "atk", 0.0),
            def: f(v, "def", 0.0), res: f(v, "res", 0.0), aspd: f(v, "aspd", 100.0), bat: f(v, "bat", 2.0), range_radius: f(v, "rangeRadius", 0.0),
            move_speed: f(v, "moveSpeed", 1.0), mass_level: f(v, "massLevel", 1.0), lpr: f(v, "lpr", 1.0), motion: s(v, "motion"),
            apply_way: s(v, "applyWay"), dmg_type: s(v, "dmgType"), immune: strs(v, "immune"), taunt_level: f(v, "tauntLevel", 0.0),
            block_cnt: f(v, "blockCnt", 1.0), ep_resistance: f(v, "epResistance", 0.0), ep_damage_resistance: f(v, "epDamageResistance", 0.0),
            hp_recovery_per_sec: f(v, "hpRecoveryPerSec", 0.0), not_count_in_total: v.get("notCountInTotal").and_then(|x| x.as_bool()).unwrap_or(false),
            hit_area: v.get("hitArea").cloned().unwrap_or(Value::Null), static_body: v.get("staticBody").and_then(|x| x.as_bool()).unwrap_or(false),
            attack_anim: aa, attack_moves: v.get("attackMoves").and_then(|x| x.as_bool()).unwrap_or(false), tags: strs(v, "tags"),
            talent: v.get("talent").cloned().unwrap_or(Value::Null), raw: j.sub("raw"), v: j.clone(),
        }
    }
}

/// simdata.js normDmgType(v, fallback)
pub fn norm_dmg_type(v: Option<&Value>, fallback: &str) -> String {
    let v = match v { Some(v) if !v.is_null() => v, _ => return fallback.into() };
    let x = if let Some(a) = v.as_array() { a.first().cloned().unwrap_or(Value::Null) } else { v.clone() };
    let s = match &x { Value::String(s) => s.to_uppercase(), Value::Null => "NULL".into(), o => o.to_string().to_uppercase() };
    if s.starts_with("PHYS") { return "phys".into(); }
    if s.starts_with("MAG") || s == "ARTS" { return "arts".into(); }
    if s == "HEAL" || s == "HEALING" { return "heal".into(); }
    if s == "TRUE" || s == "REAL" || s == "PURE" { return "true".into(); }
    if s == "NO_DAMAGE" || s == "NONE" || s == "NO" { return "none".into(); }
    if s.starts_with("ELEM") { return "true".into(); }
    fallback.into()
}
/// simdata.js normalizeEnemy(key, e) for an inline record (Battle.spawnEnemy opts.def — 隐德来希's 心烛): the shape
/// EnemyDef::from reads (simdata's normalised enemies)
pub fn normalize_enemy(key: &str, e: &Value) -> EnemyDef {
    let st = e.get("stats").filter(|x| !x.is_null()).unwrap_or(e);
    let n = |v: Option<&Value>, d: f64| -> f64 { match v { Some(Value::Number(x)) => x.as_f64().unwrap_or(d), Some(Value::String(s)) => s.trim().parse::<f64>().ok().filter(|x| x.is_finite()).unwrap_or(d), Some(Value::Bool(b)) => if *b { 1.0 } else { 0.0 }, _ => d } };
    let pick = |a: &str, b: &str| st.get(a).filter(|x| !x.is_null()).or(st.get(b).filter(|x| !x.is_null()));
    let range = n(pick("rangeRadius", "range"), 0.0);
    let apply_way = e.get("applyWay").filter(|x| !x.is_null()).or(st.get("applyWay").filter(|x| !x.is_null())).and_then(|x| x.as_str()).map(|s| s.to_uppercase()).unwrap_or_else(|| if range > 0.0 { "RANGED".into() } else { "MELEE".into() });
    let mut dmg = norm_dmg_type(st.get("dmgType").filter(|x| !x.is_null()).or(e.get("dmgType").filter(|x| !x.is_null())).or(e.get("dmg")), "phys");
    if apply_way == "NONE" { dmg = "none".into(); }
    let mut immune: Vec<String> = vec![];
    let add = |k: &str, out: &mut Vec<String>| { let k = k.strip_suffix("Immune").unwrap_or(k).to_lowercase(); if !out.contains(&k) { out.push(k); } };
    match st.get("immunities").filter(|x| !x.is_null()).or(e.get("immune").filter(|x| !x.is_null())).or(e.get("immunities")) {
        Some(Value::Array(a)) => for k in a { add(&match k { Value::String(s) => s.clone(), o => o.to_string() }, &mut immune); },
        Some(Value::Object(o)) => for (k, v) in o { if crate::jsv::truthy(Some(v)) { add(k, &mut immune); } },
        _ => {}
    }
    if let Some(Value::Array(a)) = st.get("otherImmunities").filter(|x| !x.is_null()).or(e.get("otherImmunities")) { for k in a { add(&match k { Value::String(s) => s.clone(), o => o.to_string() }, &mut immune); } }
    let extra = e.get("extra").cloned().unwrap_or(Value::Object(Default::default()));
    let first = |xs: &[Option<&Value>]| -> Option<Value> { xs.iter().flatten().find(|x| !x.is_null()).map(|x| (*x).clone()) };
    let preserve_zero = crate::realfix::on(crate::realfix::ZEROSTATS);
    let aspd = { let a = n(pick("aspd", "attackSpeed"), 100.0); if (!preserve_zero && a == 0.0) || a.is_nan() { 100.0 } else { a } };
    if e.get("hitArea").map(|x| !x.is_null()).unwrap_or(false) || e.get("attackAnim").map(|x| !x.is_null()).unwrap_or(false) { todo!("normalizeEnemy inline hitArea / attackAnim"); }
    let v = serde_json::json!({
        "type": "enemy", "id": key, "key": key, "name": e.get("name").cloned().filter(|x| !x.is_null()).unwrap_or(Value::String(key.into())),
        "rank": e.get("rank").and_then(|x| x.as_str()).map(|s| s.to_uppercase()).unwrap_or_else(|| "NORMAL".into()),
        "maxHp": crate::jsmath::max(1.0, n(pick("maxHp", "hp"), 1000.0)), "atk": crate::jsmath::max(0.0, n(st.get("atk"), 0.0)),
        "def": crate::jsmath::max(0.0, n(st.get("def"), 0.0)), "res": crate::jsmath::max(0.0, n(pick("res", "magicResistance"), 0.0)),
        "aspd": aspd, "bat": crate::jsmath::max(0.1, n(pick("bat", "baseAttackTime"), 2.0)), "rangeRadius": if range > 0.0 { range } else { 0.0 },
        "moveSpeed": crate::jsmath::max(0.0, n(pick("moveSpeed", "spd"), 1.0)), "massLevel": n(pick("massLevel", "mass"), 1.0),
        "lpr": n(first(&[st.get("lpr"), e.get("lpr"), e.get("lifePointReduce")]).as_ref(), 1.0),
        "motion": if first(&[st.get("motion"), e.get("motion")]).and_then(|x| x.as_str().map(|s| s.to_uppercase())).as_deref() == Some("FLY") { "FLY" } else { "WALK" },
        "applyWay": apply_way, "dmgType": dmg, "immune": immune,
        "tauntLevel": n(first(&[st.get("tauntLevel"), extra.get("tauntLevel"), e.get("tauntLevel")]).as_ref(), 0.0),
        "blockCnt": crate::jsmath::max(if preserve_zero { 0.0 } else { 1.0 }, n(first(&[st.get("blockCnt"), e.get("blockCnt"), extra.get("blockCnt")]).as_ref(), 1.0)),
        "epResistance": n(first(&[st.get("elementRes"), extra.get("epResistance"), e.get("epResistance")]).as_ref(), 0.0),
        "epDamageResistance": n(first(&[st.get("elementDmgRes"), extra.get("epDamageResistance"), e.get("epDamageResistance")]).as_ref(), 0.0),
        "hpRecoveryPerSec": n(first(&[st.get("hpRecoveryPerSec"), extra.get("hpRecoveryPerSec"), e.get("hpRecoveryPerSec")]).as_ref(), 0.0),
        "notCountInTotal": crate::jsv::truthy(e.get("notCountInTotal")), "hitArea": Value::Null, "staticBody": crate::jsv::truthy(e.get("staticBody")),
        "attackAnim": Value::Null, "attackMoves": crate::jsv::truthy(e.get("attackMoves")),
        "tags": e.get("tags").cloned().unwrap_or(serde_json::json!([])), "abilities": e.get("abilities").cloned().unwrap_or(serde_json::json!([])),
        "skills": e.get("skills").cloned().unwrap_or(serde_json::json!([])),
        "talent": e.get("talents").and_then(|t| t.get("bb")).cloned().or(e.get("talent").cloned()).unwrap_or(serde_json::json!({})),
        "raw": e.clone(),
    });
    EnemyDef::from_json(Json::new(v))
}

#[derive(Debug, Clone)]
pub struct DeviceDef { pub key: String, pub name: String, pub row: f64, pub col: f64, pub dir: String, pub hidden: bool, pub active: bool, pub role: Option<String>, pub stats: Value, pub raw: Value }
#[derive(Debug, Clone)]
pub struct StageDef { pub id: String, pub name: String, pub rows: Value, pub legend: Value, pub devices: Vec<DeviceDef>, pub special: Value, pub raw: Json, pub v: Json }
impl StageDef {
    fn from(j: Json) -> StageDef {
        let v: &Value = &j;
        let devices = v.get("devices").and_then(|x| x.as_array()).map(|a| a.iter().map(|d| DeviceDef {
            key: s(d, "key"), name: s(d, "name"), row: f(d, "row", -1.0), col: f(d, "col", -1.0), dir: os(d, "dir").unwrap_or_else(|| "UP".into()),
            hidden: d.get("hidden").and_then(|x| x.as_bool()).unwrap_or(false), active: d.get("active").and_then(|x| x.as_bool()).unwrap_or(true),
            role: os(d, "role"), stats: d.get("stats").cloned().unwrap_or(Value::Null), raw: d.get("raw").cloned().unwrap_or(Value::Null),
        }).collect()).unwrap_or_default();
        StageDef { id: s(v, "id"), name: s(v, "name"), rows: v.get("rows").cloned().unwrap_or(Value::Null), legend: v.get("legend").cloned().unwrap_or(Value::Null),
            devices, special: v.get("special").cloned().unwrap_or(Value::Null), raw: j.sub("raw"), v: j.clone() }
    }
}

/// the DataSource view of the battle: defs by key (Rc: units share them)
pub struct SimData {
    pub loadouts: HashMap<String, String>,
    pub chess: HashMap<String, Rc<OpDef>>,
    pub tokens: HashMap<String, Rc<OpDef>>,
    pub enemies: HashMap<String, Rc<EnemyDef>>,
    pub stages: HashMap<String, Rc<StageDef>>,
    pub cultivate: HashMap<i64, (f64, f64, f64)>,
    /// getStandIn(id) of every chess that has a 补位 stand-in (None: a simdata.json exported without them)
    pub stand_ins: Option<HashMap<String, Rc<OpDef>>>,
    /// getDiy(slotId, pick, potential) by its DataSource cache key (the picks gen_simdata was asked for; null = illegal)
    pub diy: HashMap<String, Option<Rc<OpDef>>>,
    /// getDiyToken(id, slotId, pick, potential) by its DataSource cache key
    pub diy_tokens: HashMap<String, Rc<OpDef>>,
    /// the whole simdata.json (shared by the process's threads)
    pub raw: Json,
}
/// a pick / loadout field in a DataSource cache key (`${v ?? ''}`)
fn key_part(v: Option<&Value>) -> String {
    match v { None | Some(Value::Null) => String::new(), Some(Value::String(s)) => s.clone(), Some(Value::Number(n)) => n.as_i64().map(|i| i.to_string()).unwrap_or_else(|| crate::jsmath::num_to_string(n.as_f64().unwrap_or(f64::NAN))), Some(Value::Bool(b)) => b.to_string(), Some(o) => o.to_string() }
}
impl SimData {
    /// the defs of simdata.json at `path`: the document is parsed once per process ([`shared_doc`]); the typed defs are
    /// this thread's own (Rc: units share them), their JSON views point into the shared document
    pub fn load(path: &str) -> SimData {
        let j = shared_doc(path);
        let ops = |m: Json| -> HashMap<String, Rc<OpDef>> { m.entries().map(|(k, v)| (k.clone(), Rc::new(OpDef::from_json(v)))).collect() };
        let opt = |k: &str| j.get(k).filter(|x| x.is_object()).map(|_| j.sub(k));
        let loadouts = j["loadouts"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect();
        assert!(j["chess"].is_object() && j["tokens"].is_object() && j["enemies"].is_object() && j["stages"].is_object(), "simdata {}: chess / tokens / enemies / stages", path);
        let chess = ops(j.sub("chess"));
        let tokens = ops(j.sub("tokens"));
        let mut enemies: HashMap<String, Rc<EnemyDef>> = j.sub("enemies").entries().map(|(k, v)| (k.clone(), Rc::new(EnemyDef::from_json(v)))).collect();
        // In V3_1_1 the export kept m_value even for undefined level-zero
        // fields on the two blades: undefined fields do not apply, and no
        // level override supplies a replacement.
        if crate::realfix::on(crate::realfix::STATUSIMMUNE) {
            for id in ["enemy_9014_acstma", "enemy_9015_acstmb"] {
                if let Some(def) = enemies.get_mut(id) {
                    Rc::make_mut(def).immune.retain(|s| !matches!(s.as_str(),
                        "stun" | "frozen" | "disarmedcombat" | "palsy"));
                }
            }
        }
        // The packaged training export used truthiness for these numeric fields.
        // The raw stats still distinguish an explicit zero from a missing value.
        if crate::realfix::on(crate::realfix::ZEROSTATS) {
            for def in enemies.values_mut() {
                let Some(st) = def.raw.get("stats") else { continue };
                let zero = |k: &str| st.get(k).and_then(Value::as_f64) == Some(0.0);
                let aspd = def.aspd == 100.0 && zero("aspd");
                let block = def.block_cnt == 1.0 && zero("blockCnt");
                // In V3_1_1 only these four records lost an explicit lpr=0 even
                // from raw.stats. Apply before level overrides, never to inline enemies.
                let lost_lpr = matches!(def.key.as_str(), "enemy_2001_duckmi_2" | "enemy_2002_bearmi_2"
                    | "enemy_2034_sythef_2" | "enemy_2085_skzjxd_2");
                let lpr = def.lpr == 1.0 && (zero("lpr") || (lost_lpr && st.get("lpr").and_then(Value::as_f64) == Some(1.0)));
                if !aspd && !block && !lpr { continue; }
                let d = Rc::make_mut(def);
                if aspd { d.aspd = 0.0; }
                if block { d.block_cnt = 0.0; }
                if lpr { d.lpr = 0.0; }
            }
        }
        // SH_DEV_FIXES=captain (upstream 0ab81746, round 96: the spine import gave the two new 第三期下半 enemies their attack
        // clip): 乌萨斯突击者队长 and 联合政府军犬pro attack with that clip's windup / stand (ai.rs attack_windup /
        // attack_stand_rest) instead of the clip-less default pause. Our simdata comes from the pinned remake's enemies.json, which has
        // no attackAnim for them, so the clip is set here. The 队长's block weight 2 (upstream 1ce31fe6, [ASSUMED] from
        // 「只能被阻挡数大于等于2的单位阻挡」) is not part of the fix: our 1c23305f has it on with the switch off as well
        // (ekits.rs "enemy_1111_ucommd_2"). Off = 0.4.1's data: no clip for either.
        if crate::devfix::on(crate::devfix::CAPTAIN) {
            // (key, dur, hit) from origin/dev data/versions/act3autochess-v3_1_1/enemies.json `attackAnim` (clip "Attack")
            const DEV_ATTACK_ANIM: [(&str, f64, f64); 2] = [("enemy_1111_ucommd_2", 1.167, 0.567), ("enemy_1401_pogpro_2", 1.067, 0.467)];
            for (k, dur, hit) in DEV_ATTACK_ANIM {
                if let Some(e) = enemies.get_mut(k) { if e.attack_anim.is_none() { let mut d = (**e).clone(); d.attack_anim = Some((dur, Some(hit))); *e = Rc::new(d); } }
            }
        }
        let stages = j.sub("stages").entries().map(|(k, v)| (k.clone(), Rc::new(StageDef::from(v)))).collect();
        let cultivate = j["cultivate"].as_object().unwrap().iter().filter_map(|(k, v)| { let o = v.as_object()?; Some((k.parse().ok()?, (o.get("atk")?.as_f64()?, o.get("def")?.as_f64()?, o.get("hp")?.as_f64()?))) }).collect();
        let stand_ins = opt("standIns").map(ops);
        let diy = opt("diy").map(|m| m.entries().map(|(k, v)| (k.clone(), if v.is_object() { Some(Rc::new(OpDef::from_json(v))) } else { None })).collect()).unwrap_or_default();
        let diy_tokens = opt("diyTokens").map(ops).unwrap_or_default();
        SimData { loadouts, chess, tokens, enemies, stages, cultivate, stand_ins, diy, diy_tokens, raw: j }
    }
    /// DataSource.regulationLayers: config.version.family 'regulation' (gen_simdata `game.regulationLayers`; a simdata.json
    /// exported before it: the 规程 family's `versionRules.bondDraw` 'regulation')
    pub fn regulation_layers(&self) -> bool {
        let g = &self.raw["game"];
        match g.get("regulationLayers").and_then(|x| x.as_bool()) { Some(v) => v, None => g.get("versionRules").and_then(|r| r.get("bondDraw")).and_then(|x| x.as_str()) == Some("regulation") }
    }
    /// DataSource.rawBond(id): the bond record (gen_simdata `game.bonds`)
    pub fn raw_bond(&self, id: &str) -> Option<&Value> { self.raw["game"].get("bonds").and_then(|x| x.get(id)) }
    /// `data.regulationLayers && data.rawBond(id)?.noStack`: a bond that takes no layers in battle
    pub fn no_stack_bond(&self, id: &str) -> bool { self.regulation_layers() && crate::jsv::truthy(self.raw_bond(id).and_then(|r| r.get("noStack"))) }
    /// DataSource.getStandIn(id): the 补位 def of chess `id` (None: the chess has no stand-in)
    pub fn get_stand_in(&self, id: &str) -> Option<Rc<OpDef>> {
        match &self.stand_ins { Some(m) => m.get(id).cloned(), None => panic!("simdata.json has no standIns (补位 defs) — re-run tools/gen_simdata.mjs") }
    }
    /// DataSource.getDiy(id, pick, potential): the 自选 def of DIY slot `id` filled with `pick` (None: an illegal pick)
    pub fn get_diy(&self, id: &str, pick: &Value, potential: Option<i64>) -> Option<Rc<OpDef>> {
        let key = format!("{}|diy|{}|{}|{}|p{}", id, key_part(pick.get("charId")), key_part(pick.get("skillIndex")), key_part(pick.get("uniEquipId")), potential.unwrap_or(6));
        match self.diy.get(&key) { Some(d) => d.clone(), None => panic!("simdata: no 自选 def {} — export the pick (tools/gen_simdata.mjs --diy)", key) }
    }
    /// DataSource.getToken(id, owner.defId, owner.def.loadout) for an owner unit's def: a 自选 owner's summons by its owner
    /// form (getDiyToken: `def.tokenOwner`, the pick's skill / module, its potential), anyone else's by chess id
    pub fn get_token_of(&self, id: &str, owner: &OpDef) -> Option<Rc<OpDef>> {
        let pick = match owner.loadout.get("diy").filter(|x| x.is_object()) { Some(p) => p, None => return self.get_token(id, Some(&owner.id)) };
        let pot = owner.loadout.get("potential").and_then(|x| x.as_i64()).filter(|p| (1..=6).contains(p)).unwrap_or(6);
        let key = format!("{}|diy|{}|{}|{}|p{}", id, key_part(owner.v.get("tokenOwner")), key_part(pick.get("skillIndex")), key_part(pick.get("uniEquipId")), pot);
        match self.diy_tokens.get(&key) { Some(d) => Some(d.clone()), None => panic!("simdata: no 自选 token def {} — export the pick (tools/gen_simdata.mjs --diy)", key) }
    }
    /// DataSource.getChess(id, { skillIndex, moduleId, potential }) — the bot loadout only
    pub fn get_chess(&self, id: &str, skill_index: Option<i64>, module_id: Option<&str>) -> Option<Rc<OpDef>> {
        let key = format!("{}|{}|{}", id, skill_index.map(|x| x.to_string()).unwrap_or_default(), module_id.unwrap_or(""));
        if let Some(d) = self.chess.get(&key) { return Some(d.clone()); }
        // a loadout that is not the bot's: only the record default is exported
        match (skill_index, module_id) { (None, None) => self.chess.get(&format!("{}|default", id)).cloned(), _ => panic!("simdata: no def for {}", key) }
    }
    /// DataSource.getToken(id, ownerChessId, ownerLoadout)
    pub fn get_token(&self, id: &str, owner: Option<&str>) -> Option<Rc<OpDef>> {
        match owner {
            None => self.tokens.get(&format!("{}||", id)).cloned(),
            Some(o) => { let lo = self.loadouts.get(o).cloned().unwrap_or_default(); self.tokens.get(&format!("{}|{}|{}", id, o, lo)).cloned().or_else(|| panic!("simdata: no token def {}|{}|{}", id, o, lo)) }
        }
    }
    /// DataSource.getEnemy(key)
    pub fn get_enemy(&self, key: &str) -> Option<Rc<EnemyDef>> {
        self.enemies.get(key).or_else(|| self.enemies.get(&format!("enemy_{}", key))).or_else(|| self.enemies.get(key.trim_start_matches("enemy_"))).cloned()
    }
    pub fn get_stage(&self, id: &str) -> Option<Rc<StageDef>> { self.stages.get(id).cloned() }
}
