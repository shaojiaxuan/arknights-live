//! server/sim/content/items/battle.js — equipped items: one grant per (unit, item) through a Scope (hooks owned by the
//! carrier, persistent stat buffs keyed `item:<id><tag>:<part>`). Ported: the stat buffs (STAT_BUFFS / statMods) and the
//! behaviours of every equipment record of the V3_1 data, the hammers and 终极维式重锤's steam buff. Todo: the BY_EFFECT
//! behaviours no V3_1 record dispatches to (eff_acarm052 / 057 / 059 / 060 / 065 / 058 / 076–079 / 102 / 103 / 120 / 122),
//! 海沟实验体's halfidle_block_fixed_damage, and lent grants (萨尔贡 × 娜仁图亚's lendItemEffects).
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::{Map, Value};
use std::rc::Rc;

fn num(v: Option<&Value>, d: f64) -> f64 { super::kits::num(v, d) }
pub fn item_record(b: &Battle, id: &str) -> Option<Value> { item_rec(b, id).cloned() }
fn item_rec<'a>(b: &'a Battle, id: &str) -> Option<&'a Value> { b.data.raw.get("game").and_then(|g| g.get("items")).and_then(|x| x.get(id)) }
/// support itemKeyOf(id): the record's effectRef or id without the _a / _b suffix
pub fn item_key_of(b: &Battle, id: &str) -> String {
    let base = item_rec(b, id).and_then(|r| r.get("effectRef").and_then(|x| x.as_str()).map(|s| s.to_string())).unwrap_or_else(|| id.to_string());
    if base.ends_with("_a") || base.ends_with("_b") { base[..base.len() - 2].to_string() } else { base }
}
/// support itemEffectKey(id) on version data: the normal record's effectId
fn item_effect_key(b: &Battle, id: &str) -> Option<String> {
    let mut rec = item_rec(b, id)?;
    if let Some(r) = rec.get("effectRef").and_then(|x| x.as_str()) { rec = item_rec(b, r)?; }
    else if id.starts_with("item_x_") { return None; }
    if let (Some(base), Some(me)) = (rec.get("baseId").and_then(|x| x.as_str()), rec.get("id").and_then(|x| x.as_str())) { if base != me { rec = item_rec(b, base)?; } }
    rec.get("effectId").and_then(|x| x.as_str()).map(|s| s.to_string())
}
/// support buffsOf(rec): [(bbKey, { ...bb, ...bbStr })]
pub fn buffs_of(rec: &Value) -> Vec<(Option<String>, Map<String, Value>)> {
    let mut out = vec![];
    for bf in rec.get("buffs").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
        if !bf.is_object() { continue; }
        let key = bf.get("bbStr").and_then(|s| s.get("key")).and_then(|x| x.as_str()).map(|s| s.to_string());
        let mut p = bf.get("bb").and_then(|x| x.as_object()).cloned().unwrap_or_default();
        if let Some(s) = bf.get("bbStr").and_then(|x| x.as_object()) { for (k, v) in s { p.insert(k.clone(), v.clone()); } }
        out.push((key, p));
    }
    out
}
fn bp(rec: &Value, key: &str) -> Option<Map<String, Value>> { buffs_of(rec).into_iter().find(|(k, _)| k.as_deref() == Some(key)).map(|x| x.1) }

const STAT_BUFFS: [&str; 5] = ["attr_common_global_buff", "act1autochess_equip_acarm056_global_buff", "act1autochess_equip_acarm050_global_buff", "magic_penetrate_global_buff", "act1autochess_equip_acarm054_global_buff"];
const STEAM_BUFF: &str = "act1autochess_equip_acarm079_global_buff";
const BY_BUFF: [&str; 28] = ["periodic_damage", "silence_attachment", "halfidle_block_fixed_damage", "act2autochess_equip_acarm121_ability", "act3autochess_equip_acarm126_global_buff",
    "act3autochess_equip_acarm127_global_buff", "act3autochess_equip_acarm136_ability", "act3autochess_equip_acarm132_global_buff", "act3autochess_equip_acarm138_global_buff",
    "act3autochess_equip_acarm131_global_buff", "act3autochess_equip_acarm133_global_buff", "act3autochess_equip_acarm134_ability", "act3autochess_equip_acarm137_global_buff",
    "act3autochess_equip_acarm141_global_buff", "act3autochess_equip_acarm158_global_buff", "act3autochess_equip_acarm144_global_buff", "act3autochess_equip_acarm143_ability",
    "act3autochess_equip_acarm147_global_buff", "act3autochess_equip_acarm149_global_buff", "act3autochess_equip_acarm150_global_buff", "act3autochess_equip_acarm152_global_buff",
    "act3autochess_equip_acarm153_global_buff", "act3autochess_equip_acarm156_global_buff", "act1autochess_equip_acarm059_global_buff", "act3autochess_equip_acarm145_ability",
    "act3autochess_equip_acarm148_global_buff", "", ""];
const BY_EFFECT: [&str; 27] = ["eff_acarm063", "eff_acarm040", "eff_acarm051", "eff_acarm049", "eff_acarm064", "eff_acarm052", "eff_acarm055", "eff_acarm060", "eff_acarm065",
    "eff_acarm119", "eff_acarm057", "eff_acarm059", "eff_acarm061", "eff_acarm068", "eff_acarm058", "eff_acarm062", "eff_acarm067", "eff_acarm118", "eff_acarm117",
    "eff_acarm076", "eff_acarm077", "eff_acarm078", "eff_acarm079", "eff_acarm102", "eff_acarm103", "eff_acarm120", "eff_acarm122"];

/// the hammer item keys (蒸汽之心 / 终极维式重锤's hammer_N)
fn hammer_keys(b: &Battle) -> Vec<String> {
    let items = match b.data.raw.get("game").and_then(|g| g.get("items")).and_then(|x| x.as_object()) { Some(i) => i, None => return vec![] };
    let steam = items.iter().filter(|(id, _)| !id.ends_with("_b")).map(|x| x.1).find(|r| r.get("itemType").and_then(|x| x.as_str()) == Some("EQUIP") && item_effect_key(b, r.get("id").and_then(|x| x.as_str()).unwrap_or("")).as_deref() == Some("eff_acarm079"))
        .or_else(|| items.iter().filter(|(id, _)| !id.ends_with("_b")).map(|x| x.1).find(|r| r.get("itemType").and_then(|x| x.as_str()) == Some("EQUIP") && buffs_of(r).iter().any(|(k, _)| k.as_deref() == Some(STEAM_BUFF))));
    let sp = match steam.and_then(|r| bp(r, STEAM_BUFF)) { Some(p) => p, None => return vec![] };
    sp.iter().filter(|(k, _)| k.starts_with("hammer_")).filter_map(|(_, v)| v.as_str().map(|s| item_key_of(b, s))).collect()
}
/// the data's hammer keys, computed once per data object (HAMMERS); the cache holds the data Rc, so the key cannot be
/// a freed-and-reused address
fn hammer_keys_cached(b: &Battle) -> Rc<Vec<String>> {
    thread_local! { static KEYS: std::cell::RefCell<Option<(Rc<crate::sim::defs::SimData>, Rc<Vec<String>>)>> = std::cell::RefCell::new(None); }
    if let Some(k) = KEYS.with(|k| k.borrow().as_ref().filter(|x| Rc::ptr_eq(&x.0, &b.data)).map(|x| x.1.clone())) { return k; }
    let ks = Rc::new(hammer_keys(b));
    KEYS.with(|k| *k.borrow_mut() = Some((b.data.clone(), ks.clone())));
    ks
}
fn has_battle_effect(b: &Battle, rec: &Value, id: &str) -> bool {
    if rec.get("itemType").and_then(|x| x.as_str()) != Some("EQUIP") { return false; }
    if item_effect_key(b, id).map(|e| BY_EFFECT.contains(&e.as_str())).unwrap_or(false) { return true; }
    if hammer_keys_cached(b).contains(&item_key_of(b, id)) { return true; }
    buffs_of(rec).iter().any(|(k, _)| k.as_deref().map(|k| k == STEAM_BUFF || STAT_BUFFS.contains(&k) || (!k.is_empty() && BY_BUFF.contains(&k))).unwrap_or(false))
}
/// statMods(p)
fn stat_mods(p: &Map<String, Value>) -> Option<Mods> {
    let n = |k: &str| num(p.get(k), 0.0);
    let hp = if n("max_hp") != 0.0 { crate::jsmath::max(-0.99, n("max_hp")) } else { 0.0 };
    let mut m = super::bonds::direct_mods(n("atk"), n("def"), hp);
    if n("attack_speed") != 0.0 { m.push(("aspd".into(), n("attack_speed"))); }
    if n("magic_resistance") != 0.0 { m.push(("resFlat".into(), n("magic_resistance"))); }
    if n("respawn_time") != 0.0 { m.push(("redeployMul".into(), crate::jsmath::max(0.0, 1.0 + n("respawn_time")))); }
    if n("sp_recovery_per_sec") != 0.0 { m.push(("spRecoveryFlat".into(), n("sp_recovery_per_sec"))); }
    if n("magic_resist_penetrate") != 0.0 { m.push(("resIgnorePct".into(), n("magic_resist_penetrate"))); }
    if n("taunt_level") != 0.0 { m.push(("taunt".into(), n("taunt_level"))); }
    if m.is_empty() { None } else { Some(m) }
}
/// Scope.stat(part, mods): a match-long persistent buff on the carrier
fn scope_stat(b: &mut Battle, u: UId, tag: &str, part: &str, mods: Option<Mods>, extra: impl FnOnce(&mut BuffSpec)) {
    let mut bs = BuffSpec::new(&format!("{}:{}", tag, part)); bs.mods = mods; bs.persist = true; bs.allow_dead = true; bs.refresh = Some(Refresh::Replace); extra(&mut bs);
    b.add_buff(u, bs);
}
fn on_field(b: &Battle, u: UId) -> bool { b.units[u].alive && b.units[u].deployed }
fn is_proc(d: &crate::sim::attack::DamageInfo) -> bool { d.tags.iter().any(|t| t == "item") }
use crate::sim::status::StatusOpts;
type DmgRef = Rc<std::cell::RefCell<crate::sim::attack::DamageInfo>>;
/// chance(battle, p)
fn chance(b: &mut Battle, p: f64) -> bool { p > 0.0 && (p >= 1.0 || b.rng.next() < p) }
/// 浓缩嗅盐 CC (stun/freeze/sleep/levitate/palsy) and the riot statuses (stun/freeze/fear)
const CC: [&str; 5] = ["stun", "freeze", "sleep", "levitate", "palsy"];
const RIOT: [&str; 3] = ["stun", "freeze", "fear"];
const SHIELD_KEY: &str = "item:shield_drone";
/// onAttackEnemies(S, u, fn): per enemy target of an attack by `u`
fn on_attack_enemies(b: &mut Battle, u: UId, f: Rc<dyn Fn(&mut Battle, UId, &mut Ctx)>) {
    b.on("attack", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        if c.attacker != Some(u) { return; }
        let ts = c.targets.clone();
        for t in ts { if bt.units[t].side == Side::Enemy && bt.units[t].alive { f(bt, t, c); } }
    }), 0.0, Owner::Unit(u), false);
}
/// onDamageEnemies(S, u, fn): the carrier's actual damage to enemies (no gauge, no HP loss)
fn on_damage_enemies(b: &mut Battle, u: UId, f: Rc<dyn Fn(&mut Battle, UId, &mut Ctx)>) {
    b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        if c.source != Some(u) || c.extra.get("type").and_then(|x| x.as_str()) == Some("element") || c.info.as_ref().map(|d| d.borrow().tags.iter().any(|t| t == "hpLoss")).unwrap_or(false) || !(c.amount > 0.0) { return; }
        let t = match c.target { Some(t) => t, None => return };
        if bt.units[t].side != Side::Enemy || !bt.has_hp(t) { return; }
        f(bt, t, c);
    }), 0.0, Owner::Unit(u), false);
}
/// inAttackRange(u, target): the target's body on the carrier's range tiles
fn in_attack_range(b: &Battle, u: UId, t: UId) -> bool { let keys = &b.units[u].range_keys; super::kits::body_in_range(b, t, keys) }
/// hardControl(t): 晕眩 (the stun status itself) / 冻结 / 恐惧
fn hard_control(b: &mut Battle, t: UId) -> bool {
    let f = b.units[t].s().flags;
    if f.has("freeze") || f.has("fear") { return true; }
    b.units[t].buffs.iter().any(|x| { let x = x.borrow(); x.status.as_deref().unwrap_or(&x.key) == "stun" })
}
/// Battle.unitAt(r, c) with the JS index arithmetic (an index outside the occupancy array is no unit)
fn unit_at_js(b: &Battle, r: i32, c: i32) -> Option<UId> {
    let k = r * crate::sim::COLS + c;
    if k < 0 || k as usize >= b.occ.len() { return None; }
    b.occ[k as usize].filter(|&x| b.units[x].alive)
}
/// support alliesAround(battle, u, offsets): deployed allies of the same owner on the facing-RIGHT offsets
fn allies_around(b: &Battle, u: UId, offsets: &[(i32, i32)]) -> Vec<UId> {
    let mut out = vec![];
    for &(dr, dc) in offsets {
        let (a, c2) = crate::game::rotate_offset(dr, dc, b.units[u].dir);
        let (r, c) = (b.units[u].tile_r + a, b.units[u].tile_c + c2);
        let x = match unit_at_js(b, r, c) { Some(x) => x, None => continue };
        if b.units[x].side != Side::Ally || !b.units[x].alive || b.units[x].kind == Kind::Device || b.units[x].owner_id != b.units[u].owner_id { continue; }
        if x != u { out.push(x); }
    }
    out
}
/// dmg.arcaneSilence: the damage instances 奥术法阵 already silenced through
fn arcane_marks(b: &mut Battle) -> Rc<std::cell::RefCell<Vec<std::rc::Weak<std::cell::RefCell<crate::sim::attack::DamageInfo>>>>> {
    type L = std::cell::RefCell<Vec<std::rc::Weak<std::cell::RefCell<crate::sim::attack::DamageInfo>>>>;
    if let Some(s) = b.ext.get("items:arcane").and_then(|x| x.clone().downcast::<L>().ok()) { return s; }
    let s: Rc<L> = Default::default();
    b.ext.insert("items:arcane", s.clone());
    s
}
/// battleStore('items:riot').busy
fn riot_busy(b: &mut Battle) -> Rc<std::cell::Cell<bool>> {
    if let Some(s) = b.ext.get("items:riot").and_then(|x| x.clone().downcast::<std::cell::Cell<bool>>().ok()) { return s; }
    let s: Rc<std::cell::Cell<bool>> = Default::default();
    b.ext.insert("items:riot", s.clone());
    s
}
/// carries(battle, u, key): an item of this key among the unit's own (no lent grants in this port)
fn carries(b: &Battle, u: UId, key: &str) -> bool { b.units[u].items.iter().any(|id| item_key_of(b, id) == key) }
/// partnerOf(p): the combo partner's item key (equip_chess_id / other_equip)
fn partner_of(b: &Battle, p: Option<&Map<String, Value>>) -> Option<String> {
    let p = p?;
    if let Some(s) = p.get("equip_chess_id").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) { return Some(item_key_of(b, s)); }
    if let Some(s) = p.get("other_equip").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) { return Some(item_key_of(b, s.split(',').next().unwrap_or("").trim())); }
    None
}
/// weaknessRetype(dmg, source, target): physical / arts becomes whichever the target resists less
pub fn weakness_retype(b: &mut Battle, d: &DmgRef, source: UId, target: UId) {
    let (amt, ty, dif, dip, rif, rip) = { let x = d.borrow(); (x.amount, x.typ.clone(), x.def_ignore_flat, x.def_ignore_pct, x.res_ignore_flat, x.res_ignore_pct) };
    if ty != "phys" && ty != "arts" { return; }
    let ss = b.units[source].s().clone();
    let ts = b.units[target].s().clone();
    let (dif, dip, rif, rip) = (dif + ss.def_ignore_flat, dip + ss.def_ignore_pct, rif + ss.res_ignore_flat, rip + ss.res_ignore_pct);
    let ph = crate::sim::attack::mitigate(amt, "phys", &ts, dif, dip, rif, rip, 0.0);
    let ar = crate::sim::attack::mitigate(amt, "arts", &ts, dif, dip, rif, rip, 0.0);
    let best = if ar > ph + 1e-9 { "arts" } else if ph > ar + 1e-9 { "phys" } else { ty.as_str() }.to_string();
    if best != ty { d.borrow_mut().typ = best; }
}
/// addShieldLayer(battle, target, key, cap)
fn add_shield_layer(b: &mut Battle, t: UId, key: &str, cap: f64) -> bool {
    if !b.units[t].alive { return false; }
    let have = b.units[t].find_buff(key).map(|x| x.borrow().shield_hits).unwrap_or(0.0);
    if have >= cap { return false; }
    let mut bs = BuffSpec::new(key); bs.shield_hits = have + 1.0; bs.visible = true; bs.refresh = Some(Refresh::Replace);
    b.add_buff(t, bs);
    true
}

pub fn install(b: &mut Battle) {
    if !b.ally_units.iter().any(|&u| b.units[u].kind == Kind::Op && !b.units[u].items.is_empty()) { return; }
    let mut copy_seq = 0u64;
    for i in 0..b.ally_units.len() {
        let u = b.ally_units[i];
        if b.units[u].kind != Kind::Op { continue; }
        let ids = b.units[u].items.clone();
        let mut own: Vec<String> = vec![];
        for id in ids { install_item(b, u, &id, &mut own, &mut copy_seq); }
    }
}

fn install_item(b: &mut Battle, u: UId, id: &str, own: &mut Vec<String>, copy_seq: &mut u64) {
    let rec = match item_record(b, id) { Some(r) => r, None => return };
    if !has_battle_effect(b, &rec, id) { return; }
    let copies = own.iter().filter(|x| x.as_str() == id).count();
    own.push(id.to_string());
    let tag = if copies > 0 { *copy_seq += 1; format!("item:{}#{}", id, copy_seq) } else { format!("item:{}", id) };
    for (bk, p) in buffs_of(&rec) {
        let bk = match bk { Some(k) => k, None => continue };
        if STAT_BUFFS.contains(&bk.as_str()) { if let Some(m) = stat_mods(&p) { scope_stat(b, u, &tag, &format!("stat:{}", bk), Some(m), |_| {}); } continue; }
        if !BY_BUFF.contains(&bk.as_str()) { continue; }
        match bk.as_str() {
            "act3autochess_equip_acarm127_global_buff" => {
                let mut m: Mods = vec![];
                if num(p.get("block_cnt"), 0.0) != 0.0 { m.push(("blockCnt".into(), num(p.get("block_cnt"), 0.0))); }
                if num(p.get("taunt_level"), 0.0) != 0.0 { m.push(("taunt".into(), num(p.get("taunt_level"), 0.0))); }
                if !m.is_empty() { scope_stat(b, u, &tag, "snow", Some(m), |_| {}); }
            }
            "act3autochess_equip_acarm134_ability" => {
                let sp = num(p.get("sp"), 0.0);
                if !(sp > 0.0) { continue; }
                b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    let v = match c.unit { Some(v) => v, None => return };
                    if v == u || !on_field(bt, u) || bt.units[u].skill.is_none() { return; }
                    let keys = bt.units[u].range_keys.clone();
                    if !super::kits::body_in_range(bt, v, &keys) { return; }
                    bt.skill_gain_sp(u, sp, "item", false, false);
                }), 0.0, Owner::Unit(u), false);
            }
            "act3autochess_equip_acarm152_global_buff" => {
                let sc = num(p.get("heal_scale"), 0.0);
                if !(sc > 0.0) { continue; }
                let can_double = p.get("can_double").map(|x| !x.is_null() && num(Some(x), 0.0) != 0.0).unwrap_or(false);
                b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(u) || c.extra.get("type").and_then(|x| x.as_str()) == Some("element") { return; }
                    let d = match &c.info { Some(d) => d.clone(), None => return };
                    if d.borrow().tags.iter().any(|t| t == "hpLoss") || !(c.amount > 0.0) { return; }
                    let t = match c.target { Some(t) => t, None => return };
                    if bt.units[t].side != Side::Enemy || !bt.has_hp(t) { return; }
                    if is_proc(&d.borrow()) { return; }
                    let dbl = can_double && bt.units[u].skill.as_ref().map(|s| s.active).unwrap_or(false);
                    let amt = c.amount * sc * if dbl { 2.0 } else { 1.0 };
                    // lifesteal (upstream f5135bb3 `lifesteal: true`): 遥 S2 skips it under SH_DEV_FIXES=haruka (haruka.rs)
                    if amt > 0.0 { bt.heal(u, u, amt, crate::sim::attack::HealOpts { self_: true, lifesteal: true, ..Default::default() }); }
                }), 0.0, Owner::Unit(u), false);
            }
            "act3autochess_equip_acarm153_global_buff" => {
                let (atk, aspd, ratio) = (num(p.get("atk"), 0.0), num(p.get("attack_speed"), 0.0), num(p.get("hp_ratio_base"), 0.0));
                let can_double = p.get("can_double").map(|x| !x.is_null() && num(Some(x), 0.0) != 0.0).unwrap_or(false);
                let doubled = move |bt: &Battle| can_double && bt.units[u].skill.as_ref().map(|s| s.active).unwrap_or(false);
                let (t1, t2) = (tag.clone(), tag.clone());
                b.every(0.5, Rc::new(move |bt: &mut Battle, _s| {
                    let m = if doubled(bt) { 2.0 } else { 1.0 };
                    let mut mods = super::bonds::direct_mods(atk * m, 0.0, 0.0);
                    if aspd != 0.0 { mods.push(("aspd".into(), aspd * m)); }
                    if atk != 0.0 || aspd != 0.0 { scope_stat(bt, u, &t1, "core", Some(mods), |_| {}); }
                    let key = format!("{}:noheal", t1);
                    if m == 2.0 { let mut bs = BuffSpec::new(&key); bs.duration = Some(0.6); bs.flags = Some(Flags::of(&["noHeal"])); bs.refresh = Some(Refresh::Replace); bt.add_buff(u, bs); }
                    else { bt.remove_buff_key(u, &key); }
                }), Owner::Unit(u), true);
                let _ = t2;
                if ratio > 0.0 {
                    b.every(1.0, Rc::new(move |bt: &mut Battle, _s| {
                        if !on_field(bt, u) { return; }
                        let want = bt.units[u].s().max_hp * ratio * if doubled(bt) { 2.0 } else { 1.0 };
                        let room = bt.units[u].hp - 1.0;
                        if room > 0.0 { bt.deal_hp_lose(u, crate::jsmath::min(want, room), None, vec![], false); }
                    }), Owner::Unit(u), false);
                }
            }
            "periodic_damage" => { // 源石溶剂: a sourceless true damage instance per second on the carrier and every enemy-record ally
                let d = num(p.get("damage"), 0.0);
                if !(d > 0.0) { continue; }
                let pd = move || crate::sim::attack::make_damage_info(&crate::sim::attack::DmgOpts { amount: d, typ: "true".into(), can_dodge: Some(false), sourceless: true, tags: vec!["dot".into(), "periodic".into()], ..Default::default() });
                scope_stat(b, u, &tag, "drain", None, move |bs| {
                    bs.interval = 1.0;
                    bs.on_tick = Some(Rc::new(move |bt: &mut Battle, unit: UId, _bf: &crate::sim::BuffRef, _dt: f64| {
                        if !bt.units[unit].deployed { return; }
                        bt.resolve_damage(None, Some(unit), unit, Rc::new(std::cell::RefCell::new(pd())));
                        for a in super::ekits::allies_all(bt) {
                            if a == unit || !bt.units[a].def_id.starts_with("enemy_") { continue; }
                            let at = bt.units[a].mem.get("solventAt").and_then(|x| x.as_f64()).unwrap_or(f64::NEG_INFINITY);
                            if bt.time - at < 1.0 - 1e-6 { continue; }
                            bt.units[a].mem.insert("solventAt".into(), bt.time.into());
                            bt.resolve_damage(None, None, a, Rc::new(std::cell::RefCell::new(pd())));
                        }
                    }));
                });
            }
            "act3autochess_equip_acarm126_global_buff" => { // 虹彩活血饮料: 无法被治疗 + 生命回复速度
                let v = num(p.get("value"), 0.0);
                if !(v > 0.0) { continue; }
                scope_stat(b, u, &tag, "rainbow", Some(vec![("hpRegen".into(), v)]), |bs| { bs.flags = Some(Flags::of(&["noHeal"])); });
            }
            "act3autochess_equip_acarm132_global_buff" => { // 灵巧涡轮手套: +ASPD per second on the field, reset when damaged (a lent copy — S.lent, not granted in this port — does not tick)
                let step = num(p.get("attack_speed"), 0.0);
                let cap = crate::jsmath::max(1.0, num(p.get("atk_speed_layer_max"), 20.0).floor());
                if step == 0.0 { continue; }
                // SH_DEV_FIXES=turbo (upstream dd41b5e3): real HP damage (not a 流失) removes the effect for the rest of the current
                // deployment — the stacks drop to 0 and do not build again until a redeploy (`broken`, cleared by a new
                // deploySeq / the deploy event). Off = 0.4.1: the stacks drop to 0 and build again from the next second.
                let fix = crate::devfix::on(crate::devfix::TURBO);
                let broken = Rc::new(std::cell::Cell::new(false));
                let st = Rc::new(std::cell::Cell::new((0.0f64, b.units[u].deploy_seq)));
                let key = format!("{}:glove", tag);
                let apply: Rc<dyn Fn(&mut Battle)> = { let st = st.clone(); let key = key.clone(); Rc::new(move |bt: &mut Battle| {
                    let n = st.get().0;
                    if n > 0.0 { let mut bs = BuffSpec::new(&key); bs.mods = Some(vec![("aspd".into(), step * n)]); bs.persist = true; bs.allow_dead = true; bs.refresh = Some(Refresh::Replace); bt.add_buff(u, bs); }
                    else { bt.remove_buff_key(u, &key); }
                }) };
                { let (st, apply, broken) = (st.clone(), apply.clone(), broken.clone());
                  b.every(1.0, Rc::new(move |bt: &mut Battle, _s| {
                      if !on_field(bt, u) { return; }
                      let (mut n, mut seq) = st.get();
                      if bt.units[u].deploy_seq != seq { seq = bt.units[u].deploy_seq; n = 0.0; broken.set(false); }
                      if !broken.get() && n < cap { n += 1.0; st.set((n, seq)); apply(bt); } else { st.set((n, seq)); }
                  }), Owner::Unit(u), false); }
                { let (st, apply, broken) = (st.clone(), apply.clone(), broken.clone());
                  b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                      if c.target != Some(u) || !(c.amount > 0.0) || c.info.as_ref().map(|d| d.borrow().tags.iter().any(|t| t == "hpLoss")).unwrap_or(false) { return; }
                      if if fix { broken.get() } else { st.get().0 == 0.0 } { return; }
                      st.set((0.0, st.get().1)); if fix { broken.set(true); } apply(bt);
                  }), 0.0, Owner::Unit(u), false); }
                b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.unit != Some(u) { return; } st.set((0.0, bt.units[u].deploy_seq)); broken.set(false); apply(bt); }), 0.0, Owner::Unit(u), false);
            }
            "act3autochess_equip_acarm141_global_buff" => { // 佣兵名牌: ATK / max HP per active bond of the player
                let (atk, hp) = (num(p.get("atk"), 0.0), num(p.get("hp"), 0.0));
                let cap = crate::jsmath::max(0.0, num(p.get("max_layer"), 8.0).floor());
                if atk == 0.0 && hp == 0.0 { continue; }
                let t1 = tag.clone();
                b.every(0.5, Rc::new(move |bt: &mut Battle, _s| {
                    let pid = bt.units[u].owner_id.clone().unwrap_or_default();
                    let active = bt.players.iter().find(|pl| pl.player_id == pid).map(|pl| pl.bonds.as_object().map(|o| o.values().filter(|v| v.is_object() && crate::jsv::truthy(v.get("active"))).count()).unwrap_or(0)).unwrap_or(0);
                    let n = crate::jsmath::min(cap, active as f64);
                    if n > 0.0 { scope_stat(bt, u, &t1, "bonds", Some(super::bonds::direct_mods(atk * n, 0.0, hp * n)), |_| {}); }
                    else { bt.remove_buff_key(u, &format!("{}:bonds", t1)); }
                }), Owner::Unit(u), true);
            }
            "act3autochess_equip_acarm149_global_buff" => { // 动能加速器 (+ the fused 轰击弩's splash at the cap)
                let step = num(p.get("attack_speed"), 0.0);
                let cap = crate::jsmath::max(1.0, num(p.get("layer_max"), 60.0).floor());
                let splash = p.get("have_splash_damage").map(|x| !x.is_null() && num(Some(x), 0.0) != 0.0).unwrap_or(false);
                if step == 0.0 && !splash { continue; }
                let (prob, cd, sc, r) = (num(p.get("prob"), 0.0), num(p.get("splash_cd"), 0.5), num(p.get("atk_scale"), 1.0), num(p.get("range_radius"), 1.5));
                let st = Rc::new(std::cell::Cell::new((0.0f64, f64::NEG_INFINITY)));
                let key = format!("{}:kine", tag);
                let grow: Rc<dyn Fn(&mut Battle)> = { let st = st.clone(); Rc::new(move |bt: &mut Battle| {
                    let (n, rd) = st.get();
                    if step == 0.0 || n >= cap { return; }
                    st.set((n + 1.0, rd));
                    let mut bs = BuffSpec::new(&key); bs.mods = Some(vec![("aspd".into(), step * (n + 1.0))]); bs.persist = true; bs.allow_dead = true; bs.refresh = Some(Refresh::Replace); bt.add_buff(u, bs);
                }) };
                let burst = { let st = st.clone(); move |bt: &mut Battle| {
                    let (n, rd) = st.get();
                    if !splash || n < cap || bt.time < rd || !(prob > 0.0 && (prob >= 1.0 || bt.rng.next() < prob)) { return; }
                    st.set((n, bt.time + cd));
                    let keys = bt.units[u].range_keys.clone();
                    let rule = bt.units[u].profile.as_ref().map(|p| p.rule());
                    let cands = bt.enemies_in_keys(&keys, Some(u), rule);
                    let t = match bt.rng.pick_idx(cands.len()) { Some(i) => cands[i], None => return };
                    let amt = bt.units[u].s().atk * sc;
                    let (tx, ty) = (bt.units[t].x, bt.units[t].y);
                    for e in bt.enemies_in_radius(tx, ty, r, false) {
                        if !bt.units[e].alive { continue; }
                        bt.deal_damage_req(Some(u), Some(u), e, crate::sim::attack::DmgOpts { amount: amt, typ: "phys".into(), attack_type: Some("SPLASH".into()), tags: vec!["item".into(), "item:kine".into()], ..Default::default() }, None);
                    }
                } };
                let g1 = grow.clone();
                b.on("attack", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.attacker != Some(u) { return; } if st.get().0 >= cap { burst(bt); } else { g1(bt); } }), 0.0, Owner::Unit(u), false);
                if !splash {
                    b.on("heal", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.source != Some(u) || c.extra.contains_key("regen") || !(c.amount > 0.0) { return; } grow(bt); }), 0.0, Owner::Unit(u), false);
                }
            }
            "silence_attachment" => { // 奥术法阵: attacks silence the target; also the damage of every enemy-record ally while a carrier stands
                let d = num(p.get("silence"), 0.0);
                if !(d > 0.0) { continue; }
                on_attack_enemies(b, u, Rc::new(move |bt: &mut Battle, t: UId, _c: &mut Ctx| { bt.apply_status(t, "silence", StatusOpts { duration: Some(d), source: Some(u), ..Default::default() }); }));
                let marked = arcane_marks(b);
                b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    let (a, t) = match (c.source, c.target) { (Some(a), Some(t)) => (a, t), _ => return };
                    if a == u || bt.units[a].side != Side::Ally || !bt.units[a].def_id.starts_with("enemy_") || bt.units[t].side != Side::Enemy || !bt.units[t].alive || !on_field(bt, u) { return; }
                    if c.extra.get("type").and_then(|x| x.as_str()) == Some("element") { return; }
                    if let Some(dm) = &c.info {
                        let mut l = marked.borrow_mut();
                        l.retain(|x| x.strong_count() > 0);
                        if l.iter().any(|x| x.upgrade().map(|p| Rc::ptr_eq(&p, dm)).unwrap_or(false)) { return; }
                        l.push(Rc::downgrade(dm));
                    }
                    bt.apply_status(t, "silence", StatusOpts { duration: Some(d), source: Some(a), ..Default::default() });
                }), 0.0, Owner::Unit(u), false);
            }
            "act1autochess_equip_acarm059_global_buff" => { // 不退者之盾 / 浓缩嗅盐: CC immunity while HP ratio > hp_ratio
                let thr = num(p.get("hp_ratio"), 1.0);
                b.on("beforeStatus", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    if c.target == Some(u) && c.status.as_deref().map(|s| CC.contains(&s)).unwrap_or(false) && bt.units[u].hp_ratio() > thr { c.cancel = true; }
                }), 0.0, Owner::Unit(u), false);
            }
            "act2autochess_equip_acarm121_ability" => { // 叙拉古正装: the operators on the two tiles beside the carrier ASPD +attack_speed
                let v = num(p.get("attack_speed"), 0.0);
                if v == 0.0 { continue; }
                let key = format!("{}:side", tag);
                b.every(0.5, Rc::new(move |bt: &mut Battle, _s| {
                    if !on_field(bt, u) { return; }
                    for a in allies_around(bt, u, &[(1, 0), (-1, 0)]) {
                        if bt.units[a].kind != Kind::Op { continue; }
                        let mut bs = BuffSpec::new(&key); bs.duration = Some(0.6); bs.mods = Some(vec![("aspd".into(), v)]); bs.refresh = Some(Refresh::Replace);
                        bt.add_buff(a, bs);
                    }
                }), Owner::Unit(u), true);
            }
            "act3autochess_equip_acarm136_ability" => { // 聚合急救箱: an operator of the range below check_hp_ratio ⇒ heal hp_ratio × its max HP (once each)
                let thr = num(p.get("check_hp_ratio"), 0.5);
                let heal_r = num(p.get("hp_ratio"), 0.0);
                if !(heal_r > 0.0) { continue; }
                let seen: Rc<std::cell::RefCell<Vec<u32>>> = Default::default();
                b.every(0.25, Rc::new(move |bt: &mut Battle, _s| {
                    if !on_field(bt, u) { return; }
                    for a in bt.ally_units.clone() {
                        if bt.units[a].kind != Kind::Op || bt.units[a].owner_id != bt.units[u].owner_id || !on_field(bt, a) || seen.borrow().contains(&bt.units[a].id) { continue; }
                        if !in_attack_range(bt, u, a) || !(bt.units[a].hp_ratio() < thr) { continue; }
                        seen.borrow_mut().push(bt.units[a].id);
                        let amt = bt.units[a].s().max_hp * heal_r;
                        bt.heal(u, a, amt, crate::sim::attack::HealOpts::default());
                    }
                }), Owner::Unit(u), true);
            }
            "act3autochess_equip_acarm138_global_buff" => { // 乌萨斯呼吸器: block / ATK per deployment, ≤ layer_max (a lent copy — not granted in this port — is one fixed cell)
                let (block, atk) = (num(p.get("block_cnt_cell"), 0.0), num(p.get("atk_cell"), 0.0));
                let cap = crate::jsmath::max(1.0, num(p.get("layer_max"), 1.0).floor());
                let st: Rc<std::cell::Cell<(f64, Option<u64>)>> = Rc::new(std::cell::Cell::new((0.0, None)));
                let t1 = tag.clone();
                let add = Rc::new(move |bt: &mut Battle, seq: u64| {
                    let (mut n, s) = st.get();
                    if s == Some(seq) { return; }
                    if n < cap { n += 1.0; }
                    st.set((n, Some(seq)));
                    let mut m: Mods = vec![("blockCnt".into(), block * n)];
                    m.extend(super::bonds::direct_mods(atk * n, 0.0, 0.0));
                    scope_stat(bt, u, &t1, "breath", Some(m), |_| {});
                });
                if on_field(b, u) { let s = b.units[u].deploy_seq; add(b, s); }
                b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(u) { let s = bt.units[u].deploy_seq; add(bt, s); } }), 0.0, Owner::Unit(u), false);
            }
            "act3autochess_equip_acarm131_global_buff" => { // 多功能补剂: each damage +temporary layers to the carrier's active bonds (≤ temp_stack_count_max per carrier / grant / bond)
                let add = num(p.get("temp_stack_count_add"), 0.0).floor();
                let cap = num(p.get("temp_stack_count_max"), 0.0).floor();
                if !(add > 0.0) || !(cap > 0.0) { continue; }
                // runtime(battle).supplementCounts: per carrier and grant tag (no lent grants here: one grant per tag)
                let got: Rc<std::cell::RefCell<Vec<(String, f64)>>> = Default::default();
                on_damage_enemies(b, u, Rc::new(move |bt: &mut Battle, _t: UId, c: &mut Ctx| {
                    if c.info.as_ref().map(|d| is_proc(&d.borrow())).unwrap_or(false) { return; }
                    let pid = bt.units[u].owner_id.clone();
                    let pi = match bt.player_index(pid.as_deref()) { Some(i) => i, None => return };
                    if !bt.players[pi].bonds.is_object() { return; }
                    for id in super::bonds::unit_bonds(bt, u) {
                        if !super::bonds::bond_active(bt, pid.as_deref().unwrap_or(""), &id) { continue; }
                        if bt.players[pi].bonds.get(&id).map(|x| x.is_null()).unwrap_or(true) { continue; }
                        let have = got.borrow().iter().find(|x| x.0 == id).map(|x| x.1).unwrap_or(0.0);
                        let n = crate::jsmath::min(add, cap - have);
                        if n <= 0.0 { continue; }
                        // the shared temporary ledger owns gameplay, display and conversion
                        let actual = super::bonds::add_temp_layers(bt, pid.as_deref().unwrap_or(""), &id, n);
                        let mut g = got.borrow_mut();
                        match g.iter_mut().find(|x| x.0 == id) { Some(x) => x.1 = have + actual, None => g.push((id.clone(), have + actual)) }
                    }
                }));
            }
            "act3autochess_equip_acarm133_global_buff" => { // 伊比利亚骨刺刀: each damage also 1 + double_damage arts hits of atk_scale × ATK
                let sc = num(p.get("atk_scale"), 0.0);
                let hits = 1.0 + crate::jsmath::max(0.0, num(p.get("double_damage"), 0.0).floor());
                if !(sc > 0.0) || !(hits > 0.0) { continue; }
                on_damage_enemies(b, u, Rc::new(move |bt: &mut Battle, t: UId, c: &mut Ctx| {
                    if let Some(d) = &c.info { let d = d.borrow(); if is_proc(&d) || d.attack_type == "ADDITION" { return; } }
                    let mut i = 0.0;
                    while i < hits && bt.units[t].alive {
                        let amt = bt.units[u].s().atk * sc;
                        // upstream 517917c2: MAGICAL, _attackType ADDITION, _applyWay ALL — 奥术 / 卡西米尔 / 追凶 / the knife skip it
                        bt.deal_damage(Some(u), t, crate::sim::attack::DmgOpts { amount: amt, typ: "arts".into(), attack_type: Some("ADDITION".into()), apply_way: Some("ALL".into()), tags: vec!["item".into(), "item:bone".into()], ..Default::default() });
                        i += 1.0;
                    }
                }));
            }
            "act3autochess_equip_acarm137_global_buff" => { // 可靠怀表: skill cost × sp_cost_scale (≥ sp_cost_min); ASPD × (1 + attack_speed) in the skill
                let base = b.units[u].skill.as_ref().map(|s| s.base_sp_cost).unwrap_or(0.0);
                if b.units[u].skill.is_none() || !(base > 0.0) { continue; }
                let scale = num(p.get("sp_cost_scale"), 1.0);
                let min_cost = num(p.get("sp_cost_min"), 0.0).floor();
                let frac = num(p.get("attack_speed"), 0.0);
                if scale > 0.0 && scale != 1.0 { b.units[u].skill.as_mut().unwrap().sp_cost_mul *= scale; }
                let raw = { let s = b.units[u].skill.as_ref().unwrap(); (s.base_sp_cost * s.sp_cost_mul).floor() };
                if min_cost > 0.0 && raw < min_cost { scope_stat(b, u, &tag, "spmin", Some(vec![("spCostFlat".into(), min_cost - raw)]), |_| {}); }
                if frac == 0.0 { continue; }
                let key = format!("{}:slow", tag);
                b.every(0.5, Rc::new(move |bt: &mut Battle, _s| {
                    if bt.units[u].skill.as_ref().map(|s| s.active).unwrap_or(false) {
                        let a = if bt.units[u].base.aspd.is_finite() { bt.units[u].base.aspd } else { 100.0 };
                        let mut bs = BuffSpec::new(&key); bs.duration = Some(0.6); bs.mods = Some(vec![("aspd".into(), a * frac)]); bs.refresh = Some(Refresh::Replace);
                        bt.add_buff(u, bs);
                    } else { bt.remove_buff_key(u, &key); }
                }), Owner::Unit(u), true);
            }
            "act3autochess_equip_acarm158_global_buff" => { // 瓶装烈性反应: × damage_scale against a target in an element burst
                let sc = num(p.get("damage_scale"), 1.0);
                if sc == 1.0 { continue; }
                b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    let (t, d) = match (c.target, &c.info) { (Some(t), Some(d)) => (t, d.clone()), _ => return };
                    if c.source != Some(u) || d.borrow().typ == "element" || is_proc(&d.borrow()) { return; }
                    if bt.units[t].s().flags.has("burstLock") { d.borrow_mut().mul *= sc; }
                }), 0.0, Owner::Unit(u), false);
            }
            "act3autochess_equip_acarm144_global_buff" => { // 驱逐者警棍: × damage_scale against 晕眩 / 冻结 / 恐惧
                let sc = num(p.get("damage_scale"), 1.0);
                if sc == 1.0 { continue; }
                b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    let (t, d) = match (c.target, &c.info) { (Some(t), Some(d)) => (t, d.clone()), _ => return };
                    if c.source != Some(u) || d.borrow().typ == "element" || is_proc(&d.borrow()) { return; }
                    if hard_control(bt, t) { d.borrow_mut().mul *= sc; }
                }), 0.0, Owner::Unit(u), false);
            }
            "act3autochess_equip_acarm143_ability" => { // 驱逐者瓦斯: stun / freeze / fear on an enemy of the range × (1 + one_minus_status_resistance)
                let extra = num(p.get("one_minus_status_resistance"), 0.0);
                if extra == 0.0 { continue; }
                b.on("beforeStatus", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    let t = match c.target { Some(t) => t, None => return };
                    if !c.status.as_deref().map(|s| RIOT.contains(&s)).unwrap_or(false) || bt.units[t].side != Side::Enemy || !on_field(bt, u) || !in_attack_range(bt, u, t) { return; }
                    let d = c.duration;
                    if !(d > 0.0) || d == f64::INFINITY { return; }
                    c.duration = d * (1.0 + extra);
                }), 0.0, Owner::Unit(u), false);
            }
            "act3autochess_equip_acarm147_global_buff" => { // 不退者力场: block +block_cnt; per blocked enemy max HP / DEF + the cells
                let (block, hp, def) = (num(p.get("block_cnt"), 0.0), num(p.get("hp_cell"), 0.0), num(p.get("def_cell"), 0.0));
                if block != 0.0 { scope_stat(b, u, &tag, "block", Some(vec![("blockCnt".into(), block)]), |_| {}); }
                let t1 = tag.clone();
                b.every(0.5, Rc::new(move |bt: &mut Battle, _s| {
                    let n = if on_field(bt, u) { bt.units[u].blocking.len() as f64 } else { 0.0 };
                    if n > 0.0 && (hp != 0.0 || def != 0.0) { scope_stat(bt, u, &t1, "cell", Some(super::bonds::direct_mods(0.0, def * n, hp * n)), |_| {}); }
                    else { bt.remove_buff_key(u, &format!("{}:cell", t1)); }
                }), Owner::Unit(u), true);
            }
            "act3autochess_equip_acarm150_global_buff" => { // 动能单手弩 / 动能轰击弩: prob ⇒ that attack's ATK × atk_scale (AtkScaleUp, before DEF)
                let (pr, sc) = (num(p.get("prob"), 0.0), num(p.get("atk_scale"), 1.0));
                if !(pr > 0.0) || sc == 1.0 { continue; }
                b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    let d = match &c.info { Some(d) => d.clone(), None => return };
                    if c.source != Some(u) || d.borrow().typ == "element" || is_proc(&d.borrow()) { return; }
                    if chance(bt, pr) { d.borrow_mut().amount *= sc; }
                }), 0.0, Owner::Unit(u), false);
            }
            "act3autochess_equip_acarm156_global_buff" => { // 天马之耀: true damage atk_scale × ATK on each damage; max-HP regen
                let (sc, regen) = (num(p.get("atk_scale"), 0.0), num(p.get("hp_recovery_per_sec_by_max_hp_ratio"), 0.0));
                if regen != 0.0 { scope_stat(b, u, &tag, "regen", Some(vec![("hpRegenRatio".into(), regen)]), |_| {}); }
                if !(sc > 0.0) { continue; }
                on_damage_enemies(b, u, Rc::new(move |bt: &mut Battle, t: UId, c: &mut Ctx| {
                    // 977fc2a0: nor on an ADDITION hit (奥术's appended hit answered this proc and the two answered each other)
                    if c.info.as_ref().map(|d| { let d = d.borrow(); is_proc(&d) || d.attack_type == "ADDITION" }).unwrap_or(false) { return; }
                    let amt = bt.units[u].s().atk * sc;
                    // the extra hit is ADDITION too (upstream b8a6347b): 奥术 / 卡西米尔 / 追凶 do not answer it
                    bt.deal_damage(Some(u), t, crate::sim::attack::DmgOpts { amount: amt, typ: "true".into(), attack_type: Some("ADDITION".into()), tags: vec!["item".into(), "item:pegasus".into()], ..Default::default() });
                }));
            }
            "act3autochess_equip_acarm145_ability" => { // 驱逐者防暴装备: in the skill a fresh stun / freeze / fear on an enemy of the range ⇒ prob: passed on
                let (pr, dur) = (num(p.get("prob"), 0.0), num(p.get("ab_buff_duration"), 3.0));
                if !(pr > 0.0) || !(dur > 0.0) { continue; }
                let busy = riot_busy(b);
                b.on("statusApplied", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    let t = match c.target { Some(t) => t, None => return };
                    let st = c.status.clone().unwrap_or_default();
                    if busy.get() || !c.entered || !RIOT.contains(&st.as_str()) || bt.units[t].side != Side::Enemy { return; }
                    if !on_field(bt, u) || !bt.units[u].skill.as_ref().map(|s| s.active).unwrap_or(false) || !in_attack_range(bt, u, t) { return; }
                    if !chance(bt, pr) { return; }
                    let (tx, ty) = (bt.units[t].x, bt.units[t].y);
                    let near: Vec<UId> = bt.enemies_in_radius(tx, ty, 1.5, false).into_iter().filter(|&e| e != t && bt.units[e].alive).collect();
                    let x = match bt.rng.pick_idx(near.len()) { Some(i) => near[i], None => return };
                    busy.set(true);
                    bt.apply_status(x, &st, StatusOpts { duration: Some(dur), source: Some(u), ..Default::default() });
                    busy.set(false);
                }), 0.0, Owner::Unit(u), false);
            }
            "act3autochess_equip_acarm148_global_buff" => { // 不退者卫护系统: skill start ⇒ enemies within range_radius 诱导 to the carrier
                let (dur, r) = (num(p.get("attract_duration"), 0.0), num(p.get("range_radius"), 0.0));
                if !(dur > 0.0) || !(r > 0.0) { continue; }
                b.on("skillStart", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    if c.unit != Some(u) || !on_field(bt, u) { return; }
                    let (x, y) = (bt.units[u].x, bt.units[u].y);
                    for e in bt.enemies_in_radius(x, y, r, false) {
                        if bt.units[e].alive { bt.apply_status(e, "attract", StatusOpts { duration: Some(dur), source: Some(u), point: Some(serde_json::json!({ "x": x, "y": y })), ..Default::default() }); }
                    }
                }), 0.0, Owner::Unit(u), false);
            }
            o => todo!("item buff behaviour {} ({})", o, id),
        }
    }
    if let Some((ty, bbk)) = hammer_info(b, &item_key_of(b, id)) {
        let hs = hammer_acquire(b, u);
        { let mut h = hs.borrow_mut(); *h.own.entry(ty).or_insert(0.0) += 1.0; if !h.params.contains_key(ty) { if let Some(p) = bp(&rec, &bbk) { h.params.insert(ty, p); } } }
        hammer_refresh(b, u, &hs);
    }
    // 规程 终极维式重锤 carries the steam buff and is not eff_acarm079 (蒸汽之心 enters through BY_EFFECT)
    if let Some(sb) = bp(&rec, STEAM_BUFF) {
        if item_effect_key(b, id).as_deref() != Some("eff_acarm079") {
            let hs = hammer_acquire(b, u);
            { let mut h = hs.borrow_mut(); h.regulation = true; h.steam += 1.0; if h.steam_p.is_none() { h.steam_p = Some(sb); } }
            hammer_refresh(b, u, &hs);
        }
    }
    let eff = item_effect_key(b, id).filter(|e| BY_EFFECT.contains(&e.as_str()));
    match eff.as_deref() {
        None => {}
        Some("eff_acarm063") => {
            let p = match bp(&rec, "act1autochess_equip_acarm063_global_buff") { Some(p) => p, None => return };
            let (r, sc) = (num(p.get("radius"), 3.0), num(p.get("damage_scale"), 1.0));
            b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.source != Some(u) { return; }
                let t = match c.target { Some(t) => t, None => return };
                let d = match &c.info { Some(d) => d.clone(), None => return };
                if bt.units[t].side != Side::Enemy || d.borrow().typ == "element" { return; }
                if crate::detmath::hypot(bt.units[t].x - bt.units[u].x, bt.units[t].y - bt.units[u].y) >= r - 1e-6 { d.borrow_mut().mul *= sc; }
            }), 0.0, Owner::Unit(u), false);
        }
        Some("eff_acarm051") => {
            let each = bp(&rec, "act1autochess_equip_acarm051_global_buff").map(|p| num(p.get("sp_each_person"), 0.0)).unwrap_or(0.0);
            if !(each > 0.0) { return; }
            b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(u) || bt.units[u].skill.is_none() { return; }
                let mine = super::bonds::unit_bonds(bt, u);
                let mut n = 0.0;
                if !mine.is_empty() {
                    let o = bt.units[u].owner_id.clone();
                    for i in 0..bt.ally_units.len() {
                        let a = bt.ally_units[i];
                        if a == u || bt.units[a].kind != Kind::Op || bt.units[a].owner_id != o || bt.units[a].removed { continue; }
                        if !(if c.initial { !bt.units[a].removed } else { on_field(bt, a) }) { continue; }
                        if super::bonds::unit_bonds(bt, a).iter().any(|x| mine.contains(x)) { n += 1.0; }
                    }
                }
                bt.skill_gain_sp(u, each * (1.0 + n), "item", false, false);
            }), 0.0, Owner::Unit(u), false);
        }
        Some("eff_acarm068") => { // M3茧甲: 复活 — a knocked-out carrier is redeployed at once, free, where it lies (max_respawn_cnt times)
            let max = bp(&rec, "act1autochess_equip_acarm068_global_buff").map(|p| num(p.get("max_respawn_cnt"), 1.0).floor()).unwrap_or(0.0);
            if !(max > 0.0) { return; }
            let used = Rc::new(std::cell::Cell::new(0.0));
            b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(u) || used.get() >= max || !revive_now(bt, c, "item") { return; }
                used.set(used.get() + 1.0);
            }), PRIO_RESPAWN, Owner::Unit(u), false);
        }
        Some("eff_acarm040") => { // 炎国短刀: each skill activation +atk (≤ atk_buff_cnt stacks)
            let p = match bp(&rec, "act1vautochess_equip_acarm024_global_buff") { Some(p) => p, None => return };
            let cap = crate::jsmath::max(1.0, num(p.get("atk_buff_cnt"), 10.0).floor());
            let (prob, atk) = (num(p.get("prob"), 1.0), num(p.get("atk"), 0.0));
            let n = Rc::new(std::cell::Cell::new(0.0f64));
            let t1 = tag.clone();
            b.on("skillStart", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(u) || n.get() >= cap || !chance(bt, prob) { return; }
                n.set(n.get() + 1.0);
                scope_stat(bt, u, &t1, "stacks", Some(super::bonds::direct_mods(atk * n.get(), 0.0, 0.0)), |_| {});
            }), 0.0, Owner::Unit(u), false);
        }
        Some("eff_acarm049") => { // 歌利亚头盔: HP +init_max_hp; deployed with no operator on the tile ahead ⇒ HP +ex_max_hp
            let p = match bp(&rec, "act1autochess_equip_acarm049_global_buff") { Some(p) => p, None => return };
            let init = num(p.get("init_max_hp"), 0.0);
            if init != 0.0 { scope_stat(b, u, &tag, "hp", Some(super::bonds::direct_mods(0.0, 0.0, init)), |_| {}); }
            let ex = num(p.get("ex_max_hp"), 0.0);
            if ex == 0.0 { return; }
            let key = format!("{}:front", tag);
            let check = Rc::new(move |bt: &mut Battle, initial: bool| {
                let (fr, fc) = crate::game::front_of(bt.units[u].tile_r, bt.units[u].tile_c, bt.units[u].dir);
                let occupied = bt.ally_units.iter().any(|&a| { let x = &bt.units[a];
                    a != u && x.kind == Kind::Op && !x.removed && if initial { x.home_r == fr && x.home_c == fc } else { on_field(bt, a) && x.tile_r == fr && x.tile_c == fc } });
                if !occupied { let mut bs = BuffSpec::new(&key); bs.mods = Some(super::bonds::direct_mods(0.0, 0.0, ex)); bs.refresh = Some(Refresh::Replace); bt.add_buff(u, bs); }
                else { bt.remove_buff_key(u, &key); }
            });
            { let check = check.clone(); b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(u) { check(bt, c.initial); } }), 0.0, Owner::Unit(u), false); }
            if on_field(b, u) { check(b, false); }
        }
        Some("eff_acarm064") => { // 突袭手雷: within `duration` s of each deploy, attacks stun the target
            let p = match bp(&rec, "act1autochess_equip_acarm064_global_buff") { Some(p) => p, None => return };
            let (win, st) = (num(p.get("duration"), 0.0), num(p.get("stun"), 0.0));
            if !(win > 0.0 && st > 0.0) { return; }
            on_attack_enemies(b, u, Rc::new(move |bt: &mut Battle, t: UId, _c: &mut Ctx| {
                if bt.time - bt.units[u].deployed_at <= win + 1e-9 { bt.apply_status(t, "stun", StatusOpts { duration: Some(st), source: Some(u), ..Default::default() }); }
            }));
        }
        Some("eff_acarm055") => { // 伪装服: (act2) the first damage taken in the battle ⇒ 隐匿 `duration` s; (act1) 迷彩 on each deploy
            if let Some(old) = bp(&rec, "act1autochess_equip_acarm055_global_buff") {
                let d = num(old.get("camouflage_duration"), 0.0);
                b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(u) { bt.apply_status(u, "camou", StatusOpts { duration: Some(d), source: Some(u), ..Default::default() }); } }), 0.0, Owner::Unit(u), false);
                return;
            }
            let d = bp(&rec, "act2autochess_equip_acarm055_global_buff").map(|p| num(p.get("duration"), 0.0)).unwrap_or(0.0);
            if !(d > 0.0) { return; }
            let used = Rc::new(std::cell::Cell::new(false));
            b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if used.get() || c.target != Some(u) || !(c.amount > 0.0) || !bt.units[u].alive || c.info.as_ref().map(|x| x.borrow().tags.iter().any(|t| t == "hpLoss")).unwrap_or(false) { return; }
                used.set(true);
                bt.apply_status(u, "stealth", StatusOpts { duration: Some(d), source: Some(u), ..Default::default() });
            }), 0.0, Owner::Unit(u), false);
        }
        Some("eff_acarm119") => { // 卡西米尔竞技旗: × damage_scale for `interval` s after each deploy, then −damage_scale_minus every ex_interval s
            let p = match bp(&rec, "act2autochess_equip_acarm120_global_buff") { Some(p) => p, None => return };
            let (sc, win, step, minus) = (num(p.get("damage_scale"), 1.0), num(p.get("interval"), 15.0), crate::jsmath::max(0.1, num(p.get("ex_interval"), 0.5)), num(p.get("damage_scale_minus"), 0.0));
            b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let d = match &c.info { Some(d) => d.clone(), None => return };
                if c.source != Some(u) || d.borrow().typ == "element" { return; }
                let t = bt.time - bt.units[u].deployed_at;
                let mut m = sc;
                if t > win + 1e-9 { m = if minus < 0.0 { crate::jsmath::max(1.0, sc + minus * ((t - win) / step - 1e-9).ceil()) } else { 1.0 }; }
                if m != 1.0 { d.borrow_mut().mul *= m; }
            }), 0.0, Owner::Unit(u), false);
        }
        Some("eff_acarm061") => { // 护盾无人机: a heal ⇒ prob: the target 1 shield layer (≤ max_stack_cnt)
            let p = match bp(&rec, "act1autochess_equip_acarm061_global_buff") { Some(p) => p, None => return };
            let (pr, cap) = (num(p.get("prob"), 0.0), crate::jsmath::max(1.0, num(p.get("max_stack_cnt"), 1.0).floor()));
            b.on("heal", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let t = match c.target { Some(t) => t, None => return };
                if c.source != Some(u) || c.extra.contains_key("regen") || c.extra.contains_key("self") || !(c.amount > 0.0) { return; }
                if bt.units[t].find_buff(SHIELD_KEY).map(|x| x.borrow().shield_hits >= cap).unwrap_or(false) { return; }
                if !chance(bt, pr) { return; }
                add_shield_layer(bt, t, SHIELD_KEY, cap);
            }), 0.0, Owner::Unit(u), false);
        }
        Some("eff_acarm062") => { // 谢拉格不融冰: on damage prob ⇒ 寒冷 `cold` s
            let p = match bp(&rec, "act1vautochess_equip_acarm003_global_buff") { Some(p) => p, None => return };
            let (pr, d) = (num(p.get("prob"), 0.0), num(p.get("cold"), 0.0));
            if pr > 0.0 && d > 0.0 {
                on_damage_enemies(b, u, Rc::new(move |bt: &mut Battle, t: UId, _c: &mut Ctx| { if chance(bt, pr) { bt.apply_status(t, "cold", StatusOpts { duration: Some(d), source: Some(u), ..Default::default() }); } }));
            }
        }
        Some("eff_acarm067") => { // 双模机械臂: physical / arts damage becomes 弱点伤害
            b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.source != Some(u) { return; }
                if let (Some(d), Some(t)) = (c.info.clone(), c.target) { weakness_retype(bt, &d, u, t); }
            }), 5.0, Owner::Unit(u), false);
        }
        Some("eff_acarm118") => { // 天马之盔: with 天马之枪 ⇒ heal hp_recovery_per_sec_by_max_hp_ratio × max HP each second
            let p = bp(&rec, "act2autochess_equip_acarm118_global_buff");
            let partner = partner_of(b, p.as_ref());
            let r = p.as_ref().map(|p| num(p.get("hp_recovery_per_sec_by_max_hp_ratio"), 0.0)).unwrap_or(0.0);
            let partner = match partner { Some(x) if r > 0.0 => x, _ => return };
            scope_stat(b, u, &tag, "set", None, move |bs| {
                bs.interval = 1.0;
                bs.on_tick = Some(Rc::new(move |bt: &mut Battle, unit: UId, _bf: &crate::sim::BuffRef, _dt: f64| {
                    if bt.units[unit].deployed && carries(bt, unit, &partner) { let mh = bt.units[unit].s().max_hp; bt.heal(unit, unit, mh * r, crate::sim::attack::HealOpts { self_: true, ..Default::default() }); }
                }));
            });
        }
        Some("eff_acarm117") => { // 天马之枪: with 天马之盔 ⇒ each damage also a source-less ADDITION true damage of atk_scale × its input
            let p = bp(&rec, "act2autochess_equip_acarm117_global_buff");
            let partner = partner_of(b, p.as_ref());
            let scale = p.as_ref().map(|p| num(p.get("atk_scale"), 0.0)).unwrap_or(0.0);
            let partner = match partner { Some(x) if scale > 0.0 => x, _ => return };
            b.on("damageBeforeApply", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let (t, d) = match (c.target, &c.info) { (Some(t), Some(d)) => (t, d.clone()), _ => return };
                if c.source != Some(u) || d.borrow().attack_type == "ADDITION" || bt.units[t].side != Side::Enemy || !bt.has_hp(t) { return; }
                if !carries(bt, u, &partner) { return; }
                let amt = d.borrow().amount * scale;
                // (origin: c.dmg — the parent's tags are not inherited by an object request)
                bt.deal_damage_req(None, Some(u), t, crate::sim::attack::DmgOpts { amount: amt, typ: "true".into(), attack_type: Some("ADDITION".into()), apply_way: Some("NONE".into()),
                    calculation: Some("precomputed".into()), tags: vec!["item".into(), "item:pegasus".into()], ..Default::default() }, None);
            }), 0.0, Owner::Unit(u), false);
        }
        Some(o) => todo!("item behaviour {} ({})", o, id),
    }
}

/// 'death' priority of the items' 复活 (after every `fatal` saver; before 埃芒加德 12, 阿戈尔 5's revive 11, 不屈 10)
pub const PRIO_RESPAWN: f64 = 13.0;
/// reviveNow(battle, c, by): a knocked-out operator comes back at once, free, where it lies (once per knock-out: c.revivedBy)
pub fn revive_now(b: &mut Battle, c: &mut Ctx, by: &str) -> bool {
    let u = match c.unit { Some(u) => u, None => return false };
    if c.reason.as_deref() != Some("killed") || c.extra.get("revivedBy").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false) || b.units[u].kind != Kind::Op || b.units[u].alive || b.units[u].removed { return false; }
    if !b.redeploy(u, true, None, false) { return false; }
    c.extra.insert("revivedBy".into(), by.into());
    true
}

// =====================================================================================================================
// hammer runtime (shared per unit: own hammers + 蒸汽之心 / 终极维式重锤)

/// 'fatal' priorities: the 坚固 lock (PRIO_REVIVE) and a running 坚固 window (PRIO_UNDYING_HELD)
pub const PRIO_REVIVE: f64 = -100.0;
pub const PRIO_UNDYING_HELD: f64 = -99.0;

/// hammerTypeOf(p)
fn hammer_type_of(p: &Map<String, Value>) -> Option<&'static str> {
    let has = |k: &str| p.get(k).map(|x| !x.is_null()).unwrap_or(false);
    if has("damage_scale") { Some("burn") } else if has("undeadable_duration") { Some("undying") } else if has("disarmed_duration") { Some("tremble") }
    else if has("palsy_prob") { Some("palsy") } else if has("attack_speed") { Some("aspd") } else { None }
}
/// hammerInfo(key): (type, bbKey) of a hammer item key (蒸汽之心's hammer_N items whose special buff carries big_hammer)
fn hammer_info(b: &Battle, key: &str) -> Option<(&'static str, String)> {
    if !hammer_keys_cached(b).iter().any(|k| k == key) { return None; }
    let rec = item_record(b, &format!("{}_a", key))?;
    let (bk, p) = buffs_of(&rec).into_iter().find(|(_, p)| p.get("big_hammer").map(|x| !x.is_null()).unwrap_or(false))?;
    Some((hammer_type_of(&p)?, bk.unwrap_or_default()))
}

#[derive(Default)]
struct HammerSt { own: std::collections::HashMap<&'static str, f64>, params: std::collections::HashMap<&'static str, Map<String, Value>>, steam: f64, steam_p: Option<Map<String, Value>>,
    regulation: bool, scope: bool, aspd_cur: f64, atk_cur: f64, lock_at: Option<u64> }
type Hammers = std::cell::RefCell<std::collections::HashMap<UId, Rc<std::cell::RefCell<HammerSt>>>>;
type FieldCache = std::cell::RefCell<std::collections::HashMap<String, (f64, Vec<&'static str>)>>;

fn hammers(b: &mut Battle) -> Rc<Hammers> {
    if !b.ext.contains_key("items:hammers") {
        b.ext.insert("items:hammers", Rc::new(Hammers::default()));
        b.ext.insert("items:field", Rc::new(FieldCache::default()));
        // the per-player field cache is dropped whenever an operator enters or leaves the field
        let drop = Rc::new(|bt: &mut Battle, c: &mut Ctx| { if let Some(x) = c.unit { if bt.units[x].kind == Kind::Op { if let Some(f) = bt.ext.get("items:field").cloned().and_then(|f| f.downcast::<FieldCache>().ok()) { f.borrow_mut().clear(); } } } });
        b.on("deploy", drop.clone(), 0.0, Owner::None, false);
        b.on("death", drop, 0.0, Owner::None, false);
    }
    b.ext.get("items:hammers").cloned().unwrap().downcast::<Hammers>().ok().unwrap()
}
/// fieldHammers(battle, rt, pid): the hammer types carried by the player's operators on the field (cached ≤ 0.5 s)
fn field_hammers(b: &Battle, pid: &str) -> Vec<&'static str> {
    let f = b.ext.get("items:field").cloned().and_then(|f| f.downcast::<FieldCache>().ok()).unwrap();
    let mut m = f.borrow_mut();
    let c = m.entry(pid.to_string()).or_insert((f64::NEG_INFINITY, vec![]));
    if b.time - c.0 >= 0.5 - 1e-9 {
        c.0 = b.time; c.1.clear();
        for &a in &b.ally_units {
            if b.units[a].kind != Kind::Op || b.units[a].owner_id.as_deref() != Some(pid) || !on_field(b, a) { continue; }
            for id in &b.units[a].items { if let Some((t, _)) = hammer_info(b, &item_key_of(b, id)) { if !c.1.contains(&t) { c.1.push(t); } } }
        }
    }
    c.1.clone()
}
/// memberOf(battle, u, bondId)
fn member_of(b: &Battle, u: UId, bond: &str) -> bool {
    if b.units[u].kind != Kind::Op { return false; }
    if super::bonds::unit_bonds(b, u).iter().any(|x| x == bond) { return true; }
    super::bonds::is_member(b, u, bond) && super::bonds::bond_active(b, b.units[u].owner_id.as_deref().unwrap_or(""), bond)
}
fn hammer_mul(b: &Battle, u: UId, hs: &HammerSt, ty: &str) -> f64 {
    let own = hs.own.get(ty).copied().unwrap_or(0.0);
    let pid = b.units[u].owner_id.clone().unwrap_or_default();
    if hs.regulation && hs.steam > 0.0 { if own > 0.0 { return own; } return if field_hammers(b, &pid).contains(&ty) { 1.0 } else { 0.0 }; }
    let steam = if hs.steam > 0.0 && member_of(b, u, "victoriaShip") && field_hammers(b, &pid).contains(&ty) { 1.0 } else { 0.0 };
    own + steam
}
fn hammer_params(hs: &HammerSt, ty: &str) -> Option<Map<String, Value>> { hs.params.get(ty).cloned().or_else(|| hs.steam_p.clone()) }

fn hammer_refresh(b: &mut Battle, u: UId, hs: &Rc<std::cell::RefCell<HammerSt>>) {
    if !hs.borrow().scope { return; }
    let v = { let h = hs.borrow(); match hammer_params(&h, "aspd") { Some(p) => num(p.get("attack_speed"), 0.0) * hammer_mul(b, u, &h, "aspd"), None => 0.0 } };
    let mut atk = 0.0;
    { let h = hs.borrow();
      if h.regulation && h.steam > 0.0 && on_field(b, u) {
          let per = num(h.steam_p.as_ref().and_then(|p| p.get("atk_per_hammer")), 0.0);
          if per != 0.0 { let pid = b.units[u].owner_id.clone().unwrap_or_default(); atk = per * field_hammers(b, &pid).len() as f64 * h.steam; }
      } }
    { let mut h = hs.borrow_mut(); if v == h.aspd_cur && atk == h.atk_cur { return; } h.aspd_cur = v; h.atk_cur = atk; }
    let mut mods: Mods = vec![];
    if v != 0.0 { mods.push(("aspd".into(), v)); }
    if atk != 0.0 { mods.extend(super::bonds::direct_mods(atk, 0.0, 0.0)); }
    let tag = format!("item:hammer#{}", b.units[u].id);
    if v != 0.0 || atk != 0.0 { scope_stat(b, u, &tag, "aspd", Some(mods), |_| {}); } else { b.remove_buff_key(u, &format!("{}:aspd", tag)); }
}
/// holdsUndying(battle, u)
fn holds_undying(b: &mut Battle, u: UId) -> bool {
    let m = &b.units[u].mem;
    if let (Some(at), Some(until)) = (m.get("undyingAt").and_then(|x| x.as_u64()), m.get("undyingUntil").and_then(|x| x.as_f64())) { if b.time < until && at == b.units[u].deploy_seq { return true; } }
    b.units[u].s().flags.has("undying")
}

fn hammer_acquire(b: &mut Battle, u: UId) -> Rc<std::cell::RefCell<HammerSt>> {
    let all = hammers(b);
    let hs = all.borrow_mut().entry(u).or_insert_with(|| Rc::new(std::cell::RefCell::new(HammerSt::default()))).clone();
    if hs.borrow().scope { return hs; }
    if !b.ext.contains_key("items:undyingHook") {
        b.ext.insert("items:undyingHook", Rc::new(()));
        b.on("fatal", Rc::new(|bt: &mut Battle, c: &mut Ctx| {
            let x = match c.unit { Some(x) => x, None => return };
            if c.extra.get("prevented").and_then(|v| v.as_bool()) != Some(true) && holds_undying(bt, x) { c.extra.insert("prevented".into(), true.into()); }
        }), PRIO_UNDYING_HELD, Owner::None, false);
    }
    { let mut h = hs.borrow_mut(); h.scope = true; h.aspd_cur = 0.0; }
    { let hs = hs.clone(); b.every(0.5, Rc::new(move |bt: &mut Battle, _s| hammer_refresh(bt, u, &hs)), Owner::Unit(u), true); }
    { let hs = hs.clone(); // 灼燃: arts damage also deals burn = damage_scale × damage × m
      b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
          if c.source != Some(u) || c.extra.get("type").and_then(|x| x.as_str()) != Some("arts") || !(c.amount > 0.0) { return; }
          let d = match &c.info { Some(d) => d.clone(), None => return };
          let t = match c.target { Some(t) => t, None => return };
          if is_proc(&d.borrow()) || bt.units[t].side != Side::Enemy || !bt.has_hp(t) { return; }
          let (p, m) = { let h = hs.borrow(); (hammer_params(&h, "burn"), hammer_mul(bt, u, &h, "burn")) };
          let p = match p { Some(p) => p, None => return };
          if m > 0.0 { bt.deal_damage(Some(u), t, crate::sim::attack::DmgOpts { typ: "element".into(), element: Some("burn".into()), amount: c.amount * num(p.get("damage_scale"), 0.0) * m, tags: vec!["item".into(), "item:hammer_burn".into()], ..Default::default() }); }
      }), 0.0, Owner::Unit(u), false); }
    { let hs = hs.clone(); // 战栗: a ground-operator carrier's attack, prob × m ⇒ 战栗
      b.on("attack", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
          if c.attacker != Some(u) || !(bt.units[u].kind == Kind::Op && bt.units[u].def.op().position == "MELEE") { return; }
          let (p, m) = { let h = hs.borrow(); (hammer_params(&h, "tremble"), hammer_mul(bt, u, &h, "tremble")) };
          let p = match p { Some(p) => p, None => return };
          if !(m > 0.0) { return; }
          let pr = crate::jsmath::min(1.0, num(p.get("prob"), 0.0) * m);
          for t in c.targets.clone() {
              if bt.units[t].side == Side::Enemy && bt.units[t].alive && pr > 0.0 && (pr >= 1.0 || bt.rng.next() < pr) {
                  bt.apply_status(t, "tremble", crate::sim::status::StatusOpts { duration: Some(num(p.get("disarmed_duration"), 2.0)), source: Some(u), ..Default::default() });
              }
          }
      }), 0.0, Owner::Unit(u), false); }
    { let hs = hs.clone(); // 坚固: the first lethal hit of each deployment ⇒ 不死 for undeadable_duration × m s
      b.on("fatal", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
          if c.unit != Some(u) || c.extra.get("prevented").and_then(|v| v.as_bool()) == Some(true) { return; }
          let at = bt.units[u].deploy_seq;
          if hs.borrow().lock_at == Some(at) { return; }
          let (p, m) = { let h = hs.borrow(); (hammer_params(&h, "undying"), hammer_mul(bt, u, &h, "undying")) };
          let p = match p { Some(p) => p, None => return };
          if !(m > 0.0) { return; }
          hs.borrow_mut().lock_at = Some(at);
          let dur = num(p.get("undeadable_duration"), 8.0) * m;
          bt.units[u].mem.insert("undyingUntil".into(), (bt.time + dur).into());
          bt.units[u].mem.insert("undyingAt".into(), at.into());
          c.extra.insert("prevented".into(), true.into());
      }), PRIO_REVIVE, Owner::Unit(u), false); }
    { let hs = hs.clone(); // 电流: on damage palsy_prob × m ⇒ 1 麻痹
      b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
          if c.source != Some(u) || c.extra.get("type").and_then(|x| x.as_str()) == Some("element") || !(c.amount > 0.0) { return; }
          let d = match &c.info { Some(d) => d.clone(), None => return };
          if d.borrow().tags.iter().any(|t| t == "hpLoss") || is_proc(&d.borrow()) { return; }
          let t = match c.target { Some(t) => t, None => return };
          if bt.units[t].side != Side::Enemy || !bt.units[t].alive { return; }
          let (p, m) = { let h = hs.borrow(); (hammer_params(&h, "palsy"), hammer_mul(bt, u, &h, "palsy")) };
          let p = match p { Some(p) if p.get("palsy_prob").map(|x| !x.is_null()).unwrap_or(false) => p, _ => return };
          if !(m > 0.0) { return; }
          let pr = crate::jsmath::min(1.0, num(p.get("palsy_prob"), 0.0) * m);
          if pr > 0.0 && (pr >= 1.0 || bt.rng.next() < pr) { bt.apply_status(t, "palsy", crate::sim::status::StatusOpts { value: Some(1.0), source: Some(u), ..Default::default() }); }
      }), 0.0, Owner::Unit(u), false); }
    { let hs = hs.clone(); // hits on a 麻痹 target ignore def / res penetration
      b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
          let (t, d) = match (c.target, &c.info) { (Some(t), Some(d)) => (t, d.clone()), _ => return };
          if c.source != Some(u) || d.borrow().typ == "element" || is_proc(&d.borrow()) { return; }
          let (p, m) = { let h = hs.borrow(); (hammer_params(&h, "palsy"), hammer_mul(bt, u, &h, "palsy")) };
          let p = match p { Some(p) if p.get("palsy_prob").map(|x| !x.is_null()).unwrap_or(false) => p, _ => return };
          if !(m > 0.0) || bt.units[t].find_buff("palsy").is_none() { return; }
          let (dp, rp) = (num(p.get("def_penetrate"), 0.0), num(p.get("magic_resist_penetrate"), 0.0));
          let mut dm = d.borrow_mut();
          if dp != 0.0 { dm.def_ignore_pct = crate::jsmath::min(1.0, dm.def_ignore_pct + dp); }
          if rp != 0.0 { dm.res_ignore_pct = crate::jsmath::min(1.0, dm.res_ignore_pct + rp); }
      }), 0.0, Owner::Unit(u), false); }
    hs
}
