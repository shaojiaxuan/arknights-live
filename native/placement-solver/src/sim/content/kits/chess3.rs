//! Chess-id kits using kits/shared/tier6.js: 6_20 agoat2 (S3 path).
use super::{num, select_spec, text_count};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::unit::*;
use crate::sim::{Battle, COLS, ROWS};
use std::rc::Rc;

/// tier6 live(u)
pub fn live(b: &Battle, u: UId) -> bool { let x = &b.units[u]; x.alive && x.deployed && !x.removed && !x.hidden }
/// tier6 WHOLE_FIELD
pub fn whole_field() -> Vec<(f64, f64)> { let mut g = vec![]; for dr in -(ROWS - 1)..=(ROWS - 1) { for dc in -(COLS - 1)..=(COLS - 1) { g.push((dr as f64, dc as f64)); } } g }
/// Battle.alliesInGrid(unit): allies standing on the unit's range tiles
pub fn allies_in_grid(b: &mut Battle, unit: UId) -> Vec<UId> {
    let keys = b.units[unit].range_keys.clone();
    let list: Vec<UId> = b.ally_units.iter().copied().filter(|&a| { let x = &b.units[a]; x.alive && x.deployed && !x.hidden && x.kind != Kind::Device && keys.contains(&(x.tile_r * COLS + x.tile_c)) }).collect();
    list.into_iter().filter(|&a| a == unit || !b.units[a].s().flags.has("isolated")).collect()
}
/// tier6 aura(battle, unit, period, fn)
pub fn aura6(b: &mut Battle, unit: UId, period: f64, f: Rc<dyn Fn(&mut Battle)>) {
    b.every(period, Rc::new(move |bt: &mut Battle, _s| { if live(bt, unit) { f(bt); } }), Owner::Unit(unit), false);
}
pub fn t6_pub(b: &Battle, u: UId, i: usize) -> serde_json::Value { t6(b, u, i) }
fn t6(b: &Battle, u: UId, i: usize) -> serde_json::Value { serde_json::Value::Object(b.units[u].def.op().talents.get(i).map(|t| t.bb.clone()).unwrap_or_default()) }

pub fn agoat2(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let bb = serde_json::Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let (t0, t1) = (t6(b, u, 0), t6(b, u, 1));
    let tb = serde_json::Value::Object(d.trait_bb.clone());
    let hs = num(bb.get("attack@heal_scale"), 1.0);
    let shots = crate::jsmath::max(1.0, text_count(&d.skill.as_ref().map(|s| s.description.clone()).unwrap_or_default(), "", "连发", 1.0)) as usize;
    let sk = SkillSpec {
        kind: Some("duration".into()), heal: Some(true),
        targeting: Some(Targeting { range_grid: Some(whole_field()), max_targets: Some(shots as f64), ..Default::default() }),
        attack: Some(ProfileOv { heal_scale: Some(hs), ..Default::default() }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            // skill.spec.attack.heal = { ...profile.heal, elementHealRatio × hs } (the spec object itself: kept for the next casts)
            let h = bt.units[c.unit].profile.as_ref().and_then(|p| p.heal.clone()).unwrap_or(crate::sim::professions::Heal { mode: "single".into(), ..Default::default() });
            let mut h2 = h.clone(); h2.element_heal_ratio = Some(h.element_heal_ratio.filter(|x| x.is_finite()).unwrap_or(0.0) * hs);
            let sr = bt.units[c.unit].skill.as_mut().unwrap();
            let mut spec = (*sr.spec.clone().unwrap()).clone();
            if let Some(a) = spec.attack.as_mut() { a.heal = Some(Some(h2)); }
            sr.spec = Some(Rc::new(spec));
        })),
        ..Default::default()
    };
    let skill = select_spec(b, u, Some(sk), vec![]);
    if d.skill.as_ref().map(|s| s.id.as_str()) != Some("skchr_agoat2_3") && skill.is_some() && d.v.get("skillSource").and_then(|x| x.as_str()) == Some("skills") { todo!("agoat2 skill 1 / 2"); }
    let (sc, dur, max) = (num(t0.get("heal_scale"), 0.0), num(t0.get("duration"), 6.0), crate::jsmath::max(1.0, num(t0.get("max_stack_cnt"), 3.0).floor()));
    let (hp, er, mul_s) = (num(t1.get("max_hp"), 0.0), num(t1.get("ep_damage_resistance"), 0.0), num(bb.get("talent_scale"), 1.0));
    let tb_ep = num(tb.get("ep_heal_ratio"), 0.5);
    let aspd = num(tb.get("attack_speed"), 0.0);
    Kit {
        skill,
        install: Some(Rc::new(move |_bt: &mut Battle, _unit: UId| { if aspd != 0.0 { todo!("agoat2 trait attack_speed (linger)"); } })),
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| {
                bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.attacker != Some(unit) || !b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) || c.targets.is_empty() || c.targets.len() >= shots { return; }
                    let base = c.targets.clone();
                    c.targets = (0..shots).map(|i| base[i % base.len()]).collect();
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| {
                if !(sc > 0.0) { return; }
                bt.on("heal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) || ["hot", "aura", "regen", "skillHeal"].iter().any(|k| c.extra.contains_key(*k)) { return; }
                    let t = match c.target { Some(t) => t, None => return };
                    let mut bs = BuffSpec::new(&format!("agoat2:mist:{}", b2.units[unit].id)); bs.duration = Some(dur); bs.refresh = Some(Refresh::Stack); bs.stacks = Some(1.0); bs.max_stacks = Some(max);
                    bs.interval = 1.0; bs.source = Some(unit);
                    bs.on_tick = Some(Rc::new(move |b3: &mut Battle, a: UId, buff: &BuffRef, _dt: f64| {
                        let fallback = b3.units[unit].s().atk;
                        let (atk, st) = { let x = buff.borrow(); (x.data.get("atk").and_then(|v| v.as_f64()).filter(|v| v.is_finite()).unwrap_or(fallback), x.stacks) };
                        let amt = atk * sc * crate::jsmath::max(1.0, st);
                        let epr = b3.units[unit].profile.as_ref().and_then(|p| p.heal.as_ref()).and_then(|h| h.element_heal_ratio).filter(|x| x.is_finite()).unwrap_or(tb_ep);
                        b3.heal_element(a, amt * epr, None);
                        let mh = b3.units[a].s().max_hp;
                        if b3.units[a].hp < mh { b3.heal(unit, a, amt, crate::sim::attack::HealOpts { hot: true, ..Default::default() }); }
                    }));
                    if let Some(bf) = b2.add_buff(t, bs) { let atk = b2.units[unit].s().atk; bf.borrow_mut().data.insert("atk".into(), atk.into()); }
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| {
                aura6(bt, unit, 0.5, Rc::new(move |b2: &mut Battle| {
                    let f = if b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) { mul_s } else { 1.0 };
                    for a in allies_in_grid(b2, unit) {
                        // one 火山灰 per ally (12-20, agoat2_t_2 not stackable): another copy's stronger cut is not replaced
                        if let Some(cur) = b2.units[a].find_buff("agoat2:ash") {
                            let c = cur.borrow();
                            let cut = c.data.get("epCut").and_then(|v| v.as_f64()).unwrap_or(0.0);
                            if c.source != Some(unit) && c.time_left > 1e-6 && cut > crate::jsmath::min(1.0, er * f) + 1e-9 { continue; }
                        }
                        let mut bs = BuffSpec::new("agoat2:ash"); bs.mods = Some(vec![("hpPct".into(), hp * f)]); bs.data.insert("epCut".into(), crate::jsmath::min(1.0, er * f).into());
                        bs.source = Some(unit); bs.duration = Some(0.75); bs.refresh = Some(Refresh::Replace);
                        b2.add_buff(a, bs);
                    }
                }));
                bt.on("elementHit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let t = match c.target { Some(t) => t, None => return };
                    let bf = match b2.units[t].find_buff("agoat2:ash") { Some(x) => x, None => return };
                    let d = match &c.info { Some(d) => d.clone(), None => return };
                    if bf.borrow().source != Some(unit) || d.borrow().typ != "element" { return; }
                    let cut = bf.borrow().data.get("epCut").and_then(|x| x.as_f64()).unwrap_or(0.0);
                    if cut > 0.0 { d.borrow_mut().mul *= crate::jsmath::max(0.0, 1.0 - cut); }
                }), 20.0, Owner::Unit(unit), false);
            }),
        ],
        ..Default::default()
    }
}

// ---------------------------------------------------------------- tier3 funnelMap / installFunnelPrune
/// tier3 funnelMap(battle, unit, target): a per-target drone ramp (one step per attack time)
pub fn funnel_map(b: &mut Battle, u: UId, t: UId) -> f64 {
    let (init, delta, max) = b.units[u].profile.as_ref().and_then(|p| p.funnel).unwrap_or((0.2, 0.15, 1.1));
    let (tid, now) = (b.units[t].id, b.time);
    let m = b.units[u].funnel_map.get_or_insert_with(Vec::new);
    let prev = m.iter().find(|x| x.0 == tid).copied();
    if let Some(p) = prev { if p.2 == now { return p.1; } }
    let s = match prev { None => init, Some(p) => crate::jsmath::min(max, p.1 + delta) };
    match m.iter_mut().find(|x| x.0 == tid) { Some(x) => { x.1 = s; x.2 = now; } None => m.push((tid, s, now)) }
    s
}
pub fn install_funnel_prune(b: &mut Battle, unit: UId) {
    b.on("beforeAttack", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        if c.attacker != Some(unit) || bt.units[unit].funnel_map.is_none() { return; }
        let ids: Vec<u32> = c.targets.iter().map(|&t| bt.units[t].id).collect();
        bt.units[unit].funnel_map.as_mut().unwrap().retain(|x| ids.contains(&x.0));
    }), -100.0, Owner::Unit(unit), false);
}
/// textCount with an ASCII or CN digit capture (一二两三四五…)
fn text_count_cn(text: &str, pre: &str, suf: &str, fallback: f64) -> f64 {
    const CN: [(char, f64); 11] = [('一', 1.0), ('二', 2.0), ('两', 2.0), ('三', 3.0), ('四', 4.0), ('五', 5.0), ('六', 6.0), ('七', 7.0), ('八', 8.0), ('九', 9.0), ('十', 10.0)];
    let mut idx = 0;
    while let Some(i) = text[idx..].find(pre) {
        let s0 = idx + i + pre.len();
        let rest = &text[s0..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() { if rest[digits.len()..].starts_with(suf) { return crate::jsmath::min(64.0, digits.parse::<f64>().unwrap_or(64.0)); } }
        else if let Some(c) = rest.chars().next() { if let Some(&(_, v)) = CN.iter().find(|x| x.0 == c) { if rest[c.len_utf8()..].starts_with(suf) { return v; } } }
        idx = s0;
    }
    fallback
}
pub fn malist(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let bb = serde_json::Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let t0 = t6(b, u, 0);
    let charges = crate::jsmath::max(1.0, num(d.skill.as_ref().map(|s| serde_json::Value::from(s.max_charges)).as_ref(), num(bb.get("ct"), 1.0)).floor());
    let hits = text_count_cn(&d.skill.as_ref().map(|s| s.description.clone()).unwrap_or_default(), "连续攻击", "次", 2.0);
    let (prob, sc) = (num(t0.get("prob"), 0.0), num(t0.get("atk_scale"), 1.0));
    let insight: crate::sim::professions::DmgMulFn = Rc::new(move |bt: &mut Battle, _u: UId, _t: UId| if bt.rng.chance(prob) { sc } else { 1.0 });
    let sk = SkillSpec { kind: Some(if charges > 1.0 { "charges" } else { "instant" }.into()),
        attack: Some(ProfileOv { atk_scale: Some(num(bb.get("atk_scale"), 1.0)), hits: Some(hits), funnel_body_hits: Some(hits), dmg_type: Some("arts".into()), dmg_mul_fn: Some(insight.clone()), ..Default::default() }), ..Default::default() };
    if d.skill.as_ref().map(|s| s.id.as_str()) == Some("skcom_quickattack[3]") { todo!("malist statSkill"); }
    let skill = select_spec(b, u, Some(sk), vec![]);
    Kit {
        skill,
        trait_: Some(ProfileOv { funnel_mul_fn: Some(Rc::new(funnel_map)), dmg_mul_fn: Some(insight), ..Default::default() }),
        install: Some(Rc::new(install_funnel_prune)),
        ..Default::default()
    }
}

// ---------------------------------------------------------------- 4_26 bldsk (S1)
pub fn bldsk(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let bb = serde_json::Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let t0 = t6(b, u, 0);
    let tb = serde_json::Value::Object(d.trait_bb.clone());
    let sel = d.skill.as_ref().map(|s| s.id.clone());
    if sel.as_deref() == Some("skchr_bldsk_2") { todo!("bldsk S2 (plasma)"); }
    let s1 = sel.as_deref() == Some("skchr_bldsk_1");
    let sk = SkillSpec { kind: Some(if d.skill.as_ref().map(|s| s.max_charges).unwrap_or(1.0) > 1.0 { "charges" } else { "instant" }.into()), heal: Some(true),
        trigger_rule: Some("CUSTOM_RANGE".into()), trigger_grid: Some(vec![]), ..Default::default() };
    let skill = select_spec(b, u, Some(sk), vec![]);
    let (sp_self, sp_rand) = (num(t0.get("bldsk_t_1[self].sp"), 2.0), num(t0.get("bldsk_t_1[rand].sp"), 2.0));
    let (hs, hr) = (num(tb.get("heal_scale"), 0.0), num(tb.get("hp_ratio"), 0.0));
    let ratio = num(bb.get("hp_ratio"), 0.15);
    Kit {
        skill,
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let e = match c.unit { Some(e) => e, None => return };
                if c.reason.as_deref() != Some("killed") || b2.units[e].side != Side::Enemy || !b2.units[unit].alive || !b2.units[unit].deployed { return; }
                let keys = b2.units[unit].range_keys.clone();
                if !super::body_in_range(b2, e, &keys) { return; }
                if b2.units[unit].skill.is_some() { b2.skill_gain_sp(unit, sp_self, "talent", false, false); }
                let cands: Vec<UId> = allies_in_grid(b2, unit).into_iter().filter(|&a| a != unit && b2.units[a].skill.as_ref().map(|s| !s.no_skill && s.kind != "passive" && !(s.active && s.is_timed())).unwrap_or(false)).collect();
                if let Some(i) = b2.rng.pick_idx(cands.len()) { b2.skill_gain_sp(cands[i], sp_rand, "talent", false, false); }
            }), 0.0, Owner::Unit(unit), false);
        })],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if hs > 0.0 && hr > 0.0 {
                bt.on("heal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let t = match c.target { Some(t) => t, None => return };
                    if c.source == Some(unit) && t != unit && b2.units[t].hp_ratio() <= hr + 1e-9 { c.amount *= hs; }
                }), 0.0, Owner::Unit(unit), false);
            }
            if !s1 { return; }
            let bandage: Rc<std::cell::Cell<Option<UId>>> = Rc::new(std::cell::Cell::new(None));
            let skip = Rc::new(std::cell::Cell::new(false));
            let (bd1, bd2, sk1, sk2) = (bandage.clone(), bandage, skip.clone(), skip);
            bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.attacker != Some(unit) { return; }
                let t = match c.targets.first() { Some(&t) => t, None => return };
                if b2.units[t].side != Side::Ally || b2.units[t].hp_ratio() >= 0.5 || !b2.units[unit].skill.as_ref().map(|s| s.ready()).unwrap_or(false) || b2.units[unit].s().flags.has("silence") { return; }
                if b2.skill_activate(unit, "DEFAULT", false) { bd1.set(Some(t)); }
            }), 5.0, Owner::Unit(unit), false);
            bt.on("attack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.attacker != Some(unit) { return; }
                let t = match bd2.get() { Some(t) => t, None => return };
                bd2.set(None); sk1.set(true);
                if b2.units[t].alive { let mh = b2.units[t].s().max_hp; b2.heal(unit, t, mh * ratio, Default::default()); }
            }), 0.0, Owner::Unit(unit), false);
            bt.on("spGain", Rc::new(move |_b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) && c.reason.as_deref() == Some("attack") && sk2.get() { sk2.set(false); c.amount = 0.0; } }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}

/// tier6 bv(bb, key, d): bb[key], else the first `….key` / `]key` entry
pub fn bv(bb: &serde_json::Value, key: &str, d: f64) -> f64 {
    if let Some(v) = bb.get(key).and_then(|x| x.as_f64()).filter(|x| x.is_finite()) { return v; }
    if let Some(o) = bb.as_object() { for (k, v) in o { if k.ends_with(&format!(".{}", key)) || k.ends_with(&format!("]{}", key)) { if let Some(x) = v.as_f64().filter(|x| x.is_finite()) { return x; } } } }
    d
}
/// tier6 batOf(v, def, mul)
pub fn bat_of(v: Option<&serde_json::Value>, d: &crate::sim::defs::OpDef, mul: bool) -> f64 {
    let x = num(v, 0.0);
    if x == 0.0 { return 0.0; }
    if x > 0.0 || mul { return crate::jsmath::max(-0.9, x); }
    let bat = if d.stats.bat != 0.0 && d.stats.bat.is_finite() { d.stats.bat } else { 1.0 };
    crate::jsmath::max(-0.9, x / bat)
}
fn any_rule() -> crate::sim::queries::TargetRule { crate::sim::queries::TargetRule { can_hit_fly: true, ..Default::default() } }
fn enemies_in6(b: &mut Battle, u: UId, keys: Option<Vec<i32>>) -> Vec<UId> { let k = keys.unwrap_or_else(|| b.units[u].range_keys.clone()); b.enemies_in_keys(&k, Some(u), Some(any_rule())) }

// ---------------------------------------------------------------- 6_16 halo2 (S3 default)
pub fn halo2(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let bb = serde_json::Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let (t0, t1) = (t6(b, u, 0), t6(b, u, 1));
    let module = super::module_bb(&chess);
    let arcane = chess.get("talents").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|t| t.get("index").and_then(|x| x.as_i64()) == Some(-1) && num(t.get("bb").and_then(|bb| bb.get("damage_scale")), 0.0) > 1.0).cloned());
    if arcane.is_some() { todo!("halo2 arcane module"); }
    let is_def = { let dflt = chess.get("skills").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|s| crate::jsv::truthy(s.get("isDefault"))).cloned());
        dflt.map(|x| chess.get("skill").map(|s| s.get("skillId") == x.get("skillId")).unwrap_or(true)).unwrap_or(true) };
    let sid = chess.get("skill").and_then(|s| s.get("skillId")).and_then(|x| x.as_str()).map(|s| s.to_string()).or(d.skill.as_ref().map(|s| s.id.clone()));
    if sid.as_deref() != Some("skchr_halo2_3") { todo!("halo2 skill {:?}", sid); }
    let n = crate::jsmath::max(1.0, num(bb.get("attack@max_target"), 1.0).floor()) as usize;
    let share = num(bb.get("attack@atk_share"), 0.0);
    let grid = d.skill.as_ref().and_then(|s| s.range_grid.clone()).filter(|g| !g.is_empty());
    let locks: Rc<std::cell::RefCell<Vec<UId>>> = Rc::new(std::cell::RefCell::new(vec![]));
    let (l1, l2) = (locks.clone(), locks.clone());
    let sk = SkillSpec { kind: Some("duration".into()), mods: Some(vec![("atkPct".into(), num(bb.get("atk"), 0.0)), ("batPct".into(), bat_of(bb.get("base_attack_time"), &d, false))]),
        targeting: Some(Targeting { max_targets: Some(n as f64), range_grid: grid, ..Default::default() }),
        on_start: Some(Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| l1.borrow_mut().clear())),
        on_end: Some(Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| l2.borrow_mut().clear())), ..Default::default() };
    let skill = select_spec(b, u, Some(sk), vec![]);
    let sp = num(module.get("sp_recovery_per_sec"), 0.0);
    let (asp, max, full_atk) = (num(t0.get("attack_speed"), 0.0), crate::jsmath::max(1.0, num(t0.get("max_stack_cnt"), 18.0).floor()), num(module.get("atk"), 0.0));
    let (base, max_s, iv) = (bv(&t1, "damage_scale", 1.0), bv(&t1, "damage_scale_max", bv(&t1, "damage_scale", 1.0)), bv(&t1, "interval", 7.0));
    Kit {
        skill,
        install: Some(Rc::new(move |_bt: &mut Battle, _unit: UId| { if sp > 0.0 { todo!("halo2 module SP bonus (spTimeBonus)"); } })),
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| {
                if !is_def { return; }
                let (k1, k2) = (locks.clone(), locks.clone());
                bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.attacker != Some(unit) || !b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) { return; }
                    let keys = b2.units[unit].range_keys.clone();
                    let prev = k1.borrow().clone();
                    let mut keep: Vec<UId> = vec![];
                    for e in prev { if b2.units[e].alive && b2.can_target_enemy(Some(unit), e, Some(any_rule())) && super::body_in_range(b2, e, &keys) { keep.push(e); } }
                    for &e in &c.targets { if keep.len() < n && !keep.contains(&e) { keep.push(e); } }
                    keep.truncate(n);
                    c.targets = keep.clone();
                    *k1.borrow_mut() = keep;
                }), 0.0, Owner::Unit(unit), false);
                let linking = Rc::new(std::cell::Cell::new(false));
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let ls = k2.borrow().clone();
                    let d = match &c.info { Some(d) => d.clone(), None => return };
                    if !(share > 0.0) || !b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) || ls.len() < 2 || d.borrow().typ != "arts" || d.borrow().tags.iter().any(|t| t == "link") { return; }
                    let t = match c.target { Some(t) => t, None => return };
                    if !ls.contains(&t) || linking.get() { return; }
                    linking.set(true);
                    let amt = d.borrow().amount * share;
                    let src = c.source.unwrap_or(unit);
                    for o in ls { if o != t && b2.units[o].alive { b2.deal_damage(Some(src), o, crate::sim::attack::DmgOpts { amount: amt, typ: "arts".into(), can_dodge: Some(false), is_skill: true, tags: vec!["skill".into(), "link".into()], ..Default::default() }); } }
                    linking.set(false);
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| {
                let stack = Rc::new(std::cell::Cell::new(0.0));
                let s1 = stack.clone();
                bt.on("deploy", Rc::new(move |_b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { s1.set(0.0); } }), 0.0, Owner::Unit(unit), false);
                bt.on("statusApplied", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) || c.status.as_deref() != Some("sluggish") || !live(b2, unit) || stack.get() >= max { return; }
                    stack.set(stack.get() + 1.0);
                    let k = stack.get();
                    let mut bs = BuffSpec::new("halo2:model"); bs.mods = Some(vec![("aspd".into(), asp * k), ("atkPct".into(), if k >= max { full_atk } else { 0.0 })]);
                    b2.add_buff(unit, bs);
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| {
                let stay: Rc<std::cell::RefCell<Vec<(UId, f64)>>> = Rc::new(std::cell::RefCell::new(vec![]));
                aura6(bt, unit, 0.25, Rc::new(move |b2: &mut Battle| {
                    let in_r = enemies_in6(b2, unit, None);
                    stay.borrow_mut().retain(|x| in_r.contains(&x.0));
                    for e in in_r {
                        let t = { let mut s = stay.borrow_mut(); match s.iter_mut().find(|x| x.0 == e) { Some(x) => { x.1 += 0.25; x.1 } None => { s.push((e, 0.25)); 0.25 } } };
                        let v = if t > iv { max_s } else { base };
                        if v > 1.0 { b2.apply_status(e, "fragile", crate::sim::status::StatusOpts { duration: Some(0.4), value: Some(v - 1.0), source: Some(unit), ..Default::default() }); }
                    }
                }));
            }),
        ],
        ..Default::default()
    }
}

// ---------------------------------------------------------------- 6_05 pasngr (S1)
pub fn pasngr(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let bb = serde_json::Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let (t0, t1) = (t6(b, u, 0), t6(b, u, 1));
    let tb = serde_json::Value::Object(d.trait_bb.clone());
    let sid = d.skill.as_ref().map(|s| s.id.clone());
    if sid.as_deref() != Some("skchr_pasngr_1") { todo!("pasngr skill {:?}", sid); }
    let cnt = crate::jsmath::max(1.0, bv(&bb, "max_target", 4.0).floor()); let slug = bv(&bb, "sluggish", 0.5);
    let falloff = tb.get("skill@pasngr_s_1.chain.atk_scale").filter(|x| !x.is_null()).map(|x| 1.0 - num(Some(x), 0.0));
    let sk = SkillSpec { kind: Some("instant".into()), attack: Some(ProfileOv { atk_scale: Some(bv(&bb, "atk_scale", 1.0)), ..Default::default() }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let mut ch = bt.units[c.unit].profile.as_ref().and_then(|p| p.chain.clone()).unwrap_or(crate::sim::professions::Chain { count: 4.0, falloff: 0.15, radius: 1.7, sluggish: 0.5 });
            ch.count = cnt; ch.sluggish = slug; if let Some(f) = falloff { ch.falloff = f; }
            let sr = bt.units[c.unit].skill.as_mut().unwrap();
            let mut spec = (*sr.spec.clone().unwrap()).clone();
            if let Some(a) = spec.attack.as_mut() { a.chain = Some(ch); }
            sr.spec = Some(Rc::new(spec));
        })), ..Default::default() };
    let skill = select_spec(b, u, None, vec![("skchr_pasngr_1", sk)]);
    let (thr, ds, dur) = (num(t0.get("hp_ratio"), 0.8), bv(&t0, "damage_scale", 1.0), bv(&t0, "duration", 3.0));
    let (atk, spr) = (num(t1.get("atk"), 0.0), num(t1.get("sp_recovery_per_sec"), 0.0));
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| {
                let key = format!("pasngr:enhance:{}", bt.units[unit].id);
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let t = match c.target { Some(t) => t, None => return };
                    let dm = match &c.info { Some(d) => d.clone(), None => return };
                    if c.source != Some(unit) || b2.units[t].side != Side::Enemy || dm.borrow().typ == "element" { return; }
                    if dm.borrow().is_attack && b2.units[t].hp_ratio() >= thr - 1e-9 { let mut bs = BuffSpec::new(&key); bs.duration = Some(dur); bs.refresh = Some(Refresh::Replace); bs.source = Some(unit); b2.add_buff(t, bs); }
                    if b2.units[t].find_buff(&key).is_some() { dm.borrow_mut().mul *= ds; }
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| {
                let n4: Vec<(f64, f64)> = vec![(0.0, 0.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)];
                aura6(bt, unit, 0.25, Rc::new(move |b2: &mut Battle| {
                    let near = crate::sim::queries::absolute_range_keys(&n4, b2.units[unit].tile_r, b2.units[unit].tile_c, crate::game::Dir::Right, 0.0);
                    let es = b2.enemies.clone();
                    if es.into_iter().any(|e| b2.units[e].alive && !b2.units[e].hidden && super::body_in_range(b2, e, &near)) { return; }
                    let mut bs = BuffSpec::new("pasngr:lone"); bs.mods = Some(vec![("atkPct".into(), atk), ("spRecoveryFlat".into(), spr)]); bs.duration = Some(0.4); bs.refresh = Some(Refresh::Replace);
                    b2.add_buff(unit, bs);
                }));
            }),
        ],
        ..Default::default()
    }
}
