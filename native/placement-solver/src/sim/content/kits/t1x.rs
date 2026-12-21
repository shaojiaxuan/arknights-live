//! Small chess-id kits: 1_13 podego (波登可), 1_19 wildmn (野鬃), 2_07 ghost (幽灵鲨), 2_08 bubble (泡泡), 4_11 cathy (凯瑟琳).
use super::{enemies_in_grid, install_aura, num, on_hit_by, rec_bb, select_spec, skill_rec, stat_buff, talent_bb, toggle_buff, trait_bb, up, module_bb};
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::displacement::PushOpts;
use crate::sim::hooks::{Ctx, HookRef, Owner, SchedRef};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn sel_bb(b: &Battle, u: UId) -> Value { Value::Object(b.units[u].def.op().skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default()) }
fn dur(mods: Mods) -> SkillSpec { SkillSpec { kind: Some("duration".into()), mods: Some(mods), ..Default::default() } }

/// tier1.js spTimeBonus(battle, unit, perSec, cond)
pub fn sp_time_bonus(b: &mut Battle, unit: UId, per_sec: f64, cond: Rc<dyn Fn(&mut Battle) -> bool>) {
    if !(per_sec > 0.0) { return; }
    b.on("spGain", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        if c.unit == Some(unit) && c.reason.as_deref() == Some("time") && cond(bt) { c.amount += per_sec * bt.dt; }
    }), 0.0, Owner::Unit(unit), false);
}
/// tier1.js enemyInRange(battle, unit)
pub fn enemy_in_range(b: &mut Battle, unit: UId) -> bool {
    let keys = b.units[unit].range_keys.clone();
    !b.enemies_in_keys(&keys, Some(unit), Some(crate::sim::queries::TargetRule { can_hit_fly: true, ..Default::default() })).is_empty()
}
/// tier1.js makeZone(battle, caster, { interval, onPulse, onEnd }): onPulse now and every `interval` s, round(duration / interval) times
pub fn make_zone(b: &mut Battle, duration: f64, interval: f64, on_pulse: Rc<dyn Fn(&mut Battle)>) -> SchedRef {
    let total = crate::jsmath::max(1.0, crate::jsmath::round(duration / interval));
    let n = Rc::new(Cell::new(0.0));
    b.every(interval, Rc::new(move |bt: &mut Battle, sc: &SchedRef| {
        on_pulse(bt);
        n.set(n.get() + 1.0);
        if n.get() >= total { sc.borrow_mut().cancelled = true; }
    }), Owner::None, true)
}
/// tier1.js byEnemyDamage(ctx)
pub fn by_enemy_damage(b: &Battle, ev: &crate::sim::attack::ObserveEvent) -> bool {
    let src = match ev.source { Some(s) => s, None => return false };
    let d = ev.dmg.borrow();
    b.units[src].side == Side::Enemy && !d.sourceless && ev.typ != "element" && !d.tags.iter().any(|t| t == "hpLoss")
}
/// tier2.js onDefaultSkill(chess)
pub fn on_default_skill(chess: &Value) -> bool {
    let d = chess.get("skills").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|s| crate::jsv::truthy(s.get("isDefault"))).cloned());
    let sel = chess.get("skill").filter(|x| !x.is_null());
    match (d, sel) { (None, _) | (_, None) => true, (Some(d), Some(s)) => d.get("skillId") == s.get("skillId") }
}

/// 1_13 波登可: 孢子扩散 spore cloud (alt S1 花香疗法 heal), 园丁 aura on 【辅助】, module SP/s with an enemy in range
pub fn podego(b: &mut Battle, u: UId) -> Kit {
    const SPORE_RADIUS: f64 = 0.9;
    const S1: &str = "skchr_podego_1";
    let chess = b.units[u].def.op().raw.clone();
    let bb = sel_bb(b, u);
    let t = talent_bb(&chess, 0);
    let sp_bonus = num(module_bb(&chess).get("sp_recovery_per_sec"), 0.0);
    let dur_s = num(bb.get("projectile_delay_time"), 5.0);
    let scale = num(bb.get("atk_scale"), 0.0);
    let s1 = SkillSpec { kind: Some("duration".into()), heal: Some(true), mods: Some(vec![("atkPct".into(), num(rec_bb(skill_rec(&chess, S1).as_ref()).get("atk"), 0.0))]),
        attack: Some(ProfileOv { dmg_type: Some("heal".into()), heal: Some(Some(crate::sim::professions::Heal { mode: "single".into(), ..Default::default() })), ..Default::default() }), ..Default::default() };
    let sk = SkillSpec {
        kind: Some("instant".into()),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let tgt = enemies_in_grid(bt, unit, None, 1, None, true, false).first().copied();
            let (r, cc) = bt.units[unit].dir.vec();
            let (x, y) = match tgt { Some(t) => (bt.units[t].x, bt.units[t].y), None => (bt.units[unit].x + cc as f64, bt.units[unit].y + r as f64) };
            let atk = bt.units[unit].s().atk;
            make_zone(bt, dur_s, 1.0, Rc::new(move |b2: &mut Battle| {
                for e in b2.foes_in_radius(x, y, SPORE_RADIUS, false) {
                    if b2.units[e].s().flags.has("untargetable") { continue; }
                    b2.apply_status(e, "sluggish", StatusOpts { duration: Some(1.05), source: Some(unit), ..Default::default() });
                    b2.apply_status(e, "silence", StatusOpts { duration: Some(1.05), source: Some(unit), ..Default::default() });
                    b2.deal_damage(Some(unit), e, DmgOpts { amount: atk * scale, typ: "arts".into(), is_skill: true, can_dodge: Some(false), tags: vec!["dot".into(), "zone".into()], ..Default::default() });
                }
            }));
        })),
        ..Default::default()
    };
    let skill = select_spec(b, u, Some(sk), vec![(S1, s1)]);
    let v = num(t.get("atk"), 0.0);
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if bt.units[unit].skill.as_ref().map(|s| s.id.as_str()) != Some(S1) { return; }
            bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                if !up(b2, unit) || !b2.units[unit].can_act() { return; }
                let ok = match b2.units[unit].skill.as_ref() { Some(s) => s.ready() && !s.active, None => false };
                if !ok || b2.skill_op_cooling(unit) || b2.units[unit].s().flags.has("silence") { return; }
                let keys = b2.units[unit].base_range_keys.clone().unwrap_or_else(|| b2.units[unit].range_keys.clone());
                if !b2.injured_allies_in_keys(&keys, unit, false).is_empty() { b2.skill_activate(unit, "DEFAULT", false); }
            }), 0.0, Owner::Unit(unit), false);
        })),
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            if v != 0.0 {
                install_aura(bt, unit, "talent:podego", v, 0.5, Rc::new(|b2: &mut Battle, a: UId| b2.units[a].kind == Kind::Op && b2.units[a].def.op().profession == "SUPPORT"), vec![("atkPct".into(), v)]);
            }
            sp_time_bonus(bt, unit, sp_bonus, Rc::new(move |b2: &mut Battle| enemy_in_range(b2, unit)));
        })],
        ..Default::default()
    }
}

/// 1_19 野鬃: 夹枪冲锋 directional push on hit, 一致向前 DP cut for undeployed 【近卫】, alt S1 骑枪刺击 (on deploy)
pub fn wildmn(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let bb = sel_bb(b, u);
    let t = talent_bb(&chess, 0);
    let force = num(bb.get("attack@force"), 1.0);
    let r1 = skill_rec(&chess, "skchr_wildmn_1");
    let s1 = SkillSpec { kind: Some("duration".into()), activate_on_deploy: true, duration: Some(num(r1.as_ref().and_then(|r| r.get("duration")), 0.0)), sp_cost: Some(0.0),
        sp_type: Some("none".into()), trigger_rule: Some("NEVER".into()), mods: Some(vec![("aspd".into(), num(rec_bb(r1.as_ref()).get("attack_speed"), 0.0))]), ..Default::default() };
    let grid = b.units[u].def.op().skill.as_ref().and_then(|s| s.range_grid.clone());
    let mut sk = dur(vec![("atkPct".into(), num(bb.get("atk"), 0.0))]);
    sk.targeting = Some(Targeting { range_grid: grid, ..Default::default() });
    sk.attack = Some(ProfileOv { on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
        let (unit, t) = match c.target { Some(t) => (c.unit, t), None => return };
        if !bt.units[t].alive || bt.units[t].side != Side::Enemy { return; }
        let (r, cc) = bt.units[unit].dir.vec();
        let (dx, dy) = (cc as f64, r as f64);
        let behind = (bt.units[t].x - bt.units[unit].x) * dx + (bt.units[t].y - bt.units[unit].y) * dy < 0.0;
        bt.push(t, force, PushOpts { from: Some(unit), dir: Some((dx, dy)), effect: behind, ..Default::default() });
    })), ..Default::default() });
    let skill = select_spec(b, u, Some(sk), vec![("skchr_wildmn_1", s1)]);
    let (cut, cap, every) = (num(t.get("value"), -1.0).abs(), num(t.get("max_stack_cnt"), 1.0), num(t.get("flag"), 0.0) == 1.0);
    Kit {
        skill,
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            let deploys = Rc::new(Cell::new(0u32));
            bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let w = match c.unit { Some(w) => w, None => return };
                let cut_of = |b3: &Battle, a: UId| b3.units[a].mem.get("wildmnCut").and_then(|x| x.as_f64());
                if w == unit {
                    deploys.set(deploys.get() + 1);
                    if !every && deploys.get() > 1 { return; }
                    for a in b2.ally_units.clone() {
                        let x = &b2.units[a];
                        if a == unit || x.kind != Kind::Op || x.owner_id != b2.units[unit].owner_id || x.alive || x.removed || x.def.op().profession != "WARRIOR" { continue; }
                        let done = cut_of(b2, a).unwrap_or(0.0);
                        let d = crate::jsmath::min(crate::jsmath::min(cut, cap - done), b2.units[a].base.cost);
                        if d > 0.0 { b2.units[a].base.cost -= d; b2.units[a].mem.insert("wildmnCut".into(), json!(done + d)); }
                    }
                } else if cut_of(b2, w).map(|x| x > 0.0).unwrap_or(false) {
                    let v = cut_of(b2, w).unwrap();
                    b2.units[w].base.cost += v;
                    b2.units[w].mem.insert("wildmnCut".into(), json!(0));
                }
            }), 0.0, Owner::Unit(unit), false);
        })],
        ..Default::default()
    }
}

/// 2_07 幽灵鲨: 肉斩骨断 (undying while active, stun after), talent HP / regen, module ATK vs blocked
pub fn ghost(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let bb = sel_bb(b, u);
    let t = talent_bb(&chess, 0);
    let tb = trait_bb(&chess);
    let stun = num(bb.get("stun"), 0.0);
    let undying: Rc<RefCell<Option<HookRef>>> = Rc::new(RefCell::new(None));
    let mut sk = dur(vec![("atkPct".into(), num(bb.get("atk"), 0.0))]);
    { let h = undying.clone();
      sk.on_start = Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
        let unit = c.unit;
        if let Some(old) = h.borrow_mut().take() { bt.off_handle(&old); }
        let hr = bt.on("fatal", Rc::new(move |b2: &mut Battle, c2: &mut Ctx| {
            if c2.unit == Some(unit) && b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) { c2.extra.insert("prevented".into(), json!(true)); }
        }), 10.0, Owner::Unit(unit), false);
        *h.borrow_mut() = Some(hr);
      })); }
    { let h = undying.clone();
      sk.on_end = Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
        let unit = c.unit;
        if let Some(old) = h.borrow_mut().take() { bt.off_handle(&old); }
        if c.reason != "death" && bt.units[unit].alive && stun > 0.0 { bt.apply_status(unit, "stun", StatusOpts { duration: Some(stun), source: Some(unit), ..Default::default() }); }
      })); }
    let alt = dur(vec![("atkPct".into(), num(bb.get("atk"), 0.0))]);
    // 肉斩骨断 stays reachable when it is no longer the chess default (规程 selects 攻击力强化·γ型)
    let skill = select_spec(b, u, Some(sk.clone()), vec![("skchr_ghost_2", sk), ("skcom_atk_up[3]", alt)]);
    let (hp, regen, sc) = (num(t.get("max_hp"), 0.0), num(t.get("hp_recovery_per_sec_by_max_hp_ratio"), 0.0), num(tb.get("atk_scale"), 1.0));
    Kit {
        skill,
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            stat_buff(bt, unit, "talent:ghost", vec![("hpPct".into(), hp), ("hpRegenRatio".into(), regen)]);
            if sc != 1.0 {
                on_hit_by(bt, unit, Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let d = c.info.clone().unwrap(); let t = c.target.unwrap();
                    if d.borrow().is_attack && b2.units[t].blocked_by.is_some() { d.borrow_mut().amount *= sc; }
                }), 0.0);
            }
        })],
        ..Default::default()
    }
}

/// 2_08 泡泡: “挨打” (no attack, counter DEF × scale on enemy damage), 尖刺盾 ATK down on its source, module DEF while blocking
pub fn bubble(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let bb = sel_bb(b, u);
    let t = talent_bb(&chess, 0);
    let tb = trait_bb(&chess);
    let s2 = on_default_skill(&chess);
    let scale = num(bb.get("atk_scale"), 0.0);
    let mut sk = dur(vec![("defPct".into(), num(bb.get("def"), 0.0)), ("taunt".into(), num(bb.get("taunt_level"), 0.0))]);
    sk.attack = Some(ProfileOv { no_attack: Some(true), ..Default::default() });
    sk.on_start = Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
        let unit = c.unit;
        let mut bs = BuffSpec::new("bubble:counter"); bs.tags = vec!["skill".into()];
        bs.observe_fn = Some(Rc::new(move |b2: &mut Battle, ev: &crate::sim::attack::ObserveEvent| {
            if !s2 || !b2.units[unit].alive || !by_enemy_damage(b2, ev) { return; }
            let src = ev.source.unwrap();
            if !b2.units[src].alive { return; }
            let def = b2.units[unit].s().def;
            b2.deal_damage(Some(unit), src, DmgOpts { amount: def * scale, typ: "phys".into(), is_skill: true, can_dodge: Some(false), ignore_select: true, tags: vec!["counter".into()], ..Default::default() });
        }));
        bt.add_buff(unit, bs);
    }));
    sk.on_end = Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| { bt.remove_buff_key(c.unit, "bubble:counter"); }));
    let alt = dur(vec![("defPct".into(), num(bb.get("def"), 0.0))]);
    let skill = select_spec(b, u, Some(sk), vec![("skcom_def_up[2]", alt)]);
    let (tatk, tdur, gdef) = (num(t.get("atk"), 0.0), num(t.get("duration"), 5.0), num(tb.get("def"), 0.0));
    Kit {
        skill,
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            let mut bs = BuffSpec::new("bubble:spikeObserver"); bs.persist = true; bs.allow_dead = true;
            bs.observe_fn = Some(Rc::new(move |b2: &mut Battle, ev: &crate::sim::attack::ObserveEvent| {
                if !by_enemy_damage(b2, ev) || !b2.units[unit].alive { return; }
                let src = ev.source.unwrap();
                let rule = b2.units[unit].profile.as_ref().map(|p| p.rule());
                if tatk < 0.0 && b2.can_target_enemy(Some(unit), src, rule) {
                    let mut s = BuffSpec::new("bubble:spike"); s.duration = Some(tdur); s.mods = Some(vec![("atkPct".into(), tatk)]); s.refresh = Some(Refresh::Extend); s.source = Some(unit);
                    b2.add_buff(src, s);
                }
            }));
            bt.add_buff(unit, bs);
            if gdef != 0.0 { toggle_buff(bt, unit, "bubble:guard", Rc::new(|b2: &mut Battle, x: UId| !b2.units[x].blocking.is_empty()), vec![("defPct".into(), gdef)]); }
        })],
        ..Default::default()
    }
}

/// 4_11 凯瑟琳: S2 战火淬炼 (no attack, HP / DEF up; the device shields are the token kit's), alt S1 岁月锻打 forge aura
pub fn cathy(b: &mut Battle, u: UId) -> Kit {
    const AURA: f64 = 0.2; const AURA_DUR: f64 = 0.25;
    let bb = sel_bb(b, u);
    let (a1, d1) = (num(bb.get("s1_atk"), 0.0), num(bb.get("s1_def"), 0.0));
    let forge: Rc<RefCell<Option<SchedRef>>> = Rc::new(RefCell::new(None));
    let s1 = SkillSpec { kind: Some("passive".into()), mods: Some(vec![("atkPct".into(), a1), ("defPct".into(), d1)]),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            if let Some(old) = forge.borrow_mut().take() { old.borrow_mut().cancelled = true; }
            let key = format!("cathy:forge:{}", bt.units[unit].id);
            let h = bt.every(AURA, Rc::new(move |b2: &mut Battle, _s: &SchedRef| {
                if !(b2.units[unit].alive && b2.units[unit].deployed) { return; }
                let owner = b2.units[unit].owner_id.clone();
                let list: Vec<UId> = b2.ally_units.iter().copied().filter(|&a| { let x = &b2.units[a]; x.alive && x.deployed && x.kind != Kind::Device && (owner.is_none() || x.owner_id == owner) }).collect();
                for a in list {
                    if a == unit || b2.units[a].kind != Kind::Op || b2.units[a].find_buff("cathy:shield").is_none() { continue; }
                    let mut bs = BuffSpec::new(&key); bs.mods = Some(vec![("atkPct".into(), a1), ("defPct".into(), d1)]); bs.duration = Some(AURA_DUR);
                    b2.add_buff(a, bs);
                }
            }), Owner::Unit(unit), false);
            *forge.borrow_mut() = Some(h);
        })), ..Default::default() };
    let mut sk = dur(vec![("hpPct".into(), num(bb.get("max_hp"), 0.0)), ("defPct".into(), num(bb.get("def"), 0.0))]);
    sk.attack = Some(ProfileOv { no_attack: Some(true), ..Default::default() });
    let skill = select_spec(b, u, Some(sk), vec![("skchr_cathy_1", s1)]);
    Kit { skill, ..Default::default() }
}
