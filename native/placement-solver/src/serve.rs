//! `sh_env serve [threads] [cap]`: the placement generator's stage-2 evaluator (stronghold-rl train/gen/README.md
//! 「阶段 2 接口需求」). A long-running process speaking JSON lines on stdin / stdout, holding a pool of prep-end Game clones.
//!
//!   {"op":"states","n":256,"seed0":S0,"net":"<econ model>","hardban":0.3,"pn":0.4,"boss":"all"[,"greedy":false,"phi":0.5]}
//!       plays economy-policy games from seed0 on exactly as ECON_TEACH=1 does (the teacher's sampling: normal rounds by
//!       pn, every leader round, the Final Assault at a random low LP half the time; no hill-climb, the leader fights use
//!       the vanilla layout) and keeps the prep-end states (boss: all | fa | hc | none). Replies one line per state
//!       {"id", "state"} — `state` = the pdata state (state_of) + "start" (the vanilla layout, summons included) + "match"
//!       {seed, hardBan} (+ "lpSet") + "summons" (teach::summon_info: the summons on the board and the stacks in the 整备区) — then {"op":"states","done":true,"n","games","next_seed","ms"}.
//!       Options (2026-12-05, placement plan step T2): "real": true plays the match out with real battles (ECON_REAL) and
//!       "gen": true lets the in-process generator (ECON_GEN_RS / ECON_GEN, ECON_REAL_PICK, ECON_GEN_MODE from the env) lay
//!       out every round, as the economy's own training games do; the state is then captured after the generator, so
//!       "start" is its layout. "diy": true lets the net decide the 选择自编 bring (the server needs ECON_DIY=1 and its
//!       data). "lowlp": the share of Final Assaults at a random low LP (default the teacher's ECON_TEACH_LOWLP / 0.5; 0 keeps
//!       the real LP).
//!   {"op":"eval","id":ID,"plans":[plan, …],"seeds":[u32, …]}
//!       every plan (`[[uid,"r,c",dir], …]`: every board piece — operators and summons — exactly once; since 2026-12-18 a plan
//!       may also field the summons itself: a row per copy naming its stack in the 整备区 (the state's "summons"), a board summon
//!       left out goes back to its stack — validate_plan) is checked first
//!       (an illegal one gets err and null results, never a silent fix); each valid plan × seed is one battle exactly as
//!       the teacher's (normal: the normal_opts preview battle; leader: eval_boss with the LP clock and live layers).
//!       Reply {"op":"eval","id","res":[[[5]×seed]×plan],"pos":[…],"v":[…],"err":[null|reason],"ms":[[battle ms]],
//!       "ticks":[[…]],"wall_ms"} — res / pos / v as the teacher's pdata (normal [lp lost, leaks, battle layers, kills,
//!       temp layers], v = mean(−lp + lam·(layers + temp + pos) + 0.001·kills); leader [pool share, killed, seconds,
//!       layers, temp], v = mean(share + 0.2·killed·max(0, 1 − s/900))).
//!       "prepEnd": true (2026-12-05): each plan is applied to a copy of the state and the prep is ended there (onPrepEnd: the
//!       休整期结束时 traits add layers, some positional) before its battles, as the env does before every fight; the plan's
//!       legality is still checked on the state itself, and `pos` is still prep_positional's. Without it the battles start
//!       from the prep-end capture's layers (the evaluator before 2026-12-05).
//!       "obj" (2026-12-16, crate::genobj): {"kind": "norm", "mu": […], …} values normal rounds with the normalised objective
//!       (v then uses it; absent: the teacher objective above).
//!   {"op":"coop_states","n","seed0","net"[,"pn":1,"greedy":false]} (2026-12-16; a server started with ECON_MODE=mode_multi_abyss
//!       and its env): 联合模拟 matches, every alive seat of a normal round a position with probability pn; state as above + "coop"
//!       {seat, band, actual: the round's outcome for the seat}. eval of such a position replays the seat's round with each plan
//!       (crate::coop::replay_seat: own battle, then the 联防 planned again from the others' actual results; seed 0 = the match's own
//!       seeds) and adds "cx": [[[LP lost after 联防, helper, enemies through the 联防, 联防 ran, leaker] × seed] × plan], "lp".
//!   {"op":"edit","id","actions":[["bench",uid] | ["field",uid(,"r,c",dir)] | ["add",chess id(,"field")] | ["sell",uid], …]}
//!       (2026-12-17, training/train/gen/lp_inspect) a new pool state: a copy of a solo state with its lineup changed by the
//!       game's own actions (bonds recomputed by the game); reply {"id","state","added"}. Co-op positions cannot be edited.
//!   {"op":"drop","ids":[…]}   {"op":"info"}   {"op":"quit"}
//! Results are deterministic per (state, plan, seed). The battles run on `threads` persistent workers (each with its
//! own battle data, SH_SIMDATA); the pool holds at most `cap` states and refuses more (an OOM under WSL stops the whole
//! distribution). Env as sh_env: ECON_VERSION, SP_REPO / SH_DATA_DIR, SH_SIMDATA, SH_TABLES.
use crate::env::{run_game_cap, Cfg, Shared};
use crate::game::*;
use crate::teach::{self, Plan, TeachCfg, Teacher, WaveJs};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::sync::{mpsc, Arc, Mutex};

/// a Game clone that may cross threads: its only non-Send field, the bot's field-model cache (an Rc), is emptied
pub struct SendGame(pub Game<'static>);
// SAFETY: `fm_cache` (RefCell<Option<(…, Rc<Model>)>>) is the only Rc in a Game; SendGame::of empties it in the thread
// that made the clone, so the moved value shares no Rc with anyone. Everything else is owned data or &'static Data
// (Data is Sync: sh_env already shares it between job threads).
unsafe impl Send for SendGame {}
impl SendGame {
    pub fn of(g: &Game<'static>) -> SendGame { let mut c = g.clone(); *c.fm_cache.get_mut() = None; SendGame(c) }
}

type Job = Box<dyn FnOnce() + Send>;
/// an eval's reply: ready now (an error), or Later(its battles in flight, the call that waits for them and builds the reply)
enum Pend { Now(Value), Later(usize, Box<dyn FnOnce() -> Value>) }
/// persistent workers (their thread-local battle data stays loaded between calls)
struct Pool { tx: mpsc::Sender<Job>, n: usize }
impl Pool {
    fn new(n: usize) -> Pool {
        let (tx, rx) = mpsc::channel::<Job>();
        let rx = Arc::new(Mutex::new(rx));
        for i in 0..n {
            let rx = rx.clone();
            std::thread::Builder::new().name(format!("eval{}", i)).stack_size(64 << 20).spawn(move || loop {
                let job = { let g = rx.lock().unwrap(); g.recv() };
                match job { Ok(j) => j(), Err(_) => break }
            }).unwrap();
        }
        Pool { tx, n }
    }
    /// run the jobs on the workers; results in job order (a panic becomes Err(message))
    fn map<T: Send + 'static>(&self, jobs: Vec<Box<dyn FnOnce() -> T + Send>>) -> Vec<Result<T, String>> {
        let n = jobs.len();
        Pool::collect(self.submit(jobs), n)
    }
    /// queue the jobs on the workers and return at once (serve's pipelined evals: the next state's battles fill the workers
    /// while this state's last ones finish); Pool::collect waits for them
    fn submit<T: Send + 'static>(&self, jobs: Vec<Box<dyn FnOnce() -> T + Send>>) -> mpsc::Receiver<(usize, Result<T, String>)> {
        let (rtx, rrx) = mpsc::channel::<(usize, Result<T, String>)>();
        for (i, j) in jobs.into_iter().enumerate() {
            let rtx = rtx.clone();
            self.tx.send(Box::new(move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(j))
                    .map_err(|e| e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_else(|| "panic".into()));
                let _ = rtx.send((i, r));
            })).unwrap();
        }
        rrx
    }
    fn collect<T>(rrx: mpsc::Receiver<(usize, Result<T, String>)>, n: usize) -> Vec<Result<T, String>> {
        let mut out: Vec<Option<Result<T, String>>> = (0..n).map(|_| None).collect();
        for (i, r) in rrx { out[i] = Some(r); }
        out.into_iter().map(|x| x.unwrap_or_else(|| Err("lost".into()))).collect()
    }
}

/// a prep-end state of the pool: the Game clone, its wave, the kind (None = normal, Some(hidden) = leader round); a co-op
/// position (coop_states) also carries its seat and round context
struct Entry { g: SendGame, wave: WaveJs, kind: Option<bool>, co: Option<CoopPos> }
/// what a states job sends back for one captured state
struct Captured { g: SendGame, wave: WaveJs, kind: Option<bool>, state: Value }

/// a co-op position: the seat, its shared match state as its battle started, and the round (shared by the seats' positions)
struct CoopPos { seat: usize, combat_sh: crate::coop::SharedSt, ctx: std::rc::Rc<CoopRound> }
/// a captured co-op round (crate::coop::CapRound): the seats after their own battles, the holder of the shared state, the results
struct CoopRound { post: Vec<SendGame>, holder: usize, results: Vec<Option<Value>> }
/// what a coop_states job sends back for one captured round: the round and its kept seats (seat, prep-end copy, shared state at
/// the battle, the reply's state)
struct CoopCaptured { post: Vec<SendGame>, holder: usize, results: Vec<Option<Value>>, seats: Vec<(usize, SendGame, crate::coop::SharedSt, Value)> }
// SAFETY: as SendGame — owned data only (the Games' Rc caches emptied by cap_clone / SendGame::of)
unsafe impl Send for CoopCaptured {}

struct Server { pool: Pool, shared: HashMap<String, &'static Shared>, states: HashMap<u64, Entry>, next_id: u64, cap: usize, teach: TeachCfg }

fn err(op: &str, msg: String) -> Value { json!({ "op": op, "error": msg }) }
fn hard_ban_of(seed: u32, p: f64) -> bool { p > 0.0 && ((seed ^ 0x5bd1_e995).wrapping_mul(2654435761) as f64 / 4294967296.0) < p }
fn rss_mb() -> Option<f64> {
    let s = std::fs::read_to_string("/proc/self/statm").ok()?;
    let pages: f64 = s.split_whitespace().nth(1)?.parse().ok()?;
    Some((pages * 4096.0 / 1048576.0).round())
}

impl Server {
    fn shared(&mut self, net: &str) -> &'static Shared {
        if let Some(s) = self.shared.get(net) { return s; }
        // the process's mode (ECON_MODE: a co-op server plays coop_states)
        let mode = std::env::var("ECON_MODE").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "mode_single_20".into());
        let s: &'static Shared = Box::leak(Box::new(Shared::load_mode(Some(net), &mode)));
        self.shared.insert(net.to_string(), s);
        s
    }

    fn states(&mut self, req: &Value, out: &mut impl Write) -> Value {
        let t0 = std::time::Instant::now();
        let n = req["n"].as_u64().unwrap_or(0) as usize;
        let seed0 = match req["seed0"].as_u64() { Some(s) => s as u32, None => return err("states", "seed0 missing".into()) };
        let net = match req["net"].as_str() { Some(s) if !s.is_empty() => s.to_string(), _ => return err("states", "net missing".into()) };
        let boss = req["boss"].as_str().unwrap_or("all").to_string();
        if !["all", "fa", "hc", "none"].contains(&boss.as_str()) { return err("states", format!("boss must be all | fa | hc | none, not {}", boss)); }
        if self.states.len() + n > self.cap { return err("states", format!("pool full: {} held + {} asked > cap {} (drop some first)", self.states.len(), n, self.cap)); }
        let hard_ban = req["hardban"].as_f64().unwrap_or(0.0);
        let mut tc = self.teach.clone();
        if let Some(p) = req["pn"].as_f64() { tc.pn = p; }
        if let Some(p) = req["lowlp"].as_f64() { tc.boss_low_lp = p; }
        let real = req["real"].as_bool().unwrap_or(false);
        let gen = if req["gen"].as_bool().unwrap_or(false) {
            if !real { return err("states", "gen needs real".into()); }
            match teach::GenCfg::from_env() { Some(g) => Some(g), None => return err("states", "gen: no generator (set ECON_GEN_RS or ECON_GEN)".into()) }
        } else { None };
        let diy = req["diy"].as_bool().unwrap_or(false);
        let cfg = Arc::new(Cfg { greedy: req["greedy"].as_bool().unwrap_or(false), phi: req["phi"].as_f64().unwrap_or(0.5), no_hunt: true, hard_ban,
            salt: req["salt"].as_f64().unwrap_or(0.0), trace: false, teach: Some(tc), teach_battles: false, real, real_scale: 10.0, real_tb: false, pick: None, gen, l14: false, diy, band: crate::env::DEFAULT_BAND.to_string() });
        let sh = self.shared(&net);
        if diy && sh.diy.is_none() { return err("states", "diy: start the server with ECON_DIY=1 (and its 自选 data)".into()); }
        let mut got: Vec<Captured> = vec![];
        let (mut seed, mut games) = (seed0, 0usize);
        let max_games = 64 + n * 4;
        while got.len() < n && games < max_games {
            let batch = self.pool.n.max(1);
            let jobs: Vec<Box<dyn FnOnce() -> Vec<Captured> + Send>> = (0..batch).map(|i| {
                let (cfg, s, boss) = (cfg.clone(), seed + i as u32, boss.clone());
                Box::new(move || {
                    let mut caps: Vec<Captured> = vec![];
                    let mut cb = |g: &Game<'static>, wave: &WaveJs, kind: Option<bool>, lp_set: Option<f64>| {
                        let keep = match kind { None => true, Some(h) => boss == "all" || (boss == "fa" && !h) || (boss == "hc" && h) };
                        if !keep { return; }
                        let sg = SendGame::of(g);
                        let mut st = { let mut c = SendGame::of(g); teach::state_of(&mut c.0, wave, kind.is_some()) };
                        let o = st.as_object_mut().unwrap();
                        o.insert("start".into(), teach::plan_out(&sg.0.board.v.iter().map(|(k, p)| (p.uid, *k, p.dir.unwrap_or(Dir::Right))).collect::<Plan>()));
                        o.insert("match".into(), json!({ "seed": s, "hardBan": hard_ban_of(s, cfg.hard_ban) }));
                        o.insert("summons".into(), teach::summon_info(&sg.0));
                        if let Some(v) = lp_set { o.insert("lpSet".into(), teach::jn(v)); }
                        caps.push(Captured { g: sg, wave: wave.clone(), kind, state: st });
                    };
                    let _ = run_game_cap(sh, &cfg, s, None, Some(&mut cb));
                    caps
                }) as Box<dyn FnOnce() -> Vec<Captured> + Send>
            }).collect();
            for r in self.pool.map(jobs) {
                match r { Ok(c) => got.extend(c), Err(e) => return err("states", format!("game failed: {}", e)) }
            }
            seed += batch as u32; games += batch;
        }
        got.truncate(n);
        let k = got.len();
        for c in got {
            let id = self.next_id; self.next_id += 1;
            let _ = writeln!(out, "{}", json!({ "id": id, "state": c.state }));
            self.states.insert(id, Entry { g: c.g, wave: c.wave, kind: c.kind, co: None });
        }
        json!({ "op": "states", "done": true, "n": k, "games": games, "next_seed": seed, "pool": self.states.len(), "ms": t0.elapsed().as_millis() as u64 })
    }

    /// coop_states: 联合模拟 matches (the process's ECON_MODE, a co-op mode) from seed0 on, every seat played by the net (and
    /// ECON_COOP_NETS / ECON_COOP_BANDS, the layout tools ECON_GEN_RS … from the env, as sh_env's policy mode); every alive seat of
    /// every normal round with operators on its board is a position with probability pn (a hash of seed, round and seat).
    fn coop_states(&mut self, req: &Value, out: &mut impl Write) -> Value {
        let t0 = std::time::Instant::now();
        let n = req["n"].as_u64().unwrap_or(0) as usize;
        let seed0 = match req["seed0"].as_u64() { Some(s) => s as u32, None => return err("coop_states", "seed0 missing".into()) };
        let net = match req["net"].as_str() { Some(s) if !s.is_empty() => s.to_string(), _ => return err("coop_states", "net missing".into()) };
        if self.states.len() + n > self.cap { return err("coop_states", format!("pool full: {} held + {} asked > cap {} (drop some first)", self.states.len(), n, self.cap)); }
        let pn = req["pn"].as_f64().unwrap_or(1.0);
        let sh = self.shared(&net);
        if sh.d.is_solo() { return err("coop_states", format!("the server's mode is {} (start it with ECON_MODE=mode_multi_abyss and its env)", sh.d.mode_id)); }
        let envb = |k: &str| std::env::var(k).map(|v| v == "1").unwrap_or(false);
        let envn = |k: &str, d: f64| match std::env::var(k) { Ok(s) if !s.is_empty() => crate::jsv::str_to_number(&s), _ => d };
        let gen = teach::GenCfg::from_env();
        let cfg = Arc::new(Cfg { greedy: req["greedy"].as_bool().unwrap_or(false), phi: envn("ECON_PHI", 0.5), no_hunt: std::env::var("ECON_NOHUNT").map(|v| v != "0").unwrap_or(true),
            hard_ban: 0.0, salt: req["salt"].as_f64().unwrap_or(0.0), trace: false, teach: None, teach_battles: false, real: true, real_scale: envn("ECON_REAL_SCALE", 10.0),
            real_tb: ["linear", "inverse"].contains(&std::env::var("ECON_REAL_TB_MODE").unwrap_or_default().trim().to_lowercase().as_str()),
            pick: if gen.is_none() { teach::PickCfg::from_env() } else { None }, gen, l14: envb("ECON_LINEUP14"), diy: envb("ECON_DIY"),
            band: std::env::var("ECON_BAND").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| crate::env::DEFAULT_BAND.to_string()) });
        if cfg.diy && sh.diy.is_none() { return err("coop_states", "ECON_DIY=1 without its 自选 data".into()); }
        let mut got: Vec<CoopCaptured> = vec![];
        let (mut seed, mut games, mut npos) = (seed0, 0usize, 0usize);
        let max_games = 16 + n;
        while npos < n && games < max_games {
            let batch = self.pool.n.max(1);
            let jobs: Vec<Box<dyn FnOnce() -> Vec<CoopCaptured> + Send>> = (0..batch).map(|i| {
                let (cfg, s) = (cfg.clone(), seed + i as u32);
                Box::new(move || {
                    let mut caps: Vec<CoopCaptured> = vec![];
                    let mut cb = |cr: crate::coop::CapRound<'static>| {
                        let mut seats = vec![];
                        for (i, p) in cr.prep.iter().enumerate() {
                            let (g, sh) = match (p, &cr.combat_sh[i]) { (Some(g), Some(sh)) => (g, sh), _ => continue };
                            if !g.board.v.iter().any(|x| x.1.kind == Kind::Chess) { continue; }
                            if (crate::rng::derive_seed(s, &format!("cap:{}:{}", cr.round, i)) as f64 / 4294967296.0) >= pn { continue; }
                            let wave = teach::normal_wave(g.d, &g.setup, g.round);
                            let mut st = { let mut c = SendGame::of(g); teach::state_of(&mut c.0, &wave, false) };
                            let o = st.as_object_mut().unwrap();
                            o.insert("start".into(), teach::plan_out(&crate::fachain::board_plan(g)));
                            o.insert("match".into(), json!({ "seed": s, "hardBan": false, "seat": i, "coop": true }));
                            o.insert("summons".into(), teach::summon_info(g));
                            o.insert("coop".into(), json!({ "seat": i, "band": g.band_id, "actual": cr.actual[i].as_ref().map(|x| x.json()) }));
                            seats.push((i, SendGame::of(g), sh.clone(), st));
                        }
                        if seats.is_empty() { return; }
                        caps.push(CoopCaptured { post: cr.post.iter().map(SendGame::of).collect(), holder: cr.holder, results: cr.results.clone(), seats });
                    };
                    let _ = crate::coop::run_coop_cap(sh, &cfg, s, Some(&mut cb));
                    caps
                }) as Box<dyn FnOnce() -> Vec<CoopCaptured> + Send>
            }).collect();
            for r in self.pool.map(jobs) {
                match r { Ok(c) => { npos += c.iter().map(|x| x.seats.len()).sum::<usize>(); got.extend(c) } Err(e) => return err("coop_states", format!("match failed: {}", e)) }
            }
            seed += batch as u32; games += batch;
        }
        let mut k = 0usize;
        for c in got {
            if k >= n { break; }
            let ctx = std::rc::Rc::new(CoopRound { post: c.post, holder: c.holder, results: c.results });
            for (seat, g, sh, state) in c.seats {
                if k >= n { break; }
                let id = self.next_id; self.next_id += 1;
                let _ = writeln!(out, "{}", json!({ "id": id, "state": state }));
                let wave = teach::normal_wave(g.0.d, &g.0.setup, g.0.round);
                self.states.insert(id, Entry { g, wave, kind: None, co: Some(CoopPos { seat, combat_sh: sh, ctx: ctx.clone() }) });
                k += 1;
            }
        }
        json!({ "op": "coop_states", "done": true, "n": k, "games": games, "next_seed": seed, "pool": self.states.len(), "ms": t0.elapsed().as_millis() as u64 })
    }

    /// eval of a co-op position: every plan × seed replays the seat's round (crate::coop::replay_seat: the seat's prep end, its
    /// own battle, the 联防 planned again with the others' actual results); seed 0 = the match's own battle seeds
    fn eval_coop(&mut self, id: u64, plans: &[Value], seeds: &[u32], obj: crate::genobj::ObjCfg, t0: std::time::Instant) -> Pend {
        let entry = self.states.get(&id).unwrap();
        let co = entry.co.as_ref().unwrap();
        let _view = crate::diy::ViewGuard::new();
        if let Some(st) = entry.g.0.diy.as_ref() { crate::diy::restore_view(st); }
        let mut base = SendGame(entry.g.0.clone());
        let parsed: Vec<Result<Plan, String>> = plans.iter().map(|p| validate_plan(&mut base.0, p)).collect();
        let pos: Vec<Option<f64>> = parsed.iter().map(|p| p.as_ref().ok().map(|pl| teach::prep_positional(&base.0, pl))).collect();
        let (round, lp, lp_cap) = (base.0.round, base.0.lp, base.0.d.lp_cap_per_round() as f64);
        type Out = ([f64; 5], crate::coop::SeatOut, f64);
        let mut idx: Vec<(usize, usize)> = vec![];
        let mut jobs: Vec<Box<dyn FnOnce() -> Out + Send>> = vec![];
        for (pi, p) in parsed.iter().enumerate() {
            let plan = match p { Ok(x) => x.clone(), Err(_) => continue };
            for (si, &s) in seeds.iter().enumerate() {
                let g = SendGame(crate::coop::cap_clone(&entry.g.0));
                let post: Vec<SendGame> = co.ctx.post.iter().map(|x| SendGame(crate::coop::cap_clone(&x.0))).collect();
                let job = CoopJob { g, post, sh: co.combat_sh.clone(), holder: co.ctx.holder, results: co.ctx.results.clone(), seat: co.seat, plan: plan.clone(), root: if s == 0 { None } else { Some(s) } };
                idx.push((pi, si));
                jobs.push(Box::new(move || {
                    let job = job;
                    let _view = crate::diy::ViewGuard::new();
                    let sim = crate::env::sim_ctx();
                    let tb = std::time::Instant::now();
                    let post: Vec<Game<'static>> = job.post.into_iter().map(|x| x.0).collect();
                    let mut job_g = job.g.0;
                    let mut plan = job.plan;
                    if teach::summon_change(&job_g, &plan) {
                        if let Some(st) = job_g.diy.as_ref() { crate::diy::restore_view(st); }
                        plan = teach::realize_plan(&mut job_g, &plan).unwrap_or_else(|e| panic!("summons: {}", e));
                    }
                    let job = CoopJob { g: SendGame(job_g), post: vec![], sh: job.sh, holder: job.holder, results: job.results, seat: job.seat, plan, root: job.root };
                    let (o, row, _) = crate::coop::replay_seat(job.g.0, job.sh, post, job.holder, &job.results, job.seat, &job.plan, job.root, &sim).unwrap_or_else(|e| panic!("{}", e));
                    (row, o, tb.elapsed().as_secs_f64() * 1000.0)
                }));
            }
        }
        let nj = jobs.len();
        let rx = self.pool.submit(jobs);
        let np = plans.len();
        let seeds_n = seeds.len();
        Pend::Later(nj, Box::new(move || {
        let results = Pool::collect(rx, nj);
        let seeds = vec![0u32; seeds_n];
        let mut res: Vec<Vec<Option<([f64; 5], crate::coop::SeatOut)>>> = vec![vec![None; seeds.len()]; np];
        let mut ms: Vec<Vec<f64>> = vec![vec![0.0; seeds.len()]; np];
        let mut errs: Vec<Option<String>> = parsed.iter().map(|p| p.as_ref().err().cloned()).collect();
        for ((pi, si), r) in idx.into_iter().zip(results) {
            match r { Ok((x, o, m)) => { res[pi][si] = Some((x, o)); ms[pi][si] = (m * 100.0).round() / 100.0; }
                      Err(e) => { if errs[pi].is_none() { errs[pi] = Some(format!("battle failed: {}", e)); } } }
        }
        let (mut vs, mut res_out, mut cx_out) = (vec![], vec![], vec![]);
        for pi in 0..np {
            if errs[pi].is_some() { vs.push(Value::Null); res_out.push(Value::Null); cx_out.push(Value::Null); continue; }
            let p = pos[pi].unwrap_or(0.0);
            let rows: Vec<&([f64; 5], crate::coop::SeatOut)> = res[pi].iter().map(|x| x.as_ref().unwrap()).collect();
            let v = rows.iter().map(|(r, o)| obj.value(round, r, p, lp, Some(o.loss), lp_cap, if o.helper { o.through } else { 0.0 })).sum::<f64>() / rows.len() as f64;
            vs.push(teach::jn(v));
            res_out.push(Value::Array(rows.iter().map(|(r, _)| Value::Array(r.iter().map(|x| teach::jn(*x)).collect())).collect()));
            // per seed: [LP lost after the 联防, helper, enemies through the 联防 field, a 联防 ran, leaker]
            cx_out.push(Value::Array(rows.iter().map(|(_, o)| json!([teach::jn(o.loss), o.helper as u8, teach::jn(o.through), o.unite as u8, o.leaker as u8])).collect()));
        }
        json!({ "op": "eval", "id": id, "res": res_out, "pos": pos.iter().map(|p| p.map(teach::jn).unwrap_or(Value::Null)).collect::<Vec<_>>(), "v": vs, "cx": cx_out,
                "lp": teach::jn(lp), "err": errs, "ms": ms, "wall_ms": (t0.elapsed().as_secs_f64() * 1000.0).round() })
        }))
    }

    fn eval(&mut self, req: &Value) -> Pend {
        let t0 = std::time::Instant::now();
        let id = match req["id"].as_u64() { Some(i) => i, None => return Pend::Now(err("eval", "id missing".into())) };
        let seeds: Vec<u32> = match req["seeds"].as_array() {
            Some(a) if !a.is_empty() && a.iter().all(|x| x.as_u64().map(|v| v <= u32::MAX as u64).unwrap_or(false)) => a.iter().map(|x| x.as_u64().unwrap() as u32).collect(),
            _ => return Pend::Now(json!({ "op": "eval", "id": id, "error": "seeds must be a non-empty list of u32" })),
        };
        let plans = match req["plans"].as_array() { Some(a) => a.clone(), None => return Pend::Now(json!({ "op": "eval", "id": id, "error": "plans missing" })) };
        let obj = match crate::genobj::ObjCfg::from_req(req.get("obj"), self.teach.lam) { Ok(o) => o, Err(e) => return Pend::Now(json!({ "op": "eval", "id": id, "error": e })) };
        match self.states.get(&id) { None => return Pend::Now(json!({ "op": "eval", "id": id, "error": format!("unknown state {}", id) })), Some(e) if e.co.is_some() => return self.eval_coop(id, &plans, &seeds, obj, t0), _ => {} }
        let entry = self.states.get(&id).unwrap();
        let prep = req["prepEnd"].as_bool().unwrap_or(false);
        // a game with a 自选 bring: its records come from the seat's data view, which lives on the thread that played it
        let _view = crate::diy::ViewGuard::new();
        if let Some(st) = entry.g.0.diy.as_ref() { crate::diy::restore_view(st); }
        let mut base = SendGame(entry.g.0.clone());
        let mut parsed: Vec<Result<Plan, String>> = plans.iter().map(|p| validate_plan(&mut base.0, p)).collect();
        if entry.kind.is_some() { for p in parsed.iter_mut() { if matches!(p, Ok(x) if x.is_empty()) { *p = Err("empty plan".into()); } } }
        let pos: Vec<Option<f64>> = parsed.iter().map(|p| p.as_ref().ok().map(|pl| teach::prep_positional(&base.0, pl))).collect();
        let mut idx: Vec<(usize, usize)> = vec![];
        let mut jobs: Vec<Box<dyn FnOnce() -> ([f64; 5], usize, f64) + Send>> = vec![];
        for (pi, p) in parsed.iter().enumerate() {
            let plan = match p { Ok(x) => x.clone(), Err(_) => continue };
            for (si, &s) in seeds.iter().enumerate() {
                let (g, wave, kind, plan, tc) = (SendGame(entry.g.0.clone()), entry.wave.clone(), entry.kind, plan.clone(), self.teach.clone());
                idx.push((pi, si));
                jobs.push(Box::new(move || {
                    let mut g = g; // move the whole SendGame (a 2021 closure would capture only `g.0`, which is not Send)
                    let _view = crate::diy::ViewGuard::new();
                    if let Some(st) = g.0.diy.as_ref() { crate::diy::restore_view(st); }
                    let sim = crate::env::sim_ctx();
                    let mut t = Teacher::new(tc, true);
                    let tb = std::time::Instant::now();
                    // a plan that fields / returns summons: played on this copy first (validated on the state already)
                    let plan = if teach::summon_change(&g.0, &plan) { teach::realize_plan(&mut g.0, &plan).unwrap_or_else(|e| panic!("summons: {}", e)) } else { plan };
                    // prepEnd: the plan on the copy, the prep ended there, then the board as it fights
                    let plan = if prep {
                        if !teach::apply_plan(&mut g.0, &teach::plan_out(&plan), 8) { panic!("prepEnd: the plan did not apply"); }
                        crate::fachain::prep_end(&mut g.0);
                        crate::fachain::board_plan(&g.0)
                    } else { plan };
                    let e = match kind {
                        None => Some(t.eval_normal(&mut g.0, &sim, &wave, &plan, &[s])),
                        Some(hidden) => t.eval_boss(&mut g.0, &sim, &wave, &plan, &[s], hidden),
                    };
                    let ms = tb.elapsed().as_secs_f64() * 1000.0;
                    let e = e.expect("no leader rehearsal for this plan");
                    (e.res[0], t.battles.first().map(|b| b.ticks).unwrap_or(0), ms)
                }));
            }
        }
        let nj = jobs.len();
        let rx = self.pool.submit(jobs);
        let np = plans.len();
        let (lam, boss, round, lp, lp_cap) = (self.teach.lam, entry.kind.is_some(), entry.g.0.round, entry.g.0.lp, entry.g.0.d.lp_cap_per_round() as f64);
        let seeds_n = seeds.len();
        Pend::Later(nj, Box::new(move || {
        let results = Pool::collect(rx, nj);
        let seeds = vec![0u32; seeds_n];
        let mut res: Vec<Vec<Option<[f64; 5]>>> = vec![vec![None; seeds.len()]; np];
        let mut ms: Vec<Vec<f64>> = vec![vec![0.0; seeds.len()]; np];
        let mut ticks: Vec<Vec<usize>> = vec![vec![0; seeds.len()]; np];
        let mut errs: Vec<Option<String>> = parsed.iter().map(|p| p.as_ref().err().cloned()).collect();
        for ((pi, si), r) in idx.into_iter().zip(results) {
            match r { Ok((x, t, m)) => { res[pi][si] = Some(x); ticks[pi][si] = t; ms[pi][si] = (m * 100.0).round() / 100.0; }
                      Err(e) => { if errs[pi].is_none() { errs[pi] = Some(format!("battle failed: {}", e)); } } }
        }
        let mut vs: Vec<Value> = vec![];
        let mut res_out: Vec<Value> = vec![];
        for pi in 0..np {
            if errs[pi].is_some() { vs.push(Value::Null); res_out.push(Value::Null); continue; }
            let rows: Vec<[f64; 5]> = res[pi].iter().map(|x| x.unwrap()).collect();
            let p = pos[pi].unwrap_or(0.0);
            let v = if obj.norm && !boss { rows.iter().map(|r| obj.value(round, r, p, lp, None, lp_cap, 0.0)).sum::<f64>() }
                    else if boss { rows.iter().fold(0.0, |a, r| a + r[0] + if r[1] != 0.0 { 0.2 * crate::jsmath::max(0.0, 1.0 - r[2] / 900.0) } else { 0.0 }) }
                    else { rows.iter().fold(0.0, |a, r| a - r[0] + lam * (r[2] + r[4] + p) + 0.001 * r[3]) } / rows.len() as f64;
            vs.push(teach::jn(v));
            res_out.push(Value::Array(rows.iter().map(|r| Value::Array(r.iter().map(|x| teach::jn(*x)).collect())).collect()));
        }
        json!({ "op": "eval", "id": id, "res": res_out, "pos": pos.iter().map(|p| p.map(teach::jn).unwrap_or(Value::Null)).collect::<Vec<_>>(), "v": vs,
                "err": errs, "ms": ms, "ticks": ticks, "wall_ms": (t0.elapsed().as_secs_f64() * 1000.0).round() })
        }))
    }
}

impl Server {
    /// edit (2026-12-17, the lp_inspect tool): a new pool state from a solo state with its lineup changed by the game's own
    /// actions on a copy (the source state stays). actions, applied in order (any failure → error, nothing kept):
    ///   ["bench", uid]                 the operator to a free bench (hand) slot (move_to_hand)
    ///   ["field", uid(, "r,c", dir)]   a bench / board operator onto a tile (move_to_board: placement class, deploy cap, swap);
    ///                                  without a tile the first field tile the game accepts, facing RIGHT
    ///   ["add", chess id(, "field")]   gain a copy (acquire_chess, not from the shared pool; a third copy merges as in the game);
    ///                                  "field": then onto the first field tile the game accepts
    ///   ["sell", uid]                  sell the operator (its summons and items go as on a sale)
    /// Reply {"op":"edit","from","id","state" (state_of + "start" + "match" {editedFrom}),"added":[uid],"pool"}.
    fn edit(&mut self, req: &Value) -> Value {
        let from = match req["id"].as_u64() { Some(i) => i, None => return err("edit", "id missing".into()) };
        let actions = match req["actions"].as_array() { Some(a) => a.clone(), None => return err("edit", "actions missing".into()) };
        if self.states.len() + 1 > self.cap { return err("edit", format!("pool full: {} held (drop some first)", self.states.len())); }
        let entry = match self.states.get(&from) { Some(e) => e, None => return err("edit", format!("unknown state {}", from)) };
        if entry.co.is_some() { return err("edit", "a co-op position cannot be edited (its round replays the other seats)".into()); }
        let _view = crate::diy::ViewGuard::new();
        if let Some(st) = entry.g.0.diy.as_ref() { crate::diy::restore_view(st); }
        let mut g = entry.g.0.clone();
        let (wave, kind) = (entry.wave.clone(), entry.kind);
        let mut added: Vec<u32> = vec![];
        fn field_any(g: &mut Game<'static>, uid: u32) -> Result<(), String> {
            for r in FIELD_R0..=FIELD_R1 { for c in FIELD_C0..=FIELD_C1 {
                if g.board.has((r, c)) { continue; }
                if g.move_to_board(uid, r, c, Dir::Right).is_ok() { return Ok(()); }
            } }
            Err(format!("uid {}: no free tile takes it (deploy cap {} / {})", uid, g.deploy_count(), g.deploy_cap()))
        }
        for (i, a) in actions.iter().enumerate() {
            let a = match a.as_array() { Some(a) if !a.is_empty() => a, _ => return err("edit", format!("action {}: not a list", i)) };
            let uid = || a.get(1).and_then(|x| x.as_u64()).map(|u| u as u32).ok_or_else(|| format!("action {}: uid missing", i));
            let r: Result<(), String> = match a[0].as_str().unwrap_or("") {
                "bench" => uid().and_then(|u| {
                    let idx = crate::player::free_slot(&g.hand).ok_or_else(|| "the bench is full".to_string())?;
                    g.move_to_hand(u, idx).map_err(|e| format!("uid {}: {}", u, e))
                }),
                "field" => uid().and_then(|u| match (a.get(2).and_then(|x| x.as_str()), a.get(3).and_then(|x| x.as_str()).and_then(Dir::parse)) {
                    (Some(k), d) => {
                        let rc: Vec<i32> = k.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                        if rc.len() != 2 { return Err(format!("tile {:?} is not \"r,c\"", k)); }
                        g.move_to_board(u, rc[0], rc[1], d.unwrap_or(Dir::Right)).map_err(|e| format!("uid {} to {}: {}", u, k, e))
                    }
                    (None, _) => field_any(&mut g, u),
                }),
                "add" => {
                    let id = a.get(1).and_then(|x| x.as_str()).unwrap_or("");
                    match g.d.cid(id) {
                        None => Err(format!("unknown chess id {:?}", id)),
                        Some(c) => match g.acquire_chess(c, "inspect", false, true) {
                            None => Err(format!("{}: the game would not gain it (an unpicked 自选 slot, an excluded operator or no room)", id)),
                            Some(u) => { added.push(u); if a.get(2).and_then(|x| x.as_str()) == Some("field") { field_any(&mut g, u) } else { Ok(()) } }
                        },
                    }
                }
                "sell" => uid().and_then(|u| g.sell(u).map_err(|e| format!("uid {}: {}", u, e))),
                x => Err(format!("unknown action {:?}", x)),
            };
            if let Err(e) = r { return err("edit", format!("action {}: {}", i, e)); }
        }
        let sg = SendGame::of(&g);
        let mut st = { let mut c = SendGame::of(&g); teach::state_of(&mut c.0, &wave, kind.is_some()) };
        let o = st.as_object_mut().unwrap();
        o.insert("start".into(), teach::plan_out(&g.board.v.iter().map(|(k, p)| (p.uid, *k, p.dir.unwrap_or(Dir::Right))).collect::<Plan>()));
        o.insert("match".into(), json!({ "seed": g.seed, "hardBan": false, "editedFrom": from }));
        o.insert("summons".into(), teach::summon_info(&g));
        let id = self.next_id; self.next_id += 1;
        self.states.insert(id, Entry { g: sg, wave, kind, co: None });
        json!({ "op": "edit", "from": from, "id": id, "state": st, "added": added, "pool": self.states.len() })
    }
}

/// a plan → the teacher's Plan, or why it is not a legal full layout of this state: every operator on the board exactly once,
/// on a field tile, one piece per tile, each where the game lets it stand (placement class / deploy map, 指令 marks, a summon in
/// its summoner's range at the summoner's planned position).
/// Summons (2026-12-18): a row may name a summon on the board (at most once) or a stack in the 整备区 / the overflow queue (once
/// per copy it fields; the summoner must be on the board); a board summon whose summoner is on the board may be left out — it
/// goes back to its stack. A plan that changes the summons this way (teach::summon_change) is also played once on a copy with
/// the game's own moves (teach::realize_plan); a plan that names every board piece is checked exactly as before.
pub fn validate_plan(g: &mut Game<'static>, plan: &Value) -> Result<Plan, String> {
    let rows = plan.as_array().ok_or("plan is not a list")?;
    let board: Vec<(Key, Piece)> = g.board.v.iter().map(|(k, p)| (*k, p.clone())).collect();
    let owners: Vec<u32> = board.iter().filter(|x| x.1.kind == Kind::Chess).map(|x| x.1.uid).collect();
    let stacks: Vec<Piece> = g.hand.iter().chain(g.temp.iter()).flatten().filter(|p| p.kind == Kind::Token).cloned().collect();
    let piece_of = |uid: u32| -> Option<(Piece, bool)> { board.iter().find(|(_, p)| p.uid == uid).map(|x| (x.1.clone(), true)).or_else(|| stacks.iter().find(|p| p.uid == uid).map(|p| (p.clone(), false))) };
    let mut out: Plan = vec![];
    for (i, row) in rows.iter().enumerate() {
        let a = row.as_array().filter(|a| a.len() == 3).ok_or_else(|| format!("row {}: not [uid, \"r,c\", dir]", i))?;
        let uid = a[0].as_u64().filter(|u| *u <= u32::MAX as u64).ok_or_else(|| format!("row {}: uid is not an integer", i))? as u32;
        let (p, on_board) = piece_of(uid).ok_or_else(|| format!("row {}: uid {} is not on the board", i, uid))?;
        let used = out.iter().filter(|x| x.0 == uid).count() as i64;
        if on_board { if used > 0 { return Err(format!("row {}: uid {} twice", i, uid)); } }
        else {
            if !p.owner_uid.map(|o| owners.contains(&o)).unwrap_or(false) { return Err(format!("row {}: summon {} has no summoner on the board", i, uid)); }
            if teach::summon_no_sim(g.d, p.id) { return Err(format!("row {}: summon {} ({}) cannot be fielded: the battle engine has no kit for it yet", i, uid, piece_name(g, &p))); }
            if used >= p.count.unwrap_or(1).max(1) { return Err(format!("row {}: summon stack {} has {} copies", i, uid, p.count.unwrap_or(1).max(1))); }
        }
        let ks = a[1].as_str().ok_or_else(|| format!("row {}: tile is not \"r,c\"", i))?;
        let rc: Vec<&str> = ks.split(',').collect();
        let (r, c) = match (rc.len(), rc.first().and_then(|x| x.parse::<i32>().ok()), rc.get(1).and_then(|x| x.parse::<i32>().ok())) {
            (2, Some(r), Some(c)) => (r, c), _ => return Err(format!("row {}: tile {:?} is not \"r,c\"", i, ks)) };
        if !in_field(r, c) { return Err(format!("row {}: uid {} at {},{} is outside the field", i, uid, r, c)); }
        if out.iter().any(|x| x.1 == (r, c)) { return Err(format!("row {}: tile {},{} taken twice", i, r, c)); }
        let dir = a[2].as_str().and_then(Dir::parse).ok_or_else(|| format!("row {}: dir {} is not up / down / left / right", i, a[2]))?;
        out.push((uid, (r, c), dir));
    }
    for (_, p) in &board {
        if out.iter().any(|x| x.0 == p.uid) { continue; }
        // only a summon whose summoner stands on the board may be left out
        if p.kind == Kind::Token && p.owner_uid.map(|o| owners.contains(&o)).unwrap_or(false) { continue; }
        return Err(format!("uid {} ({}) is missing", p.uid, piece_name(g, p)));
    }
    for &(uid, (r, c), _) in &out {
        let p = piece_of(uid).unwrap().0;
        let owner = if p.kind == Kind::Token { p.owner_uid.and_then(|o| out.iter().find(|x| x.0 == o).map(|x| (x.1, o, x.2))) } else { None };
        if !g.legal(&p, r, c, owner) { return Err(format!("uid {} ({}) may not stand at {},{}", uid, piece_name(g, &p), r, c)); }
    }
    if teach::summon_change(g, &out) {
        let mut c = g.clone();
        teach::realize_plan(&mut c, &out).map_err(|e| format!("summons: {}", e))?;
    }
    Ok(out)
}
fn piece_name(g: &Game, p: &Piece) -> String {
    match p.kind { Kind::Chess => g.d.ch(p.id).id.clone(), Kind::Token => g.d.token_ids[p.id as usize].clone(), _ => g.d.it(p.id).id.clone() }
}

/// the server loop (sh_env serve [threads] [cap]; SH_SERVE_THREADS / SH_SERVE_CAP)
pub fn serve(threads: usize, cap: usize) {
    let mut s = Server { pool: Pool::new(threads.max(1)), shared: HashMap::new(), states: HashMap::new(), next_id: 1, cap, teach: TeachCfg::from_env() };
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());
    let _ = writeln!(out, "{}", json!({ "op": "ready", "threads": s.pool.n, "cap": cap, "version": crate::version::version() }));
    let _ = out.flush();
    // pipelined evals (2026-12-18): a client sends a batch's eval requests before reading the replies; each one's battles are queued on the
    // workers as soon as it is read (up to SERVE_INFLIGHT × threads battles, default 3), so the workers never wait at a state's last
    // battles; the replies still go out in request order. Any other op first finishes the evals before it.
    let lim = std::env::var("SERVE_INFLIGHT").ok().and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(3).max(1) * s.pool.n;
    let (ltx, lrx) = mpsc::channel::<Option<String>>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() { match line { Ok(l) => { if ltx.send(Some(l)).is_err() { return; } } Err(_) => break } }
        let _ = ltx.send(None);
    });
    let mut pend: std::collections::VecDeque<(usize, Box<dyn FnOnce() -> Value>)> = std::collections::VecDeque::new();
    let mut inflight = 0usize;
    let mut eof = false;
    loop {
        let line = if pend.is_empty() {
            if eof { break; }
            match lrx.recv() { Ok(Some(l)) => l, _ => break }
        } else if eof || inflight >= lim {
            let (n, f) = pend.pop_front().unwrap(); inflight -= n; let _ = writeln!(out, "{}", f()); let _ = out.flush(); continue;
        } else {
            match lrx.try_recv() {
                Ok(Some(l)) => l,
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => { eof = true; continue; }
                Err(mpsc::TryRecvError::Empty) => { let (n, f) = pend.pop_front().unwrap(); inflight -= n; let _ = writeln!(out, "{}", f()); let _ = out.flush(); continue; }
            }
        };
        if line.trim().is_empty() { continue; }
        let req: Value = match serde_json::from_str(&line) { Ok(v) => v, Err(e) => { let _ = writeln!(out, "{}", err("?", format!("bad JSON: {}", e))); let _ = out.flush(); continue; } };
        let op = req["op"].as_str().unwrap_or("").to_string();
        if op == "eval" {
            match s.eval(&req) {
                Pend::Now(v) => { if pend.is_empty() { let _ = writeln!(out, "{}", v); let _ = out.flush(); } else { pend.push_back((0, Box::new(move || v))); } }
                Pend::Later(n, f) => { inflight += n; pend.push_back((n, f)); }
            }
            continue;
        }
        while let Some((_, f)) = pend.pop_front() { let _ = writeln!(out, "{}", f()); }
        inflight = 0;
        let reply = match op.as_str() {
            "states" => s.states(&req, &mut out),
            "coop_states" => s.coop_states(&req, &mut out),
            "edit" => s.edit(&req),
            "drop" => {
                let ids: Vec<u64> = req["ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_u64()).collect()).unwrap_or_default();
                let n = ids.iter().filter(|i| s.states.remove(i).is_some()).count();
                json!({ "op": "drop", "dropped": n, "pool": s.states.len() })
            }
            "info" => json!({ "op": "info", "threads": s.pool.n, "pool": s.states.len(), "cap": s.cap, "version": crate::version::version(),
                              "nets": s.shared.keys().collect::<Vec<_>>(), "rss_mb": rss_mb() }),
            "quit" => { let _ = writeln!(out, "{}", json!({ "op": "quit" })); let _ = out.flush(); break; }
            _ => err(&op, format!("unknown op {:?}", op)),
        };
        let _ = writeln!(out, "{}", reply);
        let _ = out.flush();
    }
}

/// one co-op replay job's inputs (crate::coop::replay_seat)
struct CoopJob { g: SendGame, post: Vec<SendGame>, sh: crate::coop::SharedSt, holder: usize, results: Vec<Option<Value>>, seat: usize, plan: Plan, root: Option<u32> }
// SAFETY: owned data only, the Games' Rc caches emptied (cap_clone)
unsafe impl Send for CoopJob {}
