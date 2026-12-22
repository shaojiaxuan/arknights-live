//! op-clemnt.js — 克莱门莎 (char_4231_clemnt): S2 (bot loadout: the 放逐舱 that carries ground enemies
//! forward, then its vortex — slow, erosion and physical damage every second; the attack splashes on up to 4 neighbours;
//! an extra DEFAULT trigger range over the skill grid); talents 生死定夺 (a physical hit ×t1_atk_scale by chance) /
//! 习得性防御 (damage from ahead or from a blocked enemy reduced).
use super::mods;
use crate::sim::attack::DmgOpts;
use crate::sim::content::kits::{grid_of, num, rec_bb, selected_skill_id, skill_rec, talent_bb, up};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::queries::{absolute_range_keys, TargetRule};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting, TrigEntry};
use crate::sim::unit::*;
use crate::sim::Battle;
use std::cell::RefCell;
use std::rc::Rc;

const S2: &str = "skchr_clemnt_2";
const S3: &str = "skchr_clemnt_3";
const SPEED: f64 = 2.0;
const DISTANCE: f64 = 3.0;
const CATCH_HALF: f64 = 0.55;
const VORTEX_RADIUS: f64 = 1.5;
const SPLASH_RADIUS: f64 = 1.1;
const CAST: &str = "clemnt:cast";
const CARRY: &str = "clemnt:carry:";

fn ground() -> TargetRule { TargetRule { can_hit_fly: false, ground_only: true, ..Default::default() } }
fn air() -> TargetRule { TargetRule { can_hit_fly: true, ..Default::default() } }
fn tile(b: &Battle, u: UId) -> (i32, i32) { (crate::jsmath::round(b.units[u].y) as i32, crate::jsmath::round(b.units[u].x) as i32) }
/// cannotCarry(e): 自身定身 / an exile or teleport immunity
fn cannot_carry(b: &mut Battle, e: UId) -> bool {
    // 12-20: a 巨型单位 (an enemy with a hit rectangle) never rides
    if b.units[e].hit_area.is_some() || b.units[e].s().flags.has("selfBound") || b.units[e].def.immune_has("exile") || b.units[e].def.immune_has("teleport") { return true; }
    let raw: &serde_json::Value = match &b.units[e].def { Def::Enemy(d) => &d.raw, Def::Op(d) => &d.raw, Def::Device(_) => &serde_json::Value::Null };
    raw.get("stats").and_then(|s| s.get("otherImmunities")).and_then(|x| x.as_array()).map(|a| a.iter().any(|s| {
        let t = match s { serde_json::Value::String(x) => x.to_lowercase(), o => o.to_string().to_lowercase() };
        t.contains("teleport") || t.contains("transmit") || t.contains("exile")
    })).unwrap_or(false)
}
/// touches(e, x, y): the cabin's 1.1 × 1.1 square (a 巨型单位 never rides: the enemy's position decides)
fn touches(b: &Battle, e: UId, x: f64, y: f64) -> bool {
    (b.units[e].x - x).abs() <= CATCH_HALF + 1e-9 && (b.units[e].y - y).abs() <= CATCH_HALF + 1e-9
}

struct Cabin { x: f64, y: f64, ox: f64, oy: f64, dr: f64, dc: f64, distance: f64, moved: f64, mass: f64, /** the load each rider took (12-20) */ load: Vec<(UId, f64)>, passengers: Vec<UId>, stopped: bool, tick: f64 }
type CabinRef = Rc<RefCell<Option<Cabin>>>;

fn carry_key(b: &Battle, unit: UId) -> String { format!("{}{}", CARRY, b.units[unit].id) }
/// freePassengers(battle, unit)
fn free_passengers(b: &mut Battle, unit: UId, cabin: &CabinRef) {
    let ps = cabin.borrow().as_ref().map(|c| c.passengers.clone()).unwrap_or_default();
    let key = carry_key(b, unit);
    for e in ps { b.remove_buff_key(e, &key); }
    b.remove_buff_key(unit, CAST);
}
/// finishCabin(battle, unit, c)
fn finish_cabin(b: &mut Battle, unit: UId, cabin: &CabinRef) {
    if cabin.borrow().as_ref().map(|c| c.stopped).unwrap_or(true) { return; }
    cabin.borrow_mut().as_mut().unwrap().stopped = true;
    free_passengers(b, unit, cabin);
    // its first damage VORTEX_FIRST (40 frames) after the cabin stops (12-20)
    cabin.borrow_mut().as_mut().unwrap().tick = 1.0 - 40.0 / 30.0;
}
/// startCabin(battle, unit)
fn start_cabin(b: &mut Battle, unit: UId, cabin: &CabinRef, mass: f64) {
    let (dr, dc) = b.units[unit].dir.vec();
    let (r, col) = tile(b, unit);
    let mut distance = DISTANCE;
    for d in 1..=(DISTANCE as i32 + 1) {
        let (rr, cc) = (r + dr * d, col + dc * d);
        let t = b.grid.tile(rr, cc);
        let (high, hole) = (!t.height_low, t.key == "tile_hole");
        if !b.grid.ground_passable(rr, cc, false) || high || hole { distance = crate::jsmath::min(distance, crate::jsmath::max(0.0, d as f64 - 0.5 - 0.4)); break; }
    }
    *cabin.borrow_mut() = Some(Cabin { x: col as f64, y: r as f64, ox: col as f64, oy: r as f64, dr: dr as f64, dc: dc as f64, distance, moved: 0.0, mass, load: vec![], passengers: vec![], stopped: false, tick: 0.0 });
    let mut bs = BuffSpec::new(CAST); bs.duration = Some(10.0); bs.flags = Some(Flags::of(&["disarm"])); bs.tags = vec!["skill".into()];
    b.add_buff(unit, bs);
    if distance <= 1e-9 { finish_cabin(b, unit, cabin); }
}
#[derive(Clone, Copy)]
struct P2 { cap: f64, move_speed: f64, water: f64, phys_scale: f64 }
/// tickCabin(battle, unit, dt)
fn tick_cabin(b: &mut Battle, unit: UId, cabin: &CabinRef, dt: f64, p: P2) {
    if cabin.borrow().is_none() || !up(b, unit) { return; }
    let key = carry_key(b, unit);
    if !cabin.borrow().as_ref().unwrap().stopped {
        { let mut g = cabin.borrow_mut(); let c = g.as_mut().unwrap(); c.moved = crate::jsmath::min(c.distance, c.moved + SPEED * dt); c.x = c.ox + c.dc * c.moved; c.y = c.oy + c.dr * c.moved; }
        // release before either boarding limit is checked
        let n = cabin.borrow().as_ref().unwrap().passengers.len();
        for i in (0..n).rev() {
            let e = cabin.borrow().as_ref().unwrap().passengers[i];
            let (er, ec) = tile(b, e);
            let (cx, cy) = { let g = cabin.borrow(); let c = g.as_ref().unwrap(); (c.x, c.y) };
            let gone = !b.units[e].alive || b.units[e].hidden || cannot_carry(b, e) || b.grid.find_path(er, ec, crate::jsmath::round(cy) as i32, crate::jsmath::round(cx) as i32).is_none();
            if gone {
                b.remove_buff_key(e, &key);
                // a released rider gives back the load it took (12-20), never its current weight
                let mut g = cabin.borrow_mut(); let c = g.as_mut().unwrap(); c.passengers.remove(i);
                if let Some(j) = c.load.iter().position(|x| x.0 == e) { c.mass += c.load[j].1; c.load.remove(j); }
            }
        }
        let mut __li = 0usize; while __li < b.enemies.len() { let e = b.enemies[__li]; __li += 1;
            let (len, mass, cx, cy, has) = { let g = cabin.borrow(); let c = g.as_ref().unwrap(); (c.passengers.len() as f64, c.mass, c.x, c.y, c.passengers.contains(&e)) };
            if len >= p.cap { break; }
            { let x = &b.units[e]; if !x.alive || !x.deployed || x.hidden { continue; } }
            if b.units[e].is_flying() || cannot_carry(b, e) || has || b.units[e].weight() > mass + 1e-9 || !touches(b, e, cx, cy) { continue; }
            let (er, ec) = tile(b, e);
            if b.grid.find_path(er, ec, crate::jsmath::round(cy) as i32, crate::jsmath::round(cx) as i32).is_none() { continue; }
            let w = b.units[e].weight();
            { let mut g = cabin.borrow_mut(); let c = g.as_mut().unwrap(); c.mass -= w; c.load.push((e, w)); c.passengers.push(e); }
            b.unblock(e);
            // 放逐 = 无法行动 + 无敌 + 不可阻挡 (12-20, PRTS ISOLATE): exile (derives stun), invulnerable + untargetable
            let mut bs = BuffSpec::new(&key); bs.flags = Some(Flags::of(&["exile", "noMove", "invulnerable", "untargetable", "unblockable"])); bs.source = Some(unit); bs.tags = vec!["skill".into()];
            b.add_buff(e, bs);
        }
        let (ps, cx, cy, cdr, cdc) = { let g = cabin.borrow(); let c = g.as_ref().unwrap(); (c.passengers.clone(), c.x, c.y, c.dr, c.dc) };
        for e in ps {
            if b.units[e].find_buff(&key).is_none() { continue; }
            // only a rider behind the cabin (projected on the flight direction) is moved onto it (12-20)
            if (b.units[e].x - cx) * cdc + (b.units[e].y - cy) * cdr >= 0.0 { continue; }
            b.units[e].x = cx; b.units[e].y = cy;
            b.units[e].route.pts = None;
        }
        let done = { let g = cabin.borrow(); let c = g.as_ref().unwrap(); c.moved >= c.distance - 1e-9 };
        if done { finish_cabin(b, unit, cabin); }
        return;
    }
    let (cx, cy) = { let g = cabin.borrow(); let c = g.as_ref().unwrap(); (c.x, c.y) };
    let foes: Vec<UId> = b.enemies_in_radius(cx, cy, VORTEX_RADIUS, false).into_iter().filter(|&e| b.can_target_enemy(Some(unit), e, Some(air()))).collect();
    let vkey = format!("clemnt:vortex:{}", b.units[unit].id);
    for &e in &foes {
        let mut bs = BuffSpec::new(&vkey); bs.duration = Some(0.1); bs.mods = Some(mods(&[("moveMul", 1.0 + p.move_speed)])); bs.source = Some(unit); bs.tags = vec!["skill".into()];
        b.add_buff(e, bs);
    }
    { let mut g = cabin.borrow_mut(); let c = g.as_mut().unwrap(); c.tick += dt; if c.tick < 1.0 - 1e-9 { return; } c.tick -= 1.0; }
    for e in foes {
        b.deal_damage(Some(unit), e, DmgOpts { amount: p.water, typ: "element".into(), element: Some("erosion".into()), is_skill: true, can_dodge: Some(false), tags: vec!["skill".into(), "dot".into(), "clemnt:vortex:erosion".into()], ..Default::default() });
        if b.has_hp(e) {
            let atk = b.units[unit].s().atk;
            b.deal_damage(Some(unit), e, DmgOpts { amount: atk * p.phys_scale, typ: "phys".into(), can_dodge: Some(false), is_skill: true, tags: vec!["skill".into(), "dot".into(), "clemnt:vortex".into()], ..Default::default() });
        }
    }
}

pub fn clemnt(b: &mut Battle, u: UId) -> Kit {
    let raw = b.units[u].def.op().raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S2) { todo!("clemnt skill {:?}", sid); }
    let (t0, t1) = (talent_bb(&raw, 0), talent_bb(&raw, 1));
    let rec2 = skill_rec(&raw, S2);
    let b2 = rec_bb(rec2.as_ref());
    let s2_grid = rec2.as_ref().and_then(|r| r.get("rangeGrid")).and_then(|g| g.as_array()).map(|a| a.iter().map(|p| (p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0))).collect::<Vec<_>>());
    let _ = grid_of;
    let cabin: CabinRef = Default::default();
    let mass = num(b2.get("attack@max_passenger_mass"), 8.0);
    let p = P2 { cap: num(b2.get("attack@max_passenger_cnt"), 15.0), move_speed: num(b2.get("attack@move_speed"), -0.7), water: num(b2.get("attack@water_element"), 200.0), phys_scale: num(b2.get("attack@physical_atk_scale"), 0.0) };
    let max_splash = crate::jsmath::max(0.0, num(b2.get("attack@max_target"), 5.0) - 1.0);
    let s2 = SkillSpec {
        kind: Some("duration".into()),
        // S2 前摇 (12-20 S2_WINDUP): the 黄条 on frame 18 of the cast
        windup: Some(crate::sim::skills::CastVal::N(18.0 / 30.0)),
        mods: Some(mods(&[("aspd", num(b2.get("attack_speed"), 0.0))])),
        targeting: Some(Targeting { range_grid: s2_grid.clone(), ..Default::default() }),
        attack: Some(ProfileOv { atk_scale: Some(num(b2.get("attack@aoe_atk_scale"), 1.0)), ground_only: Some(true), on_each_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let target = match c.target { Some(t) if c.kind == "main" => t, _ => return };
            let unit = c.unit;
            let (tx, ty) = (bt.units[target].x, bt.units[target].y);
            let mut near = vec![];
            for e in crate::sim::content::lethania::foes_in_collider_radius(bt, tx, ty, SPLASH_RADIUS) { if e != target && bt.can_target_enemy(Some(unit), e, Some(ground())) { near.push(e); } }
            near.truncate(max_splash as usize);
            for e in near {
                let (atk, m) = { let s = bt.units[unit].s(); (s.atk, s.atk_scale_mul) };
                bt.deal_damage(Some(unit), e, DmgOpts { amount: atk * m, typ: "phys".into(), is_attack: true, is_splash: true, is_skill: true, attack_id: c.attack_id, tags: vec!["skill".into(), "clemnt:splash".into()], ..Default::default() });
            }
        })), ..Default::default() }),
        on_start: Some({ let cabin = cabin.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| start_cabin(bt, c.unit, &cabin, mass)) }),
        on_tick: Some({ let cabin = cabin.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| tick_cabin(bt, c.unit, &cabin, c.dt, p)) }),
        on_end: Some({ let cabin = cabin.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| { free_passengers(bt, c.unit, &cabin); *cabin.borrow_mut() = None; }) }),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, None, vec![(S2, s2)]);
    let (ps, pn, t1s) = (num(t0.get("prob_special"), 0.0), num(t0.get("prob_normal"), 0.0), num(t0.get("t1_atk_scale"), 1.0));
    let (dr_sea, dr_norm) = (num(t1.get("damage_resistance_seamonster"), 0.0), num(t1.get("damage_resistance_normal"), 0.0));
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 生死定夺: an ATK scale before DEF, per physical damage instance
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) { return; }
                    let d = match &c.info { Some(d) if d.borrow().typ == "phys" => d.clone(), _ => return };
                    let t = match c.target { Some(t) if b2.units[t].side == Side::Enemy => t, _ => return };
                    let chance = if b2.units[t].s().def < b2.units[t].base.def { ps } else { pn };
                    if b2.rng.next() < chance { d.borrow_mut().amount *= t1s; }
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 习得性防御: a source ahead of her (half-plane), or one she blocks
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.target != Some(unit) { return; }
                    let src = match c.source { Some(s) => s, None => return };
                    let d = match &c.info { Some(d) if d.borrow().typ == "phys" || d.borrow().typ == "arts" => d.clone(), _ => return };
                    let (dr, dc) = b2.units[unit].dir.vec();
                    let (r, cc) = tile(b2, src);
                    if b2.units[src].blocked_by != Some(unit) && (r - b2.units[unit].tile_r) * dr + (cc - b2.units[unit].tile_c) * dc < 0 { return; }
                    let sea = matches!(&b2.units[src].def, Def::Enemy(e) if e.tags.iter().any(|t| t == "seamonster"));
                    d.borrow_mut().mul *= 1.0 - if sea { dr_sea } else { dr_norm };
                }), 0.0, Owner::Unit(unit), false);
            }),
        ],
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if bt.units[unit].skill.as_ref().map(|s| s.id == S2).unwrap_or(false) {
                let g = s2_grid.clone().unwrap_or_default();
                bt.skill_add_trigger_range(unit, Rc::new(move |b2: &mut Battle, x: UId| {
                    let ext = { let e = b2.units[x].s().base_range_extend; if e == 0.0 || e.is_nan() { 0.0 } else { e } };
                    vec![TrigEntry::Prof(absolute_range_keys(&g, b2.units[x].tile_r, b2.units[x].tile_c, b2.units[x].dir, ext), air())]
                }), false);
            }
            bt.on("elementBurst", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.extra.get("element").and_then(|x| x.as_str()) != Some("erosion") { return; }
                if !c.target.map(|t| b2.units[t].side == Side::Enemy).unwrap_or(false) || !up(b2, unit) { return; }
                if !b2.units[unit].skill.as_ref().map(|s| s.active && s.id == S3).unwrap_or(false) { return; }
                todo!("clemnt S3 bomb marks");
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::{cannot_carry, Battle, Rc};
    use crate::sim::defs::SimData;
    use serde_json::json;

    #[test]
    fn carry_checks_teleport_immunity_outside_the_status_catalogue() {
        let data = Rc::new(SimData::load(concat!(
            env!("CARGO_MANIFEST_DIR"), "/../data/simdata_v3_1_1_diy_p1.json"
        )));
        let route = json!({"motion":"WALK","start":[9,5],"end":[9,2]});
        let spec = json!({"kind":"normal","stageId":"act3autochess_m02",
            "waveTemplate":{"routes":[route]},"routes":[route]});
        let mut b = Battle::new(data, &spec, 1, "probe");
        for key in ["enemy_9036_acweb", "enemy_9038_achest", "enemy_1000_gopro_2"] {
            b.queue_spawn(&json!({"time":0, "enemyKey":key,
                "route":route,"routeIndex":0}), true);
            b.process_spawns();
            let e = b.enemies.iter().copied().find(|&i| b.units[i].def_id == key).unwrap();
            let immune = key != "enemy_1000_gopro_2";
            assert_eq!(b.units[e].def.immune_has("teleport"), immune);
            assert_eq!(cannot_carry(&mut b, e), immune);
        }
        assert_eq!(b.error_count, 0, "{:?}", b.errors);
    }
}
