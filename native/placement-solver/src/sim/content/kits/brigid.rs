//! kits/ops/ver-brigid.js — 水灯心 (char_4177_brigid): S2 可驯服的 (the boomerang stays on the target and cuts), 结绳老手,
//! the LPS-X 8-tile rider. S1 is todo.
use super::{cheb, num, on_hit_by, pos_dur, rec_bb, selected_skill_id, skill_rec, talent_bb, trait_bb, up};
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::professions::{BoomCtx, OnHitStatus};
use crate::sim::skills::SkillSpec;
use crate::sim::unit::*;
use crate::sim::Battle;
use std::cell::Cell;
use std::rc::Rc;

pub fn brigid(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let (tb, t0) = (trait_bb(&chess), talent_bb(&chess, 0));
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some("skchr_brigid_2") { todo!("brigid skill {:?}", sid); }
    let rec = skill_rec(&chess, "skchr_brigid_2");
    let sbb = rec_bb(rec.as_ref());
    let slug = num(sbb.get("attack@sluggish"), 0.0);
    let iv = num(sbb.get("attack@interval"), 0.0);
    let cut_n = if iv > 0.0 { crate::jsmath::max(0.0, crate::jsmath::round(num(sbb.get("attack@cut_duration"), 0.0) / iv)) } else { 0.0 };
    let scale = num(sbb.get("attack@cut_scale"), 1.0);
    let delay = num(sbb.get("attack@projectile_delay_time"), 1.0);
    let onward = Rc::new(move |bt: &mut Battle, ctx: &BoomCtx| {
        let unit = ctx.unit;
        if let Some(target) = ctx.target {
            if cut_n > 0.0 {
                let left = Rc::new(Cell::new(cut_n));
                bt.every(iv, Rc::new(move |b2: &mut Battle, sc: &SchedRef| {
                    if !up(b2, unit) || !b2.units[target].alive || left.get() <= 0.0 { sc.borrow_mut().cancelled = true; return; }
                    left.set(left.get() - 1.0);
                    let atk = b2.units[unit].s().atk;
                    b2.deal_damage(Some(unit), target, DmgOpts { amount: atk * scale, typ: "phys".into(), is_attack: true, is_skill: true, attack_type: Some("NORMAL".into()), tags: vec!["brigid:cut".into()], ..Default::default() });
                    if left.get() <= 0.0 { sc.borrow_mut().cancelled = true; }
                }), Owner::Unit(unit), false);
            }
        }
        let (home, back, x, y) = (ctx.home.clone(), ctx.come_back.clone(), ctx.x, ctx.y);
        bt.after(delay, Rc::new(move |b2: &mut Battle, _s: &SchedRef| { if home(b2) { back(b2, x, y); } }), Owner::Unit(unit), false);
    });
    let s2 = SkillSpec {
        kind: Some("duration".into()), duration: pos_dur(rec.as_ref()),
        mods: Some(vec![("atkPct".into(), num(sbb.get("atk"), 0.0))]),
        attack: Some(ProfileOv { on_hit_status: if slug > 0.0 { Some(OnHitStatus { key: "sluggish".into(), duration: slug, value: None }) } else { None }, boomerang_onward: Some(onward), ..Default::default() }),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, Some(s2), vec![]);
    let need = crate::jsmath::max(1.0, num(t0.get("trigger_damage_count"), 0.0).floor());
    let prob = num(t0.get("prob"), 0.0);
    let near = num(tb.get("atk_scale"), 0.0);
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        if prob > 0.0 && need > 0.0 {
            let hits = Rc::new(Cell::new(0.0));
            let h1 = hits.clone();
            b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(unit) { return; }
                h1.set(0.0);
                bt.remove_buff_key(unit, "brigid:dodge");
            }), 0.0, Owner::Unit(unit), false);
            let h2 = hits.clone();
            b.on("damageOutput", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.source != Some(unit) || !up(bt, unit) || bt.units[unit].find_buff("brigid:dodge").is_some() { return; }
                let ok = match &c.info { Some(d) => { let d = d.borrow(); d.typ != "element" && !d.tags.iter().any(|t| t == "hpLoss") } None => false };
                if !ok || !(c.amount > 0.0) { return; }
                h2.set(h2.get() + 1.0);
                if h2.get() == need {
                    let mut bs = BuffSpec::new("brigid:dodge"); bs.mods = Some(vec![("dodgePhys".into(), prob)]); bs.persist = true; bs.allow_dead = true; bs.tags = vec!["talent".into()];
                    bt.add_buff(unit, bs);
                }
            }), 0.0, Owner::Unit(unit), false);
        }
        if near > 1.0 {
            on_hit_by(b, unit, Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let t = match c.target { Some(t) => t, None => return };
                let d = match &c.info { Some(d) => d.clone(), None => return };
                if d.borrow().is_attack && cheb(bt, unit, t) <= 1.0 { d.borrow_mut().amount *= near; }
            }), 0.0);
        }
    });
    Kit { skill, install: Some(install), ..Default::default() }
}
