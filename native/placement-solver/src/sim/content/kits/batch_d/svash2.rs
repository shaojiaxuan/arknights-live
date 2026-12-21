//! kits/ops/chess_char_5_14-svash2.js — 凛御银灰 (char_1045_svash2), tier 5: S1 周旋的谋略 / S3 变革已至 (`skills`), the
//! kit's own charges `skill` (the S2 slash — never the selected spec on this data: S2 is not his default skill, so it
//! runs the generic spec, content/generic.rs), T1 开放性开局, T2 雪境先驱, the 风雪之眼 cost, the waiting-area effects on
//! (re)deployment, S3's content trigger range + line hits, and the CSR-X first-deployment cut.
use super::*;
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::queries::{absolute_range_keys, TargetRule};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting, TrigEntry};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use serde_json::{json, Value};
use std::rc::Rc;

const AURA_IV: f64 = 0.25;
const AURA_DUR: f64 = 0.5;
const PREF: [&str; 3] = ["WARRIOR", "CASTER", "SNIPER"];
const S1: &str = "skchr_svash2_1";
const S3: &str = "skchr_svash2_3";

fn memf(b: &Battle, u: UId, k: &str) -> Option<f64> { b.units[u].mem.get(k).and_then(|x| x.as_f64()).filter(|x| x.is_finite()) }
fn setf(b: &mut Battle, u: UId, k: &str, v: f64) { b.units[u].mem.insert(k.into(), json!(v)); }
/// tier5 num(a.mem.k): a finite number, else 0
fn num0(b: &Battle, u: UId, k: &str) -> f64 { memf(b, u, k).unwrap_or(0.0) }
/// mem.svashCostBase (null / absent ⇒ None)
fn cost_base(b: &Battle, u: UId) -> Option<f64> { b.units[u].mem.get("svashCostBase").filter(|x| !x.is_null()).map(|x| x.as_f64().unwrap_or(f64::NAN)) }
fn profession_pref(b: &Battle, a: UId) -> bool { PREF.contains(&b.units[a].def.op().profession.as_str()) }

/// waitingArea(battle, unit): the knocked-out ops of his player split around the eye cost, and the one nearest to the eye
struct Waiting { waiting: Vec<UId>, left: Vec<UId>, pick: Option<UId> }
fn waiting_area(b: &Battle, unit: UId) -> Waiting {
    let eye = num0(b, unit, "eyeCost");
    let oid = b.units[unit].owner_id.clone();
    let waiting: Vec<UId> = b.ally_units.iter().copied().filter(|&a| { let x = &b.units[a]; x.kind == Kind::Op && a != unit && x.owner_id == oid && !x.alive && !x.removed }).collect();
    let cmp = |x: f64, y: f64| crate::sim::queries::js_chain(&[x, y]);
    let mut right: Vec<UId> = waiting.iter().copied().filter(|&a| b.units[a].base.cost >= eye).collect();
    right.sort_by(|&x, &y| cmp(b.units[x].base.cost - b.units[y].base.cost, b.units[x].id as f64 - b.units[y].id as f64));
    let mut left: Vec<UId> = waiting.iter().copied().filter(|&a| b.units[a].base.cost < eye).collect();
    left.sort_by(|&x, &y| cmp(b.units[y].base.cost - b.units[x].base.cost, b.units[x].id as f64 - b.units[y].id as f64));
    let pick = right.iter().copied().find(|&a| profession_pref(b, a)).or(right.first().copied()).or(left.first().copied());
    Waiting { waiting, left, pick }
}
/// cutCost(a, v)
fn cut_cost(b: &mut Battle, a: Option<UId>, v: f64) {
    let a = match a { Some(a) if v > 0.0 => a, _ => return };
    if cost_base(b, a).is_none() { let c = b.units[a].base.cost; setf(b, a, "svashCostBase", c); }
    b.units[a].base.cost = crate::jsmath::max(0.0, b.units[a].base.cost - v);
}
/// tier5 enemiesInGrid(battle, unit, grid, n, { ignoreStealth: true })
fn enemies_in_grid_ignore_stealth(b: &mut Battle, unit: UId, grid: &[(f64, f64)], n: usize) -> Vec<UId> {
    let keys = absolute_range_keys(grid, b.units[unit].tile_r, b.units[unit].tile_c, b.units[unit].dir, 0.0);
    let es = b.enemies.clone();
    let mut list: Vec<UId> = vec![];
    for e in es {
        { let x = &b.units[e]; if !x.alive || x.hidden || !x.deployed { continue; } }
        if b.units[e].s().flags.has("untargetable") { continue; }
        if crate::sim::content::kits::body_in_range(b, e, &keys) { list.push(e); }
    }
    b.sort_enemy_targets(unit, &mut list, None);
    if n > 0 && list.len() > n { list.truncate(n); }
    list
}

/// chess_char_5_14_a
pub fn svash2(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let bb = sel_bb(b, u);
    let (t0, t1, tm) = (talent5(&chess, 0), talent5(&chess, 1), talent5(&chess, -1));
    let grid: Rc<Vec<(f64, f64)>> = Rc::new(skill_grid5(b, u, &chess).unwrap_or_else(|| vec![(0.0, 0.0), (0.0, 1.0)]));
    let eye_id: String = chess.get("skill").and_then(|s| s.get("overrideTokenKey")).and_then(|x| x.as_str()).map(|s| s.to_string())
        .or_else(|| talent_rec5(&chess, 0).and_then(|t| t.get("tokenKey").and_then(|x| x.as_str()).map(|s| s.to_string())))
        .unwrap_or_else(|| "token_10057_svash2_eagle2".into());
    let n = crate::jsmath::max(1.0, num5(bb.get("max_target"), 6.0)) as usize;
    let max_stacks = crate::jsmath::max(1.0, num5(bb.get("max_stack_cnt"), 2.0));
    let atk_scale = num5(bb.get("atk_scale"), 1.0);
    let cold = num5(bb.get("cold"), 0.0);
    // slash(battle, caster, atk)
    let slash: Rc<dyn Fn(&mut Battle, UId, f64)> = { let grid = grid.clone(); Rc::new(move |bt: &mut Battle, caster: UId, atk: f64| {
        for e in enemies_in_grid_ignore_stealth(bt, caster, &grid, n) {
            bt.deal_damage(Some(caster), e, DmgOpts { amount: atk * atk_scale, typ: "phys".into(), is_skill: true, tags: vec!["skill".into(), "svash2".into()], ..Default::default() });
            if !bt.units[e].alive { continue; }
            bt.apply_status(e, "cold", StatusOpts { duration: Some(cold), source: Some(caster), ..Default::default() });
            bt.apply_status(e, "reveal", StatusOpts { duration: Some(cold), source: Some(caster), ..Default::default() });
        }
    }) };

    // S1 周旋的谋略 (instant / charges, SP_FULL)
    let max_ch = { let dm = d.skill.as_ref().map(|s| s.max_charges).filter(|x| x.is_finite()); dm.unwrap_or_else(|| num5(chess.get("skill").and_then(|s| s.get("maxChargeTime")), 1.0)) };
    let (s1_dp, s1_cost, s1_shield) = (num5(bb.get("cost"), 0.0), num5(bb.get("svash2_s_1[deck].cost"), 0.0), num5(bb.get("svash2_s_1[deck].shield"), 0.0));
    let s1 = SkillSpec {
        kind: Some(if max_ch > 1.0 { "charges" } else { "instant" }.into()), trigger_rule: Some("SP_FULL".into()), trigger_grid: d.skill.as_ref().and_then(|s| s.trigger_grid.clone()),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let oid = bt.units[unit].owner_id.clone();
            bt.add_dp(oid.as_deref(), s1_dp);
            let pick = waiting_area(bt, unit).pick;
            cut_cost(bt, pick, s1_cost);
            if let Some(p) = pick { let v = bt.units[unit].s().max_hp * s1_shield; setf(bt, p, "svashShield", v); }
        })),
        ..Default::default()
    };
    // S3 变革已至 (duration)
    let s3_targeting = { let g = skill_grid5(b, u, &chess); Targeting { range_grid: g, can_hit_fly: Some(true), ..Default::default() } };
    let (bird, dmg_scale, weak) = (num5(bb.get("bird_atk_scale"), 1.0), num5(bb.get("damage_scale"), 1.0), num5(bb.get("weak[limit]"), 2.0));
    let (s3_start_dp, s3_iv, s3_dp) = (num5(bb.get("svash2_s_3[start_cost].cost"), 0.0), crate::jsmath::max(0.1, num5(bb.get("svash2_s_3[cost].interval"), 2.0)), num5(bb.get("svash2_s_3[cost].cost"), 1.0));
    let grid3 = grid.clone();
    let s3 = SkillSpec {
        kind: Some("duration".into()), targeting: Some(s3_targeting),
        attack: Some(ProfileOv {
            atk_scale: Some(bird),
            on_each_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                let t = match c.target { Some(t) if bt.units[t].alive && bt.units[t].side == Side::Enemy => t, _ => return };
                let v = dmg_scale - 1.0;
                if v > 0.0 { bt.apply_status(t, "fragile", StatusOpts { duration: Some(weak), value: Some(v), source: Some(c.unit), ..Default::default() }); }
            })),
            ..Default::default()
        }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let oid = bt.units[unit].owner_id.clone();
            bt.add_dp(oid.as_deref(), s3_start_dp);
            setf(bt, unit, "svashDpAcc", 0.0);
            setf(bt, unit, "svashReveal", AURA_IV);
            if !crate::jsv::truthy(bt.units[unit].mem.get("svashSwapped")) { // 首次开启时交换…基础部署费用
                bt.units[unit].mem.insert("svashSwapped".into(), json!(true));
                let w = waiting_area(bt, unit).waiting;
                let base_cost = |bt: &Battle, a: UId| cost_base(bt, a).unwrap_or(bt.units[a].base.cost);
                let mut by_cost = w.clone();
                by_cost.sort_by(|&x, &y| crate::sim::queries::js_chain(&[base_cost(bt, y) - base_cost(bt, x), bt.units[x].id as f64 - bt.units[y].id as f64]));
                let hi = by_cost.iter().copied().find(|&a| profession_pref(bt, a)).or(by_cost.first().copied());
                let lo = by_cost.iter().copied().filter(|&a| Some(a) != hi).last();
                if let (Some(hi), Some(lo)) = (hi, lo) {
                    if base_cost(bt, hi) != base_cost(bt, lo) {
                        let (ch, cl) = (base_cost(bt, hi), base_cost(bt, lo));
                        for (a, v) in [(hi, cl), (lo, ch)] {
                            match cost_base(bt, a) {
                                Some(cb) => { bt.units[a].base.cost = crate::jsmath::max(0.0, v - (cb - bt.units[a].base.cost)); setf(bt, a, "svashCostBase", v); }
                                None => bt.units[a].base.cost = v,
                            }
                        }
                    }
                }
            }
        })),
        on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let mut acc = num0(bt, unit, "svashDpAcc") + c.dt;
            while acc >= s3_iv - 1e-9 { acc -= s3_iv; let oid = bt.units[unit].owner_id.clone(); bt.add_dp(oid.as_deref(), s3_dp); }
            setf(bt, unit, "svashDpAcc", acc);
            let rev = num0(bt, unit, "svashReveal") + c.dt;
            setf(bt, unit, "svashReveal", rev);
            if rev < AURA_IV - 1e-9 { return; }
            setf(bt, unit, "svashReveal", 0.0);
            for e in enemies_in_grid_ignore_stealth(bt, unit, &grid3, 0) { bt.apply_status(e, "reveal", StatusOpts { duration: Some(AURA_DUR), source: Some(unit), ..Default::default() }); }
        })),
        ..Default::default()
    };
    // the kit's own skill (charges; DEFAULT): the slash, the cost cut, the casts of the ops left of the eye
    let (k_cost, sl) = (num5(bb.get("cost"), 0.0), slash.clone());
    let kit_skill = SkillSpec {
        kind: Some("charges".into()),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let atk = bt.units[unit].s().atk;
            sl(bt, unit, atk);
            let w = waiting_area(bt, unit);
            cut_cost(bt, w.pick, k_cost);
            for a in w.left { let v = crate::jsmath::min(max_stacks, num0(bt, a, "svashCasts") + 1.0); setf(bt, a, "svashCasts", v); }
        })),
        ..Default::default()
    };
    // 御敌的锋锐: the `skill` spec, also keyed so it still runs when S3 is the chess default (规程)
    let skill = crate::sim::content::kits::select_spec(b, u, Some(kit_skill.clone()), vec![(S1, s1), ("skchr_svash2_2", kit_skill), (S3, s3)]);

    // T1 开放性开局 (CSR-X stages 2 / 3: + ATK)
    let (sp, mul, atk) = (num5(t0.get("sp"), 0.0), num5(t0.get("respawn_time"), 1.0), num5(t0.get("atk"), 0.0));
    let t_open: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| {
        let left = move |b2: &Battle, a: UId| { let x = &b2.units[a]; x.kind == Kind::Op && x.owner_id == b2.units[unit].owner_id && (a == unit || x.base.cost < num0(b2, unit, "eyeCost")) };
        let gift = move |b2: &mut Battle, a: UId| {
            if sp > 0.0 && b2.units[a].skill.is_some() { b2.skill_gain_sp(a, sp, "talent", false, false); }
            if atk != 0.0 { let mut bs = BuffSpec::new("svash2:open"); bs.mods = Some(vec![("atkPct".into(), atk)]); bs.source = Some(unit); bs.tags = vec!["talent".into()]; b2.add_buff(a, bs); }
        };
        bt.on("battleStart", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
            if !on5(b2, unit) || !(sp > 0.0 || atk != 0.0) { return; }
            let oid = b2.units[unit].owner_id.clone();
            let allies: Vec<UId> = b2.ally_units.iter().copied().filter(|&a| { let x = &b2.units[a]; x.alive && x.deployed && x.kind != Kind::Device && x.owner_id == oid }).collect();
            for a in allies { if left(b2, a) { gift(b2, a); } }
        }), 0.0, Owner::Unit(unit), false);
        bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            let a = match c.unit { Some(a) => a, None => return };
            if c.initial || !left(b2, a) || !(a == unit || on5(b2, unit)) { return; }
            gift(b2, a);
        }), 0.0, Owner::Unit(unit), false);
        bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            let a = match c.unit { Some(a) => a, None => return };
            if !left(b2, a) || b2.units[a].removed || !(a == unit || on5(b2, unit)) || !b2.units[a].respawn_at.is_finite() || !(mul > 0.0 && mul < 1.0) { return; }
            let x = &mut b2.units[a];
            x.respawn_at = x.death_at + (x.respawn_at - x.death_at) * mul;
        }), 0.0, Owner::Unit(unit), false);
    });
    // T2 雪境先驱
    let (defv, regen, after) = (num5(t1.get("def"), 0.0), num5(t1.get("hp_recovery_per_sec_by_max_hp_ratio"), 0.0), num5(t1.get("interval"), 15.0));
    let t_snow: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| {
        while_on(bt, unit, AURA_IV, Rc::new(move |b2: &mut Battle| {
            let m = if b2.time - b2.units[unit].deployed_at >= after - 1e-9 { 2.0 } else { 1.0 };
            let allies: Vec<UId> = b2.ally_units.iter().copied().filter(|&a| { let x = &b2.units[a]; x.alive && x.deployed && x.kind != Kind::Device }).collect();
            for a in allies {
                if !is_op(b2, a) || !is_kjerag(b2, a) { continue; }
                let mut bs = BuffSpec::new("svash2:snow"); bs.duration = Some(AURA_DUR); bs.mods = Some(mods5(&[("defFlat", defv * m), ("hpRegenRatio", regen * m)]));
                b2.add_buff(a, bs);
            }
        }));
        bt.on("beforeStatus", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            let t = match c.target { Some(t) => t, None => return };
            if c.status.as_deref() == Some("freeze") && b2.units[t].side == Side::Ally && b2.units[t].find_buff("svash2:snow").is_some() { c.cancel = true; }
        }), 0.0, Owner::Unit(unit), false);
    });

    let selected_s3 = selected5(b, u, &chess).as_deref() == Some(S3);
    let first_cut = num5(tm.get("value"), 0.0).abs();
    let install: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| {
        let odef = bt.units[unit].def_id.clone();
        let cost = bt.data.get_token(&eye_id, Some(&odef)).map(|t| t.v.get("stats").and_then(|s| s.get("cost")).and_then(|x| x.as_f64()).filter(|x| x.is_finite()).unwrap_or(14.0)).unwrap_or(14.0);
        setf(bt, unit, "eyeCost", cost);
        if selected_s3 {
            let g = grid.clone();
            bt.skill_add_trigger_range(unit, Rc::new(move |b2: &mut Battle, un: UId| {
                let ext = { let e = b2.units[un].s().base_range_extend; if e == 0.0 || e.is_nan() { 0.0 } else { e } };
                vec![TrigEntry::Prof(absolute_range_keys(&g, b2.units[un].tile_r, b2.units[un].tile_c, b2.units[un].dir, ext), TargetRule { can_hit_fly: true, ..Default::default() })]
            }), false);
            // S3: every attack hits the enemies of the skill range on the target's line (his facing frame)
            bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.attacker != Some(unit) || !b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) || c.targets.is_empty() { return; }
                let main = c.targets[0];
                let (tr, tc, dir) = (b2.units[unit].tile_r, b2.units[unit].tile_c, b2.units[unit].dir);
                let lat = move |r: i32, cc: i32| crate::sim::summons::local_order(r - tr, cc - tc, dir).0;
                let l0 = lat(crate::jsmath::round(b2.units[main].y) as i32, crate::jsmath::round(b2.units[main].x) as i32);
                let keys = b2.units[unit].range_keys.clone();
                let mut rule = b2.units[unit].profile.as_ref().map(|p| p.rule()).unwrap_or_default(); rule.can_hit_fly = true;
                let line: Vec<UId> = b2.enemies_in_keys(&keys, Some(unit), Some(rule)).into_iter()
                    .filter(|&e| e != main && crate::sim::body::body_keys(&b2.units[e]).iter().any(|&k| lat(k / COLS, k % COLS) == l0)).collect();
                if !line.is_empty() { let mut t = vec![main]; t.extend(line); c.targets = t; }
            }), 10.0, Owner::Unit(unit), false);
        }
        // waiting-area effects resolve when the op (re)deploys
        let sl = slash.clone();
        bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            let a = match c.unit { Some(a) => a, None => return };
            if b2.units[a].kind != Kind::Op || b2.units[a].owner_id != b2.units[unit].owner_id { return; }
            if let Some(cb) = cost_base(b2, a) { b2.units[a].base.cost = cb; b2.units[a].mem.insert("svashCostBase".into(), Value::Null); }
            if num0(b2, a, "svashShield") > 0.0 && !c.initial { // S1: 部署后获得…屏障
                let mut bs = BuffSpec::new("svash2:barrier"); bs.shield = Some(num0(b2, a, "svashShield")); bs.visible = true;
                b2.add_buff(a, bs);
                setf(b2, a, "svashShield", 0.0);
            }
            let casts = num0(b2, a, "svashCasts");
            if casts > 0.0 && !c.initial {
                setf(b2, a, "svashCasts", 0.0);
                let mut i = 0.0;
                while i < casts { let atk = b2.units[a].s().atk; sl(b2, a, atk); i += 1.0; }
            }
        }), 0.0, Owner::Unit(unit), false);
        // CSR-X 特性追加: the cheapest other operator of his squad costs `value` less at its next deployment
        if first_cut > 0.0 {
            bt.on("battleStart", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                if !(b2.units[unit].deploy_seq > 0) { return; }
                let oid = b2.units[unit].owner_id.clone();
                let mut squad: Vec<UId> = b2.ally_units.iter().copied().filter(|&a| { let x = &b2.units[a]; x.kind == Kind::Op && a != unit && x.owner_id == oid && !x.removed }).collect();
                squad.sort_by(|&x, &y| crate::sim::queries::js_chain(&[b2.units[x].base.cost - b2.units[y].base.cost, b2.units[x].id as f64 - b2.units[y].id as f64]));
                let first = squad.first().copied();
                cut_cost(b2, first, first_cut);
            }), 0.0, Owner::Unit(unit), false);
        }
    });
    Kit { skill, talents: vec![t_open, t_snow], install: Some(install), ..Default::default() }
}

/// inFaction(u, 'kjeragShip', ['kjerag'])
fn is_kjerag(b: &Battle, u: UId) -> bool {
    let d = b.units[u].def.op();
    d.bonds.iter().any(|x| x == "kjeragShip") || d.raw.get("nationId").and_then(|x| x.as_str()) == Some("kjerag")
}
