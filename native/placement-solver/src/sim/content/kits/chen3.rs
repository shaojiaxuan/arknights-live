//! ops/op-chen3.js — 赤刃明霄陈 (char_1050_chen3) 自选 operator kit: 6★ 术战者 (近卫); every skill, both talents, the
//! trait and her module (AFT-X). Ported line by line from Stronghold-Protocol 9a46f719 (the JS file's notes hold the
//! sources and the [ASSUMED] readings): T1 形意洞照 (ATK / ASPD, 弱点伤害), T2 寒暑觉知 (a counter per second without
//! damage → a random self-heal and one held dodge, priority −1000), S1 二连击 + 沉睡 of her targets until the skill ends,
//! S2 the x-1 slashes (0.4 s apart, hand-over within 1.7, then the 【移动】 and the 6 s state), S3 the 3-12 range and the
//! sword wave (1.5 tiles/s, turns before high ground / the field's edge / 侵入点 / 保护目标).
use super::batch_b::{grid_of_json, mods};
use super::{num, select_spec, skill_rec, stat_buff, talent_bb, toggle_buff, trait_bb, up};
use crate::sim::attack::{DmgOpts, HealOpts};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::defs::Grid;
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::queries::{absolute_range_keys, TargetRule};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting, TrigEntry};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::Value;
use std::cell::RefCell;
use std::rc::Rc;

const S1: &str = "skchr_chen3_1";
const S2: &str = "skchr_chen3_2";
const S3: &str = "skchr_chen3_3";
/// The skill ranges when a record carries none (data: x-1, 3-12).
const X_1: [(f64, f64); 13] = [(2.0, 0.0), (1.0, -1.0), (1.0, 0.0), (1.0, 1.0), (0.0, -2.0), (0.0, -1.0), (0.0, 0.0), (0.0, 1.0), (0.0, 2.0), (-1.0, -1.0), (-1.0, 0.0), (-1.0, 1.0), (-2.0, 0.0)];
const R3_12: [(f64, f64); 8] = [(1.0, 0.0), (1.0, 1.0), (0.0, 0.0), (0.0, 1.0), (0.0, 2.0), (0.0, 3.0), (-1.0, 0.0), (-1.0, 1.0)];
/// skchr_chen3_2 S2MultiMeleeAttack `_triggerDelta` / dead_listener `s2_extend_time`: the time per slash.
const SLASH_IV: f64 = 0.4;
/// PRTS S2 备注: a lost target hands over to "该目标半径1.7范围内的另一个目标".
const RETARGET_RADIUS: f64 = 1.7;
/// projectile_chr_chen3_s3: speed; its terrain probe (`_hitDistance`); Terra wiki: its enemy hitbox.
const WAVE_SPEED: f64 = 1.5;
const WAVE_PROBE: f64 = 0.25;
const WAVE_HIT_RADIUS: f64 = 1.3;
/// S1's early end: a silence of hers that ends within this of the skill's planned end ended with it.
const SILENCE_SLACK: f64 = 0.1;
const AIR: TargetRule = TargetRule { can_hit_fly: true, ground_only: false, hit_sleep: false, doll_hits_fly: false };
const DASH_KEY: &str = "skill:chen3:dash";
const AFTER_KEY: &str = "skill:chen3:respawn";
const EVADE_KEY: &str = "talent:chen3:evade";

fn bb_of(chess: &Value, id: &str) -> Value { skill_rec(chess, id).and_then(|r| r.get("bb").cloned()).unwrap_or(Value::Object(Default::default())) }
/// Absolute tile keys of a skill range at the unit's tile and facing (a 技能范围 ignores 攻击距离).
fn keys_of(b: &Battle, unit: UId, grid: &Grid) -> Vec<i32> { let u = &b.units[unit]; absolute_range_keys(grid, u.tile_r, u.tile_c, u.dir, 0.0) }
/// An S2 target that left the field — dead, removed or hidden [ASSUMED: a hidden one counts as gone].
fn gone(b: &Battle, e: Option<UId>) -> bool { match e { None => true, Some(e) => { let x = &b.units[e]; !x.alive || x.removed || x.hidden } } }
/// The enemy of `list` nearest to (x, y) (body distance; ties by spawn order), or None.
fn nearest(b: &Battle, list: &[UId], x: f64, y: f64) -> Option<UId> {
    let mut best: Option<UId> = None; let mut bd = f64::INFINITY;
    for &e in list {
        let d = crate::sim::body::body_dist(&b.units[e], x, y);
        if d < bd - 1e-9 || ((d - bd).abs() <= 1e-9 && best.map(|o| b.units[e].spawn_seq < b.units[o].spawn_seq).unwrap_or(false)) { bd = d; best = Some(e); }
    }
    best
}
/// A tile S2's 【移动】 may land on: in the field, melee-deployable, free (her own tile aside), no operator lying there.
fn landable(b: &Battle, unit: UId, r: i32, c: i32) -> bool {
    if !b.grid.in_rect(r, c) || !b.grid.can_stand(r, c, false) { return false; }
    if b.down_on(r, c, None) { return false; }
    (r == b.units[unit].tile_r && c == b.units[unit].tile_c) || !b.is_reserved_tile(r, c)
}

/// S2's slashing state (unit.mem.chen3S2)
struct S2State { phase: u8, t: f64, n: f64, hits: f64, target: Option<UId>, at: Option<(i32, i32)>, lost: bool }
type S2Ref = Rc<RefCell<S2State>>;
/// S3's sword wave (unit.mem.chen3Wave)
struct Wave { x: f64, y: f64, dr: f64, dc: f64, hit: Vec<UId>, act: u64, seq: u64 }
type WaveRef = Rc<RefCell<Wave>>;
/// T2's counter (unit.mem.chen3T2)
struct T2State { count: f64, acc: f64 }
type T2Ref = Rc<RefCell<T2State>>;

/// S3's wave turns before a high tile, the map's edge — the battle's field (`rect`) —, an 侵入点 or a 保护目标.
fn wave_blocked(b: &Battle, w: &WaveRef) -> bool {
    let (r, c) = { let w = w.borrow(); (crate::jsmath::round(w.y + w.dr * WAVE_PROBE) as i32, crate::jsmath::round(w.x + w.dc * WAVE_PROBE) as i32) };
    if !b.grid.in_rect(r, c) { return true; }
    let t = b.grid.tile(r, c);
    !t.height_low || t.special.as_deref() == Some("start") || t.special.as_deref() == Some("end")
}

pub fn chen3(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let (t0, t1) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let tb = trait_bb(&chess);
    let (b1, b2, b3) = (bb_of(&chess, S1), bb_of(&chess, S2), bb_of(&chess, S3));
    let grid2: Grid = grid_of_json(skill_rec(&chess, S2).as_ref().and_then(|r| r.get("rangeGrid"))).unwrap_or_else(|| X_1.to_vec());
    let grid3: Grid = grid_of_json(skill_rec(&chess, S3).as_ref().and_then(|r| r.get("rangeGrid"))).unwrap_or_else(|| R3_12.to_vec());
    let slashes = crate::jsmath::max(1.0, num(b2.get("times"), 10.0).floor());
    let s2m: Rc<RefCell<Option<S2Ref>>> = Rc::new(RefCell::new(None));
    let wave: Rc<RefCell<Option<WaveRef>>> = Rc::new(RefCell::new(None));
    let s1_silenced: Rc<RefCell<Option<Vec<UId>>>> = Rc::new(RefCell::new(None));
    let s1_end: Rc<std::cell::Cell<f64>> = Rc::new(std::cell::Cell::new(f64::NAN));

    // S2: the selectable enemies (air too) she may slash next — around the lost target, else in her x-1
    let next_target = { let grid2 = grid2.clone(); Rc::new(move |bt: &mut Battle, unit: UId, from: (UId, f64, f64)| -> Option<UId> {
        let list = bt.foes_in_radius(from.1, from.2, RETARGET_RADIUS, false);
        let mut near = vec![];
        for e in list { if e != from.0 && bt.can_target_enemy(Some(unit), e, Some(AIR)) { near.push(e); } }
        if !near.is_empty() { return nearest(bt, &near, from.1, from.2); }
        let keys = keys_of(bt, unit, &grid2);
        let in_range: Vec<UId> = bt.enemies_in_keys(&keys, Some(unit), Some(AIR)).into_iter().filter(|&e| e != from.0).collect();
        nearest(bt, &in_range, from.1, from.2)
    }) };
    // S2: the slashing is over — the 【移动】, then the 6 s state
    let p_after = num(b2.get("chen3_s2[respawn_buff].prob"), 0.0);
    let atk_after = num(b2.get("chen3_s2[respawn_buff].atk"), 0.0);
    let land_s2 = Rc::new(move |bt: &mut Battle, unit: UId, m: &S2Ref| {
        bt.remove_buff_key(unit, DASH_KEY);
        m.borrow_mut().phase = 2;
        let (target, lost, at) = { let x = m.borrow(); (x.target, x.lost, x.at) };
        let keep = target.is_some() && !lost && !gone(bt, target) && at.is_some();
        let (r, c) = match at { Some((r, c)) if keep && landable(bt, unit, r, c) => (r, c), _ => (bt.units[unit].tile_r, bt.units[unit].tile_c) };
        bt.move_redeploy(unit, r, c, false);
        let active = bt.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false);
        if !bt.units[unit].alive || !active { return; }
        let mut bs = BuffSpec::new(AFTER_KEY); bs.mods = Some(mods(&[("atkPct", atk_after), ("dodgePhys", p_after), ("dodgeArts", p_after)])); bs.tags = vec!["skill".into()];
        bt.add_buff(unit, bs);
        let s = bt.units[unit].skill.as_mut().unwrap();
        s.time_left = crate::jsmath::max(0.01, s.duration);
    });
    // S2: one slash on the current target
    let s2_scale = num(b2.get("atk_scale"), 1.0);
    let slash = Rc::new(move |bt: &mut Battle, unit: UId, m: &S2Ref| {
        let e = m.borrow().target.unwrap();
        { let mut x = m.borrow_mut(); x.n += 1.0; x.at = Some((crate::jsmath::round(bt.units[e].y) as i32, crate::jsmath::round(bt.units[e].x) as i32)); }
        let atk = bt.units[unit].s().atk;
        bt.deal_damage(Some(unit), e, DmgOpts { amount: atk * s2_scale, typ: "arts".into(), is_skill: true, tags: vec!["skill".into(), "chen3:slash".into()], ..Default::default() });
    });
    // S2: the current target left — retarget (+1 slash, +0.4 s) or end the slashing (it was lost)
    let hand_over = { let next_target = next_target.clone(); Rc::new(move |bt: &mut Battle, unit: UId, m: &S2Ref| -> bool {
        let t = m.borrow().target.unwrap();
        let from = (t, bt.units[t].x, bt.units[t].y);
        match next_target(bt, unit, from) {
            None => { m.borrow_mut().lost = true; false }
            Some(n) => { let mut x = m.borrow_mut(); x.target = Some(n); x.lost = false; x.hits += 1.0; true }
        }
    }) };

    let s1 = { let sil = s1_silenced.clone(); let sil2 = s1_silenced.clone(); let sil3 = s1_silenced.clone(); let end1 = s1_end.clone(); let end2 = s1_end.clone();
        SkillSpec { kind: Some("duration".into()), mods: Some(mods(&[("atkPct", num(b1.get("atk"), 0.0))])),
            attack: Some(ProfileOv { hits: Some(2.0), on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| { // 特殊能力失效 until the skill ends
                let unit = c.unit;
                let t = match c.target { Some(t) => t, None => return };
                let (active, left) = bt.units[unit].skill.as_ref().map(|s| (s.active, s.time_left)).unwrap_or((false, 0.0));
                if !bt.units[t].alive || bt.units[t].side != Side::Enemy || !active { return; }
                if bt.apply_status(t, "silence", StatusOpts { duration: Some(crate::jsmath::max(0.01, left)), source: Some(unit), ..Default::default() }) {
                    if let Some(v) = sil.borrow_mut().as_mut() { if !v.contains(&t) { v.push(t); } }
                }
            })), ..Default::default() }),
            on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                let left = bt.units[c.unit].skill.as_ref().map(|s| s.time_left).unwrap_or(0.0);
                end1.set(bt.time + left); *sil2.borrow_mut() = Some(vec![]);
            })),
            on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                let unit = c.unit;
                let hit = sil3.borrow_mut().take();
                let hit = match hit { Some(h) if c.reason != "duration" => h, _ => return };
                // an early end lifts the silences she set (the ones that would have ended with it)
                let left = (if end2.get().is_finite() { end2.get() } else { 0.0 }) - bt.time + SILENCE_SLACK;
                for e in hit {
                    let list = bt.units[e].buffs.clone();
                    for s in list {
                        let rm = { let x = s.borrow(); x.key == "silence" && x.source == Some(unit) && x.time_left <= left };
                        if rm { bt.remove_buff(e, &s); }
                    }
                }
            })),
            ..Default::default() } };
    let s2 = { let (st1, st2, st3) = (s2m.clone(), s2m.clone(), s2m.clone()); let grid2 = grid2.clone();
        let (land1, land2) = (land_s2.clone(), land_s2.clone()); let ho2 = hand_over.clone();
        SkillSpec { kind: Some("duration".into()),
            on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                let unit = c.unit;
                let m: S2Ref = Rc::new(RefCell::new(S2State { phase: 1, t: 0.0, n: 0.0, hits: slashes, target: None, at: None, lost: false }));
                *st1.borrow_mut() = Some(m.clone());
                let mut bs = BuffSpec::new(DASH_KEY); bs.flags = Some(Flags::of(&["invulnerable", "noBlock", "noSp", "silence"])); bs.tags = vec!["skill".into()];
                bt.add_buff(unit, bs);
                bt.release_blocked(unit);
                let keys = keys_of(bt, unit, &grid2);
                let list = bt.enemies_in_keys(&keys, Some(unit), Some(AIR));
                let (x, y) = (bt.units[unit].x, bt.units[unit].y);
                let t = nearest(bt, &list, x, y);
                m.borrow_mut().target = t;
                if t.is_none() { land1(bt, unit, &m); }
            })),
            on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                let unit = c.unit; let dt = c.dt;
                let m = match st2.borrow().clone() { Some(m) => m, None => return };
                if m.borrow().phase != 1 { return; }
                { let s = bt.units[unit].skill.as_mut().unwrap(); s.time_left = crate::jsmath::max(0.01, s.duration) + dt; }   // the 6 s start after the move
                m.borrow_mut().t += dt;
                if gone(bt, m.borrow().target) && !ho2(bt, unit, &m) { land2(bt, unit, &m); return; }
                loop {
                    let (n, hits, t) = { let x = m.borrow(); (x.n, x.hits, x.t) };
                    if !(n < hits && t + 1e-9 >= SLASH_IV * n) { break; }
                    slash(bt, unit, &m);
                    let active = bt.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false);
                    if !bt.units[unit].alive || !active { return; }
                    if gone(bt, m.borrow().target) && !ho2(bt, unit, &m) { land2(bt, unit, &m); return; }
                }
                let (n, hits, t) = { let x = m.borrow(); (x.n, x.hits, x.t) };
                if n >= hits && t + 1e-9 >= SLASH_IV * hits { land2(bt, unit, &m); }
            })),
            on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                bt.remove_buff_key(c.unit, DASH_KEY);
                bt.remove_buff_key(c.unit, AFTER_KEY);
                *st3.borrow_mut() = None;
            })),
            ..Default::default() } };
    let s3 = { let (w1, w2) = (wave.clone(), wave.clone());
        SkillSpec { kind: Some("duration".into()),
            targeting: Some(Targeting { range_grid: Some(grid3.clone()), max_targets: Some(crate::jsmath::max(1.0, num(b3.get("attack@max_target"), 3.0).floor())), ..Default::default() }),
            attack: Some(ProfileOv { atk_scale: Some(num(b3.get("attack@atk_scale"), 1.0)), hits: Some(3.0), ..Default::default() }),   // `_additionalTimes` 2
            on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                let unit = c.unit;
                let (dr, dc) = bt.units[unit].dir.vec();
                let act = bt.units[unit].skill.as_ref().map(|s| s.activations).unwrap_or(0);
                let (x, y, seq) = (bt.units[unit].x, bt.units[unit].y, bt.units[unit].deploy_seq);
                *w1.borrow_mut() = Some(Rc::new(RefCell::new(Wave { x, y, dr: dr as f64, dc: dc as f64, hit: vec![], act, seq })));
            })),
            on_end: Some(Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| { *w2.borrow_mut() = None; })),
            ..Default::default() } };
    let skill = select_spec(b, u, None, vec![(S1, s1), (S2, s2), (S3, s3)]);

    // S2's slashes replace her attacks
    let st_can = s2m.clone();
    let trait_ = ProfileOv { can_attack: Some(Rc::new(move |_bt: &mut Battle, _u: UId| !st_can.borrow().as_ref().map(|m| m.borrow().phase == 1).unwrap_or(false))), ..Default::default() };

    let (t0a, t0s) = (num(t0.get("atk"), 0.0), num(t0.get("attack_speed"), 0.0));
    let st = crate::jsmath::max(1.0, num(t1.get("stack_time"), 7.0).floor());
    let lo = num(t1.get("heal_atk_scale_min"), 0.0);
    let hi = num(t1.get("heal_atk_scale_max"), lo + 1.0);
    let tb_as = num(tb.get("attack_speed"), 0.0);
    let ratio = num(b3.get("hp_ratio"), 0.0);
    let min_scale = num(b3.get("projectile_min_atk_scale"), 0.0);
    let (st_imm, wave_t) = (s2m.clone(), wave.clone());
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 形意洞照: ATK / ASPD; every physical / arts damage of hers is 弱点伤害
                stat_buff(bt, unit, "talent:chen3:insight", mods(&[("atkPct", t0a), ("aspd", t0s)]));
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) { return; }
                    let t = match c.target { Some(t) => t, None => return };
                    if b2.units[t].side != Side::Enemy { return; }
                    if let Some(d) = c.info.clone() { crate::sim::content::items::weakness_retype(b2, &d, unit, t); }
                }), 5.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 寒暑觉知: every stack_time s without damage: a random self-heal and one held dodge
                let grant_dodge = Rc::new(move |b2: &mut Battle| {
                    let mut bs = BuffSpec::new(EVADE_KEY); bs.source = Some(unit); bs.refresh = Some(Refresh::Keep); bs.injury_priority = -1000.0;
                    bs.injury_fn = Some(Rc::new(move |b3: &mut Battle, ev: &mut crate::sim::attack::InjuryEvent| {
                        if (ev.typ == "phys" || ev.typ == "arts") && ev.dodge(b3, None) { let bf = ev.buff.clone(); b3.remove_buff(unit, &bf); }
                    }));
                    b2.add_buff(unit, bs);
                });
                let fresh = || -> T2Ref { Rc::new(RefCell::new(T2State { count: 0.0, acc: 0.0 })) };
                let t2: Rc<RefCell<Option<T2Ref>>> = Rc::new(RefCell::new(Some(fresh())));
                // a 【移动】 (S2) keeps it — the dodge by PRTS, the counter as the engine's 【移动】 keeps the rest
                { let t2 = t2.clone(); let gd = grant_dodge.clone();
                  bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.unit != Some(unit) { return; }
                    let held = b2.units[unit].find_buff(EVADE_KEY).is_some();
                    b2.remove_buff_key(unit, EVADE_KEY);
                    if crate::jsv::truthy(c.extra.get("move")) { if held { gd(b2); } }
                    else { *t2.borrow_mut() = Some(fresh()); }
                  }), 0.0, Owner::Unit(unit), false); }
                { let t2 = t2.clone(); let gd = grant_dodge.clone();
                  bt.on("tick", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let m = t2.borrow().clone();
                    let m = match m { Some(m) if up(b2, unit) => m, _ => return };
                    m.borrow_mut().acc += c.dt;
                    while m.borrow().acc >= 1.0 - 1e-9 { // loop-cap: fixed simulation dt adds to acc; each iteration subtracts one second
                        { let mut x = m.borrow_mut(); x.acc -= 1.0; x.count += 1.0; if x.count < st { continue; } x.count = 0.0; }
                        gd(b2);
                        let pct = lo + b2.rng.int(crate::jsmath::max(1.0, (hi - lo).floor()));
                        let atk = b2.units[unit].s().atk;
                        b2.heal(unit, unit, atk * pct / 100.0, HealOpts { self_: true, ..Default::default() });
                    }
                  }), 0.0, Owner::Unit(unit), false); }
                { let t2 = t2.clone();
                  bt.on("damageApplied", Rc::new(move |_b2: &mut Battle, c: &mut Ctx| {
                    let m = match t2.borrow().clone() { Some(m) => m, None => return };
                    if c.target != Some(unit) || !(c.amount > 0.0) { return; }
                    let mut x = m.borrow_mut(); x.count = 0.0; x.acc = 0.0;
                  }), 0.0, Owner::Unit(unit), false); }
            }),
        ],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            // AFT-X “记忆残页”: 未阻挡敌人时攻击速度+8
            if tb_as != 0.0 && !tb_as.is_nan() { toggle_buff(bt, unit, "trait:chen3:unblocked", Rc::new(|b2: &mut Battle, x: UId| b2.units[x].blocking.is_empty()), mods(&[("aspd", tb_as)])); }
            // S2: 眩晕 / 冻结 immunity while she slashes
            { let st = st_imm.clone();
              bt.on("beforeStatus", Rc::new(move |_b2: &mut Battle, c: &mut Ctx| {
                if c.target != Some(unit) { return; }
                let slashing = st.borrow().as_ref().map(|m| m.borrow().phase == 1).unwrap_or(false);
                if slashing && matches!(c.status.as_deref(), Some("stun") | Some("freeze")) { c.cancel = true; }
              }), 0.0, Owner::Unit(unit), false); }
            // S3: the sword wave
            if bt.units[unit].skill.as_ref().map(|s| s.id != S3).unwrap_or(true) { return; }
            // PRTS: the sword wave hits air; its selectable targets open the ACTIVE_RANGE automation too ([ASSUMED] the
            // expanded attack grid plus the permanent range extension)
            { let g3 = grid3.clone();
              bt.skill_add_trigger_range(unit, Rc::new(move |b2: &mut Battle, x: UId| {
                let ext = { let e = b2.units[x].s().base_range_extend; if e != 0.0 && !e.is_nan() { e } else { 0.0 } };
                let un = &b2.units[x];
                vec![TrigEntry::Prof(absolute_range_keys(&g3, un.tile_r, un.tile_c, un.dir, ext), AIR)]
              }), false); }
            let wv = wave_t.clone();
            bt.on("tick", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let w = match wv.borrow().clone() { Some(w) => w, None => return };
                let dt = c.dt;
                let (alive, seq, act) = (up(b2, unit), b2.units[unit].deploy_seq, b2.units[unit].skill.as_ref().map(|s| (s.active, s.activations)));
                let ok = { let x = w.borrow(); alive && seq == x.seq && matches!(act, Some((true, a)) if a == x.act) };
                if !ok { *wv.borrow_mut() = None; return; }
                let mut i = 0;
                while i < 4 && wave_blocked(b2, &w) {   // turn 90° clockwise (row up, col right)
                    let mut x = w.borrow_mut();
                    let dr = x.dr;
                    x.dr = 0.0 - x.dc;    // (`0 - x`: never a negative zero)
                    x.dc = dr;
                    x.hit.clear();
                    i += 1;
                }
                if !wave_blocked(b2, &w) { let mut x = w.borrow_mut(); x.x += x.dc * WAVE_SPEED * dt; x.y += x.dr * WAVE_SPEED * dt; }
                let (wx, wy) = { let x = w.borrow(); (x.x, x.y) };
                for e in b2.foes_in_radius(wx, wy, WAVE_HIT_RADIUS, false) {
                    if w.borrow().hit.contains(&e) || !b2.can_target_enemy(Some(unit), e, Some(AIR)) { continue; }
                    w.borrow_mut().hit.push(e);
                    let atk = b2.units[unit].s().atk;
                    let amount = crate::jsmath::max(ratio * b2.units[e].hp, min_scale * atk);
                    b2.deal_damage(Some(unit), e, DmgOpts { amount, typ: "arts".into(), is_skill: true, tags: vec!["skill".into(), "chen3:wave".into()], ..Default::default() });
                    let same = wv.borrow().as_ref().map(|x| Rc::ptr_eq(x, &w)).unwrap_or(false);
                    if !b2.units[unit].alive || !same { return; }
                }
            }), 0.0, Owner::Unit(unit), false);
        })),
        trait_: Some(trait_),
        generic: false,
        from_tokens: false,
    }
}
