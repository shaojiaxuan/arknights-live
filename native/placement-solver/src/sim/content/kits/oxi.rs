//! kits/ops/op-oxi.js — 塔露拉 (char_4247_oxi), 自选 6★ 本源近卫: S3 日冕重烈 (volleys of 簇火 across the field, 过载 from half
//! its duration), T1 绝不妥协 (arts attacks, 灼燃损伤 on her arts damage, 【怒火】 layers), T2 我即火焰 (footprints after
//! 灼燃 bursts). S1 / S2 are todo.
use super::{num, rec_bb, skill_rec};
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::queries::TargetRule;
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::unit::*;
use crate::sim::{Battle, COLS, ROWS};
use std::cell::RefCell;
use std::rc::Rc;

const S3: &str = "skchr_oxi_3";
/// S3's first 簇火 on frame 2 of the cast (12-20 dev op-oxi.js S3_FIRST)
const S3_FIRST: f64 = 2.0;
/// oxi_t_2_trail duration; the field damage buff's lifetime ratio; oxi_s_3_wave max back distance; the 簇火 lifetime
const TRAIL_DURATION: f64 = 5.0;
const FIELD_LIFETIME_RATIO: f64 = 2.0;
const WAVE_MAX_BACK: i32 = 11;
const SHOT_LIFETIME: f64 = 25.0;

fn up(b: &Battle, u: UId) -> bool { b.units[u].alive && b.units[u].deployed }
fn air() -> TargetRule { TargetRule { can_hit_fly: true, ..Default::default() } }
/// targeting.js tileKeyOf(u)
fn tile_key_of(b: &Battle, u: UId) -> i32 {
    let (r, c) = (crate::detmath::round_half_even(b.units[u].y) as i32, crate::detmath::round_half_even(b.units[u].x) as i32);
    if r < 0 || r >= ROWS || c < 0 || c >= COLS { -1 } else { r * COLS + c }
}
fn raining(b: &Battle, u: UId, rain: &Rc<RefCell<Option<Rain>>>) -> bool {
    b.units[u].alive && b.units[u].skill.as_ref().map(|s| s.active && s.id == S3).unwrap_or(false) && rain.borrow().is_some()
}

struct Wave { atk: f64, hit: Vec<UId> }
struct Shot { x: f64, y: f64, dx: f64, dy: f64, left: f64, age: f64, wait: f64, wave: Rc<RefCell<Wave>>, done: bool }
#[derive(Clone, Copy)]
struct Rain { n: f64, next: f64, over: bool, over_at: f64, total: f64, half: f64, normal: f64, overload: f64 }
#[derive(Default)]
struct Rage { n: f64, quiet_to: f64, next: f64 }
struct Trail { until: f64, tile: i32, next: f64 }
struct Burning { next: f64, until: f64 }
#[derive(Default)]
struct Field { tiles: Vec<(i32, f64)>, trails: Vec<(UId, Trail)>, burning: Vec<(UId, Burning)> }

/// battle → the 塔露拉 channelling S3 (one at a time)
fn rain_slot(b: &Battle) -> Option<UId> { b.mem.get("oxi:rainSlot").and_then(|x| x.as_u64()).map(|x| x as UId) }

pub fn oxi(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let sid = super::selected_skill_id(b, u);
    if sid.as_deref() != Some(S3) { todo!("oxi skill {:?}", sid); }
    let (t0, t1) = (super::talent_bb(&chess, 0), super::talent_bb(&chess, 1));
    let b3 = rec_bb(skill_rec(&chess, S3).as_ref());
    let n3 = move |k: &str, dflt: f64| num(b3.get(k), dflt);
    let rains: Rc<RefCell<Option<Rain>>> = Rc::new(RefCell::new(None));
    let shots: Rc<RefCell<Vec<Shot>>> = Rc::new(RefCell::new(vec![]));
    // a volley of 簇火 (one per lane of the window around her own)
    let volley = { let rains = rains.clone(); let shots = shots.clone(); let n3 = n3.clone(); Rc::new(move |bt: &mut Battle, unit: UId, half: i32| {
        if let Some(h) = rain_slot(bt) { if h != unit && raining(bt, h, &rains) { return; } }
        bt.mem.insert("oxi:rainSlot".into(), (unit as u64).into());
        if !bt.units[unit].can_act() { return; }
        let (fr, fc) = bt.units[unit].dir.vec();
        let rr = bt.rect;
        let across = fr == 0;
        let (lo, hi, mine) = if across { (rr.r0, rr.r1, bt.units[unit].tile_r) } else { (rr.c0, rr.c1, bt.units[unit].tile_c) };
        let (mut a, mut c) = (mine - half, mine + half);
        if hi - lo < c - a { a = lo; c = hi; } else if a < lo { c += lo - a; a = lo; } else if c > hi { a -= c - hi; c = hi; }
        let sign = if across { fc } else { fr };
        let at = if across { bt.units[unit].tile_c } else { bt.units[unit].tile_r };
        let back = if sign > 0 { if across { rr.c0 } else { rr.r0 } } else if across { rr.c1 } else { rr.r1 };
        let edge = if sign > 0 { if across { rr.c1 } else { rr.r1 } } else if across { rr.c0 } else { rr.r0 };
        let from = if sign > 0 { back.max(at - WAVE_MAX_BACK) } else { back.min(at + WAVE_MAX_BACK) } as f64;
        let to = edge as f64 + sign as f64 * n3("wave_exit_distance", 0.0);
        let wave = Rc::new(RefCell::new(Wave { atk: bt.units[unit].s().atk, hit: vec![] }));
        let delay = n3("random_birth_delay", 0.0);
        for lane in a..=c {
            let wait = if delay > 0.0 { bt.rng.range(0.0, delay) } else { 0.0 };
            let (s, l) = (sign as f64, lane as f64);
            shots.borrow_mut().push(Shot { x: if across { from } else { l }, y: if across { l } else { from }, dx: if across { s } else { 0.0 }, dy: if across { 0.0 } else { s },
                left: (to - from).abs(), age: 0.0, wait, wave: wave.clone(), done: false });
        }
    }) };
    // a 簇火 meets `target`: the explosion around it (cached ATK; 元素伤害 in a 灼燃 爆发冷却; ×same_wave_repeat on a repeat)
    let explode = { let n3 = n3.clone(); move |bt: &mut Battle, unit: UId, wave: &Rc<RefCell<Wave>>, target: UId| {
        let (r, base, again) = (n3("range_radius", 0.0), n3("heatwave_atk_scale", 0.0), n3("same_wave_repeat_damage_scale", 1.0));
        let (x, y) = (bt.units[target].x, bt.units[target].y);
        let mut foes = vec![target];
        for e in bt.foes_in_radius(x, y, r, false) { if e != target && bt.can_target_enemy(Some(unit), e, Some(air())) { foes.push(e); } }
        for e in foes {
            if !bt.units[e].alive { continue; }
            let burst = bt.units[e].find_buff("burnBurst").is_some();
            let (atk, rep) = { let w = wave.borrow(); (w.atk, w.hit.contains(&e)) };
            bt.deal_damage_req(Some(unit), Some(unit), e, DmgOpts { amount: atk * base * if rep { again } else { 1.0 }, typ: if burst { "elemental" } else { "arts" }.into(),
                element: if burst { Some("burn".into()) } else { None }, is_skill: true, apply_way: Some("RANGED".into()), calculation: Some("precomputed".into()),
                tags: vec!["skill".into(), "oxi:heatwave".into()], ..Default::default() }, None);
            wave.borrow_mut().hit.push(e);
        }
    } };
    let fly_shots = { let shots = shots.clone(); let n3 = n3.clone(); Rc::new(move |bt: &mut Battle, unit: UId, dt: f64| {
        if shots.borrow().is_empty() { return; }
        let (speed, reach) = (n3("wave_speed", 0.0), n3("projectile_range", 0.0));
        let n = shots.borrow().len();
        for i in 0..n {
            let (x, y, wave) = {
                let mut ss = shots.borrow_mut();
                let s = &mut ss[i];
                if s.done { continue; }
                if s.wait > 0.0 { s.wait -= dt; continue; }
                let step = crate::jsmath::min(speed * dt, s.left);
                s.x += s.dx * step; s.y += s.dy * step; s.left -= step; s.age += dt;
                (s.x, s.y, s.wave.clone())
            };
            let mut hit: Option<UId> = None; let mut best = f64::INFINITY;
            for e in super::super::lethania::foes_in_collider_radius(bt, x, y, reach) {
                if !bt.can_target_enemy(Some(unit), e, Some(air())) { continue; }
                let dd = crate::sim::body::body_dist(&bt.units[e], x, y);
                if dd < best - 1e-9 || ((dd - best).abs() <= 1e-9 && hit.map(|h| bt.units[e].spawn_seq < bt.units[h].spawn_seq).unwrap_or(false)) { best = dd; hit = Some(e); }
            }
            if let Some(h) = hit { shots.borrow_mut()[i].done = true; explode(bt, unit, &wave, h); }
            else { let mut ss = shots.borrow_mut(); let s = &mut ss[i]; if s.left <= 1e-9 || s.age >= SHOT_LIFETIME - 1e-9 { s.done = true; } }
        }
        shots.borrow_mut().retain(|s| !s.done);
    }) };
    let (r1, r2, r3) = (rains.clone(), rains.clone(), rains.clone());
    let (v1, v2) = (volley.clone(), volley.clone());
    let (nh, oh) = (crate::jsmath::max(0.0, n3("normal_half_width", 0.0).floor()) as i32, crate::jsmath::max(0.0, n3("overload_half_width", 0.0).floor()) as i32);
    let (ni, oi) = (n3("normal_interval", 0.0), n3("overload_interval", 0.0));
    let s3 = SkillSpec {
        kind: Some("duration".into()),
        mods: Some(vec![("atkPct".into(), n3("atk", 0.0))]),
        attack: Some(ProfileOv { no_attack: Some(true), ..Default::default() }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let (dt, dur) = (bt.dt, bt.units[c.unit].skill.as_ref().map(|s| s.duration).unwrap_or(0.0));
            let rnd = crate::jsmath::round;
            // (12-20 dev, 方舟测评#78) the first volley on frame 2 (S3_FIRST)
            *r1.borrow_mut() = Some(Rain { n: 0.0, next: S3_FIRST, over: false, over_at: 0.0, total: rnd(dur / dt), half: rnd(dur / 2.0 / dt), normal: crate::jsmath::max(1.0, rnd(ni / dt)), overload: crate::jsmath::max(1.0, rnd(oi / dt)) });
            let _ = (&v1, bt, c);
        })),
        on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let mut r = match *r2.borrow() { Some(r) => r, None => return };
            r.n += 1.0;
            // 过载 on frame half + 2, its first volley one frame later, then every overload frames from 过载
            if !r.over && r.n >= r.half + S3_FIRST { r.over = true; r.next = r.n + 1.0; r.over_at = r.n; }
            *r2.borrow_mut() = Some(r);
            if r.n < r.next || r.n >= r.total { return; }
            v2(bt, c.unit, if r.over { oh } else { nh });
            r.next = if r.over { r.over_at + r.overload * (((r.n - r.over_at) / r.overload).floor() + 1.0) } else { r.n + r.normal };
            if r2.borrow().is_some() { *r2.borrow_mut() = Some(r); }
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            *r3.borrow_mut() = None;
            if rain_slot(bt) == Some(c.unit) { bt.mem.remove("oxi:rainSlot"); }
        })),
        ..Default::default()
    };
    // 绝不妥协: 灼燃损伤 on her arts damage; 【怒火】
    let (ep, step) = (num(t0.get("ep_damage_ratio"), 0.0), num(t0.get("arcane_step"), 0.0));
    let max = if step > 0.0 { crate::jsmath::round((num(t0.get("arcane_max"), 0.0) / step).abs()) } else { 0.0 };
    let (every, idle) = (num(t0.get("arcane_step_interval"), 0.0), num(t0.get("arcane_idle_delay"), 0.0));
    let rage_t: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| {
        let rage = Rc::new(RefCell::new(Rage::default()));
        let deployed = { let rage = rage.clone(); Rc::new(move |b2: &mut Battle| { let mut r = rage.borrow_mut(); r.n = 0.0; r.quiet_to = b2.time + idle; r.next = if every > 0.0 { b2.time + every } else { f64::INFINITY }; }) };
        if up(bt, unit) { deployed(bt); }
        { let d2 = deployed.clone(); bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { d2(b2); } }), 0.0, Owner::Unit(unit), false); }
        { let rage = rage.clone(); bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
            if !up(b2, unit) { return; }
            let mut r = rage.borrow_mut();
            let mut guard = 0;
            while b2.time >= r.next - 1e-9 && guard < 8 { guard += 1; r.next += every; if b2.time >= r.quiet_to - 1e-9 && r.n < max { r.n += 1.0; } }
        }), 0.0, Owner::Unit(unit), false); }
        { let rage = rage.clone(); bt.on("attack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.attacker != Some(unit) || c.is_skill { return; }
            let mut r = rage.borrow_mut(); r.n = crate::jsmath::max(0.0, r.n - 1.0); r.quiet_to = b2.time + idle;
        }), 0.0, Owner::Unit(unit), false); }
        { let rage = rage.clone(); bt.on("damageOutput", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.source != Some(unit) || !up(b2, unit) { return; }
            let t = match &c.info { Some(d) => d.borrow().typ.clone(), None => return };
            if t != "arts" && t != "elemental" { return; }
            let n = rage.borrow().n;
            if n > 0.0 && step > 0.0 { c.amount *= 1.0 + step * n; }
        }), 0.0, Owner::Unit(unit), false); }
        if !(ep > 0.0) { return; }
        bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            let t = match c.target { Some(t) => t, None => return };
            if c.source != Some(unit) || !up(b2, unit) || c.extra.get("type").and_then(|x| x.as_str()) != Some("arts") || !(c.amount > 0.0) { return; }
            if c.info.as_ref().map(|d| d.borrow().tags.iter().any(|x| x == "hpLoss")).unwrap_or(false) || b2.units[t].side != Side::Enemy || !b2.has_hp(t) { return; }
            b2.deal_damage_req(Some(unit), Some(unit), t, DmgOpts { typ: "element".into(), element: Some("burn".into()), amount: c.amount * ep, tags: vec!["talent".into(), "oxi:burn".into()], ..Default::default() }, None);
        }), 0.0, Owner::Unit(unit), false);
    });
    // 我即火焰: footprints after 灼燃 bursts
    let (fdur, fevery, fscale) = (num(t1.get("field_duration"), 0.0), num(t1.get("field_interval"), 0.0), num(t1.get("field_atk_scale"), 0.0));
    let cap = crate::jsmath::max(0.0, num(t1.get("max_count"), 0.0).floor()) as usize;
    let life = fevery * FIELD_LIFETIME_RATIO;
    let fire_t: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| {
        if !(fdur > 0.0) || !(fevery > 0.0) { return; }
        let field: Rc<RefCell<Option<Field>>> = Rc::new(RefCell::new(None));
        let lease = move |b2: &Battle, f: &mut Field, e: UId| {
            let key = tile_key_of(b2, e);
            if key < 0 { return; }
            let (r, c) = (key / COLS, key % COLS);
            if !b2.grid.ground_passable(r, c, true) || !b2.grid.is_low(r, c) { return; }
            match f.tiles.iter_mut().find(|x| x.0 == key) { Some(t) => t.1 = b2.time + fdur, None => { if f.tiles.len() >= cap { return; } f.tiles.push((key, b2.time + fdur)); } }
        };
        let clear = { let field = field.clone(); move || { if let Some(f) = field.borrow_mut().as_mut() { f.tiles.clear(); f.trails.clear(); f.burning.clear(); } } };
        { let clear = clear.clone(); bt.on("deploy", Rc::new(move |_b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { clear(); } }), 0.0, Owner::Unit(unit), false); }
        { let field = field.clone(); bt.on("elementBurst", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            let e = match c.target { Some(e) => e, None => return };
            if c.extra.get("element").and_then(|x| x.as_str()) != Some("burn") || b2.units[e].side != Side::Enemy || !up(b2, unit) { return; }
            let mut fo = field.borrow_mut();
            let f = fo.get_or_insert_with(Field::default);
            let tr = Trail { until: b2.time + TRAIL_DURATION, tile: tile_key_of(b2, e), next: b2.time + fevery };
            match f.trails.iter_mut().find(|x| x.0 == e) { Some(x) => x.1 = tr, None => f.trails.push((e, tr)) }
            lease(b2, f, e);
        }), 0.0, Owner::Unit(unit), false); }
        bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
            if field.borrow().is_none() { return; }
            if !up(b2, unit) { clear(); return; }
            let now = b2.time;
            {
                let mut fo = field.borrow_mut();
                let f = fo.as_mut().unwrap();
                f.tiles.retain(|t| !(now >= t.1 - 1e-9));
                let mut i = 0;
                while i < f.trails.len() {
                    let e = f.trails[i].0;
                    if !b2.units[e].alive || now >= f.trails[i].1.until - 1e-9 { f.trails.remove(i); continue; }
                    if b2.units[e].hidden { i += 1; continue; }
                    let key = tile_key_of(b2, e);
                    if key != f.trails[i].1.tile { f.trails[i].1.tile = key; lease(b2, f, e); }
                    let mut guard = 0;
                    while now >= f.trails[i].1.next - 1e-9 && guard < 8 { guard += 1; f.trails[i].1.next += fevery; lease(b2, f, e); }
                    i += 1;
                }
                f.burning.retain(|(e, st)| b2.units[*e].alive && !(now >= st.until - 1e-9));
                if f.tiles.is_empty() && f.burning.is_empty() { return; }
            }
            let mut __li = 0usize; while __li < b2.enemies.len() { let e = b2.enemies[__li]; __li += 1;
                if !b2.units[e].alive || !b2.units[e].deployed || b2.units[e].hidden || b2.units[e].is_flying() { continue; }
                let hit = {
                    let mut fo = field.borrow_mut();
                    let f = match fo.as_mut() { Some(f) => f, None => return };
                    let on = !f.tiles.is_empty() && { let keys: Vec<i32> = f.tiles.iter().map(|x| x.0).collect(); crate::sim::body::body_in_keys(&b2.units[e], &keys) };
                    match f.burning.iter_mut().find(|x| x.0 == e) {
                        None => { if on { f.burning.push((e, Burning { next: now + fevery, until: now + life })); } false }
                        Some(st) => {
                            if now < st.1.next - 1e-9 { false }
                            else { st.1.next += fevery; if on { st.1.until = now + life; true } else { false } }
                        }
                    }
                };
                if !hit { continue; }
                let fl = b2.units[e].s().flags;
                if fl.has("untargetable") || fl.has("invulnerable") || (fl.has("stealth") && b2.enemy_stealthed(e)) { continue; }
                let atk = b2.units[unit].s().atk;
                b2.deal_damage_req(Some(unit), Some(unit), e, DmgOpts { amount: atk * fscale, typ: "arts".into(), attack_type: Some("BUFF".into()), apply_way: Some("NONE".into()),
                    calculation: Some("precomputed".into()), tags: vec!["talent".into(), "dot".into(), "oxi:footprint".into()], ..Default::default() }, None);
            }
        }), 0.0, Owner::Unit(unit), false);
    });
    let install: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| {
        if bt.units[unit].skill.as_ref().map(|s| s.id.as_str()) == Some(S3) {
            let fs = fly_shots.clone();
            bt.on("tick", Rc::new(move |b2: &mut Battle, c: &mut Ctx| fs(b2, unit, c.dt)), 0.0, Owner::Unit(unit), false);
        }
    });
    Kit { skill: super::select_spec(b, u, None, vec![(S3, s3)]), talents: vec![rage_t, fire_t], install: Some(install),
        trait_: Some(ProfileOv { dmg_type: Some("arts".into()), ..Default::default() }), generic: false, from_tokens: false }
}
