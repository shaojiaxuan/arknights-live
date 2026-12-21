//! kits/ops chess_char_4_08 rosesa (瑰盐), 4_09 mizuki (水月), 4_13 gnosis (灵知), 4_25 cetsyr (魔王) — tier4 helpers.
use super::super::{body_in_range, select_spec};
use super::{n4, need_skill, sel_bb, tbb};
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use serde_json::Value;
use std::cell::RefCell;
use std::rc::Rc;

/// tier4 AURA / AURA_DUR
const AURA: f64 = 0.2;
const AURA_DUR: f64 = 0.25;

/// tier4 moduleBb(def): the unnamed talents' blackboards, merged
fn module_bb4(b: &Battle, u: UId) -> Value {
    let mut o = serde_json::Map::new();
    for t in &b.units[u].def.op().talents { if t.name.is_empty() && !t.bb.is_empty() { for (k, v) in &t.bb { o.insert(k.clone(), v.clone()); } } }
    Value::Object(o)
}
/// tier4 instantKind(def)
fn instant_kind(b: &Battle, u: UId) -> String { if b.units[u].def.op().skill.as_ref().map(|s| s.max_charges).unwrap_or(1.0) > 1.0 { "charges".into() } else { "instant".into() } }
/// tier4 skillActive(u)
fn skill_active(b: &Battle, u: UId) -> bool { b.units[u].skill.as_ref().map(|s| s.active && s.kind != "passive").unwrap_or(false) }
/// tier4 whileDeployed(battle, unit, iv, fn)
fn while_deployed(b: &mut Battle, unit: UId, iv: f64, f: Rc<dyn Fn(&mut Battle)>) -> SchedRef {
    b.every(iv, Rc::new(move |bt: &mut Battle, _s: &SchedRef| { if bt.units[unit].alive && bt.units[unit].deployed { f(bt); } }), Owner::Unit(unit), false)
}
/// tier4 enemiesOnRange(battle, unit): living, visible enemies on the unit's range (by body)
fn enemies_on_range(b: &Battle, unit: UId) -> Vec<UId> {
    let keys = &b.units[unit].range_keys;
    b.enemies.iter().copied().filter(|&e| b.units[e].alive && !b.units[e].hidden && body_in_range(b, e, keys)).collect()
}
/// tier4 targetsInRange(battle, unit): targetable enemies in range (flyers too), best first
fn targets_in_range(b: &mut Battle, unit: UId) -> Vec<UId> {
    let keys = b.units[unit].range_keys.clone();
    let mut list = b.enemies_in_keys(&keys, Some(unit), Some(crate::sim::queries::TargetRule { can_hit_fly: true, ..Default::default() }));
    let pr = b.units[unit].profile.as_ref().and_then(|p| p.priority.clone());
    b.sort_enemy_targets(unit, &mut list, pr.as_deref());
    list
}
/// tier4 pulse(battle, target, key, mods)
fn pulse(b: &mut Battle, target: UId, key: &str, mods: Mods) { let mut bs = BuffSpec::new(key); bs.mods = Some(mods); bs.duration = Some(AURA_DUR); b.add_buff(target, bs); }
/// tier4 toggleBuff(battle, unit, key, on, mods): a permanent self buff, re-added when its mods changed
fn toggle4(b: &mut Battle, unit: UId, key: &str, on: bool, mods: Mods) {
    let cur = b.units[unit].find_buff(key);
    if on { if cur.map(|c| c.borrow().mods.as_ref() != Some(&mods)).unwrap_or(true) { let mut bs = BuffSpec::new(key); bs.mods = Some(mods); b.add_buff(unit, bs); } }
    else if cur.is_some() { b.remove_buff_key(unit, key); }
}

/// tier4 moduleRangeGrid(def): the selected active module's talent range grid
fn module_range_grid(b: &Battle, u: UId) -> Option<Vec<(f64, f64)>> {
    let raw = &b.units[u].def.op().raw;
    let m = raw.get("module")?;
    if !crate::jsv::truthy(m.get("active")) || !crate::jsv::truthy(m.get("id")) { return None; }
    let rec = raw.get("modules").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|x| x.get("uniEquipId") == m.get("id")).cloned())?;
    for t in rec.get("talentChanges").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
        if let Some(g) = t.get("rangeGrid").and_then(|x| x.as_array()).filter(|a| !a.is_empty()) {
            return Some(g.iter().map(|p| (p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0))).collect());
        }
    }
    None
}
/// tier4 applyModuleRange(battle, unit, def)
fn apply_module_range(b: &mut Battle, u: UId) { if let Some(g) = module_range_grid(b, u) { b.units[u].range_grid = g; b.refresh_range(u); } }

/// 4_08 瑰盐: S2 绝妙的长效药呀 (BAT −, operators in range take part of phys / arts damage as a 5 s HP loss), 最好的草药医生
/// (own ATK −, operators in range +healing taken), RIN-X range
pub fn rosesa(b: &mut Battle, u: UId) -> Kit {
    need_skill(b, u, "rosesa", &["skchr_rosesa_2"]);
    let bb = sel_bb(b, u);
    let t0 = tbb(b, u, 0);
    let scale = n4(bb.get("attack@damage_scale"), 0.8);
    let fin = n4(bb.get("attack@final_duration"), 5.0);
    let iv = crate::jsmath::max(0.1, n4(bb.get("attack@interval"), 1.0));
    let bat = { let x = b.units[u].def.op().stats.bat; if x == 0.0 || !x.is_finite() { 1.0 } else { x } };
    let bat_pct = crate::jsmath::max(-0.9, n4(bb.get("base_attack_time"), 0.0) / bat);
    let sk = SkillSpec { kind: Some("duration".into()), heal: Some(true), mods: Some(vec![("batPct".into(), bat_pct)]), ..Default::default() };
    let skill = select_spec(b, u, Some(sk), vec![]);
    let (a0, hs) = (n4(t0.get("atk"), -0.05), n4(t0.get("heal_scale"), 1.15));
    Kit {
        skill,
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            let mut bs = BuffSpec::new("rosesa:t1"); bs.mods = Some(vec![("atkPct".into(), a0)]); bs.persist = true; bs.allow_dead = true;
            bt.add_buff(unit, bs);
            let key = format!("rosesa:heal:{}", bt.units[unit].id);
            while_deployed(bt, unit, AURA, Rc::new(move |b2: &mut Battle| {
                for a in super::super::chess3::allies_in_grid(b2, unit) { if b2.units[a].kind == Kind::Op { pulse(b2, a, &key, vec![("healingTakenMul".into(), hs)]); } }
            }));
        })],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            let deferred: Rc<RefCell<Vec<std::rc::Weak<RefCell<crate::sim::attack::DamageInfo>>>>> = Rc::new(RefCell::new(vec![]));
            let d1 = deferred.clone();
            bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let t = match c.target { Some(t) => t, None => return };
                let d = match &c.info { Some(d) => d.clone(), None => return };
                if !skill_active(b2, unit) || !b2.units[unit].alive || b2.units[t].side != Side::Ally || b2.units[t].kind != Kind::Op { return; }
                { let ty = &d.borrow().typ; if ty != "phys" && ty != "arts" { return; } }
                let k = b2.units[t].tile_r * COLS + b2.units[t].tile_c;
                if !b2.units[unit].range_keys.contains(&k) { return; }
                d.borrow_mut().mul *= scale;
                let mut l = d1.borrow_mut();
                l.retain(|w| w.strong_count() > 0);
                if !l.iter().any(|w| w.upgrade().map(|p| Rc::ptr_eq(&p, &d)).unwrap_or(false)) { l.push(Rc::downgrade(&d)); }
            }), -5.0, Owner::Unit(unit), false);
            let d2 = deferred;
            bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let d = match &c.info { Some(d) => d.clone(), None => return };
                let pos = d2.borrow().iter().position(|w| w.upgrade().map(|p| Rc::ptr_eq(&p, &d)).unwrap_or(false));
                let t = match c.target { Some(t) => t, None => return };
                let i = match pos { Some(i) => i, None => return };
                if !(c.amount > 0.0) || !b2.units[t].alive { return; }
                d2.borrow_mut().remove(i);
                let total = (c.amount * (1.0 - scale)) / crate::jsmath::max(1e-6, scale);
                let per = total / crate::jsmath::max(1.0, crate::jsmath::round(fin / iv));
                let src = c.source.filter(|&s| b2.units[s].side == Side::Enemy);
                let mut bs = BuffSpec::new("rosesa:dot"); bs.refresh = Some(Refresh::Independent); bs.max_stacks = Some(1000.0); bs.duration = Some(fin + 1e-6); bs.interval = iv;
                bs.on_tick = Some(Rc::new(move |b3: &mut Battle, tgt: UId, _bf: &BuffRef, _dt: f64| { b3.deal_hp_lose(tgt, per, src, vec![], false); }));
                b2.add_buff(t, bs);
            }), 0.0, Owner::Unit(unit), false);
            apply_module_range(bt, unit);
        })),
        ..Default::default()
    }
}

/// 4_09 水月: S1 唤醒 (charges: next attack ×atk_scale, talent 1 ×talent_scale), S2 囚徒困境 (default spec), 创伤性癔症 (arts on the lowest-HP enemies hit),
/// 反移情 (ATK while an enemy in range is low), module slow aura
pub fn mizuki(b: &mut Battle, u: UId) -> Kit {
    need_skill(b, u, "mizuki", &["skchr_mizuki_1", "skchr_mizuki_2"]);
    let bb = sel_bb(b, u);
    let (t0, t1, mb) = (tbb(b, u, 0), tbb(b, u, 1), module_bb4(b, u));
    let sid = super::super::selected_skill_id(b, u);
    let (s1, s2, s3) = (sid.as_deref() == Some("skchr_mizuki_1"), sid.as_deref() == Some("skchr_mizuki_2"), sid.as_deref() == Some("skchr_mizuki_3"));
    let s1spec = SkillSpec { kind: Some(instant_kind(b, u)), attack: Some(ProfileOv { atk_scale: Some(n4(bb.get("atk_scale"), 2.0)), ..Default::default() }), ..Default::default() };
    // S2 囚徒困境 (the default spec): BAT −, ATK + (talent 1 +1 target & bind below)
    let bat_pct = { let x = n4(Some(&serde_json::json!(b.units[u].def.op().stats.bat)), 1.0); let x = if x == 0.0 || x.is_nan() { 1.0 } else { x }; crate::jsmath::max(-0.9, n4(bb.get("base_attack_time"), 0.0) / x) };
    let s2spec = SkillSpec { kind: Some("duration".into()), mods: Some(vec![("batPct".into(), bat_pct), ("atkPct".into(), n4(bb.get("atk"), 0.0))]), ..Default::default() };
    let skill = select_spec(b, u, Some(s2spec), vec![("skchr_mizuki_1", s1spec)]);
    let n0 = crate::jsmath::max(1.0, n4(t0.get("attack@max_target"), 1.0).floor());
    let n_act = n4(bb.get("attack@max_target"), 1.0).floor();
    let tscale = n4(bb.get("talent_scale"), 2.0);
    let tatk = n4(t0.get("attack@mizuki_t_1.atk_scale"), 0.5);
    let (unmov, stun) = (n4(bb.get("attack@unmovable"), 0.8), n4(bb.get("attack@stun"), 0.7));
    let (hr, a1) = (n4(t1.get("hp_ratio"), 0.5), n4(t1.get("atk"), 0.1));
    let ms = n4(mb.get("move_speed"), 0.0);
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| {
                bt.on("attack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.attacker != Some(unit) || !b2.units[unit].alive { return; }
                    let act = skill_active(b2, unit) && (s2 || s3);
                    let n = (n0 + if act { n_act } else { 0.0 }) as usize;
                    let mul = if s1 && c.is_skill { tscale } else { 1.0 };
                    let mut list: Vec<UId> = c.targets.iter().copied().filter(|&e| b2.units[e].alive && b2.units[e].side == Side::Enemy).collect();
                    list.sort_by(|&a, &bb| crate::sim::queries::js_chain(&[b2.units[a].hp - b2.units[bb].hp, b2.units[a].id as f64 - b2.units[bb].id as f64]));
                    list.truncate(n);
                    for e in list {
                        let atk = b2.units[unit].s().atk;
                        b2.deal_damage(Some(unit), e, DmgOpts { amount: atk * tatk * mul, typ: "arts".into(), tags: vec!["talent".into()], ..Default::default() });
                        if !act || !b2.units[e].alive { continue; }
                        if s2 { b2.apply_status(e, "bind", StatusOpts { duration: Some(unmov), source: Some(unit), ..Default::default() }); }
                        else { b2.apply_status(e, "stun", StatusOpts { duration: Some(stun), source: Some(unit), ..Default::default() }); }
                    }
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| {
                while_deployed(bt, unit, 0.1, Rc::new(move |b2: &mut Battle| {
                    let es = enemies_on_range(b2, unit);
                    let on = es.into_iter().any(|e| b2.units[e].hp_ratio() < hr);
                    toggle4(b2, unit, "mizuki:t2", on, vec![("atkPct".into(), a1)]);
                }));
            }),
        ],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if ms != 0.0 && !ms.is_nan() {
                let key = format!("mizuki:slow:{}", bt.units[unit].id);
                while_deployed(bt, unit, AURA, Rc::new(move |b2: &mut Battle| { for e in enemies_on_range(b2, unit) { pulse(b2, e, &key, vec![("moveMul".into(), crate::jsmath::max(0.0, 1.0 + ms))]); } }));
            }
        })),
        ..Default::default()
    }
}

fn is_elite_enemy(b: &Battle, e: UId) -> bool { let x = &b.units[e]; x.is_boss || matches!(&x.def, Def::Enemy(d) if d.rank == "ELITE" || d.rank == "BOSS") }

/// 4_13 灵知: S2 零度爆发 (charges: arts + 寒冷 to all in range, a second 寒冷 when cast with every charge), 坚冰 (attacks chill,
/// cold / frozen enemies in range fragile), 殊途同归 (谢拉格 operators 抵抗 after `interval` s), module UMD-Y SP aura
pub fn gnosis(b: &mut Battle, u: UId) -> Kit {
    need_skill(b, u, "gnosis", &["skchr_gnosis_2"]);
    let bb = sel_bb(b, u);
    let (t0, t1) = (tbb(b, u, 0), tbb(b, u, 1));
    let tb = super::trait_bb_def(b, u);
    let (scale, cold) = (n4(bb.get("atk_scale"), 1.3), n4(bb.get("cold"), 2.5));
    let sk = SkillSpec {
        kind: Some(instant_kind(b, u)),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let charged = { let s = bt.units[unit].skill.as_ref().unwrap(); s.max_charges > 1.0 && s.charges + 1.0 >= s.max_charges };
            for e in targets_in_range(bt, unit) {
                let atk = bt.units[unit].s().atk;
                bt.deal_damage(Some(unit), e, DmgOpts { amount: atk * scale, typ: "arts".into(), is_skill: true, tags: vec!["skill".into(), "burst".into()], ..Default::default() });
                if !bt.units[e].alive { continue; }
                bt.apply_status(e, "cold", StatusOpts { duration: Some(cold), source: Some(unit), ..Default::default() });
                if charged && bt.units[e].alive { bt.apply_status(e, "cold", StatusOpts { duration: Some(cold), source: Some(unit), ..Default::default() }); }
            }
        })),
        ..Default::default()
    };
    let skill = select_spec(b, u, Some(sk), vec![]);
    let sp = n4(tb.get("sp_recovery_per_sec"), 0.0);
    let (c0, fz, fc) = (n4(t0.get("cold"), 1.0), n4(t0.get("damage_scale_freeze"), 1.5), n4(t0.get("damage_scale_cold"), 1.25));
    let value = crate::jsmath::min(1.0, crate::jsmath::max(0.0, -n4(t1.get("one_minus_status_resistance"), -0.5)));
    let iv1 = n4(t1.get("interval"), 10.0);
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if sp > 0.0 {
                while_deployed(bt, unit, 0.1, Rc::new(move |b2: &mut Battle| {
                    let on = enemies_on_range(b2, unit).into_iter().any(|e| is_elite_enemy(b2, e));
                    toggle4(b2, unit, "gnosis:module", on, vec![("spRecoveryFlat".into(), sp)]);
                }));
            }
        })),
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 坚冰
                bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) { return; }
                    let t = match c.target { Some(t) => t, None => return };
                    let ok = c.info.as_ref().map(|d| { let d = d.borrow(); d.is_attack && !d.is_splash }).unwrap_or(false);
                    if ok && b2.units[t].side == Side::Enemy && b2.units[t].alive { b2.apply_status(t, "cold", StatusOpts { duration: Some(c0), source: Some(unit), ..Default::default() }); }
                }), 0.0, Owner::Unit(unit), false);
                while_deployed(bt, unit, 0.1, Rc::new(move |b2: &mut Battle| {
                    for e in enemies_on_range(b2, unit) {
                        let f = b2.units[e].s().flags;
                        let m = if f.has("freeze") { fz } else if f.has("cold") { fc } else { 0.0 };
                        if m != 0.0 && !m.is_nan() { b2.apply_strongest(e, "gnosis:fragile", 0.15, m, Rc::new(|v: Option<f64>| Some(vec![("dmgTakenMul".into(), v.unwrap_or(f64::NAN))])), Some(unit)); }
                    }
                }));
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 殊途同归
                while_deployed(bt, unit, AURA, Rc::new(move |b2: &mut Battle| {
                    if b2.time - b2.units[unit].deployed_at < iv1 - 1e-9 || !(value > 0.0) { return; }
                    let o = b2.units[unit].owner_id.clone();
                    let list: Vec<UId> = b2.ally_units.iter().copied().filter(|&a| { let x = &b2.units[a]; x.alive && x.deployed && x.kind != Kind::Device && x.owner_id == o }).collect();
                    for a in list {
                        if b2.units[a].kind != Kind::Op || b2.units[a].def.op().raw.get("nationId").and_then(|x| x.as_str()) != Some("kjerag") { continue; }
                        b2.apply_status(a, "resist", StatusOpts { duration: Some(AURA_DUR), value: Some(value), source: Some(unit), ..Default::default() });
                    }
                }));
            }),
        ],
        ..Default::default()
    }
}
/// 魔王's inspire(battle, target, val, src, stat = 'atk'): 鼓舞 +val ATK (or max HP: `hp`) after the target's own
/// multipliers, strongest source wins
fn inspire(b: &mut Battle, target: UId, val: f64, src: UId) { inspire_stat(b, target, val, src, false) }
fn inspire_stat(b: &mut Battle, target: UId, val: f64, src: UId, hp: bool) {
    if !(val > 0.0) || !b.units[target].alive || crate::jsv::truthy(b.units[target].mem.get("noInspire")) { return; }
    let key: &str = if hp { "inspire:hp" } else { "inspire" };
    let sid = b.units[src].id as f64;
    if let Some(cur) = b.units[target].find_buff(key) {
        let c = cur.borrow();
        let csrc = c.data.get("src").and_then(|x| x.as_f64());
        let cval = c.data.get("val").and_then(|x| x.as_f64());
        if csrc != Some(sid) && cval.map(|v| v > val).unwrap_or(false) && c.time_left > 1e-6 { return; }
    }
    let others: Vec<BuffRef> = b.units[target].buffs.iter().filter(|x| x.borrow().key != key).cloned().collect();
    let ag = aggregate_mods(&others);
    let f = if hp { crate::jsmath::max(0.0, 1.0 + ag.a("hpPct")) * ag.m("hpMul") } else { crate::jsmath::max(0.0, 1.0 + ag.a("atkPct")) * ag.m("atkMul") };
    let flat = if f > 1e-6 { val / f } else { val };
    let mut bs = BuffSpec::new(key); bs.mods = Some(vec![((if hp { "hpFlat" } else { "atkFlat" }).into(), flat)]); bs.duration = Some(AURA_DUR); bs.source = Some(src); bs.visible = true;
    bs.data.insert("src".into(), sid.into()); bs.data.insert("val".into(), val.into());
    b.add_buff(target, bs);
}

/// 4_25 魔王: S3 编织重构现世 (default spec: trait ratio, 鼓舞 max HP, HP redistribution), S2 明日渺远不及 (motes cap +3 and 6 at once, they orbit wider and hit enemies: true damage + bind; 鼓舞 ATK to the
/// allies in range), 过往尘埃 (motes on nearby operators ×trait regen), 魔王残响 (−damage from 萨卡兹), module ATK
pub fn cetsyr(b: &mut Battle, u: UId) -> Kit {
    need_skill(b, u, "cetsyr", &["skchr_cetsyr_2", "skchr_cetsyr_3"]);
    let bb = sel_bb(b, u);
    let (t0, t1, mb) = (tbb(b, u, 0), tbb(b, u, 1), module_bb4(b, u));
    let sid = super::super::selected_skill_id(b, u);
    let (s1, s2, s3) = (sid.as_deref() == Some("skchr_cetsyr_1"), sid.as_deref() == Some("skchr_cetsyr_2"), sid.as_deref() == Some("skchr_cetsyr_3"));
    let base_cnt = crate::jsmath::max(0.0, n4(t0.get("cnt"), 3.0).floor()) as usize;
    const MOTE_GAP: f64 = 0.5;
    let motes: Rc<RefCell<Vec<f64>>> = Rc::new(RefCell::new(vec![]));
    let mote_hit: Rc<RefCell<Option<Vec<(u32, f64)>>>> = Rc::new(RefCell::new(None));
    let insp = n4(bb.get("attack@atk"), 0.65);
    let (m1, m2, h1, h2) = (motes.clone(), motes.clone(), mote_hit.clone(), mote_hit.clone());
    let s2spec = SkillSpec {
        kind: Some("duration".into()),
        on_start: Some(Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| {
            *m1.borrow_mut() = vec![f64::NEG_INFINITY; base_cnt + 3];
            *h1.borrow_mut() = Some(vec![]);
        })),
        on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            for a in super::super::chess3::allies_in_grid(bt, unit) { if a != unit { let v = bt.units[unit].s().atk * insp; inspire(bt, a, v, unit); } }
        })),
        on_end: Some(Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| {
            let mut m = m2.borrow().clone();
            m.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            m.truncate(base_cnt);
            *m2.borrow_mut() = m;
            *h2.borrow_mut() = None;
        })),
        ..Default::default()
    };
    // S3 编织重构现世 (the default spec): skill range, trait ratio up (profile.auraRatio, the base kept in bardBase), 鼓舞 max HP
    // to the others in range, HP redistribution every interval
    let g3 = b.units[u].def.op().skill.as_ref().and_then(|s| s.range_grid.clone()).filter(|g| !g.is_empty());
    let redist_iv = crate::jsmath::max(0.5, n4(bb.get("attack@cetsyr_s_3[cal_hp_ratio].interval"), 2.0));
    let s3_ratio = bb.get("attack@atk_to_hp_recovery_ratio").cloned();
    let s3_hp = n4(bb.get("max_hp"), 0.65);
    let bard_base: Rc<std::cell::Cell<Option<f64>>> = Rc::new(std::cell::Cell::new(None));
    let redist: Rc<std::cell::Cell<f64>> = Rc::new(std::cell::Cell::new(0.0));
    let (bb1, bb2, r1, r2) = (bard_base.clone(), bard_base, redist.clone(), redist);
    let s3spec = SkillSpec {
        kind: Some("duration".into()),
        targeting: g3.map(|g| Targeting { range_grid: Some(g), ..Default::default() }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            // setTrait(unit, v): bardBase ??= profile.auraRatio; profile.auraRatio = num(v, bardBase)
            let cur = bt.units[unit].profile.as_ref().and_then(|p| p.extra.get("auraRatio").and_then(|x| x.as_f64()));
            if bb1.get().is_none() { bb1.set(cur); }
            if let Some(p0) = bt.units[unit].profile.as_ref() {
                let mut p = (**p0).clone();
                match n4(s3_ratio.as_ref(), f64::NAN) { v if !v.is_nan() => { p.extra.insert("auraRatio".into(), v.into()); } _ => match bb1.get() { Some(v) => { p.extra.insert("auraRatio".into(), v.into()); } None => { p.extra.remove("auraRatio"); } } }
                bt.units[unit].profile = Some(Rc::new(p));
            }
            r1.set(0.0);
        })),
        on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let others: Vec<UId> = super::super::chess3::allies_in_grid(bt, unit).into_iter().filter(|&a| a != unit).collect();
            for a in others { let v = bt.units[unit].s().max_hp * s3_hp; inspire_stat(bt, a, v, unit, true); }
            r2.set(r2.get() + c.dt);
            if r2.get() + 1e-9 < redist_iv { return; }
            r2.set(r2.get() - redist_iv);
            let pool: Vec<UId> = super::super::chess3::allies_in_grid(bt, unit).into_iter()
                .filter(|&a| !(bt.units[a].s().flags.has("noHeal") || bt.units[a].profile.as_ref().map(|p| p.no_heal).unwrap_or(false)) || a == unit).collect();
            let (mut hp, mut max) = (0.0, 0.0);
            for &a in &pool { hp += bt.units[a].hp; max += bt.units[a].s().max_hp; }
            if !(max > 0.0) || pool.len() < 2 { return; }
            let ratio = crate::jsmath::min(1.0, hp / max);
            for &a in &pool { let m = bt.units[a].s().max_hp; bt.units[a].hp = crate::jsmath::max(1.0, crate::jsmath::min(m, m * ratio)); }
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            if let Some(v) = bb2.get() {
                if let Some(p0) = bt.units[c.unit].profile.as_ref() { let mut p = (**p0).clone(); p.extra.insert("auraRatio".into(), v.into()); bt.units[c.unit].profile = Some(Rc::new(p)); }
            }
        })),
        ..Default::default()
    };
    let skill = select_spec(b, u, Some(s3spec), vec![("skchr_cetsyr_2", s2spec)]);
    let (tcd, cd0) = (n4(bb.get("talent_cool_down"), 3.0), n4(t0.get("cooldown"), 6.0));
    let (orad, ascale, unmov) = (n4(bb.get("outside_radius"), 2.0), n4(bb.get("atk_scale"), 2.2), n4(bb.get("unmoveable_duration"), 3.0));
    let (rrad, tdur, tmul) = (n4(t0.get("range_radius"), 1.15), n4(t0.get("talent_duration"), 6.0), n4(t0.get("attack@trait_mul"), 1.5));
    let dres = n4(t1.get("damage_resistance"), 0.1);
    let heal_scale = n4(t0.get("heal_scale"), 0.0);
    let (ma, mcnt) = (n4(mb.get("atk"), 0.0), n4(mb.get("cnt"), 2.0));
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 过往尘埃
                *motes.borrow_mut() = vec![f64::NEG_INFINITY; base_cnt];
                bt.units[unit].mem.insert("noInspire".into(), true.into());
                let mkey = format!("cetsyr:mote:{}", bt.units[unit].id);
                let (motes, mote_hit, mk1) = (motes.clone(), mote_hit.clone(), mkey.clone());
                // takeMote(): the first mote back (time ≤ now) leaves for cooldown()
                let take = move |b2: &mut Battle, m: &RefCell<Vec<f64>>| -> bool {
                    let now = b2.time;
                    let i = match m.borrow().iter().position(|&t| t <= now + 1e-9) { Some(i) => i, None => return false };
                    let cd = if s1 && skill_active(b2, unit) { tcd } else { cd0 };
                    m.borrow_mut()[i] = now + cd;
                    true
                };
                while_deployed(bt, unit, 0.25, Rc::new(move |b2: &mut Battle| {
                    if s2 && skill_active(b2, unit) {
                        if mote_hit.borrow().is_none() { *mote_hit.borrow_mut() = Some(vec![]); }
                        let (x, y) = (b2.units[unit].x, b2.units[unit].y);
                        let mut foes: Vec<UId> = b2.foes_in_radius(x, y, orad, false).into_iter().filter(|&e| b2.can_target_enemy(Some(unit), e, Some(crate::sim::queries::TargetRule { can_hit_fly: true, ..Default::default() }))).collect();
                        foes.sort_by_key(|&e| b2.units[e].id);
                        for e in foes {
                            let eid = b2.units[e].id;
                            let at = mote_hit.borrow().as_ref().and_then(|h| h.iter().find(|x| x.0 == eid).map(|x| x.1)).unwrap_or(f64::NEG_INFINITY);
                            if at > b2.time + 1e-9 { continue; }
                            if !take(b2, &motes) { break; }
                            let t = b2.time + MOTE_GAP;
                            if let Some(h) = mote_hit.borrow_mut().as_mut() { match h.iter_mut().find(|x| x.0 == eid) { Some(x) => x.1 = t, None => h.push((eid, t)) } }
                            let atk = b2.units[unit].s().atk;
                            b2.deal_damage(Some(unit), e, DmgOpts { amount: atk * ascale, typ: "true".into(), is_skill: true, tags: vec!["skill".into(), "mote".into()], ..Default::default() });
                            if b2.units[e].alive { b2.apply_status(e, "bind", StatusOpts { duration: Some(unmov), source: Some(unit), ..Default::default() }); }
                        }
                        return;
                    }
                    let keep = s3 && skill_active(b2, unit);
                    let (x, y) = (b2.units[unit].x, b2.units[unit].y);
                    let o = b2.units[unit].owner_id.clone();
                    for a in b2.allies_in_radius(x, y, rrad, o.as_deref(), false) {
                        if a == unit || b2.units[a].kind != Kind::Op || b2.units[a].find_buff(&mk1).is_some() { continue; }
                        if !keep && !take(b2, &motes) { break; }
                        let mut bs = BuffSpec::new(&mk1); bs.duration = Some(tdur); bs.visible = true; bs.source = Some(unit);
                        b2.add_buff(a, bs);
                        // 规程: 受到微尘时立刻恢复攻击力×heal_scale (盟约 has no such key; tags ['talent'] are read by no hook here)
                        if heal_scale > 0.0 { let atk = b2.units[unit].s().atk; b2.heal(unit, a, atk * heal_scale, crate::sim::attack::HealOpts::default()); }
                    }
                }));
                bt.on("bardRegen", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let t = match c.target { Some(t) => t, None => return };
                    if c.unit == Some(unit) && b2.units[t].find_buff(&mkey).is_some() { let v = c.value.as_f64().unwrap_or(f64::NAN); c.value = (v * tmul).into(); }
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 魔王残响
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let t = match c.target { Some(t) => t, None => return };
                    if b2.units[t].side != Side::Ally || b2.units[t].owner_id != b2.units[unit].owner_id { return; }
                    let sarkaz = c.source.map(|s| b2.units[s].side == Side::Enemy && matches!(&b2.units[s].def, Def::Enemy(d) if d.tags.iter().any(|x| x == "sarkaz"))).unwrap_or(false);
                    if sarkaz { if let Some(d) = &c.info { d.borrow_mut().mul *= 1.0 - dres; } }
                }), 0.0, Owner::Unit(unit), false);
            }),
        ],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if ma == 0.0 || ma.is_nan() { return; }
            while_deployed(bt, unit, AURA, Rc::new(move |b2: &mut Battle| {
                let keys = b2.units[unit].base_range_keys.clone().unwrap_or_default();
                let o = b2.units[unit].owner_id.clone();
                let n = b2.ally_units.iter().filter(|&&a| { let x = &b2.units[a]; a != unit && x.alive && x.deployed && x.kind == Kind::Op && x.owner_id == o && keys.contains(&(x.tile_r * COLS + x.tile_c)) }).count() as f64;
                toggle4(b2, unit, "cetsyr:module", n >= mcnt, vec![("atkPct".into(), ma)]);
            }));
        })),
        ..Default::default()
    }
}
