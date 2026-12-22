//! ops/op-morphs.js — 莫菲丝 (char_4152_morphs) 自选 operator kit: 6★ 塑灵术师 (术师) of 规程 V3_1_1's pool; every skill, both
//! talents, the trait, the module SOC-X and the kit of her summon 卡尔顿 (token_10073_morphs_ghost). Ported line by line
//! from Stronghold-Protocol 9a46f719 (§37.415; the JS file's notes hold the sources and the [ASSUMED] readings):
//! - trait: her 卡尔顿's blocked enemies are her targets too (setExtraRange each tick; S1 / S2 also open on them,
//!   attack-only trigger range); SOC-X × atk_scale on an enemy one of her 卡尔顿 blocks;
//! - T1 卡尔顿一箩筐: a knock-out on her own range summons one (its tile first, else a random free melee tile of her range,
//!   those with an enemy first); at the cap / no tile one 卡尔顿 gets a stack (block +1, a lethal hit only takes the
//!   stack); a 卡尔顿's respawn (spawn_prob; certain for S1 / S3 attack damage, tag `morphs:sure`);
//! - T2 碰碰撞圆舞曲: each 「卡尔顿被击倒」 throws it at a random enemy of the twelve tiles around (3 tiles/s), then
//!   ATK × damage_scale arts every interval s for damage_duration; 【圆舞曲】 stacks (RES ignore per stack) from her 卡尔顿's
//!   damage and the collision ticks;
//! - S1: ATK × base_atk_scale × (1 + extra_atk_scale × n) on every enemy and 卡尔顿 of her range, n = the stored knock-outs;
//! - S2: ATK / ASPD / targets, 沉睡 rolls on her and her 卡尔顿's damage, every 沉睡 becomes 噩梦 (stun, wakes at 40 % of max
//!   HP taken: a 1.5 burst around it, and a 卡尔顿 on its tile at entry), 噩梦 targets first;
//! - S3: 3-21, splash 1.5 (and on her own 卡尔顿), 4 summons at the cast, extra summons on knock-outs, 90 % of each
//!   physical / arts hit she takes moves to the lowest-HP 卡尔顿 on the field (any 莫菲丝's) as 无来源 HP loss.
use super::batch_b::{grid_of_json, mods};
use super::{body_in_range, num, select_spec, skill_rec, talent_bb, trait_bb, up};
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::queries::absolute_range_keys;
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting, TrigEntry};
use crate::sim::status::StatusOpts;
use crate::sim::summons::SpawnOpts;
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use serde_json::Value;
use std::cell::RefCell;
use std::rc::Rc;

const S1: &str = "skchr_morphs_1";
const S2: &str = "skchr_morphs_2";
const S3: &str = "skchr_morphs_3";
pub const KALTON: &str = "token_10073_morphs_ghost";
const STACK_KEY: &str = "morphs:stack";
const NIGHTMARE_KEY: &str = "morphs:nightmare";
/// Damage of S1 / S3 attacks on a 卡尔顿: its respawn is certain (T1 spawn_prob_morphs).
const SURE_TAG: &str = "morphs:sure";
/// 术语释义 噩梦 "受到相当于最大生命值40%的伤害时会惊醒" (no blackboard key).
const NIGHTMARE_WAKE: f64 = 0.4;
/// S2 wake burst "对其周围": no radius in the data [ASSUMED: 1.5, her other areas' radius].
const WAKE_RADIUS: f64 = 1.5;
/// S3 splash radius (PRTS 备注 "攻击溅射半径1.5").
const S3_SPLASH_RADIUS: f64 = 1.5;
/// T2 collision: PRTS "弹道飞行速度3.0"; "索敌范围为周围十二格" (Manhattan ≤ 2).
const CRASH_SPEED: f64 = 3.0;
const CRASH_REACH: i32 = 2;

fn bb_of(chess: &Value, id: &str) -> Value { skill_rec(chess, id).and_then(|r| r.get("bb").cloned()).unwrap_or(Value::Object(Default::default())) }
fn tile_key(r: i32, c: i32) -> i32 { r * COLS + c }
fn skill_on(b: &Battle, u: UId, id: &str) -> bool { b.units[u].skill.as_ref().map(|s| s.id == id && s.active).unwrap_or(false) }
/// list.sort((a, b) => a.hp - b.hp || aggroCmp(a, b)) (stable)
fn sort_hp_aggro(b: &mut Battle, list: &mut Vec<UId>) {
    let keys: Vec<(UId, f64, f64, f64)> = list.iter().map(|&u| { let t = b.units[u].s().taunt; let x = &b.units[u];
        (u, x.hp, if t.is_nan() { 0.0 } else { t }, if x.aggro_seq != 0 { x.aggro_seq as f64 } else { x.deploy_seq as f64 }) }).collect();
    let mut k = keys;
    k.sort_by(|p, q| crate::sim::queries::js_chain(&[p.1 - q.1, if p.2 != q.2 { q.2 - p.2 } else { q.3 - p.3 }]));
    *list = k.into_iter().map(|x| x.0).collect();
}
/// Her own attack range (no extra keys): the live grid behind her rangeKeys (queries.js _refreshRange liveRangeGrid: the
/// running skill's grid, or her own while it only selects, grown by the extend of the last refresh; her own grid before
/// the first refresh)
fn own_range(b: &Battle, u: UId) -> Vec<i32> {
    let x = &b.units[u];
    let own_grid = if x.range_grid.is_empty() { vec![(0.0, 0.0)] } else { x.range_grid.clone() };
    let (grid, ext) = match x.range_extend_seen {
        None => (own_grid, 0.0),
        Some((re, _)) => {
            let tg = x.skill.as_ref().filter(|s| s.active).and_then(|s| s.spec.as_ref().and_then(|sp| sp.targeting.clone()));
            match tg {
                Some(t) if t.show_own_range => (own_grid, re),
                Some(t) => (t.range_grid.clone().unwrap_or(own_grid), (if t.no_range_extend { 0.0 } else { re }) + t.range_extend),
                None => (own_grid, re),
            }
        }
    };
    absolute_range_keys(&grid, x.tile_r, x.tile_c, x.dir, ext)
}

#[derive(Default)]
struct St {
    ghosts: Vec<UId>, s1: f64,
    /// 【圆舞曲】 stacks of hers per enemy
    waltz: Vec<(UId, f64)>,
    /// T2's running damage series per enemy
    crash: Vec<(UId, SchedRef)>,
    /// 噩梦 entries: (enemy, taken, wake)
    nightmares: Vec<(UId, f64, f64)>,
}

struct M {
    max_cnt: f64, respawn_p: f64, sure_p: f64, crash_scale: f64, crash_every: f64, crash_dur: f64, pen_per: f64, pen_max: f64,
    trait_scale: f64, s1_max: f64,
    s2_cnt_add: f64, s3_cnt_add: f64, s3_spawn_prob: f64, wake_scale: f64,
    st: RefCell<St>,
}
type MRef = Rc<M>;

impl M {
    fn ghosts_up(&self, b: &Battle) -> Vec<UId> { self.st.borrow().ghosts.iter().copied().filter(|&g| up(b, g)).collect() }
    fn has_ghost(&self, g: UId) -> bool { self.st.borrow().ghosts.contains(&g) }
    /// The 卡尔顿 cap now: max_token_cnt + the running S2 / S3's talent@skill_token_cnt_add.
    fn cap_of(&self, b: &Battle, unit: UId) -> f64 {
        self.max_cnt + (if skill_on(b, unit, S2) { self.s2_cnt_add } else { 0.0 }) + (if skill_on(b, unit, S3) { self.s3_cnt_add } else { 0.0 })
    }
}
fn tile_free(b: &Battle, r: i32, c: i32) -> bool { b.grid.in_rect(r, c) && !b.is_reserved_tile(r, c) && b.grid.can_stand(r, c, false) }
/// Free low melee tiles of her range, those with an enemy first (死芒's selector [ASSUMED]); `avoid` = a tile to skip.
fn spawn_tiles(b: &Battle, unit: UId, avoid: Option<(i32, i32)>) -> Vec<(i32, i32)> {
    let mut free = vec![]; let mut with_enemy = vec![];
    for k in own_range(b, unit) {
        let (r, c) = (k.div_euclid(COLS), k % COLS);
        if avoid == Some((r, c)) { continue; }
        if !tile_free(b, r, c) { continue; }
        free.push((r, c));
        if b.enemies.iter().any(|&e| { let x = &b.units[e]; x.alive && !x.hidden && crate::jsmath::round(x.y) as i32 == r && crate::jsmath::round(x.x) as i32 == c }) { with_enemy.push((r, c)); }
    }
    if !with_enemy.is_empty() { with_enemy } else { free }
}
/// T1's stack on one 卡尔顿 not yet stacked (the lowest HP, then the higher 仇恨值); false when every one is.
fn stack_one(m: &MRef, b: &mut Battle, _unit: UId) -> bool {
    let mut list: Vec<UId> = m.ghosts_up(b).into_iter().filter(|&g| b.units[g].find_buff(STACK_KEY).is_none()).collect();
    sort_hp_aggro(b, &mut list);
    let g = match list.first() { Some(&g) => g, None => return false };
    let mut bs = BuffSpec::new(STACK_KEY); bs.mods = Some(mods(&[("blockCnt", 1.0)])); bs.persist = true; bs.allow_dead = true; bs.tags = vec!["talent".into()];
    b.add_buff(g, bs);
    true
}
/// One summon (T1's logic): a new 卡尔顿 on `hint` (a free melee tile — of her range unless `anywhere`) or a random tile
/// of her range; at the cap or with no tile, the stack instead.
fn summon(m: &MRef, b: &mut Battle, unit: UId, hint: Option<(i32, i32)>, anywhere: bool, avoid: Option<(i32, i32)>) -> Option<UId> {
    if !up(b, unit) { return None; }
    if (m.ghosts_up(b).len() as f64) < m.cap_of(b, unit) {
        let mut tile = hint.filter(|&(r, c)| tile_free(b, r, c) && (anywhere || own_range(b, unit).contains(&tile_key(r, c))));
        if tile.is_none() { let opts = spawn_tiles(b, unit, avoid); tile = b.rng.pick_idx(opts.len()).map(|i| opts[i]); }
        if let Some((r, c)) = tile {
            let dir = b.units[unit].dir;
            let g = b.spawn_token_with(unit, KALTON, r, c, SpawnOpts { kit: Some(ghost_kit(m.clone(), unit)), dir: Some(dir), any_source: true, ..Default::default() });
            if let Some(g) = g {
                let live: Vec<UId> = m.ghosts_up(b);
                let mut st = m.st.borrow_mut();
                st.ghosts = live; st.ghosts.push(g);
                return Some(g);
            }
        }
    }
    stack_one(m, b, unit);
    None
}
/// One 【圆舞曲】 of hers on `e`.
fn add_waltz(m: &MRef, e: UId) {
    let mut st = m.st.borrow_mut();
    let max = m.pen_max;
    match st.waltz.iter_mut().find(|x| x.0 == e) { Some(x) => x.1 = crate::jsmath::min(max, x.1 + 1.0), None => st.waltz.push((e, crate::jsmath::min(max, 1.0))) }
}
fn crash_drop(m: &MRef, e: UId, s: &SchedRef) {
    let mut st = m.st.borrow_mut();
    if let Some(i) = st.crash.iter().position(|x| x.0 == e && Rc::ptr_eq(&x.1, s)) { st.crash.remove(i); }
}
/// T2's damage series on `e` after a collision (a new one restarts it).
fn start_crash(m: &MRef, b: &mut Battle, unit: UId, e: UId) {
    if !up(b, unit) || !b.units[e].alive || !(m.crash_scale > 0.0) { return; }
    if let Some(old) = m.st.borrow().crash.iter().find(|x| x.0 == e).map(|x| x.1.clone()) { old.borrow_mut().cancelled = true; }
    let ticks = crate::jsmath::max(1.0, crate::jsmath::round(m.crash_dur / m.crash_every));
    let n = Rc::new(std::cell::Cell::new(0.0));
    let m2 = m.clone();
    let sc = b.every(m.crash_every, Rc::new(move |bt: &mut Battle, s: &SchedRef| {
        if !bt.units[e].alive || !up(bt, unit) { s.borrow_mut().cancelled = true; crash_drop(&m2, e, s); return; }
        n.set(n.get() + 1.0);
        let atk = bt.units[unit].s().atk;
        let d = bt.deal_damage(Some(unit), e, DmgOpts { amount: atk * m2.crash_scale, typ: "arts".into(), ignore_sleep: true, tags: vec!["talent".into(), "morphs:crash".into()], ..Default::default() });
        if d > 0.0 { add_waltz(&m2, e); }
        if n.get() >= ticks { s.borrow_mut().cancelled = true; crash_drop(&m2, e, s); }
    }), Owner::Unit(unit), false);
    let mut st = m.st.borrow_mut();
    match st.crash.iter_mut().find(|x| x.0 == e) { Some(x) => x.1 = sc, None => st.crash.push((e, sc)) }
}
/// T2's collision from (x, y) on tile (r, c): a random enemy of the twelve tiles around it.
fn crash(m: &MRef, b: &mut Battle, unit: UId, x: f64, y: f64, r: i32, c: i32) {
    if !up(b, unit) || !(m.crash_scale > 0.0) { return; }
    let mut keys = vec![];
    for dr in -CRASH_REACH..=CRASH_REACH {
        for dc in -CRASH_REACH..=CRASH_REACH {
            if dr.abs() + dc.abs() > CRASH_REACH || !b.grid.in_rect(r + dr, c + dc) { continue; }
            keys.push(tile_key(r + dr, c + dc));
        }
    }
    let mut rule = b.units[unit].profile.as_ref().map(|p| p.rule()).unwrap_or_default();
    rule.can_hit_fly = true; rule.hit_sleep = true;
    let list = b.enemies_in_keys(&keys, Some(unit), Some(rule));
    let e = match b.rng.pick_idx(list.len()) { Some(i) => list[i], None => return };
    let m2 = m.clone();
    b.add_projectile(crate::sim::projectiles::ProjSpec { from: unit, from_xy: Some((x, y)), target: e, speed: CRASH_SPEED, source: Some(unit), hit_dead: false, visual: "bolt",
        on_hit: Rc::new(move |bt: &mut Battle, t: Option<UId>, _x: f64, _y: f64| { if let Some(t) = t { if bt.units[t].alive { start_crash(&m2, bt, unit, t); } } }) });
}
/// 「卡尔顿被击倒」 (a knock-out, a respawn or a stack lost) of `g`, hers: T2's collision, S1's 【击倒的卡尔顿】, S3's extra summon.
fn knocked(m: &MRef, b: &mut Battle, unit: UId, g: UId) {
    if !up(b, unit) { return; }
    if b.units[unit].skill.as_ref().map(|s| s.id == S1).unwrap_or(false) { let mut st = m.st.borrow_mut(); st.s1 = crate::jsmath::min(m.s1_max, st.s1 + 1.0); }
    // its position at the knock-out
    let (x, y) = (b.units[g].x, b.units[g].y);
    let (r, c) = (crate::jsmath::round(y) as i32, crate::jsmath::round(x) as i32);
    let m2 = m.clone();
    b.after(0.0, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
        if !up(bt, unit) { return; }
        crash(&m2, bt, unit, x, y, r, c);
        let p = m2.s3_spawn_prob;
        if skill_on(bt, unit, S3) && p > 0.0 && bt.rng.chance(p) { summon(&m2, bt, unit, None, false, Some((r, c))); }
    }), Owner::Unit(unit), false);
}
/// 卡尔顿 kit: 禁疗; its respawn / stack loss on a lethal hit (the knock-out itself: T1's death hook).
fn ghost_kit(m: MRef, owner: UId) -> Kit {
    Kit { skill: None, talents: vec![], trait_: None, generic: false, from_tokens: false,
        install: Some(Rc::new(move |bt: &mut Battle, me: UId| {
            let mut bs = BuffSpec::new("morphs:healFree"); bs.flags = Some(Flags::of(&["noHeal", "healFree"])); bs.persist = true; bs.allow_dead = true;
            bt.add_buff(me, bs);
            let m = m.clone();
            bt.on("fatal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(me) || crate::jsv::truthy(c.extra.get("prevented")) { return; }
                let sure = c.info.as_ref().map(|d| d.borrow().tags.iter().any(|t| t == SURE_TAG)).unwrap_or(false);
                let p = if sure { m.sure_p } else { m.respawn_p };
                if p >= 1.0 || (p > 0.0 && b2.rng.chance(p)) {
                    c.extra.insert("prevented".into(), true.into());
                    let mh = b2.units[me].s().max_hp; b2.units[me].hp = mh;
                    knocked(&m, b2, owner, me);
                } else if b2.units[me].find_buff(STACK_KEY).is_some() {
                    c.extra.insert("prevented".into(), true.into());
                    b2.remove_buff_key(me, STACK_KEY);
                    let mh = b2.units[me].s().max_hp; b2.units[me].hp = mh;
                    knocked(&m, b2, owner, me);
                }
            }), -20.0, Owner::Unit(me), false);
        })) }
}
/// S2's 噩梦 on `e` for `duration` s (whoever's 沉睡 it replaces), owned by `unit`.
fn enter_nightmare(m: &MRef, b: &mut Battle, unit: UId, e: UId, duration: f64) {
    let mut bs = BuffSpec::new(NIGHTMARE_KEY); bs.duration = Some(duration); bs.flags = Some(Flags::of(&["stun"])); bs.tags = vec!["skill".into()];
    b.add_buff(e, bs);
    let wake = b.units[e].s().max_hp * NIGHTMARE_WAKE;
    { let mut st = m.st.borrow_mut(); match st.nightmares.iter_mut().find(|x| x.0 == e) { Some(x) => { x.1 = 0.0; x.2 = wake; } None => st.nightmares.push((e, 0.0, wake)) } }
    let tile = (crate::jsmath::round(b.units[e].y) as i32, crate::jsmath::round(b.units[e].x) as i32);
    let m2 = m.clone();
    b.after(0.0, Rc::new(move |bt: &mut Battle, _s: &SchedRef| { summon(&m2, bt, unit, Some(tile), true, None); }), Owner::Unit(unit), false);
}
fn nightmare_drop(m: &MRef, e: UId) { let mut st = m.st.borrow_mut(); if let Some(i) = st.nightmares.iter().position(|x| x.0 == e) { st.nightmares.remove(i); } }
/// 惊醒: the 噩梦 ends; her burst around it on the next timer pass (not inside the damage that woke it).
fn wake(m: &MRef, b: &mut Battle, unit: UId, e: UId) {
    nightmare_drop(m, e);
    b.remove_buff_key(e, NIGHTMARE_KEY);
    let (x, y) = (b.units[e].x, b.units[e].y);
    let scale = m.wake_scale;
    b.after(0.0, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
        if !up(bt, unit) { return; }
        let amount = { let s = bt.units[unit].s(); s.atk * scale * s.atk_scale_mul };
        for v in bt.foes_in_radius(x, y, WAKE_RADIUS, true) {
            if bt.units[v].alive { bt.deal_damage(Some(unit), v, DmgOpts { amount, typ: "arts".into(), is_skill: true, tags: vec!["skill".into(), "morphs:wake".into()], ..Default::default() }); }
        }
    }), Owner::Unit(unit), false);
}

pub fn morphs(b: &mut Battle, u: UId) -> Kit {
    if crate::devfix::on(crate::devfix::MEPHIS) { return morphs_dev(b, u); }
    let chess = b.units[u].def.op().raw.clone();
    let (t0, t1) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let (b1, b2, b3) = (bb_of(&chess, S1), bb_of(&chess, S2), bb_of(&chess, S3));
    let (s1r, s3r) = (skill_rec(&chess, S1), skill_rec(&chess, S3));
    let m: MRef = Rc::new(M {
        max_cnt: crate::jsmath::max(0.0, num(t0.get("max_token_cnt"), 4.0).floor()),
        respawn_p: num(t0.get("spawn_prob"), 0.0), sure_p: num(t0.get("spawn_prob_morphs"), 1.0),
        crash_scale: num(t1.get("damage_scale"), 0.0), crash_every: num(t1.get("interval"), 0.1), crash_dur: num(t1.get("damage_duration"), 0.5),
        pen_per: num(t1.get("pen_per_stack"), 0.0), pen_max: crate::jsmath::max(0.0, num(t1.get("morphs_t_2[penetrate].max_stack_cnt"), 18.0).floor()),
        trait_scale: num(trait_bb(&chess).get("atk_scale"), 1.0),
        s1_max: crate::jsmath::max(0.0, num(b1.get("max_stack_cnt"), 5.0).floor()),
        s2_cnt_add: num(b2.get("talent@skill_token_cnt_add"), 0.0), s3_cnt_add: num(b3.get("talent@skill_token_cnt_add"), 0.0),
        s3_spawn_prob: num(b3.get("talent@skill_spawn_prob"), 0.0), wake_scale: num(b2.get("attack@wake_atk_scale"), 0.0),
        st: RefCell::new(St::default()),
    });

    let s1 = { let m = m.clone(); let (base, extra) = (num(b1.get("base_atk_scale"), 0.0), num(b1.get("extra_atk_scale"), 0.0));
        SkillSpec { kind: Some(if num(s1r.as_ref().and_then(|r| r.get("maxChargeTime")), 1.0) > 1.0 { "charges" } else { "instant" }.into()),
            on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                let unit = c.unit;
                let n = m.st.borrow().s1;
                let amount = { let s = bt.units[unit].s(); s.atk * base * (1.0 + extra * n) * s.atk_scale_mul };
                m.st.borrow_mut().s1 = 0.0;
                let keys = own_range(bt, unit);
                let mut rule = bt.units[unit].profile.as_ref().map(|p| p.rule()).unwrap_or_default(); rule.hit_sleep = true;
                for e in bt.enemies_in_keys(&keys, Some(unit), Some(rule)) {
                    if bt.units[e].alive { bt.deal_damage(Some(unit), e, DmgOpts { amount, typ: "arts".into(), is_skill: true, ignore_sleep: true, tags: vec!["skill".into(), "morphs:s1".into()], ..Default::default() }); }
                }
                for g in m.ghosts_up(bt) {
                    let k = tile_key(bt.units[g].tile_r, bt.units[g].tile_c);
                    if keys.contains(&k) { bt.deal_damage(Some(unit), g, DmgOpts { amount, typ: "arts".into(), is_skill: true, tags: vec!["skill".into(), SURE_TAG.into()], ..Default::default() }); }
                }
            })), ..Default::default() } };
    let s2 = SkillSpec { kind: Some("duration".into()), mods: Some(mods(&[("atkPct", num(b2.get("atk"), 0.0)), ("aspd", num(b2.get("attack_speed"), 0.0))])),
        targeting: Some(Targeting { max_targets: Some(crate::jsmath::max(1.0, num(b2.get("attack@max_target"), 4.0).floor())), ..Default::default() }), ..Default::default() };
    let hit_sleep0: Rc<RefCell<Option<bool>>> = Rc::new(RefCell::new(None));
    let s3 = { let (m1, m2) = (m.clone(), m.clone()); let (h1, h2) = (hit_sleep0.clone(), hit_sleep0.clone());
        let atk_scale = num(b3.get("attack@atk_scale"), 1.0); let splash = num(b3.get("attack@splash_atk_scale"), 0.0);
        let cnt = crate::jsmath::max(0.0, num(b3.get("spawn_cnt_start"), 0.0).floor());
        SkillSpec { kind: Some("duration".into()), mods: Some(mods(&[("atkPct", num(b3.get("atk"), 0.0))])),
            targeting: Some(Targeting { range_grid: grid_of_json(s3r.as_ref().and_then(|r| r.get("rangeGrid")).filter(|v| !v.is_null())), max_targets: Some(crate::jsmath::max(1.0, num(b3.get("attack@max_target"), 2.0).floor())), ..Default::default() }),
            attack: Some(ProfileOv { atk_scale: Some(atk_scale), splash_radius: Some(S3_SPLASH_RADIUS),
                // the engine's splash is atk × atkScale × splashScale: attack@splash_atk_scale of ATK
                splash_scale: Some(splash / atk_scale), hit_sleep: Some(true),
                on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                    // the independent splash on her own 卡尔顿 (中点判定)
                    let unit = c.unit; let (x, y) = (c.x, c.y);
                    let amount = { let s = bt.units[unit].s(); s.atk * splash * s.atk_scale_mul };
                    for g in m1.ghosts_up(bt) {
                        if crate::detmath::hypot(bt.units[g].x - x, bt.units[g].y - y) <= S3_SPLASH_RADIUS + 1e-9 {
                            bt.deal_damage(Some(unit), g, DmgOpts { amount, typ: "arts".into(), is_attack: true, is_splash: true, is_skill: true, tags: vec!["skill".into(), SURE_TAG.into()], ..Default::default() });
                        }
                    }
                })), ..Default::default() }),
            on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                let unit = c.unit;
                // "可以攻击沉睡的敌人": its attacks reach sleepers while it runs (an in-place edit of her profile)
                if h1.borrow().is_none() { *h1.borrow_mut() = Some(bt.units[unit].profile.as_ref().map(|p| p.hit_sleep).unwrap_or(false)); }
                set_hit_sleep(bt, unit, true);
                let mut i = 0.0;
                while i < cnt { summon(&m2, bt, unit, None, false, None); i += 1.0; }
            })),
            on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| { let v = h2.borrow().unwrap_or(false); set_hit_sleep(bt, c.unit, v); })),
            ..Default::default() } };
    let skill = select_spec(b, u, None, vec![(S1, s1), (S2, s2), (S3, s3)]);

    let (mt1, mt2, mi) = (m.clone(), m.clone(), m.clone());
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| {
                // 卡尔顿一箩筐: a knock-out on her range ⇒ a summon (its tile first)
                let m = mt1.clone();
                bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let e = match c.unit { Some(e) => e, None => return };
                    if b2.units[e].side != Side::Enemy || c.reason.as_deref() != Some("killed") || !up(b2, unit) { return; }
                    let keys = own_range(b2, unit);
                    if !body_in_range(b2, e, &keys) { return; }
                    let tile = (crate::jsmath::round(b2.units[e].y) as i32, crate::jsmath::round(b2.units[e].x) as i32);
                    let m2 = m.clone();
                    b2.after(0.0, Rc::new(move |b3: &mut Battle, _s: &SchedRef| { summon(&m2, b3, unit, Some(tile), false, None); }), Owner::Unit(unit), false);
                }), 0.0, Owner::Unit(unit), false);
                // a 卡尔顿 of hers knocked out (no respawn, no stack left); her 卡尔顿 leave with her
                let m = mt1.clone();
                bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.unit == Some(unit) {
                        for g in m.ghosts_up(b2) { b2.retreat(g, "expired", true, false); }
                        return;
                    }
                    if let Some(g) = c.unit { if c.reason.as_deref() == Some("killed") && m.has_ghost(g) { knocked(&m, b2, unit, g); } }
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| {
                // 碰碰撞圆舞曲: her 卡尔顿's damage gives 【圆舞曲】; her damage ignores pen_per_stack RES per stack; SOC-X ×atk_scale
                // on an enemy her 卡尔顿 blocks
                let m = mt2.clone();
                bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let e = match c.target { Some(e) => e, None => return };
                    if b2.units[e].side != Side::Enemy { return; }
                    match c.source { Some(s) if m.has_ghost(s) => add_waltz(&m, e), _ => {} }
                }), 0.0, Owner::Unit(unit), false);
                let m = mt2.clone();
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let e = match c.target { Some(e) => e, None => return };
                    if c.source != Some(unit) || b2.units[e].side != Side::Enemy { return; }
                    let d = match c.info.clone() { Some(d) => d, None => return };
                    if m.trait_scale != 1.0 { if let Some(bl) = b2.units[e].blocked_by { if m.has_ghost(bl) { d.borrow_mut().amount *= m.trait_scale; } } }
                    let n = m.st.borrow().waltz.iter().find(|x| x.0 == e).map(|x| x.1).unwrap_or(0.0);
                    if n > 0.0 && m.pen_per > 0.0 { let mut x = d.borrow_mut(); x.res_ignore_flat = (if x.res_ignore_flat != 0.0 && !x.res_ignore_flat.is_nan() { x.res_ignore_flat } else { 0.0 }) + m.pen_per * n; }
                }), 0.0, Owner::Unit(unit), false);
            }),
        ],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            let m = mi.clone();
            let sid = bt.units[unit].skill.as_ref().map(|s| s.id.clone()).unwrap_or_default();
            // trait: the enemies her 卡尔顿 block are her targets too (as 死芒)
            let blocked_keys = { let m = m.clone(); Rc::new(move |b2: &Battle| -> Vec<i32> {
                if !up(b2, unit) { return vec![]; }
                let mut keys: Vec<i32> = vec![];
                for g in m.ghosts_up(b2) {
                    for &e in &b2.units[g].blocking {
                        let x = &b2.units[e];
                        if x.alive && x.blocked_by == Some(g) { keys.push(tile_key(crate::jsmath::round(x.y) as i32, crate::jsmath::round(x.x) as i32)); }
                    }
                }
                let mut uniq: Vec<i32> = vec![];
                for k in keys { if !uniq.contains(&k) { uniq.push(k); } }
                uniq.sort();
                uniq
            }) };
            if sid == S1 || sid == S2 {
                let bk = blocked_keys.clone();
                bt.skill_add_trigger_range(unit, Rc::new(move |b2: &mut Battle, x: UId| {
                    let rule = b2.units[x].profile.as_ref().map(|p| p.rule()).unwrap_or_default();
                    vec![TrigEntry::Prof(bk(b2), rule)]
                }), true);
            }
            { let bk = blocked_keys.clone();
              bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                if !up(b2, unit) { return; }
                let uniq = bk(b2);
                let cur: Vec<i32> = b2.units[unit].mem.get("_extraRangeKeys").and_then(|x| x.as_array()).map(|a| a.iter().map(|k| k.as_i64().unwrap() as i32).collect()).unwrap_or_default();
                if uniq == cur { return; }
                b2.set_extra_range(unit, if uniq.is_empty() { None } else { Some(uniq) });
              }), 0.0, Owner::Unit(unit), false); }
            if sid == S2 {
                // her and her 卡尔顿's damage: attack@sleep_prob 沉睡
                let (prob, dur) = (num(b2.get("attack@sleep_prob"), 0.0), num(b2.get("attack@sleep"), 0.0));
                { let m = m.clone();
                  bt.on("damaged", Rc::new(move |b3: &mut Battle, c: &mut Ctx| {
                    let e = match c.target { Some(e) => e, None => return };
                    if !skill_on(b3, unit, S2) || !(prob > 0.0) || !(c.amount > 0.0) || b3.units[e].side != Side::Enemy || !b3.units[e].alive { return; }
                    if c.source != Some(unit) && !c.source.map(|s| m.has_ghost(s)).unwrap_or(false) { return; }
                    if b3.rng.chance(prob) { b3.apply_status(e, "sleep", StatusOpts { duration: Some(dur), source: Some(unit), ..Default::default() }); }
                  }), 0.0, Owner::Unit(unit), false); }
                // while it runs, every enemy's 沉睡 becomes 噩梦 (one 噩梦 at a time)
                { let m = m.clone();
                  bt.on("statusApplied", Rc::new(move |b3: &mut Battle, c: &mut Ctx| {
                    let e = match c.target { Some(e) => e, None => return };
                    if c.status.as_deref() != Some("sleep") || b3.units[e].side != Side::Enemy || !skill_on(b3, unit, S2) || crate::jsv::truthy(c.extra.get("morphsNightmare")) { return; }
                    c.extra.insert("morphsNightmare".into(), true.into());
                    let fresh = b3.units[e].find_buff(NIGHTMARE_KEY).is_none();
                    b3.remove_buff_key(e, "sleep");
                    if fresh && b3.units[e].alive { enter_nightmare(&m, b3, unit, e, c.duration); }
                  }), 0.0, Owner::Unit(unit), false); }
                // the damage taken in 噩梦 (from its entry's max HP) wakes it
                { let m = m.clone();
                  bt.on("damaged", Rc::new(move |b3: &mut Battle, c: &mut Ctx| {
                    let e = match c.target { Some(e) => e, None => return };
                    let n = m.st.borrow().nightmares.iter().find(|x| x.0 == e).map(|x| (x.1, x.2));
                    let (taken, wk) = match n { Some(n) => n, None => return };
                    if !b3.units[e].alive || b3.units[e].find_buff(NIGHTMARE_KEY).is_none() { nightmare_drop(&m, e); return; }
                    let fl = b3.units[e].s().flags;
                    let add = if fl.has("hitCount") || fl.has("hitCountArts") { if c.amount > 0.0 { 1.0 } else { 0.0 } } else { crate::jsmath::max(0.0, if c.amount.is_nan() { 0.0 } else { c.amount }) };
                    let taken = taken + add;
                    { let mut st = m.st.borrow_mut(); if let Some(x) = st.nightmares.iter_mut().find(|x| x.0 == e) { x.1 = taken; } }
                    if taken + 1e-9 >= wk { wake(&m, b3, unit, e); }
                  }), -2000.0, Owner::Unit(unit), false); }
                // she attacks the enemies in 噩梦 first
                let max = crate::jsmath::max(1.0, num(b2.get("attack@max_target"), 4.0).floor()) as usize;
                bt.on("beforeAttack", Rc::new(move |b3: &mut Battle, c: &mut Ctx| {
                    if c.attacker != Some(unit) || !skill_on(b3, unit, S2) { return; }
                    // ctx.profile: the attack's (effective) profile
                    let prof = crate::sim::ai::effective_profile(b3, unit);
                    let keys = b3.units[unit].range_keys.clone();
                    let mut nm: Vec<UId> = b3.enemies_in_keys(&keys, Some(unit), Some(prof.rule())).into_iter().filter(|&e| b3.units[e].find_buff(NIGHTMARE_KEY).is_some()).collect();
                    if nm.is_empty() { return; }
                    b3.sort_enemy_targets(unit, &mut nm, prof.priority.as_deref());
                    let mut out = nm.clone();
                    for &t in &c.targets { if !nm.contains(&t) { out.push(t); } }
                    out.truncate(max);
                    c.targets = out;
                }), 0.0, Owner::Unit(unit), false);
            }
            if sid == S3 {
                // 90 % of a physical / arts damage instance she takes → the lowest-HP 卡尔顿 on the field (any 莫菲丝's), 无来源 HP loss
                let res = num(b3.get("damage_morphs_resistance"), 0.0);
                let ghost_scale = num(b3.get("damage_ghost_scale"), res);
                bt.on("hpDamage", Rc::new(move |b3: &mut Battle, c: &mut Ctx| {
                    if c.target != Some(unit) || !(c.amount > 0.0) || !skill_on(b3, unit, S3) || !(res > 0.0) { return; }
                    let dmg = match c.info.clone() { Some(d) => d, None => return };
                    let typ = dmg.borrow().typ.clone();
                    if typ != "phys" && typ != "arts" { return; }
                    let mut list: Vec<UId> = b3.ally_units.iter().copied().filter(|&g| up(b3, g) && b3.units[g].def_id == KALTON).collect();
                    sort_hp_aggro(b3, &mut list);
                    let g = match list.first() { Some(&g) => g, None => return };
                    let origin = dmg.clone();
                    crate::sim::attack::reserve_transfer(c, res, "morphs:transfer", Rc::new(move |b4: &mut Battle, amount: f64, tags: &[String]| {
                        let o = origin.borrow().clone();
                        b4.deal_hp_lose_from(g, amount * ghost_scale / res, None, tags.to_vec(), true, false, Some(&o));
                    }));
                }), -4000.0, Owner::Unit(unit), false);
            }
        })),
        trait_: None,
        generic: false,
        from_tokens: false,
    }
}
/// unit.profile.hitSleep = v: an in-place edit (the profile keeps its identity)
fn set_hit_sleep(b: &mut Battle, u: UId, v: bool) {
    if let Some(p0) = b.units[u].profile.as_ref() { if p0.hit_sleep != v { let mut p = (**p0).clone(); p.hit_sleep = v; b.units[u].profile = Some(Rc::new(p)); } }
}

// ======================================================================================================================
// SH_DEV_FIXES=mephis: upstream dev's op-morphs.js (origin/dev 8772b8fc: round 96 c8cbb3d9 → r107 bef1a5a6 → r109
// 133201de → r111 9c69c82b, DESIGN §37.510 / §37.511), ported line by line; the kit above (our 9a46f719) stays the
// switch-off behaviour. What dev changes:
// - 卡尔顿 is the plain token (no kit of its own): her talent install holds its 禁疗 buff `morphs:noheal`, its hitSleep
//   profile (a new profile, as `{ ...g.profile, hitSleep }`), and the one `fatal` hook of her 卡尔顿 (priority 0): the
//   rebirth (spawn_prob; spawn_prob_morphs — certain — whenever the lethal hit's credit is any 莫菲丝, not only the S1 / S3
//   attack damage) refills it at once; else a stacked one loses the stack (降级) and is refilled; both are 「击倒」;
// - T1's stack: block + block_cnt, full HP at once, never a second stack (mem.morphsStacks), the lowest HP then the
//   earliest deploySeq; and a stacked 卡尔顿's every attack adds one melee arts hit (its ATK) on its first target;
// - summons go through a 0.1 s queue (jobs: a knock-out on her range — its tile first —, a 噩梦 entry — its tile even out
//   of her range —, S3's extra summon on another tile); the S3 opening summons come one each 3 frames from 4 frames after
//   the cast; past the cap (or with no tile) a 'summon' job stacks one, an 'extra' job does nothing without a tile;
// - T2's crash is synchronous with the 「击倒」 (twice for a forced one: an ally operator, not a 莫菲丝, as the killer),
//   a projectile (3 tiles/s) at a random foe within Manhattan 2 of the 卡尔顿's rounded tile (foesInRadius 3), and the DoT
//   a `morphs:crash` buff (interval, damage_duration; a new crash replaces it); 【圆舞曲】 from every non-element,
//   non-流失 damage her 卡尔顿 deal and every crash tick of hers that lands (per enemy, per 莫菲丝);
// - S1 群星高高挂: the stacks are spent at the cast, the damage (no atkScaleMul) on her current range keys and on every
//   卡尔顿 on them whoever owns it, on frame 17 of a 49-frame cast clip (SkillSpec `cast`, sim/skills.rs, which this
//   switch only reaches through this kit: no attack, no other cast and no SP during the clip; a hit the unit cannot act
//   at is lost);
// - S2: targeting 99, cut to attack@max_target in a beforeAttack hook (priority −100) with 噩梦 targets first; her and her
//   卡尔顿's phys / arts damage rolls the sleep (attack@sleep_prob ≥ 1 never draws); at the cast every sleeping enemy enters
//   噩梦; 噩梦 = a buff `morphs:nightmare:<id>` of a fixed 6 s, 无法行动 (dev's `nightmare` flag derives stun: here the
//   stun flag), the sleep removed, sleep immunity meanwhile (beforeStatus), the wake at 40 % of its entry max HP taken
//   (non-element, non-流失, with a source) or at its expiry — radius 1.0 at 300 % of the ATK at entry, ignoring sleep;
//   hitSleep only while S2 / S3 run;
// - S3: no engine splash: an onHit splash 1.5 on the other foes (ignoring sleep) and on every 卡尔顿 on the field whoever
//   owns it; the 90 % transfer (any 卡尔顿, the lowest HP then deploySeq) is an HP loss with the hit's source and credit,
//   hook priority −2000, and not of a transfer itself;
// - the cap is max_token_cnt + the running S2 / S3's talent@skill_token_cnt_add (no floor).
const D_CHAR: &str = "char_4152_morphs";
/// the summon queue steps every 0.1 s
const D_QUEUE_EVERY: f64 = 0.1;
/// S1's cast clip (方舟测评#80): 49 frames, the damage on frame 17
const D_S1_CAST: (f64, f64) = (49.0 / 30.0, 17.0 / 30.0);
/// T2 crash: PRTS 「随机撞击的索敌范围为周围十二格，弹道飞行速度3.0」
const D_CRASH_SPEED: f64 = 3.0;
const D_CRASH_STEPS: i32 = 2;
/// S3 splash radius; S2 wake radius
const D_SPLASH_RADIUS: f64 = 1.5;
const D_WAKE_RADIUS: f64 = 1.0;
/// 噩梦: fixed 6 s, wakes at 40 % of its entry max HP
const D_NIGHT_TIME: f64 = 6.0;
const D_NIGHT_WAKE: f64 = 0.4;
/// S3 opening summons: from 4 frames after the cast, one every 3 frames
const D_S3_FIRST: f64 = 4.0 / 30.0;
const D_S3_EVERY: f64 = 3.0 / 30.0;
const D_STACK_KEY: &str = "morphs:stack";
const D_CRASH_KEY: &str = "morphs:crash";
const D_NOHEAL_KEY: &str = "morphs:noheal";
const D_NIGHT_PREFIX: &str = "morphs:nightmare";

/// a queued summon job: kind 'summon' | 'extra'
#[derive(Clone)]
struct DJob { summon: bool, hint: Option<(i32, i32)>, avoid: Option<i32>, anywhere: bool }

/// a 噩梦's data (dev: the buff's `data` object { atk, wakeAt, taken, woken }, shared by its onExpire and the damage hook)
struct DNight { atk: f64, wake_at: f64, taken: f64, woken: bool }

#[derive(Default)]
struct DSt { queue: std::collections::VecDeque<DJob>, ghosts: Vec<UId>, s1: f64, s1_cast: f64, timer: Option<SchedRef>,
    /// 【圆舞曲】 stacks of hers per enemy (dev: e.mem.morphsPen[her id])
    pen: Vec<(UId, f64)>,
    /// her 噩梦 buffs and their data
    nights: Vec<(BuffRef, Rc<RefCell<DNight>>)> }

struct D {
    base_cap: f64, block_per: f64, rebirth_p: f64, rebirth_by_her: f64, trait_scale: f64,
    s2_add: f64, s3_add: f64, crash_scale: f64, crash_every: f64, crash_dur: f64, pen_per: f64, pen_max: f64,
    s1_max: f64, s3_spawn_prob: f64, wake_scale: f64,
    st: RefCell<DSt>,
}
type DRef = Rc<D>;

fn d_is_morphs(b: &Battle, u: Option<UId>) -> bool { u.map(|u| matches!(&b.units[u].def, Def::Op(d) if d.char_id.as_deref() == Some(D_CHAR))).unwrap_or(false) }
fn d_stacked(b: &Battle, g: UId) -> bool { b.units[g].mem.get("morphsStacks").and_then(|x| x.as_f64()).unwrap_or(0.0) > 0.0 }
fn d_s_on(b: &Battle, u: UId, id: &str) -> bool { skill_on(b, u, id) && up(b, u) }
fn d_night_of(b: &Battle, e: UId) -> Option<BuffRef> { b.units[e].buffs.iter().find(|x| x.borrow().key.starts_with(D_NIGHT_PREFIX)).cloned() }
/// every living 卡尔顿 on the field, whoever owns it
fn d_all_ghosts(b: &Battle) -> Vec<UId> { b.ally_units.iter().copied().filter(|&g| b.units[g].def_id == KALTON && up(b, g)).collect() }
/// list.slice().sort((a, b) => a.hp - b.hp || a.deploySeq - b.deploySeq)[0]
fn d_lowest(b: &Battle, list: &[UId]) -> Option<UId> {
    let mut best: Option<UId> = None;
    for &g in list { match best { None => best = Some(g), Some(x) => { let (a, c) = (&b.units[g], &b.units[x]); if a.hp < c.hp || (a.hp == c.hp && a.deploy_seq < c.deploy_seq) { best = Some(g); } } } }
    best
}
/// the 「击倒」 refill: a write of full HP (卡尔顿 holds 禁疗)
fn d_refill(b: &mut Battle, g: UId) { b.units[g].mark_dirty(); let mh = b.units[g].s().max_hp; b.units[g].hp = mh; }

impl D {
    fn ghosts_up(&self, b: &Battle) -> Vec<UId> { self.st.borrow().ghosts.iter().copied().filter(|&g| up(b, g)).collect() }
    fn has_ghost(&self, g: UId) -> bool { self.st.borrow().ghosts.contains(&g) }
    fn cap_of(&self, b: &Battle, unit: UId) -> f64 {
        let mut n = self.base_cap;
        if skill_on(b, unit, S2) { n += self.s2_add; }
        if skill_on(b, unit, S3) { n += self.s3_add; }
        n
    }
}
/// tileOk(battle, unit, r, c, anywhere)
fn d_tile_ok(b: &Battle, unit: UId, r: i32, c: i32, anywhere: bool) -> bool {
    b.grid.in_rect(r, c) && (anywhere || own_range(b, unit).contains(&tile_key(r, c))) && !b.is_reserved_tile(r, c) && b.grid.can_stand(r, c, false)
}
/// spawnTiles(battle, unit, avoid): free low melee tiles of her own range, those with an enemy first
fn d_spawn_tiles(b: &Battle, unit: UId, avoid: Option<i32>) -> Vec<(i32, i32)> {
    let mut free = vec![]; let mut with_enemy = vec![];
    for k in own_range(b, unit) {
        if avoid == Some(k) { continue; }
        let (r, c) = (k.div_euclid(COLS), k % COLS);
        if !b.grid.in_rect(r, c) || b.is_reserved_tile(r, c) || !b.grid.can_stand(r, c, false) { continue; }
        free.push((r, c));
        if b.enemies.iter().any(|&e| { let x = &b.units[e]; x.alive && !x.hidden && crate::jsmath::round(x.y) as i32 == r && crate::jsmath::round(x.x) as i32 == c }) { with_enemy.push((r, c)); }
    }
    if !with_enemy.is_empty() { with_enemy } else { free }
}
/// makeGhost(battle, unit, r, c)
fn d_make_ghost(m: &DRef, b: &mut Battle, unit: UId, r: i32, c: i32) -> Option<UId> {
    let dir = b.units[unit].dir;
    let g = b.spawn_token_with(unit, KALTON, r, c, SpawnOpts { dir: Some(dir), any_source: true, ..Default::default() })?;
    // g.profile = { ...g.profile, hitSleep: true }: a new profile object
    if let Some(p0) = b.units[g].profile.clone() { let mut p = (*p0).clone(); p.hit_sleep = true; p.pid = crate::sim::professions::new_pid(); b.units[g].profile = Some(Rc::new(p)); }
    let mut bs = BuffSpec::new(D_NOHEAL_KEY); bs.flags = Some(Flags::of(&["noHeal", "healFree"])); bs.persist = true; bs.tags = vec!["talent".into()];
    b.add_buff(g, bs);
    m.st.borrow_mut().ghosts.push(g);
    Some(g)
}
/// stackOne(battle, unit)
fn d_stack_one(m: &DRef, b: &mut Battle) -> bool {
    let list: Vec<UId> = m.ghosts_up(b).into_iter().filter(|&g| !d_stacked(b, g)).collect();
    if list.is_empty() || !(m.block_per > 0.0) { return false; }
    let g = d_lowest(b, &list).unwrap();
    b.units[g].mem.insert("morphsStacks".into(), 1.0.into());
    let mut bs = BuffSpec::new(D_STACK_KEY); bs.mods = Some(mods(&[("blockCnt", m.block_per)])); bs.persist = true; bs.allow_dead = true;
    bs.refresh = Some(Refresh::Replace); bs.tags = vec!["talent".into()];
    b.add_buff(g, bs);
    d_refill(b, g);
    true
}
fn d_unstack(b: &mut Battle, g: UId) { b.units[g].mem.insert("morphsStacks".into(), 0.0.into()); b.remove_buff_key(g, D_STACK_KEY); }
/// step(battle, unit): one queued summon
fn d_step(m: &DRef, b: &mut Battle, unit: UId) {
    if !up(b, unit) { m.st.borrow_mut().queue.clear(); return; }
    let job = match m.st.borrow_mut().queue.pop_front() { Some(j) => j, None => return };
    let live = m.ghosts_up(b).len() as f64;
    if live < m.cap_of(b, unit) {
        let hinted = job.hint.filter(|&(r, c)| job.avoid != Some(tile_key(r, c)) && d_tile_ok(b, unit, r, c, job.anywhere));
        let mut tile = hinted;
        if tile.is_none() { let opts = d_spawn_tiles(b, unit, job.avoid); tile = b.rng.pick_idx(opts.len()).map(|i| opts[i]); }
        if let Some((r, c)) = tile { if d_make_ghost(m, b, unit, r, c).is_some() { return; } }
        if !job.summon { return; }
    }
    d_stack_one(m, b);
}
/// queue(battle, unit, job)
fn d_queue(m: &DRef, b: &mut Battle, unit: UId, job: DJob) {
    m.st.borrow_mut().queue.push_back(job);
    if m.st.borrow().timer.is_some() { return; }
    let m2 = m.clone();
    let t = b.every(D_QUEUE_EVERY, Rc::new(move |bt: &mut Battle, sc: &SchedRef| {
        if !up(bt, unit) || m2.st.borrow().queue.is_empty() {
            let mut st = m2.st.borrow_mut(); st.queue.clear(); sc.borrow_mut().cancelled = true; st.timer = None; return;
        }
        d_step(&m2, bt, unit);
    }), Owner::Unit(unit), false);
    m.st.borrow_mut().timer = Some(t);
}
/// summonOne(battle, unit): one S3 opening summon (past the cap, a stack)
fn d_summon_one(m: &DRef, b: &mut Battle, unit: UId) {
    if !up(b, unit) { return; }
    if (m.ghosts_up(b).len() as f64) >= m.cap_of(b, unit) { d_stack_one(m, b); return; }
    let opts = d_spawn_tiles(b, unit, None);
    let tile = b.rng.pick_idx(opts.len()).map(|i| opts[i]);
    let made = match tile { Some((r, c)) => d_make_ghost(m, b, unit, r, c).is_some(), None => false };
    if !made { d_stack_one(m, b); }
}
/// crash(battle, unit, from)
fn d_crash(m: &DRef, b: &mut Battle, unit: UId, from: (f64, f64)) {
    let (scale, every, dur) = (m.crash_scale, m.crash_every, m.crash_dur);
    if !(scale > 0.0) || !(dur > 0.0) || !up(b, unit) { return; }
    let (r0, c0) = (crate::jsmath::round(from.1) as i32, crate::jsmath::round(from.0) as i32);
    let foes: Vec<UId> = b.foes_in_radius(from.0, from.1, (D_CRASH_STEPS + 1) as f64, false).into_iter()
        .filter(|&e| { let x = &b.units[e]; x.alive && ((crate::jsmath::round(x.y) as i32 - r0).abs() + (crate::jsmath::round(x.x) as i32 - c0).abs()) <= D_CRASH_STEPS }).collect();
    let target = match b.rng.pick_idx(foes.len()) { Some(i) => foes[i], None => return };
    b.add_projectile(crate::sim::projectiles::ProjSpec { from: unit, from_xy: Some(from), target, speed: D_CRASH_SPEED, source: Some(unit), hit_dead: false, visual: "none",
        on_hit: Rc::new(move |bt: &mut Battle, t: Option<UId>, _x: f64, _y: f64| {
            let e = match t { Some(e) => e, None => return };
            if !bt.units[e].alive || !up(bt, unit) { return; }
            let mut bs = BuffSpec::new(D_CRASH_KEY); bs.source = Some(unit); bs.duration = Some(dur); bs.interval = every; bs.refresh = Some(Refresh::Replace); bs.tags = vec!["talent".into()];
            bs.on_tick = Some(Rc::new(move |b2: &mut Battle, tgt: UId, _bf: &BuffRef, _dt: f64| {
                if !b2.units[tgt].alive || !up(b2, unit) { return; }
                // PRTS 「随机撞击…产生的伤害为法术普通伤害，来源于莫菲丝，可以伤害沉睡单位」
                let atk = b2.units[unit].s().atk;
                b2.deal_damage(Some(unit), tgt, DmgOpts { amount: atk * scale, typ: "arts".into(), ignore_sleep: true, tags: vec!["talent".into(), "morphs:crash".into()], ..Default::default() });
            }));
            bt.add_buff(e, bs);
        }) });
}
/// knocked(battle, unit, g, crashes): S1's count and T2's crash
fn d_knocked(m: &DRef, b: &mut Battle, unit: UId, g: UId, crashes: u32) {
    if b.units[unit].skill.as_ref().map(|s| s.id == S1).unwrap_or(false) { let mut st = m.st.borrow_mut(); st.s1 = crate::jsmath::min(m.s1_max, st.s1 + 1.0); }
    let at = (b.units[g].x, b.units[g].y);
    for _ in 0..crashes { d_crash(m, b, unit, at); }
}
/// wakeSplash(battle, unit, enemy, atk)
fn d_wake_splash(m: &DRef, b: &mut Battle, unit: UId, enemy: UId, atk: f64) {
    if !(m.wake_scale > 0.0) || !up(b, unit) { return; }
    let amount = atk * m.wake_scale;
    let (x, y) = (b.units[enemy].x, b.units[enemy].y);
    for e in b.foes_in_radius(x, y, D_WAKE_RADIUS, true) {
        if b.units[e].alive { b.deal_damage(Some(unit), e, DmgOpts { amount, typ: "arts".into(), is_skill: true, ignore_sleep: true, tags: vec!["skill".into(), "morphs:wake".into()], ..Default::default() }); }
    }
}
/// enterNight(battle, unit, enemy): the sleep becomes 噩梦
fn d_enter_night(m: &DRef, b: &mut Battle, unit: UId, e: UId) {
    if !b.units[e].alive || d_night_of(b, e).is_some() { return; }
    b.remove_buff_key(e, "sleep");
    let atk = b.units[unit].s().atk;
    let wake_at = D_NIGHT_WAKE * b.units[e].s().max_hp;
    let data = Rc::new(RefCell::new(DNight { atk, wake_at, taken: 0.0, woken: false }));
    let mut bs = BuffSpec::new(&format!("{}:{}", D_NIGHT_PREFIX, b.units[unit].id)); bs.source = Some(unit); bs.duration = Some(D_NIGHT_TIME);
    bs.refresh = Some(Refresh::Keep); bs.flags = Some(Flags::of(&["stun"])); bs.tags = vec!["skill".into()];
    let (m2, d2) = (m.clone(), data.clone());
    bs.on_expire = Some(Rc::new(move |bt: &mut Battle, tgt: UId, _bf: &BuffRef, _dt: f64| {
        let (woken, atk) = { let x = d2.borrow(); (x.woken, x.atk) };
        if woken || !bt.units[tgt].alive { return; }
        d2.borrow_mut().woken = true;
        d_wake_splash(&m2, bt, unit, tgt, atk);
    }));
    if let Some(bf) = b.add_buff(e, bs) { m.st.borrow_mut().nights.push((bf, data)); }
    let hint = (crate::jsmath::round(b.units[e].y) as i32, crate::jsmath::round(b.units[e].x) as i32);
    d_queue(m, b, unit, DJob { summon: true, hint: Some(hint), avoid: None, anywhere: true });
}
/// dealHPLose({ source, credit, target, amount, type: 'true', origin, tags }) (attack.js object form → health.js loseHp)
fn d_hp_lose(b: &mut Battle, source: Option<UId>, credit: Option<UId>, target: UId, amount: f64, origin: &Rc<RefCell<crate::sim::attack::DamageInfo>>, tags: Vec<String>) -> f64 {
    let mut tg = vec!["hpLoss".to_string()];
    for t in origin.borrow().tags.iter().cloned().chain(tags) { if !tg.contains(&t) { tg.push(t); } }
    let dmg = Rc::new(RefCell::new(crate::sim::attack::make_damage_info(&DmgOpts { amount, typ: "true".into(), tags: tg, no_sp: true, sourceless: source.is_none(),
        attack_type: Some("NORMAL".into()), origin: Some(origin.clone()), ..Default::default() })));
    if !b.units[target].alive || !(amount > 0.0) || !amount.is_finite() { return 0.0; }
    if b.leader_hit_cancelled(target, amount) { return 0.0; }
    b.apply_hp_decrease(source, credit, target, dmg, amount, false)
}

fn morphs_dev(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let (t0, t2) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let (b1, b2, b3) = (bb_of(&chess, S1), bb_of(&chess, S2), bb_of(&chess, S3));
    let s3r = skill_rec(&chess, S3);
    let m: DRef = Rc::new(D {
        base_cap: num(t0.get("max_token_cnt"), 4.0), block_per: num(t0.get("block_cnt"), 1.0),
        rebirth_p: num(t0.get("spawn_prob"), 0.0), rebirth_by_her: num(t0.get("spawn_prob_morphs"), 1.0),
        trait_scale: num(trait_bb(&chess).get("atk_scale"), 1.0),
        s2_add: num(b2.get("talent@skill_token_cnt_add"), 0.0), s3_add: num(b3.get("talent@skill_token_cnt_add"), 0.0),
        crash_scale: num(t2.get("damage_scale"), 0.0), crash_every: num(t2.get("interval"), 0.1), crash_dur: num(t2.get("damage_duration"), 0.5),
        pen_per: num(t2.get("pen_per_stack"), 0.0), pen_max: num(t2.get("morphs_t_2[penetrate].max_stack_cnt"), 18.0),
        s1_max: num(b1.get("max_stack_cnt"), 5.0), s3_spawn_prob: num(b3.get("talent@skill_spawn_prob"), 0.0),
        wake_scale: num(b2.get("attack@wake_atk_scale"), 0.0),
        st: RefCell::new(DSt::default()),
    });

    let s1 = { let (m1, m2) = (m.clone(), m.clone()); let (base, extra) = (num(b1.get("base_atk_scale"), 0.0), num(b1.get("extra_atk_scale"), 0.0));
        SkillSpec { kind: Some("charges".into()), cast: Some(crate::sim::skills::CastSpec::new(D_S1_CAST.0, D_S1_CAST.1)),
            on_start: Some(Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| {
                // PRTS 备注 「开启技能时莫菲丝消耗全部【击倒的卡尔顿】」: spent at the cast, the damage on frame 17
                let mut st = m1.st.borrow_mut(); st.s1_cast = st.s1; st.s1 = 0.0;
            })),
            on_cast: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                let unit = c.unit;
                let stacks = m2.st.borrow().s1_cast;
                let scale = base * (1.0 + extra * stacks);
                if !(scale > 0.0) { return; }
                let amount = bt.units[unit].s().atk * scale;
                let keys = bt.units[unit].range_keys.clone();
                let mut rule = bt.units[unit].profile.as_ref().map(|p| p.rule()).unwrap_or_default(); rule.hit_sleep = true;
                for e in bt.enemies_in_keys(&keys, Some(unit), Some(rule)) {
                    bt.deal_damage(Some(unit), e, DmgOpts { amount, typ: "arts".into(), is_skill: true, ignore_sleep: true, tags: vec!["skill".into(), "morphs:s1".into()], ..Default::default() });
                }
                for g in d_all_ghosts(bt) {
                    if keys.contains(&tile_key(bt.units[g].tile_r, bt.units[g].tile_c)) {
                        bt.deal_damage(Some(unit), g, DmgOpts { amount, typ: "arts".into(), is_skill: true, tags: vec!["skill".into(), "morphs:s1".into()], ..Default::default() });
                    }
                }
            })), ..Default::default() } };
    let s2 = { let m1 = m.clone();
        SkillSpec { kind: Some("duration".into()), mods: Some(mods(&[("atkPct", num(b2.get("atk"), 0.0)), ("aspd", num(b2.get("attack_speed"), 0.0))])),
            // acquireTargets slices before beforeAttack: 99 lets the kit keep 噩梦 first, then cut to attack@max_target
            targeting: Some(Targeting { max_targets: Some(99.0), ..Default::default() }),
            on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                let unit = c.unit;
                set_hit_sleep(bt, unit, true);
                // [ASSUMED] upstream: a sleep already on an enemy becomes 噩梦 at the cast, and that entry also summons
                let list = bt.enemies.clone();
                for e in list { if bt.units[e].alive && bt.units[e].find_buff("sleep").is_some() { d_enter_night(&m1, bt, unit, e); } }
            })),
            on_end: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| set_hit_sleep(bt, c.unit, false))),
            ..Default::default() } };
    let s3 = { let m2 = m.clone();
        let atk_scale = num(b3.get("attack@atk_scale"), 1.0); let splash = num(b3.get("attack@splash_atk_scale"), 0.0);
        let max_t = crate::jsmath::max(1.0, num(b3.get("attack@max_target"), 2.0).floor());
        let cnt = crate::jsmath::max(0.0, num(b3.get("spawn_cnt_start"), 0.0).floor()) as usize;
        SkillSpec { kind: Some("duration".into()), mods: Some(mods(&[("atkPct", num(b3.get("atk"), 0.0))])),
            targeting: Some(Targeting { range_grid: grid_of_json(s3r.as_ref().and_then(|r| r.get("rangeGrid")).filter(|v| !v.is_null())), max_targets: Some(max_t), ..Default::default() }),
            attack: Some(ProfileOv { atk_scale: Some(atk_scale), max_targets: Some(max_t), dmg_type: Some("arts".into()),
                on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                    let unit = c.unit;
                    let target = match c.target { Some(t) if splash > 0.0 => t, _ => return };
                    let amount = bt.units[unit].s().atk * splash;
                    let (tx, ty) = (bt.units[target].x, bt.units[target].y);
                    let r2 = D_SPLASH_RADIUS * D_SPLASH_RADIUS + 1e-9;
                    for e in bt.foes_in_radius(tx, ty, D_SPLASH_RADIUS, true) {
                        if e != target && bt.units[e].alive {
                            bt.deal_damage(Some(unit), e, DmgOpts { amount, typ: "arts".into(), is_skill: true, ignore_sleep: true, tags: vec!["skill".into(), "morphs:s3splash".into()], ..Default::default() });
                        }
                    }
                    for g in d_all_ghosts(bt) {
                        let (dx, dy) = (bt.units[g].x - tx, bt.units[g].y - ty);
                        if dx * dx + dy * dy <= r2 {
                            bt.deal_damage(Some(unit), g, DmgOpts { amount, typ: "arts".into(), is_skill: true, tags: vec!["skill".into(), "morphs:s3splash".into()], ..Default::default() });
                        }
                    }
                })), ..Default::default() }),
            on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                let unit = c.unit;
                // 「技能期间……可以攻击沉睡的敌人」: only while S3 runs
                set_hit_sleep(bt, unit, true);
                for i in 0..cnt {
                    let m3 = m2.clone();
                    bt.after(D_S3_FIRST + i as f64 * D_S3_EVERY, Rc::new(move |b2: &mut Battle, _s: &SchedRef| d_summon_one(&m3, b2, unit)), Owner::Unit(unit), false);
                }
            })),
            on_end: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| set_hit_sleep(bt, c.unit, false))),
            ..Default::default() } };
    let skill = select_spec(b, u, None, vec![(S1, s1), (S2, s2), (S3, s3)]);

    let sleep_p = num(b2.get("attack@sleep_prob"), 0.0);
    let sleep_dur = num(b2.get("attack@sleep"), 0.0);
    let s2_max = crate::jsmath::max(1.0, num(b2.get("attack@max_target"), 4.0).floor()) as usize;
    let share = num(b3.get("damage_morphs_resistance"), 0.0);
    let ghost_scale = num(b3.get("damage_ghost_scale"), 0.0);
    let (mt, mi) = (m.clone(), m.clone());
    Kit {
        skill,
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            // T1: an enemy knocked out on her own attack range (anyone's kill; stealth is not consulted)
            { let m = mt.clone();
              bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let e = match c.unit { Some(e) => e, None => return };
                if b2.units[e].side != Side::Enemy || c.reason.as_deref() != Some("killed") || !up(b2, unit) { return; }
                let keys = own_range(b2, unit);
                if !body_in_range(b2, e, &keys) { return; }
                let hint = (crate::jsmath::round(b2.units[e].y) as i32, crate::jsmath::round(b2.units[e].x) as i32);
                d_queue(&m, b2, unit, DJob { summon: true, hint: Some(hint), avoid: None, anywhere: false });
              }), 0.0, Owner::Unit(unit), false); }
            // a lethal hit on one of her 卡尔顿: the rebirth roll (certain for any 莫菲丝's credit), else a stacked one's 降级
            { let m = mt.clone();
              bt.on("fatal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let g = match c.unit { Some(g) => g, None => return };
                if crate::jsv::truthy(c.extra.get("prevented")) || !m.has_ghost(g) || !up(b2, unit) { return; }
                let p = if d_is_morphs(b2, c.credit) { m.rebirth_by_her } else { m.rebirth_p };
                if p >= 1.0 || (p > 0.0 && b2.rng.chance(p)) {
                    c.extra.insert("prevented".into(), true.into());
                    d_refill(b2, g);
                    d_knocked(&m, b2, unit, g, 1);
                    return;
                }
                if d_stacked(b2, g) {
                    c.extra.insert("prevented".into(), true.into());
                    d_unstack(b2, g);
                    d_refill(b2, g);
                    d_knocked(&m, b2, unit, g, 1);
                }
              }), 0.0, Owner::Unit(unit), false); }
            // 卡尔顿 knocked out (no rebirth, not stacked): S1 stack, crash (twice when forced), S3's extra summon
            { let m = mt.clone();
              bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let g = match c.unit { Some(g) => g, None => return };
                if !m.has_ghost(g) || c.reason.as_deref() != Some("killed") || !up(b2, unit) { return; }
                let forced = c.killer.map(|k| b2.units[k].side == Side::Ally && b2.units[k].kind == Kind::Op && !d_is_morphs(b2, Some(k))).unwrap_or(false);
                d_knocked(&m, b2, unit, g, if forced { 2 } else { 1 });
                if d_s_on(b2, unit, S3) {
                    let extra = m.s3_spawn_prob;
                    if extra >= 1.0 || (extra > 0.0 && b2.rng.chance(extra)) {
                        let avoid = tile_key(b2.units[g].tile_r, b2.units[g].tile_c);
                        d_queue(&m, b2, unit, DJob { summon: false, hint: None, avoid: Some(avoid), anywhere: false });
                    }
                }
              }), 0.0, Owner::Unit(unit), false); }
            // a stacked 卡尔顿's second melee arts hit on every attack
            { let m = mt.clone();
              bt.on("attack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let g = match c.attacker { Some(g) => g, None => return };
                if b2.units[g].def_id != KALTON || !d_stacked(b2, g) || !m.has_ghost(g) || !up(b2, g) { return; }
                if let Some(&t) = c.targets.first() { if b2.units[t].alive {
                    let atk = b2.units[g].s().atk;
                    b2.deal_damage(Some(g), t, DmgOpts { amount: atk, typ: "arts".into(), ignore_sleep: true, tags: vec!["talent".into(), "morphs:double".into()], ..Default::default() });
                } }
              }), 0.0, Owner::Unit(unit), false); }
            // summons leave with her; a retreat is not a knock-out
            { let m = mt.clone();
              bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(unit) { return; }
                m.st.borrow_mut().queue.clear();
                for g in m.ghosts_up(b2) { b2.retreat(g, "expired", true, false); }
              }), 0.0, Owner::Unit(unit), false); }
        })],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            let m = mi.clone();
            let blocked_keys = { let m = m.clone(); Rc::new(move |b2: &Battle| -> Vec<i32> {
                if !up(b2, unit) { return vec![]; }
                let mut keys: Vec<i32> = vec![];
                for g in m.ghosts_up(b2) {
                    for &e in &b2.units[g].blocking {
                        let x = &b2.units[e];
                        if x.alive && x.blocked_by == Some(g) { keys.push(tile_key(crate::jsmath::round(x.y) as i32, crate::jsmath::round(x.x) as i32)); }
                    }
                }
                let mut uniq: Vec<i32> = vec![];
                for k in keys { if !uniq.contains(&k) { uniq.push(k); } }
                uniq.sort();
                uniq
            }) };
            let sid = bt.units[unit].skill.as_ref().map(|s| s.id.clone()).unwrap_or_default();
            if sid == S1 || sid == S2 {
                let bk = blocked_keys.clone();
                bt.skill_add_trigger_range(unit, Rc::new(move |b2: &mut Battle, x: UId| {
                    let rule = b2.units[x].profile.as_ref().map(|p| p.rule()).unwrap_or_default();
                    vec![TrigEntry::Prof(bk(b2), rule)]
                }), true);
            }
            { let bk = blocked_keys.clone();
              bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                if !up(b2, unit) { return; }
                let uniq = bk(b2);
                let cur: Vec<i32> = b2.units[unit].mem.get("_extraRangeKeys").and_then(|x| x.as_array()).map(|a| a.iter().map(|k| k.as_i64().unwrap() as i32).collect()).unwrap_or_default();
                if uniq == cur { return; }
                b2.set_extra_range(unit, if uniq.is_empty() { None } else { Some(uniq) });
              }), 0.0, Owner::Unit(unit), false); }
            // SOC-X: × atk_scale on an enemy a 卡尔顿 of hers blocks; T2's RES ignore on her later hits
            { let m = m.clone();
              bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let e = match c.target { Some(e) => e, None => return };
                if c.source != Some(unit) || b2.units[e].side != Side::Enemy { return; }
                let d = match c.info.clone() { Some(d) => d, None => return };
                if m.trait_scale != 1.0 { if let Some(bl) = b2.units[e].blocked_by { if m.has_ghost(bl) { d.borrow_mut().amount *= m.trait_scale; } } }
                let stacks = m.st.borrow().pen.iter().find(|x| x.0 == e).map(|x| x.1).unwrap_or(0.0);
                if stacks > 0.0 && m.pen_per > 0.0 { d.borrow_mut().res_ignore_flat += stacks * m.pen_per; }
              }), 0.0, Owner::Unit(unit), false); }
            { let m = m.clone();
              bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let src = match c.source { Some(s) => s, None => return };
                let tgt = match c.target { Some(t) => t, None => return };
                let d = match c.info.clone() { Some(d) => d, None => return };
                if b2.units[tgt].side != Side::Enemy || !(c.amount > 0.0) { return; }
                let typ = c.extra.get("type").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if typ == "element" || d.borrow().tags.iter().any(|t| t == "hpLoss") { return; }
                let mine = m.has_ghost(src);
                // 【圆舞曲】: every damage of one of her 卡尔顿 and every crash tick of hers that lands
                if mine || (src == unit && d.borrow().tags.iter().any(|t| t == "morphs:crash")) {
                    if m.pen_max > 0.0 {
                        let mut st = m.st.borrow_mut();
                        match st.pen.iter_mut().find(|x| x.0 == tgt) { Some(x) => x.1 = crate::jsmath::min(m.pen_max, x.1 + 1.0), None => st.pen.push((tgt, crate::jsmath::min(m.pen_max, 1.0))) }
                    }
                }
                // a 噩梦 she started ends early once the damage since its start reaches 40 % of the max HP it had then
                if let Some(night) = d_night_of(b2, tgt) {
                    let data = if night.borrow().source == Some(unit) { m.st.borrow().nights.iter().find(|x| Rc::ptr_eq(&x.0, &night)).map(|x| x.1.clone()) } else { None };
                    if let Some(data) = data { if !data.borrow().woken {
                        let (taken, wake_at, atk) = { let mut n = data.borrow_mut(); n.taken += c.amount; (n.taken, n.wake_at, n.atk) };
                        if taken >= wake_at - 1e-9 {
                            data.borrow_mut().woken = true;
                            if let Some(i) = b2.units[tgt].buffs.iter().position(|x| Rc::ptr_eq(x, &night)) { b2.remove_buff_at(tgt, i, true); }
                            if b2.units[tgt].alive { d_wake_splash(&m, b2, unit, tgt, atk); }
                        }
                    } }
                }
                if !d_s_on(b2, unit, S2) { return; }
                if src != unit && !mine { return; }
                if typ != "phys" && typ != "arts" { return; }
                if !(sleep_p > 0.0) || !(sleep_dur > 0.0) || !b2.units[tgt].alive { return; }
                if sleep_p < 1.0 && !b2.rng.chance(sleep_p) { return; }
                b2.apply_status(tgt, "sleep", StatusOpts { duration: Some(sleep_dur), source: Some(unit), ..Default::default() });
              }), 0.0, Owner::Unit(unit), false); }
            // 噩梦 holds 沉睡 immunity: no sleep lands meanwhile
            bt.on("beforeStatus", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if let Some(t) = c.target { if c.status.as_deref() == Some("sleep") && b2.units[t].side == Side::Enemy && d_night_of(b2, t).is_some() { c.cancel = true; } }
            }), 0.0, Owner::Unit(unit), false);
            { let m = m.clone();
              bt.on("statusApplied", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let t = match c.target { Some(t) => t, None => return };
                if !d_s_on(b2, unit, S2) || c.status.as_deref() != Some("sleep") || b2.units[t].side != Side::Enemy { return; }
                d_enter_night(&m, b2, unit, t);
              }), 0.0, Owner::Unit(unit), false); }
            // S2: 噩梦 first, then the engine order, cut to attack@max_target (priority −100: after other rewrites)
            bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.attacker != Some(unit) || !d_s_on(b2, unit, S2) { return; }
                let (mut night, mut rest): (Vec<UId>, Vec<UId>) = (vec![], vec![]);
                for &t in &c.targets { if d_night_of(b2, t).is_some() { night.push(t); } else { rest.push(t); } }
                night.extend(rest);
                night.truncate(s2_max);
                c.targets = night;
            }), -100.0, Owner::Unit(unit), false);
            // S3: share of the phys / arts HP she would lose moves to the lowest-HP 卡尔顿 on the field (any 莫菲丝's)
            if share > 0.0 {
                bt.on("hpDamage", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.target != Some(unit) || !d_s_on(b2, unit, S3) || !(c.amount > 0.0) { return; }
                    let dmg = match c.info.clone() { Some(d) => d, None => return };
                    { let x = dmg.borrow(); if x.typ != "phys" && x.typ != "arts" { return; } if x.tags.iter().any(|t| t == "morphs:transfer") { return; } }
                    let list = d_all_ghosts(b2);
                    let g = match d_lowest(b2, &list) { Some(g) => g, None => return };
                    let (source, credit) = (c.source, c.credit);
                    crate::sim::attack::reserve_transfer(c, share, "morphs:transfer", Rc::new(move |b4: &mut Battle, amount: f64, tags: &[String]| {
                        let dealt = if ghost_scale > 0.0 { amount * (ghost_scale / share) } else { amount };
                        let mut tg = tags.to_vec(); tg.push("morphs:transfer".into());
                        d_hp_lose(b4, source, credit, g, dealt, &dmg, tg);
                    }));
                }), -2000.0, Owner::Unit(unit), false);
            }
        })),
        trait_: None,
        generic: false,
        from_tokens: false,
    }
}
