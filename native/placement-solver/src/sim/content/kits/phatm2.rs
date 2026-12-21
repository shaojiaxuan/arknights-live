//! kits/ops/op-phatm2.js — 酒神 (char_1042_phatm2), 自选 6★ 巫役: S3 空剧场 (+ 迷狂牢笼 cages), T1 形为心役 (神经损伤 on hit +
//! splash), T2 堕梦 (ASPD cut in a 神经损伤 burst, 神经损伤 on an enemy's attack start), RIT-X (×elite element damage), S1's
//! root amplifier (battle-wide), the kit of her placed 本能的召唤 piece (callKit). S1 / S2 are todo.
use super::{num, rec_bb, skill_rec, grid_of};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::{json, Value};
use std::rc::Rc;

const S1: &str = "skchr_phatm2_1";
const S2: &str = "skchr_phatm2_2";
const S3: &str = "skchr_phatm2_3";
const CALL: &str = "token_10054_phatm2_encdool";
const CAGE: &str = "token_10055_phatm2_mndclv";
const UNMOVE: &str = "phatm2:unmove";
const DREAM: &str = "phatm2:dream";
/// the client's trigger period of her field / range effects; the S3 cage time after the skill
const IV: f64 = 0.1;
const HOLD: f64 = IV + 0.05;
const CAGE_AFTER: f64 = 30.0;

fn up(b: &Battle, u: UId) -> bool { b.units[u].alive && b.units[u].deployed }
fn skill_on(b: &Battle, u: UId, id: &str) -> bool { b.units[u].skill.as_ref().map(|s| s.id == id && s.active).unwrap_or(false) }
fn in_range(b: &Battle, e: UId, unit: UId) -> bool { super::body_in_range(b, e, &b.units[unit].range_keys) }
/// tier6 isElite(e)
fn is_elite(b: &Battle, e: UId) -> bool { let x = &b.units[e]; x.is_boss || matches!(&x.def, Def::Enemy(d) if d.rank == "ELITE" || d.rank == "BOSS") }
/// tier6 elementDmg(battle, src, tgt, el, amount, tags)
fn element_dmg(b: &mut Battle, src: UId, t: UId, el: &str, amount: f64, tags: &[&str]) -> f64 {
    if !(amount > 0.0) || !b.has_hp(t) { return 0.0; }
    b.deal_damage(Some(src), t, crate::sim::attack::DmgOpts { typ: "element".into(), element: Some(el.into()), amount, tags: tags.iter().map(|x| x.to_string()).collect(), ..Default::default() })
}
fn cages_of(b: &Battle, owner: UId) -> Vec<UId> { b.ally_units.iter().copied().filter(|&t| b.units[t].kind == Kind::Token && b.units[t].def_id == CAGE && b.units[t].owner_unit == Some(owner) && b.units[t].alive).collect() }
fn calls_of(b: &Battle, owner: UId) -> Vec<UId> { b.ally_units.iter().copied().filter(|&t| b.units[t].kind == Kind::Token && b.units[t].def_id == CALL && b.units[t].owner_unit == Some(owner)).collect() }

/// cageBlock(battle, cage): a 牢笼 blocks every unblocked enemy on its tile; full HP, block count = their weight
fn cage_block(b: &mut Battle, cage: UId) -> usize {
    let mut added = 0;
    let mut __li = 0usize; while __li < b.enemies.len() { let e = b.enemies[__li]; __li += 1;
        let (r, c) = (crate::jsmath::round(b.units[e].y) as i32, crate::jsmath::round(b.units[e].x) as i32);
        if !b.units[e].alive || b.units[e].hidden || b.units[e].blocked_by.is_some() || r != b.units[cage].tile_r || c != b.units[cage].tile_c { continue; }
        let f = b.units[e].s().flags;
        if f.has("unblockable") || f.has("levitate") || f.has("fear") || f.has("sleep") { continue; }
        b.units[e].blocked_by = Some(cage);
        b.units[cage].blocking.push(e);
        b.units[e].moving = false;
        added += 1;
        if b.has_hook("blocked") { let mut cx = Ctx { unit: Some(cage), enemy: Some(e), ..Default::default() }; cx.extra.insert("blocker".into(), (cage as u64).into()); b.emit("blocked", &mut cx); }
    }
    if added > 0 {
        let w: f64 = b.units[cage].blocking.iter().map(|&e| b.units[e].block_weight).sum();
        let mut bs = BuffSpec::new("cage:block"); bs.mods = Some(vec![("blockCnt".into(), w)]); bs.persist = true; bs.allow_dead = true; b.add_buff(cage, bs);
        let mh = b.units[cage].s().max_hp; b.units[cage].hp = mh;
    }
    added
}

/// 迷狂牢笼's kit
fn cage_kit() -> Kit {
    let install: crate::sim::content::InstallFn = Rc::new(|bt: &mut Battle, cage: UId| {
        let mut bs = BuffSpec::new("trait:cage"); bs.flags = Some(Flags::of(&["isolated", "noHeal", "camou", "noNewBlock"])); bs.persist = true; bs.allow_dead = true; bt.add_buff(cage, bs);
        bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.target == Some(cage) && c.source.map(|s| !b2.units[cage].blocking.contains(&s)).unwrap_or(true) { if let Some(d) = &c.info { d.borrow_mut().cancel = true; } }
        }), 1000.0, Owner::Unit(cage), false);
        bt.on("hpDamage", Rc::new(move |_b2: &mut Battle, c: &mut Ctx| { if c.target == Some(cage) && c.amount > 1.0 { c.amount = 1.0; } }), 0.0, Owner::Unit(cage), false);
        bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
            if !up(b2, cage) { return; }
            let until = b2.units[cage].mem.get("cageUntil").and_then(|x| x.as_f64());
            if b2.units[cage].blocking.is_empty() || until.map(|u| b2.time + 1e-9 >= u).unwrap_or(false) { b2.retreat(cage, "expired", true, false); }
        }), 0.0, Owner::Unit(cage), false);
    });
    Kit { skill: None, talents: vec![], install: Some(install), trait_: Some(ProfileOv { no_attack: Some(true), ..Default::default() }), generic: false, from_tokens: false }
}

/// cageAt(battle, owner, e, refresh): a 牢笼 on the enemy's ground tile, or the one there refreshed
fn cage_at(b: &mut Battle, owner: UId, e: UId, refresh: bool) -> Option<UId> {
    let (r, c) = (crate::jsmath::round(b.units[e].y) as i32, crate::jsmath::round(b.units[e].x) as i32);
    if !b.grid.in_rect(r, c) { return None; }
    let there = b.ally_units.iter().copied().find(|&t| { let x = &b.units[t]; x.alive && x.deployed && x.kind == Kind::Token && x.def_id == CAGE && x.tile_r == r && x.tile_c == c });
    if let Some(t) = there { if refresh { cage_block(b, t); } return Some(t); }
    if !b.grid.is_low(r, c) || b.unit_at(r, c).is_some() { return None; }
    let cage = b.spawn_token(owner, CAGE, r, c, Some(cage_kit()))?;
    if !skill_on(b, owner, S3) { let t = b.time + CAGE_AFTER; b.units[cage].mem.insert("cageUntil".into(), json!(t)); }
    cage_block(b, cage);
    Some(cage)
}

/// 本能的召唤 numbers the token records may lack (PRTS: 10 s, 0.4); its area without a grid: x-1 (the 13-tile diamond)
const CALL_LIFE: f64 = 10.0;
const CALL_ARRIVE: f64 = 0.4;
const X1: [(f64, f64); 13] = [(2.0, 0.0), (1.0, -1.0), (1.0, 0.0), (1.0, 1.0), (0.0, -2.0), (0.0, -1.0), (0.0, 0.0), (0.0, 1.0), (0.0, 2.0), (-1.0, -1.0), (-1.0, 0.0), (-1.0, 1.0), (-2.0, 0.0)];
/// selection profile of her effects on enemies: ground and air
fn any_rule() -> crate::sim::queries::TargetRule { crate::sim::queries::TargetRule { can_hit_fly: true, ..Default::default() } }
fn keys_at(b: &Battle, grid: &[(f64, f64)], u: UId) -> Vec<i32> { let x = &b.units[u]; crate::sim::queries::absolute_range_keys(grid, x.tile_r, x.tile_c, x.dir, 0.0) }
/// fixedNeural(battle, src, e, amount, sourceless): 神经损伤 that ignores the target's 损伤抵抗 (the share taken off added back)
fn fixed_neural(b: &mut Battle, src: UId, e: UId, amount: f64, sourceless: bool) -> f64 {
    if !(amount > 0.0) || !b.has_hp(e) { return 0.0; }
    let res = match &b.units[e].def { Def::Enemy(d) => d.ep_resistance, _ => 0.0 };
    let res = crate::jsmath::min(1.0, crate::jsmath::max(0.0, if res.is_nan() { 0.0 } else { res } / 100.0));
    let k = crate::jsmath::max(crate::sim::attack::MIN_DAMAGE_RATIO, 1.0 - res);
    b.deal_damage(Some(src), e, crate::sim::attack::DmgOpts { typ: "element".into(), element: Some("neural".into()), amount: amount / k, sourceless, tags: vec!["skill".into(), "phatm2:fixed".into()], ..Default::default() })
}
/// withdrawCalls(battle, unit): her S2's end or her leaving — the 本能的召唤 in stock is gone, the one on the field leaves
fn withdraw_calls(b: &mut Battle, unit: UId) {
    if let Some(m) = b.units[unit].mem.get_mut("summonStock").and_then(|m| m.as_object_mut()) { m.insert(CALL.into(), 0.into()); }
    for t in calls_of(b, unit) { if b.units[t].alive { b.retreat(t, "expired", true, false); } }
}
/// callKit(t, owner, b2): 本能的召唤 (the skill-summon piece of her S2) — untargetable, no attack; lures up to max_target
/// enemies of its x-1 to its tile, leaves after its life or when one arrives; leaving: 停顿 + damage over time around it
fn call_kit(b: &Battle, t: UId, owner: UId, b2: &Value) -> Kit {
    let def = b.units[t].def.op_rc();
    let sb = def.skill.as_ref().map(|s| Value::Object(s.bb.clone())).unwrap_or(Value::Null);
    let pick = { let (sb, b2) = (sb.clone(), b2.clone()); move |k: &str, d: f64| num(sb.get(k), num(b2.get(k), d)) };
    let life = num(def.talents.iter().find(|x| x.bb.get("duration").map(|v| !v.is_null()).unwrap_or(false)).and_then(|x| x.bb.get("duration")), pick("interval", CALL_LIFE));
    let cap = crate::jsmath::max(1.0, pick("max_target", 4.0).floor()) as usize;
    let arrive = pick("ability_range_radius", CALL_ARRIVE);
    let grid: Vec<(f64, f64)> = if def.range_grid.is_empty() { X1.to_vec() } else { def.range_grid.clone() };
    let (slow, dur, iv) = (pick("sluggish", 6.0), pick("buff_time", 6.0), crate::jsmath::max(0.1, pick("interval_damage", 0.5)));
    let (ep, scale) = (pick("ep_damage_ratio_token", 0.0), pick("atk_scale", 1.0));
    let install: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, tok: UId| {
        // (lured, endAt, atk)
        let st: Rc<std::cell::RefCell<(Vec<UId>, f64, f64)>> = Rc::new(std::cell::RefCell::new((vec![], 0.0, 0.0)));
        let mine = move |b: &Battle, e: UId| -> Option<crate::sim::BuffRef> { b.units[e].find_buff("attract").filter(|a| a.borrow().source == Some(tok)) };
        { let st = st.clone();
          bt.on("deploy", Rc::new(move |b3: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(tok) { return; }
            let atk = b3.units[owner].s().atk; // 缓存攻击力
            *st.borrow_mut() = (vec![], b3.time + life, atk);
            crate::sim::content::tokens::start_countdown(b3, tok, life);
            let seq = b3.units[tok].deploy_seq;
            b3.after(life, Rc::new(move |b4: &mut Battle, _h: &crate::sim::hooks::SchedRef| { if b4.units[tok].alive && b4.units[tok].deploy_seq == seq { b4.retreat(tok, "expired", true, false); } }), Owner::Unit(tok), false);
          }), 0.0, Owner::Unit(tok), false); }
        // 诱导 the enemies entering its x-1 (every IV s, at most `cap` in all)
        { let (st, grid) = (st.clone(), grid.clone());
          bt.every(IV, Rc::new(move |b3: &mut Battle, _s: &crate::sim::hooks::SchedRef| {
            if !up(b3, tok) || st.borrow().0.len() >= cap { return; }
            let keys = keys_at(b3, &grid, tok);
            let (tr, tc, tx, ty) = (b3.units[tok].tile_r, b3.units[tok].tile_c, b3.units[tok].x, b3.units[tok].y);
            let lured = st.borrow().0.clone();
            let mut cands: Vec<UId> = vec![];
            for e in b3.enemies_in_keys(&keys, Some(tok), Some(any_rule())) {
                if lured.contains(&e) || b3.units[e].s().flags.has("attract") { continue; }
                let x = &b3.units[e];
                if x.motion == "FLY" || b3.grid.waypoints(crate::jsmath::round(x.y) as i32, crate::jsmath::round(x.x) as i32, tr, tc, false).is_some() { cands.push(e); }
            }
            cands.sort_by(|&a, &c| {
                let el = (is_elite(b3, c) as i32) - (is_elite(b3, a) as i32);
                if el != 0 { return el.cmp(&0); }
                let d = crate::detmath::hypot(b3.units[a].x - tx, b3.units[a].y - ty) - crate::detmath::hypot(b3.units[c].x - tx, b3.units[c].y - ty);
                if d != 0.0 && !d.is_nan() { return if d < 0.0 { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater }; }
                b3.units[a].spawn_seq.cmp(&b3.units[c].spawn_seq)
            });
            for e in cands {
                if st.borrow().0.len() >= cap { break; }
                let left = crate::jsmath::max(0.05, st.borrow().1 - b3.time);
                if b3.apply_status(e, "attract", crate::sim::status::StatusOpts { duration: Some(left), source: Some(tok), point: Some(json!([tr, tc])), ..Default::default() }) { st.borrow_mut().0.push(e); }
            }
          }), Owner::Unit(tok), false); }
        // the first lured enemy within `arrive` of it: it leaves
        { let st = st.clone();
          bt.on("tick", Rc::new(move |b3: &mut Battle, _c: &mut Ctx| {
            if !up(b3, tok) { return; }
            let (tx, ty) = (b3.units[tok].x, b3.units[tok].y);
            let hit = st.borrow().0.iter().any(|&e| b3.units[e].alive && mine(b3, e).is_some() && crate::detmath::hypot(b3.units[e].x - tx, b3.units[e].y - ty) <= arrive + 1e-9);
            if hit { b3.retreat(tok, "expired", true, false); }
          }), 0.0, Owner::Unit(tok), false); }
        // leaving (any reason): 停顿 + the damage over time on every selectable enemy of its x-1; the 诱导 ends
        { let (st, grid) = (st.clone(), grid.clone());
          bt.on("death", Rc::new(move |b3: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(tok) || b3.finished { return; }
            let lured = std::mem::take(&mut st.borrow_mut().0);
            for e in lured { let a = if b3.units[e].alive { mine(b3, e) } else { None }; if let Some(a) = a { b3.remove_buff(e, &a); } }
            let keys = keys_at(b3, &grid, tok);
            let a0 = st.borrow().2;
            let key = format!("phatm2:delirium#{}", b3.units[owner].id);
            for e in b3.enemies_in_keys(&keys, Some(tok), Some(any_rule())) {
                if slow > 0.0 { b3.apply_status(e, "sluggish", crate::sim::status::StatusOpts { duration: Some(slow), source: Some(owner), ..Default::default() }); }
                let mut bs = BuffSpec::new(&key); bs.duration = Some(dur); bs.source = Some(owner); bs.tags = vec!["skill".into()]; bs.data.insert("next".into(), json!(b3.time + IV));
                bs.on_tick = Some(Rc::new(move |b4: &mut Battle, tgt: UId, buff: &crate::sim::BuffRef, _dt: f64| {
                    let next = buff.borrow().data.get("next").and_then(|x| x.as_f64()).unwrap_or(0.0);
                    if b4.time + 1e-9 < next { return; }
                    { let mut bf = buff.borrow_mut(); bf.data = serde_json::Map::new(); bf.data.insert("next".into(), json!(next + iv)); }
                    let gone = !b4.units[owner].alive;
                    fixed_neural(b4, owner, tgt, a0 * ep, gone);
                    if b4.units[tgt].alive {
                        b4.deal_damage(Some(owner), tgt, crate::sim::attack::DmgOpts { amount: a0 * scale, typ: "arts".into(), can_dodge: Some(false), is_skill: true, sourceless: gone,
                            tags: vec!["skill".into(), "dot".into(), "phatm2:delirium".into()], ..Default::default() });
                    }
                }));
                b3.add_buff(e, bs);
            }
          }), 10.0, Owner::Unit(tok), false); }
        // "退场时返还1个可部署的本能的召唤": while her S2 runs it comes back after its own redeploy time
        bt.on("death", Rc::new(move |b3: &mut Battle, c: &mut Ctx| {
            if c.unit == Some(tok) && !b3.finished && skill_on(b3, owner, S2) && up(b3, owner) { crate::sim::content::tokens::release_skill_summon(b3, owner, CALL, 1.0); }
        }), -20.0, Owner::Unit(tok), false);
    });
    Kit { skill: None, talents: vec![], install: Some(install), trait_: Some(ProfileOv { no_attack: Some(true), ..Default::default() }), generic: false, from_tokens: false }
}

pub fn phatm2(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let sid = super::selected_skill_id(b, u);
    if sid.as_deref() != Some(S3) { todo!("phatm2 skill {:?}", sid); }
    let tb = super::trait_bb(&chess);
    let (t1, t2) = (super::talent_bb(&chess, 0), super::talent_bb(&chess, 1));
    let s3rec = skill_rec(&chess, S3);
    let (b2, b3) = (rec_bb(skill_rec(&chess, S2).as_ref()), rec_bb(s3rec.as_ref()));
    let elite_scale = num(tb.get("ep_damage_scale"), 1.0);
    let (main_ratio, splash_ratio) = (num(t1.get("attack@ep_damage_ratio"), 0.0), num(t1.get("ep_damage_ratio"), 0.0));
    let splash_r = num(t1.get("range_radius"), 1.3);
    let s2_r = num(b2.get("talent@range_radius"), splash_r);
    let (dream_aspd, dream_value) = (num(t2.get("attack_speed"), 0.0).abs(), num(t2.get("value"), 0.0));
    let (s3_ratio, s3_iv) = (num(b3.get("ep_damage_ratio"), 0.0), crate::jsmath::max(0.1, num(b3.get("interval"), 1.0)));
    let (s3_recover, s3_after) = (num(b3.get("talent@ep_break_recover_speed"), 0.0), num(b3.get("phatm2_s_3[token_cooldown].interval"), CAGE_AFTER));
    let dot_key = |b: &Battle, u: UId| format!("phatm2:s3dot#{}", b.units[u].id);
    // T1's splash around `t`: every other selectable enemy within the radius (中点判定)
    let splash = Rc::new(move |bt: &mut Battle, unit: UId, t: UId, r: f64| {
        if !(splash_ratio > 0.0) { return; }
        let (x, y) = (bt.units[t].x, bt.units[t].y);
        for e in bt.foes_in_radius(x, y, r, true) { if e != t { let atk = bt.units[unit].s().atk; element_dmg(bt, unit, e, "neural", atk * splash_ratio, &["talent"]); } }
    });
    let (sp1, sp2) = (splash.clone(), splash.clone());
    let s3 = SkillSpec {
        kind: Some("duration".into()),
        mods: Some(vec![("atkPct".into(), num(b3.get("atk"), 0.0))]),
        targeting: Some(Targeting { range_grid: grid_of(s3rec.as_ref()), priority: Some("notBurst".into()), ..Default::default() }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            for cg in cages_of(bt, unit) { bt.units[cg].mem.insert("cageUntil".into(), Value::Null); }
            for e in bt.enemies.clone() {
                if !bt.units[e].alive || bt.units[e].hidden || !bt.units[e].s().flags.has("burstLock") || !in_range(bt, e, unit) { continue; }
                sp1(bt, unit, e, splash_r);
                if bt.units[e].alive && bt.units[e].find_buff("neuralBurst").is_some() { cage_at(bt, unit, e, false); }
            }
        })),
        on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            if !(s3_recover > 0.0) { return; }
            let unit = c.unit;
            let mut __li = 0usize; while __li < bt.enemies.len() { let e = bt.enemies[__li]; __li += 1;
                if !bt.units[e].alive || bt.units[e].hidden || !in_range(bt, e, unit) { continue; }
                if let Some(l) = bt.units[e].find_buff("neuralBurst") { let mut l = l.borrow_mut(); if l.time_left.is_finite() { l.time_left -= c.dt * s3_recover; } }
            }
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let key = dot_key(bt, c.unit);
            let mut __li = 0usize; while __li < bt.enemies.len() { let e = bt.enemies[__li]; __li += 1; if bt.units[e].find_buff(&key).is_some() { bt.remove_buff_key(e, &key); } }
            for cg in cages_of(bt, c.unit) { let t = bt.time + s3_after; bt.units[cg].mem.insert("cageUntil".into(), json!(t)); }
        })),
        ..Default::default()
    };
    let t_hit: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| { // 形为心役
        let sp = sp2.clone();
        bt.on("hit", Rc::new(move |b3: &mut Battle, c: &mut Ctx| {
            let (t, d) = match (c.target, &c.info) { (Some(t), Some(d)) => (t, d.clone()), _ => return };
            if c.source != Some(unit) || b3.units[t].side != Side::Enemy { return; }
            { let d = d.borrow(); if d.cancel || !d.is_attack || d.is_splash { return; } }
            if !b3.has_hp(t) { return; }
            if main_ratio > 0.0 { let atk = b3.units[unit].s().atk; element_dmg(b3, unit, t, "neural", atk * main_ratio, &["talent"]); }
            let r = if skill_on(b3, unit, S2) { s2_r } else { splash_r };
            sp(b3, unit, t, r);
        }), -1000.0, Owner::Unit(unit), false);
    });
    let t_dream: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| { // 堕梦
        if dream_aspd > 0.0 {
            let slow = Rc::new(move |b3: &mut Battle, e: UId| { b3.apply_strongest(e, DREAM, HOLD, dream_aspd, Rc::new(|v: Option<f64>| Some(vec![("aspd".to_string(), -v.unwrap_or(0.0))])), Some(unit)); });
            let s1 = slow.clone();
            bt.every(IV, Rc::new(move |b3: &mut Battle, _s| {
                if !up(b3, unit) { return; }
                let mut __li = 0usize; while __li < b3.enemies.len() { let e = b3.enemies[__li]; __li += 1; if b3.units[e].alive && !b3.units[e].hidden && b3.units[e].find_buff("neuralBurst").is_some() { s1(b3, e); } }
            }), Owner::Unit(unit), true);
            bt.on("elementBurst", Rc::new(move |b3: &mut Battle, c: &mut Ctx| {
                let t = match c.target { Some(t) => t, None => return };
                if up(b3, unit) && c.extra.get("element").and_then(|x| x.as_str()) == Some("neural") && b3.units[t].side == Side::Enemy && b3.units[t].alive { slow(b3, t); }
            }), 0.0, Owner::Unit(unit), false);
        }
        if dream_value > 0.0 {
            bt.on("enemyAttackStart", Rc::new(move |b3: &mut Battle, c: &mut Ctx| {
                let e = match c.enemy { Some(e) => e, None => return };
                if !up(b3, unit) || !b3.has_hp(e) || !in_range(b3, e, unit) { return; }
                element_dmg(b3, unit, e, "neural", dream_value, &["talent"]);
            }), 0.0, Owner::Unit(unit), false);
        }
    });
    let call_b2 = b2.clone();
    let t_call: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| { // 本能的召唤: her placed pieces run its kit; her leaving withdraws it and every 迷狂牢笼
        // (no offOwner for a piece set up before her: its hooks are content/tokens.js's dock hooks and must stay)
        for t in calls_of(bt, unit) {
            if bt.units[t].alive || bt.units[t].deployed { continue; }
            let k = call_kit(bt, t, unit, &call_b2);
            bt.setup_unit_with(t, Some(k));
        }
        bt.on("death", Rc::new(move |b3: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) { return; }
            withdraw_calls(b3, unit);
            for t in cages_of(b3, unit) { b3.retreat(t, "expired", true, false); }
        }), 0.0, Owner::Unit(unit), false);
    });
    let install: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| {
        if elite_scale > 1.0 { // RIT-X
            bt.on("elementHit", Rc::new(move |b3: &mut Battle, c: &mut Ctx| {
                let (t, d) = match (c.target, &c.info) { (Some(t), Some(d)) => (t, d.clone()), _ => return };
                if d.borrow().typ != "element" { return; }
                if c.source == Some(unit) && b3.units[t].side == Side::Enemy && is_elite(b3, t) { d.borrow_mut().mul *= elite_scale; }
            }), 0.0, Owner::Unit(unit), false);
        }
        if !bt.ext.contains_key("phatm2:unmove") { // S1's root: 神经损伤 taken × its value while it holds (battle-wide)
            bt.ext.insert("phatm2:unmove", Rc::new(()));
            bt.on("elementHit", Rc::new(|b3: &mut Battle, c: &mut Ctx| {
                let (t, d) = match (c.target, &c.info) { (Some(t), Some(d)) => (t, d.clone()), _ => return };
                if d.borrow().typ != "element" || d.borrow().element.as_deref() != Some("neural") { return; }
                let v = b3.units[t].find_buff(UNMOVE).and_then(|x| x.borrow().data.get("value").and_then(|v| v.as_f64()));
                if let Some(v) = v { if v > 1.0 { d.borrow_mut().mul *= v; } }
            }), 0.0, Owner::None, false);
        }
        if bt.units[unit].skill.as_ref().map(|s| s.id.as_str()) != Some(S3) { return; }
        // 空剧场: her 神经损伤 starts the periodic 神经损伤 (until a burst); a 神经损伤 burst in her range: a 牢笼
        bt.on("damaged", Rc::new(move |b3: &mut Battle, c: &mut Ctx| {
            let e = match c.target { Some(e) => e, None => return };
            if !skill_on(b3, unit, S3) || c.source != Some(unit) || c.extra.get("type").and_then(|x| x.as_str()) != Some("element") || !(c.amount > 0.0) { return; }
            if c.info.as_ref().map(|d| d.borrow().element.as_deref() != Some("neural")).unwrap_or(true) { return; }
            let key = dot_key(b3, unit);
            if b3.units[e].side != Side::Enemy || !b3.units[e].alive || b3.units[e].find_buff(&key).is_some() || b3.burst_locked(e) { return; }
            let mut bs = BuffSpec::new(&key); bs.source = Some(unit); bs.tags = vec!["skill".into()]; bs.data.insert("next".into(), json!(b3.time + IV));
            bs.on_tick = Some(Rc::new(move |b4: &mut Battle, tgt: UId, buff: &crate::sim::BuffRef, _dt: f64| {
                let k = buff.borrow().key.clone();
                if b4.burst_locked(tgt) { b4.remove_buff_key(tgt, &k); return; }
                let next = buff.borrow().data.get("next").and_then(|x| x.as_f64()).unwrap_or(0.0);
                if b4.time + 1e-9 < next { return; }
                buff.borrow_mut().data.insert("next".into(), json!(next + s3_iv));
                let atk = b4.units[unit].s().atk;
                element_dmg(b4, unit, tgt, "neural", atk * s3_ratio, &["skill", "dot", "phatm2:theatre"]);
                if b4.units[tgt].alive && b4.burst_locked(tgt) { b4.remove_buff_key(tgt, &k); }
            }));
            b3.add_buff(e, bs);
        }), 0.0, Owner::Unit(unit), false);
        bt.on("elementBurst", Rc::new(move |b3: &mut Battle, c: &mut Ctx| {
            let e = match c.target { Some(e) => e, None => return };
            if c.extra.get("element").and_then(|x| x.as_str()) != Some("neural") || !skill_on(b3, unit, S3) || !up(b3, unit) || b3.units[e].side != Side::Enemy || !b3.units[e].alive || !in_range(b3, e, unit) { return; }
            cage_at(b3, unit, e, true);
        }), 0.0, Owner::Unit(unit), false);
    });
    let _ = S1;
    Kit { skill: super::select_spec(b, u, None, vec![(S3, s3)]), talents: vec![t_hit, t_dream, t_call], install: Some(install), trait_: None, generic: false, from_tokens: false }
}
