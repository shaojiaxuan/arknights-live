//! server/sim/content/traitMods.js installTraitAttackSpeed: the engine-owned trait attack-speed lines (the rule each def
//! resolves to is exported by tools/gen_simdata.mjs as `traitAspd`; V3_1 has one active condition, 「攻击范围内存在N名及以上
//! 敌人时」).
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::unit::*;
use crate::sim::Battle;
use std::rc::Rc;

pub fn install_trait_attack_speed(b: &mut Battle, u: UId) {
    if b.units[u].kind != Kind::Op || crate::jsv::truthy(b.units[u].mem.get("_traitAspdInstalled")) { return; }
    let r = b.units[u].def.op().v.get("traitAspd").cloned().unwrap_or(serde_json::Value::Null);
    if r.is_null() || r.get("active").and_then(|x| x.as_bool()) != Some(true) { return; }
    let clause = r.get("clause").and_then(|x| x.as_str()).unwrap_or("").to_string();
    // CONDITIONS[0] crowdInRange
    if !((clause.contains("攻击范围内存在") || clause.contains("攻击范围内有")) && clause.contains("敌人")) { todo!("trait attack speed condition: {}", clause); }
    let need = {
        let n = super::kits::vigil::text_count_cn(&clause, "存在", "名", 2.0);
        if clause.contains("存在 ") { todo!("textCount with whitespace: {}", clause); }
        crate::jsmath::max(1.0, n.floor())
    };
    let value = super::kits::num(r.get("value"), 0.0);
    b.units[u].mem.insert("_traitAspdInstalled".into(), true.into());
    let check: Rc<dyn Fn(&mut Battle)> = Rc::new(move |bt: &mut Battle| {
        let want = bt.units[u].alive && bt.units[u].deployed && {
            let keys = bt.units[u].range_keys.clone();
            let rule = bt.units[u].profile.as_ref().map(|p| p.rule()).unwrap_or_default();
            bt.enemies_in_keys(&keys, Some(u), Some(rule)).len() as f64 >= need
        };
        let has = bt.units[u].find_buff("trait:attack_speed").is_some();
        if want && !has { let mut bs = BuffSpec::new("trait:attack_speed"); bs.mods = Some(vec![("aspd".into(), value)]); bs.refresh = Some(Refresh::Keep); bs.tags = vec!["trait".into()]; bt.add_buff(u, bs); }
        else if !want && has { bt.remove_buff_key(u, "trait:attack_speed"); }
    });
    let (c1, c2, c3) = (check.clone(), check.clone(), check.clone());
    b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| c1(bt)), 0.0, Owner::Unit(u), false);
    b.on("battleStart", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| c2(bt)), 0.0, Owner::Unit(u), false);
    b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(u) { c3(bt); } }), 0.0, Owner::Unit(u), false);
}
