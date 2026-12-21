//! server/match/bondsMeta.js computeBonds (+ pieceBonds with the official 变形同构体 pairing).
use crate::data::{BId, Data};
use crate::game::{BondState, Board, Kind, Piece};

/// shared/plugins/rules.js grantedBondsByMorph (official mode): a 变形同构体 (canGiveBond) worn with items that name a
/// giveBondId grants those bonds (≥ 2 items).
pub fn granted_bonds_by_morph(d: &Data, items: &[u16]) -> Vec<BId> {
    if items.len() < 2 { return vec![]; }
    let recs: Vec<&crate::data::Item> = items.iter().map(|&i| d.it(i)).collect();
    if !recs.iter().any(|r| crate::jsv::truthy(r.raw.get("canGiveBond"))) { return vec![]; }
    let mut out = vec![];
    for r in recs {
        if crate::jsv::truthy(r.raw.get("canGiveBond")) { continue; }
        if let Some(b) = r.give_bond.as_deref().filter(|s| !s.is_empty()).and_then(|s| d.bid(s)) { if !out.contains(&b) { out.push(b); } }
    }
    out
}

/// pieceBonds(gd, piece): own bonds ∪ granted
pub fn piece_bonds(d: &Data, p: &Piece) -> Vec<BId> {
    let mut out = d.ch(p.id).bonds.clone();
    let items: Vec<u16> = p.items.iter().map(|x| x.id).collect();
    for b in granted_bonds_by_morph(d, &items) { if !out.contains(&b) { out.push(b); } }
    out
}

pub fn thresholds_of(d: &Data, b: BId) -> Vec<f64> {
    let bond = d.bond(b);
    if !bond.thresholds.is_empty() {
        let mut t: Vec<f64> = bond.thresholds.iter().copied().filter(|x| x.is_finite()).collect();
        t.sort_by(|a, b| a.partial_cmp(b).unwrap());
        return t;
    }
    if let Some(a) = bond.raw.get("activeCount").and_then(|x| x.as_f64()) { if a.is_finite() { return vec![a]; } }
    vec![2.0]
}

pub fn tier_for(d: &Data, b: BId, count: f64) -> i64 {
    let th = thresholds_of(d, b);
    let bond = d.bond(b);
    if bond.raw.get("thresholdTemplate").and_then(|x| x.as_str()) == Some("count_threshold_downward") {
        let max = bond.raw.get("maxCount").and_then(|x| x.as_f64()).filter(|x| x.is_finite()).unwrap_or(th[0]);
        return if count >= th[0] && count <= max { 1 } else { 0 };
    }
    th.iter().filter(|&&n| count >= n).count() as i64
}

pub fn compute_bonds(d: &Data, board: &Board, hand: &[Option<Piece>], layers: &[(BId, f64)], bonus: &[(BId, i64)]) -> Vec<Option<BondState>> {
    let nb = d.bonds.len();
    // membership: sets of base ids (insertion order irrelevant: only sizes are read)
    let mut on_board: Vec<Vec<u16>> = vec![vec![]; nb];
    let mut on_board_variant: Vec<Vec<(u16, bool)>> = vec![vec![]; nb];
    let mut in_hand: Vec<Vec<u16>> = vec![vec![]; nb];
    let mut golden_on_board = 0i64;
    for (_, p) in &board.v {
        if p.kind != Kind::Chess { continue; }
        let base = d.base_chess(p.id);
        let golden = d.ch(p.id).is_golden;
        if golden { golden_on_board += 1; }
        for b in piece_bonds(d, p) {
            let bi = b as usize;
            if !on_board[bi].contains(&base) { on_board[bi].push(base); }
            if !on_board_variant[bi].contains(&(base, golden)) { on_board_variant[bi].push((base, golden)); }
        }
    }
    for p in hand.iter().flatten() {
        if p.kind != Kind::Chess { continue; }
        let base = d.base_chess(p.id);
        for b in piece_bonds(d, p) { let bi = b as usize; if !in_hand[bi].contains(&base) { in_hand[bi].push(base); } }
    }
    let bonus_of = |b: BId| bonus.iter().find(|x| x.0 == b).map(|x| x.1).unwrap_or(0);
    // bondsMeta.js layersIn(ps, id, gd): 0 for a 规程 noStack bond (0.4.1)
    let layers_of = |b: BId| { if d.no_layers(b) { return 0.0; } let v = layers.iter().find(|x| x.0 == b).map(|x| x.1).unwrap_or(0.0); if v.is_finite() && v > 0.0 { v } else { 0.0 } };
    let mut raw: Vec<Option<f64>> = vec![None; nb];
    for &b in &d.bond_ids {
        if d.mode_inactive_bonds.contains(&b) { continue; }
        let bond = d.bond(b);
        let cm = bond.raw.get("countMode").and_then(|x| x.as_str());
        let tt = bond.raw.get("thresholdTemplate").and_then(|x| x.as_str());
        let bi = b as usize;
        let count = if cm == Some("BOARD_ALL_CHESS") || tt == Some("count_threshold_upward_golden") { golden_on_board }
            else if cm == Some("BOARD_AND_DECK") { let mut s = on_board[bi].clone(); for x in &in_hand[bi] { if !s.contains(x) { s.push(*x); } } s.len() as i64 }
            else { on_board[bi].len() as i64 };
        raw[bi] = Some(0.max(count + bonus_of(b)) as f64);
    }
    let harmony = d.bid("maniShip");
    let harmony_active = harmony.map(|h| raw[h as usize].map(|c| tier_for(d, h, c) >= 1).unwrap_or(false)).unwrap_or(false);
    let deput = d.bid("deputShip");
    let mut out: Vec<Option<BondState>> = vec![None; nb];
    for &b in &d.bond_ids {
        let bi = b as usize;
        let r = match raw[bi] { Some(r) => r, None => continue };
        let hb = if harmony_active && d.bond(b).is_core && !on_board[bi].is_empty() { 1.0 } else { 0.0 };
        let count = r + hb;
        let mut tier = tier_for(d, b, count);
        if Some(b) == deput && tier >= 1 {
            let variants = on_board_variant[bi].len() as f64 + bonus_of(b) as f64;
            let th = thresholds_of(d, b);
            let mut t = 1;
            for i in 1..th.len() { if variants >= th[i] { t = i as i64 + 1; } }
            tier = t;
        }
        out[bi] = Some(BondState { count, active: tier >= 1, tier, layers: layers_of(b), harmony: hb });
    }
    out
}
