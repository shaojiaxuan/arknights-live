//! Every id-keyed rule of the battle content in one place (balance changes: operators / enemies / tokens added or edited).
//!
//! 1. Tables the remake exports — read from simdata.json `game.jsTables` (tools/gen_simdata.mjs). A balance change that
//!    edits them in JS reaches Rust by re-running gen_simdata; nothing to edit here.
//! 2. Constants that are private to a JS module (not exported) — copied below with their source, to re-check by hand.
//! 3. The per-id dispatch tables stay where they are, one function each: operator kits by kit key
//!    (content/kits/mod.rs `kit_for`), enemy kits by enemy key (content/ekits.rs `kit_for`), token kits by token id
//!    (content/tokens.rs `token_kit`), core / extra / add-on bonds by bond id (content/bonds.rs `install`), garrisons and
//!    items by effect key (content/garrisons.rs, content/items.rs). Numbers inside them come from the data records.
use crate::sim::Battle;
use serde_json::Value;

fn js(b: &Battle) -> Option<&Value> { b.data.raw.get("game").and_then(|g| g.get("jsTables")) }
fn need<'a>(b: &'a Battle, k: &str) -> &'a Value {
    js(b).and_then(|t| t.get(k)).unwrap_or_else(|| panic!("simdata.json has no game.jsTables.{} — re-run tools/gen_simdata.mjs", k))
}

/// professions.js KNOWN_SUBPROFESSIONS (the keys of SUB): a sub outside it resolves to no sub profile at all
pub fn is_js_sub(b: &Battle, sub: &str) -> bool { need(b, "subProfessions").as_array().map(|a| a.iter().any(|x| x.as_str() == Some(sub))).unwrap_or(false) }
/// enemies/helpers.js ENEMY_ATTACK_SKILL_CLIP[key][prefabKey]: an attack-class enemy skill and its clip (s)
pub fn attack_skill_clip(b: &Battle, key: &str, prefab: &str) -> Option<f64> { need(b, "enemyAttackSkillClip").get(key).and_then(|m| m.get(prefab)).and_then(|x| x.as_f64()) }
/// enemies/helpers.js STEALTH_RESTORE_BY_KEY[key]: the 隐匿 restore time of that enemy (None: the default)
pub fn stealth_restore(b: &Battle, key: &str) -> Option<f64> { need(b, "stealthRestoreByKey").get(key).and_then(|x| x.as_f64()) }
/// enemies/helpers.js DUCK_STEALTH_RESTORE: the floor of a 鸭爵-tagged unit's restore time
pub fn duck_stealth_restore(b: &Battle) -> f64 { need(b, "duckStealthRestore").as_f64().unwrap_or(1.0) }
/// tokens.js TOKEN_IDS[name]
pub fn token_id(b: &Battle, name: &str) -> String { need(b, "tokenIds").get(name).and_then(|x| x.as_str()).unwrap_or_else(|| panic!("TOKEN_IDS.{} missing", name)).to_string() }
/// tokens.js TACTICIAN_TOKENS (private: new Set([TOKEN_IDS.wolfPack, TOKEN_IDS.manifold]))
pub fn is_tactician_token(b: &Battle, id: &str) -> bool { id == token_id(b, "wolfPack") || id == token_id(b, "manifold") }
/// tokens.js SKILL_SUMMON_UNCAPPED (private: new Set([TOKEN_IDS.goldenOath])): summons the per-owner deploy limit skips
pub fn is_skill_summon_uncapped(b: &Battle, id: &str) -> bool { id == token_id(b, "goldenOath") }
/// data config.version.rules.deployOrder === 'rowBottomUp' (battle/lifecycle.js start)
pub fn deploy_row_bottom_up(b: &Battle) -> bool {
    b.data.raw.get("game").and_then(|g| g.get("versionRules")).and_then(|r| r.get("deployOrder")).and_then(|x| x.as_str()) == Some("rowBottomUp")
}

// ---- constants private to a JS module (copied; re-check after a balance change) ----------------------------------
/// kits/ops/ver-leto.js STUDENTS (苏苏洛 S2 / 天赋: the 学生 operators by charId)
pub const LETO_STUDENTS: [&str; 7] = ["char_196_sunbr", "char_115_headbr", "char_194_leto", "char_405_absin", "char_195_glassb", "char_197_poca", "char_1051_headb2"];
/// professions.js SUB.splashcaster TUNE: 格雷伊's splash radius 1.0 (PRTS 溅射半径一览 特殊)
pub const SPLASH_RADIUS_BY_CHAR: [(&str, f64); 1] = [("char_253_greyy", 1.0)];

/// enemies.js chaliceShare: the 愧悔魂灵圣杯 key (private to enemies.js)
pub const CHALICE_KEY: &str = "enemy_1430_lrrook";
/// bosses.js BOSS_KITS + regulation-bosses.js REGULATION_BOSS_KITS: enemy key → kit function name (kitPipe, kitGun …)
pub fn boss_kit(b: &Battle, key: &str) -> Option<String> { need(b, "bossKits").get(key).and_then(|x| x.as_str()).map(|s| s.to_string()) }
/// bosses.js SELF_BOUND (自缚 + 无法被阻挡 leaders)
pub fn boss_self_bound(b: &Battle, key: &str) -> bool { need(b, "bossSelfBound").as_array().map(|a| a.iter().any(|x| x.as_str() == Some(key))).unwrap_or(false) }
/// bosses.js atkSkill(e, prefabKey).clip: ATTACK_SKILL_CLIP[key][prefabKey] ?? 0
pub fn boss_attack_skill_clip(b: &Battle, key: &str, prefab: &str) -> f64 { need(b, "bossAttackSkillClip").get(key).and_then(|m| m.get(prefab)).and_then(|x| x.as_f64()).unwrap_or(0.0) }
/// bosses.js QUINTUS_CLIP[kind] ?? 0 (盐风主教昆图斯's skill clips)
pub fn boss_quintus_clip(b: &Battle, kind: &str) -> f64 { need(b, "bossQuintusClip").get(kind).and_then(|x| x.as_f64()).unwrap_or(0.0) }
/// tokens.js COUNTDOWN_SUMMONS: the summons whose life is a countdown bar (无敌 + 禁疗, startCountdown)
pub fn is_countdown_summon(b: &Battle, id: &str) -> bool {
    id == token_id(b, "healDrone") || id == token_id(b, "curseDoll") || id == token_id(b, "seaborn")
        || ["token_10009_weedy_cannon", "token_10034_ray_sndbst", "token_10026_bgsnow_subbow", "token_10054_phatm2_encdool"].contains(&id)
}
