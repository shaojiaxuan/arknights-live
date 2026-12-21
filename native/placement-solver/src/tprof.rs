//! SH_TPROF=1: where a run's time goes — wall nanoseconds, calls and battle ticks per bucket, summed over every worker
//! thread (the buckets nest nowhere: each is timed around a leaf call). sh_env prints the totals to stderr at the end.
//! Off by default; then every probe is one relaxed load.
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::time::Instant;

pub const NORMAL: usize = 0; // teacher evalNormal: the normal-round rehearsals
pub const BOSS: usize = 1; // teacher evalBoss: the leader-round rehearsals
pub const FWD: usize = 2; // the economy model's forward pass
pub const FINAL: usize = 3; // the live Final Assault / Hidden Core field (run_final)
pub const GAME: usize = 4; // a whole run_game (the rest of a game = GAME − the four above)
pub const NAMES: [&str; 5] = ["normal rehearsal", "boss rehearsal", "model forward", "live final field", "game total"];

static NS: [AtomicU64; 5] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
static CALLS: [AtomicU64; 5] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
static BATTLES: [AtomicU64; 5] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
static TICKS: [AtomicU64; 5] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
static ON: AtomicU8 = AtomicU8::new(2); // 2 = not read yet

#[inline]
pub fn on() -> bool {
    match ON.load(Ordering::Relaxed) {
        0 => false,
        1 => true,
        _ => { let v = std::env::var("SH_TPROF").map(|s| !s.is_empty() && s != "0").unwrap_or(false); ON.store(v as u8, Ordering::Relaxed); v }
    }
}
/// a running probe: `let p = tprof::start(); …; tprof::stop(p, BUCKET)`
#[inline] pub fn start() -> Option<Instant> { if on() { Some(Instant::now()) } else { None } }
#[inline] pub fn stop(t: Option<Instant>, k: usize) {
    if let Some(t) = t { NS[k].fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed); CALLS[k].fetch_add(1, Ordering::Relaxed); }
}
#[inline] pub fn battle(k: usize, ticks: usize) { if on() { BATTLES[k].fetch_add(1, Ordering::Relaxed); TICKS[k].fetch_add(ticks as u64, Ordering::Relaxed); } }
/// (seconds, calls, battles, ticks) per bucket
pub fn totals() -> Vec<(f64, u64, u64, u64)> {
    (0..5).map(|k| (NS[k].load(Ordering::Relaxed) as f64 / 1e9, CALLS[k].load(Ordering::Relaxed), BATTLES[k].load(Ordering::Relaxed), TICKS[k].load(Ordering::Relaxed))).collect()
}
