//! Battle simulation port of Stronghold-Protocol/server/sim (phase 4; SIMPORT.md). One `Battle` = one JS `Battle`
//! built as `new Battle({ resourceNumbers: false, data, content: 'full', quiet, ...spec, seed, fieldId })`.
pub mod detmath;
pub mod defs;
pub mod unit;
pub mod hooks;
pub mod mem;
pub mod status;
pub mod deploy;
pub mod spawns;
pub(crate) mod enemy_stats;
pub mod lifecycle;
pub mod ai;
pub mod fear;
pub mod content;
pub mod professions;
pub mod skills;
pub mod attack;
pub mod queries;
pub mod projectiles;
pub mod summons;
pub mod boss;
pub mod ledger;
pub(crate) mod fixed;
pub mod body;
pub mod displacement;

use crate::game::Dir;
use crate::grid::Grid;
use crate::rng::Rng;
use defs::{OpDef, SimData};
use serde_json::{Map, Value};
use std::rc::Rc;
pub use unit::*;

pub const TICK: f64 = 1.0 / 30.0;
pub const BOSS_TICK: f64 = 1.0 / 20.0;

/// Frame durations from the checked V3_1_1 build. Both are exactly
/// representable in f64 once expressed as whole Q32.32 units. Other
/// quantities in the simulation still use floating-point math.
pub const FP_SCALE: f64 = 4_294_967_296.0;
pub const NORMAL_DT: f64 = 0.03333330154418945_f32 as f64;
pub const LEADER_DT: f64 = (BOSS_TICK * FP_SCALE) as u64 as f64 / FP_SCALE;

pub(crate) fn normal_tick() -> f64 {
    if crate::realfix::on(crate::realfix::FIXEDSTEP) { NORMAL_DT } else { TICK }
}

/// Training uses non-tutorial leader battles. Playback speed only affects the countdown.
fn battle_tick(kind: &str, step_mode: bool) -> f64 {
    if step_mode && matches!(kind, "boss" | "hidden") {
        if crate::realfix::on(crate::realfix::FIXEDSTEP) { LEADER_DT } else { BOSS_TICK }
    } else {
        normal_tick()
    }
}

pub const ROWS: i32 = 19;
pub const COLS: i32 = 21;
pub const MOVE_SCALE: f64 = 0.5;
pub const ATTACK_PAUSE: f64 = 0.35;
pub const ALLY_COLLIDER_RADIUS: f64 = 0.25;
pub const ENEMY_COLLIDER_RADIUS: f64 = 0.1;
pub const MAX_ALIVE_ENEMIES: usize = 600;
pub const FIELD_EDGE_INSET: f64 = 1.0 / 1048576.0;
pub const BOSS_ROW_OFFSET: i32 = -7;
pub const MAX_BATTLE_TIME: f64 = 3600.0;
pub const MAX_HOOK_DEPTH: usize = 32;
pub const AUTO_OP_COOLDOWN: f64 = 3.0;
pub const FORCED_EXIT: &str = "forcedExit";

/// `fin(v, d)` of battle/util.js for an optional JSON number
pub fn fin(v: Option<&Value>, d: f64) -> f64 {
    let n = match v { Some(Value::Number(x)) => x.as_f64().unwrap_or(f64::NAN), None | Some(Value::Null) => f64::NAN, Some(Value::String(s)) if s.is_empty() => f64::NAN, Some(o) => crate::jsv::to_number(Some(o)) };
    if n.is_finite() { n } else { d }
}

#[derive(Clone, Copy, Debug)]
pub struct Rect { pub r0: i32, pub r1: i32, pub c0: i32, pub c1: i32 }
pub const NORMAL_RECT: Rect = Rect { r0: 9, r1: 12, c0: 0, c1: 10 };
pub const UNITE_RECT: Rect = Rect { r0: 9, r1: 12, c0: 0, c1: 20 };
pub const BOSS_RECT: Rect = Rect { r0: 0, r1: 5, c0: 0, c1: 20 };

/// a battle's player (battle/players.js _addPlayer)
pub struct Player {
    pub player_id: String, pub seat: i64, pub side: char, pub col_offset: i32, pub row_offset: Option<i32>, pub coords: String,
    pub mirror: bool, pub dir: Dir, pub half: char, pub bonds: Value, pub band_id: Option<String>, pub player_effects: Value,
    pub lp_for_boss: Value, pub dp: f64, pub units: Vec<UId>, pub input: Value, pub board_keys: Option<Vec<i32>>,
}
/// this._perPlayer[playerId]
#[derive(Default)]
pub struct PerPlayer {
    pub killed: f64, pub total: f64, pub leaked: Vec<Map<String, Value>>, pub perfect: bool, pub killed_in_total: f64, pub leaked_in_total: f64,
    pub layer_gains: Map<String, Value>, pub coins: f64, pub damage_dealt: f64, pub boss_damage: f64, pub healing_done: f64, pub deaths: f64,
    pub resolved: f64, pub credited_kills: f64, pub units_end: Vec<Value>, pub unit_stats: Vec<Value>, pub temp_layer_gains: Map<String, Value>,
}
/// a queued spawn (battle/spawns.js _queueSpawn)
#[derive(Clone, Debug)]
pub struct Pending {
    pub time: f64, pub enemy_key: String, pub route_index: i64, pub route: Value, pub mods: Value, pub source_player_id: Option<String>,
    pub bounty: Value, pub tag: Option<String>, pub owner_player_id: Option<String>, pub pos: Option<(f64, f64)>, pub seq: u64,
    pub count_in_total: Option<bool>, pub counted: bool, pub in_total: bool, pub precounted: bool,
}

pub struct BattleFlags { pub layer_gains_enabled: bool, pub dp_init: f64, pub dp_per_sec: f64, pub dp_max: f64, pub start_op_cooldown: f64, pub raw: Value }

pub struct Battle {
    /// leader-pool damage per credited unit (SH_FASTBOSS triage, 2026-12-11; read-only): (unit, dealt, hits, last time,
    /// hits at that time, most hits at one time)
    pub leader_tally: Vec<(UId, f64, u32, f64, u32, u32)>,
    pub data: Rc<SimData>,
    pub opts: Value,
    pub seed: u32,
    pub rng: Rng,
    pub kind: String,
    pub mode_id: Option<String>,
    pub round: i64,
    pub field_id: Option<String>,
    pub stage: Rc<defs::StageDef>,
    pub stage_id: Option<String>,
    pub rect: Rect,
    pub grid: Grid,
    pub time_limit: f64,
    pub flags: BattleFlags,
    pub routes: Vec<ai::RouteSpec>,
    pub enemy_overrides: Value,
    pub dt: f64,
    pub time: f64,
    pub tick_count: u64,
    pub finished: bool,
    pub reason: Option<String>,
    pub started: bool,
    pub start_deploying: bool,
    pub units: Vec<Unit>,
    pub enemies: Vec<UId>,
    pub ally_units: Vec<UId>,
    pub hooks: hooks::Hooks,
    pub emit_depth: usize,
    pub to_release: Vec<UId>,
    /// groundPathTiles cache: (grid version, tile keys) + the route indices queued spawns named (_pathRoutesUsed)
    pub path_tiles: Option<(u32, std::collections::HashSet<i32>)>, pub path_routes_used: std::collections::BTreeSet<i64>,
    pub sched: Vec<hooks::Sched>,
    pub evq_len: usize,
    pub occ: Vec<Option<UId>>,
    pub id_seq: u32,
    pub attack_seq: u64,
    pub deploy_seq: u64,
    pub spawn_seq: u64,
    pub buff_seq: u64,
    pub hook_seq: u64,
    pub sched_seq: u64,
    pub enemies_dirty: bool,
    pub killed: f64,
    pub total: f64,
    pub leaked_count: f64,
    pub killed_in_total: f64,
    pub leaked_in_total: f64,
    pub error_count: u64,
    pub errors: Vec<String>,
    /// hooks.js _errKeys: the error keys seen (errors keeps the first 100 distinct ones; error_count counts all)
    err_keys: std::collections::HashSet<String>,
    pub result: Option<Value>,
    pub players: Vec<Player>,
    pub per_player: Vec<PerPlayer>,
    pub pending: Vec<Pending>,
    pub content_mode: String,
    pub stepping: bool,
    pub end_req: Option<String>,
    pub unspawned: Vec<Value>,
    pub attack_commit: Option<Vec<(u32, Vec<UId>)>>,
    pub def_route: Option<Option<ai::RouteSpec>>,
    /// state content modules keep on the battle (JS fields set by installs: b._foo)
    pub mem: mem::Mem,
    /// hot `mem` keys as bits (a JSON-map lookup hashes the key): 1 = `_allyTargets` holds a unit (queries.rs set_ally_target),
    /// 2 = `_lethaniaPursuers`
    pub mem_bits: u32,
    /// queries.js `_allyTargets` (a Set, insertion order): the ally units an ally's attack selects like an enemy — 白铁's
    /// 铁钳号·原型机 (set_ally_target)
    pub ally_targets: Vec<UId>,
    /// a layercap log is attached (crate::layercap::attach): hooks::emit counts the trigger events (kills, statuses, …)
    pub lc_on: bool,
    /// per-battle state of content modules (the JS WeakMap<battle, state> pattern)
    pub ext: std::collections::HashMap<&'static str, Rc<dyn std::any::Any>, hooks::FxBuild>,
    /// queries.js range buckets (_eb) and tile buckets (_et)
    pub eb: Vec<Vec<UId>>, pub et: Vec<Vec<UId>>,
    /// tick_buffs' snapshot buffer (reused)
    pub buff_scratch: Vec<unit::BuffRef>,
    /// the eb / et buckets build_enemy_index filled last (cleared on the next build)
    pub eb_used: Vec<u32>,
    pub projectiles: Vec<projectiles::Projectile>, pub proj_seq: u64,
    /// opts.sharedBoss (boss / hidden battles): the leader pool every tag-'boss' enemy reads its hp from
    pub shared_boss: Option<boss::BossPool>,
}

/// a battle input (the spec of jsref `--battles`)
impl Battle {
    /// createBattleFromSpec without a pool: a boss / hidden spec with `boss: { poolMax, poolHp }` gets a LocalBossPool
    pub fn new(data: Rc<SimData>, spec: &Value, seed: u32, field_id: &str) -> Battle {
        let k = spec.get("kind").and_then(|x| x.as_str()).unwrap_or("normal");
        let pool = if k == "boss" || k == "hidden" { spec.get("boss").filter(|x| x.is_object()).map(|bo| boss::BossPool::local(bo.get("poolMax").and_then(|x| x.as_f64()).unwrap_or(f64::NAN), bo.get("poolHp").and_then(|x| x.as_f64()))) } else { None };
        Battle::with_pool(data, spec, seed, field_id, pool)
    }
    /// new Battle({ ...spec, seed, fieldId, sharedBoss: pool })
    pub fn with_pool(data: Rc<SimData>, spec: &Value, seed: u32, field_id: &str, shared_boss: Option<boss::BossPool>) -> Battle {
        let opts = spec.clone();
        let seed = if seed == 0 { 1 } else { seed };
        let kind = opts.get("kind").and_then(|x| x.as_str()).unwrap_or("normal").to_string();
        let stage_id = opts.get("stageId").and_then(|x| x.as_str()).map(|s| s.to_string());
        let stage = stage_id.as_ref().and_then(|s| data.get_stage(s)).unwrap_or_else(|| panic!("sim: stage {:?} not in simdata", stage_id));
        let rect = opts.get("rect").and_then(|r| {
            let g = |k: &str| r.get(k).and_then(|x| x.as_i64()).map(|x| x as i32);
            Some(Rect { r0: g("r0")?, r1: g("r1")?, c0: g("c0")?, c1: g("c1")? })
        }).filter(|r| r.r0 >= 0 && r.c0 >= 0 && r.r1 < ROWS && r.c1 < COLS && r.r0 <= r.r1 && r.c0 <= r.c1).unwrap_or(match kind.as_str() {
            "boss" | "hidden" => BOSS_RECT, "unite" => UNITE_RECT, _ => NORMAL_RECT,
        });
        let gstage = serde_json::json!({ "rows": stage.rows, "legend": stage.legend });
        let grid = Grid::new(&gstage, (rect.r0, rect.r1, rect.c0, rect.c1));
        let dt = battle_tick(&kind, crate::realfix::on(crate::realfix::BOSSSTEP));
        let boss_like = kind == "boss" || kind == "hidden";
        let tl = opts.get("timeLimit").and_then(|x| x.as_f64());
        let time_limit = match tl { Some(t) if t > 0.0 => t, _ => if boss_like { f64::INFINITY } else { 60.0 } };
        let fl = opts.get("flags").cloned().unwrap_or(Value::Object(Map::new()));
        let fnum = |k: &str, d: f64| { let v = fl.get(k); match v { Some(Value::Number(n)) if n.as_f64().map(|x| x.is_finite() && x >= 0.0).unwrap_or(false) => n.as_f64().unwrap(), _ => d } };
        let soc = fl.get("startOpCooldown").and_then(|x| x.as_f64()).filter(|x| x.is_finite() && *x >= 0.0).unwrap_or(AUTO_OP_COOLDOWN);
        let flags = BattleFlags {
            layer_gains_enabled: fl.get("layerGainsEnabled").and_then(|x| x.as_bool()).unwrap_or(kind == "normal"),
            dp_init: fnum("dpInit", 10.0), dp_per_sec: fnum("dpPerSec", 1.0), dp_max: fnum("dpMax", 99.0), start_op_cooldown: soc, raw: fl,
        };
        let routes = opts.get("routes").and_then(|x| x.as_array()).map(|a| a.iter().map(ai::normalize_route).collect()).unwrap_or_default();
        let mut b = Battle {
            data, seed, rng: Rng::new(seed), kind, mode_id: opts.get("modeId").and_then(|x| x.as_str()).map(|s| s.into()),
            round: opts.get("round").and_then(|x| x.as_i64()).unwrap_or(0), field_id: Some(field_id.to_string()), stage, stage_id,
            rect, grid, time_limit, flags, routes, enemy_overrides: opts.get("enemyOverrides").cloned().unwrap_or(Value::Object(Map::new())),
            dt, time: 0.0, tick_count: 0, finished: false, reason: None, started: false, start_deploying: false,
            units: vec![], enemies: vec![], ally_units: vec![], hooks: Default::default(), emit_depth: 0, to_release: vec![], path_tiles: None, path_routes_used: Default::default(), sched: vec![],
            evq_len: 0, occ: vec![None; (ROWS * COLS) as usize], id_seq: 0, attack_seq: 0, deploy_seq: 0, spawn_seq: 0, buff_seq: 0,
            hook_seq: 0, sched_seq: 0, enemies_dirty: false, killed: 0.0, total: 0.0, leaked_count: 0.0, killed_in_total: 0.0, leaked_in_total: 0.0,
            error_count: 0, errors: vec![], err_keys: Default::default(), result: None, players: vec![], per_player: vec![], pending: vec![], content_mode: "full".into(),
            stepping: false, end_req: None, unspawned: vec![], attack_commit: None, def_route: None, mem: mem::Mem::new(), mem_bits: 0, ally_targets: vec![], lc_on: false, opts,
            ext: Default::default(), buff_scratch: vec![], eb_used: vec![], eb: vec![vec![]; (ROWS * COLS) as usize], et: vec![vec![]; (ROWS * COLS) as usize], projectiles: vec![], proj_seq: 0, shared_boss, leader_tally: vec![],
        };
        for p in b.opts.get("players").and_then(|x| x.as_array()).cloned().unwrap_or_default() { if p.is_object() { b.add_player(&p); } }
        for s in b.opts.get("spawns").and_then(|x| x.as_array()).cloned().unwrap_or_default() { if s.is_object() { b.queue_spawn(&s, true); } }
        b.pending.sort_by(|a, c| a.time.partial_cmp(&c.time).unwrap().then(a.seq.cmp(&c.seq)));
        content::install_content(&mut b);
        for i in 0..b.ally_units.len() { let u = b.ally_units[i]; if b.units[u].kit.is_none() { b.setup_unit(u); } }
        b
    }

    pub fn u(&mut self, i: UId) -> &mut Unit { &mut self.units[i] }
    pub fn pp(&mut self, pid: Option<&str>) -> Option<&mut PerPlayer> {
        let i = self.players.iter().position(|p| Some(p.player_id.as_str()) == pid)?;
        Some(&mut self.per_player[i])
    }
    pub fn player_index(&self, pid: Option<&str>) -> Option<usize> { self.players.iter().position(|p| Some(p.player_id.as_str()) == pid) }
    pub fn log(&mut self, _msg: String) {}
    /// hooks.js _handlerError: count every error, keep each distinct one once and at most 100 (JS keys on label|who|message;
    /// the Rust callers pass the label only). Pushing every hit grew without bound under a hook-depth cascade.
    pub fn handler_error(&mut self, label: &str) {
        self.error_count += 1;
        if !self.err_keys.contains(label) {
            self.err_keys.insert(label.to_string());
            if self.errors.len() < 100 { self.errors.push(label.to_string()); }
        }
    }

    // ---------------------------------------------------------------- battle/players.js
    fn add_player(&mut self, p: &Value) {
        let boss_like = self.kind == "boss" || self.kind == "hidden";
        let side = if p.get("side").and_then(|x| x.as_str()) == Some("R") { 'R' } else { 'L' };
        let mirror = boss_like && side == 'R';
        let col_offset = fin(p.get("colOffset"), 0.0) as i32;
        let mut ps = Player {
            player_id: p.get("playerId").and_then(|x| x.as_str()).unwrap_or("").to_string(), seat: p.get("seat").and_then(|x| x.as_i64()).unwrap_or(self.players.len() as i64),
            side, col_offset, row_offset: p.get("rowOffset").and_then(|x| x.as_i64()).map(|x| x as i32), coords: p.get("coords").and_then(|x| x.as_str()).unwrap_or("board").to_string(),
            mirror, dir: if mirror { Dir::Left } else { Dir::Right }, half: if mirror || col_offset >= 8 { 'R' } else { 'L' },
            bonds: p.get("bonds").cloned().unwrap_or(Value::Object(Map::new())), band_id: p.get("bandId").and_then(|x| x.as_str()).map(|s| s.into()),
            player_effects: p.get("playerEffects").cloned().unwrap_or(Value::Array(vec![])), lp_for_boss: p.get("lpForBoss").cloned().unwrap_or(Value::Null),
            dp: self.flags.dp_init, units: vec![], input: p.clone(), board_keys: None,
        };
        // a 规程 noStack bond enters the battle without layers
        if let Some(o) = ps.bonds.as_object_mut() { for (id, bond) in o.iter_mut() { if crate::jsv::truthy(Some(bond)) && self.data.no_stack_bond(id) { if let Some(bo) = bond.as_object_mut() { bo.insert("layers".into(), 0.into()); } } } }
        self.players.push(ps);
        // (a 联防 helper's own-battle temporary layers, p.tempLayers, are restored here in JS: 联防 is not ported — start's
        // todo!("联防 carry restore"); `garrisonTags` is a display-only prep snapshot)
        self.per_player.push(PerPlayer { perfect: true, ..Default::default() });
        let pi = self.players.len() - 1;
        let mut late = vec![];
        let mut list: Vec<Value> = p.get("units").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        list.extend(p.get("commandReserves").and_then(|x| x.as_array()).cloned().unwrap_or_default());
        for u in &list {
            if let Some(unit) = self.create_ally_from_input(pi, u) {
                if self.units[unit].kind == Kind::Token && self.units[unit].owner_unit.is_none() && u.get("ownerUid").map(|x| !x.is_null()).unwrap_or(false) { late.push((unit, u.clone())); }
            }
        }
        // a token piece listed before its owner: linked now, with the owner-level variant of the owner's loadout
        for (t, inp) in late {
            let ou = inp.get("ownerUid").and_then(|x| x.as_i64());
            let owner = match self.players[pi].units.iter().copied().find(|&x| self.units[x].kind == Kind::Op && self.units[x].uid == ou && ou.is_some()) { Some(o) => o, None => continue };
            self.units[t].owner_unit = Some(owner);
            self.units[t].skin = self.units[owner].skin.clone();
            if inp.get("def").map(|d| !d.is_null()).unwrap_or(false) { continue; }
            let tid = inp.get("tokenId").or(inp.get("chessId")).and_then(|x| x.as_str()).unwrap_or("").to_string();
            let od = self.units[owner].def.op_rc();
            let def = match self.data.get_token_of(&tid, &od) { Some(d) => d, None => continue };
            if let Def::Op(cur) = &self.units[t].def { if Rc::ptr_eq(cur, &def) { continue; } }
            let st = def.stats;
            { let un = &mut self.units[t];
              un.def_id = def.id.clone(); un.name = def.name.clone(); un.range_grid = def.range_grid.clone();
              let b = &mut un.base; b.max_hp = st.max_hp; b.atk = st.atk; b.def = st.def; b.res = st.res; b.aspd = st.aspd; b.bat = st.bat; b.block_cnt = st.block_cnt; b.sp_recovery = st.sp_recovery;
              b.taunt_level = st.taunt_level; b.mass_level = st.mass_level; b.hp_recovery_per_sec = st.hp_recovery_per_sec; b.cost = st.cost; b.respawn_time = st.respawn_time;
              un.def = Def::Op(def.clone()); un.mark_dirty(); }
            let mh = self.units[t].s().max_hp; self.units[t].hp = mh;
        }
    }
    pub fn map_tile(&self, pi: usize, row: i32, col: i32, abs: bool) -> (i32, i32) {
        if abs || self.players[pi].coords == "field" { return (row, col); }
        self.board_tile(pi, row, col)
    }
    pub fn board_tile(&self, pi: usize, row: i32, col: i32) -> (i32, i32) {
        let boss_like = self.kind == "boss" || self.kind == "hidden";
        let ps = &self.players[pi];
        let r = if let Some(ro) = ps.row_offset { row + ro } else if boss_like && row >= 7 { row + BOSS_ROW_OFFSET } else { row };
        let c = if ps.mirror { if col <= 10 { COLS - 1 - col } else { col } } else { col + ps.col_offset };
        (r, c)
    }
    pub fn map_dir(&self, pi: usize, dir: Option<&str>, abs: bool) -> Dir {
        let d = dir.and_then(Dir::parse).unwrap_or(Dir::Right);
        let ps = &self.players[pi];
        if ps.mirror && !abs && ps.coords != "field" { d.mirror() } else { d }
    }
    fn create_ally_from_input(&mut self, pi: usize, inp: &Value) -> Option<UId> {
        let row = inp.get("row").and_then(|x| x.as_f64()); let col = inp.get("col").and_then(|x| x.as_f64());
        let (row, col) = match (row, col) { (Some(r), Some(c)) if r.fract() == 0.0 && c.fract() == 0.0 => (r as i32, c as i32), _ => return None };
        let abs = crate::jsv::truthy(inp.get("abs"));
        let (r, c) = self.map_tile(pi, row, col, abs);
        let dir = self.map_dir(pi, inp.get("dir").and_then(|x| x.as_str()), abs);
        if inp.get("kind").and_then(|x| x.as_str()) == Some("token") {
            // a token piece: its owner by uid among this player's units so far (else linked once every unit exists)
            let owner = inp.get("ownerUid").and_then(|x| x.as_i64()).and_then(|ou| self.players[pi].units.iter().copied().find(|&x| self.units[x].uid == Some(ou)));
            let tid = inp.get("tokenId").or(inp.get("chessId")).and_then(|x| x.as_str()).unwrap_or("").to_string();
            let def = match inp.get("def").filter(|d| d.is_object()) {
                Some(d) => Some(Rc::new(summons::normalize_inline_token(&tid, d))),
                None => match owner { Some(o) => { let od = self.units[o].def.op_rc(); self.data.get_token_of(&tid, &od) } None => self.data.get_token(&tid, None) },
            };
            let def = def?;
            let skin = owner.map(|o| self.units[o].skin.clone()).unwrap_or(Value::Null);
            let u = self.make_ally(Some(pi), def, Kind::Token, r, c, inp.get("uid").and_then(|x| x.as_i64()), dir, skin);
            self.units[u].owner_unit = owner;
            self.units[u].carry = inp.get("carryState").cloned().unwrap_or(Value::Null);
            return Some(u);
        }
        let chess_id = inp.get("chessId").and_then(|x| x.as_str()).unwrap_or("");
        // the unit's own loadout: `diy` fills a 自选 slot with its pick (getDiy), `standIn: true` fields the chess as its 补位
        // stand-in (getStandIn, else the chess's own def), `potential` (1–6) only off a stand-in
        let stand_in = inp.get("standIn").and_then(|x| x.as_bool()) == Some(true);
        let potential = if stand_in { None } else { inp.get("potential").and_then(|x| x.as_f64()).filter(|p| p.fract() == 0.0 && (1.0..=6.0).contains(p)).map(|p| p as i64) };
        let lo = (inp.get("skillIndex").and_then(|x| x.as_i64()), inp.get("moduleId").and_then(|x| x.as_str()));
        let def = match inp.get("diy").filter(|x| x.is_object()) {
            Some(pick) => self.data.get_diy(chess_id, pick, potential),
            None if stand_in => self.data.get_stand_in(chess_id).or_else(|| self.data.get_chess(chess_id, lo.0, lo.1)),
            None => self.data.get_chess(chess_id, lo.0, lo.1),
        }?;
        // a DIY slot has no body of its own (甄选干员): it fights only as a 自选 piece (its `diy` pick)
        if crate::jsv::truthy(def.raw.get("isDiy")) && !crate::jsv::truthy(def.v.get("diyFor")) { return None; }
        let u = self.make_ally(Some(pi), def.clone(), Kind::Op, r, c, inp.get("uid").and_then(|x| x.as_i64()), dir, inp.get("skin").cloned().unwrap_or(Value::Null));
        // 规程 指令 inputs (match/bandCommands.js commandBattleInput): a 消解空间 reserve waits off the field (deferDeploy, no
        // timer); 坚雷's per-battle layer-cap bonus (garrisons makeInstance reads unit.commandLayerCapBonus)
        if let Some(f) = inp.get("commandReserveFor").filter(|x| !x.is_null()) {
            let un = &mut self.units[u];
            un.mem.insert("commandReserveFor".into(), f.clone()); un.defer_deploy = true; un.respawn_at = f64::INFINITY;
        }
        if let Some(n) = inp.get("commandLayerCapBonus").and_then(|x| x.as_f64()).filter(|x| *x > 0.0) { self.units[u].mem.insert("commandLayerCapBonus".into(), serde_json::json!(n)); }
        let items: Vec<String> = inp.get("items").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.into())).collect()).unwrap_or_default();
        let unit = &mut self.units[u];
        unit.items = items;
        if let Some(p) = inp.get("itemProgress") { unit.item_progress = p.clone(); }
        unit.carry = inp.get("carryState").cloned().unwrap_or(Value::Null);
        if let Some(cv) = inp.get("cultivate").and_then(|x| x.as_i64()).filter(|x| (0..=3).contains(x)) {
            if def.v.get("standInFor").is_none() && !crate::jsv::truthy(def.raw.get("diyProto")) {
                if let Some(m) = self.data.cultivate.get(&cv).copied() { let unit = &mut self.units[u]; unit.cultivate = Some(cv); unit.cult_mul = Some(m); unit.mark_dirty(); }
            }
        }
        Some(u)
    }
    pub fn make_ally(&mut self, pi: Option<usize>, def: Rc<OpDef>, kind: Kind, r: i32, c: i32, uid: Option<i64>, dir: Dir, skin: Value) -> UId {
        let st = def.stats;
        self.id_seq += 1;
        let base = Base { max_hp: st.max_hp, atk: st.atk, def: st.def, res: st.res, aspd: st.aspd, bat: st.bat, block_cnt: st.block_cnt, move_speed: 0.0,
            sp_recovery: st.sp_recovery, taunt_level: st.taunt_level, mass_level: st.mass_level, hp_recovery_per_sec: st.hp_recovery_per_sec, cost: st.cost, respawn_time: st.respawn_time, range_radius: 0.0 };
        let mut u = Unit::new(self.id_seq, Side::Ally, kind, Def::Op(def.clone()), def.id.clone(), def.name.clone(), c as f64, r as f64, base);
        u.owner_id = pi.map(|i| self.players[i].player_id.clone());
        u.uid = uid; u.skin = skin; u.tile_r = r; u.tile_c = c; u.home_r = r; u.home_c = c; u.dir = dir;
        u.alive = false; u.deployed = false; u.range_grid = def.range_grid.clone(); u.player = pi;
        let id = self.units.len();
        self.units.push(u);
        self.ally_units.push(id);
        if let Some(i) = pi { self.players[i].units.push(id); }
        id
    }
    /// _setupUnit(u, kit)
    pub fn setup_unit(&mut self, u: UId) { self.setup_unit_with(u, None); }
    /// _setupUnit(u, kit)
    pub fn setup_unit_with(&mut self, u: UId, kit: Option<content::Kit>) {
        let kit = Rc::new(match kit { Some(k) => k, None => content::setup_unit_kit(self, u) });
        self.units[u].kit = Some(kit.clone());
        let prof = Rc::new({ let mut p = professions::resolve_profile(self, u, kit.trait_.as_ref()); p.pid = professions::new_pid(); p });
        self.units[u].profile = Some(prof.clone());
        let def = self.units[u].def.op_rc();
        if def.untargetable { let mut b = BuffSpec::new("trait:untargetable"); b.flags = Some(Flags::of(&["untargetable"])); b.persist = true; b.allow_dead = true; self.add_buff(u, b); }
        if !def.abnormal.is_empty() {
            let mut f = Flags::default();
            if def.abnormal.iter().any(|x| x == "healFree") { f.set("noHeal", true); }
            if def.abnormal.iter().any(|x| x == "isolated") { f.set("isolated", true); f.set("noHeal", true); }
            if !f.is_empty() { let mut b = BuffSpec::new("trait:abnormal"); b.flags = Some(f); b.persist = true; b.allow_dead = true; self.add_buff(u, b); }
        }
        let sk = skills::SkillRuntime::new(self, u, def.skill.clone(), kit.skill.clone());
        self.units[u].skill = Some(Box::new(sk));
        if prof.install.is_some() && !self.units[u].prof_installed {
            self.units[u].prof_installed = true;
            (prof.install.clone().unwrap())(self, u);
        }
        for t in &kit.talents { t(self, u); }
        if let Some(f) = kit.install.clone() { f(self, u); }
        content::trait_mods::install_trait_attack_speed(self, u);
    }
}
