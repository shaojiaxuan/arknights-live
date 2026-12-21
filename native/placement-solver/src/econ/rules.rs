//! stronghold-rl/econ/rules.mjs: the battle-free rules — the snapshot of what fought (at the normal battle's options),
//! the estimated layers + 乌萨斯 temp layers + bounty coins injected at the next round start.
use super::gains::{battle_gains, Gains, Link, OpSnap};
use crate::game::*;
use crate::rng::ImulLcg;

const BOUNTY_R3: [(f64, f64); 4] = [(1.0, 0.60), (2.0, 0.20), (3.0, 0.05), (0.0, 0.15)];
const BOUNTY_LATER: [(f64, f64); 3] = [(1.0, 0.60), (3.0, 0.20), (0.0, 0.10)];

#[derive(Clone, Debug)]
pub struct Snap {
    pub round: i64,
    pub active: Vec<String>,
    pub ursus_temp: f64,
    pub convert_cap: f64,
    pub bounties: Vec<i64>, // pick rounds
    pub ops: Vec<OpSnap>,
    pub links: Vec<(u32, Vec<u32>)>,
    pub indom_active: bool,
    pub indom_layers: f64,
}

fn draw(dist: &[(f64, f64)], u: f64) -> f64 {
    let z: f64 = dist.iter().map(|x| x.1).sum();
    let mut x = u * z;
    for &(v, p) in dist { x -= p; if x <= 0.0 { return v; } }
    dist[dist.len() - 1].0
}

impl<'d> Game<'d> {
    /// snapshot(m, ps, GAR) — taken in Match._normalOpts (the rules' wrapper), after the onBattleStart dispatch
    pub fn econ_snapshot(&self, gn: &Gains) -> Snap {
        let d = self.d;
        let active: Vec<String> = d.bond_ids.iter().filter(|&&b| self.bonds[b as usize].map(|s| s.active).unwrap_or(false)).map(|&b| d.bond(b).id.clone()).collect();
        let tier_ursus = d.bid("ursusShip").and_then(|b| self.bonds[b as usize]).map(|s| s.tier).unwrap_or(0);
        let mut cap = 0.0; let mut n_ursus = 0.0; let mut extra_temp = 0.0;
        let mut per_kill = if tier_ursus >= 2 { 4.0 } else { 2.0 };
        for (_, p) in &self.board.v { if p.kind == Kind::Chess && d.ch(p.id).bond_names.iter().any(|b| b == "ursusShip") { n_ursus += 1.0; } }
        for (_, p) in &self.board.v {
            if p.kind != Kind::Chess { continue; }
            for gid in &d.ch(p.id).garrisons {
                let g = match d.garrison(gid) { Some(g) => g, None => continue };
                let bbn = |k: &str| crate::jsv::to_number(g.bb.get(k));
                let or0 = |x: f64| if x.is_nan() { 0.0 } else { x };
                if g.effect_key == "SERVER_CONVERT_TEMP_BOND_BY_BOND_CHAR" { cap += or0(bbn("count")) * n_ursus; }
                if g.effect_key == "SERVER_CONVERT_TEMP_BOND" { cap += or0(bbn("count")); }
                if g.id.starts_with("garrison_13_") { extra_temp += or0(bbn("bond_add_count")); }
                if g.id.starts_with("garrison_23_") { per_kill = crate::jsmath::max(per_kill, if tier_ursus >= 2 { bbn("ex_bond_cnt[power]") + 4.0 } else { bbn("ex_bond_cnt") + 2.0 }); }
            }
        }
        let ursus_active = active.iter().any(|b| b == "ursusShip");
        let enemies = self.wave.as_ref().map(|w| w.enemies()).unwrap_or(0.0);
        let ursus_temp = if ursus_active { 0.7 * enemies * per_kill + extra_temp } else { 0.0 };
        let bounties = self.bounties.iter().map(|b| b.econ_pick.unwrap_or(self.round)).collect();
        let ops: Vec<OpSnap> = self.board.v.iter().filter(|x| x.1.kind == Kind::Chess).map(|(k, p)| {
            let mut bonds: Vec<String> = d.ch(p.id).bond_names.clone();
            let items: Vec<u16> = p.items.iter().map(|x| x.id).collect();
            for b in crate::bonds::granted_bonds_by_morph(d, &items) { let s = d.bond(b).id.clone(); if !bonds.contains(&s) { bonds.push(s); } }
            let mut uniq: Vec<String> = vec![]; for b in bonds { if !uniq.contains(&b) { uniq.push(b); } }
            OpSnap { uid: p.uid, id: p.id, key: *k, elite: d.ch(p.id).is_golden, bonds: uniq }
        }).collect();
        let mut links = vec![];
        for o in &ops {
            let lk = &gn.traits[o.id as usize].link;
            match lk { None | Some(Link::Prep { .. }) => continue, _ => {} }
            if let Some(t) = self.econ_links.iter().find(|x| x.0 == o.uid).map(|x| x.1) { if ops.iter().any(|x| x.uid == t) { links.push((o.uid, vec![t])); } }
        }
        let indom = d.bid("indomShip").and_then(|b| self.bonds[b as usize]);
        Snap { round: self.round, active, ursus_temp, convert_cap: cap, bounties, ops, links, indom_active: indom.map(|s| s.active).unwrap_or(false), indom_layers: indom.map(|s| s.layers).unwrap_or(0.0) }
    }

    /// inject(ps, rng) — the rules' wrapper of PlayerState.startRound
    pub fn econ_inject(&mut self, gn: &Gains, wrs: &mut ImulLcg) {
        let snap = match self.econ_snap.take() { Some(s) => s, None => return };
        let total = battle_gains(gn, self.d, snap.round, &snap.ops, &snap.active, &snap.links, snap.indom_active, snap.indom_layers);
        for (b, v) in total {
            let cur = self.econ_acc_get(&b);
            let mut acc = cur + v;
            let n = acc.floor();
            if n > 0.0 {
                acc -= n;
                self.econ_acc_set(&b, acc);
                if let Some(bi) = self.d.bid(&b) { self.add_layers(bi, n, true, "est-battle"); }
            } else { self.econ_acc_set(&b, acc); }
        }
        if snap.ursus_temp > 0.0 && snap.convert_cap > 0.0 {
            if let Some(u) = self.d.bid("ursusShip") { self.add_layers(u, crate::jsmath::min(snap.ursus_temp, snap.convert_cap).floor(), false, "est-ursus"); }
        }
        for pick in snap.bounties {
            let c = draw(if pick <= 3 { &BOUNTY_R3[..] } else { &BOUNTY_LATER[..] }, wrs.next());
            if c > 0.0 { self.add_funds(c); }
            self.econ_bounty += c;
        }
    }
    pub(crate) fn econ_acc_get(&self, b: &str) -> f64 { let bi = self.d.bid(b); self.econ_acc.iter().find(|x| Some(x.0) == bi).map(|x| x.1).unwrap_or(0.0) }
    pub(crate) fn econ_acc_set(&mut self, b: &str, v: f64) {
        let bi = match self.d.bid(b) { Some(x) => x, None => return };
        if let Some(x) = self.econ_acc.iter_mut().find(|x| x.0 == bi) { x.1 = v; } else { self.econ_acc.push((bi, v)); }
    }
}
