//! kits/ops/chess_char_6_19-blkkgt.js — 锏 (char_4116_blkkgt), tier 6: S3 归于宁静 (multi-slash with pulls, finisher),
//! “天生的武者” (a chance of ×atk_scale + 战栗), 活着的传奇 (+ATK, 战栗 on first entering the range, DEF penetration on a
//! 战栗 target), module “过往的注脚”. S1 / S2 are todo.
use super::chess3::{live, t6_pub};
use super::{num, select_spec};
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::queries::TargetRule;
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::{json, Value};
use std::rc::Rc;

fn any_rule() -> TargetRule { TargetRule { can_hit_fly: true, ..Default::default() } }

pub fn blkkgt(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let sid = super::selected_skill_id(b, u);
    if sid.as_deref() == Some("skchr_blkkgt_1") || sid.as_deref() == Some("skchr_blkkgt_2") { todo!("blkkgt skill {:?}", sid); }
    let bb = Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let (t0, t1, tb) = (t6_pub(b, u, 0), t6_pub(b, u, 1), Value::Object(d.trait_bb.clone()));
    let slashes = crate::jsmath::max(1.0, super::text_count(&d.skill.as_ref().map(|s| s.description.clone()).unwrap_or_default(), "总计", "次", 10.0));
    let iv = crate::jsmath::max(0.05, num(bb.get("d_hit_interval"), 0.3));
    let pull_iv = crate::jsmath::max(0.1, num(bb.get("p_hit_interval"), 1.0));
    let max_t = crate::jsmath::max(1.0, num(bb.get("max_target"), 1.0).floor()) as usize;
    let skill_grid = d.skill.as_ref().and_then(|s| s.range_grid.clone()).filter(|g| !g.is_empty());
    // the skill range: her range while S3 runs (also for the finisher: onEnd runs before the skill's range goes)
    let victims = move |bt: &mut Battle, unit: UId| -> Vec<UId> {
        let keys = bt.units[unit].range_keys.clone();
        let mut r = bt.units[unit].profile.as_ref().map(|p| p.rule()).unwrap_or_default(); r.can_hit_fly = true; r.ground_only = false;
        let mut c = bt.enemies_in_keys(&keys, Some(unit), Some(r));
        bt.sort_enemy_targets(unit, &mut c, None);
        c.truncate(max_t);
        c
    };
    let slash = Rc::new(move |bt: &mut Battle, unit: UId, scale: f64| {
        for e in victims(bt, unit) { let atk = bt.units[unit].s().atk; bt.deal_damage(Some(unit), e, DmgOpts { amount: atk * scale, typ: "phys".into(), is_skill: true, tags: vec!["skill".into(), "slash".into()], ..Default::default() }); }
    });
    let pull = Rc::new(|bt: &mut Battle, unit: UId, force: f64, last: bool| {
        let keys = bt.units[unit].range_keys.clone();
        for e in bt.enemies_in_keys(&keys, Some(unit), Some(any_rule())) {
            if last { if !bt.units[e].alive { continue; } let to = (bt.units[unit].x, bt.units[unit].y); let c = if bt.units[unit].side == Side::Ally { Some(unit) } else { None }; bt.pull(e, force, to, c, crate::sim::displacement::PULL_STOP_RADIUS); }
            else { bt.pull_to_front(e, unit, force); }
        }
    });
    let (pen_flat, legend_atk, legend_tremble) = (num(tb.get("def_penetrate_fixed"), 0.0), num(t1.get("atk"), 0.0), num(t1.get("not_combat"), 0.0));
    let install: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| {
        if pen_flat > 0.0 || legend_atk != 0.0 { let mut bs = BuffSpec::new("blkkgt:contract"); bs.mods = Some(vec![("defIgnoreFlat".into(), pen_flat), ("atkPct".into(), legend_atk)]); bs.persist = true; bs.allow_dead = true; bt.add_buff(unit, bs); }
        // S3 slashes: 晕眩免疫, 冻结免疫
        bt.on("beforeStatus", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.target == Some(unit) && b2.units[unit].mem.get("dgb").map(|x| x.is_object()).unwrap_or(false) && (c.status.as_deref() == Some("stun") || c.status.as_deref() == Some("freeze")) { c.cancel = true; }
        }), 0.0, Owner::Unit(unit), false);
        if legend_tremble > 0.0 {
            let seen = Rc::new(std::cell::RefCell::new(Vec::<UId>::new()));
            bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                if !live(b2, unit) { return; }
                let keys = b2.units[unit].range_keys.clone();
                for e in b2.enemies_in_keys(&keys, Some(unit), Some(any_rule())) {
                    if b2.units[e].is_flying() || seen.borrow().contains(&e) { continue; }
                    seen.borrow_mut().push(e);
                    b2.apply_status(e, "tremble", StatusOpts { duration: Some(legend_tremble), source: Some(unit), ..Default::default() });
                }
            }), 0.0, Owner::Unit(unit), false);
        }
    });
    let (d_scale, p_force, e_end, e_force) = (num(bb.get("d_atk_scale"), 1.0), num(bb.get("p_force"), 0.0), num(bb.get("e_atk_scale_end"), 1.0), num(bb.get("e_force"), 0.0));
    let (sl1, sl2, sl3, pl1, pl2) = (slash.clone(), slash.clone(), slash.clone(), pull.clone(), pull.clone());
    // S3's cast condition (12-20 castIf): an enemy (air too) of the range the slashes will take — the skill range with her
    // 攻击距离 bonus, her own range for a record with no skill range
    let sg = skill_grid.clone();
    let s3_ready = Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| -> bool {
        let unit = c.unit;
        let keys = match &sg { Some(g) => { let (r, cc, d, e) = { let x = &mut bt.units[unit]; (x.tile_r, x.tile_c, x.dir, x.s().range_extend) }; crate::sim::queries::absolute_range_keys(g, r, cc, d, e) }, None => bt.units[unit].range_keys.clone() };
        let mut r = bt.units[unit].profile.as_ref().map(|p| p.rule()).unwrap_or_default(); r.can_hit_fly = true; r.ground_only = false;
        !bt.enemies_in_keys(&keys, Some(unit), Some(r)).is_empty()
    });
    let skill = SkillSpec {
        cast_if: Some(s3_ready),
        kind: Some("duration".into()), duration: Some(slashes * iv),
        targeting: skill_grid.map(|g| Targeting { range_grid: Some(g), ..Default::default() }),
        attack: Some(ProfileOv { no_attack: Some(true), ..Default::default() }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            bt.units[unit].mem.insert("dgb".into(), json!({ "n": 1, "acc": 0, "pacc": 0 }));
            let mut bs = BuffSpec::new("blkkgt:slashes"); bs.duration = Some(slashes * iv + 1.0); bs.flags = Some(Flags::of(&["invulnerable"])); bs.visible = true; bs.source = Some(unit); bt.add_buff(unit, bs);
            sl1(bt, unit, d_scale);
        })),
        on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let m = match bt.units[unit].mem.get("dgb").filter(|x| x.is_object()).cloned() { Some(m) => m, None => return };
            let (mut n, mut acc, mut pacc) = (m["n"].as_f64().unwrap(), m["acc"].as_f64().unwrap() + c.dt, m["pacc"].as_f64().unwrap() + c.dt);
            let save = |bt: &mut Battle, n: f64, acc: f64, pacc: f64| { if bt.units[unit].mem.get("dgb").map(|x| x.is_object()).unwrap_or(false) { bt.units[unit].mem.insert("dgb".into(), json!({ "n": n, "acc": acc, "pacc": pacc })); } };
            save(bt, n, acc, pacc);
            while acc + 1e-9 >= iv && n < slashes { acc -= iv; n += 1.0; save(bt, n, acc, pacc); sl2(bt, unit, d_scale); }
            if pacc + 1e-9 >= pull_iv { pacc -= pull_iv; save(bt, n, acc, pacc); pl1(bt, unit, p_force, false); }
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            bt.units[unit].mem.insert("dgb".into(), Value::Null);
            bt.remove_buff_key(unit, "blkkgt:slashes");
            if c.reason == "death" || !bt.units[unit].alive { return; }
            bt.units[unit].mem.insert("dgbFinale".into(), json!(true));
            sl3(bt, unit, e_end);
            bt.units[unit].mem.insert("dgbFinale".into(), json!(false));
            pl2(bt, unit, e_force, true);
        })),
        ..Default::default()
    };
    let (prob, sc, tr, pen, skill_mul) = (num(t0.get("prob"), 0.0), num(t0.get("atk_scale"), 1.0), num(t0.get("not_combat"), 0.0), num(t1.get("def_penetrate"), 0.0), num(tb.get("damage_scale"), 1.0));
    let sprob = num(bb.get("prob"), prob);
    let talent: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| {
        bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            let (t, dm) = match (c.target, &c.info) { (Some(t), Some(d)) => (t, d.clone()), _ => return };
            if c.source != Some(unit) || b2.units[t].side != Side::Enemy || dm.borrow().typ == "element" { return; }
            if pen > 0.0 && b2.units[t].find_buff("tremble").is_some() { dm.borrow_mut().def_ignore_pct += pen; }
            let active = b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) || crate::jsv::truthy(b2.units[unit].mem.get("dgbFinale"));
            let p = if active { sprob } else { prob };
            if p > 0.0 && (p >= 1.0 || b2.rng.next() < p) {
                dm.borrow_mut().amount *= sc;
                if tr > 0.0 && b2.units[t].alive { b2.apply_status(t, "tremble", StatusOpts { duration: Some(tr), source: Some(unit), ..Default::default() }); }
            }
            if skill_mul > 1.0 && dm.borrow().is_skill { dm.borrow_mut().mul *= skill_mul; }
        }), 0.0, Owner::Unit(unit), false);
    });
    Kit { skill: select_spec(b, u, Some(skill), vec![]), talents: vec![talent], install: Some(install), trait_: None, generic: false, from_tokens: false }
}
