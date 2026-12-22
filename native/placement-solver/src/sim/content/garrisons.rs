//! server/sim/content/garrisons/battle.js (+ regulation.js installers): IN_BATTLE 特质 instances per operator, grouped
//! by effectKey and dispatched to the installers, the hit modifiers (弱点伤害 …) and the layer readers. Ported: the
//! instance / payload bookkeeping, GAIN_BUFF, attr_common_global_buff, 弱点伤害 (act1autochess_gar_eff_chaos) and the
//! no-op keys; every other installer is a todo.
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::Value;
use std::rc::Rc;
use std::cell::Cell;

fn num(v: Option<&Value>, d: f64) -> f64 { super::kits::num(v, d) }

#[allow(dead_code)]
struct It { grant_stack: Cell<f64>, cap_base: Cell<f64>, cap_factor: Cell<f64>, cap_add: Cell<f64>, stack_applied: Cell<bool>, unit: UId, gid: String, key: String, bb: Value, bb_str: Value, payload: bool, desc: String, cap: Cell<f64>, cap_key: String, cnt: Cell<f64>, whole_used: Cell<f64>, k: Cell<f64>, aura_ready: Cell<bool>, aura: std::cell::RefCell<Vec<UId>> }
/// a read-only view of one IN_BATTLE instance (crate::layercap, the battle layer-cap calculator): its unit, garrison id,
/// effect key, blackboards, the cap as it stands now (after the stack-max raisers) and its cap key
#[derive(Clone, Debug)]
pub struct GarView { pub unit: UId, pub gid: String, pub key: String, pub bb: Value, pub bb_str: Value, pub payload: bool, pub desc: String, pub cap: f64, pub cap_key: String }
/// every instance of the battle (garrisons:all), as they stand now
pub fn view(b: &Battle) -> Vec<GarView> {
    b.ext.get("garrisons:all").and_then(|x| x.clone().downcast::<Vec<Rc<It>>>().ok()).map(|v| v.iter().map(|it| GarView {
        unit: it.unit, gid: it.gid.clone(), key: it.key.clone(), bb: it.bb.clone(), bb_str: it.bb_str.clone(), payload: it.payload, desc: it.desc.clone(), cap: it.cap.get(), cap_key: it.cap_key.clone(),
    }).collect()).unwrap_or_default()
}
fn bs<'a>(it: &'a It, k: &str) -> Option<&'a str> { it.bb_str.get(k).and_then(|x| x.as_str()) }
fn ids(s: Option<&str>) -> Vec<String> { s.unwrap_or("").split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect() }
fn on_field(b: &Battle, u: UId) -> bool { b.units[u].alive && b.units[u].deployed }
fn tier_of(b: &Battle, u: UId) -> f64 { if b.units[u].kind == Kind::Op { crate::jsmath::max(1.0, num(b.units[u].def.op().v.get("tier").or(b.units[u].def.op().raw.get("tier")), 1.0).floor()) } else { todo!("tierOf a non-operator") } }
fn row_mates(b: &Battle, u: UId) -> usize { let (o, r) = (b.units[u].owner_id.clone(), b.units[u].tile_r); b.ally_units.iter().filter(|&&a| b.units[a].kind == Kind::Op && b.units[a].owner_id == o && on_field(b, a) && b.units[a].tile_r == r).count() }
fn active_unit_bonds(b: &Battle, u: UId) -> Vec<String> { let pid = b.units[u].owner_id.clone().unwrap_or_default(); super::bonds::unit_bonds(b, u).into_iter().filter(|x| super::bonds::bond_active(b, &pid, x)).collect() }
fn condition_met(b: &Battle, it: &It) -> bool {
    let need = num(it.bb.get("check_count"), 0.0);
    match bs(it, "conditionkey") {
        Some("character_same_row") => row_mates(b, it.unit) as f64 >= need,
        Some("character_same_col") => { let (o, c) = (b.units[it.unit].owner_id.clone(), b.units[it.unit].tile_c); b.ally_units.iter().filter(|&&a| b.units[a].kind == Kind::Op && b.units[a].owner_id == o && on_field(b, a) && b.units[a].tile_c == c).count() as f64 >= need }
        _ => true,
    }
}
/// battle.js fireGain(battle, it)
fn fire_gain(b: &mut Battle, it: &It) -> f64 {
    if bs(it, "garrison_type") == Some("garrison_trigger_buff") { if !condition_met(b, it) { return 0.0; } run_child(b, it); return 0.0; }
    if !condition_met(b, it) { return 0.0; }
    let pid = b.units[it.unit].owner_id.clone().unwrap_or_default();
    let bonds = match bs(it, "bond_type") { Some("bond_self") => active_unit_bonds(b, it.unit), Some("bond_actived_maxstack") => super::bonds::top_active_bond(b, &pid).into_iter().collect(), _ => ids(bs(it, "bond_id")) };
    if bonds.is_empty() { return 0.0; }
    let mut n = match bs(it, "bond_add_type") {
        Some("by_charcount_samerow") => row_mates(b, it.unit) as f64 * num(it.bb.get("bond_add_count_multi"), num(it.bb.get("bond_add_count"), 1.0)),
        Some("by_charlevel") => tier_of(b, it.unit) * num(it.bb.get("bond_add_count"), 1.0),
        _ => num(it.bb.get("bond_add_count"), 0.0),
    } * it.grant_stack.get();
    let whole = bs(it, "bond_type") == Some("bond_actived_maxstack") && it.cap.get().is_finite();
    if whole { n = crate::jsmath::min(n.floor(), crate::jsmath::max(0.0, it.cap.get().floor() - it.whole_used.get())); if !(n > 0.0) { return 0.0; } }
    let added = super::bonds::gain_layers(b, &pid, &bonds, n, true, Some(it.unit), "garrison", if whole { f64::INFINITY } else { it.cap.get() }, if whole { None } else { Some(&it.cap_key) });
    if whole && added > 0.0 { it.whole_used.set(it.whole_used.get() + n); }
    added
}
/// stepsOf(battle, it): floor(Σ layers of the listed active bonds / divide_num)
fn steps_of(b: &Battle, it: &It) -> f64 {
    let div = crate::jsmath::max(1.0, num(it.bb.get("divide_num"), 1.0));
    let pid = b.units[it.unit].owner_id.clone().unwrap_or_default();
    let mut sum = 0.0;
    for bd in ids(bs(it, "bond_id")) { if super::bonds::bond_active(b, &pid, &bd) { sum += super::bonds::bond_layers(b, &pid, &bd); } }
    (sum / div).floor()
}
fn apply_reader(b: &mut Battle, it: &It) {
    let k = steps_of(b, it);
    if k == it.k.get() { return; }
    it.k.set(k);
    let key = format!("gar:{}", it.gid);
    if it.key == "act2autochess_gar_eff_attrByBond_add_onstart" {
        let tl = b.units[it.unit].find_buff(&key).map(|x| x.borrow().time_left);
        if let Some(tl) = tl { if tl > 0.0 { onstart_buff(b, it, tl); } }
        return;
    }
    if it.key != "act1autochess_gar_eff_attrByBond" { todo!("garrison reader {}", it.key); }
    if k > 0.0 {
        let n = |x: &str| num(it.bb.get(x), 0.0);
        let mut m = super::bonds::direct_mods(n("atk") * k, n("def") * k, n("max_hp") * k);
        if n("attack_speed") != 0.0 { m.push(("aspd".into(), n("attack_speed") * k)); }
        if n("hp_recovery_per_sec") != 0.0 { m.push(("hpRegen".into(), n("hp_recovery_per_sec") * k)); }
        if n("sp_recovery_per_sec") != 0.0 { m.push(("spRecoveryFlat".into(), n("sp_recovery_per_sec") * k)); }
        passive_buff(b, it.unit, &key, m);
    } else { b.remove_buff_key(it.unit, &key); }
}
/// battle.js onstartBuff(battle, it, duration): ATK / HP flat per step for `duration` s (replace)
fn onstart_buff(b: &mut Battle, it: &It, duration: f64) {
    let k = crate::jsmath::max(0.0, it.k.get());
    let key = format!("gar:{}", it.gid);
    if !(k > 0.0) || !(duration > 0.0) { b.remove_buff_key(it.unit, &key); return; }
    let mut bs = BuffSpec::new(&key); bs.duration = Some(duration); bs.refresh = Some(Refresh::Replace);
    bs.mods = Some(vec![("atkFlat".into(), num(it.bb.get("atk"), 0.0) * k), ("hpFlat".into(), num(it.bb.get("max_hp"), 0.0) * k)]);
    b.add_buff(it.unit, bs);
}
/// a stack-max raiser's reach as applyStackMax selects it (read only, for crate::layercap): (eligible = own fielded operators
/// that pass its bond filters, reached = those of them in its range now, range tiles)
pub fn stack_max_reach(b: &Battle, unit: UId, gid: &str) -> Option<(Vec<UId>, Vec<UId>, usize)> {
    let all = b.ext.get("garrisons:all").and_then(|x| x.clone().downcast::<Vec<Rc<It>>>().ok())?;
    let it = all.iter().find(|x| x.unit == unit && x.gid == gid)?;
    let global = scope_mode(it) == "global";
    let keys = if global { vec![] } else { range_key_set(b, it) };
    let need = ids(bs(it, "filter_bond_ids"));
    let by_self = num(it.bb.get("filter_bond_by_self"), 0.0) == 1.0;
    let mine = super::bonds::unit_bonds(b, it.unit);
    let owner = b.units[it.unit].owner_id.clone();
    let (mut eligible, mut reached) = (vec![], vec![]);
    for &t in &b.ally_units {
        if b.units[t].kind != Kind::Op || b.units[t].owner_id != owner || !on_field(b, t) { continue; }
        if by_self && t == it.unit { continue; }
        if by_self && !super::bonds::unit_bonds(b, t).iter().any(|x| mine.contains(x)) { continue; }
        if !need.is_empty() && !need.iter().any(|x| super::bonds::is_member(b, t, x)) { continue; }
        eligible.push(t);
        if global || on_keys(b, t, &keys) { reached.push(t); }
    }
    let n = if global { eligible.len() } else { keys.len() };
    Some((eligible, reached, n))
}
/// regulation.js applyStackMax(battle, it): raise the per-battle caps of the instances of the operators it reaches
fn apply_stack_max(b: &mut Battle, it: &It, all: &[Rc<It>]) {
    if it.stack_applied.get() { return; }
    it.stack_applied.set(true);
    let global = scope_mode(it) == "global";
    let keys = if global { vec![] } else { range_key_set(b, it) };
    let need = ids(bs(it, "filter_bond_ids"));
    let by_self = num(it.bb.get("filter_bond_by_self"), 0.0) == 1.0;
    let mine = super::bonds::unit_bonds(b, it.unit);
    let add = if it.bb.get("max_add").is_some() { num(it.bb.get("max_add"), 0.0) } else { 0.0 };
    let factor = if it.bb.get("max_factor").is_some() { num(it.bb.get("max_factor"), 0.0) } else { 0.0 };
    if add == 0.0 && factor == 0.0 { return; }
    let owner = b.units[it.unit].owner_id.clone();
    for i in 0..b.ally_units.len() {
        let t = b.ally_units[i];
        if b.units[t].kind != Kind::Op || b.units[t].owner_id != owner || !on_field(b, t) { continue; }
        if by_self && t == it.unit { continue; }
        let tb = super::bonds::unit_bonds(b, t);
        if by_self && !tb.iter().any(|x| mine.contains(x)) { continue; }
        // filter_bond_ids is ANY (_FilterBondId: the first listed bond the operator has, 调和 included via isMember)
        if !need.is_empty() && !need.iter().any(|x| super::bonds::is_member(b, t, x)) { continue; }
        if !global && !on_keys(b, t, &keys) { continue; }
        for inst in all {
            if inst.unit != t || !inst.cap.get().is_finite() { continue; }
            // (12-20 dev) the factor and add fields accumulate on the receiver: ceil(base × (1 + Σfactor)) + Σadd
            if inst.cap_base.get().is_nan() { inst.cap_base.set(inst.cap.get()); }
            if factor != 0.0 { inst.cap_factor.set(inst.cap_factor.get() + factor); }
            if add != 0.0 { inst.cap_add.set(inst.cap_add.get() + add); }
            let base = inst.cap_base.get();
            let scaled = if inst.cap_factor.get() != 0.0 && base > 0.0 { (base * (1.0 + inst.cap_factor.get()) - 1e-9).ceil() } else { base };
            inst.cap.set(crate::jsmath::max(0.0, scaled) + inst.cap_add.get());
        }
    }
}
/// regulation.js runChild(battle, parent): the child garrison of a trigger_buff parent, run once as a payload
fn run_child(b: &mut Battle, parent: &It) {
    let gid = match bs(parent, "garrison_trigger_buff_garrison_key") { Some(g) if !g.is_empty() => g.to_string(), _ => return };
    let g = match garrison_rec(b, &gid) { Some(g) => g, None => return };
    let key = g.get("effectKey").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let bb = g.get("bb").cloned().unwrap_or(Value::Object(Default::default()));
    let mx = num(bb.get("max_add_count_per_battle"), 0.0);
    let id = g.get("garrisonId").and_then(|x| x.as_str()).unwrap_or(&gid).to_string();
    let it = It { grant_stack: Cell::new(1.0), cap_base: Cell::new(f64::NAN), cap_factor: Cell::new(0.0), cap_add: Cell::new(0.0), stack_applied: Cell::new(false), unit: parent.unit, gid: id.clone(), key: key.clone(), bb, bb_str: g.get("bbStr").cloned().unwrap_or(Value::Object(Default::default())), payload: true,
        desc: g.get("desc").and_then(|x| x.as_str()).unwrap_or("").to_string(), cap: Cell::new(if mx > 0.0 { mx } else { f64::INFINITY }), cap_key: format!("gar:{}:{}", id, b.units[parent.unit].id),
        cnt: Cell::new(0.0), whole_used: Cell::new(0.0), k: Cell::new(-1.0), aura_ready: Cell::new(false), aura: Default::default() };
    match key.as_str() {
        "act3autochess_gar_effect_addsp_inrange" => {
            let sp = num(it.bb.get("sp"), 0.0);
            if !(sp > 0.0) { return; }
            let need = ids(bs(&it, "bond_id"));
            let global = scope_mode(&it) == "global";
            let keys = if global { vec![] } else { range_key_set(b, &it) };
            let owner = b.units[it.unit].owner_id.clone();
            let ts: Vec<UId> = b.ally_units.iter().copied().filter(|&t| b.units[t].kind == Kind::Op && b.units[t].owner_id == owner && on_field(b, t) && (global || on_keys(b, t, &keys))).collect();
            for t in ts {
                if !need.is_empty() && !need.iter().all(|x| super::bonds::is_member(b, t, x)) { continue; }
                if b.units[t].skill.as_ref().map(|s| !s.no_skill).unwrap_or(false) { b.skill_gain_sp(t, sp, "garrison", false, false); }
            }
        }
        "act3autochess_gar_effect_bondstackmax" => { let all = b.ext.get("garrisons:all").and_then(|x| x.clone().downcast::<Vec<Rc<It>>>().ok()).map(|v| (*v).clone()).unwrap_or_default(); apply_stack_max(b, &it, &all); }
        "act3autochess_gar_effect_minus_respawn" => run_minus_respawn(b, &it),
        "act3autochess_gar_effect_attrbybond_inrange" => snapshot_aura(b, &it),
        "act3autochess_gar_effect_switchcharinhand[trigger]" => { summon_from_bench(b, &it); }
        _ => {}
    }
}
/// regulation.js summonFromBench(battle, it): AutoChessMarkSwitchWithHand (_selectType RIGHT, _putType ORIGINAL) — the
/// knocked-out carrier leaves the battle (removed) and the highest-idx bench chess with every switch_bond_id (not yet a
/// unit) that can stand on the carrier's tile is created there; when none can, the carrier stays down
fn summon_from_bench(b: &mut Battle, it: &It) -> Option<UId> {
    let fell = it.unit;
    if b.units[fell].alive || b.units[fell].removed { return None; }
    let oid = b.units[fell].owner_id.clone();
    let pi = b.players.iter().position(|p| Some(&p.player_id) == oid.as_ref())?;
    let bench = match b.players[pi].input.get("bench").and_then(|x| x.as_array()).cloned() { Some(v) if !v.is_empty() => v, _ => return None };
    let need = ids(bs(it, "switch_bond_id"));
    let idx = |v: &Value| -> i32 { crate::jsmath::to_i32(crate::jsv::to_number(v.get("idx"))) };
    let mut picks: Vec<Value> = bench.into_iter().filter(|e| {
        if e.get("kind").and_then(|x| x.as_str()) != Some("chess") { return false; }
        let bonds: Vec<&str> = e.get("bonds").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
        if !need.is_empty() && !need.iter().all(|x| bonds.contains(&x.as_str())) { return false; }
        let uid = e.get("uid").and_then(|x| x.as_i64());
        !(uid.is_some() && b.ally_units.iter().any(|&a| b.units[a].uid == uid))
    }).collect();
    picks.sort_by(|a, c| idx(c).cmp(&idx(a)));
    let tile = (b.units[fell].tile_r, b.units[fell].tile_c);
    for e in picks {
        // isDown is false once removed: its body no longer holds the tile
        b.units[fell].removed = true;
        let chess_id = e.get("chessId").and_then(|x| x.as_str()).unwrap_or("").to_string();
        if !tile_placeable(b, pi, tile.0, tile.1, &chess_id) { b.units[fell].removed = false; continue; }
        let mut inp = e.clone();
        inp["row"] = tile.0.into(); inp["col"] = tile.1.into(); inp["abs"] = true.into();
        let u = match b.create_ally_from_input(pi, &inp) { Some(u) => u, None => { b.units[fell].removed = false; continue; } };
        if let Some(uid) = b.units[u].uid {
            if let Some(v) = b.mem.remove(&format!("_benchCuts:{}", uid)) { if v.is_array() { b.units[u].mem.insert("respawnCut".into(), v); } }
        }
        b.setup_unit(u);
        install_late(b, u);
        if !b.redeploy(u, true, Some(tile), false) { b.units[u].removed = true; b.units[fell].removed = false; continue; }
        return Some(u);
    }
    None
}
/// regulation.js chessRanged(battle, chessId): the record's position is RANGED
fn chess_ranged(b: &Battle, chess_id: &str) -> bool {
    let pre = format!("{}|", chess_id);
    b.data.raw.get("chess").and_then(|c| c.as_object()).and_then(|o| o.iter().find(|(k, _)| k.starts_with(&pre)).map(|(_, v)| v.get("position").and_then(|x| x.as_str()) == Some("RANGED"))).unwrap_or(false)
}
/// regulation.js tilePlaceable(battle, ps, r, c, chessId): own board, buildable for its position, no living unit, no body,
/// not reserved
fn tile_placeable(b: &Battle, pi: usize, r: i32, c: i32, chess_id: &str) -> bool {
    if !b.on_own_board(Some(pi), r, c) { return false; }
    if !b.grid.in_rect(r, c) || !b.grid.can_stand(r, c, chess_ranged(b, chess_id)) { return false; }
    if b.unit_at(r, c).is_some() || b.down_on(r, c, None) || b.is_reserved_tile(r, c) { return false; }
    true
}
/// regulation.js ursusTempExtra(battle, playerId): the extra temporary 【乌萨斯】 layers this player's on-field
/// ursusexbondcnt carriers add to the bond's kill grant (the max of the carriers, not the sum; `ex_bond_cnt[power]` when ≥ 6
/// distinct on-field 乌萨斯 charIds)
pub fn ursus_temp_extra(b: &Battle, pid: &str) -> f64 {
    let mut seen: Vec<String> = vec![];
    for &u in &b.ally_units {
        if b.units[u].owner_id.as_deref() != Some(pid) || b.units[u].kind != Kind::Op || !on_field(b, u) { continue; }
        if !super::bonds::unit_bonds(b, u).iter().any(|x| x == "ursusShip") { continue; }
        if let Some(c) = b.units[u].def.op().char_id.clone().filter(|c| !c.is_empty()) { if !seen.contains(&c) { seen.push(c); } }
    }
    let power = seen.len() >= 6;
    let mut best = 0.0;
    let all = b.ext.get("garrisons:all").and_then(|x| x.clone().downcast::<Vec<Rc<It>>>().ok());
    for it in all.iter().flat_map(|v| v.iter()) {
        if it.key != "act3autochess_gar_effect_ursusexbondcnt" { continue; }
        if b.units[it.unit].owner_id.as_deref() != Some(pid) || !on_field(b, it.unit) { continue; }
        let n = if power { num(it.bb.get("ex_bond_cnt[power]"), 0.0) } else { num(it.bb.get("ex_bond_cnt"), 0.0) };
        if n > best { best = n; }
    }
    best
}
/// regulation.js grantSwitchLayers(battle, it, unit): gainLike on the unit's own active bonds, capped per unit
fn grant_switch_layers(b: &mut Battle, it: &It, unit: UId) -> f64 {
    let bonds = active_unit_bonds(b, unit);
    let amt = if bs(it, "bond_add_type") == Some("by_charlevel") { tier_of(b, it.unit) * num(it.bb.get("bond_add_count"), 1.0) } else { num(it.bb.get("bond_add_count"), 0.0) };
    if bonds.is_empty() || !(amt > 0.0) { return 0.0; }
    let pid = b.units[it.unit].owner_id.clone().unwrap_or_default();
    let cap_key = format!("gar:{}:{}", it.gid, b.units[unit].id);
    super::bonds::gain_layers(b, &pid, &bonds, amt, true, Some(it.unit), "garrison", it.cap.get(), Some(&cap_key))
}
/// regulation.js bondSteps(battle, it): floor(Σ layers of the listed active bonds / denominator)
fn bond_steps(b: &Battle, it: &It) -> f64 {
    let div = crate::jsmath::max(1.0, num(it.bb.get("denominator"), 1.0));
    let pid = b.units[it.unit].owner_id.clone().unwrap_or_default();
    let mut sum = 0.0;
    for bd in ids(bs(it, "bond_id")) { if super::bonds::bond_active(b, &pid, &bd) { sum += super::bonds::bond_layers(b, &pid, &bd); } }
    (sum / div).floor()
}
/// regulation.js allyOpsInRange(battle, it): the carrier's player's operators on the field inside its garrison range
fn ally_ops_in_range(b: &Battle, it: &It) -> Vec<UId> {
    let global = scope_mode(it) == "global";
    let keys = if global { vec![] } else { range_key_set(b, it) };
    let owner = b.units[it.unit].owner_id.clone();
    b.ally_units.iter().copied().filter(|&t| b.units[t].kind == Kind::Op && b.units[t].owner_id == owner && on_field(b, t) && (global || on_keys(b, t, &keys))).collect()
}
/// regulation.js snapshotAura(battle, it): one snapshot of floor(layers / denominator) ASPD / ATK onto the operators already
/// in range for attr_duration s (the payload of act2autochess_gar_event_onstart: every deployment of the holder); steps of 0
/// apply nothing and clear nothing, and no layer listener rewrites it
fn snapshot_aura(b: &mut Battle, it: &It) {
    let steps = bond_steps(b, it);
    if !(steps > 0.0) { return; }
    let mut mods: Mods = vec![];
    let asb = num(it.bb.get("attack_speed_base"), 0.0);
    if asb != 0.0 { mods.push(("aspd".into(), asb * steps)); }
    let ab = num(it.bb.get("atk_base"), 0.0);
    if ab != 0.0 { for (k, v) in super::bonds::direct_mods(ab * steps, 0.0, 0.0) { if let Some(x) = mods.iter_mut().find(|m| m.0 == k) { x.1 = v; } else { mods.push((k, v)); } } }
    if mods.is_empty() { return; }
    let duration = num(it.bb.get("attr_duration"), 0.0);
    let key = format!("gar:{}:aura", it.gid);
    for t in ally_ops_in_range(b, it) {
        let mut bs = BuffSpec::new(&key); bs.duration = Some(duration); bs.refresh = Some(Refresh::Replace); bs.mods = Some(mods.clone());
        b.add_buff(t, bs);
    }
}
/// regulation.js applyRespawnCut(battle, u, cut): ratio → ×value of the remaining timer, else −value s
fn apply_respawn_cut(b: &mut Battle, u: UId, ratio: bool, value: f64) {
    let ra = b.units[u].respawn_at;
    if !ra.is_finite() { return; }
    b.units[u].respawn_at = if ratio { b.time + crate::jsmath::max(0.0, ra - b.time) * value } else { crate::jsmath::max(b.time, ra - value) };
}
fn cuts_of(v: Option<&Value>) -> Vec<(bool, f64)> { v.and_then(|x| x.as_array()).map(|a| a.iter().map(|c| (c[0].as_bool().unwrap_or(false), c[1].as_f64().unwrap_or(0.0))).collect()).unwrap_or_default() }
/// regulation.js ensureRespawnHook(battle): the pending cuts land on the next death
fn ensure_respawn_hook(b: &mut Battle) {
    if crate::jsv::truthy(b.mem.get("_garRespawnHook")) { return; }
    b.mem.insert("_garRespawnHook".into(), true.into());
    b.on("death", Rc::new(|bt: &mut Battle, c: &mut Ctx| {
        let u = match c.unit { Some(u) => u, None => return };
        if bt.units[u].side != Side::Ally || bt.units[u].kind != Kind::Op { return; }
        if let Some(v) = bt.units[u].mem.get("respawnCut").cloned() { if v.is_array() { for (r, x) in cuts_of(Some(&v)) { apply_respawn_cut(bt, u, r, x); } bt.units[u].mem.insert("respawnCut".into(), serde_json::json!([])); } }
        if let Some(uid) = bt.units[u].uid {
            let key = format!("_benchCuts:{}", uid);
            if let Some(v) = bt.mem.remove(&key) { for (r, x) in cuts_of(Some(&v)) { apply_respawn_cut(bt, u, r, x); } }
        }
    }), 0.0, Owner::None, false);
}
fn push_pending_cut(b: &mut Battle, u: UId, ratio: bool, value: f64) {
    let v = b.units[u].mem.entry("respawnCut".to_string()).or_insert(serde_json::json!([]));
    if let Some(a) = v.as_array_mut() { a.push(serde_json::json!([ratio, value])); }
}
/// regulation.js runMinusRespawn(battle, it)
fn run_minus_respawn(b: &mut Battle, it: &It) {
    ensure_respawn_hook(b);
    let ratio = num(it.bb.get("is_ratio"), 0.0) == 1.0;
    let value = if ratio { num(it.bb.get("remaining_respawn_time"), 1.0) } else { num(it.bb.get("remaining_respawn_time"), 0.0) };
    let host = it.unit;
    let oid = b.units[host].owner_id.clone();
    if num(it.bb.get("use_to_attackrange"), 0.0) == 1.0 {
        for t in b.ally_units.clone() {
            if b.units[t].kind != Kind::Op || b.units[t].owner_id != oid || t == host { continue; }
            if !in_garrison_range(b, it, t) { continue; }
            if on_field(b, t) { push_pending_cut(b, t, ratio, value); } else { apply_respawn_cut(b, t, ratio, value); }
        }
    }
    if num(it.bb.get("use_to_hand"), 0.0) == 1.0 {
        let bench = b.players.iter().find(|p| Some(&p.player_id) == oid.as_ref()).and_then(|p| p.input.get("bench").and_then(|x| x.as_array()).cloned()).unwrap_or_default();
        for e in bench {
            let uid = match e.get("uid").and_then(|x| x.as_i64()) { Some(x) => x, None => continue };
            match b.ally_units.iter().copied().find(|&x| b.units[x].uid == Some(uid)) {
                Some(u) if !on_field(b, u) => apply_respawn_cut(b, u, ratio, value),
                Some(u) => push_pending_cut(b, u, ratio, value),
                None => {
                    let key = format!("_benchCuts:{}", uid);
                    let v = b.mem.entry(key).or_insert(serde_json::json!([]));
                    if let Some(a) = v.as_array_mut() { a.push(serde_json::json!([ratio, value])); }
                }
            }
        }
    }
}
fn make_it(b: &Battle, u: UId, g: &Value, id: &str) -> It {
    let mx = num(g.get("bb").and_then(|bb| bb.get("max_add_count_per_battle")), 0.0);
    let cmd = num(b.units[u].mem.get("commandLayerCapBonus"), 0.0);
    let cap = if mx > 0.0 { mx + cmd } else { f64::INFINITY };
    // (12-20 dev makeInstance: _capBase = the data cap, _capAdd = the command bonus; percentage boosts scale the base only)
    It { grant_stack: Cell::new(1.0), cap_base: Cell::new(mx), cap_factor: Cell::new(0.0), cap_add: Cell::new(cmd), stack_applied: Cell::new(false), unit: u, gid: id.to_string(), key: g.get("effectKey").and_then(|x| x.as_str()).unwrap_or("").to_string(), bb: g.get("bb").cloned().unwrap_or(Value::Object(Default::default())),
        bb_str: g.get("bbStr").cloned().unwrap_or(Value::Object(Default::default())), payload: false, desc: g.get("desc").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        cap: Cell::new(cap), cap_key: format!("gar:{}:{}", id, b.units[u].id), cnt: Cell::new(0.0), whole_used: Cell::new(0.0), k: Cell::new(-1.0), aura_ready: Cell::new(false), aura: Default::default() }
}
// ---- regulation.js
const GRIDS: [(&str, &[(f64, f64)]); 7] = [
    ("0-1", &[(0.0, 0.0)]), ("1-1", &[(0.0, 0.0), (0.0, 1.0)]), ("1-5", &[(0.0, 1.0)]), ("x-5", &[(1.0, 0.0), (0.0, -1.0), (0.0, 0.0), (0.0, 1.0), (-1.0, 0.0)]),
    ("x-4", &[(-1.0, -1.0), (-1.0, 0.0), (-1.0, 1.0), (0.0, -1.0), (0.0, 0.0), (0.0, 1.0), (1.0, -1.0), (1.0, 0.0), (1.0, 1.0)]), ("b-4", &[(0.0, -1.0)]),
    ("x-1", &[(2.0, 0.0), (1.0, -1.0), (1.0, 0.0), (1.0, 1.0), (0.0, -2.0), (0.0, -1.0), (0.0, 0.0), (0.0, 1.0), (0.0, 2.0), (-1.0, -1.0), (-1.0, 0.0), (-1.0, 1.0), (-2.0, 0.0)]),
];
fn scope_mode(it: &It) -> &'static str {
    if num(it.bb.get("use_global_range"), 0.0) == 1.0 { return "global"; }
    if num(it.bb.get("use_attack_range"), 0.0) == 1.0 || num(it.bb.get("bond_use_char_range"), 0.0) == 1.0 { return "attack"; }
    if bs(it, "range_id").map(|x| !x.is_empty()).unwrap_or(false) { return "grid"; }
    if it.desc.contains("攻击范围") || num(it.bb.get("at_root"), 0.0) == 1.0 { return "attack"; }
    "none"
}
fn grid_excludes_self(it: &It) -> bool {
    if bs(it, "range_id") == Some("0-1") { return false; }
    if it.desc.contains("自身及周围") || it.desc.contains("自身及身前") { return false; }
    it.desc.contains("周围") || it.desc.contains("身前")
}
fn range_key_set(b: &Battle, it: &It) -> Vec<i32> {
    let u = &b.units[it.unit];
    match scope_mode(it) {
        "attack" => if !u.range_keys.is_empty() { u.range_keys.clone() } else { crate::sim::queries::absolute_range_keys(&u.range_grid, u.tile_r, u.tile_c, u.dir, 0.0) },
        "grid" => {
            let g = match GRIDS.iter().find(|(k, _)| Some(*k) == bs(it, "range_id")) { Some((_, g)) => g.to_vec(), None => return vec![] };
            let mut keys = crate::sim::queries::absolute_range_keys(&g, u.tile_r, u.tile_c, u.dir, 0.0);
            if grid_excludes_self(it) { let me = u.tile_r * crate::sim::COLS + u.tile_c; keys.retain(|&k| k != me); }
            keys
        }
        _ => vec![],
    }
}
/// support onKeys(target, keys)
fn on_keys(b: &Battle, t: UId, keys: &[i32]) -> bool {
    if b.units[t].side != Side::Ally { return super::kits::body_in_range(b, t, keys); }
    keys.contains(&(b.units[t].tile_r * crate::sim::COLS + b.units[t].tile_c))
}
fn in_garrison_range(b: &Battle, it: &It, t: UId) -> bool { scope_mode(it) == "global" || on_keys(b, t, &range_key_set(b, it)) }
/// regulation.js fireRow → gainLike(battle, it)
fn fire_row(b: &mut Battle, it: &It) -> f64 {
    if bs(it, "garrison_type") == Some("garrison_trigger_buff") { run_child(b, it); return 0.0; }
    let pid = b.units[it.unit].owner_id.clone().unwrap_or_default();
    let bonds = match bs(it, "bond_type") { Some("bond_self") => active_unit_bonds(b, it.unit), Some("bond_actived_maxstack") => super::bonds::top_active_bond(b, &pid).into_iter().collect(), Some("bond_allinrange") => vec![], _ => ids(bs(it, "bond_id")) };
    let amt = if bs(it, "bond_add_type") == Some("by_charlevel") { tier_of(b, it.unit) * num(it.bb.get("bond_add_count"), 1.0) } else { num(it.bb.get("bond_add_count"), 0.0) };
    if bonds.is_empty() || !(amt > 0.0) { return 0.0; }
    super::bonds::gain_layers(b, &pid, &bonds, amt, true, Some(it.unit), "garrison", it.cap.get(), Some(&it.cap_key))
}

/// regulation.js grantBondRange(battle, it): every other operator on bond_range_id (b-4: the tile behind; never the carrier)
/// gains on its own active bonds (gainLike)
/// the operators a bond_allinrange instance reaches: own fielded operators on its bond_range_id tiles (b-4: the one behind)
pub fn bond_range_units(b: &Battle, u: usize, rid: Option<&str>) -> Vec<usize> {
    let g = GRIDS.iter().find(|(k, _)| Some(*k) == rid).or_else(|| GRIDS.iter().find(|(k, _)| *k == "b-4")).map(|(_, g)| g.to_vec()).unwrap();
    let keys = { let x = &b.units[u]; crate::sim::queries::absolute_range_keys(&g, x.tile_r, x.tile_c, x.dir, 0.0) };
    let mut targets = vec![];
    for &t in &b.ally_units { if b.units[t].kind != Kind::Op || b.units[t].owner_id != b.units[u].owner_id || !on_field(b, t) || t == u { continue; } if on_keys(b, t, &keys) { targets.push(t); } }
    targets
}
fn grant_bond_range(b: &mut Battle, it: &It) -> f64 {
    let u = it.unit;
    let targets = bond_range_units(b, u, bs(it, "bond_range_id"));
    let amt = if bs(it, "bond_add_type") == Some("by_charlevel") { tier_of(b, u) * num(it.bb.get("bond_add_count"), 1.0) } else { num(it.bb.get("bond_add_count"), 0.0) };
    let pid = b.units[u].owner_id.clone().unwrap_or_default();
    let mut total = 0.0;
    for t in targets {
        let bonds = active_unit_bonds(b, t);
        if bonds.is_empty() || !(amt > 0.0) { continue; }
        total += super::bonds::gain_layers(b, &pid, &bonds, amt, true, Some(u), "garrison", it.cap.get(), Some(&it.cap_key));
    }
    total
}

/// battle.js farToothGrants() on version data: the garrison ids 远牙's (char_430_fartth) own traits grant (bbStr.give_garrison_id)
fn far_tooth_grants(b: &Battle) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let chess = match b.data.raw.get("chess").and_then(|x| x.as_object()) { Some(c) => c, None => return out };
    for c in chess.values() {
        if c.get("charId").and_then(|x| x.as_str()) != Some("char_430_fartth") { continue; }
        let gids = c.get("raw").and_then(|r| r.get("garrisonIds")).or(c.get("garrisonIds")).and_then(|x| x.as_array()).cloned().unwrap_or_default();
        for gid in gids.iter().filter_map(|x| x.as_str()) {
            if let Some(give) = garrison_rec(b, gid).and_then(|g| g.get("bbStr").and_then(|s| s.get("give_garrison_id")).and_then(|x| x.as_str()).map(|s| s.to_string())) {
                if !give.is_empty() && !out.contains(&give) { out.push(give); }
            }
        }
    }
    out
}
pub fn garrison_rec(b: &Battle, id: &str) -> Option<Value> {
    let g = b.data.raw.get("game")?.get("garrisons")?;
    match g { Value::Object(m) => m.get(id).cloned(), Value::Array(a) => a.iter().find(|x| x.get("garrisonId").and_then(|y| y.as_str()) == Some(id)).cloned(), _ => None }
}
fn garrison_ids(b: &Battle, u: UId) -> Vec<String> {
    let d = b.units[u].def.op();
    d.raw.get("garrisonIds").or(d.v.get("garrisonIds")).and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default()
}

const INSTALLER_TODO: [&str; 19] = [
    "act1autochess_gar_event_recoverhp_enemy_abflag_inrange", "",
    "", "act1autochess_gar_event_consume_ammo", "act1autochess_gar_event_enemy_abflag_inrange",
    "", "", "act1autochess_gar_event_addition_cnt",
    "", "act3autochess_gar_effect_switchhand_triggergar",
    "act3autochess_gar_effect_ursusexbondcnt", "", "",
    "", "", "act3autochess_gar_effect_block_eprecoverspeed_inrange",
    "act3autochess_gar_event_onstart_inrange",
    "act3autochess_gar_event_enemy_epbreak_inrange", "act1autochess_gar_eff_attack_enemy",
];
const READERS: [&str; 4] = ["act1autochess_gar_eff_attrByBond", "act1autochess_gar_eff_respawnTimeByBond", "act2autochess_gar_eff_attrByBond_add_onstart", "act2autochess_gar_eff_ab_damageScaleByBond"];

fn passive_buff(b: &mut Battle, u: UId, key: &str, mods: Mods) {
    let mut bs = BuffSpec::new(key); bs.mods = Some(mods); bs.persist = true; bs.allow_dead = true; bs.refresh = Some(Refresh::Replace);
    b.add_buff(u, bs);
}

pub fn install(b: &mut Battle) {
    let mut all: Vec<It> = vec![];
    let mut owned: Vec<(UId, String)> = vec![];
    for i in 0..b.ally_units.len() {
        let u = b.ally_units[i];
        if b.units[u].kind != Kind::Op { continue; }
        for gid in garrison_ids(b, u) {
            let g = match garrison_rec(b, &gid) { Some(g) => g, None => continue };
            if g.get("eventType").and_then(|x| x.as_str()) != Some("IN_BATTLE") { continue; }
            let id = g.get("garrisonId").and_then(|x| x.as_str()).unwrap_or(&gid).to_string();
            if owned.iter().any(|(x, y)| *x == u && *y == id) { continue; }
            owned.push((u, id.clone()));
            all.push(make_it(b, u, &g, &id));
        }
    }
    // ADD_BOND grants (before deployment: home tiles), over the operators' own instances
    let own_n = all.len();
    let mut merged: Vec<(UId, String, usize)> = vec![];
    for i in 0..own_n {
        let (unit, key, rune, give, desc, need) = { let it = &all[i]; let g = garrison_rec(b, &it.gid).unwrap_or(Value::Null);
            (it.unit, it.key.clone(), g.get("battleRuneKey").and_then(|x| x.as_str()).unwrap_or("").to_string(),
             it.bb_str.get("give_garrison_id").or(it.bb_str.get("give_garrion_id")).and_then(|x| x.as_str()).map(|s| s.to_string()), it.desc.clone(),
             it.bb_str.get("check_bond_id").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(|s| s.to_string())) };
        if key != "ADD_BOND" && rune != "give_garrion_to_front" { continue; }
        let g2 = match give.and_then(|id| garrison_rec(b, &id)) { Some(g) => g, None => continue };
        if g2.get("eventType").and_then(|x| x.as_str()) != Some("IN_BATTLE") { continue; }
        // grantTargets(battle, it)
        let ok = |b: &Battle, t: UId| need.as_ref().map(|n| super::bonds::is_member(b, t, n)).unwrap_or(true);
        let owner = b.units[unit].owner_id.clone();
        let ops: Vec<UId> = b.ally_units.iter().copied().filter(|&t| b.units[t].kind == Kind::Op && b.units[t].owner_id == owner && !b.units[t].removed).collect();
        let mut targets: Vec<UId> = vec![];
        if desc.contains("所有") { targets = ops.into_iter().filter(|&t| ok(b, t)).collect(); }
        else if desc.contains("同一行最右边") { todo!("ADD_BOND 同一行最右边"); }
        else {
            if desc.contains("自身和身前") && ok(b, unit) { targets.push(unit); }
            let (fr, fc) = crate::game::front_of(b.units[unit].home_r, b.units[unit].home_c, b.units[unit].dir);
            if let Some(f) = ops.into_iter().find(|&t| b.units[t].home_r == fr && b.units[t].home_c == fc) { if ok(b, f) { targets.push(f); } }
        }
        let id2 = g2.get("garrisonId").and_then(|x| x.as_str()).unwrap_or("").to_string();
        // SH_DEV_FIXES=garrison (upstream #1089, 296bcc21, §37.509): a unit owns its own copy of a garrison id once, plus one
        // copy per OTHER granter: a copy another unit grants is owned under `<gid>@<granter unit id>:<granter gid>` and caps
        // under `gar:<gid>:<unit id>@<granter unit id>`, so each granter's copy works with its own per-battle cap — two 华法琳
        // of one form facing one operator give it two garrison_143, two 阿米娅 two garrison_235, two elite 荒芜拉普兰德 every
        // 【叙拉古】 two garrison_145_a. A self-grant (荒芜拉普兰德 to itself) keeps the plain key and adds nothing over a copy
        // it already owns. Off = 0.4.1: one copy per (unit, gid), a second granter's dropped.
        let per_granter = crate::devfix::on(crate::devfix::GARRISON);
        let granter = all[i].gid.clone();
        // (12-20 dev) in 规程, same-tier front grants of a garrison_add_bond trait on one carrier merge into one instance with
        // one shared cap whose step is multiplied (grantStack); the earliest granter (lowest uid) is its grantedBy
        let merge = b.data.regulation_layers() && rune == "give_garrison_to_front" && g2.get("bbStr").and_then(|x| x.get("garrison_type")).and_then(|x| x.as_str()) == Some("garrison_add_bond");
        for t in targets {
            let from = if per_granter && t != unit { Some(unit) } else { None };
            let key = match from { Some(f) => format!("{}@{}:{}", id2, b.units[f].id, granter), None => id2.clone() };
            if owned.iter().any(|(x, y)| *x == t && *y == key) { continue; }
            owned.push((t, key));
            if merge && t != unit {
                if let Some(ex) = merged.iter().find(|(x, g, _)| *x == t && *g == id2).map(|m| m.2) {
                    all[ex].grant_stack.set(all[ex].grant_stack.get() + 1.0);
                    continue;
                }
                let it = make_it(b, t, &g2, &id2);
                merged.push((t, id2.clone(), all.len()));
                all.push(it);
                continue;
            }
            let mut it = make_it(b, t, &g2, &id2);
            if let Some(f) = from { it.cap_key = format!("{}@{}", it.cap_key, b.units[f].id); }
            all.push(it);
        }
    }
    mark_payloads(&mut all);
    // battle._garOwned (installLate reads it; set before the empty-board return: a later bench summon still installs)
    b.ext.insert("garrisons:owned", Rc::new(std::cell::RefCell::new(owned)));
    if all.is_empty() { return; }
    let all: Vec<Rc<It>> = all.into_iter().map(Rc::new).collect();
    b.ext.insert("garrisons:all", Rc::new(all.clone()));
    dispatch_installers(b, all);
}

/// battle.js markPayloads(list): per unit, the children of its trigger_buff parents and the event-keyed rows are payloads
fn mark_payloads(all: &mut [It]) {
    let units: Vec<UId> = { let mut v: Vec<UId> = vec![]; for it in all.iter() { if !v.contains(&it.unit) { v.push(it.unit); } } v };
    for u in units {
        let child: Vec<String> = all.iter().filter(|it| it.unit == u && it.bb_str.get("garrison_type").and_then(|x| x.as_str()) == Some("garrison_trigger_buff"))
            .filter_map(|it| it.bb_str.get("garrison_trigger_buff_garrison_key").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(|s| s.to_string())).collect();
        for it in all.iter_mut().filter(|it| it.unit == u) {
            let ek = it.bb_str.get("garrison_event_key").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false);
            let gt = it.bb_str.get("garrison_type").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false);
            if child.contains(&it.gid) || (ek && !gt) { it.payload = true; }
        }
    }
}

/// battle.js installLate(battle, unit): the IN_BATTLE traits of a unit that joined after the opening install (a bench
/// summon) — no ADD_BOND grants
pub fn install_late(b: &mut Battle, unit: UId) {
    if b.units[unit].kind != Kind::Op { return; }
    let owned = match b.ext.get("garrisons:owned").and_then(|x| x.clone().downcast::<std::cell::RefCell<Vec<(UId, String)>>>().ok()) { Some(o) => o, None => return };
    let mut fresh: Vec<It> = vec![];
    for gid in garrison_ids(b, unit) {
        let g = match garrison_rec(b, &gid) { Some(g) => g, None => continue };
        if g.get("eventType").and_then(|x| x.as_str()) != Some("IN_BATTLE") { continue; }
        let id = g.get("garrisonId").and_then(|x| x.as_str()).unwrap_or(&gid).to_string();
        if owned.borrow().iter().any(|(x, y)| *x == unit && *y == id) { continue; }
        owned.borrow_mut().push((unit, id.clone()));
        fresh.push(make_it(b, unit, &g, &id));
    }
    if fresh.is_empty() { return; }
    // markPayloads(the unit's instances): a unit that joins late has no earlier instance
    mark_payloads(&mut fresh);
    let fresh: Vec<Rc<It>> = fresh.into_iter().map(Rc::new).collect();
    let mut all = b.ext.get("garrisons:all").and_then(|x| x.clone().downcast::<Vec<Rc<It>>>().ok()).map(|v| (*v).clone()).unwrap_or_default();
    all.extend(fresh.iter().cloned());
    b.ext.insert("garrisons:all", Rc::new(all));
    dispatch_installers(b, fresh);
}

/// battle.js dispatchInstallers(battle, slice): the installers by effectKey (first-seen order), installHitMods, installReaders
fn dispatch_installers(b: &mut Battle, all: Vec<Rc<It>>) {
    if all.is_empty() { return; }
    // dispatchInstallers: by effectKey in first-seen order
    let mut keys: Vec<String> = vec![];
    for it in &all { if !keys.contains(&it.key) { keys.push(it.key.clone()); } }
    for k in &keys {
        let list: Vec<Rc<It>> = all.iter().filter(|it| &it.key == k).cloned().collect();
        match k.as_str() {
            "GAIN_BUFF" => for it in list {
                let mut m: Mods = vec![];
                if num(it.bb.get("atk"), 0.0) > 0.0 { m.push(("atkMul".into(), num(it.bb.get("atk"), 0.0))); }
                if num(it.bb.get("max_hp"), 0.0) > 0.0 { m.push(("hpMul".into(), num(it.bb.get("max_hp"), 0.0))); }
                if num(it.bb.get("def"), 0.0) > 0.0 { m.push(("defMul".into(), num(it.bb.get("def"), 0.0))); }
                passive_buff(b, it.unit, &format!("gar:{}", it.gid), m);
            },
            "attr_common_global_buff" => for it in list {
                let mut m: Mods = vec![];
                let sp = num(it.bb.get("sp_recovery_per_sec"), 0.0); if sp != 0.0 { m.push(("spRecoveryFlat".into(), sp)); }
                let (atk, hp) = (num(it.bb.get("atk"), 0.0), num(it.bb.get("max_hp"), 0.0));
                m.extend(super::bonds::direct_mods(atk, 0.0, hp));
                let a = num(it.bb.get("attack_speed"), 0.0); if a != 0.0 { m.push(("aspd".into(), a)); }
                passive_buff(b, it.unit, &format!("gar:{}", it.gid), m);
            },
            "act1autochess_gar_event_useskill" => {
                b.on("skillStart", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    let u = match c.unit { Some(u) => u, None => return };
                    for it in list.iter().filter(|it| it.unit == u) { fire_gain(bt, it); }
                }), 0.0, Owner::None, false);
            }
            "act1autochess_gar_event_selfkillenemy" => {
                b.on("kill", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    let (k, v) = match (c.killer, c.victim) { (Some(k), Some(v)) => (k, v), _ => return };
                    for it in list.iter().filter(|it| it.unit == k) {
                        let allies = it.desc.contains("我方干员");
                        if !(bt.units[v].side == Side::Enemy || (allies && bt.units[v].side == Side::Ally && bt.units[v].kind == Kind::Op)) { continue; }
                        it.cnt.set(it.cnt.get() + 1.0);
                        if it.cnt.get() % crate::jsmath::max(1.0, num(it.bb.get("check_cnt"), 1.0)) == 0.0 { fire_gain(bt, it); }
                    }
                }), 0.0, Owner::None, false);
            }
            "act3autochess_gar_effect_switchcharinhand[trigger]" => {
                let live: Vec<Rc<It>> = list.iter().filter(|it| !it.payload).cloned().collect();
                if !live.is_empty() {
                    b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                        if c.reason.as_deref() != Some("killed") { return; }
                        let u = match c.unit { Some(u) => u, None => return };
                        for it in live.iter().filter(|it| it.unit == u) { summon_from_bench(bt, it); }
                    }), 0.0, Owner::None, false);
                }
            }
            "act3autochess_gar_effect_ex_bond_cnt" => {
                // AutoChessAddCharacterExtraBondCnt on the buff owner: only that operator's own 卫戍 / 装备 gains grow
                // (+extra_cnt per gain while it is on the field; two carriers do not add onto the same gain)
                b.on("layerGain", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    let r = c.reason.as_deref().unwrap_or("");
                    if r != "garrison" && r != "item" { return; }
                    let src = match c.source { Some(s) => s, None => return };
                    let pid = c.extra.get("playerId").and_then(|x| x.as_str()).map(|s| s.to_string());
                    for it in list.iter() {
                        if src != it.unit { continue; }
                        if bt.units[it.unit].owner_id != pid || !on_field(bt, it.unit) { continue; }
                        c.amount += num(it.bb.get("extra_cnt"), 0.0);
                    }
                }), 0.0, Owner::None, false);
            }
            "act1autochess_gar_event_selfdead" => {
                // 归溟幽灵鲨 says 替身; 风丸 (garrison_124) says 傀儡
                let swaps: Vec<Rc<It>> = list.iter().filter(|it| it.desc.contains("替身") || it.desc.contains("傀儡")).cloned().collect();
                b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    if c.reason.as_deref() != Some("killed") { return; }
                    let u = match c.unit { Some(u) => u, None => return };
                    for it in list.iter().filter(|it| it.unit == u) { fire_gain(bt, it); }
                }), 0.0, Owner::None, false);
                // texts with 替身 / 傀儡: also every 替身 ⇄ 本体 switch (the dollkeeper's trait.doll, read every tick)
                if !swaps.is_empty() {
                    let seen: Rc<std::cell::RefCell<Vec<bool>>> = Rc::new(std::cell::RefCell::new(vec![false; swaps.len()]));
                    b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
                        for (i, it) in swaps.iter().enumerate() {
                            let u = it.unit;
                            let doll = crate::jsv::truthy(bt.units[u].mem.get(crate::sim::professions::TRAIT_DOLL));
                            if doll == seen.borrow()[i] { continue; }
                            seen.borrow_mut()[i] = doll;
                            if bt.units[u].alive && bt.units[u].deployed { fire_gain(bt, it); }
                        }
                    }), 0.0, Owner::None, false);
                }
            }
            "act2autochess_gar_event_onstart" => {
                // every deploy of the carrier (byUnit: its rows in list order); 远牙's granted trait also on each
                // 替身 ⇄ 本体 switch (dollSwap) — the grants of its own traits (farToothGrants, version data: by charId)
                let granted = far_tooth_grants(b);
                let far: Vec<Rc<It>> = list.iter().filter(|it| granted.contains(&it.gid)).cloned().collect();
                b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    let u = match c.unit { Some(u) => u, None => return };
                    for it in list.iter().filter(|it| it.unit == u) { fire_gain(bt, it); }
                }), 0.0, Owner::None, false);
                if !far.is_empty() {
                    b.on("dollSwap", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                        let u = match c.unit { Some(u) => u, None => return };
                        for it in far.iter().filter(|it| it.unit == u) { fire_gain(bt, it); }
                    }), 0.0, Owner::None, false);
                }
            }
            "act2autochess_gar_event_allyenemy_sleepstun_inrange" => {
                b.on("statusApplied", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    let t = match c.target { Some(t) => t, None => return };
                    let st = c.status.as_deref().unwrap_or("");
                    if (st != "sleep" && st != "stun") || !c.entered { return; }
                    if !(bt.units[t].side == Side::Enemy || (bt.units[t].side == Side::Ally && bt.units[t].kind == Kind::Op)) { return; }
                    for it in list.iter() {
                        if !on_field(bt, it.unit) { continue; }
                        let allin = bs(it, "bond_type") == Some("bond_allinrange");
                        if bs(it, "range_id").map(|x| !x.is_empty()).unwrap_or(false) || allin {
                            if !in_garrison_range(bt, it, t) { continue; }
                            if allin { grant_bond_range(bt, it); } else { fire_gain(bt, it); }
                        } else if { let k = bt.units[it.unit].range_keys.clone(); on_keys(bt, t, &k) } { fire_gain(bt, it); }
                    }
                }), 0.0, Owner::None, false);
            }
            // the payload of act2autochess_gar_event_onstart (snapshotAura via runChild): the child itself does not listen
            "act3autochess_gar_effect_attrbybond_inrange" => {}
            "act3autochess_gar_effect_bondstackmax" => {
                // onBattleStart(…, { immediate: false }): a carrier installed late after the battle started does not apply
                let everyone = all.clone();
                let run = Rc::new(move |bt: &mut Battle| { for it in list.iter() { if !it.payload { apply_stack_max(bt, it, &everyone); } } });
                b.on("battleStart", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| run(bt)), 0.0, Owner::None, false);
            }
            "act3autochess_gar_event_battlestart" => {
                let run = Rc::new(move |bt: &mut Battle| {
                    for it in list.iter() {
                        if it.payload { continue; }
                        if bs(it, "garrison_type") == Some("garrison_trigger_buff") { run_child(bt, it); continue; }
                        if num(it.bb.get("bond_add_as_tmp"), 0.0) != 1.0 { continue; }
                        let n = if bs(it, "bond_add_type") == Some("by_charlevel") { tier_of(bt, it.unit) * num(it.bb.get("bond_add_count"), 1.0) } else { num(it.bb.get("bond_add_count"), 0.0) };
                        if !(n > 0.0) { continue; }
                        let pid = bt.units[it.unit].owner_id.clone().unwrap_or_default();
                        let bonds = match bs(it, "bond_type") { Some("bond_self") => active_unit_bonds(bt, it.unit), Some("bond_actived_maxstack") => super::bonds::top_active_bond(bt, &pid).into_iter().collect(), Some("bond_allinrange") => vec![], _ => ids(bs(it, "bond_id")) };
                        for bd in bonds { if super::bonds::bond_active(bt, &pid, &bd) { super::bonds::add_temp_layers(bt, &pid, &bd, n); } }
                    }
                });
                // onBattleStart(…, { immediate: false }): one mode-change, not a late birth
                b.on("battleStart", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| run(bt)), 0.0, Owner::None, false);
            }
            "act1autochess_gar_event_enemy_abflag_inrange" | "act1autochess_gar_event_recoverhp_enemy_abflag_inrange" => {
                // AB_FLAG_STATUS: 16 → freeze, 33 → fear (else freeze); entering the status: only a new entry (ctx.entered)
                let heal = k == "act1autochess_gar_event_recoverhp_enemy_abflag_inrange";
                let flag = |it: &It| if num(it.bb.get("check_ab_flag"), 16.0) == 33.0 { "fear" } else { "freeze" };
                b.on("statusApplied", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    let t = match c.target { Some(t) => t, None => return };
                    let st = c.status.clone().unwrap_or_default();
                    if !c.entered || bt.units[t].side != Side::Enemy { return; }
                    for it in list.iter() {
                        if st != flag(it) || !on_field(bt, it.unit) { continue; }
                        if { let k = bt.units[it.unit].range_keys.clone(); !on_keys(bt, t, &k) } { continue; }
                        if heal {
                            let (u, ratio) = (it.unit, num(it.bb.get("hp_ratio"), 0.0));
                            for i in 0..3 { bt.after(i as f64, Rc::new(move |b2: &mut Battle, _s| { if on_field(b2, u) { let mh = b2.units[u].s().max_hp; b2.heal(u, u, mh * ratio, crate::sim::attack::HealOpts::default()); } }), Owner::None, false); }
                        } else if bt.rng.next() < num(it.bb.get("prob"), 1.0) { fire_gain(bt, it); }
                    }
                }), 0.0, Owner::None, false);
            }
            "act3autochess_gar_effect_switchhand_triggergar" => {
                // the carrier knocked out: summonFromBench, then grantSwitchLayers on the carrier and on the summoned chess
                b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    if c.reason.as_deref() != Some("killed") { return; }
                    let u = match c.unit { Some(u) => u, None => return };
                    for it in list.iter() {
                        if it.unit != u || it.payload { continue; }
                        let summoned = summon_from_bench(bt, it);
                        grant_switch_layers(bt, it, it.unit);
                        if let Some(su) = summoned { grant_switch_layers(bt, it, su); }
                    }
                }), 0.0, Owner::None, false);
            }
            "act3autochess_gar_event_enemy_epbreak_inrange" => {
                // an enemy's element burst inside the carrier's garrison range: probPasses (no `prob` field: certain) → fireRow
                b.on("elementBurst", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    let t = match c.target { Some(t) => t, None => return };
                    if bt.units[t].side != Side::Enemy { return; }
                    for it in list.iter() {
                        if it.payload || !on_field(bt, it.unit) { continue; }
                        if !in_garrison_range(bt, it, t) { continue; }
                        if it.bb.get("prob").is_some() && !(bt.rng.next() < num(it.bb.get("prob"), 1.0)) { continue; }
                        fire_row(bt, it);
                    }
                }), 0.0, Owner::None, false);
            }
            "act1autochess_gar_event_enemykilled_inrange" => {
                b.on("kill", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    let v = match c.victim { Some(v) => v, None => return };
                    if bt.units[v].side != Side::Enemy { return; }
                    for it in list.iter() {
                        if it.payload || !on_field(bt, it.unit) { continue; }
                        if !in_garrison_range(bt, it, v) { continue; }
                        it.cnt.set(it.cnt.get() + 1.0);
                        if it.cnt.get() % crate::jsmath::max(1.0, num(it.bb.get("kill_count"), 1.0)) != 0.0 { continue; }
                        fire_row(bt, it);
                    }
                }), 0.0, Owner::None, false);
            }
            "act3autochess_gar_effect_firstdamgecold" => {
                // regulation.js: the first damage (amount > 0, element gauges included) each carrier deals to an enemy
                // (as source or credit) puts it in 寒冷 for bb.cold s
                let seen: Vec<Rc<std::cell::RefCell<Vec<u32>>>> = list.iter().map(|_| Rc::new(std::cell::RefCell::new(vec![]))).collect();
                b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    if !(c.amount > 0.0) { return; }
                    let t = match c.target { Some(t) => t, None => return };
                    if bt.units[t].side != Side::Enemy { return; }
                    // (the element-gauge `damaged` carries its credit in extra)
                    let credit = c.credit.or_else(|| c.extra.get("credit").and_then(|x| x.as_u64()).map(|x| x as UId));
                    for (i, it) in list.iter().enumerate() {
                        if c.source != Some(it.unit) && credit != Some(it.unit) { continue; }
                        let tid = bt.units[t].id;
                        if seen[i].borrow().contains(&tid) { continue; }
                        seen[i].borrow_mut().push(tid);
                        bt.apply_status(t, "cold", crate::sim::status::StatusOpts { duration: Some(num(it.bb.get("cold"), 0.0)), source: Some(it.unit), ..Default::default() });
                    }
                }), 0.0, Owner::None, false);
            }
            "act3autochess_gar_effect_attackslow_inrange" => {
                // regulation.js: a damaging hit (amount > 0) by an operator in the carrier's range slows the target
                // (moveMul 1 + numerator × bond steps for slow_duration s, replaced, never stacked)
                b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    if !(c.amount > 0.0) { return; }
                    let t = match c.target { Some(t) => t, None => return };
                    let credit = c.credit.or_else(|| c.extra.get("credit").and_then(|x| x.as_u64()).map(|x| x as UId));
                    for it in list.iter() {
                        let steps = bond_steps(bt, it);
                        if !(steps > 0.0) { continue; }
                        let dealers = ally_ops_in_range(bt, it);
                        if !dealers.iter().any(|&d| Some(d) == c.source || Some(d) == credit) { continue; }
                        let mut bs = BuffSpec::new(&format!("gar:{}:slow", it.gid)); bs.duration = Some(num(it.bb.get("slow_duration"), 0.0)); bs.refresh = Some(Refresh::Replace);
                        bs.mods = Some(vec![("moveMul".into(), 1.0 + num(it.bb.get("numerator"), 0.0) * steps)]);
                        bt.add_buff(t, bs);
                    }
                }), 0.0, Owner::None, false);
            }
            "ADD_BOND" | "NONE" | "act3autochess_gar_effect_addsp_inrange" | "act3autochess_gar_effect_minus_respawn" | "act1autochess_gar_eff_chaos" => {}
            // regulation.js: no battle installer (ursusTempExtra reads it for the 乌萨斯 bond task)
            "act3autochess_gar_effect_ursusexbondcnt" => {}
            "act1autochess_gar_eff_attrByBond" | "act2autochess_gar_eff_attrByBond_add_onstart" => {} // installReaders below
            "act3autochess_gar_event_onstart_inrange" => {
                // regulation.js: an operator of the carrier's player deployed inside the garrison range fires the row
                b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    let u = match c.unit { Some(u) if bt.units[u].kind == Kind::Op => u, _ => return };
                    for it in list.iter() {
                        if it.payload || bt.units[u].owner_id != bt.units[it.unit].owner_id { continue; }
                        if !in_garrison_range(bt, it, u) { continue; }
                        fire_row(bt, it);
                    }
                }), 0.0, Owner::None, false);
            }
            "act3autochess_gar_effect_block_eprecoverspeed_inrange" => {
                // regulation.js: armed at the battle start (rate = ep_break_recover_speed_base × bond steps, the lock buff of
                // EP_LOCK[ep_type]); every tick each enemy's lock runs out dt × rate faster
                let armed: Rc<std::cell::RefCell<Vec<(f64, Option<&'static str>)>>> = Default::default();
                let (l2, a2) = (list.clone(), armed.clone());
                let arm = Rc::new(move |bt: &mut Battle| {
                    let v = l2.iter().map(|it| (num(it.bb.get("ep_break_recover_speed_base"), 0.0) * bond_steps(bt, it),
                        match bs(it, "ep_type") { Some("WATER") => Some("erosionBurst"), Some("FIRE") => Some("burnBurst"), Some("SANITY") => Some("neuralBurst"), Some("DARK") => Some("apoptosisBurst"), _ => None })).collect();
                    *a2.borrow_mut() = v;
                });
                let r2 = arm.clone();
                b.on("battleStart", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| r2(bt)), 0.0, Owner::None, false);
                if b.started { arm(b); }
                // onLayerChange(battle, arm): re-armed one tick after a layer change (coalesced)
                { let (a3, pending) = (arm.clone(), Rc::new(Cell::new(false)));
                  b.on("bondLayersChanged", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
                    if pending.get() { return; }
                    pending.set(true);
                    let (p2, a4) = (pending.clone(), a3.clone());
                    bt.after(0.0, Rc::new(move |b2: &mut Battle, _s| { p2.set(false); a4(b2); }), Owner::None, false);
                  }), -100.0, Owner::None, false); }
                b.on("tick", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    let dt = c.dt;
                    if !(dt > 0.0) { return; }
                    for &(rate, lock) in armed.borrow().iter() {
                        let lock = match lock { Some(l) if rate > 0.0 => l, _ => continue };
                        for &e in &bt.enemies {
                            if !bt.units[e].alive { continue; }
                            if let Some(bf) = bt.units[e].find_buff(lock) { let mut x = bf.borrow_mut(); if x.time_left.is_finite() { x.time_left -= dt * rate; } }
                        }
                    }
                }), 0.0, Owner::None, false);
            }
            o if INSTALLER_TODO.contains(&o) || READERS.contains(&o) => todo!("IN_BATTLE garrison installer {}", o),
            _ => {}
        }
    }
    // installHitMods: 弱点伤害 (below); installReaders: 每叠加N层 readers, recomputed (deferred) after every layer gain
    // (READERS order: attrByBond, respawnTimeByBond (todo), attrByBond_add_onstart, ab_damageScaleByBond (todo))
    let mut readers: Vec<Rc<It>> = all.iter().filter(|it| it.key == "act1autochess_gar_eff_attrByBond").cloned().collect();
    readers.extend(all.iter().filter(|it| it.key == "act2autochess_gar_eff_attrByBond_add_onstart").cloned());
    let onstart: Vec<Rc<It>> = all.iter().filter(|it| it.key == "act2autochess_gar_eff_attrByBond_add_onstart").cloned().collect();
    if !readers.is_empty() {
        let recompute = Rc::new(move |bt: &mut Battle| { for it in readers.iter() { apply_reader(bt, it); } });
        recompute(b);
        let pending = Rc::new(Cell::new(false));
        b.on("bondLayersChanged", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
            if pending.get() { return; }
            pending.set(true);
            let (p2, r2) = (pending.clone(), recompute.clone());
            bt.after(0.0, Rc::new(move |b2: &mut Battle, _s| { p2.set(false); r2(b2); }), Owner::None, false);
        }), 0.0, Owner::None, false);
        if !onstart.is_empty() {
            // byUnit(onstart): every deploy of a carrier re-reads its steps and grants the timed buff
            b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let u = match c.unit { Some(u) => u, None => return };
                for it in onstart.iter().filter(|it| it.unit == u) { it.k.set(steps_of(bt, it)); onstart_buff(bt, it, num(it.bb.get("duration"), 0.0)); }
            }), 0.0, Owner::None, false);
        }
    }
    let chaos: Vec<UId> = all.iter().filter(|it| it.key == "act1autochess_gar_eff_chaos").map(|it| it.unit).collect();
    if !chaos.is_empty() {
        b.on("damageCalculate", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let (s, t) = match (c.source, c.target) { (Some(s), Some(t)) => (s, t), _ => return };
            if !chaos.contains(&s) || bt.units[t].side != Side::Enemy { return; }
            let d = match &c.info { Some(d) => d.clone(), None => return };
            let typ = d.borrow().typ.clone();
            if typ == "phys" || typ == "arts" { let nt = weakness_type(bt, s, t, &d.borrow()); d.borrow_mut().typ = nt; }
        }), -10.0, Owner::None, false);
    }
}

/// weaknessType(source, target, dmg): whichever of phys / arts deals more after the target's DEF / RES and the
/// attacker's penetration; a tie keeps the type
pub fn weakness_type(b: &mut Battle, s: UId, t: UId, d: &crate::sim::attack::DamageInfo) -> String {
    let ss = b.units[s].s().clone();
    let fin = |x: f64| if x.is_finite() { x } else { 0.0 };
    let dip = fin(d.def_ignore_pct) + fin(ss.def_ignore_pct); let dif = fin(d.def_ignore_flat) + fin(ss.def_ignore_flat);
    let rip = fin(d.res_ignore_pct) + fin(ss.res_ignore_pct); let rif = fin(d.res_ignore_flat) + fin(ss.res_ignore_flat);
    let ts = b.units[t].s().clone();
    let ph = crate::sim::attack::mitigate(d.amount, "phys", &ts, dif, dip, rif, rip, 0.0);
    let ar_in = d.amount + if ts.arts_attack_addition.is_finite() { ts.arts_attack_addition } else { 0.0 };
    let ar = crate::sim::attack::mitigate(ar_in, "arts", &ts, dif, dip, rif, rip, 0.0);
    if ar > ph + 1e-9 { return "arts".into(); }
    if ph > ar + 1e-9 { return "phys".into(); }
    d.typ.clone()
}
