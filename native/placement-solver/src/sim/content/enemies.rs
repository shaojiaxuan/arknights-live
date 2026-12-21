//! server/sim/content/enemies.js (ensureInstalled: the global dispatch hooks, onSpawn / onTick / casting) +
//! enemies/helpers.js (abOf, attach, dispatch, T, setForm) + the enemy kits (archetypes, special …) by key.
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::{Map, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// an ability handler: (ctx, battle, enemy, ability) → true when it acted (dispatch's `any`)
pub type AbFn = Rc<dyn Fn(&mut Ctx, &mut Battle, UId, &Rc<Ability>) -> bool>;
pub type AbUnitFn = Rc<dyn Fn(&mut Battle, UId, &Rc<Ability>)>;
/// tick(b, e, a, dt)
pub type AbTickFn = Rc<dyn Fn(&mut Battle, UId, &Rc<Ability>, f64)>;

/// one ability object of an enemy kit (fields the engine reads + its handlers; its own state in `st`)
#[derive(Default)]
pub struct Ability {
    pub sil: bool, pub cd: Option<f64>, pub icd: f64, pub atk: bool, pub own: bool, pub iv: f64,
    /// attack-class skill: its clip length (s) and priority (a.pr ?? sk.pr)
    pub clip: f64, pub pr: f64,
    pub st: RefCell<crate::sim::mem::Mem>,
    pub spawn: Option<AbUnitFn>, pub liberate: Option<AbUnitFn>,
    pub before: Option<AbFn>, pub hit_out: Option<AbFn>, pub hit_in: Option<AbFn>, pub taken: Option<AbFn>, pub dealt: Option<AbFn>,
    pub attack: Option<AbFn>, pub blocked: Option<AbFn>, pub killed: Option<AbFn>, pub death: Option<AbFn>, pub other_death: Option<AbFn>,
    /// its block ended (Battle::block_ended's 'unblocked'; `c.unit` = the blocker) — SH_DEV_FIXES=tumor only
    pub unblocked: Option<AbFn>,
    pub status: Option<AbFn>, pub burst: Option<AbFn>, pub tick: Option<AbTickFn>, pub fire: Option<AbUnitFn>,
    /// a cooldown skill's cast condition (archetypes.js skill({ cond }))
    pub cond: Option<Rc<dyn Fn(&mut Battle, UId, &Rc<Ability>) -> bool>>,
    /// a._acc (interval ticks)
    pub acc: std::cell::Cell<f64>,
}
impl Ability {
    pub fn getn(&self, k: &str) -> f64 { self.st.borrow().get(k).and_then(|x| x.as_f64()).unwrap_or(0.0) }
    pub fn getb(&self, k: &str) -> bool { self.st.borrow().get(k).and_then(|x| x.as_bool()).unwrap_or(false) }
    pub fn set(&self, k: &str, v: Value) { let mut st = self.st.borrow_mut(); match st.get_mut(k) { Some(x) => *x = v, None => { st.insert(k.to_string(), v); } } }
}
/// e.mem.ab: { key, t (talent bb), tS (talent bbStr), sk, list, times, atkType, immune, origMaxHp }
pub struct EnemyAb { /// kit state the JS keeps on e.mem.ab (form, strikes, pulses, dash, shell …)
    pub mem: crate::sim::mem::Mem, pub key: String, pub t: Map<String, Value>, pub t_s: Map<String, Value>, pub sk: Map<String, Value>, pub list: Vec<Rc<Ability>>, pub atk_type: Option<String>, pub immune: Option<Vec<String>>, pub orig_max_hp: f64, pub own_turn: bool }
impl EnemyAb {
    /// T(ab, ...keys): the first finite talent value
    pub fn t(&self, keys: &[&str]) -> Option<f64> { keys.iter().find_map(|k| self.t.get(*k).and_then(|x| x.as_f64()).filter(|x| x.is_finite())) }
}
pub type AbMap = RefCell<HashMap<UId, Rc<RefCell<EnemyAb>>, crate::sim::hooks::FxBuild>>;
fn abs(b: &Battle) -> Rc<AbMap> { b.ext.get("enemies:ab").cloned().unwrap().downcast::<AbMap>().unwrap() }
pub fn ab_of_opt(b: &Battle, e: UId) -> Option<Rc<RefCell<EnemyAb>>> { b.ext.get("enemies:ab").and_then(|x| x.clone().downcast::<AbMap>().ok()).and_then(|m| m.borrow().get(&e).cloned()) }

/// abOf(b, e)
pub fn ab_of(b: &mut Battle, e: UId) -> Rc<RefCell<EnemyAb>> {
    let m = abs(b);
    if let Some(a) = m.borrow().get(&e) { return a.clone(); }
    let key = b.units[e].def_id.clone();
    let ov = b.enemy_overrides.get(&key).or_else(|| b.enemy_overrides.get(&b.units[e].def.enemy().key)).cloned();
    let ov = ov.filter(|o| !o.is_null());
    let d = b.units[e].def.enemy_rc();
    // the wave template's overrides (waves.json `overrides`): talents.bb / bbStr merged over the data's, skills replaced
    let mut t = d.talent.as_object().cloned().unwrap_or_default();
    if let Some(m) = ov.as_ref().and_then(|o| o.get("talents")).and_then(|x| x.get("bb")).and_then(|x| x.as_object()) { for (k, v) in m { t.insert(k.clone(), v.clone()); } }
    let mut t_s = d.raw.get("talents").and_then(|x| x.get("bbStr")).and_then(|x| x.as_object()).cloned().unwrap_or_default();
    if let Some(m) = ov.as_ref().and_then(|o| o.get("talents")).and_then(|x| x.get("bbStr")).and_then(|x| x.as_object()) { for (k, v) in m { t_s.insert(k.clone(), v.clone()); } }
    // ab.sk: prefabKey → { cd, icd, sp, pr, bb, bs, slot }
    let mut sk = Map::new();
    let base: Vec<Value> = d.v.get("skills").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let list: Vec<Value> = ov.as_ref().and_then(|o| o.get("skills")).and_then(|x| x.as_array()).cloned().unwrap_or_else(|| base.clone());
    {
        let a = &list;
        let n = |v: Option<&Value>| crate::sim::content::kits::num(v, 0.0);
        for (i, s) in a.iter().enumerate() {
            let pk = match s.get("prefabKey").and_then(|x| x.as_str()) { Some(p) => p.to_string(), None => continue };
            let at = base.iter().position(|x| x.get("prefabKey").and_then(|y| y.as_str()) == Some(pk.as_str())).unwrap_or(i);
            sk.insert(pk, serde_json::json!({ "cd": n(s.get("cooldown")), "icd": n(s.get("initCooldown")), "sp": n(s.get("spCost")), "pr": n(s.get("priority")),
                "bb": s.get("bb").cloned().unwrap_or(serde_json::json!({})), "bs": s.get("bbStr").cloned().unwrap_or(serde_json::json!({})), "slot": at }));
        }
    }
    let ab = Rc::new(RefCell::new(EnemyAb { mem: crate::sim::mem::Mem::new(), key, t, t_s, sk, list: vec![], atk_type: None, immune: None, orig_max_hp: b.units[e].base.max_hp, own_turn: false }));
    m.borrow_mut().insert(e, ab.clone());
    ab
}
// The remaining time is clamped to zero; the timer is ready once it is below
// 1 / 100000 s, 42950 raw Q32.32 units.
pub const TIMER_EPSILON_RAW: i64 = 42_950;
fn exact_clock() -> bool {
    crate::realfix::on(crate::realfix::SKILLCLOCK) && crate::realfix::on(crate::realfix::FIXEDSTEP)
}
// Only incoming durations pass through FP.op_Implicit(float). Repeating
// this conversion on the remaining time would accumulate f32 error.
fn duration(t: f64) -> f64 {
    if exact_clock() && t.abs() < 2_147_483_648.0 {
        let scale = super::super::FP_SCALE;
        (t as f32 as f64 * scale).trunc() / scale
    } else { t } // preserve one-shot sentinel durations
}
fn advance(left: f64, dt: f64) -> f64 {
    if !exact_clock() { return left - dt; }
    if left >= 2_147_483_648.0 { return left; }
    let scale = super::super::FP_SCALE;
    let raw = (left * scale) as i64;
    raw.saturating_sub((dt * scale) as i64).max(0) as f64 / scale
}
pub(super) fn ready_now(left: f64) -> bool {
    if exact_clock() { left * super::super::FP_SCALE < TIMER_EPSILON_RAW as f64 } else { left <= 1e-9 }
}

/// attach(b, e, list)
pub fn attach(b: &mut Battle, e: UId, list: Vec<Ability>) {
    let ab = ab_of(b, e);
    for a in list {
        let mut a = a;
        if a.cd.is_some() { let left = a.st.borrow().get("left").and_then(|x| x.as_f64()).unwrap_or(a.icd); a.set("left", duration(left).into()); }
        if a.atk && a.own { ab.borrow_mut().own_turn = true; }
        let a = Rc::new(std::mem::take(&mut a));
        ab.borrow_mut().list.push(a.clone());
        if let Some(f) = a.spawn.clone() { b.safe("enemies:spawn", |bt| f(bt, e, &a)); }
    }
}
/// dispatch(b, e, name, c)
pub fn dispatch(b: &mut Battle, e: UId, name: &str, c: &mut Ctx) -> bool {
    let ab = match ab_of_opt(b, e) { Some(a) => a, None => return false };
    let list = ab.borrow().list.clone();
    let mut any = false;
    for a in list {
        let f = match name { "before" => a.before.clone(), "hitOut" => a.hit_out.clone(), "hitIn" => a.hit_in.clone(), "taken" => a.taken.clone(), "dealt" => a.dealt.clone(),
            "attack" => a.attack.clone(), "blocked" => a.blocked.clone(), "killed" => a.killed.clone(), "death" => a.death.clone(), "otherDeath" => a.other_death.clone(),
            "status" => a.status.clone(), "burst" => a.burst.clone(), "unblocked" => a.unblocked.clone(), _ => unreachable!() };
        let f = match f { Some(f) => f, None => continue };
        if a.sil && b.units[e].s().flags.has("silence") { continue; }
        if f(c, b, e, &a) { any = true; }
    }
    any
}
/// setForm(b, e, form): the model form (display) — `e.form`
pub fn set_form(b: &mut Battle, e: UId, form: &str) { b.units[e].form = Some(form.to_string()); }

pub fn install(b: &mut Battle) {
    if b.ext.contains_key("enemies:ab") { return; }
    let m: Rc<AbMap> = Rc::new(RefCell::new(HashMap::default()));
    b.ext.insert("enemies:ab", m);
    let h = |f: fn(&mut Battle, &mut Ctx)| -> crate::sim::hooks::HookFn { Rc::new(move |bt: &mut Battle, c: &mut Ctx| f(bt, c)) };
    b.on("enemySpawn", h(|bt, c| { if let Some(e) = c.enemy { on_spawn(bt, e); } }), 100.0, Owner::None, false);
    b.on("hit", h(|bt, c| {
        let s = match c.source { Some(s) => s, None => return };
        if bt.units[s].side != Side::Enemy || ab_of_opt(bt, s).is_none() || c.info.as_ref().map(|d| d.borrow().cancel).unwrap_or(false) { return; }
        let at = ab_of_opt(bt, s).unwrap().borrow().atk_type.clone();
        if let (Some(t), Some(d)) = (at, &c.info) { let mut d = d.borrow_mut(); if d.is_attack && d.typ != "element" { d.typ = t; } }
        dispatch(bt, s, "hitOut", c);
    }), 200.0, Owner::None, false);
    b.on("hit", h(chalice_share), -400.0, Owner::None, false);
    b.on("hit", h(|bt, c| {
        let t = match c.target { Some(t) => t, None => return };
        if bt.units[t].side != Side::Enemy || ab_of_opt(bt, t).is_none() || c.info.as_ref().map(|d| d.borrow().cancel).unwrap_or(false) { return; }
        dispatch(bt, t, "hitIn", c);
    }), -500.0, Owner::None, false);
    b.on("damaged", h(|bt, c| {
        let dmg = match &c.info { Some(d) => d.clone(), None => return };
        if dmg.borrow().typ == "element" { return; }
        if let Some(t) = c.target { if bt.units[t].side == Side::Enemy && ab_of_opt(bt, t).is_some() { dispatch(bt, t, "taken", c); } }
        if let (Some(s), Some(t)) = (c.source, c.target) { if bt.units[s].side == Side::Enemy && ab_of_opt(bt, s).is_some() && dmg.borrow().is_attack && bt.units[t].side == Side::Ally { dispatch(bt, s, "dealt", c); } }
    }), 50.0, Owner::None, false);
    b.on("beforeAttack", h(|bt, c| {
        let a = match c.attacker { Some(a) => a, None => return };
        let ab = match ab_of_opt(bt, a) { Some(x) => x, None => return };
        if bt.units[a].side != Side::Enemy { return; }
        // attackSlotSkill: a ready attack-class skill takes the attack's turn
        if !c.is_skill { if let Some(x) = attack_turn_skill(bt, a, false) { c.targets.clear(); let iv = bt.units[a].s().interval; bt.units[a].atk_cd = crate::jsmath::max(iv, if x.clip > 0.0 { x.clip } else { 0.0 }); return; } }
        dispatch(bt, a, "before", c);
    }), 50.0, Owner::None, false);
    b.on("attack", h(|bt, c| { if let Some(a) = c.attacker { if bt.units[a].side == Side::Enemy { dispatch(bt, a, "attack", c); } } }), 50.0, Owner::None, false);
    b.on("blocked", h(|bt, c| { if let Some(e) = c.enemy { dispatch(bt, e, "blocked", c); } }), 50.0, Owner::None, false);
    // SH_DEV_FIXES=tumor (upstream 260a5a2b): 'unblocked' reaches the enemy's kit; off = no listener (Battle::block_ended builds no event)
    if crate::devfix::on(crate::devfix::TUMOR) { b.on("unblocked", h(|bt, c| { if let Some(e) = c.enemy { dispatch(bt, e, "unblocked", c); } }), 50.0, Owner::None, false); }
    b.on("kill", h(|bt, c| {
        let v = match c.victim { Some(v) => v, None => return };
        if bt.units[v].side != Side::Enemy || ab_of_opt(bt, v).is_none() { return; }
        if dispatch(bt, v, "killed", c) && bt.units[v].hp > 0.0 { c.stop_propagation = true; }
    }), 1000.0, Owner::None, false);
    b.on("death", h(|bt, c| {
        if let Some(u) = c.unit { if bt.units[u].side == Side::Enemy && ab_of_opt(bt, u).is_some() { dispatch(bt, u, "death", c); } }
        // st.deathWatch: every death on the field reaches the watchers ('otherDeath'), the dead ones dropped
        let w: Vec<UId> = bt.mem.get("enemies:deathWatch").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|v| v.as_u64().map(|x| x as UId)).collect()).unwrap_or_default();
        if !w.is_empty() {
            for x in w {
                if !bt.units[x].alive {
                    if let Some(a) = bt.mem.get_mut("enemies:deathWatch").and_then(|v| v.as_array_mut()) { a.retain(|v| v.as_u64() != Some(x as u64)); }
                    continue;
                }
                dispatch(bt, x, "otherDeath", c);
            }
        }
    }), 50.0, Owner::None, false);
    b.on("beforeStatus", h(|bt, c| {
        let t = match c.target { Some(t) => t, None => return };
        let ab = match ab_of_opt(bt, t) { Some(a) => a, None => return };
        let im = ab.borrow().immune.clone(); if let Some(im) = im { if c.status.as_ref().map(|s| im.contains(s)).unwrap_or(false) { c.cancel = true; } }
    }), 50.0, Owner::None, false);
    b.on("statusApplied", h(|bt, c| { if let Some(t) = c.target { if bt.units[t].side == Side::Enemy { dispatch(bt, t, "status", c); } } }), 50.0, Owner::None, false);
    b.on("heal", h(|bt, c| {
        if let Some(t) = c.target { if c.amount > 0.0 && bt.units[t].side == Side::Ally && !c.extra.get("regen").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false) && bt.units[t].find_buff("ab:bleed").is_some() { bt.remove_buff_key(t, "ab:bleed"); } }
    }), -50.0, Owner::None, false);
    b.on("elementBurst", h(|bt, c| {
        let t = match c.target { Some(t) => t, None => return };
        if bt.units[t].side == Side::Enemy { if ab_of_opt(bt, t).is_some() { dispatch(bt, t, "burst", c); } return; }
        // 假想敌：淤困: the host's burst spreads the same element to the 4 neighbouring allies (ignoreSelect)
        if let Some(par) = bt.units[t].find_buff("ab:parasite") {
            let (src, spread) = { let p = par.borrow(); (p.data.get("src").and_then(|x| x.as_u64()).map(|x| x as UId), crate::sim::content::kits::num(p.data.get("spread"), 0.0)) };
            if let Some(src) = src {
                let el = c.extra.get("element").and_then(|x| x.as_str()).unwrap_or("").to_string();
                let (tr, tc) = (bt.units[t].tile_r, bt.units[t].tile_c);
                let near: Vec<UId> = bt.ally_units.iter().copied().filter(|&a| { let x = &bt.units[a]; x.alive && x.deployed && x.kind != Kind::Device && !x.hidden && (x.tile_r - tr).abs() + (x.tile_c - tc).abs() <= 1 }).collect();
                for o in near { if o != t && bt.units[o].alive && spread > 0.0 {
                    bt.deal_damage(Some(src), o, crate::sim::attack::DmgOpts { amount: spread, typ: "element".into(), element: Some(el.clone()), ignore_select: true, tags: vec!["enemyAbility".into()], ..Default::default() });
                } }
            }
        }
    }), 50.0, Owner::None, false);
    b.on("tick", h(|bt, c| on_tick(bt, c.dt)), 50.0, Owner::None, false);
    b.on("battleEnd", h(|bt, c| {
        let l = bt.mem.get("enemies:lpLoss").and_then(|x| x.as_f64()).unwrap_or(0.0);
        if l > 0.0 { if let Some(Value::Object(r)) = c.result.as_mut() { let v = r.get("lpLoss").and_then(|x| x.as_f64()).unwrap_or(0.0) + l; r.insert("lpLoss".into(), serde_json::json!(v)); } }
    }), 0.0, Owner::None, false);
}

fn on_spawn(b: &mut Battle, e: UId) {
    let d = b.units[e].def.enemy_rc();
    let has_kit = d.v.get("hasKit").and_then(|x| x.as_bool()).unwrap_or(false);
    if !has_kit && !super::ekits::dev_has_kit(&b.units[e].def_id) && !super::ekits::real_has_kit(&b.units[e].def_id) { return; }
    let key = d.raw.get("effectRef").and_then(|x| x.as_str()).map(|s| s.to_string()).unwrap_or(b.units[e].def_id.clone());
    let ab = ab_of(b, e);
    let list = super::ekits::kit_for(b, e, &key, &ab);
    attach(b, e, list);
}
fn on_tick(b: &mut Battle, dt: f64) {
    let list = b.enemies.clone();
    for e in list {
        if !b.units[e].alive || b.units[e].mem.contains_key("carrier") { continue; }
        let ab = match ab_of_opt(b, e) { Some(a) => a, None => continue };
        let abl = ab.borrow().list.clone();
        for a in &abl {
            if !b.units[e].alive { break; }
            if let Some(f) = a.tick.clone() {
                if !(a.sil && b.units[e].s().flags.has("silence")) {
                    if !(a.iv > 0.0) { b.safe("enemies:tick", |bt| f(bt, e, a, dt)); }
                    else {
                        a.acc.set(a.acc.get() + dt);
                        let mut k = 0;
                        while a.acc.get() >= a.iv - 1e-9 && k < 4 && b.units[e].alive { k += 1; a.acc.set(a.acc.get() - a.iv); let iv = a.iv; b.safe("enemies:tick", |bt| f(bt, e, a, iv)); }
                    }
                }
            }
            if a.fire.is_some() && a.cd.is_some() {
                let left = advance(a.getn("left"), dt); a.set("left", left.into());
                if !a.atk && ready_now(left) && super::ekits::can_cast(b, e, a.sil) && match a.cond.clone() { None => true, Some(f) => f(b, e, a) } { cast_now(b, e, a); }
            }
        }
        let own = ab.borrow().own_turn;
        if own && b.units[e].alive && !b.units[e].swing && !(b.units[e].atk_cd > 0.0) {
            let f = b.units[e].s().flags;
            if !f.has("fear") && !f.has("disarm") && !(f.has("tremble") && b.units[e].blocked_by.is_some()) {
                if let Some(x) = attack_turn_skill(b, e, true) { let iv = b.units[e].s().interval; b.units[e].atk_cd = crate::jsmath::max(iv, if x.clip > 0.0 { x.clip } else { 0.0 }); }
            }
        }
    }
}

pub use super::ekits::kit_for;

/// enemies.js castNow(b, e, a): the cooldown restarts (from the end of its clip), then it fires
fn cast_now(b: &mut Battle, e: UId, a: &Rc<Ability>) {
    let cd = a.cd.unwrap_or(0.0);
    a.set("left", crate::jsmath::max(b.dt, duration(cd) + if a.clip > 0.0 { duration(a.clip) } else { 0.0 }).into());
    let n = a.getn("casts") + 1.0; a.set("casts", n.into());
    let f = a.fire.clone().unwrap();
    if b.has_hook("enemyCast") {
        let slot = ab_of_opt(b, e).and_then(|ab| ab.borrow().list.iter().position(|x| Rc::ptr_eq(x, a)));
        let mut c = Ctx { enemy: Some(e), amount: n, value: slot.into(), is_skill: true, ..Default::default() };
        b.emit("enemyCast", &mut c);
    }
    b.safe("enemies:cast", |bt| f(bt, e, a));
}
/// enemies.js attackTurnSkill(b, e, ownOnly): cast the ready attack-class skill of the highest priority (ties at random)
pub fn attack_turn_skill(b: &mut Battle, e: UId, own_only: bool) -> Option<Rc<Ability>> {
    let ab = ab_of_opt(b, e)?;
    let list = ab.borrow().list.clone();
    let mut ready: Vec<Rc<Ability>> = vec![]; let mut top = f64::NEG_INFINITY;
    for a in list {
        if !a.atk || a.fire.is_none() || a.cd.is_none() || !ready_now(a.getn("left")) || (own_only && !a.own) { continue; }
        if !super::ekits::can_cast(b, e, a.sil) { continue; }
        if let Some(f) = a.cond.clone() { if !f(b, e, &a) { continue; } }
        if a.pr > top { top = a.pr; ready = vec![a]; } else if a.pr == top { ready.push(a); }
    }
    if ready.is_empty() { return None; }
    let a = if ready.len() > 1 { let i = b.rng.pick_idx(ready.len()).unwrap(); ready[i].clone() } else { ready[0].clone() };
    cast_now(b, e, &a);
    Some(a)
}

/// 圣杯 damage sharing: a ground enemy near a living 愧悔魂灵圣杯 keeps `share` of the damage, the chalice takes the rest as
/// true damage (the first chalice in range)
fn chalice_share(b: &mut Battle, c: &mut Ctx) {
    if !(b.mem.get("enemies:chalices").and_then(|x| x.as_f64()).unwrap_or(0.0) > 0.0) { return; }
    let t = match c.target { Some(t) => t, None => return };
    let d = match &c.info { Some(d) => d.clone(), None => return };
    if b.units[t].side != Side::Enemy || b.units[t].is_flying() { return; }
    { let x = d.borrow(); if x.cancel || x.typ == "element" || x.tags.iter().any(|g| g == "chalice") { return; } }
    let mut __li = 0usize; while __li < b.enemies.len() { let o = b.enemies[__li]; __li += 1;
        if !b.units[o].alive || o == t || b.units[o].def_id != super::ids::CHALICE_KEY { continue; }
        let a = match ab_of_opt(b, o).and_then(|ab| ab.borrow().list.first().cloned()) { Some(a) => a, None => continue };
        let (r, share) = (a.getn("r"), a.getn("share"));
        if !(share > 0.0) || crate::sim::detmath::hypot(b.units[o].x - b.units[t].x, b.units[o].y - b.units[t].y) > r { continue; }
        let (part, sourceless, tags) = { let mut x = d.borrow_mut(); let kept = x.amount * share; let part = x.amount - kept; x.amount = kept; (part, x.sourceless, x.tags.clone()) };
        let src = if sourceless { c.credit } else { c.source };
        let mut tg = tags; tg.push("chalice".into());
        b.deal_damage(src, o, crate::sim::attack::DmgOpts { amount: part, typ: "true".into(), can_dodge: Some(false), sourceless, tags: tg, ..Default::default() });
        break;
    }
}
