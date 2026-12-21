//! op-monstr.js — Mon3tr (char_4179_monstr: 链愈师, her 重构体 token_10050_monstr_prosts) and op-kalts.js — 凯尔希
//! (char_003_kalts: 医师, her Mon3tr token_10002_kalts_mon3tr): every skill, both talents, the trait and the modules, and
//! the kits of their placed summons (the pieces wait on their tiles and come back once ready, while the owner stands).
use super::batch_b::{force_attack, grid_of_json, mods};
use super::{bat_mod, install_aura, num, rec_bb, selected_skill_id, skill_rec, talent_bb, trait_bb, up};
use crate::sim::attack::{DmgOpts, HealOpts};
use crate::sim::content::{InstallFn, Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::professions::Heal;
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn skill_on(b: &Battle, u: UId, id: &str) -> bool { b.units[u].skill.as_ref().map(|s| s.active && s.id == id).unwrap_or(false) }
fn near_x4(b: &Battle, a: UId, c: UId) -> bool { (b.units[a].tile_r - b.units[c].tile_r).abs() <= 1 && (b.units[a].tile_c - b.units[c].tile_c).abs() <= 1 }
fn bb_of(chess: &Value, id: &str) -> Value { rec_bb(skill_rec(chess, id).as_ref()) }
fn in_owner_range(b: &Battle, owner: UId, t: UId) -> bool { b.units[owner].range_keys.contains(&(b.units[t].tile_r * COLS + b.units[t].tile_c)) }
/// the placed summon's return: gone ⇒ back on its tile `respawnTime` s later (paying its cost), while its owner stands
fn install_return(b: &mut Battle, t: UId, owner: UId, retry_iv: f64) {
    let retry: Rc<RefCell<Option<SchedRef>>> = Rc::new(RefCell::new(None));
    b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        if c.unit != Some(t) || bt.finished { return; }
        bt.units[t].removed = false;
        let at = bt.time + crate::jsmath::max(0.0, bt.units[t].base.respawn_time);
        bt.units[t].mem.insert("readyAt".into(), json!(at));
        if retry.borrow().is_some() { return; }
        let r2 = retry.clone();
        let h = bt.every(retry_iv, Rc::new(move |b2: &mut Battle, sched: &SchedRef| {
            let stop = |s: &SchedRef| { s.borrow_mut().cancelled = true; *r2.borrow_mut() = None; };
            if b2.units[t].alive || b2.units[t].removed || b2.finished { stop(sched); return; }
            let ready = b2.units[t].mem.get("readyAt").and_then(|x| x.as_f64()).unwrap_or(f64::NAN);
            if !up(b2, owner) || b2.time + 1e-9 < ready { return; }
            if b2.redeploy(t, false, None, false) { stop(sched); }
        }), Owner::Unit(t), false);
        *retry.borrow_mut() = Some(h);
    }), -10.0, Owner::Unit(t), false);
}

// ---------------------------------------------------------------- Mon3tr (char_4179_monstr)
const M_S1: &str = "skchr_monstr_1";
const M_S2: &str = "skchr_monstr_2";
const M_S3: &str = "skchr_monstr_3";
pub const PROSTS: &str = "token_10050_monstr_prosts";
const S2_EXTRA_DELAY: f64 = 0.6;
const PROSTS_BLEED_IV: f64 = 0.1;
const PROSTS_BLEED_FIRST: f64 = 1.0;
const PROSTS_AURA_IV: f64 = 0.1;
const S3_BLEED_IV: f64 = 0.1;
const RETURN_UNDEAD: f64 = 1.0;
const RETRY: f64 = 0.1;
const T2_KEY: &str = "talent:monstr:aspd";
const PROSTS_ATK_KEY: &str = "talent:monstr:prostsAtk";
const PROSTS_ABN_KEY: &str = "monstr:prosts:abnormal";
const S3_UNDEAD_KEY: &str = "skill:monstr:undead";
const TAG_PROSTS_BLEED: &str = "monstr:prostsBleed";
const TAG_S3_BLEED: &str = "monstr:meltdownBleed";
const HEAL_OPTS: HealOpts = HealOpts { self_: false, silent: false, regen: false, restore: false, ignore_heal_free: true, overheal: false, hot: false, aura: false, skill_heal: false, lifesteal: false };

fn is_prosts_of(b: &Battle, t: UId, unit: UId) -> bool { let x = &b.units[t]; x.kind == Kind::Token && x.def_id == PROSTS && x.owner_unit == Some(unit) }
fn prosts_of(b: &Battle, unit: UId) -> Vec<UId> { b.ally_units.iter().copied().filter(|&t| is_prosts_of(b, t, unit)).collect() }
fn prosts_in_range(b: &Battle, unit: UId) -> Option<UId> { prosts_of(b, unit).into_iter().find(|&t| up(b, t) && in_owner_range(b, unit, t)) }

#[derive(Clone, Copy)]
struct Chain { count: usize, step: f64, extra: i64 }
/// chainFrom(battle, unit, main, base, { count, step, extra, mainDone, selfFree })
fn chain_from(b: &mut Battle, unit: UId, main: UId, base: f64, ch: Chain, main_done: bool, self_free: bool) {
    let free = |b: &Battle, t: UId| is_prosts_of(b, t, unit) || (self_free && t == unit);
    let mut amount = base;
    if !main_done { b.heal(unit, main, amount, HEAL_OPTS); }
    let mut counted = if free(b, main) { 0 } else { 1 };
    let mut calm = if free(b, main) { 1 + ch.extra } else { 0 };
    let mut seen = vec![b.units[main].id];
    let mut cur = main;
    while counted < ch.count {
        let next = match crate::sim::ai::chain_heal_next(b, unit, cur, &seen) { Some(n) => n, None => break };
        seen.push(b.units[next].id);
        if calm > 0 { calm -= 1; } else { amount *= ch.step; }
        b.heal(unit, next, amount, HEAL_OPTS);
        if free(b, next) { calm = 1 + ch.extra; } else { counted += 1; }
        cur = next;
    }
}

/// prostsKit(owner, { atk }): 禁疗, no block, taunt −1, its 流失, the ATK aura, its return
fn prosts_kit(owner: UId, atk: f64) -> Kit {
    let install: InstallFn = Rc::new(move |bt: &mut Battle, t: UId| {
        let dps = num(bt.units[t].def.op().v.get("traitBb").and_then(|x| x.get("damage_per_second")), 80.0);
        let mut bs = BuffSpec::new(PROSTS_ABN_KEY); bs.flags = Some(Flags::of(&["noHeal", "noBlock"])); bs.mods = Some(mods(&[("taunt", -1.0)])); bs.persist = true; bs.allow_dead = true;
        bt.add_buff(t, bs);
        if atk > 0.0 { install_aura(bt, t, PROSTS_ATK_KEY, atk, PROSTS_AURA_IV, Rc::new(move |b2: &mut Battle, a: UId| a != t && near_x4(b2, a, t)), mods(&[("atkPct", atk)])); }
        bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(t) { return; }
            let seq = b2.units[t].deploy_seq;
            b2.after(PROSTS_BLEED_FIRST, Rc::new(move |b3: &mut Battle, _h: &SchedRef| {
                if b3.units[t].deploy_seq != seq || !up(b3, t) { return; }
                b3.every(PROSTS_BLEED_IV, Rc::new(move |b4: &mut Battle, sched: &SchedRef| {
                    if b4.units[t].deploy_seq != seq || !up(b4, t) { sched.borrow_mut().cancelled = true; return; }
                    b4.deal_hp_lose(t, dps * PROSTS_BLEED_IV, Some(t), vec![TAG_PROSTS_BLEED.into()], false);
                }), Owner::Unit(t), true);
            }), Owner::Unit(t), false);
        }), 0.0, Owner::Unit(t), false);
        install_return(bt, t, owner, RETRY);
    });
    Kit { skill: None, talents: vec![], install: Some(install), trait_: Some(ProfileOv { no_attack: Some(true), ..Default::default() }), generic: false, from_tokens: false }
}

/// S3's state (unit.mem.mHome / mFatal / mUndeadUntil)
#[derive(Default)]
struct S3State { home: Option<(i32, i32, crate::game::Dir)>, fatal: bool, undead_until: f64 }

pub fn monstr(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let tb = trait_bb(&chess);
    let (t0, t1) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let (b1, b2, b3) = (bb_of(&chess, M_S1), bb_of(&chess, M_S2), bb_of(&chess, M_S3));
    let (s1, s3) = (skill_rec(&chess, M_S1), skill_rec(&chess, M_S3));
    let chain = Chain {
        count: crate::jsmath::max(1.0, num(tb.get("attack@chain.max_target"), 3.0).floor()) as usize,
        step: num(tb.get("attack@chain.atk_scale"), 0.75),
        extra: crate::jsmath::max(0.0, num(t0.get("attack@chain.extra_cnt"), 0.0).floor()) as i64,
    };
    let s1_count = crate::jsmath::max(1.0, num(b1.get("chain.max_target"), chain.count as f64).floor()) as usize;
    let picked = selected_skill_id(b, u);
    let st: Rc<RefCell<S3State>> = Rc::new(RefCell::new(S3State { undead_until: f64::NEG_INFINITY, ..Default::default() }));

    let s1_kind = if num(s1.as_ref().and_then(|s| s.get("maxChargeTime")), 1.0) > 1.0 { "charges" } else { "instant" };
    let s1_spec = SkillSpec { kind: Some(s1_kind.into()), attack: Some(ProfileOv { heal_scale: Some(num(b1.get("heal_scale"), 1.0)), ..Default::default() }), ..Default::default() };
    let s2_spec = SkillSpec { kind: Some("duration".into()), attack: Some(ProfileOv { can_attack: Some(Rc::new(|bt: &mut Battle, unit: UId| {
        // s2CanAttack: with nobody injured in her range she heals her 重构体 there all the same
        let r = match prosts_in_range(bt, unit) { Some(r) => r, None => return true };
        let keys = bt.units[unit].range_keys.clone();
        if !bt.injured_allies_in_keys(&keys, unit, false).is_empty() { return true; }
        if force_attack(bt, unit, Some(vec![r]), false) { let iv = bt.units[unit].s().interval; bt.units[unit].atk_cd = crate::jsmath::max(bt.units[unit].atk_cd, iv); }
        false
    })), ..Default::default() }), ..Default::default() };
    let s3_spec = {
        let (st1, st2, st3) = (st.clone(), st.clone(), st.clone());
        let desc = "";
        SkillSpec {
            kind: Some("duration".into()),
            mods: Some(mods(&[("atkPct", num(b3.get("atk"), 0.0)), ("batPct", bat_mod(b3.get("base_attack_time"), &chess, desc)), ("blockCnt", num(b3.get("block_cnt"), 0.0)), ("hpFlat", num(b3.get("max_hp"), 0.0))])),
            targeting: s3.as_ref().and_then(|s| s.get("rangeGrid")).filter(|g| !g.is_null()).map(|g| Targeting { range_grid: grid_of_json(Some(g)), ..Default::default() }),
            attack: Some(ProfileOv { dmg_type: Some("true".into()), attack: Some("melee".into()), projectile: Some("none".into()), can_hit_fly: Some(false), ground_only: Some(true), hit_all_blocked: Some(true), ..Default::default() }),
            on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                let unit = c.unit;
                let r = match prosts_of(bt, unit).into_iter().find(|&t| up(bt, t)) { Some(r) => r, None => { bt.skill_end(unit, "noToken"); bt.skill_add_charge(unit, 1.0); return; } };
                let home = (bt.units[unit].tile_r, bt.units[unit].tile_c, bt.units[unit].dir);
                let to = (bt.units[r].tile_r, bt.units[r].tile_c);
                bt.retreat(r, "retreat", true, false);
                if !bt.move_redeploy(unit, to.0, to.1, false) { bt.skill_end(unit, "blocked"); bt.skill_add_charge(unit, 1.0); return; }
                st1.borrow_mut().home = Some(home);
            })),
            on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| { if st2.borrow().fatal { bt.skill_end(c.unit, "fatal"); } })),
            on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                let unit = c.unit;
                let h = { let mut s = st3.borrow_mut(); s.fatal = false; s.home.take() };
                bt.remove_buff_key(unit, S3_UNDEAD_KEY);
                let h = match h { Some(h) => h, None => return };
                if !bt.units[unit].alive || !bt.units[unit].deployed { return; }
                let dir0 = bt.units[unit].dir;
                bt.units[unit].dir = h.2;
                if !bt.move_redeploy(unit, h.0, h.1, true) { bt.units[unit].dir = dir0; }
                st3.borrow_mut().undead_until = bt.time + RETURN_UNDEAD;
            })),
            ..Default::default()
        }
    };
    let skill = super::select_spec(b, u, None, vec![(M_S1, s1_spec), (M_S2, s2_spec), (M_S3, s3_spec)]);

    let t_atk = num(t0.get("atk"), 0.0);
    let t_repair: InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| { // 自我修复
        for i in 0..bt.ally_units.len() {
            let t = bt.ally_units[i];
            if !is_prosts_of(bt, t, unit) || bt.units[t].alive || bt.units[t].deployed { continue; }
            if bt.units[t].kit.is_some() { bt.off_owner(&Owner::Unit(t)); }
            bt.setup_unit_with(t, Some(prosts_kit(unit, t_atk)));
        }
        bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) { return; }
            for t in prosts_of(b2, unit) { if b2.units[t].alive { b2.retreat(t, "retreat", true, false); } }
        }), 0.0, Owner::Unit(unit), false);
        bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) || crate::jsv::truthy(c.extra.get("move")) { return; }
            for t in prosts_of(b2, unit) { if !b2.units[t].alive && !b2.units[t].removed { let now = b2.time; b2.units[t].mem.insert("readyAt".into(), json!(now)); } }
        }), 0.0, Owner::Unit(unit), false);
    });
    let (d, v0, ts) = (num(t1.get("buff_duration"), 0.0), num(t1.get("attack_speed"), 0.0), num(b2.get("talent_scale"), 1.0));
    let t_sync: InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| { // 战术协同
        if !(d > 0.0) || !(v0 > 0.0) { return; }
        bt.on("heal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            let t = match c.target { Some(t) => t, None => return };
            if c.source != Some(unit) || crate::jsv::truthy(c.extra.get("regen")) || b2.units[t].side != Side::Ally || !(c.amount > 0.0) { return; }
            let v = v0 * if skill_on(b2, unit, M_S2) { ts } else { 1.0 };
            let vm: crate::sim::status::ValMods = Rc::new(|a: Option<f64>| Some(vec![("aspd".into(), a.unwrap_or(f64::NAN))]));
            b2.apply_strongest(t, T2_KEY, d, v, vm.clone(), Some(unit));
            if t != unit && b2.units[unit].alive { b2.apply_strongest(unit, T2_KEY, d, v, vm, Some(unit)); }
        }), 0.0, Owner::Unit(unit), false);
    });

    let (dps3, heal3) = (num(b3.get("damage_per_second"), 0.0), num(b3.get("attack@heal_scale"), 0.5));
    let st_i = st.clone();
    let install: InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| {
        let st = st_i.clone();
        let sa = st.clone();
        bt.on("attack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.attacker != Some(unit) || !b2.units[unit].alive { return; }
            let prof = crate::sim::ai::effective_profile(b2, unit);
            if prof.heal.is_some() && prof.dmg_type == "heal" {
                let s1on = b2.units[unit].skill.as_ref().map(|s| s.id == M_S1 && s.active && s.pending).unwrap_or(false);
                let s2on = skill_on(b2, unit, M_S2);
                let base = { let s = b2.units[unit].s(); s.atk * prof.atk_scale.unwrap_or(1.0) * prof.heal_scale.unwrap_or(1.0) * s.atk_scale_mul };
                for &t in &c.targets {
                    if b2.units[t].side != Side::Ally { continue; }
                    chain_from(b2, unit, t, base, Chain { count: if s1on { s1_count } else { chain.count }, ..chain }, true, false);
                    if s2on && is_prosts_of(b2, t, unit) {
                        b2.after(S2_EXTRA_DELAY, Rc::new(move |b3: &mut Battle, _h: &SchedRef| {
                            if !b3.units[unit].alive || !up(b3, t) { return; }
                            let base = { let s = b3.units[unit].s(); s.atk * s.atk_scale_mul };
                            chain_from(b3, unit, t, base, chain, false, false);
                        }), Owner::Unit(unit), false);
                    }
                }
            } else if skill_on(b2, unit, M_S3) && sa.borrow().home.is_some() && !sa.borrow().fatal {
                let base = { let s = b2.units[unit].s(); s.atk * heal3 * s.atk_scale_mul };
                chain_from(b2, unit, unit, base, chain, false, true);
            }
        }), 0.0, Owner::Unit(unit), false);
        if picked.as_deref() == Some(M_S2) {
            bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.attacker != Some(unit) || !skill_on(b2, unit, M_S2) || crate::sim::ai::effective_profile(b2, unit).dmg_type != "heal" { return; }
                if let Some(r) = prosts_in_range(b2, unit) { c.targets = vec![r]; }
            }), 10.0, Owner::Unit(unit), false);
        }
        if picked.as_deref() != Some(M_S3) { return; }
        if let Some(sk) = bt.units[unit].skill.as_mut() { if sk.id == M_S3 && sk.activate_guard.is_none() { sk.activate_guard = Some(Rc::new(|b2: &mut Battle, x: UId| prosts_of(b2, x).into_iter().any(|t| up(b2, t)))); } }
        let sb = st.clone();
        bt.every(S3_BLEED_IV, Rc::new(move |b2: &mut Battle, _s: &SchedRef| {
            if !skill_on(b2, unit, M_S3) || sb.borrow().home.is_none() || sb.borrow().fatal || !up(b2, unit) { return; }
            b2.deal_hp_lose(unit, dps3 * S3_BLEED_IV, Some(unit), vec![TAG_S3_BLEED.into()], false);
        }), Owner::Unit(unit), false);
        let sf = st.clone();
        bt.on("fatal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) { return; }
            if skill_on(b2, unit, M_S3) && sf.borrow().home.is_some() {
                c.extra.insert("prevented".into(), json!(true));
                if !sf.borrow().fatal {
                    sf.borrow_mut().fatal = true;
                    let mut bs = BuffSpec::new(S3_UNDEAD_KEY); bs.flags = Some(Flags::of(&["untargetable", "noBlock"])); bs.tags = vec!["skill".into()];
                    b2.add_buff(unit, bs);
                    b2.release_blocked(unit);
                }
                return;
            }
            if b2.time < sf.borrow().undead_until - 1e-9 { c.extra.insert("prevented".into(), json!(true)); }
        }), 10.0, Owner::Unit(unit), false);
    });
    Kit {
        skill,
        talents: vec![t_repair, t_sync],
        install: Some(install),
        trait_: Some(ProfileOv { heal: Some(Some(Heal { mode: "single".into(), ..Default::default() })), heal_through: Some(Rc::new(|b2: &Battle, healer: UId, a: UId| is_prosts_of(b2, a, healer))), ..Default::default() }),
        generic: false, from_tokens: false,
    }
}

// ---------------------------------------------------------------- 凯尔希 (char_003_kalts)
const K_S1: &str = "skchr_kalts_1";
const K_S2: &str = "skchr_kalts_2";
const K_S3: &str = "skchr_kalts_3";
pub const MON3TR: &str = "token_10002_kalts_mon3tr";
const OP_MON3TR: &str = "char_4179_monstr";
const PHY_X: &str = "uniequip_002_kalts";
const PHY_Y: &str = "uniequip_003_kalts";
const X4: [(f64, f64); 9] = [(1.0, -1.0), (1.0, 0.0), (1.0, 1.0), (0.0, -1.0), (0.0, 0.0), (0.0, 1.0), (-1.0, -1.0), (-1.0, 0.0), (-1.0, 1.0)];
const BIND_IV: f64 = 0.1;
const K_RETRY: f64 = 0.1;
const BIND_KEY: &str = "kalts:binding";
const TAG_RATTLE: &str = "kalts:rattle";

fn is_mon3tr_of(b: &Battle, t: UId, unit: UId) -> bool { let x = &b.units[t]; x.kind == Kind::Token && x.def_id == MON3TR && x.owner_unit == Some(unit) }
fn mon3trs_of(b: &Battle, unit: UId) -> Vec<UId> { b.ally_units.iter().copied().filter(|&t| is_mon3tr_of(b, t, unit)).collect() }
/// holdBuff(battle, u, key, want, mods): kept while `want`, replaced when the mods changed
fn hold_buff(b: &mut Battle, u: UId, key: &str, want: bool, m: Mods) {
    let has = b.units[u].find_buff(key);
    if !want { if has.is_some() { b.remove_buff_key(u, key); } return; }
    if let Some(h) = &has {
        let hb = h.borrow();
        let same = m.iter().all(|(k, v)| hb.mods.as_ref().and_then(|hm| hm.iter().find(|(hk, _)| hk == k).map(|x| x.1)).map(|x| x == *v).unwrap_or(false));
        if same { return; }
    }
    let mut bs = BuffSpec::new(key); bs.mods = Some(m); bs.tags = vec!["skill".into()];
    b.add_buff(u, bs);
}
#[derive(Clone)]
struct Blast { value: f64, stun: f64, grid: Vec<(f64, f64)> }
/// rattle(battle, m, blast): 不毁重构 from Mon3tr's tile
fn rattle(b: &mut Battle, m: UId, bl: &Blast) {
    let keys = crate::sim::queries::absolute_range_keys(&bl.grid, b.units[m].tile_r, b.units[m].tile_c, b.units[m].dir, 0.0);
    let list = b.enemies_in_keys(&keys, Some(m), Some(crate::sim::queries::TargetRule { can_hit_fly: true, ground_only: false, hit_sleep: false, doll_hits_fly: false }));
    for e in list {
        if !b.units[e].alive { continue; }
        b.deal_damage(Some(m), e, DmgOpts { amount: bl.value, typ: "true".into(), is_splash: true, can_dodge: Some(false), tags: vec![TAG_RATTLE.into()], ..Default::default() });
        if b.units[e].alive && bl.stun > 0.0 { b.apply_status(e, "stun", StatusOpts { duration: Some(bl.stun), source: Some(m), ..Default::default() }); }
    }
}
/// mon3trKit(owner, { t0, b1, b2, b3 })
fn mon3tr_kit(owner: UId, t0: Value, b1: Value, b2: Value, b3: Value) -> Kit {
    let install: InstallFn = Rc::new(move |bt: &mut Battle, m: UId| {
        let rt = bt.units[m].def.op().v.get("talents").and_then(|a| a.as_array()).and_then(|a| a.iter().find(|x| x.get("bb").and_then(|bb| bb.get("value")).map(|v| !v.is_null()).unwrap_or(false))).cloned();
        let rb = rt.as_ref().and_then(|t| t.get("bb")).cloned().unwrap_or(json!({}));
        let rg = rt.as_ref().and_then(|t| grid_of_json(t.get("rangeGrid"))).filter(|g| !g.is_empty()).unwrap_or_else(|| X4.to_vec());
        let blast = Blast { value: num(rb.get("value"), 1200.0), stun: num(rb.get("stun"), 3.0), grid: rg };
        let half_at = num(rb.get("hp_ratio"), 0.0);
        let mut bs = BuffSpec::new("kalts:mon3tr:abnormal"); bs.flags = Some(Flags::of(&["noHeal"])); bs.persist = true; bs.allow_dead = true;
        bt.add_buff(m, bs);
        bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(m) { return; }
            b2.units[m].mem.insert("halfDone".into(), json!(false));
            b2.units[m].mem.insert("s3NoKill".into(), json!(false));
        }), 0.0, Owner::Unit(m), false);
        let (t_aspd, t_def) = (num(t0.get("attack_speed"), 0.0), num(t0.get("def"), 0.0));
        let (s1_def, s2_atk, s3_atk, s3_def) = (num(b1.get("attack@def"), 0.0), num(b2.get("attack@atk"), 0.0), num(b3.get("attack@atk"), 0.0), num(b3.get("attack@def"), 0.0));
        bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
            if !up(b2, m) { return; }
            let in_range = up(b2, owner) && in_owner_range(b2, owner, m);
            hold_buff(b2, m, "kalts:mon3tr:defZero", !in_range, mods(&[("defMul", 0.0)]));
            hold_buff(b2, m, "kalts:mon3tr:near", in_range && (t_aspd > 0.0 || t_def > 0.0), mods(&[("aspd", t_aspd), ("defPct", t_def)]));
            let s1 = skill_on(b2, owner, K_S1); hold_buff(b2, m, "kalts:s1:mon3tr", s1, mods(&[("defPct", s1_def)]));
            let s2 = skill_on(b2, owner, K_S2); hold_buff(b2, m, "kalts:s2:mon3tr", s2, mods(&[("atkPct", s2_atk)]));
            let s3 = skill_on(b2, owner, K_S3);
            let mut a3 = 0.0;
            if s3 {
                let sk = b2.units[owner].skill.as_ref().unwrap();
                let dur = if sk.duration > 0.0 { sk.duration } else { 1.0 };
                let steps = (b2.time - sk.last_start + 1e-9).floor();
                a3 = s3_atk * crate::jsmath::max(0.0, 1.0 - steps / dur);
            }
            hold_buff(b2, m, "kalts:s3:mon3tr", s3, mods(&[("atkPct", a3), ("defPct", s3_def)]));
        }), 0.0, Owner::Unit(m), false);
        bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.attacker != Some(m) || !skill_on(b2, owner, K_S2) { return; }
            let mut p = (*crate::sim::ai::effective_profile(b2, m)).clone();
            p.hit_all_blocked = true;
            let t = crate::sim::ai::acquire_targets(b2, m, &p);
            if !t.is_empty() { c.targets = t; }
        }), 0.0, Owner::Unit(m), false);
        bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.source != Some(m) || !skill_on(b2, owner, K_S3) { return; }
            if let Some(d) = &c.info { if d.borrow().is_attack { d.borrow_mut().typ = "true".into(); } }
        }), 50.0, Owner::Unit(m), false);
        bt.on("kill", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.killer == Some(m) && c.victim.map(|v| b2.units[v].side == Side::Enemy).unwrap_or(false) { b2.units[m].mem.insert("s3NoKill".into(), json!(false)); }
        }), 0.0, Owner::Unit(m), false);
        if half_at > 0.0 {
            let bl = blast.clone();
            bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.target != Some(m) || crate::jsv::truthy(b2.units[m].mem.get("halfDone")) || !b2.units[m].alive || !(b2.units[m].hp > 0.0) || b2.units[m].hp_ratio() > half_at + 1e-9 { return; }
                b2.units[m].mem.insert("halfDone".into(), json!(true));
                rattle(b2, m, &bl);
            }), 0.0, Owner::Unit(m), false);
        }
        let bl = blast.clone();
        bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(m) || b2.finished { return; }
            if c.reason.as_deref() == Some("killed") { rattle(b2, m, &bl); }
        }), -10.0, Owner::Unit(m), false);
        install_return(bt, m, owner, K_RETRY);
    });
    Kit { skill: None, talents: vec![], install: Some(install), trait_: None, generic: false, from_tokens: false }
}

pub fn kalts(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let tb = trait_bb(&chess);
    let (b1, b2, b3) = (bb_of(&chess, K_S1), bb_of(&chess, K_S2), bb_of(&chess, K_S3));
    let module_on = chess.get("module").map(|m| crate::jsv::truthy(m.get("active"))).unwrap_or(false);
    let module: Option<String> = if module_on { chess.get("module").and_then(|m| m.get("id")).and_then(|x| x.as_str()).map(|s| s.to_string()) } else { None };
    let picked = selected_skill_id(b, u);
    let prob = num(b1.get("prob"), 0.0);
    let s1 = SkillSpec {
        kind: Some("duration".into()), mods: Some(mods(&[("defPct", num(b1.get("def"), 0.0))])),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let mut bs = BuffSpec::new("kalts:physicalBlock"); bs.tags = vec!["skill".into()];
            bs.injury_fn = Some(Rc::new(move |b2: &mut Battle, ev: &mut crate::sim::attack::InjuryEvent| { if ev.typ == "phys" { ev.block(b2, Some(prob)); } }));
            bt.add_buff(c.unit, bs);
        })),
        on_end: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| { bt.remove_buff_key(c.unit, "kalts:physicalBlock"); })),
        ..Default::default()
    };
    let s2 = SkillSpec {
        kind: Some("duration".into()), mods: Some(mods(&[("aspd", num(b2.get("attack_speed"), 0.0))])),
        on_start: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| { if !mon3trs_of(bt, c.unit).into_iter().any(|t| up(bt, t)) { bt.skill_end(c.unit, "binding"); } })),
        ..Default::default()
    };
    let hp_loss = num(b3.get("attack@hp_ratio"), 0.5);
    let s3 = SkillSpec {
        kind: Some("duration".into()),
        on_start: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| {
            match mon3trs_of(bt, c.unit).into_iter().find(|&t| up(bt, t)) {
                None => bt.skill_end(c.unit, "binding"),
                Some(m) => { bt.units[m].mem.insert("s3NoKill".into(), json!(true)); }
            }
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            if c.reason != "duration" { return; }
            for m in mon3trs_of(bt, c.unit) {
                if !up(bt, m) || !crate::jsv::truthy(bt.units[m].mem.get("s3NoKill")) { continue; }
                bt.units[m].mem.insert("s3NoKill".into(), json!(false));
                let mh = bt.units[m].s().max_hp;
                bt.deal_hp_lose(m, mh * hp_loss, Some(m), vec!["kalts:meltdown".into()], false);
            }
        })),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, None, vec![(K_S1, s1), (K_S2, s2), (K_S3, s3)]);
    let no_module = !module_on;
    let (kt0, kb1, kb2, kb3) = (t0.clone(), b1.clone(), b2.clone(), b3.clone());
    let t_mon3tr: InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| {
        for i in 0..bt.ally_units.len() {
            let t = bt.ally_units[i];
            if !is_mon3tr_of(bt, t, unit) || bt.units[t].alive || bt.units[t].deployed { continue; }
            if bt.units[t].kit.is_some() { bt.off_owner(&Owner::Unit(t)); }
            bt.setup_unit_with(t, Some(mon3tr_kit(unit, kt0.clone(), kb1.clone(), kb2.clone(), kb3.clone())));
        }
        bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) { return; }
            for t in mon3trs_of(b2, unit) { if b2.units[t].alive { b2.retreat(t, "retreat", true, false); } }
        }), 0.0, Owner::Unit(unit), false);
        bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) { return; }
            for t in mon3trs_of(b2, unit) { if !b2.units[t].alive && !b2.units[t].removed { let now = b2.time; b2.units[t].mem.insert("readyAt".into(), json!(now)); } }
        }), 0.0, Owner::Unit(unit), false);
        // the heal order: herself, her Mon3tr (and, with no module, an operator Mon3tr) first when injured
        bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.attacker != Some(unit) || crate::sim::ai::effective_profile(b2, unit).dmg_type != "heal" { return; }
            let keys = b2.units[unit].range_keys.clone();
            let first = |b: &Battle, a: UId| a == unit || is_mon3tr_of(b, a, unit) || (no_module && b.units[a].kind == Kind::Op && b.units[a].def.op().char_id.as_deref() == Some(OP_MON3TR));
            let pri: Vec<UId> = b2.injured_allies_in_keys(&keys, unit, false).into_iter().filter(|&a| first(b2, a)).collect();
            if pri.is_empty() { return; }
            let mut keyed: Vec<(UId, f64, f64, f64)> = pri.iter().map(|&a| (a, b2.units[a].hp_ratio(), if a == unit { -1.0 } else { 0.0 }, b2.units[a].deploy_seq as f64)).collect();
            keyed.sort_by(|x, y| {
                let d = x.1 - y.1; if d != 0.0 && !d.is_nan() { return d.partial_cmp(&0.0).unwrap(); }
                let s = if x.0 == unit { -1.0 } else if y.0 == unit { 1.0 } else { 0.0 }; if s != 0.0 { return s.partial_cmp(&0.0).unwrap(); }
                let q = x.3 - y.3; if q != 0.0 && !q.is_nan() { return q.partial_cmp(&0.0).unwrap(); }
                std::cmp::Ordering::Equal
            });
            c.targets = vec![keyed[0].0];
        }), 10.0, Owner::Unit(unit), false);
    });
    let hs = num(tb.get("heal_scale"), 1.0);
    let hr = num(tb.get("hp_ratio"), 0.5);
    let install: InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| {
        let which = match module.as_deref() { Some(PHY_X) => 1, Some(PHY_Y) => 2, _ => 0 };
        if which != 0 && hs != 1.0 {
            bt.on("heal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let t = match c.target { Some(t) => t, None => return };
                if c.source != Some(unit) || crate::jsv::truthy(c.extra.get("regen")) { return; }
                let boosted = if which == 1 { b2.units[t].hp_ratio() <= hr + 1e-9 } else { b2.units[t].ground };
                if boosted { c.amount *= hs; }
            }), 0.0, Owner::Unit(unit), false);
        }
        if picked.as_deref() == Some(K_S2) || picked.as_deref() == Some(K_S3) {
            bt.every(BIND_IV, Rc::new(move |b2: &mut Battle, _s: &SchedRef| {
                if !b2.units[unit].alive || !b2.units[unit].deployed || b2.units[unit].skill.is_none() { return; }
                if mon3trs_of(b2, unit).into_iter().any(|t| up(b2, t)) { if b2.units[unit].find_buff(BIND_KEY).is_some() { b2.remove_buff_key(unit, BIND_KEY); } return; }
                if b2.units[unit].skill.as_ref().unwrap().active { b2.skill_end(unit, "binding"); }
                { let sk = b2.units[unit].skill.as_mut().unwrap(); sk.sp = 0.0; sk.charges = 0.0; }
                if b2.units[unit].find_buff(BIND_KEY).is_none() { let mut bs = BuffSpec::new(BIND_KEY); bs.flags = Some(Flags::of(&["noSp"])); bs.tags = vec!["skill".into()]; b2.add_buff(unit, bs); }
            }), Owner::Unit(unit), true);
        }
    });
    let _ = Cell::new(0);
    Kit {
        skill,
        talents: vec![t_mon3tr],
        install: Some(install),
        trait_: Some(ProfileOv { heal_through: Some(Rc::new(|b2: &Battle, healer: UId, a: UId| is_mon3tr_of(b2, a, healer))), ..Default::default() }),
        generic: false, from_tokens: false,
    }
}
