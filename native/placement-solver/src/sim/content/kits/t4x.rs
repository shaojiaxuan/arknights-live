//! Chess-id kits: 2_12 gravel (砾, alt S1), 5_17 f12yin (山, S3), 4_19 flamtl (焰尾, S3). Other skills todo.
use super::{install_aura, num, rec_bb, skill_rec, talent_bb};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::displacement::PushOpts;
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn sel_bb(b: &Battle, u: UId) -> Value { Value::Object(b.units[u].def.op().skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default()) }
fn num5(v: Option<&Value>, d: f64) -> f64 { v.and_then(|x| x.as_f64()).filter(|x| x.is_finite()).unwrap_or(d) }
fn mods5(m: &[(&str, f64)]) -> Mods { m.iter().filter(|(_, v)| v.is_finite() && *v != 0.0).map(|(k, v)| (k.to_string(), *v)).collect() }
fn talent5(chess: &Value, i: i64) -> Value { chess.get("talents").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|t| t.get("index").and_then(|x| x.as_i64()) == Some(i)).and_then(|t| t.get("bb").cloned())).unwrap_or(json!({})) }
fn grid_v(v: Option<&Value>) -> Option<crate::sim::defs::Grid> { v.and_then(|g| g.as_array()).filter(|a| !a.is_empty()).map(|a| a.iter().map(|p| (p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0))).collect()) }

/// 2_12 砾: two 50 % hits per attack; alt S1 (passive on deploy: DEF up, fading each second); 1 DP cheaper, low-cost DEF aura
pub fn gravel(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let sid = super::selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_gravel_1") { todo!("gravel skill {:?}", sid); }
    let bb = sel_bb(b, u);
    let t = talent_bb(&chess, 0);
    let (v, dur) = (num(bb.get("def"), 0.0), num(bb.get("duration"), 0.0));
    let s1 = SkillSpec { kind: Some("duration".into()), activate_on_deploy: true, duration: Some(dur), sp_cost: Some(0.0), sp_type: Some("none".into()), trigger_rule: Some("NEVER".into()),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            if !(v > 0.0) || !(dur > 0.0) { return; }
            let k = Rc::new(Cell::new(0.0));
            let mut bs = BuffSpec::new("gravel:shadow"); bs.duration = Some(dur); bs.mods = Some(vec![("defPct".into(), v)]); bs.interval = 1.0; bs.visible = true; bs.tags = vec!["skill".into()];
            bs.on_tick = Some(Rc::new(move |b2: &mut Battle, x: UId, bf: &BuffRef, _dt: f64| {
                k.set(k.get() + 1.0);
                bf.borrow_mut().mods = Some(vec![("defPct".into(), v * crate::jsmath::max(0.0, dur - k.get()) / dur)]);
                b2.units[x].mark_dirty();
            }));
            bt.add_buff(c.unit, bs);
        })),
        on_end: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| { bt.remove_buff_key(c.unit, "gravel:shadow"); })),
        ..Default::default() };
    let skill = super::select_spec(b, u, None, vec![("skchr_gravel_1", s1)]);
    let (cost, d, lim) = (num(t.get("cost"), 0.0), num(t.get("def"), 0.0), t.get("cond.cost").filter(|x| !x.is_null()).map(|x| num(Some(x), 0.0)));
    Kit {
        skill,
        trait_: Some(ProfileOv { hits: Some(2.0), hit_dmg_mul: Some(0.5), ..Default::default() }),
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            if cost != 0.0 { let c0 = bt.units[unit].base.cost; bt.units[unit].base.cost = crate::jsmath::max(0.0, c0 + cost); }
            if let (true, Some(lim)) = (d != 0.0, lim) {
                install_aura(bt, unit, "talent:gravel", d, 0.5, Rc::new(move |b2: &mut Battle, a: UId| {
                    let c = match &b2.units[a].def { Def::Op(od) => od.v.get("stats").and_then(|s| s.get("cost")).and_then(|x| x.as_f64()).filter(|x| x.is_finite()).unwrap_or(f64::INFINITY), _ => f64::INFINITY };
                    c <= lim
                }), vec![("defPct".into(), d)]);
            }
        })],
        ..Default::default()
    }
}

/// 5_17 山: S3 (2 hits, a push on the main target), 巨力重拳 crits (×atk_scale, ATK down on the target), 铁拳 body, modules
pub fn f12yin(b: &mut Battle, u: UId) -> Kit {
    const S3: &str = "skchr_f12yin_3";
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let sid = chess.get("skill").and_then(|s| s.get("skillId")).and_then(|x| x.as_str()).map(|s| s.to_string()).or_else(|| d.skill.as_ref().map(|s| s.id.clone()));
    if sid.as_deref() != Some(S3) { todo!("f12yin skill {:?}", sid); }
    let bb = sel_bb(b, u);
    let (t0, t1, tb) = (talent5(&chess, 0), talent5(&chess, 1), chess.get("trait").and_then(|t| t.get("bb")).cloned().unwrap_or(json!({})));
    let crit_scale = num5(t0.get("atk_scale"), 1.0);
    let (p_on, p_off) = (num5(bb.get("talent@prob"), num5(t0.get("prob"), 0.0)), num5(t0.get("prob"), 0.0));
    let bat = { let x = num5(chess.get("stats").and_then(|s| s.get("bat")), 1.0); if x == 0.0 { 1.0 } else { x } };
    let bat_pct = { let v = num5(bb.get("base_attack_time"), 0.0) / bat; if v != 0.0 && !v.is_nan() { crate::jsmath::max(-0.9, v) } else { 0.0 } };
    let g = grid_v(d.v.get("skill").and_then(|s| s.get("rangeGrid"))).or_else(|| grid_v(chess.get("skill").and_then(|s| s.get("rangeGrid"))));
    let force = num5(bb.get("attack@force"), 1.0);
    let s3 = SkillSpec {
        kind: Some("duration".into()), mods: Some(mods5(&[("atkPct", num5(bb.get("atk"), 0.0)), ("batPct", bat_pct)])),
        targeting: Some(Targeting { range_grid: g, max_targets: Some(crate::jsmath::max(1.0, num5(bb.get("attack@max_target"), 3.0))), ..Default::default() }),
        attack: Some(ProfileOv { hits: Some(2.0), on_each_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            if c.kind != "main" { return; }
            let t = match c.target { Some(t) if bt.units[t].alive && bt.units[t].side == Side::Enemy => t, _ => return };
            bt.push(t, force, PushOpts { from: Some(c.unit), ..Default::default() });
        })), ..Default::default() }),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, None, vec![(S3, s3)]);
    let (p_atk, p_dur) = (num5(t0.get("atk"), 0.0), num5(t0.get("duration"), 3.0));
    let trait_ = ProfileOv {
        dmg_mul_fn: Some(Rc::new(move |b2: &mut Battle, x: UId, _t: UId| if crate::jsv::truthy(b2.units[x].mem.get("crit")) { crit_scale } else { 1.0 })),
        after_hit: Some(Rc::new(move |b2: &mut Battle, x: UId, t: Option<UId>, _d: f64, _px: f64, _py: f64| {
            let t = match t { Some(t) => t, None => return };
            if !crate::jsv::truthy(b2.units[x].mem.get("crit")) || !b2.units[t].alive || p_atk == 0.0 { return; }
            let mut bs = BuffSpec::new("f12yin:punch"); bs.duration = Some(p_dur); bs.mods = Some(vec![("atkPct".into(), p_atk)]); bs.visible = true; bs.status = Some("weaken".into());
            b2.add_buff(t, bs);
        })),
        ..Default::default()
    };
    let (body, mprob, aspd) = (mods5(&[("defPct", num5(t1.get("def"), 0.0)), ("dodgePhys", num5(t1.get("prob"), 0.0))]), num5(tb.get("prob"), 0.0), num5(tb.get("attack_speed"), 0.0));
    let perm = |bt: &mut Battle, unit: UId, key: &str, m: Mods| { if m.is_empty() { return; } let mut bs = BuffSpec::new(key); bs.mods = Some(m); bs.persist = true; bs.allow_dead = true; bt.add_buff(unit, bs); };
    Kit {
        skill,
        trait_: Some(trait_),
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 巨力重拳: one roll per attack
                bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.attacker != Some(unit) { return; }
                    let p = if b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) { p_on } else { p_off };
                    let crit = p > 0.0 && b2.rng.chance(p);
                    b2.units[unit].mem.insert("crit".into(), json!(crit));
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { perm(bt, unit, "f12yin:body", body.clone()); }),
        ],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if mprob > 0.0 { perm(bt, unit, "f12yin:moduleX", mods5(&[("dodgePhys", mprob)])); }
            if aspd == 0.0 { return; }
            bt.every(0.2, Rc::new(move |b2: &mut Battle, _h: &SchedRef| {
                let x = &b2.units[unit]; if !(x.alive && x.deployed && !x.removed) { return; }
                if b2.units[unit].hp_ratio() > 0.5 { let mut bs = BuffSpec::new("f12yin:module"); bs.duration = Some(0.3); bs.mods = Some(vec![("aspd".into(), aspd)]); b2.add_buff(unit, bs); }
            }), Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}

/// tier4 toggleBuff(battle, unit, key, on, mods): add (or replace when the mods differ) while on, remove when off
fn toggle4(b: &mut Battle, unit: UId, key: &str, on: bool, mods: Mods) {
    let cur = b.units[unit].find_buff(key);
    if on {
        if cur.map(|c| c.borrow().mods.as_ref() != Some(&mods)).unwrap_or(true) { let mut bs = BuffSpec::new(key); bs.mods = Some(mods); b.add_buff(unit, bs); }
    } else if cur.is_some() { b.remove_buff_key(unit, key); }
}

/// 4_19 焰尾: S3 (dodge + DP over its duration, the rest at its natural end), 前锋剑术 riposte, 红松骑士团团长, module SOL-X
pub fn flamtl(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let sid = super::selected_skill_id(b, u);
    if sid.as_deref() == Some("skchr_flamtl_1") || sid.as_deref() == Some("skchr_flamtl_2") { todo!("flamtl skill {:?}", sid); }
    let bb = sel_bb(b, u);
    let t1 = Value::Object(d.talents.get(1).map(|t| t.bb.clone()).unwrap_or_default());
    let tb = Value::Object(d.trait_bb.clone());
    let total = crate::jsmath::max(0.0, num5(bb.get("value"), 8.0).floor());
    let per = num5(bb.get("cost"), 1.0);
    let p = num5(bb.get("prob"), 0.6);
    let flame: Rc<RefCell<Option<(f64, f64, f64)>>> = Default::default(); // (acc, given, step)
    let (f1, f2, f3) = (flame.clone(), flame.clone(), flame.clone());
    let sk = SkillSpec {
        kind: Some("duration".into()),
        mods: Some(vec![("atkPct".into(), num5(bb.get("atk"), 0.0)), ("batPct".into(), crate::jsmath::max(-0.9, num5(bb.get("base_attack_time"), 1.0) - 1.0)),
            ("blockCnt".into(), num5(bb.get("block_cnt"), 1.0)), ("dodgePhys".into(), p), ("dodgeArts".into(), p)]),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let dur = bt.units[c.unit].skill.as_ref().map(|s| s.duration).unwrap_or(0.0);
            let raw = dur / crate::jsmath::max(1.0, total);
            let step = if !(raw > 0.0) { raw } else { if raw < (1.0 / 30.0) / 10.0 { todo!("stepOf below a tenth of a tick"); } raw };
            *f1.borrow_mut() = Some((0.0, 0.0, step));
        })),
        on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let mut g = f2.borrow_mut();
            let f = match g.as_mut() { Some(f) => f, None => return };
            f.0 += c.dt;
            let mut guard = 0;
            let mut n = 0.0;
            while f.0 + 1e-9 >= f.2 && f.1 < total && guard < 8 { guard += 1; f.0 -= f.2; f.1 += 1.0; n += 1.0; }
            drop(g);
            let o = bt.units[c.unit].owner_id.clone();
            let mut i = 0.0; while i < n { bt.add_dp(o.as_deref(), per); i += 1.0; }
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let f = f3.borrow_mut().take();
            if let Some(f) = f { if c.reason == "duration" && f.1 < total { let o = bt.units[c.unit].owner_id.clone(); bt.add_dp(o.as_deref(), per * (total - f.1)); } }
        })),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, Some(sk), vec![]);
    let (ma, md) = (num5(tb.get("atk"), 0.0), num5(tb.get("def"), 0.0));
    let kaz = num5(t1.get("prob"), 0.22);
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if ma == 0.0 && md == 0.0 { return; }
            bt.every(0.1, Rc::new(move |b2: &mut Battle, _h: &SchedRef| {
                if !(b2.units[unit].alive && b2.units[unit].deployed) { return; }
                let on = !b2.units[unit].blocking.is_empty();
                toggle4(b2, unit, "flamtl:module", on, vec![("atkPct".into(), ma), ("defPct".into(), md)]);
            }), Owner::Unit(unit), false);
        })),
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 前锋剑术
                bt.on("dodge", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.target == Some(unit) { b2.units[unit].mem.insert("riposte".into(), json!(true)); } }), 0.0, Owner::Unit(unit), false);
                bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { b2.units[unit].mem.insert("riposte".into(), json!(false)); b2.units[unit].mem.insert("riposteNow".into(), json!(false)); } }), 0.0, Owner::Unit(unit), false);
                bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.attacker != Some(unit) || !crate::jsv::truthy(b2.units[unit].mem.get("riposte")) { return; }
                    b2.units[unit].mem.insert("riposte".into(), json!(false));
                    b2.units[unit].mem.insert("riposteNow".into(), json!(true));
                    let rule = crate::sim::ai::effective_profile(b2, unit).rule();
                    let extra: Vec<UId> = b2.units[unit].blocking.clone().into_iter().filter(|&e| b2.units[e].alive && b2.can_target_enemy(Some(unit), e, Some(rule)) && !c.targets.contains(&e)).collect();
                    c.targets.extend(extra);
                }), 0.0, Owner::Unit(unit), false);
                bt.on("attack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.attacker != Some(unit) || !crate::jsv::truthy(b2.units[unit].mem.get("riposteNow")) { return; }
                    b2.units[unit].mem.insert("riposteNow".into(), json!(false));
                    for e in c.targets.clone() { if b2.units[e].alive { let a = b2.units[unit].s().atk * b2.units[unit].s().atk_scale_mul; b2.deal_damage(Some(unit), e, crate::sim::attack::DmgOpts { amount: a, typ: "phys".into(), is_attack: true, tags: vec!["riposte".into()], ..Default::default() }); } }
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 红松骑士团团长
                bt.every(0.2, Rc::new(move |b2: &mut Battle, _h: &SchedRef| {
                    if !(b2.units[unit].alive && b2.units[unit].deployed) { return; }
                    let o = b2.units[unit].owner_id.clone();
                    let list: Vec<UId> = b2.ally_units.iter().copied().filter(|&a| { let x = &b2.units[a]; x.alive && x.deployed && x.kind != Kind::Device && (o.is_none() || x.owner_id == o) }).collect();
                    for a in list {
                        let nat = match &b2.units[a].def { Def::Op(od) => od.raw.get("nationId").and_then(|x| x.as_str()) == Some("kazimierz"), _ => false };
                        if nat { let mut bs = BuffSpec::new("flamtl:dodge"); bs.mods = Some(vec![("dodgePhys".into(), kaz)]); bs.duration = Some(0.25); b2.add_buff(a, bs); }
                    }
                }), Owner::Unit(unit), false);
            }),
        ],
        ..Default::default()
    }
}

/// tier4 moduleBb(def): the merged blackboards of the nameless (module) talents
fn module_bb4(d: &crate::sim::defs::OpDef) -> Value {
    let mut m = serde_json::Map::new();
    for t in &d.talents { if t.name.is_empty() && !t.bb.is_empty() { for (k, v) in &t.bb { m.insert(k.clone(), v.clone()); } } }
    Value::Object(m)
}
fn is_abyssal4(b: &Battle, a: UId) -> bool {
    // abyssalOf(): on version data (this build) ABYSSAL_VERSION, which adds 安哲拉
    const ABYSSAL: [&str; 6] = ["char_143_ghost", "char_263_skadi", "char_474_glady", "char_4145_ulpia", "char_1023_ghost2", "char_218_cuttle"];
    match &b.units[a].def { Def::Op(od) => od.raw.get("groupId").and_then(|g| g.as_str()) == Some("abyssal")
        || od.v.get("charId").or(od.raw.get("charId")).and_then(|c| c.as_str()).map(|c| ABYSSAL.contains(&c)).unwrap_or(false), _ => false }
}

/// 4_12 歌蕾蒂娅: S3 怒潮凛冬 (a tornado on the farthest enemy: bind, slow, arts pulses that pull in; the 捕网 at its end),
/// 阿戈尔的波涛, 弱肉强食, module drag damage / far pull. S1 / S2 are todo.
pub fn glady(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let sid = super::selected_skill_id(b, u);
    if sid.as_deref() == Some("skchr_glady_1") || sid.as_deref() == Some("skchr_glady_2") { todo!("glady skill {:?}", sid); }
    let bb = sel_bb(b, u);
    let t0 = Value::Object(d.talents.get(0).map(|t| t.bb.clone()).unwrap_or_default());
    let t1 = Value::Object(d.talents.get(1).map(|t| t.bb.clone()).unwrap_or_default());
    let mb = module_bb4(&d);
    let tb = Value::Object(d.trait_bb.clone());
    const R: f64 = 1.5; const NET_R: f64 = 1.0;
    let force = num(bb.get("force"), num(bb.get("attack@force"), 0.0));
    let iv = crate::jsmath::max(0.1, num(bb.get("interval"), 1.5));
    let (tv, td) = (num(tb.get("value"), 0.0), num(tb.get("dist"), 1.0));
    let drag = move |bt: &mut Battle, unit: UId, e: UId, moved: f64| {
        if !(moved > 0.0) || !(tv > 0.0) || !bt.units[e].alive { return; }
        bt.deal_damage(Some(unit), e, crate::sim::attack::DmgOpts { amount: tv * moved / crate::jsmath::max(1e-6, td), typ: "arts".into(), is_skill: true, tags: vec!["drag".into()], ..Default::default() });
    };
    let far_r = num(mb.get("skill@range_radius"), num(mb.get("attack@range_radius"), 0.0));
    let far_f = num(mb.get("skill@delta_force"), num(mb.get("attack@delta_force"), 0.0));
    let pull_self = move |bt: &mut Battle, unit: UId, e: UId, f: f64| {
        if !bt.units[e].alive { return; }
        let f2 = if far_r > 0.0 && far_f > 0.0 && crate::detmath::hypot(bt.units[e].x - bt.units[unit].x, bt.units[e].y - bt.units[unit].y) > far_r + 1e-9 { f + far_f } else { f };
        let moved = if bt.units[e].alive { bt.pull_to_front(e, unit, f2) } else { 0.0 };
        drag(bt, unit, e, moved);
    };
    let (slow, scale) = (crate::jsmath::max(0.0, 1.0 + num(bb.get("move_speed"), -0.5)), num(bb.get("atk_scale"), 0.85));
    let tornado: Rc<RefCell<Option<(f64, f64, f64)>>> = Default::default();
    let (to1, to2, to3) = (tornado.clone(), tornado.clone(), tornado.clone());
    let sk = SkillSpec {
        kind: Some("duration".into()),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let keys = bt.units[unit].range_keys.clone();
            let mut foes = bt.enemies_in_keys(&keys, Some(unit), Some(crate::sim::queries::TargetRule { can_hit_fly: true, ..Default::default() }));
            let pr = bt.units[unit].profile.as_ref().and_then(|p| p.priority.clone());
            bt.sort_enemy_targets(unit, &mut foes, pr.as_deref());
            let (ux, uy) = (bt.units[unit].x, bt.units[unit].y);
            foes.sort_by(|&a, &b2| { let (da, db) = (crate::sim::body::body_dist(&bt.units[a], ux, uy), crate::sim::body::body_dist(&bt.units[b2], ux, uy)); crate::sim::queries::js_chain(&[db - da, bt.units[a].id as f64 - bt.units[b2].id as f64]) });
            let t = foes.first().copied();
            *to1.borrow_mut() = t.map(|t| (bt.units[t].x, bt.units[t].y, 0.0));
            if let Some(t) = t { let dur = bt.units[unit].skill.as_ref().map(|s| s.duration).unwrap_or(0.0); bt.apply_status(t, "bind", crate::sim::status::StatusOpts { duration: Some(dur), source: Some(unit), ..Default::default() }); }
        })),
        on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let (tx, ty, acc) = match *to2.borrow() { Some(t) => t, None => return };
            let inside = bt.foes_in_radius(tx, ty, R, false);
            let key = format!("glady:slow:{}", bt.units[unit].id);
            for &e in &inside { let mut bs = BuffSpec::new(&key); bs.mods = Some(vec![("moveMul".into(), slow)]); bs.duration = Some(0.25); bt.add_buff(e, bs); }
            let acc = acc + c.dt;
            if acc + 1e-9 < iv { *to2.borrow_mut() = Some((tx, ty, acc)); return; }
            *to2.borrow_mut() = Some((tx, ty, acc - iv));
            for e in inside {
                if !bt.units[e].alive || bt.units[e].s().flags.has("untargetable") { continue; }
                let atk = bt.units[unit].s().atk;
                bt.deal_damage(Some(unit), e, crate::sim::attack::DmgOpts { amount: atk * scale, typ: "arts".into(), is_skill: true, tags: vec!["skill".into(), "tornado".into()], ..Default::default() });
                if bt.units[e].alive { let moved = bt.pull(e, force, (tx, ty), None, 0.05); drag(bt, unit, e, moved); }
            }
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let t = to3.borrow_mut().take();
            let unit = c.unit;
            let (tx, ty, _) = match t { Some(t) => t, None => return };
            if c.reason == "death" || !bt.units[unit].alive { return; }
            for e in bt.foes_in_radius(tx, ty, NET_R, false) { pull_self(bt, unit, e, force); }
        })),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, Some(sk), vec![]);
    let (regen, cut) = (num(t0.get("hp_recovery_per_sec_by_max_hp_ratio"), 0.025), num(t0.get("damage_resistance"), 0.25));
    let (wv, ws) = (num(t1.get("value"), 3.0), num(t1.get("atk_scale"), 1.3));
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 阿戈尔的波涛
                bt.every(0.2, Rc::new(move |b2: &mut Battle, _h: &SchedRef| {
                    if !(b2.units[unit].alive && b2.units[unit].deployed) { return; }
                    let o = b2.units[unit].owner_id.clone();
                    let list: Vec<UId> = b2.ally_units.iter().copied().filter(|&a| { let x = &b2.units[a]; x.alive && x.deployed && x.kind != Kind::Device && (o.is_none() || x.owner_id == o) }).collect();
                    for a in list { if is_abyssal4(b2, a) { let mut bs = BuffSpec::new("glady:tide"); bs.mods = Some(vec![("hpRegenRatio".into(), regen)]); bs.duration = Some(0.25); b2.add_buff(a, bs); } }
                }), Owner::Unit(unit), false);
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let t = match c.target { Some(t) => t, None => return };
                    if b2.units[t].find_buff("glady:tide").is_none() { return; }
                    let sea = c.source.map(|s| b2.units[s].side == Side::Enemy && matches!(&b2.units[s].def, Def::Enemy(ed) if ed.tags.iter().any(|x| x == "seamonster"))).unwrap_or(false);
                    let d = match &c.info { Some(d) => d.clone(), None => return };
                    if !sea || (d.borrow().typ != "phys" && d.borrow().typ != "arts") { return; }
                    d.borrow_mut().mul *= 1.0 - cut;
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 弱肉强食: ATK raised to atk_scale against enemies of weight ≤ 3, before DEF
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) { return; }
                    let t = match c.target { Some(t) if b2.units[t].side == Side::Enemy => t, _ => return };
                    let d = match &c.info { Some(d) => d.clone(), None => return };
                    if d.borrow().is_attack && b2.units[t].s().mass_level <= wv { d.borrow_mut().amount *= ws; }
                }), 0.0, Owner::Unit(unit), false);
            }),
        ],
        ..Default::default()
    }
}
