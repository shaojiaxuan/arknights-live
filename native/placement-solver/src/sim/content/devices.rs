//! server/sim/content/devices.js: stage terrain (沼泽 / 烟雾 / 深水 / 活性源石 / 加速 / 草丛), airflow, crates, turrets,
//! platforms. Ported: terrain + the tick / deploy hooks; turrets, crates, platforms and airflow are todo. The 规程 盐坨子炮
//! (trap_196_cnnon) is salt_cannon.rs (installSaltCannons, called first). The 谢拉格 cold wind (kjeragColdWind) and the
//! turrets' topLayers read battle.effectiveBondLayers in 0.4.1; neither is reached by the V3_1 bot loadout here.
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::unit::*;
use crate::sim::{Battle, COLS, ROWS};
use std::cell::RefCell;
use std::rc::Rc;

const MIRE: u8 = 1; const SMOG: u8 = 2; const DEEPSEA: u8 = 3; const INFECTION: u8 = 4; const SPEEDUP: u8 = 5; const DUEL_GRASS: u8 = 6;
fn buff_key(code: u8) -> &'static str { ["", "terrain:mire", "terrain:smog", "terrain:deepsea", "terrain:infection", "terrain:speedup", "terrain:duelGrass"][code as usize] }
fn terrain_code(t: Option<&str>) -> u8 { match t { Some("mire") => MIRE, Some("smog") => SMOG, Some("deepsea") => DEEPSEA, Some("infection") => INFECTION, Some("speedup") => SPEEDUP, Some("duelGrass") => DUEL_GRASS, _ => 0 } }
fn num(v: Option<&serde_json::Value>, d: f64) -> f64 {
    match v { Some(serde_json::Value::Number(n)) => n.as_f64().filter(|x| x.is_finite()).unwrap_or(d), Some(serde_json::Value::String(s)) if !s.trim().is_empty() => s.trim().parse::<f64>().ok().filter(|x| x.is_finite()).unwrap_or(d), _ => d }
}
fn aspd_of(v: f64) -> f64 { if v.abs() < 1.0 { v * 100.0 } else { v } }

#[derive(Default)]
struct St { terrain: Vec<u8>, has_terrain: bool, inf_damage: f64, inf_atk: f64, inf_aspd: f64, inf_duration: f64, ticking: bool,
    mire_interval: f64, mire_aspd: f64, mire_move: f64, mire_max: f64, mire_heavy: f64,
    deep_damage: f64, deep_aspd: f64, deep_move: f64, speed_aspd: f64, speed_move: f64, grass_restore: f64,
    /// blower airflow per tile: (fx, fy, dir, bb)
    flow: std::collections::HashMap<i32, (f64, f64, crate::game::Dir, serde_json::Value)> }

/// per-unit terrain memory (JS u.mem.terrain / terrainSince / mireStacks / mireTriggers)
fn mem_terrain(b: &Battle, u: UId) -> u8 { b.units[u].mem.get("terrain").and_then(|x| x.as_u64()).unwrap_or(0) as u8 }

pub fn install(b: &mut Battle) {
    let mut st = St { terrain: vec![0; (ROWS * COLS) as usize], ..Default::default() };
    // band 机械援助 / map cards (auto_chess_change_map): band_bonus has none
    for d in &b.stage.devices { if d.role.is_some() && d.active { /* stage devices: crates / turrets / platforms (below, todo) */ } }
    super::salt_cannon::install(b);
    // buildTerrain
    let r = b.rect;
    for rr in r.r0..=r.r1 { for c in r.c0..=r.c1 { let code = terrain_code(b.grid.tile(rr, c).terrain.as_deref()); if code != 0 { st.terrain[(rr * COLS + c) as usize] = code; st.has_terrain = true; } } }
    let sp = b.stage.special.clone();
    let inf = sp.get("infection").and_then(|x| x.get("bb")).cloned().unwrap_or(serde_json::Value::Null);
    let inf_dur = num(inf.get("duration"), 300.0);
    st.inf_damage = num(inf.get("damage"), 70.0); st.inf_atk = num(inf.get("atk"), 0.2); st.inf_aspd = aspd_of(num(inf.get("attack_speed"), 20.0));
    st.inf_duration = if inf_dur > 0.0 { inf_dur } else { 300.0 };
    let dev_skill = |role: &str| -> serde_json::Value { b.stage.devices.iter().find(|d| d.role.as_deref() == Some(role)).and_then(|d| d.raw.get("skill")).and_then(|s| s.get("bb")).cloned().unwrap_or(serde_json::Value::Null) };
    // mire (the device skill's `value` is the 重量 from which an enemy gains 2 layers)
    let m = sp.get("mire").cloned().unwrap_or(serde_json::Value::Null);
    let mdev = dev_skill("mireController");
    let or = |a: Option<&serde_json::Value>, bk: &str| -> Option<serde_json::Value> { match a { Some(v) if !v.is_null() => Some(v.clone()), _ => mdev.get(bk).cloned() } };
    let mi = num(m.get("intervalSec"), 1.0);
    st.mire_interval = if mi > 0.0 { mi } else { 1.0 };
    st.mire_aspd = aspd_of(num(or(m.get("aspdPerStack"), "attack_speed").as_ref(), -0.05));
    st.mire_move = num(or(m.get("moveMulPerStack"), "move_speed").as_ref(), -0.05);
    st.mire_max = crate::jsmath::max(1.0, num(or(m.get("maxStacks"), "max_stack_cnt").as_ref(), 10.0).floor());
    st.mire_heavy = num(or(m.get("heavyWeight"), "value").as_ref(), 3.0);
    // deep sea
    let ds = match sp.get("deepsea").and_then(|x| x.get("bb")) { Some(v) if v.is_object() => v.clone(), _ => { let d = dev_skill("tideController"); if d.is_null() { serde_json::json!({}) } else { d } } };
    st.deep_damage = num(ds.get("sea_drown[enemy].damage"), 40.0);
    st.deep_aspd = aspd_of(num(ds.get("sea_drown[enemy].attack_speed"), -0.6));
    st.deep_move = num(ds.get("sea_drown[enemy].move_speed"), 0.6);
    let su = sp.get("speedup").cloned().unwrap_or(serde_json::Value::Null);
    st.speed_aspd = aspd_of(num(su.get("attack_speed"), 25.0)); st.speed_move = num(su.get("move_speed"), 1.5);
    st.grass_restore = num(sp.get("duelGrass").and_then(|g| g.get("enemyStealthRestoreSec")), 0.0);
    // blowers (no device overrides: dataActive)
    for d in b.stage.devices.clone() {
        if d.role.as_deref() != Some("blower") { continue; }
        let act = d.raw.get("active").and_then(|x| x.as_bool()).unwrap_or(!d.hidden && d.active);
        if !act { continue; }
        let dir = match crate::game::Dir::parse(&d.dir.to_uppercase()) { Some(x) => x, None => continue };
        let (fr, fc) = dir.vec();
        let bb = d.raw.get("skill").and_then(|s| s.get("bb")).filter(|x| !x.is_null()).cloned().or_else(|| sp.get("blower").and_then(|x| x.get("bb")).cloned()).unwrap_or(serde_json::json!({}));
        for p in d.raw.get("rangeTiles").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
            let (r, c) = match (p.get(0).and_then(|x| x.as_f64()), p.get(1).and_then(|x| x.as_f64())) { (Some(r), Some(c)) => (r, c), _ => continue };
            if r.fract() != 0.0 || c.fract() != 0.0 || !b.grid.in_rect(r as i32, c as i32) { continue; }
            st.flow.insert((r as i32) * COLS + c as i32, (fc as f64, fr as f64, dir, bb.clone()));
        }
    }
    let st = Rc::new(RefCell::new(st));
    ensure_tick(b, &st);
    // per-device overrides at construction: none without deviceOverrides / map cards
    {
        let st2 = st.clone();
        b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let u = match c.unit { Some(u) => u, None => return };
            if bt.units[u].side != Side::Ally { return; }
            if bt.units[u].kind == Kind::Device { return; } // crateOff: empty without overrides
            let _ = &st2; // platformOn / platformOff: empty without overrides
        }), 100.0, Owner::None, false);
    }
    // a crate blocking an enemy breaks after the enemy's attack interval (clamped 0.1–10 s)
    b.on("blocked", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let (blocker, enemy) = match (c.unit, c.enemy) { (Some(u), Some(e)) => (u, e), _ => return };
        if bt.units[blocker].kind != Kind::Device || bt.units[blocker].def_id != "trap_1105_accrate" { return; }
        let iv = bt.units[enemy].s().interval;
        let delay = crate::jsmath::max(0.1, crate::jsmath::min(10.0, if iv.is_finite() { iv } else { 1.0 }));
        bt.after(delay, Rc::new(move |b2: &mut Battle, _s: &crate::sim::hooks::SchedRef| {
            if b2.units[blocker].alive && b2.units[enemy].alive && b2.units[enemy].blocked_by == Some(blocker) { b2.kill(blocker, Some(enemy)); }
        }), Owner::None, false);
    }), 0.0, Owner::None, false);
    let st3 = st.clone();
    b.on("battleStart", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
        // crates switched on by overrides, turrets
        if bt.stage.devices.iter().any(|d| d.key == "trap_1104_aclasert" || d.role.as_deref() == Some("turret")) { todo!("turrets"); }
        ensure_tick(bt, &st3);
    }), 50.0, Owner::None, false);
}

fn ensure_tick(b: &mut Battle, st: &Rc<RefCell<St>>) {
    if st.borrow().ticking || (!st.borrow().has_terrain && st.borrow().flow.is_empty()) { return; }
    st.borrow_mut().ticking = true;
    let s1 = st.clone();
    b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
        if s1.borrow().has_terrain || !s1.borrow().flow.is_empty() {
            for i in 0..bt.ally_units.len() { let u = bt.ally_units[i]; refresh_unit(bt, &s1, u); }
            let mut __li = 0usize;
            while __li < bt.enemies.len() { let e = bt.enemies[__li]; __li += 1; refresh_unit(bt, &s1, e); }
        }
    }), 0.0, Owner::None, false);
    let s2 = st.clone();
    b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let u = match c.unit { Some(u) => u, None => return };
        if bt.units[u].kind == Kind::Device { return; }
        if !c.extra.contains_key("move") {
            let m = &mut bt.units[u].mem;
            m.insert("terrain".into(), 0.into()); m.insert("airAtk".into(), 0.into()); m.insert("airMul".into(), 1.into()); m.insert("airPx".into(), serde_json::Value::Null);
        }
        refresh_unit(bt, &s2, u);
    }), 90.0, Owner::None, false);
}

fn terrain_for(b: &mut Battle, st: &St, u: UId) -> u8 {
    if b.units[u].hidden || b.units[u].is_flying() { return 0; }
    let k = if b.units[u].side == Side::Ally { b.units[u].tile_r * COLS + b.units[u].tile_c } else {
        let (r, c) = (crate::jsmath::round(b.units[u].y) as i32, crate::jsmath::round(b.units[u].x) as i32);
        if r < 0 || r >= ROWS || c < 0 || c >= COLS { return 0; }
        r * COLS + c
    };
    let mut code = st.terrain[k as usize];
    if code == SMOG && b.units[u].side != Side::Ally { code = 0; }
    if code == DEEPSEA && b.units[u].side == Side::Ally { code = 0; }
    code
}
/// tile_speedup success-branch professions (buff template). DEVICE is not in the list.
const SPEEDUP_PROFESSIONS: [&str; 9] = ["PIONEER", "WARRIOR", "TANK", "SNIPER", "CASTER", "MEDIC", "SUPPORT", "SPECIAL", "TOKEN"];
/// grantSpeedup: tile_speedup's derived child. maxStack 1: a unit that already has it (still standing, or back again) is left
/// alone. A ground enemy gets move ×move_speed (no ASPD); a ground ally of the listed professions ASPD +attack_speed. The child
/// is not removed when the tile buff ends (it stays after leaving, until a 重生 or the unit leaves the field).
fn grant_speedup(b: &mut Battle, st: &St, u: UId) {
    let key = buff_key(SPEEDUP);
    if b.units[u].find_buff(key).is_some() { return; }
    if b.units[u].side == Side::Enemy {
        let mut bs = BuffSpec::new(key); bs.mods = Some(vec![("moveMul".into(), st.speed_move)]); b.add_buff(u, bs);
        return;
    }
    let pro = match &b.units[u].def { Def::Op(d) => d.profession.as_str(), _ => "" };
    if !SPEEDUP_PROFESSIONS.contains(&pro) { return; }
    let mut bs = BuffSpec::new(key); bs.mods = Some(vec![("aspd".into(), st.speed_aspd)]); b.add_buff(u, bs);
}
fn enter_terrain(b: &mut Battle, st: &St, u: UId, code: u8) {
    // (JS m.terrain starts undefined: the first refresh off terrain still writes terrain 0 / terrainSince …)
    let cur = b.units[u].mem.get("terrain").and_then(|x| x.as_u64()).map(|x| x as u8);
    if cur == Some(code) {
        // a 重生 clears the child while the unit is still standing on z; contact gives it back, still one stack
        if code == SPEEDUP { grant_speedup(b, st, u); }
        return;
    }
    // leaving a tile ends its effect — except 活性源石's, which runs out on its own (touchInfection), and tile_speedup's
    // child, which the template does not finish when the parent ends
    if let Some(c) = cur { if c != 0 && c != INFECTION && c != SPEEDUP { b.remove_buff_key(u, buff_key(c)); } }
    let t = b.time;
    let m = &mut b.units[u].mem;
    m.insert("terrain".into(), code.into()); m.insert("terrainSince".into(), t.into()); m.insert("mireStacks".into(), 0.into()); m.insert("mireTriggers".into(), 0.into());
    if code == 0 { return; }
    let key = buff_key(code);
    match code {
        SMOG => { let mut bs = BuffSpec::new(key); bs.flags = Some(Flags::of(&["stealth"])); b.add_buff(u, bs); }
        DUEL_GRASS => { let mut bs = BuffSpec::new(key); bs.flags = Some(Flags::of(&["stealth"])); bs.data.insert("stealthRestore".into(), st.grass_restore.into()); b.add_buff(u, bs); }
        DEEPSEA => {
            let dmg = st.deep_damage;
            let mut bs = BuffSpec::new(key); bs.mods = Some(vec![("aspd".into(), st.deep_aspd), ("moveMul".into(), st.deep_move)]); bs.interval = 1.0;
            bs.on_tick = Some(Rc::new(move |bt: &mut Battle, unit: UId, _b: &BuffRef, _dt: f64| {
                if dmg > 0.0 && bt.units[unit].alive {
                    bt.deal_damage(None, unit, crate::sim::attack::DmgOpts { amount: dmg, typ: "true".into(), can_dodge: Some(false), sourceless: true, no_sp: true, tags: vec!["dot".into(), "periodic".into(), "deepsea".into()], ..Default::default() });
                }
            }));
            b.add_buff(u, bs);
        }
        SPEEDUP => grant_speedup(b, st, u),
        _ => {} // mire layers: tickMire; 活性源石: touchInfection
    }
}
/// 沼泽: one 【陷入沼泽】 trigger on entering, then one per interval; layers up to max (2 per trigger for a heavy enemy)
fn tick_mire(b: &mut Battle, st: &St, u: UId) {
    let since = b.units[u].mem.get("terrainSince").and_then(|x| x.as_f64()).unwrap_or(0.0);
    let trig = b.units[u].mem.get("mireTriggers").and_then(|x| x.as_f64()).unwrap_or(0.0);
    let stacks = b.units[u].mem.get("mireStacks").and_then(|x| x.as_f64()).unwrap_or(0.0);
    let due = 1.0 + ((b.time - since + 1e-9) / st.mire_interval).floor();
    if due <= trig { return; }
    let enemy = b.units[u].side == Side::Enemy;
    let per = if enemy && { let ml = b.units[u].s().mass_level; if ml.is_finite() { ml } else { 0.0 } } >= st.mire_heavy { 2.0 } else { 1.0 };
    let n = crate::jsmath::min(st.mire_max, stacks + per * (due - trig));
    b.units[u].mem.insert("mireTriggers".into(), due.into());
    if n == stacks { return; }
    b.units[u].mem.insert("mireStacks".into(), n.into());
    let mut bs = BuffSpec::new(buff_key(MIRE)); bs.refresh = Some(Refresh::Replace);
    bs.mods = Some(if enemy { vec![("aspd".into(), st.mire_aspd * n), ("moveMul".into(), crate::jsmath::max(0.0, 1.0 + st.mire_move * n))] } else { vec![("aspd".into(), st.mire_aspd * n)] });
    b.add_buff(u, bs);
}
fn touch_infection(b: &mut Battle, st: &St, u: UId) {
    let key = buff_key(INFECTION);
    if let Some(bf) = b.units[u].find_buff(key) { let mut x = bf.borrow_mut(); if x.time_left < st.inf_duration { x.time_left = st.inf_duration; } return; }
    let dmg = st.inf_damage;
    let mut bs = BuffSpec::new(key);
    bs.duration = Some(st.inf_duration);
    bs.mods = Some(vec![("atkPct".into(), st.inf_atk), ("aspd".into(), st.inf_aspd)]);
    bs.interval = 1.0;
    bs.on_tick = Some(Rc::new(move |bt: &mut Battle, unit: UId, _b: &BuffRef, _dt: f64| {
        if dmg > 0.0 && bt.units[unit].alive {
            bt.deal_damage(None, unit, crate::sim::attack::DmgOpts { amount: dmg, typ: "true".into(), can_dodge: Some(false), tags: vec!["terrain".into()], ..Default::default() });
        }
    }));
    b.add_buff(u, bs);
}
fn refresh_unit(b: &mut Battle, st: &Rc<RefCell<St>>, u: UId) {
    { let x = &b.units[u]; if !x.alive || !x.deployed || x.kind == Kind::Device || crate::jsv::truthy(x.mem.get("terrainImmune")) { return; } }
    let s = st.borrow();
    if s.has_terrain {
        let code = terrain_for(b, &s, u);
        enter_terrain(b, &s, u, code);
        let t = mem_terrain(b, u);
        if t == MIRE { tick_mire(b, &s, u); } else if t == INFECTION { touch_infection(b, &s, u); }
    }
    if !s.flow.is_empty() { if b.units[u].side == Side::Ally { airflow_ally(b, &s, u); } else { airflow_enemy(b, &s, u); } }
}
fn mem_f(b: &Battle, u: UId, k: &str, d: f64) -> f64 { b.units[u].mem.get(k).and_then(|x| x.as_f64()).unwrap_or(d) }
fn airflow_ally(b: &mut Battle, st: &St, u: UId) {
    let k = b.units[u].tile_r * COLS + b.units[u].tile_c;
    let mut atk = 0.0;
    if let Some((_, _, fd, bb)) = st.flow.get(&k) {
        if b.units[u].motion != "FLY" {
            let ud = b.units[u].dir;
            let rel = if ud == *fd { "equal" } else if ud == fd.opposite() { "opposite" } else { "vertical" };
            atk = num(bb.get(&format!("blower_s_character[{}].atk", rel)), 0.0);
        }
    }
    if atk == mem_f(b, u, "airAtk", 0.0) { return; }
    b.units[u].mem.insert("airAtk".into(), atk.into());
    if atk != 0.0 { let mut bs = BuffSpec::new("terrain:airflow"); bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("atkPct".into(), atk)]); b.add_buff(u, bs); }
    else { b.remove_buff_key(u, "terrain:airflow"); }
}
fn airflow_enemy(b: &mut Battle, st: &St, e: UId) {
    let px = b.units[e].mem.get("airPx").and_then(|x| x.as_f64()); let py = b.units[e].mem.get("airPy").and_then(|x| x.as_f64());
    let (x, y) = (b.units[e].x, b.units[e].y);
    b.units[e].mem.insert("airPx".into(), x.into()); b.units[e].mem.insert("airPy".into(), y.into());
    let mut mul = 1.0;
    if !b.units[e].hidden && px.is_some() {
        let (px, py) = (px.unwrap(), py.unwrap_or(f64::NAN));
        let (r, c) = (crate::jsmath::round(y) as i32, crate::jsmath::round(x) as i32);
        let f = if r >= 0 && r < ROWS && c >= 0 && c < COLS { st.flow.get(&(r * COLS + c)) } else { None };
        let (vx, vy) = (x - px, y - py);
        let v = crate::detmath::hypot(vx, vy);
        if let Some((fx, fy, _, bb)) = f {
            if v > 1e-6 {
                let dot = (vx * fx + vy * fy) / v;
                let rel = if dot > 0.7 { "equal" } else if dot < -0.7 { "opposite" } else { "vertical" };
                if rel != "vertical" { mul = 1.0 + num(bb.get(&format!("blower_s_enemy[{}].move_speed", rel)), 0.0); }
            } else if v <= 1e-6 { mul = mem_f(b, e, "airMul", 1.0); }
        }
    }
    if !(mul >= 0.0) { mul = 0.0; }
    if mul == mem_f(b, e, "airMul", 1.0) { return; }
    b.units[e].mem.insert("airMul".into(), mul.into());
    if mul != 1.0 { let mut bs = BuffSpec::new("terrain:airflow"); bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("moveMul".into(), mul)]); b.add_buff(e, bs); }
    else { b.remove_buff_key(e, "terrain:airflow"); }
}
