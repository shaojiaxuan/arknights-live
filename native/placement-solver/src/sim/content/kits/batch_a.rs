//! Operator kits, batch a (ported in parallel; registered through kit_for below so the batches never touch mod.rs).
//! Each kit ports the skill its bot loadouts select; any other selected skill is todo. The kits live in submodules:
//! ver (ver-bluep / ver-cuttle / ver-astesi / ver-sidero / ver-highmo), guards (op-helage / op-demetr / op-judge /
//! op-headb2 / op-irene), specials (op-lmlee / op-weedy / op-ironmn / op-cqbw), supports (op-cgbird / op-slent2 / op-jesca2).
#![allow(unused_imports)]
use crate::sim::attack::{DamageInfo, DmgOpts};
use crate::sim::content::Kit;
use crate::sim::defs::Grid;
use crate::sim::queries::TargetRule;
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::Value;
use std::rc::Rc;

mod ver;
mod guards;
mod specials;
mod supports;

/// the kit for `key` when this batch has it
pub fn kit_for(b: &mut Battle, u: UId, key: &str) -> Option<Kit> {
    Some(match key {
        "char_129_bluep" => ver::bluep(b, u),
        "char_218_cuttle" => ver::cuttle(b, u),
        "char_274_astesi" => ver::astesi(b, u),
        "char_333_sidero" => ver::sidero(b, u),
        "char_4066_highmo" => ver::highmo(b, u),
        "char_188_helage" => guards::helage(b, u),
        "char_4037_demetr" => guards::demetr(b, u),
        "char_4065_judge" => guards::judge(b, u),
        "char_1051_headb2" => guards::headb2(b, u),
        "char_4009_irene" => guards::irene(b, u),
        "char_322_lmlee" => specials::lmlee(b, u),
        "char_400_weedy" => specials::weedy(b, u),
        "char_4072_ironmn" => specials::ironmn(b, u),
        "char_113_cqbw" => specials::cqbw(b, u),
        "char_179_cgbird" => supports::cgbird(b, u),
        "char_1031_slent2" => supports::slent2(b, u),
        "char_1034_jesca2" => supports::jesca2(b, u),
        _ => return None,
    })
}

// ---------------------------------------------------------------- shared helpers
/// { canHitFly: true }
fn any() -> TargetRule { TargetRule { can_hit_fly: true, ..Default::default() } }
/// { canHitFly: false }
fn ground() -> TargetRule { TargetRule { can_hit_fly: false, ..Default::default() } }
/// bbOf(chess, id): skillRec(chess, id)?.bb ?? {}
fn bb_of(chess: &Value, id: &str) -> Value { super::rec_bb(super::skill_rec(chess, id).as_ref()) }
/// talentAt(chess, i)?.bb ?? {}: the talent of data index `i` (module parts with a new index included)
fn talent_at(chess: &Value, i: i64) -> Value {
    chess.get("talents").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|t| t.is_object() && t.get("index").and_then(|x| x.as_i64()) == Some(i)).cloned())
        .and_then(|t| t.get("bb").cloned()).unwrap_or(Value::Object(Default::default()))
}
/// a relative grid of a record field ([[r, c], …]); None when absent / not an array
fn grid_val(v: Option<&Value>) -> Option<Grid> {
    v.and_then(|x| x.as_array()).map(|a| a.iter().map(|p| (p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0))).collect())
}
fn grid_lit(g: &[(i32, i32)]) -> Grid { g.iter().map(|&(r, c)| (r as f64, c as f64)).collect() }
/// unit.skill?.active && unit.skill.id === id
fn sk_on(b: &Battle, u: UId, id: &str) -> bool { b.units[u].skill.as_ref().map(|s| s.active && s.id == id).unwrap_or(false) }
fn sk_active(b: &Battle, u: UId) -> bool { b.units[u].skill.as_ref().map(|s| s.active).unwrap_or(false) }
/// attack.js isHpLoss(dmg)
fn hp_loss(d: &DamageInfo) -> bool { d.tags.iter().any(|t| t == "hpLoss") }
/// Battle.allySelectable(a, by)
fn ally_selectable(b: &mut Battle, a: UId, by: UId) -> bool { a == by || !b.units[a].s().flags.has("isolated") }
/// Battle.alliesInGrid(unit): the deployed allies (no devices) on the unit's current range tiles, never a 孤立 one
fn allies_in_grid(b: &mut Battle, unit: UId) -> Vec<UId> {
    let keys = b.units[unit].range_keys.clone();
    let list: Vec<UId> = b.ally_units.iter().copied().filter(|&a| { let x = &b.units[a]; x.alive && x.deployed && !x.hidden && x.kind != Kind::Device && keys.contains(&(x.tile_r * crate::sim::COLS + x.tile_c)) }).collect();
    list.into_iter().filter(|&a| ally_selectable(b, a, unit)).collect()
}
/// tier1.js protectMods(v)
fn protect_mods() -> crate::sim::status::ValMods { Rc::new(|v: Option<f64>| { let v = v.unwrap_or(0.0); Some(vec![("physTakenMul".into(), 1.0 - v), ("artsTakenMul".into(), 1.0 - v)]) }) }
/// tier1.js holdProtect(battle, target, value, duration, source)
fn hold_protect(b: &mut Battle, target: UId, value: f64, duration: f64, source: Option<UId>) {
    if value > 0.0 { b.apply_strongest(target, "protect", duration, value, protect_mods(), source); }
}
/// legacy dealDamage(source, target, { …, sourceless: true }): 无来源 (hooks see no source), credited to `src`
fn deal_sourceless(b: &mut Battle, src: UId, target: UId, d: DmgOpts) -> f64 {
    { let t = &b.units[target]; if !t.alive || t.removed || t.hidden || !t.deployed { return 0.0; } }
    let dmg = Rc::new(std::cell::RefCell::new(crate::sim::attack::make_damage_info(&DmgOpts { sourceless: true, ..d })));
    b.resolve_damage(None, Some(src), target, dmg)
}
/// tier1.js once(battle, key, fn)
fn once(b: &mut Battle, key: &'static str, f: impl FnOnce(&mut Battle)) {
    if b.ext.contains_key(key) { return; }
    b.ext.insert(key, Rc::new(()));
    f(b);
}
// 铁钳号·原型机's kit (specials.rs) registers the ally targets (Battle::set_ally_target); a kit's selector reads them with
// Battle::ally_targets_in_keys / ally_targets_in_radius
