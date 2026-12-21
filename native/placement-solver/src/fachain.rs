//! `sh_env fachain <out.jsonl> <games> <seed0> <net> [threads=8] [K=32] [S=4] [HS=4] [greedy=1]`
//!
//! Step 0 part 2 of the placement plan: how much the Final Assault's layout moves the layers
//! the fight adds, and what those layers are worth to the Hidden Core. That number sets λ in the generator's leader
//! objective, share + 0.5 · kill · remaining + λ · FA layers.
//!
//! Every game is played as the ppo / eval runs play it: ECON_REAL=1, the generator in process (ECON_GEN_RS, ECON_GEN_MODE b),
//! ECON_DIY, the net's greedy or sampled decisions. It is captured twice through env::run_game_cap: at the FA prep end
//! (after the generator's layout) and, when the game gets there, at the HC prep end. Everything below runs inside those
//! captures, on the game's thread with its 自选 data view.
//!
//! **At the Final Assault**
//! - The real FA is replayed on a clone with teach::run_final. That is exactly what the env runs next, so it gives the
//!   real fight's per-bond layer gains.
//! - Candidates: the generator's greedy layout (the board as it stands), plus the legal, distinct samples of a mode-a
//!   request for K − 1 samples, up to K in all.
//! - Each candidate is fought on S seeds of its own with teach::Teacher::eval_boss, the generator's stage-2 evaluator. Each
//!   fight records [share, killed, seconds, layers, temp] plus its per-bond `layerGains` / `tempLayerGains`.
//!
//! **At the Hidden Core (the chain)**
//! - For every candidate × FA seed whose FA was won, the game's own HC prep-end state is cloned.
//! - Each bond's layers are moved by (this fight's gain − the real FA's gain), and the temp layers become this fight's.
//! - The HC entry is rechecked: the FA start layers plus this fight's gains must exceed bossRules.hiddenCore.single.
//! - The HC is then fought with the generator's HC layout on HS seeds of its own. The state as it is (Δ = 0) gets the same
//!   HC fights (`origHc`).
//!
//! Not modelled: the round-15 prep's reaction to the different layers (its purchases and moves are the real game's), and
//! the team LP the FA would have left.
//!
//! Output: one JSON line per game (any order). Summary: stronghold-rl train/gen/fachain_report.py.
//! Env: as `sh_env … policy` with ECON_REAL=1 (env.sh) and ECON_GEN_RS set.
use crate::env::{run_game_cap, Cfg, Shared};
use crate::game::*;
use crate::data::BId;
use crate::ev::{Ev, Hook};
use crate::teach::{self, Plan, TeachCfg, Teacher, WaveJs};
use serde_json::{json, Value};
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub struct Args { pub out: String, pub games: usize, pub seed0: u32, pub net: String, pub threads: usize, pub k: usize, pub s: usize, pub hs: usize, pub greedy: bool }

impl Args {
    pub fn parse(a: &[String]) -> Result<Args, String> {
        let get = |i: usize| a.get(i).cloned();
        let num = |i: usize, d: usize| -> Result<usize, String> { match get(i) { Some(v) => v.parse().map_err(|_| format!("bad number {}", v)), None => Ok(d) } };
        let out = get(0).ok_or("out missing")?;
        let games = num(1, 200)?;
        let seed0 = num(2, 9_400_000)? as u32;
        let net = get(3).ok_or("net missing")?;
        let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        Ok(Args { out, games, seed0, net, threads: num(4, 8.min(cpus))?, k: num(5, 32)?.max(1), s: num(6, 4)?.max(1), hs: num(7, 4)?.max(1), greedy: get(8).map(|v| v != "0").unwrap_or(true) })
    }
}

fn env_num(k: &str, d: f64) -> f64 { match std::env::var(k) { Ok(s) if !s.is_empty() => crate::jsv::str_to_number(&s), _ => d } }

/// the ppo / eval game setup (bin/sh_env.rs policy mode with ECON_REAL=1), plus a teacher that only drives the captures:
/// pn 0 (no normal-round states) and boss_low_lp 0 (the FA keeps its real LP)
pub fn cfg_for(greedy: bool) -> Result<Cfg, String> {
    if std::env::var("ECON_REAL").map(|v| v != "1").unwrap_or(true) { return Err("fachain needs ECON_REAL=1".into()); }
    let gen = teach::GenCfg::from_env().ok_or("fachain needs the generator (ECON_GEN_RS)")?;
    if crate::gen::rs().is_none() { return Err("fachain needs ECON_GEN_RS (the in-process generator answers the mode-a requests)".into()); }
    Ok(Cfg { greedy, phi: env_num("ECON_PHI", 0.5), no_hunt: std::env::var("ECON_NOHUNT").map(|v| v != "0").unwrap_or(true), hard_ban: env_num("ECON_HARDBAN", 0.0),
        salt: env_num("ECON_SALT", 0.0), trace: false,
        teach: Some(TeachCfg { pn: 0.0, bn: 0, bb: 0, s: 1, lam: 0.5, boss_low_lp: 0.0 }), teach_battles: false,
        real: true, real_scale: env_num("ECON_REAL_SCALE", 10.0),
        real_tb: ["linear", "inverse"].contains(&std::env::var("ECON_REAL_TB_MODE").unwrap_or_default().trim().to_lowercase().as_str()),
        pick: None, gen: Some(gen), l14: std::env::var("ECON_LINEUP14").map(|v| v == "1").unwrap_or(false),
        diy: std::env::var("ECON_DIY").map(|v| v == "1").unwrap_or(false),
        band: std::env::var("ECON_BAND").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| crate::env::DEFAULT_BAND.to_string()) })
}

pub fn board_plan(g: &Game) -> Plan { g.board.v.iter().map(|(k, p)| (p.uid, *k, p.dir.unwrap_or(Dir::Right))).collect() }
fn sig(p: &Plan) -> String { let mut v: Vec<String> = p.iter().map(|(u, k, d)| format!("{}@{},{}:{}", u, k.0, k.1, d.as_str())).collect(); v.sort(); v.join(" ") }
fn plan_of(v: &Value) -> Option<Plan> {
    let mut out = vec![];
    for e in v.as_array()? {
        let a = e.as_array()?;
        let u = a.first()?.as_f64()? as u32;
        let ks = a.get(1)?.as_str()?; let (r, c) = ks.split_once(',')?;
        out.push((u, (r.trim().parse().ok()?, c.trim().parse().ok()?), a.get(2)?.as_str().and_then(Dir::parse)?));
    }
    Some(out)
}
/// a battle result's per-bond map (layerGains / tempLayerGains), positive entries only
fn bond_map(v: Option<&Value>) -> Vec<(String, f64)> {
    v.and_then(|x| x.as_object()).map(|o| o.iter().filter_map(|(k, x)| x.as_f64().filter(|n| n.is_finite() && *n > 0.0).map(|n| (k.clone(), n))).collect()).unwrap_or_default()
}
fn map_json(m: &[(String, f64)]) -> Value { Value::Object(m.iter().map(|(k, v)| (k.clone(), teach::jn(*v))).collect()) }
fn row_json(r: &[f64; 5]) -> Value { Value::Array(r.iter().map(|x| teach::jn(*x)).collect()) }
fn seed_mix(seed: u32, salt: u32, i: u32) -> u32 { seed.wrapping_mul(7919) ^ salt.wrapping_mul(31337) ^ i.wrapping_add(1).wrapping_mul(104729) ^ 0xFAC4_A1E5 }
fn active_layers(g: &Game) -> f64 { g.bonds.iter().flatten().filter(|s| s.active).map(|s| s.layers).sum() }
/// env.rs's steps between the capture and the fight: set_ready, resolve_stash, onPrepEnd (the 休整期结束时 traits — some
/// positional, so after the layout — add layers here), resolve_stash again (PlayerState.endPrep; its offers / shop / funds
/// bookkeeping does not reach the battle), recompute
pub fn prep_end(g: &mut Game) {
    let _ = g.set_ready(true);
    g.resolve_stash();
    let mut ev = Ev { round: Some(g.round), ..Default::default() };
    g.dispatch(Hook::PrepEnd, &mut ev);
    g.resolve_stash();
    g.recompute();
}

struct Cand { plan: Plan, src: &'static str, rows: Vec<[f64; 5]>, gains: Vec<Vec<(String, f64)>>, temp: Vec<Vec<(String, f64)>>,
    hc: Vec<Option<Vec<[f64; 5]>>>, entered: Vec<bool> }
struct FaWork { round: i64, boss: String, start_layers: f64, thr: f64, lp: f64, n_diy: usize, orig: Value, orig_gains: Vec<(String, f64)>,
    cands: Vec<Cand>, fa_time: (f64, f64), hc: Option<Value>, err: Option<String> }

/// bossRules (levelTime[round] or overtimeAfterReal, timeScale): the countdown the time bonus is measured on
fn clock(sim: &teach::SimCtx, g: &Game) -> (f64, f64) {
    let round = g.round;
    let br = &sim.data.raw["game"]["bossRules"];
    let lt = br["levelTime"].get(round.to_string()).and_then(|x| x.as_f64()).filter(|x| *x != 0.0 && !x.is_nan()).unwrap_or(br["overtimeAfterReal"].as_f64().unwrap_or(120.0));
    (lt, teach::boss_time_scale(br, g.d.is_solo()))
}

fn fa_work(g: &Game, wave: &WaveJs, seed: u32, a: &Args) -> FaWork {
    let sim = crate::env::sim_ctx();
    let thr = sim.data.raw["game"]["bossRules"]["hiddenCore"]["single"].as_f64().unwrap_or(f64::INFINITY);
    // the real fight, replayed: prep_end, then env.rs's hidden_layer_sum = the active layers, team LP = the seat's, run_final
    let mut gr = g.clone();
    prep_end(&mut gr);
    let start_layers = active_layers(&gr);
    let n_diy = g.board.v.iter().filter(|x| x.1.kind == Kind::Chess && g.d.ch(x.1.id).is_diy).count();
    let boss = g.boss_id.clone().unwrap_or_default();
    let mut w = FaWork { round: g.round, boss, start_layers, thr, lp: g.lp, n_diy, orig: Value::Null, orig_gains: vec![], cands: vec![], fa_time: clock(&sim, g), hc: None, err: None };
    gr.hidden_layer_sum = start_layers; gr.phase = Phase::FinalAssault;
    let mut team_lp = crate::jsmath::max(0.0, gr.lp);
    let out = teach::run_final(&mut gr, &sim, false, &mut team_lp);
    w.orig_gains = bond_map(out.pp.get("layerGains"));
    let (hp, mx) = out.pool;
    w.orig = json!({ "victory": out.victory, "share": teach::jn(if mx > 0.0 { (1.0 - hp / mx).clamp(0.0, 1.0) } else { 0.0 }), "ticks": out.ticks,
                     "gains": map_json(&w.orig_gains), "temp": map_json(&bond_map(out.pp.get("tempLayerGains"))), "teamLp": teach::jn(team_lp) });
    // candidates: the greedy layout on the board + a mode-a request's samples
    let mut g0 = g.clone();
    let start = board_plan(&g0);
    let st = teach::state_of(&mut g0, wave, true);
    let body = json!({ "state": st, "seed": seed_mix(seed, 14, 0), "mode": "a", "K": a.k.saturating_sub(1), "plans": true });
    let mut cands: Vec<(Plan, &'static str)> = vec![(start, "greedy")];
    match crate::gen::rs().unwrap().respond(&body) {
        Ok(r) => for pv in r.get("plans").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
            if cands.len() >= a.k { break; }
            let pa = match pv.as_array() { Some(x) => x.clone(), None => continue };
            if teach::gen_check(&mut g0, &pa).is_some() { continue; }
            if let Some(pl) = plan_of(&pv) { if !cands.iter().any(|c| sig(&c.0) == sig(&pl)) { cands.push((pl, "sample")); } }
        },
        Err(e) => w.err = Some(format!("gen: {}", e.chars().take(200).collect::<String>())),
    }
    let seeds: Vec<u32> = (0..a.s as u32).map(|i| seed_mix(seed, 14, i)).collect();
    for (plan, src) in cands {
        // as it fights: the layout on a copy of the prep-end state, then prep_end (positional 休整期结束时 traits follow the layout)
        let mut gc = g.clone();
        if !teach::apply_plan(&mut gc, &teach::plan_out(&plan), 8) { continue; }
        prep_end(&mut gc);
        let fight = board_plan(&gc);
        let mut t = Teacher::new(TeachCfg { pn: 0.0, bn: 0, bb: 0, s: a.s, lam: 0.5, boss_low_lp: 0.0 }, true);
        let e = match t.eval_boss(&mut gc, &sim, wave, &fight, &seeds, false) { Some(e) => e, None => continue };
        let gains: Vec<Vec<(String, f64)>> = t.battles.iter().map(|b| bond_map(b.per_player.get("layerGains"))).collect();
        let temp: Vec<Vec<(String, f64)>> = t.battles.iter().map(|b| bond_map(b.per_player.get("tempLayerGains"))).collect();
        let n = e.res.len();
        w.cands.push(Cand { plan, src, rows: e.res, gains, temp, hc: vec![None; n], entered: vec![false; n] });
    }
    w
}

/// the HC chain for every candidate × FA seed (see the module doc)
fn hc_chain(g15: &Game, wave: &WaveJs, w: &mut FaWork, seed: u32, a: &Args) {
    let sim = crate::env::sim_ctx();
    let d = g15.d;
    let hseeds: Vec<u32> = (0..a.hs as u32).map(|i| seed_mix(seed, 15, i)).collect();
    let tc = TeachCfg { pn: 0.0, bn: 0, bb: 0, s: a.hs, lam: 0.5, boss_low_lp: 0.0 };
    // the HC as the game fights it (the generator's layout is on the board): prep_end, then the fight on HS own seeds
    let mut base = g15.clone();
    prep_end(&mut base);
    let hc_plan = board_plan(&base);
    let hc_layers = active_layers(&base);
    let orig_hc = Teacher::new(tc.clone(), false).eval_boss(&mut base, &sim, wave, &hc_plan, &hseeds, true).map(|e| e.res);
    let floor_of = |m: &[(String, f64)], k: &str| m.iter().find(|x| x.0 == k).map(|x| x.1.floor()).unwrap_or(0.0);
    for c in w.cands.iter_mut() {
        for j in 0..c.rows.len() {
            if c.rows[j][1] == 0.0 { continue; }   // FA not won: no Hidden Core
            let gains = &c.gains[j];
            let total: f64 = gains.iter().map(|x| x.1.floor()).sum();
            if !(w.start_layers + total > w.thr) { continue; }
            c.entered[j] = true;
            let mut g = g15.clone();
            let mut keys: Vec<&str> = w.orig_gains.iter().map(|x| x.0.as_str()).collect();
            for (k, _) in gains { if !keys.contains(&k.as_str()) { keys.push(k.as_str()); } }
            for k in keys {
                let bi = match d.bid(k) { Some(b) => b, None => continue };
                if d.no_layers(bi) { continue; }
                let delta = floor_of(gains, k) - floor_of(&w.orig_gains, k);
                if delta == 0.0 { continue; }
                let before = g.layers_of(bi);
                g.set_layers(bi, (before + delta).clamp(0.0, crate::player::BOND_LAYER_CAP));
            }
            // apply_temp_layers: this fight's temporary layers (≥ 1, ≤ 1e4) carry into the HC
            let bag: Vec<(BId, f64)> = c.temp[j].iter().filter_map(|(k, n)| d.bid(k).filter(|b| !d.no_layers(*b)).filter(|_| *n >= 1.0).map(|b| (b, crate::jsmath::min(1e4, n.floor())))).collect();
            g.temp_layers = if bag.is_empty() { None } else { Some(bag) };
            g.recompute();
            prep_end(&mut g);
            let fight = board_plan(&g);
            c.hc[j] = Teacher::new(tc.clone(), false).eval_boss(&mut g, &sim, wave, &fight, &hseeds, true).map(|e| e.res);
        }
    }
    w.hc = Some(json!({ "round": g15.round, "boss": g15.setup.hidden_boss_id.clone(), "time": { "lt": teach::jn(clock(&sim, &g15).0), "ts": teach::jn(clock(&sim, &g15).1) },
        "layers": teach::jn(hc_layers), "hidSum": teach::jn(g15.hidden_layer_sum), "nPlan": hc_plan.len(),
        "origHc": orig_hc.map(|rs| Value::Array(rs.iter().map(row_json).collect())).unwrap_or(Value::Null) }));
}

fn one_game(sh: &Shared, cfg: &Cfg, seed: u32, a: &Args) -> Value {
    let mut fa: Option<FaWork> = None;
    let t0 = std::time::Instant::now();
    let out = {
        let mut cb = |g: &Game<'_>, wave: &WaveJs, kind: Option<bool>, _lp: Option<f64>| match kind {
            Some(false) => fa = Some(fa_work(g, wave, seed, a)),
            Some(true) => if let Some(w) = fa.as_mut() { hc_chain(g, wave, w, seed, a) },
            None => {}
        };
        run_game_cap(sh, cfg, seed, None, Some(&mut cb))
    };
    let real: Value = out.real.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or(Value::Null);
    let mut o = json!({ "seed": seed, "err": out.err, "real": real, "sec": teach::jn((t0.elapsed().as_secs_f64() * 10.0).round() / 10.0) });
    if let Some(w) = fa {
        let m = o.as_object_mut().unwrap();
        m.insert("fa".into(), json!({ "round": w.round, "boss": w.boss, "startLayers": teach::jn(w.start_layers), "thr": teach::jn(w.thr), "lp": teach::jn(w.lp), "nDiy": w.n_diy,
            "time": { "lt": teach::jn(w.fa_time.0), "ts": teach::jn(w.fa_time.1) }, "orig": w.orig, "err": w.err }));
        m.insert("cands".into(), Value::Array(w.cands.iter().map(|c| json!({
            "src": c.src, "plan": teach::plan_out(&c.plan),
            "fa": c.rows.iter().map(row_json).collect::<Vec<_>>(),
            "gains": c.gains.iter().map(|x| map_json(x)).collect::<Vec<_>>(),
            "temp": c.temp.iter().map(|x| map_json(x)).collect::<Vec<_>>(),
            "entered": c.entered,
            "hc": c.hc.iter().map(|h| h.as_ref().map(|rs| Value::Array(rs.iter().map(row_json).collect())).unwrap_or(Value::Null)).collect::<Vec<_>>(),
        })).collect()));
        m.insert("hc".into(), w.hc.unwrap_or(Value::Null));
    }
    o
}

pub fn run(a: Args) {
    let cfg = match cfg_for(a.greedy) { Ok(c) => Arc::new(c), Err(e) => { eprintln!("sh_env fachain: {}", e); std::process::exit(2); } };
    let sh = Arc::new(Shared::load(Some(&a.net)));
    let a = Arc::new(a);
    let file = std::fs::File::create(&a.out).unwrap_or_else(|e| panic!("{}: {}", a.out, e));
    let out = Arc::new(Mutex::new(std::io::BufWriter::new(file)));
    let next = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(AtomicUsize::new(0));
    let t0 = std::time::Instant::now();
    let hs: Vec<_> = (0..a.threads.max(1)).map(|i| {
        let (sh, cfg, a, out, next, done) = (sh.clone(), cfg.clone(), a.clone(), out.clone(), next.clone(), done.clone());
        std::thread::Builder::new().name(format!("fachain{}", i)).stack_size(64 << 20).spawn(move || loop {
            let k = next.fetch_add(1, Ordering::SeqCst);
            if k >= a.games { break; }
            let seed = a.seed0 + k as u32;
            let line = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| one_game(&sh, &cfg, seed, &a))) {
                Ok(v) => v,
                Err(e) => json!({ "seed": seed, "err": e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_else(|| "panic".into()) }),
            };
            { let mut f = out.lock().unwrap(); let _ = writeln!(f, "{}", line); let _ = f.flush(); }
            let n = done.fetch_add(1, Ordering::SeqCst) + 1;
            if n % 10 == 0 || n == a.games { eprintln!("{}/{} {:.0}s", n, a.games, t0.elapsed().as_secs_f64()); }
        }).unwrap()
    }).collect();
    for h in hs { let _ = h.join(); }
    eprintln!("fachain done: {} games, {:.0}s -> {}", a.games, t0.elapsed().as_secs_f64(), a.out);
}
