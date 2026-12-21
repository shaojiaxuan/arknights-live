//! Operator kits, batch b (ported in parallel; registered through kit_for below so the batches never touch mod.rs).
//! The kits live one file each under batch_b/; the helpers they share (tier1.js / version.js / tier6.js pieces the
//! engine port has no copy of) are here.
#![allow(unused_imports)]
use crate::sim::content::Kit;
use crate::sim::defs::Grid;
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::status::ValMods;
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use std::rc::Rc;

pub mod zumama;
pub mod hodrer;
pub mod aurora;
pub mod acrbot;
pub mod alga;
pub mod buildr;
pub mod nothin;
pub mod taraxa;
pub mod turdus;
pub mod ju;
pub mod robrta;
pub mod haruka;
pub mod tocka;
pub mod closur;
pub mod mcnist;
pub mod clemnt;
pub mod skadi2;

/// the kit for `key` when this batch has it
pub fn kit_for(b: &mut Battle, u: UId, key: &str) -> Option<Kit> {
    Some(match key {
        "char_416_zumama" => zumama::zumama(b, u),
        "char_4088_hodrer" => hodrer::hodrer(b, u),
        "char_422_aurora" => aurora::aurora(b, u),
        "char_618_acrbot" => acrbot::acrbot(b, u),
        "char_4245_alga" => alga::alga(b, u),
        "char_488_buildr" => buildr::buildr(b, u),
        "char_455_nothin" => nothin::nothin(b, u),
        "char_4222_taraxa" => taraxa::taraxa(b, u),
        "char_4224_turdus" => turdus::turdus(b, u),
        "char_4221_ju" => ju::ju(b, u),
        "char_484_robrta" => robrta::robrta(b, u),
        "char_4202_haruka" => haruka::haruka(b, u),
        "char_4244_tocka" => tocka::tocka(b, u),
        "char_4228_closur" => closur::closur(b, u),
        "char_4231_clemnt" => clemnt::clemnt(b, u),
        "chess_char_6_04_a" => skadi2::skadi2(b, u),
        "char_4230_mcnist" => mcnist::mcnist(b, u),
        _ => return None,
    })
}

/// `!!(u.skill && u.skill.active && u.skill.id === id)`
pub fn skill_on(b: &Battle, u: UId, id: &str) -> bool { b.units[u].skill.as_ref().map(|s| s.active && s.id == id).unwrap_or(false) }
/// `unit.skill?.id`
pub fn skill_id(b: &Battle, u: UId) -> Option<String> { b.units[u].skill.as_ref().map(|s| s.id.clone()) }
/// Battle.allySelectable(a, by)
pub fn ally_selectable(b: &mut Battle, a: UId, by: UId) -> bool { a == by || !b.units[a].s().flags.has("isolated") }
/// tier1.js alliesInGridOf(battle, unit, grid): deployed allies (no devices, not hidden, not 孤立) on `grid` (none ⇒ the current range)
pub fn allies_in_grid_of(b: &mut Battle, unit: UId, grid: Option<&Grid>) -> Vec<UId> {
    let keys = match grid { Some(g) => crate::sim::queries::absolute_range_keys(g, b.units[unit].tile_r, b.units[unit].tile_c, b.units[unit].dir, 0.0), None => b.units[unit].range_keys.clone() };
    let list = b.ally_units.clone();
    let mut out = vec![];
    for a in list {
        { let x = &b.units[a]; if !x.alive || !x.deployed || x.hidden || x.kind == Kind::Device || !keys.contains(&(x.tile_r * COLS + x.tile_c)) { continue; } }
        if ally_selectable(b, a, unit) { out.push(a); }
    }
    out
}
/// tier1.js protectMods(v)
pub fn protect_mods() -> ValMods { Rc::new(|v: Option<f64>| { let v = v.unwrap_or(0.0); Some(vec![("physTakenMul".into(), 1.0 - v), ("artsTakenMul".into(), 1.0 - v)]) }) }
/// tier1.js holdProtect(battle, target, value, duration, source)
pub fn hold_protect(b: &mut Battle, target: UId, value: f64, duration: f64, source: Option<UId>) {
    if value > 0.0 { b.apply_strongest(target, "protect", duration, value, protect_mods(), source); }
}
/// tier1.js toggleBuff(battle, unit, key, cond, mods, extra): mods may be null, extra.flags a flag set
pub fn toggle_buff_x(b: &mut Battle, unit: UId, key: &'static str, cond: Rc<dyn Fn(&mut Battle, UId) -> bool>, mods: Option<Mods>, flags: Option<Flags>) {
    let check: Rc<dyn Fn(&mut Battle)> = Rc::new(move |bt: &mut Battle| {
        let want = super::up(bt, unit) && cond(bt, unit);
        let has = bt.units[unit].find_buff(key).is_some();
        if want && !has { let mut bs = BuffSpec::new(key); bs.mods = mods.clone(); bs.flags = flags; bs.tags = vec!["talent".into()]; bt.add_buff(unit, bs); }
        else if !want && has { bt.remove_buff_key(unit, key); }
    });
    let c1 = check.clone(); b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| c1(bt)), 0.0, Owner::Unit(unit), false);
    let c2 = check.clone(); b.on("battleStart", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| c2(bt)), 0.0, Owner::Unit(unit), false);
    let c3 = check; b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) && bt.started { c3(bt); } }), 0.0, Owner::Unit(unit), false);
}
/// Battle.forceAttack(u, targets, { noAmmo }): an attack with the current profile; true when one was made
pub fn force_attack(b: &mut Battle, u: UId, targets: Option<Vec<UId>>, no_ammo: bool) -> bool {
    if !b.units[u].alive || b.units[u].profile.is_none() { return false; }
    let prof = crate::sim::ai::effective_profile(b, u);
    let t = match targets { Some(t) => t, None => crate::sim::ai::acquire_targets(b, u, &prof) };
    if t.is_empty() { return false; }
    let n0 = b.units[u].ustats.attacks;
    crate::sim::ai::perform_attack(b, u, &prof, t, no_ammo);
    b.units[u].ustats.attacks > n0
}
/// the talent of data index `i` in a talent list ({} when absent): op-zumama.js talentAt
pub fn talent_at_index(list: Option<&serde_json::Value>, i: i64) -> serde_json::Value {
    list.and_then(|x| x.as_array()).and_then(|a| a.iter().find(|t| t.is_object() && t.get("index").and_then(|x| x.as_i64()) == Some(i)).cloned())
        .and_then(|t| t.get("bb").cloned()).unwrap_or(serde_json::Value::Object(Default::default()))
}
/// tier1.js installAura(battle, unit, { key, select, mods: (a) => …, value, interval }) with a function `mods`
pub fn install_aura_fn(b: &mut Battle, unit: UId, key: &'static str, value: f64, interval: f64, select: Rc<dyn Fn(&mut Battle, UId) -> bool>, mods: Rc<dyn Fn(&mut Battle, UId) -> Mods>) {
    b.every(interval, Rc::new(move |bt: &mut Battle, _s: &crate::sim::hooks::SchedRef| {
        if !super::up(bt, unit) { return; }
        for a in super::allies_for(bt, unit) {
            if !select(bt, a) { continue; }
            if let Some(cur) = bt.units[a].find_buff(key) {
                let c = cur.borrow();
                if c.source != Some(unit) && c.data.get("v").and_then(|x| x.as_f64()).unwrap_or(0.0) > value && c.time_left > 0.05 { continue; }
            }
            let m = mods(bt, a);
            let mut bs = BuffSpec::new(key); bs.duration = Some(interval + 0.1); bs.mods = Some(m); bs.source = Some(unit);
            bs.data.insert("v".into(), value.into()); bs.tags = vec!["aura".into()];
            bt.add_buff(a, bs);
        }
    }), Owner::Unit(unit), true);
}
/// a Vec of (key, value) mods
pub fn mods(list: &[(&str, f64)]) -> Mods { list.iter().map(|(k, v)| (k.to_string(), *v)).collect() }
/// a grid from a JSON [[r, c], …]
pub fn grid_of_json(v: Option<&serde_json::Value>) -> Option<Grid> {
    v.and_then(|x| x.as_array()).map(|a| a.iter().map(|p| (p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0))).collect())
}
