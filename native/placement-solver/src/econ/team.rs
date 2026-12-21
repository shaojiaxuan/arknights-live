//! 联合模拟 (crate::coop): the teammates as an input of the attention net. For the seat deciding, the three other seats (seat
//! i+1, i+2, i+3 mod 4) as of the last snapshot. crate::coop takes the snapshots at the match start (after BAND_DRAFT), at
//! every round's start (after every seat's onRoundStart + recompute) and at every round's end (after SETTLE / after a boss
//! round) — never during a prep, so a seat never sees what another seat did in the prep it is playing.
//!
//! Per teammate (fixed sizes; sh_env writes them as tmu.i16 / tmf.f16, one block per step, only for co-op runs):
//!   units  ≤ TM_UNITS operators, board first (board order) then the 整备区 (hand order), each TM_UI ints: the chess vocab id
//!          (tabs.vocab.chess_idx, as the net's chess ids), up to three equipped items (item vocab ids, 0 none), on the board
//!          (1 / 0); unused rows all 0 (chess 0 = no unit)
//!   floats TM_F: per bond of cands::BONDS its layers (min(3, layers / 100), as the bond token) and active (1 / 0) → 52, then
//!          LP / 40, alive, shop level / 6, deploy count / 10 (56–59), then the band one-hot over TM_BANDS (60–63; the slots
//!          past the ported bands stay 0). An eliminated teammate: alive 0, no units.
//! The net (attn.rs / attn/model.py, the 'team' tensors): per teammate u = mean over its units of (E[chess] + Σ E[items] +
//! onboard · tm_board), s = tm_lin(floats); the global token gets tm_proj(Σ (u + s)). The decision's Toks carry the team
//! (Toks.tm) whenever crate::coop has set it for the acting seat (thread-local); solo games never set it.
use super::cands::BONDS;
use super::tabs::Tabs;
use crate::game::*;
use std::cell::RefCell;
use std::sync::Arc;

pub const TM_N: usize = 3;
pub const TM_UNITS: usize = 24;
pub const TM_UI: usize = 5;
pub const TM_F: usize = 64;
/// the band one-hot's order (slots 0..TM_BAND_SLOTS; the ported bands first, the rest reserved)
pub const TM_BANDS: [&str; 4] = ["band_bonus", "band_amiya", "band_takecare", "band_fund"];
pub const TM_BAND_SLOTS: usize = 8;
const F_LP: usize = 52;
const F_BAND: usize = 56;

/// one seat as the others see it (a snapshot)
#[derive(Clone, Debug)]
pub struct SeatSnap { pub u: Vec<[i16; TM_UI]>, pub f: [f32; TM_F],
    /// SH_POOL_FEAT=1 (crate::econ::tokens pool_feat): the shared-pool copies the seat holds per base chess (piece.poolCopies over board,
    /// hand and overflow: normal 1, elite 3), indexed by CId; empty without the switch
    pub held: Vec<i64> }

/// the three teammates of the acting seat: units TM_N × TM_UNITS × TM_UI, floats TM_N × TM_F
#[derive(Clone, Debug)]
pub struct Team { pub u: Vec<i16>, pub f: Vec<f32>,
    /// SH_POOL_FEAT=1: the three teammates' held pool copies per base chess as of the snapshot (Σ SeatSnap.held); empty without it
    pub held: Vec<i64> }

/// seat g's snapshot
pub fn snap(g: &Game, tabs: &Tabs) -> SeatSnap {
    let d = g.d;
    let mut f = [0f32; TM_F];
    let mut u: Vec<[i16; TM_UI]> = vec![];
    if g.alive {
        let mut unit = |p: &Piece, board: bool| {
            if p.kind != Kind::Chess || u.len() >= TM_UNITS { return; }
            let mut r = [0i16; TM_UI];
            r[0] = tabs.vocab.chess_idx[p.id as usize] as i16;
            for (j, it) in p.items.iter().take(3).enumerate() { r[1 + j] = tabs.vocab.item_idx[it.id as usize] as i16; }
            r[4] = if board { 1 } else { 0 };
            u.push(r);
        };
        for k in g.board.order() { if let Some(p) = g.board.get(k) { unit(p, true); } }
        for p in g.hand.iter().flatten() { unit(p, false); }
    }
    for (i, bn) in BONDS.iter().enumerate() {
        if let Some(s) = d.bid(bn).and_then(|b| g.bonds[b as usize]) {
            let l = if s.layers.is_finite() { s.layers } else { 0.0 };
            f[2 * i] = crate::jsmath::min(3.0, l / 100.0) as f32;
            f[2 * i + 1] = if s.active { 1.0 } else { 0.0 };
        }
    }
    f[F_LP] = (if g.lp.is_finite() { g.lp } else { 0.0 } / 40.0) as f32;
    f[F_LP + 1] = if g.alive { 1.0 } else { 0.0 };
    f[F_LP + 2] = g.shop.level as f32 / 6.0;
    f[F_LP + 3] = if g.alive { g.deploy_count() as f32 / 10.0 } else { 0.0 };
    if let Some(b) = g.band_id.as_deref().and_then(|b| TM_BANDS.iter().position(|x| *x == b)) { f[F_BAND + b] = 1.0; }
    let held = if super::tokens::pool_feat() { held_copies(g) } else { vec![] };
    SeatSnap { u, f, held }
}

/// the team input of seat i from the seats' snapshots (seat i+1, i+2, i+3 mod n)
pub fn assemble(snaps: &[SeatSnap], i: usize) -> Team {
    let n = snaps.len();
    let mut t = Team { u: vec![0; TM_N * TM_UNITS * TM_UI], f: vec![0.0; TM_N * TM_F], held: vec![] };
    for j in 0..TM_N.min(n.saturating_sub(1)) {
        let s = &snaps[(i + 1 + j) % n];
        for (k, r) in s.u.iter().take(TM_UNITS).enumerate() { t.u[(j * TM_UNITS + k) * TM_UI..(j * TM_UNITS + k + 1) * TM_UI].copy_from_slice(r); }
        t.f[j * TM_F..(j + 1) * TM_F].copy_from_slice(&s.f);
        if !s.held.is_empty() {
            if t.held.is_empty() { t.held = vec![0; s.held.len()]; }
            for (a, b) in t.held.iter_mut().zip(&s.held) { *a += *b; }
        }
    }
    t
}

thread_local! {
    /// the acting seat's team (crate::coop sets it around a seat's decisions); None in solo games
    static CUR: RefCell<Option<Arc<Team>>> = const { RefCell::new(None) };
}
pub fn set(t: Option<Arc<Team>>) { CUR.with(|c| *c.borrow_mut() = t); }
pub fn current() -> Option<Arc<Team>> { CUR.with(|c| c.borrow().clone()) }

/// the shared-pool copies seat g holds per base chess (CId index): Σ piece.poolCopies over its board, hand and overflow chess (the
/// pool's own accounting, coop.rs pool_check)
pub fn held_copies(g: &Game) -> Vec<i64> {
    let d = g.d;
    let mut h = vec![0i64; d.chess.len()];
    for u in g.all_chess() { if let Some(p) = g.piece(u) { h[d.base_chess(p.id) as usize] += p.pool_copies; } }
    h
}
