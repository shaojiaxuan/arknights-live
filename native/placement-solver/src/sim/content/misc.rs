//! Domain installs: items/battle.js stub (equipped items live in items.rs), bands/battle.js (策略 battle parts: band
//! buffs by bbStr.key, Touch 外勤医疗's map characters), bands/commands.js (规程 指令 marks) and choices.js install
//! (机变 cards' battle side). The data version is act3autochess@V3_1: config.version.family 'regulation', season
//! act3autochess (support isVersionData true, isFirstPeriod false) — the branches on those are taken accordingly.
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::{json, Map, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

pub fn items_install(b: &mut Battle) {
    if b.ally_units.iter().any(|&u| b.units[u].kind == Kind::Op && !b.units[u].items.is_empty()) { todo!("equipped items in battle (items/battle.js)"); }
}

// =====================================================================================================================
// support helpers

fn num(v: Option<&Value>, d: f64) -> f64 { super::kits::num(v, d) }
fn game_rec(b: &Battle, file: &str, id: &str) -> Option<Value> { b.data.raw.get("game").and_then(|g| g.get(file)).and_then(|x| x.get(id)).filter(|x| !x.is_null()).cloned() }
fn effect_rec(b: &Battle, id: &str) -> Option<Value> { game_rec(b, "effects", id) }
fn band_rec(b: &Battle, id: &str) -> Option<Value> { game_rec(b, "bands", id) }

/// support buffsOf(rec): { key, bbKey, p: { ...bb, ...bbStr } }
struct Bf { key: Option<String>, bb_key: Option<String>, p: Map<String, Value> }
fn buffs_of(rec: Option<&Value>) -> Vec<Bf> {
    let mut out = vec![];
    for bf in rec.and_then(|r| r.get("buffs")).and_then(|x| x.as_array()).cloned().unwrap_or_default() {
        if !bf.is_object() { continue; }
        let mut p = bf.get("bb").and_then(|x| x.as_object()).cloned().unwrap_or_default();
        if let Some(s) = bf.get("bbStr").and_then(|x| x.as_object()) { for (k, v) in s { p.insert(k.clone(), v.clone()); } }
        out.push(Bf { key: bf.get("key").and_then(|x| x.as_str()).map(|s| s.to_string()),
            bb_key: bf.get("bbStr").and_then(|s| s.get("key")).and_then(|x| x.as_str()).map(|s| s.to_string()), p });
    }
    out
}
/// support isElite(u): a golden def (精锐) or a `_b` id
fn is_elite(b: &Battle, u: UId) -> bool { match &b.units[u].def { Def::Op(d) => d.golden || d.id.ends_with("_b"), _ => false } }
/// support tierOf(u): an operator's shop tier, a token's summoner's, else 1
fn tier_of(b: &Battle, u: UId) -> f64 {
    let x = &b.units[u];
    if x.kind == Kind::Op { let d = x.def.op(); return crate::jsmath::max(1.0, num(d.v.get("tier").or(d.raw.get("tier")), 1.0).floor()); }
    match x.owner_unit { Some(o) => tier_of(b, o), None => 1.0 }
}
/// support playerOps(battle, pid, { fieldOnly })
fn player_ops(b: &Battle, pid: &str, field_only: bool) -> Vec<UId> {
    b.ally_units.iter().copied().filter(|&u| { let x = &b.units[u]; x.kind == Kind::Op && x.owner_id.as_deref() == Some(pid) && (!field_only || (x.alive && x.deployed)) }).collect()
}
/// battle.allies(ownerId)
fn allies_of(b: &Battle, pid: &str) -> Vec<UId> {
    b.ally_units.iter().copied().filter(|&u| { let x = &b.units[u]; x.alive && x.deployed && x.kind != Kind::Device && x.owner_id.as_deref() == Some(pid) }).collect()
}
fn passive(b: &mut Battle, u: UId, key: &str, mods: Mods) { super::bonds::passive_buff_pub(b, u, key, mods); }
/// items/battle.js addShieldLayer(battle, target, key, cap)
fn add_shield_layer(b: &mut Battle, t: UId, key: &str, cap: f64) -> bool {
    if !b.units[t].alive { return false; }
    let have = b.units[t].find_buff(key).map(|x| x.borrow().shield_hits).unwrap_or(0.0);
    if have >= cap { return false; }
    let mut bs = BuffSpec::new(key); bs.shield_hits = have + 1.0; bs.visible = true; bs.refresh = Some(Refresh::Replace);
    b.add_buff(t, bs);
    true
}
/// support matchBands(battle, pid): contentInfo.matchBands (by bandEffectId), else this battle's players' bands
fn match_bands(b: &Battle, pi: usize) -> Vec<String> {
    let eid = |id: &str| band_rec(b, id).and_then(|r| r.get("effectRef").and_then(|x| x.as_str()).map(|s| s.to_string())).unwrap_or_else(|| id.to_string());
    if let Some(a) = b.players[pi].input.get("contentInfo").and_then(|c| c.get("matchBands")).and_then(|x| x.as_array()).filter(|a| !a.is_empty()) {
        return a.iter().map(|x| eid(x.as_str().unwrap_or(""))).collect();
    }
    b.players.iter().filter_map(|p| p.band_id.as_deref().map(eid)).filter(|s| !s.is_empty()).collect()
}

// =====================================================================================================================
// bands/battle.js

const AMEDIC_BAND: &str = "band_amedic";
/// 'death' priority of 埃芒加德's revive (PRIO_RESPAWN − 1)
#[allow(dead_code)]
const PRIO_BAND_REVIVE: f64 = super::items::PRIO_RESPAWN - 1.0;

fn key_of(band: &Option<String>, part: &str) -> String {
    let id = band.clone().unwrap_or_else(|| "null".into());
    if part.is_empty() { format!("band:{}", id) } else { format!("band:{}:{}", id, part) }
}

pub fn bands_install(b: &mut Battle) {
    for pi in 0..b.players.len() {
        let ce = b.players[pi].input.get("commandEffectId").cloned();
        let band = if crate::jsv::truthy(ce.as_ref()) { ce.as_ref().and_then(|x| x.as_str()).and_then(|id| effect_rec(b, id)) }
            else { match b.players[pi].band_id.clone() { Some(id) if !id.is_empty() => band_rec(b, &id), _ => None } };
        let band = match band { Some(r) => r, None => continue };
        let band_id = b.players[pi].band_id.clone();
        let pid = b.players[pi].player_id.clone();
        for bf in buffs_of(Some(&band)) {
            let k = match &bf.bb_key { Some(k) => k.clone(), None => continue };
            let p = bf.p;
            match k.as_str() {
                "attr_common_global_buff" => {
                    // (ps.input.commandEffectId or the regulation family: always on this version's data)
                    for u in player_ops(b, &pid, false) {
                        if crate::jsv::truthy(p.get("filter_autochess_golden")) && !is_elite(b, u) { continue; }
                        let mut m = super::bonds::direct_mods(num(p.get("atk"), 0.0), 0.0, num(p.get("max_hp"), 0.0));
                        m.push(("aspd".into(), num(p.get("attack_speed"), 0.0)));
                        passive(b, u, &format!("{}:attributes", key_of(&band_id, "")), m);
                    }
                }
                // 阿米娅 众志合一
                "act1autochess_band2_buff" => {
                    let n = b.players[pi].bonds.as_object().map(|o| o.values().filter(|x| x.is_object() && crate::jsv::truthy(x.get("active"))).count()).unwrap_or(0) as f64;
                    let (mut atk, mut hp) = (0.0, 0.0);
                    let mut i = 1;
                    while i <= 9 && p.get(&format!("value_{}", i)).map(|x| !x.is_null()).unwrap_or(false) {
                        if n >= num(p.get(&format!("value_{}", i)), f64::INFINITY) { atk = num(p.get(&format!("atk_{}", i)), 0.0); hp = num(p.get(&format!("max_hp_{}", i)), 0.0); }
                        i += 1;
                    }
                    if !(atk > 0.0 || hp > 0.0) { continue; }
                    let mods = super::bonds::direct_mods(atk, 0.0, hp);
                    for u in player_ops(b, &pid, false) { passive(b, u, &key_of(&band_id, ""), mods.clone()); }
                }
                // 克莱门莎 崇高牺牲
                "act1autochess_band13_buff" => {
                    let bond = match p.get("bond_id").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) { Some(s) => s.to_string(), None => continue };
                    let by_level = p.get("bond_add_type").map(|x| x.is_null()).unwrap_or(true) || p.get("bond_add_type").and_then(|x| x.as_str()) == Some("by_charlevel");
                    let val = crate::jsmath::max(1.0, num(p.get("value"), 1.0).floor());
                    let pid2 = pid.clone();
                    b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                        let u = match c.unit { Some(u) => u, None => return };
                        if c.reason.as_deref() != Some("killed") || bt.units[u].kind != Kind::Op || bt.units[u].owner_id.as_deref() != Some(pid2.as_str()) || !super::bonds::unit_bonds(bt, u).contains(&bond) { return; }
                        let n = if by_level { tier_of(bt, u) } else { val };
                        super::bonds::gain_layers(bt, &pid2, &[bond.clone()], n, true, Some(u), "band", f64::INFINITY, None);
                    }), 0.0, Owner::None, false);
                }
                // 大帝 加急调派 (not season one: one stack per deployment, no cap)
                "act1autochess_band16_buff" => {
                    let mul = crate::jsmath::max(0.0, 1.0 + num(p.get("respawn_time"), 0.0));
                    if mul == 1.0 { continue; }
                    let key = key_of(&band_id, "");
                    let pid2 = pid.clone();
                    b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                        let u = match c.unit { Some(u) => u, None => return };
                        if bt.units[u].kind != Kind::Op || bt.units[u].owner_id.as_deref() != Some(pid2.as_str()) { return; }
                        let mut bs = BuffSpec::new(&key); bs.mods = Some(vec![("redeployMul".into(), mul)]); bs.refresh = Some(Refresh::Stack); bs.stacks = Some(1.0);
                        bs.max_stacks = Some(f64::INFINITY); bs.persist = true; bs.allow_dead = true;
                        bt.add_buff(u, bs);
                    }), 0.0, Owner::None, false);
                }
                // 桑葚 药枚实验: the units on the player's front-most board column, each attack `prob` → 1 shield layer (max 1)
                "act1autochess_band17_buff" => {
                    let pr = num(p.get("prob"), 0.0);
                    if !(pr > 0.0) { continue; }
                    let key = key_of(&band_id, "shield");
                    let chosen: Rc<RefCell<Vec<UId>>> = Default::default();
                    let (ch1, ch2, pid2) = (chosen.clone(), chosen.clone(), pid.clone());
                    b.on("battleStart", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
                        let units = allies_of(bt, &pid2);
                        let mirror = bt.players[pi].mirror;
                        let col = |bt: &Battle, u: UId| if mirror { -bt.units[u].tile_c } else { bt.units[u].tile_c } as f64;
                        let mut front = f64::NEG_INFINITY;
                        for &u in &units { front = crate::jsmath::max(front, col(bt, u)); }
                        for &u in &units { if col(bt, u) == front && !ch1.borrow().contains(&u) { ch1.borrow_mut().push(u); } }
                    }), 0.0, Owner::None, false);
                    b.on("attack", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                        let u = match c.attacker { Some(u) => u, None => return };
                        if !ch2.borrow().contains(&u) || !bt.units[u].alive { return; }
                        if !(pr >= 1.0 || bt.rng.next() < pr) { return; }
                        add_shield_layer(bt, u, &key, 1.0);
                    }), 0.0, Owner::None, false);
                }
                // 卡莱莎 食腐之蝶
                "act1autochess_band15_buff" => {
                    let step = num(p.get("atk"), 0.0);
                    let cap = crate::jsmath::max(1.0, num(p.get("max_stack_cnt"), 10.0).floor());
                    if !(step > 0.0) { continue; }
                    let key = key_of(&band_id, "");
                    let pid2 = pid.clone();
                    b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                        let d = match c.unit { Some(u) => u, None => return };
                        if c.reason.as_deref() != Some("killed") || bt.units[d].kind != Kind::Op || bt.units[d].owner_id.as_deref() != Some(pid2.as_str()) { return; }
                        for a in allies_of(bt, &pid2) {
                            if a == d { continue; }
                            let cur = bt.units[a].find_buff(&key).and_then(|x| x.borrow().data.get("n").and_then(|v| v.as_f64()));
                            let n = crate::jsmath::min(cap, cur.unwrap_or(0.0) + 1.0);
                            let mut bs = BuffSpec::new(&key); bs.mods = Some(super::bonds::direct_mods(step * n, 0.0, 0.0)); bs.refresh = Some(Refresh::Replace); bs.visible = true;
                            bs.data.insert("n".into(), json!(n));
                            bt.add_buff(a, bs);
                        }
                    }), 0.0, Owner::None, false);
                }
                // 陈 以己之长 (regulation family: every operator, not only the ranged ones)
                "act1autochess_band19_buff" => {
                    let pid2 = pid.clone();
                    b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                        let s = match c.source { Some(s) => s, None => return };
                        if bt.units[s].kind != Kind::Op || bt.units[s].owner_id.as_deref() != Some(pid2.as_str()) { return; }
                        let t = match c.target { Some(t) if bt.units[t].side == Side::Enemy => t, _ => return };
                        if let Some(d) = c.info.clone() { super::items::weakness_retype(bt, &d, s, t); }
                    }), 5.0, Owner::None, false);
                }
                // 伊奥莱塔 统御号令
                "act2autochess_band3_buff" => {
                    let (a, h) = (num(p.get("atk_per_cnt"), 0.0), num(p.get("max_hp_per_cnt"), 0.0));
                    if !(a > 0.0 || h > 0.0) { continue; }
                    let (key, pid2) = (key_of(&band_id, ""), pid.clone());
                    b.on("battleStart", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
                        let elites: Vec<UId> = player_ops(bt, &pid2, true).into_iter().filter(|&u| is_elite(bt, u)).collect();
                        let n = elites.len() as f64;
                        if n == 0.0 { return; }
                        let mods = super::bonds::direct_mods(a * n, 0.0, h * n);
                        for u in elites { passive(bt, u, &key, mods.clone()); }
                    }), 0.0, Owner::None, false);
                }
                // not in this version's band / effect data
                "act1autochess_band28_buff" | "act1autochess_band18_buff" | "act1autochess_band31_buff" | "act2autochess_band12_buff" => todo!("band battle part {} (not in V3_1 data)", k),
                _ => {}
            }
        }
    }
    install_map_chars(b);
    install_command_marks(b);
}

// ---------------------------------------------------------------------------------------------------------------
// Touch 外勤医疗 (auto_chess_change_map, every player's field)

/// amedicVariants(bandId): [(cond, cnt, chars)]
fn amedic_variants(b: &Battle, band: &str) -> Vec<(String, f64, Vec<String>)> {
    let mut out = vec![];
    for bf in buffs_of(band_rec(b, band).as_ref()) {
        if bf.key.as_deref() != Some("auto_chess_change_map") { continue; }
        let mut chars: Vec<String> = vec![];
        for (k, v) in &bf.p { if k.contains('#') && num(Some(v), 0.0) > 0.0 { let c = k.split('#').next().unwrap().to_string(); if !chars.contains(&c) { chars.push(c); } } }
        let cond = match bf.p.get("common_condition") { Some(Value::String(s)) => s.clone(), Some(Value::Null) | None => String::new(), Some(o) => if crate::jsv::truthy(Some(o)) { o.to_string() } else { String::new() } };
        out.push((cond, num(bf.p.get("cnt"), 0.0), chars));
    }
    out
}
fn amedic_chars_for(elites: f64, variants: &[(String, f64, Vec<String>)]) -> Vec<String> {
    for (cond, cnt, chars) in variants {
        let ok = if cond.ends_with("_ge") { elites >= *cnt } else if cond.ends_with("_le") { elites <= *cnt } else { false };
        if ok { return chars.clone(); }
    }
    vec![]
}
#[allow(dead_code)]
fn is_map_char_buff(bf: &Bf) -> bool {
    bf.key.as_deref() == Some("auto_chess_change_map") && bf.p.keys().any(|k| (k.starts_with("char_") || k.starts_with("trap_")) && k.contains('#'))
}
fn install_map_chars(b: &mut Battle) {
    let variants = amedic_variants(b, AMEDIC_BAND);
    if variants.is_empty() { return; }
    // matchBands already carries the retained team grant; a 规程 command does not cancel it (every seat has one)
    let holders: Vec<usize> = (0..b.players.len()).filter(|&pi| match_bands(b, pi).iter().any(|x| x == AMEDIC_BAND)).collect();
    if holders.is_empty() { return; }
    b.on("battleStart", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
        let mut chars: Vec<(usize, String)> = vec![];
        for &pi in &holders {
            let pid = bt.players[pi].player_id.clone();
            let elites = player_ops(bt, &pid, true).into_iter().filter(|&u| is_elite(bt, u)).count() as f64;
            let own = bt.players[pi].band_id.clone().filter(|id| band_rec(bt, id).and_then(|r| r.get("effectRef").and_then(|x| x.as_str()).map(|s| s == AMEDIC_BAND)).unwrap_or(false));
            let vs = match own { Some(id) => amedic_variants(bt, &id), None => variants.clone() };
            for id in amedic_chars_for(elites, &vs) { chars.push((pi, id)); }
        }
        let n = chars.len() as i64;
        for (i, (pi, id)) in chars.into_iter().enumerate() { spawn_map_char(bt, pi, &id, i as i64 - n); }
    }), 0.0, Owner::None, false);
}
/// tokens.js spawnMapChar(battle, playerId, tokenId, { preBattleAggroSeq }): the character at its stage position on the
/// player's half (`_multi_only` positions only with a partner)
fn spawn_map_char(b: &mut Battle, pi: usize, token_id: &str, aggro: i64) -> Option<UId> {
    let list: Vec<Value> = b.stage.raw.get("mapChars").or(b.stage.raw.get("raw").and_then(|r| r.get("mapChars"))).and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let multi = b.players.len() > 1;
    let pos = |m: &Value| -> Option<(i32, i32)> { let p = m.get("pos")?.as_array()?; Some((p.first()?.as_f64()? as i32, p.get(1)?.as_f64()? as i32)) };
    let multi_only = |m: &Value| m.get("alias").map(|a| match a { Value::String(s) => s.contains("multi_only"), o => o.to_string().contains("multi_only") }).unwrap_or(false);
    let mut cands: Vec<Value> = list.into_iter().filter(|m| m.get("key").and_then(|x| x.as_str()) == Some(token_id) && pos(m).is_some() && (multi || !multi_only(m))
        && { let (r, c) = pos(m).unwrap(); b.grid.in_rect(r, c) }).collect();
    let (a, c2) = (b.map_tile(pi, 9, 2, false).1, b.map_tile(pi, 9, 10, false).1);
    let span = (a.min(c2), a.max(c2));
    let half_ok = |m: &Value| b.players.len() < 2 || { let c = pos(m).unwrap().1; c >= span.0 && c <= span.1 };
    let hk: Vec<(bool, bool)> = cands.iter().map(|m| (half_ok(m), multi_only(m))).collect();
    let mut idx: Vec<usize> = (0..cands.len()).collect();
    idx.sort_by(|&x, &y| { let d = (hk[y].0 as i32) - (hk[x].0 as i32); let d = if d != 0 { d } else { (hk[x].1 as i32) - (hk[y].1 as i32) }; d.cmp(&0) });
    cands = idx.into_iter().map(|i| cands[i].clone()).collect();
    let pid = b.players[pi].player_id.clone();
    for m in cands {
        let (r, c) = pos(&m).unwrap();
        if !b.grid.in_rect(r, c) || b.is_reserved_tile(r, c) { continue; }
        let dir = m.get("dir").and_then(|x| x.as_str()).and_then(crate::game::Dir::parse).unwrap_or(crate::game::Dir::Right);
        // battle.spawnToken(playerId, tokenId, r, c, { dir, preBattleAggroSeq }): no owner unit
        let def = match b.data.get_token(token_id, None) { Some(d) => d, None => continue };
        if let Some(o) = b.occ[(r * crate::sim::COLS + c) as usize] { if b.units[o].alive { continue; } }
        let pi2 = b.player_index(Some(&pid));
        let u = b.make_ally(pi2, def, Kind::Token, r, c, None, dir, Value::Null);
        b.setup_unit(u);
        if !b.deploy(u, crate::sim::deploy::DeployOpts { pre_battle_aggro_seq: Some(aggro), ..Default::default() }) {
            b.units[u].removed = true;
            b.off_owner(&Owner::Unit(u));
            continue;
        }
        return Some(u);
    }
    None
}

/// tokens.js reserveMedicKit / touchKit (TOKEN_IDS reserveMedic / touch): the band map characters' kits
pub fn map_char_kit(b: &mut Battle, u: UId, name: &str) -> super::Kit {
    let d = b.units[u].def.op_rc();
    let talents = map_char_talents(&d);
    match name {
        "reserveMedic" => {
            // genericKit(bb, raw, def) when the def has a skill, its talents followed by mapCharTalents(def)
            if d.skill.is_none() { return super::Kit { talents, ..Default::default() }; }
            let mut k = super::generic::generic_kit(b, u);
            k.talents.extend(talents);
            k
        }
        _ => {
            let sk = match d.skill.clone() { Some(s) => s, None => return super::Kit { talents, ..Default::default() } };
            let (mut spec, install) = touch_gospel(&sk);
            if let Some(g) = sk.range_grid.clone().filter(|g| !g.is_empty()) { spec.trigger_rule = Some("ACTIVE_RANGE".into()); spec.trigger_grid = Some(g); }
            super::Kit { skill: Some(Rc::new(spec)), talents, install: Some(install), ..Default::default() }
        }
    }
}
/// tokens.js touchExitCounts(ctx): a knock-out, or a forced exit with the death animation
fn touch_exit_counts(c: &Ctx) -> bool { c.reason.as_deref() == Some("killed") || (c.reason.as_deref() == Some("retreat") && c.dying) }
/// tokens.js mapCharTalents(def)
fn map_char_talents(d: &crate::sim::defs::OpDef) -> Vec<super::InstallFn> {
    let mut out: Vec<super::InstallFn> = vec![];
    for t in &d.talents {
        let bb = &t.bb;
        let text = t.description.clone();
        let sp = num(bb.get("sp"), 0.0);
        let heal_sp = { let i = text.find("治疗"); i.map(|i| text[i..].contains("技力")).unwrap_or(false) };
        if sp > 0.0 && heal_sp {
            out.push(Rc::new(move |b: &mut Battle, unit: UId| {
                b.on("heal", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) || c.extra.contains_key("regen") { return; }
                    let tg = match c.target { Some(t) => t, None => return };
                    if bt.units[tg].kind == Kind::Device || bt.units[tg].skill.as_ref().map(|s| s.no_skill).unwrap_or(true) { return; }
                    bt.skill_gain_sp(tg, sp, "talent", false, false);
                }), -200.0, Owner::Unit(unit), false);
            }));
        } else if sp > 0.0 && text.contains("被击倒") {
            out.push(Rc::new(move |b: &mut Battle, unit: UId| {
                b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    let d = match c.unit { Some(d) => d, None => return };
                    if !touch_exit_counts(c) || !bt.units[unit].alive || !bt.units[unit].deployed || bt.units[unit].skill.is_none() || d == unit || bt.units[d].kind != Kind::Op || bt.units[d].owner_id != bt.units[unit].owner_id { return; }
                    let k = bt.units[d].tile_r * crate::sim::COLS + bt.units[d].tile_c;
                    if bt.units[unit].range_keys.contains(&k) { bt.skill_gain_sp(unit, sp, "talent", false, false); }
                }), 0.0, Owner::Unit(unit), false);
            }));
        } else if !["时", "每", "若", "当"].iter().any(|w| text.contains(w)) {
            let mut mods: Mods = vec![];
            for (k, m) in [("atk", "atkPct"), ("def", "defPct"), ("max_hp", "hpPct"), ("attack_speed", "aspd")] { let v = num(bb.get(k), 0.0); if v != 0.0 { mods.push((m.into(), v)); } }
            if !mods.is_empty() {
                let key = format!("talent:{}", if t.name.is_empty() { "stat" } else { t.name.as_str() });
                out.push(Rc::new(move |b: &mut Battle, unit: UId| {
                    let mut bs = BuffSpec::new(&key); bs.persist = true; bs.allow_dead = true; bs.mods = Some(mods.clone()); bs.tags = vec!["talent".into()];
                    b.add_buff(unit, bs);
                }));
            }
        }
    }
    out
}
/// tokens.js touchGospel(bb, skill): Touch 恳切福音 — the skill spec and its heal-boost install
fn touch_gospel(sk: &crate::sim::defs::SkillDef) -> (crate::sim::skills::SkillSpec, super::InstallFn) {
    use crate::sim::skills::{SkillSpec, Targeting, SkillCtx};
    let bb = sk.bb.clone();
    let (hp_ratio, boost, extra) = (num(bb.get("hp_ratio"), 0.0), num(bb.get("heal_scale"), 1.0), num(bb.get("attack@addition_heal_scale"), 0.0));
    let mut tg = Targeting::default();
    if num(bb.get("attack@max_target"), 0.0) > 1.0 { tg.max_targets = Some(num(bb.get("attack@max_target"), 1.0).floor()); }
    if let Some(g) = sk.range_grid.clone().filter(|g| !g.is_empty()) { tg.range_grid = Some(g); }
    let atk = num(bb.get("atk"), 0.0);
    let on_hit: crate::sim::skills::SkillFn = Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
        let unit = c.unit;
        let target = match c.target { Some(t) => t, None => return };
        if !(extra > 0.0) || !(c.heal > 0.0) { return; }
        let n = bt.units[unit].ustats.attacks;
        if bt.units[unit].mem.get("touchExtraAt").and_then(|x| x.as_f64()) == Some(n) { return; }
        bt.units[unit].mem.insert("touchExtraAt".into(), json!(n));
        let mut best = target;
        let (tx, ty) = (bt.units[target].x, bt.units[target].y);
        for a in bt.allies_in_radius(tx, ty, 1.0, None, false) {
            if a == target || !(a == unit || !bt.units[a].s().flags.has("isolated")) || bt.units[a].s().flags.has("noHeal") || bt.units[a].profile.as_ref().map(|p| p.no_heal).unwrap_or(false) { continue; }
            if (bt.units[a].tile_r - bt.units[target].tile_r).abs() + (bt.units[a].tile_c - bt.units[target].tile_c).abs() != 1 { continue; }
            if bt.units[a].hp_ratio() < bt.units[best].hp_ratio() - 1e-9 { best = a; }
        }
        bt.heal(unit, best, c.heal * extra, Default::default());
    });
    let spec = SkillSpec { kind: Some(if sk.duration > 0.0 { "duration" } else { "instant" }.into()), heal: Some(true),
        mods: if atk != 0.0 { Some(vec![("atkPct".into(), atk)]) } else { None }, targeting: Some(tg), on_hit: Some(on_hit), ..Default::default() };
    let install: super::InstallFn = Rc::new(move |b: &mut Battle, unit: UId| {
        b.on("heal", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.source != Some(unit) || c.extra.contains_key("regen") || !bt.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) { return; }
            let t = match c.target { Some(t) => t, None => return };
            if boost != 1.0 && hp_ratio > 0.0 && bt.units[t].hp_ratio() < hp_ratio - 1e-9 { c.amount *= boost; }
        }), 0.0, Owner::Unit(unit), false);
    });
    (spec, install)
}

// =====================================================================================================================
// bands/commands.js (规程 指令 marks: PlayerBattleInput.commandMarks)

const CHEST_ENEMY: &str = "enemy_9038_achest";

fn install_command_marks(b: &mut Battle) {
    for pi in 0..b.players.len() {
        let marks = b.players[pi].input.get("commandMarks").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        for mark in marks {
            if mark.get("enemyId").and_then(|x| x.as_str()) == Some(CHEST_ENEMY) { install_chest(b, pi, &mark); }
            let tag = mark.get("tag").and_then(|x| x.as_str()).map(|s| s.to_string());
            for bf in buffs_of(tag.and_then(|t| effect_rec(b, &t)).as_ref()) {
                let p = bf.p;
                match bf.bb_key.as_deref() {
                    // 意志鼓舞: knocked down at the start (start_dead) and revived, plus max_respawn_cnt revives
                    Some("act3autochess_band12_buff") => {
                        let unit = match mark_unit(b, pi, &mark) { Some(u) => u, None => continue };
                        let start_dead = crate::jsv::truthy(p.get("start_dead"));
                        let left = Rc::new(Cell::new(js_add(p.get("max_respawn_cnt"), if start_dead { 1.0 } else { 0.0 })));
                        b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                            if c.unit == Some(unit) && left.get() > 0.0 && super::items::revive_now(bt, c, "command") { left.set(left.get() - 1.0); }
                        }), 12.0, Owner::None, false);
                        if start_dead {
                            b.on("battleStart", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| { if bt.units[unit].alive && bt.units[unit].deployed { bt.kill(unit, None); } }), 0.0, Owner::None, false);
                        }
                    }
                    // 药枚实验 on one operator
                    Some("act1autochess_band17_buff") => {
                        let unit = match mark_unit(b, pi, &mark) { Some(u) => u, None => continue };
                        let prob = num(p.get("prob"), f64::NAN);
                        let key = format!("command:shield:{}", js_str(mark.get("id")));
                        b.on("attack", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                            if c.attacker == Some(unit) && bt.units[unit].alive && bt.units[unit].deployed && bt.rng.next() < prob { add_shield_layer(bt, unit, &key, 1.0); }
                        }), 0.0, Owner::None, false);
                    }
                    // 溃心领域: the first enemy on the tile is feared
                    Some("act3autochess_band19_buff") => {
                        let (r, c) = b.map_tile(pi, num(mark.get("row"), f64::NAN) as i32, num(mark.get("col"), f64::NAN) as i32, false);
                        let fear = num(p.get("fear"), f64::NAN);
                        // every enemy whose root tile (round-half-even position) enters the marked tile is feared once per
                        // mark (the `triggered` key on each enemy's own buff), not the tile consumed once
                        let seen: Rc<RefCell<Vec<u32>>> = Default::default();
                        b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
                            let mut i = 0usize;
                            while i < bt.enemies.len() {
                                let e = bt.enemies[i]; i += 1;
                                if !bt.units[e].alive || bt.units[e].hidden || seen.borrow().contains(&bt.units[e].id) { continue; }
                                if crate::detmath::round_half_even(bt.units[e].y) as i32 != r || crate::detmath::round_half_even(bt.units[e].x) as i32 != c { continue; }
                                seen.borrow_mut().push(bt.units[e].id);
                                bt.apply_status(e, "fear", crate::sim::status::StatusOpts { duration: Some(fear), ..Default::default() });
                            }
                        }), 0.0, Owner::None, false);
                    }
                    // 消解空间: the first damage knocks the operator down; the bench reserve takes its tile
                    Some("act3autochess_band22_buff") => {
                        let unit = match mark_unit(b, pi, &mark) { Some(u) => u, None => continue };
                        let muid = mark.get("uid").and_then(|x| x.as_i64());
                        let reserve = b.players[pi].units.iter().copied().find(|&u| muid.is_some() && b.units[u].mem.get("commandReserveFor").and_then(|x| x.as_i64()) == muid);
                        let used = Rc::new(Cell::new(false));
                        b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                            if used.get() || c.target != Some(unit) || !(c.amount > 0.0) { return; }
                            used.set(true);
                            if bt.units[unit].alive { bt.kill(unit, None); }
                            let reserve = match reserve { Some(r) => r, None => return };
                            if bt.units[unit].alive { bt.retreat(unit, "retreat", true, false); }
                            bt.units[unit].removed = true;
                            bt.units[unit].respawn_at = f64::INFINITY;
                            bt.units[reserve].defer_deploy = false;
                            bt.redeploy(reserve, true, None, false);
                        }), -100.0, Owner::None, false);
                    }
                    _ => {}
                }
            }
        }
    }
}
/// JS `a + b` for a blackboard number (a missing value → NaN)
fn js_add(v: Option<&Value>, n: f64) -> f64 { match v { Some(Value::Number(x)) => x.as_f64().unwrap_or(f64::NAN) + n, _ => f64::NAN } }
/// template-literal String(v)
fn js_str(v: Option<&Value>) -> String { match v { None => "undefined".into(), Some(Value::Null) => "null".into(), Some(Value::String(s)) => s.clone(), Some(o) => o.to_string() } }
/// ps.units.find(u => u.uid === mark.uid && isOp(u))
fn mark_unit(b: &Battle, pi: usize, mark: &Value) -> Option<UId> {
    let uid = mark.get("uid").and_then(|x| x.as_i64())?;
    b.players[pi].units.iter().copied().find(|&u| b.units[u].uid == Some(uid) && b.units[u].kind == Kind::Op)
}
/// installChest(battle, ps, mark): 模拟宝藏 — an untargetable ally device; an enemy touching its tile removes it; standing
/// at the end it pays mark.coin
fn install_chest(b: &mut Battle, pi: usize, mark: &Value) {
    let (r, c) = b.map_tile(pi, num(mark.get("row"), f64::NAN) as i32, num(mark.get("col"), f64::NAN) as i32, false);
    #[derive(Default)] struct St { touched: bool, spawned: bool, chest: Option<UId> }
    let st: Rc<RefCell<St>> = Default::default();
    let (s1, s2, s3) = (st.clone(), st.clone(), st.clone());
    b.on("battleStart", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
        let rec = bt.data.get_enemy(CHEST_ENEMY);
        let hp = rec.as_ref().map(|d| num(d.raw.get("stats").and_then(|s| s.get("maxHp")), 0.0)).filter(|h| *h > 0.0).unwrap_or(100.0);
        let name = rec.as_ref().map(|d| d.name.clone()).unwrap_or_else(|| CHEST_ENEMY.into());
        let chest = bt.spawn_device_ex(CHEST_ENEMY, r, c, hp, false, &name, 0.0);
        s1.borrow_mut().chest = chest;
        let chest = match chest { Some(x) => x, None => return };
        s1.borrow_mut().spawned = true;
        let mut bs = BuffSpec::new("command:chest"); bs.flags = Some(Flags::of(&["untargetable", "invulnerable", "noMove"])); bs.persist = true;
        bt.add_buff(chest, bs);
    }), 0.0, Owner::None, false);
    b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
        { let s = s2.borrow(); if s.touched || !s.spawned { return; } }
        let t = bt.time;
        if !bt.enemies.iter().any(|&e| { let x = &bt.units[e]; !x.hidden && (x.alive || x.death_at == t) && bt.body_in_range_tile(e, r, c) }) { return; }
        s2.borrow_mut().touched = true;
        let ch = s2.borrow().chest;
        if let Some(ch) = ch { if bt.units[ch].alive { bt.retreat(ch, "retreat", true, false); } }
    }), 0.0, Owner::None, false);
    let (pid, id, coin) = (b.players[pi].player_id.clone(), mark.get("id").cloned().unwrap_or(Value::Null), num(mark.get("coin"), f64::NAN));
    b.on("battleEnd", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let (standing, spawned) = { let s = s3.borrow(); (s.spawned && !s.touched && s.chest.map(|x| bt.units[x].alive).unwrap_or(false), s.spawned) };
        let pp = match c.result.as_mut().and_then(|r| r.get_mut("perPlayer")).and_then(|x| x.get_mut(&pid)).and_then(|x| x.as_object_mut()) { Some(p) => p, None => return };
        let list = pp.entry("commandChests").or_insert_with(|| json!([]));
        if let Some(a) = list.as_array_mut() { a.push(json!({ "id": id, "alive": standing || !spawned })); }
        if !standing { return; }
        let n = coin.trunc();
        if n > 0.0 { bt.add_coins(Some(&pid), n); }
    }), 0.0, Owner::None, false);
}

// =====================================================================================================================
// choices.js install (机变 cards: playerEffects `choice:<effectId>`)

const GATE_KEYS: [&str; 4] = ["global_special_choice_all_activated", "global_special_choice_prep_finish_bench_at_least", "global_special_choice_prep_finish_bench_at_most", "global_special_choice_prep_finish_same_row_at_least"];
const PREP_KEYS: [&str; 7] = ["global_special_choice_gain_equip", "global_special_choice_bond_addlayer", "global_special_choice_gain_coin", "global_special_choice_refresh_free",
    "single_special_choice_gloden_equip_chess", "single_special_choice_gloden_char_chess", "single_special_choice_gain_bond_chess"];
const RUNE_HEAL: &str = "act1autochess_debuff_3";
const RUNE_FLAWLESS: &str = "act1autochess_debuff_9";

fn int_of(v: Option<&Value>, d: f64) -> f64 { let n = num(v, f64::NAN); if n.is_finite() { n.trunc() } else { d } }
#[derive(Clone, Copy, PartialEq)]
enum Gate { Always, AtLeast(f64), AtMost(f64), SameRow(f64) }
fn gate_of(eff: Option<&Value>) -> Gate {
    for bf in buffs_of(eff) {
        match bf.key.as_deref() {
            Some("global_special_choice_prep_finish_bench_at_least") => return Gate::AtLeast(crate::jsmath::max(0.0, int_of(bf.p.get("count"), 0.0))),
            Some("global_special_choice_prep_finish_bench_at_most") => return Gate::AtMost(crate::jsmath::max(0.0, int_of(bf.p.get("count"), 0.0))),
            Some("global_special_choice_prep_finish_same_row_at_least") => return Gate::SameRow(crate::jsmath::max(1.0, int_of(bf.p.get("count"), 3.0))),
            _ => {}
        }
    }
    Gate::Always
}
fn bench_gate(g: Gate, n: f64) -> bool { match g { Gate::AtLeast(c) => n >= c, Gate::AtMost(c) => n <= c, _ => true } }
fn madd(m: &mut Mods, k: &str, v: f64) { if let Some(x) = m.iter_mut().find(|x| x.0 == k) { x.1 += v; } else { m.push((k.into(), v)); } }
fn mmul(m: &mut Mods, k: &str, v: f64) { if let Some(x) = m.iter_mut().find(|x| x.0 == k) { x.1 *= v; } else { m.push((k.into(), v)); } }
/// opModsOf(p): directMods({ atk, def, hp }, mods)
fn op_mods_of(p: &Map<String, Value>) -> Mods {
    let mut mods: Mods = vec![];
    let (mut a, mut d, mut h) = (0.0, 0.0, 0.0);
    for (k, raw) in p {
        let v = num(Some(raw), f64::NAN);
        if !v.is_finite() { continue; }
        let add = |m: &mut Mods, k: &str, v: f64| if v.is_finite() && v != 0.0 { madd(m, k, v) };
        match k.as_str() {
            "magic_resist_penetrate_fixed" => add(&mut mods, "resIgnoreFlat", v),
            "magic_resist_penetrate" => add(&mut mods, "resIgnorePct", v),
            "def_penetrate" => add(&mut mods, "defIgnorePct", v),
            "def_penetrate_fixed" => add(&mut mods, "defIgnoreFlat", v),
            "atk" => a += v, "def" => d += v, "max_hp" => h += v,
            "attack_speed" => add(&mut mods, "aspd", if v.abs() < 1.0 { v * 100.0 } else { v }),
            "damage_scale" => if v != 0.0 { mmul(&mut mods, "dmgDealtMul", 1.0 + v) },
            _ => {}
        }
    }
    let mut out = super::bonds::direct_mods(a, d, h);
    for (k, v) in mods { if let Some(x) = out.iter_mut().find(|x| x.0 == k) { x.1 = v; } else { out.push((k, v)); } }
    out
}
/// enemyModsOf(p, isMul)
fn enemy_mods_of(p: &Map<String, Value>, is_mul: bool) -> Mods {
    let mut mods: Mods = vec![];
    for (k, raw) in p {
        let v = num(Some(raw), f64::NAN);
        if !v.is_finite() { continue; }
        if is_mul {
            if k == "attack_speed" { if v != 1.0 { madd(&mut mods, "aspd", (v - 1.0) * 100.0); } continue; }
            let m = match k.as_str() { "atk" => "atkMul", "def" => "defMul", "max_hp" => "hpMul", "magic_resistance" => "resMul", "move_speed" => "moveMul", _ => continue };
            if v > 0.0 && v != 1.0 { mmul(&mut mods, m, v); }
        } else {
            let m = match k.as_str() { "atk" => "atkFlat", "def" => "defFlat", "max_hp" => "hpFlat", "magic_resistance" => "resFlat", "move_speed" => "moveFlat", "attack_speed" => "aspd", _ => continue };
            if v != 0.0 { madd(&mut mods, m, v); }
        }
    }
    mods
}
/// battlePlanOf(ref)
struct Plan { key: String, gate: Gate, heal: f64, flawless: Option<Mods>, op_mods: Option<Mods>, enemy: Vec<(Option<String>, Mods)> }
fn battle_plan_of(b: &Battle, r: &Value) -> Option<Plan> {
    let effect_id = match r.get("data").and_then(|d| d.get("effectId")).and_then(|x| x.as_str()) {
        Some(s) => s.to_string(),
        None => r.get("key").and_then(|x| x.as_str()).filter(|k| k.starts_with("choice:")).map(|k| k[7..].to_string())?,
    };
    let eff = effect_rec(b, &effect_id)?;
    eff.get("buffs").and_then(|x| x.as_array())?;
    let prefix = format!("choice:{}#", effect_id);
    let key = match r.get("id").and_then(|x| x.as_str()) { Some(id) if id.starts_with(&prefix) => id.to_string(), _ => format!("{}{}", prefix, match r.get("id") { None | Some(Value::Null) => String::new(), Some(v) => js_str(Some(v)) }) };
    let mut plan = Plan { key, gate: gate_of(Some(&eff)), heal: 0.0, flawless: None, op_mods: None, enemy: vec![] };
    let merge_op = |plan: &mut Plan, mods: Mods| {
        if mods.is_empty() { return; }
        let o = plan.op_mods.get_or_insert_with(Vec::new);
        for (k, v) in mods { if k.ends_with("Mul") { mmul(o, &k, v); } else { madd(o, &k, v); } }
    };
    for bf in buffs_of(Some(&eff)) {
        let k = match bf.key.as_deref() { Some(k) if !k.is_empty() => k.to_string(), _ => continue };
        if PREP_KEYS.contains(&k.as_str()) || GATE_KEYS.contains(&k.as_str()) || k == "auto_chess_change_map" { continue; }
        if k == "env_gbuff_new" || k == "env_gbuff_new_with_verify" {
            if bf.bb_key.as_deref() == Some(RUNE_HEAL) { plan.heal += crate::jsmath::max(0.0, num(bf.p.get("value"), 0.0)); }
            else if bf.bb_key.as_deref() == Some(RUNE_FLAWLESS) {
                let mut q = Map::new();
                q.insert("atk".into(), bf.p.get("atk").cloned().unwrap_or(Value::Null)); q.insert("def".into(), bf.p.get("def").cloned().unwrap_or(Value::Null));
                plan.flawless = Some(op_mods_of(&q));
            } else { merge_op(&mut plan, op_mods_of(&bf.p)); }
        } else if k == "char_respawntime_mul" {
            let s = num(bf.p.get("scale"), f64::NAN);
            if s.is_finite() && s >= 0.0 { merge_op(&mut plan, vec![("redeployMul".into(), s)]); }
        } else if k == "enemy_attribute_mul" || k == "enemy_attribute_add" {
            let mods = enemy_mods_of(&bf.p, k == "enemy_attribute_mul");
            let rank = bf.p.get("enemy_level_type").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(|s| s.to_uppercase());
            if !mods.is_empty() { plan.enemy.push((rank, mods)); }
        }
    }
    if plan.heal > 0.0 || plan.flawless.is_some() || plan.op_mods.is_some() || !plan.enemy.is_empty() { Some(plan) } else { None }
}
/// prepGateOn(battle, ps, ref, gate)
fn prep_gate_on(b: &Battle, pi: usize, r: &Value, gate: Gate) -> bool {
    if !matches!(gate, Gate::AtLeast(_) | Gate::AtMost(_)) { return true; }
    if let Some(Value::Bool(ok)) = r.get("params").and_then(|p| p.get("prepOk")) { return *ok; }
    match b.players[pi].input.get("contentInfo").and_then(|c| c.get("handUnits")).and_then(|x| x.as_f64()).filter(|x| x.is_finite()) { Some(n) => bench_gate(gate, n), None => false }
}
fn is_own_op(b: &Battle, u: UId, pid: &str) -> bool { let x = &b.units[u]; x.kind == Kind::Op && x.side == Side::Ally && x.owner_id.as_deref() == Some(pid) }

#[derive(Default)]
struct ChoiceSt { heal: HashMap<String, f64>, flawless: HashMap<String, Vec<(String, Mods)>>, enemy: HashMap<String, Vec<(String, Option<String>, Mods)>>, op_cards: Vec<(String, String, Mods)> }
impl ChoiceSt {
    fn enable(&mut self, pid: &str, plan: &Plan) {
        if plan.heal > 0.0 { *self.heal.entry(pid.into()).or_insert(0.0) += plan.heal; }
        if let Some(f) = plan.flawless.as_ref().filter(|f| !f.is_empty()) { self.flawless.entry(pid.into()).or_default().push((plan.key.clone(), f.clone())); }
        if !plan.enemy.is_empty() { let l = self.enemy.entry(pid.into()).or_default(); for (r, m) in &plan.enemy { l.push((plan.key.clone(), r.clone(), m.clone())); } }
        if let Some(m) = &plan.op_mods { self.op_cards.push((pid.into(), plan.key.clone(), m.clone())); }
    }
}
/// 无瑕: the flawless buffs follow full HP
fn sync_flawless(b: &mut Battle, st: &RefCell<ChoiceSt>, u: UId) {
    if b.units[u].kind != Kind::Op || b.units[u].side != Side::Ally { return; }
    let list = match b.units[u].owner_id.as_ref().and_then(|p| st.borrow().flawless.get(p).cloned()) { Some(l) => l, None => return };
    // `u.hp >= u.s.maxHp - 1e-6`: hp is read before the lazy recalc (which may rescale it)
    let full = b.units[u].alive && b.units[u].deployed && { let hp = b.units[u].hp; let mh = b.units[u].s().max_hp; hp >= mh - 1e-6 };
    for (key, mods) in list {
        let has = b.units[u].find_buff(&key).is_some();
        if full && !has { let mut bs = BuffSpec::new(&key); bs.mods = Some(mods.clone()); b.add_buff(u, bs); }
        else if !full && has { b.remove_buff_key(u, &key); }
    }
}

pub fn choices_install(b: &mut Battle) {
    let mut cards: Vec<(String, Plan)> = vec![];
    for pi in 0..b.players.len() {
        for r in b.players[pi].player_effects.as_array().cloned().unwrap_or_default() {
            if !r.get("key").and_then(|x| x.as_str()).map(|k| k.starts_with("choice:")).unwrap_or(false) { continue; }
            let plan = match battle_plan_of(b, &r) { Some(p) => p, None => continue };
            if !prep_gate_on(b, pi, &r, plan.gate) { continue; }
            cards.push((b.players[pi].player_id.clone(), plan));
        }
    }
    if cards.is_empty() { return; }
    let st: Rc<RefCell<ChoiceSt>> = Default::default();
    let wants_heal = cards.iter().any(|c| c.1.heal > 0.0);
    let wants_flawless = cards.iter().any(|c| c.1.flawless.is_some());
    let wants_enemy = cards.iter().any(|c| !c.1.enemy.is_empty());
    let mut late: Vec<(String, Plan)> = vec![];
    for (pid, plan) in cards { if matches!(plan.gate, Gate::SameRow(_)) { late.push((pid, plan)); } else { st.borrow_mut().enable(&pid, &plan); } }
    let s1 = st.clone();
    b.on("battleStart", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
        for (pid, plan) in &late {
            let mut rows: Vec<(i32, f64)> = vec![];
            for &u in &bt.ally_units { if is_own_op(bt, u, pid) && bt.units[u].alive && bt.units[u].deployed { let r = bt.units[u].tile_r; match rows.iter_mut().find(|x| x.0 == r) { Some(x) => x.1 += 1.0, None => rows.push((r, 1.0)) } } }
            let best = rows.iter().fold(0.0, |a, x| crate::jsmath::max(a, x.1));
            if let Gate::SameRow(n) = plan.gate { if best >= n { s1.borrow_mut().enable(pid, plan); } }
        }
        let ops = s1.borrow().op_cards.clone();
        for (pid, key, mods) in ops { for i in 0..bt.ally_units.len() { let u = bt.ally_units[i]; if is_own_op(bt, u, &pid) { passive(bt, u, &key, mods.clone()); } } }
        if !s1.borrow().flawless.is_empty() { for i in 0..bt.ally_units.len() { let u = bt.ally_units[i]; sync_flawless(bt, &s1, u); } }
    }), -10.0, Owner::None, false);
    if wants_heal || wants_flawless {
        let s2 = st.clone();
        b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let t = match c.target { Some(t) => t, None => return };
            if bt.units[t].side != Side::Ally || (bt.units[t].kind != Kind::Op && bt.units[t].kind != Kind::Token) { return; }
            let amt = bt.units[t].owner_id.as_ref().and_then(|p| s2.borrow().heal.get(p).copied()).unwrap_or(f64::NAN);
            let elem = c.extra.get("type").and_then(|x| x.as_str()) == Some("element");
            let hp_loss = c.info.as_ref().map(|d| d.borrow().tags.iter().any(|x| x == "hpLoss")).unwrap_or(false);
            if amt > 0.0 && c.amount > 0.0 && !elem && !hp_loss && bt.units[t].alive && bt.units[t].deployed && bt.units[t].hp > 0.0 && !bt.units[t].s().flags.has("noHeal") {
                bt.heal_opt(None, t, amt, crate::sim::attack::HealOpts { self_: true, ..Default::default() });
            }
            if !s2.borrow().flawless.is_empty() && bt.units[t].kind == Kind::Op { sync_flawless(bt, &s2, t); }
        }), 0.0, Owner::None, false);
    }
    if wants_flawless {
        let s3 = st.clone();
        b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
            if s3.borrow().flawless.is_empty() { return; }
            for i in 0..bt.ally_units.len() {
                let u = bt.ally_units[i];
                if bt.units[u].kind == Kind::Op && bt.units[u].owner_id.as_ref().map(|p| s3.borrow().flawless.contains_key(p)).unwrap_or(false) { sync_flawless(bt, &s3, u); }
            }
        }), 0.0, Owner::None, false);
    }
    if wants_enemy {
        let s4 = st.clone();
        b.on("enemySpawn", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let e = match c.enemy { Some(e) if bt.units[e].alive => e, _ => return };
            if s4.borrow().enemy.is_empty() { return; }
            let pid = bt.units[e].owner_id.clone().or_else(|| if bt.players.len() == 1 { Some(bt.players[0].player_id.clone()) } else { None });
            let list = match pid.and_then(|p| s4.borrow().enemy.get(&p).cloned()) { Some(l) => l, None => return };
            let rank = match &bt.units[e].def { Def::Enemy(d) => if d.rank.is_empty() { d.raw.get("rank").and_then(|x| x.as_str()).unwrap_or("NORMAL").to_string() } else { d.rank.clone() }, _ => "NORMAL".into() }.to_uppercase();
            for (key, r, mods) in list {
                if r.as_ref().map(|r| *r == rank).unwrap_or(true) { let mut bs = BuffSpec::new(&key); bs.mods = Some(mods.clone()); bs.persist = true; bt.add_buff(e, bs); }
            }
        }), 0.0, Owner::None, false);
    }
}
