//! server/sim/ai.js: operator attack loop (effectiveProfile, updateAlly, acquireTargets, performAttack, resolveHit, heals)
//! and enemy AI (routes: compileRoute / planLeg / advanceRoute / remainingDistance; updateEnemy; enemyAttack) +
//! simdata.js normalizeRoute.
use super::attack::DmgOpts;
use super::fixed;
use super::hooks::Ctx;
use super::professions::Profile;
use super::unit::*;
use super::{Battle, ALLY_COLLIDER_RADIUS, ATTACK_PAUSE, COLS, MOVE_SCALE};
use crate::detmath::{hypot, powi};
use serde_json::Value;

// ---------------------------------------------------------------- routes
#[derive(Clone, Debug)]
pub struct Checkpoint { pub typ: String, pub pos: (f64, f64), pub time: f64 }
#[derive(Clone, Debug)]
pub struct RouteSpec { pub motion: String, pub start: Option<(f64, f64)>, pub end: Option<(f64, f64)>, pub checkpoints: Vec<Checkpoint> }
#[derive(Clone, Debug)]
pub struct Leg { pub t: &'static str, pub r: f64, pub c: f64, pub time: f64, pub fin: bool }
#[derive(Clone, Debug, Default)]
pub struct RouteState {
    pub legs: Vec<Leg>, pub leg_idx: usize, pub pts: Option<Vec<(f64, f64)>>, pub pt_idx: usize, pub suffix: Vec<f64>, pub version: i64,
    pub wait_left: Option<f64>, pub tail: Option<Vec<f64>>, pub tail_version: i64,
}

fn num(v: Option<&Value>, d: f64) -> f64 {
    match v { Some(Value::Number(n)) => n.as_f64().filter(|x| x.is_finite()).unwrap_or(d), Some(Value::String(s)) if !s.trim().is_empty() => s.trim().parse::<f64>().ok().filter(|x| x.is_finite()).unwrap_or(d), _ => d }
}
fn pair_of(v: Option<&Value>) -> Option<(f64, f64)> {
    match v? { Value::Array(a) => Some((num(a.first(), 0.0), num(a.get(1), 0.0))), Value::Object(o) => Some((num(o.get("row").or(o.get("r")), 0.0), num(o.get("col").or(o.get("c")), 0.0))), _ => None }
}
fn norm_cp_type(t: Option<&Value>) -> String {
    let s = t.and_then(|x| x.as_str()).unwrap_or("MOVE").to_uppercase();
    if s.contains("DISAPPEAR") { "DISAPPEAR" } else if s.contains("APPEAR") { "APPEAR" } else if s.contains("WAIT") { "WAIT" } else { "MOVE" }.to_string()
}
fn portal_appear(cps: &mut Vec<Checkpoint>) {
    let mut i = 0;
    while i < cps.len() {
        if cps[i].typ == "DISAPPEAR" {
            let mut j = i + 1;
            while j < cps.len() && cps[j].typ == "WAIT" { j += 1; }
            if j < cps.len() && cps[j].typ == "MOVE" { let p = cps[j].pos; cps.insert(j, Checkpoint { typ: "APPEAR".into(), pos: p, time: 0.0 }); }
        }
        i += 1;
    }
}
/// simdata.js normalizeRoute(r)
pub fn normalize_route(r: &Value) -> RouteSpec {
    let m = r.get("motion").or(r.get("m")).and_then(|x| x.as_str()).unwrap_or("W").to_uppercase();
    let motion = if m.starts_with('F') { "FLY" } else { "WALK" }.to_string();
    let start = pair_of(r.get("start").or(r.get("s")).or(r.get("startPosition")));
    let end = pair_of(r.get("end").or(r.get("e")).or(r.get("endPosition")));
    let mut cps = vec![];
    if let Some(steps) = r.get("steps").and_then(|x| x.as_array()).filter(|a| !a.is_empty()) {
        for st in steps { cps.push(Checkpoint { typ: norm_cp_type(st.get("t").or(st.get("type"))), pos: pair_of(st.get("p").or(st.get("pos"))).unwrap_or((0.0, 0.0)), time: num(st.get("s").or(st.get("time")), 0.0) }); }
        portal_appear(&mut cps);
        return RouteSpec { motion, start, end, checkpoints: cps };
    }
    for cp in r.get("checkpoints").or(r.get("cp")).and_then(|x| x.as_array()).cloned().unwrap_or_default() {
        match &cp {
            Value::Array(a) if a.first().map(|x| x.is_number()).unwrap_or(false) => cps.push(Checkpoint { typ: "MOVE".into(), pos: (num(a.first(), 0.0), num(a.get(1), 0.0)), time: 0.0 }),
            Value::Array(a) => cps.push(Checkpoint { typ: norm_cp_type(a.first()), pos: (num(a.get(1), 0.0), num(a.get(2), 0.0)), time: num(a.get(3), 0.0) }),
            Value::Object(o) => cps.push(Checkpoint { typ: norm_cp_type(o.get("type")), pos: pair_of(o.get("pos").or(o.get("position"))).unwrap_or((0.0, 0.0)), time: num(o.get("time").or(o.get("t")), 0.0) }),
            _ => {}
        }
    }
    portal_appear(&mut cps);
    RouteSpec { motion, start, end, checkpoints: cps }
}
/// compileRoute(route, rect)
pub fn compile_route(route: &RouteSpec, rect: Option<super::Rect>) -> Vec<Leg> {
    let cr = |r: f64| match rect { Some(R) => crate::jsmath::max(R.r0 as f64, crate::jsmath::min(R.r1 as f64, r)), None => r };
    let cc = |c: f64| match rect { Some(R) => crate::jsmath::max(R.c0 as f64, crate::jsmath::min(R.c1 as f64, c)), None => c };
    let mut legs = vec![];
    for cp in &route.checkpoints {
        match cp.typ.as_str() {
            "MOVE" => legs.push(Leg { t: "move", r: cr(cp.pos.0), c: cc(cp.pos.1), time: 0.0, fin: false }),
            "WAIT" => legs.push(Leg { t: "wait", r: 0.0, c: 0.0, time: if cp.time.is_finite() { crate::jsmath::max(0.0, cp.time) } else { 0.0 }, fin: false }),
            "DISAPPEAR" => legs.push(Leg { t: "disappear", r: 0.0, c: 0.0, time: 0.0, fin: false }),
            "APPEAR" => legs.push(Leg { t: "appear", r: cr(cp.pos.0), c: cc(cp.pos.1), time: 0.0, fin: false }),
            _ => {}
        }
    }
    if let Some(e) = route.end { legs.push(Leg { t: "move", r: cr(e.0), c: cc(e.1), time: 0.0, fin: true }); }
    legs
}
fn tile_key(b: &Battle, e: UId) -> i32 {
    let (r, c) = (crate::jsmath::round(b.units[e].y) as i32, crate::jsmath::round(b.units[e].x) as i32);
    if crate::grid::Grid::in_bounds(r, c) { r * COLS + c } else { -1 }
}
fn leg_field(b: &Battle, r: f64, c: f64, k: i32) -> Option<std::rc::Rc<crate::grid::FlowField>> {
    let (r, c) = (r as i32, c as i32);
    let f = b.grid.flow_field(r, c, false);
    if k >= 0 && f.dist[k as usize] >= 0 { return Some(f); }
    let f2 = b.grid.flow_field(r, c, true);
    if k >= 0 && f2.dist[k as usize] >= 0 { return Some(f2); }
    None
}
fn plan_leg(b: &mut Battle, e: UId, leg: &Leg) {
    let pts: Vec<(f64, f64)>;
    if b.units[e].motion == "FLY" { pts = vec![(leg.c, leg.r)]; }
    else {
        let k = tile_key(b, e);
        let f = leg_field(b, leg.r, leg.c, k);
        let mut p = vec![];
        if let Some(f) = &f {
            let mut x = k; let mut guard = COLS * 32;
            while x != f.dest && guard > 0 { guard -= 1; x = f.next[x as usize]; if x < 0 { break; } p.push(((x % COLS) as f64, (x / COLS) as f64)); }
        }
        if p.last().map(|l| l.0 != leg.c || l.1 != leg.r).unwrap_or(true) { p.push((leg.c, leg.r)); }
        if f.is_some() {
            let (ex, ey) = (b.units[e].x, b.units[e].y);
            let (kx, ky) = ((k % COLS) as f64, (k / COLS) as f64);
            if (ex != kx || ey != ky) && !crate::grid::straight_clear(&b.grid, ex, ey, p[0].0, p[0].1) { p.insert(0, (kx, ky)); }
        }
        pts = p;
    }
    let mut suf = vec![0.0; pts.len()];
    for i in (0..pts.len().saturating_sub(1)).rev() { suf[i] = suf[i + 1] + fixed::length(pts[i + 1].0 - pts[i].0, pts[i + 1].1 - pts[i].1); }
    let ver = b.grid.version as i64;
    let rs = &mut b.units[e].route;
    rs.pts = Some(pts); rs.pt_idx = 0; rs.version = ver; rs.suffix = suf;
}
fn tail_length(b: &mut Battle, e: UId, idx: usize) -> f64 {
    let ver = b.grid.version as i64;
    if b.units[e].route.tail_version != ver || b.units[e].route.tail.is_none() {
        let legs = b.units[e].route.legs.clone();
        let mut tail = vec![0.0; legs.len() + 1];
        let mut starts = vec![];
        let (mut pr, mut pc) = (crate::jsmath::round(b.units[e].spawn_y), crate::jsmath::round(b.units[e].spawn_x));
        for l in &legs { starts.push((pr, pc)); if l.t == "move" || l.t == "appear" { pr = l.r; pc = l.c; } }
        let fly = b.units[e].motion == "FLY";
        for i in (0..legs.len()).rev() {
            let l = &legs[i];
            let mut len = 0.0;
            if l.t == "move" {
                let (sr, sc) = starts[i];
                len = fixed::length(l.r - sr, l.c - sc);
                if !fly && crate::grid::Grid::in_bounds(sr as i32, sc as i32) {
                    let k = sr as i32 * COLS + sc as i32;
                    let fl = match leg_field(b, l.r, l.c, k) { Some(f) => b.grid.field_length(&f, k), None => f64::INFINITY };
                    if fl.is_finite() { len = fl; }
                }
            }
            tail[i] = tail[i + 1] + len;
        }
        b.units[e].route.tail = Some(tail); b.units[e].route.tail_version = ver;
    }
    b.units[e].route.tail.as_ref().unwrap().get(idx).copied().unwrap_or(0.0)
}
/// remainingDistance(b, e)
pub fn remaining_distance(b: &mut Battle, e: UId) -> f64 {
    let li = b.units[e].route.leg_idx;
    let mut d = tail_length(b, e, li + 1);
    let u = &b.units[e];
    if let Some(leg) = u.route.legs.get(li) {
        if leg.t == "move" {
            match &u.route.pts { Some(p) if u.route.pt_idx < p.len() => { let q = p[u.route.pt_idx]; d += fixed::length(q.0 - u.x, q.1 - u.y) + u.route.suffix[u.route.pt_idx]; }
                _ => { d += fixed::length(leg.c - u.x, leg.r - u.y); } }
        }
    }
    d
}

// ---------------------------------------------------------------- profiles
/// effectiveProfile(u)
pub fn effective_profile(b: &Battle, u: UId) -> std::rc::Rc<Profile> {
    let base = b.units[u].profile.as_ref().unwrap();
    // attackOverride() / targetingOverride(): the active skill's spec.attack / spec.targeting while it is timed, passive
    // or pending (skill_attack_override / skill_targeting_override, read in place)
    let s = match b.units[u].skill.as_ref() { Some(s) if s.active => s, _ => return base.clone() };
    let spec = match s.spec.as_ref() { Some(sp) => sp, None => return base.clone() };
    if !(s.is_timed() || s.kind == "passive" || s.pending) || (spec.attack.is_none() && spec.targeting.is_none()) { return base.clone(); }
    // the memo is exact while both inputs are immutable; an attack override with a live noAttack cell (ver3) is not
    let memo = spec.attack.as_ref().map(|a| a.no_attack_cell.is_none()).unwrap_or(true);
    if memo { if let Some(c) = b.units[u].eff_cache.borrow().as_ref() { if std::rc::Rc::ptr_eq(&c.0, base) && std::rc::Rc::ptr_eq(&c.1, spec) { return c.2.clone(); } } }
    let (ov, tg) = (spec.attack.as_ref(), spec.targeting.as_ref());
    let mut p = (**base).clone();
    p.is_skill = true;
    if let Some(ov) = &ov {
        ov.apply_skill(&mut p);
        if ov.dmg_type.as_deref() == Some("heal") && p.heal.is_none() { p.heal = Some(super::professions::Heal { mode: "single".into(), ..Default::default() }); }
        if ov.dmg_type.as_deref().map(|d| d != "heal").unwrap_or(false) && ov.heal.is_none() { p.heal = None; }
    }
    if let Some(tg) = &tg {
        if let Some(m) = tg.max_targets { p.max_targets = m; }
        if let Some(pr) = &tg.priority { p.priority = Some(pr.clone()); }
        if let Some(a) = tg.all_in_range { p.all_in_range = a; }
        if let Some(c) = tg.can_hit_fly { p.can_hit_fly = c; }
    }
    let p = std::rc::Rc::new(p);
    if memo { *b.units[u].eff_cache.borrow_mut() = Some((base.clone(), spec.clone(), p.clone())); }
    p
}

// ---------------------------------------------------------------- ally attack loop
pub fn attack_countdown(cd: f64, dt: f64) -> f64 { let l = cd - dt; if l > 1e-9 { l } else { 0.0 } }

/// an ally's swing (12-20 dev ai.js `u.swing`): the strike tick, its wind-up in frames, the targets locked at the swing's
/// start, the deployment it belongs to and the attack profile it started with
pub struct AllySwing { pub at: u64, pub wind: u64, pub targets: Vec<UId>, pub seq: u64, pub melee: bool, pub prof: std::rc::Rc<Profile>, /** the swing's profile is the unit's own object (JS holds the reference: later in-place edits show at the strike) */ pub own: Option<u64> }

/// strikeFrames(hit, dur, interval): frames from a swing's start to its strike
pub fn strike_frames(hit: f64, dur: f64, interval: f64) -> u64 {
    let hit_f = crate::jsmath::max(0.0, crate::jsmath::round(hit / super::TICK));
    let dur_f = crate::jsmath::max(1.0, crate::jsmath::round(dur / super::TICK));
    let iv_f = crate::jsmath::max(1.0, crate::jsmath::round(interval / super::TICK));
    let at = if iv_f < dur_f { (hit_f * iv_f) / dur_f } else { hit_f };
    crate::jsmath::min(iv_f, (at + 1e-6).floor() + 1.0) as u64
}
/// allyClip(b, u)
fn ally_clip(b: &Battle, u: UId) -> Option<super::defs::Anim> {
    let d = match &b.units[u].def { Def::Op(d) => d, _ => return None };
    if let Some(sk) = b.units[u].skill.as_ref() {
        if !d.skill_anims.is_empty() && sk.active && sk.kind != "passive" {
            let idx = d.skill.as_ref().and_then(|s| s.index).unwrap_or(0).to_string();
            if let Some(c) = d.skill_anims.iter().find(|x| x.0 == idx) { return if c.1 .1.is_some() { Some(c.1) } else { None }; }
        }
    }
    d.attack_anim.filter(|a| a.1.is_some())
}
/// allyWindup(b, u): frames (0 = no clip known)
pub fn ally_windup(b: &mut Battle, u: UId) -> u64 {
    match ally_clip(b, u) { Some(c) => strike_frames(c.1.unwrap(), c.0, b.units[u].s().interval), None => 0 }
}
/// cutSwing(u)
pub fn cut_swing(b: &mut Battle, u: UId) {
    if b.units[u].aswing.is_none() { return; }
    b.units[u].aswing = None;
    b.units[u].atk_cd = 0.0;
}
/// stillLocked(b, u, prof, t)
fn still_locked(b: &mut Battle, u: UId, prof: &Profile, t: UId) -> bool {
    if !b.units[t].alive { return false; }
    if prof.heal.is_some() && prof.dmg_type == "heal" { return b.units[t].side != Side::Enemy && b.units[t].deployed && !b.is_ally_target(t); }
    if b.units[t].side == Side::Enemy { b.can_target_enemy(Some(u), t, Some(prof.rule())) && !prof.skip_enemy.clone().map(|f| f(b, t)).unwrap_or(false) } else { b.is_ally_target(t) }
}
/// strikeIfDue(b, u): true when the swing ended this tick
fn strike_if_due(b: &mut Battle, u: UId) -> bool {
    let (at, seq) = { let sw = b.units[u].aswing.as_ref().unwrap(); (sw.at, sw.seq) };
    if seq != b.units[u].deploy_seq { b.units[u].aswing = None; return true; }
    if b.tick_count < at { return false; }
    let sw = b.units[u].aswing.take().unwrap();
    // JS keeps the profile object: the unit's own one, edited in place since the swing began (a skill's end restoring a
    // field), is what strikes — Rust's copy-on-write gave the swing a stale copy
    let prof = match sw.own { Some(pid) => b.units[u].profile.clone().filter(|c| c.pid == pid).unwrap_or_else(|| sw.prof.clone()), None => sw.prof.clone() };
    if prof.fortress { todo!("fortress swing"); }
    let targets: Vec<UId> = if prof.range_aoe || prof.all_in_range { acquire_targets(b, u, &prof) }
        else { let mut v = vec![]; for &t in &sw.targets { if still_locked(b, u, &prof, t) { v.push(t); } } v };
    if !targets.is_empty() { perform_attack_w(b, u, &prof, targets, false, sw.wind as f64 * super::TICK); }
    true
}
fn no_attack_now(b: &mut Battle, u: UId, prof: &Profile) -> bool {
    let disarm = b.units[u].s().flags.has("disarm");
    let sk = b.units[u].skill.as_ref();
    prof.no_attack || (prof.no_attack_unless_skill && !sk.map(|s| s.active).unwrap_or(false)) || disarm || sk.map(|s| s.cast.is_some()).unwrap_or(false)
}

#[inline(never)] pub fn update_ally(b: &mut Battle, u: UId, dt: f64) {
    b.units[u].cd_tick = b.tick_count;
    if b.units[u].atk_cd > 0.0 && b.units[u].can_act() { b.units[u].atk_cd = attack_countdown(b.units[u].atk_cd, dt); }
    if !b.units[u].blocking.is_empty() { enforce_block_capacity(b, u); }
    if !b.units[u].can_act() || b.units[u].profile.is_none() { cut_swing(b, u); return; }
    if b.range_changed(u) { b.refresh_range(u); }
    let mut prof = effective_profile(b, u);
    if no_attack_now(b, u, &prof) { cut_swing(b, u); return; }
    if b.units[u].aswing.is_some() {
        if !strike_if_due(b, u) || b.units[u].atk_cd > 0.0 || !b.units[u].alive || !b.units[u].can_act() { return; }
        prof = effective_profile(b, u);
        if no_attack_now(b, u, &prof) { return; }
    }
    if b.units[u].atk_cd > 0.0 { return; }
    if let Some(ca) = prof.can_attack.clone() {
        if !ca(b, u) { if prof.store_energy.is_some() { b.units[u].mem.insert("_hadTarget".into(), false.into()); store_energy(b, u, &prof); } return; }
    }
    let mut targets = acquire_targets(b, u, &prof);
    // a DEFAULT charged heal can replace this attack with an eligible ally even when no enemy exists (#406)
    if targets.is_empty() && b.skill_trigger_allies(u) && b.skill_on_about_to_attack(u) {
        if b.units[u].skill.as_ref().map(|s| s.cast.is_some()).unwrap_or(false) { return; }
        prof = effective_profile(b, u);
        if prof.no_attack || !b.units[u].alive { return; }
        targets = acquire_targets(b, u, &prof);
    }
    else if targets.is_empty() { let c = committed_attack_targets(b, u, &prof); if !c.is_empty() { targets = c; } }
    if targets.is_empty() { b.units[u].mem.insert("_hadTarget".into(), false.into()); store_energy(b, u, &prof); return; }
    b.units[u].mem.insert("_hadTarget".into(), true.into());
    if b.units[u].skill.is_some() && b.skill_on_about_to_attack(u) {
        // a cast clip replaces this attack: the unit attacks when the clip has ended
        if b.units[u].skill.as_ref().map(|s| s.cast.is_some()).unwrap_or(false) { return; }
        prof = effective_profile(b, u);
        if prof.no_attack || !b.units[u].alive { return; }
        targets = acquire_targets(b, u, &prof);
        if targets.is_empty() { store_energy(b, u, &prof); return; }
    }
    let wind = ally_windup(b, u);
    if wind == 0 {
        perform_attack(b, u, &prof, targets, false);
        let iv = b.units[u].s().interval;
        b.units[u].atk_cd = crate::jsmath::max(b.units[u].atk_cd, iv);
        return;
    }
    let iv = b.units[u].s().interval;
    b.units[u].atk_cd = crate::jsmath::max(b.units[u].atk_cd, iv);
    let seq = b.units[u].deploy_seq;
    let melee = prof.fortress_melee;
    let own = b.units[u].profile.as_ref().filter(|bp| std::rc::Rc::ptr_eq(bp, &prof)).map(|bp| bp.pid);
    b.units[u].aswing = Some(Box::new(AllySwing { at: b.tick_count + wind, wind, targets, seq, melee, prof, own }));
}
/// restartAttackCycle(b, u)
pub fn restart_attack_cycle(b: &mut Battle, u: UId) {
    let add = if b.units[u].cd_tick == b.tick_count { 0.0 } else { b.dt };
    let iv = b.units[u].s().interval;
    b.units[u].atk_cd = crate::jsmath::max(b.units[u].atk_cd, iv + add);
}
fn store_energy(b: &mut Battle, u: UId, prof: &Profile) {
    if let Some(f) = prof.store_energy.clone() { if f(b, u) { let iv = b.units[u].s().interval; b.units[u].atk_cd = crate::jsmath::max(b.units[u].atk_cd, iv); } }
}
/// enforceBlockCapacity(b, u)
pub fn enforce_block_capacity(b: &mut Battle, u: UId) {
    let cap = if b.units[u].alive && b.units[u].deployed { b.units[u].s().block_cnt } else { 0.0 };
    let mut used = b.units[u].blocking.iter().fold(0.0, |a, &e| a + b.units[e].block_weight);
    while used > cap && !b.units[u].blocking.is_empty() {
        let e = b.units[u].blocking.pop().unwrap();
        if b.units[e].blocked_by == Some(u) { b.units[e].blocked_by = None; b.block_ended(e, u); }
        used -= b.units[e].block_weight;
    }
}
/// noteAttackCommit(b, dt)
#[inline(never)] pub fn note_attack_commit(b: &mut Battle, dt: f64) {
    b.attack_commit = None;
    let mut map: Option<Vec<(u32, Vec<UId>)>> = None;
    for i in 0..b.ally_units.len() {
        let u = b.ally_units[i];
        if !b.units[u].alive || !b.units[u].deployed || !b.units[u].can_act() || b.units[u].profile.is_none() { continue; }
        if b.units[u].s().flags.has("disarm") { continue; }
        if b.units[u].aswing.is_some() { continue; }
        if b.units[u].atk_cd > dt + 1e-9 { continue; }
        if b.units[u].atk_cd <= 0.0 && b.units[u].mem.get("_hadTarget").and_then(|x| x.as_bool()) == Some(false) { continue; }
        let prof = effective_profile(b, u);
        if prof.no_attack || (prof.no_attack_unless_skill && !b.units[u].skill.as_ref().map(|s| s.active).unwrap_or(false)) { continue; }
        if prof.heal.is_some() && prof.dmg_type == "heal" { continue; }
        if prof.all_in_range || prof.range_aoe { continue; }
        if let Some(ca) = prof.can_attack.clone() { if !ca(b, u) { continue; } }
        let t = acquire_targets(b, u, &prof);
        if t.is_empty() { continue; }
        let id = b.units[u].id;
        let live: Vec<UId> = t.into_iter().filter(|&x| b.units[x].alive).collect();
        map.get_or_insert_with(Vec::new).push((id, live));
    }
    b.attack_commit = map;
}
fn committed_attack_targets(b: &mut Battle, u: UId, prof: &Profile) -> Vec<UId> {
    if prof.range_aoe || prof.all_in_range || (prof.heal.is_some() && prof.dmg_type == "heal") { return vec![]; }
    let id = b.units[u].id;
    let raw = match b.attack_commit.as_ref().and_then(|m| m.iter().find(|x| x.0 == id).map(|x| x.1.clone())) { Some(r) if !r.is_empty() => r, _ => return vec![] };
    let mut out = vec![];
    for t in raw { if b.can_target_enemy(Some(u), t, Some(prof.rule())) && !prof.skip_enemy.clone().map(|f| f(b, t)).unwrap_or(false) { out.push(t); } }
    out
}
/// acquireTargets(b, u, prof)
pub fn acquire_targets(b: &mut Battle, u: UId, prof: &Profile) -> Vec<UId> {
    if let (Some(h), true) = (&prof.heal, prof.dmg_type == "heal") {
        let keys = b.units[u].range_keys.clone();
        let mut cands = b.injured_allies_in_keys(&keys, u, h.element_heal_ratio.map(|x| x != 0.0).unwrap_or(false));
        if h.hp_at_most > 0.0 { cands.retain(|&a| b.units[a].hp_ratio() <= h.hp_at_most + 1e-9); }
        if cands.is_empty() { return cands; }
        let mut n = if h.mode == "multi" { crate::jsmath::max(1.0, if h.count != 0.0 { h.count } else { 3.0 }) } else { 1.0 };
        if prof.max_targets > n { n = prof.max_targets.floor(); }
        let extra = crate::jsmath::max(0.0, b.units[u].s().max_targets.floor());
        let take = (n + extra) as usize;
        cands.truncate(take);
        return cands;
    }
    if let Some(mut bl) = super::content::lethania::birth_local_targets(b, u) {
        b.sort_enemy_targets(u, &mut bl, prof.priority.as_deref());
        let n = crate::jsmath::max(1.0, target_count(b, u, prof) as f64) as usize;
        bl.truncate(n); return bl;
    }
    if prof.fortress { todo!("fortress targeting"); }
    let rule = Some(prof.rule());
    let mut cands = if let Some(r) = prof.attack_range_radius.filter(|x| x.is_finite()) { let (x, y) = (b.units[u].x, b.units[u].y); super::content::lethania::foes_in_collider_radius(b, x, y, r).into_iter().filter(|&e| b.can_target_enemy(Some(u), e, rule)).collect() } else { let k = b.units[u].range_keys.clone(); b.enemies_in_keys(&k, Some(u), rule) };
    if !b.units[u].blocking.is_empty() && !prof.strict_attack_range {
        for e in b.blocked_targets(u, rule) { if !cands.contains(&e) { cands.push(e); } }
    }
    // canTargetEnemy(u, e, prof): the profile's own exclusion skipEnemy(e) (矩 / 嵯峨 kit trait) on every candidate
    if let Some(f) = prof.skip_enemy.clone() { cands = cands.into_iter().filter(|&e| !f(b, e)).collect(); }
    // an ally target (Battle.setAllyTarget: 白铁's 铁钳号·原型机, an enemy-camp summon with 嘲讽等级 −2) after every enemy
    if b.mem_bits & 1 != 0 {
        let extra = { let k = b.units[u].range_keys.clone(); b.ally_targets_in_keys(&k, u) };
        if !extra.is_empty() {
            if prof.all_in_range { cands.extend(extra); return cands; }
            b.sort_enemy_targets(u, &mut cands, prof.priority.as_deref());
            cands.extend(extra);
            let n = target_count(b, u, prof);
            if n < cands.len() { cands.truncate(n); }
            return cands;
        }
    }
    if cands.is_empty() { return cands; }
    if prof.all_in_range { return cands; }
    let n = target_count(b, u, prof);
    b.sort_enemy_targets(u, &mut cands, prof.priority.as_deref());
    if n >= cands.len() { cands } else { cands.truncate(n); cands }
}
fn target_count(b: &mut Battle, u: UId, prof: &Profile) -> usize {
    let base = if prof.hit_all_blocked { crate::jsmath::max(1.0, b.units[u].s().block_cnt.floor()) } else if prof.max_targets != 0.0 { prof.max_targets } else { 1.0 };
    crate::jsmath::max(1.0, (base + b.units[u].s().max_targets).floor()) as usize
}
/// performAttack(b, u, prof, targets, opts)
pub fn perform_attack(b: &mut Battle, u: UId, prof: &Profile, targets: Vec<UId>, no_ammo: bool) { perform_attack_w(b, u, prof, targets, no_ammo, 0.0) }
/// performAttack(b, u, prof, targets, { noAmmo, windup }): `windup` s = the strike of a swing that started that long ago
pub fn perform_attack_w(b: &mut Battle, u: UId, prof: &Profile, mut targets: Vec<UId>, no_ammo: bool, windup: f64) {
    let is_skill = prof.is_skill;
    // the attack's profile is the unit's own object (effectiveProfile without overrides): a projectile reads it at hit
    let base_pid = b.units[u].profile.as_ref().filter(|bp| std::ptr::eq(&***bp, prof)).map(|bp| bp.pid);
    let mut owned: Option<Profile> = None;
    if b.has_hook("beforeAttack") {
        let mut c = Ctx { attacker: Some(u), targets: targets.clone(), is_skill, ..Default::default() };
        // (ctx.profile: the fields kits read; `profileIsBase` = ctx.profile === unit.profile)
        c.extra.insert("splashRadius".into(), prof.splash_radius.into());
        let is_base = b.units[u].profile.as_ref().map(|p| std::ptr::eq(&**p, prof)).unwrap_or(false);
        c.extra.insert("profileIsBase".into(), is_base.into());
        c.extra.insert("startedAt".into(), (b.time - windup).into());
        b.emit("beforeAttack", &mut c);
        // a kit that set ctx.profile.healScale on this attack's (skill) profile (流明 S3)
        if let Some(hs) = c.extra.get("healScale").and_then(|x| x.as_f64()) { let mut p = prof.clone(); p.heal_scale = Some(hs); owned = Some(p); }
        targets = c.targets.into_iter().filter(|&t| b.units[t].alive).collect();
        if targets.is_empty() || !b.units[u].alive { return; }
    }
    let prof: &Profile = owned.as_ref().unwrap_or(prof);
    b.units[u].last_attack_at = b.time;
    b.units[u].ustats.attacks += 1.0;
    b.attack_seq += 1;
    let attack_id = b.attack_seq;
    let is_heal = prof.heal.is_some() && prof.dmg_type == "heal";
    if !is_heal && b.units[u].side == Side::Ally && !crate::jsv::truthy(b.units[u].mem.get("engaged")) && targets.iter().any(|&t| b.units[t].side == Side::Enemy) { b.units[u].mem.insert("engaged".into(), true.into()); }
    let ranged = !prof.fortress_melee && prof.attack == "ranged" && prof.projectile != "none" && prof.projectile != "beam";
    let energy = match prof.release_energy.clone() { Some(f) if !is_heal => f(b, u), _ => 0.0 };
    for (i, &t) in targets.iter().enumerate() {
        if is_heal { do_heal(b, u, prof, t); continue; }
        let info = HitInfo { is_skill, index: i, attack_id, fortress_melee: prof.fortress_melee, energy: if i == 0 { energy } else { 0.0 } };
        // foe = t.side === 'enemy' || b.isAllyTarget(t); an ally that is no registered ally target (暴躁铁皮 S1's swing) is hit
        // at once (resolveHit), never by a projectile
        let foe = b.units[t].side == Side::Enemy || b.is_ally_target(t);
        if ranged && foe && prof.projectile == "boomerang" { throw_boomerang(b, u, std::rc::Rc::new(prof.clone()), t, info); }
        else if ranged && foe {
            let speed = super::projectiles::speed_of(&prof.projectile);
            let p2 = std::rc::Rc::new(prof.clone());
            let live = if owned.is_none() { base_pid } else { None };
            let hit_dead = prof.splash_radius > 0.0;
            b.add_projectile(super::projectiles::ProjSpec { from: u, target: t, speed, source: Some(u), hit_dead, from_xy: None, visual: proj_visual(&prof.projectile),
                on_hit: std::rc::Rc::new(move |bt: &mut Battle, tgt: Option<UId>, x: f64, y: f64| {
                    match live.and_then(|pid| bt.units[u].profile.clone().filter(|c| c.pid == pid)) { Some(cur) => resolve_hit(bt, u, &cur, tgt, &info, x, y), None => resolve_hit(bt, u, &p2, tgt, &info, x, y) }
                }) });
        } else { let (x, y) = (b.units[t].x, b.units[t].y); resolve_hit(b, u, prof, Some(t), &info, x, y); }
    }
    if b.has_hook("attack") { let mut c = Ctx { attacker: Some(u), targets: targets.clone(), is_skill, ..Default::default() }; b.emit("attack", &mut c); }
    if b.units[u].skill.is_some() { b.skill_on_attack_performed(u, &targets, is_skill, no_ammo, windup); }
    if let Some(f) = prof.after_attack.clone() { b.safe("profile.afterAttack", |bt| f(bt, u)); }
}
/// throwBoomerang(b, u, prof, t, info): out at the boomerang speed, the hit on arrival, then back at 3.75 tiles/s
fn throw_boomerang(b: &mut Battle, u: UId, prof: std::rc::Rc<Profile>, t: UId, info: HitInfo) {
    use std::rc::Rc;
    let seq = b.units[u].deploy_seq;
    b.units[u].boomerangs_out += 1.0;
    let home: Rc<dyn Fn(&Battle) -> bool> = Rc::new(move |bt: &Battle| bt.units[u].alive && bt.units[u].deployed && bt.units[u].deploy_seq == seq);
    let sent = Rc::new(std::cell::Cell::new(false));
    let h1 = home.clone();
    let come_back: Rc<dyn Fn(&mut Battle, f64, f64)> = Rc::new(move |bt: &mut Battle, x: f64, y: f64| {
        if sent.get() || !h1(bt) { return; }
        sent.set(true);
        let h2 = h1.clone();
        bt.add_projectile(super::projectiles::ProjSpec { from: u, from_xy: Some((x, y)), target: u, speed: 3.75, source: Some(u), hit_dead: true, visual: "boomerangReturn",
            on_hit: Rc::new(move |b2: &mut Battle, _t: Option<UId>, rx: f64, ry: f64| {
                if !h2(b2) || !(b2.units[u].boomerangs_out > 0.0) { return; }
                b2.units[u].boomerangs_out -= 1.0;
                if b2.has_hook("boomerangCaught") {
                    let mut c = Ctx { unit: Some(u), is_skill: info.is_skill, ..Default::default() };
                    c.extra.insert("attackId".into(), info.attack_id.into()); c.extra.insert("x".into(), rx.into()); c.extra.insert("y".into(), ry.into());
                    b2.emit("boomerangCaught", &mut c);
                }
            }) });
    });
    let speed = super::projectiles::speed_of("boomerang");
    b.add_projectile(super::projectiles::ProjSpec { from: u, from_xy: None, target: t, speed, source: Some(u), hit_dead: true, visual: "boomerang",
        on_hit: Rc::new(move |bt: &mut Battle, tgt: Option<UId>, x: f64, y: f64| {
            if tgt.is_some() || prof.splash_radius > 0.0 { resolve_hit(bt, u, &prof, tgt, &info, x, y); }
            if !home(bt) { return; }
            if let Some(f) = prof.boomerang_onward.clone() {
                let p2 = prof.clone();
                let ctx = super::professions::BoomCtx { unit: u, target: tgt, x, y, attack_id: info.attack_id, is_skill: info.is_skill, home: home.clone(), come_back: come_back.clone(),
                    hit: Rc::new(move |b2: &mut Battle, t2: Option<UId>, x2: f64, y2: f64| resolve_hit(b2, u, &p2, t2, &info, x2, y2)), profile: prof.clone() };
                f(bt, &ctx);
                return;
            }
            come_back(bt, x, y);
        }) });
}
#[derive(Clone, Copy)]
pub struct HitInfo { pub is_skill: bool, pub index: usize, pub attack_id: u64, pub fortress_melee: bool, pub energy: f64 }
fn proj_visual(p: &str) -> &'static str { match p { "none" => "none", "" => "", _ => "arrow" } }
/// resolveHit(b, u, prof, target, info, x, y)
pub fn resolve_hit(b: &mut Battle, u: UId, prof: &Profile, target: Option<UId>, info: &HitInfo, mut x: f64, mut y: f64) {
    // the attack's profile is the unit's own object: JS reads its fields live, so an in-place edit during the main hit (a skill
    // ended by a death blast the kill set off) shows in the splash after it — Rust re-reads the replaced copy (same pid)
    let live_pid = b.units[u].profile.as_ref().filter(|p| std::ptr::eq(&***p, prof)).map(|p| p.pid);
    let atk = b.units[u].s().atk;
    let scale = prof.atk_scale.unwrap_or(1.0) * b.units[u].s().atk_scale_mul;
    let mut dealt_total = 0.0;
    let base_type = if prof.dmg_type == "heal" || prof.dmg_type == "none" { "phys".to_string() } else { prof.dmg_type.clone() };
    let skill_mul = prof.skill_dmg_mul.unwrap_or(1.0);
    let has_each = prof.on_each_hit.is_some() || prof.skill_on_each_hit.is_some();
    let each = |b: &mut Battle, victim: UId, dealt: f64, kind: &'static str| {
        let hc = super::professions::EachHit { dealt, kind, main: target, attack_id: info.attack_id, is_skill: info.is_skill };
        if let Some(f) = prof.on_each_hit.clone() { b.safe("profile.onEachHit", |bt| f(bt, u, victim, &hc)); }
        if let Some(f) = prof.skill_on_each_hit.clone() { if b.units[u].skill.is_some() {
            let mut c = super::skills::SkillCtx { unit: u, target: Some(victim), dealt, kind: kind.into(), main: target, attack_id: info.attack_id, is_skill: info.is_skill, ..Default::default() };
            b.safe("skill.attack.onEachHit", |bt| f(bt, &mut c));
        } }
    };
    if let Some(t) = target.filter(|&t| b.units[t].alive) {
        let mut mul_t = skill_mul;
        if let Some(n) = prof.dmg_mul_num { if n.is_finite() { mul_t *= n; } }
        if let Some(f) = prof.dmg_mul.clone() { let m = f(b, u, t); if m.is_finite() { mul_t *= m; } }
        let funnel_mul = match prof.funnel_mul.clone() { Some(f) => f(b, u, t), None => 1.0 };
        // unreleased drones are additional damage on the caster's attack; funnelBodyHits 0 = drone-only
        let attached = prof.funnel_mul.is_some() && prof.funnel_body_hits != Some(0.0);
        if !attached { mul_t *= funnel_mul; }
        let hits = match prof.hits_fn.clone() { Some(f) => f(b, u, info), None => crate::jsmath::max(1.0, if prof.hits != 0.0 && !prof.hits.is_nan() { prof.hits } else { 1.0 }) };
        let hits = crate::jsmath::min(super::content::PLUGIN_TIMES_MAX, hits);
        let split = prof.hit_dmg_mul.filter(|x| x.is_finite() && *x > 0.0);
        let mut dealt_main = 0.0;
        if attached && info.index == 0 {
            let body = crate::jsmath::min(super::content::PLUGIN_TIMES_MAX, crate::jsmath::max(1.0, prof.funnel_body_hits.filter(|x| *x > 0.0).unwrap_or(1.0)));
            let mut h = 0.0;
            while h < body && b.units[t].alive {
                dealt_main += b.deal_damage(Some(u), t, DmgOpts { amount: atk * scale * mul_t, typ: base_type.clone(), is_attack: true, is_skill: info.is_skill, tags: prof.tags.clone(), attack_id: info.attack_id, ..Default::default() });
                h += 1.0;
            }
        }
        let mut h = 0.0;
        while h < hits && b.units[t].alive {
            let tags = if attached { let mut v = prof.tags.clone(); v.push("addition".into()); v.push("funnel".into()); v } else { prof.tags.clone() };
            let mut d = DmgOpts { amount: atk * scale * mul_t * if attached { funnel_mul } else { 1.0 }, typ: base_type.clone(), is_attack: !attached, is_skill: info.is_skill, tags, attack_id: info.attack_id, ..Default::default() };
            if let Some(s) = split { d.mul = Some(s); if h > 0.0 { d.no_sp = true; } }
            dealt_main += b.deal_damage(Some(u), t, d);
            h += 1.0;
        }
        dealt_total += dealt_main;
        if let Some(st) = prof.on_hit_status.clone() { if b.units[t].alive { b.apply_status(t, &st.key, super::status::StatusOpts { duration: Some(st.duration), source: Some(u), value: st.value, ..Default::default() }); } }
        if has_each { each(b, t, dealt_main, "main"); }
        x = b.units[t].x; y = b.units[t].y;
    }
    let cur = live_pid.and_then(|pid| b.units[u].profile.clone().filter(|c| c.pid == pid));
    let (splash_r, splash_sc) = match &cur { Some(c) => (c.splash_radius, c.splash_scale), None => (prof.splash_radius, prof.splash_scale) };
    if splash_r > 0.0 && (!info.fortress_melee || prof.fortress_melee_splash) {
        let r = splash_r; let sc = splash_sc;
        for e in b.foes_in_radius(x, y, r, true) {
            if Some(e) == target { continue; }
            if prof.ground_only && b.units[e].is_flying() { continue; }
            if !prof.can_hit_fly && b.units[e].is_flying() && !prof.splash_hits_fly { continue; }
            if b.units[e].s().flags.has("untargetable") { continue; }
            let d = b.deal_damage(Some(u), e, DmgOpts { amount: atk * scale * sc * skill_mul, typ: base_type.clone(), is_attack: true, is_splash: true, is_skill: info.is_skill, attack_id: info.attack_id, ..Default::default() });
            dealt_total += d;
            if has_each { each(b, e, d, "splash"); }
        }
    }
    if let (Some(ch), Some(t)) = (prof.chain.clone(), target) {
        let mut hit = vec![b.units[t].id];
        let mut prev = t;
        let n = crate::jsmath::max(1.0, if ch.count != 0.0 { ch.count } else { 3.0 }) as usize;
        for k in 1..n {
            let mut best: Option<UId> = None; let mut bd = f64::INFINITY;
            let (px, py) = (b.units[prev].x, b.units[prev].y);
            for e in b.enemies_in_radius(px, py, if ch.radius != 0.0 { ch.radius } else { 1.7 }, false) {
                if hit.contains(&b.units[e].id) || !b.can_target_enemy(Some(u), e, Some(prof.rule())) || prof.skip_enemy.clone().map(|f| f(b, e)).unwrap_or(false) { continue; }
                let d = hypot(b.units[e].x - px, b.units[e].y - py);
                if d < bd - 1e-9 || ((d - bd).abs() <= 1e-9 && best.map(|bb| b.units[e].spawn_seq < b.units[bb].spawn_seq).unwrap_or(false)) { bd = d; best = Some(e); }
            }
            let best = match best { Some(x) => x, None => break };
            hit.push(b.units[best].id);
            let d = b.deal_damage(Some(u), best, DmgOpts { amount: atk * scale * skill_mul * powi(1.0 - ch.falloff, k as f64), typ: base_type.clone(), is_attack: true, is_skill: info.is_skill, tags: vec!["chain".into()], attack_id: info.attack_id, ..Default::default() });
            dealt_total += d;
            if ch.sluggish != 0.0 && b.units[best].alive { b.apply_status(best, "sluggish", super::status::StatusOpts { duration: Some(ch.sluggish), source: Some(u), ..Default::default() }); }
            if has_each { each(b, best, d, "chain"); }
            prev = best;
        }
        if ch.sluggish != 0.0 && b.units[t].alive { b.apply_status(t, "sluggish", super::status::StatusOpts { duration: Some(ch.sluggish), source: Some(u), ..Default::default() }); }
    }
    if let Some(f) = prof.after_hit.clone() { b.safe("profile.afterHit", |bt| f(bt, u, target, dealt_total, x, y)); }
    if let Some(f) = prof.skill_on_hit.clone() { let mut c = super::skills::SkillCtx { unit: u, target, dealt: dealt_total, x, y, ..Default::default() }; b.safe("skill.attack.onHit", |bt| f(bt, &mut c)); }
    let on_hit = b.units[u].skill.as_ref().filter(|s| s.active).and_then(|s| s.spec().on_hit.clone());
    if let Some(f) = on_hit { let mut c = super::skills::SkillCtx { unit: u, target, dealt: dealt_total, x, y, ..Default::default() }; b.safe("skill.onHit", |bt| f(bt, &mut c)); }
}
/// chainHealNext(b, healer, prev, seen): the most injured ally next to `prev` (ties: the later aggroSeq)
pub fn chain_heal_next(b: &mut Battle, healer: UId, prev: UId, seen: &[u32]) -> Option<UId> {
    let through = b.units[healer].profile.as_ref().and_then(|p| p.heal_through.clone());
    let (r0, c0) = (b.units[prev].tile_r, b.units[prev].tile_c);
    let mut best: Option<UId> = None;
    for a in b.ally_units.clone() {
        { let x = &b.units[a]; if !x.alive || !x.deployed || x.hidden || x.kind == Kind::Device || seen.contains(&x.id) { continue; }
          if (x.tile_r - r0).abs() > 1 || (x.tile_c - c0).abs() > 1 { continue; } }
        if a != healer {
            let f = b.units[a].s().flags;
            if f.has("isolated") || (f.has("noHeal") && !through.as_ref().map(|t| t(b, healer, a)).unwrap_or(false)) || b.units[a].profile.as_ref().map(|p| p.no_heal).unwrap_or(false) { continue; }
        }
        let hr = b.units[a].hp_ratio();
        let better = match best { None => true, Some(bb) => { let br = b.units[bb].hp_ratio(); hr < br - 1e-12 || ((hr - br).abs() <= 1e-12 && b.units[a].aggro_seq > b.units[bb].aggro_seq) } };
        if better { best = Some(a); }
    }
    best
}
fn do_heal(b: &mut Battle, u: UId, prof: &Profile, t: UId) {
    let atk = b.units[u].s().atk;
    let scale = prof.atk_scale.unwrap_or(1.0) * prof.heal_scale.unwrap_or(1.0) * b.units[u].s().atk_scale_mul;
    let h = prof.heal.clone().unwrap_or(super::professions::Heal { mode: "single".into(), ..Default::default() });
    let mut amount = atk * scale;
    if let Some(fm) = h.far_mul { let dist = (b.units[t].tile_r - b.units[u].tile_r).abs().max((b.units[t].tile_c - b.units[u].tile_c).abs()) as f64; if fm != 0.0 && dist > h.near_dist.unwrap_or(2.0) { amount *= fm; } }
    if let Some(er) = h.element_heal_ratio.filter(|x| *x != 0.0 && !x.is_nan()) { b.heal_element(t, atk * er, None); }
    b.heal(u, t, amount, super::attack::HealOpts::default());
    if h.mode == "chain" {
        let mut seen = vec![b.units[t].id];
        let mut prev = t;
        let n = crate::jsmath::max(1.0, if h.count != 0.0 && !h.count.is_nan() { h.count } else { 3.0 }) as usize;
        for k in 1..n {
            let best = match chain_heal_next(b, u, prev, &seen) { Some(x) => x, None => break };
            seen.push(b.units[best].id);
            b.heal(u, best, amount * crate::detmath::powi(1.0 - h.falloff.unwrap_or(0.25), k as f64), super::attack::HealOpts::default());
            prev = best;
        }
    }
    let on_hit = b.units[u].skill.as_ref().filter(|s| s.active).and_then(|s| s.spec().on_hit.clone());
    if let Some(f) = on_hit { let mut c = super::skills::SkillCtx { unit: u, target: Some(t), heal: amount, x: b.units[t].x, y: b.units[t].y, ..Default::default() }; b.safe("skill.onHit", |bt| f(bt, &mut c)); }
}

// ---------------------------------------------------------------- enemy update
#[inline(never)] pub fn update_enemy(b: &mut Battle, e: UId, dt: f64) {
    if !b.units[e].alive { return; }
    // carried (passengers.js): pinned by the carrier, route and attacks frozen
    if b.units[e].mem.contains_key("carrier") { b.units[e].moving = false; return; }
    let stunned = b.units[e].s().flags.has("stun");
    if stunned || b.units[e].hidden || b.units[e].s().flags.has("fear") { b.cut_attack_stand(e); }
    if b.units[e].s().flags.has("levitate") && b.units[e].unbalance_until > b.time { b.units[e].unbalance_until = f64::NEG_INFINITY; }
    let unbalanced = b.time < b.units[e].unbalance_until - 1e-9;
    let prev_cd = b.units[e].atk_cd;
    if b.units[e].atk_cd > 0.0 && !stunned && !b.units[e].hidden { b.units[e].atk_cd = attack_countdown(b.units[e].atk_cd, dt); }
    if b.units[e].swing && (stunned || b.units[e].hidden || unbalanced) { b.units[e].swing = false; b.units[e].swing_targets = None; }
    let winding = !b.units[e].hidden && !stunned && !unbalanced && enemy_attack(b, e, prev_cd);
    if !b.units[e].alive { return; }
    if stunned && !b.units[e].hidden {
        b.units[e].atk_stand_until = f64::NEG_INFINITY;
        if b.units[e].blocked_by.is_some() && b.units[e].s().flags.has("sleep") { b.unblock(e); }
        b.check_block(e);
        return;
    }
    if let Some(bl) = b.units[e].blocked_by {
        let ef = b.units[e].s().flags;
        let blf = b.units[bl].s().flags;
        if !b.units[bl].alive || !b.units[bl].deployed || b.units[bl].hidden || blf.has("noBlock") || blf.has("sleep") || ef.has("unblockable") || ef.has("levitate") || ef.has("fear") { b.unblock(e); } else { return; }
    }
    if !b.units[e].hidden && b.check_block(e) { return; }
    if b.time < b.units[e].pause_until { return; }
    let channeling = b.units[e].find_buff("ab:channel").is_some();
    let fear = b.units[e].s().flags.has("fear");
    let standing = winding || unbalanced || (channeling && !fear) || (b.time < b.units[e].atk_stand_until && !fear);
    if b.units[e].s().flags.has("noMove") { b.units[e].moving = false; return; }
    if fear && !b.units[e].hidden { if unbalanced { b.units[e].moving = false; } else { super::fear::move_feared(b, e, dt); } return; }
    if b.units[e].fear_move.is_some() { super::fear::end_fear(b, e); }
    if b.units[e].s().flags.has("attract") { if standing { b.units[e].moving = false; } else { move_attracted(b, e, dt); } return; }
    advance_route(b, e, dt, standing);
}
fn advance_route(b: &mut Battle, e: UId, dt: f64, mut standing: bool) {
    let mut budget = dt; let mut guard = 16;
    while budget > 1e-9 && guard > 0 && b.units[e].alive {
        guard -= 1;
        let li = b.units[e].route.leg_idx;
        let leg = match b.units[e].route.legs.get(li).cloned() { Some(l) => l, None => { if !portal_pickup(b, e) { b.leak(e); return; } continue; } };
        if leg.t == "wait" {
            let r = &mut b.units[e].route;
            if r.wait_left.is_none() { r.wait_left = Some(leg.time); }
            let use_ = budget.min(r.wait_left.unwrap());
            r.wait_left = Some(r.wait_left.unwrap() - use_);
            budget -= use_;
            b.units[e].moving = false;
            let r = &mut b.units[e].route;
            if r.wait_left.unwrap() <= 1e-9 { r.wait_left = None; r.leg_idx += 1; r.pts = None; }
            continue;
        }
        if leg.t == "disappear" { b.cut_attack_stand(e); b.set_hidden(e, true); b.units[e].atk_stand_until = f64::NEG_INFINITY; standing = false; let r = &mut b.units[e].route; r.leg_idx += 1; r.pts = None; continue; }
        if leg.t == "appear" { b.units[e].x = leg.c; b.units[e].y = leg.r; b.set_hidden(e, false); b.units[e].unbalance_until = f64::NEG_INFINITY; let r = &mut b.units[e].route; r.leg_idx += 1; r.pts = None; continue; }
        if standing { b.units[e].moving = false; return; }
        let ver = b.grid.version as i64;
        if b.units[e].route.pts.is_none() || b.units[e].route.version != ver { plan_leg(b, e, &leg); }
        let speed = b.units[e].s().move_speed * MOVE_SCALE;
        if speed <= 0.0 { b.units[e].moving = false; return; }
        let mut dist = fixed::distance(speed, budget);
        b.units[e].moving = true;
        let mut steps = 64;
        while dist > 1e-9 && steps > 0 {
            steps -= 1;
            let ver = b.grid.version as i64;
            if b.units[e].route.pts.is_none() || b.units[e].route.version != ver { plan_leg(b, e, &leg); }
            let (pi, plen) = (b.units[e].route.pt_idx, b.units[e].route.pts.as_ref().unwrap().len());
            if pi >= plen { break; }
            let p = b.units[e].route.pts.as_ref().unwrap()[pi];
            let (ex, ey) = (b.units[e].x, b.units[e].y);
            let (dx, dy) = (p.0 - ex, p.1 - ey);
            let d = fixed::length(dx, dy);
            if d <= dist { b.units[e].x = p.0; b.units[e].y = p.1; dist -= d; b.units[e].route.pt_idx += 1; }
            else { b.units[e].x = fixed::offset(ex, dx, d, dist); b.units[e].y = fixed::offset(ey, dy, d, dist); dist = 0.0; }
            if b.check_block(e) { return; }
        }
        budget = fixed::time_left(dist, speed);
        let done = b.units[e].route.pts.as_ref().map(|p| b.units[e].route.pt_idx >= p.len()).unwrap_or(false);
        if done {
            if leg.fin { if !portal_pickup(b, e) { b.leak(e); return; } }
            let r = &mut b.units[e].route; r.leg_idx += 1; r.pts = None;
        }
    }
}
/// ai.js PORTAL_WAIT: how long an enemy stays hidden between a portal's entrance and exit (s)
const PORTAL_WAIT: f64 = 3.0;
fn portal_pickup(b: &mut Battle, e: UId) -> bool {
    let (r, c) = (crate::jsmath::round(b.units[e].y) as i32, crate::jsmath::round(b.units[e].x) as i32);
    if !crate::grid::Grid::in_bounds(r, c) || b.grid.tile(r, c).special.as_deref() != Some("telin") { return false; }
    let outs = b.grid.special_tiles("telout");
    if outs.is_empty() { return false; }
    let dist = |p: &(i32, i32)| crate::detmath::hypot((p.0 - r) as f64, (p.1 - c) as f64);
    let out = outs.iter().skip(1).fold(outs[0], |a, x| if dist(x) > dist(&a) { *x } else { a });
    let ends = b.grid.special_tiles("end");
    let rt = &mut b.units[e].route;
    let at = rt.leg_idx + 1;
    rt.legs.splice(at..at, [Leg { t: "disappear", r: 0.0, c: 0.0, time: 0.0, fin: false }, Leg { t: "wait", r: 0.0, c: 0.0, time: PORTAL_WAIT, fin: false }, Leg { t: "appear", r: out.0 as f64, c: out.1 as f64, time: 0.0, fin: false }]);
    if !ends.is_empty() {
        let door = ends.iter().skip(1).fold(ends[0], |a, x| if dist(x) < dist(&a) { *x } else { a });
        rt.legs.push(Leg { t: "move", r: door.0 as f64, c: door.1 as f64, time: 0.0, fin: true });
    }
    rt.pts = None;
    rt.tail_version = -1;
    true
}
fn clip_hit(a: (f64, Option<f64>)) -> f64 { match a.1 { Some(h) if h.is_finite() => a.0.min(h.max(0.0)), _ => a.0 / 2.0 } }
fn clip_speed(b: &mut Battle, e: UId, a: (f64, Option<f64>)) -> f64 { let iv = b.units[e].s().interval; if iv > 0.0 && iv < a.0 { a.0 / iv } else { 1.0 } }
/// attackStand(e).rest
fn attack_stand_rest(b: &mut Battle, e: UId) -> f64 {
    let def = b.units[e].def.enemy_rc();
    if b.units[e].mem.get("_attackMoves").and_then(|x| x.as_bool()).unwrap_or(def.attack_moves) { return 0.0; }
    let a = match def.attack_anim { Some(a) if a.0 > 0.0 => a, _ => return ATTACK_PAUSE };
    let sp = clip_speed(b, e, a);
    let iv = b.units[e].s().interval;
    let wind = strike_frames(clip_hit(a), a.0, iv) as f64 * super::TICK;
    crate::jsmath::max(0.0, a.0 / sp - wind)
}
fn attack_windup(b: &mut Battle, e: UId) -> f64 {
    match b.units[e].def.enemy().attack_anim { Some(a) if a.0 > 0.0 => { let iv = b.units[e].s().interval; strike_frames(clip_hit(a), a.0, iv) as f64 * super::TICK } _ => 0.0 }
}
fn attack_targets(b: &mut Battle, e: UId, radius: f64, reach: f64) -> Vec<UId> {
    let mut targets = vec![];
    if let Some(bl) = b.units[e].blocked_by.filter(|_| !(radius > 0.0 && b.units[e].eprofile.block_free)) {
        if radius > 0.0 {
            let (x, y) = (b.units[e].x, b.units[e].y);
            for a in b.allies_in_radius(x, y, reach, None, false) { if a == bl || b.can_target_ally(e, a, true) { targets.push(a); } }
            if !targets.contains(&bl) && b.units[bl].alive { targets.push(bl); }
        } else if b.units[bl].alive && b.units[bl].deployed { targets = vec![bl]; }
    } else if radius > 0.0 {
        let (x, y) = (b.units[e].x, b.units[e].y);
        for a in b.allies_in_radius(x, y, reach, None, false) { if b.can_target_ally(e, a, true) { targets.push(a); } }
    }
    targets
}
/// enemyAttack(b, e, prevCd)
fn enemy_attack(b: &mut Battle, e: UId, prev_cd: f64) -> bool {
    let def = b.units[e].def.enemy_rc();
    if b.units[e].eprofile.no_attack { b.units[e].swing = false; return false; }
    let dmg_type = b.units[e].eprofile.dmg_type.clone().unwrap_or(def.dmg_type.clone());
    if dmg_type == "none" || b.units[e].s().atk <= 0.0 { b.units[e].swing = false; return false; }
    let f = b.units[e].s().flags;
    if f.has("fear") || f.has("disarm") || (f.has("tremble") && b.units[e].blocked_by.is_some()) { b.units[e].swing = false; b.units[e].swing_targets = None; return false; }
    if dmg_type == "heal" { todo!("enemyHeal"); }
    let melee = b.units[e].mem.get("_profileMelee").and_then(|x| x.as_bool()).unwrap_or(def.apply_way == "MELEE");
    let radius = if melee { 0.0 } else { b.units[e].base.range_radius };
    let reach = if radius > 0.0 { radius + ALLY_COLLIDER_RADIUS } else { 0.0 };
    // e.profile.canTarget: the enemy's own target rule (content), by name
    let own = b.units[e].mem.get("_canTarget").and_then(|x| x.as_str()).map(|s| s.to_string());
    let wind = attack_windup(b, e);
    if b.units[e].atk_cd > wind + 1e-9 { b.units[e].swing = false; b.units[e].swing_targets = None; return false; }
    let mut targets: Vec<UId>;
    if b.units[e].swing { targets = b.units[e].swing_targets.clone().unwrap_or_default(); }
    else {
        targets = attack_targets(b, e, radius, reach);
        if let Some(o) = &own { if !targets.is_empty() { targets.retain(|&a| match o.as_str() { "groundOnly" => b.units[a].ground && !b.units[a].is_flying(), "noFly" => !b.units[a].is_flying(), x => todo!("enemy canTarget {}", x) }); } }
        if targets.is_empty() { b.units[e].swing = false; b.units[e].swing_targets = None; return false; }
        b.units[e].swing = true; b.units[e].swing_targets = Some(targets.clone());
        if prev_cd < wind { b.units[e].atk_cd = wind; }
    }
    let attack_moves = b.units[e].mem.get("_attackMoves").and_then(|x| x.as_bool()).unwrap_or(def.attack_moves);
    if b.units[e].atk_cd > 0.0 { return b.units[e].blocked_by.is_none() && radius > 0.0 && !attack_moves; }
    b.units[e].swing = false;
    let locked = targets.clone();
    b.units[e].swing_targets = None;
    let still = |b: &mut Battle, list: &[UId]| -> Vec<UId> {
        let mut out = vec![];
        for &t in list {
            if !b.units[t].alive { continue; }
            if b.units[e].blocked_by == Some(t) && !(radius > 0.0 && b.units[e].eprofile.block_free) { if b.units[t].deployed { out.push(t); } continue; }
            if b.can_target_ally(e, t, radius > 0.0) { out.push(t); }
        }
        out
    };
    targets = still(b, &locked);
    if targets.len() > 1 { b.sort_ally_targets(e, &mut targets); }
    if b.has_hook("enemyAttackStart") { let mut c = Ctx { enemy: Some(e), targets: targets.clone(), ..Default::default() }; b.emit("enemyAttackStart", &mut c); if !b.units[e].alive || b.units[e].s().flags.has("stun") { return false; } }
    // 麻痹: each stack interrupts one normal attack (palsyTrigger may keep the stack)
    let palsy = if b.units[e].buffs.is_empty() { None } else { b.units[e].find_buff("palsy") };
    if let Some(pb) = palsy {
        let mut keep = false;
        if b.has_hook("palsyTrigger") { let mut c = Ctx { enemy: Some(e), buff: Some(pb.clone()), ..Default::default() }; b.emit("palsyTrigger", &mut c); keep = c.keep; if !b.units[e].alive { return false; } }
        if !keep { let left = { let mut x = pb.borrow_mut(); x.stacks -= 1.0; x.stacks }; if left <= 0.0 { b.remove_buff(e, &pb); } else { b.units[e].mark_dirty(); } }
        let iv = b.units[e].s().interval; b.units[e].atk_cd = iv;
        let am = b.units[e].mem.get("_attackMoves").and_then(|x| x.as_bool()).unwrap_or(def.attack_moves);
        if b.units[e].blocked_by.is_none() && radius > 0.0 && !am { b.units[e].atk_stand_until = b.time + ATTACK_PAUSE; }
        return false;
    }
    let n = crate::jsmath::max(1.0, b.units[e].eprofile.max_targets.floor() + b.units[e].s().max_targets.floor()) as usize;
    if targets.len() > n { targets.truncate(n); }
    if b.has_hook("beforeAttack") {
        let mut c = Ctx { attacker: Some(e), targets: if targets.is_empty() { locked.clone() } else { targets.clone() }, ..Default::default() };
        b.emit("beforeAttack", &mut c);
        if !b.units[e].alive || c.targets.is_empty() { return false; }
        targets = still(b, &c.targets);
    }
    b.units[e].last_attack_at = b.time;
    b.units[e].ustats.attacks += 1.0;
    b.attack_seq += 1;
    let attack_id = b.attack_seq;
    let typ = if dmg_type == "heal" { "arts".to_string() } else { dmg_type.clone() };
    let ranged_shot = radius > 0.0 && !(b.units[e].blocked_by.is_some() && targets.first().copied() == b.units[e].blocked_by && radius < 1.0);
    // content-resolved attacks (e.profile.deferHit: 帝国炮火先兆者's shell): the content's 'attack' handler deals the damage
    let deferred = b.units[e].mem.contains_key("_deferHit");
    // targetDeployments: a lethal strike may redeploy its target; post-attack effects belong to the struck deployment
    let tdep: Vec<Value> = targets.iter().map(|&t| serde_json::json!([t, b.units[t].deploy_seq])).collect();
    for &t in &targets.clone() {
        if deferred { continue; }
        let atk_scale = b.units[e].eprofile.atk_scale;
        if ranged_shot && hypot(b.units[t].x - b.units[e].x, b.units[t].y - b.units[e].y) > 0.75 {
            let tt = typ.clone();
            b.add_projectile(super::projectiles::ProjSpec { from: e, target: t, speed: super::projectiles::speed_of("enemy"), source: Some(e), hit_dead: false, from_xy: None, visual: "enemy",
                on_hit: std::rc::Rc::new(move |bt: &mut Battle, tgt: Option<UId>, _x: f64, _y: f64| {
                    let tgt = match tgt { Some(x) => x, None => return };
                    if !bt.units[tgt].alive || (!bt.units[e].alive && !ranged_shot) { return; }
                    let a = bt.units[e].s().atk;
                    bt.deal_damage(Some(e), tgt, DmgOpts { amount: a * atk_scale, typ: tt.clone(), is_attack: true, attack_id, is_projectile: true, ..Default::default() });
                }) });
        } else {
            if !b.units[t].alive || (!b.units[e].alive && !ranged_shot) { continue; }
            let a = b.units[e].s().atk;
            b.deal_damage(Some(e), t, DmgOpts { amount: a * atk_scale, typ: typ.clone(), is_attack: true, attack_id, ..Default::default() });
        }
    }
    if b.has_hook("attack") { let mut c = Ctx { attacker: Some(e), targets: targets.clone(), ..Default::default() }; c.extra.insert("targetDeployments".into(), Value::Array(tdep)); b.emit("attack", &mut c); }
    let iv = b.units[e].s().interval;
    b.units[e].atk_cd = iv;
    let rest = attack_stand_rest(b, e);
    b.units[e].atk_stand_until = b.time + rest;
    false
}

impl Battle {
    /// _cutAttackStand(unit): display metadata only (snapshot standCut)
    pub fn cut_attack_stand(&mut self, unit: UId) {
        let t = self.time;
        let u = &mut self.units[unit];
        if u.side == Side::Enemy && u.atk_stand_until.is_finite() && u.atk_stand_until > t { u.atk_stand_cut_at = t; }
    }
}

/// moveAttracted(b, e, dt): 诱导 — walk to the point of its `attract` status (ground: grid path, flyers: straight) and stay
fn move_attracted(b: &mut Battle, e: UId, dt: f64) {
    let bf = b.units[e].buffs.iter().find(|x| { let x = x.borrow(); x.status.as_deref() == Some("attract") && x.data.get("attract").map(|a| a.is_object()).unwrap_or(false) }).cloned();
    let bf = match bf { Some(x) => x, None => { b.units[e].moving = false; return; } };
    let mut a = bf.borrow().data.get("attract").cloned().unwrap();
    let (ex, ey) = (b.units[e].x, b.units[e].y);
    let ver = b.grid.version as i64;
    let same = |k: &str, v: f64| a.get(k).and_then(|x| x.as_f64()) == Some(v);
    if a["pts"].is_null() || a["ver"].as_i64() != Some(ver) || !same("px", ex) || !same("py", ey) {
        let (sr, sc) = (crate::jsmath::round(ey) as i32, crate::jsmath::round(ex) as i32);
        let (ar, ac) = (a["r"].as_f64().unwrap(), a["c"].as_f64().unwrap());
        let mut pts: Option<Vec<(f64, f64)>> = None;
        if b.units[e].motion != "FLY" {
            let path = b.grid.waypoints(sr, sc, ar as i32, ac as i32, false).or_else(|| b.grid.waypoints(sr, sc, ar as i32, ac as i32, true));
            if let Some(p) = path {
                let mut v = vec![];
                for (i, &(r, c)) in p.iter().enumerate() { if i == 0 && (ex - c as f64).abs() < 1e-6 && (ey - r as f64).abs() < 1e-6 { continue; } v.push((c as f64, r as f64)); }
                pts = Some(v);
            }
        }
        let pts = pts.unwrap_or(vec![(ac, ar)]);
        a["pts"] = serde_json::json!(pts.iter().map(|p| [p.0, p.1]).collect::<Vec<_>>());
        a["i"] = serde_json::json!(0); a["ver"] = serde_json::json!(ver);
    }
    let pts: Vec<(f64, f64)> = a["pts"].as_array().unwrap().iter().map(|p| (p[0].as_f64().unwrap(), p[1].as_f64().unwrap())).collect();
    let mut i = a["i"].as_u64().unwrap_or(0) as usize;
    let mut dist = fixed::distance(b.units[e].s().move_speed * MOVE_SCALE, dt);
    let mut moved = false;
    while dist > 1e-9 && i < pts.len() {
        let p = pts[i];
        let (dx, dy) = (p.0 - b.units[e].x, p.1 - b.units[e].y); let d = fixed::length(dx, dy);
        if d <= dist { b.units[e].x = p.0; b.units[e].y = p.1; dist -= d; i += 1; } else { b.units[e].x = fixed::offset(b.units[e].x, dx, d, dist); b.units[e].y = fixed::offset(b.units[e].y, dy, d, dist); dist = 0.0; }
        moved = true;
    }
    a["i"] = serde_json::json!(i); a["px"] = serde_json::json!(b.units[e].x); a["py"] = serde_json::json!(b.units[e].y);
    bf.borrow_mut().data.insert("attract".into(), a);
    b.units[e].moving = moved;
    if moved { b.units[e].route.pts = None; }
}
