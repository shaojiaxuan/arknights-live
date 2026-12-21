//! ECON_STAKE=1 (2026-12-18: economy-only training): with ECON_REAL=1, rounds 1–14 fight no battle — the
//! fielded operators are moved into the layout with the highest PREDICTED layers (layerpot's theoretical optimum, computed by
//! a layer server, or the engine itself: ECON_STAKE_TAB), the battle's layers are the prediction for that layout, and the
//! bounty coins are an estimate (each bounty enemy killed with the bot's exposure-model chance) — and round 15 is a 30-second
//! fight against a training dummy (木桩) with the DEF / RES of the game's hidden core, unlimited HP, no movement and no attack.
//! The reward is the dummy's total damage (games.json real.stake). An experiment: the released models are not trained with it.
//!
//! ECON_STAKE_LP=<port>[,<port>…] the layer servers (one request per skipped battle: {state} → {plan, perm}); unset, or a
//!   failed request, falls back to the old battle-free estimate (econ/gains.rs battle_gains) on the built-in layout.
//! ECON_STAKE_TAB=<table json> the theoretical optimum computed in the engine (crate::theory) instead (2026-12-18);
//!   ECON_STAKE_CAP (default 0.5) its hill climb's time cap in seconds.
//! ECON_STAKE_SEC (default 30) the dummy fight's length in seconds of the in-game countdown (the boss clock ÷ timeScale, the
//!   clock of real.hcSec); ECON_STAKE_KEY (default enemy_1007_slime) the enemy record the dummy is built from.
use crate::game::*;
use crate::teach::{boss_wave, boss_field_spawns, battle_input, content_info, boss_flag_scale, jn, normal_wave, state_of, SimCtx};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;

pub fn on() -> bool { static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *C.get_or_init(|| std::env::var("ECON_STAKE").map(|v| v == "1").unwrap_or(false)) }
fn ports() -> &'static Vec<u16> {
    static P: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
    P.get_or_init(|| std::env::var("ECON_STAKE_LP").ok().map(|s| s.split(',').filter(|x| !x.trim().is_empty()).map(|x| x.trim().parse::<u16>().unwrap_or_else(|_| panic!("ECON_STAKE_LP: bad port {}", x))).collect()).unwrap_or_default())
}
fn sec() -> f64 { static C: std::sync::OnceLock<f64> = std::sync::OnceLock::new(); *C.get_or_init(|| std::env::var("ECON_STAKE_SEC").ok().and_then(|s| s.parse().ok()).filter(|x: &f64| *x > 0.0).unwrap_or(30.0)) }
fn cap() -> f64 { static C: std::sync::OnceLock<f64> = std::sync::OnceLock::new(); *C.get_or_init(|| std::env::var("ECON_STAKE_CAP").ok().and_then(|s| s.parse().ok()).filter(|x: &f64| *x > 0.0).unwrap_or(0.5)) }
#[allow(clippy::type_complexity)]
fn dump() -> Option<&'static (std::sync::Mutex<(std::fs::File, usize)>, usize)> {
    static D: std::sync::OnceLock<Option<(std::sync::Mutex<(std::fs::File, usize)>, usize)>> = std::sync::OnceLock::new();
    D.get_or_init(|| {
        let v = std::env::var("ECON_STAKE_DUMP").ok().filter(|s| !s.is_empty())?;
        let (path, n) = match v.rsplit_once(':') { Some((p, n)) if n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty() => (p.to_string(), n.parse().unwrap()), _ => (v.clone(), 2000) };
        Some((std::sync::Mutex::new((std::fs::File::create(&path).unwrap_or_else(|e| panic!("ECON_STAKE_DUMP {}: {}", path, e)), 0)), n))
    }).as_ref()
}
fn key() -> &'static str { static C: std::sync::OnceLock<String> = std::sync::OnceLock::new(); C.get_or_init(|| std::env::var("ECON_STAKE_KEY").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "enemy_1007_slime".into())) }

/// what the skipped battles of one game did (games.json real.stake.lp)
#[derive(Default, Clone, Debug)]
pub struct Tally { pub calls: u32, pub fails: u32, pub skips: u32, pub moved: f64, pub layers: f64, pub coins: f64, pub ms: f64, pub last_err: Option<String> }

/// the predicted permanent layers of this round's skipped battle per bond (Some: from the layer server, None: the fallback)
pub type Gains = Option<Vec<(String, f64)>>;

fn post(port: u16, body: &str) -> Result<Value, String> {
    use std::io::{Read, Write};
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).map_err(|e| format!("stake_lp :{}: {}", port, e))?;
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(60)));
    let head = format!("POST / HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", port, body.len());
    s.write_all(head.as_bytes()).and_then(|_| s.write_all(body.as_bytes())).map_err(|e| format!("stake_lp :{}: {}", port, e))?;
    let mut buf = vec![];
    s.read_to_end(&mut buf).map_err(|e| format!("stake_lp :{}: {}", port, e))?;
    let at = buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4).unwrap_or(0);
    let status: u16 = std::str::from_utf8(&buf[..at.min(buf.len())]).ok().and_then(|h| h.split_whitespace().nth(1)).and_then(|c| c.parse().ok()).unwrap_or(0);
    let out = String::from_utf8_lossy(&buf[at..]).to_string();
    if status != 200 { return Err(format!("stake_lp :{}: {} {}", port, status, out.chars().take(200).collect::<String>())); }
    serde_json::from_str(&out).map_err(|_| format!("stake_lp: {}", out.chars().take(200).collect::<String>()))
}

/// After the round's layout (normal rounds and the Final Assault's): the theoretical optimum from a layer server, applied to
/// the board (the game's own moves; a plan that does not apply in full keeps what moved). → the predicted layers per bond.
pub fn optimise(g: &mut Game, t: &mut Tally) -> Gains {
    let local = crate::theory::tab();
    if (ports().is_empty() && local.is_none() && dump().is_none()) || !g.board.v.iter().any(|x| x.1.kind == Kind::Chess) { return None; }
    let t0 = std::time::Instant::now();
    let boss = g.wave.is_none() && g.boss_wave.is_some();
    let wave = if boss { let bid = g.boss_id.clone().unwrap_or_default(); boss_wave(g.d, &g.setup, g.round, &bid) } else { normal_wave(g.d, &g.setup, g.round) };
    let st = state_of(g, &wave, boss);
    if let Some((f, n)) = dump() {
        // ECON_STAKE_DUMP=<file>[:n]: the first n states (default 2000) as {"state": …} lines, for the parity test
        use std::io::Write;
        let mut f = f.lock().unwrap();
        if f.1 < *n { let _ = writeln!(f.0, "{}", json!({ "state": st })); f.1 += 1; }
    }
    if let Some(tab) = local {
        // ECON_STAKE_TAB: the engine's own theoretical optimum (crate::theory), no layer server
        t.calls += 1;
        let r = crate::theory::opt_state(tab, &st, cap());
        t.ms += t0.elapsed().as_secs_f64() * 1000.0;
        return match r {
            Ok(o) => { crate::teach::apply_plan(g, &o.plan_json(), 8); t.moved += o.moved as f64; if o.skipped.is_some() { t.skips += 1; } Some(o.perm) }
            Err(e) => { t.fails += 1; t.last_err = Some(e); None }
        };
    }
    if ports().is_empty() { return None; }
    let p = ports();
    let port = p[((g.seed as usize).wrapping_mul(31).wrapping_add(g.round as usize)) % p.len()];
    t.calls += 1;
    let r = match post(port, &json!({ "state": st }).to_string()) { Ok(r) => r, Err(e) => { t.fails += 1; t.last_err = Some(e); t.ms += t0.elapsed().as_secs_f64() * 1000.0; return None; } };
    if let Some(plan) = r.get("plan").filter(|x| x.as_array().map(|a| !a.is_empty()).unwrap_or(false)) {
        crate::teach::apply_plan(g, plan, 8);
    }
    t.moved += r.get("moved").and_then(|x| x.as_f64()).unwrap_or(0.0);
    t.ms += t0.elapsed().as_secs_f64() * 1000.0;
    r.get("perm").and_then(|x| x.as_object()).map(|o| o.iter().map(|(b, v)| (b.clone(), v.as_f64().unwrap_or(0.0))).collect())
}

fn h32(mut x: u32) -> u32 { x ^= x >> 16; x = x.wrapping_mul(0x7feb_352d); x ^= x >> 15; x = x.wrapping_mul(0x846c_a68b); x ^ (x >> 16) }

/// The skipped battle of a normal round or of the Final Assault (in place of COMBAT + SETTLE): onBattleStart, the bounty
/// coins estimated, the predicted layers committed (fractions carried to the next battle per bond), the 乌萨斯 temporary
/// layers converted (the old rule), a perfect round, onBattleResult.
pub fn skip_battle(g: &mut Game, gn: &crate::econ::gains::Gains, gains: Gains, t: &mut Tally) {
    let boss = g.wave.is_none() && g.boss_wave.is_some();
    g.phase = Phase::Combat;
    g.deploy_map_now();
    if g.legality_stale { g.recompute(); }
    let mut ev = crate::ev::Ev { battle_kind: Some(if boss { "boss" } else { "normal" }), round: Some(g.round), ..Default::default() };
    g.dispatch(crate::ev::Hook::BattleStart, &mut ev);
    let snap = g.econ_snapshot(gn);
    g.battle_living_chess = g.board.v.iter().filter(|x| x.1.kind == Kind::Chess).count() as i64;
    g.phase = Phase::Settle;
    // bounty coins: every bounty enemy is killed with the exposure model's chance p (bot.rs bountyKillChance, the board as it
    // stands); a 'kill' card pays its coin per kill, a 'perfect' card its coin when all of its enemies die (the rest of the wave
    // is taken as held: these rounds are perfect)
    let mut coins = 0.0;
    let cards: Vec<Value> = g.bounties.iter().map(|b| b.card.clone()).collect();
    for (i, c) in cards.iter().enumerate() {
        let coin = crate::jsv::to_number(c.get("coin")); if !(coin > 0.0) { continue; }
        let n = 1.max(20.min(crate::jsv::int_of(c.get("count")).unwrap_or(1)));
        let p = if g.board.v.iter().any(|x| x.1.kind == Kind::Chess) { g.bounty_kill_chance_lax(c) } else { 0.0 };
        let mut s = h32(g.seed ^ (g.round as u32).wrapping_mul(0x9e37_79b9) ^ (i as u32).wrapping_mul(0x85eb_ca6b) ^ 0x5bd1_e995);
        let mut u = || { s = h32(s.wrapping_add(0x6d2b_79f5)); s as f64 / 4294967296.0 };
        if c.get("payout").and_then(|x| x.as_str()) == Some("perfect") { if u() < p.powi(n as i32) { coins += coin.trunc(); } }
        else { for _ in 0..n { if u() < p { coins += coin.trunc(); } } }
    }
    if coins > 0.0 { g.pending_funds += coins; g.stats.funds_gained += coins; g.econ_bounty += coins; }
    t.coins += coins;
    g.stats.perfect_rounds += 1;
    g.stats.perfect_streak += 1;
    for b in g.bounties.iter_mut() { b.rounds_left -= 1; }
    g.bounties.retain(|b| b.rounds_left > 0);
    // layers: the layer server's prediction, else the old estimate on the board as it stands
    let total: Vec<(String, f64)> = match gains {
        Some(v) => v,
        None if snap.ops.is_empty() => vec![],
        None => crate::econ::gains::battle_gains(gn, g.d, snap.round, &snap.ops, &snap.active, &snap.links, snap.indom_active, snap.indom_layers),
    };
    for (b, v) in total {
        if !(v > 0.0) || !v.is_finite() { continue; }
        let mut acc = g.econ_acc_get(&b) + v;
        let n = acc.floor();
        if n > 0.0 { acc -= n; if let Some(bi) = g.d.bid(&b) { t.layers += g.add_layers(bi, n, true, "est-battle"); } }
        g.econ_acc_set(&b, acc);
    }
    if snap.ursus_temp > 0.0 && snap.convert_cap > 0.0 {
        if let Some(u) = g.d.bid("ursusShip") { t.layers += g.add_layers(u, crate::jsmath::min(snap.ursus_temp, snap.convert_cap).floor(), false, "est-ursus"); }
    }
    let mut ev = crate::ev::Ev { lp_loss: 0.0, perfect: true, ..Default::default() };
    g.dispatch(crate::ev::Hook::BattleResult, &mut ev);
    g.recompute();
}

/// the dummy fight's outcome (games.json real.stake)
pub struct StakeOut { pub cov: f64, pub dmg: f64, pub boss: String, pub def: f64, pub res: f64, pub tile: Option<(i32, i32)>, pub sec: f64, pub died: bool, pub ms: f64 }

thread_local! {
    /// hidden core → (DEF, RES, the leader's route index) of its leader as it spawns in round 15 (before any buff)
    static ARMOR: RefCell<HashMap<String, (f64, f64, i64)>> = RefCell::new(HashMap::new());
}

/// the real hidden-core field's spec (teach::run_final's, without a pool), for the leader's stats and the dummy's field
fn field_spec(g: &mut Game, sim: &SimCtx, bid: Option<&str>, wave: &crate::teach::WaveJs, spawns: Vec<Value>, overrides: Value, seed: u32) -> Value {
    let br = sim.data.raw["game"]["bossRules"].clone();
    let board = g.board.clone(); let bonds = g.bonds.clone();
    let mut input = battle_input(g, &sim.seat, &board, &bonds);
    input.as_object_mut().unwrap().insert("lpForBoss".into(), jn(g.lp));
    input.as_object_mut().unwrap().insert("contentInfo".into(), content_info(g, "hidden"));
    let dp = g.d.config.get("dp").filter(|x| x.is_object());
    let dpn = |k: &str, dflt: f64| jn(crate::jsv::num_or(dp.and_then(|x| x.get(k)), dflt));
    let mut v = json!({
        "fieldId": "b1", "kind": "hidden", "seed": seed, "modeId": g.d.mode_id, "round": g.round, "stageId": g.stage_id, "rect": { "r0": 0, "r1": 5, "c0": 0, "c1": 20 },
        "timeLimit": null, "players": [input], "spawns": spawns, "routes": wave.routes,
        "flags": { "layerGainsEnabled": true, "dpInit": dpn("init", 10.0), "dpPerSec": dpn("perSec", 1.0), "dpMax": dpn("max", 99.0), "enemyScale": boss_flag_scale(g.d, &br, g.round) },
        "enemyOverrides": overrides, "waveId": wave.template_id,
    });
    if let Some(b) = bid { v.as_object_mut().unwrap().insert("bossId".into(), json!(b)); }
    v
}

/// DEF / RES of the hidden core's leader as it spawns (its base stats with the round's multipliers; cached per thread)
fn armor(g: &mut Game, sim: &SimCtx, bid: &str) -> Option<(f64, f64, i64)> {
    if let Some(a) = ARMOR.with(|c| c.borrow().get(bid).copied()) { return Some(a); }
    let wave = boss_wave(g.d, &g.setup, g.round, bid);
    let spawns = boss_field_spawns(g.d, g.round, &wave, &[], "ai_0");
    let ri = spawns.iter().find(|s| s.get("tag").and_then(|x| x.as_str()) == Some("boss")).and_then(|s| s.get("routeIndex")).and_then(|x| x.as_i64()).unwrap_or(0);
    let spec = field_spec(g, sim, Some(bid), &wave, crate::teach::sanitize_spawns(g.d, spawns, None), wave.overrides.clone(), 1);
    let br = &sim.data.raw["game"]["bossRules"];
    let max_hp = crate::jsmath::max(1.0, br["poolHp"][bid].as_f64().unwrap_or(1e6));
    let mut b = crate::sim::Battle::with_pool(sim.data.clone(), &spec, 1, "b1", Some(crate::sim::boss::BossPool::credit(max_hp, max_hp)));
    for _ in 0..(120.0 / b.dt).ceil() as usize {
        b.step();
        if let Some(&e) = b.enemies.iter().find(|&&e| b.units[e].is_boss) {
            let a = (b.units[e].base.def, b.units[e].base.res, ri);
            ARMOR.with(|c| c.borrow_mut().insert(bid.to_string(), a));
            return Some(a);
        }
        if b.finished { break; }
    }
    None
}

/// Round 15: the board (as the generator laid it out for the hidden core) against the dummy for ECON_STAKE_SEC seconds of the
/// in-game countdown; the dummy stands on the leader route's tile the most operator damage covers, is a leader (tag boss: the
/// 'elite / leader' rules apply), has the leader's pool HP topped up every tick, and the HP it loses is the damage.
pub fn run_stake(g: &mut Game, sim: &SimCtx) -> StakeOut {
    let t0 = std::time::Instant::now();
    let d = g.d;
    let bid = g.setup.hidden_boss_id.clone().unwrap_or_else(|| {
        let all: Vec<String> = d.boss_weights(true).into_iter().map(|x| x.0).collect();
        all[(h32(g.seed ^ 0x51ed_270b) as usize) % all.len().max(1)].clone()
    });
    let mut out = StakeOut { cov: 0.0, dmg: 0.0, boss: bid.clone(), def: 0.0, res: 0.0, tile: None, sec: 0.0, died: false, ms: 0.0 };
    g.deploy_map_now();
    if g.legality_stale { g.recompute(); }
    let (def, res, ri) = match armor(g, sim, &bid) { Some(a) => a, None => { out.ms = t0.elapsed().as_secs_f64() * 1000.0; return out; } };
    out.def = def; out.res = res;
    if !g.board.v.iter().any(|x| x.1.kind == Kind::Chess) { out.ms = t0.elapsed().as_secs_f64() * 1000.0; return out; }
    let (tile, cov) = match g.stake_tile(def, res) { Some(k) => k, None => { out.ms = t0.elapsed().as_secs_f64() * 1000.0; return out; } };
    out.tile = Some(tile); out.cov = cov;
    let (row, col) = ((tile.0 - 7) as f64, tile.1 as f64);   // the boss field's rows are the board's − 7 (bot.rs to_board)
    let wave = boss_wave(d, &g.setup, g.round, &bid);
    let mut route = wave.routes.as_array().and_then(|a| a.get(ri.max(0) as usize)).cloned().unwrap_or_else(|| json!({ "motion": "WALK" }));
    if let Some(o) = route.as_object_mut() {
        let at = match o.get("start") { Some(Value::Object(_)) => json!({ "row": row, "col": col }), _ => json!([row, col]) };
        o.insert("start".into(), at.clone());
        if o.get("end").is_none() { o.insert("end".into(), at); }
        o.insert("checkpoints".into(), json!([])); o.remove("steps");
    }
    let br = sim.data.raw["game"]["bossRules"].clone();
    let max_hp = crate::jsmath::max(1.0, br["poolHp"][&bid].as_f64().unwrap_or(1e6));
    let k = key();
    let spawns = vec![json!({ "time": 0.0, "enemyKey": k, "count": 1, "pos": [row, col], "route": route, "tag": "boss", "ownerPlayerId": "ai_0", "countInTotal": false })];
    let overrides = json!({ k: { "stats": { "maxHp": max_hp, "atk": 0.0, "def": def, "res": res, "moveSpeed": 0.0, "rangeRadius": 0.0 } } });
    let seed = crate::rng::derive_seed(g.seed, &format!("stake:{}", g.round));
    let spec = field_spec(g, sim, None, &wave, spawns, overrides, seed);
    let mut ev = crate::ev::Ev { round: Some(g.round), battle_kind: Some("hidden"), ..Default::default() };
    g.dispatch(crate::ev::Hook::BattleStart, &mut ev);
    let mut b = crate::sim::Battle::new(sim.data.clone(), &spec, seed, "b1");
    let scale = crate::teach::boss_time_scale(&br, g.d.is_solo());
    let n = (sec() * scale / b.dt).ceil() as usize;
    let mut stake: Option<usize> = None;
    let mut ticks = 0usize;
    while ticks < n && !b.finished {
        b.step(); ticks += 1;
        if stake.is_none() {
            stake = b.enemies.iter().copied().find(|&e| b.units[e].is_boss);
            if let Some(e) = stake { b.units[e].eprofile.no_attack = true; }
        }
        if let Some(e) = stake {
            let u = &mut b.units[e];
            if !u.alive { out.died = true; break; }
            let mh = u.s().max_hp;
            if u.hp < mh { out.dmg += mh - u.hp; u.hp = mh; }
        }
    }
    out.sec = ticks as f64 * b.dt / scale;
    out.ms = t0.elapsed().as_secs_f64() * 1000.0;
    out
}

pub fn json_of(o: &StakeOut, t: &Tally) -> Value {
    json!({ "dmg": jn((o.dmg).round()), "hc": o.boss, "def": jn(o.def), "res": jn(o.res), "tile": o.tile.map(|k| json!([k.0, k.1])).unwrap_or(Value::Null), "cov": jn(o.cov.round()),
        "sec": jn(crate::jsmath::fixed_num(o.sec, 2)), "died": o.died, "ms": jn(o.ms.round()),
        "lp": { "calls": t.calls, "fails": t.fails, "skips": t.skips, "rs": crate::theory::tab().is_some(), "moved": jn(t.moved), "layers": jn(t.layers), "coins": jn(t.coins), "ms": jn(t.ms.round()), "err": t.last_err.clone().map(Value::String).unwrap_or(Value::Null) } })
}
