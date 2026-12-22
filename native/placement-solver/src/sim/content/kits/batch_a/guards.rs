//! 自选 近卫 / 重装 kits: op-helage.js (赫拉格 S2), op-demetr.js (贝洛内 S2), op-judge.js (斥罪 S2), op-headb2.js (怒潮凛冬 S2 / S3),
//! op-irene.js (艾丽妮 S3) — with their talents, traits and modules. The other skills are todo.
use super::super::{allies_for, enemies_in_grid, give_sp, num, on_hit_by, on_hit_on, rec_bb, select_spec, selected_skill_id, skill_rec, stat_buff, talent_bb, toggle_buff, trait_bb, up};
use super::{any, bb_of, deal_sourceless, ground, grid_lit, grid_val, hold_protect, once, sk_on, talent_at};
use crate::sim::attack::{DamageInfo, DmgOpts, ObserveEvent};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::queries::{absolute_range_keys, TargetRule};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn prevented(c: &Ctx) -> bool { c.extra.get("prevented").and_then(|x| x.as_bool()) == Some(true) }
fn prevent(c: &mut Ctx) { c.extra.insert("prevented".into(), true.into()); }

// ---------------------------------------------------------------- 赫拉格 helage
pub fn helage(b: &mut Battle, u: UId) -> Kit {
    const S2: &str = "skchr_helage_2";
    let chess = b.units[u].def.op().raw.clone();
    let (t0, t1, t2) = (talent_at(&chess, 0), talent_at(&chess, 1), talent_at(&chess, 2));
    let tb = trait_bb(&chess);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S2) { todo!("helage skill {:?}", sid); }
    let b2 = bb_of(&chess, S2);
    let s2 = SkillSpec { kind: Some("duration".into()), mods: Some(vec![("atkPct".into(), num(b2.get("atk"), 0.0)), ("dodgePhys".into(), num(b2.get("prob"), 0.0))]),
        attack: Some(ProfileOv { hits: Some(2.0), ..Default::default() }), ..Default::default() };
    let skill = select_spec(b, u, None, vec![(S2, s2)]);
    let berserk = { let t0 = t0.clone(); Rc::new(move |b: &mut Battle, unit: UId| {
        let (max_as, min_hp) = (num(t0.get("min_attack_speed"), 0.0), num(t0.get("min_hp_ratio"), 0.0));
        if !(max_as > 0.0) || !(min_hp < 1.0) { return; }
        const KEY: &str = "talent:helage:berserk";
        b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
            let cur = bt.units[unit].find_buff(KEY);
            if !up(bt, unit) { if cur.is_some() { bt.remove_buff_key(unit, KEY); } return; }
            let v = max_as * crate::jsmath::max(0.0, crate::jsmath::min(1.0, (1.0 - bt.units[unit].hp_ratio()) / (1.0 - min_hp)));
            if let Some(c) = &cur { if (c.borrow().data.get("v").and_then(|x| x.as_f64()).unwrap_or(0.0) - v).abs() < 0.05 { return; } }
            if v < 0.05 { if cur.is_some() { bt.remove_buff_key(unit, KEY); } return; }
            let mut bs = BuffSpec::new(KEY); bs.mods = Some(vec![("aspd".into(), v)]); bs.data.insert("v".into(), v.into()); bs.tags = vec!["talent".into()];
            bt.add_buff(unit, bs);
        }), 0.0, Owner::Unit(unit), false);
    }) };
    let regen = Rc::new(move |b: &mut Battle, unit: UId| {
        let r = num(t1.get("hp_recovery_per_sec"), 0.0);
        if r > 0.0 { toggle_buff(b, unit, "talent:helage:regen", Rc::new(|bt: &mut Battle, x: UId| bt.units[x].blocking.is_empty()), vec![("hpRegen".into(), r)]); }
        let (low_hp, low_regen) = (num(t2.get("hp_ratio"), 0.0), num(t2.get("hp_recovery_per_sec"), 0.0));
        if low_regen > 0.0 && low_hp > 0.0 {
            toggle_buff(b, unit, "talent:helage:regenLow", Rc::new(move |bt: &mut Battle, x: UId| !bt.units[x].blocking.is_empty() && bt.units[x].hp_ratio() < low_hp), vec![("hpRegen".into(), low_regen)]);
        }
    });
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        let (dr, below) = (num(t0.get("damage_resistance"), 0.0), num(t0.get("hp_ratio"), 0.0));
        if dr > 0.0 && below > 0.0 {
            let keep = Rc::new(move |bt: &mut Battle| { if up(bt, unit) && bt.units[unit].hp_ratio() < below { hold_protect(bt, unit, dr, 1.5 * bt.dt, Some(unit)); } });
            { let k = keep.clone(); b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| k(bt)), 0.0, Owner::Unit(unit), false); }
            on_hit_on(b, unit, Rc::new(move |bt: &mut Battle, _c: &mut Ctx| keep(bt)));
        }
        let rise = num(tb.get("hp_ratio"), 0.0);
        if rise > 0.0 {
            let rose: Rc<Cell<Option<u64>>> = Default::default();
            b.on("fatal", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(unit) || prevented(c) || rose.get() == Some(bt.units[unit].deploy_seq) { return; }
                rose.set(Some(bt.units[unit].deploy_seq));
                prevent(c);
                let mh = bt.units[unit].s().max_hp;
                bt.units[unit].hp = crate::jsmath::max(1.0, mh * rise);
            }), -50.0, Owner::Unit(unit), false);
        }
    });
    Kit { skill, talents: vec![berserk, regen], install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 贝洛内 demetr
const MEANS_KEY: &str = "talent:demetr:means";
const MEANS_SLUG_KEY: &str = "talent:demetr:means:sluggish";
#[derive(Clone, Copy)]
struct Means { pct: f64, cap5: f64, cap8: f64, dur: f64 }
fn demetr_s2_on(b: &Battle, u: UId) -> bool { sk_on(b, u, "skchr_demetr_2") }
// One 【手段】 per enemy per 贝洛内 (demetr_t1[def_dec] filtered to its source): stacks, the timer and the S2 cap are that
// source's own; a lone 贝洛内 keeps MEANS_KEY, each further one is MEANS_KEY#id. Only the strongest reduction acts
// (PRTS 「仅防御减少量最高者生效」): DEF ×(1 − |def| × stacks) of that one.
fn means_src(bf: &BuffRef) -> Option<UId> { bf.borrow().data.get("src").and_then(|x| x.as_u64()).map(|x| x as UId) }
fn means_num(bf: &BuffRef, k: &str) -> f64 { bf.borrow().data.get(k).and_then(|v| v.as_f64()).unwrap_or(f64::NAN) }
/// isMeans(b)
fn is_means(k: &str) -> bool { k == MEANS_KEY || (k.starts_with(MEANS_KEY) && k[MEANS_KEY.len()..].starts_with('#')) }
/// meansRecs(e)
fn means_recs(b: &Battle, e: UId) -> Vec<BuffRef> { b.units[e].buffs.iter().filter(|x| is_means(&x.borrow().key)).cloned().collect() }
/// recOfSrc(e, unit)
fn rec_of_src(b: &Battle, e: UId, unit: UId) -> Option<BuffRef> { means_recs(b, e).into_iter().find(|x| means_src(x) == Some(unit)) }
/// cutOf(d)
fn cut_of(bf: &BuffRef) -> f64 { means_num(bf, "pct") * means_num(bf, "stacks") }
/// meansKey(e, unit): the key of this source's 【手段】; the only one on the enemy stays MEANS_KEY
fn means_key(b: &Battle, e: UId, unit: UId) -> String {
    if let Some(cur) = rec_of_src(b, e, unit) { return cur.borrow().key.clone(); }
    if b.units[e].find_buff(MEANS_KEY).is_some() { format!("{}#{}", MEANS_KEY, b.units[unit].id) } else { MEANS_KEY.to_string() }
}
/// syncCuts(e): only the largest |def| × stacks multiplies DEF (the rest stay ×1); an equal cut keeps the earlier buff
fn sync_cuts(b: &mut Battle, e: UId) {
    let recs = means_recs(b, e);
    if recs.is_empty() { return; }
    let (mut best, mut best_cut) = (0usize, cut_of(&recs[0]));
    for (i, r) in recs.iter().enumerate().skip(1) { let c = cut_of(r); if c > best_cut { best = i; best_cut = c; } }
    let win = crate::jsmath::max(0.0, 1.0 - best_cut);
    let mut dirty = false;
    for (i, r) in recs.iter().enumerate() {
        let want = if i == best { win } else { 1.0 };
        let cur = r.borrow().mods.as_ref().and_then(|m| m.iter().find(|x| x.0 == "defMul").map(|x| x.1));
        if cur.map(|c| c != want).unwrap_or(true) { r.borrow_mut().mods = Some(vec![("defMul".into(), want)]); dirty = true; }
    }
    if dirty { b.units[e].mark_dirty(); }
}
/// syncSluggish(battle, e): 停顿 while any source's own stacks are at its S2 cap, as long as the longest such 【手段】
fn sync_sluggish(b: &mut Battle, e: UId) {
    let (mut dur, mut src) = (0.0f64, None);
    for r in means_recs(b, e) {
        let tl = r.borrow().time_left;
        if !(means_num(&r, "stacks") >= means_num(&r, "cap8")) || !(tl > dur) { continue; }
        dur = tl;
        src = means_src(&r);
    }
    if !(dur > 1e-6) {
        if b.units[e].find_buff(MEANS_SLUG_KEY).is_some() { b.remove_buff_key(e, MEANS_SLUG_KEY); }
        return;
    }
    let mut s2 = BuffSpec::new(MEANS_SLUG_KEY); s2.duration = Some(dur); s2.refresh = Some(Refresh::Replace); s2.source = src; s2.status = Some("sluggish".into());
    s2.mods = Some(vec![("moveMul".into(), 0.2)]); s2.visible = true; s2.tags = vec!["talent".into()];
    b.add_buff(e, s2);
}
/// writeMeans(battle, e, unit, data, dur): this source's 【手段】 (refresh resets its own timer; a cap drop passes the time it had left)
fn write_means(b: &mut Battle, e: UId, unit: UId, stacks: f64, pct: f64, cap5: f64, cap8: f64, dur: f64) {
    let key = means_key(b, e, unit);
    let mut bs = BuffSpec::new(&key); bs.duration = Some(dur); bs.refresh = Some(Refresh::Replace); bs.source = Some(unit);
    bs.mods = Some(vec![("defMul".into(), 1.0)]);
    for (k, v) in [("stacks", stacks), ("pct", pct), ("cap5", cap5), ("cap8", cap8)] { bs.data.insert(k.into(), v.into()); }
    bs.data.insert("src".into(), Value::from(unit as u64));
    bs.tags = vec!["talent".into()];
    // onMeansExpire
    bs.on_expire = Some(Rc::new(|bt: &mut Battle, x: UId, _b: &BuffRef, _dt: f64| { sync_cuts(bt, x); sync_sluggish(bt, x); }));
    b.add_buff(e, bs);
}
/// applyMeans(battle, unit, e, p): put / refresh this 贝洛内's 【手段】 on `e` and retarget the DEF cut
fn apply_means(b: &mut Battle, unit: UId, e: UId, p: Means) {
    let cur = rec_of_src(b, e, unit);
    let old = cur.as_ref().and_then(|c| c.borrow().data.get("stacks").and_then(|x| x.as_f64())).unwrap_or(0.0);
    let cap = if demetr_s2_on(b, unit) { p.cap8 } else { p.cap5 };
    let stacks = if old < cap { old + 1.0 } else { old };
    write_means(b, e, unit, stacks, p.pct, p.cap5, p.cap8, p.dur);
    sync_cuts(b, e);
    sync_sluggish(b, e);
}
/// installMeansTick(battle): the battle-wide 0.1 s update (once): above its own normal cap without its 贝洛内 in S2 ⇒ back to it
fn install_means_tick(b: &mut Battle) {
    once(b, "once:demetr:means", |b| {
        b.every(0.1, Rc::new(|bt: &mut Battle, _s: &SchedRef| {
            let mut __li = 0usize; while __li < bt.enemies.len() { let e = bt.enemies[__li]; __li += 1;
                if !bt.units[e].alive { continue; }
                let mut pending: Vec<BuffRef> = vec![];
                for bf in means_recs(bt, e) {
                    if !(means_num(&bf, "stacks") > means_num(&bf, "cap5")) { continue; }
                    if let Some(s) = means_src(&bf) { if up(bt, s) && demetr_s2_on(bt, s) { continue; } }
                    pending.push(bf);
                }
                if pending.is_empty() { continue; }
                for bf in pending {
                    let (pct, cap5, cap8, left) = (means_num(&bf, "pct"), means_num(&bf, "cap5"), means_num(&bf, "cap8"), bf.borrow().time_left);
                    let src = match means_src(&bf) { Some(s) => s, None => continue };
                    write_means(bt, e, src, cap5, pct, cap5, cap8, left);
                }
                sync_cuts(bt, e);
                sync_sluggish(bt, e);
            }
        }), Owner::None, false);
    });
}
pub fn demetr(b: &mut Battle, u: UId) -> Kit {
    const S2: &str = "skchr_demetr_2"; const S3: &str = "skchr_demetr_3";
    const STREET_KEY: &str = "talent:demetr:street";
    let chess = b.units[u].def.op().raw.clone();
    let tb = trait_bb(&chess);
    let (t0, t1) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let (b2, b3) = (bb_of(&chess, S2), bb_of(&chess, S3));
    let s2r = skill_rec(&chess, S2);
    let means = Means { pct: num(t0.get("attack@def"), 0.0).abs(), cap5: crate::jsmath::max(1.0, num(t0.get("attack@limited_stack_cnt"), 5.0).floor()),
        cap8: crate::jsmath::max(1.0, num(t0.get("attack@s2_limited_stack_cnt"), 8.0).floor()), dur: num(t0.get("attack@def_dec_duration"), 10.0) };
    let (hp_hi, hp_lo) = (num(t0.get("min_hp_ratio"), 1.0), num(t0.get("max_hp_ratio"), 0.2));
    let (add_lo, add_hi) = (num(t0.get("min_add_on_scale"), 0.0), num(t0.get("max_add_on_scale"), 0.0));
    let prob = num(b3.get("attack@demetr_s3[bonus].prob"), 0.0);
    let prob_scale = num(b3.get("attack@demetr_s3[bonus].prob_atk_scale"), 1.0);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S2) { todo!("demetr skill {:?}", sid); }
    let grid = grid_val(s2r.as_ref().and_then(|r| r.get("rangeGrid"))).filter(|g| !g.is_empty());
    let s2 = SkillSpec { kind: Some("duration".into()), mods: Some(vec![("aspd".into(), num(b2.get("attack_speed"), 0.0))]),
        targeting: Some(Targeting { range_grid: grid, max_targets: Some(crate::jsmath::max(1.0, num(b2.get("attack@max_target"), 3.0))), ..Default::default() }),
        attack: Some(ProfileOv { atk_scale: Some(num(b2.get("attack@atk_scale"), 1.0)), ..Default::default() }), ..Default::default() };
    let skill = select_spec(b, u, None, vec![(S2, s2)]);
    let family = Rc::new(move |b: &mut Battle, unit: UId| {
        install_means_tick(b);
        b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let t = match c.target { Some(t) => t, None => return };
            if c.source != Some(unit) || !c.info.as_ref().map(|d| d.borrow().is_attack).unwrap_or(false) || bt.units[t].side != Side::Enemy || !bt.units[t].alive { return; }
            if means.pct > 0.0 { apply_means(bt, unit, t, means); }
        }), 10.0, Owner::Unit(unit), false);
        if add_hi != 0.0 || add_lo != 0.0 {
            on_hit_by(b, unit, Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let r = bt.units[c.target.unwrap()].hp_ratio();
                let t = if hp_hi > hp_lo { crate::jsmath::min(1.0, crate::jsmath::max(0.0, (hp_hi - r) / (hp_hi - hp_lo))) } else if r <= hp_lo { 1.0 } else { 0.0 };
                if let Some(d) = &c.info { d.borrow_mut().mul *= 1.0 + add_lo + (add_hi - add_lo) * t; }
            }), 0.0);
        }
    });
    let street = Rc::new(move |b: &mut Battle, unit: UId| {
        let (init, dec, cnt) = (num(t1.get("init_prob"), 0.0), num(t1.get("dec_prob"), 0.0), crate::jsmath::max(0.0, num(t1.get("trig_cnt"), 0.0).floor()));
        if !(init > 0.0) { return; }
        fn set(bt: &mut Battle, unit: UId, p: f64) {
            let mut bs = BuffSpec::new(STREET_KEY); bs.mods = Some(vec![("dodgePhys".into(), p), ("dodgeArts".into(), p)]); bs.data.insert("p".into(), p.into()); bs.tags = vec!["talent".into()];
            bt.add_buff(unit, bs);
        }
        b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) { return; }
            let seq = bt.units[unit].deploy_seq;
            let p = Rc::new(Cell::new(init)); let n = Rc::new(Cell::new(0.0f64));
            set(bt, unit, p.get());
            if !(dec > 0.0) || cnt == 0.0 { return; }
            bt.every(1.0, Rc::new(move |b2: &mut Battle, sc: &SchedRef| {
                if !b2.units[unit].alive || b2.units[unit].deploy_seq != seq { sc.borrow_mut().cancelled = true; return; }
                p.set((p.get() - dec).abs());
                set(b2, unit, p.get());
                n.set(n.get() + 1.0);
                if n.get() >= cnt { sc.borrow_mut().cancelled = true; }
            }), Owner::Unit(unit), false);
        }), 0.0, Owner::Unit(unit), false);
    });
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        let aspd = num(tb.get("attack_speed"), 0.0);
        if aspd != 0.0 { let hr = num(tb.get("hp_ratio"), 0.5); toggle_buff(b, unit, "trait:demetr:aspd", Rc::new(move |bt: &mut Battle, x: UId| bt.units[x].hp_ratio() > hr), vec![("aspd".into(), aspd)]); }
        // S3 清算's hooks (the selected skill is S2: mem.demetrS3 is never set, none of them acts; s3On is false, so no draw)
        if prob > 0.0 && prob_scale != 1.0 {
            on_hit_by(b, unit, Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if sk_on(bt, unit, S3) && bt.rng.chance(prob) { if let Some(d) = &c.info { d.borrow_mut().amount *= prob_scale; } }
            }), 0.0);
        }
        b.on("hit", Rc::new(|_bt: &mut Battle, _c: &mut Ctx| {}), 0.0, Owner::Unit(unit), false);
        b.on("damaged", Rc::new(|_bt: &mut Battle, _c: &mut Ctx| {}), 0.0, Owner::Unit(unit), false);
        b.on("death", Rc::new(|_bt: &mut Battle, _c: &mut Ctx| {}), 0.0, Owner::Unit(unit), false);
        b.on("fatal", Rc::new(|_bt: &mut Battle, _c: &mut Ctx| {}), -50.0, Owner::Unit(unit), false);
    });
    Kit { skill, talents: vec![family, street], install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 斥罪 judge
pub fn judge(b: &mut Battle, u: UId) -> Kit {
    const S1: &str = "skchr_judge_1"; const S2: &str = "skchr_judge_2";
    const BARRIER: &str = "talent:judge:barrier";
    const S2_FIRST: f64 = 0.9; const S2_EVERY: f64 = 1.0;
    let chess = b.units[u].def.op().raw.clone();
    let tb = trait_bb(&chess);
    let (t0, t1) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let b2 = bb_of(&chess, S2);
    let s2r = skill_rec(&chess, S2);
    let cap_ratio = num(t0.get("max_hp_ratio"), 3.0);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S2) { todo!("judge skill {:?}", sid); }
    let dr = num(b2.get("damage_resistance"), 0.0);
    let shield_s2 = num(b2.get("shield_scale"), 0.0);
    let protect = move |bt: &mut Battle, unit: UId| { let tl = bt.units[unit].skill.as_ref().unwrap().time_left; hold_protect(bt, unit, dr, crate::jsmath::max(0.05, tl), Some(unit)); };
    let shield_scale = move |bt: &Battle, unit: UId| 1.0 + if sk_on(bt, unit, S2) { shield_s2 } else { 0.0 };
    let gain = move |bt: &mut Battle, unit: UId, amount: f64| -> f64 {
        if !up(bt, unit) || !(amount > 0.0) { return 0.0; }
        let cap = bt.units[unit].s().max_hp * cap_ratio;
        let cur = bt.units[unit].find_buff(BARRIER);
        let have = cur.as_ref().map(|c| c.borrow().shield).unwrap_or(0.0);
        if !(cap > have + 1e-9) { return 0.0; }
        let next = crate::jsmath::min(cap, have + amount);
        if let Some(c) = cur { c.borrow_mut().shield = next; bt.units[unit].mark_dirty(); }
        else { let mut bs = BuffSpec::new(BARRIER); bs.shield = Some(next); bs.keep_empty_shield = true; bs.injury_priority = -1000.0; bs.visible = true; bs.tags = vec!["talent".into()]; bt.add_buff(unit, bs); }
        next - have
    };
    let grid = grid_val(s2r.as_ref().and_then(|r| r.get("rangeGrid"))).filter(|g| !g.is_empty())
        .unwrap_or_else(|| grid_lit(&[(1, -1), (1, 0), (1, 1), (0, -1), (0, 0), (0, 1), (-1, -1), (-1, 0), (-1, 1)]));
    let atk_scale = num(b2.get("atk_scale"), 0.0);
    let next: Rc<Cell<f64>> = Rc::new(Cell::new(0.0));
    let s2 = SkillSpec { kind: Some("duration".into()), attack: Some(ProfileOv { no_attack: Some(true), ..Default::default() }),
        on_start: Some({ let next = next.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| { next.set(S2_FIRST); protect(bt, c.unit); }) }),
        on_tick: Some({ let next = next.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            protect(bt, unit);
            next.set(next.get() - c.dt);
            while next.get() <= 1e-9 && up(bt, unit) {
                next.set(next.get() + S2_EVERY);
                let foes = enemies_in_grid(bt, unit, Some(&grid), 0, None, false, false);
                let amount = { let s = bt.units[unit].s(); s.atk * atk_scale * s.atk_scale_mul };
                for e in foes { if bt.units[e].alive { bt.deal_damage(Some(unit), e, DmgOpts { amount, typ: "arts".into(), is_skill: true, tags: vec!["skill".into(), "judge:atonement".into()], ..Default::default() }); } }
            }
        }) }),
        on_end: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            if bt.units[unit].find_buff("protect").map(|x| x.borrow().source == Some(unit)).unwrap_or(false) { bt.remove_buff_key(unit, "protect"); }
        })),
        ..Default::default() };
    let skill = select_spec(b, u, None, vec![(S2, s2)]);
    let guard = Rc::new(move |b: &mut Battle, unit: UId| {
        let (born, kill) = (num(t0.get("born_hp_ratio"), 0.0), num(t0.get("kill_hp_ratio"), 0.0));
        b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit == Some(unit) { let a = bt.units[unit].s().max_hp * born * shield_scale(bt, unit); gain(bt, unit, a); }
        }), 0.0, Owner::Unit(unit), false);
        b.on("kill", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.killer == Some(unit) && c.victim.map(|v| bt.units[v].side == Side::Enemy).unwrap_or(false) { let a = bt.units[unit].s().max_hp * kill * shield_scale(bt, unit); gain(bt, unit, a); }
        }), 0.0, Owner::Unit(unit), false);
    });
    let thorns = Rc::new(move |b: &mut Battle, unit: UId| {
        let scale = num(t1.get("atk_scale"), 0.0);
        if !(scale > 0.0) { return; }
        let mut bs = BuffSpec::new("judge:thorns"); bs.persist = true; bs.allow_dead = true;
        bs.observe_fn = Some(Rc::new(move |bt: &mut Battle, c: &ObserveEvent| {
            let barrier = bt.units[unit].find_buff(BARRIER).map(|x| x.borrow().shield).unwrap_or(0.0);
            let src = match c.source { Some(s) => s, None => return };
            let by_enemy = bt.units[src].side == Side::Enemy && { let d = c.dmg.borrow(); !d.sourceless && c.typ != "element" && !super::hp_loss(&d) };
            if !bt.units[unit].alive || !(barrier > 1e-9) || !by_enemy || !bt.units[src].alive { return; }
            let amount = { let s = bt.units[unit].s(); s.atk * scale * s.atk_scale_mul };
            bt.deal_damage(Some(unit), src, DmgOpts { amount, typ: "arts".into(), can_dodge: Some(false), ignore_select: true, tags: vec!["talent".into(), "counter".into(), "judge:thorns".into()], ..Default::default() });
        }));
        b.add_buff(unit, bs);
    });
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        let _ = S1;
        let cut = num(tb.get("damage_scale"), 1.0);
        if cut != 1.0 {
            b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.target == Some(unit) && c.source.map(|s| bt.units[s].blocked_by == Some(unit)).unwrap_or(false) { if let Some(d) = &c.info { d.borrow_mut().mul *= cut; } }
            }), 0.0, Owner::Unit(unit), false);
        }
        let (ma, md) = (num(tb.get("atk"), 0.0), num(tb.get("def"), 0.0));
        if ma != 0.0 || md != 0.0 {
            toggle_buff(b, unit, "trait:judge:alone", Rc::new(|bt: &mut Battle, x: UId| !bt.ally_units.iter().any(|&a| { let y = &bt.units[a];
                a != x && y.kind == Kind::Op && y.alive && y.deployed && !y.hidden && crate::jsmath::max((y.tile_r - bt.units[x].tile_r).abs() as f64, (y.tile_c - bt.units[x].tile_c).abs() as f64) == 1.0 })),
                vec![("atkPct".into(), ma), ("defPct".into(), md)]);
        }
    });
    Kit { skill, talents: vec![guard, thorns], install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 怒潮凛冬 headb2
const X5: [(i32, i32); 5] = [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)];
const HIGHLAND_TAG: &str = "headb2Highland";
const HAMMER_TAG: &str = "headb2Hammer";
fn is_high(b: &Battle, r: i32, c: i32) -> bool { !b.grid.tile(r, c).height_low }
/// highlandsAround(battle, x, y, r)
fn highlands_around(b: &Battle, x: f64, y: f64, r: f64) -> Vec<i32> {
    let mut out = vec![];
    let mut row = (y - r).floor() as i32;
    while row as f64 <= (y + r).ceil() {
        let mut col = (x - r).floor() as i32;
        while col as f64 <= (x + r).ceil() {
            if b.grid.in_rect(row, col) && is_high(b, row, col) {
                let dx = crate::jsmath::max((x - col as f64).abs() - 0.5, 0.0); let dy = crate::jsmath::max((y - row as f64).abs() - 0.5, 0.0);
                if dx * dx + dy * dy <= r * r + 1e-9 { out.push(row * COLS + col); }
            }
            col += 1;
        }
        row += 1;
    }
    out
}
fn highland_neighbours(b: &Battle, k: i32) -> Vec<i32> {
    let (r, c) = (k / COLS, k % COLS);
    let mut out = vec![];
    for (dr, dc) in X5 { if dr == 0 && dc == 0 { continue; } let (rr, cc) = (r + dr, c + dc); if b.grid.in_rect(rr, cc) && is_high(b, rr, cc) { out.push(rr * COLS + cc); } }
    out
}
#[derive(Clone)]
struct HeadP { hx_scale: f64, hx_cnt: f64, splash_atk: f64, sluggish: f64, bonus: f64, unmovable: f64, sp_per: f64, atk_scale: f64, trait_share: f64, splash_mul: f64 }
impl HeadP { fn hamx(&self, n: f64) -> f64 { if self.hx_scale != 1.0 && n >= self.hx_cnt { self.hx_scale } else { 1.0 } } }
fn highland_strike(b: &mut Battle, unit: UId, k: i32, atk: f64, s3: bool, p: &HeadP) {
    let (r, c) = (k / COLS, k % COLS);
    let keys: Vec<i32> = X5.iter().filter(|(dr, dc)| b.grid.in_rect(r + dr, c + dc)).map(|(dr, dc)| (r + dr) * COLS + c + dc).collect();
    let foes = b.enemies_on_tiles(&keys, Some(unit), Some(ground()));
    if foes.is_empty() { return; }
    let amount = atk * p.splash_atk * if s3 { p.bonus } else { 1.0 } * p.hamx(foes.len() as f64);
    for e in foes {
        if !b.units[e].alive { continue; }
        deal_sourceless(b, unit, e, DmgOpts { amount, typ: "phys".into(), is_splash: true, can_dodge: Some(false), is_projectile: true, tags: vec![HIGHLAND_TAG.into()], ..Default::default() });
        if !b.units[e].alive { continue; }
        if s3 { b.apply_status(e, "bind", StatusOpts { duration: Some(p.unmovable), source: Some(unit), ..Default::default() }); }
        else if p.sluggish > 0.0 { b.apply_status(e, "sluggish", StatusOpts { duration: Some(p.sluggish), source: Some(unit), ..Default::default() }); }
    }
}
fn highland_trigger(b: &mut Battle, unit: UId, k: i32, step: i32, depth: i32, seq: u64, atk: f64, s3: bool, sp: f64, seen: Rc<RefCell<Vec<i32>>>, p: Rc<HeadP>) {
    if sp > 0.0 { give_sp(b, unit, sp, "talent"); }
    let delay = if step > 0 && s3 { 0.125 } else { 0.1 };
    b.after(delay, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
        if !(bt.units[unit].alive && bt.units[unit].deployed && bt.units[unit].deploy_seq == seq) { return; }
        highland_strike(bt, unit, k, atk, s3, &p);
        if step >= depth { return; }
        for nb in highland_neighbours(bt, k) {
            if !seen.borrow().contains(&nb) { seen.borrow_mut().push(nb); highland_trigger(bt, unit, nb, step + 1, depth, seq, atk, s3, sp, seen.clone(), p.clone()); }
        }
    }), Owner::Unit(unit), false);
}
fn highland_round(b: &mut Battle, unit: UId, x: f64, y: f64, depth: i32, p: &Rc<HeadP>) {
    let tiles = highlands_around(b, x, y, 1.0);
    if tiles.is_empty() { return; }
    let seq = b.units[unit].deploy_seq; let atk = b.units[unit].s().atk;
    let s3 = sk_on(b, unit, "skchr_headb2_3");
    let sp = if b.units[unit].skill.as_ref().map(|s| s.id == "skchr_headb2_2").unwrap_or(false) { p.sp_per } else { 0.0 };
    let seen = Rc::new(RefCell::new(tiles.clone()));
    for k in tiles { highland_trigger(b, unit, k, 0, depth, seq, atk, s3, sp, seen.clone(), p.clone()); }
}
fn hammer(b: &mut Battle, unit: UId, k: i32, p: &Rc<HeadP>) {
    let (fr, fc) = b.units[unit].dir.vec();
    let (cx, cy) = (b.units[unit].x + fc as f64 * 1.0, b.units[unit].y + fr as f64 * 1.0);
    let (tr, tc) = (b.units[unit].tile_r + fr, b.units[unit].tile_c + fc);
    let mut main = None;
    if b.grid.in_rect(tr, tc) {
        let prof = b.units[unit].profile.clone().unwrap();
        let mut cands = b.enemies_in_keys(&[tr * COLS + tc], Some(unit), Some(prof.rule()));
        b.sort_enemy_targets(unit, &mut cands, prof.priority.as_deref());
        main = cands.first().copied();
    }
    let around: Vec<UId> = b.foes_in_radius(cx, cy, 1.5, true).into_iter().filter(|&e| Some(e) != main && !b.units[e].is_flying()).collect();
    let atk = b.units[unit].s().atk;
    let scale = p.atk_scale * p.hamx(if main.is_some() { 1.0 } else { 0.0 } + around.len() as f64);
    if let Some(m) = main { if b.units[m].alive { b.deal_damage(Some(unit), m, DmgOpts { amount: atk * scale, typ: "phys".into(), is_skill: true, tags: vec!["skill".into(), HAMMER_TAG.into()], ..Default::default() }); } }
    for e in around {
        if !b.units[e].alive { continue; }
        b.deal_damage(Some(unit), e, DmgOpts { amount: atk * scale * p.trait_share, typ: "phys".into(), is_skill: true, is_splash: true, mul: Some(p.splash_mul), tags: vec!["skill".into(), HAMMER_TAG.into()], ..Default::default() });
    }
    highland_round(b, unit, cx, cy, k - 1, p);
}
pub fn headb2(b: &mut Battle, u: UId) -> Kit {
    const S3: &str = "skchr_headb2_3";
    const STEP_KEY: &str = "skill:headb2:step"; const TIDE_KEY: &str = "talent:headb2:tide"; const TIDE_IV: f64 = 0.25;
    const STUDENTS: [&str; 7] = ["char_196_sunbr", "char_115_headbr", "char_194_leto", "char_405_absin", "char_195_glassb", "char_197_poca", "char_1051_headb2"];
    const HAMMER_FRAMES: [f64; 5] = [34.0, 85.0, 134.0, 183.0, 234.0]; // 12-20: 方舟测评#69's frames (one after OnAttack)
    let chess = b.units[u].def.op().raw.clone();
    let (t0, t1) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let tb = trait_bb(&chess);
    let (b2, b3) = (bb_of(&chess, "skchr_headb2_2"), bb_of(&chess, S3));
    let p = Rc::new(HeadP { hx_scale: num(tb.get("atk_scale_e"), 1.0), hx_cnt: num(tb.get("cnt"), f64::INFINITY), splash_atk: num(t0.get("attack@splash_atk_scale"), 0.0),
        sluggish: num(t0.get("attack@sluggish"), 0.0), bonus: num(b3.get("splash_atk_scale_bonus"), 1.0), unmovable: num(b3.get("unmovable"), 1.0),
        sp_per: num(b2.get("sp_per_highland"), 0.0), atk_scale: num(b3.get("atk_scale"), 1.0), trait_share: num(tb.get("attack@atk_scale_2"), 0.5), splash_mul: num(t0.get("damage_scale"), 1.0) });
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S3) && sid.as_deref() != Some("skchr_headb2_2") { todo!("headb2 skill {:?}", sid); }
    // S2 绝不罢休 (toggle, SP_FULL): skill range, ATK / DEF + for `duration` s; from the second cast of a deployment the
    // second values and no end (mem.headb2S2Casts, reset on deploy)
    const S2_KEY: &str = "skill:headb2:s2";
    let casts: Rc<Cell<f64>> = Rc::new(Cell::new(0.0));
    let (cs1, cs2) = (casts.clone(), casts);
    let s2grid = super::super::skill_rec(&chess, "skchr_headb2_2").and_then(|r| match r.get("rangeGrid") { Some(serde_json::Value::Array(a)) => Some(a.iter().map(|q| (q[0].as_f64().unwrap_or(0.0), q[1].as_f64().unwrap_or(0.0))).collect::<Vec<(f64, f64)>>()), _ => None });
    let (a1, d1, a2, d2) = (num(b2.get("atk"), 0.0), num(b2.get("def"), 0.0), num(b2.get("headb2_s_2[second].atk"), 0.0), num(b2.get("headb2_s_2[second].def"), 0.0));
    let s2 = SkillSpec { kind: Some("toggle".into()), trigger_rule: Some("SP_FULL".into()),
        targeting: Some(Targeting { range_grid: s2grid, ..Default::default() }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let later = cs1.get() >= 1.0;
            cs1.set(cs1.get() + 1.0);
            let (atk, def) = if later { (a2, d2) } else { (a1, d1) };
            let mut bs = BuffSpec::new(S2_KEY); bs.mods = Some(vec![("atkPct".into(), atk), ("defPct".into(), def)]); bs.tags = vec!["skill".into()];
            bt.add_buff(unit, bs);
            let sk = bt.units[unit].skill.as_mut().unwrap();
            sk.time_left = if later { f64::INFINITY } else { crate::jsmath::max(0.01, sk.duration) };
        })),
        on_tick: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let tl = bt.units[unit].skill.as_ref().unwrap().time_left;
            if !tl.is_finite() { return; }
            let tl = tl - c.dt;
            bt.units[unit].skill.as_mut().unwrap().time_left = tl;
            if tl <= 1e-9 { bt.skill_end(unit, "duration"); }
        })),
        on_end: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| { bt.remove_buff_key(c.unit, S2_KEY); })),
        ..Default::default() };
    let step = num(b3.get("atk_step"), 0.0);
    let s3 = SkillSpec { kind: Some("duration".into()), duration: Some(277.0 / 30.0), mods: Some(vec![("atkPct".into(), num(b3.get("atk_base"), 0.0))]),
        attack: Some(ProfileOv { no_attack: Some(true), ..Default::default() }),
        on_start: Some({ let p = p.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let n0 = bt.units[unit].skill.as_ref().unwrap().activations; let seq = bt.units[unit].deploy_seq;
            let done = Rc::new(Cell::new(0.0f64));
            for f in HAMMER_FRAMES {
                let (p, done) = (p.clone(), done.clone());
                bt.after(f / 30.0, Rc::new(move |b2: &mut Battle, _s: &SchedRef| {
                    let ok = { let x = &b2.units[unit]; x.alive && x.deployed && x.deploy_seq == seq && x.skill.as_ref().map(|s| s.active && s.activations == n0).unwrap_or(false) };
                    if !ok { return; }
                    if !b2.units[unit].can_act() { return; }
                    hammer(b2, unit, done.get() as i32 + 1, &p);
                    done.set(done.get() + 1.0);
                    if step != 0.0 { let mut bs = BuffSpec::new(STEP_KEY); bs.mods = Some(vec![("atkPct".into(), step * done.get())]); bs.tags = vec!["skill".into()]; b2.add_buff(unit, bs); }
                }), Owner::Unit(unit), false);
            }
        }) }),
        on_end: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| { bt.remove_buff_key(c.unit, STEP_KEY); })),
        ..Default::default() };
    let skill = select_spec(b, u, None, vec![("skchr_headb2_2", s2), (S3, s3)]);
    let splash_mul = p.splash_mul;
    let surge = Rc::new(move |b: &mut Battle, unit: UId| {
        if splash_mul == 1.0 { return; }
        b.on("hit", Rc::new(move |_bt: &mut Battle, c: &mut Ctx| {
            if c.source != Some(unit) { return; }
            if let Some(d) = &c.info { let mut d = d.borrow_mut(); if d.is_attack && d.is_splash && !d.tags.iter().any(|t| t == HAMMER_TAG) { d.mul *= splash_mul; } }
        }), 0.0, Owner::Unit(unit), false);
    });
    let tide = Rc::new(move |b: &mut Battle, unit: UId| {
        let (a, d, x) = (num(t1.get("atk"), 0.0), num(t1.get("def"), 0.0), num(t1.get("scale_bonus"), 1.0));
        if a == 0.0 && d == 0.0 { return; }
        let give = Rc::new(move |bt: &mut Battle| {
            let in_skill = bt.units[unit].skill.as_ref().map(|s| s.active && s.kind != "passive").unwrap_or(false);
            if !up(bt, unit) || !in_skill { return; }
            for o in allies_for(bt, unit) {
                if bt.units[o].kind != Kind::Op { continue; }
                let k = if bt.units[o].def.op().char_id.as_deref().map(|c| STUDENTS.contains(&c)).unwrap_or(false) { x } else { 1.0 };
                if let Some(cur) = bt.units[o].find_buff(TIDE_KEY) { let c = cur.borrow(); if c.source != Some(unit) && c.data.get("v").and_then(|v| v.as_f64()).unwrap_or(0.0) > a * k && c.time_left > 0.05 { continue; } }
                let mut bs = BuffSpec::new(TIDE_KEY); bs.duration = Some(TIDE_IV + 0.1); bs.mods = Some(vec![("atkPct".into(), a * k), ("defPct".into(), d * k)]); bs.source = Some(unit);
                bs.data.insert("v".into(), (a * k).into()); bs.tags = vec!["aura".into()];
                bt.add_buff(o, bs);
            }
        });
        { let g = give.clone(); b.every(TIDE_IV, Rc::new(move |bt: &mut Battle, _s: &SchedRef| g(bt)), Owner::Unit(unit), false); }
        { let g = give.clone(); b.on("skillStart", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { g(bt); } }), 0.0, Owner::Unit(unit), false); }
        b.on("skillEnd", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) { return; }
            for o in bt.ally_units.clone() { if let Some(bf) = bt.units[o].find_buff(TIDE_KEY) { if bf.borrow().source == Some(unit) { bt.remove_buff(o, &bf); } } }
        }), 0.0, Owner::Unit(unit), false);
    });
    let pt = p.clone();
    let trait_ = ProfileOv { after_hit: Some(Rc::new(move |bt: &mut Battle, unit: UId, _t: Option<UId>, _d: f64, x: f64, y: f64| {
        if bt.units[unit].alive && bt.units[unit].deployed { highland_round(bt, unit, x, y, 0, &pt); }
    })), ..Default::default() };
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        // S2's cast count of a deployment (mem.headb2S2Casts)
        let cs = cs2.clone();
        b.on("deploy", Rc::new(move |_bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { cs.set(0.0); } }), 0.0, Owner::Unit(unit), false);
        // S3: a 晕眩 or 睡眠 ends it (12-20)
        if b.units[unit].skill.as_ref().map(|s| s.id == S3).unwrap_or(false) {
            b.on("statusApplied", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.target != Some(unit) || !matches!(c.status.as_deref(), Some("stun") | Some("sleep")) { return; }
                if bt.units[unit].skill.as_ref().map(|s| s.active && s.id == S3).unwrap_or(false) { bt.skill_end(unit, "interrupted"); }
            }), 0.0, Owner::Unit(unit), false);
        }
        if p.hx_scale == 1.0 { return; }
        let st: Rc<Cell<(u64, f64)>> = Rc::new(Cell::new((0, 1.0)));
        let p = p.clone();
        b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let d = match &c.info { Some(d) => d.clone(), None => return };
            let (aid, ok) = { let d = d.borrow(); (d.attack_id, d.is_attack && d.attack_id != 0 && !d.tags.iter().any(|t| t == HAMMER_TAG)) };
            if c.source != Some(unit) || !ok { return; }
            if st.get().0 != aid {
                let t = c.target.unwrap();
                let r = bt.units[unit].profile.as_ref().map(|p| p.splash_radius).filter(|r| *r != 0.0 && !r.is_nan()).unwrap_or(1.0);
                let (tx, ty) = (bt.units[t].x, bt.units[t].y);
                let n = bt.foes_in_radius(tx, ty, r, true).into_iter().filter(|&e| e != t && !bt.units[e].is_flying()).count();
                st.set((aid, p.hamx(1.0 + n as f64)));
            }
            d.borrow_mut().amount *= st.get().1;
        }), 5.0, Owner::Unit(unit), false);
    });
    Kit { skill, talents: vec![surge, tide], install: Some(install), trait_: Some(trait_), ..Default::default() }
}

// ---------------------------------------------------------------- 艾丽妮 irene
pub fn irene(b: &mut Battle, u: UId) -> Kit {
    const S3: &str = "skchr_irene_3";
    let chess = b.units[u].def.op().raw.clone();
    let (t0, t1) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let tb = trait_bb(&chess);
    let b3 = bb_of(&chess, S3);
    let s3r = skill_rec(&chess, S3);
    let grid3 = grid_val(s3r.as_ref().and_then(|r| r.get("rangeGrid"))).unwrap_or_else(|| grid_lit(&[(2, 0), (1, -1), (1, 0), (1, 1), (0, -2), (0, -1), (0, 0), (0, 1), (0, 2), (-1, -1), (-1, 0), (-1, 1), (-2, 0)]));
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S3) { todo!("irene skill {:?}", sid); }
    let keys_of = |bt: &Battle, unit: UId, g: &Vec<(f64, f64)>| { let x = &bt.units[unit]; absolute_range_keys(g, x.tile_r, x.tile_c, x.dir, 0.0) };
    let st: Rc<Cell<Option<(f64, f64)>>> = Default::default(); // mem.ireneS3 { t, n }
    let (atk_scale, lev) = (num(b3.get("atk_scale"), 1.0), num(b3.get("levitate"), 0.0));
    let (miv, mtimes, matk) = (crate::jsmath::max(0.05, num(b3.get("multi_hit_interval"), 0.3)), crate::jsmath::max(0.0, num(b3.get("multi_times"), 10.0).floor()), num(b3.get("multi_atk_scale"), 1.0));
    let levitate = |bt: &mut Battle, unit: UId, e: UId, s: f64| { if bt.units[e].alive && s > 0.0 { bt.apply_status(e, "levitate", StatusOpts { duration: Some(s), source: Some(unit), ..Default::default() }); } };
    let s3 = SkillSpec { kind: Some("duration".into()), duration: Some(3.5), attack: Some(ProfileOv { no_attack: Some(true), ..Default::default() }), ally_targets: Some(true),
        on_start: Some({ let (st, g) = (st.clone(), grid3.clone()); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            st.set(Some((0.0, 0.0)));
            let keys = keys_of(bt, unit, &g);
            let mut v = bt.enemies_in_keys(&keys, Some(unit), Some(ground()));
            v.extend(bt.ally_targets_in_keys(&keys, unit));
            for e in v {
                let amount = bt.units[unit].s().atk * atk_scale;
                bt.deal_damage(Some(unit), e, DmgOpts { amount, typ: "phys".into(), is_skill: true, tags: vec!["skill".into()], ..Default::default() });
                levitate(bt, unit, e, lev);
            }
        }) }),
        on_tick: Some({ let (st, g) = (st.clone(), grid3.clone()); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let (mut t, mut n) = match st.get() { Some(m) => m, None => return };
            t += c.dt; st.set(Some((t, n)));
            while n < mtimes && t + 1e-9 >= (n + 1.0) * miv {
                n += 1.0; st.set(Some((t, n)));
                let keys = keys_of(bt, unit, &g);
                let foes = bt.enemies_in_keys(&keys, Some(unit), Some(any()));
                let cands = if !foes.is_empty() { foes } else { bt.ally_targets_in_keys(&keys, unit) };   // (the 铁钳号 when no enemy)
                if cands.is_empty() { continue; }
                let ci = bt.rng.pick_idx(cands.len()).unwrap();
                let cu = cands[ci];
                let (cx, cy) = (bt.units[cu].x, bt.units[cu].y);
                let mut list = bt.foes_in_radius(cx, cy, 1.1, true);
                list.extend(bt.ally_targets_in_radius(cx, cy, 1.1, unit));
                for e in list {
                    let amount = bt.units[unit].s().atk * matk;
                    bt.deal_damage(Some(unit), e, DmgOpts { amount, typ: "phys".into(), is_skill: true, is_splash: e != cu, tags: vec!["skill".into()], ..Default::default() });
                }
                if !bt.units[unit].alive || !super::sk_active(bt, unit) { return; }
            }
        }) }),
        on_end: Some({ let st = st.clone(); Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| { st.set(None); }) }),
        ..Default::default() };
    let skill = select_spec(b, u, None, vec![(S3, s3)]);
    let judgment = Rc::new(move |b: &mut Battle, unit: UId| {
        let (prob, pen, sp) = (num(t0.get("prob"), 0.0), num(t0.get("def_penetrate"), 0.0), num(t0.get("sp"), 0.0));
        let charge = Rc::new(Cell::new(false));
        let charge_dmg: Rc<RefCell<Option<Rc<RefCell<DamageInfo>>>>> = Default::default();
        let air_kill = Rc::new(Cell::new(false));
        { let (charge, charge_dmg, air_kill) = (charge.clone(), charge_dmg.clone(), air_kill.clone());
          b.on("deploy", Rc::new(move |_bt: &mut Battle, c: &mut Ctx| {
              if c.unit != Some(unit) { return; }
              charge.set(false); *charge_dmg.borrow_mut() = None; air_kill.set(false);
          }), 0.0, Owner::Unit(unit), false); }
        if pen > 0.0 {
            { let (charge, charge_dmg) = (charge.clone(), charge_dmg.clone());
              on_hit_by(b, unit, Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                  let d = c.info.clone().unwrap();
                  if d.borrow().typ != "phys" { return; }
                  if !charge.get() { let t = c.target.unwrap(); let fly = bt.units[t].is_flying(); charge.set(fly || (prob > 0.0 && bt.rng.next() < prob)); }
                  if !charge.get() { return; }
                  d.borrow_mut().def_ignore_pct += pen;
                  *charge_dmg.borrow_mut() = Some(d);
              }), 0.0); }
            { let (charge, charge_dmg) = (charge.clone(), charge_dmg.clone());
              b.on("damaged", Rc::new(move |_bt: &mut Battle, c: &mut Ctx| {
                  if c.source != Some(unit) { return; }
                  let same = match (&c.info, &*charge_dmg.borrow()) { (Some(a), Some(b)) => Rc::ptr_eq(a, b), _ => false };
                  if !same { return; }
                  charge.set(false); *charge_dmg.borrow_mut() = None;
              }), 0.0, Owner::Unit(unit), false); }
        }
        if sp > 0.0 {
            { let air_kill = air_kill.clone();
              b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                  let v = match c.unit { Some(v) => v, None => return };
                  if c.reason.as_deref() == Some("killed") && c.killer == Some(unit) && bt.units[v].side == Side::Enemy && bt.units[v].is_flying() && super::sk_active(bt, unit) { air_kill.set(true); }
              }), 0.0, Owner::Unit(unit), false); }
            b.on("skillEnd", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(unit) || !air_kill.get() { return; }
                air_kill.set(false);
                if bt.units[unit].alive { give_sp(bt, unit, sp, "talent"); }
            }), 0.0, Owner::Unit(unit), false);
        }
    });
    let sword = Rc::new(move |b: &mut Battle, unit: UId| {
        let mods: Mods = vec![("aspd".into(), num(t1.get("attack_speed"), 0.0)), ("atkPct".into(), num(t1.get("atk"), 0.0))];
        stat_buff(b, unit, "talent:irene:sword", mods.clone());
        if mods.iter().any(|m| m.1 != 0.0) {
            let extra: Mods = mods.into_iter().filter(|m| m.1 != 0.0).collect();
            toggle_buff(b, unit, "talent:irene:seamonster", Rc::new(|bt: &mut Battle, _x: UId| bt.enemies.iter().any(|&e| { let y = &bt.units[e]; y.alive && !y.hidden && matches!(&y.def, Def::Enemy(d) if d.tags.iter().any(|t| t == "seamonster")) })), extra);
        }
    });
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        stat_buff(b, unit, "trait:irene:pierce", vec![("defIgnoreFlat".into(), num(tb.get("def_penetrate_fixed"), 0.0))]);
        let skill_mul = num(tb.get("damage_scale"), 1.0);
        if skill_mul != 1.0 { on_hit_by(b, unit, Rc::new(move |_bt: &mut Battle, c: &mut Ctx| { if let Some(d) = &c.info { let mut d = d.borrow_mut(); if d.is_skill { d.mul *= skill_mul; } } }), 0.0); }
    });
    Kit { skill, talents: vec![judgment, sword], install: Some(install), ..Default::default() }
}
