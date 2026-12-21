//! Operator kits, batch c (ported in parallel; registered through kit_for below so the batches never touch mod.rs).
//! k1: kits/ops chess_char_1_* (tier1 / tier6 helpers), k2: chess_char_2_* (tier1 / tier2), k3: chess_char_3_* (tier3),
//! k4: chess_char_4_* (tier4).
#![allow(unused_imports)]
pub mod k1;
pub mod k2;
pub mod k3;
pub mod k4;

use crate::sim::content::Kit;
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::Value;
use std::rc::Rc;

/// the kit for `key` when this batch has it
pub fn kit_for(b: &mut Battle, u: UId, key: &str) -> Option<Kit> {
    Some(match key {
        "chess_char_1_02_a" => k1::yak(b, u),
        "chess_char_1_04_a" => k1::udflow(b, u),
        "chess_char_1_15_a" => k1::pithst(b, u),
        "chess_char_1_18_a" => k1::utage(b, u),
        "chess_char_2_05_a" => k2::harold(b, u),
        "chess_char_2_11_a" => k2::kazema(b, u),
        "chess_char_2_19_a" => k2::tinman(b, u),
        "chess_char_3_03_a" => k3::swire(b, u),
        "chess_char_3_05_a" => k3::skadi(b, u),
        "chess_char_3_12_a" => k3::blemsh(b, u),
        "chess_char_3_14_a" => k3::slbell(b, u),
        "chess_char_3_16_a" => k3::snakek(b, u),
        "chess_char_3_18_a" => k3::vulpis(b, u),
        "chess_char_3_20_a" => k3::kjera(b, u),
        "chess_char_4_08_a" => k4::rosesa(b, u),
        "chess_char_4_09_a" => k4::mizuki(b, u),
        "chess_char_4_13_a" => k4::gnosis(b, u),
        "chess_char_4_25_a" => k4::cetsyr(b, u),
        _ => return None,
    })
}

// ---------------------------------------------------------------------------------------------------------------- shared

/// the selected skill's blackboard (content/index.js `bb = def.skill?.bb ?? {}`)
pub fn sel_bb(b: &Battle, u: UId) -> Value { Value::Object(b.units[u].def.op().skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default()) }
/// tier3 / tier6 num(v, d): finite numbers only
pub fn n3(v: Option<&Value>, d: f64) -> f64 { match v { Some(Value::Number(n)) => n.as_f64().filter(|x| x.is_finite()).unwrap_or(d), _ => d } }
/// tier4 num(v, d): finite numbers, or a non-empty string that converts to one (no trim: `+v`)
pub fn n4(v: Option<&Value>, d: f64) -> f64 {
    match v {
        Some(Value::Number(n)) => n.as_f64().filter(|x| x.is_finite()).unwrap_or(d),
        Some(Value::String(s)) if !s.is_empty() => { let t = s.trim(); let x = if t.is_empty() { 0.0 } else { t.parse::<f64>().unwrap_or(f64::NAN) }; if x.is_finite() { x } else { d } }
        _ => d,
    }
}
/// tier3 talentBb(d, i) / tier4 tbb(def, i) / tier6 tbb(def, i): the normalised def's talent i blackboard
pub fn tbb(b: &Battle, u: UId, i: usize) -> Value { Value::Object(b.units[u].def.op().talents.get(i).map(|t| t.bb.clone()).unwrap_or_default()) }
/// tier3 traitBb(d) / tier4 def.traitBb
pub fn trait_bb_def(b: &Battle, u: UId) -> Value { Value::Object(b.units[u].def.op().trait_bb.clone()) }
/// tier3 alive(u): alive and deployed
pub fn alive3(b: &Battle, u: UId) -> bool { b.units[u].alive && b.units[u].deployed }
/// a skill active (any kind)
pub fn skill_on(b: &Battle, u: UId) -> bool { b.units[u].skill.as_ref().map(|s| s.active).unwrap_or(false) }
/// a JS Map-like key → (string) for unit mem
pub fn mem_f(b: &Battle, u: UId, k: &str) -> Option<f64> { b.units[u].mem.get(k).and_then(|x| x.as_f64()) }
/// tier3 whileTrue(battle, unit, key, cond, mods): the buff present exactly while cond() holds (checked every tick)
pub fn while_true(b: &mut Battle, unit: UId, key: &'static str, cond: Rc<dyn Fn(&mut Battle) -> bool>, mods: Mods) {
    b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
        let on = alive3(bt, unit) && cond(bt);
        let has = bt.units[unit].find_buff(key).is_some();
        if on && !has { let mut bs = BuffSpec::new(key); bs.mods = Some(mods.clone()); bt.add_buff(unit, bs); }
        else if !on && has { bt.remove_buff_key(unit, key); }
    }), 0.0, Owner::Unit(unit), false);
}
/// the selected skill id must be one this batch ported (others are todo)
pub fn need_skill(b: &Battle, u: UId, name: &str, ok: &[&str]) -> Option<String> {
    let sid = super::selected_skill_id(b, u);
    if !sid.as_deref().map(|s| ok.contains(&s)).unwrap_or(false) { todo!("{} skill {:?}", name, sid); }
    sid
}
