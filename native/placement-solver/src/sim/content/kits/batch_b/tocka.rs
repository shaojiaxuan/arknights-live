//! op-tocka.js — 冻河 (char_4244_tocka): S3 (bot loadout: a trigger effect on the ally of her range with the highest SP
//! ratio — fired by its holder's skill start: decaying ATK on both, then moved on; SP to its holder each second of S3);
//! talents 夜的哑然 (SP + a heal at each firing) / 雪的印痕 (the armed attack bursts: splash, 虚弱, arts DoT); trait onEachHit.
use super::{allies_in_grid_of, ally_selectable, mods, skill_on};
use crate::sim::attack::{DmgOpts, HealOpts};
use crate::sim::content::kits::{give_sp, num, rec_bb, selected_skill_id, skill_rec, talent_bb, up};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::professions::{EachHit, OnHitStatus};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const S3: &str = "skchr_tocka_3";
const ASPD: &str = "tocka:s2:aspd:";
const ATK: &str = "tocka:s3:atk:";
const SNOW_READY: &str = "tocka:snow";
const SNOW_DOT: &str = "tocka:snow:";
const SHOT_MAX_AGE: f64 = 10.0;

fn effect_key(b: &Battle, kind: &str, tocka: UId) -> String { format!("tocka:{}:{}", kind, b.units[tocka].id) }
fn is_op(b: &Battle, a: UId) -> bool { b.units[a].kind == Kind::Op }
/// later(a, b): b.aggroSeq − a.aggroSeq || b.id − a.id
fn later(b: &Battle, x: UId, y: UId) -> [f64; 2] { [b.units[y].aggro_seq as f64 - b.units[x].aggro_seq as f64, b.units[y].id as f64 - b.units[x].id as f64] }
/// activeSkill(u): a skill that is not missing / passive
fn active_skill(b: &Battle, u: UId) -> bool {
    match b.units[u].skill.as_ref() { Some(s) => !s.no_skill && s.kind != "passive" && s.def.as_ref().map(|d| d.skill_type.to_uppercase()).unwrap_or_default() != "PASSIVE", None => false }
}
/// spRatio(u): spTotal / (maxCharges × spCost)
fn sp_ratio(b: &mut Battle, u: UId) -> f64 {
    if !active_skill(b, u) { return 0.0; }
    let mc = b.units[u].skill.as_ref().unwrap().max_charges;
    let cap = mc * b.skill_sp_cost(u);
    if cap > 0.0 { b.skill_sp_total(u) / cap } else { 0.0 }
}
/// syncAutoOpen(u)
fn sync_auto_open(b: &mut Battle, u: UId) {
    if b.units[u].skill.is_none() { return; }
    let on = b.units[u].alive && b.units[u].buffs.iter().any(|x| x.borrow().key.starts_with(ASPD));
    let auto = b.units[u].mem.get("tockaAutoOpen").and_then(|x| x.as_bool()).unwrap_or(false);
    let manual = b.units[u].skill.as_ref().unwrap().manual;
    if on && manual && !auto { b.units[u].mem.insert("tockaAutoOpen".into(), json!(true)); b.units[u].skill.as_mut().unwrap().manual = false; }
    else if !on && auto { b.units[u].mem.insert("tockaAutoOpen".into(), json!(false)); b.units[u].skill.as_mut().unwrap().manual = true; }
}

/// a placed effect's data.fire, per 冻河: (battle, holder, kind)
type FireFn = Rc<dyn Fn(&mut Battle, UId, &str)>;
type Registry = Rc<RefCell<Vec<(UId, FireFn)>>>;
fn registry(b: &mut Battle) -> Registry {
    if let Some(r) = b.ext.get("tocka:fire").and_then(|x| x.clone().downcast::<RefCell<Vec<(UId, FireFn)>>>().ok()) { return r; }
    let r: Registry = Default::default();
    b.ext.insert("tocka:fire", r.clone());
    r
}
/// fire(battle, holder, buff, ctx): off its holder first (一次性), then what it does
fn fire(b: &mut Battle, holder: UId, buff: &BuffRef) -> bool {
    if !b.units[holder].buffs.iter().any(|x| Rc::ptr_eq(x, buff)) { return false; }
    b.remove_buff(holder, buff);
    let (tocka, kind) = { let d = &buff.borrow().data; (d.get("tocka").and_then(|x| x.as_u64()).map(|x| x as UId), d.get("kind").and_then(|x| x.as_str()).unwrap_or("").to_string()) };
    let f = tocka.and_then(|t| registry(b).borrow().iter().find(|x| x.0 == t).map(|x| x.1.clone()));
    if let Some(f) = f { f(b, holder, &kind); }
    true
}
/// heldEffect(battle, tocka, kind)
fn held_effect(b: &Battle, tocka: UId, kind: &str) -> Option<(UId, BuffRef)> {
    let key = effect_key(b, kind, tocka);
    for &a in &b.ally_units {
        if !b.units[a].alive || !b.units[a].deployed { continue; }
        if let Some(bf) = b.units[a].find_buff(&key) { return Some((a, bf)); }
    }
    None
}
/// installShared(battle): skill starts fire the S2 / S3 effects; a unit leaving syncs its auto-open
fn install_shared(b: &mut Battle) {
    if b.mem.contains_key("once:tocka:effects") { return; }
    b.mem.insert("once:tocka:effects".into(), json!(true));
    b.on("skillStart", Rc::new(|bt: &mut Battle, c: &mut Ctx| {
        let u = match c.unit { Some(u) => u, None => return };
        for bf in bt.units[u].buffs.clone() {
            if bf.borrow().data.get("tockaOn").and_then(|x| x.as_str()) == Some("skillStart") { fire(bt, u, &bf); }
        }
    }), 0.0, Owner::None, false);
    b.on("death", Rc::new(|bt: &mut Battle, c: &mut Ctx| { if let Some(u) = c.unit { sync_auto_open(bt, u); } }), 0.0, Owner::None, false);
}
/// decayingAtk(battle, u, key, init, dec, dur, source)
fn decaying_atk(b: &mut Battle, u: UId, key: &str, init: f64, dec: f64, dur: f64, source: UId) {
    if !(init > 0.0) || !(dur > 0.0) { return; }
    let mut bs = BuffSpec::new(key); bs.duration = Some(dur); bs.mods = Some(mods(&[("atkPct", init)])); bs.interval = 1.0; bs.source = Some(source);
    bs.data.insert("v".into(), json!(init)); bs.tags = vec!["skill".into()];
    bs.on_tick = Some(Rc::new(move |bt: &mut Battle, unit: UId, buff: &BuffRef, _dt: f64| {
        let v = crate::jsmath::max(0.0, buff.borrow().data.get("v").and_then(|x| x.as_f64()).unwrap_or(f64::NAN) - dec);
        { let mut bf = buff.borrow_mut(); bf.data.insert("v".into(), json!(v)); bf.mods = Some(mods(&[("atkPct", v)])); }
        bt.units[unit].mark_dirty();
    }));
    b.add_buff(u, bs);
}

pub fn tocka(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S3) { todo!("tocka skill {:?}", sid); }
    let (t0, t1) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let b3 = rec_bb(skill_rec(&chess, S3).as_ref());
    let snow_radius = num(t1.get("attack@projectile_range"), 0.0);
    let (weak_val, weak_dur) = (num(t1.get("attack@t2_atk"), 0.0).abs(), num(t1.get("attack@t2_buff_duration"), 0.0));
    let dot_scale = num(t1.get("attack@t2_magic_atk_scale"), 0.0);
    let (t0_sp, t0_hs) = (num(t0.get("sp"), 0.0), num(t0.get("heal_scale"), 0.0));
    let (init, dec, bdur, bonus_sp) = (num(b3.get("bonus_init_atk"), 0.0), num(b3.get("bonus_atk_dec_per_sec"), 0.0), num(b3.get("bonus_duration"), 0.0), num(b3.get("bonus_sp"), 0.0));
    let (s3_scale, s3_stun) = (num(b3.get("attack@atk_scale"), 1.0), num(b3.get("attack@stun"), 0.0));

    // byRatio(battle, unit, holder): another ally operator of her range than `holder`, the highest true SP ratio first
    fn by_ratio(b: &mut Battle, unit: UId, holder: Option<UId>) -> Vec<UId> {
        let list: Vec<UId> = allies_in_grid_of(b, unit, None).into_iter().filter(|&a| is_op(b, a) && a != unit && Some(a) != holder).collect();
        let mut keyed: Vec<(UId, f64)> = list.iter().map(|&a| (a, sp_ratio(b, a))).collect();
        keyed.sort_by(|x, y| { let l = later(b, x.0, y.0); crate::sim::queries::js_chain(&[y.1 - x.1, l[0], l[1]]) });
        keyed.into_iter().map(|x| x.0).collect()
    }
    // night(battle, tocka): 夜的哑然
    let night = move |bt: &mut Battle, tocka: UId| {
        if !up(bt, tocka) { return; }
        give_sp(bt, tocka, t0_sp, "talent");
        let keys = bt.units[tocka].range_keys.clone();
        let inj = bt.injured_allies_in_keys(&keys, tocka, false);
        let mut list = vec![];
        for a in inj { if is_op(bt, a) && ally_selectable(bt, a, tocka) { list.push(a); } }
        let mut keyed: Vec<(UId, f64)> = list.iter().map(|&a| (a, bt.units[a].hp_ratio())).collect();
        keyed.sort_by(|x, y| { let l = later(bt, x.0, y.0); crate::sim::queries::js_chain(&[x.1 - y.1, l[0], l[1]]) });
        if let Some(&(t, _)) = keyed.first() { if t0_hs > 0.0 { let a = bt.units[tocka].s().atk; bt.heal(tocka, t, a * t0_hs, HealOpts::default()); } }
    };
    // place(battle, tocka, holder, kind, applied)
    fn place(b: &mut Battle, tocka: UId, holder: UId, kind: &str, applied: bool) {
        let mut bs = BuffSpec::new(&effect_key(b, kind, tocka)); bs.source = Some(tocka); bs.tags = vec!["skill".into(), "tocka:effect".into()];
        bs.data.insert("tocka".into(), json!(tocka)); bs.data.insert("kind".into(), json!(kind));
        bs.data.insert("tockaOn".into(), json!(if kind == "s1" { "damage" } else { "skillStart" }));
        if kind == "s1" || kind == "s2" { todo!("tocka {} effect", kind); }
        b.add_buff(holder, bs);
        if applied && up(b, tocka) { let mut s = BuffSpec::new(SNOW_READY); s.tags = vec!["talent".into()]; b.add_buff(tocka, s); }
    }
    let fire_fn: FireFn = Rc::new(move |bt: &mut Battle, holder: UId, kind: &str| {
        let tocka = u;
        match kind {
            "s3" => {
                let key = format!("{}{}", ATK, bt.units[tocka].id);
                decaying_atk(bt, holder, &key, init, dec, bdur, tocka);
                if up(bt, tocka) {
                    decaying_atk(bt, tocka, &key, init, dec, bdur, tocka);
                    if let Some(&next) = by_ratio(bt, tocka, Some(holder)).first() { place(bt, tocka, next, "s3", false); }
                }
            }
            k => todo!("tocka {} effect", k),
        }
        night(bt, tocka);
    });

    let acc = Rc::new(Cell::new(0.0));
    let s3 = SkillSpec {
        kind: Some("duration".into()),
        // S3 前摇 (12-20 S3_WINDUP): the 黄条 on frame 24 of the cast
        windup: Some(crate::sim::skills::CastVal::N(24.0 / 30.0)),
        mods: Some(mods(&[("aspd", num(b3.get("attack_speed"), 0.0))])),
        targeting: Some(Targeting { max_targets: Some(crate::jsmath::max(1.0, num(b3.get("attack@max_target"), 1.0).floor())), ..Default::default() }),
        attack: Some(ProfileOv { atk_scale: Some(s3_scale), on_hit_status: Some(OnHitStatus { key: "stun".into(), duration: s3_stun, value: None }), ..Default::default() }),
        on_start: Some({ let acc = acc.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            acc.set(0.0);
            if let Some((h, bf)) = held_effect(bt, unit, "s3") { fire(bt, h, &bf); return; }
            if let Some(&a) = by_ratio(bt, unit, None).first() { place(bt, unit, a, "s3", true); }
        }) }),
        on_tick: Some({ let acc = acc.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            acc.set(acc.get() + c.dt);
            while acc.get() >= 1.0 - 1e-9 {
                acc.set(acc.get() - 1.0);
                if let Some((h, _)) = held_effect(bt, c.unit, "s3") { give_sp(bt, h, bonus_sp, "skill"); }
            }
        }) }),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, None, vec![(S3, s3)]);
    // the shot queues (unit.mem.tockaShots): enemy id → [(snow, t)], in insertion order
    let shots: Rc<RefCell<Option<Vec<(u32, Vec<(bool, f64)>)>>>> = Rc::new(RefCell::new(None));
    let snow_burst = move |bt: &mut Battle, unit: UId, main: UId, hc: &EachHit| {
        let s3 = hc.is_skill && bt.units[unit].skill.as_ref().map(|s| s.id == S3).unwrap_or(false);
        let scale = (if s3 { s3_scale } else { 1.0 }) * bt.units[unit].s().atk_scale_mul;
        let typ = if bt.units[unit].profile.as_ref().map(|p| p.dmg_type == "arts").unwrap_or(false) { "arts" } else { "phys" };
        let mut hit = if bt.units[main].alive { vec![main] } else { vec![] };
        if snow_radius > 0.0 {
            let (mx, my) = (bt.units[main].x, bt.units[main].y);
            for e in bt.foes_in_radius(mx, my, snow_radius, true) {
                if e == main { continue; }
                let atk = bt.units[unit].s().atk;
                bt.deal_damage(Some(unit), e, DmgOpts { amount: atk * scale, typ: typ.into(), is_attack: true, is_splash: true, is_skill: hc.is_skill, attack_id: hc.attack_id, tags: vec!["talent".into(), "tocka:snow".into()], ..Default::default() });
                if bt.units[e].alive { hit.push(e); }
            }
        }
        for e in hit {
            if weak_val > 0.0 && weak_dur > 0.0 { bt.apply_status(e, "weaken", StatusOpts { duration: Some(weak_dur), value: Some(weak_val), source: Some(unit), ..Default::default() }); }
            if dot_scale > 0.0 && weak_dur > 0.0 {
                // tocka_mx_a[t2_dot] (12-20): the tick value is fixed at the start (cached ATK × scale); a reapply extends it, the
                // higher value kept
                let amount = bt.units[unit].s().atk * dot_scale;
                let key = format!("{}{}", SNOW_DOT, bt.units[unit].id);
                let cur = bt.units[e].find_buff(&key).filter(|c| c.borrow().time_left > 1e-6);
                if let Some(cur) = cur {
                    let mut c = cur.borrow_mut();
                    c.time_left = crate::jsmath::max(c.time_left, weak_dur);
                    c.duration = crate::jsmath::max(c.duration, weak_dur);
                    let old = num(c.data.get("amount"), 0.0);
                    c.data.insert("amount".into(), serde_json::json!(crate::jsmath::max(old, amount)));
                } else {
                    let mut bs = BuffSpec::new(&key); bs.duration = Some(weak_dur); bs.interval = 1.0; bs.source = Some(unit); bs.tags = vec!["talent".into(), "dot".into()];
                    bs.data.insert("amount".into(), serde_json::json!(amount));
                    bs.on_tick = Some(Rc::new(move |b2: &mut Battle, t: UId, bf: &BuffRef, _dt: f64| {
                        let amt = num(bf.borrow().data.get("amount"), 0.0);
                        b2.deal_damage_req(Some(unit), Some(unit), t, DmgOpts { amount: amt, typ: "arts".into(), attack_type: Some("BUFF".into()), can_dodge: Some(false), tags: vec!["talent".into(), "dot".into(), "tocka:snow".into()], ..Default::default() }, None);
                    }));
                    bt.add_buff(e, bs);
                }
            }
            if s3 && e != main { bt.apply_status(e, "stun", StatusOpts { duration: Some(s3_stun), source: Some(unit), ..Default::default() }); }
        }
    };
    let shots2 = shots.clone();
    let each: crate::sim::professions::EachHitFn = Rc::new(move |bt: &mut Battle, unit: UId, victim: UId, hc: &EachHit| {
        if hc.kind != "main" { return; }
        let vid = bt.units[victim].id;
        let now = bt.time;
        let shot = {
            let mut g = shots2.borrow_mut();
            let m = match g.as_mut() { Some(m) => m, None => return };
            let i = match m.iter().position(|x| x.0 == vid) { Some(i) => i, None => return };
            let q = &mut m[i].1;
            while !q.is_empty() && q[0].1 < now - SHOT_MAX_AGE { q.remove(0); }
            let shot = if q.is_empty() { None } else { Some(q.remove(0)) };
            if q.is_empty() { m.remove(i); }
            shot
        };
        if let Some((true, _)) = shot { snow_burst(bt, unit, victim, hc); }
    });
    Kit {
        skill,
        trait_: Some(ProfileOv { trait_on_each_hit: Some(each), ..Default::default() }),
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 雪的印痕: the armed attack's shots, queued at launch
                let sh = shots.clone();
                bt.on("attack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.attacker != Some(unit) || c.targets.is_empty() { return; }
                    let snow = b2.units[unit].find_buff(SNOW_READY).is_some();
                    if snow { b2.remove_buff_key(unit, SNOW_READY); }
                    let now = b2.time;
                    let mut g = sh.borrow_mut();
                    let m = g.get_or_insert_with(Vec::new);
                    for &t in &c.targets {
                        let id = b2.units[t].id;
                        match m.iter_mut().find(|x| x.0 == id) { Some(x) => x.1.push((snow, now)), None => m.push((id, vec![(snow, now)])) }
                    }
                }), 0.0, Owner::Unit(unit), false);
                let sh = shots.clone();
                bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let e = match c.unit { Some(e) => e, None => return };
                    if b2.units[e].side != Side::Enemy { return; }
                    let id = b2.units[e].id;
                    if let Some(m) = sh.borrow_mut().as_mut() { m.retain(|x| x.0 != id); }
                }), 0.0, Owner::Unit(unit), false);
            }),
        ],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            install_shared(bt);
            let reg = registry(bt);
            reg.borrow_mut().push((unit, fire_fn.clone()));
            let _ = skill_on;
            // (S1 / S2 only: the AUTO cast at full SP with a legal target)
        })),
        ..Default::default()
    }
}
