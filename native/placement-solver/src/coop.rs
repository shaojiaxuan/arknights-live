//! 联合模拟 — the 4-seat co-op match (mode_multi_*, built for 终极模拟 mode_multi_abyss), every seat played by the policy.
//!
//! A port of the remake's co-op path at the pinned 0.4.1 (server/match/Match.js, match/phases.js, match/spDraft.js,
//! match/combat.js, unite.js + match/unitePhase.js, match/settle.js, finalAssault.js + match/bossRounds.js, waves.js
//! buildUniteWave / buildBossWave), on top of the solo engine (crate::env) and its rule fixes, which apply per seat as
//! they do solo (SH_DEV_FIXES, SH_REAL_FIXES, SH_LIVE_LAYERS, SH_ITEM_ROW, SH_OVERFLOW_STAY, SH_OFFER_LOCK, SH_NO_AUTOSELL,
//! ECON_OFFER_WAIT, the candidate fixes …).
//!
//! Each seat is its own `Game` (the player state and every economy rule of the solo port, unchanged). The match state the
//! seats share in the remake — the shop / waves / draft / bots / meta RNG streams, the chess pool, the item pool and the uid
//! sequence — lives in exactly one of them at a time and is handed to the seat that acts (`Coop::take`), so the seats draw
//! on one stream in the remake's order (seat order, as its bots play). The 自选 data view (crate::diy, thread-local) moves
//! with it.
//!
//! The match: INFO_CHECK (co-op: no core-group choice; the bans are the mode's) → BAND_DRAFT (order shuffled on the draft
//! stream; one skip per seat; no duplicates) → CUSTOM_CHECK (ECON_DIY) → rounds: ROUND_START (every seat's startRound, then
//! every seat's onRoundStart, then recompute) → SP_DRAFT (the mode's 6 cards, order shuffled, a taken card is gone) → PREP
//! (every seat's prep start, then each seat's policy steps and layout in seat order, then every seat's prep end) → COMBAT
//! (each seat's own field, seed n:<round>:<seat>) → 联防 (helpers fight the leakers' counted leaks) → SETTLE; R14 / R15:
//! the boss fields of the round's pairs share one leader pool and the team LP, then the Hidden Core when eligible.
use crate::data::Data;
use crate::econ::cands::{Act, Cand, EnumExtra};
use crate::econ::encode::{EncCache, St};
use crate::econ::policy::Fwd;
use crate::econ::score::ScoreOut;
use crate::econ::team::{self, SeatSnap};
use crate::env::{decide, enemies_now, no_autosell, Cfg, GameOut, Shared, Step, PORTED_BANDS};
use crate::ev::{Ev, Hook};
use crate::game::*;
use crate::rng::{derive_seed, DoubleLcg, Rng};
use crate::teach::{jn, SimCtx};
use serde_json::{json, Map, Value};
use std::rc::Rc;

pub const SEATS: usize = 4;

fn pid(i: usize) -> String { format!("ai_{}", i) }
fn seat_of(pid: &str) -> Option<usize> { pid.strip_prefix("ai_").and_then(|x| x.parse().ok()).filter(|&i: &usize| i < SEATS) }

/// the match state the seats share (the remake's Match: rngShop / rngWaves / rngDraft / rngBots / rngMeta, the SharedPool,
/// the SharedItemPool, the uid sequence)
fn swap_shared(a: &mut Game, b: &mut Game) {
    use std::mem::swap;
    swap(&mut a.rng_shop, &mut b.rng_shop); swap(&mut a.rng_waves, &mut b.rng_waves); swap(&mut a.rng_draft, &mut b.rng_draft);
    swap(&mut a.rng_bots, &mut b.rng_bots); swap(&mut a.rng_meta, &mut b.rng_meta);
    swap(&mut a.pool, &mut b.pool); swap(&mut a.item_debt, &mut b.item_debt); swap(&mut a.uid_seq, &mut b.uid_seq);
}
fn two_mut<T>(v: &mut [T], i: usize, j: usize) -> (&mut T, &mut T) {
    assert!(i != j);
    if i < j { let (a, b) = v.split_at_mut(j); (&mut a[i], &mut b[0]) } else { let (a, b) = v.split_at_mut(i); (&mut b[0], &mut a[j]) }
}

/// the four seats and who holds the shared match state
pub struct Coop<'d> { pub seats: Vec<Game<'d>>, holder: usize, views: Vec<crate::diy::View>, view_at: usize }
impl<'d> Coop<'d> {
    /// new Match(opts) with four bot seats: the same seed gives every seat the same setup (stage, factions, leaders, bans,
    /// pool); one copy of the shared state is kept (seat 0's)
    pub fn new(d: &'d Data, seed: u32) -> Coop<'d> {
        assert!(!d.is_solo(), "crate::coop needs a co-op mode (mode_multi_*), not {}", d.mode_id);
        let g0 = Game::new(d, seed);
        let mut seats = vec![g0];
        for _ in 1..SEATS { seats.push(seats[0].clone()); }
        Coop { seats, holder: 0, views: (0..SEATS).map(|_| vec![]).collect(), view_at: 0 }
    }
    /// hand the shared match state (and the 自选 view) to seat i
    pub fn take(&mut self, i: usize) -> &mut Game<'d> {
        if self.holder != i { let (a, b) = two_mut(&mut self.seats, self.holder, i); swap_shared(a, b); self.holder = i; }
        if self.view_at != i { self.views[self.view_at] = crate::diy::take_view(); crate::diy::put_view(std::mem::take(&mut self.views[i])); self.view_at = i; }
        &mut self.seats[i]
    }
    pub fn alive(&self) -> Vec<usize> { (0..SEATS).filter(|&i| self.seats[i].alive).collect() }
    /// the shared chess pool's invariant across the seats (pool.js: raw left + Σ held copies == cap): for every pool chess, the
    /// copies left in the one pool (the holder's) plus the copies every seat's pieces hold (piece.poolCopies, board + hand +
    /// temp, normal 1 / elite 3) equal its cap
    pub fn pool_check(&self) -> Result<(), String> {
        let pool = &self.seats[self.holder].pool;
        let d = self.seats[0].d;
        for &c in &pool.order {
            let e = pool.entries[c as usize].unwrap();
            let mut held = [0i64; SEATS];
            for (i, g) in self.seats.iter().enumerate() {
                for u in g.all_chess() { let p = g.piece(u).unwrap(); if d.base_chess(p.id) == c { held[i] += p.pool_copies; } }
            }
            let sum: i64 = held.iter().sum();
            if e.left + sum != e.cap { return Err(format!("pool {}: left {} + held {:?} != cap {}", d.ch(c).id, e.left, held, e.cap)); }
        }
        Ok(())
    }
    fn set_all(&mut self, f: impl Fn(&mut Game<'d>)) { for g in self.seats.iter_mut() { f(g); } }
}

/// one seat's policy state (env.rs run_game_cap's locals)
struct SeatRun { ec: EncCache, fwd: Fwd, rs: DoubleLcg, steps: Vec<Step>, st: St, last: Option<ScoreOut>, phi: f64, tr: Vec<String>, dec_n: usize,
    scores: Vec<(i64, f64, f64, f64, f64)>, lp_real: Vec<Vec<Value>>, fa_lp: Option<f64>, hand_full: Vec<i64>, auto_sold: Vec<i64>, diy_out: Option<(Vec<Value>, Vec<usize>)>, unite: Vec<Value>,
    /// the layout tools' records (env.rs `picks`) and the teacher stream the scorer picker draws on
    picks: Vec<Value>, trnd: crate::teach::TeachRng }

/// the battle cap of a server-run field (fields.js HARD_CAP_SECONDS)
fn cap_ticks(dt: f64) -> usize { (3700.0 / dt).ceil() as usize }

/// ECON_COOP_BANDS=<band>,<band>,<band>,<band>: the strategy each seat (0–3) asks for at BAND_DRAFT (taken when still free
/// on its turn); unset or a taken band: a free ported band drawn on the bots stream (bot.js botPickBand's stream)
fn coop_bands() -> &'static Option<Vec<String>> {
    static C: std::sync::OnceLock<Option<Vec<String>>> = std::sync::OnceLock::new();
    C.get_or_init(|| std::env::var("ECON_COOP_BANDS").ok().filter(|s| !s.is_empty()).map(|s| s.split(',').map(|x| x.trim().to_string()).collect()))
}

/// ECON_COOP_NETS=<band>=<net>,…: one attention net per strategy (export prefixes); a seat whose band is not listed plays the main net
/// (sh_env's net argument). Unset: every seat plays the main net. Loaded once per process — unless ECON_COOP_NETS_RELOAD=<seconds>
/// (2026-12-18, the placement generator and the economy trained at once): then at a match's start, at most every that many seconds,
/// a net whose export file (or its .json) changed since it was loaded is loaded again (matches under way keep theirs: Arc).
struct NetSlot { band: String, path: String, mtime: Option<std::time::SystemTime>, net: std::sync::Arc<crate::econ::attn::AttnNet> }
struct Nets { slots: Vec<NetSlot>, checked: std::time::Instant, reloads: usize }
fn net_mtime(p: &str) -> Option<std::time::SystemTime> {
    let m = |q: &str| std::fs::metadata(q).and_then(|x| x.modified()).ok();
    match (m(p), m(&format!("{}.json", p))) { (Some(a), Some(b)) => Some(a.max(b)), (a, b) => a.or(b) }
}
fn load_net_checked(b: &str, p: &str) -> crate::econ::attn::AttnNet {
    if !PORTED_BANDS.contains(&b) { panic!("ECON_COOP_NETS: {} is not a ported band ({})", b, PORTED_BANDS.join(", ")); }
    if !crate::econ::attn::AttnNet::is_attn(p) { panic!("ECON_COOP_NETS: {} ({}) is not an attention net export", p, b); }
    let n = crate::econ::attn::AttnNet::load(p);
    if n.dyn_w != crate::econ::cands::dyn_w() { panic!("ECON_COOP_NETS: {} reads {} dyn features, the candidates carry {} (ECON_MORPHFEAT)", p, n.dyn_w, crate::econ::cands::dyn_w()); }
    n
}
fn coop_nets() -> &'static std::sync::RwLock<Nets> {
    static C: std::sync::OnceLock<std::sync::RwLock<Nets>> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let slots = match std::env::var("ECON_COOP_NETS") {
            Ok(v) if !v.trim().is_empty() => v.split(',').filter(|e| !e.trim().is_empty()).map(|e| {
                let (b, p) = e.split_once('=').unwrap_or_else(|| panic!("ECON_COOP_NETS: {} is not <band>=<net>", e));
                let (b, p) = (b.trim(), p.trim());
                NetSlot { band: b.to_string(), path: p.to_string(), mtime: net_mtime(p), net: std::sync::Arc::new(load_net_checked(b, p)) }
            }).collect(),
            _ => vec![],
        };
        std::sync::RwLock::new(Nets { slots, checked: std::time::Instant::now(), reloads: 0 })
    })
}
fn nets_reload_secs() -> f64 {
    static C: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *C.get_or_init(|| std::env::var("ECON_COOP_NETS_RELOAD").ok().and_then(|s| s.trim().parse::<f64>().ok()).unwrap_or(0.0))
}
/// ECON_COOP_NETS_RELOAD: reload the nets whose files changed (called at a match's start; a file being replaced is retried next time)
fn coop_nets_refresh() {
    let secs = nets_reload_secs();
    if !(secs > 0.0) { return; }
    { let r = coop_nets().read().unwrap(); if r.slots.is_empty() || r.checked.elapsed().as_secs_f64() < secs { return; } }
    let mut w = coop_nets().write().unwrap();
    if w.checked.elapsed().as_secs_f64() < secs { return; }
    w.checked = std::time::Instant::now();
    for k in 0..w.slots.len() {
        let mt = net_mtime(&w.slots[k].path);
        if mt.is_some() && mt != w.slots[k].mtime {
            let (b, p) = (w.slots[k].band.clone(), w.slots[k].path.clone());
            // a half-written pair (the trainer replaces the file, then its .json) fails the checks: keep the old net, try again later
            if let Ok(n) = std::panic::catch_unwind(|| load_net_checked(&b, &p)) {
                w.slots[k].net = std::sync::Arc::new(n); w.slots[k].mtime = mt; w.reloads += 1;
                eprintln!("ECON_COOP_NETS_RELOAD: {} reloaded from {}", b, p);
            }
        }
    }
}
fn coop_net(band: &str) -> Option<std::sync::Arc<crate::econ::attn::AttnNet>> { coop_nets().read().unwrap().slots.iter().find(|x| x.band == band).map(|x| x.net.clone()) }
fn coop_net_bands() -> Vec<String> { coop_nets().read().unwrap().slots.iter().map(|x| x.band.clone()).collect() }

/// one attention net export, checked as ECON_COOP_NETS checks it (`what` names the switch in the messages)
fn load_coop_export(what: &str, b: &str, p: &str) -> crate::econ::attn::AttnNet {
    if !PORTED_BANDS.contains(&b) { panic!("{}: {} is not a ported band ({})", what, b, PORTED_BANDS.join(", ")); }
    if !crate::econ::attn::AttnNet::is_attn(p) { panic!("{}: {} ({}) is not an attention net export", what, p, b); }
    let n = crate::econ::attn::AttnNet::load(p);
    if n.dyn_w != crate::econ::cands::dyn_w() { panic!("{}: {} reads {} dyn features, the candidates carry {} (ECON_MORPHFEAT)", what, p, n.dyn_w, crate::econ::cands::dyn_w()); }
    n
}

/// ECON_COOP_POOL=<band>=<net>|<net>…,<band>=…: the historical opponent pool (酒馆战棋 / league play, 2026-12-16): per band earlier
/// exports of its net, loaded once per process. With it, each seat of each match independently plays — with probability
/// ECON_COOP_POOL_P (default 0.5) — a uniformly drawn net of its band's pool instead of its band's current net (ECON_COOP_NETS);
/// the draw is a hash of (seed, seat[, dup rotation]) (pool_pick), none of the match streams. Such a seat is recorded as
/// real.coop.net "pool:<index>" and games[] "frozen": true (the trainer leaves it out of its band's update). Unset / empty: off.
pub fn coop_pool() -> &'static Vec<(String, Vec<std::sync::Arc<crate::econ::attn::AttnNet>>)> {
    static C: std::sync::OnceLock<Vec<(String, Vec<std::sync::Arc<crate::econ::attn::AttnNet>>)>> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let v = match std::env::var("ECON_COOP_POOL") { Ok(v) if !v.trim().is_empty() => v, _ => return vec![] };
        v.split(',').filter(|e| !e.trim().is_empty()).map(|e| {
            let (b, ps) = e.split_once('=').unwrap_or_else(|| panic!("ECON_COOP_POOL: {} is not <band>=<net>|<net>…", e));
            let b = b.trim();
            let nets: Vec<_> = ps.split('|').map(|p| p.trim()).filter(|p| !p.is_empty()).map(|p| std::sync::Arc::new(load_coop_export("ECON_COOP_POOL", b, p))).collect();
            (b.to_string(), nets)
        }).filter(|x| !x.1.is_empty()).collect()
    })
}
/// ECON_COOP_POOL_EPS (default 0; 2026-12-18: weaker teammates): a seat on a pool net takes, at every decision, a uniformly
/// random candidate with this probability instead of its net's (crate::env::decide). The current nets' seats never do.
pub fn pool_eps() -> f64 {
    static C: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *C.get_or_init(|| std::env::var("ECON_COOP_POOL_EPS").ok().filter(|s| !s.trim().is_empty()).map(|s| s.trim().parse::<f64>().unwrap_or_else(|_| panic!("ECON_COOP_POOL_EPS={}: not a number", s))).unwrap_or(0.0))
}
/// ECON_COOP_BAND_EPS=<band>=<p>,… (2026-12-18: test one strategy among noisy teammates): a seat on its band's current
/// net (not a pool net) takes a uniformly random candidate with probability p at every decision; bands not listed 0
pub fn band_eps(band: Option<&str>) -> f64 {
    static C: std::sync::OnceLock<Vec<(String, f64)>> = std::sync::OnceLock::new();
    let v = C.get_or_init(|| std::env::var("ECON_COOP_BAND_EPS").ok().map(|s| s.split(',').filter_map(|kv| {
        let (b, p) = kv.trim().split_once('=')?;
        Some((b.trim().to_string(), p.trim().parse::<f64>().unwrap_or_else(|_| panic!("ECON_COOP_BAND_EPS {}: not a number", kv))))
    }).collect()).unwrap_or_default());
    band.and_then(|b| v.iter().find(|x| x.0 == b)).map(|x| x.1).unwrap_or(0.0)
}
fn pool_p() -> f64 {
    static C: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *C.get_or_init(|| std::env::var("ECON_COOP_POOL_P").ok().filter(|s| !s.trim().is_empty()).map(|s| s.trim().parse::<f64>().unwrap_or_else(|_| panic!("ECON_COOP_POOL_P={}: not a number", s))).unwrap_or(0.5))
}
/// whether seat `seat` of the match (seed, dup rotation) plays a pool net of a pool with `n` nets, and which: Some(index) or None
/// (the current net). Deterministic and apart from every match stream: h = splitmix64(seed, seat, rotation + 1 or 0, a salt); the
/// seat is on the pool when (h >> 40) / 2^24 < p, its net index (h & 0xffff_ffff) mod n.
pub fn pool_pick(seed: u32, seat: usize, rot: Option<usize>, n: usize, p: f64) -> Option<usize> {
    if n == 0 || !(p > 0.0) { return None; }
    let mut z = (seed as u64) ^ ((seat as u64) << 32) ^ ((rot.map(|r| r as u64 + 1).unwrap_or(0)) << 40) ^ 0x5eed_c00b_9a11_0000;
    // splitmix64 (twice: a full avalanche of the key)
    for _ in 0..2 {
        z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
    }
    let u = (z >> 40) as f64 / (1u64 << 24) as f64;
    if u >= p { return None; }
    Some((z & 0xffff_ffff) as usize % n)
}

/// ECON_COOP_DUP=1 (麻将's 复式 / duplicate, 2026-12-16): sh_env plays game index g on seed seed0 + g / 4 with the bands rotated by
/// g % 4 over the seats (dup_bands), so each deal is played four times with every strategy once in every seat; real.coop.dup = the
/// rotation, dupSeed = the deal's seed
pub fn dup_on() -> bool { static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *C.get_or_init(|| std::env::var("ECON_COOP_DUP").map(|v| v == "1").unwrap_or(false)) }
/// the base band order of the duplicate rotation: ECON_COOP_BANDS when it names four distinct ported bands, else the bands of
/// ECON_COOP_NETS in their order when they are four, else PORTED_BANDS
pub fn dup_base() -> Vec<String> {
    let four = |v: Vec<String>| -> Option<Vec<String>> {
        let mut u = v.clone(); u.sort(); u.dedup();
        if v.len() == SEATS && u.len() == SEATS && v.iter().all(|b| PORTED_BANDS.contains(&b.as_str())) { Some(v) } else { None }
    };
    coop_bands().clone().and_then(four)
        .or_else(|| four(coop_net_bands()))
        .unwrap_or_else(|| PORTED_BANDS.iter().map(|s| s.to_string()).collect())
}
/// seat i's band in rotation `rot` of a duplicate deal: base[(i + rot) mod 4]
pub fn dup_bands(rot: usize) -> Vec<String> { let b = dup_base(); (0..SEATS).map(|i| b[(i + rot) % SEATS].clone()).collect() }

/// a seat acting: its own net (ECON_COOP_NETS) and its teammates as of the last snapshot (crate::econ::team) on this thread,
/// cleared when dropped
struct Acting;
impl Acting {
    fn new(i: usize, nets: &[Option<std::sync::Arc<crate::econ::attn::AttnNet>>; SEATS], snaps: &[SeatSnap], eps: &[f64; SEATS]) -> Acting {
        crate::env::set_net_override(nets[i].clone());
        crate::env::set_rand_eps(eps[i]);
        team::set(Some(std::sync::Arc::new(team::assemble(snaps, i))));
        Acting
    }
    fn clear() { crate::env::set_net_override(None); crate::env::set_rand_eps(0.0); team::set(None); }
}
impl Drop for Acting { fn drop(&mut self) { Acting::clear(); } }

/// match/phases.js enterBandDraft + pickBand / skipBand: the order shuffled on the draft stream (co-op), each seat one skip
/// (refused to the last one left to pick; the skipper goes to the end), no two seats on one band. The seats choose among
/// the ported strategies (crate::env::PORTED_BANDS) of the mode.
fn band_draft(c: &mut Coop, dup: Option<&[String]>) -> Vec<Value> {
    let d = c.seats[0].d;
    let offered: Vec<String> = d.band_ids().into_iter().filter(|b| PORTED_BANDS.contains(&b.as_str())).collect();
    let mut order: Vec<usize> = c.alive();
    c.take(0).rng_draft.shuffle(&mut order);
    let mut skips = vec![d.config.get("bandDraft").and_then(|b| b.get("skipsPerPlayer")).and_then(|x| x.as_i64()).unwrap_or(1); SEATS];
    let mut taken: Vec<String> = vec![];
    let mut log = vec![];
    let mut k = 0;
    while k < order.len() {
        let i = order[k];
        let free: Vec<String> = offered.iter().filter(|b| !taken.contains(b)).cloned().collect();
        if free.is_empty() { panic!("联合模拟: {} seats but only {} ported strategies ({})", order.len(), offered.len(), offered.join(", ")); }
        let want = match dup { Some(v) => v.get(i).cloned(), None => coop_bands().as_ref().and_then(|v| v.get(i).cloned()) };
        // a seat whose asked band a later seat holds first would skip to wait — no chooser does that yet; the mechanism:
        let skip = false;
        if skip && skips[i] > 0 && k + 1 < order.len() { skips[i] -= 1; let s = order.remove(k); order.push(s); log.push(json!([i, "skip"])); continue; }
        let pick = match want.filter(|b| free.contains(b)) {
            Some(b) => b,
            None => { let g = c.take(i); let j = g.rng_bots.pick_idx(free.len()).unwrap_or(0); free[j].clone() }
        };
        // ECON_COOP_BAND_DUP=1: two seats may take one band (data bandDraft.duplicatesAllowed; the remake's code refuses it)
        if !std::env::var("ECON_COOP_BAND_DUP").map(|v| v == "1").unwrap_or(false) { taken.push(pick.clone()); }
        let g = &mut c.seats[i];
        g.band_id = Some(pick.clone());
        g.lp = d.start_lp(&pick) as f64;
        log.push(json!([i, pick]));
        k += 1;
    }
    log
}

/// helperStats(m, ps, results): units on the field, an active bond, Σ active layers as the 联防 fights them (stored + this
/// round's battle gains under the cap room), operators standing at the end of the own combat
fn helper_stats(g: &Game, r: &Value) -> (i64, bool, f64, i64) {
    let d = g.d;
    let units = g.deploy_count();
    let (mut active, mut layers) = (false, 0.0);
    for (bi, b) in g.bonds.iter().enumerate() {
        let b = match b { Some(b) if b.active => b, _ => continue };
        active = true;
        let bi = bi as crate::data::BId;
        if d.no_layers(bi) { continue; }
        let stored = { let s = g.layers_of(bi); if s != 0.0 { s } else { b.layers } };
        let gain = r.get("layerGains").and_then(|x| x.get(&d.bond(bi).id)).and_then(|x| x.as_f64()).unwrap_or(0.0);
        let add = if gain.is_finite() && gain > 0.0 { crate::player::layer_gain_room(stored, gain.floor()) } else { 0.0 };
        layers += stored + add;
    }
    let ops: Vec<u32> = g.board.v.iter().filter(|x| x.1.kind == Kind::Chess).map(|x| x.1.uid).collect();
    let mut standing = units;
    if let Some(ends) = r.get("unitsEnd").and_then(|x| x.as_array()).filter(|a| !a.is_empty()) {
        standing = ends.iter().filter(|u| u.get("uid").and_then(|x| x.as_u64()).map(|x| ops.contains(&(x as u32))).unwrap_or(false) && u.get("alive") == Some(&json!(true))).count() as i64;
    }
    (units, active, layers, standing)
}

/// planUnite(m, results): the leakers (counted leaks), the perfect seats, the ≤ maxHelpers helpers (helperOrder), the leaks
/// sent in (with their bounty), and the leaks that cannot re-enter (no enemy record)
struct UnitePlan { helpers: Vec<usize>, leakers: Vec<usize>, leaked: Vec<Value>, not_reentered: Vec<(usize, f64)> }
fn plan_unite(c: &Coop, results: &[Option<Value>]) -> Option<UnitePlan> {
    let d = c.seats[0].d;
    let (mut leakers, mut perfects) = (vec![], vec![]);
    for i in c.alive() {
        let r = match &results[i] { Some(r) => r, None => continue };
        let counted = r.get("leaked").and_then(|x| x.as_array()).map(|a| a.iter().filter(|l| l.is_object() && l.get("counted") != Some(&json!(false))).count()).unwrap_or(0);
        if counted > 0 { leakers.push(i); } else if r.get("perfect") != Some(&json!(false)) { perfects.push(i); }
    }
    if leakers.is_empty() || perfects.is_empty() { return None; }
    let st: Vec<(usize, (i64, bool, f64, i64))> = perfects.iter().map(|&i| (i, helper_stats(&c.seats[i], results[i].as_ref().unwrap()))).collect();
    let s = |i: usize| st.iter().find(|x| x.0 == i).unwrap().1;
    let mut sel = perfects.clone();
    sel.sort_by(|&a, &b| { let (x, y) = (s(a), s(b)); y.0.cmp(&x.0).then((y.1 as i32).cmp(&(x.1 as i32))).then(y.3.cmp(&x.3)).then(a.cmp(&b)) });
    let max_h = d.config.get("unite").and_then(|u| u.get("maxHelpers")).and_then(|x| x.as_u64()).unwrap_or(2) as usize;
    sel.truncate(max_h);
    sel.sort_by(|&a, &b| { let (x, y) = (s(a), s(b)); y.0.cmp(&x.0).then((y.1 as i32).cmp(&(x.1 as i32))).then(y.2.partial_cmp(&x.2).unwrap_or(std::cmp::Ordering::Equal)).then(y.3.cmp(&x.3)).then(a.cmp(&b)) });
    let mut leaked = vec![]; let mut not_re: Vec<(usize, f64)> = vec![];
    for &i in &leakers {
        let g = &c.seats[i];
        for l in results[i].as_ref().unwrap().get("leaked").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
            if !l.is_object() || l.get("counted") == Some(&json!(false)) { continue; }
            let key = l.get("enemyKey").and_then(|x| x.as_str()).unwrap_or("").to_string();
            if crate::waves::enemy(d, &key).is_none() { match not_re.iter_mut().find(|x| x.0 == i) { Some(x) => x.1 += 1.0, None => not_re.push((i, 1.0)) } continue; }
            let mods = l.get("mods").filter(|m| m.is_object()).cloned();
            let bounty_id = mods.as_ref().and_then(|m| m.get("bountyId")).and_then(|x| x.as_str()).map(|s| s.to_string());
            let card = bounty_id.as_ref().and_then(|id| g.bounties.iter().find(|b| &b.id == id)).map(|b| b.card.clone());
            let mut bounty = card.filter(|c| c.get("payout").and_then(|x| x.as_str()) != Some("perfect") && crate::jsv::to_number(c.get("coin")) > 0.0 && c.get("enemyKey").and_then(|x| x.as_str()) == Some(key.as_str()))
                .map(|c| json!({ "coins": crate::jsv::to_number(c.get("coin")).trunc() as i64, "ownerPlayerId": pid(i) }));
            let extra = if bounty_id.is_none() { mods.as_ref().map(|m| { let x = crate::jsv::to_number(m.get("bountyCoins")); if x.is_finite() { x.trunc() } else { 0.0 } }).unwrap_or(0.0) } else { 0.0 };
            if bounty.is_none() && extra > 0.0 { bounty = Some(json!({ "coins": extra as i64, "ownerPlayerId": pid(i) })); }
            let mut entry = json!({ "enemyKey": key, "mods": mods.unwrap_or(Value::Null), "lpr": l.get("lpr").cloned().unwrap_or(json!(1)), "sourcePlayerId": pid(i),
                "tag": l.get("tag").cloned().unwrap_or(Value::Null), "bounty": bounty.unwrap_or(Value::Null) });
            if l.get("isToken").and_then(Value::as_bool) == Some(true) { entry["isToken"] = json!(true); }
            leaked.push(entry);
        }
    }
    Some(UnitePlan { helpers: sel, leakers, leaked, not_reentered: not_re })
}

/// waves.js buildUniteWave(gd, leaked, helperCount, timeLimit): the leaks on the escaped template's host actions (walkers
/// on the N slot's action, flyers on NF, tokens on T / TF), each owner's group 0.5 s after the previous owner's, the units
/// spread over the host action's window (at most 5 s apart)
pub fn build_unite_wave(d: &Data, leaked: &[Value], helpers: usize) -> (Option<String>, Vec<Value>, Value) {
    let template_id = d.config.get("unite").and_then(|u| u.get("templates")).and_then(|t| t.get(helpers.to_string())).and_then(|x| x.as_str()).map(|s| s.to_string());
    let tpl = template_id.as_ref().and_then(|t| d.rec("waves", t));
    let routes: Vec<Value> = tpl.and_then(|t| t.get("routes")).and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let ts = d.file("factions").and_then(|f| f.get("templateSlots")).cloned().unwrap_or(json!({}));
    let list: Vec<Value> = tpl.and_then(|t| t.get("spawns")).and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let is_spawn = |s: &Value| s.is_object() && !s.get("action").map(|a| crate::jsv::truthy(Some(a)) && a.as_str().map(|x| x.to_uppercase()).unwrap_or_default() != "SPAWN").unwrap_or(false);
    let host = |fly: bool, token: bool| -> i64 {
        let want = ts.get(if token { if fly { "TF" } else { "T" } } else if fly { "NF" } else { "N" }).and_then(|x| x.as_str());
        for (i, s) in list.iter().enumerate() { if is_spawn(s) && s.get("key").filter(|v| !v.is_null()).or_else(|| s.get("enemyKey")).and_then(|x| x.as_str()) == want && want.is_some() { return i as i64; } }
        if list.is_empty() { -1 } else { 0 }
    };
    // host action index → [(owner, leaks)], insertion order
    let mut groups: Vec<(i64, bool, Vec<(String, Vec<Value>)>)> = vec![];
    for l in leaked {
        let key = l.get("enemyKey").and_then(|x| x.as_str()).unwrap_or("");
        let rec = match crate::waves::enemy(d, key) { Some(r) => r, None => continue };
        let fly = crate::waves::is_fly_key(d, key);
        let token = l.get("isToken") == Some(&json!(true)) || rec.get("tokenOnly") == Some(&json!(true));
        let idx = host(fly, token);
        let gi = match groups.iter().position(|g| g.0 == idx) { Some(p) => p, None => { groups.push((idx, fly, vec![])); groups.len() - 1 } };
        let owner = l.get("sourcePlayerId").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let owners = &mut groups[gi].2;
        match owners.iter_mut().find(|o| o.0 == owner) { Some(o) => o.1.push(l.clone()), None => owners.push((owner, vec![l.clone()])) }
    }
    let mut spawns: Vec<Value> = vec![];
    for (idx, fly, owners) in groups {
        let a = if idx >= 0 { list.get(idx as usize) } else { None };
        let num = |v: Option<&Value>, dflt: f64| { let x = crate::jsv::to_number(v); if x.is_finite() { x } else { dflt } };
        let t0 = a.map(|a| crate::jsmath::max(0.0, num(a.get("time"), 0.0))).unwrap_or(3.0);
        let window = a.map(|a| crate::jsmath::max(1.0, a.get("count").and_then(|x| x.as_i64()).unwrap_or(1) as f64) * crate::jsmath::max(0.0, num(a.get("interval"), 0.0))).unwrap_or(40.0);
        let most = owners.iter().map(|o| o.1.len()).max().unwrap_or(1).max(1) as f64;
        let step = crate::jsmath::min(crate::jsmath::max(window / most, 0.05 * window), 5.0);
        let mut route_index = a.and_then(|a| a.get("routeIndex")).and_then(|x| x.as_i64()).unwrap_or_else(|| crate::teach::route_by_motion(&routes, fly, None));
        if route_index < 0 || route_index as usize >= routes.len() { route_index = 0; }
        for (k, (_, units)) in owners.iter().enumerate() {
            let start = t0 + k as f64 * 0.5;
            for (i, l) in units.iter().enumerate() {
                let key = l.get("enemyKey").and_then(|x| x.as_str()).unwrap_or("").to_string();
                let mods = l.get("mods").filter(|m| m.is_object()).cloned().unwrap_or_else(|| json!({ "slot": crate::teach::class_of(d, &key) }));
                let mut spec = Map::new();
                spec.insert("time".into(), jn(start + i as f64 * step)); spec.insert("enemyKey".into(), json!(key)); spec.insert("routeIndex".into(), json!(route_index));
                spec.insert("count".into(), json!(1)); spec.insert("interval".into(), json!(0)); spec.insert("mods".into(), mods);
                spec.insert("sourcePlayerId".into(), l.get("sourcePlayerId").cloned().unwrap_or(Value::Null));
                spec.insert("preview".into(), crate::teach::preview_info(d, &key, routes.get(route_index as usize), false, None));
                if idx >= 0 { spec.insert("actionIndex".into(), json!(idx)); }
                if let Some(b) = l.get("bounty").filter(|b| b.get("coins").and_then(|x| x.as_f64()).unwrap_or(0.0) > 0.0) {
                    spec.insert("bounty".into(), json!({ "coins": b["coins"], "ownerPlayerId": b.get("ownerPlayerId").cloned().unwrap_or_else(|| l.get("sourcePlayerId").cloned().unwrap_or(Value::Null)) }));
                }
                if l.get("tag").and_then(|x| x.as_str()) == Some("bounty") { spec.insert("tag".into(), json!("bounty")); }
                spawns.push(Value::Object(spec));
            }
        }
    }
    spawns.sort_by(|a, b| a["time"].as_f64().unwrap_or(0.0).partial_cmp(&b["time"].as_f64().unwrap_or(0.0)).unwrap_or(std::cmp::Ordering::Equal));
    (template_id, spawns, Value::Array(routes))
}

/// ps.battleInput({ side, colOffset, carry }) of seat i: the solo port's battle input with the seat's id, side and offset,
/// and each unit's 联防 carry state
fn seat_input(g: &Game, sim: &SimCtx, i: usize, side: &str, col_offset: i64, carry: Option<&Vec<(u64, Value)>>) -> Value {
    let board = g.board.clone();
    let mut input = crate::teach::battle_input(g, &sim.seat, &board, &g.bonds);
    let o = input.as_object_mut().unwrap();
    o.insert("playerId".into(), json!(pid(i))); o.insert("seat".into(), json!(i)); o.insert("side".into(), json!(side)); o.insert("colOffset".into(), json!(col_offset));
    if let (Some(cm), Some(units)) = (carry, o.get_mut("units").and_then(|x| x.as_array_mut())) {
        for u in units.iter_mut() {
            let uid = u.get("uid").and_then(|x| x.as_u64());
            if let Some(cs) = uid.and_then(|x| cm.iter().find(|c| c.0 == x)).map(|c| c.1.clone()) { u.as_object_mut().unwrap().insert("carryState".into(), cs); }
        }
    }
    input
}
/// contentInfo with the match's bands (every seat's strategy)
fn content_info(c: &Coop, i: usize, kind: &str) -> Value {
    let mut ci = crate::teach::content_info(&c.seats[i], kind);
    let bands: Vec<Value> = c.seats.iter().filter_map(|g| g.band_id.clone()).map(Value::String).collect();
    ci.as_object_mut().unwrap().insert("matchBands".into(), Value::Array(bands));
    ci
}
fn dp_flags(d: &Data, extra: &[(&str, Value)]) -> Value {
    let dp = d.config.get("dp").filter(|x| x.is_object());
    let dpn = |k: &str, dflt: f64| jn(crate::jsv::num_or(dp.and_then(|x| x.get(k)), dflt));
    let mut f = Map::new();
    f.insert("dpInit".into(), dpn("init", 10.0)); f.insert("dpPerSec".into(), dpn("perSec", 1.0)); f.insert("dpMax".into(), dpn("max", 99.0));
    for (k, v) in extra { f.insert((*k).into(), v.clone()); }
    Value::Object(f)
}

/// the seat's own normal field (Match._normalOpts + the live onBattleStart; seed n:<round>:<seat>)
fn run_normal_seat(g: &mut Game, sim: &SimCtx, i: usize) -> Value { run_normal_seat_s(g, sim, i, None) }
/// run_normal_seat with another battle seed root (crate::serve's co-op evaluation: derive_seed(root, n:<round>:<seat>); None =
/// the match's own)
fn run_normal_seat_s(g: &mut Game, sim: &SimCtx, i: usize, root: Option<u32>) -> Value {
    let wave = crate::teach::normal_wave(g.d, &g.setup, g.round);
    let mut spec = crate::teach::live_normal_opts(g, &sim.seat, &wave);
    let seed = derive_seed(root.unwrap_or(g.seed), &format!("n:{}:{}", g.round, i));
    spec["seed"] = json!(seed);
    let mut b = crate::sim::Battle::new(sim.data.clone(), &spec, seed, "n:ai_0");
    let (cap, mut t) = (cap_ticks(b.dt), 0usize);
    while !b.finished && t < cap { b.step(); t += 1; }
    if !b.finished { b.force_end("timeout"); }
    let pp = b.result.as_ref().and_then(|r| r.get("perPlayer")).and_then(|x| x.get("ai_0")).cloned().filter(|x| !x.is_null()).unwrap_or_else(crate::teach::empty_per_player);
    crate::teach::reconcile_command_chests(g, &pp);
    pp
}

/// startUnite → the 联防 field (uniteBattleOpts, _uniteOpts) run to its end; the field's result
fn run_unite(c: &mut Coop, sim: &SimCtx, plan: &UnitePlan, results: &[Option<Value>]) -> Value { run_unite_s(c, sim, plan, results, None) }
fn run_unite_s(c: &mut Coop, sim: &SimCtx, plan: &UnitePlan, results: &[Option<Value>], root: Option<u32>) -> Value {
    let d = c.seats[0].d;
    let round = c.seats[0].round;
    let limit = crate::teach::normal_wave(d, &c.seats[0].setup, round);
    let (template_id, spawns, routes) = build_unite_wave(d, &plan.leaked, plan.helpers.len());
    let n = plan.helpers.len();
    let mut players = vec![];
    for (k, &i) in plan.helpers.iter().enumerate() {
        let r = results[i].clone().unwrap_or(Value::Null);
        // the carry: operators { hpPct, sp } or { down: true }, summons { sp } (alive only)
        let summons: Vec<u64> = c.seats[i].board.v.iter().filter(|x| x.1.kind == Kind::Token).map(|x| x.1.uid as u64).collect();
        let mut carry: Vec<(u64, Value)> = vec![];
        for u in r.get("unitsEnd").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
            let uid = match u.get("uid").and_then(|x| x.as_u64()) { Some(x) => x, None => continue };
            let sp = u.get("sp").and_then(|x| x.as_f64()).filter(|x| x.is_finite()).map(|x| crate::jsmath::max(0.0, x)).unwrap_or(0.0);
            let alive = u.get("alive") == Some(&json!(true));
            if summons.contains(&uid) { if alive { carry.push((uid, json!({ "sp": jn(sp) }))); } continue; }
            if !alive { carry.push((uid, json!({ "down": true }))); continue; }
            let hp = u.get("hpPct").and_then(|x| x.as_f64()).filter(|x| x.is_finite()).map(|x| crate::jsmath::max(0.0, crate::jsmath::min(1.0, x))).unwrap_or(1.0);
            carry.push((uid, json!({ "hpPct": jn(hp), "sp": jn(sp) })));
        }
        let col = if n > 1 && k == 0 { 8 } else { 0 };
        c.take(i);
        let g = &mut c.seats[i];
        g.deploy_map_now();
        if g.legality_stale { g.recompute(); }
        let mut input = seat_input(g, sim, i, "L", col, Some(&carry));
        if let Some(tl) = r.get("tempLayerGains").filter(|x| x.as_object().map(|o| !o.is_empty()).unwrap_or(false)) { input.as_object_mut().unwrap().insert("tempLayers".into(), tl.clone()); }
        let mut ev = Ev { round: Some(round), battle_kind: Some("unite"), ..Default::default() };
        g.dispatch(Hook::BattleStart, &mut ev);
        let ci = content_info(c, i, "unite");
        input.as_object_mut().unwrap().insert("contentInfo".into(), ci);
        players.push(input);
    }
    let seed = derive_seed(root.unwrap_or(c.seats[0].seed), &format!("u:{}", round));
    let spec = json!({
        "seed": seed, "kind": "unite", "modeId": d.mode_id, "round": round, "stageId": c.seats[0].stage_id, "rect": { "r0": 9, "r1": 12, "c0": 0, "c1": 20 },
        "timeLimit": jn(limit.time_limit), "players": players, "spawns": crate::teach::sanitize_spawns(d, spawns, None), "routes": routes, "sharedBoss": null,
        "flags": dp_flags(d, &[("layerGainsEnabled", json!(false))]), "fieldId": "u", "enemyOverrides": limit.overrides, "waveId": template_id,
    });
    let mut b = crate::sim::Battle::new(sim.data.clone(), &spec, seed, "u");
    let (cap, mut t) = (cap_ticks(b.dt), 0usize);
    while !b.finished && t < cap { b.step(); t += 1; }
    if !b.finished { b.force_end("timeout"); }
    b.result.clone().unwrap_or(Value::Null)
}

/// uniteSurvivors(plan, result): per leaker, its leaks still standing (not the field's own runtime spawns), the unspawned,
/// the ones that could not re-enter
fn unite_survivors(plan: &UnitePlan, res: &Value) -> [f64; SEATS] {
    let mut out = count_unite_survivors(res);
    for &(i, n) in &plan.not_reentered { out[i] += n; }
    out
}

/// Count losses on the original seat, independently of which helper owned the tile.
/// The caller separately accounts for units rejected before the wave was built.
pub fn count_unite_survivors(res: &Value) -> [f64; SEATS] {
    let mut out = [0.0; SEATS];
    if let Some(pp) = res.get("perPlayer").and_then(|x| x.as_object()) {
        for p in pp.values() {
            for l in p.get("leaked").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                if !l.is_object() || l.get("counted") == Some(&json!(false)) || l.get("uniteRuntime") == Some(&json!(true)) { continue; }
                if let Some(i) = l.get("sourcePlayerId").and_then(|x| x.as_str()).and_then(seat_of) { out[i] += 1.0; }
            }
        }
    }
    for u in res.get("unspawned").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
        if let Some(i) = u.get("sourcePlayerId").and_then(|x| x.as_str()).and_then(seat_of) { out[i] += 1.0; }
    }
    out
}

/// finalAssault.js pairPlayers(alive, rng): seat order, shuffled when more than one, chunked in twos
pub fn pair_seats(alive: &[usize], seed: u32, salt: &str) -> Vec<Vec<usize>> {
    let mut s: Vec<usize> = alive.to_vec();
    s.sort();
    if s.len() > 1 { let mut rng = Rng::new(derive_seed(seed, salt)); rng.shuffle(&mut s); }
    s.chunks(2).map(|c| c.to_vec()).collect()
}

/// one boss round's outcome: the pool share depleted, victory, the team LP after
struct BossOut { victory: bool, share: f64,
    /// each seat's damage to the shared leader pool (perPlayer bossDamage) ÷ the pool's HP (0: a seat not in the fight)
    dmg: [f64; SEATS],
    /// the leader pool's HP (dmg × pool = the damage in HP)
    pool: f64,
    /// the kill: seconds of the in-game boss countdown when the pool emptied (ticks × field dt / combatTimeScale, as the solo time bonus)
    /// and the share of the countdown (levelTime[round], else overtimeAfterReal) still left then, 0 past it; None without a kill
    kill: Option<(f64, f64)> }

/// startFinalAssault(hidden) → the round's boss fields (one per pair, the pairs drawn at the round's start) on one shared leader
/// pool and the team LP (enemyLeak / lpLoss, the overtime drain from bossOvertimeAfterReal — a team with AI seats), stepped
/// in lockstep (FieldRunner) → _finishFinal for every seat → _syncTeamLp
fn run_boss_round(c: &mut Coop, sim: &SimCtx, pairs: &[Vec<usize>], hidden: bool, team_lp: &mut f64, lp_at_final: &[f64; SEATS]) -> BossOut {
    let d = c.seats[0].d;
    let round = c.seats[0].round;
    let kind = if hidden { "hidden" } else { "boss" };
    let bid = if hidden { c.seats[0].setup.hidden_boss_id.clone() } else { c.seats[0].boss_id.clone() }.unwrap_or_default();
    let br = sim.data.raw["game"]["bossRules"].clone();
    // the remake scales the shared pool by the seats still alive (poolHpN[n − 1]); SH_COOP_BOSS4=1 (training, 2026-12-16)
    // keeps the four-player pool whoever is left, so a seat that dies costs the team a harder fight
    let n_alive = if boss4_on() { 4 } else { c.alive().len().clamp(1, 4) };
    let max_hp = br.get("poolHpN").and_then(|m| m.get(&bid)).and_then(|a| a.get(n_alive - 1)).and_then(|x| x.as_f64())
        .unwrap_or_else(|| panic!("联合模拟: bossRules.poolHpN[{}] missing — run with SH_BOSSRULES=data/bossrules_{}.json", bid, d.mode_id));
    // SH_REAL_FIXES=poolextra: the real start pool, one single pool's 1 % above n × single (2026-12-18)
    let max_hp = br["poolHp"].get(&bid).and_then(|x| x.as_f64()).and_then(|s| crate::realfix::pool_extra(s, n_alive)).unwrap_or(max_hp);
    let max_hp = crate::jsmath::max(1.0, max_hp);
    let mut fields: Vec<(crate::sim::Battle, Vec<usize>)> = vec![];
    let team = Rc::new(std::cell::Cell::new(*team_lp));
    let loss = { let team = team.clone(); Rc::new(move |n: f64| { if team.get().is_nan() || !n.is_finite() || !(n > 0.0) { return; } team.set(crate::jsmath::max(0.0, team.get() - n)); }) };
    for (fi, g) in pairs.iter().enumerate() {
        let solo = g.len() == 1;
        let wave = crate::teach::boss_wave_solo(d, &c.seats[g[0]].setup, round, &bid, solo);
        let mut spawns: Vec<Value> = if solo { crate::teach::boss_field_spawns(d, round, &wave, &c.seats[g[0]].bounties, &pid(g[0])) } else { wave.spawns.clone() };
        if !solo { for (j, &i) in g.iter().enumerate() { spawns.extend(crate::teach::bounty_spawns(d, round, &wave, &c.seats[i].bounties, &pid(i), Some(if j == 0 { "L" } else { "R" }))); } }
        let mut inputs = vec![];
        for (j, &i) in g.iter().enumerate() {
            c.take(i);
            let gm = &mut c.seats[i];
            gm.deploy_map_now();
            if gm.legality_stale { gm.recompute(); }
            let mut input = seat_input(gm, sim, i, if j == 0 { "L" } else { "R" }, if j == 0 { 0 } else { 8 }, None);
            input.as_object_mut().unwrap().insert("lpForBoss".into(), jn(*team_lp));
            let mut ev = Ev { round: Some(round), battle_kind: Some(kind), ..Default::default() };
            gm.dispatch(Hook::BattleStart, &mut ev);
            let ci = content_info(c, i, kind);
            input.as_object_mut().unwrap().insert("contentInfo".into(), ci);
            inputs.push(input);
        }
        let fid = format!("b{}", fi + 1);
        let seed = derive_seed(c.seats[0].seed, &format!("{}:{}", fid, round));
        let spec = json!({
            "fieldId": fid, "kind": kind, "seed": seed, "modeId": d.mode_id, "round": round, "stageId": c.seats[0].stage_id, "rect": { "r0": 0, "r1": 5, "c0": 0, "c1": 20 },
            "timeLimit": null, "players": inputs, "spawns": crate::teach::sanitize_spawns(d, spawns, None), "routes": wave.routes,
            "flags": dp_flags(d, &[("layerGainsEnabled", json!(d.boss_layer_gains_enabled())), ("enemyScale", crate::teach::boss_flag_scale(d, &br, round))]),
            "enemyOverrides": wave.overrides, "waveId": wave.template_id, "bossId": bid, "boss": { "poolHp": jn(max_hp), "poolMax": jn(max_hp) },
        });
        let mut b = crate::sim::Battle::with_pool(sim.data.clone(), &spec, seed, &fid, Some(crate::sim::boss::BossPool::shared(max_hp)));
        { let l = loss.clone(); b.on("enemyLeak", Rc::new(move |bt: &mut crate::sim::Battle, cx: &mut crate::sim::hooks::Ctx| { if let Some(e) = cx.enemy { let r = bt.units[e].lpr; l(if r.is_finite() && r >= 0.0 { r } else { 1.0 }); } }), -1000.0, crate::sim::hooks::Owner::Tag("match".into()), false); }
        { let l = loss.clone(); b.on("lpLoss", Rc::new(move |_bt: &mut crate::sim::Battle, cx: &mut crate::sim::hooks::Ctx| l(cx.amount)), -1000.0, crate::sim::hooks::Owner::Tag("match".into()), false); }
        fields.push((b, g.clone()));
    }
    // the shared pool: each field holds a copy that is set to the pool before it steps and read back after
    let set_hp = |b: &mut crate::sim::Battle, v: f64| { if let Some(crate::sim::boss::BossPool::Shared { hp, .. }) = b.shared_boss.as_mut() { *hp = v; } };
    let get_hp = |b: &crate::sim::Battle| b.shared_boss.as_ref().map(|p| p.hp()).unwrap_or(0.0);
    let mut pool = max_hp;
    let start_real = br["overtimeAfterReal"].as_f64().unwrap();
    let (scale, drain) = (br["timeScale"].as_f64().unwrap(), br["overtimeDrainReal"].as_f64().unwrap());
    let dt = fields.first().map(|(b, _)| b.dt).unwrap_or(crate::sim::TICK);
    debug_assert!(fields.iter().all(|(b, _)| b.dt == dt));
    let (cap, mut ticks, mut applied) = (cap_ticks(dt), 0usize, 0.0f64);
    let mut kill_tick: Option<usize> = None;
    while ticks < cap {
        ticks += 1;
        for (b, _) in fields.iter_mut() { if !b.finished { set_hp(b, pool); b.step(); pool = get_hp(b); } }
        if pool <= 0.0 && kill_tick.is_none() { kill_tick = Some(ticks); }
        let over = ticks as f64 * dt / scale - start_real;
        let due = if over >= 1.0 { over.floor() * drain } else { 0.0 };
        if due > applied { let dd = due - applied; applied = due; loss(dd); }
        if team.get() <= 0.0 && pool > 0.0 { for (b, _) in fields.iter_mut() { if !b.finished { b.force_end("forced"); } } break; }
        if fields.iter().all(|(b, _)| b.finished) { break; }
    }
    for (b, _) in fields.iter_mut() { if !b.finished { set_hp(b, pool); b.force_end("timeout"); } }
    *team_lp = team.get();
    let victory = pool <= 0.0;
    let mut dmg = [0.0f64; SEATS];
    for (b, g) in fields.iter() {
        for &i in g {
            let pp = b.result.as_ref().and_then(|r| r.get("perPlayer")).and_then(|x| x.get(pid(i))).cloned().unwrap_or(Value::Null);
            let bd = pp.get("bossDamage").and_then(|x| x.as_f64()).unwrap_or(0.0);
            dmg[i] = if bd.is_finite() { crate::jsmath::max(0.0, bd) / max_hp } else { 0.0 };
            c.take(i);
            crate::teach::finish_final_seat(&mut c.seats[i], victory, &pp);
        }
    }
    sync_team_lp(c, *team_lp, lp_at_final);
    let lt = br["levelTime"].get(round.to_string()).and_then(|x| x.as_f64()).filter(|x| *x != 0.0 && !x.is_nan()).unwrap_or(start_real);
    let kill = kill_tick.filter(|_| victory).map(|t| { let sec = t as f64 * dt / scale; (crate::jsmath::fixed_num(sec, 2), crate::jsmath::fixed_num(crate::jsmath::max(0.0, 1.0 - sec / lt), 4)) });
    BossOut { victory, share: crate::jsmath::max(0.0, crate::jsmath::min(1.0, 1.0 - pool / max_hp)), dmg, pool: max_hp, kill }
}

/// _syncTeamLp: the team LP shown per seat in proportion to each seat's LP at the Final Assault (largest remainders, ties by
/// seat)
fn sync_team_lp(c: &mut Coop, team_lp: f64, at: &[f64; SEATS]) {
    let alive = c.alive();
    if alive.is_empty() { return; }
    let total = crate::jsmath::max(0.0, crate::jsmath::round(team_lp));
    let base: f64 = alive.iter().map(|&i| crate::jsmath::max(0.0, at[i])).sum();
    let mut rows: Vec<(usize, f64, f64)> = alive.iter().map(|&i| {
        let v = if base > 0.0 { total * crate::jsmath::max(0.0, at[i]) / base } else { total / alive.len() as f64 };
        let n = (v + 1e-9).floor(); (i, n, v - n)
    }).collect();
    let mut left = total - rows.iter().map(|x| x.1).sum::<f64>();
    let mut ord: Vec<usize> = (0..rows.len()).collect();
    ord.sort_by(|&a, &b| rows[b].2.partial_cmp(&rows[a].2).unwrap_or(std::cmp::Ordering::Equal).then(rows[a].0.cmp(&rows[b].0)));
    for k in ord { if left <= 0.0 { break; } rows[k].1 += 1.0; left -= 1.0; }
    for (i, n, _) in rows { c.seats[i].lp = n; }
}

fn active_layers(g: &Game) -> f64 { g.bonds.iter().flatten().filter(|s| s.active).map(|s| s.layers).sum() }

/// one seat's state through an interleaved prep (env.rs run_game_cap's PREP loop locals)
#[derive(Default)]
struct PrepSt { steps_n: usize, fails: usize, froze: bool, fielded: Vec<u32>, benched: Vec<u32>, linked: Vec<u32>, done: bool }

/// SH_COOP_PREPSEQ=1: real.coop.prepSeq, per round the seats in the order their prep decisions were made ([round, "0213…"])
fn boss4_on() -> bool { static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *C.get_or_init(|| std::env::var("SH_COOP_BOSS4").map(|v| v == "1").unwrap_or(false)) }
fn prep_seq_on() -> bool { static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *C.get_or_init(|| std::env::var("SH_COOP_PREPSEQ").map(|v| v == "1").unwrap_or(false)) }

/// the interleaved prep (2026-12-16): cycles in which every seat not yet finished makes one decision, the seats' order shuffled
/// every cycle on the round's own stream (derive_seed(seed, "prep-order:<round>"), none of the match streams), so a buy is in the
/// shared pool before the next seat's next decision, as with players acting at once. `step(i)` makes seat i's next decision and
/// returns true when the seat is finished for this prep. → the seats in the order they stepped.
pub fn interleave_prep(alive: &[usize], seed: u32, round: i64, mut step: impl FnMut(usize) -> bool) -> Vec<usize> {
    let mut rng = Rng::new(derive_seed(seed, &format!("prep-order:{}", round)));
    let mut live: Vec<usize> = alive.to_vec();
    let mut seq = vec![];
    while !live.is_empty() {
        let mut order = live.clone();
        rng.shuffle(&mut order);
        for i in order { seq.push(i); if step(i) { live.retain(|&x| x != i); } }
    }
    seq
}

/// the start of a seat's prep (the policy's state for it)
fn prep_begin(g: &mut Game, sh: &Shared, sr: &mut SeatRun, r: i64) {
    sr.st = St::default();
    sr.last = Some(g.score_lineup(&sh.tabs, &sh.score, enemies_now(g)));
    if g.alive { sr.lp_real.push(vec![json!(r), jn(g.lp)]); }
}

/// one decision of a seat's prep (one candidate chosen and applied); sets ps.done at End, at 160 decisions or after 13 failures
fn prep_step(g: &mut Game, sh: &Shared, cfg: &Cfg, sr: &mut SeatRun, ps: &mut PrepSt, bans_on: bool, diy_obs: bool, obs_dim: usize) {
    if ps.done || ps.steps_n >= 160 { ps.done = true; return; }
    let phase = if !g.offers.is_empty() && !(crate::econ::cands::offer_wait() && g.offer_blocked()) { "offer" } else { "econ" };
    let ctx = g.cctx(&sh.tabs);
    let cands: Vec<Cand> = if phase == "offer" { g.enumerate_offer(&sh.tabs, &ctx) } else { g.enumerate_econ(&sh.tabs, &sh.gains, &ctx, &EnumExtra { froze: ps.froze, fielded: &ps.fielded, benched: &ps.benched, linked: &ps.linked }) };
    let k = decide(g, sh, cfg, &ctx, phase, &cands, &mut sr.ec, &sr.st, sr.last.as_ref(), bans_on, diy_obs, None, obs_dim, &mut sr.fwd, &mut sr.rs, &mut sr.steps, sr.phi, &mut sr.tr, &mut sr.dec_n, None);
    let act = cands[k].act.clone();
    ps.steps_n += 1; sr.st.steps += 1;
    if act == Act::End { ps.done = true; return; }
    let ok = g.apply_cand(&act);
    if act == Act::SkipOffer || (!ok && phase == "offer") { if !g.offers.is_empty() { g.offers.remove(0); } }
    if ok {
        match act { Act::Freeze => ps.froze = true, Act::Field(u) => ps.fielded.push(u), Act::Bench(u) => ps.benched.push(u), Act::Link(s, _) => ps.linked.push(s),
            Act::Refresh => sr.st.refreshes += 1, Act::Buy(_) => sr.st.buys += 1, Act::Sell(_) => sr.st.sells += 1, _ => {} }
        if matches!(act, Act::Field(_) | Act::Bench(_) | Act::Sell(_) | Act::Equip(..) | Act::Buy(_) | Act::Offer(_)) { sr.last = Some(g.score_lineup(&sh.tabs, &sh.score, enemies_now(g))); }
    } else { ps.fails += 1; if ps.fails > 12 { ps.done = true; return; } }
    if ps.steps_n >= 160 { ps.done = true; }
}

/// the end of a seat's prep after its decisions: layoutOnly (the built-in layout), the layout tools, the temp row, autosell, the
/// round's records (env.rs run_game_cap)
fn prep_finish(g: &mut Game, sh: &Shared, cfg: &Cfg, sr: &mut SeatRun, r: i64) {
    // layoutOnly (the built-in layout)
    let chosen: Vec<Piece> = g.board.v.iter().filter(|x| x.1.kind == Kind::Chess).map(|x| x.1.clone()).collect();
    if !chosen.is_empty() {
        let plan = g.plan_layout(&chosen);
        let tokens: Vec<u32> = g.board.v.iter().filter(|x| x.1.kind == Kind::Token).map(|x| x.1.uid).collect();
        for t in tokens { if let Some(i) = g.hand.iter().position(|x| x.is_none()) { let _ = g.move_to_hand(t, i); } }
        for _pass in 0..3 {
            let mut moved = false;
            for p in &chosen {
                let (k, dir) = match plan.iter().find(|x| x.0 == p.uid) { Some(x) => (x.1, x.2), None => continue };
                let loc = match g.find(p.uid) { Some(l) => l, None => continue };
                let cur_dir = g.piece(p.uid).unwrap().dir.unwrap_or(Dir::Right);
                if loc == Loc::Board(k) && cur_dir == dir { continue; }
                if g.move_to_board(p.uid, k.0, k.1, dir).is_ok() && loc != Loc::Board(k) { moved = true; }
            }
            if !moved { break; }
        }
        for p in &chosen { if let Some(l) = g.find(p.uid) { if !matches!(l, Loc::Board(_)) && g.deploy_count() < g.deploy_cap() { g.apply_cand(&Act::Field(p.uid)); } } }
        g.auto_links(&sh.gains);
        g.place_links(&sh.gains);
    }
    if cfg.no_hunt { g.bot_fa_hunt = Some(r); }
    g.bot_resolve_temp();
    // the layout tools of the solo env, per seat: the scorer picker (ECON_PICK) or the placement generator (ECON_GEN / ECON_GEN_RS),
    // every round with ECON_REAL_PICK=all, else the boss rounds. They place the seat's own board as solo (a pair field mirrors the
    // right seat's board in the sim); the 联防 field is not part of their objective.
    if let Some(pc) = cfg.pick.as_ref() {
        if pc.all || g.wave.is_none() {
            match crate::teach::pick_noeval(g, &mut sr.trnd, pc) {
                Ok(Some(p)) => { let ok = if p.changed { crate::teach::apply_plan(g, &crate::teach::plan_out(&p.pick), 4) } else { false }; sr.picks.push(json!([r, if p.changed { 1 } else { 0 }, if ok { 1 } else { 0 }])); }
                Ok(None) => {}
                Err(e) => sr.picks.push(json!([r, -1, 0, 0, e.chars().take(200).collect::<String>()])),
            }
        }
    }
    if let Some(gc) = cfg.gen.as_ref() {
        if gc.all || g.wave.is_none() {
            match crate::teach::gen_pick_or_search(g, gc) {
                Ok(Some(rec)) => sr.picks.push(rec),
                Ok(None) => {}
                Err(e) => sr.picks.push(json!([r, -1, 0, 0, e.chars().take(200).collect::<String>()])),
            }
        }
    }
    if g.hand.iter().all(|x| x.is_some()) {
        if !no_autosell() { if g.sell_weakest_hand(true, false) && !sr.auto_sold.contains(&r) { sr.auto_sold.push(r); } }
        else if !sr.hand_full.contains(&r) { sr.hand_full.push(r); }
    }
    if let Some(last) = sr.lp_real.last_mut() { if last[0] == json!(r) { last.extend([json!(g.shop.level), json!(g.deploy_count()), json!(g.deploy_cap())]); } }
    let sc = g.score_lineup(&sh.tabs, &sh.score, enemies_now(g));
    sr.scores.push((r, sc.total, sc.dmg, sc.surv, sc.pen));
    sr.phi = cfg.phi * sc.total;
}

/// a 联合模拟 match: four GameOut, one per seat (seat order), each with the team's outcome in `real` (R = ECON_REAL_SCALE ×
/// (FA + HC), the same for every seat: the team wins or loses together) and the seat's own leader damage (real.coop.hcDmg /
/// faDmg: its perPlayer bossDamage ÷ the pool HP of the Hidden Core / Final Assault; the training reward, real_reward.py).
/// Each seat decides with its band's net (ECON_COOP_NETS) and sees its teammates as of the last snapshot (crate::econ::team):
/// the match start (after BAND_DRAFT), every round's start (after onRoundStart + recompute) and end (after SETTLE / a boss
/// round). The round-start snapshot follows the previous round-end one before any decision, so it is the one the seats read.
/// real.coop.hcDmgAll / faDmgAll: the four seats' hcDmg / faDmg in seat order (every seat's record; the reward's relative part).
pub fn run_coop(sh: &Shared, cfg: &Cfg, seed: u32) -> Vec<GameOut> { run_coop_ex(sh, cfg, seed, None, None) }
/// run_coop as rotation `rot` (0–3) of a duplicate deal (ECON_COOP_DUP: sh_env's game index g → seed0 + g / 4, rotation g % 4): the
/// seats ask for dup_bands(rot) at BAND_DRAFT; None = run_coop
pub fn run_coop_dup(sh: &Shared, cfg: &Cfg, seed: u32, rot: Option<usize>) -> Vec<GameOut> { run_coop_ex(sh, cfg, seed, None, rot) }
/// run_coop with the placement generator's capture (crate::serve coop_states): one CapRound per normal round after its 联防.
/// The capture only clones; the match is the same with or without it.
pub fn run_coop_cap<'d>(sh: &'d Shared, cfg: &Cfg, seed: u32, capture: Option<CapFn<'_, 'd>>) -> Vec<GameOut> { run_coop_ex(sh, cfg, seed, capture, None) }
#[allow(unused_assignments)]
fn run_coop_ex<'d>(sh: &'d Shared, cfg: &Cfg, seed: u32, mut capture: Option<CapFn<'_, 'd>>, dup: Option<usize>) -> Vec<GameOut> {
    let d = &sh.d;
    let _view = crate::diy::ViewGuard::new();
    let _blend = crate::teach::BlendGuard::new(seed);
    let sim = crate::env::sim_ctx();
    let mut c = Coop::new(d, seed);
    c.set_all(|g| g.real_battles = true);
    let base = c.seats[0].obs_base_size(); let ext = Game::extra_size(&sh.tabs); let ban = Game::ban_size(&sh.tabs);
    let pol = sh.policy.as_ref();
    let diy_obs = pol.map(|p| p.in_dim == base + ext + ban + crate::diy::DIY_OBS).unwrap_or(sh.attn.is_some() && cfg.diy);
    let bans_on = pol.map(|p| p.in_dim == base + ext + ban || diy_obs).unwrap_or(sh.attn.is_some());
    let obs_dim = base + ext + if bans_on { ban } else { 0 } + if diy_obs { crate::diy::DIY_OBS } else { 0 };
    let rs0 = { let prod = seed as f64 * 2654435761.0; let a = crate::jsmath::to_u32(prod); let b = (cfg.salt as i64 as i32 as u32).wrapping_mul(0x9e37_79b1); a ^ b };
    let mut runs: Vec<SeatRun> = (0..SEATS).map(|i| SeatRun { ec: c.seats[i].enc_cache(), fwd: Fwd::new(), rs: DoubleLcg { s: rs0 ^ (i as u32).wrapping_mul(0x85eb_ca6b) },
        steps: vec![], st: St::default(), last: None, phi: 0.0, tr: vec![], dec_n: 0, scores: vec![], lp_real: vec![], fa_lp: None, hand_full: vec![], auto_sold: vec![], diy_out: None, unite: vec![],
        picks: vec![], trnd: crate::teach::TeachRng::new(seed ^ (i as u32).wrapping_mul(0x9e37_79b9)) }).collect();
    // ---- INFO_CHECK (co-op: no core-group choice) / BAND_DRAFT
    c.set_all(|g| g.phase = Phase::InfoCheck);
    c.set_all(|g| g.phase = Phase::BandDraft);
    let dup_b = dup.map(dup_bands);
    let draft = band_draft(&mut c, dup_b.as_deref());
    // the seats' nets (ECON_COOP_NETS: each band its own; the main net otherwise; ECON_COOP_POOL: a seat may play an earlier net of
    // its band instead) and the teammate snapshots (crate::econ::team): the match start, then every round's start and end
    Acting::clear();
    coop_nets_refresh();
    if !coop_net_bands().is_empty() && sh.attn.is_none() { panic!("ECON_COOP_NETS needs an attention net as the main net"); }
    if !coop_pool().is_empty() && sh.attn.is_none() { panic!("ECON_COOP_POOL needs an attention net as the main net"); }
    let pool_ix: [Option<usize>; SEATS] = std::array::from_fn(|i| {
        let pool = c.seats[i].band_id.as_deref().and_then(|b| coop_pool().iter().find(|x| x.0 == b)).map(|x| x.1.len()).unwrap_or(0);
        pool_pick(seed, i, dup, pool, pool_p())
    });
    let nets: [Option<std::sync::Arc<crate::econ::attn::AttnNet>>; SEATS] = std::array::from_fn(|i| match pool_ix[i] {
        Some(k) => c.seats[i].band_id.as_deref().and_then(|b| coop_pool().iter().find(|x| x.0 == b)).map(|x| x.1[k].clone()),
        None => c.seats[i].band_id.as_deref().and_then(coop_net),
    });
    // each seat's random-action probability: a pool seat ECON_COOP_POOL_EPS, a current-net seat its band's ECON_COOP_BAND_EPS
    let eps: [f64; SEATS] = std::array::from_fn(|i| if pool_ix[i].is_some() && nets[i].is_some() { pool_eps() } else { band_eps(c.seats[i].band_id.as_deref()) });
    let snap_all = |c: &Coop| -> Vec<SeatSnap> { c.seats.iter().map(|g| team::snap(g, &sh.tabs)).collect() };
    let mut snaps = snap_all(&c);
    c.set_all(|g| g.phase = Phase::CustomCheck);
    // ---- CUSTOM_CHECK (选择自编, ECON_DIY): each seat's bring, in seat order
    if cfg.diy {
        let tab = sh.diy.expect("ECON_DIY=1 without the 自选 table");
        for i in 0..SEATS {
            c.take(i);
            let _act = Acting::new(i, &nets, &snaps, &eps);
            let g = &mut c.seats[i]; let sr = &mut runs[i];
            let mut bst = crate::diy::BringSt { tier: 5, picks: vec![], used_owned: vec![], off: g.diy_off(), tab };
            let mut nsteps: Vec<usize> = vec![];
            for tier in crate::diy::DIY_TIERS {
                if !crate::diy::tier_on(tier) { continue; }
                bst.tier = tier;
                loop {
                    let cands = g.diy_candidates(&sh.tabs, &bst);
                    if cands.len() == 1 { break; }
                    let ctx = g.cctx(&sh.tabs);
                    let k = decide(g, sh, cfg, &ctx, "diy", &cands, &mut sr.ec, &sr.st, None, bans_on, diy_obs, Some(&bst), obs_dim, &mut sr.fwd, &mut sr.rs, &mut sr.steps, sr.phi, &mut sr.tr, &mut sr.dec_n, None);
                    nsteps.push(cands.len());
                    let (ti, ci) = match cands[k].act { Act::Diy(ti, ci) => (ti, ci), _ => break };
                    let si = bst.picks.iter().filter(|p| p.tier == tier).count();
                    let t = &tab.tiers[ti];
                    let base_c = t.slots[si];
                    bst.picks.push(crate::diy::DiyPick { base: base_c, golden: d.ch_raw(base_c).golden.unwrap(), tier, ti, ci, si });
                    if !t.cands[ci].proto { bst.used_owned.push(t.cands[ci].char_id.clone()); }
                }
            }
            let picks = g.diy_apply(&bst);
            sr.diy_out = Some((picks, nsteps));
        }
    }
    c.set_all(|g| g.phase = Phase::BattleCheck);
    let last_round = d.hidden_round().unwrap_or(d.boss_round()).max(d.boss_round());
    let mut team_lp = 0.0f64;
    let mut lp_at_final = [0.0f64; SEATS];
    let (mut fa, mut hc): (Option<BossOut>, Option<BossOut>) = (None, None);
    let mut outcome: Option<(bool, bool, bool)> = None; // (victory, hiddenReached, hiddenCleared)
    let mut pairs_log: Vec<Value> = vec![];
    let (mut unite_n, mut lp_saved) = (0i64, [0.0f64; SEATS]);   // 联防 fields this match, the LP 联防 saved each seat
    let mut prep_seq: Vec<Value> = vec![];
    for r in 1..=last_round {
        let alive = c.alive();
        if alive.is_empty() { outcome = Some((false, false, false)); break; }
        // ---- ROUND_START: the round's wave (boss rounds: the pairs and their templates), every seat's startRound, then every
        // seat's onRoundStart, then recompute
        c.set_all(|g| { g.phase = Phase::RoundStart; g.round = r; g.wave = None; g.boss_wave = None; });
        let boss_round = r == d.boss_round() || Some(r) == d.hidden_round();
        let mut pairs: Vec<Vec<usize>> = vec![];
        if boss_round {
            let hidden = r != d.boss_round();
            let salt = if hidden { format!("boss-pairs:{}", r) } else { "boss-pairs".to_string() };
            pairs = pair_seats(&alive, seed, &salt);
            pairs_log.push(json!([r, pairs]));
            let bid = if hidden { c.seats[0].setup.hidden_boss_id.clone() } else { c.seats[0].boss_id.clone() }.unwrap_or_default();
            for gr in &pairs { for &i in gr { let w = crate::waves::build_boss_wave(d, &c.seats[i].setup, r, &bid, gr.len() == 1); c.seats[i].boss_wave = Some(w); } }
        } else {
            for &i in &alive { let w = crate::waves::build_normal_wave(d, &c.seats[i].setup, r); c.seats[i].wave = Some(w); }
        }
        for &i in &alive { c.take(i).ps_start_round(r); }
        for &i in &alive { let g = c.take(i); let mut ev = Ev { round: Some(r), ..Default::default() }; g.dispatch(Hook::RoundStart, &mut ev); }
        for &i in &alive { c.take(i).recompute(); }
        snaps = snap_all(&c);
        // ---- SP_DRAFT: the mode's cards, drawn once; the order shuffled on the draft stream; a taken card is gone
        if d.sp_rounds().contains(&r) {
            let first = alive[0];
            if let Some((_family, cards)) = crate::choices::generate_draft(c.take(first), r) {
                c.set_all(|g| g.phase = Phase::SpDraft);
                let mut order = alive.clone();
                c.take(first).rng_draft.shuffle(&mut order);
                let mut taken: Vec<usize> = vec![];
                for &i in &order {
                    c.take(i);
                    let _act = Acting::new(i, &nets, &snaps, &eps);
                    let g = &mut c.seats[i]; let sr = &mut runs[i];
                    let available: Vec<usize> = cards.iter().filter(|cd| !taken.contains(&(cd["idx"].as_u64().unwrap() as usize)))
                        .filter(|cd| cd.get("kind").and_then(|x| x.as_str()) != Some("item") || cd.get("id").and_then(|x| x.as_str()).and_then(|s| d.iid(s)).map(|it| g.item_can_gain(it)).unwrap_or(false))
                        .map(|cd| cd["idx"].as_u64().unwrap() as usize).collect();
                    if available.is_empty() { continue; }
                    let ctx = g.cctx(&sh.tabs);
                    let kill = |gg: &mut Game, k: &Value| gg.bounty_kill_chance(k);
                    let cands = g.enumerate_cards(&sh.tabs, &cards, &available, &kill);
                    let pick = if cands.is_empty() { available[0] } else {
                        let a = decide(g, sh, cfg, &ctx, "card", &cands, &mut sr.ec, &sr.st, sr.last.as_ref(), bans_on, diy_obs, None, obs_dim, &mut sr.fwd, &mut sr.rs, &mut sr.steps, sr.phi, &mut sr.tr, &mut sr.dec_n, None);
                        match cands[a].act { Act::Card(k) => k, _ => available[0] }
                    };
                    taken.push(pick);
                    let card = cards[pick].clone();
                    g.apply_card(&card);
                }
            }
        }
        // ---- PREP: every seat's prep start, then each seat's steps in seat order, then every seat's prep end
        for &i in &alive {
            let g = c.take(i);
            g.phase = Phase::Prep; g.ready = false;
            g.begin_command_prep();
            g.check_item_merges(true);
            g.recompute();
            let mut ev = Ev { round: Some(r), ..Default::default() };
            g.dispatch(Hook::PrepStart, &mut ev);
            g.temp_layers = None;
            g.recompute();
        }
        // the seats' decisions interleaved one at a time (interleave_prep); the shared state, the seat's net and its teammates (the
        // round-start snapshot: the others' moves in this prep are not in it) are handed over before every single decision
        for &i in &alive { let g = c.take(i); prep_begin(g, sh, &mut runs[i], r); }
        let mut pst: Vec<PrepSt> = (0..SEATS).map(|_| PrepSt::default()).collect();
        let seq = interleave_prep(&alive, seed, r, |i| {
            c.take(i);
            let _act = Acting::new(i, &nets, &snaps, &eps);
            prep_step(&mut c.seats[i], sh, cfg, &mut runs[i], &mut pst[i], bans_on, diy_obs, obs_dim);
            pst[i].done
        });
        if prep_seq_on() { prep_seq.push(json!([r, seq.iter().map(|i| char::from(b'0' + *i as u8)).collect::<String>()])); }
        for &i in &alive { c.take(i); prep_finish(&mut c.seats[i], sh, cfg, &mut runs[i], r); }
        if r == d.boss_round() { for &i in &alive { runs[i].fa_lp = Some(c.seats[i].lp); } }
        // the capture (normal rounds): every seat just before its prep end, with the shared match state as it holds it then
        let cap_on = capture.is_some() && !boss_round;
        let mut cap_prep: Vec<Option<Game<'d>>> = (0..SEATS).map(|_| None).collect();
        for &i in &alive {
            let g = c.take(i);
            if cap_on { cap_prep[i] = Some(cap_clone(g)); }
            let _ = g.set_ready(true);
            g.resolve_stash();
            let mut ev = Ev { round: Some(r), ..Default::default() };
            g.dispatch(Hook::PrepEnd, &mut ev);
            g.ps_end_prep();
        }
        for &i in &alive { if let Some(last) = runs[i].lp_real.last_mut() { if last[0] == json!(r) && last.len() == 5 { last.push(jn(active_layers(&c.seats[i]))); } } }
        if boss_round {
            // ---- FINAL_ASSAULT / HIDDEN_CORE
            let hidden = r != d.boss_round();
            if !hidden {
                let sum: f64 = alive.iter().map(|&i| active_layers(&c.seats[i])).sum();
                c.set_all(|g| g.hidden_layer_sum = sum);
                team_lp = alive.iter().map(|&i| crate::jsmath::max(0.0, c.seats[i].lp)).sum();
                for i in 0..SEATS { lp_at_final[i] = if c.seats[i].alive { crate::jsmath::max(0.0, c.seats[i].lp) } else { 0.0 }; }
            }
            c.set_all(|g| g.phase = if hidden { Phase::HiddenCore } else { Phase::FinalAssault });
            let out = run_boss_round(&mut c, &sim, &pairs, hidden, &mut team_lp, &lp_at_final);
            snaps = snap_all(&c);
            let victory = out.victory;
            if hidden { hc = Some(out); outcome = Some((true, true, victory)); break; }
            fa = Some(out);
            let br = &sim.data.raw["game"]["bossRules"];
            let hcr = &br["hiddenCore"];
            let diff = br["difficulty"].as_str().unwrap_or("");
            let ok_diff = hcr["difficulties"].as_array().map(|a| a.iter().any(|x| x.as_str() == Some(diff))).unwrap_or(false);
            let eligible = victory && c.seats[0].setup.hidden_boss_id.is_some() && d.hidden_round().is_some() && ok_diff
                && c.seats[0].hidden_layer_sum > hcr["multi"].as_f64().unwrap() && team_lp > hcr["minTeamLpExclusive"].as_f64().unwrap();
            if !eligible { outcome = Some((victory, false, false)); break; }
            continue;
        }
        // ---- COMBAT: each seat's own field
        c.set_all(|g| g.phase = Phase::Combat);
        let mut results: Vec<Option<Value>> = vec![None; SEATS];
        let mut cap_sh: Vec<Option<SharedSt>> = vec![None; SEATS];
        for &i in &alive { c.take(i); if cap_on { cap_sh[i] = Some(SharedSt::of(&c.seats[i])); } results[i] = Some(run_normal_seat(&mut c.seats[i], &sim, i)); }
        let cap_post: Option<(Vec<Game<'d>>, usize)> = if cap_on { Some((c.seats.iter().map(cap_clone).collect(), c.holder)) } else { None };
        // ---- 联防
        let plan = plan_unite(&c, &results);
        let unite = plan.as_ref().map(|p| { c.set_all(|g| g.phase = Phase::Combat); run_unite(&mut c, &sim, p, &results) });
        let surv = match (&plan, &unite) { (Some(p), Some(u)) if !u.is_null() => Some(unite_survivors(p, u)), _ => None };
        if let (Some(cb), Some((post, holder))) = (capture.as_mut(), cap_post) {
            let o = unite_outcome(d, &results, plan.as_ref(), surv.as_ref());
            cb(CapRound { round: r, seed, prep: cap_prep, combat_sh: cap_sh, post, holder, results: results.clone(), alive: alive.clone(), actual: o });
        }
        if let (Some(p), Some(u)) = (&plan, &unite) {
            for &i in &alive { runs[i].unite.push(json!({ "r": r, "helpers": p.helpers, "leakers": p.leakers, "sent": p.leaked.len(),
                "through": surv.map(|s| p.leakers.iter().map(|&k| s[k]).sum::<f64>()), "helper": p.helpers.contains(&i), "leaker": p.leakers.contains(&i),
                "killed": u.get("perPlayer").and_then(|x| x.get(pid(i))).and_then(|x| x.get("killed")).cloned().unwrap_or(Value::Null) })); }
        }
        // ---- SETTLE
        c.set_all(|g| g.phase = Phase::Settle);
        if plan.is_some() && surv.is_some() { unite_n += 1; }
        for &i in &alive {
            let pp = results[i].clone().unwrap_or_else(crate::teach::empty_per_player);
            let leaker_surv = match (&plan, surv) { (Some(p), Some(s)) if p.leakers.contains(&i) => Some(s[i]), _ => None };
            // the LP 联防 saved this seat: what its own counted leaks would cost (min(cap, counted)) minus what it pays (min(cap, survivors))
            if let Some(sv) = leaker_surv {
                let cap = d.lp_cap_per_round() as f64;
                let counted = pp.get("leaked").and_then(|x| x.as_array()).map(|a| a.iter().filter(|l| l.is_object() && l.get("counted") != Some(&json!(false))).count()).unwrap_or(0) as f64;
                lp_saved[i] += crate::jsmath::max(0.0, crate::jsmath::min(cap, counted) - crate::jsmath::min(cap, sv));
            }
            let up = unite.as_ref().and_then(|u| u.get("perPlayer")).and_then(|x| x.get(pid(i))).cloned();
            c.take(i);
            crate::teach::settle_normal_ex(&mut c.seats[i], &pp, leaker_surv, up.as_ref());
        }
        // SH_COOP_POOLCHECK=1: the shared pool's invariant after every settle (a debugging check)
        if std::env::var("SH_COOP_POOLCHECK").map(|v| v == "1").unwrap_or(false) { if let Err(e) = c.pool_check() { panic!("SH_COOP_POOLCHECK round {}: {}", r, e); } }
        snaps = snap_all(&c);
        if c.alive().is_empty() { outcome = Some((false, false, false)); break; }
    }
    // ---- the four GameOut: the team's outcome in every seat's `real`
    let (win, hid, hcl) = match outcome { Some((v, h, cl)) => (Some(v), h, Some(cl)), None => (None, false, None) };
    let fa_v = if win == Some(true) { 1.0 } else { fa.as_ref().map(|x| x.share).unwrap_or(0.0) };
    let hc_v = if hcl == Some(true) { 1.0 } else { hc.as_ref().map(|x| x.share).unwrap_or(0.0) };
    let r_real = cfg.real_scale * (fa_v + hc_v);
    let ob = |x: Option<bool>| x.map(Value::Bool).unwrap_or(Value::Null);
    let prep_seq = Value::Array(prep_seq);
    let mut outs = vec![];
    for (i, sr) in runs.into_iter().enumerate() {
        let g = &c.seats[i];
        let mut v = json!({ "win": ob(win), "hid": hid, "hcl": ob(hcl), "fa": jn(crate::jsmath::fixed_num(fa_v, 4)), "hc": jn(crate::jsmath::fixed_num(hc_v, 4)),
            "faLp": sr.fa_lp.map(jn).unwrap_or(Value::Null), "faEndLp": fa.as_ref().map(|_| jn(g.lp)).unwrap_or(Value::Null), "hidSum": jn(g.hidden_layer_sum),
            "dead": !g.alive && g.round < d.boss_round(), "round": g.round, "lp": sr.lp_real, "lvl": g.shop.level,
            "coop": { "mode": d.mode_id, "seat": i, "seats": SEATS, "draft": draft, "pairs": pairs_log, "teamLp": jn(team_lp), "unite": sr.unite,
                "hcDmg": jn(crate::jsmath::fixed_num(hc.as_ref().map(|x| x.dmg[i]).unwrap_or(0.0), 6)), "faDmg": jn(crate::jsmath::fixed_num(fa.as_ref().map(|x| x.dmg[i]).unwrap_or(0.0), 6)),
                // the monitor's fields (training/econ/full/attn/coop_watch.py): the Hidden Core damage in HP and that pool's HP, the match's
                // 联防 fields, the LP 联防 saved this seat
                // the kills' speed (seconds of the boss countdown, the share of it left), null without a kill
                "faSec": fa.as_ref().and_then(|x| x.kill).map(|k| jn(k.0)).unwrap_or(Value::Null), "faRem": fa.as_ref().and_then(|x| x.kill).map(|k| jn(k.1)).unwrap_or(Value::Null),
                "hcSec": hc.as_ref().and_then(|x| x.kill).map(|k| jn(k.0)).unwrap_or(Value::Null), "hcRem": hc.as_ref().and_then(|x| x.kill).map(|k| jn(k.1)).unwrap_or(Value::Null),
                "hcHp": jn(hc.as_ref().map(|x| (x.dmg[i] * x.pool).round()).unwrap_or(0.0)), "hcPool": hc.as_ref().map(|x| jn(x.pool)).unwrap_or(Value::Null),
                "uniteN": unite_n, "lpSaved": jn(lp_saved[i]) } });
        let o = v.as_object_mut().unwrap();
        if !sr.auto_sold.is_empty() { o.insert("autoSell".into(), json!(sr.auto_sold)); }
        if !sr.hand_full.is_empty() { o.insert("handFull".into(), json!(sr.hand_full)); }
        if !sr.picks.is_empty() { o.insert("picks".into(), Value::Array(sr.picks)); }
        // the seat's active 盟约 at the match's end (its last lineup; a dead seat's as it fell): [bond id, tier, layers] (2026-12-18:
        // whether the strategies' nets differ in what they build — coop_stats per band, traintop)
        o.insert("bonds".into(), Value::Array(g.bonds.iter().enumerate().filter_map(|(k, b)| b.as_ref().filter(|s| s.active)
            .map(|s| json!([d.bonds[k].id.as_str(), s.tier, jn(if s.layers.is_finite() { s.layers.round() } else { 0.0 })]))).collect()));
        if prep_seq_on() { o["coop"].as_object_mut().unwrap().insert("prepSeq".into(), prep_seq.clone()); }
        {
            // every seat's leader damage in seat order (the reward's relative part, real_reward.py), then the league / duplicate records
            let co = o["coop"].as_object_mut().unwrap();
            let all = |b: &Option<BossOut>| Value::Array((0..SEATS).map(|j| jn(crate::jsmath::fixed_num(b.as_ref().map(|x| x.dmg[j]).unwrap_or(0.0), 6))).collect());
            co.insert("hcDmgAll".into(), all(&hc)); co.insert("faDmgAll".into(), all(&fa));
            if !coop_pool().is_empty() { co.insert("net".into(), json!(match pool_ix[i] { Some(k) => format!("pool:{}", k), None => "cur".to_string() })); }
            if let Some(r) = dup { co.insert("dup".into(), json!(r)); co.insert("dupSeed".into(), json!(seed)); }
        }
        let diy = sr.diy_out.map(|(picks, nsteps)| json!({ "picks": picks, "steps": nsteps, "stock": g.diy_stock_json() }));
        outs.push(GameOut { seed, hard_ban: false, rounds: g.round, scores: sr.scores, err: None, bounty: g.econ_bounty, steps: sr.steps, trace: sr.tr, obs_dim,
            pdata: vec![], lp_track: vec![], teach: vec![], fin: None, score_cut: None, real: Some(v.to_string()), r_real: Some(r_real), band: g.band_id.clone().unwrap_or_default(),
            diy, branches: None, detail: vec![] });
    }
    outs
}

// ---------------------------------------------------------------------------------------------------------------
// the placement generator's co-op positions (stage 2, crate::serve coop_states / eval): the capture of a match's normal rounds
// and the replay of one seat's round with another layout

/// the match state the seats share (swap_shared's fields), as one seat holds it at a moment
#[derive(Clone)]
pub struct SharedSt { rng_shop: Rng, rng_waves: Rng, rng_draft: Rng, rng_bots: Rng, rng_meta: Rng, pool: crate::pool::SharedPool, item_debt: crate::pool::ItemDebt, uid_seq: u32 }
impl SharedSt {
    pub fn of(g: &Game) -> SharedSt {
        SharedSt { rng_shop: g.rng_shop.clone(), rng_waves: g.rng_waves.clone(), rng_draft: g.rng_draft.clone(), rng_bots: g.rng_bots.clone(), rng_meta: g.rng_meta.clone(),
            pool: g.pool.clone(), item_debt: g.item_debt.clone(), uid_seq: g.uid_seq }
    }
    pub fn put(self, g: &mut Game) {
        g.rng_shop = self.rng_shop; g.rng_waves = self.rng_waves; g.rng_draft = self.rng_draft; g.rng_bots = self.rng_bots; g.rng_meta = self.rng_meta;
        g.pool = self.pool; g.item_debt = self.item_debt; g.uid_seq = self.uid_seq;
    }
}

/// a Game copy that shares nothing (the bot's field-model cache, an Rc, emptied)
pub fn cap_clone<'d>(g: &Game<'d>) -> Game<'d> { let mut c = g.clone(); *c.fm_cache.get_mut() = None; c }

/// one seat's outcome of a normal round of the co-op match: its own counted leaks, whether its own battle was perfect, the LP it
/// loses (min(cap, its survivors of a 联防 that ran when it leaked, else its own counted leaks)), and its part in the 联防
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SeatOut { pub counted: f64, pub perfect: bool, pub loss: f64, pub unite: bool, pub helper: bool, pub leaker: bool,
    /// the enemies that got through the 联防 field (Σ over the leakers of their survivors; 0 without a 联防)
    pub through: f64, pub helpers: Vec<usize>, pub leakers: Vec<usize> }
impl SeatOut {
    pub fn json(&self) -> Value {
        json!({ "counted": jn(self.counted), "perfect": self.perfect, "loss": jn(self.loss), "unite": self.unite, "helper": self.helper, "leaker": self.leaker,
            "through": jn(self.through), "helpers": self.helpers, "leakers": self.leakers })
    }
}
fn counted_leaks(pp: &Value) -> f64 {
    pp.get("leaked").and_then(|x| x.as_array()).map(|a| a.iter().filter(|l| l.is_object() && l.get("counted") != Some(&json!(false))).count()).unwrap_or(0) as f64
}
fn seat_out(d: &Data, results: &[Option<Value>], plan: Option<&UnitePlan>, surv: Option<&[f64; SEATS]>, i: usize) -> SeatOut {
    let pp = results[i].clone().unwrap_or_else(crate::teach::empty_per_player);
    let counted = counted_leaks(&pp);
    let cap = d.lp_cap_per_round() as f64;
    let leaker = plan.map(|p| p.leakers.contains(&i)).unwrap_or(false);
    let ls = match (plan, surv) { (Some(_), Some(s)) if leaker => Some(s[i]), _ => None };
    SeatOut { counted, perfect: pp.get("perfect") != Some(&json!(false)) && counted == 0.0, loss: crate::jsmath::min(cap, ls.unwrap_or(counted)),
        unite: plan.is_some(), helper: plan.map(|p| p.helpers.contains(&i)).unwrap_or(false), leaker,
        through: match (plan, surv) { (Some(p), Some(s)) => p.leakers.iter().map(|&k| s[k]).sum(), _ => 0.0 },
        helpers: plan.map(|p| p.helpers.clone()).unwrap_or_default(), leakers: plan.map(|p| p.leakers.clone()).unwrap_or_default() }
}
fn unite_outcome(d: &Data, results: &[Option<Value>], plan: Option<&UnitePlan>, surv: Option<&[f64; SEATS]>) -> Vec<Option<SeatOut>> {
    (0..SEATS).map(|i| results[i].as_ref().map(|_| seat_out(d, results, plan, surv, i))).collect()
}

/// one normal round of a co-op match as captured (run_coop_cap)
pub struct CapRound<'d> {
    pub round: i64, pub seed: u32,
    /// every alive seat just before its prep end (after its layout tools), holding the shared match state as it did then
    pub prep: Vec<Option<Game<'d>>>,
    /// every alive seat's shared match state when its own battle started
    pub combat_sh: Vec<Option<SharedSt>>,
    /// the four seats after their own battles, before the 联防 is planned, and the seat holding the shared state then
    pub post: Vec<Game<'d>>, pub holder: usize,
    /// every seat's own battle result (perPlayer) and the round's outcome per seat
    pub results: Vec<Option<Value>>, pub alive: Vec<usize>, pub actual: Vec<Option<SeatOut>>,
}
pub type CapFn<'a, 'd> = &'a mut dyn FnMut(CapRound<'d>);

/// eval_normal's result row of a battle: [LP lost (Σ lpr of the counted leaks, at most the round cap), counted leaks, battle
/// layer gains, kills, temporary layers]
pub fn res_row(d: &Data, pp: &Value) -> [f64; 5] {
    let sum_obj = |v: Option<&Value>| v.and_then(|x| x.as_object()).map(|o| o.values().fold(0.0, |a, x| a + x.as_f64().filter(|y| !y.is_nan()).unwrap_or(0.0))).unwrap_or(0.0);
    let lk: Vec<&Value> = pp.get("leaked").and_then(|x| x.as_array()).map(|a| a.iter().filter(|l| l.is_object() && l.get("counted") != Some(&json!(false))).collect()).unwrap_or_default();
    let lp = lk.iter().fold(0.0, |a, l| a + l.get("lpr").and_then(|x| x.as_f64()).filter(|x| x.is_finite()).unwrap_or(1.0));
    [crate::jsmath::min(d.lp_cap_per_round() as f64, lp), lk.len() as f64, sum_obj(pp.get("layerGains")), pp.get("killed").and_then(|x| x.as_f64()).filter(|x| *x != 0.0 && !x.is_nan()).unwrap_or(0.0), sum_obj(pp.get("tempLayerGains"))]
}

fn seat_view(g: &Game) -> crate::diy::View { g.diy.as_ref().map(|st| crate::diy::view_of(st)).unwrap_or_default() }

/// one seat's round of a captured co-op match played again with `plan` as its layout: the plan applied to the seat's prep-end
/// copy, the seat's prep end, its own battle (the shared match state as its battle started; seed root `root`, None = the
/// match's), then the 联防 planned again from the other seats' actual results and run with the seats as they were after their
/// battles (this seat's replaced). With the seat's own layout this is the match's round (tests/coop_capture.rs). The caller
/// owns the 自选 view guard (the view is set here). → (the seat's outcome, its battle's result row, its perPlayer result)
#[allow(clippy::too_many_arguments)]
pub fn replay_seat<'d>(mut g: Game<'d>, combat_sh: SharedSt, mut post: Vec<Game<'d>>, holder: usize, results: &[Option<Value>], seat: usize,
                       plan: &crate::teach::Plan, root: Option<u32>, sim: &SimCtx) -> Result<(SeatOut, [f64; 5], Value), String> {
    let d = g.d;
    let _blend = crate::teach::BlendGuard::new(g.seed);
    crate::diy::put_view(seat_view(&g));
    if !crate::teach::apply_plan(&mut g, &crate::teach::plan_out(plan), 8) { return Err("the plan did not apply".into()); }
    let r = g.round;
    let _ = g.set_ready(true);
    g.resolve_stash();
    let mut ev = Ev { round: Some(r), ..Default::default() };
    g.dispatch(Hook::PrepEnd, &mut ev);
    g.ps_end_prep();
    g.phase = Phase::Combat;
    combat_sh.put(&mut g);
    let pp = run_normal_seat_s(&mut g, sim, seat, root);
    let row = res_row(d, &pp);
    // the 联防 from the seats after their battles: this seat's shared fields as the match had them there
    SharedSt::of(&post[seat]).put(&mut g);
    post[seat] = g;
    let mut res: Vec<Option<Value>> = results.to_vec();
    res[seat] = Some(pp.clone());
    let views: Vec<crate::diy::View> = (0..SEATS).map(|j| if j == holder { vec![] } else { seat_view(&post[j]) }).collect();
    crate::diy::put_view(seat_view(&post[holder]));
    let mut c = Coop { seats: post, holder, views, view_at: holder };
    let up = plan_unite(&c, &res);
    let unite = up.as_ref().map(|p| run_unite_s(&mut c, sim, p, &res, root));
    let surv = match (&up, &unite) { (Some(p), Some(u)) if !u.is_null() => Some(unite_survivors(p, u)), _ => None };
    Ok((seat_out(d, &res, up.as_ref(), surv.as_ref(), seat), row, pp))
}
