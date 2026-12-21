//! bot.js sellWeakestHand and what it reads: context() (ownedBonds, fieldModel's flyTotal / armour, bondPlan with its
//! per-seat focus memory `_botFocus` / `_botFocusId`, copyCounts), pieceValue (unitBase + bondValue), faKeeps.
//! The env's seat: one of env::PORTED_BANDS (复奏 / 阿米娅 / 华法琳 / 小贾斯汀: none has band bonds — bands.json bondIds [] —, none
//! is the 杰西卡 seat: pagerKeeps / pagerSeat false), no advisor plan
//! (planProtected / planSells / planUnitWeight off), solo (no teammates). resolveTemp and freeHandSlot call it with the
//! default options (keepPairs; the env never passes keepFresh / keepCarriers / handOnly / below).
use crate::data::{BId, CId};
use crate::game::*;
use crate::jsv;

const TIER_POWER: [f64; 7] = [0.0, 10.0, 12.5, 15.0, 18.0, 21.5, 25.0];
const CORE_LOCK: f64 = 16.0;
const CORE_MEMBER: f64 = 10.0;
const ENGINE_BONUS: f64 = 10.0;
const ARMOR_WEIGHT: f64 = 10.0;

/// FOCUS_PRIOR (solo)
fn focus_prior(id: &str) -> f64 {
    match id { "sargonShip" => 7.0, "kjeragShip" => 5.0, "lateranoShip" => 0.8, "victoriaShip" => 0.6, "kazimierzShip" => -1.2, "egirShip" => -3.0, "siracusaShip" => -3.4, "yanShip" => -6.0, _ => 0.0 }
}

/// ownedBonds: distinct owned members per bond (insertion order) and the owned bases
pub struct Owned { pub counts: Vec<(BId, f64)>, pub bases: Vec<CId> }
impl Owned { fn get(&self, b: BId) -> f64 { self.counts.iter().find(|x| x.0 == b).map(|x| x.1).unwrap_or(0.0) } }

pub struct SellCtx { focus: Option<BId>, second: Option<BId>, copies: Vec<(CId, i64)>, fly: f64, model: std::rc::Rc<crate::bot::Model> }

impl<'d> Game<'d> {
    fn owned_bonds(&self, exclude: Option<u32>) -> Owned {
        let mut counts: Vec<(BId, f64)> = vec![];
        let mut bases: Vec<CId> = vec![];
        for uid in self.all_chess() {
            if Some(uid) == exclude { continue; }
            let id = self.piece(uid).unwrap().id as CId;
            let base = self.d.base_chess(id);
            if bases.contains(&base) { continue; }
            bases.push(base);
            for &b in &self.d.ch(id).bonds { if let Some(x) = counts.iter_mut().find(|x| x.0 == b) { x.1 += 1.0; } else { counts.push((b, 1.0)); } }
        }
        Owned { counts, bases }
    }
    /// Match.bondPlayable
    fn bond_playable(&self, b: BId) -> bool {
        self.bond_live(b) && !(self.d.regulation_bond_draw() && self.d.bond(b).is_core && self.disabled_bonds.contains(&b))
    }
    /// botBondGroups.js botBondUnavailable
    pub fn bot_bond_unavailable(&self, b: BId) -> bool {
        self.d.mode_inactive_bonds.contains(&b) || (self.d.regulation_bond_draw() && !self.bond_playable(b))
    }
    /// bondPlan(m, ps, owned): cached per (round, shop level, owned counts, reservations, main) on the seat; the focus is
    /// remembered across rounds (`_botFocusId`, focusBond's commitment bonus)
    fn bond_plan(&mut self, owned: &Owned) -> (Option<BId>, Option<BId>) {
        // main: planMain (no plan) ?? bandMain (no ported band has band bonds; not the 杰西卡 seat) = null
        let key = format!("{}|{}|{}||null", self.round, self.shop.level,
            owned.counts.iter().map(|(b, k)| format!("{}{}", self.d.bond(*b).id, crate::jsmath::num_to_string(*k))).collect::<Vec<_>>().join(","));
        if let Some((k, f, s)) = &self.bot_focus { if *k == key { return (*f, *s); } }
        // bondPoolStats
        let max_tier = 6.min(self.shop.level + 1);
        let mut reach: Vec<(BId, f64)> = vec![];
        let mut supply: Vec<(BId, f64)> = vec![];
        for &id in &self.pool.order {
            let e = match self.pool.entries[id as usize] { Some(e) => e, None => continue };
            if !(e.left > 0) { continue; }
            let c = self.d.ch(id);
            let reachable = c.tier.map(|t| t <= max_tier).unwrap_or(false) && !owned.bases.contains(&self.d.base_chess(id));
            for &b in &c.bonds {
                if let Some(x) = supply.iter_mut().find(|x| x.0 == b) { x.1 += e.left as f64; } else { supply.push((b, e.left as f64)); }
                if reachable { if let Some(x) = reach.iter_mut().find(|x| x.0 == b) { x.1 += 1.0; } else { reach.push((b, 1.0)); } }
            }
        }
        let get = |v: &Vec<(BId, f64)>, b: BId| v.iter().find(|x| x.0 == b).map(|x| x.1).unwrap_or(0.0);
        // focusBond
        let prev = self.bot_focus_id;
        let mut focus: Option<BId> = None;
        let mut best_s = 0.0;
        for &id in &self.d.bond_ids {
            let b = self.d.bond(id);
            if !b.is_core || self.bot_bond_unavailable(id) { continue; }
            let k = owned.get(id);
            if k == 0.0 { continue; }
            let s = k * 10.0 + crate::jsmath::min(4.0, get(&reach, id)) + crate::jsmath::min(6.0, self.layers_of(id) / 10.0)
                + (if Some(id) == prev { if k >= 3.0 { CORE_LOCK } else { 6.0 } } else { 0.0 }) - 0.0 + crate::jsmath::min(0.9, get(&supply, id) / 100.0)
                + focus_prior(&b.id);
            if s > best_s { best_s = s; focus = Some(id); }
        }
        // secondBond
        let mut second: Option<BId> = None;
        let mut best_k = 0.0;
        for &id in &self.d.bond_ids {
            if Some(id) == focus || self.bot_bond_unavailable(id) { continue; }
            let b = self.d.bond(id);
            if b.raw.get("thresholdTemplate").and_then(|x| x.as_str()) == Some("count_threshold_downward") || b.thresholds.is_empty() { continue; }
            let k = owned.get(id);
            if k == 0.0 { continue; }
            let next = b.thresholds.iter().copied().find(|&t| t > k);
            let s = k * 10.0 + (if next.map(|n| n - k <= 1.0).unwrap_or(false) { 5.0 } else { 0.0 }) + (if b.is_core { 0.0 } else { 2.0 });
            if s > best_k { best_k = s; second = Some(id); }
        }
        if focus.is_some() { self.bot_focus_id = focus; }
        self.bot_focus = Some((key, focus, second));
        (focus, second)
    }
    /// bot.js context(m, ps) — the parts sellWeakestHand reads (keeperBases / roles / teammateBonds have no effect here)
    fn sell_ctx(&mut self) -> SellCtx {
        let owned = self.owned_bonds(None);
        let model = self.field_model();
        let (focus, second) = self.bond_plan(&owned);
        let mut copies: Vec<(CId, i64)> = vec![];
        for uid in self.all_chess() {
            let id = self.piece(uid).unwrap().id as CId;
            if self.d.ch(id).is_golden { continue; }
            let b = self.d.base_chess(id);
            if let Some(x) = copies.iter_mut().find(|x| x.0 == b) { x.1 += 1; } else { copies.push((b, 1)); }
        }
        let fly = model.routes.iter().filter(|r| r.fly).fold(0.0, |s, r| s + r.n);
        SellCtx { focus, second, copies, fly, model }
    }
    /// traitsOf(m, c).recurring
    fn recurring_traits(&self, c: CId) -> i64 {
        let mut n = 0;
        for gid in &self.d.ch(c).garrisons {
            let g = match self.d.garrison(gid) { Some(g) => g, None => continue };
            let ek = match g.raw.get("effectKey").and_then(|x| x.as_str()) { Some(s) => s, None => continue };
            let ev = g.raw.get("eventType").and_then(|x| x.as_str()).unwrap_or("");
            if (ek.contains("BOND") || ek.contains("LAYER")) && ["SERVER_PREP_START", "SERVER_PREP_FIN", "SERVER_REFRESH_SHOP"].contains(&ev) { n += 1; }
        }
        n
    }
    /// engineFor(m, c, bond)
    fn engine_for(&self, c: CId, bond: Option<BId>) -> bool {
        let bond = match bond { Some(b) => b, None => return false };
        if self.d.no_layers(bond) { return false; } // 0.4.1: !layerCredit(m.gd, bond)
        let name = &self.d.bond(bond).name;
        for gid in &self.d.ch(c).garrisons {
            let g = match self.d.garrison(gid) { Some(g) => g, None => continue };
            let text = &g.desc;
            if g.raw.get("eventType").and_then(|x| x.as_str()) == Some("SERVER_GAIN") || !text.contains("层数+") { continue; }
            let own = ["自身所属盟约", "自身所属的盟约", "自身已激活盟约", "自身已激活的盟约"].iter().any(|p| text.contains(p));
            if (!name.is_empty() && text.contains(&format!("【{}】", name))) || (own && self.d.ch(c).bonds.contains(&bond)) { return true; }
        }
        false
    }
    /// unitBase(m, piece, ctx)
    fn unit_base(&self, p: &Piece, ctx: &SellCtx) -> f64 {
        let c = p.id as CId;
        let rec = self.d.ch(c);
        let pw = TIER_POWER[rec.tier.unwrap_or(1).clamp(1, 6) as usize];
        let pw = if rec.is_golden { pw * 1.9 } else { pw };
        let mut v = pw + p.items.len() as f64 * 5.0 + 0.25 * 0.0;
        if self.round <= 11 { v += self.recurring_traits(c) as f64 * 4.0; }
        if self.round < self.d.boss_round() && self.engine_for(c, ctx.focus) { v += ENGINE_BONUS; }
        let ak = rec.raw.get("attackKind").and_then(|x| x.as_str());
        let healer = crate::bot::is_healer(self.d, c);
        if ak == Some("none") && !healer { v -= 6.0; }
        if ctx.fly > 0.0 && crate::bot::hits_fly(self.d, c) { v += 2.0; }
        if !healer { v += ARMOR_WEIGHT * (crate::bot::armor_fit(self.d, &ctx.model, c) - 0.6); }
        v
    }
    /// bondValue(m, c, owned, focus, second)
    fn bond_value(&self, c: CId, owned: &Owned, focus: Option<BId>, second: Option<BId>) -> f64 {
        let mut v = 0.0;
        let committed = focus.map(|f| owned.get(f) >= 3.0).unwrap_or(false);
        for &b in &self.d.ch(c).bonds {
            let bond = self.d.bond(b);
            if self.bot_bond_unavailable(b) { continue; }
            let n = owned.get(b);
            let th: Vec<f64> = if !bond.thresholds.is_empty() { bond.thresholds.clone() } else { vec![{ let a = jsv::to_number(bond.raw.get("activeCount")); if a != 0.0 && !a.is_nan() { a } else { 2.0 } }] };
            let w = if bond.is_core { 1.4 } else { 1.0 };
            v += (2.0 + n * 2.0) * w;
            let hits = th.contains(&(n + 1.0));
            if hits { v += 10.0 * w; } else if th.iter().any(|&t| t > n + 1.0 && t - (n + 1.0) <= 1.0) { v += 3.0 * w; }
            if bond.raw.get("thresholdTemplate").and_then(|x| x.as_str()) == Some("count_threshold_downward") { v -= if n > 0.0 { 12.0 } else { 0.0 }; }
            if bond.raw.get("activeType").and_then(|x| x.as_str()) == Some("MANI") {
                if let Some(f) = focus {
                    if owned.get(f) >= 1.0 && self.top_above_cap(f) && self.holds_bond_item(f) {
                        let fn_ = owned.get(f); let fth = &self.d.bond(f).thresholds;
                        v += 28.0 + 10.0 + (if fth.iter().any(|&t| t > fn_ && t <= fn_ + 2.0) { 14.0 } else { 0.0 }) + (if fn_ >= 2.0 && fn_ < *fth.last().unwrap() { CORE_MEMBER } else { 0.0 });
                    }
                }
            }
            if Some(b) == focus { v += 10.0 + (if bond.is_core && n >= 2.0 && n < *th.last().unwrap() { CORE_MEMBER } else { 0.0 }); }
            else if Some(b) == second { v += 4.0; }
            else if committed && bond.is_core && !hits { v -= 4.0; }
        }
        v
    }
    fn top_above_cap(&self, b: BId) -> bool { self.d.bond(b).thresholds.last().map(|&t| t > self.deploy_cap() as f64).unwrap_or(false) }
    fn holds_bond_item(&self, b: BId) -> bool {
        self.item_cards().iter().any(|p| {
            let r = &self.d.it(p.id as crate::data::IId).raw;
            let give = r.get("giveBondId").and_then(|x| x.as_str());
            jsv::truthy(r.get("giveBondId")) && !jsv::truthy(r.get("canGiveBond")) && give == Some(self.d.bond(b).id.as_str())
        })
    }
    /// pieceValue(m, ps, piece, ctx)
    fn piece_value(&self, p: &Piece, ctx: &SellCtx) -> f64 {
        self.unit_base(p, ctx) + self.bond_value(p.id as CId, &self.owned_bonds(Some(p.uid)), ctx.focus, ctx.second) * 0.8
    }
    fn is_mutation_cell(&self, item: &Piece) -> bool {
        self.d.it(item.id as crate::data::IId).raw.get("buffs").and_then(|x| x.as_array()).and_then(|a| a.first()).and_then(|b| b.get("key")).and_then(|k| k.as_str()) == Some("char_chess_transformation_equip")
    }
    /// faKeeps(m, ps, p)
    fn fa_keeps(&self, p: &Piece) -> bool {
        if !p.items.is_empty() { return true; }
        let c = p.id as CId;
        self.d.ch(c).bonds.iter().any(|&b| self.d.bond(b).raw.get("countMode").and_then(|x| x.as_str()) == Some("BOARD_AND_DECK")) || self.recurring_traits(c) > 0
    }
    /// bot.js sellWeakestHand(m, ps, { keepPairs, handOnly }) (below = ∞, no keepFresh / keepCarriers)
    pub fn sell_weakest_hand(&mut self, keep_pairs: bool, hand_only: bool) -> bool {
        let ctx = self.sell_ctx();
        let fa_kept = self.bot_fa_hunt == Some(self.round);
        let list: Vec<Piece> = if hand_only { self.hand.iter().flatten().cloned().collect() } else { self.temp.iter().chain(self.hand.iter()).flatten().cloned().collect() };
        let mut worst: Option<u32> = None;
        let mut worst_v = f64::INFINITY;
        for p in &list {
            if p.kind != Kind::Chess || p.items.iter().any(|it| it.kind == Kind::Item && self.is_mutation_cell(it)) { continue; }
            if fa_kept && self.fa_keeps(p) { continue; }
            let base = self.d.base_chess(p.id as CId);
            if keep_pairs && !self.d.ch(p.id as CId).is_golden && ctx.copies.iter().find(|x| x.0 == base).map(|x| x.1).unwrap_or(0) >= 2 { continue; }
            let v = self.piece_value(p, &ctx);
            if v < worst_v { worst_v = v; worst = Some(p.uid); }
        }
        match worst { None => false, Some(uid) => self.sell(uid).is_ok() }
    }
}
