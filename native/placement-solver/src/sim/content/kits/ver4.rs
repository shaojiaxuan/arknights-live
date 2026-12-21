//! 规程·序列Ⅰ V3_1_1 (2026-12-02) charId kits (ops/ver-*.js, shared/version.js kitSkills): ver-caledo.js 镜匠
//! (chess_char_1_20: S1 / S2, trait ep_damage_scale, talent heal during a burst) and ver-bdhkgt.js 截云 (chess_char_2_24:
//! S1 / S2 flywheel, talent first-deployment ATK, module DEF ignore). Every skill of both is ported.
use super::{charge_kind, num, on_hit_by, pos_dur, rec_bb, selected_skill_id, select_spec, skill_rec, talent_bb, trait_bb, up};
use crate::sim::attack::{DmgOpts, HealOpts};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::Value;
use std::cell::RefCell;
use std::rc::Rc;

/// kitSkills(chess, def, build): the selected skill's spec (kitSkills builds every skill of the chess, each from its own
/// record; only the selected one is ever used, and building has no side effects)
fn kit_skill(b: &Battle, u: UId, build: impl Fn(&str, Option<&Value>, &Value) -> SkillSpec) -> Option<Rc<SkillSpec>> {
    let chess = b.units[u].def.op().raw.clone();
    // kitSkills: sid = chess.skill?.skillId ?? def.skill?.id
    let sid = chess.get("skill").and_then(|s| s.get("skillId")).and_then(|x| x.as_str()).map(|s| s.to_string()).or_else(|| selected_skill_id(b, u));
    let sid = sid?;
    let rec = skill_rec(&chess, &sid);
    let sbb = rec_bb(rec.as_ref());
    let spec = build(&sid, rec.as_ref(), &sbb);
    // selectSkillSpec: skills[selected] (skillSource 'skills') or the kit's `skill` — the same spec here
    let id = sid.clone();
    select_spec(b, u, Some(spec.clone()), vec![(id.as_str(), spec)])
}

// ---------------------------------------------------------------------------------------------------------------- 镜匠
const CALEDO_S1: &str = "skchr_caledo_1";
const CALEDO_S2: &str = "skchr_caledo_2";
const RAMPAGE: &str = "rampage";

/// ver-caledo.js rampage(battle, unit, target, ratio, tags): ratio × ATK 狂躁损伤 (nothing on a target at 0 HP)
fn rampage(b: &mut Battle, unit: UId, target: Option<UId>, ratio: f64, tags: &[&str]) {
    if !(ratio > 0.0) { return; }
    let t = match target { Some(t) => t, None => return };
    if b.units[t].side != Side::Enemy || !b.has_hp(t) { return; }
    let atk = b.units[unit].s().atk;
    // battle.dealElementDamage({ source: unit, target, element, amount, tags })
    b.deal_damage_req(Some(unit), Some(unit), t, DmgOpts { amount: atk * ratio, typ: "element".into(), element: Some(RAMPAGE.into()),
        tags: tags.iter().map(|s| s.to_string()).collect(), ..Default::default() }, None);
}

pub fn caledo(b: &mut Battle, u: UId) -> Kit {
    if crate::devfix::on(crate::devfix::MIRROR) { return caledo_dev(b, u); }
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let ep_scale = num(trait_bb(&chess).get("ep_damage_scale"), 1.0);
    let skill = kit_skill(b, u, |id, rec, sbb| {
        if id == CALEDO_S1 {
            // 无公差切割: the next attack strikes every blocked enemy at atk_scale and adds ep_damage_ratio × ATK 狂躁损伤 to each
            let ep = num(sbb.get("ep_damage_ratio"), 0.0);
            return SkillSpec { id: Some(id.into()), kind: Some(charge_kind(rec)),
                attack: Some(ProfileOv { atk_scale: Some(num(sbb.get("atk_scale"), 1.0)), hit_all_blocked: Some(true),
                    on_each_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| rampage(bt, c.unit, c.target, ep, &["skill", "caledo:cut"]))), ..Default::default() }),
                ..Default::default() };
        }
        if id == CALEDO_S2 {
            // “多面镜”: ATK / max HP +, every blocked enemy, attack@ep_damage_ratio × ATK 狂躁损伤 on each enemy struck
            let ep = num(sbb.get("attack@ep_damage_ratio"), 0.0);
            return SkillSpec { id: Some(id.into()), kind: Some("duration".into()), duration: pos_dur(rec),
                mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0)), ("hpPct".into(), num(sbb.get("max_hp"), 0.0))]),
                attack: Some(ProfileOv { hit_all_blocked: Some(true),
                    on_each_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| rampage(bt, c.unit, c.target, ep, &["skill", "caledo:mirror"]))), ..Default::default() }),
                ..Default::default() };
        }
        SkillSpec { id: Some(id.into()), kind: Some("instant".into()), ..Default::default() }
    });
    // S2's own blackboard (chess.skills), whichever skill is selected
    let s2bb = chess.get("skills").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|s| s.get("skillId").and_then(|x| x.as_str()) == Some(CALEDO_S2)))
        .and_then(|s| s.get("bb")).filter(|x| !x.is_null()).cloned().unwrap_or(Value::Object(Default::default()));
    let cut = crate::jsmath::max(0.0, crate::jsmath::min(1.0, num(s2bb.get("damage_resistance"), 0.0)));
    let self_fill = num(s2bb.get("ep_damage_ratio"), 0.0);
    Kit {
        skill,
        // 工匠的素养: hp_ratio_1 (hp_ratio_2 in a 狂躁 burst) × max HP once a second while a burst cooldown of his runs
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            let low = num(t0.get("hp_ratio_1"), 0.0);
            let high = num(t0.get("hp_ratio_2"), low);
            if !(low > 0.0) && !(high > 0.0) { return; }
            bt.every(1.0, Rc::new(move |b2: &mut Battle, _s| {
                if !up(b2, unit) || !b2.units[unit].s().flags.has("burstLock") { return; }
                let ratio = if b2.units[unit].find_buff("rampageBurst").is_some() { high } else { low };
                if ratio > 0.0 { let mh = b2.units[unit].s().max_hp; b2.heal(unit, unit, mh * ratio, HealOpts { self_: true, ..Default::default() }); }
            }), Owner::Unit(unit), false);
        })],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            // PRP-X: his element fills on enemies × ep_damage_scale while he blocks
            if ep_scale != 1.0 {
                bt.on("elementHit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) { return; }
                    let d = match &c.info { Some(d) => d.clone(), None => return };
                    if d.borrow().typ != "element" { return; }
                    let t = match c.target { Some(t) => t, None => return };
                    if b2.units[t].side != Side::Enemy || b2.units[unit].blocking.is_empty() { return; }
                    d.borrow_mut().mul *= ep_scale;
                }), 0.0, Owner::Unit(unit), false);
            }
            // S2: damage_resistance of each phys / arts damage taken is cut, ep_damage_ratio × it fills his own 狂躁 gauge
            if cut > 0.0 || self_fill > 0.0 {
                bt.on("damageApplying", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.target != Some(unit) { return; }
                    let d = match &c.info { Some(d) => d.clone(), None => return };
                    if d.borrow().cancel || !up(b2, unit) { return; }
                    { let x = d.borrow(); if x.typ != "phys" && x.typ != "arts" { return; } }
                    match b2.units[unit].skill.as_ref() { Some(s) if s.id == CALEDO_S2 && s.active => {}, _ => return }
                    let amount = if c.amount.is_finite() { c.amount } else { 0.0 };
                    if !(amount > 0.0) { return; }
                    c.amount = amount * (1.0 - cut);
                    if self_fill > 0.0 {
                        // dealElementDamage({ source: null, credit: unit, target: unit, … })
                        b2.deal_damage_req(None, Some(unit), unit, DmgOpts { amount: amount * self_fill, typ: "element".into(), element: Some(RAMPAGE.into()),
                            tags: vec!["skill".into(), "caledo:mirror".into()], ..Default::default() }, None);
                    }
                }), 0.0, Owner::Unit(unit), false);
            }
        })),
        ..Default::default()
    }
}

// ------------------------------------------------------------------------------------------------ 镜匠, upstream dev
// SH_DEV_FIXES=mirror: upstream dev's ver-caledo.js (origin/dev 8772b8fc = round 96 11ccc306 + 17d291a6 "apply distinct
// anger damage"; dev's element `anger` is our `rampage`, the 狂躁 gauge). What it changes against the kit above (0.4.1 /
// our 1c23305f, which stays the switch-off behaviour):
// - S2 多面镜's cut is a 伤判效果 (an `injury` buff `caledo:mirror` from the skill's start to its end, in the target's
//   ordered injury chain) instead of a `damageApplying` hook, and the converted half fills the ATTACKER's 狂躁 gauge
//   (ep_damage_ratio × the pre-cut amount at that step, from 镜匠, deferred until the hit settles; none when the source is
//   gone, dead or 镜匠 himself) — not his own, so he never bursts on his own 狂躁 any more;
// - the S1 / S2 riders fill 狂躁 only on 'main' victims (every blocked enemy is a main target under hitAllBlocked, so the
//   same enemies as before), on any living target, tags ['skill'];
// - 工匠的素养 is 生命回复速度 (an hpRegenRatio buff `caledo:craft`) while a burst lock of his runs — the 狂躁 one
//   hp_ratio_2, else hp_ratio_1 — set at the burst and re-read every tick, instead of a heal once a second on a clock of
//   its own; installed with the kit, not as a talent;
// - PRP-X's × ep_damage_scale only when it is above 1 (the elite's 1.15; same result).
const MIRROR_KEY: &str = "caledo:mirror";
const CRAFT_KEY: &str = "caledo:craft";

/// ver-caledo.js angerOnMain(battle, unit, target, kind, ratio)
fn anger_on_main(b: &mut Battle, unit: UId, target: Option<UId>, kind: &str, ratio: f64) {
    let t = match target { Some(t) => t, None => return };
    if kind != "main" || !b.units[t].alive || !(ratio > 0.0) { return; }
    let atk = b.units[unit].s().atk;
    b.deal_damage_req(Some(unit), Some(unit), t, DmgOpts { amount: atk * ratio, typ: "element".into(), element: Some(RAMPAGE.into()),
        tags: vec!["skill".into()], ..Default::default() }, None);
}

/// ver-caledo.js burstElement(unit): the element of his burst lock with the most time left (null when that buff is no
/// `<element>Burst`)
fn burst_element(b: &Battle, unit: UId) -> Option<String> {
    let mut best: Option<String> = None;
    let mut left = -1.0;
    for bf in &b.units[unit].buffs {
        let x = bf.borrow();
        if !x.flags.map(|f| f.has("burstLock")).unwrap_or(false) || !(x.time_left > left) { continue; }
        left = x.time_left;
        best = Some(x.key.clone());
    }
    best.and_then(|k| k.strip_suffix("Burst").map(|s| s.to_string()))
}

/// ver-caledo.js setCraft(el)
fn set_craft(b: &mut Battle, unit: UId, el: Option<&str>, ratio1: f64, ratio2: f64) {
    let el = match el { Some(e) if up(b, unit) => e, _ => { if b.units[unit].find_buff(CRAFT_KEY).is_some() { b.remove_buff_key(unit, CRAFT_KEY); } return; } };
    let ratio = if el == RAMPAGE { ratio2 } else { ratio1 };
    if !(ratio > 0.0) { if b.units[unit].find_buff(CRAFT_KEY).is_some() { b.remove_buff_key(unit, CRAFT_KEY); } return; }
    let cur = b.units[unit].find_buff(CRAFT_KEY)
        .and_then(|c| c.borrow().mods.as_ref().and_then(|m| m.iter().find(|x| x.0 == "hpRegenRatio").map(|x| x.1)));
    if cur == Some(ratio) { return; }
    let mut bs = BuffSpec::new(CRAFT_KEY); bs.mods = Some(vec![("hpRegenRatio".into(), ratio)]); bs.refresh = Some(Refresh::Replace); bs.tags = vec!["talent".into()];
    b.add_buff(unit, bs);
}

fn caledo_dev(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let ep_scale = num(trait_bb(&chess).get("ep_damage_scale"), 1.0);
    let ratio1 = num(t0.get("hp_ratio_1"), 0.0);
    let ratio2 = num(t0.get("hp_ratio_2"), 0.0);
    let skill = kit_skill(b, u, |id, rec, sbb| {
        if id == CALEDO_S2 {
            let resist = crate::jsmath::max(0.0, crate::jsmath::min(1.0, num(sbb.get("damage_resistance"), 0.0)));
            let ep = num(sbb.get("ep_damage_ratio"), 0.0);
            let atk_ep = num(sbb.get("attack@ep_damage_ratio"), 0.0);
            return SkillSpec { id: Some(id.into()), kind: Some("duration".into()), duration: pos_dur(rec),
                mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0)), ("hpPct".into(), num(sbb.get("max_hp"), 0.0))]),
                attack: Some(ProfileOv { hit_all_blocked: Some(true),
                    on_each_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| { let k = c.kind.clone(); anger_on_main(bt, c.unit, c.target, &k, atk_ep) })), ..Default::default() }),
                on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                    let unit = c.unit;
                    // mirrorCut(unit, resist, ep)
                    let mut bs = BuffSpec::new(MIRROR_KEY); bs.tags = vec!["skill".into()];
                    bs.injury_fn = Some(Rc::new(move |_b2: &mut Battle, ev: &mut crate::sim::attack::InjuryEvent| {
                        if ev.typ != "phys" && ev.typ != "arts" { return; }
                        let before = ev.amount;
                        ev.amount = before * (1.0 - resist);
                        let src = match ev.source { Some(s) => s, None => return };
                        if !(ep > 0.0) || !(before > 0.0) || src == unit || !_b2.units[src].alive { return; }
                        ev.defer(Rc::new(move |b3: &mut Battle| {
                            if !b3.units[src].alive { return; }
                            b3.deal_damage_req(Some(unit), Some(unit), src, DmgOpts { amount: before * ep, typ: "element".into(), element: Some(RAMPAGE.into()),
                                tags: vec!["skill".into()], ..Default::default() }, None);
                        }));
                    }));
                    bt.add_buff(unit, bs);
                })),
                on_end: Some(Rc::new(|bt: &mut Battle, c: &mut SkillCtx| { bt.remove_buff_key(c.unit, MIRROR_KEY); })),
                ..Default::default() };
        }
        if id == CALEDO_S1 {
            let ep = num(sbb.get("ep_damage_ratio"), 0.0);
            return SkillSpec { id: Some(id.into()), kind: Some("instant".into()),
                attack: Some(ProfileOv { atk_scale: Some(num(sbb.get("atk_scale"), 1.0)), hit_all_blocked: Some(true),
                    on_each_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| { let k = c.kind.clone(); anger_on_main(bt, c.unit, c.target, &k, ep) })), ..Default::default() }),
                ..Default::default() };
        }
        SkillSpec { id: Some(id.into()), kind: Some("instant".into()), ..Default::default() }
    });
    Kit {
        skill,
        talents: vec![],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if ep_scale > 1.0 {
                bt.on("elementHit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) { return; }
                    let d = match &c.info { Some(d) => d.clone(), None => return };
                    if d.borrow().typ != "element" { return; }
                    let t = match c.target { Some(t) => t, None => return };
                    if b2.units[t].side != Side::Enemy || b2.units[unit].blocking.is_empty() { return; }
                    d.borrow_mut().mul *= ep_scale;
                }), 0.0, Owner::Unit(unit), false);
            }
            if !(ratio1 > 0.0) && !(ratio2 > 0.0) { return; }
            // the burst hook runs before the lock buff exists, so the element comes from the event
            bt.on("elementBurst", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.target != Some(unit) { return; }
                let el = c.extra.get("element").and_then(|v| v.as_str()).map(|s| s.to_string());
                set_craft(b2, unit, el.as_deref(), ratio1, ratio2);
            }), 0.0, Owner::Unit(unit), false);
            bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                let el = burst_element(b2, unit);
                set_craft(b2, unit, el.as_deref(), ratio1, ratio2);
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}

// ---------------------------------------------------------------------------------------------------------------- 截云
const BDHKGT_S1: &str = "skchr_bdhkgt_1";
const BDHKGT_S2: &str = "skchr_bdhkgt_2";
/// PRTS S2 备注: the flywheel lands on the 3rd tile ahead …
const WHEEL_TILES: i32 = 3;
/// … flying at 11 tiles a second
const WHEEL_SPEED: f64 = 11.0;
const FIRST_DEPLOY: &str = "talent:bdhkgt:first";

/// unit.mem.bdhkgtWheel
struct Wheel { x: f64, y: f64, radius: f64, scale: f64, slow: f64, slow_for: f64, interval: f64, next: f64 }

/// wheelTile(battle, unit): the 3rd tile straight ahead, or the farthest of the 2nd / 1st still inside the field
fn wheel_tile(b: &Battle, unit: UId) -> (i32, i32) {
    let (r0, c0, d) = (b.units[unit].tile_r, b.units[unit].tile_c, b.units[unit].dir);
    let mut n = WHEEL_TILES;
    while n >= 1 {
        let (a, bb) = crate::game::rotate_offset(0, n, d);
        let (r, c) = (r0 + a, c0 + bb);
        if b.grid.in_rect(r, c) { return (r, c); }
        n -= 1;
    }
    (r0, c0)
}

/// wheelPulse(battle, unit, w)
fn wheel_pulse(b: &mut Battle, unit: UId, w: &Rc<RefCell<Wheel>>) {
    let (x, y, r) = { let w = w.borrow(); (w.x, w.y, w.radius) };
    for e in b.foes_in_radius(x, y, r, true) {
        if !b.units[e].alive { continue; }
        let (scale, slow, slow_for) = { let w = w.borrow(); (w.scale, w.slow, w.slow_for) };
        let atk = b.units[unit].s().atk;
        b.deal_damage(Some(unit), e, DmgOpts { amount: atk * scale, typ: "phys".into(), is_skill: true, tags: vec!["skill".into(), "bdhkgt:wheel".into()], ..Default::default() });
        if b.units[e].alive && slow > 0.0 { b.apply_status(e, "slow", StatusOpts { value: Some(slow), duration: Some(slow_for), source: Some(unit), ..Default::default() }); }
    }
}

pub fn bdhkgt(b: &mut Battle, u: UId) -> Kit {
    if crate::devfix::on(crate::devfix::JIEYUN) { return bdhkgt_dev(b, u); }
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let pen = num(trait_bb(&chess).get("def_penetrate_fixed"), 0.0);
    let wheel: Rc<RefCell<Option<Rc<RefCell<Wheel>>>>> = Rc::new(RefCell::new(None));
    let skill = kit_skill(b, u, |id, rec, sbb| {
        if id == BDHKGT_S1 {
            // 探前路: ATK +atk, ASPD +attack_speed
            return SkillSpec { id: Some(id.into()), kind: Some("duration".into()), duration: pos_dur(rec),
                mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0)), ("aspd".into(), num(sbb.get("attack_speed"), 0.0))]), ..Default::default() };
        }
        if id == BDHKGT_S2 {
            // 掷旧尘: no attack; the flywheel lands on wheelTile and pulses every `interval` s until the skill ends
            let dur = pos_dur(rec);
            let radius = num(sbb.get("projectile_range"), 1.3);
            let scale = num(sbb.get("atk_scale"), 1.0);
            let slow = num(sbb.get("move_speed"), 0.0).abs();
            let slow_for = num(sbb.get("slow_down_duration"), 1.0);
            let interval = crate::jsmath::max(0.05, num(sbb.get("interval"), 1.0));
            let (w1, w2, w3) = (wheel.clone(), wheel.clone(), wheel.clone());
            return SkillSpec { id: Some(id.into()), kind: Some("duration".into()), duration: dur,
                attack: Some(ProfileOv { no_attack: Some(true), ..Default::default() }),
                on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                    let unit = c.unit;
                    let (r, cc) = wheel_tile(bt, unit);
                    let dist = crate::detmath::hypot(cc as f64 - bt.units[unit].x, r as f64 - bt.units[unit].y);
                    *w1.borrow_mut() = Some(Rc::new(RefCell::new(Wheel { x: cc as f64, y: r as f64, radius, scale, slow, slow_for, interval, next: bt.time + dist / WHEEL_SPEED })));
                })),
                on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                    let w = match w2.borrow().clone() { Some(w) => w, None => return };
                    let mut guard = 0;
                    // loop-cap: one pulse per interval, at most 8 a tick
                    while bt.time + 1e-9 >= w.borrow().next && { let g = guard; guard += 1; g < 8 } {
                        { let mut x = w.borrow_mut(); x.next += x.interval; }
                        wheel_pulse(bt, c.unit, &w);
                    }
                })),
                on_end: Some(Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| { *w3.borrow_mut() = None; })),
                ..Default::default() };
        }
        SkillSpec { id: Some(id.into()), kind: Some("instant".into()), ..Default::default() }
    });
    Kit {
        skill,
        // 初出荒野: ATK +atk at her first deployment of the battle, for that deployment
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            let atk = num(t0.get("atk"), 0.0);
            if !(atk > 0.0) { return; }
            bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(unit) || crate::jsv::truthy(b2.units[unit].mem.get("bdhkgtDeployed")) { return; }
                b2.units[unit].mem.insert("bdhkgtDeployed".into(), true.into());
                let mut bs = BuffSpec::new(FIRST_DEPLOY); bs.mods = Some(vec![("atkPct".into(), atk)]); bs.visible = true;
                b2.add_buff(unit, bs);
            }), 0.0, Owner::Unit(unit), false);
        })],
        // ART-Y: her attacks ignore def_penetrate_fixed DEF
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if pen > 0.0 {
                on_hit_by(bt, unit, Rc::new(move |_b2: &mut Battle, c: &mut Ctx| {
                    if let Some(d) = &c.info { let mut d = d.borrow_mut(); if d.is_attack { d.def_ignore_flat += pen; } }
                }), 0.0);
            }
        })),
        ..Default::default()
    }
}

// ------------------------------------------------------------------------------------------------ 截云, upstream dev
// SH_DEV_FIXES=jieyun: upstream dev's ver-bdhkgt.js (round 96 11ccc306, unchanged since; origin/dev 8772b8fc). What it
// changes against the kit above (0.4.1 / our 1c23305f, the switch-off behaviour):
// - S2 掷旧尘's wheel ([ASSUMED] upstream: no travel-speed key) lands at once on the farthest tile of her current attack
//   range along her facing (one tile ahead when the range is empty) — not on the 3rd tile ahead after an 11 tiles/s
//   flight — and pulses from the cast (`every`, immediate), its ATK read once per pulse, tags ['skill']; it stops when she
//   is not up, the skill is not running S2 or projectile_delay_time has passed;
// - ART-Y's def_penetrate_fixed is a persistent stat buff `bdhkgt:pierce` (defIgnoreFlat on every hit of hers, the wheel
//   included), not a rider on her attacks;
// - 初出荒野's ATK buff `bdhkgt:first` skips a 【移动】 deploy, installed with the kit, not as a talent.
// S1 探前路 (the training default) is the same.

/// ver-bdhkgt.js wheelTile(unit)
fn wheel_tile_dev(b: &Battle, unit: UId) -> (i32, i32) {
    let x = &b.units[unit];
    let (fr, fc) = crate::game::rotate_offset(0, 1, x.dir);
    let mut best: Option<(i32, i32)> = None;
    let mut best_along = 0;
    for &k in &x.range_keys {
        let (r, c) = (k.div_euclid(crate::sim::COLS), k.rem_euclid(crate::sim::COLS));
        let along = (r - x.tile_r) * fr + (c - x.tile_c) * fc;
        if along > best_along { best_along = along; best = Some((r, c)); }
    }
    best.unwrap_or((x.tile_r + fr, x.tile_c + fc))
}

fn bdhkgt_dev(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let tb = trait_bb(&chess);
    let t0 = talent_bb(&chess, 0);
    let skill = kit_skill(b, u, |id, rec, sbb| {
        if id == BDHKGT_S1 {
            return SkillSpec { id: Some(id.into()), kind: Some("duration".into()), duration: pos_dur(rec),
                mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0)), ("aspd".into(), num(sbb.get("attack_speed"), 0.0))]), ..Default::default() };
        }
        if id == BDHKGT_S2 {
            let life = num(sbb.get("projectile_delay_time"), num(rec.and_then(|r| r.get("duration")), f64::NAN));
            let radius = num(sbb.get("projectile_range"), 1.3);
            let iv = crate::jsmath::max(0.05, num(sbb.get("interval"), 1.0));
            let scale = num(sbb.get("atk_scale"), 1.0);
            let slow = num(sbb.get("move_speed"), 0.0).abs();
            let slow_dur = num(sbb.get("slow_down_duration"), 1.0);
            return SkillSpec { id: Some(id.into()), kind: Some("duration".into()), duration: pos_dur(rec),
                attack: Some(ProfileOv { no_attack: Some(true), ..Default::default() }),
                on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                    let unit = c.unit;
                    let (r, cc) = wheel_tile_dev(bt, unit);
                    let (x, y) = (cc as f64, r as f64);
                    let born = bt.time;
                    bt.every(iv, Rc::new(move |b2: &mut Battle, sc: &crate::sim::hooks::SchedRef| {
                        let on = up(b2, unit) && b2.units[unit].skill.as_ref().map(|s| s.active && s.id == BDHKGT_S2).unwrap_or(false);
                        if !on || b2.time > born + life + 1e-9 { sc.borrow_mut().cancelled = true; return; }
                        let amount = b2.units[unit].s().atk * scale;
                        for e in b2.foes_in_radius(x, y, radius, true) {
                            if !b2.units[e].alive { continue; }
                            b2.deal_damage_req(Some(unit), Some(unit), e, DmgOpts { amount, typ: "phys".into(), is_skill: true, tags: vec!["skill".into()], ..Default::default() }, None);
                            if slow > 0.0 && b2.units[e].alive { b2.apply_status(e, "slow", StatusOpts { value: Some(slow), duration: Some(slow_dur), source: Some(unit), ..Default::default() }); }
                        }
                    }), Owner::Unit(unit), true);
                })),
                ..Default::default() };
        }
        SkillSpec { id: Some(id.into()), kind: Some("instant".into()), ..Default::default() }
    });
    let pen = tb.get("def_penetrate_fixed").filter(|v| !v.is_null()).map(|v| num(Some(v), 0.0));
    let atk = num(t0.get("atk"), 0.0);
    Kit {
        skill,
        talents: vec![],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if let Some(p) = pen { super::stat_buff(bt, unit, "bdhkgt:pierce", vec![("defIgnoreFlat".into(), p)]); }
            if !(atk > 0.0) { return; }
            bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let moved = c.extra.get("move").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false);
                if c.unit != Some(unit) || moved || crate::jsv::truthy(b2.units[unit].mem.get("bdhkgtFirst")) { return; }
                b2.units[unit].mem.insert("bdhkgtFirst".into(), true.into());
                let mut bs = BuffSpec::new("bdhkgt:first"); bs.mods = Some(vec![("atkPct".into(), atk)]); bs.tags = vec!["talent".into()];
                b2.add_buff(unit, bs);
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}
