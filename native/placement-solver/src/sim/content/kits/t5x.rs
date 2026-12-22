//! Tier-5 chess-id kits (shared/tier5.js conventions): 5_12 dusk (夕, S2 only), 5_05 ulpia (乌尔比安, S3 only).
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::defs::Grid;
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::skills::{CastVal, SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use serde_json::{json, Value};
use std::rc::Rc;

/// tier5 num(v, d): numbers only (no string parsing)
fn num5(v: Option<&Value>, d: f64) -> f64 { v.and_then(|x| x.as_f64()).filter(|x| x.is_finite()).unwrap_or(d) }
/// tier5 talent(chess, i): the bb of the talent with index i
fn talent5(chess: &Value, i: i64) -> Value { talent_rec5(chess, i).and_then(|t| t.get("bb").cloned()).unwrap_or(Value::Object(Default::default())) }
fn talent_rec5(chess: &Value, i: i64) -> Option<Value> { chess.get("talents").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|t| t.get("index").and_then(|x| x.as_i64()) == Some(i)).cloned()) }
/// tier5 mods(m): drop zero / non-finite entries
fn mods5(m: &[(&str, f64)]) -> Mods { m.iter().filter(|(_, v)| v.is_finite() && *v != 0.0).map(|(k, v)| (k.to_string(), *v)).collect() }
fn grid_v(v: Option<&Value>) -> Option<Grid> { v.and_then(|g| g.as_array()).map(|a| a.iter().map(|p| (p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0))).collect()) }
/// tier5 skillGrid(chess, def): def.skill.rangeGrid ?? chess.skill.rangeGrid
fn skill_grid5(b: &Battle, u: UId, chess: &Value) -> Option<Grid> {
    grid_v(b.units[u].def.op().v.get("skill").and_then(|s| s.get("rangeGrid")).filter(|x| !x.is_null())).or_else(|| grid_v(chess.get("skill").and_then(|s| s.get("rangeGrid")).filter(|x| !x.is_null())))
}
/// tier5 on(u)
fn on5(b: &Battle, u: UId) -> bool { let x = &b.units[u]; x.alive && x.deployed && !x.removed }
/// tier5 selectedId(chess, def)
fn selected5(b: &Battle, u: UId, chess: &Value) -> Option<String> {
    chess.get("skill").and_then(|s| s.get("skillId")).and_then(|x| x.as_str()).map(|s| s.to_string()).or_else(|| b.units[u].def.op().skill.as_ref().map(|s| s.id.clone()))
}
/// tier5 moduleRangeUp(battle, unit, chess): the module's range grid, else a permanent rangeExtend +1
pub fn module_range_up(b: &mut Battle, unit: UId, chess: &Value) {
    let golden = crate::jsv::truthy(chess.get("isGolden"));
    let desc = chess.get("trait").and_then(|t| t.get("moduleDesc")).and_then(|x| x.as_str()).unwrap_or("");
    if !golden || !desc.contains("攻击范围扩大") { return; }
    let m = chess.get("module");
    let rec = match m { Some(m) if crate::jsv::truthy(m.get("active")) && crate::jsv::truthy(m.get("id")) => chess.get("modules").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|x| x.get("uniEquipId") == m.get("id")).cloned()), _ => None };
    let g = rec.and_then(|r| r.get("talentChanges").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|t| t.get("talentIndex").and_then(|x| x.as_i64()) == Some(-1) && t.get("rangeGrid").and_then(|x| x.as_array()).map(|x| !x.is_empty()).unwrap_or(false)).cloned()));
    if let Some(g) = g.and_then(|t| grid_v(t.get("rangeGrid"))) { b.units[unit].range_grid = g; b.refresh_range(unit); return; }
    let mut bs = BuffSpec::new("t5:moduleRange"); bs.mods = Some(vec![("rangeExtend".into(), 1.0)]); bs.persist = true; bs.allow_dead = true;
    b.add_buff(unit, bs);
}
/// tier5 permBuff(battle, unit, key, m)
fn perm_buff(b: &mut Battle, unit: UId, key: &str, m: Mods) { if m.is_empty() { return; } let mut bs = BuffSpec::new(key); bs.mods = Some(m); bs.persist = true; bs.allow_dead = true; b.add_buff(unit, bs); }

fn free_ground(b: &Battle, r: i32, c: i32) -> bool { b.grid.in_rect(r, c) && b.grid.can_stand(r, c, false) && !b.grid.is_obstacle(r, c) && !b.is_reserved_tile(r, c) }

/// 5_12 夕: S2 (all in range, no splash, ×damage on low-HP targets), 化境 kill stacks, 点睛 小自在 on the first attack's target
pub fn dusk(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let bb = Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let sid = selected5(b, u, &chess);
    if sid.as_deref() != Some("skchr_dusk_2") { todo!("dusk skill {:?}", sid); }
    let (t0, t1) = (talent5(&chess, 0), talent5(&chess, 1));
    let token_id: String = talent_rec5(&chess, 1).and_then(|t| t.get("tokenKey").and_then(|x| x.as_str()).map(|s| s.to_string()))
        .or_else(|| chess.get("tokens").and_then(|x| x.as_array()).and_then(|a| a.first()).and_then(|x| x.as_str()).map(|s| s.to_string()))
        .unwrap_or_else(|| "token_10015_dusk_drgn".into());
    let token_dur = num5(t1.get("attack@tokenduration"), 25.0);
    let g = skill_grid5(b, u, &chess);
    let s2 = SkillSpec { kind: Some("duration".into()), mods: Some(mods5(&[("atkPct", num5(bb.get("atk"), 0.0)), ("aspd", num5(bb.get("attack_speed"), 0.0))])),
        targeting: Some(Targeting { range_grid: g, all_in_range: Some(true), ..Default::default() }),
        attack: Some(ProfileOv { splash_radius: Some(0.0), ..Default::default() }), ..Default::default() };
    let skill = super::select_spec(b, u, None, vec![("skchr_dusk_2", s2)]);
    // summon(battle, unit, r, c): 小自在 on (r, c), or move / refresh hers
    let summon: Rc<dyn Fn(&mut Battle, UId, i32, i32)> = { let token_id = token_id.clone(); Rc::new(move |bt: &mut Battle, unit: UId, r: i32, c: i32| {
        let mine = bt.ally_units.iter().copied().find(|&x| { let t = &bt.units[x]; t.kind == Kind::Token && t.owner_unit == Some(unit) && t.def_id == token_id && t.alive && t.deployed });
        if let Some(m) = mine {
            if bt.units[m].tile_r != r || bt.units[m].tile_c != c {
                if !free_ground(bt, r, c) || !bt.relocate(m, r, c) { return; }
            }
            let until = bt.time + token_dur;
            bt.units[m].mem.insert("duskUntil".into(), json!(until));
            return;
        }
        if !free_ground(bt, r, c) { return; }
        let tk = match bt.spawn_token(unit, &token_id, r, c, None) { Some(t) => t, None => return };
        let until = bt.time + token_dur;
        bt.units[tk].mem.insert("duskUntil".into(), json!(until));
        bt.after(token_dur, expire_fn(tk), Owner::Unit(tk), false);
    }) };
    let (t0_cap, t0_atk) = (crate::jsmath::max(1.0, num5(t0.get("max_stack_cnt"), 15.0)), num5(t0.get("atk"), 0.0));
    let (cut, mul) = (num5(bb.get("hp_ratio"), 0.5), num5(bb.get("damage_scale"), 1.0));
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 化境
                bt.on("kill", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let k = match c.killer { Some(k) => k, None => return };
                    let v = match c.victim { Some(v) => v, None => return };
                    if b2.units[v].side != Side::Enemy || !(k == unit || (b2.units[k].kind == Kind::Token && b2.units[k].owner_unit == Some(unit))) || !on5(b2, unit) { return; }
                    let mut bs = BuffSpec::new("dusk:realm"); bs.refresh = Some(Refresh::Stack); bs.max_stacks = Some(t0_cap); bs.mods = Some(vec![("atkPct".into(), t0_atk)]);
                    b2.add_buff(unit, bs);
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 点睛
                bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { b2.units[unit].mem.insert("duskSummoned".into(), json!(false)); } }), 0.0, Owner::Unit(unit), false);
                let summon = summon.clone();
                bt.on("attack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.attacker != Some(unit) || crate::jsv::truthy(b2.units[unit].mem.get("duskSummoned")) { return; }
                    let t = match c.targets.iter().copied().find(|&x| b2.units[x].side == Side::Enemy) { Some(t) => t, None => return };
                    b2.units[unit].mem.insert("duskSummoned".into(), json!(true));
                    let (r, cc) = (crate::jsmath::round(b2.units[t].y) as i32, crate::jsmath::round(b2.units[t].x) as i32);
                    summon(b2, unit, r, cc);
                }), 0.0, Owner::Unit(unit), false);
            }),
        ],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            module_range_up(bt, unit, &chess);
            bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.source != Some(unit) || !b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) { return; }
                let d = match &c.info { Some(d) => d.clone(), None => return };
                if d.borrow().typ != "arts" { return; }
                let t = match c.target { Some(t) if b2.units[t].side == Side::Enemy => t, _ => return };
                if b2.units[t].hp_ratio() < cut { d.borrow_mut().mul *= mul; }
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}
/// dusk expire(battle, tk): retreat 小自在 once its (refreshable) time is up
fn expire_fn(tk: UId) -> crate::sim::hooks::SchedFn {
    Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
        if !bt.units[tk].alive { return; }
        let left = num5(bt.units[tk].mem.get("duskUntil"), 0.0) - bt.time;
        if left > 1e-6 { bt.after(left, expire_fn(tk), Owner::Unit(tk), false); } else { bt.retreat(tk, "expired", true, false); }
    })
}

/// tier5 isAbyssal(u): groupId 'abyssal' or the ABYSSAL charIds (abyssalOf() without data: the base set)
fn is_abyssal(b: &Battle, u: UId) -> bool {
    // abyssalOf(): on version data (this build) ABYSSAL_VERSION, which adds 安哲拉
    const ABYSSAL: [&str; 6] = ["char_143_ghost", "char_263_skadi", "char_474_glady", "char_4145_ulpia", "char_1023_ghost2", "char_218_cuttle"];
    let x = &b.units[u];
    if x.kind != Kind::Op { return false; }
    let d = x.def.op();
    d.raw.get("groupId").and_then(|g| g.as_str()) == Some("abyssal") || d.v.get("charId").and_then(|c| c.as_str()).map(|c| ABYSSAL.contains(&c)).unwrap_or(false)
}

/// 5_05 乌尔比安: S3 必须开辟的通路 (anchor, then 【移动】 onto the anchor tile and back at the end), 本性的坚守, 血脉的哺养,
/// module ×damage vs blocked / healing taken. S1 / S2 are todo.
/// S3's throw 前摇 (16 frames) and the anchor's speed (15 tiles/s) — 12-20 dev chess_char_5_05-ulpia.js
const ULPIA_THROW: f64 = 16.0 / 30.0;
const ULPIA_ANCHOR_SPEED: f64 = 15.0;
const ULPIA_THROW_KEY: &str = "ulpia:s3:throw";
pub fn ulpia(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let bb = Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let sid = selected5(b, u, &chess);
    if sid.as_deref() == Some("skchr_ulpia_1") || sid.as_deref() == Some("skchr_ulpia_2") { todo!("ulpia skill {:?}", sid); }
    let (t0, t1, tb) = (talent5(&chess, 0), talent5(&chess, 1), chess.get("trait").and_then(|t| t.get("bb")).cloned().unwrap_or(Value::Object(Default::default())));
    let t0_scale = 1.0;
    let token_id: String = chess.get("skill").and_then(|s| s.get("overrideTokenKey")).and_then(|x| x.as_str()).map(|s| s.to_string())
        .or_else(|| d.v.get("skill").and_then(|s| s.get("raw")).and_then(|r| r.get("overrideTokenKey")).and_then(|x| x.as_str()).map(|s| s.to_string()))
        .unwrap_or_else(|| "token_10039_ulpia_block".into());
    let trig: Grid = grid_v(d.v.get("skill").and_then(|s| s.get("trigger")).and_then(|t| t.get("grid")).filter(|x| !x.is_null()))
        .or_else(|| grid_v(chess.get("skill").and_then(|s| s.get("trigger")).and_then(|t| t.get("customRangeGrid")).filter(|x| !x.is_null())))
        .unwrap_or_else(|| (1..=6).map(|c| (0.0, c as f64)).collect());
    let reach = trig.iter().filter(|p| p.0 == 0.0).map(|p| p.1).fold(1.0, crate::jsmath::max) as i32;
    let radius = num5(bb.get("projectile_range"), 1.5);
    let (scale, stun) = (num5(bb.get("atk_scale"), 0.0), num5(bb.get("stun"), 0.0));
    let sk = SkillSpec {
        kind: Some("duration".into()),
        mods: Some(mods5(&[("hpPct", num5(bb.get("max_hp"), 0.0)), ("atkPct", num5(bb.get("atk"), 0.0))])),
        // (12-20 dev, §37.520) S3's throw + the anchor's flight are a 前摇 (SkillSpec windup): the stop is locked at the cast,
        // 无敌 and 不可阻挡 meanwhile (his blocked enemies released), the blast / 【移动】 / 25 s on arrival (onStart)
        windup: Some(CastVal::F(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| -> f64 {
            let unit = c.unit;
            let front = |bt: &Battle, k: i32| { let (a, bcol) = bt.units[unit].dir.vec(); (bt.units[unit].tile_r + a * k, bt.units[unit].tile_c + bcol * k) };
            let mut stop = 0;
            if !bt.units[unit].blocking.iter().any(|&e| bt.units[e].alive && bt.units[e].blocked_by == Some(unit)) {
                for dd in 1..=reach {
                    let (r, cc) = front(bt, dd);
                    if !bt.grid.in_rect(r, cc) || bt.grid.is_obstacle(r, cc) { break; }
                    stop = dd;
                    if !bt.enemies_on_tiles(&[r * COLS + cc], Some(unit), Some(crate::sim::queries::TargetRule { can_hit_fly: true, ..Default::default() })).is_empty() { break; }
                }
            }
            let (sr, sc) = front(bt, stop);
            let w = ULPIA_THROW + stop as f64 / ULPIA_ANCHOR_SPEED;
            bt.units[unit].mem.insert("ulpiaAnchor".into(), json!({ "stop": stop, "sr": sr, "sc": sc }));
            let mut bs = crate::sim::unit::BuffSpec::new(ULPIA_THROW_KEY); bs.duration = Some(w + bt.dt); bs.flags = Some(crate::sim::unit::Flags::of(&["invulnerable", "noBlock"])); bs.tags = vec!["skill".into()];
            bt.add_buff(unit, bs);
            bt.release_blocked(unit);
            w
        }))),
        on_start: Some({ let token_id = token_id.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let front = |bt: &Battle, k: i32| { let (a, bcol) = bt.units[unit].dir.vec(); (bt.units[unit].tile_r + a * k, bt.units[unit].tile_c + bcol * k) };
            bt.remove_buff_key(unit, ULPIA_THROW_KEY);
            let a = bt.units[unit].mem.insert("ulpiaAnchor".into(), Value::Null);
            let a = match a { Some(a) if a.is_object() => a, _ => return };
            let stop = a["stop"].as_i64().unwrap_or(0) as i32;
            let (sr, sc) = (a["sr"].as_i64().unwrap_or(0) as i32, a["sc"].as_i64().unwrap_or(0) as i32);
            for e in bt.foes_in_radius(sc as f64, sr as f64, radius, false) {
                let atk = bt.units[unit].s().atk;
                bt.deal_damage(Some(unit), e, DmgOpts { amount: atk * scale, typ: "phys".into(), is_skill: true, tags: vec!["skill".into(), "anchor".into()], ..Default::default() });
                if bt.units[e].alive { bt.apply_status(e, "stun", StatusOpts { duration: Some(stun), source: Some(unit), ..Default::default() }); }
            }
            if !bt.units[unit].alive { return; }
            let in_place = |bt: &mut Battle| { let (r, cc) = (bt.units[unit].tile_r, bt.units[unit].tile_c); bt.move_redeploy(unit, r, cc, false); };
            if stop == 0 { in_place(bt); return; }
            let ok = |bt: &Battle, (r, cc): (i32, i32)| (r != bt.units[unit].tile_r || cc != bt.units[unit].tile_c) && bt.grid.in_rect(r, cc) && bt.on_own_board(bt.units[unit].player, r, cc)
                && bt.grid.can_stand(r, cc, false) && !bt.grid.is_obstacle(r, cc) && !bt.is_reserved_tile(r, cc);
            let dest = [(sr, sc), front(bt, stop + 1)].into_iter().find(|&t| ok(bt, t));
            let dest = match dest { Some(t) => t, None => { in_place(bt); return; } };
            let home = (bt.units[unit].tile_r, bt.units[unit].tile_c);
            if !bt.move_redeploy(unit, dest.0, dest.1, false) || !bt.units[unit].alive || !bt.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) { return; }
            bt.units[unit].down_at_home = true;
            let kit = Kit { skill: None, trait_: Some(ProfileOv { no_attack: Some(true), ..Default::default() }), ..Default::default() };
            let marker = bt.spawn_token_with(unit, &token_id, home.0, home.1, crate::sim::summons::SpawnOpts { kit: Some(kit), untargetable: true, ..Default::default() });
            bt.units[unit].mem.insert("anchorHome".into(), json!({ "r": home.0, "c": home.1, "marker": marker.map(|m| m as u64) }));
        }) }),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let h = bt.units[unit].mem.insert("anchorHome".into(), Value::Null);
            if bt.units[unit].alive { bt.units[unit].down_at_home = false; }
            let h = match h { Some(h) if h.is_object() => h, _ => return };
            if let Some(m) = h.get("marker").and_then(|x| x.as_u64()).map(|x| x as UId) { if bt.units[m].alive { bt.retreat(m, "expired", true, false); } }
            if bt.units[unit].alive && bt.units[unit].deployed {
                let (r, cc) = (h["r"].as_i64().unwrap() as i32, h["c"].as_i64().unwrap() as i32);
                bt.move_redeploy(unit, r, cc, true);
            }
        })),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, Some(sk), vec![]);
    let (hr, v1, v2) = (num5(t0.get("hp_ratio"), 0.5), num5(t0.get("value1"), 0.0), num5(t0.get("value2"), 0.0));
    let threshold = num5(t1.get("add_block_cnt_stack_cnt"), 0.0);
    let (cap, hpf, atkf, blk) = (crate::jsmath::max(1.0, num5(t1.get("max_stack_cnt"), 9.0)), num5(t1.get("max_hp"), 0.0), num5(t1.get("atk"), 0.0), num5(t1.get("block_cnt"), 0.0));
    let share = mods5(&[("hpFlat", num5(t1.get("ulpia_t_1[abyssal].max_hp"), 0.0)), ("atkFlat", num5(t1.get("ulpia_t_1[abyssal].atk"), 0.0))]);
    let share_cap = crate::jsmath::max(1.0, num5(t1.get("ulpia_t_1[abyssal].max_stack_cnt"), 9.0));
    let (blocked_scale, heal_scale) = (num5(tb.get("damage_scale"), 1.0), num5(tb.get("heal_scale"), 0.0));
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 本性的坚守
                bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.target != Some(unit) || !on5(b2, unit) || b2.units[unit].hp <= 0.0 || !(c.amount > 0.0) || c.extra.get("type").and_then(|x| x.as_str()) == Some("element") { return; }
                    if c.info.as_ref().map(|d| d.borrow().tags.iter().any(|t| t == "hpLoss")).unwrap_or(false) { return; }
                    let active = b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false);
                    let v = (if b2.units[unit].hp_ratio() < hr { v2 } else { v1 }) * (if active { t0_scale } else { 1.0 });
                    if v > 0.0 { b2.heal(unit, unit, v, crate::sim::attack::HealOpts { self_: true, ..Default::default() }); }
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 血脉的哺养
                let share = share.clone();
                bt.on("kill", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let hunter = threshold > 0.0 && c.killer.map(|k| is_abyssal(b2, k)).unwrap_or(false);
                    let v = match c.victim { Some(v) => v, None => return };
                    if (c.killer != Some(unit) && !hunter) || b2.units[v].side != Side::Enemy || !on5(b2, unit) { return; }
                    let mut bs = BuffSpec::new("ulpia:blood"); bs.refresh = Some(Refresh::Stack); bs.max_stacks = Some(cap); bs.mods = Some(mods5(&[("hpFlat", hpf), ("atkFlat", atkf)]));
                    b2.add_buff(unit, bs);
                    if threshold > 0.0 && b2.units[unit].find_buff("ulpia:blood").map(|x| x.borrow().stacks >= threshold).unwrap_or(false) {
                        let mut bs = BuffSpec::new("ulpia:bloodBlock"); bs.mods = Some(vec![("blockCnt".into(), blk)]); bs.tags = vec!["talent".into()];
                        b2.add_buff(unit, bs);
                    }
                    if share.is_empty() { return; }
                    let allies: Vec<UId> = b2.ally_units.iter().copied().filter(|&a| { let x = &b2.units[a]; x.alive && x.deployed && x.kind != Kind::Device }).collect();
                    for a in allies {
                        if a != unit && b2.units[a].kind == Kind::Op && is_abyssal(b2, a) {
                            let mut bs = BuffSpec::new("ulpia:bloodShare"); bs.refresh = Some(Refresh::Stack); bs.max_stacks = Some(share_cap); bs.mods = Some(share.clone());
                            b2.add_buff(a, bs);
                        }
                    }
                }), 0.0, Owner::Unit(unit), false);
            }),
        ],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if blocked_scale != 1.0 {
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) { return; }
                    let t = match c.target { Some(t) if b2.units[t].side == Side::Enemy && b2.units[t].blocked_by.is_some() => t, _ => return };
                    let _ = t;
                    if let Some(d) = &c.info { d.borrow_mut().mul *= blocked_scale; }
                }), 0.0, Owner::Unit(unit), false);
            }
            if heal_scale > 0.0 { perm_buff(bt, unit, "ulpia:module", vec![("healingTakenMul".into(), heal_scale)]); }
        })),
        ..Default::default()
    }
}

/// 5_07 史尔特尔: S3 黄昏 (toggle: ATK / HP up, full heal, a growing HP loss), 熔核 RES ignore, 余烬 (one 不死 then retreat),
/// modules. S1 / S2 are todo.
pub fn surtr(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let bb = Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let sid = selected5(b, u, &chess);
    if sid.as_deref() == Some("skchr_surtr_1") || sid.as_deref() == Some("skchr_surtr_2") { todo!("surtr skill {:?}", sid); }
    let (t0, t1, tb) = (talent5(&chess, 0), talent5(&chess, 1), chess.get("trait").and_then(|t| t.get("bb")).cloned().unwrap_or(json!({})));
    let (iv, peak, ramp, max_hp) = (crate::jsmath::max(0.05, num5(bb.get("interval"), 0.2)), num5(bb.get("hp_ratio"), 0.0), crate::jsmath::max(0.1, num5(bb.get("duration"), 60.0)), num5(bb.get("max_hp"), 0.0));
    let re = crate::jsmath::round(num5(bb.get("ability_range_forward_extend"), 0.0));
    let mt = num5(bb.get("attack@max_target"), 0.0);
    let tw: Rc<std::cell::Cell<(f64, f64)>> = Default::default();
    let (tw1, tw2) = (tw.clone(), tw.clone());
    let sk = SkillSpec {
        kind: Some("toggle".into()),
        mods: Some(mods5(&[("atkPct", num5(bb.get("atk"), 0.0)), (if max_hp.abs() > 5.0 { "hpFlat" } else { "hpPct" }, max_hp)])),
        targeting: Some(Targeting { range_extend: if re != 0.0 && !re.is_nan() { re } else { 0.0 }, max_targets: if mt != 0.0 && !mt.is_nan() { Some(mt) } else { None }, ..Default::default() }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            tw1.set((0.0, 0.0));
            let mh = bt.units[c.unit].s().max_hp;
            bt.heal(c.unit, c.unit, mh, crate::sim::attack::HealOpts { self_: true, ignore_heal_free: true, ..Default::default() });
        })),
        on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            if !(peak > 0.0) { return; }
            let unit = c.unit;
            let (mut t, mut acc) = tw2.get();
            t += c.dt; acc += c.dt;
            tw2.set((t, acc));
            while acc >= iv && bt.units[unit].alive {
                acc -= iv; tw2.set((t, acc));
                let rate = peak * crate::jsmath::min(1.0, t / ramp);
                if rate > 0.0 { let mh = bt.units[unit].s().max_hp; bt.deal_hp_lose(unit, mh * rate * iv, Some(unit), vec![], false); }
                acc = tw2.get().1;
            }
        })),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, Some(sk), vec![]);
    let magma = mods5(&[("resIgnoreFlat", num5(t0.get("magic_resist_penetrate_fixed"), 0.0))]);
    let wait = num5(t1.get("surtr_t_2[withdraw].interval"), 8.0);
    let ember_as = num5(t1.get("surtr_t_2[withdraw].attack_speed"), 0.0);
    let (aspd, fragile) = (num5(tb.get("attack_speed"), 0.0), num5(tb.get("damage_scale"), 1.0) - 1.0);
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { perm_buff(bt, unit, "surtr:magma", magma.clone()); }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 余烬
                bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { b2.units[unit].mem.insert("ember".into(), json!(false)); } }), 0.0, Owner::Unit(unit), false);
                bt.on("fatal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.unit != Some(unit) || crate::jsv::truthy(c.extra.get("prevented")) { return; }
                    c.extra.insert("prevented".into(), json!(true));
                    if crate::jsv::truthy(b2.units[unit].mem.get("ember")) { return; }
                    b2.units[unit].mem.insert("ember".into(), json!(true));
                    let dep = b2.units[unit].deploy_seq;
                    let mut bs = BuffSpec::new("surtr:ember"); bs.status = Some("healFree".into()); bs.flags = Some(Flags::of(&["noHeal", "healFree"]));
                    // 规程 module 余烬: 期间攻击速度+N (absent on 盟约: the buff stays flags-only there)
                    if ember_as != 0.0 && !ember_as.is_nan() { bs.mods = Some(vec![("aspd".into(), ember_as)]); }
                    b2.add_buff(unit, bs);
                    b2.after(wait, Rc::new(move |b3: &mut Battle, _h: &SchedRef| { if b3.units[unit].alive && b3.units[unit].deploy_seq == dep { b3.retreat(unit, "retreat", false, true); } }), Owner::Unit(unit), false);
                }), -60.0, Owner::Unit(unit), false);
            }),
        ],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if aspd != 0.0 {
                bt.every(0.2, Rc::new(move |b2: &mut Battle, _h: &SchedRef| {
                    if !on5(b2, unit) { return; }
                    if b2.units[unit].blocking.is_empty() { let mut bs = BuffSpec::new("surtr:module"); bs.duration = Some(0.3); bs.mods = Some(vec![("aspd".into(), aspd)]); b2.add_buff(unit, bs); }
                    else { b2.remove_buff_key(unit, "surtr:module"); }
                }), Owner::Unit(unit), false);
            }
            if fragile > 0.0 {
                bt.every(0.2, Rc::new(move |b2: &mut Battle, _h: &SchedRef| {
                    if !on5(b2, unit) { return; }
                    for e in b2.units[unit].blocking.clone() { if b2.units[e].alive { b2.apply_status(e, "artsFragile", StatusOpts { duration: Some(0.3), value: Some(fragile), source: Some(unit), ..Default::default() }); } }
                }), Owner::Unit(unit), false);
            }
        })),
        ..Default::default()
    }
}

// ---------------------------------------------------------------- 5_06 隐德来希 (char_4010_etlchi; the 5_16 chess)
const ETL_RING1: f64 = 1.5;
/// S3 "每次攻击对心烛至少造成35%攻击力的伤害"
const CANDLE_MIN_ATK: f64 = 0.35;
/// S3 心烛's enemy key (hidden talent bbStr take_extra_enemy_key; not in data/enemies.json)
const CANDLE_KEY: &str = "enemy_5601_entlec";
fn candle_owner(b: &Battle, e: UId) -> Option<u64> { b.units[e].mem.get("candleOwner").and_then(|x| x.as_u64()) }
fn candle_of(b: &Battle, e: UId) -> Option<UId> { b.units[e].mem.get("candleOf").and_then(|x| x.as_u64()).map(|x| x as UId) }
pub fn etlchi(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let bb = Value::Object(d.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default());
    let (t0, t1) = (talent5(&chess, 0), talent5(&chess, 1));
    let (hp_scale, def_scale, res_scale) = (num5(bb.get("attack@max_hp_scale"), 0.6), num5(bb.get("attack@def_scale"), 1.0), num5(bb.get("attack@magic_resistance_scale"), 1.0));
    let n_candles = crate::jsmath::max(1.0, num5(bb.get("attack@max_target"), 3.0));
    let candle_key: String = talent_rec5(&chess, 2).and_then(|t| t.get("bbStr").and_then(|s| s.get("take_extra_enemy_key")).and_then(|x| x.as_str()).map(|s| s.to_string())).unwrap_or_else(|| CANDLE_KEY.into());
    let max_charges = num5(d.v.get("skill").and_then(|s| s.get("maxCharges")), num5(chess.get("skill").and_then(|s| s.get("maxChargeTime")), 1.0));
    let candles: Rc<std::cell::RefCell<Option<Vec<UId>>>> = Rc::new(std::cell::RefCell::new(None));
    let s1 = SkillSpec { kind: Some(if max_charges > 1.0 { "charges" } else { "instant" }.into()), attack: Some(ProfileOv { atk_scale: Some(num5(bb.get("atk_scale"), 1.0)), hits: Some(2.0), ..Default::default() }), ..Default::default() };
    let sick: Rc<std::cell::RefCell<(Option<Vec<UId>>, f64)>> = Rc::new(std::cell::RefCell::new((None, 0.0)));
    let s2 = {
        let (k1, k2, k3) = (sick.clone(), sick.clone(), sick.clone());
        let (iv, sc) = (crate::jsmath::max(0.1, num5(bb.get("interval"), 0.5)), num5(bb.get("atk_scale"), 0.0));
        SkillSpec {
            kind: Some("duration".into()), attack: Some(ProfileOv { no_attack: Some(true), ..Default::default() }),
            on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                let unit = c.unit;
                let cands: Vec<UId> = super::allies_for(bt, unit).into_iter().filter(|&a| a != unit && bt.units[a].ground && bt.units[a].hp > 0.0).collect();
                let mut keyed: Vec<(UId, f64, f64, f64)> = cands.into_iter().map(|a| { let (x, y) = (bt.units[a].x, bt.units[a].y); let n = bt.foes_in_radius(x, y, ETL_RING1, false).len() as f64;
                    (a, n, crate::detmath::hypot(x - bt.units[unit].x, y - bt.units[unit].y), bt.units[a].id as f64) }).collect();
                keyed.sort_by(|p, q| { for v in [q.1 - p.1, p.2 - q.2, p.3 - q.3] { if v != 0.0 && !v.is_nan() { return v.partial_cmp(&0.0).unwrap(); } } std::cmp::Ordering::Equal });
                let mut s = k1.borrow_mut();
                s.0 = Some(match keyed.first() { Some(o) => vec![unit, o.0], None => vec![unit] });
                s.1 = 0.0;
            })),
            on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                let unit = c.unit;
                k2.borrow_mut().1 += c.dt;
                let mut guard = 0;
                while k2.borrow().1 >= iv - 1e-9 {
                    guard += 1; if guard > 1000 { break; }
                    k2.borrow_mut().1 -= iv;
                    let list = k2.borrow().0.clone().unwrap_or_default();
                    for a in list {
                        if !bt.units[a].alive || !bt.units[a].deployed { continue; }
                        let air = bt.units[a].s().flags.has("liftoff");
                        let (x, y) = (bt.units[a].x, bt.units[a].y);
                        for e in bt.foes_in_radius(x, y, ETL_RING1, false) {
                            if bt.units[e].is_flying() && !air { continue; }
                            let atk = bt.units[unit].s().atk;
                            bt.deal_damage(Some(unit), e, DmgOpts { amount: atk * sc, typ: "phys".into(), is_skill: true, tags: vec!["skill".into(), "bloodSickle".into()], ..Default::default() });
                        }
                    }
                }
            })),
            on_end: Some(Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| { k3.borrow_mut().0 = None; })),
            ..Default::default()
        }
    };
    let g = skill_grid5(b, u, &chess);
    let s3 = {
        let (c1, c2) = (candles.clone(), candles.clone());
        let ck = candle_key.clone();
        SkillSpec {
            kind: Some("duration".into()), mods: Some(mods5(&[("atkPct", num5(bb.get("atk"), 0.0)), ("aspd", num5(bb.get("attack_speed"), 0.0))])),
            // (12-20 dev) SKILL_RANGE on the skill grid: any living enemy there, flyers included, starts it
            trigger_rule: g.as_ref().map(|_| "SKILL_RANGE".to_string()), trigger_grid: g.clone(),
            targeting: g.map(|g| Targeting { range_grid: Some(g), ..Default::default() }),
            on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
                let unit = c.unit;
                *c1.borrow_mut() = Some(vec![]);
                let keys = bt.units[unit].range_keys.clone();
                let list = bt.enemies_in_keys(&keys, Some(unit), Some(crate::sim::queries::TargetRule { can_hit_fly: false, ground_only: false, hit_sleep: false, doll_hits_fly: false }));
                let mut picks = vec![];
                for e in list { if !bt.units[e].is_flying() && candle_owner(bt, e).is_none() && !bt.units[e].is_boss { picks.push(e); } }
                picks.sort_by(|p, q| { for v in [bt.units[*q].hp - bt.units[*p].hp, bt.units[*p].spawn_seq as f64 - bt.units[*q].spawn_seq as f64] { if v != 0.0 && !v.is_nan() { return v.partial_cmp(&0.0).unwrap(); } } std::cmp::Ordering::Equal });
                picks.truncate(n_candles as usize);
                for e in picks {
                    let (ey, ex) = (bt.units[e].y, bt.units[e].x);
                    let (r, cc) = (crate::jsmath::round(ey), crate::jsmath::round(ex));
                    let (es_def, es_res) = { let s = bt.units[e].s(); (s.def, s.res) };
                    let mhp = crate::jsmath::max(1.0, bt.units[e].hp * hp_scale);
                    let mass = { let m = bt.units[e].base.mass_level; if m.is_finite() { m } else { 1.0 } };
                    let def = json!({ "name": "心烛", "rank": "NORMAL", "applyWay": "NONE", "motion": "WALK", "notCountInTotal": true, "lifePointReduce": 0,
                        "stats": { "maxHp": mhp, "atk": 0, "def": es_def * def_scale, "magicResistance": es_res * res_scale, "moveSpeed": 0, "massLevel": mass } });
                    let p = crate::sim::Pending { time: 0.0, enemy_key: ck.clone(), route_index: 0, route: json!({ "motion": "WALK", "start": [r, cc], "end": [r, cc], "checkpoints": [] }), mods: Value::Null,
                        source_player_id: None, bounty: Value::Null, tag: None, owner_player_id: bt.units[e].owner_id.clone(), pos: Some((ey, ex)), seq: 0, count_in_total: Some(false), counted: false, in_total: false, precounted: false };
                    let cd = match bt.spawn_enemy_def(&ck, &p, false, Some(&def)) { Some(x) => x, None => continue };
                    { let x = &mut bt.units[cd]; x.name = "心烛".into(); x.base.max_hp = mhp; x.base.atk = 0.0; x.base.def = es_def * def_scale; x.base.res = es_res * res_scale; x.base.move_speed = 0.0;
                      x.eprofile.no_attack = true; x.mark_dirty(); }
                    let mh = bt.units[cd].s().max_hp; bt.units[cd].hp = mh;
                    bt.units[cd].mem.insert("candleOwner".into(), json!(unit as u64));
                    bt.units[cd].mem.insert("candleOf".into(), json!(e as u64));
                    bt.units[cd].mem.insert("noLeak".into(), json!(true));
                    let mut bs = BuffSpec::new("etlchi:candle"); bs.flags = Some(Flags::of(&["unblockable", "noMove"]));
                    bt.add_buff(cd, bs);
                    c1.borrow_mut().as_mut().unwrap().push(cd);
                }
            })),
            on_end: Some(Rc::new(move |bt: &mut Battle, _c: &mut SkillCtx| {
                let list = c2.borrow().clone().unwrap_or_default();
                for cd in list { if bt.units[cd].alive { bt.kill(cd, None); } }
                *c2.borrow_mut() = Some(vec![]);
            })),
            ..Default::default()
        }
    };
    let skill = super::select_spec(b, u, Some(s3), vec![("skchr_etlchi_1", s1), ("skchr_etlchi_2", s2)]);
    let (steal, cap, dot, dot_dur, dot_iv) = (num5(t0.get("attack@steal_hp"), 0.0), num5(t0.get("attack@steal_hp_max"), 0.0), num5(t0.get("magic_value"), 0.0), num5(t0.get("dot_duration"), 5.0), num5(t0.get("interval"), 1.0));
    let t_blood: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| { // 萃血
        bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { b2.units[unit].mem.insert("stolen".into(), json!(0)); } }), 0.0, Owner::Unit(unit), false);
        bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.source != Some(unit) || !c.info.as_ref().map(|d| d.borrow().is_attack).unwrap_or(false) || c.extra.get("type").and_then(|x| x.as_str()) == Some("element") { return; }
            let e = match c.target { Some(e) => e, None => return };
            if b2.units[e].side != Side::Enemy || !b2.units[e].alive || candle_owner(b2, e).is_some() || !on5(b2, unit) { return; }
            if dot > 0.0 {
                let mut bs = BuffSpec::new(&format!("etlchi:dot:{}", b2.units[unit].id)); bs.duration = Some(dot_dur); bs.interval = dot_iv; bs.refresh = Some(Refresh::Extend);
                bs.on_tick = Some(Rc::new(move |b3: &mut Battle, x: UId, _bf: &BuffRef, _dt: f64| { b3.deal_damage(Some(unit), x, DmgOpts { amount: dot, typ: "arts".into(), tags: vec!["talent".into(), "dot".into()], ..Default::default() }); }));
                b2.add_buff(e, bs);
            }
            let stolen = num5(b2.units[unit].mem.get("stolen"), 0.0);
            let emh = b2.units[e].s().max_hp;
            let n = crate::jsmath::min(crate::jsmath::min(steal, cap - stolen), (emh - 1.0).floor());
            if n > 0.0 && !b2.units[e].boss_pool {
                b2.units[unit].mem.insert("stolen".into(), json!(stolen + n));
                let key = format!("etlchi:steal:{}", b2.units[unit].id);
                let lost = num5(b2.units[e].find_buff(&key).and_then(|x| x.borrow().data.get("total").cloned()).as_ref(), 0.0) + n;
                let hp0 = b2.units[e].hp;
                let mut bs = BuffSpec::new(&key); bs.mods = Some(vec![("hpFlat".into(), -lost)]); bs.data.insert("total".into(), json!(lost));
                b2.add_buff(e, bs);
                if b2.units[e].alive { let mh = b2.units[e].s().max_hp; b2.units[e].hp = crate::jsmath::min(hp0, mh); }
                let mut g = BuffSpec::new("etlchi:gain"); g.mods = Some(vec![("hpFlat".into(), stolen + n)]);
                b2.add_buff(unit, g);
            }
        }), 0.0, Owner::Unit(unit), false);
    });
    let (hr, heal_r, dres) = (num5(t1.get("hp_ratio"), 0.0), num5(t1.get("etlchi_t_2[heal].hp_ratio"), 0.0), num5(t1.get("damage_resistance"), 0.0));
    let t_reborn: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| { // 重盈
        bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { b2.units[unit].mem.insert("reborn".into(), json!(false)); } }), 0.0, Owner::Unit(unit), false);
        bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.target != Some(unit) || crate::jsv::truthy(b2.units[unit].mem.get("reborn")) || !on5(b2, unit) || b2.units[unit].hp <= 0.0 || !(b2.units[unit].hp_ratio() < hr) { return; }
            b2.units[unit].mem.insert("reborn".into(), json!(true));
            let mh = b2.units[unit].s().max_hp;
            b2.heal(unit, unit, mh * heal_r, crate::sim::attack::HealOpts { self_: true, ..Default::default() });
            if dres > 0.0 { let mut bs = BuffSpec::new("etlchi:reborn"); bs.mods = Some(vec![("physTakenMul".into(), 1.0 - dres)]); b2.add_buff(unit, bs); }
        }), 0.0, Owner::Unit(unit), false);
    });
    let cs = candles.clone();
    let install: crate::sim::content::InstallFn = Rc::new(move |bt: &mut Battle, unit: UId| {
        let mine = move |b: &Battle, e: Option<UId>| e.map(|e| candle_owner(b, e) == Some(unit as u64)).unwrap_or(false);
        bt.on("elementHit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if mine(b2, c.target) && c.source != Some(unit) { if let Some(d) = &c.info { d.borrow_mut().cancel = true; } } }), 0.0, Owner::Unit(unit), false);
        bt.on("beforeStatus", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if mine(b2, c.target) && c.source != Some(unit) { c.cancel = true; } }), 0.0, Owner::Unit(unit), false);
        bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if !mine(b2, c.target) { return; }
            let d = match &c.info { Some(d) => d.clone(), None => return };
            if c.source != Some(unit) { d.borrow_mut().cancel = true; return; }
            let typ = d.borrow().typ.clone();
            if typ != "phys" && typ != "arts" { return; }
            let t = c.target.unwrap();
            let ss = b2.units[unit].s().clone();
            let ts = b2.units[t].s().clone();
            let (amt, dif, dip, rif, rip) = { let x = d.borrow(); (x.amount, x.def_ignore_flat + ss.def_ignore_flat, x.def_ignore_pct + ss.def_ignore_pct, x.res_ignore_flat + ss.res_ignore_flat, x.res_ignore_pct + ss.res_ignore_pct) };
            let mit = crate::sim::attack::mitigate(amt, &typ, &ts, dif, dip, rif, rip, 0.0);
            let floor = ss.atk * CANDLE_MIN_ATK;
            if mit < floor { let mut x = d.borrow_mut(); x.typ = "true".into(); x.amount = floor; x.can_dodge = false; }
        }), -20.0, Owner::Unit(unit), false);
        bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if !mine(b2, c.target) || !(c.amount > 0.0) || c.extra.get("type").and_then(|x| x.as_str()) == Some("element") { return; }
            if let Some(o) = candle_of(b2, c.target.unwrap()) { if b2.units[o].alive { b2.deal_hp_lose(o, c.amount, Some(unit), vec![], false); } }
        }), 0.0, Owner::Unit(unit), false);
        let cd = cs.clone();
        bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            let x = match c.unit { Some(x) => x, None => return };
            if b2.units[x].side != Side::Enemy || candle_owner(b2, x).is_some() { return; }
            let list = cd.borrow().clone().unwrap_or_default();
            for k in list { if b2.units[k].alive && candle_of(b2, k) == Some(x) { b2.kill(k, None); } }
        }), 0.0, Owner::Unit(unit), false);
        let cd = cs.clone();
        bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            let a = match c.attacker { Some(a) => a, None => return };
            if a == unit || b2.units[a].side != Side::Ally || cd.borrow().as_ref().map(|v| v.is_empty()).unwrap_or(true) { return; }
            if !c.targets.iter().any(|&t| mine(b2, Some(t))) { return; }
            let mut out: Vec<UId> = vec![];
            for &t in &c.targets {
                if !mine(b2, Some(t)) { if !out.contains(&t) { out.push(t); } continue; }
                if let Some(o) = candle_of(b2, t) { if b2.units[o].alive && !out.contains(&o) && !c.targets.contains(&o) { out.push(o); } }
            }
            c.targets = out;
        }), 0.0, Owner::Unit(unit), false);
    });
    Kit {
        skill, talents: vec![t_blood, t_reborn], install: Some(install),
        trait_: Some(ProfileOv { self_heal_filter: Some(Rc::new(|d: &crate::sim::attack::DamageInfo| d.attack_type != "BUFF")), ..Default::default() }),
        generic: false, from_tokens: false,
    }
}
