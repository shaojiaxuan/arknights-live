//! Operator kits, batch d (ported in parallel; registered through kit_for below so the batches never touch mod.rs).
//! Tier-5 kits (shared/tier5.js conventions) live in `batch_d/t5.rs`, tier-6 kits (shared/tier6.js) in `batch_d/t6.rs`.
#![allow(unused_imports)]
use crate::sim::content::Kit;
use crate::sim::defs::Grid;
use crate::sim::hooks::Owner;
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::Value;
use std::rc::Rc;

pub mod t5;
pub mod t6;
pub mod svash2;
pub mod ghost2;
pub mod lemuen;
pub mod mlyss;

/// the kit for `key` when this batch has it
pub fn kit_for(b: &mut Battle, u: UId, key: &str) -> Option<Kit> {
    Some(match key {
        "chess_char_5_03_a" => t5::blaze2(b, u),
        "chess_char_5_10_a" => t5::lisa(b, u),
        "chess_char_5_15_a" => t5::thorn2(b, u),
        "chess_char_5_19_a" => t5::mlynar(b, u),
        "chess_char_5_20_a" => t5::aglina(b, u),
        "chess_char_6_03_a" => t6::yu(b, u),
        "chess_char_6_10_a" => t6::nymph(b, u),
        "chess_char_6_14_a" => t6::lumen(b, u),
        "chess_char_6_15_a" => t6::qiubai(b, u),
        "chess_char_6_17_a" => t6::nearl2(b, u),
        "chess_char_5_13_a" => ghost2::ghost2(b, u),
        // 凛御银灰 (batch_d/svash2.rs; his non-default S2 runs the generic spec, content/generic.rs)
        "chess_char_5_14_a" => svash2::svash2(b, u),
        "chess_char_6_01_a" => lemuen::lemuen(b, u),
        "chess_char_6_11_a" => mlyss::mlyss(b, u),
        _ => return None,
    })
}

// ---------------------------------------------------------------------------------------------------------------
// shared helpers (tier5.js / tier6.js)

/// tier5 / tier6 num(v, d): numbers only (no string parsing)
pub fn num5(v: Option<&Value>, d: f64) -> f64 { v.and_then(|x| x.as_f64()).filter(|x| x.is_finite()).unwrap_or(d) }
/// tier5 talent(chess, i): the bb of the talent whose `index` is i
pub fn talent5(chess: &Value, i: i64) -> Value { talent_rec5(chess, i).and_then(|t| t.get("bb").cloned()).filter(|x| !x.is_null()).unwrap_or(Value::Object(Default::default())) }
pub fn talent_rec5(chess: &Value, i: i64) -> Option<Value> { chess.get("talents").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|t| t.is_object() && t.get("index").and_then(|x| x.as_i64()) == Some(i)).cloned()) }
/// tier5 traitBb(chess)
pub fn trait_bb5(chess: &Value) -> Value { chess.get("trait").and_then(|t| t.get("bb")).filter(|x| !x.is_null()).cloned().unwrap_or(Value::Object(Default::default())) }
/// tier5 mods(m): drop zero / non-finite entries
pub fn mods5(m: &[(&str, f64)]) -> Mods { m.iter().filter(|(_, v)| v.is_finite() && *v != 0.0).map(|(k, v)| (k.to_string(), *v)).collect() }
pub fn grid_v(v: Option<&Value>) -> Option<Grid> { v.and_then(|g| g.as_array()).map(|a| a.iter().map(|p| (p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0))).collect()) }
/// tier5 skillGrid(chess, def): def.skill.rangeGrid ?? chess.skill.rangeGrid
pub fn skill_grid5(b: &Battle, u: UId, chess: &Value) -> Option<Grid> {
    grid_v(b.units[u].def.op().v.get("skill").and_then(|s| s.get("rangeGrid")).filter(|x| !x.is_null())).or_else(|| grid_v(chess.get("skill").and_then(|s| s.get("rangeGrid")).filter(|x| !x.is_null())))
}
/// tier5 selectedId(chess, def)
pub fn selected5(b: &Battle, u: UId, chess: &Value) -> Option<String> {
    chess.get("skill").and_then(|s| s.get("skillId")).and_then(|x| x.as_str()).map(|s| s.to_string()).or_else(|| b.units[u].def.op().skill.as_ref().map(|s| s.id.clone()))
}
/// tier5 on(u)
pub fn on5(b: &Battle, u: UId) -> bool { let x = &b.units[u]; x.alive && x.deployed && !x.removed }
/// tier6 live(u)
pub fn live(b: &Battle, u: UId) -> bool { let x = &b.units[u]; x.alive && x.deployed && !x.removed && !x.hidden }
/// tier5 whileOn(battle, unit, sec, fn)
pub fn while_on(b: &mut Battle, unit: UId, sec: f64, f: Rc<dyn Fn(&mut Battle)>) {
    b.every(sec, Rc::new(move |bt: &mut Battle, _s| { if on5(bt, unit) { f(bt); } }), Owner::Unit(unit), false);
}
/// tier6 aura(battle, unit, period, fn)
pub fn aura6(b: &mut Battle, unit: UId, period: f64, f: Rc<dyn Fn(&mut Battle)>) {
    b.every(period, Rc::new(move |bt: &mut Battle, _s| { if live(bt, unit) { f(bt); } }), Owner::Unit(unit), false);
}
/// tier5 permBuff(battle, unit, key, m)
pub fn perm_buff(b: &mut Battle, unit: UId, key: &str, m: Mods) { if m.is_empty() { return; } let mut bs = BuffSpec::new(key); bs.mods = Some(m); bs.persist = true; bs.allow_dead = true; b.add_buff(unit, bs); }
/// tier5 batPct(sec, chess)
pub fn bat_pct5(sec: Option<&Value>, chess: &Value) -> f64 {
    let b = { let b = num5(chess.get("stats").and_then(|s| s.get("bat")), 1.0); if b == 0.0 || b.is_nan() { 1.0 } else { b } };
    let v = num5(sec, 0.0) / b;
    if v != 0.0 && !v.is_nan() { crate::jsmath::max(-0.9, v) } else { 0.0 }
}
/// tier5 isOp(u)
pub fn is_op(b: &Battle, u: UId) -> bool { b.units[u].kind == Kind::Op }
/// the selected skill's blackboard (`bb` of the kit function)
pub fn sel_bb(b: &Battle, u: UId) -> Value { Value::Object(b.units[u].def.op().skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default()) }
/// tier6 tbb(def, i): def.talents[i].bb (by array position)
pub fn tbb(b: &Battle, u: UId, i: usize) -> Value { Value::Object(b.units[u].def.op().talents.get(i).map(|t| t.bb.clone()).unwrap_or_default()) }
/// tier6 def.traitBb
pub fn def_tb(b: &Battle, u: UId) -> Value { Value::Object(b.units[u].def.op().trait_bb.clone()) }
/// tier6 onDefaultSkill(chess)
pub fn on_default_skill(chess: &Value) -> bool {
    let d = chess.get("skills").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|s| s.is_object() && crate::jsv::truthy(s.get("isDefault"))).cloned());
    let sk = chess.get("skill").filter(|x| !x.is_null());
    match (d, sk) { (None, _) | (_, None) => true, (Some(d), Some(s)) => d.get("skillId") == s.get("skillId") }
}
/// tier6 selectedSkill(chess, def)
pub fn selected6(b: &Battle, u: UId, chess: &Value) -> Option<String> { selected5(b, u, chess) }
/// whether the unit's skill is active
pub fn sk_active(b: &Battle, u: UId) -> bool { b.units[u].skill.as_ref().map(|s| s.active).unwrap_or(false) }
pub fn rule_fly() -> crate::sim::queries::TargetRule { crate::sim::queries::TargetRule { can_hit_fly: true, ..Default::default() } }
/// battle.enemiesInKeys(unit.rangeKeys, unit, { canHitFly: true })
pub fn enemies_in_range_any(b: &mut Battle, u: UId) -> Vec<UId> { let keys = b.units[u].range_keys.clone(); b.enemies_in_keys(&keys, Some(u), Some(rule_fly())) }
/// a buff spec with a key, a duration and mods
pub fn timed(key: &str, dur: f64, mods: Mods) -> BuffSpec { let mut bs = BuffSpec::new(key); bs.duration = Some(dur); bs.mods = Some(mods); bs }
