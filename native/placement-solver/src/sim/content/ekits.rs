//! The enemy kits by key (content/enemies/{times,reflection,special,regulation,archetypes,...}.js) and the archetype abilities
//! they are built from (archetypes.js) with the helpers they need (helpers.js spawnChildren / remainingRoute /
//! grantHitShield / setHits / hitCount / onTerrain).
use super::enemies::{ab_of_opt, set_form, AbFn, AbTickFn, AbUnitFn, Ability, EnemyAb};
use crate::sim::hooks::Ctx;
use crate::sim::unit::*;
use crate::sim::{Battle, Pending};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;

pub(crate) fn spawn_fn(f: impl Fn(&mut Battle, UId, &Rc<Ability>) + 'static) -> Option<AbUnitFn> { Some(Rc::new(f)) }
pub(crate) fn ab_fn(f: impl Fn(&mut Ctx, &mut Battle, UId, &Rc<Ability>) -> bool + 'static) -> Option<AbFn> { Some(Rc::new(f)) }
pub(crate) fn tick_fn(f: impl Fn(&mut Battle, UId, &Rc<Ability>, f64) + 'static) -> Option<AbTickFn> { Some(Rc::new(f)) }

// ---------------------------------------------------------------- helpers.js
/// remainingRoute(e): the rest of an enemy's route from where it stands
pub fn remaining_route(b: &Battle, e: UId) -> Value {
    let u = &b.units[e];
    let here = json!([u.y, u.x]);
    let motion = if u.motion == "FLY" { "FLY" } else { "WALK" };
    let r = &u.route;
    if r.legs.is_empty() { return json!({ "motion": motion, "start": here, "end": here, "checkpoints": [] }); }
    let mut steps = vec![];
    let mut end: Option<Value> = None;
    for i in r.leg_idx..r.legs.len() {
        let l = &r.legs[i];
        if l.fin { end = Some(json!([l.r, l.c])); break; }
        match l.t {
            "move" => steps.push(json!({ "t": "move", "p": [l.r, l.c] })),
            "wait" => steps.push(json!({ "t": "wait", "s": if i == r.leg_idx && r.wait_left.is_some() { r.wait_left.unwrap() } else { l.time } })),
            "disappear" => steps.push(json!({ "t": "disappear" })),
            "appear" => steps.push(json!({ "t": "appear", "p": [l.r, l.c] })),
            _ => {}
        }
    }
    let end = end.unwrap_or_else(|| { let last = r.legs.last().unwrap(); if last.t == "move" || last.t == "appear" { json!([last.r, last.c]) } else { json!([crate::jsmath::round(u.y), crate::jsmath::round(u.x)]) } });
    let mut route = json!({ "motion": motion, "start": here, "end": end, "checkpoints": [] });
    if !steps.is_empty() { route["steps"] = Value::Array(steps); }
    route
}
/// modsWithoutBounty(mods)
fn mods_without_bounty(m: &Value) -> Value {
    match m { Value::Object(o) if o.contains_key("bountyId") || o.contains_key("bountyCoins") => { let mut c = o.clone(); c.remove("bountyId"); c.remove("bountyCoins"); Value::Object(c) } o => o.clone() }
}
/// spawnChildren opts { route, pos, countInTotal, mods }
#[derive(Default, Clone)]
pub struct ChildOpts { pub route: Option<Value>, pub pos: Option<(f64, f64)>, pub count_in_total: Option<bool>, pub mods: Option<Value> }
/// spawnChildren(b, parent, key, n, opts): n enemies at the parent's position that continue its route
pub fn spawn_children(b: &mut Battle, parent: UId, key: &str, n: f64, o: ChildOpts) -> Vec<UId> {
    let route = o.route.clone().unwrap_or_else(|| remaining_route(b, parent));
    let cnt = crate::jsmath::max(0.0, crate::jsmath::min(20.0, n.floor())) as usize;
    let inherited = o.mods.as_ref().filter(|m| !m.is_null()).is_none();
    let mut mods = mods_without_bounty(o.mods.as_ref().filter(|m| !m.is_null()).unwrap_or(&b.units[parent].mods));
    if inherited && crate::realfix::on(crate::realfix::CHILDEXCL) { child_own_mods(b, key, &mut mods); }
    let mut out = vec![];
    for i in 0..cnt {
        let off = if cnt > 1 { (i as f64 - (cnt as f64 - 1.0) / 2.0) * 0.2 } else { 0.0 };
        let (py, px) = (b.units[parent].y, b.units[parent].x);
        let pos = o.pos.unwrap_or((py, px + off));
        let p = Pending { time: 0.0, enemy_key: key.to_string(), route_index: 0, route: route.clone(), mods: mods.clone(), source_player_id: b.units[parent].source_player_id.clone(),
            bounty: Value::Null, tag: None, owner_player_id: b.units[parent].owner_id.clone(), pos: Some(pos), seq: 0, count_in_total: o.count_in_total, counted: false, in_total: false, precounted: false };
        if let Some(c) = b.spawn_enemy(key, &p, false) { out.push(c); }
    }
    out
}
/// SH_REAL_FIXES=childexcl: a child's HP / ATK multipliers from the round's real effects minus those whose enemy_exclude names
/// the child's key (teach.rs real_mul for the battle's data), in place of the parent's. supplyHpMul goes (the real product already
/// holds 补给线 when it applies), and so does the remake's roundEnemyExcludeEffect, whose other effect — no round speed / attack
/// speed for an excluded key — is kept by hand. Nothing changes without SH_ENEMY_BUFFS.
fn child_own_mods(b: &Battle, key: &str, mods: &mut Value) {
    let list = match crate::teach::real_effect_list(b.round) { Some(l) => l, None => return };
    let Some(effs) = b.data.raw.get("game").and_then(|g| g.get("effects")) else { return };
    let (hp, atk) = crate::sim::enemy_stats::product(effs, list, key);
    let Value::Object(m) = mods else { *mods = json!({ "hpMul": hp, "atkMul": atk }); return; };
    let round_excluded = m.get("roundEnemyExcludeEffect").and_then(|x| x.as_str())
        .and_then(|id| effs.get(id)).and_then(|r| r.get("buffs")).and_then(|x| x.get(0)).map(|bf| crate::sim::enemy_stats::excludes(bf, key)).unwrap_or(false);
    m.remove("roundEnemyExcludeEffect"); m.remove("supplyHpMul");
    if round_excluded { m.remove("speedMul"); m.remove("aspdAdd"); }
    m.insert("hpMul".into(), json!(hp)); m.insert("atkMul".into(), json!(atk));
}
/// setHits(e, n): a 频次 unit's hits (maxHp := hits, full)
pub fn set_hits(b: &mut Battle, e: UId, n: f64) {
    let h = crate::jsmath::max(1.0, crate::jsmath::round(n));
    b.units[e].base.max_hp = h;
    b.units[e].mark_dirty();
    let _ = b.units[e].s();
    b.units[e].hp = h;
}
/// hitCount(b, e, on, artsOnly)
pub fn hit_count(b: &mut Battle, e: UId, on: bool, arts_only: bool) {
    if !on { b.remove_buff_key(e, "ab:hitCount"); return; }
    let mut bs = BuffSpec::new("ab:hitCount"); bs.persist = true; bs.flags = Some(Flags::of(&[if arts_only { "hitCountArts" } else { "hitCount" }]));
    b.add_buff(e, bs);
}
/// grantHitShield(battle, enemy, count): blocks `count` phys / arts hits
pub fn grant_hit_shield(b: &mut Battle, e: UId, count: f64) {
    if !count.is_finite() || !(count > 0.0) { return; }
    if let Some(h) = b.units[e].find_buff("ab:hitShield") { { let mut x = h.borrow_mut(); x.shield_hits = crate::jsmath::max(x.shield_hits, count); } b.units[e].mark_dirty(); return; }
    let mut bs = BuffSpec::new("ab:hitShield"); bs.shield_hits = count; bs.shield_type = Some(json!(["phys", "arts"]));
    b.add_buff(e, bs);
}
/// onTerrain(b, u, terrain)
fn on_terrain(b: &Battle, u: UId, t: &str) -> bool {
    let (r, c) = (crate::jsmath::round(b.units[u].y) as i32, crate::jsmath::round(b.units[u].x) as i32);
    b.grid.tile(r, c).terrain.as_deref() == Some(t)
}

// ---------------------------------------------------------------- archetypes.js
fn unblockable() -> Ability {
    Ability { spawn: spawn_fn(|bt, e, _a| { let mut bs = BuffSpec::new("ab:unblockable"); bs.flags = Some(Flags::of(&["unblockable"])); bs.persist = true; bt.add_buff(e, bs); }), ..Default::default() }
}
/// times(artsOnly): 频次 — maxHp = hits (the data's max HP × the spawn's HP multiplier, without supplyHpMul)
fn times(arts_only: bool) -> Ability {
    Ability { spawn: spawn_fn(move |bt, e, _a| {
        let s = bt.units[e].mods.get("supplyHpMul").and_then(|x| x.as_f64()).unwrap_or(f64::NAN);
        let mh = bt.units[e].base.max_hp / if s.is_finite() && s > 0.0 { s } else { 1.0 };
        set_hits(bt, e, mh);
        hit_count(bt, e, true, arts_only);
    }), ..Default::default() }
}
fn death_spawn(key: Option<String>, cnt: f64) -> Ability {
    Ability { death: ab_fn(move |c, bt, e, _a| {
        if c.reason.as_deref() == Some("killed") { if let Some(k) = &key { if cnt > 0.0 { spawn_children(bt, e, k, cnt, ChildOpts::default()); } } }
        false
    }), ..Default::default() }
}
/// refraction(res, hpPct): 折射 RES while not silenced (silence-aware: the tick runs under silence)
fn refraction(res: f64, hp_pct: f64) -> Ability {
    Ability { tick: tick_fn(move |bt, e, a, _dt| {
        let on = !bt.units[e].s().flags.has("silence");
        if hp_pct != 0.0 && !on && !a.getb("hpLost") { a.set("hpLost", true.into()); set_form(bt, e, "stopped"); }
        let cur = a.st.borrow().get("on").and_then(|x| x.as_bool());
        if Some(on) == cur { return; }
        a.set("on", on.into());
        if on {
            let mut bs = BuffSpec::new("ab:refraction"); bs.persist = true; bs.visible = true;
            bs.mods = Some(if hp_pct != 0.0 && !a.getb("hpLost") { vec![("resFlat".into(), res), ("hpPct".into(), hp_pct)] } else { vec![("resFlat".into(), res)] });
            bt.add_buff(e, bs);
        } else { bt.remove_buff_key(e, "ab:refraction"); }
    }), ..Default::default() }
}
fn def_decay(ab: &EnemyAb) -> Ability {
    let max = ab.t(&["def_reduce.max_stack_cnt"]).unwrap_or(0.0); let def = ab.t(&["def_reduce.def"]).unwrap_or(0.0); let res = ab.t(&["def_reduce.magic_resistance"]).unwrap_or(0.0);
    Ability { taken: ab_fn(move |_c, bt, e, _a| {
        if !(max > 0.0) { return false; }
        let mut bs = BuffSpec::new("ab:defDecay"); bs.refresh = Some(Refresh::Stack); bs.stacks = Some(1.0); bs.max_stacks = Some(max); bs.persist = true;
        bs.mods = Some(vec![("defFlat".into(), def / max), ("resFlat".into(), res / max)]);
        bt.add_buff(e, bs);
        false
    }), ..Default::default() }
}
fn infection_arts() -> Ability {
    Ability { hit_out: ab_fn(|c, bt, e, _a| {
        let d = match &c.info { Some(d) => d.clone(), None => return false };
        if d.borrow().is_attack && on_terrain(bt, e, "infection") { d.borrow_mut().typ = "arts".into(); }
        false
    }), ..Default::default() }
}
/// helpers.js hurt(b, src, tgt, amount, type): an enemy ability's damage (no dodge, skill)
pub fn hurt(b: &mut Battle, src: UId, t: UId, amount: f64, typ: &str) -> f64 {
    if !b.units[t].alive || !(amount > 0.0) { return 0.0; }
    b.deal_damage(Some(src), t, crate::sim::attack::DmgOpts { amount, typ: typ.into(), can_dodge: Some(false), is_skill: true, tags: vec!["enemyAbility".into()], ..Default::default() })
}
/// targeting.js auraSelectable / areaSelectable
fn aura_selectable(b: &mut Battle, a: UId) -> bool {
    { let u = &b.units[a]; if !u.alive || !u.deployed || u.hidden || u.kind == Kind::Device { return false; } }
    let f = b.units[a].s().flags; !(f.has("untargetable") || f.has("sleep") || f.has("stealth"))
}
pub fn area_allies(b: &mut Battle, src: UId, x: f64, y: f64, r: f64) -> Vec<UId> {
    let list = b.allies_in_radius(x, y, r, None, false);
    list.into_iter().filter(|&a| aura_selectable(b, a) && !(b.units[a].s().flags.has("liftoff") && b.evades_ground(Some(src), a))).collect()
}
/// auraBuff(b, u, key, iv, mods)
fn aura_buff(b: &mut Battle, u: UId, key: &str, iv: f64, mods: Mods) {
    let mut bs = BuffSpec::new(key); bs.duration = Some(iv + 0.1); bs.refresh = Some(Refresh::Replace); bs.mods = Some(mods); b.add_buff(u, bs);
}
const STEALTH_RESTORE: f64 = 3.0;
/// stealth(): 隐匿 (its restore time by ab.key: STEALTH_RESTORE_BY_KEY, exported — content/ids.rs)
fn stealth() -> Ability {
    Ability { spawn: spawn_fn(move |bt, e, _a| {
        let key = super::enemies::ab_of_opt(bt, e).map(|x| x.borrow().key.clone()).unwrap_or_default();
        let mut n = super::ids::stealth_restore(bt, &key);
        let duck = super::ids::duck_stealth_restore(bt);
        if bt.units[e].tag.as_deref() == Some("duck") && n.unwrap_or(STEALTH_RESTORE) < duck { n = Some(duck); }
        let mut bs = BuffSpec::new("ab:stealth"); bs.flags = Some(Flags::of(&["stealth"])); bs.persist = true;
        if let Some(n) = n { bs.data.insert("stealthRestore".into(), n.into()); }
        bt.add_buff(e, bs);
    }), ..Default::default() }
}
/// SH_DEV_FIXES=child (upstream #1035 ad759774 + follow-up 94a24b42, DESIGN §37.444 / §37.496): the walking runtime children —
/// the death replacements (replaceLater: 萨卡兹子裔 deathrattles, 责罚者, 链术师, 投弹手, the 沙地兽 / 岩蛛 / 巨岩蛛 death spawns),
/// 饲育者's weighted death spawn, 巨岩蛛's recurring SummonToken, 寄生者's nearby-death summon and 集养者's self-split — take
/// `counted` from their own enemy record (spawnChildren without countInTotal; all of them have lifePointReduce 1 and no
/// notCountInTotal): each such leak is a counted leak (1 LP in a normal round, under the round cap; its lpr in a leader round)
/// and each kill counts in `killed`; they stay outside the scheduled wave counter (inTotal), and the stationary 血珀 keeps
/// countInTotal false (as upstream). Off = 0.4.1: every one of these children is uncounted (countInTotal false).
fn child_cit() -> Option<bool> { if crate::devfix::on(crate::devfix::CHILD) { None } else { Some(false) } }
/// regulation.js replaceLater(b, e, key, delay): the replacement spawns at the death position after `delay` (holds the battle)
fn replace_later(b: &mut Battle, e: UId, key: &str, delay: f64) {
    if key.is_empty() { return; }
    let o = ChildOpts { pos: Some((b.units[e].y, b.units[e].x)), route: Some(remaining_route(b, e)), count_in_total: child_cit(), mods: None };
    if !(delay > 0.0) { spawn_children(b, e, key, 1.0, o); return; }
    let k = key.to_string();
    b.after(delay, Rc::new(move |bt: &mut Battle, _s| { spawn_children(bt, e, &k, 1.0, o.clone()); }), crate::sim::hooks::Owner::None, true);
}
fn death_rattle(ab: &EnemyAb) -> Ability {
    let key = ab.t_s.get("deathrattle.enemy_key").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let delay = super::kits::num(ab.t.get("deathrattle.delay"), 1.0);
    Ability { death: ab_fn(move |c, bt, e, _a| { if c.reason.as_deref() == Some("killed") { replace_later(bt, e, &key, delay); } false }), ..Default::default() }
}
/// deathBoom({ scale, type, r, noAir }): a blast on the allies within r it can select (silenceable)
fn death_boom(scale: f64, typ: &'static str, r: f64) -> Ability { death_boom_st(scale, typ, r, None) }
/// deathBoom({ scale, type, r, status: { key, dur } })
fn death_boom_st(scale: f64, typ: &'static str, r: f64, status: Option<(&'static str, f64)>) -> Ability {
    Ability { sil: true, death: ab_fn(move |c, bt, e, _a| {
        if c.reason.as_deref() != Some("killed") { return false; }
        let atk = bt.units[e].s().atk;
        let (x, y) = (bt.units[e].x, bt.units[e].y);
        for u in area_allies(bt, e, x, y, r) {
            if bt.units[u].is_flying() { continue; }
            if scale > 0.0 { hurt(bt, e, u, atk * scale, typ); }
            if let Some((key, dur)) = status { if bt.units[u].alive { bt.apply_status(u, key, crate::sim::status::StatusOpts { duration: Some(dur), source: Some(e), ..Default::default() }); } }
        }
        false
    }), ..Default::default() }
}
/// enemyAura(r, key, mods): every iv s the other enemies within r get `mods` (silenceable)
fn enemy_aura(r: f64, key: &'static str, mods: Mods) -> Ability {
    Ability { sil: true, iv: 0.5, tick: tick_fn(move |bt, e, _a, _dt| {
        let (x, y) = (bt.units[e].x, bt.units[e].y);
        for o in bt.enemies_in_radius(x, y, r, false) { if o != e { aura_buff(bt, o, key, 0.5, mods.clone()); } }
    }), ..Default::default() }
}
/// reflection.js kitPhalanx: 折射 + DEF per nearby same unit
fn phalanx(b: &Battle, e: UId, ab: &EnemyAb) -> Vec<Ability> {
    let def = ab.t(&["auraDefup.def"]).unwrap_or(0.0);
    let r = b.units[e].def.enemy().raw.get("stats").and_then(|s| s.get("rawRangeRadius")).and_then(|x| x.as_f64()).filter(|x| *x != 0.0).unwrap_or(1.5);
    vec![refraction(ab.t(&["refracting.magic_resistance", "Refracting.magic_resistance"]).unwrap_or(0.0), 0.0), Ability { iv: 0.5, tick: tick_fn(move |bt, e2, _a, _dt| {
        let (x, y) = (bt.units[e2].x, bt.units[e2].y);
        let id = bt.units[e2].def_id.clone();
        let n = bt.enemies_in_radius(x, y, r, false).into_iter().filter(|&o| o != e2 && bt.units[o].def_id == id).count();
        if n > 0 { aura_buff(bt, e2, "ab:phalanx", 0.5, vec![("defFlat".into(), def * n as f64)]); }
    }), ..Default::default() }]
}
/// selfFear(ab): below half HP once — a self fear and a 5 s unblockable run
fn self_fear(ab: &EnemyAb) -> Ability {
    let fear = ab.t(&["SelfFear.fear"]).unwrap_or(0.0); let ms = ab.t(&["SelfFear.move_speed"]).unwrap_or(0.0); let sd = ab.t(&["SelfFear.speed_duration"]).unwrap_or(0.0);
    Ability { taken: ab_fn(move |_c, bt, e, a| {
        if a.getb("done") || !(bt.units[e].hp_ratio() < 0.5) { return false; }
        a.set("done", true.into());
        if fear > 0.0 { bt.apply_status(e, "fear", crate::sim::status::StatusOpts { duration: Some(fear), source: Some(e), ..Default::default() }); }
        if ms > 0.0 && sd > 0.0 { let mut bs = BuffSpec::new("ab:fearRun"); bs.duration = Some(sd); bs.mods = Some(vec![("moveMul".into(), ms)]); bs.flags = Some(Flags::of(&["unblockable"])); bt.add_buff(e, bs); }
        false
    }), ..Default::default() }
}
pub(crate) fn unbalanced_now(b: &Battle, e: UId) -> bool { b.time < b.units[e].unbalance_until - 1e-9 }
/// steps.js stepOf(key, value, fallback) for an official interval (no sub-tick table entry needed)
fn step_of(v: Option<f64>, fallback: f64) -> f64 {
    match v { None => fallback, Some(n) if !(n > 0.0) => n, Some(n) => { if n < (1.0 / 30.0) / 10.0 { todo!("stepOf below a tenth of a tick"); } n } }
}
/// 弧光锋卫: while 失衡, 无来源 true damage every interval
fn unbalanced_bleed(ab: &EnemyAb) -> Ability {
    let v = ab.t(&["unbalanced_bleed.damage"]).unwrap_or(0.0);
    let iv = step_of(Some(ab.t(&["unbalanced_bleed.interval"]).unwrap_or(0.0)), 0.066);
    Ability { tick: tick_fn(move |bt, e, a, dt| {
        if !(v > 0.0 && iv > 0.0) || !unbalanced_now(bt, e) { a.set("bleed", 0.into()); return; }
        let mut acc = a.getn("bleed") + dt;
        let mut guard = 0;
        while acc >= iv - 1e-9 && bt.units[e].alive && guard < 8 {
            guard += 1; acc -= iv;
            bt.deal_damage(None, e, crate::sim::attack::DmgOpts { amount: v, typ: "true".into(), can_dodge: Some(false), sourceless: true, tags: vec!["dot".into(), "periodic".into(), "unbalanced".into()], ..Default::default() });
        }
        a.set("bleed", acc.into());
    }), ..Default::default() }
}
/// archetypes.js unbalanced(onMove): a move beyond its own speed (pushed / pulled) calls onMove(extra)
fn unbalanced(on_move: Rc<dyn Fn(&mut Battle, UId, &Rc<Ability>, f64)>) -> Ability {
    Ability { tick: tick_fn(move |bt, e, a, dt| {
        let (px, py, hid) = { let st = a.st.borrow(); (st.get("px").and_then(|x| x.as_f64()), st.get("py").and_then(|x| x.as_f64()), st.get("hid").and_then(|x| x.as_bool()).unwrap_or(false)) };
        let (x, y, h) = (bt.units[e].x, bt.units[e].y, bt.units[e].hidden);
        a.set("px", x.into()); a.set("py", y.into()); a.set("hid", h.into());
        let (px, py) = match (px, py) { (Some(px), Some(py)) => (px, py), _ => return };
        if hid || h { return; }
        let own = bt.units[e].s().move_speed * crate::sim::MOVE_SCALE * dt * 1.5 + 1e-3;
        let extra = crate::detmath::hypot(x - px, y - py) - own;
        a.set("lx", px.into()); a.set("ly", py.into());
        if extra > 0.05 { on_move(bt, e, a, extra); }
    }), ..Default::default() }
}
/// archetypes.js rebirthCleanse(b, e): drop what operators / devices / statuses put on it (persist and enemy-given stay)
pub fn rebirth_cleanse(b: &mut Battle, e: UId) {
    let list: Vec<BuffRef> = b.units[e].buffs.clone();
    for x in list {
        let (persist, src, status, key) = { let x = x.borrow(); (x.persist, x.source, x.status.clone(), x.key.clone()) };
        if persist || src.map(|s| b.units[s].side == Side::Enemy).unwrap_or(false) { continue; }
        // INFECTION_BUFF, and SPEEDUP_BUFF (devices.js' 规程 tile_speedup child: no talent `persist` buff, 0.4.1)
        if src.is_some() || status.is_some() || key == "terrain:infection" || key == "terrain:speedup" { b.remove_buff(e, &x); }
    }
}
fn rebirth_cooldowns(b: &Battle, e: UId) {
    if let Some(ab) = super::enemies::ab_of_opt(b, e) { for s in ab.borrow().list.iter() { if s.cd.is_some() { s.set("left", s.icd.into()); } } }
}
/// archetypes.js husk({ hits, delay, stealthy, unblock, key }): a knock-out ⇒ 1 s 重生 ⇒ an N-hit ember for `delay` s ⇒ revive
fn husk(hits: f64, delay: f64, stealthy: bool, unblock: bool, key: &'static str) -> Ability { husk_with(hits, delay, stealthy, unblock, key, None) }
fn husk_with(hits: f64, delay: f64, stealthy: bool, unblock: bool, key: &'static str, on_husk: Option<Rc<dyn Fn(&mut Battle, UId)>>) -> Ability {
    let revive = move |bt: &mut Battle, e: UId, a: &Rc<Ability>| {
        if !bt.units[e].alive || a.st.borrow().get("state").and_then(|x| x.as_str()) != Some("husk") { return; }
        a.set("state", Value::Null);
        hit_count(bt, e, false, false);
        bt.units[e].base.max_hp = a.getn("max");
        bt.units[e].mark_dirty();
        let _ = bt.units[e].s();
        bt.units[e].hp = bt.units[e].s().max_hp;
        bt.units[e].eprofile.no_attack = a.getb("noAtk");
        bt.remove_buff_key(e, key);
        bt.remove_buff_key(e, &format!("{}:reborn", key));
        bt.units[e].route.pts = None;
        bt.units[e].atk_cd = 0.0;
        set_form(bt, e, "revived");
    };
    let revive = Rc::new(revive);
    Ability { killed: ab_fn(move |_c, bt, e, a| {
        let state = a.st.borrow().get("state").and_then(|x| x.as_str()).map(|s| s.to_string());
        if state.as_deref() == Some("husk") && bt.time < a.getn("rebornUntil") { bt.units[e].hp = bt.units[e].s().max_hp; return true; }
        if state.as_deref() == Some("husk") || !(hits > 0.0) || !(delay > 0.0) { return false; }
        a.set("state", "husk".into());
        a.set("rebornUntil", (bt.time + 1.0).into());
        bt.units[e].unbalance_until = f64::NEG_INFINITY;
        a.set("noAtk", bt.units[e].eprofile.no_attack.into());
        if !a.st.borrow().contains_key("max") { let m = bt.units[e].base.max_hp; a.set("max", m.into()); }
        rebirth_cleanse(bt, e);
        bt.units[e].eprofile.no_attack = true;
        bt.units[e].last_attack_at = f64::NEG_INFINITY;
        set_hits(bt, e, hits);
        hit_count(bt, e, true, false);
        let mut fl = vec!["disarm"]; if stealthy { fl.push("stealth"); } if unblock { fl.push("unblockable"); }
        let mut bs = BuffSpec::new(key); bs.visible = true; bs.persist = true; bs.flags = Some(Flags::of(&fl)); bt.add_buff(e, bs);
        let mut bs = BuffSpec::new(&format!("{}:reborn", key)); bs.duration = Some(1.0); bs.flags = Some(Flags::of(&["invulnerable", "untargetable", "unblockable", "noMove", "noDisplace"])); bt.add_buff(e, bs);
        bt.unblock(e);
        bt.units[e].route.pts = None;
        set_form(bt, e, "husk");
        let a1 = a.clone();
        let oh = on_husk.clone();
        bt.after(1.0, Rc::new(move |b2: &mut Battle, _s| { if b2.units[e].alive && a1.st.borrow().get("state").and_then(|x| x.as_str()) == Some("husk") { rebirth_cooldowns(b2, e); if let Some(f) = &oh { f(b2, e); } } }), crate::sim::hooks::Owner::Unit(e), false);
        let (a2, rv) = (a.clone(), revive.clone());
        bt.after(1.0 + delay, Rc::new(move |b2: &mut Battle, _s| rv(b2, e, &a2)), crate::sim::hooks::Owner::Unit(e), false);
        true
    }), ..Default::default() }
}
/// regulation.js kitKrgrg: a death blast (arts, cold, freeze) + bleed while 失衡
fn krgrg(ab: &EnemyAb) -> Vec<Ability> {
    let tv = |k: &str, d: f64| super::kits::num(ab.t.get(k), d);
    let (scale, cold, freeze, bleed, iv) = (tv("boom.atk_scale", 1.0), tv("boom.cold", 0.0), tv("boom.freeze", 0.0), tv("unbalanced_bleed.damage", 0.0), tv("unbalanced_bleed.interval", 0.066));
    vec![
        Ability { sil: true, death: ab_fn(move |c, bt, e, _a| {
            if c.reason.as_deref() != Some("killed") { return false; }
            let (x, y) = (bt.units[e].x, bt.units[e].y);
            for u in area_allies(bt, e, x, y, 1.25) {
                if scale > 0.0 { let atk = bt.units[e].s().atk; hurt(bt, e, u, atk * scale, "arts"); }
                if !bt.units[u].alive { continue; }
                if cold > 0.0 { bt.apply_status(u, "cold", crate::sim::status::StatusOpts { duration: Some(cold), source: Some(e), ..Default::default() }); }
                if freeze > 0.0 && bt.units[u].alive { bt.apply_status(u, "freeze", crate::sim::status::StatusOpts { duration: Some(freeze), source: Some(e), ..Default::default() }); }
            }
            false
        }), ..Default::default() },
        Ability { tick: tick_fn(move |bt, e, a, dt| {
            if !(bleed > 0.0) || !(iv > 0.0) || !unbalanced_now(bt, e) { return; }
            let mut acc = a.getn("acc") + dt;
            let mut n = 0;
            while n < 4 && acc + 1e-9 >= iv && bt.units[e].alive { n += 1; acc -= iv; a.set("acc", acc.into()); bt.deal_hp_lose(e, bleed, None, vec![], false); }
            a.set("acc", acc.into());
        }), ..Default::default() },
    ]
}
/// archetypes.js onHitStatus(key, dur, value): a status on every attack hit
fn on_hit_status(key: &'static str, dur: Option<f64>) -> Ability {
    Ability { dealt: ab_fn(move |c, bt, e, _a| { if let (Some(d), Some(t)) = (dur, c.target) { if d > 0.0 { bt.apply_status(t, key, crate::sim::status::StatusOpts { duration: Some(d), source: Some(e), ..Default::default() }); } } false }), ..Default::default() }
}
/// archetypes.js runWhenHit(v): the first damage taken → a persistent move speed buff
fn run_when_hit(v: f64) -> Ability {
    Ability { taken: ab_fn(move |_c, bt, e, a| {
        if a.getb("on") || !(v > 0.0) { return false; }
        a.set("on", true.into());
        let mut bs = BuffSpec::new("ab:duckRun"); bs.persist = true; bs.mods = Some(vec![("moveMul".into(), 1.0 + v)]); bt.add_buff(e, bs);
        false
    }), ..Default::default() }
}
/// archetypes.js nthAttackPower(n, scale, el, ratio): every nth attack ×scale (and an element rider)
fn nth_attack_power(n: f64, scale: f64, el: Option<&'static str>, ratio: f64) -> Ability {
    Ability {
        spawn: spawn_fn(|_bt, _e, a| { a.set("n", 0.into()); a.set("power", false.into()); }),
        before: ab_fn(move |_c, _bt, _e, a| { let p = (a.getn("n") + 1.0) % n == 0.0; a.set("power", p.into()); false }),
        hit_out: ab_fn(move |c, _bt, _e, a| { if let Some(d) = &c.info { if a.getb("power") && d.borrow().is_attack { d.borrow_mut().amount *= scale; } } false }),
        dealt: ab_fn(move |c, bt, e, a| { if let (true, Some(el), Some(t)) = (a.getb("power"), el, c.target) { if ratio > 0.0 { let atk = bt.units[e].s().atk; elem(bt, e, t, el, atk * ratio); } } false }),
        attack: ab_fn(|_c, _bt, _e, a| { let n = a.getn("n") + 1.0; a.set("n", n.into()); false }),
        ..Default::default() }
}
/// archetypes.js faceCrowd: faces the side with more deployed operators (ties keep the facing)
fn face_crowd() -> Rc<dyn Fn(&mut Battle, UId, &Rc<Ability>)> {
    Rc::new(|bt: &mut Battle, e: UId, a: &Rc<Ability>| {
        let (mut l, mut r) = (0, 0);
        let ex = bt.units[e].x;
        for u in allies_all(bt) { if bt.units[u].kind != Kind::Op { continue; } let x = bt.units[u].x; if x > ex + 1e-6 { r += 1; } else if x < ex - 1e-6 { l += 1; } }
        if r != l { a.set("facing", (if r > l { 1.0 } else { -1.0 }).into()); }
    })
}
/// targeting.js aggroCmp(a, b): higher taunt first, then the later deployment (aggroSeq || deploySeq)
fn aggro_cmp(b: &mut Battle, x: UId, y: UId) -> f64 {
    let (tx, ty) = (b.units[x].s().taunt, b.units[y].s().taunt);
    let (tx, ty) = (if tx.is_nan() { 0.0 } else { tx }, if ty.is_nan() { 0.0 } else { ty });
    if tx != ty { return ty - tx; }
    let sq = |b: &Battle, u: UId| if b.units[u].aggro_seq != 0 { b.units[u].aggro_seq as f64 } else { b.units[u].deploy_seq as f64 };
    sq(b, y) - sq(b, x)
}
/// allTargets sorted by a key then aggroCmp (stable, as Array.prototype.sort with a consistent comparator)
fn sort_by_then_aggro(b: &mut Battle, mut l: Vec<UId>, key: impl Fn(&mut Battle, UId, UId) -> f64) -> Vec<UId> {
    // insertion sort keeps it stable and lets the comparator borrow the battle mutably
    for i in 1..l.len() { let mut j = i; while j > 0 { let (p, q) = (l[j - 1], l[j]); let c = { let k = key(b, p, q); if k != 0.0 { k } else { aggro_cmp(b, p, q) } }; if c > 0.0 { l.swap(j - 1, j); j -= 1; } else { break; } } }
    l
}
/// archetypes.js artsBarrier(amount, { key, whileUp }): an arts-only barrier (its mods while it holds); `refresh` re-arms it
fn arts_barrier(amount: f64, key: &'static str, while_up: Option<Mods>) -> (Ability, Rc<dyn Fn(&mut Battle, UId)>) {
    let left = Rc::new(std::cell::Cell::new(0.0));
    let refresh: Rc<dyn Fn(&mut Battle, UId)> = { let left = left.clone(); Rc::new(move |bt: &mut Battle, e: UId| {
        left.set(amount);
        let mut bs = BuffSpec::new(key); bs.persist = true; bs.visible = true; bs.mods = while_up.clone();
        let l2 = left.clone();
        bs.injury_fn = Some(Rc::new(move |_b2: &mut Battle, ev: &mut crate::sim::attack::InjuryEvent| {
            if ev.typ != "arts" || !(l2.get() > 0.0) { return; }
            let take = crate::jsmath::min(l2.get(), ev.amount);
            l2.set(l2.get() - take);
            ev.amount -= take;
            if l2.get() > 1e-6 { return; }
            l2.set(0.0);
            let bf = ev.buff.clone();
            ev.defer(Rc::new(move |b3: &mut Battle| { b3.remove_buff(e, &bf); }));
        }));
        bt.add_buff(e, bs);
    }) };
    let r2 = refresh.clone();
    (Ability { spawn: spawn_fn(move |bt, e, _a| { if amount > 0.0 { r2(bt, e); } }), ..Default::default() }, refresh)
}
/// archetypes.js pathKeysAhead(e): the tile keys its current move leg crosses (its own tile first), sampled every quarter tile
fn path_keys_ahead(b: &Battle, e: UId) -> Vec<i32> {
    let u = &b.units[e];
    let mut keys = vec![crate::jsmath::round(u.y) as i32 * crate::sim::COLS + crate::jsmath::round(u.x) as i32];
    let pts = match &u.route.pts { Some(p) => p.clone(), None => return keys };
    let (mut x, mut y) = (u.x, u.y);
    for i in u.route.pt_idx..pts.len() {
        let p = pts[i];
        let n = crate::jsmath::max(1.0, (crate::detmath::hypot(p.0 - x, p.1 - y) * 4.0).ceil()) as i64;
        for k in 1..=n { let kk = crate::jsmath::round(y + ((p.1 - y) * k as f64) / n as f64) as i32 * crate::sim::COLS + crate::jsmath::round(x + ((p.0 - x) * k as f64) / n as f64) as i32; if !keys.contains(&kk) { keys.push(kk); } }
        x = p.0; y = p.1;
    }
    keys
}
const SEED_SPEED: f64 = 10.0;
const ACBUNN_TARGETS: usize = 3;
/// passengers.js passengerBus(ab, camel): picks up the ground enemies within 0.5 (≤ max), carries them hidden, drops them at its death
fn passenger_bus(ab: &EnemyAb, camel: bool) -> Ability {
    let max = if camel { ab.t(&["bus.max_cnt", "Bus.max_cnt"]) } else { ab.t(&["Bus.max_cnt", "bus.max_cnt"]) }.unwrap_or(if camel { 5.0 } else { 4.0 });
    let speed = ab.t(&["bus.move_speed"]).unwrap_or(-0.2);
    let pass: Rc<RefCell<Vec<UId>>> = Default::default();
    let seats = Rc::new(std::cell::Cell::new(0usize));
    let carried_by = |bt: &Battle, p: UId, e: UId| bt.units[p].mem.get("carrier").and_then(|x| x.as_u64()) == Some(e as u64);
    let (p1, p2, s1, s2) = (pass.clone(), pass.clone(), seats.clone(), seats.clone());
    Ability {
        spawn: spawn_fn(move |bt, e, _a| { if camel { bt.units[e].mem.insert("moveSpeedFloor".into(), 0.1.into()); bt.units[e].mark_dirty(); } }),
        tick: tick_fn(move |bt, e, _a, _dt| {
            let keep: Vec<UId> = p1.borrow().iter().copied().filter(|&p| {
                if bt.units[p].alive && carried_by(bt, p, e) { return true; }
                if carried_by(bt, p, e) { bt.units[p].mem.remove("carrier"); }
                false
            }).collect();
            *p1.borrow_mut() = keep;
            let f = bt.units[e].s().flags;
            let picking = can_cast(bt, e, false) && !f.has("freeze") && !f.has("sleep") && !f.has("levitate");
            if picking {
                let mut __li = 0usize; while __li < bt.enemies.len() { let p = bt.enemies[__li]; __li += 1;
                    if p1.borrow().len() as f64 >= max { break; }
                    let ok = { let u = &bt.units[p]; p != e && u.alive && u.deployed && !u.hidden && !u.mem.contains_key("carrier")
                        && !(u.is_boss || matches!(&u.def, Def::Enemy(d) if d.rank == "BOSS")) && !matches!(&u.def, Def::Enemy(d) if d.tags.iter().any(|t| t == "machine")) && u.motion != "FLY"
                        && crate::detmath::hypot(u.x - bt.units[e].x, u.y - bt.units[e].y) <= 0.5 + 1e-9 };
                    if !ok { continue; }
                    bt.units[p].mem.insert("carrier".into(), (e as u64).into());
                    bt.units[p].swing = false;
                    bt.cut_attack_stand(p);
                    bt.set_hidden(p, true);
                    p1.borrow_mut().push(p);
                }
            }
            let (x, y) = (bt.units[e].x, bt.units[e].y);
            for &p in p1.borrow().iter() { bt.units[p].x = x; bt.units[p].y = y; bt.units[p].moving = false; }
            let n = p1.borrow().len();
            if camel && s1.get() != n {
                s1.set(n);
                let mut bs = BuffSpec::new("ab:busSpeed"); bs.persist = true; bs.mods = Some(vec![("moveMul".into(), crate::jsmath::max(0.0, 1.0 + speed * n as f64))]); bt.add_buff(e, bs);
            }
        }),
        death: ab_fn(move |_c, bt, e, _a| { // unload
            let list = std::mem::take(&mut *p2.borrow_mut());
            for p in list {
                if carried_by(bt, p, e) { bt.units[p].mem.remove("carrier"); }
                if !bt.units[p].alive { continue; }
                if camel { let (ex, ey) = (bt.units[e].x, bt.units[e].y); let dx = bt.rng.range(-0.2, 0.2); bt.units[p].x = ex + dx; let dy = bt.rng.range(-0.2, 0.2); bt.units[p].y = ey + dy; }
                else { bt.units[p].x = crate::jsmath::round(bt.units[e].x); bt.units[p].y = crate::jsmath::round(bt.units[e].y); }
                bt.clamp_pos(p);
                let (legs, li) = if camel { (bt.units[e].route.legs.clone(), bt.units[e].route.leg_idx) } else { (bt.units[p].route.legs.clone(), bt.units[p].route.leg_idx) };
                let mut i = li;
                if legs.get(i).map(|l| l.t == "wait").unwrap_or(false) { i += 1; }
                bt.units[p].route = crate::sim::ai::RouteState { legs: legs.get(i..).map(|x| x.to_vec()).unwrap_or_default(), version: -1, ..Default::default() };
                bt.units[p].swing = false;
                bt.units[p].atk_stand_until = f64::NEG_INFINITY;
                bt.set_hidden(p, false);
            }
            s2.set(0);
            false
        }),
        ..Default::default() }
}
/// archetypes.js freeAllPrisoners(b): every confined enemy is freed
fn free_all_prisoners(b: &mut Battle) {
    let alive: Vec<UId> = b.enemies.iter().copied().filter(|&o| b.units[o].alive).collect();
    for o in alive {
        let list = super::enemies::ab_of_opt(b, o).map(|ab| ab.borrow().list.clone()).unwrap_or_default();
        for x in list { if let Some(f) = x.liberate.clone() { if !x.getb("free") { f(b, o, &x); } } }
    }
}
/// archetypes.js splashAttack({ scale, meleeScale, unblocked, tiles, radius, noAir, dodge }): unblocked (or always) a splash
/// round its attack's target (tiles: the 3×3 box, else a radius), blocked the melee scale
fn splash_attack(scale: f64, melee_scale: f64, unblocked: bool, tiles: i32, radius: f64, no_air: bool, dodge: bool) -> Ability { splash_attack_each(scale, melee_scale, unblocked, tiles, radius, no_air, dodge, None) }
type OnEach = Option<Rc<dyn Fn(&mut Battle, UId, UId)>>;
fn splash_attack_each(scale: f64, melee_scale: f64, unblocked: bool, tiles: i32, radius: f64, no_air: bool, dodge: bool, on_each: OnEach) -> Ability {
    let oe2 = on_each.clone();
    Ability {
        dealt: ab_fn(move |c, bt, e, a| { if let (true, Some(f), Some(t)) = (a.getb("splash"), &oe2, c.target) { if bt.units[t].alive { f(bt, e, t); } } false }),
        before: ab_fn(move |_c, bt, e, a| { let sp = !unblocked || bt.units[e].blocked_by.is_none(); a.set("splash", sp.into()); bt.units[e].eprofile.atk_scale = if sp { scale } else { melee_scale }; false }),
        hit_out: ab_fn(move |c, bt, e, a| {
            let t = match c.target { Some(t) => t, None => return false };
            let d = match &c.info { Some(d) => d.clone(), None => return false };
            if !a.getb("splash") || !d.borrow().is_attack { return false; }
            let typ = d.borrow().typ.clone();
            let area = if tiles > 0 { let (r, cc) = (bt.units[t].tile_r, bt.units[t].tile_c); area_allies_in_tiles(bt, e, r, cc, false, tiles) } else { let (x, y) = (bt.units[t].x, bt.units[t].y); area_allies(bt, e, x, y, radius) };
            for u in area {
                if u == t || (no_air && bt.units[u].is_flying()) { continue; }
                let atk = bt.units[e].s().atk;
                if bt.units[u].alive && atk * scale > 0.0 { bt.deal_damage(Some(e), u, crate::sim::attack::DmgOpts { amount: atk * scale, typ: typ.clone(), can_dodge: Some(dodge), is_skill: true, tags: vec!["enemyAbility".into(), "splash".into()], ..Default::default() }); }
                if let Some(f) = &on_each { if bt.units[u].alive { f(bt, e, u); } }
            }
            false
        }), ..Default::default() }
}
/// archetypes.js lowHpBuff(ratio, mods, key): below `ratio` HP once, a persistent buff
fn low_hp_buff(ratio: f64, mods: Mods, key: &'static str) -> Ability {
    Ability { taken: ab_fn(move |_c, bt, e, a| {
        if a.getb("on") || !(bt.units[e].hp_ratio() < ratio) { return false; }
        a.set("on", true.into());
        let mut bs = BuffSpec::new(key); bs.mods = Some(mods.clone()); bs.persist = true; bs.visible = true; bt.add_buff(e, bs);
        false
    }), ..Default::default() }
}
/// archetypes.js frontGuard(cut, face): phys / arts damage from allies on its facing side × (1 − cut); `face` turns it
fn front_guard(cut: f64, face: Rc<dyn Fn(&mut Battle, UId, &Rc<Ability>)>) -> Ability {
    Ability {
        spawn: spawn_fn(|bt, e, a| { a.set("facing", (-1.0).into()); a.set("px", bt.units[e].x.into()); }),
        tick: tick_fn(move |bt, e, a, _dt| face(bt, e, a)),
        hit_in: ab_fn(move |c, bt, e, a| {
            let s = match c.source { Some(s) if bt.units[s].side == Side::Ally => s, _ => return false };
            let d = match &c.info { Some(d) => d.clone(), None => return false };
            let ty = d.borrow().typ.clone();
            if (ty != "phys" && ty != "arts") || !(cut > 0.0) { return false; }
            if (bt.units[s].x - bt.units[e].x) * a.getn("facing") > 1e-6 { d.borrow_mut().mul *= crate::jsmath::max(0.0, 1.0 - cut); }
            false
        }), ..Default::default() }
}

/// archetypes.js prisoner(ab, { freeAll })
fn prisoner(ab: &EnemyAb, free_all: bool) -> Ability {
    let t = |k: &str| ab.t(&[k]).unwrap_or(0.0);
    let times = crate::jsmath::max(1.0, crate::jsmath::round(ab.t(&["confinement.times"]).unwrap_or(4.0)));
    let (c_aspd, c_def) = (t("confinement.attack_speed"), t("confinement.def"));
    let (l_atk, l_dp, l_res, l_hp) = (t("liberty.atk"), t("liberty.def_penetrate"), t("liberty.magic_resistance"), t("liberty.hp_recovery_per_sec"));
    let liberate: AbUnitFn = Rc::new(move |bt: &mut Battle, e: UId, a: &Rc<Ability>| {
        if a.getb("free") || !bt.units[e].alive { return; }
        a.set("free", true.into());
        bt.remove_buff_key(e, "ab:confined");
        let mut bs = BuffSpec::new("ab:liberty"); bs.persist = true; bs.visible = true;
        bs.mods = Some(vec![("atkPct".into(), l_atk), ("defIgnorePct".into(), l_dp), ("resFlat".into(), l_res), ("hpRegen".into(), l_hp)]);
        bt.add_buff(e, bs);
        set_form(bt, e, "liberty");
        if free_all && !bt.mem.contains_key("enemies:freedAll") {
            // "第一次解放时同时解放全场敌人"
            bt.mem.insert("enemies:freedAll".into(), true.into());
            let alive: Vec<UId> = bt.enemies.iter().copied().filter(|&o| bt.units[o].alive).collect();
            for o in alive {
                let list = super::enemies::ab_of_opt(bt, o).map(|ab| ab.borrow().list.clone()).unwrap_or_default();
                for x in list { if let Some(f) = x.liberate.clone() { if !x.getb("free") { f(bt, o, &x); } } }
            }
        }
    });
    let lib2 = liberate.clone();
    Ability {
        liberate: Some(liberate),
        spawn: spawn_fn(move |bt, e, a| {
            a.set("n", 0.into()); a.set("free", false.into());
            let mut bs = BuffSpec::new("ab:confined"); bs.persist = true; bs.visible = true;
            bs.mods = Some(vec![("aspd".into(), c_aspd), ("defFlat".into(), c_def)]);
            bt.add_buff(e, bs);
        }),
        before: ab_fn(move |_c, bt, e, a| {
            if a.getb("free") { return false; }
            let n = a.getn("n") + 1.0; a.set("n", n.into());
            if n >= times { lib2(bt, e, a); } else if n == times - 1.0 { set_form(bt, e, "warning"); }
            false
        }),
        ..Default::default()
    }
}

/// hurt(b, src, tgt, amount, type, { ignoreSelect, tags })
pub fn hurt_with(b: &mut Battle, src: UId, t: UId, amount: f64, typ: &str, ignore_select: bool, tags: &[&str]) -> f64 {
    if !b.units[t].alive || !(amount > 0.0) { return 0.0; }
    let mut tg = vec!["enemyAbility".to_string()]; tg.extend(tags.iter().map(|x| x.to_string()));
    b.deal_damage(Some(src), t, crate::sim::attack::DmgOpts { amount, typ: typ.into(), can_dodge: Some(false), is_skill: true, ignore_select, tags: tg, ..Default::default() })
}
/// archetypes.js blockWeight(n)
fn block_weight(n: f64) -> Ability { Ability { spawn: spawn_fn(move |bt, e, _a| { bt.units[e].block_weight = n; }), ..Default::default() } }
/// special.js kitFirstAoe(ab): block weight 3; the first attack that lands splashes ATK × scale phys around its target (radius 1)
fn first_aoe(ab: &EnemyAb) -> Vec<Ability> {
    let scale = ab.t(&["AOEAttack.atk_scale"]).unwrap_or(0.0);
    vec![block_weight(3.0), Ability {
        before: ab_fn(|_c, _bt, _e, a| { if !a.getb("done") && !a.getb("cast") { a.set("cast", true.into()); } false }),
        dealt: ab_fn(move |c, bt, e, a| {
            if a.getb("done") { return false; }
            a.set("done", true.into());
            let t = match c.target { Some(t) => t, None => return false };
            let (x, y) = (bt.units[t].x, bt.units[t].y);
            for u in bt.allies_in_radius(x, y, 1.0, None, false) {
                if u != t { let atk = bt.units[e].s().atk; hurt_with(bt, e, u, atk * scale, "phys", true, &["aoeAttack"]); }
            }
            false
        }),
        ..Default::default()
    }]
}

/// helpers.js elem(b, src, tgt, el, amount): element gauge damage
pub fn elem(b: &mut Battle, src: UId, t: UId, el: &str, amount: f64) -> f64 {
    if !b.units[t].alive || !(amount > 0.0) { return 0.0; }
    b.deal_damage(Some(src), t, crate::sim::attack::DmgOpts { amount, typ: "element".into(), element: Some(el.into()), tags: vec!["enemyAbility".into()], ..Default::default() })
}
/// archetypes.js ep(el, ratio): element damage on every attack hit
fn ep(el: &'static str, ratio: f64) -> Ability {
    Ability { dealt: ab_fn(move |c, bt, e, _a| { if ratio > 0.0 { if let Some(t) = c.target { let atk = bt.units[e].s().atk; elem(bt, e, t, el, atk * ratio); } } false }), ..Default::default() }
}
/// helpers.js nthOf(s): sp + 1, else NTH_ATTACK (3)
pub(crate) fn nth_of(s: Option<&Value>) -> f64 { match s.map(|x| super::kits::num(x.get("sp"), 0.0)) { Some(sp) if sp > 0.0 => sp + 1.0, _ => 3.0 } }
/// archetypes.js nthAttackStatus(n, key, dur, sil)
/// SH_DEV_FIXES=silence (upstream 2642b104), for a silenceable one (sil: 粉碎攻坚手 / 组长 and 码头水手 / 水手长's stuncombat): the
/// ability is no longer switched off by silence — attacks keep charging the count while silenced, the count stops at the
/// trigger (n − 1) and waits, and the first attack after the silence ends fires the status (then the count restarts at 0).
/// Off = 0.4.1: the whole ability is silenced, so attacks during a silence do not count at all. The unsilenceable caller
/// (sil false) is the same either way.
fn nth_attack_status(n: f64, key: &'static str, dur: f64, sil: bool) -> Ability {
    if sil && crate::devfix::on(crate::devfix::SILENCE) {
        return Ability { sil: false,
            spawn: spawn_fn(|_bt, _e, a| a.set("n", 0.0.into())),
            attack: ab_fn(move |c, bt, e, a| {
                let cnt = a.getn("n");
                if cnt < n - 1.0 { a.set("n", (cnt + 1.0).into()); return false; }
                if bt.units[e].s().flags.has("silence") { return false; }
                a.set("n", 0.0.into());
                nth_status_fire(c, bt, e, key, dur);
                false
            }),
            ..Default::default() };
    }
    Ability { sil,
        spawn: spawn_fn(|_bt, _e, a| a.set("n", 0.0.into())),
        attack: ab_fn(move |c, bt, e, a| {
            let k = a.getn("n") + 1.0; a.set("n", k.into());
            if k % n != 0.0 { return false; }
            nth_status_fire(c, bt, e, key, dur);
            false
        }),
        ..Default::default() }
}
/// nthAttackStatus's trigger: the status on every attacked target still alive and on the deployment it was attacked on
fn nth_status_fire(c: &mut Ctx, bt: &mut Battle, e: UId, key: &'static str, dur: f64) {
    let deps = c.extra.get("targetDeployments").and_then(|x| x.as_array()).cloned();
    for t in c.targets.clone() {
        let moved = deps.as_ref().map(|d| d.iter().find(|p| p[0].as_u64() == Some(t as u64)).and_then(|p| p[1].as_u64()) != Some(bt.units[t].deploy_seq)).unwrap_or(false);
        if !bt.units[t].alive || !(dur > 0.0) || moved { continue; }
        bt.apply_status(t, key, crate::sim::status::StatusOpts { duration: Some(dur), source: Some(e), ..Default::default() });
    }
}
/// special.js kitRush(ab): 萨卡兹穿刺手 accelerates while walking; the first hit after that deals moveSpeed × scale
fn rush(ab: &EnemyAb) -> Ability {
    let ms = ab.t(&["rush.dlancer_t[trigger].move_speed"]).unwrap_or(0.0);
    let iv = ab.t(&["rush.dlancer_t[trigger].interval"]).unwrap_or(0.5);
    let max = ab.t(&["rush.dlancer_t[trigger].trig_cnt"]).unwrap_or(0.0).max(0.0).floor();
    let scale = ab.t(&["firstattack.atk_scale"]).unwrap_or(0.0);
    fn held(b: &Battle, e: UId) -> bool { b.units[e].buffs.iter().any(|x| { let s = x.borrow(); s.status.as_deref() == Some("stun") || s.status.as_deref() == Some("bind") }) }
    fn stop(b: &mut Battle, e: UId, a: &Ability) { a.set("on", false.into()); a.set("n", 0.0.into()); b.remove_buff_key(e, "ab:rush"); }
    Ability { iv: 0.1,
        spawn: spawn_fn(|bt, e, a| { let on = bt.units[e].blocked_by.is_none() && !held(bt, e); a.set("on", on.into()); a.set("n", 0.0.into()); a.set("tries", 0.0.into()); a.set("acc", 0.0.into()); }),
        tick: tick_fn(move |bt, e, a, dt| {
            if held(bt, e) { if a.getb("on") { stop(bt, e, a); } return; }
            if !a.getb("on") { if bt.units[e].blocked_by.is_none() { a.set("on", true.into()); a.set("tries", 0.0.into()); a.set("acc", 0.0.into()); } return; }
            if a.getn("tries") >= max || !(iv > 0.0) { return; }
            let mut acc = a.getn("acc") + dt; let (mut tries, mut n) = (a.getn("tries"), a.getn("n"));
            let mut grew = false; let mut guard = 0;
            while acc >= iv - 1e-9 && tries < max && guard < 8 { guard += 1; acc -= iv; tries += 1.0; n += 1.0; grew = true; }
            a.set("acc", acc.into()); a.set("tries", tries.into()); a.set("n", n.into());
            if grew { let mut bs = BuffSpec::new("ab:rush"); bs.mods = Some(vec![("moveMul".into(), 1.0 + ms * n)]); bs.persist = true; bt.add_buff(e, bs); }
        }),
        dealt: ab_fn(move |c, bt, e, a| {
            if !a.getb("on") { return false; }
            let amount = bt.units[e].s().move_speed * scale;
            stop(bt, e, a);
            if let Some(t) = c.target { if bt.units[t].alive && amount > 0.0 {
                bt.deal_damage(Some(e), t, crate::sim::attack::DmgOpts { amount, typ: "phys".into(), can_dodge: Some(false), is_skill: true, no_sp: true, tags: vec!["enemyAbility".into(), "rush".into()], ..Default::default() });
            } }
            false
        }),
        ..Default::default() }
}

/// archetypes.js allyAura(r, key, mods): a visible timed buff on every ally within r (隐匿 ones included)
fn ally_aura(r: f64, key: &'static str, mods: Mods) -> Ability {
    Ability { sil: true, iv: 0.5, tick: tick_fn(move |bt, e, _a, _dt| {
        let (x, y) = (bt.units[e].x, bt.units[e].y);
        for u in bt.allies_in_radius(x, y, r, None, false) { let mut bs = BuffSpec::new(key); bs.duration = Some(0.6); bs.refresh = Some(Refresh::Replace); bs.mods = Some(mods.clone()); bs.visible = true; bt.add_buff(u, bs); }
    }), ..Default::default() }
}
/// archetypes.js maxTargets(n)
fn max_targets(n: f64) -> Ability { Ability { spawn: spawn_fn(move |bt, e, _a| { if n > 1.0 { bt.units[e].eprofile.max_targets = n; } }), ..Default::default() } }
/// helpers.js expose(b, u, dur, scale)
pub fn expose(b: &mut Battle, u: UId, dur: f64, scale: f64) {
    if !b.units[u].alive || !(dur > 0.0) { return; }
    let mut bs = BuffSpec::new("ab:exposed"); bs.duration = Some(dur); bs.refresh = Some(Refresh::Extend); bs.mods = Some(vec![("dmgTakenMul".into(), scale)]); bs.visible = true;
    b.add_buff(u, bs);
}
/// special.js kitExposeOnHit(ab): its attackers are exposed
fn expose_on_hit(ab: &EnemyAb) -> Ability {
    let (dur, scale) = (ab.t(&["Expose.weak[limit]"]).unwrap_or(0.0), ab.t(&["Expose.damage_scale"]).unwrap_or(1.0));
    Ability { sil: true, taken: ab_fn(move |c, bt, _e, _a| {
        if let Some(s) = c.source { if bt.units[s].side == Side::Ally && bt.units[s].alive && bt.units[s].kind != Kind::Device { expose(bt, s, dur, scale); } }
        false
    }), ..Default::default() }
}

/// helpers.js zone(b, { x, y, r, life, iv, tick, pick }): every iv s, tick on the allies in the area until life runs out
pub fn zone(b: &mut Battle, x: f64, y: f64, r: f64, life: f64, iv: f64, tick: Rc<dyn Fn(&mut Battle, Vec<UId>)>, pick: Option<Rc<dyn Fn(&mut Battle, f64, f64, f64) -> Vec<UId>>>) {
    let left = Rc::new(std::cell::Cell::new(life));
    b.every(iv, Rc::new(move |bt: &mut Battle, h: &crate::sim::hooks::SchedRef| {
        let units = match &pick { Some(p) => p(bt, x, y, r), None => bt.allies_in_radius(x, y, r, None, false) };
        tick(bt, units);
        left.set(left.get() - iv);
        if left.get() <= 1e-6 { h.borrow_mut().cancelled = true; }
    }), crate::sim::hooks::Owner::None, false);
}
/// archetypes.js dmgZone(b, src, x, y, r, life, iv, amount, type, kind): `amount` per tick to the allies areaAllies picks
/// (src None: a sourceless zone)
pub fn dmg_zone(b: &mut Battle, src: Option<UId>, x: f64, y: f64, r: f64, life: f64, iv: f64, amount: f64, typ: &'static str, kind: &'static str) { dmg_zone_air(b, src, x, y, r, life, iv, amount, typ, kind, false) }
/// dmgZone(…, { noAir }): a flying ally standing in it is skipped
pub fn dmg_zone_air(b: &mut Battle, src: Option<UId>, x: f64, y: f64, r: f64, life: f64, iv: f64, amount: f64, typ: &'static str, kind: &'static str, no_air: bool) {
    zone(b, x, y, r, life, iv, Rc::new(move |bt: &mut Battle, units: Vec<UId>| {
        for u in units {
            if !bt.units[u].alive || !(amount > 0.0) { continue; }
            bt.deal_damage(src, u, crate::sim::attack::DmgOpts { amount, typ: typ.into(), can_dodge: Some(false), is_skill: true, tags: vec!["enemyAbility".into(), kind.into()], ..Default::default() });
        }
    }), Some(Rc::new(move |bt: &mut Battle, zx: f64, zy: f64, zr: f64| {
        let list = bt.allies_in_radius(zx, zy, zr, None, false);
        let l: Vec<UId> = list.into_iter().filter(|&a| aura_selectable(bt, a) && !(bt.units[a].s().flags.has("liftoff") && bt.evades_ground(src, a))).collect();
        l.into_iter().filter(|&a| !(no_air && bt.units[a].is_flying())).collect()
    })));
}
/// archetypes.js pollution(b, src, x, y, r, life, low, high): 【污染秽蚀】 true damage per second (ground low, else high)
pub fn pollution(b: &mut Battle, src: UId, x: f64, y: f64, r: f64, life: f64, low: f64, high: f64) {
    zone(b, x, y, r, life, 1.0, Rc::new(move |bt: &mut Battle, units: Vec<UId>| {
        for u in units {
            let v = if bt.units[u].ground { low } else { high };
            let at = bt.units[u].mem.get("pollutedAt").and_then(|x| x.as_f64()).unwrap_or(f64::NEG_INFINITY);
            if !(v > 0.0) || bt.time - at < 1.0 - 1e-6 { continue; }
            bt.units[u].mem.insert("pollutedAt".into(), bt.time.into());
            hurt_with(bt, src, u, v, "true", true, &["pollution"]);
        }
    }), None);
}
/// times.js kitBlades(ab): ATK while it holds its blades (one per attack); death: unspent blades → children
fn blades(ab: &EnemyAb) -> Ability {
    let cnt = ab.t(&["DeadSpawn.cnt"]).unwrap_or(0.0); let add = ab.t(&["DeadSpawn.cnt_add"]).unwrap_or(0.0); let atk = ab.t(&["Atkup.atk", "AtkUp.atk"]).unwrap_or(0.0);
    let key = ab.t_s.get("DeadSpawn.enemy_key").and_then(|x| x.as_str()).map(|s| s.to_string());
    Ability {
        spawn: spawn_fn(move |bt, e, a| { a.set("used", 0.0.into()); if cnt > 0.0 && atk != 0.0 { let mut bs = BuffSpec::new("ab:blade"); bs.mods = Some(vec![("atkPct".into(), atk)]); bs.persist = true; bs.visible = true; bt.add_buff(e, bs); } }),
        attack: ab_fn(move |_c, bt, e, a| {
            if a.getn("used") >= cnt { return false; }
            let n = a.getn("used") + 1.0; a.set("used", n.into());
            if n < cnt { return false; }
            bt.remove_buff_key(e, "ab:blade");
            a.set("clearCd", true.into());
            false
        }),
        tick: tick_fn(|bt, e, a, _dt| { if a.getb("clearCd") { a.set("clearCd", false.into()); bt.units[e].atk_cd = 0.0; } }),
        death: ab_fn(move |c, bt, e, a| { if c.reason.as_deref() == Some("killed") { if let Some(k) = &key { spawn_children(bt, e, k, crate::jsmath::max(1.0, cnt + add * a.getn("used")), ChildOpts::default()); } } false }),
        ..Default::default() }
}
/// archetypes.js kitPolluted(ab): death → 【污染秽蚀】 zone
fn polluted(ab: &EnemyAb) -> Ability {
    let (r, life, low, high) = (ab.t(&["PollutedDie.projectile_range"]).unwrap_or(1.0), ab.t(&["PollutedDie.projectile_life_time"]).unwrap_or(0.0), ab.t(&["PollutedDie.polluted_damage_low"]).unwrap_or(0.0), ab.t(&["PollutedDie.polluted_damage_high"]).unwrap_or(0.0));
    Ability { sil: true, death: ab_fn(move |c, bt, e, _a| { if c.reason.as_deref() == Some("killed") { let (x, y) = (bt.units[e].x, bt.units[e].y); pollution(bt, e, x, y, r, life, low, high); } false }), ..Default::default() }
}
/// special.js kitChimera(ab): on infection terrain its attacks turn arts, plus the 源石污染 aura (SP recovery, 50 true / 0.5 s)
fn chimera(ab: &EnemyAb) -> Ability {
    let (dmg, spr) = (ab.t(&["OrigAura.damage"]).unwrap_or(0.0), ab.t(&["OrigAura.sp_recover_ratio"]).unwrap_or(0.0));
    fn activate(bt: &mut Battle, e: UId, a: &Ability) {
        if a.getb("on") || !on_terrain(bt, e, "infection") { return; }
        a.set("on", true.into());
        if let Some(x) = super::enemies::ab_of_opt(bt, e) { x.borrow_mut().atk_type = Some("arts".into()); }
    }
    Ability { iv: 0.25,
        hit_out: ab_fn(|c, bt, e, a| {
            let d = match &c.info { Some(d) => d.clone(), None => return false };
            if d.borrow().is_attack && !a.getb("on") { activate(bt, e, a); if a.getb("on") { d.borrow_mut().typ = "arts".into(); } }
            false
        }),
        tick: tick_fn(move |bt, e, a, _dt| {
            activate(bt, e, a);
            if !a.getb("on") { return; }
            let mut acc = a.getn("acc") + 0.25;
            let pulse = acc >= 0.5 - 1e-9;
            if pulse { acc -= 0.5; }
            a.set("acc", acc.into());
            let (x, y) = (bt.units[e].x, bt.units[e].y);
            for u in bt.allies_in_radius(x, y, 1.2, None, false) {
                let mut bs = BuffSpec::new("ab:originium"); bs.duration = Some(0.35); bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("spRecoveryMul".into(), crate::jsmath::max(0.0, 1.0 + spr))]); bs.visible = true; bt.add_buff(u, bs);
                let at = bt.units[u].mem.get("chimeraAt").and_then(|x| x.as_f64()).unwrap_or(f64::NEG_INFINITY);
                if !pulse || !(dmg > 0.0) || bt.time - at < 0.5 - 1e-6 { continue; }
                bt.units[u].mem.insert("chimeraAt".into(), bt.time.into());
                bt.deal_damage(Some(e), u, crate::sim::attack::DmgOpts { amount: dmg, typ: "true".into(), can_dodge: Some(false), sourceless: true, attack_type: Some("BUFF".into()), apply_way: Some("NONE".into()), tags: vec!["dot".into(), "pollution".into()], ..Default::default() });
            }
        }),
        ..Default::default() }
}
/// EnemySkipWaitCheckPoint (element.js kitNucleus, upstream 133201de): a WAIT checkpoint the enemy stands at — tile (r, c) —
/// ends now (ai.js updateEnemy's wait leg), when the route goes on from it: a stay route (helpers.js stayRoute: a wait, then
/// its own tile as the end) is no checkpoint, and skipping it would leak the enemy where it stands. True = skipped.
fn skip_wait_checkpoint(rt: &mut crate::sim::ai::RouteState, r: f64, c: f64) -> bool {
    if !rt.legs.get(rt.leg_idx).map(|l| l.t == "wait").unwrap_or(false) { return false; }
    if !rt.legs[rt.leg_idx + 1..].iter().any(|l| l.t != "move" || l.r != r || l.c != c) { return false; }
    rt.wait_left = None; rt.leg_idx += 1; rt.pts = None;
    true
}
/// element.js kitNucleus(ab) 元核孽生者 / 异光体孽生者: the first damage taken starts its combat state (speed ×, neural pulse around it)
/// SH_DEV_FIXES=spawner (upstream bef1a5a6 round 107 + 133201de round 109, DESIGN §37.508; PRTS 元核孽生者 「初始处于【待命】状态：
/// 不进行普通攻击」, the client prefab: Default mode an EmptyActiveAbility, mode "1" (临战) a MeleeAttack, dslntf_tr_1
/// ON_TAKE_DAMAGE switching to mode 1): no normal attack until its first damage (profile noAttack), then it melees its
/// blocker; the 临战 speed is the MOVE_SPEED MULTIPLIER ×(1 + `0.move_speed`) (4 → ×5, PRTS 「移动速度+400%」), and
/// EnemySkipWaitCheckPoint: a WAIT checkpoint it stands at ends at once — unless the route does not go on from it (a stay
/// route: only a move to its own tile follows). Off = 0.4.1: it attacks from the start and 临战 is ×`0.move_speed` (×4).
fn nucleus(ab: &EnemyAb) -> Ability {
    let fix = crate::devfix::on(crate::devfix::SPAWNER);
    let ms = if fix { 1.0 + ab.t(&["0.move_speed"]).unwrap_or(0.0) } else { ab.t(&["0.move_speed"]).unwrap_or(1.0) };
    let (iv, r, ratio) = (ab.t(&["1.interval"]).unwrap_or(1.0), ab.t(&["1.range_radius"]).unwrap_or(0.0), ab.t(&["1.ep_damage_ratio"]).unwrap_or(0.0));
    Ability { iv,
        spawn: if fix { spawn_fn(|bt, e, _a| bt.units[e].eprofile.no_attack = true) } else { None },
        taken: ab_fn(move |_c, bt, e, a| {
            if a.getb("on") { return false; }
            a.set("on", true.into());
            if fix { bt.units[e].eprofile.no_attack = false; }
            let mut bs = BuffSpec::new("ab:combat"); bs.persist = true; bs.visible = true; bs.mods = Some(vec![("moveMul".into(), ms)]); bt.add_buff(e, bs);
            if fix {
                let (r, c) = (crate::jsmath::round(bt.units[e].y), crate::jsmath::round(bt.units[e].x));
                skip_wait_checkpoint(&mut bt.units[e].route, r, c);
            }
            false
        }),
        tick: tick_fn(move |bt, e, a, _dt| {
            if !a.getb("on") { return; }
            let (x, y) = (bt.units[e].x, bt.units[e].y);
            for u in area_allies(bt, e, x, y, r) { let atk = bt.units[e].s().atk; elem(bt, e, u, "neural", atk * ratio); }
        }),
        ..Default::default() }
}

/// helpers.js canCast(e, sil, b): alive, on the field, not stunned, not silenced (sil), not 失衡
pub fn can_cast(b: &mut Battle, e: UId, sil: bool) -> bool {
    if !b.units[e].alive || b.units[e].hidden { return false; }
    let f = b.units[e].s().flags;
    !f.has("stun") && !(sil && f.has("silence")) && !unbalanced_now(b, e)
}
pub(crate) fn rtv(ab: &EnemyAb, k: &str, d: f64) -> f64 { super::kits::num(ab.t.get(k), d) }
pub(crate) fn rsv(ab: &EnemyAb, k: &str) -> String { ab.t_s.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string() }
pub(crate) fn skb(s: Option<&Value>, k: &str, d: f64) -> f64 { super::kits::num(s.and_then(|x| x.get("bb")).and_then(|b| b.get(k)), d) }
pub(crate) fn sknum(s: Option<&Value>, k: &str) -> f64 { super::kits::num(s.and_then(|x| x.get(k)), 0.0) }
/// archetypes.js skill(s, fire, { cond, sil }): a cooldown ability (cd / icd from the skill table)
pub(crate) fn cd_skill(s: Option<&Value>, fire: AbUnitFn, sil: bool, cond: Option<Rc<dyn Fn(&mut Battle, UId, &Rc<Ability>) -> bool>>) -> Option<Ability> {
    let s = s?;
    Some(Ability { sil, cd: Some(sknum(Some(s), "cd")), icd: sknum(Some(s), "icd"), fire: Some(fire), cond, pr: sknum(Some(s), "pr"), ..Default::default() })
}
/// helpers.js attackSkillOf(key, prefabKey, own): the attack-turn fields of an attack-class skill (ENEMY_ATTACK_SKILL_CLIP, ids.rs)
fn with_turn(b: &Battle, mut a: Ability, key: &str, pk: &str, own: bool) -> Ability {
    if let Some(clip) = super::ids::attack_skill_clip(b, key, pk) { a.atk = true; a.clip = clip; a.own = own; }
    a
}
/// regulation.js timed(sk, fire, { sil }): spEvery when only an SP cost, else a cooldown skill
pub(crate) fn timed(s: Option<&Value>, fire: AbUnitFn, sil: bool) -> Option<Ability> { timed_c(s, fire, sil, None) }
/// timed(sk, fire, { sil, cond })
pub(crate) fn timed_c(s: Option<&Value>, fire: AbUnitFn, sil: bool, cond: Option<Rc<dyn Fn(&mut Battle, UId, &Rc<Ability>) -> bool>>) -> Option<Ability> {
    let sv = s?;
    let (sp, cd) = (sknum(Some(sv), "sp"), sknum(Some(sv), "cd"));
    if sp > 0.0 && !(cd > 0.0) {
        return Some(Ability { tick: tick_fn(move |bt, e, a, dt| {
            if !can_cast(bt, e, sil) { return; }
            let acc = a.getn("spacc") + dt; a.set("spacc", acc.into());
            if acc + 1e-9 < sp { return; }
            a.set("spacc", 0.0.into());
            fire(bt, e, a);
        }), sil, ..Default::default() });
    }
    if cd > 0.0 { return cd_skill(s, fire, sil, cond); }
    None
}
/// regulation.js replaceLater(b, e, key, delay, n)
fn replace_later_n(b: &mut Battle, e: UId, key: &str, delay: f64, n: f64) {
    if key.is_empty() || !(n > 0.0) { return; }
    let o = ChildOpts { pos: Some((b.units[e].y, b.units[e].x)), route: Some(remaining_route(b, e)), count_in_total: child_cit(), mods: None };
    if !(delay > 0.0) { spawn_children(b, e, key, n, o); return; }
    let k = key.to_string();
    b.after(delay, Rc::new(move |bt: &mut Battle, _s| { spawn_children(bt, e, &k, n, o.clone()); }), crate::sim::hooks::Owner::None, true);
}
/// battle.allies(): deployed allies (no devices)
pub(crate) fn allies_all(b: &Battle) -> Vec<UId> { b.ally_units.iter().copied().filter(|&a| b.units[a].alive && b.units[a].deployed && b.units[a].kind != Kind::Device).collect() }
/// helpers.js stayRoute(e, secs)
pub(crate) fn stay_route(b: &Battle, e: UId) -> Value {
    let p = json!([crate::jsmath::round(b.units[e].y), crate::jsmath::round(b.units[e].x)]);
    json!({ "motion": if b.units[e].motion == "FLY" { "FLY" } else { "WALK" }, "start": p, "end": p, "steps": [{ "t": "wait", "s": 99999 }] })
}
/// regulation.js kitChghmr 战线推进者: the first attack after each block has ATK ×sheltr ×(1+atk), before DEF (0.4.1: the
/// amount, no longer the final multiplier)
fn chghmr(ab: &EnemyAb) -> Ability {
    // (12-20 dev) one 强击 mark at spawn and on each block release; the mark is spent by the next attack (×(1 + atk), not
    // while silenced); a target holding trap_sheltr_mode_0[effect] takes ×sheltr on every attack. The passive is not
    // silenceable, PowerHit is.
    let sheltr = rtv(ab, "DmgUp.sheltr_atk_scale", 2.5);
    let atk = skb(ab.sk.get("PowerHit"), "atk", 0.8);
    Ability {
        spawn: spawn_fn(|_bt, _e, a| a.set("armed", true.into())),
        unblocked: ab_fn(|_c, _bt, _e, a| { a.set("armed", true.into()); false }),
        hit_out: ab_fn(move |c, bt, e, a| {
            let d = match &c.info { Some(d) => d.clone(), None => return false };
            if !d.borrow().is_attack { return false; }
            if a.getb("armed") && !bt.units[e].s().flags.has("silence") { a.set("armed", false.into()); d.borrow_mut().amount *= 1.0 + atk; }
            if let Some(t) = c.target { if bt.units[t].find_buff("trap_sheltr_mode_0[effect]").is_some() { d.borrow_mut().amount *= sheltr; } }
            false
        }), ..Default::default() }
}
/// SH_DEV_FIXES=brass (upstream bef1a5a6 §37.504 + 133201de §37.508, PRTS 残党乐团管乐家 天赋): one stack every 0.5 s while
/// unblocked, as a FINAL_ADDITION (atkFinal, after the ATK percentages; buff template enemy_ltnclr[boost_atk]), and no stun —
/// the 10 s stun belongs to 沉郁变奏 (enemy_ltnclr[effect_ctlr], the Depressed audio state), which this mode has no signal
/// for. Off = 0.4.1: a stack every 1 s on atkFlat, and the stack-spending hit stuns its target for attack@stun_duration (10 s).
fn ltnclr(ab: &EnemyAb) -> Ability {
    let (flat, cap, stun) = (rtv(ab, "atkboostCore.atk", 30.0), rtv(ab, "atkboostCore.max_stack_count", 30.0), rtv(ab, "atkboostCore.attack@stun_duration", 10.0));
    let fix = crate::devfix::on(crate::devfix::BRASS);
    let (check, stat) = if fix { (0.5, "atkFinal") } else { (1.0, "atkFlat") };
    Ability {
        tick: tick_fn(move |bt, e, a, dt| {
            if bt.units[e].blocked_by.is_some() { return; }
            let acc = a.getn("acc") + dt;
            if acc + 1e-9 < check { a.set("acc", acc.into()); return; }
            a.set("acc", (acc - check).into());
            let st = crate::jsmath::min(cap, a.getn("stacks") + 1.0); a.set("stacks", st.into());
            let mut bs = BuffSpec::new("reg:boost"); bs.persist = true; bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![(stat.into(), flat * st)]); bt.add_buff(e, bs);
        }),
        dealt: ab_fn(move |c, bt, e, a| {
            if !(a.getn("stacks") > 0.0) { return false; }
            if !fix { if let Some(t) = c.target { if stun > 0.0 && bt.units[t].alive { bt.apply_status(t, "stun", crate::sim::status::StatusOpts { duration: Some(stun), source: Some(e), ..Default::default() }); } } }
            a.set("stacks", 0.0.into());
            bt.remove_buff_key(e, "reg:boost");
            false
        }), ..Default::default() }
}
/// JS Number(v) of a data value (undefined → NaN, null → 0, a numeric string → its number)
fn js_number(v: Option<&Value>) -> f64 {
    match v {
        None => f64::NAN, Some(Value::Null) => 0.0, Some(Value::Bool(b)) => if *b { 1.0 } else { 0.0 },
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => { let t = s.trim(); if t.is_empty() { 0.0 } else { t.parse::<f64>().unwrap_or(f64::NAN) } }
        _ => f64::NAN,
    }
}
/// regulation.js kitWingnt “投石机” / “榴弹炮”: the first attack throws one snowball (rawRangeRadius, else 2.5; a 'lob' shell,
/// hitDead) whose landing deals ATK × first_atk_scale phys on the plus-1 cross of tiles there; then melee only
fn wingnt(ab: &EnemyAb) -> Ability {
    let scale = rtv(ab, "FirstAttack.attack@first_atk_scale", 1.5);
    Ability {
        spawn: spawn_fn(|bt, e, _a| {
            let reach = js_number(bt.units[e].def.enemy().raw.get("stats").and_then(|s| s.get("rawRangeRadius")));
            bt.units[e].base.range_radius = if reach.is_finite() && reach > 0.0 { reach } else { 2.5 };
            bt.units[e].mem.insert("_profileMelee".into(), false.into());
            bt.units[e].mem.insert("_deferHit".into(), true.into());
        }),
        attack: ab_fn(move |c, bt, e, a| {
            if a.getb("thrown") { return false; }
            a.set("thrown", true.into());
            let atk = bt.units[e].s().atk * scale;
            bt.units[e].mem.insert("_profileMelee".into(), true.into());
            bt.units[e].mem.remove("_deferHit");
            bt.units[e].base.range_radius = 0.0;
            for t in c.targets.clone() {
                bt.add_projectile(crate::sim::projectiles::ProjSpec { from: e, from_xy: None, target: t, speed: crate::sim::projectiles::speed_of("lob"), source: Some(e), hit_dead: true, visual: "lob",
                    on_hit: Rc::new(move |b2: &mut Battle, _t: Option<UId>, x: f64, y: f64| {
                        let (r, col) = (crate::jsmath::round(y) as i32, crate::jsmath::round(x) as i32);
                        for u in area_allies_in_tiles(b2, e, r, col, true, 1) { hurt_tagged(b2, e, u, atk, "phys", false, &["splash", "snowball"]); }
                    }) });
            }
            false
        }), ..Default::default() }
}
/// SH_DEV_FIXES=direct: 马特奥的近卫 直击 (CrossBomb) by the official rules — upstream bef1a5a6 (round 107 kit audit) + 133201de
/// (round 109), PRTS 马特奥的近卫 「此技能仅自身未被阻挡，且所在行列（基于射线，碰撞判定）存在…我方单位时可触发」 「向目标方向发射2枚爆破弹，
/// 每枚爆破弹击中首个目标时爆炸，对1.1半径内的我方单位造成…物理伤害」: only while unblocked, the nearest ally it can target in its row
/// or column (direct_shot_pick: 迷彩 included, no reach — FarthestPointMovement `distance` 0) sets the direction; each of the
/// `times` bombs (BDGUAD_GAP 0.1 s apart: MultiRangedAttack `triggerDelta`) flies at BDGUAD_SPEED (5) at the first such ally
/// that way and bursts there for `atk_scale` × ATK physical on every ally within `projectile_range` (the burst radius, 1.1);
/// [ASSUMED upstream] a stun / silence or its death cancels the bombs not yet thrown. Off = 0.4.1: blocked or not, the
/// nearest ally within `projectile_range` (read as the reach) in its row / column takes `times` direct hits 0.3 s apart.
const BDGUAD_GAP: f64 = 0.1;
const BDGUAD_SPEED: f64 = 5.0;
fn bdguad_dev(sk: Option<Value>) -> Option<Ability> {
    fn aim(b: &mut Battle, e: UId) -> Option<UId> {
        let mut best: Option<UId> = None; let mut bd = f64::INFINITY;
        for u in allies_all(b) {
            if !direct_shot_pick(b, e, u) { continue; }
            let (dx, dy) = (b.units[u].x - b.units[e].x, b.units[u].y - b.units[e].y);
            if !(dy.abs() < 0.5 || dx.abs() < 0.5) { continue; }
            let d = crate::detmath::hypot(dx, dy);
            if best.is_none() || d < bd - 1e-9 || ((d - bd).abs() <= 1e-9 && b.units[u].id < b.units[best.unwrap()].id) { best = Some(u); bd = d; }
        }
        best
    }
    let radius = skb(sk.as_ref(), "projectile_range", 1.1);
    let times = crate::jsmath::max(1.0, crate::jsmath::min(4.0, skb(sk.as_ref(), "times", 2.0)));
    let scale = skb(sk.as_ref(), "atk_scale", 0.5);
    let fire: AbUnitFn = Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| {
        let t = match aim(bt, e) { Some(t) => t, None => return };
        let (dx, dy) = axis_to(bt.units[e].x, bt.units[e].y, bt.units[t].x, bt.units[t].y);
        let throw_bomb: Rc<dyn Fn(&mut Battle)> = Rc::new(move |b2: &mut Battle| {
            if !b2.units[e].alive || b2.units[e].hidden { return; }
            let f = b2.units[e].s().flags; if f.has("stun") || f.has("silence") { return; }
            let u = match first_on_line(b2, e, dx, dy, f64::INFINITY, &|b3: &mut Battle, o: UId| direct_shot_pick(b3, e, o)) { Some(u) => u, None => return };
            let atk = b2.units[e].s().atk * scale;
            b2.add_projectile(crate::sim::projectiles::ProjSpec { from: e, from_xy: None, target: u, speed: BDGUAD_SPEED, source: Some(e), hit_dead: true, visual: "enemy",
                on_hit: Rc::new(move |b3: &mut Battle, _t: Option<UId>, x: f64, y: f64| {
                    for v in area_allies(b3, e, x, y, radius) { hurt_tagged(b3, e, v, atk, "phys", true, &["crossBomb"]); }
                }) });
        });
        throw_bomb(bt);
        let mut i = 1.0;
        while i < times { let tb = throw_bomb.clone(); bt.after(BDGUAD_GAP * i, Rc::new(move |b2: &mut Battle, _s| tb(b2)), crate::sim::hooks::Owner::Unit(e), false); i += 1.0; }
    });
    let cond: Rc<dyn Fn(&mut Battle, UId, &Rc<Ability>) -> bool> = Rc::new(|bt: &mut Battle, e: UId, _a: &Rc<Ability>| bt.units[e].blocked_by.is_none() && aim(bt, e).is_some());
    cd_skill(sk.as_ref(), fire, true, Some(cond))
}
fn bdguad(ab: &EnemyAb) -> Vec<Ability> {
    let sk = ab.sk.get("CrossBomb").cloned();
    let dr = rtv(ab, "DmgResist.damage_resistance", 0.4);
    let mut out = vec![];
    if crate::devfix::on(crate::devfix::DIRECT) { if let Some(a) = bdguad_dev(sk.clone()) { out.push(a); } }
    let range = skb(sk.as_ref(), "projectile_range", 1.1);
    let times = crate::jsmath::max(1.0, crate::jsmath::min(4.0, skb(sk.as_ref(), "times", 2.0)));
    let scale = skb(sk.as_ref(), "atk_scale", 0.5);
    let fire: AbUnitFn = Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| {
        let (ex, ey) = (bt.units[e].x, bt.units[e].y);
        let mut best: Option<UId> = None; let mut bd = f64::INFINITY;
        for u in allies_all(bt) {
            let (ux, uy) = (bt.units[u].x, bt.units[u].y);
            if !((uy - ey).abs() < 0.5 || (ux - ex).abs() < 0.5) { continue; }
            let d = crate::detmath::hypot(ux - ex, uy - ey);
            if d > range + 1e-9 { continue; }
            if best.is_none() || d < bd || (d == bd && bt.units[u].id < bt.units[best.unwrap()].id) { best = Some(u); bd = d; }
        }
        let best = match best { Some(b) => b, None => return };
        let shot = Rc::new(move |b2: &mut Battle| { if b2.units[best].alive { let a = b2.units[e].s().atk; hurt(b2, e, best, a * scale, "phys"); } });
        shot(bt);
        let mut i = 1.0;
        while i < times { let s2 = shot.clone(); bt.after(0.3 * i, Rc::new(move |b2: &mut Battle, _s| s2(b2)), crate::sim::hooks::Owner::None, false); i += 1.0; }
    });
    let cond: Rc<dyn Fn(&mut Battle, UId, &Rc<Ability>) -> bool> = Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| {
        let (ex, ey) = (bt.units[e].x, bt.units[e].y);
        allies_all(bt).into_iter().any(|u| { let (ux, uy) = (bt.units[u].x, bt.units[u].y); ((uy - ey).abs() < 0.5 || (ux - ex).abs() < 0.5) && crate::detmath::hypot(ux - ex, uy - ey) <= range + 1e-9 })
    });
    if !crate::devfix::on(crate::devfix::DIRECT) { if let Some(a) = cd_skill(sk.as_ref(), fire, true, Some(cond)) { out.push(a); } }
    out.push(Ability { hit_in: ab_fn(move |c, bt, e, _a| {
        if bt.units[e].blocked_by.is_some() { return false; }
        if let Some(d) = &c.info { let t = d.borrow().typ.clone(); if t == "phys" || t == "arts" { d.borrow_mut().mul *= crate::jsmath::max(0.0, 1.0 - dr); } }
        false
    }), ..Default::default() });
    out
}
fn lrmzrd(ab: &EnemyAb) -> Vec<Ability> {
    let sk = ab.sk.get("summonFireball").cloned();
    let scale = skb(sk.as_ref(), "atk_scale", 1.0);
    let max_n = skb(sk.as_ref(), "max_projectile_count", 3.0);
    let frags: Rc<RefCell<Vec<(f64, f64)>>> = Default::default();
    let f1 = frags.clone();
    let mut out = vec![Ability { tick: tick_fn(move |bt, e, _a, dt| {
        let list = f1.borrow().clone();
        if list.is_empty() { return; }
        let mut next = vec![];
        for (ang, sc) in list {
            let ang = ang + 2.0 * dt;
            let x = bt.units[e].x + crate::detmath::cos(ang) * 1.0;
            let y = bt.units[e].y + crate::detmath::sin(ang) * 1.0;
            let mut spent = false;
            if let Some(&u) = area_allies(bt, e, x, y, 0.4).first() { let a = bt.units[e].s().atk; hurt(bt, e, u, a * sc, "arts"); spent = true; }
            if !spent { next.push((ang, sc)); }
        }
        *f1.borrow_mut() = next;
    }), ..Default::default() }];
    let f2 = frags.clone();
    if let Some(a) = timed(sk.as_ref(), Rc::new(move |_bt: &mut Battle, _e: UId, _a: &Rc<Ability>| {
        let n = f2.borrow().len() as f64;
        if n >= max_n { return; }
        f2.borrow_mut().push((n * 2.094, scale));
    }), false) { out.push(a); }
    out
}
fn accrit(ab: &EnemyAb) -> Ability {
    let (scale, dur) = (rtv(ab, "CriticalHit.damage_scale", 2.0), rtv(ab, "CriticalHit.duration", 5.0));
    let seen: Rc<RefCell<Vec<u32>>> = Default::default();
    Ability { hit_out: ab_fn(move |c, bt, _e, _a| {
        let t = match c.target { Some(t) => t, None => return false };
        let d = match &c.info { Some(d) => d.clone(), None => return false };
        let id = bt.units[t].id;
        if seen.borrow().contains(&id) { return false; }
        seen.borrow_mut().push(id);
        d.borrow_mut().mul *= scale;
        if dur > 0.0 { let mut bs = BuffSpec::new("reg:crit"); bs.duration = Some(dur); bs.flags = Some(Flags::of(&["healFree", "noHeal"])); bt.add_buff(t, bs); }
        false
    }), ..Default::default() }
}
fn on_killed(f: impl Fn(&mut Battle, UId) + 'static, sil: bool) -> Ability {
    Ability { sil, death: ab_fn(move |c, bt, e, _a| { if c.reason.as_deref() == Some("killed") { f(bt, e); } false }), ..Default::default() }
}
fn dklord(ab: &EnemyAb) -> Ability {
    let key = rsv(ab, "deathrattle.enemy_key"); let delay = rtv(ab, "deathrattle.delay", 1.0);
    let (step, cap) = (rtv(ab, "aura.atk", 0.0), rtv(ab, "aura.max_valid_stack_cnt", 6.0));
    let k2 = key.clone();
    Ability {
        tick: tick_fn(move |bt, e, _a, _dt| {
            if k2.is_empty() || !(step > 0.0) { return; }
            let n = crate::jsmath::min(cap, bt.enemies.iter().filter(|&&o| bt.units[o].alive && bt.units[o].def_id == k2).count() as f64);
            if n > 0.0 { let mut bs = BuffSpec::new("reg:lord"); bs.duration = Some(0.35); bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("atkPct".into(), step * n)]); bt.add_buff(e, bs); }
            else { bt.remove_buff_key(e, "reg:lord"); }
        }),
        death: ab_fn(move |c, bt, e, _a| { if c.reason.as_deref() == Some("killed") { replace_later_n(bt, e, &key, delay, 1.0); } false }),
        ..Default::default() }
}
/// regulation.js nearestAlly(b, src, from, range, seen)
pub(crate) fn nearest_ally(b: &mut Battle, src: UId, from: UId, range: f64, seen: &[u32]) -> Option<UId> {
    let (fx, fy) = (b.units[from].x, b.units[from].y);
    let mut best: Option<UId> = None; let mut bd = range;
    for u in area_allies(b, src, fx, fy, range) {
        if seen.contains(&b.units[u].id) { continue; }
        let d = crate::detmath::hypot(b.units[u].x - fx, b.units[u].y - fy);
        if d > range + 1e-9 { continue; }
        if best.is_none() || d < bd - 1e-9 || ((d - bd).abs() <= 1e-9 && b.units[u].id < b.units[best.unwrap()].id) { best = Some(u); bd = d; }
    }
    best
}
fn dkmage(ab: &EnemyAb) -> Vec<Ability> {
    let ratio = rtv(ab, "epdamage.attack@ep_damage_ratio", 0.0);
    let jumps = crate::jsmath::max(0.0, rtv(ab, "epdamage.attack@max_target", 4.0) - 1.0);
    let scale = rtv(ab, "epdamage.attack@chain.atk_scale", 0.85);
    let range = rtv(ab, "epdamage.attack@projectile_range", 1.6);
    let key = rsv(ab, "deathrattle.enemy_key"); let delay = rtv(ab, "deathrattle.delay", 1.0);
    let mut out = vec![];
    if ratio > 0.0 { out.push(ep("apoptosis", ratio)); }
    out.push(Ability { dealt: ab_fn(move |c, bt, e, _a| {
        let t = match c.target { Some(t) => t, None => return false };
        if !(jumps > 0.0) { return false; }
        let mut from = t; let mut seen = vec![bt.units[t].id]; let mut mul = scale;
        let mut i = 0.0;
        while i < jumps && i < 8.0 {
            let nxt = match nearest_ally(bt, e, from, range, &seen) { Some(n) => n, None => break };
            seen.push(bt.units[nxt].id);
            let a = bt.units[e].s().atk; hurt(bt, e, nxt, a * mul, "arts");
            if ratio > 0.0 { let a = bt.units[e].s().atk; elem(bt, e, nxt, "apoptosis", a * ratio * mul); }
            mul *= scale; from = nxt; i += 1.0;
        }
        false
    }), ..Default::default() });
    out.push(on_killed(move |bt, e| replace_later_n(bt, e, &key, delay, 1.0), false));
    out
}
fn dsfull(ab: &EnemyAb) -> Ability {
    let (p1, p2, mul, cnt) = (rtv(ab, "0.prob1", 0.2), rtv(ab, "0.prob2", 0.5), rtv(ab, "0.move_speed", 2.0), rtv(ab, "0.cnt", 1.0));
    let (k1, k2, k3) = (rsv(ab, "0.enemy_1"), rsv(ab, "0.enemy_2"), rsv(ab, "0.enemy_3"));
    on_killed(move |bt, e| {
        let r = bt.rng.next();
        let key = if r < p1 { &k1 } else if r < p1 + p2 { &k2 } else { &k3 };
        if key.is_empty() { return; }
        let o = ChildOpts { pos: Some((bt.units[e].y, bt.units[e].x)), route: Some(remaining_route(bt, e)), count_in_total: child_cit(), mods: None };
        for k in spawn_children(bt, e, key, cnt, o) { let mut bs = BuffSpec::new("reg:fast"); bs.persist = true; bs.mods = Some(vec![("moveMul".into(), mul)]); bt.add_buff(k, bs); }
    }, false)
}
fn harchn(ab: &EnemyAb) -> Vec<Ability> {
    let key = rsv(ab, "deathrattle.enemy_key"); let cnt = rtv(ab, "deathrattle.cnt", 4.0); let delay = rtv(ab, "deathrattle.delay", 0.2);
    let sk = ab.sk.get("SummonToken").cloned();
    let k2 = key.clone();
    let mut out = vec![on_killed(move |bt, e| replace_later_n(bt, e, &key, delay, cnt), true)];
    let k = sk.as_ref().and_then(|s| s.get("bs")).and_then(|b| b.get("enemy_key")).and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(|s| s.to_string()).unwrap_or(k2);
    let n = skb(sk.as_ref(), "cnt", 1.0);
    if let Some(a) = timed(sk.as_ref(), Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| {
        let o = ChildOpts { pos: Some((bt.units[e].y, bt.units[e].x)), route: Some(remaining_route(bt, e)), count_in_total: child_cit(), mods: None };
        spawn_children(bt, e, &k, n, o);
    }), true) { out.push(a); }
    out
}
fn acrefd(ab: &EnemyAb) -> Vec<Ability> {
    let (res, radius, bonus) = (rtv(ab, "refracting.magic_resistance", 70.0), rtv(ab, "refracting.range_radius", 1.2), rtv(ab, "refracting.acrefd[magic-resistance].magic_resistance", 10.0));
    vec![refraction(res, 0.0), on_killed(move |bt, e| {
        if !(bonus > 0.0) { return; }
        let (x, y) = (bt.units[e].x, bt.units[e].y);
        let mut best: Option<UId> = None;
        for o in bt.enemies_in_radius(x, y, radius, false) {
            if !bt.units[o].alive || o == e { continue; }
            let better = match best { None => true, Some(bb) => { let (ro, rb) = (bt.units[o].s().res, bt.units[bb].s().res); ro < rb || (ro == rb && bt.units[o].id < bt.units[bb].id) } };
            if better { best = Some(o); }
        }
        if let Some(bb) = best { let mut bs = BuffSpec::new("reg:res"); bs.persist = true; bs.mods = Some(vec![("resFlat".into(), bonus)]); bt.add_buff(bb, bs); }
    }, true)]
}

/// helpers.js watchDeaths(b, e)
pub(crate) fn watch_deaths(b: &mut Battle, e: UId) {
    let v = b.mem.entry("enemies:deathWatch".to_string()).or_insert(json!([]));
    if let Some(a) = v.as_array_mut() { if !a.iter().any(|x| x.as_u64() == Some(e as u64)) { a.push(json!(e)); } }
}
/// archetypes.js reborn({ dur }): the first knock-out ⇒ a `dur` s 重生 (invulnerable, untargetable, stunned) ⇒ form2 at full HP
fn reborn(dur: f64) -> Ability { reborn_with(dur, None, None) }
fn reborn_with(dur: f64, on_ko: RebornCb, on_reborn: RebornCb) -> Ability { reborn_inv(dur, 0.0, on_ko, on_reborn) }
type RebornCb = Option<Rc<dyn Fn(&mut Battle, UId)>>;
/// archetypes.js reborn({ dur, onKo, onReborn }) (hpRatio 1, no invincibility, no `during`)
fn reborn_inv(dur: f64, invincible: f64, on_ko: RebornCb, on_reborn: RebornCb) -> Ability { reborn_full(dur, 1.0, invincible, on_ko, on_reborn) }
fn reborn_full(dur: f64, hp_ratio: f64, invincible: f64, on_ko: RebornCb, on_reborn: RebornCb) -> Ability { reborn_all(dur, hp_ratio, invincible, false, on_ko, on_reborn) }
fn reborn_all(dur: f64, hp_ratio: f64, invincible: f64, inv_untargetable: bool, on_ko: RebornCb, on_reborn: RebornCb) -> Ability { reborn_x(dur, hp_ratio, invincible, inv_untargetable, on_ko, None, on_reborn) }
/// reborn({ …, during }): `during(b, e, t)` every tick of the 重生 (t = seconds since the knock-out)
fn reborn_x(dur: f64, hp_ratio: f64, invincible: f64, inv_untargetable: bool, on_ko: RebornCb, during: Option<Rc<dyn Fn(&mut Battle, UId, f64)>>, on_reborn: RebornCb) -> Ability {
    const KEY: &str = "ab:reborn";
    let finish: Rc<dyn Fn(&mut Battle, UId, &Ability)> = Rc::new(move |bt: &mut Battle, e: UId, a: &Ability| {
        if !bt.units[e].alive || a.st.borrow().get("state").and_then(|x| x.as_str()) != Some("reborn") { return; }
        a.set("state", "form2".into());
        bt.remove_buff_key(e, KEY);
        bt.units[e].eprofile.no_attack = a.getb("noAtk");
        if let Some(f) = &on_reborn { let f = f.clone(); bt.safe("enemies:onReborn", |b2| f(b2, e)); }
        let mh = bt.units[e].s().max_hp; bt.units[e].hp = crate::jsmath::max(1.0, mh * crate::jsmath::max(0.0, crate::jsmath::min(1.0, hp_ratio)));
        if invincible > 0.0 { let mut bs = BuffSpec::new("ab:reborn:inv"); bs.duration = Some(invincible); bs.visible = true; bs.flags = Some(if inv_untargetable { Flags::of(&["invulnerable", "untargetable"]) } else { Flags::of(&["invulnerable"]) }); bt.add_buff(e, bs); }
        bt.units[e].route.pts = None;
        bt.units[e].atk_cd = 0.0;
        rebirth_cooldowns(bt, e);
        set_form(bt, e, "form2");
    });
    Ability { killed: ab_fn(move |_c, bt, e, a| {
        if a.st.borrow().get("state").map(|x| !x.is_null()).unwrap_or(false) { return false; }
        a.set("state", "reborn".into());
        a.set("t0", bt.time.into());
        a.set("noAtk", bt.units[e].eprofile.no_attack.into());
        bt.units[e].unbalance_until = f64::NEG_INFINITY;
        rebirth_cleanse(bt, e);
        let mh = bt.units[e].s().max_hp; bt.units[e].hp = crate::jsmath::min(1.0, mh);
        if let Some(f) = &on_ko { let f = f.clone(); bt.safe("enemies:onKo", |b2| f(b2, e)); }
        if !(dur > 0.0) { finish(bt, e, a); return true; }
        bt.units[e].eprofile.no_attack = true;
        let mut bs = BuffSpec::new(KEY); bs.duration = Some(dur); bs.visible = true; bs.persist = true;
        bs.flags = Some(Flags::of(&["invulnerable", "untargetable", "unblockable", "noMove", "stun"]));
        if let Some(d) = during.clone() {
            let a3 = a.clone();
            bs.on_tick = Some(Rc::new(move |b2: &mut Battle, _u: UId, _b: &BuffRef, _dt: f64| { let t = b2.time - a3.getn("t0"); d(b2, e, t); }));
        }
        let (f2, a2) = (finish.clone(), a.clone());
        bs.on_expire = Some(Rc::new(move |b2: &mut Battle, _u: UId, _b: &BuffRef, _dt: f64| f2(b2, e, &a2)));
        bt.add_buff(e, bs);
        set_form(bt, e, "reborn");
        true
    }), ..Default::default() }
}
fn lfkght3(ab: &EnemyAb) -> Vec<Ability> {
    let sk = ab.sk.get("AtkDesWeaken").cloned();
    let (dur, atk) = (skb(sk.as_ref(), "duration", 25.0), skb(sk.as_ref(), "atk", -0.5));
    let mut out = vec![reborn(rtv(ab, "reborn.duration", 5.0))];
    if let Some(a) = timed(sk.as_ref(), Rc::new(move |bt: &mut Battle, _e: UId, _a: &Rc<Ability>| {
        let mut best: Option<UId> = None;
        for u in allies_all(bt) {
            let better = match best { None => true, Some(bb) => { let (x, y) = (bt.units[u].s().atk, bt.units[bb].s().atk); x > y || (x == y && bt.units[u].id < bt.units[bb].id) } };
            if better { best = Some(u); }
        }
        // the cut shows on that operator as the 'weaken' status icon (0.4.1); the fx is cosmetic
        if let Some(bb) = best { let mut bs = BuffSpec::new("reg:weaken"); bs.duration = Some(dur); bs.mods = Some(vec![("atkPct".into(), atk)]); bs.visible = true; bs.status = Some("weaken".into()); bt.add_buff(bb, bs); }
    }), true) { out.push(a); }
    out
}
fn acrefm(ab: &EnemyAb) -> Vec<Ability> {
    let (res, aspd, dur) = (rtv(ab, "refracting.magic_resistance", 70.0), rtv(ab, "refracting.attack_speed", -50.0), rtv(ab, "refracting.duration", 3.0));
    vec![refraction(res, 0.0), Ability { sil: true, taken: ab_fn(move |c, bt, _e, _a| {
        let arts = c.info.as_ref().map(|d| d.borrow().typ == "arts").unwrap_or(false);
        let s = match c.source { Some(s) if arts && bt.units[s].alive => s, _ => return false };
        if !(dur > 0.0) { return false; }
        let mut bs = BuffSpec::new("reg:refslow"); bs.duration = Some(dur); bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("aspd".into(), aspd)]); bt.add_buff(s, bs);
        false
    }), ..Default::default() }]
}
/// SH_DEV_FIXES=punish: 【责罚】's range (PRTS 萨卡兹子裔责罚者 「自身半径1.0范围内存在我方单位时可触发」; upstream PUNISH_RADIUS)
const PUNISH_RADIUS: f64 = 1.0;
/// regulation.js kitDfat 萨卡兹子裔责罚者 / 惩戒者: spCost 3 reads as the 4th attack (nthOf); Attack.enemy_key replaces it on
/// death (no delay).
/// SH_DEV_FIXES=punish (upstream 45f4a49c / PR #1084, the damage, and the 责罚者 part of 2642b104 / PR #1085, the charging,
/// merged by hand in ada7ab81; DESIGN §37.498 / §37.499): every strike that lands charges 【责罚】 (silenced or not — the
/// ability is no longer switched off by silence); once charged, its next attack turn casts it instead of striking when an
/// ally is within PUNISH_RADIUS (1.0): every ally there, the one it was about to strike too, takes 100 % ATK physical skill
/// damage and `stun` s of 晕眩 (not on a deployment the hit replaced), the strike is cancelled (targets cleared) and the
/// attack interval restarts as after a strike; with nobody in that radius the attack goes ahead and the skill stays
/// charged; silence blocks the cast only, so the first attack turn after a silence casts. Off = 0.4.1: every 4th landed
/// strike (silence stops the count) also stuns the allies within 1.25 (BOOM_RADIUS), no damage.
fn dfat(ab: &EnemyAb) -> Vec<Ability> {
    let sk = ab.sk.get("StunAttack").cloned();
    let n = nth_of(sk.as_ref()); let dur = skb(sk.as_ref(), "stun", 4.0);
    let key = rsv(ab, "Attack.enemy_key");
    if crate::devfix::on(crate::devfix::PUNISH) {
        return vec![Ability {
            spawn: spawn_fn(|_bt, _e, a| a.set("n", 0.0.into())),
            before: ab_fn(move |c, bt, e, a| {
                if a.getn("n") < n - 1.0 || bt.units[e].s().flags.has("silence") { return false; }
                let (x, y) = (bt.units[e].x, bt.units[e].y);
                let allies = area_allies(bt, e, x, y, PUNISH_RADIUS);
                if allies.is_empty() { return false; }
                a.set("n", 0.0.into());
                c.targets.clear();
                let iv = bt.units[e].s().interval; bt.units[e].atk_cd = iv;
                let atk = bt.units[e].s().atk;
                for u in allies {
                    if !bt.units[u].alive { continue; }
                    let seq = bt.units[u].deploy_seq;
                    hurt(bt, e, u, atk, "phys");
                    if bt.units[u].alive && bt.units[u].deploy_seq == seq && dur > 0.0 { bt.apply_status(u, "stun", crate::sim::status::StatusOpts { duration: Some(dur), source: Some(e), ..Default::default() }); }
                }
                false
            }),
            // a strike that landed charges the skill, silenced or not
            attack: ab_fn(move |_c, _bt, _e, a| { let k = a.getn("n"); if k < n - 1.0 { a.set("n", (k + 1.0).into()); } false }),
            ..Default::default() }, on_killed(move |bt, e| replace_later_n(bt, e, &key, 0.0, 1.0), false)];
    }
    vec![Ability { sil: true, attack: ab_fn(move |_c, bt, e, a| {
        let k = a.getn("n") + 1.0; a.set("n", k.into());
        if k % n != 0.0 || !(dur > 0.0) { return false; }
        let (x, y) = (bt.units[e].x, bt.units[e].y);
        for u in area_allies(bt, e, x, y, 1.25) { bt.apply_status(u, "stun", crate::sim::status::StatusOpts { duration: Some(dur), source: Some(e), ..Default::default() }); }
        false
    }), ..Default::default() }, on_killed(move |bt, e| replace_later_n(bt, e, &key, 0.0, 1.0), false)]
}
fn acpara(ab: &EnemyAb) -> Ability {
    let key = rsv(ab, "Aura.enemy_key"); let radius = rtv(ab, "Aura.range_radius", 1.5);
    Ability { sil: true, spawn: spawn_fn(|bt, e, _a| watch_deaths(bt, e)),
        other_death: ab_fn(move |c, bt, e, _a| {
            let v = match c.unit { Some(v) => v, None => return false };
            if c.reason.as_deref() != Some("killed") || v == e || bt.units[v].side != Side::Enemy || key.is_empty() { return false; }
            if bt.units[v].def_id == key { return false; }
            if crate::detmath::hypot(bt.units[v].x - bt.units[e].x, bt.units[v].y - bt.units[e].y) > radius + 1e-9 { return false; }
            let o = ChildOpts { pos: Some((bt.units[v].y, bt.units[v].x)), route: Some(remaining_route(bt, e)), count_in_total: child_cit(), mods: None };
            spawn_children(bt, e, &key, 1.0, o);
            false
        }), ..Default::default() }
}

// ---------------------------------------------------------------- regulation.js, 0.4.1: the 规程 special enemies' own abilities
/// helpers.js BOOM_RADIUS (deathBoom's default radius)
const BOOM_RADIUS: f64 = 1.25;
/// helpers.js hurt(b, src, tgt, amount, type, { isSkill, tags }): an enemy ability's damage (no dodge)
pub(crate) fn hurt_tagged(b: &mut Battle, src: UId, t: UId, amount: f64, typ: &str, is_skill: bool, tags: &[&str]) -> f64 {
    if !b.units[t].alive || !(amount > 0.0) { return 0.0; }
    let mut tg = vec!["enemyAbility".to_string()]; tg.extend(tags.iter().map(|x| x.to_string()));
    b.deal_damage(Some(src), t, crate::sim::attack::DmgOpts { amount, typ: typ.into(), can_dodge: Some(false), is_skill, tags: tg, ..Default::default() })
}
/// archetypes.js noAirTargets(): e.profile.canTarget = not flying
fn no_air_targets() -> Ability { Ability { spawn: spawn_fn(|bt, e, _a| { bt.units[e].mem.insert("_canTarget".into(), "noFly".into()); }), ..Default::default() } }
/// addProjectile({ from: e, to: { x, y }, speed, visual, source, onHit }): a shot at a fixed point (no target: tseq 0)
fn add_point_projectile(b: &mut Battle, from: UId, to: (f64, f64), speed: f64, visual: &'static str, source: Option<UId>, on_hit: crate::sim::projectiles::ProjHit) -> u64 {
    let (fx, fy) = (b.units[from].x, b.units[from].y);
    let (fx, fy) = (if fx.is_finite() { fx } else { 0.0 }, if fy.is_finite() { fy } else { 0.0 });
    let fin = |v: f64, d: f64| if v.is_finite() { v } else { d };
    b.proj_seq += 1;
    let seq = b.proj_seq;
    b.projectiles.push(crate::sim::projectiles::Projectile { x: fx, y: fy, target: None, tseq: 0, tx: fin(to.0, fx), ty: fin(to.1, fy),
        speed: if speed.is_finite() && speed >= 0.0 { speed } else { crate::sim::projectiles::PROJECTILE_SPEED }, on_hit, hit_dead: false, age: 0.0, max_age: 10.0,
        source: source.or(Some(from)), speed_changeable: visual != "none" && !visual.is_empty(), removable: visual != "none" && !visual.is_empty(), slowed: None, seq, id: seq });
    seq
}
/// the nearest of `l` to (x, y) (ties by id), `bd` the starting bound
fn nearest_by_id(b: &Battle, l: &[UId], x: f64, y: f64, bd0: f64) -> Option<UId> {
    let mut best: Option<UId> = None; let mut bd = bd0;
    for &u in l {
        let d = crate::detmath::hypot(b.units[u].x - x, b.units[u].y - y);
        if best.is_none() || d < bd - 1e-9 || ((d - bd).abs() <= 1e-9 && b.units[u].id < b.units[best.unwrap()].id) { best = Some(u); bd = d; }
    }
    best
}

/// kitSnsbr 雪怪小队: an attack on a frozen target × atkup.atk_scale (the amount)
fn snsbr(ab: &EnemyAb) -> Ability {
    let scale = rtv(ab, "atkup.atk_scale", 1.0);
    Ability { hit_out: ab_fn(move |c, bt, _e, _a| {
        let d = match &c.info { Some(d) => d.clone(), None => return false };
        if !d.borrow().is_attack { return false; }
        let t = match c.target { Some(t) => t, None => return false };
        if !bt.units[t].s().flags.has("freeze") { return false; }
        d.borrow_mut().amount *= scale;
        false
    }), ..Default::default() }
}

const SOUL_VORTEX: &str = "enemy_1428_lrsoul";
const SOUL_CAP: f64 = 3.0;
/// the atk_boost trigger interval and the laser's lifetime [ASSUMED] 1 s
const LASER_STEP: f64 = 1.0;
/// e.mem.soulLaser: the running laser { acc, ramp, cap, step, scale, line }
struct SoulLaser { acc: f64, ramp: f64, cap: f64, step: f64, scale: f64, line: Vec<UId> }
fn soul_range(b: &Battle, e: UId) -> f64 { let r = b.units[e].base.range_radius; if r > 0.0 { r } else { 1.7 } }
/// regulation.js nearestVortex(b, e, range)
fn nearest_vortex(b: &Battle, e: UId, range: f64) -> Option<UId> {
    let l: Vec<UId> = b.enemies.iter().copied().filter(|&o| b.units[o].alive && o != e && b.units[o].def_id == SOUL_VORTEX).collect();
    let (ex, ey) = (b.units[e].x, b.units[e].y);
    let l: Vec<UId> = l.into_iter().filter(|&o| crate::detmath::hypot(b.units[o].x - ex, b.units[o].y - ey) <= range + 1e-9).collect();
    nearest_by_id(b, &l, ex, ey, range)
}
/// regulation.js laserLine(b, e, target): the whole row (or column) of the dominant axis wizard → target
fn laser_line(b: &mut Battle, e: UId, t: UId) -> Vec<UId> {
    let (ex, ey, tx, ty) = (b.units[e].x, b.units[e].y, b.units[t].x, b.units[t].y);
    let horizontal = (tx - ex).abs() >= (ty - ey).abs();
    field_allies(b, e).into_iter().filter(|&u| if horizontal { (b.units[u].y - ty).abs() < 0.5 } else { (b.units[u].x - tx).abs() < 0.5 }).collect()
}
/// regulation.js laserTarget(b, e): the nearest ally it could target in range
fn laser_target(b: &mut Battle, e: UId) -> Option<UId> {
    let range = soul_range(b, e);
    let l = targets_near(b, e, range);
    let (ex, ey) = (b.units[e].x, b.units[e].y);
    nearest_by_id(b, &l, ex, ey, f64::INFINITY)
}
/// regulation.js laserDamage(b, e, line, scale, ramp): ATK × scale × (1 + ramp) arts on every living ally of the line
fn laser_damage(b: &mut Battle, e: UId, line: &[UId], scale: f64, ramp: f64) {
    let amount = b.units[e].s().atk * scale * (1.0 + ramp);
    for &u in line { if !b.units[u].alive { continue; } hurt_tagged(b, e, u, amount, "arts", true, &["laser"]); }
}
/// kitLrwzrd 聚焦 / 棱镜魂灵残迹: captures a 魂灵漩涡 in range (an InstantKill, no bounty) up to SOUL_CAP; its Laser spends every
/// stack on a line through the nearest target, ramping by atk_step each LASER_STEP up to atk_ladder × stacks (no attacks meanwhile)
fn lrwzrd(ab: &EnemyAb) -> Vec<Ability> {
    let sk = ab.sk.get("Laser").cloned();
    let (ladder, scale, step) = (skb(sk.as_ref(), "atk_ladder", 0.25), skb(sk.as_ref(), "atk_scale", 0.4), skb(sk.as_ref(), "atk_step", 0.4));
    let laser: Rc<RefCell<Option<SoulLaser>>> = Default::default();
    let stacks: Rc<std::cell::Cell<f64>> = Default::default();
    let (l1, s1) = (laser.clone(), stacks.clone());
    let mut out = vec![Ability { tick: tick_fn(move |bt, e, _a, dt| {
        let due = {
            let mut lb = l1.borrow_mut();
            match lb.as_mut() {
                Some(ch) => {
                    ch.acc += dt;
                    if ch.acc + 1e-9 < LASER_STEP { return; }
                    ch.acc -= LASER_STEP;
                    ch.ramp = crate::jsmath::min(ch.cap, ch.ramp + ch.step);
                    Some((ch.line.clone(), ch.scale, ch.ramp, ch.cap))
                }
                None => None,
            }
        };
        if let Some((line, sc, ramp, cap)) = due {
            laser_damage(bt, e, &line, sc, ramp);
            if ramp + 1e-9 >= cap { *l1.borrow_mut() = None; bt.units[e].eprofile.no_attack = false; }
            return;
        }
        if s1.get() >= SOUL_CAP || !can_cast(bt, e, false) { return; }
        let range = soul_range(bt, e);
        let soul = match nearest_vortex(bt, e, range) { Some(s) => s, None => return };
        s1.set(s1.get() + 1.0);
        bt.units[soul].bounty = Value::Null;
        bt.kill(soul, None);
    }), ..Default::default() }];
    let (l2, s2, l3, s3) = (laser.clone(), stacks.clone(), laser.clone(), stacks.clone());
    let fire: AbUnitFn = Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| {
        let n = s2.get();
        if !(n > 0.0) || l2.borrow().is_some() { return; }
        let target = match laser_target(bt, e) { Some(t) => t, None => return };
        s2.set(0.0);
        let cap = (ladder * n).abs();
        let ramp = crate::jsmath::min(step, cap);
        let line = laser_line(bt, e, target);
        laser_damage(bt, e, &line, scale, ramp);
        if ramp + 1e-9 < cap {
            *l2.borrow_mut() = Some(SoulLaser { acc: 0.0, ramp, cap, step, scale, line });
            bt.units[e].eprofile.no_attack = true;
        }
    });
    let cond: Rc<dyn Fn(&mut Battle, UId, &Rc<Ability>) -> bool> = Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| s3.get() > 0.0 && l3.borrow().is_none() && laser_target(bt, e).is_some());
    if let Some(a) = timed_c(sk.as_ref(), fire, false, Some(cond)) { out.push(a); }
    out
}

/// kitDthrowDeath: Attack.enemy_key replaces it `Attack.delay` s after its knock-down
fn dthrow_death(ab: &EnemyAb) -> Ability { let (k, d) = (rsv(ab, "Attack.enemy_key"), rtv(ab, "Attack.delay", 1.0)); on_killed(move |bt, e| replace_later_n(bt, e, &k, d, 1.0), false) }
fn dthrow_blast(b: &mut Battle, e: UId, atk: f64, x: f64, y: f64, radius: f64) {
    for u in area_allies(b, e, x, y, radius) { hurt_tagged(b, e, u, atk, "phys", false, &["shell"]); }
}
/// kitDthrow 萨卡兹子裔轰击者 / 毁击者: its attack is a 'bomb' shell flying to where the target stood, blowing up
/// `projectile_delay_time` s after it lands on the allies within `projectile_radius` (ATK at the throw), plus the death replacement
fn dthrow(ab: &EnemyAb) -> Vec<Ability> {
    let delay = rtv(ab, "Attack.attack@projectile_delay_time", 4.0);
    let radius = rtv(ab, "Attack.attack@projectile_radius", 1.1);
    vec![dthrow_death(ab), Ability {
        spawn: spawn_fn(|bt, e, _a| { bt.units[e].mem.insert("_deferHit".into(), true.into()); }),
        attack: ab_fn(move |c, bt, e, _a| {
            let atk = bt.units[e].s().atk * bt.units[e].eprofile.atk_scale;
            for t in c.targets.clone() {
                let to = (bt.units[t].x, bt.units[t].y);
                add_point_projectile(bt, e, to, crate::sim::projectiles::speed_of("bomb"), "bomb", Some(e), Rc::new(move |b2: &mut Battle, _t: Option<UId>, x: f64, y: f64| {
                    if delay > 0.0 { b2.after(delay, Rc::new(move |b3: &mut Battle, _s| dthrow_blast(b3, e, atk, x, y, radius)), crate::sim::hooks::Owner::None, false); }
                    else { dthrow_blast(b2, e, atk, x, y, radius); }
                }));
            }
            false
        }), ..Default::default() }]
}
/// kitSpnshdDeath: Summon.cnt × Summon.enemy_key (血珀) where it fell, staying there
fn spnshd_death(ab: &EnemyAb) -> Ability {
    let (k, n) = (rsv(ab, "Summon.enemy_key"), rtv(ab, "Summon.cnt", 0.0));
    on_killed(move |bt, e| {
        if k.is_empty() || !(n > 0.0) { return; }
        let r = stay_route(bt, e);
        spawn_children(bt, e, &k, n, ChildOpts { route: Some(r), count_in_total: Some(false), ..Default::default() });
    }, false)
}
/// kitSpnshd 萨卡兹骸骨卫士长: a damage (no 流失) from an ally it may select gives that ally Summon.attack_speed for Summon.duration s
/// (one shared key, refresh 'keep'); the 血珀 deathrattle
fn spnshd(ab: &EnemyAb) -> Vec<Ability> {
    let (aspd, dur) = (rtv(ab, "Summon.attack_speed", -40.0), rtv(ab, "Summon.duration", 5.0));
    vec![spnshd_death(ab), Ability { taken: ab_fn(move |c, bt, e, _a| {
        let s = match c.source { Some(s) => s, None => return false };
        let hp_loss = c.info.as_ref().map(|d| d.borrow().tags.iter().any(|t| t == "hpLoss")).unwrap_or(false);
        if !(dur > 0.0) || bt.units[s].side != Side::Ally || hp_loss || !area_selectable(bt, e, s) { return false; }
        let mut bs = BuffSpec::new("reg:spnshdSlow"); bs.duration = Some(dur); bs.refresh = Some(Refresh::Keep); bs.mods = Some(vec![("aspd".into(), aspd)]); bt.add_buff(s, bs);
        false
    }), ..Default::default() }]
}
/// kitDfello 新生血裔: the attack's amount × |blocked-by-target count × scale_ratio + add_on|; heals itself heal_scale × the
/// damage dealt; the 血珀 deathrattle
fn dfello(ab: &EnemyAb) -> Vec<Ability> {
    let (ratio, add, heal) = (rtv(ab, "DamageUp.scale_ratio", 0.2), rtv(ab, "DamageUp.add_on", 1.0), rtv(ab, "vampire.heal_scale", 2.2));
    vec![Ability {
        hit_out: ab_fn(move |c, bt, _e, _a| {
            let t = match c.target { Some(t) => t, None => return false };
            let d = match &c.info { Some(d) => d.clone(), None => return false };
            if !d.borrow().is_attack { return false; }
            let n = bt.units[t].blocking.iter().filter(|&&o| bt.units[o].alive && bt.units[o].blocked_by == Some(t)).count() as f64;
            d.borrow_mut().amount *= (n * ratio + add).abs();
            false
        }),
        dealt: ab_fn(move |c, bt, e, _a| {
            if heal > 0.0 && c.amount > 0.0 && bt.units[e].alive { let amt = c.amount * heal; bt.heal(e, e, amt, crate::sim::attack::HealOpts { self_: true, ..Default::default() }); }
            false
        }),
        ..Default::default() }, spnshd_death(ab)]
}

/// regulation.js syncRebornBlocker(b, u): the block-count bonus of `u` from the 重生造物 it holds (capped)
fn sync_reborn_blocker(b: &mut Battle, u: UId) {
    if !b.units[u].alive { return; }
    let (mut total, mut cap) = (0.0, 6.0);
    for o in b.units[u].blocking.clone() {
        let st = b.units[o].mem.get("rebornBlockStep").and_then(|x| x.as_f64()).unwrap_or(f64::NAN);
        if !b.units[o].alive || b.units[o].blocked_by != Some(u) || !(st > 0.0) { continue; }
        total += st;
        let c = b.units[o].mem.get("rebornBlockCap").and_then(|x| x.as_f64()).unwrap_or(f64::NAN);
        if c > 0.0 { cap = crate::jsmath::min(cap, c); }
    }
    let total = crate::jsmath::min(cap, total);
    if total > 0.0 { let mut bs = BuffSpec::new("reg:rebornBlocker"); bs.persist = true; bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("blockCnt".into(), total)]); b.add_buff(u, bs); }
    else { b.remove_buff_key(u, "reg:rebornBlocker"); }
}
/// kitRebornCreation 大君之触 / 仁慈之触 / 大君之赐 / 慷慨之赐: phys / arts taken × (1 − damage_resistance); its blocker +block_cnt per
/// copy (capped); the 补给车 auras' 凋亡 riders on its attacks
fn reborn_creation(ab: &EnemyAb) -> Ability {
    let dr = rtv(ab, "dmg_res.damage_resistance", 0.9);
    let (block_step, block_cap) = (rtv(ab, "buff_to_blocker.block_cnt", 1.0), rtv(ab, "buff_to_blocker.max_valid_stack_cnt", 6.0));
    let mul = crate::jsmath::max(0.0, 1.0 - dr);
    let blocker: Rc<std::cell::Cell<Option<UId>>> = Default::default();
    let (k1, k2, k3, k4) = (blocker.clone(), blocker.clone(), blocker.clone(), blocker.clone());
    Ability {
        spawn: spawn_fn(move |bt, e, _a| {
            k1.set(None);
            bt.units[e].mem.insert("rebornCreation".into(), true.into());
            bt.units[e].mem.insert("rebornBlockStep".into(), json!(block_step));
            bt.units[e].mem.insert("rebornBlockCap".into(), json!(block_cap));
            let mut bs = BuffSpec::new("reg:rebornCreation"); bs.persist = true; bs.mods = Some(vec![("physTakenMul".into(), mul), ("artsTakenMul".into(), mul)]); bt.add_buff(e, bs);
        }),
        // each 补给车 aura held (one buff per cart kind) adds its own 凋亡 instance to an attack that lands
        dealt: ab_fn(|c, bt, e, _a| {
            let t = match c.target { Some(t) => t, None => return false };
            let shares: Vec<f64> = bt.units[e].buffs.iter().filter_map(|x| x.borrow().data.get("dsuplyEp").and_then(|v| v.as_f64())).filter(|s| *s > 0.0).collect();
            for s in shares { let atk = bt.units[e].s().atk; elem(bt, e, t, "apoptosis", atk * s); }
            false
        }),
        blocked: ab_fn(move |c, bt, e, _a| {
            let prev = k2.get();
            let cur = c.extra.get("blocker").and_then(|x| x.as_u64()).map(|x| x as UId).or(c.unit).or(bt.units[e].blocked_by);
            k2.set(cur);
            if let Some(p) = prev { if Some(p) != cur { sync_reborn_blocker(bt, p); } }
            if let Some(u) = cur { sync_reborn_blocker(bt, u); }
            false
        }),
        tick: tick_fn(move |bt, e, _a, _dt| {
            let cur = bt.units[e].blocked_by;
            if cur == k3.get() { return; }
            let prev = k3.get();
            k3.set(cur);
            if let Some(p) = prev { sync_reborn_blocker(bt, p); }
            if let Some(u) = cur { sync_reborn_blocker(bt, u); }
        }),
        death: ab_fn(move |_c, bt, _e, _a| {
            let prev = k4.get();
            k4.set(None);
            if let Some(p) = prev { sync_reborn_blocker(bt, p); }
            false
        }),
        ..Default::default() }
}
/// regulation.js DSUPLY_HOLD: the aura lingers this long after the last cart is gone or silenced
const DSUPLY_HOLD: f64 = 0.1;
/// kitDsuply 萨卡兹子裔补给车 / 改装补给车: no air targets; the earliest living, unsilenced, visible cart of its kind gives every 重生造物
/// ATK +`[attr_buff].atk` × min(n, cap) and an 凋亡 share × min(n, cap) on its attacks (one buff per cart kind)
fn dsuply(ab: &EnemyAb) -> Vec<Ability> {
    let talent = |suffix: &str, d: f64| -> f64 {
        let end = format!("[attr_buff].{}", suffix);
        match ab.t.keys().find(|x| x.starts_with("aura.") && x.ends_with(&end)) { Some(k) => rtv(ab, k, d), None => d }
    };
    let atk = talent("atk", 0.1);
    let cap = crate::jsmath::max(0.0, crate::jsmath::round(talent("max_valid_stack_cnt", 5.0)));
    let share = rtv(ab, "aura.ep_damage_ratio", 0.1);
    vec![no_air_targets(), Ability { sil: true, tick: tick_fn(move |bt, e, _a, _dt| {
        let def = bt.units[e].def_id.clone();
        let mut lead: Option<UId> = None; let mut n = 0.0;
        for o in bt.enemies.clone() {
            if !bt.units[o].alive || bt.units[o].hidden || bt.units[o].def_id != def || bt.units[o].s().flags.has("silence") { continue; }
            if lead.is_none() { lead = Some(o); }
            n += 1.0;
        }
        if lead != Some(e) { return; }
        let v = crate::jsmath::min(cap, n);
        if !(v > 0.0) { return; }
        let key = format!("reg:dsuply:{}", def);
        for o in bt.enemies.clone() {
            if !bt.units[o].alive || bt.units[o].hidden || !bt.units[o].mem.get("rebornCreation").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false) { continue; }
            let mut bs = BuffSpec::new(&key); bs.duration = Some(DSUPLY_HOLD); bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("atkPct".into(), atk * v)]);
            bs.data.insert("dsuplyEp".into(), json!(share * v));
            bt.add_buff(o, bs);
        }
    }), ..Default::default() }]
}

/// a spray in progress (kitWinbom a.spray)
#[derive(Clone)]
struct Spray { target: UId, dep_seq: u64, left: f64, timer: f64, pending_cd: Option<f64>, stand_until: f64 }
/// kitWinbom “喷射罐” / “喷爆罐”: each attack starts a spray of `Boom.attack@times` arts hits 1 s apart (scaled by ASPD; the next
/// spray `Boom.attack@cooldown` s after the start; CC or losing the target ends it); a silenced death blast (arts + cold)
fn winbom(ab: &EnemyAb) -> Vec<Ability> {
    let times = crate::jsmath::max(1.0, crate::jsmath::round(rtv(ab, "Boom.attack@times", 3.0)));
    let cd = rtv(ab, "Boom.attack@cooldown", 4.0);
    let (boom_scale, boom_cold) = (rtv(ab, "Boom.atk_scale", 1.0), rtv(ab, "Boom.freeze", 10.0));
    let spray: Rc<RefCell<Option<Spray>>> = Default::default();
    let (s1, s2) = (spray.clone(), spray.clone());
    fn aspd_or(b: &mut Battle, e: UId) -> f64 { let a = b.units[e].s().aspd; crate::jsmath::max(10.0, if a != 0.0 && !a.is_nan() { a } else { 100.0 }) }
    vec![Ability {
        attack: ab_fn(move |c, bt, e, _a| {
            let t = match c.targets.first() { Some(&t) => t, None => return false };
            if !(times > 1.0) { return false; }
            let scale = 100.0 / aspd_or(bt, e);
            let dep = c.extra.get("targetDeployments").and_then(|x| x.as_array()).and_then(|l| l.iter().find(|p| p[0].as_u64() == Some(t as u64)).and_then(|p| p[1].as_u64())).unwrap_or(bt.units[t].deploy_seq);
            let iv = bt.units[e].s().interval;
            *s1.borrow_mut() = Some(Spray { target: t, dep_seq: dep, left: times - 1.0, timer: 1.0, pending_cd: Some(crate::jsmath::max(iv, cd * scale)), stand_until: bt.time + times * scale });
            false
        }),
        tick: tick_fn(move |bt, e, _a, dt| {
            let mut s = match s2.borrow().clone() { Some(s) => s, None => return };
            if let Some(pc) = s.pending_cd {
                bt.units[e].atk_cd = pc;
                s.pending_cd = None;
                bt.units[e].atk_stand_until = crate::jsmath::max(bt.units[e].atk_stand_until, s.stand_until);
                *s2.borrow_mut() = Some(s);
                return;
            }
            let f = bt.units[e].s().flags;
            if !can_cast(bt, e, false) || f.has("fear") || f.has("disarm") || (f.has("tremble") && bt.units[e].blocked_by.is_some()) {
                *s2.borrow_mut() = None; bt.cut_attack_stand(e); return;
            }
            let t = s.target;
            let rr = bt.units[e].base.range_radius;
            let rr1 = if rr != 0.0 && !rr.is_nan() { rr } else { 1.0 };
            let reach = rr1 + crate::sim::ALLY_COLLIDER_RADIUS;
            let valid = bt.units[t].alive && bt.units[t].deploy_seq == s.dep_seq && if bt.units[e].blocked_by == Some(t) { bt.units[t].deployed } else {
                bt.can_target_ally(e, t, true) && crate::detmath::hypot(bt.units[t].x - bt.units[e].x, bt.units[t].y - bt.units[e].y) <= reach + 1e-9 };
            if !valid { *s2.borrow_mut() = None; bt.cut_attack_stand(e); return; }
            let rate = aspd_or(bt, e) / 100.0;
            s.timer -= dt * rate;
            if s.timer > 1e-9 { *s2.borrow_mut() = Some(s); return; }
            s.timer += 1.0;
            s.left -= 1.0;
            let dep_seq = s.dep_seq;
            let left = s.left;
            *s2.borrow_mut() = Some(s);
            let ranged_shot = !(bt.units[e].blocked_by.is_some() && Some(t) == bt.units[e].blocked_by && rr1 < 1.0);
            bt.attack_seq += 1;
            let attack_id = bt.attack_seq;
            let hit = move |b2: &mut Battle, tt: Option<UId>, is_projectile: bool| {
                let tt = match tt { Some(x) => x, None => return };
                if !b2.units[tt].alive || b2.units[tt].deploy_seq != dep_seq { return; }
                if !b2.units[e].alive && !ranged_shot { return; }
                let amount = b2.units[e].s().atk * b2.units[e].eprofile.atk_scale;
                b2.deal_damage(Some(e), tt, crate::sim::attack::DmgOpts { amount, typ: "arts".into(), is_attack: true, attack_id, is_projectile, ..Default::default() });
            };
            if ranged_shot && crate::detmath::hypot(bt.units[t].x - bt.units[e].x, bt.units[t].y - bt.units[e].y) > 0.75 {
                bt.add_projectile(crate::sim::projectiles::ProjSpec { from: e, from_xy: None, target: t, speed: crate::sim::projectiles::speed_of("enemy"), source: Some(e), hit_dead: false, visual: "enemy",
                    on_hit: Rc::new(move |b2: &mut Battle, tgt: Option<UId>, _x: f64, _y: f64| hit(b2, tgt, true)) });
            } else { hit(bt, Some(t), false); }
            if left <= 0.0 {
                *s2.borrow_mut() = None;
                bt.units[e].atk_stand_until = crate::jsmath::max(bt.units[e].atk_stand_until, bt.time + 0.267);
            } else {
                bt.units[e].atk_stand_until = crate::jsmath::max(bt.units[e].atk_stand_until, bt.time + 1.0 / rate);
            }
        }),
        ..Default::default() }, death_boom_st(boom_scale, "arts", BOOM_RADIUS, if boom_cold > 0.0 { Some(("cold", boom_cold)) } else { None })]
}

/// regulation.js firstOnLine(b, e, dx, dy, reach, pick): the ally a straight shot along (dx, dy) meets first (centre within 0.5
/// of the line, at most `reach` ahead, no more than a collider behind; nearest first, ties by id)
fn first_on_line(b: &mut Battle, e: UId, dx: f64, dy: f64, reach: f64, pick: &dyn Fn(&mut Battle, UId) -> bool) -> Option<UId> {
    let mut best: Option<UId> = None; let mut bd = f64::INFINITY;
    for u in allies_all(b) {
        if !pick(b, u) { continue; }
        let (ux, uy, ex, ey) = (b.units[u].x, b.units[u].y, b.units[e].x, b.units[e].y);
        let along = if dx != 0.0 { (ux - ex) * dx } else { (uy - ey) * dy };
        let off = if dx != 0.0 { (uy - ey).abs() } else { (ux - ex).abs() };
        if off >= 0.5 || along < -crate::sim::ALLY_COLLIDER_RADIUS || along > reach + 1e-9 { continue; }
        if best.is_none() || along < bd - 1e-9 || ((along - bd).abs() <= 1e-9 && b.units[u].id < b.units[best.unwrap()].id) { best = Some(u); bd = along; }
    }
    best
}
/// regulation.js axisTo(e, t): the unit step of the dominant axis from (ex, ey) towards (tx, ty) (a tie reads as a row)
fn axis_to(ex: f64, ey: f64, tx: f64, ty: f64) -> (f64, f64) {
    let (dx, dy) = (tx - ex, ty - ey);
    if dx.abs() >= dy.abs() { (if dx < 0.0 { -1.0 } else { 1.0 }, 0.0) } else { (0.0, if dy < 0.0 { -1.0 } else { 1.0 }) }
}
/// SH_DEV_FIXES=direct: helpers.js directShotPick(e, u) (upstream 133201de round 109, DESIGN §37.508; PRTS 特殊机制 §直击 「此技能
/// 仅自身未被阻挡，且所在行列（基于射线，碰撞判定）存在…我方单位时可触发；此技能发射的弹道碰撞半径0.3（无视迷彩）」, the shots' client selectors
/// `_forceIgnoreCamouflage` 1): what a ranged pick of `e` may take (canTargetAlly), a 迷彩 ally included — a 隐匿 one still not
fn direct_shot_pick(b: &mut Battle, e: UId, u: UId) -> bool {
    b.can_target_ally(e, u, false) && !(b.units[u].s().flags.has("stealth") && (b.units[e].blocked_by != Some(u) || b.units[e].eprofile.block_free))
}
/// the 直击 pick: directShotPick under SH_DEV_FIXES=direct, else 0.4.1's ranged canTargetAlly (迷彩 skipped)
fn direct_pick(b: &mut Battle, e: UId, u: UId, fix: bool) -> bool { if fix { direct_shot_pick(b, e, u) } else { b.can_target_ally(e, u, true) } }
const GUNSHO_SHOTS: i32 = 3;
const GUNSHO_GAP: f64 = 0.1;
const GUNSHO_CLIP: f64 = 1.567;
const GUNSHO_BOLT_SPEED: f64 = 5.0;
const GUNSHO_REACH: f64 = 6.0;
/// kitGunsho 速射轻弩手 / 速射劲弩手 直击 (CrossAttack; the attack's turn, own trigger, clip GUNSHO_CLIP): toward the nearest
/// targetable ally in its row / column, 3 bolts GUNSHO_GAP apart, each at the first such ally in that direction then.
/// SH_DEV_FIXES=direct (upstream 133201de round 109, PRTS 特殊机制 §直击): only while it is not blocked, along its whole row /
/// column (the bolt's FarthestPointMovement `distance` 0: no reach of its own), 迷彩 ignored (direct_shot_pick). Off = 0.4.1:
/// it shoots while blocked too, reaches GUNSHO_REACH (6) tiles and skips a 迷彩 ally.
fn gunsho(ab: &EnemyAb) -> Vec<Ability> {
    let sk = ab.sk.get("CrossAttack").cloned();
    let fix = crate::devfix::on(crate::devfix::DIRECT);
    let reach = if fix { f64::INFINITY } else { GUNSHO_REACH };
    fn target(b: &mut Battle, e: UId, fix: bool) -> Option<UId> {
        let mut best: Option<UId> = None; let mut bd = f64::INFINITY;
        for u in allies_all(b) {
            if !direct_pick(b, e, u, fix) { continue; }
            let (dx, dy) = (b.units[u].x - b.units[e].x, b.units[u].y - b.units[e].y);
            if !(dy.abs() < 0.5 || dx.abs() < 0.5) { continue; }
            let d = crate::detmath::hypot(dx, dy);
            if !fix && d > GUNSHO_REACH + 1e-9 { continue; }
            if best.is_none() || d < bd - 1e-9 || ((d - bd).abs() <= 1e-9 && b.units[u].id < b.units[best.unwrap()].id) { best = Some(u); bd = d; }
        }
        best
    }
    let fire: AbUnitFn = Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| {
        let t = match target(bt, e, fix) { Some(t) => t, None => return };
        let (dx, dy) = axis_to(bt.units[e].x, bt.units[e].y, bt.units[t].x, bt.units[t].y);
        let mut bs = BuffSpec::new("reg:gunshoAim"); bs.duration = Some(GUNSHO_CLIP); bs.flags = Some(Flags::of(&["noMove"])); bt.add_buff(e, bs);
        let shoot: Rc<dyn Fn(&mut Battle)> = Rc::new(move |b2: &mut Battle| {
            if !b2.units[e].alive || b2.units[e].hidden { return; }
            let f = b2.units[e].s().flags; if f.has("stun") || f.has("silence") { return; }
            let u = match first_on_line(b2, e, dx, dy, reach, &|b3: &mut Battle, o: UId| direct_pick(b3, e, o, fix)) { Some(u) => u, None => return };
            let atk = b2.units[e].s().atk;
            b2.add_projectile(crate::sim::projectiles::ProjSpec { from: e, from_xy: None, target: u, speed: GUNSHO_BOLT_SPEED, source: Some(e), hit_dead: false, visual: "enemy",
                on_hit: Rc::new(move |b3: &mut Battle, tgt: Option<UId>, _x: f64, _y: f64| { if let Some(h) = tgt { if b3.units[h].alive { hurt_tagged(b3, e, h, atk, "phys", true, &["crossBolt"]); } } }) });
        });
        shoot(bt);
        for i in 1..GUNSHO_SHOTS { let s2 = shoot.clone(); bt.after(GUNSHO_GAP * i as f64, Rc::new(move |b2: &mut Battle, _s| s2(b2)), crate::sim::hooks::Owner::Unit(e), false); }
    });
    let cond: Rc<dyn Fn(&mut Battle, UId, &Rc<Ability>) -> bool> = Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| (!fix || bt.units[e].blocked_by.is_none()) && target(bt, e, fix).is_some());
    let mut out = vec![];
    // turn: { atk: true, clip: GUNSHO_CLIP, own: true }
    if let Some(mut a) = cd_skill(sk.as_ref(), fire, true, Some(cond)) { a.atk = true; a.clip = GUNSHO_CLIP; a.own = true; out.push(a); }
    out
}

const BOOMER_CLIP: f64 = 1.467;
const BOOMER_BOMB_SPEED: f64 = 5.0;
/// 上 / 右 / 下 / 左 as (dx, dy) (grid.js FOUR_WAYS; UP = row + 1)
const FOUR_DIRS: [(f64, f64); 4] = [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)];
/// kitBoomer 无畏掷弹兵: once, unsilenced and unblocked, a damage (no 流失) puts it in 掷弹模式 for BOOMER_CLIP s (unblockable,
/// no attack, no move): a bomb up / right / down / left at the first targetable ally there, bursting in `projectile_range`
/// (ATK × atk_scale phys); then 轻装: move speed +Light.move_speed, 重量 Light.mass_level
/// SH_DEV_FIXES=direct (upstream 133201de round 109): each bomb is a projectile_enemy_boomer with `_ignoreCamouflage` 1 — a 迷彩
/// ally does not hide from it, a 隐匿 one does (direct_shot_pick). Off = 0.4.1: a 迷彩 ally is skipped (ranged canTargetAlly).
fn boomer(ab: &EnemyAb) -> Ability {
    let sk = ab.sk.get("Bomb").cloned();
    let fix = crate::devfix::on(crate::devfix::DIRECT);
    let (scale, radius) = (skb(sk.as_ref(), "atk_scale", 2.0), skb(sk.as_ref(), "projectile_range", 1.1));
    let (speed, mass) = (rtv(ab, "Light.move_speed", 0.7), rtv(ab, "Light.mass_level", -2.0));
    fn light(b: &mut Battle, e: UId, a: &Ability, speed: f64, mass: f64) {
        if !b.units[e].alive || a.st.borrow().get("mode").and_then(|x| x.as_str()) != Some("bomb") { return; }
        a.set("mode", "light".into());
        let mut bs = BuffSpec::new("reg:boomerLight"); bs.persist = true; bs.mods = Some(vec![("moveFlat".into(), speed), ("massFlat".into(), mass)]); b.add_buff(e, bs);
    }
    Ability { taken: ab_fn(move |c, bt, e, a| {
        let hp_loss = c.info.as_ref().map(|d| d.borrow().tags.iter().any(|t| t == "hpLoss")).unwrap_or(false);
        if a.st.borrow().get("mode").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false) || !bt.units[e].alive || !(bt.units[e].hp > 0.0) || hp_loss
            || bt.units[e].s().flags.has("silence") || bt.units[e].blocked_by.is_some() { return false; }
        a.set("mode", "bomb".into());
        let a2 = a.clone();
        let mut bs = BuffSpec::new("reg:boomerBomb"); bs.duration = Some(BOOMER_CLIP); bs.flags = Some(Flags::of(&["unblockable", "disarm", "noMove"]));
        bs.on_expire = Some(Rc::new(move |b2: &mut Battle, _u: UId, _b: &BuffRef, _dt: f64| light(b2, e, &a2, speed, mass)));
        bt.add_buff(e, bs);
        let atk = bt.units[e].s().atk * scale;
        for (dx, dy) in FOUR_DIRS {
            let t = match first_on_line(bt, e, dx, dy, f64::INFINITY, &|b2: &mut Battle, u: UId| direct_pick(b2, e, u, fix)) { Some(t) => t, None => continue };
            bt.add_projectile(crate::sim::projectiles::ProjSpec { from: e, from_xy: None, target: t, speed: BOOMER_BOMB_SPEED, source: Some(e), hit_dead: true, visual: "enemy",
                on_hit: Rc::new(move |b2: &mut Battle, _t: Option<UId>, x: f64, y: f64| {
                    for u in area_allies(b2, e, x, y, radius) { hurt_tagged(b2, e, u, atk, "phys", true, &["boomerBomb"]); }
                }) });
        }
        false
    }), ..Default::default() }
}

const BOAR_LISTEN: f64 = 0.1;
const BOAR_BLOCK: f64 = 2.0;
const BOAR_CRASH_RADIUS: f64 = 0.5;
/// kitMhboar's shared rush state P
#[derive(Default)]
struct BoarRush { on: bool, tries: f64, n: f64, acc: f64 }
/// kitMhboar 狂暴凶豕兽: block weight 2; the rush listener (stun / freeze / levitate / bind end it, free and unblocked it starts),
/// its speed layers (one try every interval, the first `predelay` s fail), a landed attack during a rush adding moveSpeed ×
/// FirstAttack.atk_scale (and ending it), the crash aura on low-ground allies entering BOAR_CRASH_RADIUS while it walks
fn mhboar(ab: &EnemyAb) -> Vec<Ability> {
    let ms = rtv(ab, "Rush.mhboar_t[trigger].move_speed", 0.333);
    let iv = rtv(ab, "Rush.mhboar_t[trigger].interval", 0.333);
    let tries = crate::jsmath::max(0.0, crate::jsmath::min(100.0, crate::jsmath::round(rtv(ab, "Rush.mhboar_t[trigger].trig_cnt", 35.0))));
    let predelay = rtv(ab, "Rush.mhboar_t_predelay.predelay", 3.0);
    let first_scale = rtv(ab, "FirstAttack.atk_scale", 600.0);
    let (crash_scale, crash_stun) = (rtv(ab, "Crash.atk_scale", 800.0), rtv(ab, "Crash.stun", 0.0));
    let p: Rc<RefCell<BoarRush>> = Default::default();
    fn held(b: &Battle, e: UId) -> bool { b.units[e].buffs.iter().any(|x| matches!(x.borrow().status.as_deref(), Some("stun") | Some("freeze") | Some("levitate") | Some("bind"))) }
    fn start(p: &RefCell<BoarRush>) { let mut x = p.borrow_mut(); x.on = true; x.tries = 0.0; x.n = 0.0; x.acc = 0.0; }
    fn stop(b: &mut Battle, e: UId, p: &RefCell<BoarRush>) { { let mut x = p.borrow_mut(); x.on = false; x.n = 0.0; } b.remove_buff_key(e, "reg:boarRush"); }
    fn hit(b: &mut Battle, e: UId, u: UId, amount: f64, tag: &str, on_applied: Option<Rc<dyn Fn(&mut Battle)>>) {
        b.deal_damage_req(Some(e), Some(e), u, crate::sim::attack::DmgOpts { amount, typ: "phys".into(), calculation: Some("precomputed".into()), apply_way: Some("MELEE".into()), attack_type: Some("NORMAL".into()),
            can_dodge: Some(false), is_skill: true, tags: vec!["enemyAbility".into(), tag.into()], ..Default::default() }, on_applied);
    }
    let (p1, p2, p3, p4) = (p.clone(), p.clone(), p.clone(), p.clone());
    let inside: Rc<RefCell<Vec<(UId, u64)>>> = Default::default();
    let (i1, i2) = (inside.clone(), inside.clone());
    vec![block_weight(BOAR_BLOCK), Ability { iv: BOAR_LISTEN,
        spawn: spawn_fn(move |bt, e, _a| { if bt.units[e].blocked_by.is_none() && !held(bt, e) { start(&p1); } }),
        tick: tick_fn(move |bt, e, _a, _dt| {
            if held(bt, e) { if p2.borrow().on { stop(bt, e, &p2); } return; }
            if !p2.borrow().on && bt.units[e].blocked_by.is_none() { start(&p2); }
        }), ..Default::default() }, Ability {
        tick: tick_fn(move |bt, e, _a, dt| {
            let grew_n = {
                let mut x = p3.borrow_mut();
                if !x.on || x.tries >= tries || !(iv > 0.0) { return; }
                x.acc += dt;
                let mut grew = false; let mut k = 0;
                while k < 8 && x.acc >= iv - 1e-9 && x.tries < tries {
                    x.acc -= iv; x.tries += 1.0;
                    if x.tries * iv >= predelay - 1e-9 { x.n += 1.0; grew = true; }
                    k += 1;
                }
                if grew { Some(x.n) } else { None }
            };
            if let Some(n) = grew_n { let mut bs = BuffSpec::new("reg:boarRush"); bs.persist = true; bs.mods = Some(vec![("moveMul".into(), 1.0 + ms * n)]); bt.add_buff(e, bs); }
        }),
        dealt: ab_fn(move |c, bt, e, _a| {
            let t = match c.target { Some(t) => t, None => return false };
            if !p4.borrow().on || !bt.units[t].alive || !(bt.units[t].hp > 0.0) { return false; }
            let amount = bt.units[e].s().move_speed * first_scale;
            let p5 = p4.clone();
            if amount > 0.0 { hit(bt, e, t, amount, "boarRush", Some(Rc::new(move |b2: &mut Battle| { if p5.borrow().on { stop(b2, e, &p5); } }))); }
            false
        }), ..Default::default() }, Ability {
        spawn: spawn_fn(move |_bt, _e, _a| { i1.borrow_mut().clear(); }),
        tick: tick_fn(move |bt, e, _a, _dt| {
            let (x, y) = (bt.units[e].x, bt.units[e].y);
            let mut now: Vec<UId> = vec![];
            for u in area_allies(bt, e, x, y, BOAR_CRASH_RADIUS) {
                if !bt.units[u].ground { continue; }
                now.push(u);
                let seq = bt.units[u].deploy_seq;
                {
                    let mut ins = i2.borrow_mut();
                    match ins.iter_mut().find(|q| q.0 == u) { Some(q) => { if q.1 == seq { continue; } q.1 = seq; } None => ins.push((u, seq)) }
                }
                if !bt.units[e].moving { continue; }
                let amount = bt.units[e].s().move_speed * crash_scale;
                if amount > 0.0 { hit(bt, e, u, amount, "boarCrash", None); }
                if crash_stun > 0.0 && bt.units[u].alive { bt.apply_status(u, "stun", crate::sim::status::StatusOpts { duration: Some(crash_stun), source: Some(e), ..Default::default() }); }
            }
            i2.borrow_mut().retain(|q| now.contains(&q.0));
        }), ..Default::default() }]
}

const MNCTUR_BEGIN: f64 = 1.0;
const MNCTUR_COLLIDE: f64 = 0.45;
/// kitMnctur's P: mode (None / mark / run) and the marked tile's centre (x, y)
#[derive(Default)]
struct MncturState { mode: Option<&'static str>, to: Option<(f64, f64)> }
/// kitMnctur 神勇的帕拉杜利斯 冲锋 (rush): unblocked, with a non-flying targetable ally ahead in its moving direction on a clear
/// line, it marks that ally's tile, stands MNCTUR_BEGIN s, then charges straight there (unblockable, no attack) until it reaches
/// the tile or meets a non-flying ally within MNCTUR_COLLIDE (ATK × atk_scale_collide phys, applyWay NONE)
fn mnctur(ab: &EnemyAb) -> Vec<Ability> {
    let sk = ab.sk.get("rush").cloned();
    let scale = rtv(ab, "CollideChar.atk_scale_collide", 2.0);
    let p: Rc<RefCell<MncturState>> = Default::default();
    fn heading(b: &Battle, e: UId) -> Option<(f64, f64)> {
        let r = &b.units[e].route;
        let pts = r.pts.as_ref()?;
        if !(r.pt_idx < pts.len()) { return None; }
        let q = pts[r.pt_idx];
        let (ex, ey) = (b.units[e].x, b.units[e].y);
        if (q.0 - ex).abs() < 1e-6 && (q.1 - ey).abs() < 1e-6 { return None; }
        Some(axis_to(ex, ey, q.0, q.1))
    }
    fn clear_line(b: &Battle, e: UId, t: UId, dx: f64) -> bool {
        let (ex, ey) = (b.units[e].x, b.units[e].y);
        let fixed = if dx != 0.0 { crate::jsmath::round(ey) } else { crate::jsmath::round(ex) } as i32;
        let from = if dx != 0.0 { crate::jsmath::round(ex) } else { crate::jsmath::round(ey) } as i32;
        let to = if dx != 0.0 { b.units[t].tile_c } else { b.units[t].tile_r };
        let step = if to >= from { 1 } else { -1 };
        let (mut i, mut k) = (from, 0);
        while k < 40 {
            if !(if dx != 0.0 { b.grid.walkable_ign(fixed, i, false) } else { b.grid.walkable_ign(i, fixed, false) }) { return false; }
            if i == to { return true; }
            i += step; k += 1;
        }
        false
    }
    fn ahead(b: &mut Battle, e: UId) -> Option<UId> {
        let (dx, dy) = heading(b, e)?;
        first_on_line(b, e, dx, dy, f64::INFINITY, &|b2: &mut Battle, u: UId| {
            !b2.units[u].is_flying() && b2.can_target_ally(e, u, true)
                && (if dx != 0.0 { (b2.units[u].x - b2.units[e].x) * dx } else { (b2.units[u].y - b2.units[e].y) * dy }) > 0.0 && clear_line(b2, e, u, dx)
        })
    }
    fn finish(b: &mut Battle, e: UId, p: &RefCell<MncturState>) {
        if p.borrow().mode != Some("run") { return; }
        { let mut x = p.borrow_mut(); x.mode = None; x.to = None; }
        b.remove_buff_key(e, "reg:mncturRun");
        b.units[e].route.pts = None;
    }
    fn run(b: &mut Battle, e: UId, p: &RefCell<MncturState>) {
        if p.borrow().mode != Some("mark") { return; }
        if !b.units[e].alive || b.units[e].hidden || b.units[e].s().flags.has("stun") { let mut x = p.borrow_mut(); x.mode = None; x.to = None; return; }
        p.borrow_mut().mode = Some("run");
        let mut bs = BuffSpec::new("reg:mncturRun"); bs.flags = Some(Flags::of(&["unblockable", "disarm", "noMove"])); b.add_buff(e, bs);
        b.unblock(e);
    }
    let (p1, p2, p3) = (p.clone(), p.clone(), p.clone());
    let fire: AbUnitFn = Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| {
        let t = match ahead(bt, e) { Some(t) => t, None => return };
        { let mut x = p1.borrow_mut(); x.mode = Some("mark"); x.to = Some((bt.units[t].tile_c as f64, bt.units[t].tile_r as f64)); }
        let mut bs = BuffSpec::new("reg:mncturMark"); bs.duration = Some(MNCTUR_BEGIN); bs.flags = Some(Flags::of(&["noMove"])); bt.add_buff(e, bs);
        let p4 = p1.clone();
        bt.after(MNCTUR_BEGIN, Rc::new(move |b2: &mut Battle, _s| run(b2, e, &p4)), crate::sim::hooks::Owner::Unit(e), false);
    });
    let cond: Rc<dyn Fn(&mut Battle, UId, &Rc<Ability>) -> bool> = Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| p2.borrow().mode.is_none() && bt.units[e].blocked_by.is_none() && ahead(bt, e).is_some());
    let mut out = vec![];
    // turn: { clip: MNCTUR_BEGIN } (its cooldown counts from the end of Skill_Begin; not attack-class)
    if let Some(mut a) = cd_skill(sk.as_ref(), fire, false, Some(cond)) { a.clip = MNCTUR_BEGIN; out.push(a); }
    out.push(Ability { tick: tick_fn(move |bt, e, _a, dt| {
        if p3.borrow().mode != Some("run") { return; }
        let to = match p3.borrow().to { Some(t) => t, None => return };
        let f = bt.units[e].s().flags;
        let still = f.has("stun") || f.has("bind") || f.has("groundbind") || unbalanced_now(bt, e);
        let mut arrived = false;
        if !still {
            let (px, py) = (bt.units[e].x, bt.units[e].y);
            let dist = bt.units[e].s().move_speed * crate::sim::MOVE_SCALE * dt;
            arrived = step_toward(bt, e, to.0, to.1, dist);
            let (r, c) = (crate::jsmath::round(bt.units[e].y) as i32, crate::jsmath::round(bt.units[e].x) as i32);
            if !bt.grid.walkable_ign(r, c, false) { bt.units[e].x = px; bt.units[e].y = py; arrived = true; }
        }
        let (x, y) = (bt.units[e].x, bt.units[e].y);
        let near: Vec<UId> = area_allies(bt, e, x, y, MNCTUR_COLLIDE).into_iter().filter(|&u| !bt.units[u].is_flying()).collect();
        if let Some(h) = nearest_by_id(bt, &near, x, y, f64::INFINITY) {
            let amount = bt.units[e].s().atk * scale;
            bt.deal_damage_req(Some(e), Some(e), h, crate::sim::attack::DmgOpts { amount, typ: "phys".into(), apply_way: Some("NONE".into()), attack_type: Some("NORMAL".into()),
                can_dodge: Some(false), is_skill: true, tags: vec!["enemyAbility".into(), "mncturRush".into()], ..Default::default() }, None);
            finish(bt, e, &p3);
            return;
        }
        if arrived { finish(bt, e, &p3); }
    }), ..Default::default() });
    out
}

/// kitDsdivi 诡核集养者 / 异光体集养者: once, a damage it survives below `0.hp_ratio` HP while unsilenced splits off one copy (the
/// skill's enemy_key, else itself) at ±offset_bound around its tile's centre (rng x then y) with its HP ratio; the copy never splits
fn dsdivi(ab: &EnemyAb) -> Ability {
    let sk = ab.sk.get("0").cloned();
    let ratio = rtv(ab, "0.hp_ratio", 0.5);
    let bound = skb(sk.as_ref(), "offset_bound", 0.3);
    let child_key = sk.as_ref().and_then(|s| s.get("bs")).and_then(|b| b.get("enemy_key")).and_then(|x| x.as_str()).unwrap_or("").to_string();
    Ability { taken: ab_fn(move |_c, bt, e, a| {
        let split = bt.units[e].mem.get("dsdiviSplit").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false);
        if a.getb("done") || split || !bt.units[e].alive || bt.units[e].hidden || !(bt.units[e].hp > 0.0) { return false; }
        if bt.units[e].s().flags.has("silence") || !(bt.units[e].hp_ratio() < ratio) { return false; }
        a.set("done", true.into());
        let ox = (bt.rng.next() * 2.0 - 1.0) * bound;
        let oy = (bt.rng.next() * 2.0 - 1.0) * bound;
        let pos = (crate::jsmath::round(bt.units[e].y) + oy, crate::jsmath::round(bt.units[e].x) + ox);
        let key = if child_key.is_empty() { bt.units[e].def_id.clone() } else { child_key.clone() };
        let route = remaining_route(bt, e);
        let kids = spawn_children(bt, e, &key, 1.0, ChildOpts { count_in_total: child_cit(), pos: Some(pos), route: Some(route), mods: None });
        for k in kids {
            bt.units[k].mem.insert("dsdiviSplit".into(), true.into());
            let mh = bt.units[k].s().max_hp; let r = bt.units[e].hp_ratio();
            bt.units[k].hp = crate::jsmath::min(mh, mh * r);
        }
        false
    }), ..Default::default() }
}

/// kitWdkght 沸血骑士团精锐: each other enemy's knock-down (reason 'killed') adds a stack of enhance.atk / enhance.attack_speed
fn wdkght(ab: &EnemyAb) -> Ability {
    let (atk, aspd, cap) = (rtv(ab, "enhance.atk", 0.1), rtv(ab, "enhance.attack_speed", 5.0), rtv(ab, "enhance.max_stack_cnt", 10.0));
    Ability { spawn: spawn_fn(|bt, e, _a| watch_deaths(bt, e)),
        other_death: ab_fn(move |c, bt, e, _a| {
            let v = match c.unit { Some(v) => v, None => return false };
            if c.reason.as_deref() != Some("killed") || v == e || bt.units[v].side != Side::Enemy { return false; }
            let mut bs = BuffSpec::new("reg:wdkght"); bs.refresh = Some(Refresh::Stack); bs.stacks = Some(1.0); bs.max_stacks = Some(cap); bs.persist = true;
            bs.mods = Some(vec![("atkPct".into(), atk), ("aspd".into(), aspd)]);
            bt.add_buff(e, bs);
            false
        }), ..Default::default() }
}

/// element.js kitDeepsea(ab, { swim }): in deep water ATK up + 隐匿; immune to 水蚀 (the deep-water tick / drowning)
fn deepsea_swim(ab: &EnemyAb) -> Ability {
    let atk = ab.t(&["Swim.atk"]).unwrap_or(0.0);
    Ability { iv: 0.25,
        spawn: spawn_fn(|bt, e, _a| { bt.units[e].mem.insert("immuneDrown".into(), true.into()); }),
        tick: tick_fn(move |bt, e, a, _dt| {
            let wet = on_terrain(bt, e, "deepsea");
            if wet && !a.getb("wet") { let mut bs = BuffSpec::new("ab:swim"); bs.mods = Some(vec![("atkPct".into(), atk)]); bs.flags = Some(Flags::of(&["stealth"])); bs.visible = true; bt.add_buff(e, bs); }
            if !wet && a.getb("wet") { bt.remove_buff_key(e, "ab:swim"); }
            if wet { bt.remove_buff_key(e, "terrain:deepsea"); }
            a.set("wet", wet.into());
        }),
        hit_in: ab_fn(|c, _bt, _e, a| {
            if let Some(d) = &c.info { if a.getb("wet") && d.borrow().tags.iter().any(|t| t == "deepsea" || t == "drown") { d.borrow_mut().cancel = true; } }
            false
        }), ..Default::default() }
}
/// element.js kitDeepsea(ab, { drown }): in deep water it takes Drown.damage per second (sourceless true BUFF damage)
fn deepsea_drown(ab: &EnemyAb) -> Ability {
    let v = ab.t(&["Drown.damage"]).unwrap_or(0.0);
    Ability { iv: 0.25,
        tick: tick_fn(move |bt, e, a, dt| {
            let wet = on_terrain(bt, e, "deepsea");
            if wet && v > 0.0 { bt.deal_damage(None, e, crate::sim::attack::DmgOpts { amount: v * dt, typ: "true".into(), can_dodge: Some(false), sourceless: true, attack_type: Some("BUFF".into()), apply_way: Some("NONE".into()), tags: vec!["dot".into(), "periodic".into(), "drown".into()], ..Default::default() }); }
            a.set("wet", wet.into());
        }), ..Default::default() }
}
/// archetypes.js bleed(ab): its hits make the target bleed (arts per second)
fn bleed(ab: &EnemyAb) -> Ability {
    let (dmg, dur) = (ab.t(&["Bleeding.attack@bleeding_damage"]).unwrap_or(0.0), ab.t(&["Bleeding.attack@duration"]).unwrap_or(0.0));
    Ability { dealt: ab_fn(move |c, bt, e, _a| {
        if !(dmg > 0.0 && dur > 0.0) { return false; }
        let t = match c.target { Some(t) => t, None => return false };
        let mut bs = BuffSpec::new("ab:bleed"); bs.duration = Some(dur); bs.refresh = Some(Refresh::Replace); bs.interval = 1.0; bs.visible = true;
        bs.on_tick = Some(Rc::new(move |b2: &mut Battle, u: UId, _b: &BuffRef, _dt: f64| { b2.deal_damage(Some(e), u, crate::sim::attack::DmgOpts { amount: dmg, typ: "arts".into(), can_dodge: Some(false), ignore_select: true, tags: vec!["enemyAbility".into(), "bleed".into()], ..Default::default() }); }));
        bt.add_buff(t, bs);
        false
    }), ..Default::default() }
}
/// reflection.js kitHolyGuard(ab): refraction + an ASPD-down field next to 影刃
fn holy_guard(ab: &EnemyAb) -> Vec<Ability> {
    let (r, aspd) = (ab.t(&["traitAbility.range_radius"]).unwrap_or(1.1), ab.t(&["traitAbility.attack_speed"]).unwrap_or(0.0));
    vec![refraction(ab.t(&["refracting.magic_resistance", "Refracting.magic_resistance"]).unwrap_or(0.0), 0.0), Ability { iv: 0.5, tick: tick_fn(move |bt, e, _a, _dt| {
        let (x, y) = (bt.units[e].x, bt.units[e].y);
        let on = bt.enemies_in_radius(x, y, r, false).iter().any(|&o| bt.units[o].def_id.contains("enemy_1175_dushdo"));
        if !on { return; }
        let list = bt.allies_in_radius(x, y, r, None, false);
        for u in list { if !aura_selectable(bt, u) { continue; } let mut bs = BuffSpec::new("ab:forceField"); bs.duration = Some(0.6); bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("aspd".into(), aspd)]); bs.visible = true; bt.add_buff(u, bs); }
    }), ..Default::default() }]
}
/// element.js kitTidmag(ab): erosion on hit; the attack also takes the area allies on the 4 tiles around its target
fn tidmag(ab: &EnemyAb) -> Vec<Ability> {
    vec![ep("erosion", ab.t(&["EpDamage.attack@ep_damage_ratio"]).unwrap_or(0.0)), Ability { before: ab_fn(|c, bt, e, _a| {
        let t0 = match c.targets.first() { Some(&t) => t, None => return false };
        let (r, cc) = (bt.units[t0].tile_r, bt.units[t0].tile_c);
        let mut l = c.targets.clone();
        let near: Vec<UId> = allies_all(bt).into_iter().filter(|&a| !bt.units[a].hidden && (bt.units[a].tile_r - r).abs() + (bt.units[a].tile_c - cc).abs() <= 1).collect();
        for u in near { if aura_selectable(bt, u) && !(bt.units[u].s().flags.has("liftoff") && bt.evades_ground(Some(e), u)) && !l.contains(&u) { l.push(u); } }
        c.targets = l;
        false
    }), ..Default::default() }]
}

fn js_sign(x: f64) -> f64 { if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 } }
/// helpers.js allTargets(b, e): the allies it could target at range
pub(crate) fn all_targets(b: &mut Battle, e: UId) -> Vec<UId> { let l = allies_all(b); l.into_iter().filter(|&a| b.can_target_ally(e, a, true)).collect() }
/// fly.js kitBlackCloud(ab, e): 假想敌：黑云 devours ≤ 3 normal flyers for ammo, fires it all at random allies (FireWeapon: the attack's turn)
fn black_cloud(b: &Battle, e: UId, ab: &EnemyAb) -> Vec<Ability> {
    let k = ab.sk.get("KillOthers").cloned(); let f = ab.sk.get("FireWeapon").cloned();
    let max_ammo = crate::jsmath::max(1.0, super::kits::num(b.units[e].def.enemy().raw.get("sp").and_then(|s| s.get("maxSp")), 3.0));
    let grab_r = (if k.is_some() { skb(k.as_ref(), "range_radius", 1.5) } else { 1.5 }) * 2.5;
    let dur = if k.is_some() { skb(k.as_ref(), "duration", 4.0) } else { 4.0 };
    let gain = skb(k.as_ref(), "sp", 1.0);
    let ammo = Rc::new(std::cell::Cell::new(0.0));
    fn prey(bt: &mut Battle, e: UId, r: f64) -> Vec<UId> {
        let (x, y) = (bt.units[e].x, bt.units[e].y);
        bt.enemies_in_radius(x, y, r, false).into_iter().filter(|&o| { let u = &mut bt.units[o]; o != e && u.alive && !u.hidden && u.is_flying() && matches!(&u.def, Def::Enemy(d) if d.rank == "NORMAL") && !u.is_boss && u.find_buff("ab:devoured").is_none() }).collect()
    }
    let mut out = vec![];
    let a1 = ammo.clone();
    if let Some(a) = cd_skill(k.as_ref(), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| {
        let mut list = prey(bt, e2, grab_r);
        let (ex, ey) = (bt.units[e2].x, bt.units[e2].y);
        list.sort_by(|p, q| { let dp = crate::detmath::hypot(bt.units[*p].x - ex, bt.units[*p].y - ey); let dq = crate::detmath::hypot(bt.units[*q].x - ex, bt.units[*q].y - ey); dp.partial_cmp(&dq).unwrap_or(std::cmp::Ordering::Equal) });
        list.truncate(3);
        if list.is_empty() { return; }
        let mut bs = BuffSpec::new("ab:grabbing"); bs.duration = Some(dur); bs.flags = Some(Flags::of(&["bind", "noMove"])); bt.add_buff(e2, bs);
        let a2 = a1.clone();
        bt.after(0.5, Rc::new(move |b2: &mut Battle, _s| {
            if !b2.units[e2].alive { return; }
            for &o in &list {
                if !b2.units[o].alive { continue; }
                let mut bs = BuffSpec::new("ab:devoured"); bs.duration = Some(dur); bs.visible = true; bs.flags = Some(Flags::of(&["bind", "noMove", "disarm"])); b2.add_buff(o, bs);
                let a3 = a2.clone();
                b2.after(dur, Rc::new(move |b3: &mut Battle, _s| {
                    if !b3.units[o].alive || !b3.units[e2].alive { return; }
                    a3.set(crate::jsmath::min(max_ammo, a3.get() + gain));
                    b3.kill(o, None);
                }), crate::sim::hooks::Owner::Unit(e2), false);
            }
        }), crate::sim::hooks::Owner::Unit(e2), false);
    }), true, Some(Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| !prey(bt, e2, grab_r).is_empty()))) { out.push(a); }
    let (a4, a5) = (ammo.clone(), ammo.clone());
    let scale = skb(f.as_ref(), "atk_scale", 1.0); let fsp = sknum(f.as_ref(), "sp");
    if let Some(a) = cd_skill(f.as_ref(), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| {
        let hits = crate::jsmath::min(max_ammo, a4.get().floor());
        if !(hits > 0.0) { return; }
        a4.set(0.0);
        let mut i = 0.0;
        while i < hits {
            let l = all_targets(bt, e2);
            let t = match bt.rng.pick_idx(l.len()) { Some(j) => l[j], None => break };
            let atk = bt.units[e2].s().atk; hurt(bt, e2, t, atk * scale, "phys");
            i += 1.0;
        }
    }), true, Some(Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| a5.get() >= crate::jsmath::max(1.0, fsp) && !all_targets(bt, e2).is_empty()))) { out.push(with_turn(b, a, "enemy_9009_acfort", "FireWeapon", true)); }
    out
}
/// invisible.js kitCrossbow(ab): 重弩突袭者 stealth + 直击 (a row / column bolt: arts + stun; the attack's turn)
/// SH_DEV_FIXES=direct (upstream 133201de round 109, PRTS 特殊机制 §直击): only while not blocked, along its whole row / column,
/// 迷彩 ignored, 隐匿 not (direct_shot_pick), and the bolt flies at projectile_enemy_msnip's `speed` 5. Off = 0.4.1: it shoots
/// while blocked too, reaches 6 tiles [ASSUMED], skips a 迷彩 ally, and the bolt flies at 12 tiles/s.
fn crossbow(b: &Battle, ab: &EnemyAb) -> Vec<Ability> {
    let s = ab.sk.get("CrossAttack").cloned();
    let fix = crate::devfix::on(crate::devfix::DIRECT);
    fn aligned(bt: &mut Battle, e: UId, fix: bool) -> Vec<UId> {
        let (ex, ey) = (bt.units[e].x, bt.units[e].y);
        allies_all(bt).into_iter().filter(|&u| direct_pick(bt, e, u, fix) && ((bt.units[u].y - ey).abs() < 0.5 || (bt.units[u].x - ex).abs() < 0.5) && (fix || crate::detmath::hypot(bt.units[u].x - ex, bt.units[u].y - ey) <= 6.0)).collect()
    }
    fn nearest(bt: &Battle, e: UId, mut l: Vec<UId>) -> Option<UId> {
        let (ex, ey) = (bt.units[e].x, bt.units[e].y);
        l.sort_by(|p, q| { let dp = crate::detmath::hypot(bt.units[*p].x - ex, bt.units[*p].y - ey); let dq = crate::detmath::hypot(bt.units[*q].x - ex, bt.units[*q].y - ey); dp.partial_cmp(&dq).unwrap_or(std::cmp::Ordering::Equal) });
        l.first().copied()
    }
    let (scale, stun) = (skb(s.as_ref(), "atk_scale", 1.0), skb(s.as_ref(), "stun", 0.0));
    let mut out = vec![stealth()];
    if let Some(a) = cd_skill(s.as_ref(), Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| {
        let l = aligned(bt, e, fix);
        let t = match nearest(bt, e, l) { Some(t) => t, None => return };
        let dx = js_sign(crate::jsmath::round(bt.units[t].x - bt.units[e].x)); let dy = js_sign(crate::jsmath::round(bt.units[t].y - bt.units[e].y));
        let mut bs = BuffSpec::new("ab:revealed"); bs.duration = Some(2.5); bs.flags = Some(Flags::of(&["reveal"])); bt.add_buff(e, bs);
        let mut bs = BuffSpec::new("ab:aim"); bs.duration = Some(2.5); bs.flags = Some(Flags::of(&["noMove", "disarm"])); bt.add_buff(e, bs);
        bt.after(1.4, Rc::new(move |b2: &mut Battle, _s| {
            if !b2.units[e].alive || b2.units[e].hidden { return; }
            let f = b2.units[e].s().flags; if f.has("stun") || f.has("silence") { return; }
            let l = aligned(b2, e, fix);
            let l: Vec<UId> = l.into_iter().filter(|&u| js_sign(crate::jsmath::round(b2.units[u].x - b2.units[e].x)) == dx && js_sign(crate::jsmath::round(b2.units[u].y - b2.units[e].y)) == dy).collect();
            let tt = match nearest(b2, e, l) { Some(t) => t, None => return };
            b2.add_projectile(crate::sim::projectiles::ProjSpec { from: e, from_xy: None, target: tt, speed: if fix { 5.0 } else { 12.0 }, source: Some(e), hit_dead: false, visual: "enemy",
                on_hit: Rc::new(move |b3: &mut Battle, tgt: Option<UId>, _x: f64, _y: f64| {
                    let t = match tgt { Some(t) if b3.units[t].alive => t, _ => return };
                    let atk = b3.units[e].s().atk; hurt(b3, e, t, atk * scale, "arts");
                    if stun > 0.0 && b3.units[t].alive { b3.apply_status(t, "stun", crate::sim::status::StatusOpts { duration: Some(stun), source: Some(e), ..Default::default() }); }
                }) });
        }), crate::sim::hooks::Owner::Unit(e), false);
    }), true, Some(Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| (!fix || bt.units[e].blocked_by.is_none()) && !aligned(bt, e, fix).is_empty()))) { out.push(with_turn(b, a, "enemy_1404_msnip", "CrossAttack", true)); }
    out
}

/// helpers.js stepToward(u, tx, ty, dist)
pub(crate) fn step_toward(b: &mut Battle, u: UId, tx: f64, ty: f64, dist: f64) -> bool {
    let (dx, dy) = (tx - b.units[u].x, ty - b.units[u].y);
    use crate::sim::fixed;
    let d = fixed::length(dx, dy);
    if d <= dist + 1e-9 { b.units[u].x = tx; b.units[u].y = ty; return true; }
    b.units[u].x = fixed::offset(b.units[u].x, dx, d, dist); b.units[u].y = fixed::offset(b.units[u].y, dy, d, dist);
    false
}
/// archetypes.js blinkForward(b, e, dist): blink past the blocker along the path
pub(crate) fn blink_forward(b: &mut Battle, e: UId, dist: f64) -> Option<(f64, f64)> {
    if unbalanced_now(b, e) { return None; }
    let from = (b.units[e].x, b.units[e].y);
    let mut left = dist;
    let pts = b.units[e].route.pts.clone();
    let pi = b.units[e].route.pt_idx;
    if let Some(p) = pts.filter(|p| pi < p.len()) {
        let mut i = pi;
        while left > 1e-9 && i < p.len() {
            let q = p[i];
            let d = crate::detmath::hypot(q.0 - b.units[e].x, q.1 - b.units[e].y);
            if d <= left { b.units[e].x = q.0; b.units[e].y = q.1; left -= d; i += 1; } else { step_toward(b, e, q.0, q.1, left); left = 0.0; }
        }
    } else if let Some(l) = b.units[e].route.legs.get(b.units[e].route.leg_idx).cloned() {
        if l.t == "move" || l.t == "appear" { step_toward(b, e, l.c, l.r, dist); }
    }
    let (r, c) = (crate::jsmath::round(b.units[e].y) as i32, crate::jsmath::round(b.units[e].x) as i32);
    if !b.grid.ground_passable(r, c, false) && b.units[e].motion != "FLY" { b.units[e].x = from.0; b.units[e].y = from.1; return None; }
    let mut bs = BuffSpec::new("ab:blink"); bs.duration = Some(1.0); bs.flags = Some(Flags::of(&["invulnerable", "unblockable"])); b.add_buff(e, bs);
    b.units[e].route.pts = None;
    Some(from)
}

/// dot.js kitTank(ab, e): ground targets only, melee ×chuang_atk_scale on its blocker, 秽蚀轰击 when its SP is full
fn tank(b: &Battle, e: UId, ab: &EnemyAb) -> Ability {
    let melee = ab.t(&["Empty.attack@chuang_atk_scale"]).unwrap_or(1.0);
    let sk = ab.sk.get("PollutedRangedAtk").cloned();
    let raw = b.units[e].def.enemy().raw.clone();
    let spd = raw.get("sp").filter(|x| x.is_object()).cloned();
    let m0 = super::kits::num(spd.as_ref().and_then(|s| s.get("maxSp")), 0.0);
    let max = crate::jsmath::max(1.0, if m0 != 0.0 && !m0.is_nan() { m0 } else if sk.is_some() && sknum(sk.as_ref(), "sp") != 0.0 { sknum(sk.as_ref(), "sp") } else { ab.t(&["Empty.sp"]).unwrap_or(2.0) });
    let init = crate::jsmath::min(max, crate::jsmath::max(0.0, super::kits::num(spd.as_ref().and_then(|s| s.get("initSp")), 0.0)));
    let (life, low, high) = (skb(sk.as_ref(), "projectile_life_time", 0.0), skb(sk.as_ref(), "polluted_damage_low", 0.0), skb(sk.as_ref(), "polluted_damage_high", 0.0));
    Ability {
        spawn: spawn_fn(move |bt, e2, a| { a.set("sp", init.into()); a.set("skill", false.into()); bt.units[e2].mem.insert("_canTarget".into(), "groundOnly".into()); }),
        before: ab_fn(move |_c, _bt, _e2, a| { a.set("skill", (a.getn("sp") >= max).into()); false }),
        hit_out: ab_fn(move |c, bt, e2, a| { if let Some(d) = &c.info { if d.borrow().is_attack && !a.getb("skill") && c.target.is_some() && c.target == bt.units[e2].blocked_by { d.borrow_mut().amount *= melee; } } false }),
        attack: ab_fn(move |c, bt, e2, a| {
            if !a.getb("skill") { a.set("sp", crate::jsmath::min(max, a.getn("sp") + 1.0).into()); return false; }
            a.set("skill", false.into()); a.set("sp", 0.0.into());
            if let Some(&t) = c.targets.first() { let (x, y) = (bt.units[t].x, bt.units[t].y); pollution(bt, e2, x, y, 1.7, life, low, high); }
            false
        }),
        ..Default::default() }
}
/// archetypes.js statue(ab): melee when blocked; the first knock-out ⇒ an unblockable statue for `dur` s ⇒ an arts flyer
fn statue(ab: &EnemyAb) -> Ability {
    let dur = ab.t(&["stone.duration"]).unwrap_or(0.0);
    let (d, r) = (ab.t(&["stone.def"]).unwrap_or(0.0), ab.t(&["stone.magic_resistance"]).unwrap_or(0.0));
    Ability {
        spawn: spawn_fn(|bt, e, _a| { bt.units[e].mem.insert("_profileMelee".into(), true.into()); }),
        killed: ab_fn(move |_c, bt, e, a| {
            if a.getb("done") || !(dur > 0.0) { return false; }
            a.set("done", true.into());
            let no_atk = bt.units[e].eprofile.no_attack;
            rebirth_cleanse(bt, e);
            rebirth_cooldowns(bt, e);
            bt.units[e].eprofile.no_attack = true;
            let mh = bt.units[e].s().max_hp; bt.units[e].hp = mh;
            if let Some(x) = super::enemies::ab_of_opt(bt, e) { let mut x = x.borrow_mut(); let mut im = x.immune.clone().unwrap_or_default(); if !im.iter().any(|s| s == "levitate") { im.push("levitate".into()); } x.immune = Some(im); }
            set_form(bt, e, "stone");
            let mut bs = BuffSpec::new("ab:stone"); bs.duration = Some(dur); bs.visible = true; bs.flags = Some(Flags::of(&["noMove", "selfBound", "unblockable", "noDisplace"]));
            bs.mods = Some(vec![("defFlat".into(), d), ("resFlat".into(), r)]);
            bs.on_expire = Some(Rc::new(move |b2: &mut Battle, _u: UId, _b: &BuffRef, _dt: f64| {
                if !b2.units[e].alive { return; }
                b2.units[e].motion = "FLY".into();
                b2.units[e].eprofile.no_attack = no_atk;
                b2.units[e].mem.insert("_profileMelee".into(), false.into());
                b2.units[e].eprofile.dmg_type = Some("arts".into());
                b2.units[e].mem.insert("_canTarget".into(), "noFly".into());
                let mut bs = BuffSpec::new("ab:flight"); bs.persist = true; bs.flags = Some(Flags::of(&["noDisplace"])); b2.add_buff(e, bs);
                b2.units[e].route.pts = None;
                set_form(b2, e, "fly");
            }));
            bt.add_buff(e, bs);
            true
        }), ..Default::default() }
}
/// element.js kitParasite(ab): taunt −1; parasitises its blocker (arts per second, element taken ×; its burst spreads)
fn parasite(ab: &EnemyAb) -> Vec<Ability> {
    let (scale, el_mul) = (ab.t(&["1.atk_scale"]).unwrap_or(0.0), ab.t(&["1.ep_damage_scale"]).unwrap_or(1.0));
    let host: Rc<std::cell::Cell<Option<UId>>> = Default::default();
    let (h1, h2) = (host.clone(), host.clone());
    vec![Ability { spawn: spawn_fn(|bt, e, _a| { let mut bs = BuffSpec::new("ab:taunt"); bs.mods = Some(vec![("taunt".into(), -1.0)]); bs.persist = true; bt.add_buff(e, bs); }), ..Default::default() },
    Ability { iv: 0.2,
        tick: tick_fn(move |bt, e, _a, _dt| {
            let hs = bt.units[e].blocked_by.filter(|&x| bt.units[x].alive);
            if let Some(old) = h1.get() { if Some(old) != hs { bt.remove_buff_key(old, "ab:parasite"); bt.remove_buff_key(e, "ab:parasiteAttached"); h1.set(None); } }
            let hs = match hs { Some(x) if h1.get() != Some(x) => x, _ => return };
            h1.set(Some(hs));
            // ensureParasiteHook
            if !crate::jsv::truthy(bt.mem.get("enemies:parasiteHook")) {
                bt.mem.insert("enemies:parasiteHook".into(), true.into());
                bt.on("elementHit", Rc::new(|b2: &mut Battle, c: &mut crate::sim::hooks::Ctx| {
                    let t = match c.target { Some(t) => t, None => return };
                    let d = match &c.info { Some(d) => d.clone(), None => return };
                    if d.borrow().typ != "element" { return; }
                    let m = b2.units[t].find_buff("ab:parasite").map(|bf| super::kits::num(bf.borrow().data.get("epMul"), 1.0)).unwrap_or(1.0);
                    if m > 0.0 && m != 1.0 { d.borrow_mut().mul *= m; }
                }), 20.0, crate::sim::hooks::Owner::None, false);
            }
            let (tc, tr) = (bt.units[hs].tile_c as f64, bt.units[hs].tile_r as f64);
            let (fx, fy) = (bt.units[e].x, bt.units[e].y);
            step_toward(bt, e, tc, tr, crate::detmath::hypot(tc - fx, tr - fy));
            bt.units[e].route.pts = None;
            let mut bs = BuffSpec::new("ab:parasiteAttached"); bs.flags = Some(Flags::of(&["noMove", "selfBound"])); bt.add_buff(e, bs);
            let mut bs = BuffSpec::new("ab:parasite"); bs.visible = true; bs.interval = 1.0;
            bs.data.insert("src".into(), json!(e)); bs.data.insert("spread".into(), json!(1000.0)); bs.data.insert("epMul".into(), json!(el_mul));
            bs.on_tick = Some(Rc::new(move |b2: &mut Battle, u: UId, _b: &BuffRef, _dt: f64| {
                if b2.units[e].alive { let atk = b2.units[e].s().atk; b2.deal_damage(Some(e), u, crate::sim::attack::DmgOpts { amount: atk * scale, typ: "arts".into(), can_dodge: Some(false), ignore_select: true, tags: vec!["enemyAbility".into(), "parasite".into()], ..Default::default() }); }
            }));
            bt.add_buff(hs, bs);
        }),
        death: ab_fn(move |_c, bt, e, _a| { if let Some(h) = h2.get() { bt.remove_buff_key(h, "ab:parasite"); } bt.remove_buff_key(e, "ab:parasiteAttached"); false }),
        ..Default::default() }]
}

/// archetypes.js resist(immune): 抵抗 from the spawn (+ status immunities)
fn resist_ab(ab: &EnemyAb, immune: &'static [&'static str]) -> Ability {
    let v = -ab.t(&["Buff.one_minus_status_resistance"]).unwrap_or(-0.5);
    let val = if v > 0.0 { crate::jsmath::min(1.0, v) } else { 0.5 };
    Ability { spawn: spawn_fn(move |bt, e, _a| {
        bt.apply_status(e, "resist", crate::sim::status::StatusOpts { source: Some(e), value: Some(val), ..Default::default() });
        if !immune.is_empty() { if let Some(x) = super::enemies::ab_of_opt(bt, e) { let mut x = x.borrow_mut(); let mut im = x.immune.clone().unwrap_or_default(); for k in immune { if !im.iter().any(|s| s == k) { im.push(k.to_string()); } } x.immune = Some(im); } }
    }), ..Default::default() }
}
/// dot.js kitDsubrl(ab, e): no attack; an arts pulse on every area ally in range each second (+ neural per pulse that lands)
fn dsubrl(ab: &EnemyAb) -> Vec<Ability> {
    let ratio = ab.t(&["EpDamage.ep_damage_ratio"]).unwrap_or(0.0);
    vec![resist_ab(ab, &["sluggish"]), Ability {
        spawn: spawn_fn(move |bt, e2, _a| {
            bt.units[e2].eprofile.no_attack = true;
            if ratio > 0.0 {
                bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut crate::sim::hooks::Ctx| {
                    if c.source != Some(e2) { return; }
                    let tagged = c.info.as_ref().map(|d| d.borrow().tags.iter().any(|t| t == "nestPulse")).unwrap_or(false);
                    if !tagged { return; }
                    if let Some(t) = c.target { let atk = b2.units[e2].s().atk; elem(b2, e2, t, "neural", atk * ratio); }
                }), 0.0, crate::sim::hooks::Owner::Unit(e2), false);
            }
        }),
        iv: 1.0,
        tick: tick_fn(|bt, e2, _a, _dt| {
            if bt.units[e2].hidden { return; }
            let rr = bt.units[e2].base.range_radius; let r = if rr != 0.0 && !rr.is_nan() { rr } else { 1.6 };
            let (x, y) = (bt.units[e2].x, bt.units[e2].y);
            for u in area_allies(bt, e2, x, y, r) {
                let atk = bt.units[e2].s().atk;
                if bt.units[u].alive && atk > 0.0 { bt.deal_damage(Some(e2), u, crate::sim::attack::DmgOpts { amount: atk, typ: "arts".into(), can_dodge: Some(true), is_skill: true, tags: vec!["enemyAbility".into(), "nestPulse".into()], ..Default::default() }); }
            }
        }),
        ..Default::default() }]
}

/// helpers.js targetsNear(b, e, r): the allies within r it could target at range
pub(crate) fn targets_near(b: &mut Battle, e: UId, r: f64) -> Vec<UId> { let (x, y) = (b.units[e].x, b.units[e].y); let l = b.allies_in_radius(x, y, r, None, false); l.into_iter().filter(|&a| b.can_target_ally(e, a, true)).collect() }
pub(crate) fn by_priority(b: &mut Battle, e: UId, mut l: Vec<UId>) -> Vec<UId> { b.sort_ally_targets(e, &mut l); l }
/// helpers.js areaAlliesInTiles(b, src, r, c, 'plus', 1)
fn area_allies_plus(b: &mut Battle, src: UId, r: i32, c: i32) -> Vec<UId> {
    let near: Vec<UId> = allies_all(b).into_iter().filter(|&a| !b.units[a].hidden && (b.units[a].tile_r - r).abs() + (b.units[a].tile_c - c).abs() <= 1).collect();
    near.into_iter().filter(|&u| aura_selectable(b, u) && !(b.units[u].s().flags.has("liftoff") && b.evades_ground(Some(src), u))).collect()
}
/// helpers.js targetAndArea(t, area)
fn target_and_area(b: &Battle, t: UId, area: Vec<UId>) -> Vec<UId> {
    if b.units[t].alive && b.units[t].deployed { let mut v = vec![t]; v.extend(area.into_iter().filter(|&u| u != t)); v } else { area }
}
fn cqbw(b: &Battle, e: UId, ab: &EnemyAb) -> Vec<Ability> {
    let s = ab.sk.get("C4").cloned();
    let rr = b.units[e].base.range_radius;
    let r = skb(s.as_ref(), "range_radius", rr); let scale = skb(s.as_ref(), "atk_scale", 1.0);
    cd_skill(s.as_ref(), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| {
        let l = targets_near(bt, e2, r); let l = by_priority(bt, e2, l);
        let n = if bt.units[e2].hp_ratio() < 0.5 { 2 } else { 1 };
        for &t in l.iter().take(n) {
            let (x, y) = (bt.units[t].x, bt.units[t].y);
            bt.after(1.0, Rc::new(move |b2: &mut Battle, _s| {
                let area = area_allies(b2, e2, x, y, 1.0);
                for u in target_and_area(b2, t, area) { let atk = b2.units[e2].s().atk; hurt(b2, e2, u, atk * scale, "phys"); }
            }), crate::sim::hooks::Owner::None, false);
        }
    }), false, Some(Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| !targets_near(bt, e2, r).is_empty()))).map(|a| with_turn(b, a, "enemy_1504_cqbw", "C4", true)).into_iter().collect()
}
/// leaders.js kitDekght(ab): rage when the other 凋零骑士 / 腐败骑士 dies
fn dekght_partner(ab: &EnemyAb) -> Ability {
    let rage = vec![("atkPct".to_string(), ab.t(&["triggerrage.atk"]).unwrap_or(0.0)), ("aspd".to_string(), ab.t(&["triggerrage.attack_speed"]).unwrap_or(0.0)), ("moveMul".to_string(), 1.0 + ab.t(&["triggerrage.move_speed"]).unwrap_or(0.0))];
    Ability { spawn: spawn_fn(|bt, e2, _a| watch_deaths(bt, e2)),
        other_death: ab_fn(move |c, bt, e2, a| {
            let u = match c.unit { Some(u) => u, None => return false };
            if a.getb("raged") || u == e2 || !bt.units[u].def_id.contains("enemy_1513_dekght") { return false; }
            a.set("raged", true.into());
            let mut bs = BuffSpec::new("ab:rage"); bs.mods = Some(rage.clone()); bs.persist = true; bs.visible = true; bt.add_buff(e2, bs);
            false
        }), ..Default::default() }
}
fn dekght2(b: &Battle, e: UId, ab: &EnemyAb) -> Vec<Ability> {
    let rage = vec![("atkPct".to_string(), ab.t(&["triggerrage.atk"]).unwrap_or(0.0)), ("aspd".to_string(), ab.t(&["triggerrage.attack_speed"]).unwrap_or(0.0)), ("moveMul".to_string(), 1.0 + ab.t(&["triggerrage.move_speed"]).unwrap_or(0.0))];
    let partner = Ability { spawn: spawn_fn(|bt, e2, _a| watch_deaths(bt, e2)),
        other_death: ab_fn(move |c, bt, e2, a| {
            let u = match c.unit { Some(u) => u, None => return false };
            if a.getb("raged") || u == e2 || !bt.units[u].def_id.contains("enemy_1513_dekght") { return false; }
            a.set("raged", true.into());
            let mut bs = BuffSpec::new("ab:rage"); bs.mods = Some(rage.clone()); bs.persist = true; bs.visible = true; bt.add_buff(e2, bs);
            false
        }), ..Default::default() };
    let s = ab.sk.get("TripleAttack").cloned();
    let (delay, scale) = (skb(s.as_ref(), "dekght_2[aoe].interval", 0.0), skb(s.as_ref(), "dekght_2[aoe].atk_scale", 1.0));
    let rr = b.units[e].base.range_radius; let r = if rr != 0.0 && !rr.is_nan() { rr } else { 2.5 };
    let mut out = vec![partner, max_targets(2.0)];
    if let Some(a) = cd_skill(s.as_ref(), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| {
        let l = targets_near(bt, e2, r); let l = by_priority(bt, e2, l);
        for &t in l.iter().take(3) {
            let (tr, tc) = (bt.units[t].tile_r, bt.units[t].tile_c);
            bt.after(delay, Rc::new(move |b2: &mut Battle, _s| {
                if !b2.units[e2].alive { return; }
                let area = area_allies_plus(b2, e2, tr, tc);
                for u in target_and_area(b2, t, area) { let atk = b2.units[e2].s().atk; hurt(b2, e2, u, atk * scale, "arts"); }
            }), crate::sim::hooks::Owner::Unit(e2), false);
        }
    }), false, Some(Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| !targets_near(bt, e2, r).is_empty()))) { out.push(with_turn(b, a, "enemy_1513_dekght_2", "TripleAttack", true)); }
    out
}
fn shadow_blade(ab: &EnemyAb) -> Vec<Ability> {
    let bat = super::kits::num(ab.t.get("traitAbility.base_attack_time"), 0.0);
    vec![stealth(), Ability { iv: 0.5, tick: tick_fn(move |bt, e, _a, _dt| {
        let (x, y) = (bt.units[e].x, bt.units[e].y);
        let partner = bt.enemies_in_radius(x, y, 3.0, false).into_iter().find(|&o| bt.units[o].def_id.contains("enemy_1174_duholy"));
        let r = partner.and_then(|p| super::enemies::ab_of_opt(bt, p)).map(|x| x.borrow().t(&["traitAbility.range_radius"]).unwrap_or(1.1)).unwrap_or(1.1);
        if let Some(p) = partner { if crate::detmath::hypot(bt.units[p].x - x, bt.units[p].y - y) <= r + 1e-9 && bt.units[e].base.bat > 0.0 { let bb = bt.units[e].base.bat; aura_buff(bt, e, "ab:shadowSync", 0.5, vec![("batPct".into(), bat / bb)]); } }
    }), ..Default::default() }]
}

/// times.js kitTeapot(ab): death spawn + an arts splash on every attack (radius 1, no flyers, dodgeable) + a death blast
fn teapot(ab: &EnemyAb) -> Vec<Ability> {
    let ds = death_spawn(ab.t_s.get("DeadSpawn.enemy_key").and_then(|x| x.as_str()).map(|s| s.to_string()), ab.t(&["DeadSpawn.cnt"]).unwrap_or(0.0));
    let splash = Ability {
        before: ab_fn(|_c, bt, e, a| { a.set("splash", true.into()); bt.units[e].eprofile.atk_scale = 1.0; false }),
        hit_out: ab_fn(|c, bt, e, a| {
            let t = match c.target { Some(t) => t, None => return false };
            let d = match &c.info { Some(d) => d.clone(), None => return false };
            if !a.getb("splash") || !d.borrow().is_attack { return false; }
            let typ = d.borrow().typ.clone();
            let (x, y) = (bt.units[t].x, bt.units[t].y);
            for u in area_allies(bt, e, x, y, 1.0) {
                if u == t || bt.units[u].is_flying() { continue; }
                let atk = bt.units[e].s().atk;
                if bt.units[u].alive && atk > 0.0 { bt.deal_damage(Some(e), u, crate::sim::attack::DmgOpts { amount: atk, typ: typ.clone(), can_dodge: Some(true), is_skill: true, tags: vec!["enemyAbility".into(), "splash".into()], ..Default::default() }); }
            }
            false
        }), ..Default::default() };
    let (aspd, dur) = (ab.t(&["DeadBoom.attack_speed"]).unwrap_or(0.0), ab.t(&["DeadBoom.duration"]).unwrap_or(0.0));
    let boom = Ability { sil: true, death: ab_fn(move |c, bt, e, _a| {
        if c.reason.as_deref() != Some("killed") { return false; }
        let (atk, x, y) = (bt.units[e].s().atk, bt.units[e].x, bt.units[e].y);
        let key = format!("ab:teaBoom:{}", bt.units[e].id);
        for u in area_allies(bt, e, x, y, 1.25) {
            if bt.units[u].is_flying() { continue; }
            if bt.units[u].alive && atk > 0.0 { bt.deal_damage(None, u, crate::sim::attack::DmgOpts { amount: atk, typ: "arts".into(), can_dodge: Some(false), is_skill: true, tags: vec!["enemyAbility".into(), "teaBoom".into()], ..Default::default() }); }
            if bt.units[u].alive && dur > 0.0 && aspd != 0.0 { let mut bs = BuffSpec::new(&key); bs.duration = Some(dur); bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("aspd".into(), aspd)]); bs.visible = true; bt.add_buff(u, bs); }
        }
        false
    }), ..Default::default() };
    vec![ds, splash, boom]
}

/// fly.js kitSteal(ab): “萨科塔之眼” — self fear below half; its attack steals ammo instead of hitting (no flyer targets)
fn steal(ab: &EnemyAb) -> Vec<Ability> {
    let n = ab.t(&["DamageOrBullet.attack@minus_bullet"]).unwrap_or(1.0);
    vec![self_fear(ab), Ability {
        spawn: spawn_fn(|bt, e, _a| { bt.units[e].mem.insert("_canTarget".into(), "noFly".into()); }),
        hit_out: ab_fn(move |c, bt, _e, _a| {
            let d = match &c.info { Some(d) => d.clone(), None => return false };
            if !d.borrow().is_attack { return false; }
            let t = match c.target { Some(t) => t, None => return false };
            let ammo_skill = bt.units[t].skill.as_ref().map(|s| s.active && s.kind == "ammo" && s.ammo_left > 0.0).unwrap_or(false);
            if ammo_skill {
                let left = { let s = bt.units[t].skill.as_mut().unwrap(); s.ammo_left = crate::jsmath::max(0.0, s.ammo_left - n); s.ammo_left };
                if left <= 0.0 { bt.skill_end(t, "ammo"); }
            } else if bt.units[t].trait_ammo.map(|a| a > 0.0).unwrap_or(false) {
                // (t.trait && t.trait.ammo) > 0: a 猎手's trait ammo (None = undefined)
                let a = bt.units[t].trait_ammo.unwrap();
                bt.units[t].trait_ammo = Some(crate::jsmath::max(0.0, a - n));
            } else { return false; }
            d.borrow_mut().cancel = true;
            false
        }), ..Default::default() }]
}
/// element.js kitFlameVine(ab): 灼藤 — ATK ramps until its first attack (3×3 arts + burn), burn on later hits
fn flame_vine(ab: &EnemyAb) -> Ability {
    let (add, time) = (ab.t(&["pow.add_max_atk"]).unwrap_or(0.0), ab.t(&["pow.time"]).unwrap_or(0.0));
    let (first, normal) = (ab.t(&["pow.attack@ep_damage_ratio"]).unwrap_or(0.0), ab.t(&["pow.attack@ep_damage_ratio_normal"]).unwrap_or(0.0));
    Ability { iv: 0.5,
        spawn: spawn_fn(|bt, _e, a| { a.set("t0", bt.time.into()); a.set("first", true.into()); }),
        tick: tick_fn(move |bt, e, a, _dt| {
            if !a.getb("first") || !(time > 0.0) { return; }
            let k = crate::jsmath::min(1.0, (bt.time - a.getn("t0")) / time);
            let mut bs = BuffSpec::new("ab:pow"); bs.mods = Some(vec![("atkPct".into(), add * k)]); bs.persist = true; bt.add_buff(e, bs);
        }),
        dealt: ab_fn(move |c, bt, e, a| {
            let t = match c.target { Some(t) => t, None => return false };
            if a.getb("first") {
                a.set("first", false.into());
                let (tr, tc) = (bt.units[t].tile_r, bt.units[t].tile_c);
                let near: Vec<UId> = allies_all(bt).into_iter().filter(|&x| !bt.units[x].hidden && (bt.units[x].tile_r - tr).abs().max((bt.units[x].tile_c - tc).abs()) <= 1).collect();
                let area: Vec<UId> = near.into_iter().filter(|&u| aura_selectable(bt, u) && !(bt.units[u].s().flags.has("liftoff") && bt.evades_ground(Some(e), u))).collect();
                for u in target_and_area(bt, t, area) { if u != t { let atk = bt.units[e].s().atk; hurt(bt, e, u, atk, "arts"); } let atk = bt.units[e].s().atk; elem(bt, e, u, "burn", atk * first); }
                bt.remove_buff_key(e, "ab:pow");
            } else { let atk = bt.units[e].s().atk; elem(bt, e, t, "burn", atk * normal); }
            false
        }),
        attack: ab_fn(|_c, bt, e, _a| {
            let (x, y) = (bt.units[e].x, bt.units[e].y);
            for o in bt.enemies_in_radius(x, y, 1.5, false) {
                if bt.units[o].def_id != "enemy_10065_ftzlc" { continue; }
                if let Some(oab) = super::enemies::ab_of_opt(bt, o) { if !oab.borrow().mem.get("ignited").and_then(|v| v.as_bool()).unwrap_or(false) { oab.borrow_mut().mem.insert("ignited".into(), true.into()); } }
            }
            false
        }),
        ..Default::default() }
}

/// element.js kitDeathEye(ab, e): apoptosis on hit + the DeathEye channel (arts per second on the locked target, then an
/// apoptosis burst on it and the allies around it; the attack's turn)
fn death_eye(b: &Battle, e: UId, ab: &EnemyAb) -> Vec<Ability> {
    let s = ab.sk.get("DeathEye").cloned();
    let rr = b.units[e].base.range_radius; let r = if rr != 0.0 && !rr.is_nan() { rr } else { 2.5 };
    let (dur, scale, ratio) = (skb(s.as_ref(), "hit_duration", 0.0), skb(s.as_ref(), "atk_scale", 0.0), skb(s.as_ref(), "ep_damage_ratio", 0.0));
    let mut out = vec![ep("apoptosis", ab.t(&["empty.attack@ep_damage_ratio"]).unwrap_or(0.0))];
    if let Some(a) = cd_skill(s.as_ref(), Rc::new(move |bt: &mut Battle, e2: UId, a: &Rc<Ability>| {
        let l = targets_near(bt, e2, r); let l = by_priority(bt, e2, l);
        let t = match l.first() { Some(&t) => t, None => return };
        let mut bs = BuffSpec::new("ab:channel"); bs.duration = Some(dur); bs.flags = Some(Flags::of(&["disarm"])); bt.add_buff(e2, bs);
        let n = Rc::new(std::cell::Cell::new(0.0));
        let a2 = a.clone();
        bt.every(1.0, Rc::new(move |b2: &mut Battle, h: &crate::sim::hooks::SchedRef| {
            if !b2.units[e2].alive { h.borrow_mut().cancelled = true; return; }
            let stop = |b3: &mut Battle| { h.borrow_mut().cancelled = true; b3.remove_buff_key(e2, "ab:channel"); if let Some(cd) = a2.cd { let l = crate::jsmath::max(a2.getn("left"), cd); a2.set("left", l.into()); } };
            let f = b2.units[e2].s().flags;
            if f.has("stun") || f.has("silence") || !b2.units[t].alive { stop(b2); return; }
            let atk = b2.units[e2].s().atk; hurt(b2, e2, t, atk * scale, "arts");
            n.set(n.get() + 1.0);
            if n.get() >= dur {
                stop(b2);
                let (x, y) = (b2.units[t].x, b2.units[t].y);
                let area = area_allies(b2, e2, x, y, 1.0);
                for u in target_and_area(b2, t, area) { let atk = b2.units[e2].s().atk; elem(b2, e2, u, "apoptosis", atk * ratio); }
            }
        }), crate::sim::hooks::Owner::Unit(e2), false);
    }), true, Some(Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| !targets_near(bt, e2, r).is_empty()))) { out.push(with_turn(b, a, "enemy_1275_dwlock_2", "DeathEye", true)); }
    out
}

/// SH_DEV_FIXES: the enemies with a kit upstream that 0.4.1 has none for (the simdata's hasKit, written by the 0.4.1 JS, is
/// false for them): 炫目刀技厨师 (bountyfoes), 畸变恶性瘤 (tumor). Off = no kit, as 0.4.1.
pub fn dev_has_kit(key: &str) -> bool {
    match key {
        "enemy_10229_agactr_2" => crate::devfix::on(crate::devfix::BOUNTYFOES),
        "enemy_1138_tumor" => crate::devfix::on(crate::devfix::TUMOR),
        _ => false,
    }
}
/// SH_REAL_FIXES=orchestra: enemies of the training pool with a client skill the remake has no kit for (hasKit false, no KITS
/// entry upstream either): 残党 / 巫王乐团圆号手 and 鼓手 (特训敌人·致命 pool, so a T slot of any normal round). Off = no kit.
pub fn real_has_kit(key: &str) -> bool {
    if super::encounters::builder(key).is_some() { return true; }
    match key {
        "enemy_1373_ltnhor" | "enemy_1373_ltnhor_2" | "enemy_1376_ltndru" | "enemy_1376_ltndru_2" => crate::realfix::on(crate::realfix::ORCHESTRA),
        _ => false,
    }
}
/// orchestra: the 3-attack cycle of the 乐团 skills — client spCost 2; PRTS (圆号手 「每次普通攻击成功攻击前回复1SP」, 鼓手 「攻击回复
/// 每次攻击回复1点技力」, max 2): the two attacks that fill the SP are normal ones, the third is the skill (it spends the SP and
/// gains none), as nthOf (spCost + 1). Both abilities are format SILENCE: a silenced one never casts; as nth_attack_status,
/// under SH_DEV_FIXES=silence its attacks during the silence still charge it (stopping at the trigger), else they do not count.
/// State on the ability: `cnt` (SP), `power` (the attack under way is the skill).
fn orch_ready(bt: &mut Battle, e: UId, a: &Ability, n: f64) -> bool { a.getn("cnt") >= n - 1.0 && !bt.units[e].s().flags.has("silence") }
fn orch_count(bt: &mut Battle, e: UId, a: &Ability, n: f64) {
    let cnt = a.getn("cnt");
    let next = if a.getb("power") { 0.0 } else if bt.units[e].s().flags.has("silence") && !crate::devfix::on(crate::devfix::SILENCE) { cnt } else { crate::jsmath::min(cnt + 1.0, n - 1.0) };
    a.set("cnt", next.into()); a.set("power", false.into());
}
/// SH_REAL_FIXES=orchestra: 残党乐团圆号手 / 巫王乐团圆号手 (enemy_1373_ltnhor / _2) — client ability 「攻击2次后，下一次攻击额外
/// 攻击一个目标」 (attackTwoTarget spCost 2). PRTS 劈音: 「对目标及目标半径1.5范围内的1名其他我方单位造成攻击力100%的物理伤害」,
/// only when an ally is in its range (it needs the attack's target). Read: the skill attack strikes its target as a normal attack
/// and one more ally — the first, in the enemy's target order, of the targetable allies within 1.5 of that target (its own
/// shot, ATK ×1; none there: the target alone, the SP still spent).
/// [ASSUMED] the attackTwoTarget_enthu variant (激昂变奏: arts) never applies: 卫戍协议 has no act29side mode switch (no
/// enthu / depressed buff in the activity's effects, waves or levels). The client spData (INCREASE_WITH_TIME, no increment)
/// is not used: PRTS and the ability text both charge by attacks.
fn horn(ab: &EnemyAb) -> Ability {
    let n = nth_of(ab.sk.get("attackTwoTarget"));
    Ability {
        spawn: spawn_fn(|_bt, _e, a| { a.set("cnt", 0.0.into()); a.set("power", false.into()); }),
        before: ab_fn(move |c, bt, e, a| {
            let p = orch_ready(bt, e, a, n) && !c.targets.is_empty();
            a.set("power", p.into());
            if !p { return false; }
            let t = c.targets[0];
            let (x, y) = (bt.units[t].x, bt.units[t].y);
            let mut near: Vec<UId> = bt.allies_in_radius(x, y, 1.5, None, false).into_iter().filter(|&u| u != t && !c.targets.contains(&u)).collect();
            near.retain(|&u| bt.can_target_ally(e, u, true));
            bt.sort_ally_targets(e, &mut near);
            if let Some(&u) = near.first() { c.targets.push(u); }
            false
        }),
        attack: ab_fn(move |_c, bt, e, a| { orch_count(bt, e, a, n); false }),
        ..Default::default() }
}
/// SH_REAL_FIXES=orchestra: 残党乐团鼓手 / 巫王乐团鼓手 (enemy_1376_ltndru / _2) — client ability 「攻击2次后，下一次攻击对攻击
/// 范围内所有目标造成溅射伤害」 (aoeAttack spCost 2; spData INCREASE_WHEN_ATTACK, increment 1, max 2). The client tables leave
/// its range undefined (rangeRadius −1: the remake reads 0, a blocker-only attacker); the prefab values are PRTS's:
/// - normal attack: 「未被阻挡时可以攻击半径1.5范围内的1名我方单位」 → range radius 1.5 (as the other ranged enemies: blocked, it
///   strikes its blocker first);
/// - 重奏: 「触发技能不需要目标」, all allies within radius 2.0 (以中点判定: from its own position, no collider) take ATK ×1 arts
///   (远程 / 法术 / 普通伤害: dealt as an attack).
/// Read: the skill takes the third attack's turn — the strike on that attack's target is replaced by the 2.0 blast (the attack
/// cooldown restarts as after a strike). [ASSUMED] it fires at that attack's moment (an ally in its 1.5 range or its blocker),
/// not as soon as the SP is full with nobody in range; aoeAttack_enthu (激昂变奏: radius 3.0, range 2.2) never applies.
fn drummer(ab: &EnemyAb) -> Ability {
    let n = nth_of(ab.sk.get("aoeAttack"));
    const RANGE: f64 = 1.5; const BLAST: f64 = 2.0;
    Ability {
        spawn: spawn_fn(|bt, e, a| {
            a.set("cnt", 0.0.into()); a.set("power", false.into());
            if !(bt.units[e].base.range_radius > 0.0) { bt.units[e].base.range_radius = RANGE; bt.units[e].mark_dirty(); }
        }),
        before: ab_fn(move |c, bt, e, a| {
            if !(orch_ready(bt, e, a, n) && !c.targets.is_empty()) { return false; }
            // the skill replaces the strike: no normal hit, the blast instead, the attack's cooldown as after a strike
            c.targets.clear();
            let iv = bt.units[e].s().interval; bt.units[e].atk_cd = iv;
            let (x, y) = (bt.units[e].x, bt.units[e].y);
            let atk = bt.units[e].s().atk;
            bt.units[e].last_attack_at = bt.time;
            bt.attack_seq += 1;
            let attack_id = bt.attack_seq;
            for u in bt.allies_in_radius(x, y, BLAST, None, false) {
                if !bt.units[e].alive { break; }
                if !bt.units[u].alive || !bt.can_target_ally(e, u, true) || !(atk > 0.0) { continue; }
                bt.deal_damage(Some(e), u, crate::sim::attack::DmgOpts { amount: atk, typ: "arts".into(), is_attack: true, attack_id, attack_type: Some("NORMAL".into()), apply_way: Some("RANGED".into()), tags: vec!["enemyAbility".into(), "aoeAttack".into()], ..Default::default() });
            }
            a.set("power", true.into());
            orch_count(bt, e, a, n);
            false
        }),
        attack: ab_fn(move |_c, bt, e, a| { orch_count(bt, e, a, n); false }),
        ..Default::default() }
}
/// regulation.js kitAgactr 炫目刀技厨师 (enemy_10229_agactr_2, the 「悬赏·特异III」 bounty), SH_DEV_FIXES=bountyfoes (upstream
/// 3fdb4754 / PR #1083, merged in 2a977b6a, DESIGN §37.497): PRTS 「使自身周围一定范围内地面敌人的攻击速度和法术抗性提升」 —
/// AuraAttributeUp within `range_radius` (2.5) on every ground enemy there, itself included, ignoring targetability, one aura
/// per cook (its own buff key: stackable), not silenceable: aspd +`attack_speed` (50), resFlat +`magic_resistance` (25),
/// defFlat +`def` (0: left out). [ASSUMED upstream] the 0.25 s refresh, the buff lasting iv + 0.1; its death clears it.
/// Off = 0.4.1: the cook has no kit (hasKit false), a plain enemy.
fn agactr(ab: &EnemyAb) -> Vec<Ability> {
    let r = rtv(ab, "AuraAttributeUp.range_radius", 2.5);
    let (aspd, res, def) = (rtv(ab, "AuraAttributeUp.attack_speed", 0.0), rtv(ab, "AuraAttributeUp.magic_resistance", 0.0), rtv(ab, "AuraAttributeUp.def", 0.0));
    let mut mods: Mods = vec![];
    for (k, v) in [("aspd", aspd), ("resFlat", res), ("defFlat", def)] { if v != 0.0 && !v.is_nan() { mods.push((k.into(), v)); } }
    if !(r > 0.0) || mods.is_empty() { return vec![]; }
    const IV: f64 = 0.25;
    let apply: Rc<dyn Fn(&mut Battle, UId)> = Rc::new(move |bt: &mut Battle, e: UId| {
        let key = format!("reg:agactr:{}", bt.units[e].id);
        let (x, y) = (bt.units[e].x, bt.units[e].y);
        for o in bt.enemies_in_radius(x, y, r, false) {
            if bt.units[o].is_flying() { continue; }
            let mut bs = BuffSpec::new(&key); bs.duration = Some(IV + 0.1); bs.refresh = Some(Refresh::Replace); bs.mods = Some(mods.clone()); bs.visible = true; bt.add_buff(o, bs);
        }
    });
    let a2 = apply.clone();
    vec![Ability { iv: IV,
        spawn: spawn_fn(move |bt, e, _a| apply(bt, e)),
        tick: tick_fn(move |bt, e, _a, _dt| a2(bt, e)),
        death: ab_fn(|_c, bt, e, _a| {
            let key = format!("reg:agactr:{}", bt.units[e].id);
            for o in bt.enemies.clone() { if bt.units[o].alive { bt.remove_buff_key(o, &key); } }
            false
        }),
        ..Default::default() }]
}
const TUMOR_SLOW_KEY: &str = "reg:tumorSlow";
/// regulation.js kitTumor 畸变恶性瘤 (enemy_1138_tumor: the 变异沙地兽α / 岩蛛α / 巨岩蛛α splits and 巨岩蛛α's SummonToken),
/// SH_DEV_FIXES=tumor (upstream dcdda806 / PR #1092, merged in 7aa1b775, + 260a5a2b r112, DESIGN §37.514; PRTS 「被阻挡时使阻挡单位
/// 攻击速度极大幅降低」): the unit blocking it gets aspdMul 1 + `atkSpeedDown.attack_speed` (−0.8 → ×0.2, a direct multiplier on
/// the attack speed, upstream's live-battle check 海沫 168 → 33), not stacking across several tumors on the same blocker, not
/// silenceable; synced on 'blocked' and every tick, and taken off when the block ends on any path ('unblocked', before the
/// blocker's next swing), when the tumor dies, or when its blocker changes — unless another living tumor still holds that
/// blocker. Off = 0.4.1: no kit (hasKit false), no slow.
fn tumor(ab: &EnemyAb) -> Vec<Ability> {
    let delta = rtv(ab, "atkSpeedDown.attack_speed", -0.8);
    let mul = crate::jsmath::max(0.0, 1.0 + delta);
    if !(mul < 1.0) { return vec![]; }
    fn host_of(a: &Ability) -> Option<UId> { a.st.borrow().get("host").and_then(|x| x.as_u64()).map(|x| x as UId) }
    fn release(b: &mut Battle, e: UId, a: &Ability) {
        let prev = match host_of(a) { Some(p) => p, None => return };
        a.set("host", Value::Null);
        if b.units[prev].alive && !b.units[prev].blocking.iter().any(|&o| o != e && b.units[o].alive && b.units[o].def_id == b.units[e].def_id) { b.remove_buff_key(prev, TUMOR_SLOW_KEY); }
    }
    fn sync(b: &mut Battle, e: UId, a: &Ability, mul: f64) {
        let host = b.units[e].blocked_by.filter(|&h| b.units[h].alive);
        let cur = host_of(a);
        if cur.is_some() && cur != host { release(b, e, a); }
        if let Some(h) = host {
            a.set("host", (h as u64).into());
            if b.units[h].find_buff(TUMOR_SLOW_KEY).is_none() {
                let mut bs = BuffSpec::new(TUMOR_SLOW_KEY); bs.duration = Some(f64::INFINITY); bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("aspdMul".into(), mul)]); b.add_buff(h, bs);
            }
        }
    }
    vec![Ability { iv: 0.0,
        blocked: ab_fn(move |_c, bt, e, a| { sync(bt, e, a, mul); false }),
        // a push / pull / hiding / block count drop ends the block before the blocker's attack this tick (DESIGN §37.514)
        unblocked: ab_fn(|_c, bt, e, a| { release(bt, e, a); false }),
        tick: tick_fn(move |bt, e, a, _dt| sync(bt, e, a, mul)),
        death: ab_fn(|_c, bt, e, a| { release(bt, e, a); false }),
        ..Default::default() }]
}
/// (12-20 dev) regulation.js kitLtnhor 残党乐团圆号手 / 巫王乐团圆号手: every 3rd attack (nthOf, silenceable) takes two
/// targets in its range (profile maxTargets 2); a silenced one keeps one target and does not charge on the third.
fn ltnhor_dev(ab: &EnemyAb) -> Vec<Ability> {
    let n = nth_of(ab.sk.get("attackTwoTarget"));
    fn sync(bt: &mut Battle, e: UId, a: &Ability, n: f64) {
        let want = if !bt.units[e].s().flags.has("silence") && a.getn("n") >= n - 1.0 { 2.0 } else { 1.0 };
        bt.units[e].eprofile.max_targets = want;
    }
    vec![Ability { iv: 0.0,
        spawn: spawn_fn(|bt, e, a| { a.set("n", 0.0.into()); bt.units[e].eprofile.max_targets = 1.0; }),
        tick: tick_fn(move |bt, e, a, _dt| sync(bt, e, a, n)),
        status: ab_fn(move |_c, bt, e, a| { sync(bt, e, a, n); false }),
        before: ab_fn(|c, bt, e, _a| {
            if bt.units[e].s().flags.has("silence") { c.targets.truncate(1); bt.units[e].eprofile.max_targets = 1.0; }
            false
        }),
        attack: ab_fn(move |_c, bt, e, a| {
            let cnt = a.getn("n");
            if cnt < n - 1.0 { a.set("n", (cnt + 1.0).into()); } else if !bt.units[e].s().flags.has("silence") { a.set("n", 0.0.into()); }
            sync(bt, e, a, n);
            false
        }),
        ..Default::default() }]
}
/// (12-20 dev) regulation.js kitLtndru 残党乐团鼓手 / 巫王乐团鼓手: ranged arts (range 1.5 when the data has none); every 3rd
/// attack (silenceable) also deals ATK arts (RANGED, an attack) to every other selectable ally within 2.0 of itself.
fn ltndru_dev(ab: &EnemyAb) -> Vec<Ability> {
    let n = nth_of(ab.sk.get("aoeAttack"));
    vec![Ability {
        spawn: spawn_fn(|bt, e, a| { a.set("n", 0.0.into()); if !(bt.units[e].base.range_radius > 0.0) { bt.units[e].base.range_radius = 1.5; bt.units[e].mark_dirty(); } }),
        attack: ab_fn(move |c, bt, e, a| {
            let cnt = a.getn("n");
            if cnt < n - 1.0 { a.set("n", (cnt + 1.0).into()); return false; }
            if bt.units[e].s().flags.has("silence") { return false; }
            a.set("n", 0.0.into());
            let primary = c.targets.clone();
            let atk = bt.units[e].s().atk;
            let (x, y) = (bt.units[e].x, bt.units[e].y);
            for u in area_allies(bt, e, x, y, 2.0) {
                if primary.contains(&u) { continue; }
                bt.deal_damage(Some(e), u, crate::sim::attack::DmgOpts { amount: atk, typ: "arts".into(), apply_way: Some("RANGED".into()), is_attack: true, tags: vec!["enemyAbility".into(), "splash".into()], ..Default::default() });
            }
            false
        }),
        ..Default::default() }]
}
/// (12-20 dev) regulation.js kitNsbomb 遮天面包机: every `Passive.interval` s while it can act (the clock runs blocked too, a
/// blocked interval skips its drop), a bomb at its spot 0.5 s later: `atk_scale` × ATK physical skill damage to every ground
/// ally within range_radius + the ally collider.
fn nsbomb(ab: &EnemyAb) -> Vec<Ability> {
    let (iv, r, scale) = (rtv(ab, "Passive.interval", 2.5), rtv(ab, "Passive.range_radius", 1.0), rtv(ab, "Passive.atk_scale", 2.0));
    if !(iv > 0.0) || !(r > 0.0) || !(scale > 0.0) { return vec![]; }
    let reach = r + crate::sim::ALLY_COLLIDER_RADIUS;
    vec![Ability { iv: 0.0,
        tick: tick_fn(move |bt, e, a, dt| {
            if !can_cast(bt, e, false) { return; }
            let acc = a.getn("acc") + dt;
            if acc + 1e-9 < iv { a.set("acc", acc.into()); return; }
            a.set("acc", (acc - iv).into());
            if bt.units[e].blocked_by.is_some() { return; }
            let (dx, dy) = (bt.units[e].x, bt.units[e].y);
            let dmg = bt.units[e].s().atk * scale;
            bt.after(0.5, Rc::new(move |b2: &mut Battle, _h: &crate::sim::hooks::SchedRef| {
                for u in area_allies(b2, e, dx, dy, reach) {
                    if b2.units[u].is_flying() { continue; }
                    if !b2.units[u].alive || !(dmg > 0.0) { continue; }
                    b2.deal_damage(Some(e), u, crate::sim::attack::DmgOpts { amount: dmg, typ: "phys".into(), can_dodge: Some(false), is_skill: true, tags: vec!["enemyAbility".into(), "splash".into()], ..Default::default() });
                }
            }), crate::sim::hooks::Owner::None, false);
        }),
        ..Default::default() }]
}
/// (12-20 dev) regulation.js kitUbba 搏命养家者: phys / arts damage on any enemy within 1.7 of it (itself included) ×(1 − dr),
/// at damage time, while it is on the field and not hidden or carried.
fn ubba(ab: &EnemyAb) -> Vec<Ability> {
    let factor = 1.0 - rtv(ab, "Talent1.damage_resistance", 0.25);
    vec![Ability {
        spawn: spawn_fn(move |bt, e, _a| {
            bt.on("damageApplying", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                { let u = &b2.units[e]; if !u.alive || !u.deployed || u.hidden || u.removed || crate::jsv::truthy(u.mem.get("carrier")) { return; } }
                let t = match c.target { Some(t) => t, None => return };
                if b2.units[t].side != Side::Enemy { return; }
                let typ = match &c.info { Some(d) => d.borrow().typ.clone(), None => return };
                if typ != "phys" && typ != "arts" { return; }
                if crate::detmath::hypot(b2.units[t].x - b2.units[e].x, b2.units[t].y - b2.units[e].y) <= 1.7 + 1e-9 { c.amount *= factor; }
            }), 0.0, crate::sim::hooks::Owner::Unit(e), false);
        }),
        ..Default::default() }]
}
/// (12-20 dev) regulation.js kitMmstck 赏金猎人“骑士”: while not stunned / bound it rushes once unblocked (a rush already under
/// way keeps stacking when blocked): +move_speed ×layers every `interval` s up to trig_cnt; its first normal hit on its
/// blocker during a rush deals moveSpeed × atk_scale arts (precomputed, no dodge, noSp) and ends the rush.
fn mmstck(ab: &EnemyAb) -> Vec<Ability> {
    let interval = rtv(ab, "Rush.enemy_mmstck_t[trigger].interval", 0.5);
    let gain = rtv(ab, "Rush.enemy_mmstck_t[trigger].move_speed", 0.5);
    let cap = rtv(ab, "Rush.enemy_mmstck_t[trigger].trig_cnt", 25.0);
    let scale = rtv(ab, "FirstAttack.atk_scale", 550.0);
    fn held(bt: &Battle, e: UId) -> bool { bt.units[e].buffs.iter().any(|x| { let s = x.borrow(); s.status.as_deref() == Some("stun") || s.status.as_deref() == Some("bind") }) }
    fn reset(bt: &mut Battle, e: UId, a: &Ability) { a.set("rushing", false.into()); a.set("layers", 0.0.into()); a.set("elapsed", 0.0.into()); bt.remove_buff_key(e, "reg:mmstckRush"); }
    vec![Ability { iv: 0.0,
        spawn: spawn_fn(|bt, e, a| { a.set("layers", 0.0.into()); a.set("elapsed", 0.0.into()); let r = bt.units[e].blocked_by.is_none() && !held(bt, e); a.set("rushing", r.into()); }),
        unblocked: ab_fn(|_c, bt, e, a| { if !a.getb("rushing") && !held(bt, e) && !bt.units[e].hidden { a.set("rushing", true.into()); } false }),
        status: ab_fn(|_c, bt, e, a| { if held(bt, e) { reset(bt, e, a); } false }),
        tick: tick_fn(move |bt, e, a, dt| {
            if held(bt, e) { if a.getb("rushing") { reset(bt, e, a); } return; }
            if bt.units[e].hidden { return; }
            if !a.getb("rushing") { if bt.units[e].blocked_by.is_some() { return; } a.set("rushing", true.into()); }
            let layers = a.getn("layers");
            if layers >= cap || !(interval > 0.0) { return; }
            let el = a.getn("elapsed") + dt;
            if el + 1e-9 < interval { a.set("elapsed", el.into()); return; }
            a.set("elapsed", (el - interval).into());
            let l = layers + 1.0; a.set("layers", l.into());
            let mut bs = BuffSpec::new("reg:mmstckRush"); bs.persist = true; bs.mods = Some(vec![("moveMul".into(), 1.0 + l * gain)]); bt.add_buff(e, bs);
        }),
        dealt: ab_fn(move |c, bt, e, a| {
            let bl = bt.units[e].blocked_by;
            let is_skill = c.info.as_ref().map(|d| d.borrow().is_skill).unwrap_or(false);
            if !a.getb("rushing") || bl.is_none() || c.target != bl || is_skill { return false; }
            let t = bl.unwrap();
            let amount = bt.units[e].s().move_speed * scale;
            reset(bt, e, a);
            if bt.units[t].alive && bt.units[t].hp > 0.0 && amount > 0.0 {
                bt.deal_damage(Some(e), t, crate::sim::attack::DmgOpts { amount, typ: "arts".into(), calculation: Some("precomputed".into()), apply_way: Some("MELEE".into()), attack_type: Some("NORMAL".into()), no_sp: true, can_dodge: Some(false), tags: vec!["enemyAbility".into(), "mmstckRush".into()], ..Default::default() });
            }
            false
        }),
        ..Default::default() }]
}
pub fn kit_for(_b: &mut Battle, _e: UId, key: &str, ab: &Rc<RefCell<EnemyAb>>) -> Vec<Ability> {
    let ab = ab.borrow();
    if let Some(build) = super::encounters::builder(key) { return build(&ab); }
    let ts = |k: &str| ab.t_s.get(k).and_then(|x| x.as_str()).map(|s| s.to_string());
    match key {
        "enemy_1116_liprr" | "enemy_1116_liprr_2" | "enemy_1118_lidbox_2" | "enemy_1119_vofsd" => vec![prisoner(&ab, false)],
        "enemy_1121_lifbos" | "enemy_1121_lifbos_2" => vec![prisoner(&ab, true)],
        "enemy_1009_lurker" | "enemy_1019_jshoot" | "enemy_1019_jshoot_2" | "enemy_1023_jmage" | "enemy_1389_winbab_2" | "enemy_10042_prtrop" | "enemy_10042_prtrop_2" | "enemy_1283_sgkill" | "enemy_1283_sgkill_2" => vec![stealth()],
        "enemy_1299_ymkilr" | "enemy_1299_ymkilr_2" => vec![stealth(), shadow_killer(&ab)],
        "enemy_10027_vtsk" => vtsk(&ab),
        "enemy_1222_dpvt" | "enemy_1222_dpvt_2" | "enemy_1223_dmech" | "enemy_1223_dmech_2" => vec![death_rattle(&ab)],
        "enemy_1021_bslime" => vec![death_boom(ab.t(&["boom.atk_scale"]).unwrap_or(0.0), "phys", 1.25)],
        "enemy_1017_defdrn" => vec![enemy_aura(ab.t(&["defup.range_radius"]).unwrap_or(2.5), "ab:defdrn", vec![("defFlat".into(), ab.t(&["defup.def"]).unwrap_or(0.0))])],
        "enemy_1169_duphlx" | "enemy_1169_duphlx_2" => phalanx(_b, _e, &ab),
        "enemy_10083_hlbird" => vec![self_fear(&ab)],
        "enemy_10085_hllevi_2" => { // fly.js kitRoar: selfFear + 祈祷邀约 (every non-flying ally: ASPD for `duration` s)
            let s = ab.sk.get("Roar").cloned();
            let mut v = vec![self_fear(&ab)];
            let s2 = s.clone();
            if let Some(a) = cd_skill(s.as_ref(), Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| {
                let (dur, aspd) = (skb(s2.as_ref(), "duration", 0.0), skb(s2.as_ref(), "attack_speed", 0.0));
                for u in field_allies(bt, e) { if !bt.units[u].is_flying() { let mut bs = BuffSpec::new("ab:roar"); bs.duration = Some(dur); bs.refresh = Some(Refresh::Extend); bs.mods = Some(vec![("aspd".into(), aspd)]); bs.visible = true; bt.add_buff(u, bs); } }
            }), true, None) { v.push(a); }
            v
        }
        "enemy_1067_snslime" => { let r = _b.units[_e].def.enemy().raw.get("stats").and_then(|x| x.get("rawRangeRadius")).and_then(|x| x.as_f64()).filter(|v| *v != 0.0 && !v.is_nan()).unwrap_or(1.25);
            vec![death_boom_st(ab.t(&["boom.atk_scale"]).unwrap_or(0.0), "phys", r, Some(("cold", ab.t(&["boom.freeze"]).unwrap_or(0.0))))] }
        "enemy_2021_syfish" => vec![ep("erosion", ab.t(&["EpDamage.attack@ep_damage_ratio"]).unwrap_or(0.0))],
        "enemy_1081_sotisd" => { let n = ab.t(&["taunt.taunt_level"]).unwrap_or(0.0); vec![Ability { spawn: spawn_fn(move |bt, e, _a| { if n != 0.0 && !n.is_nan() { let mut bs = BuffSpec::new("ab:taunt"); bs.mods = Some(vec![("taunt".into(), n)]); bs.persist = true; bt.add_buff(e, bs); } }), ..Default::default() }] }
        "enemy_1288_duskls" | "enemy_1288_duskls_2" | "enemy_1292_duskld" => vec![husk(ab.t(&["Revive[Trigger].prop_max_hp"]).unwrap_or(f64::NAN), ab.t(&["Revive[Trigger].interval"]).unwrap_or(f64::NAN), true, false, "ab:ember")],
        "enemy_1191_krgrg" | "enemy_1191_krgrg_2" => krgrg(&ab),
        "enemy_10094_crstf" => vec![ep("neural", ab.t(&["ep.ep_damage_ratio"]).unwrap_or(0.0))],
        "enemy_1328_cbjedi" => vec![unbalanced_bleed(&ab)],
        "enemy_10112_ymgds" => { let st = ab.t(&["StunAfterUnbalance.stun"]).unwrap_or(0.0); vec![unbalanced(Rc::new(move |bt, e, _a, _x| { if st > 0.0 { bt.apply_status(e, "stun", crate::sim::status::StatusOpts { duration: Some(st), ..Default::default() }); } }))] }
        // TIMES 频次
        "enemy_1196_msfyin" | "enemy_1196_msfyin_2" | "enemy_1198_msfshu" | "enemy_1198_msfshu_2" | "enemy_1200_msfjin" | "enemy_1200_msfjin_2"
        | "enemy_1202_msfzhi" | "enemy_1202_msfzhi_2" | "enemy_1208_msfji" | "enemy_1208_msfji_2" | "enemy_1210_msfden" | "enemy_1210_msfden_2" => vec![times(false), unblockable()],
        "enemy_1204_msfhu" | "enemy_1204_msfhu_2" => vec![times(true), unblockable()],
        "enemy_1195_sfyin" | "enemy_1195_sfyin_2" | "enemy_1197_sfshu" | "enemy_1197_sfshu_2" | "enemy_1199_sfjin" => vec![death_spawn(ts("DeadSpawn.enemy_key"), ab.t(&["DeadSpawn.cnt"]).unwrap_or(0.0))],
        // 清明 / 堂皇: death spawn + 辉光照耀 (范围隐匿 for the talent's duration on the enemies around)
        "enemy_1209_sfden" | "enemy_1209_sfden_2" => {
            let mut v = vec![death_spawn(ts("DeadSpawn.enemy_key"), ab.t(&["DeadSpawn.cnt"]).unwrap_or(0.0))];
            let s = ab.sk.get("InvisibleShield").cloned();
            let dur = ab.t(&["InvisibleShield.duration"]).unwrap_or_else(|| skb(s.as_ref(), "duration", 0.0));
            let r = _b.units[_e].def.enemy().raw.get("stats").and_then(|x| x.get("rawRangeRadius")).and_then(|x| x.as_f64()).filter(|x| *x != 0.0).unwrap_or(2.0);
            if let Some(a) = cd_skill(s.as_ref(), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| {
                let (x, y) = (bt.units[e2].x, bt.units[e2].y);
                for o in bt.enemies_in_radius(x, y, r, false) {
                    if o == e2 || !(dur > 0.0) { continue; }
                    let mut bs = BuffSpec::new("ab:veiled"); bs.duration = Some(dur); bs.flags = Some(Flags::of(&["stealth"])); bs.visible = true; bs.data.insert("stealthRestore".into(), json!(0));
                    bt.add_buff(o, bs);
                }
            }), false, None) { v.push(a); }
            v
        }
        // 愧悔魂灵圣杯: shares the damage of the ground enemies around (enemies.rs chalice_share)
        "enemy_1430_lrrook" => {
            let (r, share) = (ab.t(&["takeDmg.range_radius"]).unwrap_or(1.7), ab.t(&["takeDmg.damage_scale"]).unwrap_or(0.0));
            vec![Ability {
                spawn: spawn_fn(move |bt, _e, a| { a.set("r", json!(r)); a.set("share", json!(share)); let n = bt.mem.get("enemies:chalices").and_then(|x| x.as_f64()).unwrap_or(0.0) + 1.0; bt.mem.insert("enemies:chalices".into(), json!(n)); }),
                death: ab_fn(|_c, bt, _e, _a| { let n = crate::jsmath::max(0.0, bt.mem.get("enemies:chalices").and_then(|x| x.as_f64()).unwrap_or(1.0) - 1.0); bt.mem.insert("enemies:chalices".into(), json!(n)); false }),
                ..Default::default()
            }]
        }
        // REFLECTION 折射
        "enemy_1165_duhond" | "enemy_1165_duhond_2" | "enemy_1166_dusbr" | "enemy_1166_dusbr_2" | "enemy_1168_dumage" | "enemy_1168_dumage_2"
        | "enemy_1170_dushld" | "enemy_1170_dushld_2" => vec![refraction(ab.t(&["refracting.magic_resistance", "Refracting.magic_resistance"]).unwrap_or(0.0), 0.0)],
        // special
        "enemy_1329_cbshld" | "enemy_1329_cbshld_2" => vec![def_decay(&ab)],
        "enemy_1249_lysdb_2" => { let n = ab.t(&["Shield.max_block_damage_cnt"]).unwrap_or(0.0); vec![Ability { spawn: spawn_fn(move |bt, e, _a| grant_hit_shield(bt, e, n)), ..Default::default() }] }
        "enemy_1422_lrsldr" | "enemy_1422_lrsldr_2" => vec![infection_arts()],
        "enemy_1320_wdrrl_2" => first_aoe(&ab),
        // regulation.js REGULATION_KITS
        // 乌萨斯突击者队长 (V3_1_1, kitUcommd): 「只能被阻挡数大于等于2的单位阻挡」 — block weight 2
        "enemy_1111_ucommd_2" => vec![block_weight(2.0)],
        "enemy_1406_chghmr" => vec![chghmr(&ab)],
        "enemy_1375_ltnclr" | "enemy_1375_ltnclr_2" => vec![ltnclr(&ab)],
        "enemy_1388_wingnt" | "enemy_1388_wingnt_2" => vec![wingnt(&ab)],
        "enemy_1409_bdguad_2" => bdguad(&ab),
        "enemy_1431_lrmzrd" | "enemy_1431_lrmzrd_2" => lrmzrd(&ab),
        "enemy_9040_accrit" => vec![accrit(&ab)],
        "enemy_1361_dthrow" | "enemy_1361_dthrow_2" => dthrow(&ab),
        "enemy_1363_spnshd_2" => spnshd(&ab),
        "enemy_1360_dfello" => dfello(&ab),
        "enemy_1064_snsbr" => vec![snsbr(&ab)],
        "enemy_1067_snslime_2" => { // regulation.js kitSnslime(ab, e): the 冰爆源石虫 death blast, its radius the rawRangeRadius
            let (scale, cold) = (rtv(&ab, "boom.atk_scale", 0.0), rtv(&ab, "boom.freeze", 0.0));
            let r = _b.units[_e].def.enemy().raw.get("stats").and_then(|x| x.get("rawRangeRadius")).and_then(|x| x.as_f64()).filter(|v| *v > 0.0).unwrap_or(BOOM_RADIUS);
            vec![death_boom_st(scale, "phys", r, if cold > 0.0 { Some(("cold", cold)) } else { None })]
        }
        "enemy_1385_winbom" | "enemy_1385_winbom_2" => winbom(&ab),
        "enemy_1429_lrwzrd" | "enemy_1429_lrwzrd_2" => lrwzrd(&ab),
        "enemy_1220_dzoms" | "enemy_1220_dzoms_2" | "enemy_1221_dzomg" | "enemy_1221_dzomg_2" => vec![reborn_creation(&ab)],
        "enemy_1224_dsuply" | "enemy_1224_dsuply_2" => dsuply(&ab),
        "enemy_1403_gunsho" | "enemy_1403_gunsho_2" => gunsho(&ab),
        "enemy_1405_boomer_2" => vec![boomer(&ab)],
        "enemy_1309_mhboar_2" => mhboar(&ab),
        "enemy_10163_mnctur_2" => mnctur(&ab),
        "enemy_1436_dsdivi" | "enemy_1436_dsdivi_2" => vec![dsdivi(&ab)],
        "enemy_1103_wdkght_2" => vec![wdkght(&ab)],
        "enemy_1226_dklord" | "enemy_1226_dklord_2" => vec![dklord(&ab)],
        "enemy_1225_dkmage" | "enemy_1225_dkmage_2" => dkmage(&ab),
        "enemy_1437_dsfull" | "enemy_1437_dsfull_2" => vec![dsfull(&ab)],
        "enemy_1133_harchn" | "enemy_1133_harchn_2" | "enemy_1131_sbeast" | "enemy_1131_sbeast_2" | "enemy_1132_sarchn" | "enemy_1132_sarchn_2" => harchn(&ab),
        "enemy_9031_acrefd" => acrefd(&ab),
        "enemy_1104_lfkght_3" | "enemy_1104_lfkght" => lfkght3(&ab),
        "enemy_9039_acrefm" => acrefm(&ab),
        "enemy_1362_dfat" | "enemy_1362_dfat_2" => dfat(&ab),
        "enemy_9030_acpara" => vec![acpara(&ab)],
        "enemy_9009_acfort" => black_cloud(_b, _e, &ab),
        "enemy_1404_msnip" => crossbow(_b, &ab),
        "enemy_1272_nhtank" | "enemy_1272_nhtank_2" => vec![tank(_b, _e, &ab)],
        "enemy_10156_mncrer" => { let (r, hs) = (ab.t(&["Boom.projectile_range"]).unwrap_or(1.0), ab.t(&["Boom.heal_scale"]).unwrap_or(0.0)); vec![Ability { sil: true, death: ab_fn(move |c, bt, e, _a| {
            if c.reason.as_deref() != Some("killed") { return false; }
            let amt = bt.units[e].s().atk * hs; let (x, y) = (bt.units[e].x, bt.units[e].y);
            for o in bt.enemies_in_radius(x, y, r, false) { if o != e { bt.heal(e, o, amt, crate::sim::attack::HealOpts::default()); } }
            false }), ..Default::default() }] }
        "enemy_1172_dugago" | "enemy_1172_dugago_2" => vec![refraction(ab.t(&["refracting.magic_resistance", "Refracting.magic_resistance"]).unwrap_or(0.0), 0.0), statue(&ab)],
        "enemy_9007_acelem" => parasite(&ab),
        "enemy_1234_dsubrl" | "enemy_1234_dsubrl_2" => dsubrl(&ab),
        "enemy_9010_acpupp" => { let block = ab.t(&["Aura.max_damage_block_cnt"]).unwrap_or(0.0);
            vec![husk_with(ab.t(&["Revive[Trigger].prop_max_hp"]).unwrap_or(f64::NAN), ab.t(&["Revive[Trigger].interval"]).unwrap_or(f64::NAN), false, true, "ab:regen", Some(Rc::new(move |bt: &mut Battle, e: UId| {
                let (x, y) = (bt.units[e].x, bt.units[e].y);
                for o in bt.enemies_in_radius(x, y, 1.8, false) { if o != e && block > 0.0 { grant_hit_shield(bt, o, block); } }
            })))] }
        "enemy_1504_cqbw" => cqbw(_b, _e, &ab),
        "enemy_1275_dwlock_2" => death_eye(_b, _e, &ab),
        "enemy_10084_hlegle" => steal(&ab),
        "enemy_10067_ftsjc" => vec![flame_vine(&ab)],
        "enemy_1203_sfhu" | "enemy_1203_sfhu_2" => teapot(&ab),
        "enemy_1367_dseed" => { let r = ab.t(&["Passive.hp_ratio"]).unwrap_or(0.0); vec![Ability {
            spawn: spawn_fn(|bt, e, _a| { bt.units[e].eprofile.no_attack = true; let mut bs = BuffSpec::new("ab:dseed"); bs.persist = true; bs.flags = Some(Flags::of(&["selfBound", "noMove", "unblockable", "noDisplace"])); bt.add_buff(e, bs); }),
            iv: 1.0,
            tick: tick_fn(move |bt, e, _a, _dt| { if r > 0.0 { let mh = bt.units[e].s().max_hp; bt.deal_hp_lose(e, mh * r, None, vec![], false); } }),
            ..Default::default() }] }
        "enemy_1513_dekght_2" => dekght2(_b, _e, &ab),
        "enemy_1175_dushdo_2" => shadow_blade(&ab),
        "enemy_1502_crowns" => { let s = ab.sk.get("blink").cloned(); let dist = skb(s.as_ref(), "dist", 1.5);
            cd_skill(s.as_ref(), Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| { blink_forward(bt, e, dist); }), true, Some(Rc::new(|bt: &mut Battle, e: UId, _a: &Rc<Ability>| bt.units[e].blocked_by.is_some()))).into_iter().collect() }
        "enemy_1158_divman" => vec![deepsea_swim(&ab)],
        "enemy_1160_hvyslr" | "enemy_1160_hvyslr_2" => { let s = ab.sk.get("stuncombat"); vec![nth_attack_status(nth_of(s), "stun", s.map(|x| super::kits::num(x["bb"].get("stun"), 0.0)).unwrap_or(0.0), true), deepsea_drown(&ab)] }
        "enemy_1270_nhstlk" | "enemy_1270_nhstlk_2" => vec![bleed(&ab)],
        "enemy_1174_duholy" | "enemy_1174_duholy_2" => holy_guard(&ab),
        "enemy_1161_tidmag" | "enemy_1161_tidmag_2" => tidmag(&ab),
        "enemy_1207_sfji" | "enemy_1207_sfji_2" => vec![blades(&ab)],
        "enemy_1267_nhpbr" | "enemy_1267_nhpbr_2" => vec![polluted(&ab)],
        "enemy_1425_lrcmra" | "enemy_1425_lrcmra_2" => vec![chimera(&ab)],
        "enemy_1439_dslntf" | "enemy_1439_dslntf_2" => vec![nucleus(&ab)],
        "enemy_1229_darmy" | "enemy_1229_darmy_2" => vec![ep("apoptosis", ab.t(&["epdamage.attack@ep_damage_ratio"]).unwrap_or(0.0))],
        "enemy_1501_demonk" | "enemy_10018_sgrobh" => vec![max_targets(2.0)],
        // SH_REAL_FIXES=orchestra (real_has_kit gates the call: off, these arms are never reached)
        "enemy_1373_ltnhor" | "enemy_1373_ltnhor_2" => if crate::realfix::on(crate::realfix::ORCHESTRA) { vec![horn(&ab)] } else { ltnhor_dev(&ab) },
        "enemy_1376_ltndru" | "enemy_1376_ltndru_2" => if crate::realfix::on(crate::realfix::ORCHESTRA) { vec![drummer(&ab)] } else { ltndru_dev(&ab) },
        "enemy_10147_nsbomb" => nsbomb(&ab),
        "enemy_10196_ubba" => ubba(&ab),
        "enemy_1413_mmstck" => mmstck(&ab),
        "enemy_1112_emppnt" | "enemy_1112_emppnt_2" => { // fly.js kitShell: each attack's shell lands SHELL_FLIGHT s later on the target's spot
            const SHELL_FLIGHT: f64 = 3.0; const SHELL_REACH: f64 = 1.2 + crate::sim::ALLY_COLLIDER_RADIUS;
            vec![Ability {
                spawn: spawn_fn(|bt, e, _a| { bt.units[e].mem.insert("_deferHit".into(), true.into()); }),
                attack: ab_fn(move |c, bt, e, _a| {
                    let atk = bt.units[e].s().atk * bt.units[e].eprofile.atk_scale;
                    for t in c.targets.clone() {
                        let (x, y) = (bt.units[t].x, bt.units[t].y);
                        bt.after(SHELL_FLIGHT, Rc::new(move |b2: &mut Battle, _s: &crate::sim::hooks::SchedRef| {
                            for u in area_allies(b2, e, x, y, SHELL_REACH) {
                                if !b2.units[u].alive || !(atk > 0.0) { continue; }
                                b2.deal_damage(None, u, crate::sim::attack::DmgOpts { amount: atk, typ: "phys".into(), can_dodge: Some(false), is_skill: false, tags: vec!["enemyAbility".into(), "shell".into()], ..Default::default() });
                            }
                        }), crate::sim::hooks::Owner::None, false);
                    }
                    false
                }), ..Default::default() }]
        }
        "enemy_2025_syufo" => { // element.js kitSyufo: 近地悬浮 (float), erosion on hit, no air targets; stun/freeze/sleep/缚地 → 爬行模式 for good
            let er = ab.t(&["EpDamage.attack@ep_damage_ratio"]).unwrap_or(0.0);
            vec![
                Ability { spawn: spawn_fn(|bt, e, _a| {
                    let mut bs = BuffSpec::new("ab:float"); bs.flags = Some(Flags::of(&["unblockable", "float", "noDisplace"])); bs.persist = true; bt.add_buff(e, bs);
                }), ..Default::default() },
                ep("erosion", er),
                Ability {
                    spawn: spawn_fn(|bt, e, _a| { bt.units[e].mem.insert("_canTarget".into(), "noFly".into()); }),
                    status: ab_fn(|c, bt, e, a| {
                        let st = c.status.clone().unwrap_or_default();
                        if a.getb("crawl") || !(st == "stun" || st == "freeze" || st == "sleep" || st == "groundbind") { return false; }
                        a.set("crawl", true.into());
                        bt.remove_buff_key(e, "ab:float");
                        bt.units[e].mem.insert("_profileMelee".into(), true.into());
                        bt.apply_status(e, "stun", crate::sim::status::StatusOpts { duration: Some(0.5), ..Default::default() });
                        false
                    }), ..Default::default() },
            ]
        }
        "enemy_1273_stmgun_2" => { // special.js: locks the highest max-HP ally in range, then 10 shots (0.5 s) at the highest HP% one on its 9 tiles
            const CANNON_EVERY: f64 = 0.5; const CANNON_SHOTS: i32 = 10;
            const CANNON_IMMUNE: [&str; 5] = ["stun", "freeze", "cold", "levitate", "sleep"];
            fn in_range(bt: &mut Battle, e: UId) -> Vec<UId> {
                let reach = { let r = bt.units[e].base.range_radius; (if r != 0.0 && !r.is_nan() { r } else { 0.0 }) + crate::sim::ALLY_COLLIDER_RADIUS + 1e-9 };
                all_targets(bt, e).into_iter().filter(|&a| crate::detmath::hypot(bt.units[a].x - bt.units[e].x, bt.units[a].y - bt.units[e].y) <= reach).collect()
            }
            let s = ab.sk.get("Cannon").cloned();
            let scale = s.as_ref().and_then(|x| x.get("bb")).and_then(|bb| bb.get("atk_scale")).and_then(|x| x.as_f64()).unwrap_or(0.0);
            let a = cd_skill(s.as_ref(), Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| {
                let mut list = in_range(bt, e);
                list.sort_by(|&p, &q| { let (mp, mq) = (bt.units[p].s().max_hp, bt.units[q].s().max_hp); crate::sim::queries::js_chain(&[mq - mp]) });
                let lock = match list.first() { Some(&l) => l, None => return };
                let (r0, c0) = (crate::jsmath::round(bt.units[lock].y) as i32, crate::jsmath::round(bt.units[lock].x) as i32);
                let mut bs = BuffSpec::new("ab:cannon"); bs.duration = Some(CANNON_SHOTS as f64 * CANNON_EVERY); bs.flags = Some(Flags::of(&["noDisplace"])); bt.add_buff(e, bs);
                let abr = super::enemies::ab_of(bt, e);
                let had: Vec<String> = abr.borrow().immune.clone().unwrap_or_default();
                { let mut im = had.clone(); for k in CANNON_IMMUNE { if !im.iter().any(|x| x == k) { im.push(k.into()); } } abr.borrow_mut().immune = Some(im); }
                for i in 1..=CANNON_SHOTS {
                    let (abr, had) = (abr.clone(), had.clone());
                    bt.after(i as f64 * CANNON_EVERY, Rc::new(move |b2: &mut Battle, _h: &crate::sim::hooks::SchedRef| {
                        if !b2.units[e].alive { return; }
                        if i == CANNON_SHOTS { abr.borrow_mut().immune = Some(had.clone()); }
                        let mut cands: Vec<UId> = allies_all(b2).into_iter().filter(|&a| {
                            let (ar, ac) = (crate::jsmath::round(b2.units[a].y) as i32, crate::jsmath::round(b2.units[a].x) as i32);
                            (ar - r0).abs() <= 1 && (ac - c0).abs() <= 1 }).collect();
                        cands.retain(|&a| aura_selectable(b2, a) && !(b2.units[a].s().flags.has("liftoff") && b2.evades_ground(Some(e), a)));
                        cands.sort_by(|&p, &q| crate::sim::queries::js_chain(&[b2.units[q].hp_ratio() - b2.units[p].hp_ratio()]));
                        if let Some(&t) = cands.first() { let atk = b2.units[e].s().atk; hurt(b2, e, t, atk * scale, "arts"); }
                    }), crate::sim::hooks::Owner::Unit(e), false);
                }
            }), false, Some(Rc::new(|bt: &mut Battle, e: UId, _a: &Rc<Ability>| !in_range(bt, e).is_empty())));
            a.map(|a| with_turn(_b, a, "enemy_1273_stmgun_2", "Cannon", true)).into_iter().collect()
        }
        "enemy_10034_cnvsax" => { // invisible.js kitJazz: stealth; revealed → attacks its blocker only + 狂欢式演奏 channel on one target
            let s = ab.sk.get("fire").cloned();
            let rr = _b.units[_e].def.enemy().raw.get("stats").and_then(|x| x.get("rawRangeRadius")).and_then(|x| x.as_f64()).filter(|v| *v != 0.0 && !v.is_nan()).unwrap_or(2.5);
            let mut out = vec![stealth(), Ability {
                spawn: spawn_fn(|bt, e, _a| { bt.units[e].eprofile.no_attack = true; bt.units[e].mem.insert("_profileMelee".into(), true.into()); }),
                tick: tick_fn(|bt, e, _a, _dt| { let st = bt.enemy_stealthed(e); bt.units[e].eprofile.no_attack = st; }),
                ..Default::default() }];
            if s.is_some() {
                let (dur, iv, scale, ratio) = (skb(s.as_ref(), "enemy_cnvsax[cd].duration", 0.0), skb(s.as_ref(), "hit_interval", 0.5), skb(s.as_ref(), "atk_scale", 0.0), skb(s.as_ref(), "ep_damage_ratio", 0.0));
                let chan: Rc<RefCell<Option<crate::sim::hooks::SchedRef>>> = Default::default();
                let c2 = chan.clone();
                let a = cd_skill(s.as_ref(), Rc::new(move |bt: &mut Battle, e2: UId, a: &Rc<Ability>| {
                    let l = targets_near(bt, e2, rr); let l = by_priority(bt, e2, l);
                    let t = match l.first() { Some(&t) => t, None => return };
                    if !(dur > 0.0) || !(iv > 0.0) { return; }
                    let n = crate::jsmath::max(1.0, (dur / iv + 1e-9).floor());
                    let mut bs = BuffSpec::new("ab:channel"); bs.duration = Some(dur); bs.flags = Some(Flags::of(&["disarm"]));
                    let buff = bt.add_buff(e2, bs);
                    let k = Rc::new(std::cell::Cell::new(0.0));
                    let (a2, c3) = (a.clone(), chan.clone());
                    let h = bt.every(iv, Rc::new(move |b2: &mut Battle, h: &crate::sim::hooks::SchedRef| {
                        let end = |b3: &mut Battle| {
                            h.borrow_mut().cancelled = true; *c3.borrow_mut() = None;
                            if let Some(bf) = &buff { b3.remove_buff(e2, bf); }
                            if let Some(cd) = a2.cd { let l = crate::jsmath::max(a2.getn("left"), cd); a2.set("left", l.into()); }
                        };
                        let f = b2.units[e2].s().flags;
                        if !b2.units[e2].alive || f.has("silence") || f.has("stun") || !b2.units[t].alive || !b2.units[t].deployed { end(b2); return; }
                        let atk = b2.units[e2].s().atk;
                        hurt(b2, e2, t, atk * scale, "arts");
                        let atk = b2.units[e2].s().atk;
                        elem(b2, e2, t, "burn", atk * ratio);
                        k.set(k.get() + 1.0);
                        if k.get() >= n { end(b2); }
                    }), crate::sim::hooks::Owner::Unit(e2), false);
                    *chan.borrow_mut() = Some(h);
                }), true, Some(Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| {
                    !bt.enemy_stealthed(e2) && !c2.borrow().as_ref().map(|h| !h.borrow().cancelled).unwrap_or(false) && !targets_near(bt, e2, rr).is_empty()
                })));
                if let Some(a) = a { out.push(with_turn(_b, a, "enemy_10034_cnvsax", "fire", true)); }
            }
            out
        }
        "enemy_10141_xdpeng_2" => { // 拥霜羽兽: no air targets; unbalanced once ⇒ no attack, unblockable, faster (castSlot: display only)
            let ms = ab.t(&["speed.move_speed"]).unwrap_or(0.0);
            vec![
                Ability { spawn: spawn_fn(|bt, e, _a| { bt.units[e].mem.insert("_canTarget".into(), "noFly".into()); }), ..Default::default() },
                unbalanced(Rc::new(move |bt: &mut Battle, e: UId, a: &Rc<Ability>, _x: f64| {
                    if a.getb("done") { return; }
                    a.set("done", true.into());
                    bt.units[e].eprofile.no_attack = true;
                    let mut bs = BuffSpec::new("ab:noEgg"); bs.persist = true; bs.visible = true; bs.flags = Some(Flags::of(&["unblockable"])); bs.mods = Some(vec![("moveMul".into(), 1.0 + ms)]);
                    bt.add_buff(e, bs);
                })),
            ]
        }
        "enemy_2004_balloon" => { // 喷气人: blocked → 飞行模式 for TakeOff.duration s (float, unblockable, 失衡免疫, faster), braking up / landing
            let s = ab.sk.get("TakeOff").cloned();
            let (dur, ms) = (skb(s.as_ref(), "duration", 0.0), skb(s.as_ref(), "balloon_s[fly].move_speed", 0.0));
            const BRAKE_UP: f64 = 1.5; const LANDING: f64 = 1.333;
            cd_skill(s.as_ref(), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| {
                let mut bs = BuffSpec::new("ab:takeoff"); bs.duration = Some(dur); bs.flags = Some(Flags::of(&["unblockable", "float", "noDisplace"])); bs.mods = Some(vec![("moveMul".into(), 1.0 + ms)]); bs.visible = true;
                bs.on_expire = Some(Rc::new(move |b2: &mut Battle, _u: UId, _bf: &BuffRef, _dt: f64| {
                    if b2.units[e2].alive { let mut l = BuffSpec::new("ab:landing"); l.duration = Some(LANDING); l.flags = Some(Flags::of(&["unblockable"])); l.mods = Some(vec![("moveMul".into(), 0.1)]); b2.add_buff(e2, l); }
                }));
                bt.add_buff(e2, bs);
                let mut br = BuffSpec::new("ab:takeoffBrake"); br.duration = Some(BRAKE_UP); br.mods = Some(vec![("moveMul".into(), 0.1)]); bt.add_buff(e2, br);
            }), false, Some(Rc::new(|bt: &mut Battle, e2: UId, _a: &Rc<Ability>| bt.units[e2].blocked_by.is_some()))).into_iter().collect()
        }
        "enemy_1516_jakill" => { // leaders.js kitWarden: 狱警形态 (ranged arts, RES up, every (sp+1)th attack stuns several) → 杀手形态 (frees prisoners, armour piercing)
            let en = |k: &str| ab.t(&[&format!("enhance.{}", k)]).unwrap_or(0.0);
            let (e_res, e_def, e_atk, e_bat, e_ms) = (en("magic_resistance"), en("def"), en("atk"), en("base_attack_time"), en("move_speed"));
            let (iron, pierce) = (ab.sk.get("ironsandstorm").cloned(), ab.sk.get("armorpiercing").cloned());
            let pen = pierce.as_ref().and_then(|p| p.get("bb")).and_then(|bb| bb.get("def_penetrate")).and_then(|x| x.as_f64()).filter(|v| *v != 0.0 && !v.is_nan()).unwrap_or(0.0);
            let ptimes = crate::jsmath::min(64.0, pierce.as_ref().and_then(|p| p.get("bb")).and_then(|bb| bb.get("times")).and_then(|x| x.as_f64()).filter(|v| v.is_finite()).unwrap_or(1.0));
            let (iron_max, iron_stun) = (skb(iron.as_ref(), "max_target", 1.0), skb(iron.as_ref(), "stun", 0.0));
            let p: Rc<RefCell<(bool, f64, bool)>> = Default::default(); // (killer, n, power)
            let (p1, p2, p3, p4, p5) = (p.clone(), p.clone(), p.clone(), p.clone(), p.clone());
            let (iron1, pierce1, iron2, pierce2) = (iron.clone(), pierce.clone(), iron.is_some(), pierce.is_some());
            vec![Ability {
                spawn: spawn_fn(move |bt, e, _a| {
                    super::enemies::ab_of(bt, e).borrow_mut().atk_type = Some("arts".into());
                    bt.units[e].mem.insert("_profileMelee".into(), false.into());
                    let mut bs = BuffSpec::new("ab:warden"); bs.persist = true; bs.visible = true; bs.mods = Some(vec![("resFlat".into(), e_res)]); bt.add_buff(e, bs);
                }),
                before: ab_fn(move |_c, _bt, _e, _a| {
                    let mut st = p1.borrow_mut();
                    let s = if st.0 { pierce1.as_ref() } else { iron1.as_ref() };
                    st.2 = s.is_some() && (st.1 + 1.0) % nth_of(s) == 0.0;
                    false
                }),
                hit_out: ab_fn(move |c, _bt, _e, _a| {
                    let st = p2.borrow();
                    if let Some(d) = &c.info { if st.0 && st.2 && d.borrow().is_attack { let v = crate::jsmath::min(1.0, d.borrow().def_ignore_pct + pen); d.borrow_mut().def_ignore_pct = v; } }
                    false
                }),
                dealt: ab_fn(move |c, bt, e, _a| {
                    let (killer, power) = { let st = p3.borrow(); (st.0, st.2) };
                    if !killer || !power || !pierce2 { return false; }
                    let t = match c.target { Some(t) => t, None => return false };
                    let mut i = 1.0;
                    while i < ptimes && bt.units[t].alive {
                        let atk = bt.units[e].s().atk;
                        bt.deal_damage(Some(e), t, crate::sim::attack::DmgOpts { amount: atk, typ: "phys".into(), def_ignore_pct: pen, can_dodge: Some(true), is_skill: true, tags: vec!["enemyAbility".into(), "armorPiercing".into()], ..Default::default() });
                        i += 1.0;
                    }
                    false
                }),
                attack: ab_fn(move |c, bt, e, _a| {
                    let (killer, power) = { let mut st = p4.borrow_mut(); st.1 += 1.0; (st.0, st.2) };
                    if !power || killer || !iron2 { return false; }
                    let rr = { let r = bt.units[e].base.range_radius; if r != 0.0 && !r.is_nan() { r } else { 2.0 } };
                    let near = targets_near(bt, e, rr);
                    let mut l = by_priority(bt, e, near);
                    for &t in &c.targets { if !l.contains(&t) { l.insert(0, t); } }
                    let n = if iron_max.is_nan() { 0 } else { iron_max.max(0.0) as usize };
                    for &u in l.iter().take(n) { if bt.units[u].alive { bt.apply_status(u, "stun", crate::sim::status::StatusOpts { duration: Some(iron_stun), source: Some(e), ..Default::default() }); } }
                    false
                }),
                ..Default::default() },
                reborn_with(ab.t(&["reborn.duration"]).unwrap_or(0.0), Some(Rc::new(|bt: &mut Battle, _e: UId| free_all_prisoners(bt))), Some(Rc::new(move |bt: &mut Battle, e: UId| {
                    { let mut st = p5.borrow_mut(); st.0 = true; st.1 = 0.0; }
                    super::enemies::ab_of(bt, e).borrow_mut().atk_type = None;
                    bt.units[e].mem.insert("_profileMelee".into(), true.into());
                    bt.remove_buff_key(e, "ab:warden");
                    let bat = { let b0 = bt.units[e].base.bat; if b0 != 0.0 && !b0.is_nan() { b0 } else { 1.0 } };
                    let mut bs = BuffSpec::new("ab:killer"); bs.persist = true; bs.visible = true;
                    bs.mods = Some(vec![("defFlat".into(), e_def), ("atkFlat".into(), e_atk), ("batPct".into(), e_bat / bat), ("moveFlat".into(), e_ms)]);
                    bt.add_buff(e, bs);
                }))),
            ]
        }
        "enemy_1512_mcmstr" => { // leaders.js kitUglyThing: splash / melee rage attacks; KO → stun blast 2.17 s in; 大祭司 (no attack, unblockable, burning)
            const MCM_RANGE: f64 = 2.5; const MCM_BOMB_DELAY: f64 = 2.17; const MCM_BOMB_RADIUS: f64 = 3.0;
            let rage = ab.t(&["combat.attack@mcmstr_rage_attack.atk_scale"]).unwrap_or(1.0);
            let bomb = ab.sk.get("bomb[reborning]").cloned();
            let (b_scale, b_stun) = (skb(bomb.as_ref(), "atk_scale", 0.0), skb(bomb.as_ref(), "stun", 0.0));
            let (spd, rdef, rres, rdmg) = (ab.t(&["bird_run.move_speed"]).unwrap_or(0.0), ab.t(&["bird_run.def"]), ab.t(&["bird_run.magic_resistance"]), ab.t(&["bird_run.damage"]).unwrap_or(0.0));
            vec![
                Ability { spawn: spawn_fn(|bt, e, _a| {
                    let r = bt.units[e].base.range_radius; bt.units[e].base.range_radius = crate::jsmath::max(if r != 0.0 && !r.is_nan() { r } else { 0.0 }, MCM_RANGE);
                    bt.units[e].mem.insert("_canTarget".into(), "noFly".into());
                }), ..Default::default() },
                splash_attack(1.0, rage, true, 1, 0.0, false, false),
                reborn_with(ab.t(&["reborn.duration"]).unwrap_or(0.0), Some(Rc::new(move |bt: &mut Battle, e: UId| {
                    let (x, y) = (bt.units[e].x, bt.units[e].y);
                    bt.after(MCM_BOMB_DELAY, Rc::new(move |b2: &mut Battle, _h: &crate::sim::hooks::SchedRef| {
                        if !b2.units[e].alive || b2.units[e].removed { return; }
                        for u in area_allies(b2, e, x, y, MCM_BOMB_RADIUS) {
                            let atk = b2.units[e].s().atk; hurt(b2, e, u, atk * b_scale, "phys");
                            if b2.units[u].alive && b_stun > 0.0 { b2.apply_status(u, "stun", crate::sim::status::StatusOpts { duration: Some(b_stun), source: Some(e), ..Default::default() }); }
                        }
                    }), crate::sim::hooks::Owner::Unit(e), false);
                })), Some(Rc::new(move |bt: &mut Battle, e: UId| {
                    bt.units[e].eprofile.no_attack = true;
                    let (bd, br) = (bt.units[e].base.def, bt.units[e].base.res);
                    let mut bs = BuffSpec::new("ab:pilot"); bs.persist = true; bs.visible = true; bs.flags = Some(Flags::of(&["unblockable"])); bs.interval = 1.0;
                    bs.mods = Some(vec![("moveMul".into(), 1.0 + spd), ("defFlat".into(), rdef.map(|v| v - bd).unwrap_or(0.0)), ("resFlat".into(), rres.map(|v| v - br).unwrap_or(0.0))]);
                    bs.on_tick = Some(Rc::new(move |b2: &mut Battle, u: UId, _bf: &BuffRef, _dt: f64| {
                        if rdmg > 0.0 { b2.deal_damage(None, u, crate::sim::attack::DmgOpts { amount: rdmg, typ: "true".into(), can_dodge: Some(false), tags: vec!["enemyAbility".into(), "pilotBurn".into()], ..Default::default() }); }
                    }));
                    bt.add_buff(e, bs);
                }))),
            ]
        }
        "enemy_1219_mtrbty" => { // regulation.js kitMtrbty: its first attack is a headshot (×scale, then melee); the first hit disarms / drains SP
            let (scale, disarm, sp, trap) = (rtv(&ab, "shotbuff.attack@headshot_atk_scale", 1.5), rtv(&ab, "shotbuff.attack@headshot_disarmed_duration", 15.0), rtv(&ab, "shotbuff.attack@headshot_sp", -1.0), rtv(&ab, "shotbuff.attack@headshot_trapdamage", 5000.0));
            vec![Ability {
                hit_out: ab_fn(move |c, bt, e, a| {
                    let d = match &c.info { Some(d) => d.clone(), None => return false };
                    if a.getb("spent") || !d.borrow().is_attack { return false; }
                    a.set("spent", true.into());
                    d.borrow_mut().mul *= scale;
                    bt.units[e].mem.insert("_profileMelee".into(), true.into());
                    false
                }),
                dealt: ab_fn(move |c, bt, e, a| {
                    let u = match c.target { Some(u) => u, None => return false };
                    if a.getb("paid") { return false; }
                    a.set("paid", true.into());
                    if disarm > 0.0 && bt.units[u].alive { bt.apply_status(u, "disarm", crate::sim::status::StatusOpts { duration: Some(disarm), source: Some(e), ..Default::default() }); }
                    if sp != 0.0 { if let Some(sk) = bt.units[u].skill.as_mut() { sk.sp = crate::jsmath::max(0.0, sk.sp + sp); } }
                    if trap > 0.0 && bt.units[u].kind == Kind::Device && bt.units[u].alive { hurt(bt, e, u, trap, "arts"); }
                    false
                }),
                ..Default::default() }]
        }
        "enemy_10097_crshd" => { // special.js 心虚设计师: neural to its blocker every s; front damage − (faces the blocker, else the walk)
            let ratio = ab.t(&["block.ep_damage_ratio"]).unwrap_or(0.0);
            vec![
                Ability { iv: 1.0, tick: tick_fn(move |bt, e, _a, _dt| { if let Some(k) = bt.units[e].blocked_by { let atk = bt.units[e].s().atk; elem(bt, e, k, "neural", atk * ratio); } }), ..Default::default() },
                front_guard(ab.t(&["weakness.damage_resistance"]).unwrap_or(0.0), Rc::new(|bt: &mut Battle, e: UId, a: &Rc<Ability>| { // faceCrshd (e.facing: display only)
                    let blk = bt.units[e].blocked_by.filter(|&k| bt.units[k].alive);
                    let dx = match blk { Some(k) => bt.units[k].x - bt.units[e].x, None => bt.units[e].x - a.getn("px") };
                    if dx.abs() > 1e-6 { a.set("facing", (if dx > 0.0 { 1.0 } else { -1.0 }).into()); }
                    a.set("px", bt.units[e].x.into());
                })),
            ]
        }
        "enemy_9034_acblk" => { // regulation.js kitAcblk: stealth + an aura: operators within the radius block one less
            let (radius, block) = (rtv(&ab, "Aura.range_radius", 1.8), rtv(&ab, "Aura.block_cnt", -1.0));
            vec![stealth(), Ability { tick: tick_fn(move |bt, e, _a, _dt| {
                let (x, y) = (bt.units[e].x, bt.units[e].y);
                let list = bt.allies_in_radius(x, y, radius, None, false);
                for u in list {
                    if !aura_selectable(bt, u) || bt.units[u].kind != Kind::Op { continue; }
                    let mut bs = BuffSpec::new("reg:blockdown"); bs.duration = Some(0.25 + 0.1); bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("blockCnt".into(), block)]); bs.visible = true;
                    bt.add_buff(u, bs);
                }
            }), ..Default::default() }]
        }
        "enemy_1500_skulsr" => { // leaders.js 碎骨: ATK up below half; no air targets; unblocked grenades (26 %, 3×3) + DEF down 5 s
            let dd = -ab.t(&["defdown.def"]).unwrap_or(0.0);
            vec![
                low_hp_buff(ab.t(&["atkup.hp_ratio"]).unwrap_or(0.5), vec![("atkPct".into(), ab.t(&["atkup.atk"]).unwrap_or(0.0))], "ab:lowhp"),
                Ability { spawn: spawn_fn(|bt, e, _a| { bt.units[e].mem.insert("_canTarget".into(), "noFly".into()); }), ..Default::default() },
                splash_attack_each(0.26, 1.0, true, 1, 0.0, false, false, Some(Rc::new(move |bt: &mut Battle, e2: UId, u: UId| {
                    if dd != 0.0 && !dd.is_nan() { bt.apply_status(u, "defDown", crate::sim::status::StatusOpts { duration: Some(5.0), source: Some(e2), value: Some(dd), ..Default::default() }); }
                }))),
            ]
        }
        "enemy_10122_uacann_2" => { // dot.js: no air targets; every attack splashes 1.0 (no flyers); a hit leaves a 【燃烧区域】
            let (r, life, v) = (ab.t(&["ProjectileBoomRange.attack@projectile_range"]).unwrap_or(1.0) * 1.5, ab.t(&["ProjectileBoomRange.attack@projectile_life_time"]).unwrap_or(0.0), ab.t(&["ProjectileBoomRange.attack@value"]).unwrap_or(0.0));
            vec![
                Ability { spawn: spawn_fn(|bt, e, _a| { bt.units[e].mem.insert("_canTarget".into(), "noFly".into()); }), ..Default::default() },
                splash_attack(1.0, 1.0, false, 0, 1.0, true, false),
                Ability { dealt: ab_fn(move |c, bt, e, _a| {
                    if let Some(t) = c.target { let (x, y) = (bt.units[t].x, bt.units[t].y); dmg_zone_air(bt, Some(e), x, y, r, life, 1.0, v, "arts", "burning", true); }
                    false
                }), ..Default::default() },
            ]
        }
        "enemy_10031_cnvsld" => vec![stealth()],
        "enemy_10099_crvln" => vec![ep("neural", ab.t(&["inside.attack@ep_damage_ratio"]).unwrap_or(0.0))],
        "enemy_2009_csaudc" => vec![ep("neural", ab.t(&["combat.attack@ep_damage_ratio"]).unwrap_or(0.0))],
        "enemy_10098_crhro" => vec![ep("neural", ab.t(&["inside.attack@ep_damage_ratio"]).unwrap_or(0.0)), reborn_inv(ab.t(&["reborn.duration"]).unwrap_or(0.0), ab.t(&["reborn.invincible"]).unwrap_or(0.0), None, None)],
        "enemy_1025_reveng" => vec![low_hp_buff(0.5, vec![("atkPct".into(), ab.t(&["atkup.atk"]).unwrap_or(0.0))], "ab:lowhp")],
        "enemy_1026_aghost" => vec![unblockable()],
        "enemy_1062_rager_2" => { let v = ab.t(&["periodic_damage.damage"]).unwrap_or(0.0);
            vec![Ability { iv: 1.0, tick: tick_fn(move |bt, e, _a, _dt| { if v > 0.0 { bt.deal_damage(None, e, crate::sim::attack::DmgOpts { amount: v, typ: "true".into(), can_dodge: Some(false), sourceless: true, tags: vec!["dot".into(), "periodic".into()], ..Default::default() }); } }), ..Default::default() }] }
        "enemy_1069_icebrk_2" => { let sc = ab.t(&["atkup.atk_scale"]).unwrap_or(1.0);
            vec![Ability { hit_out: ab_fn(move |c, bt, _e, _a| { if let (Some(d), Some(t)) = (&c.info, c.target) { if d.borrow().is_attack && bt.units[t].s().flags.has("freeze") { d.borrow_mut().amount *= sc; } } false }), ..Default::default() }] }
        "enemy_2034_sythef" | "enemy_2034_sythef_2" => vec![stealth(), on_hit_status("stun", ab.t(&["Combat.attack@stun"]))],
        "enemy_2085_skzjxd" | "enemy_2085_skzjxd_2" => vec![unblockable(), front_guard(ab.t(&["Weakness.damage_resistance"]).unwrap_or(0.0), face_crowd())],
        "enemy_2001_duckmi" | "enemy_2001_duckmi_2" => vec![unblockable(), run_when_hit(ab.t(&["run.attack@move_speed"]).unwrap_or(0.0))],
        "enemy_1183_mlasrt" => { let s = ab.sk.get("PowerAttack").cloned();
            let sc = s.as_ref().and_then(|x| x.get("bb")).and_then(|bb| bb.get("atk_scale")).and_then(|x| x.as_f64()).filter(|v| *v != 0.0 && !v.is_nan()).unwrap_or(1.0);
            vec![ep("erosion", ab.t(&["EpDamage.attack@ep_damage_ratio"]).unwrap_or(0.0)), nth_attack_power(nth_of(s.as_ref()), sc, None, 0.0)] }
        "enemy_1407_hummbd" => { // fly.js kitExposeOnDeath
            let (dur, sc, r) = (ab.t(&["Expose.weak[limit]"]).unwrap_or(0.0), ab.t(&["Expose.damage_scale"]).unwrap_or(1.0), ab.t(&["Expose.range_radius"]).unwrap_or(1.0));
            vec![Ability { sil: true, death: ab_fn(move |c, bt, e, _a| {
                if c.reason.as_deref() != Some("killed") { return false; }
                let (x, y) = (bt.units[e].x, bt.units[e].y);
                for u in bt.allies_in_radius(x, y, r, None, false) { expose(bt, u, dur, sc); }
                false
            }), ..Default::default() }] }
        "enemy_10044_wintun" => { // special.js 咸鳞汁推荐者: fast with the barrel; the first unsilenced attack: a big hit + a buff zone for enemies
            const BARREL_RADIUS: f64 = 1.5;
            let s = ab.sk.get("BlockedBoom").cloned();
            let ms = ab.t(&["1.move_speed"]).unwrap_or(1.0);
            let (bs_, life, aspd, prob) = (skb(s.as_ref(), "blockee_atk_scale", 1.0), skb(s.as_ref(), "fixed_duration", 0.0), skb(s.as_ref(), "attack_speed", 0.0), skb(s.as_ref(), "prob", 0.0));
            vec![Ability { sil: true,
                spawn: spawn_fn(move |bt, e, _a| { let mut b0 = BuffSpec::new("ab:barrel"); b0.persist = true; b0.mods = Some(vec![("moveMul".into(), ms)]); bt.add_buff(e, b0); }),
                hit_out: ab_fn(move |c, _bt, _e, a| { if let Some(d) = &c.info { if !a.getb("done") && d.borrow().is_attack { d.borrow_mut().amount *= bs_; } } false }),
                attack: ab_fn(move |_c, bt, e, a| {
                    if a.getb("done") { return false; }
                    a.set("done", true.into());
                    bt.remove_buff_key(e, "ab:barrel");
                    let (x, y) = (bt.units[e].x, bt.units[e].y);
                    let left = Rc::new(std::cell::Cell::new(life));
                    bt.every(0.5, Rc::new(move |b2: &mut Battle, h: &crate::sim::hooks::SchedRef| {
                        for o in b2.enemies_in_radius(x, y, BARREL_RADIUS, false) { aura_buff(b2, o, "ab:barrelZone", 0.5, vec![("aspd".into(), aspd), ("dodgePhys".into(), prob)]); }
                        left.set(left.get() - 0.5);
                        if left.get() <= 0.0 { h.borrow_mut().cancelled = true; }
                    }), crate::sim::hooks::Owner::None, false);
                    false
                }),
                ..Default::default() }]
        }
        "enemy_10087_hlchgr" => { // special.js 圣堂剑士: every SkillTrigger.interval s (≤ 5 times) a permanent speed / ATK stack
            let s = ab.sk.get("ForeverEnhance").cloned();
            let (msa, atka) = (skb(s.as_ref(), "move_speed_add", 0.0), skb(s.as_ref(), "atk_add", 0.0));
            vec![Ability { iv: ab.t(&["SkillTrigger.interval"]).unwrap_or(6.0), tick: tick_fn(move |bt, e, a, _dt| {
                let n = a.getn("n") + 1.0; a.set("n", n.into());
                if n > 5.0 { return; }
                let mut bs = BuffSpec::new("ab:enhance"); bs.refresh = Some(Refresh::Stack); bs.stacks = Some(1.0); bs.max_stacks = Some(5.0); bs.persist = true;
                bs.mods = Some(vec![("moveFlat".into(), msa * bt.units[e].base.move_speed), ("atkPct".into(), atka)]);
                bt.add_buff(e, bs);
            }), ..Default::default() }]
        }
        "enemy_10116_ymgtop" => { // special.js 水遁忍者: spinning phase (silenceable): phys AoE every interval; 失衡 stops it; no attack while spinning
            let st = ab.sk.get("SwitchModeTrigger").cloned();
            let (cd, icd) = (st.as_ref().map(|x| sknum(Some(x), "cd")).unwrap_or(60.0), st.as_ref().map(|x| sknum(Some(x), "icd")).unwrap_or(10.0));
            let (dur, iv, r, sc) = (ab.t(&["EndRotate.rotate_duration"]).unwrap_or(0.0), ab.t(&["RotateDamage.interval"]).unwrap_or(1.0), ab.t(&["RotateDamage.attack@range_radius"]).unwrap_or(1.0), ab.t(&["RotateDamage.attack@atk_scale"]).unwrap_or(1.0));
            let until = Rc::new(std::cell::Cell::new(0.0f64));
            let (u1, u2, u3, u4) = (until.clone(), until.clone(), until.clone(), until.clone());
            vec![
                Ability { sil: true, cd: Some(cd), icd, iv,
                    fire: Some(Rc::new(move |bt: &mut Battle, _e: UId, _a: &Rc<Ability>| u1.set(bt.time + dur))),
                    tick: tick_fn(move |bt, e, _a, _dt| {
                        let f = bt.units[e].s().flags;
                        if !(u2.get() > bt.time) || f.has("stun") || f.has("sleep") || f.has("disarm") { return; }
                        let (x, y) = (bt.units[e].x, bt.units[e].y);
                        for u in area_allies(bt, e, x, y, r) { if !bt.units[u].is_flying() { let atk = bt.units[e].s().atk; hurt(bt, e, u, atk * sc, "phys"); } }
                    }), ..Default::default() },
                Ability { tick: tick_fn(move |bt, e, _a, _dt| { bt.units[e].eprofile.no_attack = u3.get() > bt.time; }), ..Default::default() },
                unbalanced(Rc::new(move |bt: &mut Battle, _e: UId, _a: &Rc<Ability>, _x: f64| { if u4.get() > bt.time { u4.set(0.0); } })),
            ]
        }
        "enemy_10118_ymgprc" => { // special.js 澪: double hits; every (sp+1)th attack ×PowerAttack.atk_scale on both
            let s = ab.sk.get("PowerAttack").cloned();
            let sc = s.as_ref().and_then(|x| x.get("bb")).and_then(|bb| bb.get("atk_scale")).and_then(|x| x.as_f64()).filter(|v| *v != 0.0 && !v.is_nan()).unwrap_or(1.0);
            let n = nth_of(s.as_ref());
            vec![
                Ability {
                    spawn: spawn_fn(|_bt, _e, a| { a.set("n", 0.into()); a.set("power", false.into()); }),
                    before: ab_fn(move |_c, _bt, e, a| { let p = (a.getn("n") + 1.0) % n == 0.0; a.set("power", p.into()); let _ = e; false }),
                    hit_out: ab_fn(move |c, _bt, _e, a| { if let Some(d) = &c.info { if a.getb("power") && d.borrow().is_attack { d.borrow_mut().amount *= sc; } } false }),
                    attack: ab_fn(|_c, _bt, _e, a| { let k = a.getn("n") + 1.0; a.set("n", k.into()); false }),
                    ..Default::default() },
                Ability { dealt: ab_fn(move |c, bt, e, _a| {
                    let power = super::enemies::ab_of_opt(bt, e).and_then(|abx| abx.borrow().list.first().cloned()).map(|p| p.getb("power")).unwrap_or(false);
                    if let Some(t) = c.target { if bt.units[t].alive { let atk = bt.units[e].s().atk; bt.deal_damage(Some(e), t, crate::sim::attack::DmgOpts { amount: atk * if power { sc } else { 1.0 }, typ: "phys".into(), can_dodge: Some(false), is_skill: false, tags: vec!["enemyAbility".into()], ..Default::default() }); } }
                    false
                }), ..Default::default() },
            ]
        }
        "enemy_10127_rkmbst_2" => { // special.js 异质裂兽·α: taunt +1; M0 shield (damage taken ×(1 − dr), ASPD up, a barrier)
            let (dr, aspd, ratio) = (ab.t(&["M0Shield.damage_resistance"]).unwrap_or(0.0), ab.t(&["M0Shield.attack_speed"]).unwrap_or(0.0), ab.t(&["M0Shield.init_shield_hp_ratio"]).unwrap_or(0.0));
            vec![
                Ability { spawn: spawn_fn(|bt, e, _a| { let mut bs = BuffSpec::new("ab:taunt"); bs.mods = Some(vec![("taunt".into(), 1.0)]); bs.persist = true; bt.add_buff(e, bs); }), ..Default::default() },
                Ability { spawn: spawn_fn(move |bt, e, _a| {
                    let mut bs = BuffSpec::new("ab:m0"); bs.persist = true; bs.visible = true; bs.mods = Some(vec![("dmgTakenMul".into(), 1.0 - dr), ("aspd".into(), aspd)]); bt.add_buff(e, bs);
                    let sh = bt.units[e].s().max_hp * ratio;
                    if sh > 0.0 { let mut b2 = BuffSpec::new("ab:m0barrier"); b2.shield = Some(sh); b2.persist = true; bt.add_buff(e, b2); }
                }), ..Default::default() },
            ]
        }
        "enemy_1050_lslime" => { // leaders.js “庞贝”: 4 targets, burning DoT on hit, ASPD up below half, self-blast every interval while blocked
            let (dmg, iv, dur) = (ab.t(&["dot.damage"]).unwrap_or(0.0), ab.t(&["dot.interval"]).unwrap_or(1.0), ab.t(&["dot.duration"]).unwrap_or(0.0));
            let (blast_iv, blast) = (ab.t(&["rangedamage.interval"]).unwrap_or(10.0), ab.t(&["rangedamage.attack@damage"]).unwrap_or(0.0));
            vec![max_targets(4.0), low_hp_buff(ab.t(&["selfbuff.hp_ratio"]).unwrap_or(0.5), vec![("aspd".into(), ab.t(&["selfbuff.attack_speed"]).unwrap_or(0.0))], "ab:lowhp"),
                Ability { dealt: ab_fn(move |c, bt, e2, _a| {
                    if !(dur > 0.0) { return false; }
                    let t = match c.target { Some(t) => t, None => return false };
                    let mut bs = BuffSpec::new("ab:burnDot"); bs.duration = Some(dur); bs.refresh = Some(Refresh::Replace); bs.interval = iv; bs.visible = true;
                    bs.on_tick = Some(Rc::new(move |b2: &mut Battle, u: UId, _bf: &BuffRef, _dt: f64| { b2.deal_damage(Some(e2), u, crate::sim::attack::DmgOpts { amount: dmg, typ: "arts".into(), can_dodge: Some(false), ignore_select: true, tags: vec!["enemyAbility".into()], ..Default::default() }); }));
                    bt.add_buff(t, bs);
                    false
                }), ..Default::default() },
                Ability { tick: tick_fn(move |bt, e2, a, dt| {
                    if bt.units[e2].blocked_by.is_none() { a.set("held", 0.into()); return; }
                    if !bt.units[e2].can_act() { return; }
                    let held = a.getn("held") + dt; a.set("held", held.into());
                    if held + 1e-9 < blast_iv { return; }
                    a.set("held", 0.into());
                    let (x, y) = (bt.units[e2].x, bt.units[e2].y);
                    for u in area_allies(bt, e2, x, y, 1.4) { if !bt.units[u].is_flying() { hurt_with(bt, e2, u, blast, "arts", false, &["splash"]); } }
                }), ..Default::default() },
            ]
        }
        "enemy_2003_rockman" => { // leaders.js: StunAttack (attack turn) — a lob at a not-stunned unit in range: phys + stun
            let s = ab.sk.get("StunAttack").cloned();
            let (sc, stun) = (skb(s.as_ref(), "atk_scale", 1.0), skb(s.as_ref(), "stun", 0.0));
            let rr = _b.units[_e].def.enemy().raw.get("stats").and_then(|x| x.get("rawRangeRadius")).and_then(|x| x.as_f64()).filter(|v| *v != 0.0 && !v.is_nan()).unwrap_or(2.5);
            fn cands(bt: &mut Battle, e2: UId, r: f64) -> Vec<UId> { targets_near(bt, e2, r).into_iter().filter(|&u| !bt.units[u].s().flags.has("stun")).collect() }
            let a = cd_skill(s.as_ref(), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| {
                let l = cands(bt, e2, rr); let l = by_priority(bt, e2, l);
                let t = match l.first() { Some(&t) => t, None => return };
                bt.add_projectile(crate::sim::projectiles::ProjSpec { from: e2, from_xy: None, target: t, speed: 8.0, source: Some(e2), hit_dead: false, visual: "lob",
                    on_hit: Rc::new(move |b2: &mut Battle, tg: Option<UId>, _x: f64, _y: f64| {
                        let tg = match tg { Some(x) if b2.units[x].alive => x, _ => return };
                        let atk = b2.units[e2].s().atk; hurt(b2, e2, tg, atk * sc, "phys");
                        if b2.units[tg].alive { b2.apply_status(tg, "stun", crate::sim::status::StatusOpts { duration: Some(stun), source: Some(e2), ..Default::default() }); }
                    }) });
            }), false, Some(Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| !cands(bt, e2, rr).is_empty())));
            a.map(|a| with_turn(_b, a, "enemy_2003_rockman", "StunAttack", true)).into_iter().collect()
        }
        "enemy_2005_axetro" => { // leaders.js “遗弃者”: each attack stacks ATK / ASPD; the stack resets after checker.delay s without one
            let (cap, atk, aspd, delay) = (ab.t(&["atkup.max_stack_cnt"]).unwrap_or(1.0), ab.t(&["atkup.atk"]).unwrap_or(0.0), ab.t(&["atkup.attack_speed"]).unwrap_or(0.0), ab.t(&["checker.delay"]).unwrap_or(4.0));
            vec![Ability {
                attack: ab_fn(move |_c, bt, e2, a| {
                    a.set("last", bt.time.into());
                    let mut bs = BuffSpec::new("ab:axeStack"); bs.refresh = Some(Refresh::Stack); bs.stacks = Some(1.0); bs.max_stacks = Some(cap); bs.persist = true; bs.mods = Some(vec![("atkPct".into(), atk), ("aspd".into(), aspd)]);
                    bt.add_buff(e2, bs);
                    false
                }),
                iv: 0.5,
                tick: tick_fn(move |bt, e2, a, _dt| {
                    let last = a.st.borrow().get("last").and_then(|x| x.as_f64());
                    if let Some(l) = last { if bt.time - l >= delay { a.st.borrow_mut().remove("last"); bt.remove_buff_key(e2, "ab:axeStack"); } }
                }), ..Default::default() }]
        }
        "enemy_2008_flking" => { // leaders.js “墓碑”: no air targets; splash 3×3; operators' ATK / DEF halved and redeploy doubled; DP drains; a shield skill
            let s = ab.sk.get("refreshshield").cloned();
            let hr = skb(s.as_ref(), "hp_ratio", 0.0);
            let mut out = vec![
                Ability { spawn: spawn_fn(|bt, e, _a| { bt.units[e].mem.insert("_canTarget".into(), "noFly".into()); }), ..Default::default() },
                splash_attack(ab.t(&["atkdown.atk_scale"]).unwrap_or(1.0), 1.0, true, 1, 0.0, false, false),
                Ability { iv: 0.5, tick: tick_fn(|bt, _e2, _a, _dt| {
                    for u in allies_all(bt) {
                        let mut bs = BuffSpec::new("ab:tombstone"); bs.duration = Some(0.5 + 0.1); bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("atkMul".into(), 0.5), ("defMul".into(), 0.5)]); bs.visible = true; bt.add_buff(u, bs);
                        let mut r = BuffSpec::new("ab:tombRedeploy"); r.duration = Some(0.6); r.refresh = Some(Refresh::Replace); r.persist = true; r.mods = Some(vec![("redeployMul".into(), 2.0)]); bt.add_buff(u, r);
                    }
                }), ..Default::default() },
                Ability { tick: tick_fn(|bt, _e2, _a, dt| { let pids: Vec<String> = bt.players.iter().map(|p| p.player_id.clone()).collect(); let v = -0.5 * bt.flags.dp_per_sec * dt; for p in pids { bt.add_dp(Some(&p), v); } }), ..Default::default() },
            ];
            if let Some(a) = cd_skill(s.as_ref(), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| { let sh = bt.units[e2].s().max_hp * hr; let mut bs = BuffSpec::new("ab:tombShield"); bs.shield = Some(sh); bs.persist = true; bt.add_buff(e2, bs); }), false, None) { out.push(a); }
            out
        }
        "enemy_2048_smgrd" => { // leaders.js “邪魔的利刃”: 国度 — the 3×3 around it: ASPD down; attacks on units there ×DamageUp.atk_scale
            let (aspd, sc) = (ab.t(&["BlackFog.attack_speed"]).unwrap_or(0.0), ab.t(&["DamageUp.atk_scale"]).unwrap_or(1.0));
            vec![Ability { iv: 0.5,
                tick: tick_fn(move |bt, e2, _a, _dt| {
                    let (r, c) = (crate::jsmath::round(bt.units[e2].y) as i32, crate::jsmath::round(bt.units[e2].x) as i32);
                    let l: Vec<UId> = allies_all(bt).into_iter().filter(|&a| { let u = &bt.units[a]; !u.hidden && (u.tile_r - r).abs().max((u.tile_c - c).abs()) <= 1 }).collect();
                    for u in l { let mut bs = BuffSpec::new("ab:blackFog"); bs.duration = Some(0.6); bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("aspd".into(), aspd)]); bs.visible = true; bt.add_buff(u, bs); }
                }),
                hit_out: ab_fn(move |c, bt, e2, _a| {
                    let (t, d) = match (c.target, &c.info) { (Some(t), Some(d)) => (t, d.clone()), _ => return false };
                    let (r, cc) = (crate::jsmath::round(bt.units[e2].y) as i32, crate::jsmath::round(bt.units[e2].x) as i32);
                    if d.borrow().is_attack && bt.units[t].side == Side::Ally && (bt.units[t].tile_r - r).abs().max((bt.units[t].tile_c - cc).abs()) <= 1 { d.borrow_mut().amount *= sc; }
                    false
                }), ..Default::default() }]
        }
        "enemy_1509_mousek" => { // leaders.js 蚀沙: arts barrier (DEF up while it holds), damage up below half; DriftSand / SandStorm attack-turn skills
            let (bar, _r) = arts_barrier(ab.t(&["shield.dynamic"]).unwrap_or(0.0), "ab:sandDef", Some(vec![("defFlat".into(), ab.t(&["defup.def"]).unwrap_or(0.0))]));
            let (ds, ss) = (ab.sk.get("DriftSand").cloned(), ab.sk.get("SandStorm").cloned());
            let dsd = skb(ds.as_ref(), "damage", 0.0);
            let (sdur, satk, sdmg) = (skb(ss.as_ref(), "duration", 0.0), skb(ss.as_ref(), "atk", 0.0), skb(ss.as_ref(), "damage", 0.0));
            let mut out = vec![bar, low_hp_buff(ab.t(&["enrage.hp_ratio"]).unwrap_or(0.5), vec![("dmgDealtMul".into(), ab.t(&["enrage.damage_scale"]).unwrap_or(1.0))], "ab:lowhp")];
            let has = Rc::new(|bt: &mut Battle, e2: UId, _a: &Rc<Ability>| !all_targets(bt, e2).is_empty());
            if let Some(a) = cd_skill(ds.as_ref(), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| {
                let l = all_targets(bt, e2);
                let l = sort_by_then_aggro(bt, l, |b3, p, q| b3.units[q].s().max_hp - b3.units[p].s().max_hp);
                let t = match l.first() { Some(&t) => t, None => return };
                let (r, c) = (bt.units[t].tile_r, bt.units[t].tile_c);
                for u in area_allies_in_tiles(bt, e2, r, c, true, 1) { hurt(bt, e2, u, dsd, "phys"); }
            }), false, Some(has.clone())) { out.push(with_turn(_b, a, "enemy_1509_mousek", "DriftSand", true)); }
            if let Some(a) = cd_skill(ss.as_ref(), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| {
                let l = all_targets(bt, e2);
                let l = sort_by_then_aggro(bt, l, |b3, p, q| b3.units[p].s().max_hp - b3.units[q].s().max_hp);
                let t = match l.first() { Some(&t) => t, None => return };
                let (x, y) = (bt.units[t].x, bt.units[t].y);
                for u in area_allies(bt, e2, x, y, 1.0) {
                    let mut bs = BuffSpec::new("ab:sandStorm"); bs.duration = Some(sdur); bs.refresh = Some(Refresh::Replace); bs.interval = 1.0; bs.visible = true; bs.mods = Some(vec![("atkPct".into(), satk)]);
                    bs.on_tick = Some(Rc::new(move |b2: &mut Battle, x2: UId, _bf: &BuffRef, _dt: f64| { b2.deal_damage(Some(e2), x2, crate::sim::attack::DmgOpts { amount: sdmg, typ: "arts".into(), can_dodge: Some(false), ignore_select: true, tags: vec!["enemyAbility".into(), "sandStorm".into()], ..Default::default() }); }));
                    bt.add_buff(u, bs);
                }
            }), false, Some(has)) { out.push(with_turn(_b, a, "enemy_1509_mousek", "SandStorm", true)); }
            out
        }
        "enemy_1511_mdrock" => { // leaders.js 泥岩: refreshed arts barrier (HP / ASPD while up), stacking ATK per attack
            let s = ab.sk.get("RefreshShield").cloned();
            let amount = s.as_ref().map(|x| skb(Some(x), "dynamic", 0.0)).unwrap_or(ab.t(&["shield.dynamic"]).unwrap_or(0.0));
            let pick = |k: &str| s.as_ref().and_then(|x| x.get("bb")).and_then(|bb| bb.get(k)).filter(|v| !v.is_null()).and_then(|v| v.as_f64()).or_else(|| ab.t(&[&format!("shield.{}", k)])).unwrap_or(0.0);
            let (hp, aspd) = (pick("max_hp"), pick("attack_speed"));
            let (bar, refresh) = arts_barrier(amount, "ab:rockPower", Some(vec![("hpPct".into(), hp), ("aspd".into(), aspd)]));
            // SH_DEV_FIXES=bountyfoes (upstream bef1a5a6, round 107 kit audit; PRTS 泥岩(敌方) 「攻击成功时获得1层攻击力+60%的永久增益（当次
            // 攻击也能受到增益影响，增益最多叠加6层）」, buff template enemy_mdrock_s_1[charge] one ATK MULTIPLIER stack of the blackboard
            // value per attack): each stack is the whole charge.attack (+0.6), added in beforeAttack so the strike it comes with
            // already has it. Off = 0.4.1: charge.attack / 6 per stack (the blackboard read as the 6-stack total), after the hit.
            let fix = crate::devfix::on(crate::devfix::BOUNTYFOES);
            let ch = ab.t(&["charge.attack@enemy_mdrock_s_1[charge].atk"]).unwrap_or(0.0) / if fix { 1.0 } else { 6.0 };
            let charge = ab_fn(move |_c, bt, e2, _a| {
                let mut bs = BuffSpec::new("ab:rockCharge"); bs.refresh = Some(Refresh::Stack); bs.stacks = Some(1.0); bs.max_stacks = Some(6.0); bs.persist = true; bs.mods = Some(vec![("atkPct".into(), ch)]);
                bt.add_buff(e2, bs); false
            });
            let mut out = vec![bar, if fix { Ability { before: charge, ..Default::default() } } else { Ability { attack: charge, ..Default::default() } }];
            if let Some(a) = cd_skill(s.as_ref(), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| refresh(bt, e2)), false, None) { out.push(a); }
            out
        }
        "enemy_2050_smsha" => { // leaders.js 陷落雪祀: cold on hit + a 3-target arts chain; ChainBuff (attack turn, silenceable) speeds up a chain of enemies
            let (cold, n, fall, jr) = (ab.t(&["Attack.attack@freeze"]).unwrap_or(0.0), ab.t(&["Attack.attack@chain.max_target"]).unwrap_or(1.0), ab.t(&["Attack.attack@chain.atk_scale"]).unwrap_or(1.0), ab.t(&["Attack.attack@projectile_range"]).unwrap_or(1.6));
            let cb = ab.sk.get("ChainBuff").cloned();
            let jump = cb.as_ref().and_then(|x| x.get("bb")).and_then(|bb| bb.get("projectile_range")).and_then(|v| v.as_f64()).unwrap_or(jr);
            let (max, cdur, cms, caspd) = (skb(cb.as_ref(), "chain.max_target", 3.0), skb(cb.as_ref(), "duration", 0.0), skb(cb.as_ref(), "move_speed", 0.0), skb(cb.as_ref(), "attack_speed", 0.0));
            let rr = { let r = _b.units[_e].base.range_radius; if r != 0.0 && !r.is_nan() { r } else { 3.5 } };
            let mut out = vec![on_hit_status("cold", Some(cold)), Ability { dealt: ab_fn(move |c, bt, e2, _a| {
                let mut prev = match c.target { Some(t) => t, None => return false };
                let mut hit = vec![prev];
                let mut k = 1.0;
                while k < n {
                    let (px, py) = (bt.units[prev].x, bt.units[prev].y);
                    let nx = match area_allies(bt, e2, px, py, jr).into_iter().find(|u| !hit.contains(u)) { Some(x) => x, None => break };
                    hit.push(nx);
                    let atk = bt.units[e2].s().atk; hurt(bt, e2, nx, atk * crate::detmath::powi(fall, k), "arts");
                    if bt.units[nx].alive && cold > 0.0 { bt.apply_status(nx, "cold", crate::sim::status::StatusOpts { duration: Some(cold), source: Some(e2), ..Default::default() }); }
                    prev = nx; k += 1.0;
                }
                false
            }), ..Default::default() }];
            fn near(bt: &mut Battle, e2: UId, x: f64, y: f64, r: f64, seen: &[UId]) -> Option<UId> {
                let mut l: Vec<UId> = bt.enemies_in_radius(x, y, r, false).into_iter().filter(|&o| o != e2 && !seen.contains(&o)).collect();
                l.sort_by(|&p, &q| crate::sim::queries::js_chain(&[crate::detmath::hypot(bt.units[p].x - x, bt.units[p].y - y) - crate::detmath::hypot(bt.units[q].x - x, bt.units[q].y - y), bt.units[p].spawn_seq as f64 - bt.units[q].spawn_seq as f64]));
                l.first().copied()
            }
            if let Some(a) = cd_skill(cb.as_ref(), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| {
                let mut seen: Vec<UId> = vec![];
                let (ex, ey) = (bt.units[e2].x, bt.units[e2].y);
                let mut cur = near(bt, e2, ex, ey, rr, &seen);
                while let Some(cu) = cur {
                    if seen.len() as f64 >= max { break; }
                    seen.push(cu);
                    let mut bs = BuffSpec::new("ab:chainBuff"); bs.duration = Some(cdur); bs.refresh = Some(Refresh::Replace); bs.visible = true; bs.mods = Some(vec![("moveMul".into(), 1.0 + cms), ("aspd".into(), caspd)]);
                    bt.add_buff(cu, bs);
                    let (cx, cy) = (bt.units[cu].x, bt.units[cu].y);
                    cur = near(bt, e2, cx, cy, jump, &seen);
                }
            }), true, Some(Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| { let (x, y) = (bt.units[e2].x, bt.units[e2].y); bt.enemies_in_radius(x, y, rr, false).into_iter().any(|o| o != e2) }))) { out.push(with_turn(_b, a, "enemy_2050_smsha", "ChainBuff", true)); }
            out
        }
        "enemy_2052_smgia" => { // leaders.js 纠缠藤蔓: every (sp+1)th attack stuns; terrain damage leaves it 脆弱
            let s = ab.sk.get("StunAttack").cloned();
            let stun = s.as_ref().and_then(|x| x.get("bb")).and_then(|bb| bb.get("stun")).and_then(|v| v.as_f64()).filter(|v| *v != 0.0 && !v.is_nan()).unwrap_or(0.0);
            let (lim, sc) = (ab.t(&["Weak.weak[limit]"]).unwrap_or(0.0), ab.t(&["Weak.damage_scale"]).unwrap_or(1.0));
            vec![nth_attack_status(nth_of(s.as_ref()), "stun", stun, false), Ability { taken: ab_fn(move |c, bt, e2, _a| {
                if !(lim > 0.0) || !(c.amount > 0.0) || !c.info.as_ref().map(|d| d.borrow().tags.iter().any(|t| t == "terrain")).unwrap_or(false) { return false; }
                let mut bs = BuffSpec::new("ab:natureWeak"); bs.duration = Some(lim); bs.refresh = Some(Refresh::Replace); bs.visible = true; bs.mods = Some(vec![("dmgTakenMul".into(), sc)]);
                bt.add_buff(e2, bs); false
            }), ..Default::default() }]
        }
        "enemy_1539_reid" => { // leaders.js “复仇者”: ATK up below half; 重生 once (hp_ratio, invincible); Rush when unblocked with prey on its path
            let atk = ab.t(&["AtkUp.atk", "atkup.atk"]).unwrap_or(0.0);
            let rush = ab.sk.get("Rush").cloned();
            let (rd, rms) = (skb(rush.as_ref(), "duration", 0.0), skb(rush.as_ref(), "move_speed", 0.0));
            fn prey(bt: &mut Battle, e2: UId) -> Vec<UId> { let keys = path_keys_ahead(bt, e2); targets_near(bt, e2, 3.0).into_iter().filter(|&u| bt.units[u].ground && keys.contains(&(bt.units[u].tile_r * crate::sim::COLS + bt.units[u].tile_c))).collect() }
            let mut out = vec![low_hp_buff(ab.t(&["atkup.hp_ratio"]).unwrap_or(0.5), vec![("atkPct".into(), atk)], "ab:lowhp"),
                reborn_full(ab.t(&["Reborn.duration"]).unwrap_or(0.0), ab.t(&["Reborn.hp_ratio"]).unwrap_or(0.5), ab.t(&["Reborn.invincible"]).unwrap_or(0.0), None, None)];
            if let Some(a) = cd_skill(rush.as_ref(), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| {
                let mut bs = BuffSpec::new("ab:rush"); bs.duration = Some(rd); bs.refresh = Some(Refresh::Replace); bs.visible = true; bs.mods = Some(vec![("moveMul".into(), 1.0 + rms)]); bt.add_buff(e2, bs);
            }), false, Some(Rc::new(|bt: &mut Battle, e2: UId, _a: &Rc<Ability>| bt.units[e2].blocked_by.is_none() && !prey(bt, e2).is_empty()))) { out.push(a); }
            out
        }
        "enemy_1162_magmot" => { let mut v = tidmag(&ab); v.push(death_spawn(ts("DeathRattle.enemy_key"), 1.0)); v } // element.js 术师快艇
        "enemy_1321_wdarft" => { // fly.js 枯朽萃聚使徒: BornBugs spawns 3 枯朽之种
            cd_skill(ab.sk.get("BornBugs"), Rc::new(|bt: &mut Battle, e: UId, _a: &Rc<Ability>| { spawn_children(bt, e, "enemy_1269_nhfly", 3.0, ChildOpts::default()); }), false, None).into_iter().collect()
        }
        "enemy_1269_nhfly" => { // fly.js 枯朽之种: no attack; dives as a projectile on the nearest unit in range and bursts
            vec![Ability {
                spawn: spawn_fn(|bt, e, _a| { bt.units[e].eprofile.no_attack = true; }),
                tick: tick_fn(|bt, e, a, _dt| {
                    if a.getb("shot") || unbalanced_now(bt, e) { return; }
                    let rr = { let r = bt.units[e].base.range_radius; if r != 0.0 && !r.is_nan() { r } else { 1.0 } };
                    let mut l = targets_near(bt, e, rr);
                    let (ex, ey) = (bt.units[e].x, bt.units[e].y);
                    l.sort_by(|&p, &q| crate::sim::queries::js_chain(&[crate::detmath::hypot(bt.units[p].x - ex, bt.units[p].y - ey) - crate::detmath::hypot(bt.units[q].x - ex, bt.units[q].y - ey)]));
                    let target = match l.first() { Some(&t) => t, None => return };
                    let atk = bt.units[e].s().atk;
                    let mut bs = BuffSpec::new("ab:dive"); bs.flags = Some(Flags::of(&["noMove", "untargetable", "invulnerable", "unblockable"])); bt.add_buff(e, bs);
                    a.set("shot", true.into());
                    let shot = bt.add_projectile(crate::sim::projectiles::ProjSpec { from: e, from_xy: None, target, speed: SEED_SPEED, source: Some(e), hit_dead: true, visual: "arrow",
                        on_hit: Rc::new(move |b2: &mut Battle, hit: Option<UId>, x: f64, y: f64| {
                            b2.units[e].x = x; b2.units[e].y = y;
                            if let Some(h) = hit { hurt(b2, e, h, atk, "phys"); }
                            b2.kill(e, None);
                        }) });
                    // it rides its shot; a cleared shot (逻各斯 S3) kills it
                    bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                        if !b2.units[e].alive { return; }
                        match b2.projectiles.iter().find(|p| p.seq == shot).map(|p| (p.x, p.y)) { None => b2.kill(e, None), Some((x, y)) => { b2.units[e].x = x; b2.units[e].y = y; } }
                    }), 0.0, crate::sim::hooks::Owner::Unit(e), false);
                }), ..Default::default() }]
        }
        "enemy_10138_xdsnow" => { // leaders.js 雪孩子: displaced into a wall / high ground ⇒ hitWall.value true damage (sourceless)
            let v = ab.t(&["hitWall.value"]).unwrap_or(0.0);
            vec![unbalanced(Rc::new(move |bt: &mut Battle, e: UId, a: &Rc<Ability>, _x: f64| {
                let (dx, dy) = (bt.units[e].x - a.getn("lx"), bt.units[e].y - a.getn("ly"));
                let d = crate::detmath::hypot(dx, dy);
                if !(d > 0.0) { return; }
                let (r, c) = (crate::jsmath::round(bt.units[e].y + (dy / d) * 0.6) as i32, crate::jsmath::round(bt.units[e].x + (dx / d) * 0.6) as i32);
                if bt.grid.is_low(r, c) && bt.grid.ground_passable(r, c, false) { return; }
                if bt.units[e].alive && v > 0.0 { bt.deal_damage(None, e, crate::sim::attack::DmgOpts { amount: v, typ: "true".into(), can_dodge: Some(false), is_skill: true, tags: vec!["enemyAbility".into(), "wallHit".into()], ..Default::default() }); }
            }))]
        }
        "enemy_10054_cjhot" => { // dot.js 鼎沸: immune 停顿; every BAT s arts + burn on every ground unit in its range
            let iv = { let x = _b.units[_e].base.bat; if x != 0.0 && !x.is_nan() { x } else { 1.0 } };
            let rr = _b.units[_e].def.enemy().raw.get("stats").and_then(|x| x.get("rawRangeRadius")).and_then(|x| x.as_f64()).filter(|v| *v != 0.0 && !v.is_nan()).unwrap_or(1.6);
            let (sc, er) = (ab.t(&["aoe.atk_scale"]).unwrap_or(1.0), ab.t(&["aoe.ep_damage_ratio"]).unwrap_or(0.0));
            vec![
                Ability { spawn: spawn_fn(|bt, e, _a| { let abr = super::enemies::ab_of(bt, e); let mut im = abr.borrow().immune.clone().unwrap_or_default(); if !im.iter().any(|x| x == "sluggish") { im.push("sluggish".into()); } abr.borrow_mut().immune = Some(im); }), ..Default::default() },
                Ability { iv, tick: tick_fn(move |bt, e2, _a, _dt| {
                    let (x, y) = (bt.units[e2].x, bt.units[e2].y);
                    for u in area_allies(bt, e2, x, y, rr) {
                        if bt.units[u].is_flying() { continue; }
                        let atk = bt.units[e2].s().atk; hurt(bt, e2, u, atk * sc, "arts");
                        let atk = bt.units[e2].s().atk; elem(bt, e2, u, "burn", atk * er);
                    }
                }), ..Default::default() },
            ]
        }
        "enemy_10065_ftzlc" => { // element.js kitIgnitable: ignited by 灼藤 → an arts death blast
            let (sc, r) = (ab.t(&["boom.atk_scale"]).unwrap_or(0.0), 1.25);
            vec![Ability { sil: true, death: ab_fn(move |c, bt, e, _a| {
                if c.reason.as_deref() != Some("killed") { return false; }
                if !super::enemies::ab_of_opt(bt, e).map(|x| x.borrow().mem.get("ignited").and_then(|v| v.as_bool()).unwrap_or(false)).unwrap_or(false) { return false; }
                let atk = bt.units[e].s().atk;
                let (x, y) = (bt.units[e].x, bt.units[e].y);
                for u in area_allies(bt, e, x, y, r) { if bt.units[u].is_flying() { continue; } if sc > 0.0 { hurt(bt, e, u, atk * sc, "arts"); } }
                false
            }), ..Default::default() }]
        }
        "enemy_10045_parrot" => { // special.js kitParrot: 近地悬浮; sprints when first hit; stun / sleep / 缚地 grounds it (unblockable) for Stun.duration
            let down = ab.t(&["Stun.duration"]).unwrap_or(0.0);
            let (rd, rms) = (ab.t(&["M0SpeedUp.duration"]).unwrap_or(0.0), ab.t(&["M0SpeedUp.move_speed"]).unwrap_or(1.0));
            fn set_float(bt: &mut Battle, e: UId, on: bool) { if on { let mut bs = BuffSpec::new("ab:float"); bs.flags = Some(Flags::of(&["unblockable", "float", "noDisplace"])); bs.persist = true; bt.add_buff(e, bs); } else { bt.remove_buff_key(e, "ab:float"); } }
            vec![
                Ability { spawn: spawn_fn(|bt, e, _a| set_float(bt, e, true)), ..Default::default() },
                Ability {
                    taken: ab_fn(move |_c, bt, e, a| {
                        if a.getb("ran") || a.getb("down") { return false; }
                        a.set("ran", true.into());
                        let mut bs = BuffSpec::new("ab:parrotRun"); bs.duration = Some(rd); bs.mods = Some(vec![("moveMul".into(), rms)]); bt.add_buff(e, bs);
                        false
                    }),
                    status: ab_fn(move |c, bt, e, a| {
                        let st = c.status.clone().unwrap_or_default();
                        if st == "freeze" { a.set("chill", true.into()); return false; }
                        if a.getb("down") || !(st == "stun" || st == "sleep" || st == "groundbind") { return false; }
                        a.set("down", true.into());
                        set_float(bt, e, false);
                        bt.remove_buff_key(e, "ab:parrotRun");
                        let mut bs = BuffSpec::new("ab:parrotDown"); bs.flags = Some(Flags::of(&["unblockable"])); bs.persist = true; bt.add_buff(e, bs);
                        if down > 0.0 { bt.apply_status(e, "stun", crate::sim::status::StatusOpts { duration: Some(down), ..Default::default() }); }
                        false
                    }),
                    tick: tick_fn(|bt, e, a, _dt| {
                        if a.getb("chill") && !bt.units[e].s().flags.has("freeze") { a.set("chill", false.into()); bt.apply_status(e, "stun", crate::sim::status::StatusOpts { duration: Some(0.05), ..Default::default() }); }
                        let f = bt.units[e].s().flags;
                        if a.getb("down") && !f.has("stun") && !f.has("groundbind") {
                            a.set("down", false.into());
                            bt.remove_buff_key(e, "ab:parrotDown");
                            bt.remove_buff_key(e, "ab:parrotRun");
                            set_float(bt, e, true);
                        }
                    }),
                    ..Default::default() },
            ]
        }
        "enemy_9008_acbunn" => { // invisible.js kitBoneSpike: stealth; 索敌不受阻挡; no air targets; while stealthed it hits 3 targets
            vec![stealth(), Ability {
                spawn: spawn_fn(|bt, e, _a| { bt.units[e].eprofile.block_free = true; bt.units[e].mem.insert("_canTarget".into(), "noFly".into()); }),
                before: ab_fn(|c, bt, e, _a| {
                    if !bt.enemy_stealthed(e) { return false; }
                    let r = bt.units[e].base.range_radius + crate::sim::ALLY_COLLIDER_RADIUS;
                    let l: Vec<UId> = targets_near(bt, e, r).into_iter().filter(|&u| !bt.units[u].is_flying()).collect();
                    let l = by_priority(bt, e, l);
                    if !l.is_empty() { c.targets = l.into_iter().take(ACBUNN_TARGETS).collect(); }
                    false
                }), ..Default::default() }]
        }
        "enemy_9038_achest" => vec![Ability { spawn: spawn_fn(|bt, e, _a| { // regulation.js kitAchest: no attack, never moves
            bt.units[e].eprofile.no_attack = true;
            let mut bs = BuffSpec::new("reg:hostage"); bs.persist = true; bs.flags = Some(Flags::of(&["noMove"])); bt.add_buff(e, bs);
        }), ..Default::default() }],
        "enemy_1040_bombd" => { // fly.js kitBombd: no normal attack; ONE bomb (target + its 8 tiles), then ×move_speed; a stun before the release re-arms it
            const BOMBD_RELEASE: f64 = 8.0 / 30.0; const BOMBD_POST_DELAY: f64 = 0.667;
            let s = ab.sk.get("boomb").cloned();
            let ms = s.as_ref().and_then(|x| x.get("bb")).and_then(|bb| bb.get("move_speed")).and_then(|v| v.as_f64()).filter(|v| *v != 0.0 && !v.is_nan()).unwrap_or(0.0);
            let cd = s.as_ref().map(|x| super::kits::num(x.get("cd"), 1.0)).unwrap_or(1.0);
            let reach = |bt: &Battle, e: UId| { let r = bt.units[e].base.range_radius; if r != 0.0 && !r.is_nan() { r } else { 2.0 } };
            type Pending = Rc<RefCell<Option<(Rc<Ability>, crate::sim::hooks::SchedRef)>>>;
            let pending: Pending = Default::default();
            let interrupt: Rc<dyn Fn(&mut Battle, UId)> = { let p = pending.clone(); Rc::new(move |bt: &mut Battle, e: UId| {
                let (a, rel) = match p.borrow_mut().take() { Some(x) => x, None => return };
                rel.borrow_mut().cancelled = true;
                bt.units[e].pause_until = bt.time;
                a.set("left", crate::jsmath::max(bt.dt, cd).into());
            }) };
            let finish = move |bt: &mut Battle, e: UId| {
                if !bt.units[e].alive { return; }
                bt.units[e].pause_until = bt.time;
                if ms > 0.0 { let mut bs = BuffSpec::new("ab:bombRun"); bs.mods = Some(vec![("moveMul".into(), ms)]); bs.persist = true; bt.add_buff(e, bs); }
            };
            let (p1, p2, i1, i2) = (pending.clone(), pending.clone(), interrupt.clone(), interrupt.clone());
            let mut out = vec![Ability {
                spawn: spawn_fn(|bt, e, _a| { bt.units[e].eprofile.no_attack = true; }),
                tick: tick_fn(move |bt, e, _a, _dt| { if p1.borrow().is_some() && bt.units[e].s().flags.has("stun") { i1(bt, e); } }),
                ..Default::default() }];
            if let Some(a) = cd_skill(s.as_ref(), Rc::new(move |bt: &mut Battle, e: UId, a: &Rc<Ability>| {
                let r = reach(bt, e);
                let l = targets_near(bt, e, r); let l = by_priority(bt, e, l);
                let t = match l.first() { Some(&t) => t, None => return };
                a.set("left", 1e300.into()); // 仅能触发一次 (a.cd = a.left = Infinity)
                let pu = crate::jsmath::max(bt.units[e].pause_until, bt.time + BOMBD_RELEASE + 10.0 + BOMBD_POST_DELAY);
                bt.units[e].pause_until = pu;
                let flags = Rc::new(std::cell::Cell::new((false, false))); // (landed, waited)
                let (p3, i3, f1) = (p2.clone(), i2.clone(), flags.clone());
                let rel = bt.after(BOMBD_RELEASE, Rc::new(move |b2: &mut Battle, _h: &crate::sim::hooks::SchedRef| {
                    if p3.borrow().is_some() && b2.units[e].alive && b2.units[e].s().flags.has("stun") { i3(b2, e); return; }
                    *p3.borrow_mut() = None;
                    if !b2.units[e].alive { return; }
                    let atk = b2.units[e].s().atk;
                    super::enemies::set_form(b2, e, "bombed");
                    let f2 = f1.clone(); let f3 = f1.clone();
                    b2.add_projectile(crate::sim::projectiles::ProjSpec { from: e, from_xy: None, target: t, speed: crate::sim::projectiles::speed_of("droneBomb"), source: Some(e), hit_dead: true, visual: "droneBomb",
                        on_hit: Rc::new(move |b3: &mut Battle, tg: Option<UId>, x: f64, y: f64| {
                            let (r, c) = match tg { Some(t) => (b3.units[t].tile_r, b3.units[t].tile_c), None => (crate::jsmath::round(y) as i32, crate::jsmath::round(x) as i32) };
                            if let Some(t) = tg { hurt(b3, e, t, atk, "phys"); }
                            for u in area_allies_in_tiles(b3, e, r, c, false, 1) { if Some(u) != tg { hurt_with(b3, e, u, atk, "phys", false, &["splash"]); } }
                            let (_l, w) = f2.get(); f2.set((true, w)); if w { finish(b3, e); }
                        }) });
                    b2.after(BOMBD_POST_DELAY, Rc::new(move |b3: &mut Battle, _h: &crate::sim::hooks::SchedRef| { let (l, _w) = f3.get(); f3.set((l, true)); if l { finish(b3, e); } }), crate::sim::hooks::Owner::Unit(e), false);
                }), crate::sim::hooks::Owner::Unit(e), false);
                *p2.borrow_mut() = Some((a.clone(), rel));
            }), false, Some(Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| { let r = reach(bt, e); !targets_near(bt, e, r).is_empty() }))) { out.push(a); }
            out
        }
        "enemy_1427_lrnazg" => { // special.js kitNazg: its attack hits everyone around it (+ allies on infection tiles while it stands on one)
            let rr = _b.units[_e].def.enemy().raw.get("stats").and_then(|x| x.get("rawRangeRadius")).and_then(|x| x.as_f64()).filter(|v| *v != 0.0 && !v.is_nan())
                .unwrap_or_else(|| { let r = _b.units[_e].base.range_radius; if r != 0.0 && !r.is_nan() { r } else { 1.3 } });
            vec![Ability { before: ab_fn(move |c, bt, e2, _a| {
                let mut l = targets_near(bt, e2, rr);
                if on_terrain(bt, e2, "infection") { for u in allies_all(bt) { if !l.contains(&u) && on_terrain(bt, u, "infection") && bt.can_target_ally(e2, u, true) { l.push(u); } } }
                if !l.is_empty() { c.targets = by_priority(bt, e2, l); }
                false
            }), ..Default::default() }]
        }
        "enemy_10162_mnctpt" => { // special.js 自制投石机: 索敌不受阻挡; each attack is a volley of `times` stones hit_interval apart, each splashing 1.5
            let n = crate::jsmath::max(1.0, bounded_count(ab.t.get("Attack.attack@times"), 100.0, 1.0).floor()) as usize;
            let interval = ab.t(&["Attack.attack@hit_interval"]).unwrap_or(0.3);
            let (pr, bound) = (ab.t(&["Attack.attack@projectile_range"]).unwrap_or(0.5), ab.t(&["Attack.attack@offset_bound"]).unwrap_or(3.0));
            type Aim = Rc<RefCell<(Option<UId>, f64, f64)>>;
            let aim: Rc<RefCell<Option<Aim>>> = Default::default();
            let a2 = aim.clone();
            fn splash(bt: &mut Battle, e: UId, x: f64, y: f64, r: f64, skip: Option<UId>) {
                if !(r > 0.0) { return; }
                for u in area_allies(bt, e, x, y, r) { if Some(u) == skip { continue; } let atk = bt.units[e].s().atk; bt.deal_damage(Some(e), u, crate::sim::attack::DmgOpts { amount: atk, typ: "phys".into(), is_attack: true, is_splash: true, tags: vec!["catapult:stone".into()], ..Default::default() }); }
            }
            // (12-20 dev) one stone launch: a 'lob' projectile (speed 8) — the impact (catapultImpact) where it lands
            fn impact(bt: &mut Battle, e: UId, aim: &Aim, x: f64, y: f64, radius: f64, in_play: bool) {
                if in_play { splash(bt, e, x, y, radius, None); return; }
                let t = aim.borrow().0.filter(|&t| bt.units[t].alive);
                let mut skip = None;
                if let Some(t) = t { if bt.can_target_ally(e, t, true) { let atk = bt.units[e].s().atk; bt.deal_damage(Some(e), t, crate::sim::attack::DmgOpts { amount: atk, typ: "phys".into(), is_attack: true, tags: vec!["catapult:stone".into()], ..Default::default() }); skip = Some(t); } }
                splash(bt, e, x, y, radius, skip);
            }
            fn stone(bt: &mut Battle, e: UId, aim: &Aim, radius: f64, in_play: bool, bound: f64) {
                let (t, mut x, mut y) = *aim.borrow();
                let t = t.filter(|&t| bt.units[t].alive);
                if in_play {
                    if let Some(t) = t { x = bt.units[t].x; y = bt.units[t].y; let mut a = aim.borrow_mut(); a.1 = x; a.2 = y; }
                    let span = if bound > 0.0 { bound } else { 0.0 };
                    x += (bt.rng.next() * 2.0 - 1.0) * span; y += (bt.rng.next() * 2.0 - 1.0) * span;
                } else if let Some(t) = t { x = bt.units[t].x; y = bt.units[t].y; let mut a = aim.borrow_mut(); a.1 = x; a.2 = y; }
                let a2 = aim.clone();
                let on_hit: crate::sim::projectiles::ProjHit = Rc::new(move |b2: &mut Battle, _t: Option<UId>, hx: f64, hy: f64| impact(b2, e, &a2, hx, hy, radius, in_play));
                let from = (bt.units[e].x, bt.units[e].y);
                match t.filter(|_| !in_play) {
                    Some(t) => { bt.add_projectile(crate::sim::projectiles::ProjSpec { from: e, target: t, speed: 8.0, source: Some(e), hit_dead: true, on_hit, from_xy: Some(from), visual: "lob" }); }
                    None => { bt.add_point_projectile(e, (x, y), 8.0, Some(e), "lob", on_hit); }
                }
            }
            vec![Ability {
                // (0.4.1 also sets profile.shot = 'lob': the 'atk' event's kind, display only)
                spawn: spawn_fn(|bt, e, _a| { bt.units[e].eprofile.block_free = true; bt.units[e].mem.insert("_deferHit".into(), true.into()); }),
                before: ab_fn(move |c, bt, e, _a| {
                    match c.targets.first().copied() {
                        Some(t) => { *aim.borrow_mut() = Some(Rc::new(RefCell::new((Some(t), bt.units[t].x, bt.units[t].y)))); }
                        None => { if aim.borrow().is_none() { let (x, y) = (bt.units[e].x, bt.units[e].y); *aim.borrow_mut() = Some(Rc::new(RefCell::new((None, x, y)))); } }
                    }
                    false
                }),
                attack: ab_fn(move |_c, bt, e, _a| {
                    let a = match a2.borrow().clone() { Some(a) => a, None => { let (x, y) = (bt.units[e].x, bt.units[e].y); Rc::new(RefCell::new((None, x, y))) } };
                    let in_play = bt.units[e].buffs.iter().any(|b| b.borrow().key == "inPlay");
                    let radius = if in_play { pr } else { 1.5 };
                    for i in 0..n {
                        if i == 0 || !(interval > 0.0) { stone(bt, e, &a, radius, in_play, bound); }
                        else { let a3 = a.clone(); bt.after(interval * i as f64, Rc::new(move |b2: &mut Battle, _h: &crate::sim::hooks::SchedRef| stone(b2, e, &a3, radius, in_play, bound)), crate::sim::hooks::Owner::None, false); }
                    }
                    false
                }),
                ..Default::default() }]
        }
        "enemy_1302_ymtro_2" => vec![block_weight(4.0), passenger_bus(&ab, false)], // special.js “越长尘”
        "enemy_10159_mntrjn" => vec![unblockable(), passenger_bus(&ab, true)],      // special.js 伊利昂的木驮兽
        "enemy_10081_mpplai" => { // leaders.js kitTranslator 转译基底·α: every hit is cancelled; the 4th phys / 4th arts hit (or a block) picks a form after 2 s
            const CHANGE: f64 = 2.0;
            const IMMUNE: [&str; 6] = ["stun", "sleep", "cold", "freeze", "levitate", "fear"];
            let tv = |k: &str| ab.t(&[k]).unwrap_or(0.0);
            let dms = { let m = _b.units[_e].def.enemy().move_speed; if m != 0.0 && !m.is_nan() { m } else { 1.0 } };
            let bat = { let x = _b.units[_e].base.bat; if x != 0.0 && !x.is_nan() { x } else { 1.0 } };
            let form_mods = |pre: &str| -> Mods { vec![("hpFlat".into(), tv(&format!("{}.max_hp", pre))), ("atkFlat".into(), tv(&format!("{}.atk", pre))), ("defFlat".into(), tv(&format!("{}.def", pre))),
                ("resFlat".into(), tv(&format!("{}.magic_resistance", pre))), ("moveMul".into(), crate::jsmath::max(0.0, 1.0 + tv(&format!("{}.move_speed", pre)) / dms)),
                ("batPct".into(), tv(&format!("{}.base_attack_time", pre)) / bat), ("massFlat".into(), tv(&format!("{}.mass_level", pre)))] };
            let (m_fu, m_sh, m_yo) = (form_mods("Mode_Fuchou_Passive"), form_mods("Mode_Shushi_Passive"), form_mods("Mode_Youling_Passive"));
            let (pmax, amax, anger_atk) = ({ let v = tv("Passive.phy_max_count"); if v != 0.0 { v } else { 4.0 } }, { let v = tv("Passive.magic_max_count"); if v != 0.0 { v } else { 4.0 } }, tv("Mode_Fuchou_Anger.atk"));
            #[derive(Default)] struct P { phys: f64, arts: f64, form: Option<&'static str>, done: bool, anger: bool }
            let st: Rc<RefCell<P>> = Default::default();
            let finish: Rc<dyn Fn(&mut Battle, UId)> = { let st = st.clone(); Rc::new(move |bt: &mut Battle, e2: UId| {
                let form = { let p = st.borrow(); if !bt.units[e2].alive || p.done { return; } p.form.unwrap() };
                st.borrow_mut().done = true;
                bt.remove_buff_key(e2, "ab:origin");
                super::enemies::ab_of(bt, e2).borrow_mut().immune = None;
                let mods = match form { "fuchou" => m_fu.clone(), "shushi" => m_sh.clone(), _ => m_yo.clone() };
                let mut bs = BuffSpec::new("ab:form"); bs.persist = true; bs.visible = true; bs.mods = Some(mods); if form == "youling" { bs.flags = Some(Flags::of(&["unblockable"])); }
                bt.add_buff(e2, bs);
                if form != "youling" {
                    let melee = form == "fuchou";
                    let ep = &mut bt.units[e2].eprofile; ep.no_attack = false; ep.dmg_type = Some(if melee { "phys" } else { "arts" }.into()); ep.max_targets = if melee { 1.0 } else { 2.0 };
                    bt.units[e2].mem.insert("_profileMelee".into(), melee.into());
                    bt.units[e2].atk_cd = 0.0;
                }
                bt.units[e2].route.pts = None;
            }) };
            let change: Rc<dyn Fn(&mut Battle, UId, &'static str)> = { let st = st.clone(); Rc::new(move |bt: &mut Battle, e2: UId, form: &'static str| {
                if st.borrow().form.is_some() || !bt.units[e2].alive { return; }
                st.borrow_mut().form = Some(form);
                let f2 = finish.clone();
                let mut bs = BuffSpec::new("ab:change"); bs.duration = Some(CHANGE); bs.persist = true; bs.flags = Some(Flags::of(&["noMove"]));
                bs.on_expire = Some(Rc::new(move |b3: &mut Battle, _u: UId, _bf: &BuffRef, _dt: f64| f2(b3, e2)));
                bt.add_buff(e2, bs);
                super::enemies::set_form(bt, e2, &format!("translator_{}", form));
            }) };
            let (s1, s2, s3, s4, c1, c2) = (st.clone(), st.clone(), st.clone(), st.clone(), change.clone(), change.clone());
            vec![Ability {
                spawn: spawn_fn(|bt, e2, _a| {
                    let mut bs = BuffSpec::new("ab:origin"); bs.persist = true; bs.flags = Some(Flags::of(&["noDisplace"])); bt.add_buff(e2, bs);
                    super::enemies::ab_of(bt, e2).borrow_mut().immune = Some(IMMUNE.iter().map(|x| x.to_string()).collect());
                }),
                hit_in: ab_fn(move |c, bt, e2, _a| {
                    if s1.borrow().done { return false; }
                    let src = c.source.or(c.credit);
                    let ty = c.info.as_ref().map(|d| d.borrow().typ.clone()).unwrap_or_default();
                    if s1.borrow().form.is_none() && src.map(|x| bt.units[x].side == Side::Ally).unwrap_or(false) {
                        if ty == "phys" { let n = { let mut p = s1.borrow_mut(); p.phys += 1.0; p.phys }; if n >= pmax { c1(bt, e2, "fuchou"); } }
                        else if ty == "arts" { let n = { let mut p = s1.borrow_mut(); p.arts += 1.0; p.arts }; if n >= amax { c1(bt, e2, "shushi"); } }
                    }
                    if let Some(d) = &c.info { d.borrow_mut().cancel = true; }
                    false
                }),
                killed: ab_fn(move |_c, bt, e2, _a| { if s2.borrow().done { return false; } bt.units[e2].hp = crate::jsmath::max(1.0, bt.units[e2].hp); true }),
                blocked: ab_fn(move |_c, bt, e2, _a| { c2(bt, e2, "youling"); let _ = &s3; false }),
                tick: tick_fn(move |bt, e2, _a, _dt| {
                    { let p = s4.borrow(); if p.form != Some("fuchou") || !p.done { return; } }
                    let on = bt.units[e2].hp_ratio() < 0.5;
                    if on == s4.borrow().anger { return; }
                    s4.borrow_mut().anger = on;
                    if on { let mut bs = BuffSpec::new("ab:anger"); bs.persist = true; bs.visible = true; bs.mods = Some(vec![("atkPct".into(), anger_atk)]); bt.add_buff(e2, bs); }
                    else { bt.remove_buff_key(e2, "ab:anger"); }
                }),
                ..Default::default() }]
        }
        "enemy_1513_dekght" => { // leaders.js 腐败骑士: plus-shaped hits; ChargeAttack on its blocker (the swing's turn); rage when 凋零骑士 dies
            let s = ab.sk.get("ChargeAttack").cloned();
            let dur = skb(s.as_ref(), "duration", 0.0);
            let sc = s.as_ref().and_then(|x| x.get("bb")).and_then(|bb| bb.get("dekght[aoe].atk_scale").or(bb.get("atk_scale"))).and_then(|v| v.as_f64()).unwrap_or(1.0);
            let mut out = vec![dekght_partner(&ab), Ability { before: ab_fn(|c, bt, e2, _a| {
                if let Some(&t) = c.targets.first() { let (r, cc) = (bt.units[t].tile_r, bt.units[t].tile_c); for u in area_allies_in_tiles(bt, e2, r, cc, true, 1) { if !c.targets.contains(&u) { c.targets.push(u); } } }
                false
            }), ..Default::default() }];
            if let Some(a) = cd_skill(s.as_ref(), Rc::new(move |bt: &mut Battle, e2: UId, _a: &Rc<Ability>| {
                let t = match bt.units[e2].blocked_by { Some(t) => t, None => return };
                let (r, cc) = (bt.units[t].tile_r, bt.units[t].tile_c);
                let mut bs = BuffSpec::new("ab:charging"); bs.duration = Some(dur); bs.visible = true; bs.flags = Some(Flags::of(&["disarm"])); bt.add_buff(e2, bs);
                // (12-20 dev) a stun / freeze / 浮空 / sleep during the charge interrupts it at once
                let done = Rc::new(std::cell::Cell::new(false));
                let hook: Rc<RefCell<Option<crate::sim::hooks::HookRef>>> = Default::default();
                let timer: Rc<RefCell<Option<crate::sim::hooks::SchedRef>>> = Default::default();
                let finish = { let (d, h) = (done.clone(), hook.clone()); Rc::new(move |b2: &mut Battle| -> bool { if d.get() { return false; } d.set(true); if let Some(x) = h.borrow_mut().take() { b2.off_handle(&x); } true }) };
                let (f1, t1) = (finish.clone(), timer.clone());
                let hk = bt.on("statusApplied", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.target != Some(e2) { return; }
                    if matches!(c.status.as_deref(), Some("stun") | Some("freeze") | Some("levitate") | Some("sleep")) {
                        if !f1(b2) { return; }
                        if let Some(t) = t1.borrow().as_ref() { t.borrow_mut().cancelled = true; }
                        b2.remove_buff_key(e2, "ab:charging");
                    }
                }), 0.0, crate::sim::hooks::Owner::Unit(e2), false);
                *hook.borrow_mut() = Some(hk);
                let f2 = finish.clone();
                let tm = bt.after(dur, Rc::new(move |b2: &mut Battle, _h: &crate::sim::hooks::SchedRef| {
                    if !f2(b2) { return; }
                    { let f = b2.units[e2].s().flags; if !b2.units[e2].alive || f.has("stun") || f.has("freeze") || f.has("levitate") || f.has("sleep") { return; } }
                    for u in area_allies_in_tiles(b2, e2, r, cc, true, 1) { let atk = b2.units[e2].s().atk; hurt(b2, e2, u, atk * sc, "phys"); }
                }), crate::sim::hooks::Owner::Unit(e2), false);
                *timer.borrow_mut() = Some(tm);
            }), false, Some(Rc::new(|bt: &mut Battle, e2: UId, _a: &Rc<Ability>| bt.units[e2].blocked_by.map(|k| bt.units[k].alive).unwrap_or(false)))) { out.push(with_turn(_b, a, "enemy_1513_dekght", "ChargeAttack", false)); }
            out
        }
        "enemy_1517_xi" => { // leaders.js kitXi “自在”: arts cross on the nearest unit; 破桎而出 barrier blast; KO ⇒ form 2 (ATK up, double hits, 2 crosses)
            let (cross, sb, sb2) = (ab.sk.get("CrossAttack").cloned(), ab.sk.get("ShieldBurst").cloned(), ab.sk.get("ShieldBurstReborn").cloned());
            let form2 = Rc::new(std::cell::Cell::new(false));
            let csc = skb(cross.as_ref(), "atk_scale", 1.0);
            fn burst(s: Option<Value>) -> AbUnitFn {
                let (dur, r, dynv, sc) = (skb(s.as_ref(), "duration", 0.0), skb(s.as_ref(), "range_radius", 0.0), skb(s.as_ref(), "dynamic", 0.0), skb(s.as_ref(), "atk_scale", 0.0));
                Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| {
                    let mut bs = BuffSpec::new("ab:xiShield"); bs.duration = Some(dur); bs.shield = Some(dynv); bs.visible = true;
                    bs.on_expire = Some(Rc::new(move |b2: &mut Battle, _u: UId, _bf: &BuffRef, _dt: f64| {
                        if !b2.units[e].alive { return; }
                        let (x, y) = (b2.units[e].x, b2.units[e].y);
                        for u in area_allies(b2, e, x, y, r) { let atk = b2.units[e].s().atk; hurt(b2, e, u, atk * sc, "arts"); }
                    }));
                    bt.add_buff(e, bs);
                })
            }
            let (f1, f2, f3, f4, f5) = (form2.clone(), form2.clone(), form2.clone(), form2.clone(), form2.clone());
            let ratk = ab.t(&["reborn.atk"]).unwrap_or(0.0);
            let mut out = vec![reborn_all(ab.t(&["reborn.duration"]).unwrap_or(0.0), 1.0, ab.t(&["reborn.invincible"]).unwrap_or(0.0), true,
                Some(Rc::new(|bt: &mut Battle, e: UId| { bt.remove_buff_key(e, "ab:xiShield"); })),
                Some(Rc::new(move |bt: &mut Battle, e: UId| {
                    f1.set(true);
                    let mut bs = BuffSpec::new("ab:xiReborn"); bs.persist = true; bs.visible = true; bs.mods = Some(vec![("atkPct".into(), ratk)]); bt.add_buff(e, bs);
                    if let Some(abx) = super::enemies::ab_of_opt(bt, e) { let l = abx.borrow().list.clone(); for a in l { if a.st.borrow().get("tag").and_then(|x| x.as_str()) == Some("xiS2") { a.set("left", a.icd.into()); } } }
                })))];
            if let Some(a) = cd_skill(sb.as_ref(), burst(sb.clone()), false, Some(Rc::new(move |_bt: &mut Battle, _e: UId, _a: &Rc<Ability>| !f2.get()))) { out.push(with_turn(_b, a, "enemy_1517_xi", "ShieldBurst", false)); }
            if sb2.is_some() { if let Some(a) = cd_skill(sb2.as_ref(), burst(sb2.clone()), false, Some(Rc::new(move |_bt: &mut Battle, _e: UId, _a: &Rc<Ability>| f3.get()))) { a.set("tag", "xiS2".into()); out.push(with_turn(_b, a, "enemy_1517_xi", "ShieldBurstReborn", false)); } }
            out.push(Ability { dealt: ab_fn(move |c, bt, e, _a| {
                if !f4.get() { return false; }
                let t = match c.target { Some(t) if bt.units[t].alive => t, _ => return false };
                let ty = c.info.as_ref().map(|d| d.borrow().typ.clone()).unwrap_or_else(|| "phys".into());
                let atk = bt.units[e].s().atk;
                bt.deal_damage(Some(e), t, crate::sim::attack::DmgOpts { amount: atk, typ: ty, can_dodge: Some(true), tags: vec!["enemyAbility".into(), "secondHit".into()], ..Default::default() });
                false
            }), ..Default::default() });
            fn cross_at(bt: &mut Battle, e: UId, t: UId, sc: f64) {
                let (r0, c0) = (bt.units[t].tile_r, bt.units[t].tile_c);
                for u in area_allies_in_tiles(bt, e, r0, c0, true, 2) { if bt.units[u].tile_r == r0 || bt.units[u].tile_c == c0 { let atk = bt.units[e].s().atk; hurt(bt, e, u, atk * sc, "arts"); } }
            }
            if let Some(a) = cd_skill(cross.as_ref(), Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| {
                let l = all_targets(bt, e);
                let (ex, ey) = (bt.units[e].x, bt.units[e].y);
                let l = sort_by_then_aggro(bt, l, move |b3, p, q| crate::detmath::hypot(b3.units[p].x - ex, b3.units[p].y - ey) - crate::detmath::hypot(b3.units[q].x - ex, b3.units[q].y - ey));
                if l.is_empty() { return; }
                cross_at(bt, e, l[0], csc);
                if f5.get() && l.len() > 1 { cross_at(bt, e, *l.last().unwrap(), csc); }
            }), false, Some(Rc::new(|bt: &mut Battle, e: UId, _a: &Rc<Ability>| !all_targets(bt, e).is_empty()))) { out.push(with_turn(_b, a, "enemy_1517_xi", "CrossAttack", true)); }
            out
        }
        "enemy_9006_actoxi" => { // 假想敌：蚀裂: killed → a poison cloud lobbed onto its killer (sourceless zone)
            let (r, life, iv, sc) = (ab.t(&["1.projectile_range"]).unwrap_or(0.8), ab.t(&["1.projectile_life_time"]).unwrap_or(0.0), ab.t(&["1.interval"]).unwrap_or(1.0), ab.t(&["1.damage_atk_scale"]).unwrap_or(0.0));
            vec![Ability { sil: true, death: ab_fn(move |c, bt, e, _a| {
                if c.reason.as_deref() != Some("killed") { return false; }
                let k = c.killer.filter(|&k| bt.units[k].side == Side::Ally && bt.units[k].alive);
                let atk = bt.units[e].s().atk;
                let cloud = move |b2: &mut Battle, x: f64, y: f64| dmg_zone(b2, None, x, y, r, life, iv, atk * sc, "arts", "poison");
                match k {
                    Some(k) => { bt.add_projectile(crate::sim::projectiles::ProjSpec { from: e, from_xy: None, target: k, speed: 8.0, source: None, hit_dead: true, visual: "lob",
                        on_hit: Rc::new(move |b2: &mut Battle, _t: Option<UId>, x: f64, y: f64| { let (kx, ky) = (b2.units[k].x, b2.units[k].y); cloud(b2, if x.is_nan() { kx } else { x }, if y.is_nan() { ky } else { y }); }) }); }
                    None => { let (x, y) = (bt.units[e].x, bt.units[e].y); cloud(bt, x, y); }
                }
                false
            }), ..Default::default() }]
        }
        "enemy_10001_trslim" => { // 简饲源石虫: below half HP runs (faster, unblockable block_free_time s)
            let s = ab.sk.get("StartRun").cloned();
            let (dur, ms) = (skb(s.as_ref(), "block_free_time", 0.0), skb(s.as_ref(), "move_speed", 0.0));
            cd_skill(s.as_ref(), Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| {
                let mut bs = BuffSpec::new("ab:run"); bs.duration = Some(dur); bs.mods = Some(vec![("moveMul".into(), 1.0 + ms)]); bs.flags = Some(Flags::of(&["unblockable"])); bs.visible = true;
                bt.add_buff(e, bs);
            }), true, Some(Rc::new(|bt: &mut Battle, e: UId, _a: &Rc<Ability>| bt.units[e].hp_ratio() < 0.5))).into_iter().collect()
        }
        "enemy_1042_frostd" => vec![ally_aura(ab.t(&["defup.range_radius"]).unwrap_or(2.5), "ab:frost", vec![("aspd".into(), ab.t(&["atkSpeedDown.attack_speed"]).unwrap_or(0.0) * 100.0)])],
        "enemy_1355_mrfly" | "enemy_1355_mrfly_2" => { let r = _b.units[_e].base.range_radius; vec![enemy_aura(if r != 0.0 && !r.is_nan() { r } else { 2.5 }, "ab:mrfly", vec![("resFlat".into(), ab.t(&["magdef_add.magic_resistance"]).unwrap_or(0.0))])] }
        "enemy_1402_tgshd_2" => vec![expose_on_hit(&ab)],
        "enemy_9011_acrefr" => vec![refraction(ab.t(&["Refracting.magic_resistance"]).unwrap_or(0.0), ab.t(&["Refracting.max_hp"]).unwrap_or(0.0))],
        "enemy_1045_hammer" | "enemy_1045_hammer_2" => { let s = ab.sk.get("stuncombat"); vec![nth_attack_status(nth_of(s), "stun", s.map(|x| super::kits::num(x["bb"].get("stun"), 0.0)).unwrap_or(0.0), true)] }
        "enemy_1072_dlancer" => vec![rush(&ab)],
        "enemy_1148_dssbr" | "enemy_1148_dssbr_2" => vec![ep("neural", ab.t(&["epdamage.attack@ep_damage_ratio"]).unwrap_or(0.0))],
        "enemy_1305_mhslim" | "enemy_1305_mhslim_2" => vec![ep("burn", ab.t(&["EpDamage.attack@ep_damage_ratio"]).unwrap_or(0.0))],
        "enemy_1525_blkswb" => mace(_b, &ab),
        "enemy_1535_wlfmster" => wolf_lord(_b, &ab),
        "enemy_10229_agactr_2" => agactr(&ab), // SH_DEV_FIXES=bountyfoes only (dev_has_kit)
        "enemy_1138_tumor" => tumor(&ab), // SH_DEV_FIXES=tumor only (dev_has_kit)
        k => todo!("enemy kit {}", k),
    }
}
/// leaders.js segDist(px, py, ax, ay, bx, by): distance from p to the segment a–b
fn seg_dist(px: f64, py: f64, ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let (dx, dy) = (bx - ax, by - ay); let l = dx * dx + dy * dy;
    let t = if l > 0.0 { crate::jsmath::max(0.0, crate::jsmath::min(1.0, ((px - ax) * dx + (py - ay) * dy) / l)) } else { 0.0 };
    crate::sim::detmath::hypot(px - (ax + t * dx), py - (ay + t * dy))
}
/// targeting.js areaSelectable(src, a): auraSelectable + no 起飞 ally for a ground src
fn area_selectable(b: &mut Battle, src: UId, a: UId) -> bool { aura_selectable(b, a) && !(b.units[a].s().flags.has("liftoff") && b.evades_ground(Some(src), a)) }
/// helpers.js auraAllies(b, src, x, y, r): the allies within r a buff aura of `src` takes (auraSelectable)
fn aura_allies(b: &mut Battle, x: f64, y: f64, r: f64) -> Vec<UId> { let l = b.allies_in_radius(x, y, r, None, false); l.into_iter().filter(|&a| aura_selectable(b, a)).collect() }
/// leaders.js doubleHit(on, extra): a second normal hit on the same target (same type, defIgnorePct from `pen`)
fn double_hit(on: Rc<dyn Fn() -> bool>, pen: Option<Rc<dyn Fn(&Battle, Option<UId>, UId) -> f64>>) -> Ability {
    Ability { dealt: ab_fn(move |c, bt, e, _a| {
        if !on() { return false; }
        let t = match c.target { Some(t) if bt.units[t].alive => t, _ => return false };
        let atk = bt.units[e].s().atk;
        let ty = c.info.as_ref().map(|d| d.borrow().typ.clone()).unwrap_or_else(|| "phys".into());
        let dip = pen.as_ref().map(|f| f(bt, c.target, e)).unwrap_or(0.0);
        bt.deal_damage(Some(e), t, crate::sim::attack::DmgOpts { amount: atk, typ: ty, can_dodge: Some(true), tags: vec!["enemyAbility".into(), "secondHit".into()], def_ignore_pct: dip, ..Default::default() });
        false
    }), ..Default::default() }
}
/// leaders.js kitMace(ab) 锏: 抵抗; DEF penetration against its blocker; 【速杀】 blinks through its blocker hitting those on
/// the way; 【肆虐风雪】 AoE (the attack's turn); KO ⇒ second form: stealth, more penetration, double hits, 【瞬息杀机】 at every
/// ClearSp.hp_ratio of max HP lost (SP cleared + disarm around it)
fn mace(b: &Battle, ab: &EnemyAb) -> Vec<Ability> {
    use std::cell::Cell;
    let pen1 = ab.t(&["DefPenetrate.enemy_blkswb_t_2.def_penetrate"]).unwrap_or(0.0);
    let pen2 = ab.t(&["DefPenetrate.enemy_blkswb_t_2[reborn].def_penetrate"]).unwrap_or(pen1);
    let (cr, cdur, crr) = (ab.t(&["ClearSp.hp_ratio"]).unwrap_or(0.0), ab.t(&["ClearSp.duration"]).unwrap_or(0.0), ab.t(&["ClearSp.range_radius"]).unwrap_or(0.0));
    let form2 = Rc::new(Cell::new(false));
    let next = Rc::new(Cell::new(1.0f64));
    let pen_on: Rc<dyn Fn(&Battle, Option<UId>, UId) -> f64> = { let f = form2.clone(); Rc::new(move |bt: &Battle, t: Option<UId>, e: UId| if t.is_some() && t == bt.units[e].blocked_by { if f.get() { pen2 } else { pen1 } } else { 0.0 }) };
    let mut out = vec![resist_ab(ab, &[])];
    let (p1, f1, n1) = (pen_on.clone(), form2.clone(), next.clone());
    out.push(Ability {
        hit_out: ab_fn(move |c, bt, e, _a| {
            let p = p1(bt, c.target, e);
            if let Some(d) = &c.info { if d.borrow().is_attack && p > 0.0 { let v = crate::jsmath::min(1.0, d.borrow().def_ignore_pct + p); d.borrow_mut().def_ignore_pct = v; } }
            false
        }),
        taken: ab_fn(move |_c, bt, e, _a| {
            if !f1.get() || !(cr > 0.0) { return false; }
            let mut guard = 0;
            while bt.units[e].alive && bt.units[e].hp_ratio() <= n1.get() - cr + 1e-9 && n1.get() - cr > 1e-9 && { let g = guard; guard += 1; g < 64 } {
                let prev = n1.get();
                n1.set(prev - cr);
                if n1.get() == prev { break; }
                let (x, y) = (bt.units[e].x, bt.units[e].y);
                for u in area_allies(bt, e, x, y, crr) {
                    let ok = bt.units[u].skill.as_ref().map(|s| !s.no_skill && s.kind != "passive" && !s.active).unwrap_or(false) && bt.skill_sp_cost(u) > 0.0;
                    if ok { let s = bt.units[u].skill.as_mut().unwrap(); s.sp = 0.0; s.charges = 0.0; }
                    if cdur > 0.0 { bt.apply_status(u, "disarm", crate::sim::status::StatusOpts { duration: Some(cdur), source: Some(e), ..Default::default() }); }
                }
            }
            false
        }),
        ..Default::default() });
    let f2 = form2.clone();
    out.push(double_hit(Rc::new(move || f2.get()), Some(pen_on.clone())));
    // 【速杀】: its blocker is hit; the others on the way (within 0.5 of the blink segment) as an area selection
    let blink = |s: Option<Value>| -> AbUnitFn {
        let (dist, sc) = (skb(s.as_ref(), "dist", 1.5), skb(s.as_ref(), "atk_scale", 1.0));
        Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| {
            let bl = bt.units[e].blocked_by;
            let from = match blink_forward(bt, e, dist) { Some(f) => f, None => return };
            for u in allies_all(bt) {
                let (ux, uy, ex, ey) = (bt.units[u].x, bt.units[u].y, bt.units[e].x, bt.units[e].y);
                if Some(u) != bl && (seg_dist(ux, uy, from.0, from.1, ex, ey) > 0.5 || !area_selectable(bt, e, u)) { continue; }
                let atk = bt.units[e].s().atk; hurt(bt, e, u, atk * sc, "phys");
            }
        })
    };
    let circle = |s: Option<Value>| -> AbUnitFn {
        let (r, sc) = (skb(s.as_ref(), "range_radius", 0.0), skb(s.as_ref(), "atk_scale", 1.0));
        Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| {
            let (x, y) = (bt.units[e].x, bt.units[e].y);
            for u in area_allies(bt, e, x, y, r) { let atk = bt.units[e].s().atk; hurt(bt, e, u, atk * sc, "phys"); }
        })
    };
    let in_r = |s: Option<Value>| -> f64 { let v = skb(s.as_ref(), "range_radius", 0.0); if v != 0.0 && !v.is_nan() { v } else { 0.0 } };
    for (pk, second) in [("Blink", false), ("Blink2", true)] {
        let s = ab.sk.get(pk).cloned();
        let f = form2.clone();
        if let Some(a) = cd_skill(s.as_ref(), blink(s.clone()), false, Some(Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| f.get() == second && bt.units[e].blocked_by.is_some()))) { out.push(a); }
    }
    for (pk, second) in [("CircleAttack", false), ("CircleAttack2", true)] {
        let s = ab.sk.get(pk).cloned();
        let (f, r) = (form2.clone(), in_r(s.clone()));
        if let Some(a) = cd_skill(s.as_ref(), circle(s.clone()), false, Some(Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| f.get() == second && !targets_near(bt, e, r).is_empty()))) {
            out.push(with_turn(b, a, "enemy_1525_blkswb", pk, true));
        }
    }
    let (f3, n3) = (form2.clone(), next.clone());
    out.push(reborn_all(ab.t(&["Reborn.duration"]).unwrap_or(0.0), 1.0, ab.t(&["Reborn.invincible"]).unwrap_or(0.0), false, None, Some(Rc::new(move |bt: &mut Battle, e: UId| {
        f3.set(true); n3.set(1.0);
        let mut bs = BuffSpec::new("ab:stealth"); bs.flags = Some(Flags::of(&["stealth"])); bs.persist = true; bt.add_buff(e, bs);
    }))));
    out
}
/// leaders.js kitWolfLord(ab) 扎罗，“狼之主”: first form −Passive.damage_resistance damage taken, not stunnable, 【溶血骇惧】
/// (FearCage: up to max_target operators −ASPD and a growing HP loss; cured once it lost hp_ratio_offset of its HP; its SP
/// stands still while one is caught); KO ⇒ a Reborn.duration s 重生 (HP refills, 【远古威慑】) ⇒ second form: ranged double
/// hits within WOLF_RANGE, ATK / BAT up, invincible at first, 【远古威慑】 on
fn wolf_lord(b: &Battle, ab: &EnemyAb) -> Vec<Ability> {
    use std::cell::Cell;
    const WOLF_RANGE: f64 = 1.25; const WOLF_AWE_RADIUS: f64 = 1.5; const WOLF_AWE_ASPD: f64 = -50.0;
    const CAGE: &str = "ab:fearCage";
    let fc = ab.sk.get("FearCage").cloned();
    let form2 = Rc::new(Cell::new(false));
    let caught_n = Rc::new(Cell::new(0.0f64));
    let wait_until = Rc::new(Cell::new(f64::NEG_INFINITY));
    let any_caught = |bt: &Battle| allies_all(bt).into_iter().any(|u| bt.units[u].find_buff(CAGE).is_some());
    let cure = |bt: &mut Battle| { for u in allies_all(bt) { if let Some(d) = bt.units[u].find_buff(CAGE) { bt.remove_buff(u, &d); } } };
    let awe = |bt: &mut Battle, e: UId| {
        let (x, y) = (bt.units[e].x, bt.units[e].y);
        for u in aura_allies(bt, x, y, WOLF_AWE_RADIUS) {
            let mut bs = BuffSpec::new("ab:ancientAwe"); bs.duration = Some(0.2 + 0.1); bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("aspd".into(), WOLF_AWE_ASPD)]); bs.visible = true;
            bt.add_buff(u, bs);
        }
    };
    let dres = ab.t(&["Passive.damage_resistance"]).unwrap_or(0.0);
    let (fsp, fwait, cut) = (skb(fc.as_ref(), "sp", 0.0), skb(fc.as_ref(), "duration_wait", 0.0), skb(fc.as_ref(), "hp_ratio_offset", 0.2).abs());
    let has_fc = fc.is_some();
    let (f1, c1, w1) = (form2.clone(), caught_n.clone(), wait_until.clone());
    let mut out = vec![Ability {
        spawn: spawn_fn(move |bt, e, _a| {
            if let Some(x) = super::enemies::ab_of_opt(bt, e) { let mut x = x.borrow_mut(); let mut im = x.immune.clone().unwrap_or_default(); if !im.iter().any(|s| s == "stun") { im.push("stun".into()); } x.immune = Some(im); }
            let mut bs = BuffSpec::new("ab:wolfGuard"); bs.persist = true; bs.visible = true; bs.mods = Some(vec![("dmgTakenMul".into(), 1.0 - dres)]); bt.add_buff(e, bs);
        }),
        iv: 0.1,
        tick: tick_fn(move |bt, e, _a, dt| {
            if f1.get() { awe(bt, e); return; }
            if !has_fc { return; }
            let mut n = 0.0;
            for u in allies_all(bt) {
                let d = match bt.units[u].find_buff(CAGE) { Some(d) => d, None => continue };
                let (src, hp0) = { let x = d.borrow(); (x.data.get("src").and_then(|v| v.as_u64()), x.data.get("hp0").and_then(|v| v.as_f64()).unwrap_or(f64::NAN)) };
                if src != Some(e as u64) { continue; }
                if bt.units[e].hp_ratio() <= hp0 - cut + 1e-9 { bt.remove_buff(u, &d); } else { n += 1.0; }
            }
            // P.cast: the FearCage skill (tagged at attach)
            let cast = super::enemies::ab_of_opt(bt, e).and_then(|x| x.borrow().list.iter().find(|a| a.st.borrow().get("tag").and_then(|v| v.as_str()) == Some("wolfCast")).cloned());
            if let Some(cast) = cast {
                if n < c1.get() {
                    cast.set("left", (cast.getn("left") - fsp * (c1.get() - n)).into());
                    if n == 0.0 { w1.set(bt.time + fwait); }
                }
                if n > 0.0 || bt.time < w1.get() { cast.set("left", (cast.getn("left") + dt).into()); }
            }
            c1.set(n);
        }),
        ..Default::default() }];
    // 【溶血骇惧】 every spCost s, first form only, never during its 静默; cast in the attack's turn
    if let Some(s) = fc.clone() {
        let (sp, cd, icd) = (sknum(Some(&s), "sp"), sknum(Some(&s), "cd"), sknum(Some(&s), "icd"));
        let (maxt, aspd) = (skb(Some(&s), "max_target", 3.0), skb(Some(&s), "attack_speed", 0.0));
        let (ramp, peak) = (crate::jsmath::max(1.0, skb(Some(&s), "duration_bleed", 40.0)), skb(Some(&s), "hp_ratio", 0.0));
        let fire: AbUnitFn = Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| {
            let mut l: Vec<UId> = all_targets(bt, e).into_iter().filter(|&u| bt.units[u].kind == Kind::Op && bt.units[u].find_buff(CAGE).is_none()).collect();
            bt.rng.shuffle(&mut l);
            let take = if maxt.is_finite() { crate::jsmath::max(0.0, maxt) as usize } else { l.len() };
            l.truncate(take.min(l.len()));
            for u in l {
                let mut bs = BuffSpec::new(CAGE); bs.refresh = Some(Refresh::Replace); bs.visible = true; bs.interval = 1.0;
                bs.data.insert("src".into(), json!(e as u64)); let hr = bt.units[e].hp_ratio(); bs.data.insert("hp0".into(), json!(hr)); bs.data.insert("t0".into(), json!(bt.time));
                bs.mods = Some(vec![("aspd".into(), aspd)]);
                bs.on_tick = Some(Rc::new(move |b2: &mut Battle, unit: UId, buff: &BuffRef, _dt: f64| {
                    if !b2.units[e].alive || b2.units[e].removed { b2.remove_buff(unit, buff); return; }
                    let t0 = buff.borrow().data.get("t0").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let k = crate::jsmath::min(1.0, (b2.time - t0) / ramp);
                    let mh = b2.units[unit].s().max_hp;
                    b2.deal_hp_lose(unit, mh * peak * k, Some(e), vec![], false);
                }));
                bt.add_buff(u, bs);
            }
        });
        let (f2, w2) = (form2.clone(), wait_until.clone());
        let cond: Rc<dyn Fn(&mut Battle, UId, &Rc<Ability>) -> bool> = Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| {
            !f2.get() && !any_caught(bt) && bt.time >= w2.get() && all_targets(bt, e).into_iter().any(|u| bt.units[u].kind == Kind::Op)
        });
        let a = Ability { sil: false, cd: Some(if sp != 0.0 && !sp.is_nan() { sp } else { cd }), icd: if sp != 0.0 && !sp.is_nan() { sp } else { icd }, fire: Some(fire), cond: Some(cond), pr: sknum(Some(&s), "pr"), ..Default::default() };
        a.set("tag", "wolfCast".into());
        out.push(with_turn(b, a, "enemy_1535_wlfmster", "FearCage", true));
    }
    let f3 = form2.clone();
    out.push(double_hit(Rc::new(move || f3.get()), None));
    let rdur = ab.t(&["Reborn.duration"]);
    let (ratk, rbat) = (ab.t(&["Passive2.atk"]).unwrap_or(0.0), ab.t(&["Passive2.base_attack_time"]).unwrap_or(0.0));
    let f4 = form2.clone();
    out.push(reborn_x(rdur.unwrap_or(0.0), 1.0, ab.t(&["Passive2.invincible_time"]).unwrap_or(0.0), false,
        Some(Rc::new(move |bt: &mut Battle, e: UId| {
            cure(bt);
            bt.remove_buff_key(e, "ab:wolfGuard");
            if let Some(x) = super::enemies::ab_of_opt(bt, e) { if let Some(im) = x.borrow_mut().immune.as_mut() { im.retain(|s| s != "stun"); } }
        })),
        Some(Rc::new(move |bt: &mut Battle, e: UId, t: f64| {
            let dur = rdur.unwrap_or(1.0);
            let mh = bt.units[e].s().max_hp;
            bt.units[e].hp = crate::jsmath::max(1.0, mh * crate::jsmath::min(1.0, t / crate::jsmath::max(bt.dt, dur)));
            awe(bt, e);
        })),
        Some(Rc::new(move |bt: &mut Battle, e: UId| {
            f4.set(true);
            bt.units[e].mem.insert("_profileMelee".into(), json!(false));
            bt.units[e].base.range_radius = crate::jsmath::max(if bt.units[e].base.range_radius.is_nan() { 0.0 } else { bt.units[e].base.range_radius }, WOLF_RANGE);
            let bat = bt.units[e].base.bat; let bat = if bat != 0.0 && !bat.is_nan() { bat } else { 1.0 };
            let mut bs = BuffSpec::new("ab:wolfRage"); bs.persist = true; bs.visible = true; bs.mods = Some(vec![("atkPct".into(), ratk), ("batPct".into(), rbat / bat)]); bt.add_buff(e, bs);
        }))));
    out
}
/// helpers.js lpLoss(b, amount, reason, source): a leader's 扣除目标生命 (hook 'lpLoss'; the running total feeds result.lpLoss)
pub fn lp_loss(b: &mut Battle, amount: f64, reason: &str, source: Option<UId>) {
    if !(amount > 0.0) { return; }
    let t = b.mem.get("enemies:lpLoss").and_then(|x| x.as_f64()).unwrap_or(0.0) + amount;
    b.mem.insert("enemies:lpLoss".into(), json!(t));
    let mut c = crate::sim::hooks::Ctx { amount, reason: Some(reason.to_string()), source, ..Default::default() };
    b.emit("lpLoss", &mut c);
}
/// invisible.js kitShadowKiller(ab): its 隐匿 turning on brings the mark — the next attack ×InvisibleCombat.atk_scale
fn shadow_killer(ab: &EnemyAb) -> Ability {
    let scale = { let v = ab.sk.get("InvisibleCombat").and_then(|s| s.get("bb")).and_then(|b| b.get("atk_scale")).and_then(|x| x.as_f64()).unwrap_or(0.0); if v != 0.0 && !v.is_nan() { v } else { 1.0 } };
    Ability {
        spawn: spawn_fn(|_bt, _e, a| { a.set("power", true.into()); a.set("on", true.into()); }),
        tick: tick_fn(|bt, e, a, _dt| { let on = bt.enemy_stealthed(e); if on && !a.getb("on") { a.set("power", true.into()); } a.set("on", on.into()); }),
        hit_out: ab_fn(move |c, _bt, _e, a| { if let Some(d) = &c.info { if a.getb("power") && d.borrow().is_attack { d.borrow_mut().amount *= scale; } } false }),
        attack: ab_fn(|_c, _bt, _e, a| { a.set("power", false.into()); false }),
        ..Default::default()
    }
}
/// helpers.js areaAlliesInTiles(b, src, r, c, shape, n): allies whose tile is within `n` of (r, c) ('plus' Manhattan, 'box'
/// Chebyshev; no hidden ones), as an area selection of `src`
pub fn area_allies_in_tiles(b: &mut Battle, src: UId, r: i32, c: i32, plus: bool, n: i32) -> Vec<UId> {
    let l: Vec<UId> = allies_all(b).into_iter().filter(|&a| {
        let u = &b.units[a];
        if u.hidden { return false; }
        let (dr, dc) = ((u.tile_r - r).abs(), (u.tile_c - c).abs());
        if plus { dr + dc <= n } else { dr.max(dc) <= n }
    }).collect();
    l.into_iter().filter(|&a| aura_selectable(b, a) && !(b.units[a].s().flags.has("liftoff") && b.evades_ground(Some(src), a))).collect()
}
fn bounded_count(v: Option<&Value>, max: f64, fallback: f64) -> f64 { match v.and_then(|x| x.as_f64()).filter(|n| n.is_finite()) { Some(n) => crate::jsmath::min(max, crate::jsmath::max(0.0, n)), None => fallback } }
/// special.js enemy_10027_vtsk “帝国的甲胄”: entrance barrage on the highest-HP unit; ranged ×atk_scale_range; 3-hit charge attack
fn vtsk(ab: &EnemyAb) -> Vec<Ability> {
    let (ap, mc) = (ab.sk.get("Appear").cloned(), ab.sk.get("MultiCombat").cloned());
    let n = bounded_count(ap.as_ref().and_then(|s| s.get("bb")).and_then(|b| b.get("times")).or(Some(&json!(0))), super::PLUGIN_TIMES_MAX, 0.0);
    let rng = ab.t(&["range.attack@atk_scale_range"]).unwrap_or(1.0);
    let mut out = vec![Ability {
        spawn: spawn_fn(move |bt, e, _a| {
            bt.after(0.5, Rc::new(move |b2: &mut Battle, _s| {
                if !b2.units[e].alive || n == 0.0 { return; }
                let mut l = all_targets(b2, e);
                l.sort_by(|p, q| crate::sim::queries::js_chain(&[b2.units[*q].hp - b2.units[*p].hp]));
                let lock = match l.first() { Some(&x) => x, None => return };
                let mut i = 0.0;
                while i < n {
                    let (r, c) = (b2.units[lock].tile_r, b2.units[lock].tile_c);
                    let mut t = area_allies_in_tiles(b2, e, r, c, false, 1);
                    t.sort_by(|p, q| crate::sim::queries::js_chain(&[b2.units[*q].hp - b2.units[*p].hp]));
                    if let Some(&t) = t.first() { let atk = b2.units[e].s().atk; hurt(b2, e, t, atk, "phys"); }
                    i += 1.0;
                }
            }), crate::sim::hooks::Owner::Unit(e), false);
        }),
        hit_out: ab_fn(move |c, bt, e, _a| { if let Some(d) = &c.info { if d.borrow().is_attack && c.target != bt.units[e].blocked_by { d.borrow_mut().amount *= rng; } } false }),
        ..Default::default()
    }];
    if let Some(m) = mc {
        let times = bounded_count(m.get("bb").and_then(|b| b.get("times")).or(Some(&json!(1))), super::PLUGIN_TIMES_MAX, 1.0);
        out.push(Ability { cd: Some(sknum(Some(&m), "cd")), icd: sknum(Some(&m), "icd"), pr: sknum(Some(&m), "pr"),
            fire: Some(Rc::new(move |bt: &mut Battle, e: UId, _a: &Rc<Ability>| { if let Some(x) = ab_of_opt(bt, e) { x.borrow_mut().mem.insert("multi".into(), json!(times)); } })),
            dealt: ab_fn(|c, bt, e, _a| {
                let ab = match ab_of_opt(bt, e) { Some(x) => x, None => return false };
                let m = ab.borrow().mem.get("multi").and_then(|x| x.as_f64()).unwrap_or(0.0);
                if !(m > 1.0) { return false; }
                ab.borrow_mut().mem.insert("multi".into(), json!(0));
                let t = match c.target { Some(t) => t, None => return false };
                let mut i = 1.0;
                while i < m { let atk = bt.units[e].s().atk; hurt(bt, e, t, atk, "phys"); i += 1.0; }
                false
            }), ..Default::default() });
    }
    out
}
/// helpers.js fieldAllies(b, src): every ally a whole-field ability of `src` selects (areaSelectable)
pub fn field_allies(b: &mut Battle, src: UId) -> Vec<UId> {
    let l = allies_all(b);
    l.into_iter().filter(|&a| aura_selectable(b, a) && !(b.units[a].s().flags.has("liftoff") && b.evades_ground(Some(src), a))).collect()
}

#[cfg(test)]
mod tests {
    use crate::sim::ai::{Leg, RouteState};
    fn leg(t: &'static str, r: f64, c: f64) -> Leg { Leg { t, r, c, time: 3.0, fin: false } }
    /// SH_DEV_FIXES=spawner: 孽生者's EnemySkipWaitCheckPoint ends a wait it stands at, but not a stay route's
    #[test]
    fn nucleus_skips_a_wait_checkpoint_not_a_stay() {
        let mut rt = RouteState { legs: vec![leg("move", 9.0, 9.0), leg("wait", 0.0, 0.0), leg("move", 9.0, 2.0)], leg_idx: 1, wait_left: Some(1.5), pts: Some(vec![]), ..Default::default() };
        assert!(super::skip_wait_checkpoint(&mut rt, 9.0, 9.0));
        assert_eq!((rt.leg_idx, rt.wait_left, rt.pts.is_none()), (2, None, true));
        assert!(!super::skip_wait_checkpoint(&mut rt, 9.0, 9.0), "a move leg is no wait");
        // a stay route: the wait, then its own tile as the end
        let mut st = RouteState { legs: vec![leg("wait", 0.0, 0.0), leg("move", 4.0, 5.0)], leg_idx: 0, wait_left: Some(900.0), ..Default::default() };
        assert!(!super::skip_wait_checkpoint(&mut st, 4.0, 5.0));
        assert_eq!((st.leg_idx, st.wait_left), (0, Some(900.0)));
        // the same wait away from that tile goes on
        assert!(super::skip_wait_checkpoint(&mut st, 4.0, 6.0));
    }
}
