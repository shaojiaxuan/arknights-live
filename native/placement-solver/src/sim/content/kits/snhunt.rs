//! kits/ops/chess_char_3_11-snhunt.js (kit key chess_char_3_11_a) — 雪猎 (char_4211_snhunt), tier 3: S2 风雪连弩 (special
//! bullets: a double shot, stronger on a non-moving target; fires with an empty magazine too), 裂云一击 (each skill also
//! sends 裂云兽: ATK% phys + 寒冷), the module's extra rounds on a reload from empty. S1 is todo.
use super::num;
use crate::sim::attack::DmgOpts;
use crate::sim::content::Kit;
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::Value;
use std::rc::Rc;

const S2: &str = "skchr_snhunt_2";

/// textCount(text, /(\d+|[一二两三四五])连击/, fallback): the first count before 连击
fn combo_count(text: &str, fallback: f64) -> f64 {
    let cn = |c: char| match c { '一' => Some(1.0), '二' | '两' => Some(2.0), '三' => Some(3.0), '四' => Some(4.0), '五' => Some(5.0), _ => None };
    let chars: Vec<char> = text.chars().collect();
    for i in 0..chars.len() {
        if i + 1 >= chars.len() || chars[i] != '连' || chars[i + 1] != '击' || i == 0 { continue; }
        let p = chars[i - 1];
        if p.is_ascii_digit() {
            let mut j = i - 1; while j > 0 && chars[j - 1].is_ascii_digit() { j -= 1; }
            let s: String = chars[j..i].iter().collect();
            let n: f64 = s.parse().unwrap_or(f64::INFINITY);
            return if n.is_finite() { n.min(64.0) } else { 64.0 };
        }
        if let Some(n) = cn(p) { return n; }
    }
    fallback.max(0.0).min(64.0)
}

/// tier3 enemiesOn(battle, unit, unit.rangeKeys, 1, unit.profile)[0]
fn first_target(b: &mut Battle, unit: UId) -> Option<UId> {
    let keys = b.units[unit].range_keys.clone();
    let prof = b.units[unit].profile.clone().unwrap();
    let mut list = b.enemies_in_keys(&keys, Some(unit), Some(prof.rule()));
    b.sort_enemy_targets(unit, &mut list, prof.priority.as_deref());
    list.first().copied()
}

pub fn snhunt(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let sel = d.skill.as_ref().map(|s| s.id.clone()).or_else(|| d.raw.get("skill").and_then(|s| s.get("skillId")).and_then(|x| x.as_str()).map(|s| s.to_string()));
    let on_s2 = sel.is_none() || sel.as_deref() == Some(S2);
    if !on_s2 { todo!("snhunt skill {:?}", sel); }
    let bb = Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let t0 = Value::Object(d.talents.first().map(|t| t.bb.clone()).unwrap_or_default());
    let tb = Value::Object(d.trait_bb.clone());
    let s1 = num(bb.get("atk_scale_1"), 1.0);
    let s2 = num(bb.get("atk_scale_2"), s1);
    let charges = crate::jsmath::max(1.0, d.skill.as_ref().map(|s| s.max_charges).filter(|x| x.is_finite()).unwrap_or(num(bb.get("ct"), 1.0)).floor());
    let shots = combo_count(&d.skill.as_ref().map(|s| s.description.clone()).unwrap_or_default(), 2.0);
    let extra = num(tb.get("extra_add"), 0.0);
    let skill = SkillSpec {
        kind: Some(if charges > 1.0 { "charges" } else { "instant" }.into()),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let t = first_target(bt, unit);
            bt.units[unit].mem.insert("snTarget".into(), t.map(|x| Value::from(x as u64)).unwrap_or(Value::Null));
            let t = match t { Some(t) => t, None => return };
            bt.add_projectile(crate::sim::projectiles::ProjSpec { from: unit, from_xy: None, target: t, speed: 16.0, source: Some(unit), hit_dead: false, visual: "arrow",
                on_hit: Rc::new(move |b2: &mut Battle, tg: Option<UId>, _x: f64, _y: f64| {
                    let tg = match tg { Some(x) if b2.units[x].alive => x, _ => return };
                    let still = { let e = &b2.units[tg]; e.blocked_by.is_some() || !e.moving } || { let f = b2.units[tg].s().flags; f.has("stun") || f.has("noMove") };
                    let sc = if still { s2 } else { s1 };
                    let mut i = 0.0;
                    while i < shots && b2.units[tg].alive {
                        let atk = b2.units[unit].s().atk;
                        b2.deal_damage(Some(unit), tg, DmgOpts { amount: atk * sc, typ: "phys".into(), is_skill: true, tags: vec!["skill".into(), "snhunt".into()], ..Default::default() });
                        i += 1.0;
                    }
                }) });
        })),
        ..Default::default()
    };
    let (beast, cold) = (num(t0.get("atk_scale"), 1.0), num(t0.get("cold"), 3.0));
    let talent: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| { // 裂云一击
        bt.on("skillStart", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) { return; }
            let t = if on_s2 { b2.units[unit].mem.get("snTarget").and_then(|x| x.as_u64()).map(|x| x as UId) } else { first_target(b2, unit) };
            let t = match t { Some(t) if b2.units[t].alive => t, _ => return };
            let atk = b2.units[unit].s().atk;
            b2.deal_damage(Some(unit), t, DmgOpts { amount: atk * beast, typ: "phys".into(), is_skill: true, tags: vec!["talent".into(), "cloudbeast".into()], ..Default::default() });
            if b2.units[t].alive { b2.apply_status(t, "cold", StatusOpts { duration: Some(cold), source: Some(unit), ..Default::default() }); }
        }), 0.0, Owner::Unit(unit), false);
    });
    let install: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| {
        if on_s2 { // special bullets fire with an empty magazine too
            bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                if !super::chess3::live(b2, unit) || !b2.units[unit].can_act() { return; }
                let ok = match b2.units[unit].skill.as_ref() { Some(s) => s.ready(), None => false };
                if !ok || b2.skill_op_cooling(unit) || b2.units[unit].s().flags.has("silence") || b2.units[unit].trait_ammo.unwrap_or(1.0) > 0.0 { return; }
                let keys = b2.units[unit].base_range_keys.clone().unwrap_or_else(|| b2.units[unit].range_keys.clone());
                let prof = b2.units[unit].profile.clone().unwrap();
                if !b2.enemies_in_keys(&keys, Some(unit), Some(prof.rule())).is_empty() { b2.skill_activate(unit, "DEFAULT", false); }
            }), 0.0, Owner::Unit(unit), false);
        }
        if extra > 0.0 { // module: a reload from empty adds extra rounds
            bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                let a = b2.units[unit].trait_ammo.unwrap_or(0.0);
                if b2.units[unit].mem.get("prevAmmo").and_then(|x| x.as_f64()) == Some(0.0) && a == 1.0 {
                    let mx = crate::jsmath::max(1.0, b2.units[unit].profile.as_ref().and_then(|p| p.ammo_max).unwrap_or(8.0));
                    b2.units[unit].trait_ammo = Some(crate::jsmath::min(mx, a + extra));
                }
                let now = b2.units[unit].trait_ammo.map(Value::from).unwrap_or(Value::Null);
                b2.units[unit].mem.insert("prevAmmo".into(), now);
            }), 0.0, Owner::Unit(unit), false);
        }
    });
    Kit { skill: super::select_spec(b, u, Some(skill), vec![]), talents: vec![talent], install: Some(install), trait_: None, generic: false, from_tokens: false }
}
