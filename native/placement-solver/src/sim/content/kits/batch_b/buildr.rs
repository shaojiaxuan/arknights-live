//! ver-buildr.js — 青枳 (char_488_buildr): S1 skcom_charge_cost[3] (bot loadout: DP at full SP); trait SOL-X (ATK / DEF
//! while blocking); talent (max HP after `interval` s of a deployment).
use super::mods;
use crate::sim::content::kits::{num, rec_bb, selected_skill_id, skill_rec, talent_bb, toggle_buff, trait_bb, up};
use crate::sim::content::Kit;
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::json;
use std::rc::Rc;

const S1: &str = "skcom_charge_cost[3]";

pub fn buildr(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S1) { todo!("buildr skill {:?}", sid); }
    let t0 = talent_bb(&chess, 0);
    let tb = trait_bb(&chess);
    let (hp, wait) = (num(t0.get("max_hp"), 0.0), num(t0.get("interval"), 0.0));
    let sbb = rec_bb(skill_rec(&chess, S1).as_ref());
    let cost = num(sbb.get("cost"), 0.0);
    let s1 = SkillSpec {
        kind: Some("instant".into()), trigger_rule: Some("SP_FULL".into()),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| { let o = bt.units[c.unit].owner_id.clone(); bt.add_dp(o.as_deref(), cost); })),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, None, vec![(S1, s1)]);
    let (atk, defv) = (num(tb.get("atk"), 0.0), num(tb.get("def"), 0.0));
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if atk != 0.0 || defv != 0.0 { toggle_buff(bt, unit, "buildr:block", Rc::new(|b2: &mut Battle, x: UId| !b2.units[x].blocking.is_empty()), mods(&[("atkPct", atk), ("defPct", defv)])); }
            if !(hp > 0.0) || !(wait > 0.0) { return; }
            bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(unit) { return; }
                b2.units[unit].mem.insert("buildrUses".into(), json!(0));
                let seq = b2.units[unit].deploy_seq;
                b2.after(wait, Rc::new(move |b3: &mut Battle, _s: &SchedRef| {
                    if !up(b3, unit) || b3.units[unit].deploy_seq != seq { return; }
                    let mut bs = BuffSpec::new("buildr:hp"); bs.mods = Some(mods(&[("hpPct", hp)])); bs.source = Some(unit); bs.tags = vec!["talent".into()];
                    b3.add_buff(unit, bs);
                }), Owner::Unit(unit), false);
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}
