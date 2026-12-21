//! content/bonds/lethania.js + regulation.js installLethania — 莱塔尼亚: members' ATK, and on enemy deaths a chance of an
//! allied 音符 / 和声 token (built from the enemy record) that pursues the nearest attackable enemy on continuous
//! coordinates (no `_occ` slot), blocks by actual position, and bleeds.
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::unit::*;
use crate::sim::{Battle, COLS, ROWS, MOVE_SCALE};
use crate::detmath::{hypot, round_half_even};
use serde_json::Value;
use std::rc::Rc;

const EPS: f64 = 1e-9;
const TILE_INSET: f64 = 1e-6;
const NOTE: &str = "enemy_9025_aclts";
const CHORUS: &str = "enemy_9026_acltm";
const ATTACK_ANIM_TIME: f64 = 0.35;

#[derive(Clone, Debug)]
pub struct LRoute { path: Vec<(i32, i32)>, target: Option<UId>, goal_key: i32, idle: bool, version: u32, index: usize, first_axis: Option<char> }
#[derive(Clone, Debug, Default)]
pub struct LethState { pub birth_mode: bool, pub birth_cell: Option<(i32, i32)>, route: Option<LRoute>, idle_target: Option<(f64, f64)>, had_enemies: bool, empty_init: bool }

fn num(v: Option<&Value>, d: f64) -> f64 { super::kits::num(v, d) }
fn rad(b: &Battle, u: UId) -> f64 { b.units[u].profile.as_ref().and_then(|p| p.attack_range_radius).unwrap_or(f64::NAN) }
fn st(b: &mut Battle, u: UId) -> &mut LethState { b.units[u].leth.get_or_insert_with(Default::default) }

/// Battle.foesInColliderRadius(x, y, r)
pub fn foes_in_collider_radius(b: &mut Battle, x: f64, y: f64, r: f64) -> Vec<UId> {
    let out = b.foes_in_radius(x, y, r + crate::sim::ENEMY_COLLIDER_RADIUS, false);
    out.into_iter().filter(|&e| b.units[e].hit_area.is_none() || crate::sim::body::body_in_radius(&b.units[e], x, y, r)).collect()
}
/// targeting.js birthCellTargets(battle, attacker, profile, cell)
pub fn birth_cell_targets(b: &mut Battle, u: UId, cell: Option<(i32, i32)>) -> Vec<UId> {
    let (r, c) = match cell { Some(c) => c, None => return vec![] };
    let ra = rad(b, u); if !ra.is_finite() { return vec![]; }
    let rule = b.units[u].profile.as_ref().map(|p| p.rule());
    let list = foes_in_collider_radius(b, c as f64, r as f64, ra);
    list.into_iter().filter(|&e| crate::sim::body::body_on_tile(&b.units[e], r, c) && b.can_target_enemy(Some(u), e, rule)).collect()
}
/// targeting.js birthLocalTargets: the local set, or None (an empty set exits the mode for good)
pub fn birth_local_targets(b: &mut Battle, u: UId) -> Option<Vec<UId>> {
    if !b.units[u].leth.as_ref().map(|s| s.birth_mode).unwrap_or(false) { return None; }
    let cell = b.units[u].leth.as_ref().unwrap().birth_cell;
    let t = birth_cell_targets(b, u, cell);
    if !t.is_empty() { return Some(t); }
    st(b, u).birth_mode = false;
    None
}
fn assign_birth_block(b: &mut Battle, u: UId, targets: &[UId]) -> bool {
    let mut best: Option<UId> = None; let mut bd = f64::INFINITY;
    for &e in targets {
        let f = b.units[e].s().flags;
        if b.units[e].blocked_by.is_some() || f.has("unblockable") || f.has("levitate") || f.has("fear") || f.has("sleep") { continue; }
        let w = b.units[e].block_weight; let fly = b.units[e].is_flying();
        if !b.blocker_for(u, e, w, fly) { continue; }
        let (dx, dy) = (b.units[e].x - b.units[u].x, b.units[e].y - b.units[u].y);
        let d2 = dx * dx + dy * dy;
        let sc = if fly { 1.0 + { let s = b.units[u].s().block_radius_scale; if s.is_nan() { 0.0 } else { s } } } else { 1.0 };
        let r2 = if fly { crate::sim::queries::BLOCK_RADIUS_SQ_FLY * sc * sc } else { crate::sim::queries::BLOCK_RADIUS_SQ_GROUND };
        if d2 < r2 && d2 < bd { best = Some(e); bd = d2; }
    }
    let e = match best { Some(e) => e, None => return false };
    b.units[e].blocked_by = Some(u); b.units[u].blocking.push(e); b.units[e].moving = false;
    if b.has_hook("blocked") { let mut c = Ctx { unit: Some(u), enemy: Some(e), ..Default::default() }; c.extra.insert("blocker".into(), (u as u64).into()); b.emit("blocked", &mut c); }
    true
}
/// captureLethaniaBirthMode(battle, unit)
pub fn capture_birth_mode(b: &mut Battle, u: UId) {
    let cell = (b.units[u].tile_r, b.units[u].tile_c);
    let t = birth_cell_targets(b, u, Some(cell));
    { let s = st(b, u); s.birth_cell = Some(cell); s.birth_mode = !t.is_empty(); }
    if !t.is_empty() { assign_birth_block(b, u, &t); }
}
fn in_attack_range(b: &Battle, u: UId, e: UId, x: f64, y: f64) -> bool {
    let collider = if b.units[e].hit_area.is_some() { 0.0 } else { 0.1 };
    crate::sim::body::body_dist(&b.units[e], x, y) <= rad(b, u) + collider + EPS
}
fn attack_point_in_tile(b: &Battle, e: UId, r: i32, c: i32) -> (f64, f64) {
    let rect = crate::sim::body::hit_rect(&b.units[e]);
    let (tx, ty) = match rect { Some((x0, x1, y0, y1)) => (crate::jsmath::max(x0, crate::jsmath::min(x1, c as f64)), crate::jsmath::max(y0, crate::jsmath::min(y1, r as f64))), None => (b.units[e].x, b.units[e].y) };
    (crate::jsmath::max(c as f64 - 0.5 + TILE_INSET, crate::jsmath::min(c as f64 + 0.5 - TILE_INSET, tx)), crate::jsmath::max(r as f64 - 0.5 + TILE_INSET, crate::jsmath::min(r as f64 + 0.5 - TILE_INSET, ty)))
}
fn can_attack_from_tile(b: &Battle, u: UId, e: UId, r: i32, c: i32) -> bool { let (x, y) = attack_point_in_tile(b, e, r, c); in_attack_range(b, u, e, x, y) }
fn find_ground_route(b: &Battle, u: UId, goals: &[(i32, Option<UId>)], idle: bool) -> Option<LRoute> {
    let (sr, sc) = (b.units[u].tile_r, b.units[u].tile_c);
    if !b.grid.ground_passable(sr, sc, false) { return None; }
    let n = (ROWS * COLS) as usize;
    let start = sr * COLS + sc;
    let mut prev = vec![-2i32; n]; let mut queue = vec![0i32; n]; let (mut head, mut tail) = (0, 0);
    prev[start as usize] = -1; queue[tail] = start; tail += 1;
    let mut goal = -1;
    while head < tail {
        let key = queue[head]; head += 1;
        let (r, c) = (key / COLS, key % COLS);
        if goals.iter().any(|g| g.0 == key) { goal = key; break; }
        for (dr, dc) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
            let (nr, nc) = (r + dr, c + dc);
            if !b.grid.in_rect(nr, nc) { continue; }
            let next = nr * COLS + nc;
            if prev[next as usize] != -2 || !b.grid.ground_passable(nr, nc, false) { continue; }
            prev[next as usize] = key; queue[tail] = next; tail += 1;
        }
    }
    if goal < 0 { return None; }
    let mut rev = vec![]; let mut k = goal;
    while k >= 0 { rev.push((k / COLS, k % COLS)); k = prev[k as usize]; }
    rev.reverse();
    let first = rev.get(1).copied();
    let first_axis = first.map(|f| if f.0 != sr { 'y' } else { 'x' });
    // goals.get(goal): a Map — the LAST set entry of that key wins (Map.set overwrites)
    let target = goals.iter().rev().find(|g| g.0 == goal).and_then(|g| g.1);
    Some(LRoute { path: rev, target, goal_key: goal, idle, version: b.grid.version, index: if first.is_some() { 1 } else { 0 }, first_axis })
}
fn find_attack_position(b: &Battle, u: UId, targets: &[UId]) -> Option<LRoute> {
    // goals: a Map in insertion order (a later enemy overwrites an earlier one's tile value but keeps its position)
    let mut goals: Vec<(i32, Option<UId>)> = vec![];
    let (r0b, r1b, c0b, c1b) = b.grid.rect;
    for &e in targets {
        let rect = crate::sim::body::hit_rect(&b.units[e]);
        let reach = rad(b, u) + if rect.is_some() { 0.0 } else { 0.1 };
        let (ex, ey) = (b.units[e].x, b.units[e].y);
        let (wx, wy) = match rect { Some((x0, x1, y0, y1)) => (crate::jsmath::max((x0 - ex).abs(), (x1 - ex).abs()), crate::jsmath::max((y0 - ey).abs(), (y1 - ey).abs())), None => (0.0, 0.0) };
        let c0 = c0b.max((ex - reach - wx - 0.5 - EPS).ceil() as i32); let c1 = c1b.min((ex + reach + wx + 0.5 + EPS).floor() as i32);
        let r0 = r0b.max((ey - reach - wy - 0.5 - EPS).ceil() as i32); let r1 = r1b.min((ey + reach + wy + 0.5 + EPS).floor() as i32);
        for r in r0..=r1 { for c in c0..=c1 {
            if can_attack_from_tile(b, u, e, r, c) { let k = r * COLS + c; match goals.iter_mut().find(|g| g.0 == k) { Some(g) => g.1 = Some(e), None => goals.push((k, Some(e))) } }
        } }
    }
    if goals.is_empty() { None } else { find_ground_route(b, u, &goals, false) }
}
fn update_empty_field_target(b: &mut Battle, u: UId) -> bool {
    let any = b.enemies.iter().any(|&e| b.units[e].alive && b.units[e].deployed);
    let (tr, tc) = (b.units[u].tile_r, b.units[u].tile_c);
    let s = st(b, u);
    if any {
        if s.empty_init && !s.had_enemies { s.idle_target = None; if s.route.as_ref().map(|r| r.idle).unwrap_or(false) { s.route = None; } }
        s.had_enemies = true; s.empty_init = true;
        return true;
    }
    if s.had_enemies || !s.empty_init { s.idle_target = Some((tc as f64, tr as f64)); s.had_enemies = false; s.empty_init = true; s.route = None; }
    false
}
fn set_position(b: &mut Battle, u: UId, x: f64, y: f64) -> bool {
    let (r, c) = (crate::jsmath::round(y) as i32, crate::jsmath::round(x) as i32);
    if r != b.units[u].tile_r || c != b.units[u].tile_c {
        if !b.grid.ground_passable(r, c, false) { return false; }
        b.units[u].tile_r = r; b.units[u].tile_c = c;
        let k = (r * COLS + c) as u64;
        let elevated = b.mem.get("_elevated").and_then(|e| e.as_array()).map(|a| a.iter().any(|x| x.as_u64() == Some(k))).unwrap_or(false);
        b.units[u].ground = b.grid.is_low(r, c) && !elevated;
        b.refresh_range(u);
    }
    b.units[u].x = x; b.units[u].y = y;
    true
}
fn sign(v: f64) -> f64 { if v > 0.0 { 1.0 } else if v < 0.0 { -1.0 } else { v } }
fn walk_path(b: &mut Battle, u: UId, route: &mut LRoute, dt: f64) {
    let mut budget = crate::jsmath::max(0.0, b.units[u].s().move_speed) * MOVE_SCALE * crate::jsmath::max(0.0, dt);
    let mut moved = false;
    let mut guard = ROWS * COLS + 2;
    while budget > EPS && guard > 0 {
        guard -= 1;
        if route.index >= route.path.len() {
            if route.idle { break; }
            let t = route.target.unwrap();
            let (ux, uy) = (b.units[u].x, b.units[u].y);
            if !in_attack_range(b, u, t, ux, uy) {
                let (r, c) = *route.path.last().unwrap();
                let (px, py) = attack_point_in_tile(b, t, r, c);
                let (dx, dy) = (px - ux, py - uy);
                let d = hypot(dx, dy);
                if d <= EPS { break; }
                let step = crate::jsmath::min(budget, d);
                if set_position(b, u, ux + dx / d * step, uy + dy / d * step) { moved = true; budget -= step; continue; }
            }
            break;
        }
        let (ty, tx) = (route.path[route.index].0 as f64, route.path[route.index].1 as f64);
        let (ux, uy) = (b.units[u].x, b.units[u].y);
        let (dx, dy) = (tx - ux, ty - uy);
        let step_x = if route.first_axis == Some('y') && dy.abs() > EPS { 0.0 } else if dx.abs() > EPS { dx } else { 0.0 };
        let step_y = if step_x == 0.0 { dy } else { 0.0 };
        let dist = step_x.abs() + step_y.abs();
        if dist <= EPS { route.index += 1; route.first_axis = None; continue; }
        let step = crate::jsmath::min(budget, dist);
        let mut nx = ux + sign(step_x) * step; let mut ny = uy + sign(step_y) * step;
        let (nr, nc) = (crate::jsmath::round(ny) as i32, crate::jsmath::round(nx) as i32);
        let (tr, tc) = (b.units[u].tile_r, b.units[u].tile_c);
        if (nr != tr || nc != tc) && !b.grid.ground_passable(nr, nc, false) {
            let boundary = if step_x > 0.0 { tc as f64 + 0.5 - EPS } else if step_x < 0.0 { tc as f64 - 0.5 + EPS } else if step_y > 0.0 { tr as f64 + 0.5 - EPS } else { tr as f64 - 0.5 + EPS };
            nx = if step_x != 0.0 { boundary } else { ux }; ny = if step_y != 0.0 { boundary } else { uy };
            let clamped = (nx - ux).abs() + (ny - uy).abs();
            if clamped > EPS && set_position(b, u, nx, ny) { moved = true; }
            break;
        }
        if !set_position(b, u, nx, ny) { break; }
        moved = true; budget -= step;
        if (b.units[u].x - tx).abs() <= EPS && (b.units[u].y - ty).abs() <= EPS { route.index += 1; route.first_axis = None; }
    }
    b.units[u].moving = moved;
}
fn route_step_blocked(b: &Battle, u: UId, r: &LRoute) -> bool {
    match r.path.get(r.index) { Some(&(nr, nc)) => (nr != b.units[u].tile_r || nc != b.units[u].tile_c) && !b.grid.ground_passable(nr, nc, false), None => false }
}
/// lethania.js pursueGroundEnemy(battle, unit, dt): four-way ground pursuit (莱塔尼亚 summons and the 谢拉格 giant)
pub fn pursue_ground_enemy(b: &mut Battle, u: UId, dt: f64) { move_toward_target(b, u, dt); }
/// moveTowardTarget(battle, unit, dt)
fn move_toward_target(b: &mut Battle, u: UId, dt: f64) {
    b.units[u].moving = false;
    if !b.units[u].alive || !b.units[u].deployed { return; }
    let has_living = update_empty_field_target(b, u);
    let birth = birth_local_targets(b, u);
    if let Some(t) = &birth { assign_birth_block(b, u, t); }
    if !b.units[u].can_act() || b.units[u].s().flags.has("noMove") || !b.units[u].blocking.is_empty() || b.units[u].s().move_speed <= 0.0 || b.time - b.units[u].last_attack_at < ATTACK_ANIM_TIME - EPS { return; }
    if birth.is_some() { st(b, u).route = None; return; }
    let rule = b.units[u].profile.as_ref().map(|p| p.rule());
    let es = b.enemies.clone();
    let targets: Vec<UId> = es.into_iter().filter(|&e| b.can_target_enemy(Some(u), e, rule)).collect();
    let (ux, uy) = (b.units[u].x, b.units[u].y);
    if targets.iter().any(|&e| in_attack_range(b, u, e, ux, uy)) { st(b, u).route = None; return; }
    if targets.is_empty() {
        if has_living { return; }
        if !b.grid.ground_passable(b.units[u].tile_r, b.units[u].tile_c, false) { return; }
        let idle = match st(b, u).idle_target { Some(i) => i, None => return };
        let goal = crate::jsmath::round(idle.1) as i32 * COLS + crate::jsmath::round(idle.0) as i32;
        let mut route = st(b, u).route.take();
        if let Some(r) = &route { if !r.idle || r.goal_key != goal || r.version != b.grid.version { route = None; } }
        if let Some(r) = &route { if route_step_blocked(b, u, r) { route = None; } }
        if route.is_none() { let (gr, gc) = (crate::jsmath::round(idle.1) as i32, crate::jsmath::round(idle.0) as i32); route = if b.grid.ground_passable(gr, gc, false) { find_ground_route(b, u, &[(gr * COLS + gc, None)], true) } else { None }; }
        if let Some(mut r) = route { walk_path(b, u, &mut r, dt); st(b, u).route = Some(r); } else { st(b, u).route = None; }
        return;
    }
    let mut route = st(b, u).route.take();
    if let Some(r) = &route {
        let last = *r.path.last().unwrap();
        if r.idle || !r.target.map(|t| targets.contains(&t)).unwrap_or(false) || r.version != b.grid.version || !can_attack_from_tile(b, u, r.target.unwrap(), last.0, last.1) { route = None; }
    }
    if let Some(r) = &route { if route_step_blocked(b, u, r) { route = None; } }
    if route.is_none() { route = find_attack_position(b, u, &targets); }
    if let Some(mut r) = route { walk_path(b, u, &mut r, dt); st(b, u).route = Some(r); } else { st(b, u).route = None; }
}

/// battle.spawnToken(pid, id, row, col, { ...lethaniaSummon(id, raw), lethaniaPursuit, position })
fn spawn_note(b: &mut Battle, pid: &str, id: &str, row: i32, col: i32) -> Option<UId> {
    let rec = b.data.raw.get("game").and_then(|g| g.get("lethaniaTokens")).and_then(|t| t.get(id)).cloned()?;
    let pi = b.player_index(Some(pid))?;
    if !b.grid.in_rect(row, col) { return None; }
    let def = Rc::new(crate::sim::defs::OpDef::from(&rec["def"]));
    let dir = b.players[pi].dir;
    let u = b.make_ally(Some(pi), def, Kind::Token, row, col, None, dir, Value::Null);
    b.units[u].mem.insert("lethaniaPursuit".into(), true.into()); b.units[u].leth_pursuit = true;
    b.mem.insert("_lethaniaPursuers".into(), true.into()); b.mem_bits |= 2;
    let s = &rec["stats"];
    if let Some(v) = s.get("moveSpeed").and_then(|x| x.as_f64()) { b.units[u].base.move_speed = v; }
    if let Some(v) = s.get("rangeRadius").and_then(|x| x.as_f64()) { b.units[u].base.range_radius = v; }
    if let Some(v) = s.get("blockCnt").and_then(|x| x.as_f64()) { b.units[u].base.block_cnt = v; }
    let ranged = rec["ranged"].as_bool().unwrap_or(false);
    let radius = rec["radius"].as_f64().unwrap_or(0.0);
    // lethania.js lethaniaSummon: Sk1 (INCREASE_WHEN_ATTACK) spCost → after that many attacks the next one strikes twice
    let sk1 = rec["raw"].get("skills").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|s| s.get("prefabKey").and_then(|x| x.as_str()) == Some("Sk1")).cloned());
    let double_after = crate::jsmath::max(0.0, { let v = crate::jsv::to_number(sk1.as_ref().and_then(|s| s.get("spCost"))); if v.is_nan() { 0.0 } else { v } }.floor());
    // the attackIds of the pending double strikes (unit.mem.chorusDoubleIds, a Set); the attack counter is mem.chorusAtkSp
    let double_ids: Rc<std::cell::RefCell<Vec<u64>>> = Default::default();
    let hits_fn: Option<crate::sim::professions::HitsFn> = if double_after > 0.0 {
        let ids = double_ids.clone();
        Some(Rc::new(move |_b: &mut Battle, _u: UId, info: &crate::sim::ai::HitInfo| if ids.borrow().contains(&info.attack_id) { 2.0 } else { 1.0 }))
    } else { None };
    let kit = super::Kit { trait_: Some(super::ProfileOv { attack: Some(if ranged { "ranged" } else { "melee" }.into()), dmg_type: Some("arts".into()), projectile: Some(if ranged { "bolt" } else { "none" }.into()),
        can_hit_fly: Some(ranged), attack_range_radius: Some(radius), strict_attack_range: if ranged { Some(true) } else { None }, hits_fn, ..Default::default() }),
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            bt.units[unit].mem.insert("lethaniaPursuit".into(), true.into()); bt.units[unit].leth_pursuit = true;
            bt.mem.insert("_lethaniaPursuers".into(), true.into()); bt.mem_bits |= 2;
            bt.units[unit].motion = "GROUND".into();
            // 禁疗: players.js's trait:abnormal (noHeal) upgraded to also carry healFree (HP regeneration still applies)
            let mut ab = BuffSpec::new("trait:abnormal"); ab.flags = Some(Flags::of(&["noHeal", "healFree"])); ab.persist = true; ab.allow_dead = true; ab.refresh = Some(Refresh::Replace);
            bt.add_buff(unit, ab);
            if double_after > 0.0 {
                bt.units[unit].mem.insert("chorusAtkSp".into(), 0.into());
                let ids = double_ids.clone();
                bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.attacker != Some(unit) || !b2.units[unit].alive { return; }
                    if !c.targets.iter().any(|&t| b2.units[t].alive) { return; }
                    let sp = num(b2.units[unit].mem.get("chorusAtkSp"), 0.0);
                    if sp >= double_after {
                        ids.borrow_mut().push(b2.attack_seq + 1);
                        b2.units[unit].mem.insert("chorusAtkSp".into(), 0.into());
                    } else {
                        b2.units[unit].mem.insert("chorusAtkSp".into(), (sp + 1.0).into());
                    }
                }), -1000.0, Owner::Unit(unit), false);
            }
            bt.on("tick", Rc::new(move |b2: &mut Battle, c: &mut Ctx| move_toward_target(b2, unit, c.dt)), 0.0, Owner::Unit(unit), false);
        })), ..Default::default() };
    b.setup_unit_with(u, Some(kit));
    if !b.deploy(u, crate::sim::deploy::DeployOpts { mobile_position: Some((col as f64, row as f64)), ..Default::default() }) {
        b.units[u].removed = true; b.off_owner(&Owner::Unit(u)); return None;
    }
    Some(u)
}

/// regulation.js installLethania(battle, pid, effectId, members)
pub fn install(b: &mut Battle, pid: &str, members: Vec<UId>) {
    let bb = super::bonds::buff_params(super::bonds::bond_record(b, "lethaniaShip"), "act3autochess_bond_eff_lethania").unwrap_or_default();
    let power = super::bonds::reached_pub(b, pid, "lethaniaShip", num(bb.get("power_bond_char_cnt"), 0.0));
    let pid = pid.to_string();
    let (bb2, pid2, m2) = (bb.clone(), pid.clone(), members.clone());
    let apply: Rc<dyn Fn(&mut Battle)> = Rc::new(move |bt: &mut Battle| {
        let l = super::bonds::bond_layers(bt, &pid2, "lethaniaShip");
        let mods = super::bonds::direct_mods(num(bb2.get("atk_base"), 0.0) + num(bb2.get("atk_per_stack"), 0.0) * l, 0.0, 0.0);
        for &u in &m2 { super::bonds::passive_buff_pub(bt, u, "bond:lethania", mods.clone()); }
        let toks: Vec<UId> = bt.ally_units.iter().copied().filter(|&u| bt.units[u].owner_id.as_deref() == Some(pid2.as_str()) && bt.units[u].kind == Kind::Token && (bt.units[u].def_id == NOTE || bt.units[u].def_id == CHORUS)).collect();
        for u in toks { super::bonds::passive_buff_pub(bt, u, "bond:lethania", mods.clone()); }
    });
    // 一个乐部's attack-speed aura: every member gets aspd n · (base + per_stack · floor(L / stackStep)) while n choruses of
    // this player live (recomputed when a chorus spawns or dies and when the layers change)
    let chorus_aura: Rc<dyn Fn(&mut Battle)> = { let (pid3, m3) = (pid.clone(), members.clone()); Rc::new(move |bt: &mut Battle| {
        let tb = bt.data.raw.get("game").and_then(|g| g.get("lethaniaTokens")).and_then(|t| t.get(CHORUS)).and_then(|r| r["raw"].get("talents")).and_then(|t| t.get("bb")).cloned().unwrap_or(Value::Null);
        let step = num(tb.get("Aura.stackStep"), 0.0);
        let l = super::bonds::bond_layers(bt, &pid3, "lethaniaShip");
        let each = num(tb.get("Aura.base_attack_speed"), 0.0) + num(tb.get("Aura.attack_speed_per_stack"), 0.0) * (if step > 0.0 { (l / step).floor() } else { 0.0 });
        let n = bt.ally_units.iter().filter(|&&u| bt.units[u].alive && bt.units[u].owner_id.as_deref() == Some(pid3.as_str()) && bt.units[u].kind == Kind::Token && bt.units[u].def_id == CHORUS).count() as f64;
        for &u in &m3 {
            if n > 0.0 && each != 0.0 && !each.is_nan() { super::bonds::passive_buff_pub(bt, u, "bond:lethania:aura", vec![("aspd".into(), n * each)]); }
            else { bt.remove_buff_key(u, "bond:lethania:aura"); }
        }
    }) };
    apply(b);
    { let (a, ca) = (apply.clone(), chorus_aura.clone()); super::bonds::on_layers(b, &pid, "lethaniaShip", Rc::new(move |bt: &mut Battle| { a(bt); ca(bt); })); }
    let apply2 = apply.clone();
    let ca2 = chorus_aura.clone();
    let summon_one = Rc::new(move |bt: &mut Battle, anchor: UId| {
        let cap = if power { num(bb.get("summon_cnt_max_2"), 20.0) } else { num(bb.get("summon_cnt_max_1"), 10.0) };
        let alive = bt.ally_units.iter().filter(|&&u| bt.units[u].owner_id.as_deref() == Some(pid.as_str()) && bt.units[u].alive && bt.units[u].kind == Kind::Token && (bt.units[u].def_id == NOTE || bt.units[u].def_id == CHORUS)).count() as f64;
        if alive >= cap { return; }
        let l = super::bonds::bond_layers(bt, &pid, "lethaniaShip");
        let p = crate::jsmath::min(num(bb.get("summon_prob_max"), 1.0), num(bb.get("summon_prob_base"), 1.0) + num(bb.get("summon_prob_per_stack"), 0.0) * l);
        if !(bt.rng.next() < p) { return; }
        let mut id = NOTE;
        if power { let big = crate::jsmath::min(num(bb.get("big_prob_max"), 1.0), num(bb.get("big_prob_base"), 0.0) + num(bb.get("big_prob_per_stack"), 0.0) * l); if bt.rng.next() < big { id = CHORUS; } }
        let raw = match bt.data.raw.get("game").and_then(|g| g.get("lethaniaTokens")).and_then(|t| t.get(id)).map(|r| r["raw"].clone()) { Some(r) => r, None => return };
        let (r0, r1, c0, c1) = bt.grid.rect;
        let a = &bt.units[anchor];
        let dk = if a.side == Side::Ally { a.tile_r * COLS + a.tile_c } else { crate::jsmath::round(a.y) as i32 * COLS + crate::jsmath::round(a.x) as i32 };
        if dk < 0 { return; }
        let row0 = r0.max(r1.min(dk / COLS)); let col0 = c0.max(c1.min(dk % COLS));
        // nearestWalkTile: the death tile when its mask is WALK, else the nearest WALK tile of the rect
        let (row, col) = match nearest_walk_tile(bt, row0, col0) { Some(t) => t, None => return };
        let u = match spawn_note(bt, &pid, id, row, col) { Some(u) => u, None => return };
        if id == NOTE { capture_birth_mode(bt, u); }
        let tb = raw.get("talents").and_then(|t| t.get("bb")).cloned().unwrap_or(Value::Null);
        if id == CHORUS { ca2(bt); }
        let (ratio, iv) = (num(tb.get("Bleeding.hp_ratio"), 0.0), num(tb.get("Bleeding.interval"), 1.0));
        if ratio > 0.0 && iv > 0.0 {
            bt.every(iv, Rc::new(move |b2: &mut Battle, _s| { if !b2.units[u].alive { return; } let mh = b2.units[u].s().max_hp; b2.deal_hp_lose(u, ratio * mh, Some(u), vec!["bond:lethania:bleed".into()], false); }), Owner::Unit(u), false);
        }
        apply2(bt);
    });
    let pid_d = b.players.iter().map(|p| p.player_id.clone()).find(|p| p == &pid_of(&members, b)).unwrap_or_default();
    let ca3 = chorus_aura;
    b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let u = match c.unit { Some(u) => u, None => return };
        if bt.units[u].def_id == CHORUS && bt.units[u].owner_id.as_deref() == Some(pid_d.as_str()) { ca3(bt); }
        // HP_ZERO and HP_ZERO_WITH_NO_SOURCE both arrive as 'killed'; FALLDOWN is 'falldown' (nothing emits it yet)
        if c.reason.as_deref() != Some("killed") && c.reason.as_deref() != Some("falldown") { return; }
        if bt.units[u].side == Side::Enemy { summon_one(bt, u); return; }
        if power && bt.units[u].side == Side::Ally && bt.units[u].kind == Kind::Op && bt.units[u].owner_id.as_deref() == Some(pid_d.as_str()) { summon_one(bt, u); }
    }), 0.0, Owner::None, false);
}
/// regulation.js nearestWalkTile(battle, fromR, fromC): the death tile when it is WALK (`pass === 'ALL'`, obstacles
/// ignored), else the nearest (Manhattan; scan order breaks ties) such tile of the rect
fn nearest_walk_tile(b: &Battle, fr: i32, fc: i32) -> Option<(i32, i32)> {
    if b.grid.walkable_ign(fr, fc, true) { return Some((fr, fc)); }
    let (r0, r1, c0, c1) = b.grid.rect;
    let mut best = None; let mut bd = i32::MAX;
    for r in r0..=r1 { for c in c0..=c1 {
        if !b.grid.walkable_ign(r, c, true) { continue; }
        let d = (r - fr).abs() + (c - fc).abs();
        if d < bd { bd = d; best = Some((r, c)); }
    } }
    best
}
fn pid_of(members: &[UId], b: &Battle) -> String { members.first().and_then(|&m| b.units[m].owner_id.clone()).unwrap_or_default() }

#[cfg(test)]
mod tests {
    use super::spawn_note;
    use crate::sim::{ai::HitInfo, defs::SimData, hooks::Ctx, Battle, Kind, Side};
    use serde_json::json;
    use std::rc::Rc;

    #[test]
    fn chorus_is_an_ally_and_doubles_the_attack_after_three_valid_attacks() {
        let data = Rc::new(SimData::load(concat!(
            env!("CARGO_MANIFEST_DIR"), "/../data/simdata_v3_1_1_diy_p1.json"
        )));
        let spec = json!({"kind":"normal","stageId":"act3autochess_m02",
            "players":[{"playerId":"probe","coords":"field","units":[]}]});
        let mut b = Battle::new(data, &spec, 1, "probe");
        b.start();
        b.queue_spawn(&json!({"time":0,"enemyKey":"enemy_1000_gopro_2",
            "route":{"motion":"WALK","start":[10,5],"end":[10,0]}}),true);
        b.process_spawns();
        let e = b.enemies[0];
        let u = spawn_note(&mut b, "probe", "enemy_9026_acltm", 10, 3).unwrap();
        assert!(b.units[u].kind == Kind::Token && b.units[u].side == Side::Ally);
        let hits = b.units[u].profile.as_ref().unwrap().hits_fn.clone().unwrap();
        b.emit("beforeAttack", &mut Ctx { attacker: Some(u), ..Default::default() });
        for expected in [1., 1., 1., 2., 1.] {
            b.emit("beforeAttack", &mut Ctx {
                attacker: Some(u), targets: vec![e], ..Default::default()
            });
            b.attack_seq += 1;
            let info = HitInfo { attack_id: b.attack_seq, is_skill: false, index: 0,
                fortress_melee: false, energy: 0. };
            assert_eq!(hits(&mut b, u, &info), expected);
        }
        assert_eq!(b.error_count, 0, "{:?}", b.errors);
    }
}
