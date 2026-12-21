//! server/sim/content/saltCannon.js: MAP10's enemy-side default entity 盐坨子炮 (PRTS + official trap_196_cnnon /
//! projectile_trap_cnnon_small). The stage owns its placement, SP and unload route; wave enemy multipliers and kill/LP
//! counters do not apply. installSaltCannons is called from devices.rs install.
use crate::sim::ai::RouteSpec;
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;

pub const SALT_CANNON: &str = "trap_196_cnnon";
// Client: Eat radius 1.0 + enemy collision radius 0.1, max weight 3, cap 1; x-4 is a 3×3 grid, speed 5.
const BOARD_RADIUS: f64 = 1.1;
const MAX_WEIGHT: f64 = 3.0;
const SHOT_SPEED: f64 = 5.0;
const RELEASE_HALF: f64 = 0.2;
const REBOARD_DELAY: f64 = 0.1;
const IMMUNE: [&str; 7] = ["stun", "cold", "frozen", "levitate", "silence", "sleep", "dying"];

struct Flight { proj: u64, passenger: Option<UId>, final_: bool, done: bool }
type FlightRef = Rc<RefCell<Flight>>;
/// c.mem.saltCannon
struct Cannon { route: Option<RouteSpec>, sp_cost: f64, to: (f64, f64), sp: f64, passenger: Option<UId>, flights: Vec<FlightRef>, floor: bool, dying: bool }
type CannonRef = Rc<RefCell<Cannon>>;
/// the battle's cannons (JS: each cannon's mem.saltCannon)
type Cannons = RefCell<Vec<(UId, CannonRef)>>;

fn cannon_of(cs: &Cannons, u: UId) -> Option<CannonRef> { cs.borrow().iter().find(|x| x.0 == u).map(|x| x.1.clone()) }
fn carrier_of(b: &Battle, p: UId) -> Option<UId> { b.units[p].mem.get("carrier").and_then(|x| x.as_u64()).map(|x| x as UId) }

/// targeting.js areaSelectable(src, a) (auraSelectable + no 起飞 ally for a ground src)
fn area_selectable(b: &mut Battle, src: UId, a: UId) -> bool {
    { let u = &b.units[a]; if !u.alive || !u.deployed || u.hidden || u.kind == Kind::Device { return false; } }
    let f = b.units[a].s().flags;
    if f.has("untargetable") || f.has("sleep") || f.has("stealth") { return false; }
    !(f.has("liftoff") && b.evades_ground(Some(src), a))
}

fn release(b: &mut Battle, c: UId, st: &CannonRef, passenger: Option<UId>, x: f64, y: f64) {
    let p = match passenger { Some(p) => p, None => return };
    if carrier_of(b, p) != Some(c) { return; }
    b.units[p].mem.remove("carrier");
    if st.borrow().passenger == Some(p) { st.borrow_mut().passenger = None; }
    if !b.units[p].alive { return; }
    let rx = b.rng.range(-RELEASE_HALF, RELEASE_HALF);
    b.units[p].x = x + rx;
    let ry = b.rng.range(-RELEASE_HALF, RELEASE_HALF);
    b.units[p].y = y + ry;
    b.clamp_pos(p);
    let route = st.borrow().route.clone();
    if let Some(route) = route {
        let legs = crate::sim::ai::compile_route(&route, Some(b.rect));
        b.units[p].route = crate::sim::ai::RouteState { legs, ..Default::default() };
    }
    b.units[p].swing = false;
    // [ASSUMED] Releasing onto a new route clears the previous displacement's unbalance.
    b.units[p].unbalance_until = f64::NEG_INFINITY;
    b.cut_attack_stand(p);
    let t = b.time + REBOARD_DELAY;
    b.units[p].mem.insert("cannonBoardAfter".into(), json!(t));
    b.set_hidden(p, false);
    // Client sailor_t[move_speed_up]: the release marker grants a FINAL_SCALER, not an additive speed bonus.
    if b.units[p].def_id == "enemy_10043_sailor" {
        let (speed, duration) = match &b.units[p].def {
            Def::Enemy(d) => { let bb = d.raw.get("talents").and_then(|t| t.get("bb")); (bb.and_then(|x| x.get("MoveSpeedUp.move_speed")).and_then(|x| x.as_f64()), bb.and_then(|x| x.get("MoveSpeedUp.speed_up_duration")).and_then(|x| x.as_f64())) }
            _ => (None, None),
        };
        if let (Some(speed), Some(duration)) = (speed, duration) {
            if speed > 0.0 && duration > 0.0 { let mut bs = BuffSpec::new("ab:sailorCannon"); bs.duration = Some(duration); bs.mods = Some(vec![("moveMul".into(), speed)]); b.add_buff(p, bs); }
        }
    }
}

/// finish(cancelled) of a flight
fn finish(b: &mut Battle, c: UId, st: &CannonRef, flight: &FlightRef, cancelled: bool) {
    if flight.borrow().done { return; }
    flight.borrow_mut().done = true;
    st.borrow_mut().flights.retain(|f| !Rc::ptr_eq(f, flight));
    let (passenger, final_) = { let f = flight.borrow(); (f.passenger, f.final_) };
    if cancelled {
        // Only *_death projectiles have DurBusAbilityKillPassengers (_ev 4).
        // [ASSUMED] An ordinary cancelled shot leaves Eat's passenger in the cannon for its next shot.
        if let Some(p) = passenger {
            if final_ && b.units[p].alive && carrier_of(b, p) == Some(c) {
                b.units[p].mem.remove("carrier");
                b.kill(p, None);
                st.borrow_mut().passenger = None;
            }
        }
    } else {
        // A fixed-point splash selects all motions and ignores camouflage; stealth/untargetable still exclude.
        // [ASSUMED] Our devices stay out (areaSelectable leaves `kind === 'device'` allies out).
        let to = st.borrow().to;
        let (tr, tc) = (crate::jsmath::round(to.1) as i32, crate::jsmath::round(to.0) as i32);
        let mut i = 0usize;
        while i < b.ally_units.len() {
            let a = b.ally_units[i];
            i += 1;
            if area_selectable(b, c, a) && (b.units[a].tile_c - tc).abs() <= 1 && (b.units[a].tile_r - tr).abs() <= 1 {
                let atk = b.units[c].s().atk;
                b.deal_damage_req(Some(c), Some(c), a, crate::sim::attack::DmgOpts { amount: atk, typ: "phys".into(), is_skill: true, tags: vec!["saltCannon".into(), "splash".into()], ..Default::default() }, None);
            }
        }
        release(b, c, st, passenger, to.0, to.1);
    }
    if final_ && b.units[c].alive { b.kill(c, None); }
}

fn fire(b: &mut Battle, c: UId, st: &CannonRef) {
    let (to, passenger, final_) = { let s = st.borrow(); (s.to, s.passenger, s.dying) };
    let flight: FlightRef = Rc::new(RefCell::new(Flight { proj: 0, passenger, final_, done: false }));
    let (st1, f1) = (st.clone(), flight.clone());
    let proj = b.add_point_projectile(c, to, SHOT_SPEED, Some(c), "saltCannon", Rc::new(move |bt: &mut Battle, _t: Option<UId>, _x: f64, _y: f64| { finish(bt, c, &st1, &f1, false); }));
    flight.borrow_mut().proj = proj;
    st.borrow_mut().flights.push(flight);
}

fn spawn(b: &mut Battle, d: &crate::sim::defs::DeviceDef) -> Option<(UId, CannonRef)> {
    let raw = if d.raw.is_null() { Value::Null } else { d.raw.clone() };
    let data = raw.get("cannon").cloned().unwrap_or(Value::Null);
    let num = |k: &str| data.get(k).and_then(|x| x.as_f64());
    if data.get("route").map(|r| r.is_null()).unwrap_or(true) || !(num("spCost").unwrap_or(f64::NAN) > 0.0) || !(num("spRecovery").unwrap_or(f64::NAN) > 0.0) { return None; }
    let dir = crate::game::Dir::parse(&d.dir.trim().to_uppercase()).unwrap_or(crate::game::Dir::Right);
    let (dr, dc) = dir.vec();
    let dist = num("distance").unwrap_or(f64::NAN);
    let to = (d.col + dc as f64 * dist, d.row + dr as f64 * dist);
    // the map stores every phase/half; only this field's cannons act
    if !(to.0.fract() == 0.0 && to.1.fract() == 0.0 && b.grid.in_rect(to.1 as i32, to.0 as i32)) { return None; }
    let stats = raw.get("stats").filter(|s| s.is_object())?;
    if !(stats.get("maxHp").and_then(|x| x.as_f64()).unwrap_or(f64::NAN) > 0.0) { return None; }
    let g = |k: &str, dflt: f64| stats.get(k).and_then(|x| x.as_f64()).unwrap_or(dflt);
    let base = Base { max_hp: g("maxHp", 1.0), atk: g("atk", 0.0), def: g("def", 0.0), res: g("res", 0.0), aspd: g("aspd", 100.0), bat: g("bat", 1.0), block_cnt: g("blockCnt", 0.0),
        move_speed: 0.0, sp_recovery: num("spRecovery").unwrap(), taunt_level: -1.0, mass_level: g("massLevel", 0.0), hp_recovery_per_sec: g("hpRecoveryPerSec", 0.0),
        cost: g("cost", 0.0), respawn_time: g("respawnTime", 0.0), range_radius: g("rangeRadius", 0.0) };
    b.id_seq += 1;
    let def = json!({ "id": SALT_CANNON, "name": d.name, "immune": IMMUNE, "spine": SALT_CANNON });
    let mut u = Unit::new(b.id_seq, Side::Enemy, Kind::Device, Def::Device(Rc::new(def)), SALT_CANNON.to_string(), d.name.clone(), d.col, d.row, base);
    u.dir = dir;
    u.motion = "WALK".into();
    u.alive = true; u.deployed = true;
    u.counted = false; u.in_total = false;
    b.spawn_seq += 1; u.spawn_seq = b.spawn_seq;
    b.deploy_seq += 1; u.deploy_seq = b.deploy_seq;
    u.deployed_at = b.time;
    u.eprofile = EnemyProfile { no_attack: true, max_targets: 0.0, atk_scale: 1.0, dmg_type: None, block_free: false };
    u.lpr = 0.0;
    u.mem.insert("noLeak".into(), json!(true));
    u.mem.insert("fixedDeviceTile".into(), json!([d.row, d.col]));
    let st: CannonRef = Rc::new(RefCell::new(Cannon {
        route: Some(crate::sim::ai::normalize_route(&data["route"])), sp_cost: num("spCost").unwrap(), to,
        sp: crate::jsmath::max(0.0, num("initSp").unwrap_or(f64::NAN)), passenger: None, flights: vec![], floor: false, dying: false,
    }));
    let id = b.units.len();
    b.units.push(u);
    let mut bs = BuffSpec::new("device:saltCannon"); bs.persist = true; bs.flags = Some(Flags::of(&["noMove", "unblockable", "noDisplace"]));
    b.add_buff(id, bs);
    // This trap rewrites its tile to impassable. Its normal positions lie on the separator outside the road rect.
    let (r, c) = (d.row as i32, d.col as i32);
    if b.grid.in_rect(r, c) { b.grid.set_obstacle_on(r, c, true, false); }
    b.enemies.push(id);
    b.ev_spawn(id);
    Some((id, st))
}

/// installSaltCannons(b, active)
pub fn install(b: &mut Battle) {
    if !b.stage.devices.iter().any(|d| d.key == SALT_CANNON) { return; }
    let cannons: Rc<Cannons> = Rc::new(RefCell::new(vec![]));
    { let cs = cannons.clone();
      b.on("battleStart", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
        if bt.opts.get("devices").and_then(|x| x.as_bool()) == Some(false) { return; }
        let devs = bt.stage.devices.clone();
        for d in devs.iter() {
            // isActive: no device overrides (dataActive)
            let act = d.raw.get("active").and_then(|x| x.as_bool()).unwrap_or(!d.hidden && d.active);
            if d.key == SALT_CANNON && act { if let Some(x) = spawn(bt, d) { cs.borrow_mut().push(x); } }
        }
      }), 50.0, Owner::None, false); }
    { let cs = cannons.clone();
      b.on("tick", Rc::new(move |bt: &mut Battle, ctx: &mut Ctx| {
        let dt = ctx.dt;
        let list: Vec<(UId, CannonRef)> = cs.borrow().clone();
        for (c, st) in list {
            let flights: Vec<FlightRef> = st.borrow().flights.clone();
            for f in flights {
                let (done, proj) = { let x = f.borrow(); (x.done, x.proj) };
                if !done && !bt.projectiles.iter().any(|p| p.seq == proj) { finish(bt, c, &st, &f, true); }
            }
            if !bt.units[c].alive { continue; }
            let pas = st.borrow().passenger;
            if let Some(p) = pas { if !bt.units[p].alive || carrier_of(bt, p) != Some(c) { st.borrow_mut().passenger = None; } }
            if let Some(p) = st.borrow().passenger { let (x, y) = (bt.units[c].x, bt.units[c].y); let u = &mut bt.units[p]; u.x = x; u.y = y; u.moving = false; }
            let fl = bt.units[c].s().flags;
            if st.borrow().dying || bt.units[c].hidden || fl.has("stun") || fl.has("freeze") || fl.has("sleep") || fl.has("levitate") { continue; }
            if st.borrow().passenger.is_none() && !(bt.units[c].unbalance_until > bt.time) {
                // [ASSUMED] Stable spawn order breaks ties; generic selection also excludes sleeping passengers.
                let (cx, cy) = (bt.units[c].x, bt.units[c].y);
                let mut found = None;
                let mut i = 0usize;
                while i < bt.enemies.len() {
                    let e = bt.enemies[i];
                    i += 1;
                    if bt.units[e].kind != Kind::Enemy || e == c || bt.units[e].mem.contains_key("carrier") || bt.units[e].is_flying() || !(bt.units[e].weight() <= MAX_WEIGHT) { continue; }
                    if bt.units[e].mem.get("cannonBoardAfter").and_then(|x| x.as_f64()).map(|t| t > bt.time + 1e-9).unwrap_or(false) { continue; }
                    if !bt.can_target_enemy(None, e, None) { continue; }
                    if !(crate::detmath::hypot(bt.units[e].x - cx, bt.units[e].y - cy) <= BOARD_RADIUS + 1e-9) { continue; }
                    found = Some(e);
                    break;
                }
                if let Some(p) = found {
                    st.borrow_mut().passenger = Some(p);
                    bt.units[p].mem.insert("carrier".into(), json!(c as u64));
                    bt.units[p].swing = false;
                    bt.cut_attack_stand(p);
                    bt.set_hidden(p, true);
                }
            }
            if !bt.units[c].s().flags.has("noSp") { let r = bt.units[c].s().sp_recovery; st.borrow_mut().sp += dt * r; }
            let ready = { let s = st.borrow(); s.sp + 1e-9 >= s.sp_cost };
            if ready { st.borrow_mut().sp = 0.0; fire(bt, c, &st); }
        }
      }), 0.0, Owner::None, false); }
    { let cs = cannons.clone();
      b.on("hpChanged", Rc::new(move |bt: &mut Battle, ctx: &mut Ctx| {
        let t = match ctx.target { Some(t) => t, None => return };
        if let Some(st) = cannon_of(&cs, t) { st.borrow_mut().floor = bt.units[t].hp <= 1.0; }
      }), 0.0, Owner::None, false); }
    { let cs = cannons.clone();
      b.on("beforeStatus", Rc::new(move |_bt: &mut Battle, ctx: &mut Ctx| {
        // Cold itself has no generic immunity key in STATUS; this native trap explicitly has cold immunity.
        if let Some(t) = ctx.target { if cannon_of(&cs, t).is_some() && ctx.status.as_deref() == Some("cold") { ctx.cancel = true; } }
      }), 0.0, Owner::None, false); }
    { let cs = cannons.clone();
      b.on("fatal", Rc::new(move |bt: &mut Battle, ctx: &mut Ctx| {
        let c = match ctx.unit { Some(u) => u, None => return };
        let st = match cannon_of(&cs, c) { Some(s) => s, None => return };
        if !st.borrow().floor {
            st.borrow_mut().floor = true;
            ctx.extra.insert("prevented".into(), json!(true));
            bt.units[c].hp = 1.0;
            return;
        }
        ctx.extra.insert("prevented".into(), json!(true));
        bt.units[c].hp = 1.0;
        let pas = st.borrow().passenger;
        if !pas.map(|p| bt.units[p].alive && carrier_of(bt, p) == Some(c)).unwrap_or(false) {
            // cnnon_t[death] performs InstantKill from the cannon's own buff, without operator kill credit.
            bt.kill(c, None);
            return;
        }
        if st.borrow().dying { return; }
        st.borrow_mut().dying = true;
        let mut bs = BuffSpec::new("device:saltCannon:dying"); bs.persist = true; bs.flags = Some(Flags::of(&["untargetable"]));
        bt.add_buff(c, bs);
        fire(bt, c, &st);
      }), 100.0, Owner::None, false); }
    { let cs = cannons.clone();
      b.on("death", Rc::new(move |bt: &mut Battle, ctx: &mut Ctx| {
        let u = match ctx.unit { Some(u) => u, None => return };
        let st = match cannon_of(&cs, u) { Some(s) => s, None => return };
        let (r, c) = (bt.units[u].tile_r, bt.units[u].tile_c);
        if bt.grid.in_rect(r, c) { bt.grid.set_obstacle_on(r, c, false, false); }
        // A forced removal still unloads as a carrier; the normal loaded destruction waits for its own projectile.
        let (pas, x, y) = (st.borrow().passenger, bt.units[u].x, bt.units[u].y);
        release(bt, u, &st, pas, x, y);
      }), 0.0, Owner::None, false); }
}
