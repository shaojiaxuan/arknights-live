//! The observation: GarrisonFarm gfexec.mjs encode (+ slotScore) ‖ cands.mjs encodeExtra ‖ encodeBans.
use super::cands::{Ctx, BONDS};
use super::tabs::Tabs;
use crate::data::CId;
use crate::game::*;

const BOSSES: [&str; 10] = ["boss_1", "boss_2", "boss_3", "boss_4", "boss_6", "boss_7", "boss_11", "boss_12", "boss_13", "boss_17"];
const RULE_LEVEL: [f64; 16] = [1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 5.0, 5.0, 5.0, 5.0, 5.0, 5.0, 5.0, 5.0];
const LEADER_PAIRS: [&str; 10] = ["1000/25", "1100/60", "700/50", "500/50", "1030/20", "800/40", "600/30", "800/30", "1000/10", "1200/30"];

/// st: the env's per-prep counters { refreshes, buys, sells, steps }
#[derive(Clone, Copy, Default, Debug)]
pub struct St { pub refreshes: i64, pub buys: i64, pub sells: i64, pub steps: i64 }

pub struct EncCache { pub base_list: Vec<CId>, pub base_idx: Vec<i32>, pub ban: Option<Vec<f32>> }

impl<'d> Game<'d> {
    pub fn enc_cache(&self) -> EncCache {
        let list = self.base_index();
        let mut idx = vec![-1i32; self.d.chess.len()];
        for (i, &b) in list.iter().enumerate() { idx[b as usize] = i as i32; }
        EncCache { base_list: list.to_vec(), base_idx: idx, ban: None }
    }
    fn is_healer(&self, c: CId) -> bool { self.d.ch(c).profession == "MEDIC" }
    /// gfexec encode(m, ps, view(m, ps), st, out)
    pub fn encode_gf(&mut self, ec: &EncCache, st: &St, out: &mut [f32]) {
        let d = self.d;
        let nb = ec.base_list.len();
        for x in out.iter_mut() { *x = 0.0; }
        // view
        let pieces = self.all_chess();
        let n = d.chess.len();
        let mut normal: Vec<i64> = vec![0; n]; let mut normal_order: Vec<CId> = vec![];
        let mut elite: Vec<bool> = vec![false; n]; let mut elite_order: Vec<CId> = vec![];
        let mut healers = 0i64;
        for &u in &pieces {
            let id = self.piece(u).unwrap().id;
            let b = d.base_chess(id);
            if d.ch(id).is_golden { if !elite[b as usize] { elite[b as usize] = true; elite_order.push(b); } } else { if normal[b as usize] == 0 { normal_order.push(b); } normal[b as usize] += 1; }
            if self.is_healer(id) { healers += 1; }
        }
        let owned = |b: usize| elite[b] || normal[b] > 0;
        let hand_free = self.hand.iter().filter(|x| x.is_none()).count() as f64;
        let r = self.round;
        let mut o = 0usize;
        let mut g = |out: &mut [f32], o: &mut usize, x: f64| { out[*o] = x as f32; *o += 1; };
        g(out, &mut o, r as f64 / 14.0);
        for i in 1..=15 { g(out, &mut o, if r == i { 1.0 } else { 0.0 }); }
        let up = crate::jsmath::max(0.0, self.shop.upgrade_price);
        g(out, &mut o, self.funds / 20.0); g(out, &mut o, self.lp / 40.0); g(out, &mut o, self.shop.level as f64 / 6.0); g(out, &mut o, up / 15.0);
        g(out, &mut o, self.shop.free_refreshes as f64 / 3.0); g(out, &mut o, st.refreshes as f64 / 16.0); g(out, &mut o, st.buys as f64 / 10.0); g(out, &mut o, st.sells as f64 / 3.0);
        g(out, &mut o, hand_free / 10.0); g(out, &mut o, self.deploy_cap() as f64 / 10.0); g(out, &mut o, healers as f64 / 3.0); g(out, &mut o, pieces.len() as f64 / 18.0);
        g(out, &mut o, if self.funds >= up { 1.0 } else { 0.0 }); g(out, &mut o, RULE_LEVEL[(r.min(15)) as usize] / 6.0);
        g(out, &mut o, st.steps as f64 / 40.0); g(out, &mut o, 1.0);
        o = 32;
        let fam = |b: &str| -> String { match b { "boss_8" => "boss_1", "boss_9" => "boss_2", "boss_10" => "boss_3", "boss_14" => "boss_11", "boss_15" => "boss_12", "boss_16" => "boss_13", x => x }.to_string() };
        if let Some(bid) = &self.boss_id { if let Some(i) = BOSSES.iter().position(|x| *x == fam(bid)) { out[o + i] = 1.0; } }
        o += 10;
        o += 26; // main bond: no plan (v.P null)
        for bn in BONDS.iter() {
            let s = d.bid(bn).and_then(|b| self.bonds[b as usize]);
            let (count, active, tier, layers) = s.map(|s| (s.count, s.active, s.tier as f64, s.layers)).unwrap_or((0.0, false, 0.0, 0.0));
            g(out, &mut o, count / 6.0); g(out, &mut o, if active { 1.0 } else { 0.0 }); g(out, &mut o, tier / 2.0); g(out, &mut o, crate::jsmath::min(3.0, layers / 100.0));
        }
        for &b in &normal_order { let i = ec.base_idx[b as usize]; if i >= 0 { out[o + i as usize] = (normal[b as usize] as f64 / 2.0) as f32; } }
        o += nb;
        for &b in &elite_order { let i = ec.base_idx[b as usize]; if i >= 0 { out[o + i as usize] = 1.0; } }
        o += nb;
        for k in 0..5 {
            let s = self.shop.slots.get(k).cloned().flatten();
            if let Some(s) = &s { if !s.sold && s.kind != Kind::Chess {
                let q = o + nb + 26;
                let price = self.price_of(s);
                out[q + 10] = 1.0; out[q + 11] = if price <= self.funds { 1.0 } else { 0.0 }; out[q + 2] = (price / 5.0) as f32;
            } }
            if let Some(s) = &s { if !s.sold && s.kind == Kind::Chess {
                let b = d.base_chess(s.id) as usize;
                let rec = d.ch(s.id);
                let i = ec.base_idx[b];
                if i >= 0 { out[o + i as usize] = 1.0; }
                for bd in &rec.bond_names { if let Some(bi) = BONDS.iter().position(|x| x == bd) { out[o + nb + bi] = 1.0; } }
                let q = o + nb + 26;
                let t = d.chess_tier(s.id) as f64;
                let price = self.price_of(s);
                out[q] = 1.0; out[q + 1] = (t / 6.0) as f32; out[q + 2] = (price / 5.0) as f32; out[q + 3] = if price <= self.funds { 1.0 } else { 0.0 };
                out[q + 4] = (normal[b] as f64 / 2.0) as f32; out[q + 5] = if elite[b] { 1.0 } else { 0.0 };
                out[q + 8] = if self.is_healer(s.id) { 1.0 } else { 0.0 };
                // slotScore(m, ps, v, s) / 40 (RULE_W, no plan)
                let mut sc = 3.0 * t;
                let copies = normal[b];
                if !elite[b] { if (copies + 1) as f64 >= d.merge_count(b as CId) as f64 { sc += 26.0; } else if copies >= 1 { sc += 3.0; } } else { sc -= 20.0; }
                if self.is_healer(s.id) { sc += if healers >= 1 { -25.0 } else if r >= 3 { 8.0 } else { 0.0 }; }
                for bd in &rec.bond_names {
                    let st2 = d.bid(bd).and_then(|x| self.bonds[x as usize]);
                    if let Some(st2) = st2 { if st2.count > 0.0 && !owned(b) { sc += 3.0; } }
                }
                out[q + 9] = (sc / 40.0) as f32;
            } }
            o += nb + 26 + 12;
        }
        for j in 0..HAND_SIZE {
            match &self.hand[j] {
                Some(p) if p.kind == Kind::Chess => {
                    let rec = d.ch(p.id);
                    let b = d.base_chess(p.id) as usize;
                    for bd in &rec.bond_names { if let Some(bi) = BONDS.iter().position(|x| x == bd) { out[o + bi] = 1.0; } }
                    let q = o + 26;
                    out[q] = 1.0; out[q + 1] = (d.chess_tier(p.id) as f64 / 6.0) as f32; out[q + 2] = if rec.is_golden { 1.0 } else { 0.0 }; out[q + 3] = (normal[b] as f64 / 2.0) as f32;
                    out[q + 5] = if self.is_healer(p.id) { 1.0 } else { 0.0 };
                    out[q + 6] = (p.items.len() as f64 / 2.0) as f32; out[q + 7] = ((r - p.bought_round) as f64 / 14.0) as f32;
                }
                Some(_) => { out[o + 26 + 8] = 1.0; }
                None => {}
            }
            o += 26 + 10;
        }
    }
    /// encodeExtra(m, ps, ctx, phase, score, out, off)
    pub fn encode_extra(&self, tabs: &Tabs, ctx: &Ctx, phase: &str, score: Option<(f64, f64, f64, f64)>, out: &mut [f32]) {
        let d = self.d;
        let mut o = 0usize;
        for (_, p) in &self.board.v {
            if p.kind != Kind::Chess { continue; }
            let ix = tabs.vocab.chess_idx[d.base_chess(p.id) as usize] as usize;
            let h = match &tabs.vocab.hslot { Some(hs) => hs[ix], None => ix % 64 }; // V.hslot ? V.hslot[ix] : ix % 64
            out[o + h] += 0.5;
        }
        o += 64;
        for p in self.item_cards() { let i = tabs.vocab.item_idx[p.id as usize] as usize; if i > 0 { out[o + i - 1] += 1.0; } }
        o += tabs.vocab.items.len();
        let f = |x: f64| x as f32;
        out[o] = f(self.deploy_count() as f64 / crate::jsmath::max(1.0, self.deploy_cap() as f64)); out[o + 1] = f(self.deploy_cap() as f64 / 10.0);
        out[o + 2] = f(self.hand.iter().filter(|x| x.is_none()).count() as f64 / 10.0);
        out[o + 3] = f(self.offers.len() as f64 / 2.0); out[o + 4] = if phase == "econ" { 1.0 } else { 0.0 }; out[o + 5] = if phase == "offer" { 1.0 } else { 0.0 }; out[o + 6] = if phase == "card" { 1.0 } else { 0.0 };
        let (t, dm, sv, pn) = score.unwrap_or((0.0, 0.0, 0.0, 0.0));
        let z = |x: f64| if x != 0.0 && !x.is_nan() { x } else { 0.0 };
        out[o + 7] = f(z(t) / 50.0); out[o + 8] = f(z(dm) / 50.0); out[o + 9] = f(z(sv) / 10.0); out[o + 10] = f(z(pn) / 5.0);
        let mut items = 0usize; for (_, p) in &self.board.v { if p.kind == Kind::Chess { items += p.items.len(); } } out[o + 11] = f(items as f64 / 10.0);
        out[o + 12] = f(self.bounties.len() as f64 / 3.0); out[o + 13] = f(self.funds / 30.0); out[o + 14] = f(self.round as f64 / 14.0); out[o + 15] = 1.0;
        o += 16;
        match LEADER_PAIRS.iter().position(|x| *x == ctx.pair) { Some(li) => out[o + li] = 1.0, None => out[o + 10] = 1.0 }
    }
    /// encodeBans: per bond greyed / live share, per vocab chess banned (fixed for the match)
    pub fn encode_bans(&self, tabs: &Tabs) -> Vec<f32> {
        let d = self.d;
        let mut f = vec![0f32; Self::ban_size(tabs)];
        let off: Vec<u8> = self.disabled_bonds.iter().chain(self.static_inactive_bonds.iter()).copied().collect();
        let mut tot = [0f64; 26]; let mut live = [0f64; 26];
        for &id in &d.visible_chess {
            let rec = d.ch(id);
            if rec.is_golden { continue; }
            let in_pool = self.pool.has(id);
            for b in &rec.bond_names { if let Some(i) = BONDS.iter().position(|x| x == b) { tot[i] += 1.0; if in_pool { live[i] += 1.0; } } }
        }
        for (i, bn) in BONDS.iter().enumerate() {
            f[i] = if d.bid(bn).map(|b| off.contains(&b)).unwrap_or(false) { 1.0 } else { 0.0 };
            f[26 + i] = if tot[i] != 0.0 { (live[i] / tot[i]) as f32 } else { 0.0 };
        }
        for (i, id) in tabs.vocab.chess.iter().enumerate() {
            let c = match d.cid(id) { Some(c) => c, None => continue };
            if self.banned_chess.contains(&d.base_chess(c)) { f[52 + i] = 1.0; }
        }
        f
    }
}
