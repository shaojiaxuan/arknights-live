//! kits/ops/op-veen.js — 维伊 (char_4226_veen): the 秘术师 store with 转置能量, the volley (land), 战争技艺, “在挥刀之前”, MSC-Y
//! and S3 “用赤铁铭记” (ammo, bounces). S1 / S2 are todo.
use super::{module_bb, num, selected_skill_id, skill_rec, rec_bb, talent_bb, toggle_buff, trait_bb, up};
use crate::detmath::hypot;
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::professions::EachHit;
use crate::sim::queries::TargetRule;
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::unit::*;
use crate::sim::Battle;
use std::cell::RefCell;
use std::rc::Rc;

const S3: &str = "skchr_veen_3";
const BOUNCE_IV: f64 = 0.5;
const BOUNCE_R: f64 = 1.7;

#[derive(Clone, Copy)]
struct Shot { atk: f64, scale: f64, stacks: f64 }
#[derive(Clone)]
struct Rec { pre: Vec<Shot>, main: (f64, f64, f64), post: Vec<Shot> } // main: atk, scale, bounces
#[derive(Default)]
struct St { s: f64, t: f64, q: Vec<(u32, Vec<Rec>)>, used: f64 }
type Sr = Rc<RefCell<St>>;

#[derive(Clone, Copy)]
struct War { dur: f64, value: f64, max: f64 }
fn war_key(b: &Battle, u: UId) -> String { format!("veen:war:{}", b.units[u].id) }
fn marked(b: &Battle, u: UId, e: UId) -> bool { let k = war_key(b, u); b.units[e].find_buff(&k).is_some() }
fn any() -> TargetRule { TargetRule { can_hit_fly: true, ..Default::default() } }

fn war_on(b: &mut Battle, unit: UId, e: UId, n: f64, war: War) {
    if !b.units[e].alive || !(war.value > 0.0) || !(war.dur > 0.0) || !(n > 0.0) { return; }
    let mut bs = BuffSpec::new(&war_key(b, unit));
    bs.duration = Some(war.dur); bs.refresh = Some(Refresh::Stack); bs.stacks = Some(crate::jsmath::min(n, war.max)); bs.max_stacks = Some(war.max);
    bs.source = Some(unit); bs.interval = 1.0; bs.data.insert("value".into(), war.value.into());
    bs.on_tick = Some(Rc::new(move |bt: &mut Battle, t: UId, buff: &BuffRef, _dt: f64| {
        let (v, st) = { let x = buff.borrow(); (num(x.data.get("value"), 0.0), x.stacks) };
        bt.deal_damage(Some(unit), t, DmgOpts { amount: v * st, typ: "arts".into(), can_dodge: Some(false), tags: vec!["talent".into(), "dot".into(), "veenWar".into()], ..Default::default() });
    }));
    b.add_buff(e, bs);
}
fn hit_once(b: &mut Battle, unit: UId, t: UId, s: Shot, attack_id: u64, is_skill: bool, war: War) {
    let m = b.units[unit].s().atk_scale_mul;
    b.deal_damage(Some(unit), t, DmgOpts { amount: s.atk * s.scale * m, typ: "arts".into(), is_attack: true, is_skill, attack_id, tags: vec!["veen".into()], ..Default::default() });
    war_on(b, unit, t, s.stacks, war);
}
fn bounce_step(b: &mut Battle, unit: UId, hit: Rc<RefCell<Vec<UId>>>, cur: Rc<RefCell<UId>>, left: f64, atk: f64, attack_id: u64, scale: f64, war: War) {
    if left <= 0.0 { return; }
    b.after(BOUNCE_IV, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
        let c = *cur.borrow();
        let (cx, cy) = (bt.units[c].x, bt.units[c].y);
        let near: Vec<UId> = bt.enemies_in_radius(cx, cy, BOUNCE_R, false).into_iter().filter(|&e| bt.can_target_enemy(Some(unit), e, Some(any()))).collect();
        let mut pool: Vec<UId> = near.iter().copied().filter(|e| !hit.borrow().contains(e)).collect();
        if pool.is_empty() { pool = near.iter().copied().filter(|&e| e != c).collect(); }
        if pool.is_empty() { pool = near.clone(); }
        let (mut next, mut bd): (Option<UId>, f64) = (None, f64::INFINITY);
        for e in pool {
            let d = hypot(bt.units[e].x - cx, bt.units[e].y - cy);
            if d < bd - 1e-9 || ((d - bd).abs() <= 1e-9 && next.map(|n| bt.units[e].spawn_seq < bt.units[n].spawn_seq).unwrap_or(false)) { bd = d; next = Some(e); }
        }
        let n = match next { Some(n) => n, None => return };
        hit.borrow_mut().push(n);
        *cur.borrow_mut() = n;
        let m = bt.units[unit].s().atk_scale_mul;
        bt.deal_damage(Some(unit), n, DmgOpts { amount: atk * scale * m, typ: "arts".into(), is_attack: true, attack_id, tags: vec!["veen".into(), "veenBounce".into()], ..Default::default() });
        war_on(bt, unit, n, 1.0, war);
        bounce_step(bt, unit, hit.clone(), cur.clone(), left - 1.0, atk, attack_id, scale, war);
    }), Owner::None, false);
}
/// validTargets(battle, unit, prof): in range (or blocked by her), none under her 战争技艺
fn valid_targets(b: &mut Battle, unit: UId, rule: TargetRule) -> Vec<UId> {
    let keys = b.units[unit].range_keys.clone();
    let mut c = b.enemies_in_keys(&keys, Some(unit), Some(rule));
    for e in b.blocked_targets(unit, Some(rule)) { if !c.contains(&e) { c.push(e); } }
    c.into_iter().filter(|&e| !marked(b, unit, e)).collect()
}

pub fn veen(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let (t0, t1, tb, hidden) = (talent_bb(&chess, 0), talent_bb(&chess, 1), trait_bb(&chess), module_bb(&chess));
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S3) { todo!("veen skill {:?}", sid); }
    let b3 = rec_bb(skill_rec(&chess, S3).as_ref());
    let merge = crate::jsmath::max(1.0, num(tb.get("merge_cnt"), 3.0).floor());
    let t_max = crate::jsmath::max(1.0, (num(tb.get("times"), 9.0) / merge).floor());
    let war = War { dur: num(t1.get("attack@duration"), 0.0), value: num(t1.get("attack@value"), 0.0), max: crate::jsmath::max(1.0, num(t1.get("attack@max_stack_cnt"), 1.0).floor()) };
    let bounce_scale = num(b3.get("attack@bounce_atk_scale"), 1.0);
    let base_scale = num(b3.get("attack@base_atk_scale"), 1.0);
    let st: Sr = Default::default();

    let s1 = st.clone();
    let land = Rc::new(move |bt: &mut Battle, unit: UId, victim: UId, attack_id: u64, is_skill: bool| {
        let vid = bt.units[victim].id;
        let rec = { let mut s = s1.borrow_mut(); let i = s.q.iter().position(|x| x.0 == vid); match i { Some(i) => { let r = if s.q[i].1.is_empty() { None } else { Some(s.q[i].1.remove(0)) }; if s.q[i].1.is_empty() { s.q.remove(i); } r } None => None } };
        let rec = match rec { Some(r) => r, None => { let a = bt.units[unit].s().atk; hit_once(bt, unit, victim, Shot { atk: a, scale: 1.0, stacks: 1.0 }, attack_id, is_skill, war); return; } };
        for p in &rec.pre { if !bt.units[victim].alive { return; } hit_once(bt, unit, victim, *p, attack_id, is_skill, war); }
        if !bt.units[victim].alive { return; }
        hit_once(bt, unit, victim, Shot { atk: rec.main.0, scale: rec.main.1, stacks: 1.0 }, attack_id, is_skill, war);
        if rec.main.2 > 0.0 { bounce_step(bt, unit, Rc::new(RefCell::new(vec![victim])), Rc::new(RefCell::new(victim)), rec.main.2, rec.main.0, attack_id, bounce_scale, war); }
        for p in &rec.post { if !bt.units[victim].alive { return; } hit_once(bt, unit, victim, *p, attack_id, is_skill, war); }
    });
    let (s2, s3) = (st.clone(), st.clone());
    let s4 = st.clone();
    let trait_ = ProfileOv {
        hits_fn: Some(Rc::new(|_b: &mut Battle, _u: UId, _i: &crate::sim::ai::HitInfo| 0.0)),
        trait_on_each_hit: Some(Rc::new(move |bt: &mut Battle, unit: UId, victim: UId, hc: &EachHit| {
            if hc.kind == "main" && bt.units[victim].side == Side::Enemy { land(bt, unit, victim, hc.attack_id, hc.is_skill); }
        })),
        can_attack: Some(Rc::new(|bt: &mut Battle, x: UId| { let r = bt.units[x].profile.as_ref().map(|p| p.rule()).unwrap_or_default(); !valid_targets(bt, x, r).is_empty() })),
        store_energy: Some(Rc::new(move |_bt: &mut Battle, _x: UId| {
            let mut v = s2.borrow_mut();
            if v.t >= t_max { return false; }
            v.s += 1.0;
            if v.s >= merge { v.s -= merge; v.t += 1.0; }
            true
        })),
        install: Some(Rc::new(move |b: &mut Battle, unit: UId| {
            let s5 = s3.clone();
            b.on("deploy", Rc::new(move |_bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { *s5.borrow_mut() = St::default(); } }), 0.0, Owner::Unit(unit), false);
            let s6 = s3.clone();
            b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if let Some(e) = c.unit { if bt.units[e].side == Side::Enemy { let id = bt.units[e].id; s6.borrow_mut().q.retain(|x| x.0 != id); } }
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    };
    let s7 = st.clone();
    let skill = SkillSpec {
        kind: Some("ammo".into()), ammo: num(b3.get("attack@trigger_time"), 1.0),
        mods: Some(vec![("aspd".into(), num(b3.get("attack_speed"), 0.0))]),
        on_attack: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            c.no_ammo = true;
            let unit = c.unit;
            let n = s7.borrow().used;
            s7.borrow_mut().used = 0.0;
            let mut i = 0.0;
            while i < n && bt.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) {
                bt.units[unit].skill.as_mut().unwrap().ammo_left -= 1.0;
                let left = bt.units[unit].skill.as_ref().unwrap().ammo_left;
                let mut cx = Ctx { unit: Some(unit), ..Default::default() }; cx.extra.insert("left".into(), left.into());
                bt.emit("ammoUsed", &mut cx);
                if left <= 0.0 { bt.skill_end(unit, "ammo"); }
                i += 1.0;
            }
        })),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, Some(skill), vec![]);
    let s8 = st.clone();
    let (atk0, aspd0) = (num(t0.get("atk"), 0.0), num(t0.get("attack_speed"), 0.0));
    let talent0 = Rc::new(move |b: &mut Battle, unit: UId| {
        let (a, c) = (s8.clone(), s8.clone());
        if atk0 != 0.0 && !atk0.is_nan() { toggle_buff(b, unit, "talent:veen:merged", Rc::new(move |_bt: &mut Battle, _u: UId| a.borrow().t > 0.0), vec![("atkPct".into(), atk0)]); }
        if aspd0 != 0.0 && !aspd0.is_nan() { toggle_buff(b, unit, "talent:veen:unmerged", Rc::new(move |_bt: &mut Battle, _u: UId| c.borrow().t == 0.0), vec![("aspd".into(), aspd0)]); }
    });
    let talent1 = Rc::new(move |b: &mut Battle, unit: UId| {
        b.on("beforeAttack", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.attacker != Some(unit) || c.targets.iter().all(|&e| !marked(bt, unit, e)) { return; }
            let prof = crate::sim::ai::effective_profile(bt, unit);
            let mut cands = valid_targets(bt, unit, prof.rule());
            bt.sort_enemy_targets(unit, &mut cands, prof.priority.as_deref());
            let n = std::cmp::max(1, c.targets.len());
            cands.truncate(n);
            c.targets = cands;
        }), 0.0, Owner::Unit(unit), false);
    });
    let msc = num(hidden.get("attack_speed"), 0.0);
    let s9 = st.clone();
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        if msc != 0.0 && !msc.is_nan() { let a = s9.clone(); toggle_buff(b, unit, "trait:veen:stored", Rc::new(move |_bt: &mut Battle, _u: UId| { let v = a.borrow(); v.s + v.t > 0.0 }), vec![("aspd".into(), msc)]); }
        let s10 = s9.clone();
        b.on("attack", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.attacker != Some(unit) || c.targets.is_empty() { return; }
            let (t, s) = { let mut v = s10.borrow_mut(); let r = (v.t, v.s); v.t = 0.0; v.s = 0.0; r };
            let s3on = bt.units[unit].skill.as_ref().map(|k| k.active && k.id == S3).unwrap_or(false);
            let mut pre = vec![]; let mut post = vec![];
            let mut i = 0.0; while i < t { if !s3on { let a = bt.units[unit].s().atk; pre.push(Shot { atk: a, scale: merge, stacks: merge }); } i += 1.0; }
            let a = bt.units[unit].s().atk;
            let main = (a, if s3on { base_scale } else { 1.0 }, if s3on { s + merge * t } else { 0.0 });
            let mut i = 0.0; while i < s { if !s3on { let a = bt.units[unit].s().atk; post.push(Shot { atk: a, scale: 1.0, stacks: 1.0 }); } i += 1.0; }
            s10.borrow_mut().used = if s3on { s + merge * t } else { 0.0 };
            for (i, &tg) in c.targets.iter().enumerate() {
                let id = bt.units[tg].id;
                let r = if i == 0 { Rec { pre: pre.clone(), main, post: post.clone() } } else { Rec { pre: vec![], main: (main.0, main.1, 0.0), post: vec![] } };
                let mut v = s10.borrow_mut();
                match v.q.iter_mut().find(|x| x.0 == id) { Some(x) => x.1.push(r), None => v.q.push((id, vec![r])) }
            }
        }), 0.0, Owner::Unit(unit), false);
        let _ = up;
    });
    Kit { skill, talents: vec![talent0, talent1], install: Some(install), trait_: Some(trait_), ..Default::default() }
}
