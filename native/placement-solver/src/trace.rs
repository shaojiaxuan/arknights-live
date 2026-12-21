//! The per-step state record of tools/jsref.mjs --trace (stateS), for differential testing. JSON-encoded sub-objects of
//! the JS record (meta, counters, round, stats, cmd …) are emitted as objects; the checker parses the JS strings.
use crate::econ::tabs::Tabs;
use crate::game::*;
use serde_json::{json, Value};

impl<'d> Game<'d> {
    fn piece_json(&self, p: &Option<Piece>) -> Value {
        match p {
            None => Value::Null,
            Some(p) => json!([p.uid, p.kind.as_str(), self.id_str(p), p.dir.map(|d| d.as_str()), p.items.iter().map(|x| json!([x.uid, self.d.it(x.id).id])).collect::<Vec<_>>(), p.pool_copies, p.bought_round, p.count, p.owner_uid, Value::Object(p.meta.clone())]),
        }
    }
    pub fn id_str(&self, p: &Piece) -> String { match p.kind { Kind::Chess => self.d.ch(p.id).id.clone(), Kind::Item => self.d.it(p.id).id.clone(), Kind::Token => self.d.token_ids[p.id as usize].clone() } }
    pub fn state_json(&mut self, _tabs: &Tabs) -> Value {
        let d = self.d;
        let slots: Vec<Value> = self.shop.slots.clone().iter().map(|s| match s { None => Value::Null, Some(s) => { let price = self.price_of(s); json!([s.kind.as_str(), if s.kind == Kind::Chess { d.ch(s.id).id.clone() } else { d.it(s.id).id.clone() }, if s.sold { 1 } else { 0 }, price, {"basePrice": s.base_price, "frozen": s.frozen}]) } }).collect();
        let board: Vec<Value> = self.board.v.iter().map(|(k, p)| { let mut v = vec![json!(key_str(*k))]; if let Value::Array(a) = self.piece_json(&Some(p.clone())) { v.extend(a); } Value::Array(v) }).collect();
        let bonds: Vec<Value> = d.bond_ids.iter().filter_map(|&b| self.bonds[b as usize].filter(|s| s.count != 0.0 || s.layers != 0.0 || s.active).map(|s| json!([d.bond(b).id, s.count, s.tier, s.layers, s.active]))).collect();
        let rc = { let mut o = serde_json::Map::new(); o.insert("refreshes".into(), json!(self.rc.refreshes)); o.insert("buys".into(), json!(self.rc.buys)); o.insert("sells".into(), json!(self.rc.sells)); o.insert("spent".into(), json!(self.rc.spent)); o.insert("gainedChess".into(), json!(self.rc.gained_chess)); o.insert("arts".into(), json!(self.rc.arts)); for (k, v) in &self.rc.extra { o.insert(k.clone(), json!(v)); } Value::Object(o) };
        let s = &self.stats;
        let stats = json!({"dmgDealt": s.dmg_dealt, "kills": s.kills, "leaks": s.leaks, "gold": s.gold, "refreshes": s.refreshes, "merges": s.merges, "itemMerges": s.item_merges, "itemsEquipped": s.items_equipped, "bossDamage": s.boss_damage, "lpLost": s.lp_lost, "buys": s.buys, "sells": s.sells, "perfectRounds": s.perfect_rounds, "fundsGained": s.funds_gained, "healing": s.healing, "perfectStreak": s.perfect_streak});
        let cmd = json!({"c": self.command.as_ref().map(|c| json!({"bandId": c.band_id, "currentEffectId": c.current_effect_id, "records": c.records.iter().map(|r| (r.effect_id.clone(), json!({"currentCost": r.current_cost, "used": r.used, "round": r.round, "readyRound": r.ready_round, "totalUsed": r.total_used}))).collect::<serde_json::Map<_, _>>(), "swapped": c.swapped})), "m": self.command_marks, "d": self.command_drafts, "x": []});
        json!({
            "ph": self.phase.as_str(), "f": self.funds, "pf": self.pending_funds, "lp": self.lp, "cap": self.deploy_cap(), "dc": self.deploy_count(),
            "shop": [self.shop.level, self.shop.upgrade_price, self.shop.free_refreshes, self.shop.frozen, Value::Null, slots],
            "board": board,
            "hand": self.hand.iter().map(|p| self.piece_json(p)).collect::<Vec<_>>(),
            "temp": self.temp.iter().map(|p| self.piece_json(p)).collect::<Vec<_>>(),
            "bonds": bonds,
            "layers": self.layers.iter().filter(|x| x.1 != 0.0).map(|(b, v)| json!([d.bond(*b).id, v])).collect::<Vec<_>>(),
            "offers": self.offers.iter().map(|o| json!([o.tier, o.source, o.slots.iter().map(|s| json!([s.kind.as_str(), if s.kind == Kind::Chess { d.ch(s.id).id.clone() } else { d.it(s.id).id.clone() }, if s.sold { 1 } else { 0 }])).collect::<Vec<_>>()])).collect::<Vec<_>>(),
            "bounties": self.bounties.iter().map(|b| json!([b.id, b.rounds_left, b.card.get("effectId").cloned().unwrap_or(Value::Null), b.econ_pick])).collect::<Vec<_>>(),
            "eff": self.effects.iter().map(|e| json!([e.get("id"), e.get("key"), e.get("counter").cloned().unwrap_or(Value::Null), e.get("data").cloned().unwrap_or(Value::Null)])).collect::<Vec<_>>(),
            "counters": Value::Object(self.counters.clone()), "round": rc, "stats": stats,
            "econ": [Value::Object(self.econ_acc.iter().map(|(b, v)| (d.bond(*b).id.clone(), json!(v))).collect()), self.econ_bounty, self.econ_links.iter().map(|x| json!([x.0, x.1])).collect::<Vec<_>>()],
            "rng": [self.rng_setup.state(), self.rng_shop.state(), self.rng_waves.state(), self.rng_draft.state(), self.rng_bots.state(), self.rng_meta.state(), self.wrs_s],
            "uid": self.uid_seq,
            "pool": self.pool.order.iter().filter_map(|&c| { let e = self.pool.entries[c as usize].unwrap(); if e.left != e.cap { Some(json!([d.ch(c).id, e.left])) } else { None } }).collect::<Vec<_>>(),
            "ipool": self.item_debt.debt.iter().map(|(i, n)| json!([d.it(*i).id, n])).collect::<Vec<_>>(),
            "cmd": cmd,
        })
    }
}
