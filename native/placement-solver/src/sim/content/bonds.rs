//! server/sim/content/bonds.js → bonds/core.js install (core bonds via the regulation effects), bonds/regulation.js
//! installExtra / installArcaneExtra, bonds/addon/battle.js install; support/index.js bond helpers.
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::Battle;
use crate::sim::unit::*;
use serde_json::Value;
use std::rc::Rc;

/// support bondState / bondTier / bondActive / bondLayers (the player's battle input `bonds`)
pub fn bond_state<'a>(b: &'a Battle, pid: &str, id: &str) -> Option<&'a Value> { b.players.iter().find(|p| p.player_id == pid)?.bonds.get(id).filter(|x| x.is_object()) }
pub fn bond_tier(b: &Battle, pid: &str, id: &str) -> f64 {
    match bond_state(b, pid, id) { Some(s) if crate::jsv::truthy(s.get("active")) => crate::jsmath::max(1.0, crate::sim::fin(s.get("tier"), 1.0).floor()), _ => 0.0 }
}
pub fn bond_active(b: &Battle, pid: &str, id: &str) -> bool { bond_tier(b, pid, id) >= 1.0 }
/// support bondLayers: effective battle layers (permanent + temporary, also while inactive) — battle.effectiveBondLayers
pub fn bond_layers(b: &Battle, pid: &str, id: &str) -> f64 { effective_bond_layers(b, pid, id) }
/// `this.data.regulationLayers && this.data.rawBond(id)?.noStack`: a bond without layers (绝技, 独行, 调和, 协防干员). The
/// data is version data of the 规程 family (regulationLayers true; see misc.rs).
pub fn no_stack(b: &Battle, id: &str) -> bool { crate::jsv::truthy(bond_record(b, id).and_then(|r| r.get("noStack"))) }

// ---- battle/economy.js temporary layers (`battle._temporaryLayers`: Map<playerId, Map<bondId, n>>, insertion-ordered)
type TempLedger = std::cell::RefCell<Vec<(String, Vec<(String, f64)>)>>;
fn temp_ledger(b: &mut Battle) -> Rc<TempLedger> {
    match b.ext.get("battle:tempLayers") { Some(x) => x.clone().downcast::<TempLedger>().unwrap(), None => { let m: Rc<TempLedger> = Rc::new(Default::default()); b.ext.insert("battle:tempLayers", m.clone()); m } }
}
/// economy.js tempLayers(playerId, bondId): battle-local layers, separate from the permanent live copy and its 999 cap
pub fn temp_layers(b: &Battle, pid: &str, bond: &str) -> f64 {
    let l = match b.ext.get("battle:tempLayers") { Some(x) => x.clone().downcast::<TempLedger>().unwrap(), None => return 0.0 };
    let g = l.borrow();
    g.iter().find(|x| x.0 == pid).and_then(|x| x.1.iter().find(|y| y.0 == bond)).map(|y| y.1).filter(|v| *v != 0.0 && !v.is_nan()).unwrap_or(0.0)
}
/// economy.js effectiveBondLayers(playerId, bondId): gameplay layers; temporary layers never consume permanent cap room
pub fn effective_bond_layers(b: &Battle, pid: &str, bond: &str) -> f64 {
    if no_stack(b, bond) { return 0.0; }
    // Math.max(0, Number(layers) || 0)
    let raw = b.players.iter().find(|p| p.player_id == pid).and_then(|p| p.bonds.get(bond)).and_then(|s| s.get("layers"));
    let n = crate::jsv::to_number(raw);
    crate::jsmath::max(0.0, if n.is_nan() || n == 0.0 { 0.0 } else { n }) + temp_layers(b, pid, bond)
}
/// battle/players.js (unite battles, before any content installs): restore the helper's own-battle temporary layers from
/// its input `tempLayers` ({ bondId: n }, noStack skipped, each ≤ 10000) — for the players.js port to call
#[allow(dead_code)]
pub fn restore_unite_temp_layers(b: &mut Battle, pid: &str, temp: &Value) {
    if b.kind != "unite" { return; }
    let o = match temp.as_object() { Some(o) => o, None => return };
    let mut entries: Vec<(String, f64)> = vec![];
    for (id, v) in o {
        let n = match v.as_f64() { Some(n) if n.is_finite() && n > 0.0 => n, _ => continue };
        if id.is_empty() || no_stack(b, id) { continue; }
        let n = crate::jsmath::min(1e4, n.floor());
        if n > 0.0 { entries.push((id.clone(), n)); }
    }
    if entries.is_empty() { return; }
    let l = temp_ledger(b);
    let mut g = l.borrow_mut();
    match g.iter_mut().find(|x| x.0 == pid) { Some(x) => x.1 = entries, None => g.push((pid.to_string(), entries)) }
}
/// economy.js addTempLayers(playerId, bondId, n): the actual positive gain, capped at 10000 temporary layers per bond; no
/// permanent layerGain hook (a garrison extra does not recurse)
pub fn add_temp_layers(b: &mut Battle, pid: &str, bond: &str, n: f64) -> f64 {
    if no_stack(b, bond) { return 0.0; }
    if b.finished || b.kind == "unite" || b.player_index(Some(pid)).is_none() || bond.is_empty() || !n.is_finite() || n <= 0.0 { return 0.0; }
    let cur = temp_layers(b, pid, bond);
    change_temp_layers(b, pid, bond, crate::jsmath::min(1e4 - cur, n.floor()))
}
/// economy.js removeTempLayers(playerId, bondId, n): explicit temporary-layer adjustment
#[allow(dead_code)]
pub fn remove_temp_layers(b: &mut Battle, pid: &str, bond: &str, n: f64) -> f64 {
    if b.finished || b.kind == "unite" || !n.is_finite() || n <= 0.0 { return 0.0; }
    let cur = temp_layers(b, pid, bond);
    -change_temp_layers(b, pid, bond, -crate::jsmath::min(cur, n.floor()))
}
/// economy.js _changeTempLayers(playerId, bondId, n): the ledger, the normal / boss receipt (pp.tempLayerGains = the
/// total), then `bondLayersChanged`, `tempLayerGain` (n > 0) and `tempLayerChange`
fn change_temp_layers(b: &mut Battle, pid: &str, bond: &str, n: f64) -> f64 {
    if n == 0.0 || n.is_nan() { return 0.0; }
    let total = temp_layers(b, pid, bond) + n;
    {
        let l = temp_ledger(b);
        let mut g = l.borrow_mut();
        let i = match g.iter().position(|x| x.0 == pid) { Some(i) => i, None => { g.push((pid.to_string(), vec![])); g.len() - 1 } };
        let layers = &mut g[i].1;
        if total > 0.0 { match layers.iter_mut().find(|y| y.0 == bond) { Some(y) => y.1 = total, None => layers.push((bond.to_string(), total)) } }
        else { layers.retain(|y| y.0 != bond); }
        if layers.is_empty() { g.remove(i); }
    }
    // Keep normal/boss receipts until next prep. Unite only carries the own battle's frozen ledger.
    if b.kind != "unite" {
        if let Some(pi) = b.player_index(Some(pid)) {
            let tg = &mut b.per_player[pi].temp_layer_gains;
            if total > 0.0 { tg.insert(bond.into(), total.into()); } else { tg.shift_remove(bond); }
        }
    }
    let mut c = Ctx { amount: n, ..Default::default() };
    c.extra.insert("playerId".into(), pid.into()); c.extra.insert("bondId".into(), bond.into());
    b.emit("bondLayersChanged", &mut c);
    let mut r = Ctx { amount: n, ..Default::default() };
    r.extra.insert("playerId".into(), pid.into()); r.extra.insert("bondId".into(), bond.into()); r.extra.insert("total".into(), total.into());
    if n > 0.0 { let mut g = Ctx { amount: n, extra: r.extra.clone(), ..Default::default() }; b.emit("tempLayerGain", &mut g); }
    b.emit("tempLayerChange", &mut r);
    n
}
/// support buffParams(rec, key)
pub fn buff_params(rec: Option<&Value>, key: &str) -> Option<serde_json::Map<String, Value>> {
    for bf in rec?.get("buffs").and_then(|x| x.as_array())? {
        if !bf.is_object() { continue; }
        let bk = bf.get("key").and_then(|x| x.as_str());
        let bbk = bf.get("bbStr").and_then(|x| x.get("key")).and_then(|x| x.as_str());
        if bk == Some(key) || bbk == Some(key) {
            let mut p = bf.get("bb").and_then(|x| x.as_object()).cloned().unwrap_or_default();
            if let Some(s) = bf.get("bbStr").and_then(|x| x.as_object()) { for (k, v) in s { p.insert(k.clone(), v.clone()); } }
            return Some(p);
        }
    }
    None
}
pub fn bond_record<'a>(b: &'a Battle, id: &str) -> Option<&'a Value> { b.data.raw.get("game").and_then(|g| g.get("bonds")).and_then(|x| x.get(id)) }

const CORE: [&str; 8] = ["yanShip", "sargonShip", "victoriaShip", "kjeragShip", "lateranoShip", "egirShip", "siracusaShip", "kazimierzShip"];
const EXTRA: [&str; 4] = ["ursusShip", "iberiaShip", "lethaniaShip", "docShip"];
const ADDON: [&str; 11] = ["preciShip", "swiftShip", "skillfulShip", "arcaneShip", "steadShip", "deputShip", "raidShip", "indomShip", "emptyShip", "soloShip", "suntShip"];

pub fn install(b: &mut Battle) {
    // core.js install (INSTALLERS order) + regulation installExtra
    let pids: Vec<String> = b.players.iter().map(|p| p.player_id.clone()).collect();
    for pid in &pids {
        for id in CORE {
            if !bond_active(b, pid, id) { continue; }
            let members: Vec<usize> = b.ally_units.iter().copied().filter(|&u| b.units[u].owner_id.as_deref() == Some(pid.as_str()) && b.units[u].kind == Kind::Op && is_member(b, u, id)).collect();
            if members.is_empty() { continue; }
            let eff = bond_record(b, id).and_then(|r| r.get("effectId").and_then(|x| x.as_str()).map(|s| s.to_string())).unwrap_or_default();
            // playerBondRecord: a 规程 指令 may swap the effect (input.bondEffectOverrides[effectId])
            if b.players.iter().find(|p| &p.player_id == pid).and_then(|p| p.input.get("bondEffectOverrides").and_then(|o| o.get(&eff)).cloned()).map(|x| crate::jsv::truthy(Some(&x))).unwrap_or(false) { todo!("bondEffectOverrides (playerBondRecord)"); }
            match eff.as_str() {
                "bondeffect_sargon_2" => install_sargon2(b, pid, &eff, members),
                "bondeffect_kjerag_2" => install_kjerag2(b, pid, &eff, members),
                "bondeffect_yan_2" => install_yan2(b, pid, &eff, members),
                "bondeffect_siracusa_2" => install_siracusa2(b, pid, &eff, members),
                "bondeffect_kazimierz_2" => install_kazimierz2(b, pid, &eff, members),
                _ if id == "egirShip" && eff != "bondeffect_egir_2" => {
                    // core.js install: the bond record's 盟约 buff, else the effect record's (key act1autochess_bond_eff_egir)
                    let key = "act1autochess_bond_eff_egir";
                    let bb = buff_params(bond_record(b, id), key).or_else(|| buff_params(effect_record(b, &eff).as_ref(), key));
                    match bb { Some(bb) => install_egir(b, pid, bb, members), None => todo!("core bond battle effect {} without its buff ({})", id, eff) }
                }
                _ if id == "victoriaShip" && !eff.starts_with("bondeffect_victoria_2") => {
                    // core.js install: the bond record's 盟约 buff, else the effect record's (legacy key act1autochess_bond_eff_victoria)
                    let key = "act1autochess_bond_eff_victoria";
                    let bb = buff_params(bond_record(b, id), key).or_else(|| buff_params(effect_record(b, &eff).as_ref(), key));
                    match bb { Some(bb) => install_victoria(b, pid, bb, members), None => todo!("core bond battle effect {} without its buff ({})", id, eff) }
                }
                _ if id == "kjeragShip" && eff != "bondeffect_kjerag_2" => {
                    // V3_1_1 (bondeffect_kjerag, buff env_gbuff_new with bbStr.key act1autochess_bond_eff_kjerag): core.js
                    // installKjerag with the bond record's 盟约 buff, else the effect record's
                    let key = "act1autochess_bond_eff_kjerag";
                    let bb = buff_params(bond_record(b, id), key).or_else(|| buff_params(effect_record(b, &eff).as_ref(), key));
                    match bb {
                        Some(bb) => {
                            install_kjerag_core(b, pid, &bb, &members);
                            if reached(b, pid, "kjeragShip", super::kits::num(bb.get("power_bond_char_cnt"), 0.0)) { kjerag_cold_wind(b, pid, &bb); }
                        }
                        None => todo!("core bond battle effect {} without its buff ({})", id, eff),
                    }
                }
                _ if id == "siracusaShip" && eff != "bondeffect_siracusa_2" => {
                    // V3_1_1 (bondeffect_siracusa, bbStr.key act2autochess_bond_eff_siracusa): core.js installSiracusa
                    let key = "act2autochess_bond_eff_siracusa";
                    let bb = buff_params(bond_record(b, id), key).or_else(|| buff_params(effect_record(b, &eff).as_ref(), key));
                    match bb { Some(bb) => install_siracusa_core(b, pid, &bb, members), None => todo!("core bond battle effect {} without its buff ({})", id, eff) }
                }
                _ => todo!("core bond battle effect {} ({})", id, eff),
            }
        }
    }
    // regulation.js installExtra: per player, the active extra bonds with members (bondMembers: operators)
    for pid in &pids {
        for (id, eff) in [("ursusShip", "bondeffect_ursus"), ("iberiaShip", "bondeffect_iberia"), ("lethaniaShip", "bondeffect_lethania"), ("docShip", "bondeffect_doc")] {
            if !bond_active(b, pid, id) { continue; }
            let cur = bond_record(b, id).and_then(|r| r.get("effectId").and_then(|x| x.as_str()).map(|s| s.to_string()));
            if cur.as_deref().map(|c| c != eff).unwrap_or(false) { continue; }
            let members: Vec<usize> = b.ally_units.iter().copied().filter(|&u| b.units[u].owner_id.as_deref() == Some(pid.as_str()) && b.units[u].kind == Kind::Op && is_member(b, u, id)).collect();
            if members.is_empty() { continue; }
            match id {
                "lethaniaShip" => super::lethania::install(b, pid, members), "docShip" => install_doc(b, pid, cur.as_deref().unwrap_or(eff), members),
                "ursusShip" => install_ursus(b, pid, cur.as_deref().unwrap_or(eff), members),
                "iberiaShip" => install_iberia(b, pid, cur.as_deref().unwrap_or(eff), members),
                o => todo!("regulation extra bond {}", o),
            }
        }
    }
    // addon.js → addon/battle.js install: installArcaneExtra, then the add-on states
    install_arcane_extra(b);
    install_addon(b, &pids);
}

/// regulation.js DOC_REGEN_IV / DOC_REGEN_DUR: the 聚合 HP_RECOVERY_PER_SEC aura re-applied every 0.25 s for 0.5 s
const DOC_REGEN_IV: f64 = 0.25;
const DOC_REGEN_DUR: f64 = 0.5;
/// regulation.js docRecoverTarget(u, pid): 「我方单位」 — this player's deployed operators and summons
fn doc_recover_target(b: &Battle, u: usize, pid: &str) -> bool {
    let x = &b.units[u];
    x.alive && !x.removed && x.deployed && x.owner_id.as_deref() == Some(pid) && x.side == Side::Ally && (x.kind == Kind::Op || x.kind == Kind::Token)
}
/// support inRange(m, a) for an ally target: its tile key in m's range keys
fn ally_in_range(b: &Battle, m: usize, a: usize) -> bool { b.units[m].range_keys.contains(&(b.units[a].tile_r * crate::sim::COLS + b.units[a].tile_c)) }
/// regulation.js installDoc: every 0.25 s each on-field 【医】 member gives the 我方单位 in its range a 0.5 s HP-regen buff (ATK ×
/// (heal_base + per_stack × layers); 生命回复速度, not a heal); every second their element gauges recover and at the power
/// count the operators in range hold the strongest 庇护 (dropped at the next check once no member covers them)
fn install_doc(b: &mut Battle, pid: &str, eff: &str, members: Vec<usize>) {
    let bb = bb_of(b, "docShip", eff, "act3autochess_bond_eff_doc");
    let three = reached(b, pid, "docShip", nb(&bb, "power_bond_char_cnt"));
    let pid = pid.to_string();
    let members = Rc::new(members);
    { let (pid, members, bb) = (pid.clone(), members.clone(), bb.clone());
      b.every(DOC_REGEN_IV, Rc::new(move |bt: &mut Battle, _h: &crate::sim::hooks::SchedRef| {
        let l = bond_layers(bt, &pid, "docShip");
        let heal_r = nb(&bb, "heal_base") + nb(&bb, "heal_per_stack") * l;
        if !(heal_r > 0.0) { return; }
        for &m in members.iter() {
            if !on_field(bt, m) { continue; }
            let v = heal_r * atk_of(bt, m);
            if !(v > 0.0) { continue; }
            let key = format!("bond:doc:regen:{}", bt.units[m].id);
            for i in 0..bt.ally_units.len() {
                let a = bt.ally_units[i];
                if !doc_recover_target(bt, a, &pid) || !ally_in_range(bt, m, a) { continue; }
                let mut bs = BuffSpec::new(&key); bs.duration = Some(DOC_REGEN_DUR); bs.source = Some(m); bs.mods = Some(vec![("hpRegen".into(), v)]);
                bt.add_buff(a, bs);
            }
        }
      }), crate::sim::hooks::Owner::None, false); }
    let sheltered: Rc<std::cell::RefCell<Vec<usize>>> = Default::default();
    b.every(1.0, Rc::new(move |bt: &mut Battle, _h: &crate::sim::hooks::SchedRef| {
        let l = bond_layers(bt, &pid, "docShip");
        let ep_r = nb(&bb, "ep_heal_base") + nb(&bb, "ep_heal_per_stack") * l;
        let res = if three { nb(&bb, "damage_res_base") + nb(&bb, "damage_res_per_stack") * l } else { 0.0 };
        let mut covered: Vec<(usize, f64)> = vec![];
        for &m in members.iter() {
            if !on_field(bt, m) { continue; }
            let atk = atk_of(bt, m);
            for i in 0..bt.ally_units.len() {
                let a = bt.ally_units[i];
                { let x = &bt.units[a]; if !x.alive || x.owner_id.as_deref() != Some(pid.as_str()) || !ally_in_range(bt, m, a) { continue; } }
                // no EP_RECOVERY_PER_SEC in the engine: a 1 s healElement on the same 「我方单位」 as the HP aura
                if ep_r > 0.0 && doc_recover_target(bt, a, &pid) { bt.heal_element(a, ep_r * atk, None); }
                // 庇护: 「所有干员」 only, strongest of the overlapping members
                if res > 0.0 && bt.units[a].kind == Kind::Op {
                    match covered.iter_mut().find(|x| x.0 == a) { Some(c) => { if res > c.1 { c.1 = res; } } None => covered.push((a, res)) }
                }
            }
        }
        for &(a, v) in &covered {
            passive_buff(bt, a, "bond:doc:res", vec![("dmgTakenMul".into(), crate::jsmath::max(0.0, 1.0 - v))]);
            if !sheltered.borrow().contains(&a) { sheltered.borrow_mut().push(a); }
        }
        let list = sheltered.borrow().clone();
        for a in list {
            if covered.iter().any(|x| x.0 == a) { continue; }
            bt.remove_buff_key(a, "bond:doc:res");
            sheltered.borrow_mut().retain(|&x| x != a);
        }
    }), crate::sim::hooks::Owner::None, false);
}
pub fn effect_record(b: &Battle, id: &str) -> Option<Value> { b.data.raw.get("game").and_then(|g| g.get("effects")).and_then(|x| x.get(id)).cloned() }
/// regulation.js bbOf(bondId, effectId, key): the bond record's buff, else the effect record's, else {}
fn bb_of(b: &Battle, bond: &str, eff: &str, key: &str) -> serde_json::Map<String, Value> {
    buff_params(bond_record(b, bond), key).or_else(|| buff_params(effect_record(b, eff).as_ref(), key)).unwrap_or_default()
}
/// regulation.js scaled(bb, baseKey, perKey, L, maxKey)
fn scaled(bb: &serde_json::Map<String, Value>, base: &str, per: &str, l: f64, max: &str) -> f64 {
    let mut v = nb(bb, base) + nb(bb, per) * l;
    if let Some(c) = bb.get(max).and_then(|x| x.as_f64()) { if c != 0.0 { v = crate::jsmath::min(v, c); } }
    v
}
fn on_field(b: &Battle, u: usize) -> bool { b.units[u].alive && b.units[u].deployed }

/// regulation.js installSargon2: member skill start → ASPD stacks for every member on the field; 6: the tile listener
/// (slow on the enemies in a member's range, periodic arts damage + bind, and a second pulse while a member's skill runs)
fn install_sargon2(b: &mut Battle, pid: &str, eff: &str, members: Vec<usize>) {
    let bb = bb_of(b, "sargonShip", eff, "act3autochess_bond_eff_sargon");
    let tile = bb_of(b, "sargonShip", eff, "act3autochess_bond_eff_sargon_power[tile_listener]");
    let pw = bb_of(b, "sargonShip", eff, "act3autochess_bond_eff_sargon_power");
    let power = reached(b, pid, "sargonShip", nb(&pw, "power_bond_char_cnt"));
    let max_stacks = crate::jsmath::max(1.0, super::kits::num(bb.get("max_buff_stack_cnt"), 25.0).floor());
    let members = Rc::new(members);
    let (m1, p1, bb1) = (members.clone(), pid.to_string(), bb.clone());
    b.on("skillStart", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let u = match c.unit { Some(u) => u, None => return };
        if !m1.contains(&u) { return; }
        let l = bond_layers(bt, &p1, "sargonShip");
        let dur = nb(&bb1, "base_time") + nb(&bb1, "time_per_stack") * l;
        if !(dur > 0.0) { return; }
        for &m in m1.iter() {
            if !on_field(bt, m) { continue; }
            let mut bs = BuffSpec::new("bond:sargon"); bs.duration = Some(dur); bs.refresh = Some(Refresh::Independent); bs.max_stacks = Some(max_stacks);
            bs.mods = Some(vec![("aspd".into(), nb(&bb1, "base_attack_speed"))]);
            bt.add_buff(m, bs);
        }
    }), 0.0, Owner::None, false);
    if !power { return; }
    // One persistent sand tile per member skill cast (ON_SKILL_START → FindNearestTileInRangeToBB, WALK_ONLY); the tile
    // stays for the battle. Per enemy on sand: the slow (doubled inside a casting member's range), mag_damage (bind, then
    // the pulse) after first_trigger_interval then every interval, mag_damage_2 every 1 s while a casting member covers it.
    const SLOW: &str = "act3autochess_bond_eff_sargon_power[tile_buff][slow]";
    const MAG: &str = "act3autochess_bond_eff_sargon_power[tile_buff][mag_damage]";
    const MAG2: &str = "act3autochess_bond_eff_sargon_power[tile_buff][mag_damage_2]";
    let sg = Rc::new(SargonSand { pid: pid.to_string(), tile: tile.clone(), members: members.clone(), sand: Default::default(), tracked: Default::default() });
    let (s1, m1) = (sg.clone(), members.clone());
    b.on("skillStart", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let u = match c.unit { Some(u) => u, None => return };
        if !m1.contains(&u) || !on_field(bt, u) { return; }
        if let Some(k) = sargon_nearest_sand(bt, &s1, u) { s1.sand.borrow_mut().push(k); }
        if !s1.sand.borrow().is_empty() { sargon_scan(bt, &s1); }
    }), 0.0, Owner::None, false);
    let (s2, m2) = (sg.clone(), members.clone());
    b.on("skillEnd", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let u = match c.unit { Some(u) => u, None => return };
        if !m2.contains(&u) || s2.sand.borrow().is_empty() { return; }
        sargon_scan(bt, &s2);
    }), 0.0, Owner::None, false);
    let s3 = sg;
    b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| { if !s3.sand.borrow().is_empty() { sargon_scan(bt, &s3); } }), 0.0, Owner::None, false);
    let _ = (SLOW, MAG, MAG2);
}
/// installSargon2's sand state: the sand tile keys (Set order) and the tracked enemies (Map order) with their slow state
struct SargonSand { pid: String, tile: serde_json::Map<String, Value>, members: Rc<Vec<usize>>, sand: std::cell::RefCell<Vec<i32>>,
    tracked: std::cell::RefCell<Vec<(usize, Rc<std::cell::RefCell<(Option<bool>, Option<f64>)>>)>> }
/// regulation.js sargonSlow(tileBb, slowKey, layers, aura): clamped by slow_max, then doubled without a second clamp
fn sargon_slow(tile: &serde_json::Map<String, Value>, layers: f64, aura: bool) -> f64 {
    const SLOW: &str = "act3autochess_bond_eff_sargon_power[tile_buff][slow]";
    let mut slow = scaled(tile, &format!("{}.slow_base", SLOW), &format!("{}.slow_per_stack", SLOW), layers, &format!("{}.slow_max", SLOW));
    if aura { slow += slow; }
    slow
}
/// nearestSandTile(unit): the nearest (squared Euclidean, then row, then col) walkable non-sand tile of the range
fn sargon_nearest_sand(b: &Battle, sg: &SargonSand, u: usize) -> Option<i32> {
    let keys = &b.units[u].range_keys;
    if keys.is_empty() { return None; }
    let (ur, uc) = (b.units[u].tile_r, b.units[u].tile_c);
    let mut best: Option<(i32, i32, i32, i32)> = None; // (r, c, k, d)
    for &k in keys {
        let r = k.div_euclid(crate::sim::COLS);
        let c = k - r * crate::sim::COLS;
        if sg.sand.borrow().contains(&k) || !b.grid.walkable_ign(r, c, false) { continue; }
        let (dr, dc) = (r - ur, c - uc);
        let d = dr * dr + dc * dc;
        if best.map(|x| d < x.3 || (d == x.3 && (r < x.0 || (r == x.0 && c < x.1)))).unwrap_or(true) { best = Some((r, c, k, d)); }
    }
    best.map(|x| x.2)
}
/// castingCovers(e): a member on the field whose skill is active has `e` in its range
fn sargon_casting_covers(b: &Battle, sg: &SargonSand, e: usize) -> bool {
    for &m in sg.members.iter() {
        if !on_field(b, m) || !b.units[m].skill.as_ref().map(|s| s.active).unwrap_or(false) { continue; }
        if super::kits::body_in_range(b, e, &b.units[m].range_keys) { return true; }
    }
    false
}
/// pulse(e, baseKey, perKey, maxKey): sourceless BUFF arts damage of the current layers
fn sargon_pulse(b: &mut Battle, sg: &SargonSand, e: usize, mag: &str) {
    if !b.units[e].alive || b.finished { return; }
    let amount = scaled(&sg.tile, &format!("{}.magic_damage_base", mag), &format!("{}.magic_damage_per_stack", mag), bond_layers(b, &sg.pid, "sargonShip"), &format!("{}.magic_damage_max", mag));
    if !(amount > 0.0) { return; }
    b.deal_damage(None, e, crate::sim::attack::DmgOpts { amount, typ: "arts".into(), attack_type: Some("BUFF".into()), tags: vec!["bond:sargon".into(), "periodic".into()], ..Default::default() });
}
type SargonEnemySt = Rc<std::cell::RefCell<(Option<bool>, Option<f64>)>>;
/// applySlow(e, st): (re)write the infinite slow when the aura or the slow value changed (or the buff is gone)
fn sargon_apply_slow(b: &mut Battle, sg: &SargonSand, e: usize, st: &SargonEnemySt) {
    let aura = sargon_casting_covers(b, sg, e);
    let slow = sargon_slow(&sg.tile, bond_layers(b, &sg.pid, "sargonShip"), aura);
    if st.borrow().0 == Some(aura) && st.borrow().1 == Some(slow) && b.units[e].find_buff("bond:sargon:slow").is_some() { return; }
    *st.borrow_mut() = (Some(aura), Some(slow));
    let mut bs = BuffSpec::new("bond:sargon:slow"); bs.duration = Some(f64::INFINITY); bs.refresh = Some(Refresh::Replace);
    bs.mods = Some(vec![("moveMul".into(), crate::jsmath::max(0.0, 1.0 - slow))]);
    b.add_buff(e, bs);
}
fn sargon_mine(b: &Battle, sg: &SargonSand, e: usize, st: &SargonEnemySt) -> bool {
    sg.tracked.borrow().iter().find(|x| x.0 == e).map(|x| Rc::ptr_eq(&x.1, st)).unwrap_or(false) && b.units[e].alive && !b.finished
        && crate::sim::body::body_in_keys(&b.units[e], &sg.sand.borrow())
}
/// arm(e, st): mag_damage after first_trigger_interval then every interval (bind before the pulse); mag_damage_2 every 1 s
fn sargon_arm(b: &mut Battle, sg: &Rc<SargonSand>, e: usize, st: &SargonEnemySt) {
    const MAG: &str = "act3autochess_bond_eff_sargon_power[tile_buff][mag_damage]";
    const MAG2: &str = "act3autochess_bond_eff_sargon_power[tile_buff][mag_damage_2]";
    let mag_iv = super::kits::num(sg.tile.get(&format!("{}.interval", MAG)), 5.0);
    let mag_first = super::kits::num(sg.tile.get(&format!("{}.first_trigger_interval", MAG)), mag_iv);
    if mag_first > 0.0 && mag_iv > 0.0 {
        let lp: Rc<std::cell::RefCell<Option<crate::sim::hooks::SchedFn>>> = Default::default();
        let (sg1, st1, lp1) = (sg.clone(), st.clone(), lp.clone());
        let f: crate::sim::hooks::SchedFn = Rc::new(move |bt: &mut Battle, _s| {
            if !sargon_mine(bt, &sg1, e, &st1) { return; }
            let bind = super::kits::num(sg1.tile.get(&format!("{}.unmovable_duration", MAG)), 0.0);
            if bind > 0.0 { bt.apply_status(e, "bind", crate::sim::status::StatusOpts { duration: Some(bind), ..Default::default() }); }
            if bt.units[e].alive { sargon_pulse(bt, &sg1, e, MAG); }
            if sargon_mine(bt, &sg1, e, &st1) { let g = lp1.borrow().clone().unwrap(); bt.after(mag_iv, g, Owner::None, false); }
        });
        *lp.borrow_mut() = Some(f.clone());
        b.after(mag_first, f, Owner::None, false);
    }
    let lp2: Rc<std::cell::RefCell<Option<crate::sim::hooks::SchedFn>>> = Default::default();
    let (sg2, st2, l2) = (sg.clone(), st.clone(), lp2.clone());
    let f2: crate::sim::hooks::SchedFn = Rc::new(move |bt: &mut Battle, _s| {
        if !sargon_mine(bt, &sg2, e, &st2) { return; }
        if sargon_casting_covers(bt, &sg2, e) { sargon_pulse(bt, &sg2, e, MAG2); }
        if sargon_mine(bt, &sg2, e, &st2) { let g = l2.borrow().clone().unwrap(); bt.after(1.0, g, Owner::None, false); }
    });
    *lp2.borrow_mut() = Some(f2.clone());
    b.after(1.0, f2, Owner::None, false);
}
/// leave(e): untrack and drop the slow
fn sargon_leave(b: &mut Battle, sg: &SargonSand, e: usize) {
    let i = match sg.tracked.borrow().iter().position(|x| x.0 == e) { Some(i) => i, None => return };
    sg.tracked.borrow_mut().remove(i);
    if b.units[e].find_buff("bond:sargon:slow").is_some() { b.remove_buff_key(e, "bond:sargon:slow"); }
}
/// scan(): track the enemies now on sand (slow + arm on entry, slow refresh after), untrack the others
fn sargon_scan(b: &mut Battle, sg: &Rc<SargonSand>) {
    if sg.sand.borrow().is_empty() { return; }
    let mut seen: Vec<usize> = vec![];
    let mut i = 0usize;
    while i < b.enemies.len() {
        let e = b.enemies[i]; i += 1;
        seen.push(e);
        let on = b.units[e].alive && crate::sim::body::body_in_keys(&b.units[e], &sg.sand.borrow());
        if !on { if sg.tracked.borrow().iter().any(|x| x.0 == e) { sargon_leave(b, sg, e); } continue; }
        let st = sg.tracked.borrow().iter().find(|x| x.0 == e).map(|x| x.1.clone());
        match st {
            None => {
                let st: SargonEnemySt = Rc::new(std::cell::RefCell::new((None, None)));
                sg.tracked.borrow_mut().push((e, st.clone()));
                sargon_apply_slow(b, sg, e, &st);
                sargon_arm(b, sg, e, &st);
            }
            Some(st) => sargon_apply_slow(b, sg, e, &st),
        }
    }
    let keys: Vec<usize> = sg.tracked.borrow().iter().map(|x| x.0).collect();
    for e in keys { if !seen.contains(&e) { sargon_leave(b, sg, e); } }
}

/// core.js onUnitHit(battle, unit, fn): one shared `hit` hook dispatching to the handlers of the damage's source
type UnitHits = std::cell::RefCell<Vec<(usize, Vec<crate::sim::hooks::HookFn>)>>;
fn on_unit_hit(b: &mut Battle, unit: usize, f: crate::sim::hooks::HookFn) {
    let st: Rc<UnitHits> = match b.ext.get("bonds:core:hit") { Some(x) => x.clone().downcast::<UnitHits>().unwrap(), None => {
        let m: Rc<UnitHits> = Rc::new(Default::default());
        b.ext.insert("bonds:core:hit", m.clone());
        let s2 = m.clone();
        b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let src = match c.source { Some(s) => s, None => return };
            let list = s2.borrow().iter().find(|x| x.0 == src).map(|x| x.1.clone());
            if let Some(list) = list { for f in list { f(bt, c); } }
        }), 0.0, Owner::None, false);
        m
    } };
    let mut g = st.borrow_mut();
    match g.iter_mut().find(|x| x.0 == unit) { Some(x) => x.1.push(f), None => g.push((unit, vec![f])) }
}
/// core.js installKjerag(battle, pid, bb, members): members deal ×base; vs 寒冷 / 冻结 enemies ×(ex + per·L) instead
/// (the 6-member cold wind needs reached(power_bond_char_cnt), which 规程 passes as 0: never on version data)
fn install_kjerag_core(b: &mut Battle, pid: &str, bb: &serde_json::Map<String, Value>, members: &[usize]) {
    let base = super::kits::num(bb.get("base_damage_scale"), 1.0);
    for &u in members { passive_buff(b, u, "bond:kjerag", vec![("dmgDealtMul".into(), base)]); }
    let (ex, per) = (super::kits::num(bb.get("base_ex_damage_scale"), base), super::kits::num(bb.get("ex_damage_scale_per_stack"), 0.0));
    for &u in members {
        let p = pid.to_string();
        on_unit_hit(b, u, Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let t = match c.target { Some(t) => t, None => return };
            if bt.units[t].side != Side::Enemy || !bt.units[t].alive { return; }
            let d = match &c.info { Some(d) => d.clone(), None => return };
            let f = bt.units[t].s().flags;
            if !f.has("cold") && !f.has("freeze") { return; }
            let target = ex + per * bond_layers(bt, &p, "kjeragShip");
            if base > 0.0 && target > 0.0 { d.borrow_mut().mul *= target / base; }
        }));
    }
}
/// core.js prdConstant(p): the pseudo-random-distribution constant C whose long-run proc rate with P(n) = min(1, C·n)
/// equals p (bisection, 50 steps; cached in JS — a pure function of p)
fn prd_constant(p: f64) -> f64 {
    if !(p > 0.0) { return 0.0; }
    if p >= 1.0 { return 1.0; }
    let rate = |c: f64| {
        let (mut exp, mut not_yet) = (0.0f64, 1.0f64);
        let n_max = (1.0 / c).ceil() + 1.0;
        let mut n = 1.0;
        while n <= n_max && not_yet > 0.0 {
            let pn = crate::jsmath::min(1.0, n * c);
            exp += n * not_yet * pn;
            not_yet *= 1.0 - pn;
            n += 1.0;
        }
        if exp > 0.0 { 1.0 / exp } else { 1.0 }
    };
    let (mut lo, mut hi) = (0.0f64, p);
    for _ in 0..50 { let mid = (lo + hi) / 2.0; if rate(mid) < p { lo = mid; } else { hi = mid; } }
    (lo + hi) / 2.0
}
/// core.js siracusaRolls(dmg): splash, sourceless, element, dot / periodic / addition / item / hpLoss and bond:* hits do not roll
fn siracusa_rolls(d: &DmgInfo) -> bool {
    if d.is_splash || d.sourceless || d.typ == "element" || d.typ == "elemental" { return false; }
    !d.tags.iter().any(|t| matches!(t.as_str(), "dot" | "periodic" | "addition" | "item" | "hpLoss") || t.starts_with("bond:"))
}
/// core.js onUnitDamaged(battle, unit, fn): one shared `damaged` hook dispatching to the handlers of the damage's source
fn on_unit_damaged(b: &mut Battle, unit: usize, f: crate::sim::hooks::HookFn) {
    let st: Rc<UnitHits> = match b.ext.get("bonds:core:damaged") { Some(x) => x.clone().downcast::<UnitHits>().unwrap(), None => {
        let m: Rc<UnitHits> = Rc::new(Default::default());
        b.ext.insert("bonds:core:damaged", m.clone());
        let s2 = m.clone();
        b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let src = match c.source { Some(s) => s, None => return };
            let list = s2.borrow().iter().find(|x| x.0 == src).map(|x| x.1.clone());
            if let Some(list) = list { for f in list { f(bt, c); } }
        }), 0.0, Owner::None, false);
        m
    } };
    let mut g = st.borrow_mut();
    match g.iter_mut().find(|x| x.0 == unit) { Some(x) => x.1.push(f), None => g.push((unit, vec![f])) }
}
/// core.js installSiracusa(battle, pid, bb, members) (盟约; V3_1_1's bondeffect_siracusa): a member's deployment → ASPD
/// for base + per·L s; at 6 also 隐匿 for as long; then a hit by a member that is hidden or was within end_duration s of
/// its stealth ending rolls a PRD proc (shared counter) for base_damage + damage_per_stack·L true damage and fear
fn install_siracusa_core(b: &mut Battle, pid: &str, bb: &serde_json::Map<String, Value>, members: Vec<usize>) {
    let members = Rc::new(members);
    let six = reached(b, pid, "siracusaShip", nb(bb, "power_bond_char_cnt"));
    let end = nb(bb, "end_duration");
    // unit.mem.siraStealthEnd (only this installer reads it): unit → time (∞ while the stealth runs)
    let stealth_end: Rc<std::cell::RefCell<Vec<(usize, f64)>>> = Default::default();
    { let (p, m, bb, se) = (pid.to_string(), members.clone(), bb.clone(), stealth_end.clone());
      b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let u = match c.unit { Some(u) if m.contains(&u) => u, _ => return };
        let l = bond_layers(bt, &p, "siracusaShip");
        let dur = nb(&bb, "base_duration") + nb(&bb, "duration_per_stack") * l;
        if !(dur > 0.0) { return; }
        let mut bs = BuffSpec::new("bond:siracusa"); bs.duration = Some(dur);
        bs.mods = Some(vec![("aspd".into(), nb(&bb, "base_attack_speed") + nb(&bb, "attack_speed_per_stack") * l)]);
        bt.add_buff(u, bs);
        if !six { return; }
        { let mut g = se.borrow_mut(); match g.iter_mut().find(|x| x.0 == u) { Some(x) => x.1 = f64::INFINITY, None => g.push((u, f64::INFINITY)) } }
        let off: BuffFn = { let se = se.clone(); Rc::new(move |b3: &mut Battle, uu: UId, _bf: &crate::sim::BuffRef, _dt: f64| {
            let now = b3.time; let mut g = se.borrow_mut(); match g.iter_mut().find(|x| x.0 == uu) { Some(x) => x.1 = now, None => g.push((uu, now)) }
        }) };
        let mut st = BuffSpec::new("bond:siracusa:stealth"); st.duration = Some(dur);
        st.flags = Some(Flags::of(&["stealth"])); st.status = Some("stealth".into());
        st.on_expire = Some(off.clone()); st.on_remove = Some(off);
        bt.add_buff(u, st);
      }), 0.0, Owner::None, false); }
    if !six { return; }
    let c = prd_constant(nb(bb, "prob"));
    if !(c > 0.0) { return; }
    let n = Rc::new(std::cell::Cell::new(0.0f64));
    for &u in members.iter() {
        let (p, bb, se, n) = (pid.to_string(), bb.clone(), stealth_end.clone(), n.clone());
        on_unit_damaged(b, u, Rc::new(move |bt: &mut Battle, cx: &mut Ctx| {
            let (src, t) = match (cx.source, cx.target) { (Some(s), Some(t)) => (s, t), _ => return };
            if bt.units[t].side != Side::Enemy || !bt.units[t].alive { return; }
            let ok = match &cx.info { Some(d) => siracusa_rolls(&d.borrow()), None => false };
            if !ok { return; }
            // num(u.mem.siraStealthEnd, -Infinity): the ∞ of a running stealth is not finite → -∞ (the flag decides then)
            let se_t = se.borrow().iter().find(|x| x.0 == src).map(|x| x.1).filter(|x| x.is_finite()).unwrap_or(f64::NEG_INFINITY);
            let hidden = bt.units[src].s().flags.has("stealth") || bt.time <= se_t + end + 1e-9;
            if !hidden { return; }
            n.set(n.get() + 1.0);
            if !(bt.rng.next() < crate::jsmath::min(1.0, c * n.get())) { return; }
            n.set(0.0);
            let amount = nb(&bb, "base_damage") + nb(&bb, "damage_per_stack") * bond_layers(bt, &p, "siracusaShip");
            if amount > 0.0 { bt.deal_damage(Some(src), t, crate::sim::attack::DmgOpts { amount, typ: "true".into(), can_dodge: Some(false), tags: vec!["bond:siracusa".into()], ..Default::default() }); }
            let fear = nb(&bb, "fear");
            if bt.units[t].alive && fear > 0.0 { bt.apply_status(t, "fear", crate::sim::status::StatusOpts { duration: Some(fear), source: Some(src), ..Default::default() }); }
        }));
    }
}
/// devices.js kjeragColdWind(battle, pid, bb) → startColdWind: every `interval` s (first gust after one interval) every
/// live, unhidden enemy becomes 寒冷 for base_time + time_per_stack × the live 谢拉格 layers (no owner, not holding the battle)
fn kjerag_cold_wind(b: &mut Battle, pid: &str, bb: &serde_json::Map<String, Value>) {
    let iv = super::kits::num(bb.get("bond_eff_kjerag[storm].interval"), 0.0);
    let base = super::kits::num(bb.get("bond_eff_kjerag[storm].base_time"), 0.0);
    let per = super::kits::num(bb.get("bond_eff_kjerag[storm].time_per_stack"), 0.0);
    if !(iv > 0.0) { return; }
    let p = pid.to_string();
    let gust: Rc<dyn Fn(&mut Battle)> = Rc::new(move |bt: &mut Battle| {
        if bt.finished { return; }
        let dur = base + per * effective_bond_layers(bt, &p, "kjeragShip");
        if !(dur > 0.0) { return; }
        for e in bt.enemies.clone() {
            if !bt.units[e].alive || bt.units[e].hidden { continue; }
            bt.apply_status(e, "cold", crate::sim::status::StatusOpts { duration: Some(dur), source: None, ..Default::default() });
        }
    });
    b.after(iv, Rc::new(move |bt: &mut Battle, _s: &crate::sim::hooks::SchedRef| {
        gust(bt);
        let g2 = gust.clone();
        bt.every(iv, Rc::new(move |bt2: &mut Battle, _s2: &crate::sim::hooks::SchedRef| g2(bt2)), Owner::None, false);
    }), Owner::None, false);
}
/// regulation.js nearestOpen(battle, fromR, fromC, radius): the nearest (Manhattan) free standable tile within `radius` (Chebyshev)
fn nearest_open(b: &Battle, fr: i32, fc: i32, radius: i32) -> Option<(i32, i32)> {
    let rc = b.rect;
    let mut best = None; let mut bd = i32::MAX;
    for r in rc.r0..=rc.r1 { for c in rc.c0..=rc.c1 {
        if (r - fr).abs().max((c - fc).abs()) > radius { continue; }
        if !b.grid.can_stand(r, c, false) { continue; }
        if b.unit_at(r, c).is_some() || b.down_on(r, c, None) { continue; }
        let d = (r - fr).abs() + (c - fc).abs();
        if d < bd { bd = d; best = Some((r, c)); }
    } }
    best
}
/// regulation.js installKjerag2: the 盟约 谢拉格 damage (without its cold wind); 6: at battle start the 雪山巨人 (the enemy
/// record enemy_9024_acsgnt as an allied token, ATK / HP by floor(layers / BondBuff.stackStep)) near the first member
fn install_kjerag2(b: &mut Battle, pid: &str, eff: &str, members: Vec<usize>) {
    const GIANT: &str = "enemy_9024_acsgnt";
    let bb = bb_of(b, "kjeragShip", eff, "act3autochess_bond_eff_kjerag");
    let mut legacy = bb.clone(); legacy.insert("power_bond_char_cnt".into(), 0.into());
    install_kjerag_core(b, pid, &legacy, &members);
    let power = bb_of(b, "kjeragShip", eff, "act3autochess_bond_eff_kjerag_power");
    let pc = power.get("power_bond_char_cnt").filter(|x| crate::jsv::truthy(Some(x))).or(bb.get("power_bond_char_cnt")).cloned();
    if !reached(b, pid, "kjeragShip", super::kits::num(pc.as_ref(), 0.0)) { return; }
    let p = pid.to_string();
    b.on("battleStart", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
        let anchor = match members.first() { Some(&a) => a, None => return };
        let tile = match nearest_open(bt, bt.units[anchor].tile_r, bt.units[anchor].tile_c, 5) { Some(t) => t, None => return };
        let raw = match bt.data.get_enemy(GIANT) { Some(e) => e.raw.clone(), None => return };
        if raw.is_null() { return; }
        let tb = raw.get("talents").and_then(|t| t.get("bb")).cloned().unwrap_or(Value::Object(Default::default()));
        let n = |k: &str, d: f64| super::kits::num(tb.get(k), d);
        let step = n("BondBuff.stackStep", 0.0);
        let steps = if step > 0.0 { (bond_layers(bt, &p, "kjeragShip") / step).floor() } else { 0.0 };
        let atk_mul = 1.0 + n("BondBuff.base_atk", 0.0) + n("BondBuff.attack_per_stack", 0.0) * steps;
        let hp_mul = 1.0 + n("BondBuff.base_max_hp", 0.0) + n("BondBuff.max_hp_per_stack", 0.0) * steps;
        let st = raw.get("stats").cloned().unwrap_or(Value::Object(Default::default()));
        let block_cnt = n("BlockEnemy.block_cnt", super::kits::num(st.get("blockCnt"), f64::NAN));
        let stats = vec![("atk".to_string(), super::kits::num(st.get("atk"), 0.0) * atk_mul), ("maxHp".to_string(), super::kits::num(st.get("maxHp"), 0.0) * hp_mul),
            ("blockCnt".to_string(), block_cnt), ("moveSpeed".to_string(), super::kits::num(st.get("moveSpeed"), 0.4)), ("rangeRadius".to_string(), super::kits::num(st.get("rangeRadius"), 2.4))];
        // def: { ...raw, id, profession CASTER, attackKind ranged, dmgType arts, canHitFly, projectile bolt, rangeGrid [[0, 0]] }
        let mut d: Value = (*raw).clone();
        for (k, v) in [("id", Value::from(GIANT)), ("profession", "CASTER".into()), ("attackKind", "ranged".into()), ("dmgType", "arts".into()), ("canHitFly", true.into()), ("projectile", "bolt".into()), ("rangeGrid", serde_json::json!([[0, 0]]))] { d[k] = v; }
        let def = Rc::new(crate::sim::summons::normalize_inline_token(GIANT, &d));
        let kit = giant_kit(&raw);
        spawn_pursuer_token(bt, anchor, def, tile.0, tile.1, stats, kit);
    }), 0.0, Owner::None, true);
}
/// battle.spawnToken(anchor, id, row, col, { def, anySource, lethaniaPursuit: true, position: { x: col, y: row }, stats, kit }):
/// an allied token of the anchor's player that pursues on continuous coordinates (no `_occ` check)
fn spawn_pursuer_token(b: &mut Battle, owner: usize, def: Rc<crate::sim::defs::OpDef>, row: i32, col: i32, stats: Vec<(String, f64)>, kit: super::Kit) -> Option<usize> {
    let pid = b.units[owner].owner_id.clone();
    let pi = b.player_index(pid.as_deref()).or(b.units[owner].player);
    if !b.grid.in_rect(row, col) { return None; }
    let dir = b.units[owner].dir;
    let skin = b.units[owner].skin.clone();
    let u = b.make_ally(pi, def, Kind::Token, row, col, None, dir, skin);
    b.units[u].owner_unit = Some(owner);
    b.units[u].mem.insert("lethaniaPursuit".into(), true.into()); b.units[u].leth_pursuit = true;
    b.mem.insert("_lethaniaPursuers".into(), true.into()); b.mem_bits |= 2;
    for (k, v) in &stats {
        if !v.is_finite() { continue; }
        let x = &mut b.units[u].base;
        match k.as_str() { "maxHp" => x.max_hp = *v, "atk" => x.atk = *v, "blockCnt" => x.block_cnt = *v, "moveSpeed" => x.move_speed = *v, "rangeRadius" => x.range_radius = *v, o => todo!("spawnToken stats key {}", o) }
    }
    b.setup_unit_with(u, Some(kit));
    if !b.deploy(u, crate::sim::deploy::DeployOpts { mobile_position: Some((col as f64, row as f64)), ..Default::default() }) {
        b.units[u].removed = true; b.off_owner(&Owner::Unit(u)); return None;
    }
    Some(u)
}
const GIANT_SIT: &str = "kjerag:giant:sit";
/// regulation.js giantKit(raw): 不眠雪山 — 覆雪坐定 (noMove, sit splash, FrozenBreak) ⇄ 覆雪苏醒 (pursuit, wake splash)
fn giant_kit(raw: &Value) -> super::Kit {
    let tb = raw.get("talents").and_then(|t| t.get("bb")).cloned().unwrap_or(Value::Null);
    let skill_bb = |key: &str| raw.get("skills").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|s| s.get("prefabKey").and_then(|x| x.as_str()) == Some(key)).and_then(|s| s.get("bb").cloned())).unwrap_or(Value::Null);
    let st = raw.get("stats").cloned().unwrap_or(Value::Null);
    let radius = super::kits::num(st.get("rangeRadius"), 2.4);
    let sit_splash = super::kits::num(tb.get("BlockEnemy.attack@ability_range_radius"), 1.5);
    let wake_splash = super::kits::num(skill_bb("PowerAttack").get("range_radius"), 1.1);
    let wake_after = super::kits::num(tb.get("SwitchMode.interval"), 5.0);
    let sit_range = super::kits::num(skill_bb("Switch2Snowy").get("range_radius"), 0.8);
    let frozen_scale = super::kits::num(tb.get("FrozenBreak.atk_scale"), 3.5);
    let set_splash = |bt: &mut Battle, unit: usize, r: f64| {
        if let Some(p0) = bt.units[unit].profile.as_ref() { if p0.splash_radius != r { let mut p = (**p0).clone(); p.splash_radius = r; bt.units[unit].profile = Some(Rc::new(p)); } }
    };
    let sit = Rc::new(move |bt: &mut Battle, unit: usize| {
        bt.units[unit].mem.insert("kjeragMode".into(), "sit".into());
        bt.units[unit].mem.insert("kjeragQuiet".into(), 0.into());
        set_splash(bt, unit, sit_splash);
        // install runs before deploy, while the token is still not alive (allowDead)
        let mut bs = BuffSpec::new(GIANT_SIT); bs.persist = true; bs.refresh = Some(Refresh::Replace); bs.allow_dead = true; bs.flags = Some(Flags::of(&["noMove"]));
        bt.add_buff(unit, bs);
    });
    let wake = Rc::new(move |bt: &mut Battle, unit: usize| {
        bt.units[unit].mem.insert("kjeragMode".into(), "awake".into());
        bt.units[unit].mem.insert("kjeragQuiet".into(), 0.into());
        set_splash(bt, unit, wake_splash);
        bt.remove_buff_key(unit, GIANT_SIT);
    });
    super::Kit {
        trait_: Some(super::ProfileOv { attack: Some("ranged".into()), dmg_type: Some("arts".into()), projectile: Some("bolt".into()), can_hit_fly: Some(true), attack_range_radius: Some(radius),
            strict_attack_range: Some(true), splash_radius: Some(sit_splash), splash_scale: Some(1.0), ..Default::default() }),
        install: Some(Rc::new(move |bt: &mut Battle, unit: usize| {
            bt.units[unit].motion = "GROUND".into();
            sit(bt, unit);
            bt.on("attack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.attacker == Some(unit) && !c.is_skill { b2.units[unit].mem.insert("kjeragQuiet".into(), 0.into()); }
            }), 0.0, Owner::Unit(unit), false);
            bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.source != Some(unit) || b2.units[unit].mem.get("kjeragMode").and_then(|x| x.as_str()) != Some("sit") { return; }
                let d = match &c.info { Some(d) if !d.borrow().cancel => d.clone(), _ => return };
                let t = match c.target { Some(t) => t, None => return };
                if b2.units[t].find_buff("freeze").is_none() { return; }
                d.borrow_mut().mul *= frozen_scale;
                b2.remove_buff_key(t, "freeze");
            }), 0.0, Owner::Unit(unit), false);
            let (sit2, wake2) = (sit.clone(), wake.clone());
            bt.on("tick", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if !b2.units[unit].alive { return; }
                let dt = c.dt;
                if b2.units[unit].mem.get("kjeragMode").and_then(|x| x.as_str()) == Some("sit") {
                    set_splash(b2, unit, sit_splash);
                    let q = super::kits::num(b2.units[unit].mem.get("kjeragQuiet"), 0.0) + dt;
                    b2.units[unit].mem.insert("kjeragQuiet".into(), q.into());
                    if q + 1e-9 >= wake_after { wake2(b2, unit); }
                } else {
                    set_splash(b2, unit, wake_splash);
                    let r2 = sit_range * sit_range;
                    let mut i = 0;
                    while i < b2.enemies.len() {
                        let e = b2.enemies[i]; i += 1;
                        if !b2.units[e].alive || !b2.units[e].deployed { continue; }
                        let (dx, dy) = (b2.units[e].x - b2.units[unit].x, b2.units[e].y - b2.units[unit].y);
                        if dx * dx + dy * dy <= r2 + 1e-9 { sit2(b2, unit); break; }
                    }
                }
                super::lethania::pursue_ground_enemy(b2, unit, dt);
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}

// ---- regulation.js helpers shared by the 规程 effects below
type DmgInfo = crate::sim::attack::DamageInfo;
/// regulation.js tagged(dmg, tag)
fn tagged(d: &DmgInfo, tag: &str) -> bool { d.tags.iter().any(|t| t == tag) }
/// regulation.js rider(dmg): 流失, element (gauge / 元素伤害), ADDITION and addition / dot / periodic instances
fn rider(d: &DmgInfo) -> bool {
    tagged(d, "hpLoss") || d.typ == "element" || d.typ == "elemental" || d.attack_type == "ADDITION" || d.tags.iter().any(|t| t == "addition" || t == "dot" || t == "periodic")
}
/// regulation.js kazimierzRiderSkips(dmg): a cancelled modifier, 流失, or attack type ADDITION (addition / bond:kazimierz tags)
fn kazimierz_rider_skips(d: &DmgInfo) -> bool {
    d.cancel || tagged(d, "hpLoss") || d.attack_type == "ADDITION" || tagged(d, "addition") || tagged(d, "bond:kazimierz")
}
/// regulation.js arcaneRiderSkips(dmg): a cancelled modifier, 流失, or attack type ADDITION (addition / bond:arcane tags)
fn arcane_rider_skips(d: &DmgInfo) -> bool {
    d.cancel || tagged(d, "hpLoss") || d.attack_type == "ADDITION" || tagged(d, "addition") || tagged(d, "bond:arcane")
}
/// regulation.js kazimierzRiderDefers / arcaneRiderDefers(dmg): element, dot and periodic hits get the rider next tick
fn rider_defers(d: &DmgInfo) -> bool { d.typ == "element" || d.typ == "elemental" || tagged(d, "dot") || tagged(d, "periodic") }
/// regulation.js inRadius(u, x, y, r)
fn in_radius(b: &Battle, u: usize, x: f64, y: f64, r: f64) -> bool { let (dx, dy) = (b.units[u].x - x, b.units[u].y - y); dx * dx + dy * dy <= r * r + 1e-9 }
/// num(u.s.atk)
fn atk_of(b: &mut Battle, u: usize) -> f64 { let a = b.units[u].s().atk; if a.is_finite() { a } else { 0.0 } }
fn revived_by(c: &Ctx) -> bool { c.extra.get("revivedBy").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false) }
/// support isGroundOp(u): a melee-position operator
fn is_ground_op(b: &Battle, u: usize) -> bool { b.units[u].kind == Kind::Op && b.units[u].def.op().position == "MELEE" }
/// support isRangedOp(u) (origin/dev 8772b8fc, SH_DEV_FIXES=precision): 「远程干员」 — an operator of position RANGED, or one
/// that may also stand on a ranged tile (simdata `placeOnRanged`, else shared/highGround.js meleeOnHighGround of its record)
fn is_ranged_op(b: &Battle, u: usize) -> bool {
    if b.units[u].kind != Kind::Op { return false; }
    let d = b.units[u].def.op();
    d.position == "RANGED" || d.v.get("placeOnRanged") == Some(&Value::Bool(true)) || melee_on_high_ground(&d.raw)
}
/// shared/highGround.js meleeOnHighGround(rec): a MELEE record with `placeOnRanged: true` (build-data's flag) or whose trait
/// without a module (`traitBase || trait`) reads 「可以放置于远程位」 (the 推击手 / 钩索师 branch trait)
fn melee_on_high_ground(rec: &Value) -> bool {
    if rec.get("position").and_then(|x| x.as_str()) != Some("MELEE") { return false; }
    if rec.get("placeOnRanged") == Some(&Value::Bool(true)) { return true; }
    let t = rec.get("traitBase").filter(|x| crate::jsv::truthy(Some(x))).or_else(|| rec.get("trait"));
    t.and_then(|t| t.get("desc")).and_then(|x| x.as_str()).map(|s| s.contains("可以放置于远程位")).unwrap_or(false)
}

/// regulation.js installYan2: members ATK +(base + per·L); 6: every non-rider hit of a member adds a random element's
/// gauge (ATK × scale); 6 (enemy): every 0.5 s the enemies' burst locks run (rate) faster
/// RandomSetter over [1, 6) floored: 1 SANITY 神经, 2 WATER 侵蚀, 3 FIRE 灼燃, 4 DARK 凋亡, 5 ANGER 狂躁 (necrosis stands in —
/// still at a3944330, though the engine has the `rampage` gauge since V3_1_1: JS left it for the maintainer)
const YAN_ELEMENTS: [&str; 5] = ["neural", "erosion", "burn", "apoptosis", "necrosis"];
fn install_yan2(b: &mut Battle, pid: &str, eff: &str, members: Vec<usize>) {
    let bb = bb_of(b, "yanShip", eff, "act3autochess_bond_eff_yan");
    let enemy = bb_of(b, "yanShip", eff, "act3autochess_bond_eff_yan[enemy]");
    let members = Rc::new(members);
    let apply: Rc<dyn Fn(&mut Battle)> = { let (p, m, bb) = (pid.to_string(), members.clone(), bb.clone()); Rc::new(move |bt: &mut Battle| {
        let mods = direct_mods(nb(&bb, "atk_base") + nb(&bb, "atk_per_stack") * bond_layers(bt, &p, "yanShip"), 0.0, 0.0);
        for &u in m.iter() { passive_buff(bt, u, "bond:yan", mods.clone()); }
    }) };
    apply(b);
    on_layers(b, pid, "yanShip", apply);
    { let (p, m, bb) = (pid.to_string(), members.clone(), bb.clone());
      b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let u = match c.source { Some(u) if m.contains(&u) => u, _ => return };
        let t = match c.target { Some(t) if bt.units[t].side == Side::Enemy && bt.units[t].alive => t, _ => return };
        let d = match &c.info { Some(d) => d.clone(), None => return };
        if { let x = d.borrow(); rider(&x) || tagged(&x, "bond:yan") } { return; }
        if !reached(bt, &p, "yanShip", nb(&bb, "power_bond_char_cnt")) { return; }
        let scale = scaled(&bb, "ex_atk_scale_base", "ex_atk_scale_per_stack", bond_layers(bt, &p, "yanShip"), "ex_atk_scale_max");
        if !(scale > 0.0) { return; }
        let roll = (bt.rng.next() * YAN_ELEMENTS.len() as f64).floor() as usize;
        // SH_DEV_FIXES=rampage (upstream 7572afaa, PR #1074): ElementType 5 ANGER is the 狂躁 gauge (the same roll, the
        // same rng draw). Off = a3944330's stand-in, necrosis.
        let element = if roll == 4 && crate::devfix::on(crate::devfix::RAMPAGE) { "rampage" } else { YAN_ELEMENTS.get(roll).copied().unwrap_or("burn") };
        let amount = scale * atk_of(bt, u);
        // battle.dealElementDamage({ source: u, target: t, amount, element, tags })
        bt.deal_damage_req(Some(u), Some(u), t, crate::sim::attack::DmgOpts { amount, typ: "element".into(), element: Some(element.into()), tags: vec!["bond:yan".into()], ..Default::default() }, None);
      }), 0.0, Owner::None, false); }
    if !reached(b, pid, "yanShip", nb(&enemy, "power_bond_char_cnt")) { return; }
    let p = pid.to_string();
    b.every(0.5, Rc::new(move |bt: &mut Battle, _s| {
        let rate = scaled(&enemy, "ep_break_recover_speed_base", "ep_break_recover_speed_per_stack", bond_layers(bt, &p, "yanShip"), "ep_break_recover_speed_max");
        if !(rate > 0.0) { return; }
        for i in 0..bt.enemies.len() {
            let e = bt.enemies[i];
            if !bt.units[e].alive { continue; }
            for bf in &bt.units[e].buffs {
                let mut x = bf.borrow_mut();
                if x.flags.map(|f| f.has("burstLock")).unwrap_or(false) && x.time_left.is_finite() { x.time_left -= 0.5 * rate; }
            }
        }
    }), Owner::None, false);
}

/// regulation.js installSiracusa2: a member's deployment → ASPD for a while; 6: a member's non-rider hit has `prob` to put a
/// random abnormal status on its target, and every second each enemy with ≥ limit abnormal states hurts the enemies around it
const SIRACUSA_STATUS: [&str; 6] = ["stun", "fear", "attract", "cold", "palsy", "groundbind"];
/// regulation.js abnormalCount(u)
fn abnormal_count(b: &mut Battle, u: usize) -> f64 {
    let f = b.units[u].s().flags;
    let mut n = 0.0;
    for k in ["stun", "cold", "fear", "attract", "groundbind"] { if f.has(k) { n += 1.0; } }
    if b.units[u].buffs.iter().any(|x| x.borrow().status.as_deref() == Some("palsy")) { n += 1.0; }
    n
}
fn install_siracusa2(b: &mut Battle, pid: &str, eff: &str, members: Vec<usize>) {
    let bb = bb_of(b, "siracusaShip", eff, "act3autochess_bond_eff_siracusa");
    let members = Rc::new(members);
    let six = reached(b, pid, "siracusaShip", nb(&bb, "power_bond_char_cnt"));
    { let (p, m, bb) = (pid.to_string(), members.clone(), bb.clone());
      b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let u = match c.unit { Some(u) if m.contains(&u) => u, _ => return };
        let l = bond_layers(bt, &p, "siracusaShip");
        let dur = nb(&bb, "base_duration") + nb(&bb, "duration_per_stack") * l;
        if !(dur > 0.0) { return; }
        let mut bs = BuffSpec::new("bond:siracusa"); bs.duration = Some(dur);
        bs.mods = Some(vec![("aspd".into(), nb(&bb, "base_attack_speed") + nb(&bb, "attack_speed_per_stack") * l)]);
        bt.add_buff(u, bs);
      }), 0.0, Owner::None, false); }
    if !six { return; }
    let prob = nb(&bb, "prob");
    // siracusa_power create_cd 0.2 (EnsureBlackboardDefaultValue): a member does not roll again within 0.2 s of an
    // affliction; a miss does not start the window
    let create_cd = 0.2;
    let next_at: Rc<std::cell::RefCell<Vec<(usize, f64)>>> = Default::default();
    { let (p, m, bb) = (pid.to_string(), members.clone(), bb.clone());
      b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let u = match c.source { Some(u) if m.contains(&u) => u, _ => return };
        let t = match c.target { Some(t) if bt.units[t].side == Side::Enemy && bt.units[t].alive => t, _ => return };
        let d = match &c.info { Some(d) => d.clone(), None => return };
        if { let x = d.borrow(); rider(&x) || tagged(&x, "bond:siracusa") } { return; }
        let now = bt.time;
        if now + 1e-9 < next_at.borrow().iter().find(|x| x.0 == u).map(|x| x.1).unwrap_or(0.0) { return; }
        if !(bt.rng.next() < prob) { return; }
        { let mut g = next_at.borrow_mut(); match g.iter_mut().find(|x| x.0 == u) { Some(x) => x.1 = now + create_cd, None => g.push((u, now + create_cd)) } }
        let dur = scaled(&bb, "ab_buff_duration_base", "ab_buff_duration_per_stack", bond_layers(bt, &p, "siracusaShip"), "ab_buff_duration_max");
        let status = SIRACUSA_STATUS.get((bt.rng.next() * SIRACUSA_STATUS.len() as f64).floor() as usize).copied();
        if let Some(s) = status { if dur > 0.0 { bt.apply_status(t, s, crate::sim::status::StatusOpts { duration: Some(dur), source: Some(u), ..Default::default() }); } }
      }), 0.0, Owner::None, false); }
    let limit = super::kits::num(bb.get("abnormal_buff_count_limit"), 2.0);
    let (p, m) = (pid.to_string(), members);
    b.every(1.0, Rc::new(move |bt: &mut Battle, _s| {
        let amount = nb(&bb, "damage_value_base") + nb(&bb, "damage_value_per_stack") * bond_layers(bt, &p, "siracusaShip");
        if !(amount > 0.0) { return; }
        let credit = m.first().copied();
        // `for (const e of battle.enemies)`: the live array, by index
        let mut i = 0;
        while i < bt.enemies.len() {
            let e = bt.enemies[i];
            i += 1;
            if !bt.units[e].alive || abnormal_count(bt, e) < limit { continue; }
            let mut j = 0;
            while j < bt.enemies.len() {
                let o = bt.enemies[j];
                j += 1;
                let (ex, ey) = (bt.units[e].x, bt.units[e].y);
                if !bt.units[o].alive || !in_radius(bt, o, ex, ey, 1.1) { continue; }
                bt.deal_damage_req(None, credit, o, crate::sim::attack::DmgOpts { amount, typ: "true".into(), attack_type: Some("BUFF".into()), tags: vec!["bond:siracusa".into(), "periodic".into()], ..Default::default() }, None);
            }
        }
    }), Owner::None, false);
}

/// core.js installKazimierz(battle, pid, bb, members): every deployment of one of the player's operators (initial ones
/// included) → members ATK +atk_when_born, total ≤ base_max_atk_when_born + max_atk_when_born_per_stack·L
fn install_kazimierz_core(b: &mut Battle, pid: &str, bb: &serde_json::Map<String, Value>, members: &Rc<Vec<usize>>) {
    let deploys = Rc::new(std::cell::Cell::new(0.0f64));
    let apply: Rc<dyn Fn(&mut Battle)> = { let (p, m, bb, d) = (pid.to_string(), members.clone(), bb.clone(), deploys.clone()); Rc::new(move |bt: &mut Battle| {
        let cap = nb(&bb, "base_max_atk_when_born") + nb(&bb, "max_atk_when_born_per_stack") * bond_layers(bt, &p, "kazimierzShip");
        let bonus = crate::jsmath::max(0.0, crate::jsmath::min(cap, d.get() * nb(&bb, "atk_when_born")));
        if !(bonus > 0.0) { return; }
        for &u in m.iter() { passive_buff(bt, u, "bond:kazimierz", direct_mods(bonus, 0.0, 0.0)); }
    }) };
    { let (p, d, a) = (pid.to_string(), deploys.clone(), apply.clone());
      b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let u = match c.unit { Some(u) => u, None => return };
        if bt.units[u].kind != Kind::Op || bt.units[u].owner_id.as_deref() != Some(p.as_str()) { return; }
        d.set(d.get() + 1.0);
        a(bt);
      }), 0.0, Owner::None, false); }
    on_layers(b, pid, "kazimierzShip", apply);
    if !reached(b, pid, "kazimierzShip", nb(bb, "power_bond_char_cnt")) { return; }
    // the 盟约 6-member parts (no V3_1 blackboard carries them)
    if nb(bb, "damage_interval") > 0.0 && nb(bb, "damage_atk_scale") > 0.0 { todo!("盟约 卡西米尔 6: the blocking members' pulse"); }
    if nb(bb, "pure_atk_scale") > 0.0 { todo!("盟约 卡西米尔 6: the non-blocking members' true ADDITION damage"); }
}
/// regulation.js installKazimierz2: the 盟约 ATK stacking; 6: a member's [ex_damage] window (ex_damage_duration, default 20 s,
/// restarted — not extended — by every new deployment and every skill cast) makes its hits carry ATK × |scale| true
/// ADDITION damage (element / dot / periodic hits: one tick later); a ground member knocked out is replaced from the bench
fn install_kazimierz2(b: &mut Battle, pid: &str, eff: &str, members: Vec<usize>) {
    let bb = bb_of(b, "kazimierzShip", eff, "act3autochess_bond_eff_kazimierz");
    let members = Rc::new(members);
    install_kazimierz_core(b, pid, &bb, &members);
    if !reached(b, pid, "kazimierzShip", nb(&bb, "power_bond_char_cnt")) { return; }
    let duration = super::kits::num(bb.get("ex_damage_duration"), 20.0);
    let until: Rc<std::cell::RefCell<Vec<(usize, f64)>>> = Default::default();
    let member = { let p = pid.to_string(); Rc::new(move |bt: &Battle, u: usize| bt.units[u].owner_id.as_deref() == Some(p.as_str()) && is_member(bt, u, "kazimierzShip")) };
    let open = { let un = until.clone(); Rc::new(move |u: usize, at: f64| { if duration > 0.0 { let mut g = un.borrow_mut(); match g.iter_mut().find(|x| x.0 == u) { Some(x) => x.1 = at + duration, None => g.push((u, at + duration)) } } }) };
    for &u in members.iter() { if on_field(b, u) { let da = b.units[u].deployed_at; open(u, if da.is_finite() { da } else { b.time }); } }
    { let (mb, op) = (member.clone(), open.clone());
      // a tile move also emits deploy (battle/tiles.js); ON_BUFF_START is a new deployment, not a move
      b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let u = match c.unit { Some(u) => u, None => return };
        if crate::jsv::truthy(c.extra.get("move")) || !mb(bt, u) { return; }
        op(u, bt.time);
      }), 0.0, Owner::None, false); }
    { let (mb, op) = (member.clone(), open.clone());
      b.on("skillStart", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let u = match c.unit { Some(u) => u, None => return };
        if !mb(bt, u) { return; }
        op(u, bt.time);
      }), 0.0, Owner::None, false); }
    { let (p, bb, mb, un) = (pid.to_string(), bb.clone(), member.clone(), until.clone());
      b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let u = match c.source { Some(u) if mb(bt, u) => u, _ => return };
        let t = match c.target { Some(t) if bt.units[t].side == Side::Enemy && bt.units[t].alive => t, _ => return };
        let d = match &c.info { Some(d) => d.clone(), None => return };
        if kazimierz_rider_skips(&d.borrow()) { return; }
        let end = match un.borrow().iter().find(|x| x.0 == u) { Some(x) => x.1, None => return };
        if bt.time > end + 1e-9 { return; }
        let scale = scaled(&bb, "ex_atk_scale_base", "ex_atk_scale_per_stack", bond_layers(bt, &p, "kazimierzShip"), "ex_atk_scale_max").abs();
        if !(scale > 0.0) { return; }
        let amount = scale * atk_of(bt, u);
        let deal = Rc::new(move |b2: &mut Battle, _s: &crate::sim::hooks::SchedRef| {
            if !b2.units[t].alive || b2.units[t].removed { return; }
            b2.deal_damage_req(Some(u), Some(u), t, crate::sim::attack::DmgOpts { amount, typ: "true".into(), attack_type: Some("ADDITION".into()), tags: vec!["addition".into(), "bond:kazimierz".into()], ..Default::default() }, None);
        });
        if rider_defers(&d.borrow()) { bt.after(0.0, deal, Owner::Unit(u), false); }
        else { let s: crate::sim::hooks::SchedRef = Rc::new(std::cell::RefCell::new(crate::sim::hooks::SchedState { due: 0.0, cancelled: false, count: 0 })); deal(bt, &s); }
      }), 0.0, Owner::None, false); }
    let ops: Vec<usize> = members.iter().copied().filter(|&u| is_ground_op(b, u)).collect();
    b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let u = match c.unit { Some(u) => u, None => return };
        if c.reason.as_deref() != Some("killed") || revived_by(c) || !ops.contains(&u) || bt.units[u].alive || bt.units[u].removed { return; }
        if !is_ground_op(bt, u) { return; }
        // 不屈 (priority 10) and 阿戈尔's free redeploy (11) run first; a unit still down is replaced from the bench
        hand_switch(bt, u, "kazimierzShip", true, f64::INFINITY, None, None);
    }), 0.0, Owner::None, false);
}

/// regulation.js handPieceUid(battle, pid, p): the inventory uid of a hand piece (the piece's own, else the bench row of the
/// same chess at the same hand index)
fn hand_piece_uid(b: &Battle, pid: &str, p: &Value) -> Option<i64> {
    let pos_int = |v: Option<&Value>| -> Option<i64> { v.and_then(|x| x.as_f64()).filter(|f| f.fract() == 0.0 && f.is_finite() && *f > 0.0).map(|f| f as i64) };
    if let Some(u) = pos_int(p.get("uid")) { return Some(u); }
    let bench = b.players.iter().find(|x| x.player_id == pid).and_then(|x| x.input.get("bench")).and_then(|x| x.as_array())?;
    let slot = super::kits::num(p.get("slot"), 0.0);
    let hit = bench.iter().find(|e| e.get("kind").and_then(|x| x.as_str()) == Some("chess") && e.get("chessId").is_some() && e.get("chessId") == p.get("id") && super::kits::num(e.get("idx"), 0.0) == slot)?;
    pos_int(hit.get("uid"))
}
/// regulation.js handSwitch(battle, dead, bondId, { meleeOnly, cap, counter, onSwitched }): the dead operator is replaced on
/// its tile by the highest-slot hand piece of the bond (each hand slot once per battle; `cap` switches per counter; a piece
/// whose inventory uid is already a unit of the battle is taken)
#[derive(Default)]
struct SwitchSt { n: std::collections::HashMap<String, f64>, taken: Vec<String> }
fn hand_switch(b: &mut Battle, dead: usize, bond: &str, melee_only: bool, cap: f64, counter: Option<&str>, on_switched: Option<&dyn Fn(&mut Battle, usize, usize)>) -> bool {
    let st: Rc<std::cell::RefCell<SwitchSt>> = match b.ext.get("bonds:reg:switch") { Some(x) => x.clone().downcast().unwrap(), None => { let m: Rc<std::cell::RefCell<SwitchSt>> = Rc::new(Default::default()); b.ext.insert("bonds:reg:switch", m.clone()); m } };
    let pid = b.units[dead].owner_id.clone().unwrap_or_default();
    let key = format!("{}|{}", pid, counter.unwrap_or(bond));
    if st.borrow().n.get(&key).copied().unwrap_or(0.0) >= cap { return false; }
    let ci = b.player_index(Some(&pid)).and_then(|i| b.players[i].input.get("contentInfo").filter(|x| x.is_object()).cloned()).unwrap_or(Value::Null);
    let mut pieces: Vec<Value> = ci.get("handPieces").and_then(|x| x.as_array()).cloned().unwrap_or_default().into_iter()
        .filter(|p| p.get("bonds").and_then(|x| x.as_array()).map(|a| a.iter().any(|x| x.as_str() == Some(bond))).unwrap_or(false)).collect();
    // num(b.slot) − num(a.slot) || String(b.id).localeCompare(String(a.id)) (slots are distinct: the id order never decides)
    let id_of = |p: &Value| -> String { match p.get("id") { Some(Value::String(s)) => s.clone(), Some(v) if !v.is_null() => v.to_string(), _ => "undefined".into() } };
    pieces.sort_by(|a, c| {
        let d = super::kits::num(c.get("slot"), 0.0) - super::kits::num(a.get("slot"), 0.0);
        if d > 0.0 { std::cmp::Ordering::Greater } else if d < 0.0 { std::cmp::Ordering::Less } else { crate::data::js_str_cmp(&id_of(c), &id_of(a)) }
    });
    let (r, c) = (b.units[dead].tile_r, b.units[dead].tile_c);
    for p in pieces {
        let slot = match p.get("slot") { Some(Value::Number(n)) => { let f = n.as_f64().unwrap_or(0.0); if f.fract() == 0.0 && f.abs() < 1e21 { format!("{}", f as i64) } else { format!("{}", f) } } Some(Value::String(s)) => s.clone(), Some(Value::Null) => "null".into(), Some(v) => v.to_string(), None => "undefined".into() };
        let slot_key = format!("{}:{}", pid, slot);
        if st.borrow().taken.contains(&slot_key) { continue; }
        if melee_only && p.get("position").and_then(|x| x.as_str()).unwrap_or("").to_uppercase() != "MELEE" { continue; }
        // the summonFromBench predicate: any ally unit with this uid (removed included); skipped before dead.removed
        let uid = hand_piece_uid(b, &pid, &p);
        if let Some(uid) = uid { if b.ally_units.iter().any(|&a| b.units[a].uid == Some(uid)) { st.borrow_mut().taken.push(slot_key); continue; } }
        b.units[dead].removed = true;
        let spawned = spawn_operator(b, &pid, &id_of(&p), r, c, uid);
        let spawned = match spawned { Some(s) => s, None => { b.units[dead].removed = false; continue; } };
        st.borrow_mut().taken.push(slot_key);
        *st.borrow_mut().n.entry(key).or_insert(0.0) += 1.0;
        if let Some(f) = on_switched { f(b, spawned, dead); }
        return true;
    }
    false
}
/// battle/players.js spawnOperator(playerId, chessId, row, col): field an operator that was not on the board (the per-battle
/// data view: the loadout another unit of that chess id has in the inputs, else the record's default)
fn spawn_operator(b: &mut Battle, pid: &str, chess_id: &str, row: i32, col: i32, uid: Option<i64>) -> Option<usize> {
    if !b.grid.in_rect(row, col) { return None; }
    if unit_at_k(b, row, col).is_some() || b.down_on(row, col, None) { return None; }
    let pi = b.player_index(Some(pid))?;
    let lo = b.players.iter().flat_map(|p| p.input.get("units").and_then(|x| x.as_array()).cloned().unwrap_or_default())
        .find(|u| u.get("kind").and_then(|x| x.as_str()) != Some("token") && u.get("chessId").and_then(|x| x.as_str()) == Some(chess_id))
        .map(|u| (u.get("skillIndex").and_then(|x| x.as_i64()), u.get("moduleId").and_then(|x| x.as_str()).map(|s| s.to_string())));
    let def = match &lo { Some((si, mi)) => b.data.get_chess(chess_id, *si, mi.as_deref()), None => b.data.get_chess(chess_id, None, None) }?;
    let dir = b.players[pi].dir;
    let u = b.make_ally(Some(pi), def, Kind::Op, row, col, uid, dir, Value::Null);
    b.setup_unit(u);
    if !b.deploy(u, crate::sim::deploy::DeployOpts { initial: false, ..Default::default() }) {
        b.units[u].removed = true;
        b.off_owner(&Owner::Unit(u));
        return None;
    }
    Some(u)
}

// ---- 阿戈尔 (core.js installEgir / devour)
/// core.js egirStart(battle): devour passes still to run, the depth of the one resolving, the 5-tier revive batches
#[derive(Default)]
struct EgirStart { passes: std::cell::Cell<i32>, depth: std::cell::Cell<i32>, flush: std::cell::RefCell<Vec<Rc<dyn Fn(&mut Battle)>>> }
fn egir_start(b: &mut Battle) -> Rc<EgirStart> {
    match b.ext.get("bonds:egir:start") { Some(x) => x.clone().downcast().unwrap(), None => { let m: Rc<EgirStart> = Rc::new(Default::default()); b.ext.insert("bonds:egir:start", m.clone()); m } }
}
/// core.js boardCol(u): the column on the player's own board (a mirrored player counts from the field's right)
fn board_col(b: &Battle, u: usize) -> i32 { let x = &b.units[u]; if x.player.map(|p| b.players[p].mirror).unwrap_or(false) { -x.tile_c } else { x.tile_c } }
/// core.js egirDownAtStart(battle, u): an operator forced out at the 联防 deployment, still lying on its tile
fn egir_down_at_start(b: &Battle, u: usize) -> bool {
    let x = &b.units[u];
    x.kind == Kind::Op && !x.alive && x.remove_reason.as_deref() == Some(crate::sim::FORCED_EXIT) && x.carry.get("down").and_then(|v| v.as_bool()) == Some(true) && b.is_down(u)
}
/// devour opAtTile(r, c): the living operator there (whoever owns it), else one lying there since the 联防 start
fn egir_op_at(b: &Battle, r: i32, c: i32) -> Option<usize> {
    if let Some(a) = unit_at_k(b, r, c) {
        let x = &b.units[a];
        if x.side == Side::Ally && x.kind != Kind::Device { return if x.kind == Kind::Op && x.alive { Some(a) } else { None }; }
    }
    b.ally_units.iter().copied().find(|&a| b.is_down(a) && { let x = &b.units[a]; x.body.unwrap_or((x.tile_r, x.tile_c)) == (r, c) }).filter(|&d| egir_down_at_start(b, d))
}
const EGIR_TRENCH: &str = "act1autochess_equip_acarm078_global_buff";
/// devour targets(u): the tile in front (with the trench item: the four around it)
fn egir_targets(b: &Battle, u: usize) -> Vec<usize> {
    let x = &b.units[u];
    let (r, c, d) = (x.tile_r, x.tile_c, x.dir);
    if x.items.iter().any(|id| buff_params(super::items::item_record(b, id).as_ref(), EGIR_TRENCH).is_some()) {
        N4.iter().filter_map(|&(dr, dc)| egir_op_at(b, r + dr, c + dc)).collect()
    } else {
        let (fr, fc) = crate::game::front_of(r, c, d);
        egir_op_at(b, fr, fc).into_iter().collect()
    }
}
/// support tierOf(u)
fn tier_of_unit(b: &Battle, u: usize) -> f64 {
    let x = &b.units[u];
    if x.kind == Kind::Op { let d = x.def.op(); return crate::jsmath::max(1.0, super::kits::num(d.v.get("tier").filter(|v| !v.is_null()).or(d.raw.get("tier")), 1.0).floor()); }
    match x.owner_unit { Some(o) => tier_of_unit(b, o), None => 1.0 }
}
fn fin0(v: f64) -> f64 { if v.is_finite() { v } else { 0.0 } }
/// battle.dealHPLose({ source: t, credit: m, target: t, amount, type: 'phys', tags }): a 物理流失 (less the target's DEF)
fn egir_hp_lose(b: &mut Battle, t: usize, m: usize, amount: f64) -> f64 {
    let dmg = Rc::new(std::cell::RefCell::new(crate::sim::attack::make_damage_info(&crate::sim::attack::DmgOpts { amount, typ: "phys".into(), attack_type: Some("NORMAL".into()),
        tags: vec!["hpLoss".into(), "bond:egir:devour".into()], no_sp: true, ..Default::default() })));
    if !b.units[t].alive || !(amount > 0.0) { return 0.0; }
    let s = b.units[t].s().clone();
    let lost = crate::sim::attack::mitigate(amount, "phys", &s, 0.0, 0.0, 0.0, 0.0, 0.0);
    if !lost.is_finite() || !(lost > 0.0) { return 0.0; }
    if b.leader_hit_cancelled(t, lost) { return 0.0; }
    b.apply_hp_decrease(Some(t), Some(m), t, dmg, lost, false)
}
/// core.js devour(battle, pid, bb, members): the battle-start marks (version data: bottom row first, then board-left), the
/// markers' base ATK (最终加算) / block count (/ trench HP) gains, then one 物理流失 per mark and the devoured tiers as layers
fn devour(b: &mut Battle, pid: &str, bb: &serde_json::Map<String, Value>, members: &[usize]) {
    let mut order: Vec<usize> = members.iter().copied().filter(|&u| on_field(b, u) || egir_down_at_start(b, u)).collect();
    order.sort_by(|&a, &c| (b.units[a].tile_r, board_col(b, a), b.units[a].id).cmp(&(b.units[c].tile_r, board_col(b, c), b.units[c].id)));
    let mut marked_by: Vec<(usize, Vec<usize>)> = vec![];
    let mut marks: Vec<(usize, usize)> = vec![];
    for &m in &order {
        let trench = b.units[m].items.iter().find_map(|id| buff_params(super::items::item_record(b, id).as_ref(), EGIR_TRENCH));
        let mut mine: Vec<usize> = vec![];
        let mut seen = vec![m];
        let mut queue: std::collections::VecDeque<usize> = std::collections::VecDeque::from(vec![m]);
        let mut guard = 0;
        while !queue.is_empty() && guard < 64 {
            let x = queue.pop_front().unwrap();
            for t in egir_targets(b, x) {
                if seen.contains(&t) { continue; }
                if marked_by.iter().find(|e| e.0 == t).map(|e| e.1.contains(&m)).unwrap_or(false) { continue; }
                seen.push(t);
                mine.push(t);
                if is_member(b, t, "egirShip") { queue.push_back(t); }
            }
            guard += 1;
        }
        marked_by.push((m, mine.clone()));
        if mine.is_empty() { continue; }
        let (mut atk, mut block) = (0.0, 0.0);
        for &t in &mine { atk += fin0(b.units[t].base.atk); block += fin0(b.units[t].base.block_cnt); marks.push((m, t)); }
        let mut mods: Mods = vec![];
        if let Some(tr) = &trench {
            let eq = tr.get("equip_chess_id").and_then(|x| x.as_str());
            // id.replace(/_[ab]$/, '') === trench.equip_chess_id
            let base_id = |id: &str| -> String { if id.ends_with("_a") || id.ends_with("_b") { id[..id.len() - 2].to_string() } else { id.to_string() } };
            if b.units[m].items.iter().any(|id| Some(base_id(id).as_str()) == eq) {
                mods.push(("hpFlat".into(), mine.iter().fold(0.0, |n, &t| n + fin0(b.units[t].base.max_hp))));
            }
        }
        if atk > 0.0 { mods.push(("atkFinal".into(), atk)); }
        if block > 0.0 { mods.push(("blockCnt".into(), block)); }
        if !mods.is_empty() { passive_buff(b, m, "bond:egir:devour", mods); }
    }
    let amount = nb(bb, "damage_value");
    let mut dep: Vec<(usize, u64)> = vec![];
    for &(_, t) in &marks { if !dep.iter().any(|x| x.0 == t) { dep.push((t, b.units[t].deploy_seq)); } }
    let mut layered: Vec<usize> = vec![];
    for &(m, t) in &marks {
        let d0 = dep.iter().find(|x| x.0 == t).map(|x| x.1);
        if !b.units[t].alive || Some(b.units[t].deploy_seq) != d0 { continue; }
        let restored = b.kind == "unite" && b.units[t].carry.get("hpPct").and_then(|x| x.as_f64()).map(|h| h.is_finite() && h > 0.0).unwrap_or(false);
        if amount > 0.0 && !restored { egir_hp_lose(b, t, m, amount); }
        if !layered.contains(&t) {
            layered.push(t);
            let n = tier_of_unit(b, t);
            gain_layers(b, pid, &["egirShip".to_string()], n, true, Some(m), "bond", f64::INFINITY, None);
        }
    }
}
/// core.js installEgir(battle, pid, bb, members): members max HP +(base + per·L); the battle-start devour; 6: the first
/// knock-out of up to max_free_respawn_cnt members redeploys them at once (the devour's knock-outs by board position once
/// every pass is over)
fn install_egir(b: &mut Battle, pid: &str, bb: serde_json::Map<String, Value>, members: Vec<usize>) {
    let members = Rc::new(members);
    let apply: Rc<dyn Fn(&mut Battle)> = { let (p, m, bb) = (pid.to_string(), members.clone(), bb.clone()); Rc::new(move |bt: &mut Battle| {
        let mods = direct_mods(0.0, 0.0, nb(&bb, "base_max_hp") + nb(&bb, "max_hp_per_stack") * bond_layers(bt, &p, "egirShip"));
        for &u in m.iter() { passive_buff(bt, u, "bond:egir", mods.clone()); }
    }) };
    apply(b);
    on_layers(b, pid, "egirShip", apply);
    let max = if reached(b, pid, "egirShip", nb(&bb, "power_bond_char_cnt")) { crate::jsmath::max(0.0, nb(&bb, "max_free_respawn_cnt").floor()) } else { 0.0 };
    let start = egir_start(b);
    start.passes.set(start.passes.get() + 1);
    { let (s, p, bb, m) = (start.clone(), pid.to_string(), bb.clone(), members.clone());
      b.on("battleStart", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
        s.depth.set(s.depth.get() + 1);
        devour(bt, &p, &bb, &m);
        s.depth.set(s.depth.get() - 1);
        s.passes.set(s.passes.get() - 1);
        if s.passes.get() <= 0 { let fl: Vec<Rc<dyn Fn(&mut Battle)>> = std::mem::take(&mut *s.flush.borrow_mut()); for f in fl { f(bt); } }
      }), 0.0, Owner::None, true); }
    if !(max > 0.0) { return; }
    let knocked: Rc<std::cell::RefCell<Vec<usize>>> = Rc::new(Default::default());
    let batch: Rc<std::cell::RefCell<Vec<usize>>> = Rc::new(Default::default());
    let revives = Rc::new(std::cell::Cell::new(0.0f64));
    let revive: Rc<dyn Fn(&mut Battle, usize)> = { let r = revives.clone(); Rc::new(move |bt: &mut Battle, u: usize| { if bt.redeploy(u, true, None, false) { r.set(r.get() + 1.0); } }) };
    { let (m, k, bat, rv, revs) = (members.clone(), knocked.clone(), batch.clone(), revive.clone(), revives.clone());
      start.flush.borrow_mut().push(Rc::new(move |bt: &mut Battle| {
        for &u in m.iter() {
            if bt.units[u].kind != Kind::Op || k.borrow().contains(&u) || !egir_down_at_start(bt, u) { continue; }
            k.borrow_mut().push(u);
            bat.borrow_mut().push(u);
        }
        // SH_DEV_FIXES=undying (upstream 5e4c3fb4, the official reborn_mask): a member 不屈 has already claimed (its stand-up
        // banked, indomPending) is skipped. Off = 0.4.1: no such member (不屈 redeployed it inside `death`).
        let dev = crate::devfix::on(crate::devfix::UNDYING);
        let mut list: Vec<usize> = std::mem::take(&mut *bat.borrow_mut()).into_iter().filter(|&x| !bt.units[x].alive && !bt.units[x].removed
            && !(dev && crate::jsv::truthy(bt.units[x].mem.get("indomPending")))).collect();
        // egirReviveScan: board-left first, bottom first inside a column, then id
        list.sort_by(|&a, &c| (board_col(bt, a), bt.units[a].tile_r, bt.units[a].id).cmp(&(board_col(bt, c), bt.units[c].tile_r, bt.units[c].id)));
        for u in list { if revs.get() >= max { break; } rv(bt, u); }
      })); }
    let (m, s) = (members, start);
    b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let u = match c.unit { Some(u) => u, None => return };
        if c.reason.as_deref() != Some("killed") || revived_by(c) || !m.contains(&u) || bt.units[u].kind != Kind::Op || knocked.borrow().contains(&u) { return; }
        knocked.borrow_mut().push(u);
        if s.depth.get() > 0 { batch.borrow_mut().push(u); return; }
        if revives.get() >= max || bt.units[u].alive || bt.units[u].removed { return; }
        revive(bt, u);
    }), 11.0, Owner::None, false);
}

/// regulation.js installIberia: a member's (or its token's) non-rider hit on an enemy (0.2 s per member and enemy) adds a DoT
/// stack (≤ 10, ATK of the last hitter) and a slow stack; p chance of a splash around the target; the DoT ticks every second
/// (doubled at 6). The per-enemy state is the enemy's (`t.mem.iberia`: shared by every player's install).
#[derive(Default)]
struct IberiaSt { stacks: f64, until: f64, atk: f64, slow: f64, slow_until: f64, power: bool, timer: bool }
type IberiaMem = std::cell::RefCell<Vec<(usize, Rc<std::cell::RefCell<IberiaSt>>)>>;
fn install_iberia(b: &mut Battle, pid: &str, eff: &str, members: Vec<usize>) {
    const SPEED: &str = "act3autochess_bond_eff_iberia[enemy][speed]";
    let bb = Rc::new(bb_of(b, "iberiaShip", eff, "act3autochess_bond_eff_iberia[enemy]"));
    let six = reached(b, pid, "iberiaShip", nb(&bb, "power_bond_char_cnt"));
    let mem: Rc<IberiaMem> = match b.ext.get("bonds:reg:iberia") { Some(x) => x.clone().downcast().unwrap(), None => { let m: Rc<IberiaMem> = Rc::new(Default::default()); b.ext.insert("bonds:reg:iberia", m.clone()); m } };
    let cd: Rc<std::cell::RefCell<Vec<(usize, Vec<(usize, f64)>)>>> = Rc::new(Default::default());
    let (p, m) = (pid.to_string(), Rc::new(members));
    b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let t = match c.target { Some(t) if bt.units[t].side == Side::Enemy && bt.units[t].alive => t, _ => return };
        let d = match &c.info { Some(d) => d.clone(), None => return };
        if { let x = d.borrow(); tagged(&x, "bond:iberia") || rider(&x) } { return; }
        let who = match c.source { Some(u) if m.contains(&u) => u, Some(u) if bt.units[u].kind == Kind::Token && bt.units[u].owner_unit.map(|o| m.contains(&o)).unwrap_or(false) => bt.units[u].owner_unit.unwrap(), _ => return };
        let now = bt.time;
        { let mut g = cd.borrow_mut();
          let i = match g.iter().position(|x| x.0 == t) { Some(i) => i, None => { g.push((t, vec![])); g.len() - 1 } };
          let stamp = g[i].1.iter().find(|x| x.0 == who).map(|x| x.1).unwrap_or(f64::NEG_INFINITY);
          if now < stamp { return; }
          match g[i].1.iter_mut().find(|x| x.0 == who) { Some(x) => x.1 = now + 0.2, None => g[i].1.push((who, now + 0.2)) } }
        let st = { let mut g = mem.borrow_mut(); match g.iter().find(|x| x.0 == t) { Some(x) => x.1.clone(), None => { let s: Rc<std::cell::RefCell<IberiaSt>> = Rc::new(Default::default()); g.push((t, s.clone())); s } } };
        let atk = atk_of(bt, who);
        {
            let mut s = st.borrow_mut();
            s.stacks = crate::jsmath::min(10.0, s.stacks + 1.0);
            s.until = now + super::kits::num(bb.get("dot_duration"), 10.0);
            s.atk = atk;
            s.power = six;
        }
        // speed and the splash sit after FilterByBlackboardValue is_power (the DoT above does not)
        if six {
            let slow = {
                let mut s = st.borrow_mut();
                let slow_max = super::kits::num(bb.get(&format!("{}.max_stack_cnt", SPEED)), 20.0);
                s.slow = crate::jsmath::min(slow_max, s.slow + 1.0);
                s.slow_until = now + super::kits::num(bb.get(&format!("{}.speed_duration", SPEED)), 10.0);
                s.slow
            };
            let mv = super::kits::num(bb.get(&format!("{}.move_speed", SPEED)), -0.04);
            let mut bs = BuffSpec::new("bond:iberia:slow"); bs.duration = Some(super::kits::num(bb.get(&format!("{}.speed_duration", SPEED)), 10.0)); bs.refresh = Some(Refresh::Replace);
            bs.mods = Some(vec![("moveMul".into(), crate::jsmath::max(0.0, 1.0 + mv * slow))]);
            bt.add_buff(t, bs);
            let prob = nb(&bb, "prob_base") + nb(&bb, "prob_per_stack") * bond_layers(bt, &p, "iberiaShip");
            if bt.rng.next() < prob {
                // AOEDamage _radius is the literal 1; damage_target_cnt 1: one random candidate (one roll when > 1)
                let amount = nb(&bb, "atk_scale") * st.borrow().atk;
                if amount > 0.0 {
                    let mut hits: Vec<usize> = vec![];
                    let mut i = 0;
                    while i < bt.enemies.len() {
                        let e = bt.enemies[i];
                        i += 1;
                        let (tx, ty) = (bt.units[t].x, bt.units[t].y);
                        if !bt.units[e].alive || e == t || !in_radius(bt, e, tx, ty, 1.0) { continue; }
                        hits.push(e);
                    }
                    if hits.len() > 1 {
                        let k = (bt.rng.next() * hits.len() as f64).floor() as usize;
                        hits = vec![hits[k]];
                    }
                    for e in hits {
                        bt.deal_damage_req(Some(who), Some(who), e, crate::sim::attack::DmgOpts { amount, typ: "arts".into(), is_splash: true, tags: vec!["bond:iberia".into(), "addition".into()], ..Default::default() }, None);
                    }
                }
            }
        }
        // one timer for the enemy's life (expiry clears the stacks but keeps it); it keeps the first hitter as its source
        if st.borrow().timer { return; }
        st.borrow_mut().timer = true;
        let (st2, p2, bb2) = (st.clone(), p.clone(), bb.clone());
        bt.every(1.0, Rc::new(move |b2: &mut Battle, _s| {
            if !b2.units[t].alive { return; }
            let (stacks, until) = { let s = st2.borrow(); (s.stacks, s.until) };
            if !(stacks > 0.0) || b2.time > until + 1e-9 { st2.borrow_mut().stacks = 0.0; return; }
            let l = bond_layers(b2, &p2, "iberiaShip");
            let mut scale = (nb(&bb2, "dot_atk_scale_base") + nb(&bb2, "dot_atk_scale_per_stack") * l) * stacks;
            if st2.borrow().power { scale += scale; }
            if scale > 0.0 {
                let amount = scale * st2.borrow().atk;
                b2.deal_damage_req(Some(who), Some(who), t, crate::sim::attack::DmgOpts { amount, typ: "arts".into(), tags: vec!["bond:iberia".into(), "dot".into(), "periodic".into()], ..Default::default() }, None);
            }
        }), Owner::Unit(t), false);
    }), 0.0, Owner::None, false);
}

/// regulation.js addTemp(battle, pid, bondId, n): the battle's temporary-layer ledger (battle.addTempLayers)
fn add_temp(b: &mut Battle, pid: &str, bond: &str, n: f64) -> f64 { add_temp_layers(b, pid, bond, n) }
/// regulation.js tempBondLayers(battle, pid, bondId): compatibility reader of the ledger
#[allow(dead_code)]
pub fn temp_bond_layers(b: &Battle, pid: &str, bond: &str) -> f64 { temp_layers(b, pid, bond) }
/// regulation.js installUrsus: ATK / HP by layers; a member's (or its token's) kill of another unit → temporary layers (+ the
/// ursusexbondcnt garrison extra); damage taken partly turned into a 10 s true-damage bleed from its source; 6: the enemies a
/// member blocks take ATK × scale arts every second
fn install_ursus(b: &mut Battle, pid: &str, eff: &str, members: Vec<usize>) {
    let bb = bb_of(b, "ursusShip", eff, "act3autochess_bond_eff_ursus");
    let members = Rc::new(members);
    let apply: Rc<dyn Fn(&mut Battle)> = { let (p, m, bb) = (pid.to_string(), members.clone(), bb.clone()); Rc::new(move |bt: &mut Battle| {
        let l = bond_layers(bt, &p, "ursusShip");
        let mods = direct_mods(nb(&bb, "atk_base") + nb(&bb, "atk_per_stack") * l, 0.0, nb(&bb, "hp_base") + nb(&bb, "hp_per_stack") * l);
        for &u in m.iter() { passive_buff(bt, u, "bond:ursus", mods.clone()); }
    }) };
    apply(b);
    on_layers(b, pid, "ursusShip", apply);
    let six = reached(b, pid, "ursusShip", nb(&bb, "power_bond_char_cnt"));
    { let (p, m, bb) = (pid.to_string(), members.clone(), bb.clone());
      b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        // ON_TARGET_KILLED: no side / faction / unit-type filter; 「击倒其他单位」 excludes the member's own finish
        if c.reason.as_deref() != Some("killed") { return; }
        let dead = match c.unit { Some(v) => v, None => return };
        let who = c.killer.and_then(|k| if bt.units[k].kind == Kind::Token { bt.units[k].owner_unit } else { Some(k) });
        let who = match who { Some(w) if w != dead && m.contains(&w) => w, _ => return };
        let _ = who;
        let n = if six { super::kits::num(bb.get("temp_bond_stack_cnt[power]"), 4.0) } else { super::kits::num(bb.get("temp_bond_stack_cnt"), 2.0) };
        let extra = super::garrisons::ursus_temp_extra(bt, &p);
        add_temp(bt, &p, "ursusShip", n + if extra > 0.0 { extra } else { 0.0 });
      }), 0.0, Owner::None, false); }
    // SH_DEV_FIXES=ursus (upstream 23a5d87a): the damage cut and its 10 s bleed are the 6-member tier's (`if (!six) return`
    // moved above the `hit` listener) — the 3-member tier keeps ATK / HP and the kill layers only. Off = 0.4.1: every tier.
    if !six && crate::devfix::on(crate::devfix::URSUS) { return; }
    { let (p, m, bb) = (pid.to_string(), members.clone(), bb.clone());
      let bleeds: Rc<std::cell::RefCell<Vec<(usize, crate::sim::hooks::SchedRef)>>> = Rc::new(std::cell::RefCell::new(vec![]));
      b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let u = match c.target { Some(u) => u, None => return };
        let d = match &c.info { Some(d) => d.clone(), None => return };
        if !m.contains(&u) { return; }
        { let x = d.borrow(); if x.typ == "true" || x.tags.iter().any(|t| t == "bond:ursus") { return; } }
        let l = bond_layers(bt, &p, "ursusShip");
        let r = scaled(&bb, "damage_one_minus_base", "damage_one_minus_per_stack", l, "damage_one_minus_max");
        let cut = crate::jsmath::max(0.0, crate::jsmath::min(super::kits::num(bb.get("damage_one_minus_max"), 1.0), r));
        if !(cut > 0.0) { return; }
        let (before, amount) = { let x = d.borrow(); (if x.mul.is_finite() { x.mul } else { 1.0 }, if x.amount.is_finite() { x.amount } else { 0.0 }) };
        d.borrow_mut().mul = before * (1.0 - cut);
        let bleed = (amount * before * cut).abs() / 10.0;
        let src = match c.source { Some(s) => s, None => return };
        if !(bleed > 0.0) { return; }
        if let Some(i) = bleeds.borrow().iter().position(|x| x.0 == u) { bleeds.borrow()[i].1.borrow_mut().cancelled = true; }
        let ticks = Rc::new(std::cell::Cell::new(0));
        let timer = bt.every(1.0, Rc::new(move |b2: &mut Battle, sc: &crate::sim::hooks::SchedRef| {
            ticks.set(ticks.get() + 1);
            if ticks.get() > 10 || !b2.units[u].alive || !b2.units[src].alive { sc.borrow_mut().cancelled = true; return; }
            b2.deal_damage_req(Some(src), Some(src), u, crate::sim::attack::DmgOpts { amount: bleed, typ: "true".into(), tags: vec!["bond:ursus".into(), "periodic".into()], ..Default::default() }, None);
        }), Owner::Unit(u), true);
        let mut g = bleeds.borrow_mut();
        match g.iter_mut().find(|x| x.0 == u) { Some(x) => x.1 = timer, None => g.push((u, timer)) }
      }), 0.0, Owner::None, false); }
    if !six { return; }
    let (p, m) = (pid.to_string(), members);
    b.every(1.0, Rc::new(move |bt: &mut Battle, _s| {
        let l = bond_layers(bt, &p, "ursusShip");
        let scale = nb(&bb, "atk_scale_base") + nb(&bb, "atk_scale_per_stack") * l;
        if !(scale > 0.0) { return; }
        for &u in m.iter() {
            if !on_field(bt, u) || bt.units[u].blocking.is_empty() { continue; }
            let amount = scale * { let a = bt.units[u].s().atk; if a.is_finite() { a } else { 0.0 } };
            // `for (const e of m.blocking)`: the live array, by index
            let mut i = 0;
            while i < bt.units[u].blocking.len() {
                let e = bt.units[u].blocking[i];
                i += 1;
                if !bt.units[e].alive { continue; }
                bt.deal_damage_req(Some(u), Some(u), e, crate::sim::attack::DmgOpts { amount, typ: "arts".into(), tags: vec!["bond:ursus".into(), "periodic".into()], ..Default::default() }, None);
            }
        }
    }), Owner::None, false);
}

/// support unitBonds(u): the def's bonds (+ the bonds its items grant: todo)
pub fn unit_bonds(b: &Battle, u: usize) -> Vec<String> {
    if b.units[u].kind != Kind::Op { return vec![]; }
    let mut out = b.units[u].def.op().bonds.clone();
    // grantedBondsByMorph (official mode): 变形同构体 (canGiveBond) + another item's giveBondId
    let items = b.units[u].items.clone();
    if items.len() >= 2 {
        let recs: Vec<Value> = items.iter().filter_map(|id| super::items::item_record(b, id)).collect();
        if recs.iter().any(|r| crate::jsv::truthy(r.get("canGiveBond"))) {
            for r in &recs {
                if crate::jsv::truthy(r.get("canGiveBond")) { continue; }
                if let Some(id) = r.get("giveBondId").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) { if bond_record(b, id).is_some() && !out.iter().any(|x| x == id) { out.push(id.to_string()); } }
            }
        }
    }
    out
}
/// support isMember(battle, u, bondId)
pub fn is_member(b: &Battle, u: usize, id: &str) -> bool {
    let own = unit_bonds(b, u);
    if own.iter().any(|x| x == id) { return true; }
    CORE.contains(&id) && own.iter().any(|x| x == "maniShip") && b.units[u].owner_id.as_deref().map(|p| bond_active(b, p, "maniShip")).unwrap_or(false)
}
/// support directMods({ atk, def, hp }) under DIRECT_BONUS_STACKING 'add'
pub fn direct_mods(atk: f64, def: f64, hp: f64) -> Mods {
    let mut m: Mods = vec![];
    for (k, v) in [("atkPct", atk), ("defPct", def), ("hpPct", hp)] { if v.is_finite() && v != 0.0 { m.push((k.into(), v)); } }
    m
}
fn passive_buff(b: &mut Battle, u: usize, key: &str, mods: Mods) {
    let mut bs = BuffSpec::new(key); bs.mods = Some(mods); bs.persist = true; bs.allow_dead = true; bs.refresh = Some(Refresh::Replace);
    b.add_buff(u, bs);
}
fn nb(bb: &serde_json::Map<String, Value>, k: &str) -> f64 { super::kits::num(bb.get(k), 0.0) }

/// addon/battle.js per-player state: tiers, `env_gbuff_new` blackboards, members
struct AddonSt { pid: String, ops: Vec<usize>, tiers: Vec<(&'static str, f64)>, bb: Vec<(&'static str, serde_json::Map<String, Value>)>, members: Vec<(&'static str, Vec<usize>)>, pending: std::cell::Cell<bool>,
    /// 灵巧: st.auraMods (the aspd value), st.auraWide, st.aura (the units holding the buff)
    aura_mods: std::cell::Cell<Option<f64>>, aura_wide: std::cell::Cell<bool>, aura: std::cell::RefCell<Vec<usize>>,
    /// 突袭: st.raidMods (the jump buff's mods), st.raidMilestone
    raid_mods: std::cell::RefCell<Mods>, raid_milestone: std::cell::Cell<bool> }
impl AddonSt {
    fn tier(&self, id: &str) -> f64 { self.tiers.iter().find(|x| x.0 == id).map(|x| x.1).unwrap_or(0.0) }
    fn bb(&self, id: &str) -> &serde_json::Map<String, Value> { &self.bb.iter().find(|x| x.0 == id).unwrap().1 }
    fn members(&self, id: &str) -> &[usize] { self.members.iter().find(|x| x.0 == id).map(|x| x.1.as_slice()).unwrap_or(&[]) }
}
const LAYERED: [&str; 8] = ["preciShip", "swiftShip", "skillfulShip", "arcaneShip", "steadShip", "deputShip", "raidShip", "indomShip"];
fn apply_passives(b: &mut Battle, st: &AddonSt) {
    let t = st.tier("preciShip");
    if t > 0.0 {
        let bb = st.bb("preciShip").clone();
        let wide = t >= 2.0;
        let mut mods = direct_mods(nb(&bb, "base_atk") + nb(&bb, "atk_per_stack") * bond_layers(b, &st.pid, "preciShip"), 0.0, 0.0);
        if wide { mods.push(("defIgnorePct".into(), nb(&bb, "power_def_penetrate"))); mods.push(("resIgnorePct".into(), nb(&bb, "power_magic_resist_penetrate"))); }
        // SH_DEV_FIXES=precision (upstream #1093 a6eef3d7, r112 follow-up 8772b8fc, §37.515): tier 2's 「远程干员」 is
        // isRangedOp — position RANGED, or a MELEE operator whose branch trait lets it stand on a ranged tile (推击手 /
        // 钩索师: 温蒂, 崖心, 歌蕾蒂娅, 见行者), wherever it stands (in the official game's V3_1_1 panel 温蒂 on a road tile has the
        // buff). Tier 2's silence (the `attack` hook further down) still reads position RANGED, as upstream's. Off = 0.4.1:
        // position RANGED only.
        let dev = crate::devfix::on(crate::devfix::PRECISION);
        for &u in &st.ops { if st.members("preciShip").contains(&u) || (wide && if dev { is_ranged_op(b, u) } else { b.units[u].def.op().position == "RANGED" }) { passive_buff(b, u, "bond:preciShip", mods.clone()); } }
    }
    if st.tier("steadShip") > 0.0 {
        let bb = st.bb("steadShip").clone();
        let mods = direct_mods(0.0, 0.0, nb(&bb, "base_max_hp") + nb(&bb, "max_hp_per_stack") * bond_layers(b, &st.pid, "steadShip"));
        for &u in &st.ops { passive_buff(b, u, "bond:steadShip", mods.clone()); }
    }
    if st.tier("deputShip") > 0.0 {
        let bb = st.bb("deputShip").clone();
        let mut mods = direct_mods(0.0, nb(&bb, "base_def") + nb(&bb, "def_per_stack") * bond_layers(b, &st.pid, "deputShip"), 0.0);
        mods.push(("redeployMul".into(), crate::jsmath::max(0.0, 1.0 + nb(&bb, "respawn_time"))));
        for &u in &st.ops { passive_buff(b, u, "bond:deputShip", mods.clone()); }
    }
    if st.tier("raidShip") > 0.0 {
        let bb = st.bb("raidShip").clone();
        let lv = bond_layers(b, &st.pid, "raidShip");
        if lv >= super::kits::num(bb.get("power_bond_stack_cnt"), f64::INFINITY) {
            let mut mods: Mods = vec![("aspd".into(), nb(&bb, "power_attack_speed"))];
            if bb.get("power_cost_scale").map(|x| !x.is_null()).unwrap_or(false) { mods.push(("costMul".into(), super::kits::num(bb.get("power_cost_scale"), 1.0))); }
            if bb.get("power_respawn_time").map(|x| !x.is_null()).unwrap_or(false) { mods.push(("redeployMul".into(), super::kits::num(bb.get("power_respawn_time"), 1.0))); }
            for &u in &st.ops { passive_buff(b, u, "bond:raidShip:aspd", mods.clone()); }
            st.raid_milestone.set(true);
        }
        let rm = raid_mods(&bb, lv);
        *st.raid_mods.borrow_mut() = rm.clone();
        for &u in st.members("raidShip") {
            if let Some(bf) = b.units[u].find_buff("bond:raidShip") { bf.borrow_mut().mods = Some(rm.clone()); b.units[u].mark_dirty(); }
        }
    }
    if st.tier("arcaneShip") > 0.0 && st.bb("arcaneShip").get("base_damage_scale").map(|x| !x.is_null()).unwrap_or(false) { todo!("盟约 奥术 base_damage_scale (season one)"); }
    if st.tier("skillfulShip") > 0.0 {
        let bb = st.bb("skillfulShip");
        let lv = bond_layers(b, &st.pid, "skillfulShip");
        let v = nb(bb, "base_attack_speed") + nb(bb, "attack_speed_per_stack") * lv;
        if st.aura_mods.get() != Some(v) { st.aura_mods.set(Some(v)); }
        st.aura_wide.set(lv >= super::kits::num(bb.get("power_bond_stack_cnt"), f64::INFINITY));
    }
}
fn apply_static(b: &mut Battle, st: &AddonSt) {
    if st.tier("emptyShip") > 0.0 { // 协防: every operator phys / arts taken ×(1 − damage_resistance); members dealt ×scale (elite: extra)
        let bb = st.bb("emptyShip").clone();
        let taken = crate::jsmath::max(0.0, 1.0 - nb(&bb, "damage_resistance"));
        for &u in &st.ops {
            passive_buff(b, u, "bond:emptyShip", vec![("physTakenMul".into(), taken), ("artsTakenMul".into(), taken)]);
            if st.members("emptyShip").contains(&u) {
                let k = if is_elite_unit(b, u) { "damage_scale_extra" } else { "damage_scale_normal" };
                passive_buff(b, u, "bond:emptyShip:dmg", vec![("dmgDealtMul".into(), super::kits::num(bb.get(k), 1.0))]);
            }
        }
    }
    if st.tier("soloShip") > 0.0 { let bb = st.bb("soloShip").clone(); let mods = direct_mods(nb(&bb, "atk"), 0.0, nb(&bb, "max_hp")); for &u in st.members("soloShip") { passive_buff(b, u, "bond:soloShip", mods.clone()); } }
    if st.tier("suntShip") > 0.0 {
        let bb = st.bb("suntShip").clone();
        let mods = direct_mods(nb(&bb, "power_atk"), 0.0, 0.0);
        for &u in &st.ops {
            if !is_elite_unit(b, u) { continue; }
            passive_buff(b, u, "bond:suntShip", mods.clone());
            if st.tier("suntShip") >= 2.0 { sunt_sp_cost(b, u, &bb); }
        }
    }
}
/// addon/battle.js raidMods(bb, lv): ATK / HP (+ ASPD) of a jumped 突袭 member
fn raid_mods(bb: &serde_json::Map<String, Value>, lv: f64) -> Mods {
    let mut m = direct_mods(nb(bb, "base_atk") + nb(bb, "atk_per_stack") * lv, 0.0, nb(bb, "base_max_hp") + nb(bb, "max_hp_per_stack") * lv);
    let aspd = nb(bb, "base_attack_speed") + nb(bb, "attack_speed_per_stack") * lv;
    if aspd != 0.0 && !aspd.is_nan() { m.push(("aspd".into(), aspd)); }
    m
}
// ---- 突袭 relocation (addon/battle.js raidPoll …)
const RAID_POLL: f64 = 0.25;
const RAID_SEARCH: i32 = 2;
const RAID_TARGETS: usize = 8;
/// shared/loadoutRecord.js extendedGrid(grid, extend): the relative form of absoluteRangeKeys' rangeExtend
fn extended_grid(grid: &[(f64, f64)], extend: f64) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32)> = vec![];
    let cells: Vec<(i32, i32)> = grid.iter().filter(|p| p.0.fract() == 0.0 && p.1.fract() == 0.0).map(|p| (p.0 as i32, p.1 as i32)).collect();
    for &c in &cells { if !out.contains(&c) { out.push(c); } }
    if extend > 0.0 && extend.is_finite() {
        let mut by_row: Vec<(i32, i32)> = vec![];
        for &(dr, dc) in &cells { match by_row.iter_mut().find(|x| x.0 == dr) { Some(x) => x.1 = x.1.max(dc), None => by_row.push((dr, dc)) } }
        for (dr, mx) in by_row { let n = extend.min(crate::sim::COLS as f64) as i32; for k in 1..=n { let c = (dr, mx + k); if !out.contains(&c) { out.push(c); } } }
    }
    out
}
/// raidReach(u): the member's range (own grid + rangeExtend) turned by its direction
fn raid_reach(b: &mut Battle, u: usize) -> Vec<(i32, i32)> {
    let ext = { let e = b.units[u].s().range_extend; if e.is_finite() { e } else { 0.0 } };
    let d = b.units[u].dir;
    extended_grid(&b.units[u].range_grid.clone(), ext).into_iter().map(|(dr, dc)| crate::game::rotate_offset(dr, dc, d)).collect()
}
/// raidBoard(battle, r, c): a board tile of a player of the field (+ the multiplayer boss / hidden exception)
fn raid_board(b: &Battle, r: i32, c: i32) -> bool {
    if (0..b.players.len()).any(|pi| b.on_own_board(Some(pi), r, c)) { return true; }
    b.mode_id.as_deref().map(|m| m.starts_with("mode_multi_")).unwrap_or(false) && (b.kind == "boss" || b.kind == "hidden")
        && r >= crate::game::FIELD_R0 + crate::sim::BOSS_ROW_OFFSET && r <= crate::game::FIELD_R1 + crate::sim::BOSS_ROW_OFFSET
        && c >= crate::game::FIELD_C0 && c <= crate::sim::COLS - 1 - crate::game::FIELD_C0
}
/// raidTile(battle, u, e, reach): the landing tile of a jump to `e`, or None
fn raid_tile(b: &mut Battle, u: usize, e: usize, reach: &[(i32, i32)]) -> Option<(i32, i32)> {
    let cols = crate::sim::COLS;
    let (er, ec) = (crate::jsmath::round(b.units[e].y) as i32, crate::jsmath::round(b.units[e].x) as i32);
    let ranged = b.units[u].def.op().position == "RANGED";
    let body = crate::sim::body::body_keys(&b.units[e]);
    let (mut r0, mut r1, mut c0, mut c1) = (i32::MAX, -1, i32::MAX, -1);
    for &k in &body { let (br, bc) = (k.div_euclid(cols), k - k.div_euclid(cols) * cols); r0 = r0.min(br); r1 = r1.max(br); c0 = c0.min(bc); c1 = c1.max(bc); }
    let path = if !ranged && b.units[u].s().block_cnt > 0.0 { Some(b.ground_path_tiles()) } else { None };
    let mut best = None; let mut bp = 2; let mut bd = f64::INFINITY; let mut bo: Option<(i32, i32)> = None;
    let dir = b.units[u].dir;
    for &k in &body {
        let br = k.div_euclid(cols); let bc = k - br * cols;
        for &(rr, rc) in reach {
            let (r, c) = (br - rr, bc - rc);
            let (dr, dc) = (r - er, c - ec);
            let wr = r.max(r0).min(r1) - r; let wc = c.max(c0).min(c1) - c;
            if wr.abs() > RAID_SEARCH || wc.abs() > RAID_SEARCH { continue; }
            if !b.grid.in_rect(r, c) || !raid_board(b, r, c) || !b.grid.can_stand(r, c, ranged) || b.is_reserved_tile(r, c) { continue; }
            let t = r * cols + c;
            let p = if path.as_ref().map(|ph| b.grid.tile(r, c).pass == "ALL" && (ph.contains(&t) || body.contains(&t))).unwrap_or(false) { 0 } else { 1 };
            let d = (dr.abs().max(dc.abs())) as f64 + 0.01 * (dr.abs() + dc.abs()) as f64;
            let o = crate::sim::summons::local_order(dr, dc, dir);
            if p < bp || (p == bp && (d < bd - 1e-9 || ((d - bd).abs() <= 1e-9 && crate::sim::summons::local_before(o, bo)))) { best = Some((r, c)); bp = p; bd = d; bo = Some(o); }
        }
    }
    best
}
/// raidGroundEnemy(u, e): a targetable ground enemy, or a 隐匿 one only its 隐匿 keeps out
fn raid_ground_enemy(b: &mut Battle, u: usize, e: usize) -> bool {
    if b.units[e].is_flying() { return false; }
    if b.can_target_enemy(Some(u), e, Some(crate::sim::queries::TargetRule { can_hit_fly: false, ..Default::default() })) { return true; }
    if !b.units[e].alive || b.units[e].hidden || !b.units[e].deployed || !b.enemy_stealthed(e) { return false; }
    let f = b.units[e].s().flags;
    if f.has("untargetable") || f.has("sleep") { return false; }
    let skip = b.units[u].profile.as_ref().and_then(|p| p.skip_enemy.clone());
    !skip.map(|s| s(b, e)).unwrap_or(false)
}
/// raidStealthInRange(battle, u)
fn raid_stealth_in_range(b: &mut Battle, u: usize) -> bool {
    let keys = b.units[u].range_keys.clone();
    let mut __li = 0usize; while __li < b.enemies.len() { let e = b.enemies[__li]; __li += 1; if b.units[e].alive && b.enemy_stealthed(e) && raid_ground_enemy(b, u, e) && super::kits::body_in_range(b, e, &keys) { return true; } }
    false
}
/// raidTargets(battle, u, pid, { taunt }): the player's own field's ground enemies (else the others), by path distance / id
fn raid_targets(b: &mut Battle, u: usize, pid: &str, taunt: bool) -> Vec<usize> {
    let (mut own, mut other) = (vec![], vec![]);
    let mut __li = 0usize; while __li < b.enemies.len() { let e = b.enemies[__li]; __li += 1; if !raid_ground_enemy(b, u, e) { continue; } if b.units[e].owner_id.as_deref() == Some(pid) { own.push(e); } else { other.push(e); } }
    let list = if !own.is_empty() { own } else { other };
    let mut keyed: Vec<(usize, f64, f64, f64)> = list.into_iter().map(|e| { let d = b.remaining_distance(e); let d = if d.is_finite() { d } else { 0.0 }; let tn = b.units[e].s().taunt; (e, d, if tn.is_finite() { tn } else { 0.0 }, b.units[e].id as f64) }).collect();
    keyed.sort_by(|a, c| crate::sim::queries::js_chain(&[if taunt { c.2 - a.2 } else { 0.0 }, a.1 - c.1, a.3 - c.3]));
    keyed.into_iter().map(|k| k.0).collect()
}
/// raidRefreshContact(battle, u): the enemies already on its tile are blocked now
fn raid_refresh_contact(b: &mut Battle, u: usize) {
    let mut __li = 0usize; while __li < b.enemies.len() { let e = b.enemies[__li]; __li += 1;
        if !b.units[e].alive || b.units[e].blocked_by.is_some() || b.units[e].hidden { continue; }
        if (crate::jsmath::round(b.units[e].y) as i32 - b.units[u].tile_r).abs() > 1 || (crate::jsmath::round(b.units[e].x) as i32 - b.units[u].tile_c).abs() > 1 { continue; }
        b.check_block(e);
    }
}
/// raidRedeploy(battle, u, r, c): 'raid' | 'home' | false
fn raid_redeploy(b: &mut Battle, u: usize, r: i32, c: i32) -> Option<&'static str> {
    b.retreat(u, "raid", false, false);
    if b.units[u].alive { return None; }
    if b.redeploy(u, true, Some((r, c)), true) { return Some("raid"); }
    if b.redeploy(u, true, None, true) { Some("home") } else { None }
}
/// raidPoll(battle, st)
fn raid_poll(b: &mut Battle, st: &AddonSt) {
    let bb = st.bb("raidShip").clone();
    let idle = super::kits::num(bb.get("no_attack_duration"), 10.0);
    let (mut plain, mut taunted): (Option<Vec<usize>>, Option<Vec<usize>>) = (None, None);
    for &u in st.members("raidShip") {
        if !on_field(b, u) || !b.units[u].can_act() { continue; }
        let seq = b.units[u].deploy_seq as f64;
        let revived = b.units[u].mem.get("raidReviveSeq").and_then(|x| x.as_f64()) == Some(seq);
        if revived { b.units[u].mem.insert("raidReviveSeq".into(), 0.into()); raid_refresh_contact(b, u); }
        if revived && b.units[u].blocking.iter().any(|&e| b.units[e].alive && b.units[e].blocked_by == Some(u)) { continue; }
        let since = crate::jsmath::max(b.units[u].last_attack_at, crate::jsmath::max(b.units[u].deployed_at, b.units[u].mem.get("bond:raidShip").and_then(|x| x.as_f64()).unwrap_or(f64::NEG_INFINITY)));
        let (deploy_on, ready) = match b.units[u].skill.as_ref() {
            Some(sk) => { let on = sk.active && (sk.kind == "passive" || sk.sp_type == "none"); (on, !sk.no_skill && ((sk.ready() && !(sk.active && sk.is_timed())) || on)) }
            None => (false, false),
        };
        let _ = deploy_on;
        let idle_ok = b.time - since >= idle - 1e-9;
        if !(revived || ready || idle_ok) { continue; }
        if !revived {
            let keys = b.units[u].range_keys.clone();
            let rule = b.units[u].profile.as_ref().map(|p| p.rule());
            if !b.enemies_in_keys(&keys, Some(u), rule).is_empty() || raid_stealth_in_range(b, u) { continue; }
        }
        let list = if revived { if taunted.is_none() { taunted = Some(raid_targets(b, u, &st.pid, true)); } taunted.clone().unwrap() }
            else { if plain.is_none() { plain = Some(raid_targets(b, u, &st.pid, false)); } plain.clone().unwrap() };
        if list.is_empty() { continue; }
        let reach = raid_reach(b, u);
        for i in 0..list.len().min(RAID_TARGETS) {
            let tile = match raid_tile(b, u, list[i], &reach) { Some(t) => t, None => continue };
            plain = None; taunted = None;
            let res = raid_redeploy(b, u, tile.0, tile.1);
            b.units[u].mem.insert("raidReviveSeq".into(), 0.into());
            let res = match res { Some(r) => r, None => continue };
            let now = b.time; b.units[u].mem.insert("bond:raidShip".into(), now.into());
            if res == "raid" { let mut bs = BuffSpec::new("bond:raidShip"); bs.mods = Some(st.raid_mods.borrow().clone()); b.add_buff(u, bs); }
            break;
        }
    }
}
/// support isElite(u): golden chess
fn is_elite_unit(b: &Battle, u: usize) -> bool { match &b.units[u].def { Def::Op(d) => d.golden || d.id.ends_with("_b"), _ => false } }
fn sunt_sp_cost(b: &mut Battle, u: usize, bb: &serde_json::Map<String, Value>) {
    if b.units[u].skill.as_ref().map(|s| s.no_skill).unwrap_or(true) || crate::jsv::truthy(b.units[u].mem.get("bond:suntShip")) { return; }
    b.units[u].mem.insert("bond:suntShip".into(), true.into());
    let r = super::kits::num(bb.get("sp_ratio"), 1.0);
    b.units[u].skill.as_mut().unwrap().sp_cost_mul *= r;
}

const N4: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
const N8: [(i32, i32); 8] = [(1, -1), (1, 0), (1, 1), (0, -1), (0, 1), (-1, -1), (-1, 0), (-1, 1)];
/// battle.unitAt(r, c): `_occ[r * COLS + c]` (no bounds check in JS: out-of-row offsets wrap)
fn unit_at_k(b: &Battle, r: i32, c: i32) -> Option<usize> {
    let k = r * crate::sim::COLS + c;
    if k < 0 || k as usize >= b.occ.len() { return None; }
    b.occ[k as usize].filter(|&u| b.units[u].alive)
}
/// 灵巧 updateAura(battle, st)
fn update_aura(b: &mut Battle, st: &AddonSt) {
    let v = match st.aura_mods.get() { Some(v) => v, None => return };
    let offs: &[(i32, i32)] = if st.aura_wide.get() { &N8 } else { &N4 };
    let mut next: Vec<usize> = vec![];
    for &m in st.members("skillfulShip") {
        let active = on_field(b, m);
        if !active && (b.units[m].remove_reason.as_deref() != Some("killed") || !b.is_down(m)) { continue; }
        if active && !next.contains(&m) { next.push(m); }
        let (r, c) = if active { (b.units[m].tile_r, b.units[m].tile_c) } else { b.rest_tile(m) };
        for &(dr, dc) in offs {
            if let Some(a) = unit_at_k(b, r + dr, c + dc) { if b.units[a].kind == Kind::Op && b.units[a].owner_id.as_deref() == Some(st.pid.as_str()) && on_field(b, a) && !next.contains(&a) { next.push(a); } }
        }
    }
    let cur = std::mem::take(&mut *st.aura.borrow_mut());
    for u in cur { if !next.contains(&u) { b.remove_buff_key(u, "bond:skillfulShip"); } }
    for &u in &next {
        match b.units[u].find_buff("bond:skillfulShip") {
            None => { let mut bs = BuffSpec::new("bond:skillfulShip"); bs.mods = Some(vec![("aspd".into(), v)]); b.add_buff(u, bs); }
            Some(bf) => { let same = bf.borrow().mods.as_ref().map(|m| m.len() == 1 && m[0].0 == "aspd" && m[0].1 == v).unwrap_or(false); if !same { bf.borrow_mut().mods = Some(vec![("aspd".into(), v)]); b.units[u].mark_dirty(); } }
        }
    }
    *st.aura.borrow_mut() = next;
}

/// addon/battle.js install (after installArcaneExtra): per-player tiers, passives, then the hooks.
/// Ported: 精准 (the tier-2 silence too: no V3_1 blackboard carries `silence`, so unverified against JS), 迅捷, 灵巧, 奥术 (the
/// act3 rider), 坚守, 助力, 突袭, 不屈, 协防, 独行, 绝技; todo: 奥术 base_damage_scale (season one).
fn install_addon(b: &mut Battle, pids: &[String]) {
    let mut states: Vec<Rc<AddonSt>> = vec![];
    for pid in pids {
        let ops: Vec<usize> = b.ally_units.iter().copied().filter(|&u| b.units[u].kind == Kind::Op && b.units[u].owner_id.as_deref() == Some(pid.as_str())).collect();
        let mut st = AddonSt { pid: pid.clone(), ops: ops.clone(), tiers: vec![], bb: vec![], members: vec![], pending: std::cell::Cell::new(false), aura_mods: Default::default(), aura_wide: Default::default(), aura: Default::default(),
            raid_mods: Default::default(), raid_milestone: Default::default() };
        for id in ADDON {
            let t = bond_tier(b, pid, id);
            if t <= 0.0 { continue; }
            if !matches!(id, "preciShip" | "soloShip" | "arcaneShip" | "suntShip" | "skillfulShip" | "swiftShip" | "indomShip" | "steadShip" | "deputShip" | "raidShip" | "emptyShip") { todo!("add-on bond battle effect {}", id); }
            st.tiers.push((id, t));
            st.bb.push((id, buff_params(bond_record(b, id), "env_gbuff_new").unwrap_or_default()));
            st.members.push((id, ops.iter().copied().filter(|&u| is_member(b, u, id)).collect()));
        }
        if !st.tiers.is_empty() { states.push(Rc::new(st)); }
    }
    if states.is_empty() { return; }
    for st in &states { apply_passives(b, st); apply_static(b, st); }
    let states = Rc::new(states);
    let has = |id: &str| states.iter().any(|s| s.tier(id) > 0.0);
    if states.iter().any(|s| s.tier("preciShip") >= 2.0 && nb(s.bb("preciShip"), "silence") > 0.0) {
        // 精准 tier 2 (a season whose blackboard carries `silence`): a ranged operator's attack silences the enemies it targets
        let sts = states.clone();
        b.on("attack", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let a = match c.attacker { Some(a) => a, None => return };
            let st = match sts.iter().find(|s| bt.units[a].owner_id.as_deref() == Some(s.pid.as_str())) { Some(s) => s.clone(), None => return };
            if st.tier("preciShip") < 2.0 || !matches!(&bt.units[a].def, Def::Op(d) if d.position == "RANGED") { return; }
            let duration = nb(st.bb("preciShip"), "silence");
            if !(duration > 0.0) { return; }
            for t in c.targets.clone() {
                if bt.units[t].side == Side::Enemy && bt.units[t].alive { bt.apply_status(t, "silence", crate::sim::status::StatusOpts { duration: Some(duration), source: Some(a), ..Default::default() }); }
            }
        }), 0.0, Owner::None, false);
    }
    if states.iter().any(|s| s.tiers.iter().any(|t| LAYERED.contains(&t.0))) {
        let sts = states.clone();
        b.on("bondLayersChanged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let pid = c.extra.get("playerId").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let bond = c.extra.get("bondId").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let st = match sts.iter().find(|s| s.pid == pid) { Some(s) => s.clone(), None => return };
            if st.tier(&bond) <= 0.0 || !LAYERED.contains(&bond.as_str()) || st.pending.get() { return; }
            st.pending.set(true);
            bt.after(0.0, Rc::new(move |b2: &mut Battle, _s| { st.pending.set(false); apply_passives(b2, &st); if st.tier("skillfulShip") > 0.0 { update_aura(b2, &st); } }), Owner::None, false);
        }), 0.0, Owner::None, false);
    }
    // 灵巧 aura (deploy / death immediately, relocations through a cheap poll)
    if has("skillfulShip") {
        let aura: Rc<Vec<Rc<AddonSt>>> = Rc::new(states.iter().filter(|s| s.tier("skillfulShip") > 0.0).cloned().collect());
        let refresh = { let a = aura.clone(); Rc::new(move |bt: &mut Battle, pid: Option<String>| { for st in a.iter() { if pid.is_none() || pid.as_deref() == Some(st.pid.as_str()) { update_aura(bt, st); } } }) };
        let r1 = refresh.clone();
        b.on("battleStart", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| r1(bt, None)), 0.0, Owner::None, false);
        for ev in ["deploy", "death"] {
            let (r2, sts) = (refresh.clone(), states.clone());
            b.on(ev, Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let u = match c.unit { Some(u) => u, None => return };
                if bt.units[u].kind != Kind::Op { return; }
                let oid = bt.units[u].owner_id.clone();
                if sts.iter().any(|s| oid.as_deref() == Some(s.pid.as_str()) && s.tier("skillfulShip") > 0.0) { r2(bt, oid); }
            }), 0.0, Owner::None, false);
        }
        let r3 = refresh.clone();
        b.every(0.25, Rc::new(move |bt: &mut Battle, _s| r3(bt, None)), Owner::None, false);
    }
    // 突袭: a revive arms one reselect; the 0.25 s poll jumps idle / ready members next to a ground enemy
    let raid: Vec<Rc<AddonSt>> = states.iter().filter(|s| s.tier("raidShip") > 0.0 && !s.members("raidShip").is_empty()).cloned().collect();
    if !raid.is_empty() {
        let raid = Rc::new(raid);
        let r1 = raid.clone();
        b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let u = match c.unit { Some(u) => u, None => return };
            let moved = c.extra.get("move").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false);
            // SH_DEV_FIXES=undying (upstream 6ff591cf): 不屈's stand-up comes through the redeploy phase with its timer already
            // at 0; its free-deploy flag, still set here (this hook is registered before 不屈's, which spends it), marks it as a
            // revive. Off = 0.4.1: only an exit before the respawn timer counts (不屈 redeployed inside `death` then).
            let early = bt.units[u].respawn_at > bt.time + 1e-9
                || (crate::devfix::on(crate::devfix::UNDYING) && bt.units[u].mem.get("indomFreeDeploy").and_then(|x| x.as_bool()) == Some(true));
            if c.initial || moved || bt.units[u].remove_reason.as_deref() != Some("killed") || !early { return; }
            if r1.iter().any(|s| s.members("raidShip").contains(&u)) { let seq = bt.units[u].deploy_seq as f64; bt.units[u].mem.insert("raidReviveSeq".into(), seq.into()); }
        }), 0.0, Owner::None, false);
        b.every(RAID_POLL, Rc::new(move |bt: &mut Battle, _s| { for st in raid.iter() { raid_poll(bt, st); } }), Owner::None, false);
    }
    if has("swiftShip") { // 迅捷: a member's skill end → p chance of +normal_sp; at power_bond_stack_cnt layers, p chance of +power_sp
        let sts = states.clone();
        b.on("skillEnd", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let u = match c.unit { Some(u) => u, None => return };
            if bt.units[u].kind != Kind::Op || c.reason.as_deref() == Some("death") || !bt.units[u].alive || bt.units[u].skill.is_none() { return; }
            let st = match sts.iter().find(|s| bt.units[u].owner_id.as_deref() == Some(s.pid.as_str())) { Some(s) => s.clone(), None => return };
            if st.tier("swiftShip") <= 0.0 { return; }
            let bb = st.bb("swiftShip").clone();
            let lv = bond_layers(bt, &st.pid, "swiftShip");
            let p = crate::jsmath::max(0.0, crate::jsmath::min(1.0, nb(&bb, "base_prob") + nb(&bb, "prob_per_stack") * lv));
            if st.members("swiftShip").contains(&u) && bt.rng.next() < p { bt.skill_gain_sp(u, nb(&bb, "normal_sp"), "bond", false, false); }
            if lv >= super::kits::num(bb.get("power_bond_stack_cnt"), f64::INFINITY) && bt.rng.next() < p { bt.skill_gain_sp(u, nb(&bb, "power_sp"), "bond", false, false); }
        }), 0.0, Owner::None, false);
    }
    if has("soloShip") || states.iter().any(|s| s.tier("suntShip") >= 2.0) {
        let sts = states.clone();
        b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let u = match c.unit { Some(u) => u, None => return };
            if bt.units[u].kind != Kind::Op && bt.units[u].kind != Kind::Token { return; }
            let st = match sts.iter().find(|s| bt.units[u].owner_id.as_deref() == Some(s.pid.as_str())) { Some(s) => s.clone(), None => return };
            if bt.units[u].kind == Kind::Op && st.tier("soloShip") > 0.0 && st.members("soloShip").contains(&u) && bt.units[u].skill.is_some() {
                let n = nb(st.bb("soloShip"), "sp");
                if n > 0.0 { bt.skill_gain_sp(u, n, "init", false, false); }
            }
            if bt.units[u].kind == Kind::Token && st.tier("suntShip") >= 2.0 && bt.units[u].owner_unit.map(|o| is_elite_unit(bt, o)).unwrap_or(false) { let bb = st.bb("suntShip").clone(); sunt_sp_cost(bt, u, &bb); }
        }), 0.0, Owner::None, false);
    }
    if has("indomShip") { // 不屈: a ground operator leaving (killed / retreat / merchant) → p chance of an immediate free redeploy
        // (a 傀儡师 switch — hook `dollSwap` — banks the free deployment: u.mem.indomFreeDeploy)
        let sts: Rc<Vec<Rc<AddonSt>>> = states.clone();
        let sts2 = states.clone();
        let st_of = |bt: &Battle, sts: &[Rc<AddonSt>], u: usize| -> Option<Rc<AddonSt>> {
            if bt.units[u].kind != Kind::Op || bt.units[u].def.op().position != "MELEE" { return None; }
            sts.iter().find(|s| bt.units[u].owner_id.as_deref() == Some(s.pid.as_str())).filter(|s| s.tier("indomShip") > 0.0).cloned()
        };
        b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let u = match c.unit { Some(u) => u, None => return };
            let banked = crate::jsv::truthy(bt.units[u].mem.get("indomFreeDeploy"));
            let r = c.reason.as_deref().unwrap_or("");
            if !(r == "killed" || r == "retreat" || r == "merchant") { return; }
            let st = st_of(bt, &sts, u);
            if st.is_none() && !(banked && bt.units[u].kind == Kind::Op) { return; }
            if let Some(st) = &st {
                if r == "killed" && st.tier("indomShip") >= 2.0 {
                    let sp = nb(st.bb("indomShip"), "sp");
                    if sp > 0.0 { for &o in &st.ops { if bt.units[o].alive && bt.units[o].deployed && bt.units[o].skill.is_some() { bt.skill_gain_sp(o, sp, "bond", false, false); } } }
                }
            }
            // SH_DEV_FIXES=undying (upstream e0910eb6, PR #1069 / DESIGN §37.491; the official card buff UNTIL_NEXT_SPAWN with
            // respawn_time 0 and cost_scale 0): no same-tick lock and no redeploy inside `death` — a hit banks a free deploy
            // (indomFreeDeploy + indomPending), sets the respawn timer to now and claims the death (revivedBy), and the
            // redeploy phase (check_redeploys, cost 0) stands the unit up where it lies, waiting while its tile is taken; a
            // second lethal hit in the same tick rolls again. Off = 0.4.1: an immediate free redeploy here, at most one a tick.
            let dev = crate::devfix::on(crate::devfix::UNDYING);
            if bt.units[u].alive || bt.units[u].removed || (!dev && bt.units[u].mem.get("indomShip").and_then(|x| x.as_f64()) == Some(bt.time)) { return; }
            let go = banked || match &st { Some(st) => { let bb = st.bb("indomShip").clone(); let p = crate::jsmath::max(0.0, crate::jsmath::min(1.0, nb(&bb, "base_prob") + nb(&bb, "prob_per_stack") * bond_layers(bt, &st.pid, "indomShip"))); bt.rng.next() < p } None => false };
            if go && dev {
                let t = bt.time;
                let un = &mut bt.units[u];
                un.mem.insert("indomFreeDeploy".into(), true.into());
                un.mem.insert("indomPending".into(), true.into());
                un.respawn_at = crate::jsmath::min(un.respawn_at, t);
                c.extra.insert("revivedBy".into(), "bond:indomShip".into());
            } else if go { let t = bt.time; bt.units[u].mem.insert("indomShip".into(), t.into()); bt.redeploy(u, true, None, false); }
        }), 10.0, Owner::None, false);
        b.on("dollSwap", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let u = match c.unit { Some(u) => u, None => return };
            let st = match st_of(bt, &sts2, u) { Some(s) => s, None => return };
            if !bt.units[u].alive || crate::jsv::truthy(bt.units[u].mem.get("indomFreeDeploy")) { return; }
            let bb = st.bb("indomShip").clone();
            let p = crate::jsmath::max(0.0, crate::jsmath::min(1.0, nb(&bb, "base_prob") + nb(&bb, "prob_per_stack") * bond_layers(bt, &st.pid, "indomShip")));
            if bt.rng.next() < p { bt.units[u].mem.insert("indomFreeDeploy".into(), true.into()); }
        }), 0.0, Owner::None, false);
        b.on("deploy", Rc::new(|bt: &mut Battle, c: &mut Ctx| { if let Some(u) = c.unit {
            // SH_DEV_FIXES=undying: the banked stand-up is this deploy — the revive's time goes on mem.indomShip here
            if crate::devfix::on(crate::devfix::UNDYING) && crate::jsv::truthy(bt.units[u].mem.get("indomPending")) {
                let t = bt.time;
                bt.units[u].mem.insert("indomPending".into(), false.into());
                bt.units[u].mem.insert("indomShip".into(), t.into());
            }
            if crate::jsv::truthy(bt.units[u].mem.get("indomFreeDeploy")) { bt.units[u].mem.insert("indomFreeDeploy".into(), false.into()); }
        } }), 0.0, Owner::None, false);
    }
    // 坚守 (tier 2) share + thorns, 奥术 rider
    let stead = states.iter().any(|s| s.tier("steadShip") >= 2.0);
    let arcane = has("arcaneShip");
    if stead {
        let sts = states.clone();
        b.on("hpDamage", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let t = match c.target { Some(t) => t, None => return };
            let share = c.info.as_ref().map(|d| d.borrow().tags.iter().any(|x| x == "bond:stead:share")).unwrap_or(false);
            if bt.units[t].side != Side::Ally || bt.units[t].kind != Kind::Op || share { return; }
            let st = match sts.iter().find(|s| bt.units[t].owner_id.as_deref() == Some(s.pid.as_str())) { Some(s) => s.clone(), None => return };
            if st.tier("steadShip") < 2.0 || st.members("steadShip").contains(&t) { return; }
            let members: Vec<usize> = st.members("steadShip").iter().copied().filter(|&m| on_field(bt, m)).collect();
            if members.is_empty() { return; }
            let ratio = crate::jsmath::max(0.0, crate::jsmath::min(1.0, nb(st.bb("steadShip"), "damage_resistance")));
            crate::sim::attack::reserve_transfer(c, ratio, "bond:stead:share", Rc::new(move |b2: &mut Battle, amount: f64, tags: &[String]| {
                let n = members.len() as f64;
                for &m in &members {
                    b2.deal_damage_req(None, None, m, crate::sim::attack::DmgOpts { amount: amount / n, typ: "true".into(), can_dodge: Some(false), calculation: Some("resolved".into()), tags: tags.to_vec(), ..Default::default() }, None);
                }
            }));
        }), -2000.0, Owner::None, false);
    }
    if stead || arcane {
        let sts = states.clone();
        b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let t = match c.target { Some(t) => t, None => return };
            let dmg = match &c.info { Some(d) => d.clone(), None => return };
            if bt.units[t].side == Side::Ally {
                if !stead || bt.units[t].kind != Kind::Op { return; }
                let st = match sts.iter().find(|s| bt.units[t].owner_id.as_deref() == Some(s.pid.as_str())) { Some(s) => s.clone(), None => return };
                if st.tier("steadShip") < 2.0 { return; }
                // (dmg.steadThorn: the thorn hits an enemy source, never an ally — it cannot reach this branch)
                let skip = { let d = dmg.borrow(); d.tags.iter().any(|x| x == "bond:stead:share" || x == "hpLoss") } || c.extra.get("type").and_then(|x| x.as_str()) == Some("element");
                if skip || !st.members("steadShip").contains(&t) { return; }
                let bb = st.bb("steadShip").clone();
                if bb.get("base_damage_value").map(|x| x.is_null()).unwrap_or(true) && bb.get("damage_value_per_stack").map(|x| x.is_null()).unwrap_or(true) { return; }
                let last = bt.units[t].mem.get("bond:steadShip:cd").and_then(|x| x.as_f64()).unwrap_or(f64::NEG_INFINITY);
                if bt.time - last < nb(&bb, "cd_duration") - 1e-9 { return; }
                let now = bt.time; bt.units[t].mem.insert("bond:steadShip:cd".into(), now.into());
                let src = match c.source { Some(s) if bt.units[s].side == Side::Enemy && bt.units[s].alive => s, _ => return };
                let amount = nb(&bb, "base_damage_value") + nb(&bb, "damage_value_per_stack") * bond_layers(bt, &st.pid, "steadShip");
                bt.deal_damage(Some(t), src, crate::sim::attack::DmgOpts { amount, typ: "arts".into(), can_dodge: Some(false), sourceless: true, ..Default::default() });
                if bt.units[src].alive && bb.get("damage_scale").map(|x| !x.is_null()).unwrap_or(false) {
                    bt.apply_status(src, "fragile", crate::sim::status::StatusOpts { duration: Some(super::kits::num(bb.get("weak[limit]"), 5.0)), value: Some(super::kits::num(bb.get("damage_scale"), 1.0) - 1.0), source: Some(t), ..Default::default() });
                }
                return;
            }
            if !arcane || bt.units[t].side != Side::Enemy || !bt.units[t].alive { return; }
            let src = match c.source { Some(s) if bt.units[s].kind == Kind::Op => s, _ => return };
            let st = match sts.iter().find(|s| bt.units[src].owner_id.as_deref() == Some(s.pid.as_str())) { Some(s) => s.clone(), None => return };
            if st.tier("arcaneShip") <= 0.0 || !st.members("arcaneShip").contains(&src) { return; }
            // regulation.js arcaneRider (act3: no base_damage_scale): ATK snapshotted now; element / dot / periodic hits get
            // the rider one tick later (after(0)), ordinary hits in this chain
            if arcane_rider_skips(&dmg.borrow()) { return; }
            let bb = st.bb("arcaneShip");
            let scale = (nb(bb, "atk_base") + nb(bb, "atk_per_stack") * bond_layers(bt, &st.pid, "arcaneShip")).abs();
            if !(scale > 0.0) { return; }
            let amount = scale * bt.units[src].s().atk;
            let deal = Rc::new(move |b2: &mut Battle, _s: &crate::sim::hooks::SchedRef| {
                if !b2.units[t].alive || b2.units[t].removed { return; }
                b2.deal_damage(Some(src), t, crate::sim::attack::DmgOpts { amount, typ: "arts".into(), attack_type: Some("ADDITION".into()), tags: vec!["addition".into(), "bond:arcane".into()], ..Default::default() });
            });
            if rider_defers(&dmg.borrow()) { bt.after(0.0, deal, Owner::Unit(src), false); }
            else { let s: crate::sim::hooks::SchedRef = Rc::new(std::cell::RefCell::new(crate::sim::hooks::SchedState { due: 0.0, cancelled: false, count: 0 })); deal(bt, &s); }
        }), 0.0, Owner::None, false);
    }
}

/// regulation.js reached(battle, pid, bondId, cnt): the bond's count (or the tier of that threshold) reaches cnt
fn reached(b: &Battle, pid: &str, id: &str, cnt: f64) -> bool {
    let st = match bond_state(b, pid, id) { Some(s) => s, None => return false };
    if !crate::jsv::truthy(st.get("active")) { return false; }
    if !(cnt > 0.0) { return false; }
    if super::kits::num(st.get("count"), 0.0) >= cnt { return true; }
    let pos = bond_record(b, id).and_then(|r| r.get("thresholds").and_then(|x| x.as_array())).and_then(|th| th.iter().position(|x| x.as_f64() == Some(cnt)));
    match pos { Some(i) => bond_tier(b, pid, id) >= (i + 1) as f64, None => false }
}

/// regulation.js arcaneArea(battle, need): the max 奥术 layers of the battle's players, and whether any player's count
/// reached `need` (a pair / 联防 field shares one Battle)
fn arcane_area(b: &Battle, need: f64) -> (f64, bool) {
    let (mut max_layers, mut met) = (0.0, false);
    for p in &b.players {
        let l = bond_layers(b, &p.player_id, "arcaneShip");
        if l > max_layers { max_layers = l; }
        if reached(b, &p.player_id, "arcaneShip", need) { met = true; }
    }
    (max_layers, met)
}
const ARCANE_REVEAL: &str = "bond:arcane:reveal";
/// regulation.js syncArcaneStealth(battle): 隐匿 is void (a `reveal` buff) while a powered 奥术 member's range covers the
/// enemy; leaving the range restores it
fn sync_arcane_stealth(b: &mut Battle) {
    let need = nb(&buff_params(bond_record(b, "arcaneShip"), "act3autochess_bond_eff_arcane").unwrap_or_default(), "power_bond_char_cnt");
    let mut members: Vec<usize> = vec![];
    for pi in 0..b.players.len() {
        let pid = b.players[pi].player_id.clone();
        if !reached(b, &pid, "arcaneShip", need) { continue; }
        // bondMembers(battle, pid, 'arcaneShip', { fieldOnly: true })
        for &u in &b.ally_units { if b.units[u].owner_id.as_deref() == Some(pid.as_str()) && b.units[u].kind == Kind::Op && on_field(b, u) && is_member(b, u, "arcaneShip") { members.push(u); } }
    }
    let mut i = 0usize;
    while i < b.enemies.len() {
        let e = b.enemies[i]; i += 1;
        let held = b.units[e].find_buff(ARCANE_REVEAL).is_some();
        let inside = b.units[e].alive && b.units[e].s().flags.has("stealth") && members.iter().any(|&m| super::kits::body_in_range(b, e, &b.units[m].range_keys));
        if inside {
            if !held { let mut bs = BuffSpec::new(ARCANE_REVEAL); bs.flags = Some(Flags::of(&["reveal"])); bs.duration = Some(f64::INFINITY); bs.refresh = Some(Refresh::Replace); b.add_buff(e, bs); }
        } else if held { b.remove_buff_key(e, ARCANE_REVEAL); }
    }
}
/// regulation.js installArcaneExtra: the act3 奥术 power clauses — only once some player of the battle reached the power count:
/// every non-element / non-流失 hit on an enemy (any source, sourceless included) steps its RES down by magic_res_add toward
/// the floor of the battle's max layers; 隐匿 void inside powered members' ranges (0.2 s poll + on stealth)
fn install_arcane_extra(b: &mut Battle) {
    let sample = buff_params(bond_record(b, "arcaneShip"), "act3autochess_bond_eff_arcane");
    let s = match sample { Some(s) => s, None => return };
    if s.get("base_damage_scale").map(|x| !x.is_null()).unwrap_or(false) || s.get("atk_base").map(|x| x.is_null()).unwrap_or(true) { return; }
    // the blackboard is data (constant within the battle): read once here instead of on every hit
    let enemy = Rc::new(buff_params(bond_record(b, "arcaneShip"), "act3autochess_bond_eff_arcane_power[enemy]").unwrap_or_default());
    if !arcane_area(b, nb(&enemy, "power_bond_char_cnt")).1 { return; }
    b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let t = match c.target { Some(t) => t, None => return };
        if bt.units[t].side != crate::sim::Side::Enemy || !bt.units[t].alive { return; }
        { let d = match &c.info { Some(d) => d.borrow(), None => return }; if d.typ == "element" || d.typ == "elemental" || d.tags.iter().any(|x| x == "hpLoss") { return; } }
        let (l, met) = arcane_area(bt, nb(&enemy, "power_bond_char_cnt"));
        if !met { return; }
        let floor = crate::jsmath::max(super::kits::num(enemy.get("magic_res_max_min"), -100.0), super::kits::num(enemy.get("magic_res_max_base"), -30.0) + nb(&enemy, "magic_res_max_per_stack") * l);
        // the stored magic_resistance steps by magic_res_add while above the floor (a deeper floor steps once, no replay)
        let prev = super::kits::num(bt.units[t].mem.get("arcaneResAcc"), 0.0);
        if !(prev > floor) { return; }
        let acc = crate::jsmath::max(floor, prev + super::kits::num(enemy.get("magic_res_add"), -1.0));
        bt.units[t].mem.insert("arcaneResAcc".into(), acc.into());
        let effective = bt.units[t].base.res + acc;
        let shown = crate::jsmath::min(100.0, crate::jsmath::max(0.0, effective));
        let (official, engine) = ((100.0 - effective) / 100.0, (100.0 - shown) / 100.0);
        let mut mods: Mods = vec![("resFlat".into(), acc)];
        if engine > 0.0 && (official - engine).abs() > 1e-9 { mods.push(("artsTakenMul".into(), official / engine)); }
        passive_buff(bt, t, "bond:arcane:res", mods);
    }), 0.0, Owner::None, false);
    b.every(0.2, Rc::new(|bt: &mut Battle, _s| sync_arcane_stealth(bt)), Owner::None, false);
    b.on("statusApplied", Rc::new(|bt: &mut Battle, c: &mut Ctx| {
        if c.status.as_deref() != Some("stealth") { return; }
        let t = match c.target { Some(t) => t, None => return };
        if bt.units[t].side != crate::sim::Side::Enemy { return; }
        sync_arcane_stealth(bt);
    }), 0.0, Owner::None, false);
}

/// economy.js addLayers(playerId, bondId, n, reason, { source }): in-battle layer gains (layerGain hook may change n);
/// a written gain announces `bondLayersChanged`
pub fn add_layers(b: &mut Battle, pid: &str, bond: &str, n: f64, reason: &str, source: Option<usize>) -> f64 {
    let n_req = n;
    let added = add_layers_inner(b, pid, bond, n, reason, source);
    // crate::layercap: the battle's layer-gain log, when one is attached (one map lookup otherwise)
    if let Some(l) = b.ext.get("layercap:log").cloned() { crate::layercap::note_gain(b, &l, pid, bond, n_req, added, reason, source); }
    added
}
fn add_layers_inner(b: &mut Battle, pid: &str, bond: &str, n: f64, reason: &str, source: Option<usize>) -> f64 {
    if !b.flags.layer_gains_enabled || !(n > 0.0) || !n.is_finite() { return 0.0; }
    if no_stack(b, bond) { return 0.0; }
    let pi = match b.player_index(Some(pid)) { Some(i) => i, None => return 0.0 };
    let has_state = b.players[pi].bonds.get(bond).map(|x| x.is_object()).unwrap_or(false);
    let live = if has_state { crate::sim::fin(b.players[pi].bonds[bond].get("layers"), 0.0) } else { crate::sim::fin(b.per_player[pi].layer_gains.get(bond), 0.0) };
    let room = |before: f64, n: f64| -> f64 { if !(n > 0.0) { return 0.0; } let bf = if before.is_finite() && before > 0.0 { before } else { 0.0 }; crate::jsmath::max(0.0, crate::jsmath::min(n, crate::player::BOND_LAYER_CAP - bf)) };
    if !(room(live, f64::INFINITY) > 0.0) { return 0.0; }
    let mut n = n;
    if b.has_hook("layerGain") {
        let tile = source.and_then(|u| { let x = &b.units[u]; let here = x.alive && x.deployed && !x.hidden; if !here && !(x.death_at == b.time && !x.alive) { return None; }
            Some(if x.side == Side::Ally { serde_json::json!([x.tile_r, x.tile_c]) } else { serde_json::json!([crate::jsmath::round(x.y), crate::jsmath::round(x.x)]) }) });
        let mut c = Ctx { source, amount: n, reason: Some(reason.into()), ..Default::default() };
        c.extra.insert("playerId".into(), pid.into()); c.extra.insert("bondId".into(), bond.into()); c.extra.insert("tile".into(), tile.unwrap_or(Value::Null));
        b.emit("layerGain", &mut c);
        n = c.amount;
        if let Some(l) = b.ext.get("layercap:log").cloned() { crate::layercap::note_hook(&l, n); }
        if !(n > 0.0) || !n.is_finite() { return 0.0; }
    }
    let add = room(live, n);
    if !(add > 0.0) { return 0.0; }
    let lg = crate::sim::fin(b.per_player[pi].layer_gains.get(bond), 0.0) + add;
    b.per_player[pi].layer_gains.insert(bond.into(), lg.into());
    if has_state { let l = crate::sim::fin(b.players[pi].bonds[bond].get("layers"), 0.0) + add; b.players[pi].bonds[bond]["layers"] = l.into(); }
    let mut c = Ctx { amount: add, ..Default::default() };
    c.extra.insert("playerId".into(), pid.into()); c.extra.insert("bondId".into(), bond.into());
    b.emit("bondLayersChanged", &mut c);
    add
}
type Caps = std::cell::RefCell<std::collections::HashMap<String, f64>>;
/// support gainLayers(battle, { playerId, bonds, n, requireActive, source, reason, cap, capKey })
pub fn gain_layers(b: &mut Battle, pid: &str, bonds: &[String], n: f64, require_active: bool, source: Option<usize>, reason: &str, cap: f64, cap_key: Option<&str>) -> f64 {
    if !b.flags.layer_gains_enabled { return 0.0; }
    let k0 = if n.is_finite() { n.floor() } else { 0.0 };
    if !(k0 > 0.0) { return 0.0; }
    let caps: Option<Rc<Caps>> = if cap_key.is_some() && cap.is_finite() {
        Some(match b.ext.get("support:layerCaps") { Some(x) => x.clone().downcast::<Caps>().unwrap(), None => { let m: Rc<Caps> = Rc::new(Default::default()); b.ext.insert("support:layerCaps", m.clone()); m } })
    } else { None };
    let mut total = 0.0;
    for bd in bonds {
        if bd.is_empty() { continue; }
        if require_active && !bond_active(b, pid, bd) { continue; }
        let mut k = k0;
        let mut ck: Option<String> = None;
        let log = b.ext.get("layercap:log").cloned();
        if let Some(c) = &caps {
            let key = format!("{}|{}", cap_key.unwrap(), bd);
            let used = c.borrow().get(&key).copied().unwrap_or(0.0);
            k = crate::jsmath::min(k, crate::jsmath::max(0.0, cap.floor() - used));
            if let Some(l) = &log { if k < k0 { crate::layercap::note_capped(b, l, pid, bd, k0, k, cap, used, cap_key.unwrap(), source); } }
            if !(k > 0.0) { continue; }
            ck = Some(key);
        }
        if let Some(l) = &log { crate::layercap::set_key(l, cap_key, cap); }
        let added = add_layers(b, pid, bd, k, reason, source);
        if let Some(l) = &log { crate::layercap::set_key(l, None, f64::INFINITY); }
        if added > 0.0 { total += added; if let (Some(key), Some(c)) = (ck, &caps) { let v = c.borrow().get(&key).copied().unwrap_or(0.0) + k; c.borrow_mut().insert(key, v); } }
    }
    total
}
/// support topActiveBond(battle, pid): the active bond with the most layers (battle.data.bondIds order breaks ties); a
/// noStack bond is never the top one
pub fn top_active_bond(b: &Battle, pid: &str) -> Option<String> {
    let ids: Vec<String> = b.data.raw.get("game").and_then(|g| g.get("bonds")).and_then(|x| x.as_object()).map(|o| o.keys().cloned().collect()).unwrap_or_default();
    let mut best = None; let mut bl = -1.0;
    for id in ids { if !bond_active(b, pid, &id) || no_stack(b, &id) { continue; } let l = bond_layers(b, pid, &id); if l > bl { bl = l; best = Some(id); } }
    best
}

pub fn passive_buff_pub(b: &mut Battle, u: usize, key: &str, mods: Mods) { passive_buff(b, u, key, mods); }
pub fn reached_pub(b: &Battle, pid: &str, id: &str, cnt: f64) -> bool { reached(b, pid, id, cnt) }
type LayerFns = std::cell::RefCell<(Vec<(String, Vec<Rc<dyn Fn(&mut Battle)>>)>, Vec<String>, bool)>;
/// regulation.js onLayers(battle, pid, bondId, fn) (also core.js onLayers): run fn (deferred, once per key) after a
/// `bondLayersChanged` of that bond (a written permanent gain or any temporary-layer change)
pub fn on_layers(b: &mut Battle, pid: &str, bond: &str, f: Rc<dyn Fn(&mut Battle)>) {
    let st: Rc<LayerFns> = match b.ext.get("bonds:reg:layers") { Some(x) => x.clone().downcast::<LayerFns>().unwrap(), None => { let m: Rc<LayerFns> = Rc::new(Default::default()); b.ext.insert("bonds:reg:layers", m.clone()); m } };
    let k = format!("{}|{}", pid, bond);
    { let mut g = st.borrow_mut(); match g.0.iter_mut().find(|x| x.0 == k) { Some(x) => x.1.push(f), None => g.0.push((k, vec![f])) } }
    if st.borrow().2 { return; }
    st.borrow_mut().2 = true;
    let s2 = st.clone();
    b.on("bondLayersChanged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let key = format!("{}|{}", c.extra.get("playerId").and_then(|x| x.as_str()).unwrap_or(""), c.extra.get("bondId").and_then(|x| x.as_str()).unwrap_or(""));
        let list = match s2.borrow().0.iter().find(|x| x.0 == key) { Some(x) => x.1.clone(), None => return };
        if s2.borrow().1.contains(&key) { return; }
        s2.borrow_mut().1.push(key.clone());
        let s3 = s2.clone();
        bt.after(0.0, Rc::new(move |b2: &mut Battle, _s| { s3.borrow_mut().1.retain(|x| x != &key); for f in &list { f(b2); } }), Owner::None, false);
    }), -100.0, Owner::None, false);
}

/// core.js installVictoria(battle, pid, bb, members): members carrying equipment deal ×(base + per-stack · layers); at the
/// power tier, +ATK per item carried (normal / golden)
fn install_victoria(b: &mut Battle, pid: &str, bb: serde_json::Map<String, Value>, members: Vec<usize>) {
    let (base, per) = (super::kits::num(bb.get("base_damage_scale"), 1.0), super::kits::num(bb.get("damage_scale_per_stack"), 0.0));
    let (p1, m1) = (pid.to_string(), members.clone());
    let apply: Rc<dyn Fn(&mut Battle)> = Rc::new(move |bt: &mut Battle| {
        let mul = base + per * bond_layers(bt, &p1, "victoriaShip");
        for &u in &m1 { if !bt.units[u].items.is_empty() { passive_buff(bt, u, "bond:victoria", vec![("dmgDealtMul".into(), mul)]); } }
    });
    apply(b);
    on_layers(b, pid, "victoriaShip", apply);
    if !reached(b, pid, "victoriaShip", super::kits::num(bb.get("power_bond_char_cnt"), 0.0)) { return; }
    let normal = super::kits::num(bb.get("atk_normal_equip"), 0.0);
    let golden = normal + super::kits::num(bb.get("atk_golden_equip"), 0.0);
    for u in members {
        let ids = b.units[u].items.clone();
        if ids.is_empty() { continue; }
        let mut add = super::kits::num(bb.get("power_atk"), 0.0);
        if bb.get("power_atk").map(|x| x.is_null()).unwrap_or(true) { for id in &ids { add += if id.ends_with("_b") { golden } else { normal }; } }
        if add > 0.0 { passive_buff(b, u, "bond:victoria:atk", direct_mods(add, 0.0, 0.0)); }
    }
}
