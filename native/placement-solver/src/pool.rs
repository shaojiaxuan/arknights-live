//! server/match/pool.js: per-match bond bans, the shared chess pool and its copy-weighted rolls, the item pool debt.
use crate::data::{BId, CId, Data, IId};
use crate::rng::Rng;

#[derive(Debug, Clone)]
pub struct Bans {
    pub drawn: Vec<BId>,       // sorted by id string
    pub static_off: Vec<BId>,
    pub banned: Vec<CId>,
    pub choice: Option<[Vec<BId>; 2]>,
}

fn sort_bonds(d: &Data, v: &mut Vec<BId>) { v.sort_by(|a, b| crate::data::js_str_cmp(&d.bond(*a).id, &d.bond(*b).id)); }

fn sample(arr: &[BId], n: i64, rng: &mut Rng) -> Vec<BId> {
    let mut a = arr.to_vec();
    rng.shuffle(&mut a);
    let k = (n.max(0) as usize).min(a.len());
    a[..k].to_vec()
}

pub fn draw_disabled_bonds(d: &Data, rng: &mut Rng) -> Bans {
    let (n_core, n_addon) = d.bans(&d.difficulty());
    let mut static_off: Vec<BId> = d.mode_inactive_bonds.clone();
    sort_bonds(d, &mut static_off);
    let eligible: Vec<BId> = d.bond_ids.iter().copied().filter(|b| d.bond(*b).weight > 0.0 && !d.mode_inactive_bonds.contains(b)).collect();
    let core: Vec<BId> = eligible.iter().copied().filter(|b| d.bond(*b).is_core).collect();
    let addon: Vec<BId> = eligible.iter().copied().filter(|b| !d.bond(*b).is_core).collect();
    if d.regulation_bond_draw() {
        let half = core.len() / 2;
        let shuffled = sample(&core, core.len() as i64, rng);
        let choice = if d.is_solo() { Some([shuffled[..half].to_vec(), shuffled[half..half * 2].to_vec()]) } else { None };
        let mut drawn: Vec<BId> = if choice.is_some() { vec![] } else { shuffled[..(n_core.max(0) as usize).min(shuffled.len())].to_vec() };
        drawn.extend(sample(&addon, n_addon, rng));
        sort_bonds(d, &mut drawn);
        let banned = banned_chess_for_bonds(d, &drawn, &static_off);
        return Bans { drawn, static_off, banned, choice };
    }
    let mut drawn = sample(&core, n_core, rng);
    drawn.extend(sample(&addon, n_addon, rng));
    sort_bonds(d, &mut drawn);
    let banned = banned_chess_for_bonds(d, &drawn, &static_off);
    Bans { drawn, static_off, banned, choice: None }
}

pub fn banned_chess_for_bonds(d: &Data, drawn: &[BId], static_off: &[BId]) -> Vec<CId> {
    let mut off = vec![false; d.bonds.len()];
    for b in drawn.iter().chain(static_off) { off[*b as usize] = true; }
    d.visible_chess.iter().copied().filter(|c| d.bonds_exclude(*c, &off)).collect()
}

#[derive(Debug, Clone, Copy)]
pub struct PoolEntry { pub cap: i64, pub left: i64, pub tier: i64 }

/// SharedPool: entries in gd.visibleChess order (a Map in JS: insertion order = that order)
#[derive(Debug, Clone)]
pub struct SharedPool {
    pub order: Vec<CId>,
    pub entries: Vec<Option<PoolEntry>>, // indexed by CId
}

impl SharedPool {
    pub fn new(d: &Data, banned: &[CId]) -> SharedPool {
        let mut entries = vec![None; d.chess.len()];
        let mut order = Vec::new();
        for &c in &d.visible_chess {
            if banned.contains(&c) { continue; }
            let cap = d.pool_copies(c);
            if cap <= 0 { continue; }
            entries[c as usize] = Some(PoolEntry { cap, left: cap, tier: d.chess_tier(c) });
            order.push(c);
        }
        SharedPool { order, entries }
    }
    pub fn has(&self, base: CId) -> bool { self.entries.get(base as usize).map(|e| e.is_some()).unwrap_or(false) }
    pub fn cap(&self, base: CId) -> i64 { self.entries[base as usize].map(|e| e.cap).unwrap_or(0) }
    pub fn left(&self, base: CId) -> i64 { self.entries[base as usize].map(|e| e.left.max(0)).unwrap_or(0) }
    /// take up to n copies; returns the number taken
    pub fn take(&mut self, base: CId, n: f64, overdraw: bool) -> i64 {
        let e = match self.entries.get_mut(base as usize).and_then(|e| e.as_mut()) { Some(e) => e, None => return 0 };
        if !(n > 0.0) { return 0; }
        let k = if overdraw { n.floor() as i64 } else { (e.left.max(0) as f64).min(n.floor()) as i64 };
        e.left -= k;
        k
    }
    pub fn give(&mut self, base: CId, n: f64) -> i64 {
        let e = match self.entries.get_mut(base as usize).and_then(|e| e.as_mut()) { Some(e) => e, None => return 0 };
        if !(n > 0.0) { return 0; }
        let k = ((e.cap - e.left) as f64).min(n.floor()) as i64;
        e.left += k;
        k
    }
    /// _eligible + roll: one copy uniformly among the remaining copies of eligible chess
    pub fn roll(&self, rng: &mut Rng, max_tier: i64, tier: Option<i64>, filter: Option<&dyn Fn(CId) -> bool>) -> Option<CId> { self.roll_ex(rng, max_tier, tier, filter, &[]) }
    /// roll with `extra` entries (id, left, tier) after the pool's own — a player's 自选 stock (player/diy.js
    /// diyRollEntries / diyStockEntries) under the same tier gate and filter
    pub fn roll_ex(&self, rng: &mut Rng, max_tier: i64, tier: Option<i64>, filter: Option<&dyn Fn(CId) -> bool>, extra: &[(CId, i64, i64)]) -> Option<CId> {
        let mut el: Vec<(CId, i64)> = Vec::new();
        let entries = self.order.iter().map(|&c| { let e = self.entries[c as usize].unwrap(); (c, e.left, e.tier) });
        for (c, left, et) in entries.chain(extra.iter().copied()) {
            if left <= 0 { continue; }
            match tier { Some(t) => if et != t { continue; }, None => if et > max_tier { continue; } }
            if let Some(f) = filter { if !f(c) { continue; } }
            el.push((c, left));
        }
        let total: i64 = el.iter().map(|x| x.1).sum();
        if total <= 0 { return None; }
        let mut r = rng.next() * total as f64;
        for &(c, n) in &el { r -= n as f64; if r < 0.0 { return Some(c); } }
        Some(el.last().unwrap().0)
    }
    /// tierShares(maxTier): (tier, share) ascending by tier
    pub fn tier_shares(&self, max_tier: i64) -> Vec<(i64, f64)> {
        let mut t = [0i64; 8];
        let mut seen = [false; 8];
        let mut total = 0i64;
        for &c in &self.order {
            let e = self.entries[c as usize].unwrap();
            if e.tier > max_tier || e.left <= 0 { continue; }
            let k = e.tier.clamp(0, 7) as usize;
            t[k] += e.left; seen[k] = true;
            total += e.left;
        }
        (0..8).filter(|&k| seen[k]).map(|k| (k as i64, if total > 0 { t[k] as f64 / total as f64 } else { 0.0 })).collect()
    }
    pub fn total_left(&self) -> i64 { self.order.iter().map(|&c| self.entries[c as usize].unwrap().left.max(0)).sum() }
}

/// SharedItemPool's debt (the held count is computed from the player's pieces, player.rs)
#[derive(Debug, Clone, Default)]
pub struct ItemDebt { pub debt: Vec<(IId, i64)> } // insertion-ordered map base id → copies
impl ItemDebt {
    pub fn get(&self, base: IId) -> i64 { self.debt.iter().find(|x| x.0 == base).map(|x| x.1).unwrap_or(0) }
    pub fn owe(&mut self, d: &Data, id: IId, copies: f64) -> i64 {
        let n = copies.floor();
        let base = d.it(id).base;
        if !(n > 0.0) || d.item_pool_copies(base).is_none() { return 0; }
        let n = n as i64;
        if let Some(x) = self.debt.iter_mut().find(|x| x.0 == base) { x.1 += n; } else { self.debt.push((base, n)); }
        n
    }
    pub fn repay(&mut self, d: &Data, id: IId, copies: f64) -> i64 {
        let n = copies.floor();
        let base = d.it(id).base;
        let cur = self.get(base);
        if !(n > 0.0) || cur <= 0 { return 0; }
        let k = cur.min(n as i64);
        if cur == k { self.debt.retain(|x| x.0 != base); } else if let Some(x) = self.debt.iter_mut().find(|x| x.0 == base) { x.1 = cur - k; }
        k
    }
}
