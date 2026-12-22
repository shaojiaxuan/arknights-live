//! server/sim/content/tokens.js install(battle): skill-summon docking, the per-owner deploy limit, summonKill, the
//! tactician reinforcement and generic-kit skill summons (todo when one is fielded), and the token kits (`token_kit`; a
//! token with a skill but no kit runs the generic kit, content/generic.rs).
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::unit::*;
use crate::sim::Battle;
use std::rc::Rc;


fn token_ids_of(b: &Battle, u: UId) -> Vec<String> {
    b.units[u].def.op().v.get("tokens").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|t| t.as_str().map(|s| s.to_string()).or_else(|| t.get("tokenId").and_then(|x| x.as_str()).map(|s| s.to_string()))).collect()).unwrap_or_default()
}

/// tokenSources(battle, tokenId, owner) by token id (the raw record of its default def)
fn token_sources_of(b: &Battle, t: &str, owner: UId) -> Vec<String> {
    let raw = match b.data.tokens.get(&format!("{}||", t)) { Some(d) => d.raw.clone(), None => return vec![] };
    token_sources_raw(b, t, &raw, owner)
}

pub fn install(b: &mut Battle) {
    dock_skill_summons(b);
    // deploy (priority -100): st.lastOp per owner — read by token kits only
    b.on("deploy", Rc::new(|bt: &mut Battle, c: &mut Ctx| {
        let u = match c.unit { Some(u) => u, None => return };
        if bt.units[u].kind == Kind::Op && bt.units[u].side == Side::Ally { let id = bt.units[u].id; bt.mem.insert(format!("tokens:lastOp:{}", bt.units[u].owner_id.clone().unwrap_or_default()), id.into()); }
    }), -100.0, Owner::None, false);
    // deploy (priority -90): per-owner deploy limit of token kits
    b.on("deploy", Rc::new(|bt: &mut Battle, c: &mut Ctx| {
        let u = match c.unit { Some(u) => u, None => return };
        if bt.units[u].kind != Kind::Token || bt.units[u].owner_unit.is_none() || crate::jsv::truthy(bt.units[u].mem.get("isClone")) { return; }
        // only token kits of this file (kit.fromTokens) are capped; hand-authored summon kits are not
        if !bt.units[u].kit.as_ref().map(|k| k.from_tokens).unwrap_or(false) { return; }
        // SKILL_SUMMON_UNCAPPED (ids.rs)
        if super::ids::is_skill_summon_uncapped(bt, &bt.units[u].def_id) { return; }
        // deployLimitOf(u): the owner-loadout variant's stats.deployLimit — the token def already merges that variant
        // (getToken(id, owner, loadout)), so read it there, then the raw record's
        let lim = { let v = &bt.units[u].def.op().v;
            v.get("stats").and_then(|s| s.get("deployLimit")).filter(|x| !x.is_null())
                .or_else(|| v.get("raw").and_then(|r| r.get("deployLimit")).filter(|x| !x.is_null()))
                .or_else(|| v.get("raw").and_then(|r| r.get("stats")).and_then(|s| s.get("deployLimit")).filter(|x| !x.is_null()))
                .and_then(|x| x.as_f64()).unwrap_or(f64::INFINITY) };
        if !(lim >= 1.0) || !lim.is_finite() { return; }
        let (did, ou) = (bt.units[u].def_id.clone(), bt.units[u].owner_unit);
        let mut same: Vec<UId> = bt.ally_units.iter().copied().filter(|&t| { let x = &bt.units[t]; x.alive && x.kind == Kind::Token && x.def_id == did && x.owner_unit == ou
            && !crate::jsv::truthy(x.mem.get("isClone")) && x.kit.as_ref().map(|k| k.from_tokens).unwrap_or(false) }).collect();
        if same.len() as f64 <= lim { return; }
        same.sort_by_key(|&t| bt.units[t].deploy_seq);
        let n = same.len() - lim as usize;
        for &t in &same[..n] {
            if t == u { continue; }
            bt.units[t].mem.insert("replaced".into(), serde_json::json!(true));
            bt.retreat(t, "expired", true, false);
        }
    }), -90.0, Owner::None, false);
    // kill (priority -100): summonKill
    b.on("kill", Rc::new(|bt: &mut Battle, c: &mut Ctx| {
        if let (Some(k), Some(v)) = (c.killer, c.victim) {
            if bt.units[k].kind == Kind::Token && bt.units[k].owner_unit.is_some() && bt.units[v].side == Side::Enemy {
                let mut c2 = Ctx { unit: Some(k), victim: Some(v), ..Default::default() };
                bt.emit("summonKill", &mut c2);
            }
        }
    }), -100.0, Owner::None, false);
    for i in 0..b.ally_units.len() {
        let owner = b.ally_units[i];
        if b.units[owner].kind != Kind::Op { continue; }
        let toks = token_ids_of(b, owner);
        if toks.is_empty() { continue; }
        // the tactician 援军 (TACTICIAN_TOKENS) and the generic-kit skill summons / 夕 are owner hooks: todo
        let tac = toks.iter().find(|t| super::ids::is_tactician_token(b, t)).cloned();
        if let Some(tac) = tac.filter(|_| b.units[owner].profile.as_ref().and_then(|p| p.sub.clone()).as_deref() == Some("tactician")) {
            let engine_default = b.units[owner].profile.as_ref().map(|p| p.install_tactician).unwrap_or(false);
            // a hand-authored kit summons its own 援军 unless one stands: bring the player's board piece in first
            b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(owner) { return; }
                if engine_default { ensure_reinforcement(bt, owner, &tac); return; }
                let piece = bt.ally_units.iter().copied().find(|&t| { let x = &bt.units[t]; x.kind == Kind::Token && x.def_id == tac && x.owner_unit == Some(owner) && x.uid.is_some() && !crate::jsv::truthy(x.mem.get("isClone")) });
                if let Some(p) = piece {
                    if c.initial && !bt.units[p].alive && !bt.units[p].removed && bt.units[p].deploy_seq == 0 { bt.redeploy(p, true, None, false); }
                    if bt.units[p].alive { bt.units[owner].reinforcement = Some(p); }
                }
            }), 50.0, Owner::Unit(owner), false);
        }
        // generic-kit fallbacks (a hand-authored kit replaces them); skill summons also when only the selected skill runs
        // the generic spec (kit.skillSource 'generic': a non-default skill the kit has no `skills` entry for)
        let generic = b.units[owner].kit.as_ref().map(|k| k.generic).unwrap_or(false);
        let src_generic = { let d = b.units[owner].def.op(); d.v.get("skillSource").and_then(|x| x.as_str()) == Some("generic") && !super::generic::skill_is_default(d) };
        if generic || src_generic {
            // SKILL_SUMMONS (private to tokens.js): the summons a generic-spec skill places at its start
            const SKILL_SUMMONS: [&str; 7] = ["healDrone", "curseDoll", "obelisk", "paperDoll", "goldenOath", "radiantSword", "rosmonGear"];
            let ss: Vec<String> = toks.iter().filter(|t| SKILL_SUMMONS.iter().any(|n| super::ids::token_id(b, n) == **t))
                .filter(|t| token_sources_of(b, t, owner).iter().any(|s| s == "skill")).cloned().collect();
            if !ss.is_empty() { todo!("generic-kit skill summons {:?} (tokens.js SKILL_SUMMONS / summonToken / releaseSkillSummon)", ss); }
        }
        if !generic { continue; }
        // 夕's generic-kit 小自在 (chess_char_5_12 / char_2015_dusk)
        let dusk = { let d = b.units[owner].def.op(); d.char_id.as_deref() == Some("char_2015_dusk") || d.base_id.trim_end_matches("_b").trim_end_matches("_a") == "chess_char_5_12" };
        if dusk && toks.iter().any(|t| *t == super::ids::token_id(b, "duskDragon")) { todo!("夕 generic-kit 小自在 fallback (tokens.js install)"); }
    }
}

/// tokens.js kits[def.id] (RAW_KITS): the token kits this port has
pub fn token_kit(b: &mut Battle, u: UId) -> crate::sim::content::Kit {
    let id = b.units[u].def_id.clone();
    // RAW_KITS by TOKEN_IDS name (ids.rs token_id)
    let name = b.data.raw.get("game").and_then(|g| g.get("jsTables")).and_then(|t| t.get("tokenIds")).and_then(|m| m.as_object())
        .and_then(|m| m.iter().find(|(_, v)| v.as_str() == Some(id.as_str())).map(|(k, _)| k.clone())).unwrap_or_default();
    match name.as_str() {
        // goldenOath (维娜 S3 黄金盟誓): true damage when its trait says so; leaves with the owner's skill (bindToOwnerSkill)
        "goldenOath" => {
            let true_dmg = b.units[u].def.op().trait_text.contains("真实伤害");
            let bound: Rc<std::cell::Cell<Option<u64>>> = Default::default();
            let (b1, b2) = (bound.clone(), bound.clone());
            crate::sim::content::Kit {
                trait_: Some(crate::sim::content::ProfileOv { dmg_type: if true_dmg { Some("true".into()) } else { None }, ..Default::default() }),
                install: Some(Rc::new(move |bt: &mut Battle, t: UId| {
                    let b3 = b1.clone();
                    bt.on("deploy", Rc::new(move |b4: &mut Battle, c: &mut Ctx| {
                        if c.unit != Some(t) { return; }
                        let o = b4.units[t].owner_unit.filter(|&o| b4.units[o].side == Side::Ally);
                        b3.set(o.and_then(|o| b4.units[o].skill.as_ref().filter(|s| s.active && s.is_timed()).map(|s| s.activations)));
                    }), 0.0, Owner::Unit(t), false);
                    let b5 = b2.clone();
                    bt.on("skillEnd", Rc::new(move |b4: &mut Battle, c: &mut Ctx| {
                        if !b4.units[t].alive || c.unit != b4.units[t].owner_unit || b5.get().is_none() { return; }
                        let o = c.unit.unwrap();
                        if b4.units[o].skill.as_ref().map(|s| s.activations) == b5.get() { b4.retreat(t, "expired", true, false); }
                    }), 0.0, Owner::Unit(t), false);
                })),
                ..Default::default()
            }
        }
        // duskDragon (夕's “小自在”): withdrawn `duration` s after each deployment (talent bb, or mem.lifeOverride)
        "duskDragon" => {
            let life = b.units[u].def.op().v.get("talents").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|t| t.get("bb").and_then(|bb| bb.get("duration")).map(|x| !x.is_null()).unwrap_or(false)).cloned())
                .and_then(|t| t.get("bb").and_then(|bb| bb.get("duration")).and_then(|x| x.as_f64())).filter(|x| x.is_finite()).unwrap_or(0.0);
            crate::sim::content::Kit {
                skill: None,
                install: Some(Rc::new(move |bt: &mut Battle, t: UId| {
                    bt.on("deploy", Rc::new(move |b4: &mut Battle, c: &mut Ctx| {
                        if c.unit != Some(t) { return; }
                        let s = b4.units[t].mem.get("lifeOverride").filter(|x| !x.is_null()).map(|x| x.as_f64().unwrap_or(0.0)).unwrap_or(life);
                        let s = if s.is_finite() { s } else { 0.0 };
                        if !(s > 0.0) { return; }
                        // (12-20 dev) the fixed timer yields to a later mem.duskUntil (夕 S3's 召唤/刷新 pushes it back)
                        start_countdown(b4, t, s);
                        let seq = b4.units[t].deploy_seq;
                        let at = b4.time + s;
                        b4.units[t].mem.insert("expiresAt".into(), serde_json::json!(at));
                        b4.after(s, Rc::new(move |b5: &mut Battle, _h: &crate::sim::hooks::SchedRef| {
                            if !b5.units[t].alive || b5.units[t].deploy_seq != seq || num(b5.units[t].mem.get("duskUntil"), 0.0) > b5.time + 1e-6 { return; }
                            b5.retreat(t, "expired", true, false);
                        }), Owner::Unit(t), false);
                    }), 0.0, Owner::Unit(t), false);
                })),
                ..Default::default()
            }
        }
        // seaborn (斯卡蒂的海嗣, 浊心斯卡蒂 远古血亲): no attack; while its owner runs the generic kit, its life, its respawn and
        // a pulse a second (owner's skill on: true damage on its range + 鼓舞; else her trait's regeneration outside her range)
        "seaborn" => {
            let d = b.units[u].def.op_rc();
            let life = num(talent_with(&d, "duration").and_then(|bb| bb.get("duration").cloned()).as_ref(), 0.0);
            let heal_ratio = num(d.trait_bb.get("attack@atk_to_hp_recovery_ratio"), 0.0);
            let bb = d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default();
            let (dmg_scale, inspire) = (num(bb.get("atk_scale"), 0.0), num(bb.get("atk"), 0.0));
            crate::sim::content::Kit {
                skill: None,
                trait_: Some(crate::sim::content::ProfileOv { no_attack: Some(true), ..Default::default() }),
                install: Some(Rc::new(move |bt: &mut Battle, t: UId| {
                    bt.on("deploy", Rc::new(move |b4: &mut Battle, c: &mut Ctx| {
                        if c.unit != Some(t) { return; }
                        b4.units[t].mem.insert("pulseAcc".into(), serde_json::json!(0));
                        if !managed(b4, t) { schedule_lifetime(b4, t, life); }
                    }), 0.0, Owner::Unit(t), false);
                    enable_respawn(bt, t, true, true);
                    bt.on("tick", Rc::new(move |b4: &mut Battle, c: &mut Ctx| {
                        if !b4.units[t].alive || !b4.units[t].deployed || !b4.units[t].can_act() || managed(b4, t) { return; }
                        let acc = b4.units[t].mem.get("pulseAcc").and_then(|x| x.as_f64()).unwrap_or(0.0) + c.dt;
                        b4.units[t].mem.insert("pulseAcc".into(), serde_json::json!(acc));
                        if acc < 1.0 - 1e-9 { return; }
                        b4.units[t].mem.insert("pulseAcc".into(), serde_json::json!(acc - 1.0));
                        let o = b4.units[t].owner_unit.filter(|&o| b4.units[o].side == Side::Ally);
                        let atk = match b4.units[t].owner_unit { Some(ow) => b4.units[ow].s().atk, None => b4.units[t].s().atk };
                        let keys = b4.units[t].range_keys.clone();
                        let skill_on = o.map(|o| b4.units[o].alive && b4.units[o].skill.as_ref().map(|s| s.active && s.kind != "passive").unwrap_or(false)).unwrap_or(false);
                        if skill_on {
                            let foes: Vec<UId> = b4.enemies.iter().copied().filter(|&e| b4.units[e].alive && !b4.units[e].hidden && crate::sim::content::kits::body_in_range(b4, e, &keys)).collect();
                            for e in foes { b4.deal_damage(Some(t), e, crate::sim::attack::DmgOpts { amount: atk * dmg_scale, typ: "true".into(), is_skill: true, can_dodge: Some(false), tags: vec!["seaborn".into()], ..Default::default() }); }
                            if inspire > 0.0 {
                                let o = o.unwrap();
                                for a in crate::sim::content::kits::chess3::allies_in_grid(b4, t) {
                                    if a == t || a == o { continue; }
                                    let mut bs = BuffSpec::new(&format!("inspire:{}", b4.units[o].id)); bs.duration = Some(1.25); bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("atkFlat".into(), atk * inspire)]); bs.source = Some(t);
                                    b4.add_buff(a, bs);
                                }
                            }
                        } else if heal_ratio > 0.0 {
                            let owner_keys = o.filter(|&o| b4.units[o].alive && b4.units[o].deployed).map(|o| b4.units[o].range_keys.clone());
                            for a in crate::sim::content::kits::chess3::allies_in_grid(b4, t) {
                                if a == t { continue; }
                                if let Some(k) = &owner_keys { if k.contains(&(b4.units[a].tile_r * crate::sim::COLS + b4.units[a].tile_c)) { continue; } }
                                crate::sim::professions::bard_regen(b4, o.unwrap_or(t), a, atk * heal_ratio, 1.25);
                            }
                        }
                    }), 0.0, Owner::Unit(t), false);
                })),
                ..Default::default()
            }
        }
        // radiantSword (耀骑士临光 S3 “耀阳”): appear burst (true, owner ATK × atk_scale, stun; twice when the owner's last
        // deployed operator is 卡西米尔), the module's ×atk_scale on blocked enemies, leaves with the owner's skill
        "radiantSword" => {
            let d = b.units[u].def.op_rc();
            let grid: Vec<(f64, f64)> = d.skill.as_ref().and_then(|s| s.range_grid.clone()).unwrap_or_else(|| vec![(1.0, 0.0), (0.0, -1.0), (0.0, 0.0), (0.0, 1.0), (-1.0, 0.0)]);
            let blocked = super::kits::num(d.trait_bb.get("atk_scale"), 1.0);
            let bb = d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default();
            let (scale, stun) = (super::kits::num(bb.get("atk_scale"), 0.0), super::kits::num(bb.get("stun"), 0.0));
            let bound: Rc<std::cell::Cell<Option<u64>>> = Default::default();
            let (b1, b2) = (bound.clone(), bound);
            crate::sim::content::Kit {
                trait_: Some(crate::sim::content::ProfileOv { dmg_mul_fn: if blocked != 1.0 { Some(Rc::new(move |bt: &mut Battle, _u: UId, t: UId| if bt.units[t].blocked_by.is_some() { blocked } else { 1.0 })) } else { None }, ..Default::default() }),
                install: Some(Rc::new(move |bt: &mut Battle, t: UId| {
                    // bindToOwnerSkill
                    let b3 = b1.clone();
                    bt.on("deploy", Rc::new(move |b4: &mut Battle, c: &mut Ctx| {
                        if c.unit != Some(t) { return; }
                        let o = b4.units[t].owner_unit.filter(|&o| b4.units[o].side == Side::Ally);
                        b3.set(o.and_then(|o| b4.units[o].skill.as_ref().filter(|s| s.active && s.is_timed()).map(|s| s.activations)));
                    }), 0.0, Owner::Unit(t), false);
                    let b5 = b2.clone();
                    bt.on("skillEnd", Rc::new(move |b4: &mut Battle, c: &mut Ctx| {
                        if !b4.units[t].alive || c.unit != b4.units[t].owner_unit || b5.get().is_none() { return; }
                        let o = c.unit.unwrap();
                        if b4.units[o].skill.as_ref().map(|s| s.activations) == b5.get() { b4.retreat(t, "expired", true, false); }
                    }), 0.0, Owner::Unit(t), false);
                    // the appear burst
                    let grid = grid.clone();
                    bt.on("deploy", Rc::new(move |b4: &mut Battle, c: &mut Ctx| {
                        if c.unit != Some(t) { return; }
                        let key = format!("tokens:lastOp:{}", b4.units[t].owner_id.clone().unwrap_or_default());
                        let last = b4.mem.get(&key).and_then(|x| x.as_u64()).and_then(|id| b4.units.iter().position(|x| x.id as u64 == id));
                        let kaz = last.map(|l| b4.units[l].def.op().bonds.iter().any(|x| x == "kazimierzShip")).unwrap_or(false);
                        let atk = match b4.units[t].owner_unit { Some(o) => b4.units[o].s().atk, None => b4.units[t].s().atk };
                        let amount = atk * scale;
                        let hits = if kaz { 2 } else { 1 };
                        let keys = crate::sim::queries::absolute_range_keys(&grid, b4.units[t].tile_r, b4.units[t].tile_c, b4.units[t].dir, 0.0);
                        let victims: Vec<UId> = b4.enemies.clone().into_iter().filter(|&e| b4.units[e].alive && !b4.units[e].hidden && super::kits::body_in_range(b4, e, &keys)).collect();
                        for e in victims {
                            let mut i = 0;
                            while i < hits && b4.units[e].alive && amount > 0.0 {
                                b4.deal_damage(Some(t), e, crate::sim::attack::DmgOpts { amount, typ: "true".into(), is_skill: true, can_dodge: Some(false), tags: vec!["summon".into(), "burst".into()], ..Default::default() });
                                i += 1;
                            }
                            if stun > 0.0 && b4.units[e].alive { b4.apply_status(e, "stun", crate::sim::status::StatusOpts { duration: Some(stun), source: Some(t), ..Default::default() }); }
                        }
                    }), 0.0, Owner::Unit(t), false);
                })),
                ..Default::default()
            }
        }
        // paperDoll (风丸 S2 纸偶): on each deployment, unless its summoner runs a hand-authored kit (managed: that kit's
        // 折纸生花 does it), its ATK × damage_scale arts on the enemies of the 3×3 around it (burst)
        "paperDoll" => {
            let scale = b.units[u].def.op().talents.iter().find(|t| t.bb.contains_key("damage_scale")).map(|t| crate::sim::content::kits::num(t.bb.get("damage_scale"), 0.0)).unwrap_or(0.0);
            crate::sim::content::Kit {
                skill: None,
                install: Some(Rc::new(move |bt: &mut Battle, t: UId| {
                    bt.on("deploy", Rc::new(move |b4: &mut Battle, c: &mut Ctx| {
                        if c.unit != Some(t) { return; }
                        let managed = b4.units[t].owner_unit.and_then(|o| b4.units[o].kit.clone()).map(|k| !k.generic).unwrap_or(false);
                        if !(scale > 0.0) || managed { return; }
                        const GRID_3X3: [(f64, f64); 9] = [(1.0, -1.0), (1.0, 0.0), (1.0, 1.0), (0.0, -1.0), (0.0, 0.0), (0.0, 1.0), (-1.0, -1.0), (-1.0, 0.0), (-1.0, 1.0)];
                        let keys = { let x = &b4.units[t]; crate::sim::queries::absolute_range_keys(&GRID_3X3, x.tile_r, x.tile_c, x.dir, 0.0) };
                        let victims: Vec<UId> = b4.enemies.iter().copied().filter(|&e| b4.units[e].alive && !b4.units[e].hidden && crate::sim::content::kits::body_in_range(b4, e, &keys)).collect();
                        let amount = b4.units[t].s().atk * scale;
                        for e in victims {
                            if b4.units[e].alive && amount > 0.0 { b4.deal_damage(Some(t), e, crate::sim::attack::DmgOpts { amount, typ: "arts".into(), is_skill: true, can_dodge: Some(false), tags: vec!["summon".into(), "burst".into()], ..Default::default() }); }
                        }
                    }), 0.0, Owner::Unit(t), false);
                })),
                ..Default::default()
            }
        }
        // the band map characters (Touch 外勤医疗): content/misc.rs
        "reserveMedic" | "touch" => super::misc::map_char_kit(b, u, &name),
        // manifold (缪尔赛思 净水即生命 流形): the copy skill (toggle, never auto-cast: started by the install tick once an
        // operator to copy exists), no attack before its first copy, the per-deployment reset to the uncopied 流形, the
        // module's damage cut from the enemies it blocks. The copy / steal / split / respawn of a summoner with a
        // hand-authored kit (managed) are that kit's (kits/batch_d/mlyss.rs); the unmanaged paths (a generic-kit owner) are todo.
        "manifold" => {
            let d = b.units[u].def.op_rc();
            let guard_mul = num(talent_with(&d, "damage_scale").and_then(|bb| bb.get("damage_scale").cloned()).as_ref(), 1.0);
            let respawn = num(talent_with(&d, "scale").and_then(|bb| bb.get("interval").cloned()).as_ref(), 0.0);
            let sp_cost = d.skill.as_ref().map(|s| s.sp_cost).filter(|x| x.is_finite()).unwrap_or(0.0);
            let init_sp = crate::jsmath::min(sp_cost, d.skill.as_ref().map(|s| s.init_sp).filter(|x| x.is_finite()).unwrap_or(0.0));
            let sk = crate::sim::skills::SkillSpec {
                kind: Some("toggle".into()), trigger_rule: Some("NEVER".into()), sp_type: Some("time".into()), sp_cost: Some(sp_cost), init_sp: Some(init_sp),
                on_start: Some(Rc::new(|bt: &mut Battle, c: &mut crate::sim::skills::SkillCtx| {
                    let t = c.unit;
                    if crate::jsv::truthy(bt.units[t].mem.get("noCopy")) || managed(bt, t) { return; }
                    todo!("manifold copy without a hand-authored owner kit (applyManifoldCopy)");
                })),
                ..Default::default()
            };
            crate::sim::content::Kit {
                skill: Some(Rc::new(sk)),
                trait_: Some(crate::sim::content::ProfileOv {
                    no_attack: Some(true),
                    after_hit: Some(Rc::new(|bt: &mut Battle, t: UId, _tg: Option<UId>, _d: f64, _x: f64, _y: f64| {
                        if !crate::jsv::truthy(bt.units[t].mem.get("copy")) || managed(bt, t) { return; }
                        todo!("manifold steal without a hand-authored owner kit");
                    })),
                    ..Default::default()
                }),
                install: Some(Rc::new(move |bt: &mut Battle, t: UId| {
                    // (stateOf(battle).spawningClone: only this kit's own split sets it — unmanaged, todo)
                    // the uncopied 流形: every (re)deployment starts from it again
                    let base0 = bt.units[t].base.clone();
                    let grid0 = bt.units[t].range_grid.clone();
                    let prof0 = bt.units[t].profile.clone();
                    bt.on("deploy", Rc::new(move |b4: &mut Battle, c: &mut Ctx| {
                        if c.unit != Some(t) || crate::jsv::truthy(b4.units[t].mem.get("isClone")) { return; }
                        if crate::jsv::truthy(b4.units[t].mem.get("copy")) || crate::jsv::truthy(b4.units[t].mem.get("mlyss")) {
                            { let x = &mut b4.units[t].base; x.max_hp = base0.max_hp; x.atk = base0.atk; x.def = base0.def; x.res = base0.res; x.block_cnt = base0.block_cnt; x.bat = base0.bat; x.aspd = base0.aspd; }
                            if let (Some(p0), Some(cur)) = (&prof0, b4.units[t].profile.clone()) {
                                let mut p = (*cur).clone();
                                p.attack = p0.attack.clone(); p.projectile = p0.projectile.clone(); p.can_hit_fly = p0.can_hit_fly; p.dmg_type = p0.dmg_type.clone();
                                p.heal = p0.heal.clone(); p.no_attack = p0.no_attack; p.no_attack_unless_skill = p0.no_attack_unless_skill;
                                b4.units[t].profile = Some(Rc::new(p));
                            }
                            // unit.rangeGrid !== defaults.rangeGrid (a copy assigned the source's grid array: mem.rangeCopied)
                            if crate::jsv::truthy(b4.units[t].mem.remove("rangeCopied").as_ref()) { b4.units[t].range_grid = grid0.clone(); b4.refresh_range(t); }
                            b4.remove_buff_key(t, "mlyss:steal");
                            b4.remove_buff_key(t, "mlyss:stolen");
                            b4.units[t].mark_dirty();
                            let mh = b4.units[t].s().max_hp; b4.units[t].hp = mh;
                        }
                        b4.units[t].mem.insert("copy".into(), serde_json::Value::Null);
                        b4.units[t].mem.insert("mlyss".into(), serde_json::Value::Null);
                        if let Some(o) = b4.units[t].owner_unit.filter(|&o| b4.units[o].side == Side::Ally) {
                            if b4.units[o].profile.as_ref().and_then(|p| p.sub.as_deref()) == Some("tactician") { b4.units[o].reinforcement = Some(t); }
                        }
                        // (the first-deployment SP of an unmanaged 流形: its hand-authored owner kit grants it otherwise)
                        let first = talent_with(b4.units[t].def.op(), "sp").map(|bb| num(bb.get("sp"), 0.0)).unwrap_or(0.0);
                        if first > 0.0 && !crate::jsv::truthy(b4.units[t].mem.get("firstSpDone")) && !managed(b4, t) && b4.units[t].skill.is_some() { todo!("manifold first-deployment SP without a hand-authored owner kit"); }
                    }), 20.0, Owner::Unit(t), false);
                    // copy skill: starts once ready AND an operator to copy exists (both modes)
                    if !crate::jsv::truthy(bt.units[t].mem.get("noCopy")) {
                        bt.on("tick", Rc::new(move |b4: &mut Battle, _c: &mut Ctx| {
                            let ok = match b4.units[t].skill.as_ref() { Some(s) => !s.active && s.ready(), None => false };
                            if !ok || !b4.units[t].alive || !b4.units[t].deployed || b4.skill_op_cooling(t) || !b4.units[t].can_act() || b4.units[t].s().flags.has("silence") { return; }
                            if pick_copy_target(b4, t).is_some() { b4.skill_activate(t, "MLYSS_WTRMAN", false); }
                        }), 0.0, Owner::Unit(t), false);
                    }
                    // module 梳妆流形: 援军受到来自自身阻挡单位的伤害降低15%
                    if guard_mul != 1.0 {
                        bt.on("hit", Rc::new(move |b4: &mut Battle, c: &mut Ctx| {
                            if c.target == Some(t) { if let Some(s) = c.source { if b4.units[s].blocked_by == Some(t) { if let Some(dm) = &c.info { dm.borrow_mut().mul *= guard_mul; } } } }
                        }), 0.0, Owner::Unit(t), false);
                    }
                    // like the 缪尔赛思 kit: no respawn while its summoner is down — enableRespawn unlessManaged
                    if respawn > 0.0 {
                        bt.on("death", Rc::new(move |b4: &mut Battle, c: &mut Ctx| {
                            if c.unit != Some(t) || b4.finished || crate::jsv::truthy(b4.units[t].mem.get("isClone")) || managed(b4, t) { return; }
                            todo!("manifold respawn without a hand-authored owner kit");
                        }), -10.0, Owner::Unit(t), false);
                    }
                })),
                ..Default::default()
            }
        }
        // catShield (爬行号·防护单元, 凯瑟琳 定向支援信号, a hand piece): the operator on its range gets a shield of the owner's
        // max HP × max_shield_ratio when it takes it, refilled every `every` s after `interval` s without a hit (at the
        // owner's S overwrite_ratio while her timed skill runs); one device per operator (stateOf.catTargets); 无敌
        "catShield" => {
            let d = b.units[u].def.op_rc();
            let t = talent_with(&d, "max_shield_ratio").unwrap_or_default();
            let idle = num(t.get("interval"), 0.0);
            let every = num(t.get("catsld_t_1[timer][interval].interval"), 1.0);
            let max_ratio = num(t.get("max_shield_ratio"), 0.0);
            let refill = num(t.get("shield_ratio_each_trigger"), 0.0);
            crate::sim::content::Kit {
                skill: None,
                trait_: Some(crate::sim::content::ProfileOv { no_attack: Some(true), ..Default::default() }),
                install: Some(Rc::new(move |bt: &mut Battle, t: UId| {
                    if !bt.ext.contains_key("tokens:catTargets") { let m: Rc<std::cell::RefCell<Vec<(UId, UId)>>> = Default::default(); bt.ext.insert("tokens:catTargets", m); }
                    let st = bt.ext.get("tokens:catTargets").cloned().and_then(|x| x.downcast::<std::cell::RefCell<Vec<(UId, UId)>>>().ok()).unwrap();
                    let mut bs = BuffSpec::new("token:catDevice"); bs.flags = Some(Flags::of(&["invulnerable"])); bs.persist = true; bs.allow_dead = true;
                    bt.add_buff(t, bs);
                    let target: Rc<std::cell::Cell<Option<UId>>> = Default::default();
                    let owner_hp = move |b4: &mut Battle| -> f64 { match b4.units[t].owner_unit.filter(|&o| b4.units[o].side == Side::Ally) { Some(o) => b4.units[o].s().max_hp, None => b4.units[t].s().max_hp } };
                    let valid = |b4: &Battle, a: UId| { let x = &b4.units[a]; x.alive && x.deployed && x.kind == Kind::Op };
                    let holder_of = |st: &std::cell::RefCell<Vec<(UId, UId)>>, a: UId| st.borrow().iter().find(|x| x.0 == a).map(|x| x.1);
                    let (st1, tg1) = (st.clone(), target.clone());
                    let pick = Rc::new(move |b4: &mut Battle| -> Option<UId> {
                        let mut best = None;
                        for k in b4.units[t].range_keys.clone() {
                            let a = match b4.unit_at(k / crate::sim::COLS, k % crate::sim::COLS) { Some(a) => a, None => continue };
                            if !valid(b4, a) || b4.units[a].owner_id != b4.units[t].owner_id { continue; }
                            if let Some(h) = holder_of(&st1, a) { if h != t && b4.units[h].alive { continue; } } // 装置效果不叠加
                            best = Some(a);
                            break;
                        }
                        if let Some(old) = tg1.get() { if holder_of(&st1, old) == Some(t) { st1.borrow_mut().retain(|x| x.0 != old); } }
                        tg1.set(best);
                        if let Some(a) = best { let mut m = st1.borrow_mut(); m.retain(|x| x.0 != a); m.push((a, t)); }
                        best
                    });
                    let give = Rc::new(move |b4: &mut Battle, a: UId, amount: f64| {
                        let cap = owner_hp(b4) * max_ratio;
                        if !(cap > 0.0) || !(amount > 0.0) { return; }
                        if let Some(bf) = b4.units[a].find_buff(CAT_SHIELD_KEY) {
                            { let mut x = bf.borrow_mut(); x.shield = crate::jsmath::min(cap, x.shield + amount); }
                            b4.units[a].mark_dirty();
                        } else {
                            let mut bs = BuffSpec::new(CAT_SHIELD_KEY); bs.shield = Some(crate::jsmath::min(cap, amount)); bs.duration = Some(f64::INFINITY); bs.visible = true; bs.source = Some(t);
                            b4.add_buff(a, bs);
                        }
                    });
                    let (p1, g1) = (pick.clone(), give.clone());
                    let connect = Rc::new(move |b4: &mut Battle| { if let Some(a) = p1(b4) { let v = owner_hp(b4) * max_ratio; g1(b4, a, v); } });
                    let c1 = connect.clone();
                    bt.on("deploy", Rc::new(move |b4: &mut Battle, c: &mut Ctx| { if c.unit == Some(t) { c1(b4); } }), 0.0, Owner::Unit(t), false);
                    let (c2, g2, tg2) = (connect, give, target.clone());
                    bt.every(every, Rc::new(move |b4: &mut Battle, _h: &crate::sim::hooks::SchedRef| {
                        if !b4.units[t].alive || !b4.units[t].deployed { return; }
                        let a = match tg2.get() { Some(a) if valid(b4, a) => a, _ => { c2(b4); return; } };
                        // (12-20 dev) the link breaks when its operator leaves the device's range alive: that shield goes
                        let k = b4.units[a].tile_r * crate::sim::COLS + b4.units[a].tile_c;
                        if !b4.units[t].range_keys.contains(&k) {
                            if let Some(bf) = b4.units[a].find_buff(CAT_SHIELD_KEY) { if bf.borrow().source == Some(t) { b4.remove_buff(a, &bf); } }
                            c2(b4); return;
                        }
                        let o = b4.units[t].owner_unit.filter(|&o| b4.units[o].side == Side::Ally);
                        let skill_on = o.map(|o| b4.units[o].alive && b4.units[o].skill.as_ref().map(|s| s.active && s.is_timed()).unwrap_or(false)).unwrap_or(false);
                        let rate = if skill_on { num(b4.units[o.unwrap()].skill.as_ref().and_then(|s| s.bb.get("overwrite_ratio")), refill) } else { refill };
                        if skill_on || b4.time - b4.units[a].last_hit_at >= idle - 1e-9 { let v = owner_hp(b4) * rate * every; g2(b4, a, v); }
                    }), Owner::Unit(t), false);
                    let (st3, tg3) = (st, target);
                    bt.on("death", Rc::new(move |_b4: &mut Battle, c: &mut Ctx| {
                        if c.unit != Some(t) { return; }
                        if let Some(old) = tg3.get() { if holder_of(&st3, old) == Some(t) { st3.borrow_mut().retain(|x| x.0 != old); } }
                    }), 0.0, Owner::Unit(t), false);
                })),
                ..Default::default()
            }
        }
        // wolfPack (伺夜's 狼群 placed as a board piece): content/kits/vigil.rs, next to the 伺夜 kit's own pack
        "wolfPack" => super::kits::vigil::wolf_piece_kit(b, u),
        o => todo!("token kit {} ({}) (content/tokens.js)", id, o),
    }
}

/// tokens.js pickCopyTarget(battle, unit): the operator a 流形 copies — the nearest (Chebyshev tiles) living operator of
/// its player on the field, not the summoner; ties → higher base ATK → lower id
pub fn pick_copy_target(b: &Battle, t: UId) -> Option<UId> {
    let mut best: Option<(UId, [f64; 3])> = None;
    for &a in &b.ally_units {
        let x = &b.units[a];
        if x.kind != Kind::Op || !x.alive || !x.deployed || x.removed || x.hidden || Some(a) == b.units[t].owner_unit || x.owner_id != b.units[t].owner_id { continue; }
        let d = ((x.tile_r - b.units[t].tile_r).abs()).max((x.tile_c - b.units[t].tile_c).abs()) as f64;
        let s = [d, -x.base.atk, x.id as f64];
        let less = match &best { None => true, Some((_, bs)) => { let mut l = false; for i in 0..3 { if s[i] < bs[i] { l = true; break; } if s[i] > bs[i] { break; } } l } };
        if less { best = Some((a, s)); }
    }
    best.map(|x| x.0)
}

/// tokens.js ensureReinforcement(battle, owner, tokenId): the tactician's 援军 is its real talent token — the living one,
/// the waiting one redeployed, else a fresh summon on the tactical point the player chose (the board piece's tile, else
/// the last one's) or the shared tactical point
fn ensure_reinforcement(b: &mut Battle, owner: UId, token_id: &str) -> Option<UId> {
    // (split 流形 clones — `isClone` / the 缪尔赛思 kit's `mlyssClone` — are never the 援军)
    let mine: Vec<UId> = b.ally_units.iter().copied().filter(|&t| { let x = &b.units[t]; x.kind == Kind::Token && x.def_id == token_id && x.owner_unit == Some(owner)
        && !crate::jsv::truthy(x.mem.get("isClone")) && !crate::jsv::truthy(x.mem.get("mlyssClone")) }).collect();
    if let Some(l) = mine.iter().copied().find(|&t| b.units[t].alive) { b.units[owner].reinforcement = Some(l); return Some(l); }
    // a 狼群 in its 战术点形态 (wolfTacticalPoint): the 伺夜 kit is hand-authored, so the engine pairing never sees one
    if token_id == super::ids::token_id(b, "wolfPack") { todo!("ensureReinforcement for a 狼群 (wolfTacticalPoint)"); }
    if let Some(w) = mine.iter().copied().find(|&t| !b.units[t].alive && !b.units[t].removed) {
        if b.redeploy(w, true, None, false) { b.units[owner].reinforcement = Some(w); return Some(w); }
    }
    let in_range: Vec<i32> = { let x = &b.units[owner]; x.base_range_keys.clone().unwrap_or_else(|| x.range_keys.clone()) };
    let mut ord = mine.clone();
    // (b.uid != null) - (a.uid != null) || b.deploySeq - a.deploySeq
    ord.sort_by(|&a, &c| { let (x, y) = (&b.units[a], &b.units[c]);
        let k = (y.uid.is_some() as i32 - x.uid.is_some() as i32) as f64;
        crate::sim::queries::js_chain(&[k, y.deploy_seq as f64 - x.deploy_seq as f64]) });
    let prev = ord.iter().map(|&t| (b.units[t].home_r, b.units[t].home_c)).find(|&(r, c)| in_range.contains(&(r * crate::sim::COLS + c))
        && b.grid.in_rect(r, c) && !b.is_reserved_tile(r, c) && b.grid.can_stand(r, c, true));
    let best = match prev { Some(p) => p, None => b.find_tactical_point(owner)? };
    let t = b.spawn_token(owner, token_id, best.0, best.1, None);
    if t.is_some() { b.units[owner].reinforcement = t; }
    t
}

fn num(v: Option<&serde_json::Value>, d: f64) -> f64 { crate::sim::content::kits::num(v, d) }
/// talentWith(def, key): the first talent blackboard of `def` holding `key`
fn talent_with(d: &crate::sim::defs::OpDef, key: &str) -> Option<crate::sim::defs::Bb> {
    d.talents.iter().find(|t| t.bb.get(key).map(|x| !x.is_null()).unwrap_or(false)).map(|t| t.bb.clone())
}
/// managed(u): the summoner runs a hand-authored kit (its owner-coupled effects are that kit's job)
fn managed(b: &Battle, u: UId) -> bool {
    match b.units[u].owner_unit { Some(o) => b.units[o].kit.as_ref().map(|k| !k.generic).unwrap_or(false), None => false }
}
/// enableRespawn(battle, unit, { delay: u.base.respawnTime, onExpire, unlessManaged }): a placeable token comes back on its
/// own tile `delay` s after it was killed (or expired), paying its cost
fn enable_respawn(b: &mut Battle, unit: UId, on_expire: bool, unless_managed: bool) {
    b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        if c.unit != Some(unit) || bt.finished || crate::jsv::truthy(bt.units[unit].mem.get("isClone")) || (unless_managed && managed(bt, unit)) { return; }
        if crate::jsv::truthy(bt.units[unit].mem.get("replaced")) { bt.units[unit].mem.insert("replaced".into(), serde_json::json!(false)); return; }
        let r = c.reason.clone().unwrap_or_default();
        if !(r == "killed" || (on_expire && r == "expired")) { return; }
        let d = bt.units[unit].base.respawn_time;
        let d = if d.is_finite() { d } else { -1.0 };
        if !(d >= 0.0) { return; }
        bt.units[unit].removed = false;
        let at = bt.time + d;
        bt.units[unit].mem.insert("respawnAt".into(), serde_json::json!(at));
        bt.every(0.25, Rc::new(move |b2: &mut Battle, sched: &crate::sim::hooks::SchedRef| {
            if b2.units[unit].alive || b2.units[unit].removed { sched.borrow_mut().cancelled = true; return; }
            let ra = b2.units[unit].mem.get("respawnAt").and_then(|x| x.as_f64()).unwrap_or(f64::NAN);
            if b2.time + 1e-9 < ra { return; }
            if b2.redeploy(unit, false, None, false) { sched.borrow_mut().cancelled = true; }
        }), Owner::Unit(unit), false);
    }), -10.0, Owner::Unit(unit), false);
}

/// tokens.js startCountdown(battle, unit, seconds): a countdown summon's (COUNTDOWN_SUMMONS) life on the field starts — its
/// bar (Unit.countdown) runs out `seconds` from now, and it holds 无敌 + 禁疗 from then on. Any other unit: false.
pub fn start_countdown(b: &mut Battle, unit: UId, seconds: f64) -> bool {
    let s = if seconds.is_finite() { seconds } else { 0.0 };
    if !super::ids::is_countdown_summon(b, &b.units[unit].def_id) || !(s > 0.0) { return false; }
    let t = b.time;
    b.units[unit].countdown = Some((t, t + s));
    if b.units[unit].find_buff(COUNTDOWN_KEY).is_none() {
        let mut bs = BuffSpec::new(COUNTDOWN_KEY); bs.flags = Some(Flags::of(&["invulnerable", "noHeal", "healFree"])); bs.persist = true; bs.allow_dead = true;
        b.add_buff(unit, bs);
    }
    true
}
const COUNTDOWN_KEY: &str = "token:countdown";
/// tokens.js CAT_SHIELD_KEY (凯瑟琳 S1 岁月锻打 tests it)
const CAT_SHIELD_KEY: &str = "cathy:shield";

/// tokens.js scheduleLifetime(battle, unit, seconds): withdraw `seconds` after this deployment (a countdown summon's bar
/// runs with it)
fn schedule_lifetime(b: &mut Battle, unit: UId, seconds: f64) {
    let s = if seconds.is_finite() { seconds } else { 0.0 };
    if !(s > 0.0) { return; }
    start_countdown(b, unit, s);
    let seq = b.units[unit].deploy_seq;
    let at = b.time + s;
    b.units[unit].mem.insert("expiresAt".into(), serde_json::json!(at));
    b.after(s, Rc::new(move |bt: &mut Battle, _h: &crate::sim::hooks::SchedRef| {
        if bt.units[unit].alive && bt.units[unit].deploy_seq == seq { bt.retreat(unit, "expired", true, false); }
    }), Owner::Unit(unit), false);
}

const DOCK_RETRY: f64 = 0.5;
/// tokens.js tokenSources(battle, tokenId, owner): how the owner's loadout makes the token (skill / talent / display …)
fn token_sources(b: &Battle, token: UId, owner: UId) -> Vec<String> {
    let tid = b.units[token].def_id.clone();
    let raw = b.units[token].def.op().v.get("raw").cloned().unwrap_or(serde_json::Value::Null);
    token_sources_raw(b, &tid, &raw, owner)
}
/// tokenSources of token id `tid` whose raw record is `raw` (its `variants`)
fn token_sources_raw(b: &Battle, tid: &str, raw: &serde_json::Value, owner: UId) -> Vec<String> {
    let od = b.units[owner].def.op();
    let oid = od.v.get("tokenOwner").and_then(|x| x.as_str()).map(|s| s.to_string()).unwrap_or_else(|| b.units[owner].def_id.clone());
    let vs = raw.get("variants").filter(|v| v.is_object());
    let own = vs.and_then(|v| v.get(&oid).or_else(|| oid.strip_suffix("_b").and_then(|p| v.get(&format!("{}_a", p)))));
    let own = match own { Some(o) => o, None => return vec![] };
    let strs = |v: Option<&serde_json::Value>| v.and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect::<Vec<_>>());
    // getToken(tokenId, owner.defId, owner.def.loadout): a 自选 owner's by its owner form (getDiyToken)
    let d = if od.loadout.get("diy").map(|x| x.is_object()).unwrap_or(false) { b.data.get_token_of(tid, od) } else {
        let lo = b.data.loadouts.get(&b.units[owner].def_id).cloned().unwrap_or_default();
        b.data.tokens.get(&format!("{}|{}|{}", tid, b.units[owner].def_id, lo)).cloned()
    };
    strs(d.as_ref().and_then(|d| d.v.get("sources"))).or_else(|| strs(own.get("sources"))).unwrap_or_default()
}
/// tokens.js pieceSource(battle, u): a placed token piece of an operator — 'skill' (a skill summon), 'none', or None
fn piece_source(b: &Battle, u: UId) -> Option<&'static str> {
    let x = &b.units[u];
    let owner = x.owner_unit?;
    if x.kind != Kind::Token || x.uid.is_none() || b.units[owner].kind != Kind::Op { return None; }
    if x.def.op().v.get("raw").and_then(|r| r.get("placeable")).and_then(|v| v.as_bool()) != Some(true) { return None; }
    let src = token_sources(b, u, owner);
    if src.iter().any(|s| s == "talent") { return None; }
    if src.iter().any(|s| s == "skill") { return Some("skill"); }
    if src.is_empty() { None } else { Some("none") }
}
/// tokens.js dockSkillSummons(battle): placed skill-summon pieces wait docked on their tiles (SKILL_SUMMON_START_DEPLOY:
/// they still deploy at the start); a piece the owner's loadout does not make never deploys
fn dock_skill_summons(b: &mut Battle) {
    for i in 0..b.ally_units.len() {
        let u = b.ally_units[i];
        match piece_source(b, u) {
            Some("none") => { b.units[u].defer_deploy = true; }
            Some("skill") => {
                b.units[u].mem.insert("docked".into(), true.into());
                b.units[u].mem.insert("readyAt".into(), (-1e300).into());
                b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    if c.unit != Some(u) || bt.finished { return; }
                    bt.units[u].removed = false;
                    let at = bt.time + crate::jsmath::max(0.0, bt.units[u].base.respawn_time);
                    bt.units[u].mem.insert("readyAt".into(), at.into());
                    deploy_docked(bt, u);
                }), -10.0, Owner::Unit(u), false);
                b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                    if c.unit.is_some() && c.unit == bt.units[u].owner_unit && !bt.finished { deploy_docked(bt, u); }
                }), 0.0, Owner::Unit(u), false);
            }
            _ => {}
        }
    }
}
/// tokens.js deployDocked(battle, u): the docked piece takes its tile when its owner holds one and it is ready (retried)
pub fn deploy_docked(b: &mut Battle, u: UId) -> bool {
    let owner = match b.units[u].owner_unit { Some(o) => o, None => return false };
    let did = b.units[u].def_id.clone();
    let have = b.units[owner].mem.get("summonStock").and_then(|s| s.get(&did)).and_then(|x| x.as_f64()).unwrap_or(0.0);
    if !(have > 0.0) || b.units[u].alive || b.units[u].removed || b.finished || !b.units[owner].alive { return false; }
    let wait = b.units[u].mem.get("readyAt").and_then(|x| x.as_f64()).unwrap_or(-1e300) - b.time;
    if wait > 1e-9 || !b.redeploy(u, true, None, false) {
        if !crate::jsv::truthy(b.units[u].mem.get("dockRetry")) {
            b.units[u].mem.insert("dockRetry".into(), true.into());
            b.after(crate::jsmath::max(wait, DOCK_RETRY), Rc::new(move |bt: &mut Battle, _h: &crate::sim::hooks::SchedRef| { bt.units[u].mem.insert("dockRetry".into(), false.into()); deploy_docked(bt, u); }), Owner::Unit(u), false);
        }
        return false;
    }
    if let Some(m) = b.units[owner].mem.get_mut("summonStock").and_then(|s| s.as_object_mut()) { let v = m.get(&did).and_then(|x| x.as_f64()).unwrap_or(0.0) - 1.0; m.insert(did, v.into()); }
    true
}
/// tokens.js releaseSkillSummon(battle, owner, tokenId, { cap }): +1 in stock (≤ cap); its placed piece deploys now if it can
pub fn release_skill_summon(b: &mut Battle, owner: UId, token_id: &str, cap: f64) -> Option<UId> {
    let pieces: Vec<UId> = b.ally_units.iter().copied().filter(|&t| { let x = &b.units[t]; x.kind == Kind::Token && x.def_id == token_id && x.owner_unit == Some(owner) && crate::jsv::truthy(x.mem.get("docked")) }).collect();
    if pieces.is_empty() { return None; }
    let cap = crate::jsmath::max(1.0, if cap.is_finite() { cap.floor() } else { 1.0 });
    let m = b.units[owner].mem.entry("summonStock".to_string()).or_insert_with(|| serde_json::json!({}));
    if !m.is_object() { *m = serde_json::json!({}); }
    let cur = m.get(token_id).and_then(|x| x.as_f64()).unwrap_or(0.0);
    m[token_id] = crate::jsmath::min(cap, cur + 1.0).into();
    for p in pieces { if deploy_docked(b, p) { return Some(p); } }
    None
}
