//! server/match/bot.js pieces the env runs: planLayoutSteps (fieldModel, the Layout exposure model, unitOf,
//! supportedContact) with LAYOUT_PARAMS (no body / strike / hold plans), on the bot rng stream.
use crate::data::{CId, Data};
use crate::game::*;
use crate::jsv;
use serde_json::Value;

const HOLD: f64 = 4.0; const KILL: f64 = 1.5; const SECOND_HOLD: f64 = 0.5; const HEAL_HOLD: f64 = 0.5; const ROAD_PENALTY: f64 = 0.15; const SPREAD: f64 = 99.0;
const BOSS_DWELL: f64 = 30.0; const LEADER_WEIGHT: f64 = 10.0; const LEADER_HP: f64 = 40000.0;
const BOSS_MID_COL: f64 = 10.0;
static EMPTY_OBJ: std::sync::LazyLock<serde_json::Map<String, Value>> = std::sync::LazyLock::new(serde_json::Map::new);
const HOVER: [&str; 2] = ["enemy_2025_syufo", "enemy_10045_parrot"];
/// SH_DEV_FIXES=botr111: upstream r111's (9c69c82b) mode_single_20 enemyScale per round 1–15 as (hp, speed) — the solo
/// 规程等级20 table (origin/dev data/versions/act3autochess-v3_1_1/config.json): HP the
/// same as the SH_ENEMY_BUFFS rounds, move speed 1 from R3 on (0.4.1's table: HP 1.2 … 3.58, speed 1.3 from R3). The engine's
/// data is the pinned remake's 0.4.1 config, so the table lives here.
const R111_SINGLE20: [(f64, f64); 15] = [(1.2, 1.0), (1.44, 1.0), (1.44, 1.0), (1.728, 1.0), (2.0736, 1.0), (2.48832, 1.0), (2.985984, 1.0), (2.985984, 1.0),
    (3.73248, 1.0), (4.6656, 1.0), (5.59872, 1.0), (6.718464, 1.0), (7.726234, 1.0), (8.885169, 1.0), (9.595982, 1.0)];
/// the bot's (hpMul, speedMul) of round r — gamedata enemyScale(r) as bountyKillChance and fieldModel (the spawns' mods) read it.
/// SH_DEV_FIXES=botr111: upstream's bot reads its own data, r111's mode_single_20 table (R111_SINGLE20), on 规程20 rounds 1–15;
/// off = 0.4.1's mode table (the pinned remake's config; kept on purpose), every other mode and round always.
/// Speed stays the mode table's (×1.3 from R3) even with botr111: the sim keeps that speed (a decision of 12-13),
/// so the bot's estimate takes r111's HP only and matches the battles it predicts.
fn bot_scale(d: &Data, round: i64) -> (f64, f64) {
    let e = d.mode.get("enemyScale").and_then(|x| x.get(round.to_string())).filter(|x| x.is_object());
    let hp = e.map(|e| crate::jsmath::max(0.01, jsv::num_or(e.get("hp"), 1.0))).unwrap_or(1.0);
    let sp = e.map(|e| crate::jsmath::max(0.01, jsv::num_or(e.get("speed"), 1.0))).unwrap_or(1.0);
    if crate::devfix::on(crate::devfix::BOTR111) && d.mode_id == "mode_single_20" && (1..=15).contains(&round) { return (R111_SINGLE20[(round - 1) as usize].0, sp); }
    (hp, sp)
}
const SELF_BOUND: [&str; 7] = ["enemy_9013_acstmk", "enemy_9013_acstmk_2", "enemy_9021_acduml", "enemy_9021_acduml_2", "enemy_1521_dslily", "enemy_9032_aclionk", "enemy_9033_acdeer"];

#[derive(Clone, Debug)]
pub struct Route { pub n: f64, pub fly: bool, pub tiles: Vec<Key>, pub tile_time: f64, pub hp: f64, pub dwell: f64 }
pub struct Model { pub routes: Vec<Route>, pub index: Vec<(Key, Vec<(usize, usize)>)>, pub ground: Vec<(Key, f64)>, pub gdense: [Option<f64>; LN], pub armor: Vec<(f64, f64, f64)>, pub airflow: Vec<(Key, Dir, Value)>, pub dps: std::cell::RefCell<Vec<(CId, f64)>> }
/// own-rect tile index (rows FIELD_R0..=FIELD_R1, cols 0..=FIELD_C1)
const LC: i32 = FIELD_C1 + 1;
const LN: usize = ((FIELD_R1 - FIELD_R0 + 1) * LC) as usize;
fn lix(k: Key) -> Option<usize> { if in_rect(k.0, k.1) { Some(((k.0 - FIELD_R0) * LC + k.1) as usize) } else { None } }
impl Model {
    fn ground_has(&self, k: Key) -> bool { lix(k).map(|i| self.gdense[i].is_some()).unwrap_or(false) }
    fn ground_flow(&self, k: Key) -> f64 { lix(k).and_then(|i| self.gdense[i]).unwrap_or(0.0) }
}
#[derive(Clone, Debug)]
pub struct Unit { pub id: CId, pub key: Key, pub dir: Dir, pub dps: f64, pub air: bool, pub ground: bool, pub block: f64, pub heal: bool, pub cover: Vec<Key> }

fn rec_stat(d: &Data, c: CId, f: &str) -> Option<f64> { d.ch(c).stats.get(f).and_then(|x| x.as_f64()) }
fn attack_kind(d: &Data, c: CId) -> Option<&str> { d.ch(c).raw.get("attackKind").and_then(|x| x.as_str()) }
pub fn is_healer(d: &Data, c: CId) -> bool { d.ch(c).dmg_type.as_deref() == Some("heal") || attack_kind(d, c) == Some("heal") }
pub fn is_blocker(d: &Data, c: CId) -> bool {
    d.econ().chess_base_pos(c) == "melee" && rec_stat(d, c, "blockCnt").unwrap_or(1.0) > 0.0 && attack_kind(d, c) != Some("none")
}
pub fn hits_fly(d: &Data, c: CId) -> bool { jsv::truthy(d.ch(c).raw.get("canHitFly")) && !is_healer(d, c) && attack_kind(d, c) != Some("none") }
fn crowd_of(d: &Data, c: CId) -> f64 { match d.ch(c).raw.get("subProfessionId").and_then(|x| x.as_str()) { Some("phalanx") | Some("blastcaster") => 2.0, Some("splashcaster") | Some("aoesniper") | Some("bombarder") => 1.3, Some("chain") => 1.4, _ => 1.0 } }
fn nz(v: Option<f64>, d: f64) -> f64 { match v { Some(x) if x != 0.0 && !x.is_nan() => x, _ => d } }
/// dpsOf(rec)
pub fn dps_of(d: &Data, c: CId) -> f64 {
    if d.ch(c).stats.is_null() || is_healer(d, c) { return 0.0; }
    let interval = crate::jsmath::max(0.2, nz(rec_stat(d, c, "bat"), 1.0) * 100.0 / crate::jsmath::max(20.0, nz(rec_stat(d, c, "aspd"), 100.0)));
    let v = (nz(rec_stat(d, c, "atk"), 0.0) / interval) * crowd_of(d, c);
    if attack_kind(d, c) == Some("none") { v * 0.4 } else { v }
}
/// dpsVs(rec, def, res)
fn dps_vs(d: &Data, c: CId, def: f64, res: f64) -> f64 {
    if d.ch(c).stats.is_null() || is_healer(d, c) { return 0.0; }
    let atk = nz(rec_stat(d, c, "atk"), 0.0);
    let interval = crate::jsmath::max(0.2, nz(rec_stat(d, c, "bat"), 1.0) * 100.0 / crate::jsmath::max(20.0, nz(rec_stat(d, c, "aspd"), 100.0)));
    let mit = if d.ch(c).dmg_type.as_deref() == Some("arts") { crate::jsmath::max(atk * (1.0 - crate::jsmath::min(100.0, crate::jsmath::max(0.0, res)) / 100.0), 0.05 * atk) } else { crate::jsmath::max(atk - crate::jsmath::max(0.0, def), 0.05 * atk) };
    let v = (mit / interval) * crowd_of(d, c);
    if attack_kind(d, c) == Some("none") { v * 0.4 } else { v }
}
fn eff_dps(d: &Data, model: &Model, c: CId) -> f64 {
    if model.armor.is_empty() { return dps_of(d, c); }
    if let Some(v) = model.dps.borrow().iter().find(|x| x.0 == c).map(|x| x.1) { return v; }
    let mut v = 0.0; for &(def, res, w) in &model.armor { v += w * dps_vs(d, c, def, res); }
    model.dps.borrow_mut().push((c, v));
    v
}
/// armorFit(model, rec)
pub fn armor_fit(d: &Data, model: &Model, c: CId) -> f64 { let raw = dps_of(d, c); if raw > 0.0 { eff_dps(d, model, c) / raw } else { 1.0 } }
fn range_grid(d: &Data, c: CId) -> Vec<(i32, i32)> {
    match d.econ().chess_range_rec(c) { Some(g) if !g.is_empty() => g.clone(), _ => vec![(0, 0), (0, 1)] }
}
fn airflow_mul(model: &Model, k: Key, dir: Dir) -> f64 {
    let f = match model.airflow.iter().find(|x| x.0 == k) { Some(f) => f, None => return 1.0 };
    let rel = if dir == f.1 { "equal" } else if dir == f.1.opposite() { "opposite" } else { "vertical" };
    let v = jsv::to_number(f.2.get(&format!("blower_s_character[{}].atk", rel)));
    if v.is_finite() { crate::jsmath::max(0.0, 1.0 + v) } else { 1.0 }
}
fn unit_of(d: &Data, c: CId, k: Key, dir: Dir, model: &Model) -> Unit {
    let block = if is_blocker(d, c) { crate::jsmath::max(1.0, rec_stat(d, c, "blockCnt").unwrap_or(1.0)) } else { 0.0 };
    let mul = airflow_mul(model, k, dir);
    let cover = range_grid(d, c).iter().map(|&(dr, dc)| { let (a, b) = rotate_offset(dr, dc, dir); (k.0 + a, k.1 + b) }).collect();
    Unit { id: c, key: k, dir, dps: eff_dps(d, model, c) * mul, air: hits_fly(d, c), ground: attack_kind(d, c) != Some("heal") && !is_healer(d, c), block, heal: is_healer(d, c), cover }
}
/// SH_SUMMON_PLACE == "1" (Game::place_summons)
pub fn summon_place_on() -> bool { static M: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *M.get_or_init(|| std::env::var("SH_SUMMON_PLACE").ok().as_deref() == Some("1")) }
/// a summon's range grid: tokens.json variants[owner] (the golden owner's _a form too), else the token's own, else its tile
fn summon_range(d: &Data, tid: u16, owner: Option<CId>) -> Vec<(i32, i32)> {
    let t = d.file("tokens").map(|f| f.get("tokens").unwrap_or(f)).and_then(|f| f.get(d.token_ids.get(tid as usize).map(|s| s.as_str()).unwrap_or("")));
    let grid = |v: Option<&Value>| -> Option<Vec<(i32, i32)>> {
        let a = v?.as_array()?; let g: Vec<(i32, i32)> = a.iter().filter_map(|x| { let x = x.as_array()?; Some((x.first()?.as_i64()? as i32, x.get(1)?.as_i64()? as i32)) }).collect();
        if g.is_empty() { None } else { Some(g) }
    };
    if let Some(t) = t {
        if let Some(o) = owner {
            let id = d.ch(o).id.clone();
            let alt = if id.ends_with("_b") { format!("{}_a", &id[..id.len() - 2]) } else { id.clone() };
            let vs = t.get("variants");
            for key in [id.as_str(), alt.as_str()] { if let Some(g) = grid(vs.and_then(|v| v.get(key)).and_then(|v| v.get("rangeGrid"))) { return g; } }
        }
        if let Some(g) = grid(t.get("rangeGrid")) { return g; }
    }
    vec![(0, 0)]
}
fn in_rect(r: i32, c: i32) -> bool { r >= FIELD_R0 && r <= FIELD_R1 && c >= 0 && c <= FIELD_C1 }
fn trace_line(points: &[(f64, f64)]) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32)> = vec![];
    for i in 0..points.len().saturating_sub(1) {
        let (r0, c0) = points[i]; let (r1, c1) = points[i + 1];
        let n = 1f64.max((r1 - r0).abs()).max((c1 - c0).abs());
        let mut k = 0.0;
        while k <= n {
            let t = (crate::jsmath::round(r0 + (r1 - r0) * k / n) as i32, crate::jsmath::round(c0 + (c1 - c0) * k / n) as i32);
            if out.last() != Some(&t) { out.push(t); }
            k += 1.0;
        }
    }
    out
}
fn pt(v: &Value) -> Option<(f64, f64)> { let a = v.as_array()?; Some((jsv::to_number(a.first()), jsv::to_number(a.get(1)))) }

impl<'d> Game<'d> {
    /// fieldModel(m, ps) (default model)
    /// fieldModel(m, ps), cached per (round, stage, wave) like the JS m[slot] cache (the model reads nothing else)
    pub fn field_model(&self) -> std::rc::Rc<Model> {
        let w = self.wave.as_ref().or(self.boss_wave.as_ref());
        let key = (self.round, self.stage_id.clone(), self.wave.is_some(), w.and_then(|w| w.template_id.clone()), w.map(|w| w.spawns.len()).unwrap_or(0));
        if let Some((k, m)) = self.fm_cache.borrow().as_ref() { if *k == key { return m.clone(); } }
        let m = std::rc::Rc::new(self.field_model_build());
        *self.fm_cache.borrow_mut() = Some((key, m.clone()));
        m
    }
    fn field_model_build(&self) -> Model {
        let d = self.d;
        let boss = self.wave.is_none() && self.boss_wave.is_some();
        let wave_tpl = if let Some(w) = &self.wave { w.template_id.clone() } else { self.boss_wave.as_ref().and_then(|w| w.template_id.clone()) };
        let spawns = if let Some(w) = &self.wave { w.spawns.clone() } else { self.boss_wave.as_ref().map(|w| w.spawns.clone()).unwrap_or_default() };
        let st = self.stage_id.as_ref().and_then(|s| d.rec("stages", s));
        let gpaths = st.and_then(|s| s.get("groundPathsWithDevices").filter(|x| crate::jsv::truthy(Some(x))).or_else(|| s.get("groundPaths"))).and_then(|x| x.as_object()).unwrap_or(&EMPTY_OBJ);
        let to_board = |r: i32, c: i32| -> (i32, i32) { if boss { (r + 7, c) } else { (r, c) } };
        let mut routes_out: Vec<Route> = vec![];
        let mut push_route = |tiles_rc: Vec<(i32, i32)>, n: f64, fly: bool, hp: f64, speed: f64, dwell: f64, out: &mut Vec<Route>| {
            let mut own: Vec<Key> = tiles_rc.into_iter().map(|(r, c)| to_board(r, c)).filter(|&(r, c)| in_rect(r, c)).collect();
            if own.len() > 1 { own.pop(); }
            if own.is_empty() { return; }
            let tile_time = crate::jsmath::max(0.4, crate::jsmath::min(6.0, 1.0 / crate::jsmath::max(0.05, speed * 0.5)));
            out.push(Route { n, fly, tiles: own, tile_time, hp: crate::jsmath::max(100.0, hp), dwell });
        };
        let tpl = wave_tpl.as_ref().and_then(|t| d.rec("waves", t));
        let routes: &[Value] = tpl.and_then(|t| t.get("routes")).and_then(|x| x.as_array()).map(|v| v.as_slice()).unwrap_or(&[]);
        let mut foes: Vec<(String, f64)> = vec![];
        if !routes.is_empty() && !spawns.is_empty() {
            // per (route | leader | air) aggregates in insertion order
            struct Agg { ri: i64, boss: bool, air: bool, n: f64, hp: f64, spd: f64, self_bound: bool }
            let mut per: Vec<(String, Agg)> = vec![];
            for s in &spawns {
                let e = d.rec("enemies", &s.enemy_key);
                let n = crate::jsmath::max(1.0, if s.count != 0 { s.count as f64 } else { 1.0 });
                let is_leader = s.tag.as_deref() == Some("boss");
                if s.tag.as_deref() == Some("part") { continue; }
                let est = e.and_then(|e| e.get("stats")).filter(|x| x.is_object());
                let sv = |f: &str| est.and_then(|x| x.get(f)).and_then(|x| x.as_f64());
                if est.is_some() {
                    let k = format!("{}|{}", crate::jsmath::num_to_string(nz(sv("def"), 0.0)), crate::jsmath::num_to_string(nz(sv("res"), 0.0)));
                    let add = if is_leader { LEADER_HP * LEADER_WEIGHT } else { nz(sv("maxHp"), 1000.0) * n };
                    if let Some(x) = foes.iter_mut().find(|x| x.0 == k) { x.1 += add; } else { foes.push((k, add)); }
                }
                let mods = self.spawn_mods(s);
                let hp = if is_leader { LEADER_HP } else { nz(sv("maxHp"), 1000.0) * nz(mods.0, 1.0) };
                let spd = nz(sv("moveSpeed"), 1.0) * nz(mods.1, 1.0);
                let air = HOVER.contains(&s.enemy_key.as_str());
                let key = format!("{}|{}|{}", s.route_index, if is_leader { "boss" } else { "" }, if air { "air" } else { "" });
                if per.iter().all(|x| x.0 != key) { per.push((key.clone(), Agg { ri: s.route_index, boss: is_leader, air, n: 0.0, hp: 0.0, spd: 0.0, self_bound: is_leader && SELF_BOUND.contains(&s.enemy_key.as_str()) })); }
                let a = &mut per.iter_mut().find(|x| x.0 == key).unwrap().1;
                a.n += if is_leader { LEADER_WEIGHT } else { n }; a.hp += hp * n; a.spd += spd * n;
            }
            for (_, a) in &per {
                let rt = match routes.get(a.ri as usize) { Some(r) => r, None => continue };
                let (start, end) = match (rt.get("start").and_then(pt), rt.get("end").and_then(pt)) { (Some(s), Some(e)) => (s, e), _ => continue };
                if boss && !a.boss { if end.1 > BOSS_MID_COL { continue; } } // ownRoute (left side)
                let cnt = if a.boss { 1.0 } else { a.n };
                let dwell = if a.boss { BOSS_DWELL } else { 0.0 };
                let cps: Vec<(f64, f64)> = if boss { rt.get("checkpoints").and_then(|x| x.as_array()).map(|v| v.iter().filter_map(pt).collect()).unwrap_or_default() } else { vec![] };
                if rt.get("motion").and_then(|x| x.as_str()) == Some("FLY") {
                    let mut pts = vec![start];
                    pts.extend(rt.get("checkpoints").and_then(|x| x.as_array()).map(|v| v.iter().filter_map(pt).collect::<Vec<_>>()).unwrap_or_default());
                    pts.push(end);
                    push_route(trace_line(&pts), a.n, true, a.hp / cnt, a.spd / cnt, dwell, &mut routes_out);
                } else {
                    let key = format!("{},{}->{},{}", crate::jsmath::num_to_string(start.0), crate::jsmath::num_to_string(start.1), crate::jsmath::num_to_string(end.0), crate::jsmath::num_to_string(end.1));
                    // §37.74 a walking leader's checkpoints joined by the path it walks (patrol: back to the first checkpoint)
                    let real = if boss && a.boss && !a.self_bound && !cps.is_empty() {
                        let patrol = rt.get("steps").and_then(|x| x.as_array()).map(|v| v.iter().any(|s| s.get("t").and_then(|x| x.as_str()) == Some("patrol"))).unwrap_or(false);
                        let mut pts = vec![start]; pts.extend(cps.iter().copied()); pts.push(if patrol { cps[0] } else { end });
                        boss_ground_path(st, &pts)
                    } else { None };
                    let path: Vec<(i32, i32)> = match (real, gpaths.get(&key).and_then(|x| x.as_array())) {
                        (Some(p), _) => p,
                        (None, Some(p)) => p.iter().filter_map(|x| pt(x).map(|(r, c)| (r as i32, c as i32))).collect(),
                        (None, None) => { let mut pts = vec![start]; pts.extend(cps.iter().copied()); pts.push(end); trace_line(&pts) }
                    };
                    push_route(path, a.n, a.air, a.hp / cnt, a.spd / cnt, dwell, &mut routes_out);
                }
            }
        }
        if !routes_out.iter().any(|r| !r.fly) {
            for (k, arr) in crate::jsv::js_entries(gpaths) {
                let arr = match arr.as_array() { Some(a) if !a.is_empty() => a, _ => continue };
                let head = k.split("->").next().unwrap();
                let mut it = head.split(',');
                let sr = crate::jsv::str_to_number(it.next().unwrap_or("")); let sc = crate::jsv::str_to_number(it.next().unwrap_or(""));
                if !(sr >= FIELD_R0 as f64 && sr <= FIELD_R1 as f64 && sc <= FIELD_C1 as f64) { continue; }
                let mut own: Vec<Key> = arr.iter().filter_map(|x| pt(x).map(|(r, c)| (r as i32, c as i32))).filter(|&(r, c)| in_rect(r, c)).collect();
                if own.len() > 1 { own.pop(); }
                if !own.is_empty() { routes_out.push(Route { n: 3.0, fly: false, tiles: own, tile_time: 2.0, hp: 3000.0, dwell: 0.0 }); }
            }
        }
        let mut index: Vec<(Key, Vec<(usize, usize)>)> = vec![];
        let mut ground: Vec<(Key, f64)> = vec![];
        for (ri, rt) in routes_out.iter().enumerate() {
            for (i, &k) in rt.tiles.iter().enumerate() {
                if let Some(x) = index.iter_mut().find(|x| x.0 == k) { x.1.push((ri, i)); } else { index.push((k, vec![(ri, i)])); }
                if !rt.fly { if let Some(x) = ground.iter_mut().find(|x| x.0 == k) { x.1 += rt.n; } else { ground.push((k, rt.n)); } }
            }
        }
        let wsum: f64 = foes.iter().map(|x| x.1).sum();
        let armor = foes.iter().map(|(k, w)| { let mut it = k.split('|'); let def: f64 = it.next().unwrap().parse().unwrap(); let res: f64 = it.next().unwrap().parse().unwrap(); (def, res, w / wsum) }).collect();
        // airflow (blowers)
        let mut airflow = vec![];
        for dv in st.and_then(|s| s.get("devices")).and_then(|x| x.as_array()).map(|v| v.as_slice()).unwrap_or(&[]) {
            if dv.get("role").and_then(|x| x.as_str()) != Some("blower") || dv.get("active").and_then(|x| x.as_bool()) == Some(false) || jsv::truthy(dv.get("hidden")) { continue; }
            let bb = dv.get("skill").and_then(|s| s.get("bb")).cloned().unwrap_or(Value::Object(Default::default()));
            let dir = dv.get("dir").and_then(|x| x.as_str()).and_then(|s| Dir::parse(&s.trim().to_uppercase())).unwrap_or(Dir::Up);
            for p in dv.get("rangeTiles").and_then(|x| x.as_array()).map(|v| v.as_slice()).unwrap_or(&[]) {
                if let Some((r, c)) = pt(&p) { let (br, bc) = to_board(r as i32, c as i32); if in_rect(br, bc) { if let Some(x) = airflow.iter_mut().find(|x: &&mut (Key, Dir, Value)| x.0 == (br, bc)) { x.1 = dir; x.2 = bb.clone(); } else { airflow.push(((br, bc), dir, bb.clone())); } } }
            }
        }
        let mut gdense = [None; LN];
        for &(k, f) in &ground { if let Some(i) = lix(k) { gdense[i] = Some(f); } }
        Model { routes: routes_out, index, ground, gdense, armor, airflow, dps: std::cell::RefCell::new(vec![]) }
    }
    /// a spawn's (hpMul, speedMul) from the round scale (waves.js roundMods)
    fn spawn_mods(&self, s: &crate::waves::Spawn) -> (Option<f64>, Option<f64>) {
        let (hp, sp) = bot_scale(self.d, self.round);
        if s.tag.as_deref() == Some("boss") { (None, Some(sp)) } else { (Some(hp), Some(sp)) }
    }

    /// Layout.value()
    fn layout_value(model: &Model, units: &[Unit]) -> f64 {
        // dense per-tile maps over the own rect (route tiles are all inside it); the same first-insert / += order as the
        // Map-based reference, so every sum is the same
        let mut cov = [false; LN]; let mut cg = [0f64; LN]; let mut ca = [0f64; LN];
        let mut hc = [0f64; LN]; let mut hcov = [false; LN];
        for u in units {
            for &k in &u.cover {
                let i = match lix(k) { Some(i) => i, None => continue };
                if cov[i] { if u.ground { cg[i] += u.dps; } if u.air { ca[i] += u.dps; } } else { cov[i] = true; cg[i] = if u.ground { u.dps } else { 0.0 }; ca[i] = if u.air { u.dps } else { 0.0 }; }
                if u.heal { if hcov[i] { hc[i] += 1.0; } else { hcov[i] = true; hc[i] = 1.0; } }
            }
        }
        let mut bcov = [false; LN]; let mut bl = [0f64; LN];
        for u in units { if u.block > 0.0 && model.ground_has(u.key) { let i = lix(u.key).unwrap(); if bcov[i] { bl[i] += u.block; } else { bcov[i] = true; bl[i] = u.block; } } }
        let mut total = 0.0;
        for rt in &model.routes {
            let mut exp = 0.0;
            let mut last_block = f64::NEG_INFINITY;
            for (i, &k) in rt.tiles.iter().enumerate() {
                let mut t = rt.tile_time + if i < 2 && rt.dwell != 0.0 { rt.dwell } else { 0.0 };
                let ix = lix(k);
                if !rt.fly { if let Some(j) = ix.filter(|&j| bcov[j]) {
                    let b = bl[j];
                    let fresh = i as f64 - last_block >= SPREAD;
                    let h = if hcov[j] { hc[j] } else { 0.0 };
                    t += HOLD * b * if fresh { 1.0 } else { SECOND_HOLD } * (1.0 + HEAL_HOLD * crate::jsmath::min(2.0, h));
                    last_block = i as f64;
                } }
                if let Some(j) = ix.filter(|&j| cov[j]) { exp += t * if rt.fly { ca[j] } else { cg[j] }; }
            }
            total += rt.n * (1.0 - crate::jsmath::exp(-exp / (KILL * rt.hp)));
        }
        for u in units { if u.block == 0.0 && model.ground_has(u.key) { total -= ROAD_PENALTY * model.ground_flow(u.key); } }
        total
    }
    fn supported_contact(model: &Model, units: &[Unit], key: Key, self_i: Option<usize>) -> bool {
        let idx = model.index.iter().find(|x| x.0 == key).map(|x| x.1.clone()).unwrap_or_default();
        idx.iter().all(|&(ri, i)| {
            let rt = &model.routes[ri];
            rt.fly || units.iter().enumerate().any(|(j, a)| Some(j) != self_i && a.ground && a.dps > 0.0 && a.cover.contains(&key) && a.cover.contains(&rt.tiles[i.saturating_sub(1)]))
        })
    }
    /// planLayoutSteps(m, ps, pieces) → [(uid, key, dir)]
    /// SH_SUMMON_PLACE=1 (2026-12-13): after the prep's layout, every placeable summon in the 整备区 / temp
    /// goes onto the board — before, the env lifted summons off the board for the layout and nothing put them back, so they
    /// never fought (t5i899 A 10k: 14 summon kinds in the 整备区, none ever on the board). Each one takes the free tile whose
    /// range (tokens.json rangeGrid, the owner's variant first; its own tile for [[0, 0]]) covers the most field-model ground
    /// weight, in the best facing; when the game refuses a tile (owner range, class, owner off the board) the next best is
    /// tried. Summons do not count toward the deploy cap (deployCount counts operators). Ties keep the scan order (rows from
    /// the back, columns left to right; facings right, up, down, left).
    pub fn place_summons(&mut self) {
        let d = self.d;
        let model = self.field_model();
        let gw = |k: Key| model.ground.iter().find(|x| x.0 == k).map(|x| x.1).unwrap_or(0.0);
        let stacks: Vec<u32> = self.hand.iter().chain(self.temp.iter()).flatten().filter(|p| p.kind == Kind::Token).map(|p| p.uid).collect();
        for su in stacks {
            let n = self.piece(su).map(|p| p.count.unwrap_or(1).max(1)).unwrap_or(0);
            for _ in 0..n {
                let p = match self.piece(su) { Some(p) if p.kind == Kind::Token => p.clone(), _ => break };
                if matches!(self.find(su), Some(Loc::Board(_)) | None) { break; }
                if crate::teach::summon_no_sim(d, p.id) { break; }   // 2026-12-18: no battle kit for it as a board piece yet (teach::SUMMON_NO_SIM)
                let owner = p.owner_uid.and_then(|o| self.piece(o)).map(|o| o.id);
                let rg = summon_range(d, p.id, owner);
                let cls = d.econ().token_place_class(p.id);
                let map = self.deploy_map_now();
                let mut cands: Vec<(f64, Key, Dir)> = vec![];
                for r in (FIELD_R0..=FIELD_R1).rev() {
                    for col in FIELD_C0..=FIELD_C1 {
                        if !crate::player::can_place(&map, cls, r, col) || self.board.has((r, col)) { continue; }
                        for dir in [Dir::Right, Dir::Up, Dir::Down, Dir::Left] {
                            let v: f64 = rg.iter().map(|&(dr, dc)| { let (a, b) = rotate_offset(dr, dc, dir); gw((r + a, col + b)) }).sum();
                            cands.push((v, (r, col), dir));
                        }
                    }
                }
                cands.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
                let mut placed = false;
                for &(_, k, dir) in &cands { if self.move_to_board(su, k.0, k.1, dir).is_ok() { placed = true; break; } }
                if !placed { break; }
            }
        }
    }
    pub fn plan_layout(&mut self, pieces: &[Piece]) -> Vec<(u32, Key, Dir)> {
        let d = self.d;
        let model = self.field_model();
        let map = self.deploy_map_now();
        let rank = |c: CId| if is_blocker(d, c) { 0 } else if is_healer(d, c) { 2 } else { 1 };
        let boss_round = self.wave.is_none();
        let mut order: Vec<Piece> = pieces.to_vec();
        order.sort_by(|a, b| {
            let (ra, rb) = (rank(a.id), rank(b.id));
            if ra != rb { return ra.cmp(&rb); }
            let x = dps_of(d, b.id) - dps_of(d, a.id);
            if x != 0.0 && !x.is_nan() { return x.partial_cmp(&0.0).unwrap(); }
            if boss_round && is_healer(d, a.id) { let y = range_grid_len(d, b.id) as i64 - range_grid_len(d, a.id) as i64; if y != 0 { return y.cmp(&0); } }
            a.uid.cmp(&b.uid)
        });
        let mut taken: Vec<Key> = vec![];
        let mut units: Vec<Unit> = vec![];
        let mut out: Vec<(u32, Key, Dir)> = vec![];
        for p in &order {
            let c = p.id;
            let cls = d.econ().chess_place_class(c);
            let prefer_high = cls == "all" && d.econ().chess_base_pos(c) == "melee";
            let rg = range_grid(d, c);
            let prefer_road = is_blocker(d, c) && rg.len() == 1 && rg[0] == (0, 0);
            let needs_support = is_healer(d, c) && rec_stat(d, c, "blockCnt").unwrap_or(1.0) > 0.0;
            let (mut best, mut best_v) = (None, f64::NEG_INFINITY);
            let (mut best_high, mut best_high_v) = (None, f64::NEG_INFINITY);
            let (mut best_road, mut best_road_v) = (None, f64::NEG_INFINITY);
            let (mut best_safe, mut best_safety, mut best_safe_v, mut best_healing, mut best_noise) = (None, 0.0, f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
            let healed: Vec<Key> = units.iter().filter(|u| u.heal).flat_map(|u| u.cover.clone()).collect();
            for r in (FIELD_R0..=FIELD_R1).rev() {
                for col in FIELD_C0..=FIELD_C1 {
                    if !crate::player::can_place(&map, cls, r, col) { continue; }
                    let k = (r, col);
                    if taken.contains(&k) { continue; }
                    let noise = self.rng_bots.next() * 1e-6;
                    let safety = if !needs_support { 0.0 } else if !model.ground_has(k) { 2.0 } else if Self::supported_contact(&model, &units, k, None) { 1.0 } else { 0.0 };
                    let mut seen: Vec<String> = vec![];
                    for dir in [Dir::Right, Dir::Up, Dir::Down, Dir::Left] {
                        let u = unit_of(d, c, k, dir, &model);
                        let mut cov: Vec<String> = u.cover.iter().map(|&x| key_str(x)).collect();
                        cov.sort();
                        let sig = format!("{}|{}", crate::jsmath::num_to_string(airflow_mul(&model, k, dir)), cov.join(" "));
                        if seen.contains(&sig) { continue; }
                        seen.push(sig);
                        units.push(u.clone());
                        let value = Self::layout_value(&model, &units);
                        let v = value + noise + 0.0;
                        units.pop();
                        if v > best_v { best_v = v; best = Some((k, dir)); }
                        let healing = if boss_round { units.iter().fold(0.0, |s, a| s + if u.cover.contains(&a.key) && !healed.contains(&a.key) { a.dps } else { 0.0 }) } else { 0.0 };
                        let safe_v = if !boss_round { v } else { value };
                        if safety > 0.0 && (safety > best_safety || (safety == best_safety && (safe_v > best_safe_v || (safe_v == best_safe_v && (healing > best_healing || (healing == best_healing && noise > best_noise)))))) {
                            best_safety = safety; best_safe_v = safe_v; best_healing = healing; best_noise = noise; best_safe = Some((k, dir));
                        }
                        if prefer_road && model.ground_has(k) && v > best_road_v { best_road_v = v; best_road = Some((k, dir)); }
                        if prefer_high && map.iter().find(|x| x.0 == k).map(|x| !x.1).unwrap_or(false) && u.cover.iter().any(|ck| model.ground_has(*ck)) && v > best_high_v { best_high_v = v; best_high = Some((k, dir)); }
                    }
                }
            }
            let pick = best_safe.or(best_high).or(best_road).or(best);
            let (k, dir) = match pick { Some(x) => x, None => continue };
            taken.push(k);
            units.push(unit_of(d, c, k, dir, &model));
            out.push((p.uid, k, dir));
        }
        // repair isolated self-range guards
        for p in &order {
            let c = p.id;
            let key = match out.iter().find(|x| x.0 == p.uid) { Some(x) => x.1, None => continue };
            let rg = range_grid(d, c);
            if !is_blocker(d, c) || rg.len() != 1 || rg[0] != (0, 0) || !model.ground_has(key) { continue; }
            let index = match units.iter().position(|u| u.key == key) { Some(i) => i, None => continue };
            let unit = units[index].clone();
            if Self::supported_contact(&model, &units, key, Some(index)) { continue; }
            let mut best = unit.clone();
            let mut best_v = Self::layout_value(&model, &units);
            let cls = d.econ().chess_place_class(c);
            for r in (FIELD_R0..=FIELD_R1).rev() {
                for col in FIELD_C0..=FIELD_C1 {
                    if !crate::player::can_place(&map, cls, r, col) { continue; }
                    let k = (r, col);
                    if taken.contains(&k) || !model.ground_has(k) || !Self::supported_contact(&model, &units, k, Some(index)) { continue; }
                    let cand = unit_of(d, c, k, unit.dir, &model);
                    units[index] = cand.clone();
                    let v = Self::layout_value(&model, &units);
                    units[index] = unit.clone();
                    if v >= best_v { best = cand; best_v = v; }
                }
            }
            if best.key != unit.key {
                taken.retain(|x| *x != key); taken.push(best.key);
                units[index] = best.clone();
                if let Some(x) = out.iter_mut().find(|x| x.0 == p.uid) { x.1 = best.key; }
            }
        }
        out
    }
}
fn range_grid_len(d: &Data, c: CId) -> usize { d.econ().chess_range_rec(c).as_ref().map(|g| g.len()).unwrap_or(0) }

impl<'d> Game<'d> {
    /// bountyKillChance(m, ps, card): the own board's exposure model against one enemy of the card
    pub fn bounty_kill_chance(&mut self, card: &Value) -> f64 { self.kill_chance_impl(card, false) }
    /// ECON_STAKE (2026-12-18): bounty_kill_chance with tokens on the board left out (the battle-skip settle runs after the
    /// layout, when placed summons may stand there)
    pub fn bounty_kill_chance_lax(&mut self, card: &Value) -> f64 { self.kill_chance_impl(card, true) }
    fn kill_chance_impl(&mut self, card: &Value, _lax: bool) -> f64 {
        let d = self.d;
        let key = match card.get("enemyKey").and_then(|x| x.as_str()) { Some(k) => k.to_string(), None => return 0.5 };
        let e = match d.rec("enemies", &key) { Some(e) => e, None => return 0.5 };
        let st = match e.get("stats").filter(|x| x.is_object()) { Some(s) => s, None => return 0.5 };
        let model = self.field_model();
        let (hp_mul, sp_mul) = bot_scale(d, self.round);
        let sv = |f: &str| st.get(f).and_then(|x| x.as_f64());
        let hp = crate::jsmath::max(1.0, nz(sv("maxHp"), 1000.0) * hp_mul);
        let (def, res) = (nz(sv("def"), 0.0), nz(sv("res"), 0.0));
        let fly = crate::waves::is_fly_key(d, &key) || HOVER.contains(&key.as_str());
        let same: Vec<&Route> = model.routes.iter().filter(|r| r.fly == fly).collect();
        let pool: Vec<&Route> = if !same.is_empty() { same } else { model.routes.iter().collect() };
        if pool.is_empty() { return 0.5; }
        let mut route = pool[0];
        for &b in &pool[1..] { if b.n > route.n { route = b; } }
        let speed = crate::jsmath::max(0.05, nz(sv("moveSpeed"), 1.0) * sp_mul);
        let tile_time = crate::jsmath::max(0.4, crate::jsmath::min(6.0, 1.0 / (speed * 0.5)));
        let mut units: Vec<(Unit, f64)> = vec![];
        for (k, p) in &self.board.v {
            // 2026-12-18: a summon standing on the board (SH_SUMMON_PLACE / a layout that fielded it — neither exists in the JS
            // reference, which never has one here) adds nothing to the estimate, lax or not; before, the strict path stopped the game
            if p.kind != Kind::Chess { continue; }
            let u = unit_of(d, p.id, *k, p.dir.unwrap_or(Dir::Right), &model);
            let vs = dps_vs(d, p.id, def, res) * airflow_mul(&model, *k, p.dir.unwrap_or(Dir::Right));
            units.push((u, vs));
        }
        let mut exp = 0.0; let mut held = false;
        for &k in &route.tiles {
            let mut t = tile_time;
            if !fly && !held && units.iter().any(|(u, _)| u.block > 0.0 && u.key == k) { t += HOLD; held = true; }
            let mut dps = 0.0;
            for (u, vs) in &units { if u.cover.contains(&k) && (if fly { u.air } else { u.ground }) { dps += vs; } }
            exp += t * dps;
        }
        1.0 - crate::jsmath::exp(-exp / (2.0 * hp))
    }
}

impl<'d> Game<'d> {
    /// ECON_STAKE (2026-12-18): the training dummy's tile — the free ground tile (board key) that the most operator damage
    /// covers (the field model's cover sets, each operator's dps against the dummy's DEF / RES), the leader route's first such tile along the
    /// route on ties, with that damage (the model's dps sum); None without a ground route
    pub fn stake_tile(&mut self, def: f64, res: f64) -> Option<(Key, f64)> {
        let d = self.d;
        let model = self.field_model();
        let ground: Vec<&Route> = model.routes.iter().filter(|r| !r.fly && !r.tiles.is_empty()).collect();
        let route = ground.iter().find(|r| r.dwell == BOSS_DWELL).copied().or_else(|| ground.iter().copied().max_by(|a, b| a.n.partial_cmp(&b.n).unwrap_or(std::cmp::Ordering::Equal)))?;
        let mut units: Vec<(Unit, f64)> = vec![];
        for (k, p) in &self.board.v {
            if p.kind != Kind::Chess { continue; }
            let u = unit_of(d, p.id, *k, p.dir.unwrap_or(Dir::Right), &model);
            let vs = dps_vs(d, p.id, def, res) * airflow_mul(&model, *k, p.dir.unwrap_or(Dir::Right));
            units.push((u, vs));
        }
        let score = |k: Key| -> f64 { units.iter().filter(|(u, _)| u.ground && u.cover.contains(&k)).map(|(_, v)| *v).sum() };
        // the candidates: every ground route's tiles and every tile an operator covers, without the tiles a piece stands on and
        // the ranged (high-ground) deploy tiles; the best one, ties to the leader route's first such tile
        let ranged: Vec<Key> = self.deploy_map_now().iter().filter(|x| !x.1).map(|x| x.0).collect();
        let free = |k: &Key| in_rect(k.0, k.1) && !self.board.v.iter().any(|x| x.0 == *k) && !ranged.contains(k);
        let mut cands: Vec<Key> = route.tiles.clone();
        for r in &ground { cands.extend(r.tiles.iter().copied()); }
        let mut cov: Vec<Key> = units.iter().flat_map(|(u, _)| u.cover.iter().copied()).collect(); cov.sort(); cov.dedup(); cands.extend(cov);
        let mut best = (route.tiles[0], -1.0f64);
        for k in cands { if !free(&k) { continue; } let s = score(k); if s > best.1 + 1e-9 { best = (k, s); } }
        Some(best)
    }
}

fn int_of(x: f64) -> i32 { assert!(x.fract() == 0.0 && x.abs() < 1e6, "non-integer tile coordinate {}", x); x as i32 }
/// bot.js bossGroundPath: the sim's flow-field path per leg on the boss field (active crates / platforms / mounds as
/// obstacles), consecutive duplicates dropped; None when a leg has no path
fn boss_ground_path(st: Option<&Value>, pts: &[(f64, f64)]) -> Option<Vec<(i32, i32)>> {
    let st = st?;
    if !st.get("rows").map(|x| x.is_array()).unwrap_or(false) || pts.len() < 2 { return None; }
    let mut grid = crate::grid::Grid::new(st, (0, 5, 0, 20)); // GEO.BOSS_RECT
    for d in st.get("devices").and_then(|x| x.as_array()).map(|v| v.as_slice()).unwrap_or(&[]) {
        let role = d.get("role").and_then(|x| x.as_str()).unwrap_or("");
        let pos = d.get("pos").and_then(|x| x.as_array());
        if jsv::truthy(d.get("active")) && pos.is_some() && ["crate", "platform", "mound"].contains(&role) {
            let pos = pos.unwrap();
            let r = pos.first().and_then(|x| x.as_f64()).map(int_of).unwrap_or(-1);
            let c = pos.get(1).and_then(|x| x.as_f64()).map(int_of).unwrap_or(-1);
            grid.set_obstacle(r, c, role == "crate");
        }
    }
    let mut out: Vec<(i32, i32)> = vec![];
    for w in pts.windows(2) {
        let p = grid.find_path(int_of(w[0].0), int_of(w[0].1), int_of(w[1].0), int_of(w[1].1))?;
        for t in p { if out.last() != Some(&t) { out.push(t); } }
    }
    Some(out)
}
