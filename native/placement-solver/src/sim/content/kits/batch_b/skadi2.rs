//! ops/chess_char_6_04-skadi2.js — 浊心斯卡蒂 (char_1012_skadi2, kit key chess_char_6_04_a): S3 潮涌，潮枯 (the default
//! spec: the trait pulse turns into true damage on her and her 海嗣' ranges, 鼓舞 for the allies there and a self drain);
//! trait (replaces the bard aura: 生命回复速度 over her ∪ the 海嗣' ranges, never 鼓舞 on herself, the 海嗣 as extra DEFAULT
//! trigger ranges); talents 远古血亲 (the 海嗣: no attack, a countdown life, its respawn) / 捕食习性 (+ module BAR-X
//! ATK); module 伤害减免 aura (shared/injury.js installInjuryAura).
use crate::sim::content::kits::chess3::{allies_in_grid, aura6, live};
use crate::sim::content::kits::{num, selected_skill_id};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::queries::TargetRule;
use crate::sim::skills::{SkillCtx, SkillSpec, TrigEntry};
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use serde_json::{json, Value};
use std::cell::Cell;
use std::rc::Rc;

const S1: &str = "skchr_skadi2_1";
const S2: &str = "skchr_skadi2_2";
const TOKEN: &str = "token_10017_skadi2_dedant";

/// isAbyssal(u): abyssalOf() (version data: the base list + 安哲拉) has its charId
fn is_abyssal(b: &Battle, u: UId) -> bool {
    const ABYSSAL: [&str; 6] = ["char_143_ghost", "char_263_skadi", "char_474_glady", "char_4145_ulpia", "char_1023_ghost2", "char_218_cuttle"];
    match &b.units[u].def { Def::Op(d) => d.char_id.as_deref().map(|c| ABYSSAL.contains(&c)).unwrap_or(false), _ => false }
}
fn is_tok(b: &Battle, t: UId, id: &str, owner: UId) -> bool { let x = &b.units[t]; x.kind == Kind::Token && x.def_id == id && x.owner_unit == Some(owner) }
/// tier6 bv(bb, key, d): the exact key, else the first key ending with `.key` / `]key`
fn bv(bb: &crate::sim::defs::Bb, key: &str, d: f64) -> f64 {
    if let Some(v) = bb.get(key).and_then(|x| x.as_f64()).filter(|x| x.is_finite()) { return v; }
    for (k, x) in bb {
        if k.ends_with(&format!(".{}", key)) || k.ends_with(&format!("]{}", key)) { if let Some(v) = x.as_f64().filter(|v| v.is_finite()) { return v; } }
    }
    d
}
/// tier6 num(v, d): a finite number only
fn num6(v: Option<&Value>, d: f64) -> f64 { v.and_then(|x| x.as_f64()).filter(|x| x.is_finite()).unwrap_or(d) }
/// parseN(text, /持续(\d+(?:\.\d+)?)秒/, d)
fn parse_duration(text: &str, d: f64) -> f64 {
    let mut i = 0;
    while let Some(p) = text[i..].find("持续") {
        let s0 = i + p + "持续".len();
        let rest = &text[s0..];
        let int: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !int.is_empty() {
            let mut n = int.clone();
            let after = &rest[int.len()..];
            if after.starts_with('.') { let frac: String = after[1..].chars().take_while(|c| c.is_ascii_digit()).collect(); if !frac.is_empty() { n = format!("{}.{}", int, frac); } }
            if rest[n.len()..].starts_with("秒") { return n.parse().unwrap_or(d); }
            // the fraction is optional: the integer alone may still be followed by 秒 (backtracking)
            if n != int && rest[int.len()..].starts_with("秒") { return int.parse().unwrap_or(d); }
        }
        i = s0;
    }
    d
}

/// seaborns(battle, unit): her 海嗣 on the field
fn seaborns(b: &Battle, unit: UId, tok: &str) -> Vec<UId> { b.ally_units.iter().copied().filter(|&t| is_tok(b, t, tok, unit) && live(b, t)).collect() }
/// covered(battle, unit, toks): the allies of her range ∪ the 海嗣' ranges, the 海嗣 left out
fn covered(b: &mut Battle, unit: UId, toks: &[UId]) -> Vec<UId> {
    let mut set: Vec<UId> = vec![];
    for a in allies_in_grid(b, unit) { if !set.contains(&a) { set.push(a); } }
    for &t in toks { for a in allies_in_grid(b, t) { if !set.contains(&a) { set.push(a); } } }
    set.retain(|a| !toks.contains(a));
    set
}
/// inCover(battle, unit, a)
fn in_cover(b: &Battle, unit: UId, a: UId, tok: &str) -> bool {
    let k = b.units[a].tile_r * COLS + b.units[a].tile_c;
    if b.units[unit].range_keys.contains(&k) { return true; }
    seaborns(b, unit, tok).into_iter().any(|t| b.units[t].range_keys.contains(&k))
}
/// inspire(battle, target, val, src, stat): 鼓舞 after the target's own multipliers (flat compensated), strongest source wins
fn inspire(b: &mut Battle, target: UId, val: f64, src: UId, def_stat: bool) {
    if !(val > 0.0) || !live(b, target) || crate::jsv::truthy(b.units[target].mem.get("noInspire")) { return; }
    let key = if def_stat { "inspire:def" } else { "inspire" };
    let sid = b.units[src].id as f64;
    if let Some(cur) = b.units[target].find_buff(key) {
        let c = cur.borrow();
        let (cs, cv) = (c.data.get("src").and_then(|x| x.as_f64()), c.data.get("val").and_then(|x| x.as_f64()));
        if !c.data.is_empty() && cs != Some(sid) && cv.map(|v| v > val).unwrap_or(false) && c.time_left > 0.1 { return; }
    }
    let others: Vec<BuffRef> = b.units[target].buffs.iter().filter(|x| x.borrow().key != key).cloned().collect();
    let ag = aggregate_mods(&others);
    let f = if def_stat { crate::jsmath::max(0.0, 1.0 + ag.a("defPct")) * ag.m("defMul") } else { crate::jsmath::max(0.0, 1.0 + ag.a("atkPct")) * ag.m("atkMul") };
    let flat = if f > 1e-6 { val / f } else { val };
    let mut bs = BuffSpec::new(key); bs.mods = Some(vec![((if def_stat { "defFlat" } else { "atkFlat" }).into(), flat)]); bs.duration = Some(0.75); bs.refresh = Some(Refresh::Replace);
    bs.source = Some(src); bs.visible = true; bs.data.insert("src".into(), json!(sid)); bs.data.insert("val".into(), json!(val));
    b.add_buff(target, bs);
}
fn is_inspire(x: &Buff) -> bool { x.key == "inspire" || x.status.as_deref() == Some("inspire") || x.key.starts_with("inspire:") || x.key.ends_with(":inspire") }

/// shared/injury.js installInjuryAura(battle, source, { key, covers, effect }) over battle.allyUnits
pub fn install_injury_aura(b: &mut Battle, source: UId, key: String, covers: Rc<dyn Fn(&mut Battle, UId) -> bool>, effect: BuffSpec) {
    let sync: Rc<dyn Fn(&mut Battle, UId)> = { let key = key.clone(); Rc::new(move |bt: &mut Battle, target: UId| {
        let held = bt.units[target].find_buff(&key);
        if covers(bt, target) {
            if held.is_none() { let mut bs = effect.clone(); bs.key = key.clone(); bs.source = Some(source); bt.add_buff(target, bs); }
        } else if let Some(h) = held { bt.remove_buff(target, &h); }
    }) };
    let sync_all: Rc<dyn Fn(&mut Battle)> = { let sync = sync.clone(); Rc::new(move |bt: &mut Battle| { for t in bt.ally_units.clone() { sync(bt, t); } }) };
    for ev in ["deploy", "death", "tick"] { let s = sync_all.clone(); b.on(ev, Rc::new(move |bt: &mut Battle, _c: &mut Ctx| s(bt)), 0.0, Owner::Unit(source), false); }
    for ev in ["skillStart", "skillEnd"] { let s = sync_all.clone(); b.on(ev, Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(source) { s(bt); } }), 0.0, Owner::Unit(source), false); }
    { let sync = sync.clone(); b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if let Some(t) = c.target { sync(bt, t); } }), 0.0, Owner::Unit(source), false); }
    sync_all(b);
}

pub fn skadi2(b: &mut Battle, u: UId) -> Kit {
    let def = b.units[u].def.op_rc();
    let chess = def.raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() == Some(S1) || sid.as_deref() == Some(S2) { todo!("skadi2 skill {:?}", sid); }
    // bb: the selected skill's blackboard (the def's)
    let bb = def.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default();
    let t1 = def.talents.get(1).map(|t| t.bb.clone()).unwrap_or_default();
    let tdesc0 = def.talents.first().map(|t| t.description.clone()).unwrap_or_default();
    // moduleBb (tier6): the index −1 talents, the first occurrence of a key wins
    let mut md = serde_json::Map::new();
    for t in chess.get("talents").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
        if t.get("index").and_then(|x| x.as_i64()) != Some(-1) { continue; }
        if let Some(o) = t.get("bb").and_then(|x| x.as_object()) { for (k, v) in o { if !md.contains_key(k) { md.insert(k.clone(), v.clone()); } } }
    }
    let tb = def.trait_bb.clone();
    // onDefaultSkill(chess)
    let is_def = { let d = chess.get("skills").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|s| s.get("isDefault").and_then(|x| x.as_bool()) == Some(true)).cloned());
        match d { None => true, Some(d) => chess.get("skill").filter(|x| !x.is_null()).map(|s| d.get("skillId") == s.get("skillId")).unwrap_or(true) } };
    let tok: Rc<str> = def.talents.first().and_then(|t| t.token_key.clone()).filter(|s| !s.is_empty())
        .or_else(|| chess.get("tokens").and_then(|x| x.as_array()).and_then(|a| a.first()).and_then(|x| x.as_str()).map(|s| s.to_string()))
        .unwrap_or_else(|| TOKEN.to_string()).into();
    let aura_ratio = num6(tb.get("attack@atk_to_hp_recovery_ratio"), 0.1);
    let skill_ratio = num6(bb.get("attack@atk_to_hp_recovery_ratio"), aura_ratio);
    let skill = Some(Rc::new(SkillSpec { kind: Some("duration".into()), on_start: Some(Rc::new(|_bt: &mut Battle, _c: &mut SkillCtx| {})), ..Default::default() }));
    let skill = crate::sim::content::kits::select_spec(b, u, skill.map(|s| (*s).clone()), vec![]);
    let (s3_atk, s3_scale, s3_hp) = (num6(bb.get("atk"), 0.0), num6(bb.get("atk_scale"), 0.0), num6(bb.get("hp_ratio"), 0.0));
    let tk_trait = tok.clone();
    let trait_install: Rc<dyn Fn(&mut Battle, UId)> = Rc::new(move |bt: &mut Battle, unit: UId| {
        let tok = tk_trait.clone();
        bt.units[unit].mem.insert("noInspire".into(), json!(true));
        if bt.units[unit].skill.is_some() {
            let tk = tok.clone();
            bt.skill_add_trigger_range(unit, Rc::new(move |b2: &mut Battle, x: UId| seaborns(b2, x, &tk).into_iter().map(TrigEntry::Unit).collect()), false);
        }
        let n = Rc::new(Cell::new(0u64));
        bt.every(0.5, Rc::new(move |b2: &mut Battle, _s: &SchedRef| {
            if !live(b2, unit) { return; }
            let mut i = b2.units[unit].buffs.len();
            while i > 0 { i -= 1; if i >= b2.units[unit].buffs.len() { continue; } let bf = b2.units[unit].buffs[i].clone(); if is_inspire(&bf.borrow()) { b2.remove_buff(unit, &bf); } }
            n.set(n.get() + 1);
            let toks = seaborns(b2, unit, &tok);
            let allies = covered(b2, unit, &toks);
            let on = b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false);
            if on && is_def {
                // 特性变为: the tide replaces the 吟游者 regen at once (the last trait:bard buff would keep ticking, issue #975)
                let regen_key = format!("trait:bard:{}", b2.units[unit].id);
                let mut __ai = 0usize; while __ai < b2.ally_units.len() { let a = b2.ally_units[__ai]; __ai += 1;
                    if let Some(bf) = b2.units[a].find_buff(&regen_key) { b2.remove_buff(a, &bf); }
                }
                let val = b2.units[unit].s().atk * s3_atk;
                for &a in &allies { if a != unit { inspire(b2, a, val, unit, false); } }
                if n.get() % 2 == 0 {
                    let dmg = b2.units[unit].s().atk * s3_scale;
                    if dmg > 0.0 {
                        let mut srcs = vec![unit]; srcs.extend(toks.iter().copied());
                        for src in srcs {
                            let keys = b2.units[src].range_keys.clone();
                            for e in b2.enemies_in_keys(&keys, Some(src), Some(TargetRule { can_hit_fly: true, ..Default::default() })) {
                                b2.deal_damage(Some(unit), e, crate::sim::attack::DmgOpts { amount: dmg, typ: "true".into(), is_skill: true, tags: vec!["skill".into(), "tide".into()], ..Default::default() });
                            }
                        }
                    }
                    let loss = b2.units[unit].s().max_hp * s3_hp;
                    // ordinary 流失: the tick that reaches 0 knocks her out (no 1 HP floor, issue #975)
                    if loss > 0.0 { b2.deal_hp_lose(unit, loss, Some(unit), vec![], false); }
                }
                return;
            }
            if on && sid_s2(b2, unit) { todo!("skadi2 S2 inspire"); }
            let ar = b2.units[unit].profile.as_ref().and_then(|p| p.extra.get("auraRatio").and_then(|x| x.as_f64())).filter(|x| x.is_finite()).unwrap_or(aura_ratio);
            let v = b2.units[unit].s().atk * if on { skill_ratio } else { ar };
            for a in allies { crate::sim::professions::bard_regen(b2, unit, a, v, 0.75); }
        }), Owner::Unit(unit), false);
    });
    let fl = -num6(md.get("damage_resistance"), 0.0);
    let (a1, a2, d1, sp) = {
        let a1 = num6(t1.get("skadi2_e_003_t_2[atk][1].atk"), bv(&t1, "skadi2_t_2[atk][1].atk", 0.0));
        let a2 = num6(t1.get("skadi2_e_003_t_2[atk][2].atk"), bv(&t1, "skadi2_t_2[atk][2].atk", a1));
        (a1, a2, num6(t1.get("skadi2_e_003_t_2[def].def"), 0.0), num6(t1.get("sp"), 0.0))
    };
    let (m_cnt, m_atk) = (num6(md.get("cnt"), f64::INFINITY), num6(md.get("atk"), 0.0));
    let (tk0, tk1, tk2) = (tok.clone(), tok.clone(), tok.clone());
    let _ = num;
    Kit {
        skill,
        trait_: Some(ProfileOv { install: Some(trait_install), ..Default::default() }),
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 远古血亲: the 海嗣 — an inert range extension with a limited life
                let tok = tk0.clone();
                let tdesc0 = tdesc0.clone();
                bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let t = match c.unit { Some(t) if is_tok(b2, t, &tok, unit) => t, _ => return };
                    if b2.units[t].profile.is_some() { let mut p = (**b2.units[t].profile.as_ref().unwrap()).clone(); p.no_attack = true; b2.units[t].profile = Some(Rc::new(p)); }
                    let td = b2.units[t].def.op().talents.first().and_then(|x| x.bb.get("duration").cloned());
                    let dur = num6(td.as_ref(), parse_duration(&tdesc0, 25.0));
                    let (seq, r, cc) = (b2.units[t].deploy_seq, b2.units[t].tile_r, b2.units[t].tile_c);
                    crate::sim::content::tokens::start_countdown(b2, t, dur);
                    let tok2 = tok.clone();
                    b2.after(dur, Rc::new(move |b3: &mut Battle, _s: &SchedRef| {
                        if !b3.units[t].alive || b3.units[t].deploy_seq != seq { return; }
                        b3.retreat(t, "expired", true, false);
                        let wait = { let v = b3.units[t].base.respawn_time; if v.is_finite() { v } else { 30.0 } };
                        let cost = { let v = b3.units[t].base.cost; if v.is_finite() { v } else { 0.0 } };
                        let tries = Rc::new(Cell::new(0u32));
                        respawn_try(b3, unit, tok2.clone(), r, cc, cost, tries, wait);
                    }), Owner::Unit(t), false);
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 捕食习性 + module ATK
                let tok = tk1.clone();
                aura6(bt, unit, 0.5, Rc::new(move |b2: &mut Battle| {
                    let toks = seaborns(b2, unit, &tok);
                    let ops: Vec<UId> = covered(b2, unit, &toks).into_iter().filter(|&a| a != unit && b2.units[a].kind == Kind::Op).collect();
                    let val = if ops.iter().any(|&a| is_abyssal(b2, a)) { a2 } else if !ops.is_empty() { a1 } else { 0.0 };
                    let own = allies_in_grid(b2, unit).into_iter().filter(|&a| a != unit && b2.units[a].kind == Kind::Op).count() as f64;
                    let total = val + if own >= m_cnt { m_atk } else { 0.0 };
                    let dpct = if !ops.is_empty() { d1 } else { 0.0 };
                    if total > 0.0 || dpct > 0.0 {
                        let mut bs = BuffSpec::new("skadi2:predator"); bs.mods = Some(vec![("atkPct".into(), total), ("defPct".into(), dpct)]); bs.duration = Some(0.75); bs.refresh = Some(Refresh::Replace);
                        b2.add_buff(unit, bs);
                    }
                }));
                if sp > 0.0 {
                    let tok = tk2.clone();
                    bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                        let d = match c.unit { Some(d) => d, None => return };
                        if d == unit || b2.units[d].kind != Kind::Op || b2.units[d].side != Side::Ally || !live(b2, unit) || b2.units[unit].skill.is_none() { return; }
                        if in_cover(b2, unit, d, &tok) { b2.skill_gain_sp(unit, sp, "talent", false, false); }
                    }), 0.0, Owner::Unit(unit), false);
                }
            }),
        ],
        install: Some({ let tok = tok.clone(); Rc::new(move |bt: &mut Battle, unit: UId| {
            if bt.units[unit].skill.as_ref().map(|s| s.id == S1).unwrap_or(false) { todo!("skadi2 S1 damage transfer (reserveTransfer)"); }
            if fl > 0.0 {
                let tok = tok.clone();
                let mut eff = BuffSpec::new(""); eff.damage_reduction = Some(json!({ "phys": fl, "arts": fl })); eff.reduction_group = Some("skadi2:reduction".into());
                let key = format!("skadi2:reduction:{}", bt.units[unit].id);
                install_injury_aura(bt, unit, key, Rc::new(move |b2: &mut Battle, target: UId| {
                    b2.units[target].side == Side::Ally && b2.units[target].kind != Kind::Device && live(b2, target) && live(b2, unit)
                        && b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) && in_cover(b2, unit, target, &tok)
                }), eff);
            }
        }) }),
        ..Default::default()
    }
}
fn sid_s2(b: &Battle, u: UId) -> bool { b.units[u].def.op().raw.get("skill").and_then(|s| s.get("skillId")).and_then(|x| x.as_str()).or(b.units[u].def.op().skill.as_ref().map(|s| s.id.as_str())) == Some(S2) }

/// the 海嗣's respawn after its life ran out: its cost paid on its tile while she stands, else a try every second
fn respawn_try(b: &mut Battle, unit: UId, tok: Rc<str>, r: i32, c: i32, cost: f64, tries: Rc<Cell<u32>>, delay: f64) {
    b.after(delay, Rc::new(move |b2: &mut Battle, _s: &SchedRef| {
        if b2.finished { return; }
        let n = tries.get(); tries.set(n + 1);
        if n > 300 { return; }
        let oid = b2.units[unit].owner_id.clone();
        let pi = b2.player_index(oid.as_deref());
        let busy = { let k = r * COLS + c; k >= 0 && (k as usize) < b2.occ.len() && b2.occ[k as usize].map(|x| b2.units[x].alive).unwrap_or(false) };
        if !live(b2, unit) || pi.is_none() || b2.players[pi.unwrap()].dp + 1e-9 < cost || busy { respawn_try(b2, unit, tok.clone(), r, c, cost, tries.clone(), 1.0); return; }
        b2.add_dp(oid.as_deref(), -cost);
        if b2.spawn_token(unit, &tok, r, c, None).is_none() { b2.add_dp(oid.as_deref(), cost); respawn_try(b2, unit, tok.clone(), r, c, cost, tries.clone(), 1.0); }
    }), Owner::Unit(unit), false);
}
