//! op-zumama.js — 森蚺 (char_416_zumama): S3 钢铁意志 (bot loadout); talents 勇冠三军 / 愈战愈勇; trait 决战者 (阻回, or
//! the module's ×(1 + sp_recover_ratio)), HES-Y block ATK / DEF.
use super::{hold_protect, mods, skill_id, talent_at_index, toggle_buff_x};
use crate::sim::content::kits::{bat_mod, num, rec_bb, selected_skill_id, skill_rec, trait_bb, up};
use crate::sim::content::Kit;
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::Value;
use std::rc::Rc;

const S3: &str = "skchr_zumama_3";
const T1_PERIOD: f64 = 0.1;
const PROTECT_HOLD: f64 = T1_PERIOD + 0.05;
const VALOR: &str = "talent:zumama:valor";

/// activeModule(chess): the record's active module, or null
fn active_module(chess: &Value) -> Option<Value> {
    let m = chess.get("module")?;
    if !m.get("active").and_then(|x| x.as_bool()).unwrap_or(false) { return None; }
    let id = m.get("id").cloned().unwrap_or(Value::Null);
    chess.get("modules").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|x| x.is_object() && x.get("uniEquipId") == Some(&id)).cloned())
}
/// sandboxOnly(mod): /生息演算/ in traitOverride.moduleDesc
fn sandbox_only(m: &Value) -> bool {
    m.get("traitOverride").and_then(|t| t.get("moduleDesc")).map(|d| match d { Value::String(s) => s.contains("生息演算"), Value::Null => false, o => o.to_string().contains("生息演算") }).unwrap_or(false)
}

pub fn zumama(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S3) { todo!("zumama skill {:?}", sid); }
    let m = active_module(&chess);
    let talents = if m.as_ref().map(sandbox_only).unwrap_or(false) { chess.get("talentsBase").cloned() } else { chess.get("talents").cloned() };
    let (t0, t1) = (talent_at_index(talents.as_ref(), 0), talent_at_index(talents.as_ref(), 1));
    let tb = trait_bb(&chess);
    let b3 = rec_bb(skill_rec(&chess, S3).as_ref());
    let stun = num(b3.get("stun"), 0.0);
    let s3 = SkillSpec {
        kind: Some("duration".into()),
        mods: Some(mods(&[("atkPct", num(b3.get("atk"), 0.0)), ("defPct", num(b3.get("def"), 0.0)), ("blockCnt", num(b3.get("block_cnt"), 0.0)), ("hpRegenRatio", num(b3.get("hp_recovery_per_sec_by_max_hp_ratio"), 0.0))])),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            if up(bt, c.unit) && stun > 0.0 { bt.apply_status(c.unit, "stun", StatusOpts { duration: Some(stun), source: Some(c.unit), ..Default::default() }); }
        })),
        ..Default::default()
    };
    let _ = bat_mod;
    let skill = crate::sim::content::kits::select_spec(b, u, None, vec![(S3, s3)]);
    let (ratio, scale, dr) = (num(t0.get("hp_ratio"), 0.5), num(t0.get("atk_scale"), 1.0), num(t0.get("damage_resistance"), 0.0));
    let sp = num(t1.get("sp_recovery_per_sec"), 0.0);
    let ratio_key = tb.get("sp_recover_ratio").filter(|x| !x.is_null()).cloned();
    let (ma, md) = (num(tb.get("atk"), 0.0), num(tb.get("def"), 0.0));
    let _ = skill_id;
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 勇冠三军
                let check: Rc<dyn Fn(&mut Battle)> = Rc::new(move |b2: &mut Battle| {
                    let high = up(b2, unit) && b2.units[unit].hp_ratio() > ratio + 1e-9;
                    let has = b2.units[unit].find_buff(VALOR).is_some();
                    if high && !has && scale != 1.0 { let mut bs = BuffSpec::new(VALOR); bs.mods = Some(mods(&[("atkScaleMul", scale)])); bs.tags = vec!["talent".into()]; b2.add_buff(unit, bs); }
                    else if !high && has { b2.remove_buff_key(unit, VALOR); }
                    if up(b2, unit) && !high { hold_protect(b2, unit, dr, PROTECT_HOLD, Some(unit)); }
                });
                let c1 = check.clone();
                bt.every(T1_PERIOD, Rc::new(move |b2: &mut Battle, _s: &SchedRef| c1(b2)), Owner::Unit(unit), true);
                bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { check(b2); } }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 愈战愈勇
                if sp > 0.0 { toggle_buff_x(bt, unit, "talent:zumama:fight", Rc::new(|b2: &mut Battle, x: UId| !b2.units[x].blocking.is_empty()), Some(mods(&[("spRecoveryFlat", sp)])), None); }
            }),
        ],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            let not_blocking: Rc<dyn Fn(&mut Battle, UId) -> bool> = Rc::new(|b2: &mut Battle, x: UId| b2.units[x].blocking.is_empty());
            match &ratio_key {
                None => toggle_buff_x(bt, unit, "trait:zumama:duel", not_blocking, None, Some(Flags::of(&["noSp"]))),
                Some(v) => toggle_buff_x(bt, unit, "trait:zumama:duel", not_blocking, Some(mods(&[("spRecoveryMul", crate::jsmath::max(0.0, 1.0 + num(Some(v), 0.0)))])), None),
            }
            if ma != 0.0 || md != 0.0 { toggle_buff_x(bt, unit, "trait:zumama:block", Rc::new(|b2: &mut Battle, x: UId| !b2.units[x].blocking.is_empty()), Some(mods(&[("atkPct", ma), ("defPct", md)])), None); }
        })),
        ..Default::default()
    }
}
