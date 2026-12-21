//! kits/ops/chess_char_5_21-sntlla.js — 寒檀 (char_341_sntlla): S2 “女巫之泪” (icicles on random tiles of the range, row by
//! row), T1 生于冰寒 (ATK + 抵抗 after 20 s on the field). S1 is todo.
use super::num;
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::queries::TargetRule;
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use serde_json::Value;
use std::cell::Cell;
use std::rc::Rc;

const ICICLE_RADIUS: f64 = 1.5;
const ICICLE_DELAY: f64 = 0.3;
const ICICLE_ROWS: [i32; 3] = [1, -1, 0];

/// tier5 talent(chess, i): the talent with index i
fn talent5(chess: &Value, i: i64) -> Value {
    chess.get("talents").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|t| t.get("index").and_then(|x| x.as_i64()) == Some(i)).and_then(|t| t.get("bb").cloned())).unwrap_or(Value::Object(Default::default()))
}
/// tier5 mods(m): drop zero / non-finite entries
fn mods5(m: &[(&str, f64)]) -> Mods { m.iter().filter(|(_, v)| v.is_finite() && *v != 0.0).map(|(k, v)| (k.to_string(), *v)).collect() }

pub fn sntlla(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let sid = super::selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_sntlla_2") { todo!("sntlla skill {:?}", sid); }
    let bb = Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let t0 = talent5(&chess, 0);
    let scale = num(bb.get("attack@atk_scale"), 1.0);
    let cold = num(bb.get("attack@cold"), 0.0);
    let resist = crate::jsmath::min(1.0, crate::jsmath::max(0.0, -num(t0.get("one_minus_status_resistance"), 0.0)));
    let bat = { let x = num(chess.get("stats").and_then(|s| s.get("bat")), 1.0); if x == 0.0 || x.is_nan() { 1.0 } else { x } };
    let bat_pct = { let v = num(bb.get("base_attack_time"), 0.0) / bat; if v != 0.0 && !v.is_nan() { crate::jsmath::max(-0.9, v) } else { 0.0 } };
    let grid: Option<crate::sim::defs::Grid> = d.v.get("skill").and_then(|s| s.get("rangeGrid")).or(chess.get("skill").and_then(|s| s.get("rangeGrid")))
        .and_then(|g| g.as_array()).map(|a| a.iter().map(|p| (p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0))).collect());
    let (cd, row) = (Rc::new(Cell::new(0.0)), Rc::new(Cell::new(0.0)));
    let (cd1, row1, cd2, row2) = (cd.clone(), row.clone(), cd.clone(), row.clone());
    let skill = SkillSpec {
        kind: Some("duration".into()),
        mods: Some(mods5(&[("batPct", bat_pct)])),
        targeting: grid.map(|g| Targeting { range_grid: Some(g), ..Default::default() }),
        attack: Some(ProfileOv { no_attack: Some(true), ..Default::default() }),
        on_start: Some(Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| { cd1.set(0.0); row1.set(0.0); })),
        on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            cd2.set(crate::sim::ai::attack_countdown(cd2.get(), c.dt));
            if cd2.get() > 0.0 || !bt.units[unit].can_act() || bt.units[unit].s().flags.has("disarm") { return; }
            let keys = bt.units[unit].range_keys.clone();
            if bt.enemies_in_keys(&keys, Some(unit), Some(TargetRule { can_hit_fly: true, ..Default::default() })).is_empty() { return; }
            let iv = bt.units[unit].s().interval; cd2.set(iv);
            let (tr, tc, dir) = (bt.units[unit].tile_r, bt.units[unit].tile_c, bt.units[unit].dir);
            let mut k: Option<i32> = None;
            let mut i = 0;
            while i < ICICLE_ROWS.len() && k.is_none() {
                let idx = (row2.get() as usize + i) % ICICLE_ROWS.len();
                let lat = ICICLE_ROWS[idx];
                let ks: Vec<i32> = keys.iter().copied().filter(|&x| crate::sim::summons::local_order(x / COLS - tr, x % COLS - tc, dir).0 == lat).collect();
                i += 1;
                if ks.is_empty() { continue; }
                let j = bt.rng.pick_idx(ks.len()).unwrap();
                k = Some(ks[j]);
                row2.set(((idx + 1) % ICICLE_ROWS.len()) as f64);
            }
            let k = match k { Some(k) => k, None => return };
            let (r, cc) = (k / COLS, k % COLS);
            bt.units[unit].last_attack_at = bt.time;
            bt.units[unit].ustats.attacks += 1.0;
            bt.after(ICICLE_DELAY, Rc::new(move |b2: &mut Battle, _s: &SchedRef| {
                let mut hit = vec![];
                for e in b2.foes_in_radius(cc as f64, r as f64, ICICLE_RADIUS, false) {
                    let atk = b2.units[unit].s().atk;
                    b2.deal_damage(Some(unit), e, DmgOpts { amount: atk * scale, typ: "arts".into(), is_attack: true, is_skill: true, is_splash: true, tags: vec!["skill".into(), "iceSpike".into()], ..Default::default() });
                    if b2.units[e].alive && cold > 0.0 { b2.apply_status(e, "cold", StatusOpts { duration: Some(cold), source: Some(unit), ..Default::default() }); }
                    if b2.units[e].alive { hit.push(e); }
                }
                if !hit.is_empty() && b2.has_hook("attack") { let mut c = Ctx { attacker: Some(unit), targets: hit, is_skill: true, ..Default::default() }; b2.emit("attack", &mut c); }
            }), Owner::Unit(unit), false);
        })),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, Some(skill), vec![]);
    let (after, atk) = (num(t0.get("interval"), 20.0), num(t0.get("atk"), 0.0));
    let born = Rc::new(move |b: &mut Battle, unit: UId| {
        b.every(0.5, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
            let x = &bt.units[unit];
            if !(x.alive && x.deployed && !x.removed) { return; }
            if bt.time - x.deployed_at < after - 1e-9 || x.find_buff("sntlla:born").is_some() { return; }
            let mut bs = BuffSpec::new("sntlla:born"); bs.visible = true; bs.mods = Some(mods5(&[("atkPct", atk)]));
            bt.add_buff(unit, bs);
            if resist > 0.0 { bt.apply_status(unit, "resist", StatusOpts { value: Some(resist), source: Some(unit), ..Default::default() }); }
        }), Owner::Unit(unit), false);
    });
    Kit { skill, talents: vec![born], ..Default::default() }
}
