//! effectsMeta.js EffectDispatcher + the ctx helpers + every prep-side handler reachable with V3_1 / the ported bands (env::PORTED_BANDS)
//! (garrisons/meta.js, builtinMeta.js items & effects & passbook, bonds/core.js 维多利亚 / 谢拉格, bonds/addon/meta.js,
//! the command passives and the band prep keys — crate::command —, content/choices.js). Dispatch order: [onPrice: the priced chess's 特质] → globals → band →
//! bonds (gd.bondIds) → garrisons → equipped items → persistent effects; nesting capped at MAX_DEPTH = 6.
use crate::data::{BId, CId, IId};
use crate::ev::{Ev, Hook};
use crate::game::*;
use crate::jsv;
use serde_json::{json, Value};

const MAX_DEPTH: u32 = 6;

#[derive(Clone, Debug)]
pub enum Src {
    Global(&'static str),
    Band,
    Bond(BId),
    Garrison { piece: Piece, gid: u16, area: &'static str, copied_from: Option<Piece>, trigger: bool },
    Item { piece: Piece, holder: Option<u32> },
    Effect { r: Value },
    Choice { card: Value },
}
impl Src {
    pub fn key(&self, g: &Game) -> String {
        match self {
            Src::Global(n) => format!("global:{}", n),
            Src::Band => format!("band:{}", g.band_id.as_deref().unwrap_or("")),
            Src::Bond(b) => format!("bond:{}", g.d.bond(*b).id),
            Src::Garrison { gid, .. } => format!("garrison:{}", g.d.garrisons[*gid as usize].effect_key),
            Src::Item { piece, .. } => format!("item:{}", item_key(&g.d.it(piece.id).id)),
            Src::Effect { r } => r.get("key").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            Src::Choice { card } => format!("choice:{}", card.get("id").and_then(|x| x.as_str()).unwrap_or("")),
        }
    }
}
/// gamedata.js itemKey: strip _a / _b
pub fn item_key(id: &str) -> String { if id.ends_with("_a") || id.ends_with("_b") { id[..id.len() - 2].to_string() } else { id.to_string() } }

const GARRISON_KEYS: &[&str] = &[
    "SERVER_ADD_BOND", "SERVER_ADD_BOND_METHOD", "SERVER_ADD_BOND_ACTIVATED_MOST_LAYER", "SERVER_ADD_BOND_IN_HAND", "SERVER_ADD_BOND_POSITION",
    "SERVER_ADD_BOND_ROUND_COIN_COST", "SERVER_ADD_REFRESH_CNT_MULTIPLIER_BOND_LAYER", "SERVER_GAIN_BOND_LAYER_BY_REFRESH_CNT", "SERVER_CHESS_PRICE",
    "SERVER_GAIN_EQUIP", "SERVER_GAIN_FREE_REFRESH_COUNT", "SERVER_POOL_EQUIP", "SERVER_POOL_CHAR", "SERVER_MOST_BOND", "SERVER_ONCE_GOLD",
    "SERVER_SELL_CHESS_GAIN_SPECIAL_GOODS", "SERVER_TRIGGER_ANOTHER", "SERVER_TRIGGER_FRONT_COUNT", "SERVER_FRONT_SAME_EFFECT_PREP_FIN",
    "SERVER_SELF_SELL_PRICE_DELTA", "SERVER_SELF_SELL_PRICE_FIXED", "SERVER_GAIN_RANDOM_EQUIP", "SERVER_GAIN_SPECIAL_REFRESH_BOND_CHAR",
    "SERVER_UPGRADE_SELF_EQUIP", "SERVER_ADD_BOND_UPGRADE_LAYER", "SERVER_GAIN_FREE_REFRESH_UPGRADE_COUNT", "SERVER_ADD_ACTIVATED_BOND_BY_ALIVE_CHAR",
    "SERVER_CONVERT_TEMP_BOND", "SERVER_CONVERT_TEMP_BOND_BY_BOND_CHAR", "SERVER_ADD_BOND_BOARD_SELL_PRICE", "SERVER_ADD_BOND_POSITION_COUNT_SELL_PRICE",
    "SERVER_ADD_BOND_BOARD_EQUIP_CHAR", "SERVER_ADD_BOND_CHESS_ALL",
];
/// handler hook of a garrison handler: `onRefresh` / `onPrice` / `onSold` / `onBattleResult` handlers name their hook,
/// the rest are `run` (any hook their garrison's eventType maps to)
fn garrison_named_hook(key: &str) -> Option<Hook> {
    match key {
        "SERVER_GAIN_BOND_LAYER_BY_REFRESH_CNT" => Some(Hook::Refresh),
        "SERVER_CHESS_PRICE" => Some(Hook::Price),
        "SERVER_SELL_CHESS_GAIN_SPECIAL_GOODS" => Some(Hook::Sold),
        "SERVER_ADD_ACTIVATED_BOND_BY_ALIVE_CHAR" => Some(Hook::BattleResult),
        // 0.4.1 garrisons/meta.js: the temp-layer converters run at onPrepStart (the temp layers live until then)
        "SERVER_CONVERT_TEMP_BOND" | "SERVER_CONVERT_TEMP_BOND_BY_BOND_CHAR" => Some(Hook::PrepStart),
        _ => None,
    }
}
fn has_garrison_handler(key: &str) -> bool { GARRISON_KEYS.contains(&key) }
/// effectsMeta.js _garrisonHooks: a handler's `garrisonHooks()` replaces its garrison's eventType hook (0.4.1: the
/// temp-layer converters, SERVER_BATTLE_FIN in the data, run at onPrepStart)
fn garrison_hooks_override(key: &str) -> Option<Hook> {
    match key { "SERVER_CONVERT_TEMP_BOND" | "SERVER_CONVERT_TEMP_BOND_BY_BOND_CHAR" => Some(Hook::PrepStart), _ => None }
}

/// numbers or numeric strings of a blackboard (garrisons/meta.js num)
pub fn bnum(v: Option<&Value>, d: f64) -> f64 {
    match v {
        Some(Value::Number(n)) => { let x = n.as_f64().unwrap(); if x.is_finite() { x } else { d } }
        Some(Value::String(s)) if !s.trim().is_empty() => { let x = jsv::str_to_number(s); if x.is_finite() { x } else { d } }
        _ => d,
    }
}
/// builtinMeta int(v, d): Number.isFinite(v) ? trunc(v) : d (numbers only)
fn bint(v: Option<&Value>, d: f64) -> f64 { match v.and_then(|x| x.as_f64()) { Some(x) if x.is_finite() => x.trunc(), _ => d } }
fn ids(v: Option<&Value>) -> Vec<String> {
    let s = match v { Some(Value::String(s)) => s.clone(), Some(Value::Null) | None => String::new(), Some(x) => x.to_string() };
    s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
}
fn require_active_of(desc: &str) -> bool { if desc.contains("无需激活") { return false; } desc.contains("已激活") || desc.contains("激活且") }
fn has_key(bb: &Value, k: &str) -> bool { bb.as_object().map(|o| o.contains_key(k)).unwrap_or(false) }

/// a board piece view: (uid, row, col, dir, id, kind)
#[derive(Clone, Copy, Debug)]
pub struct BView { pub uid: u32, pub r: i32, pub c: i32, pub dir: Dir, pub id: u16, pub kind: Kind }

impl<'d> Game<'d> {
    // ======================================================================= dispatcher
    pub fn dispatch(&mut self, hook: Hook, ev: &mut Ev) { self.dispatch_skip(hook, ev, None) }

    pub fn dispatch_skip(&mut self, hook: Hook, ev: &mut Ev, skip_key: Option<&str>) {
        if self.dispatch_depth >= MAX_DEPTH { return; }
        self.dispatch_depth += 1;
        let defer = hook == Hook::PrepEnd;
        if defer { self.defer_item_merge += 1; }
        let refreshed = if hook == Hook::Refresh { Some(self.refresh_pieces()) } else { None };
        if hook == Hook::Price { self.run_garrisons(hook, ev, None); }
        // 1. globals: passbook_hold, contentb_info, bondaddon_prepend, bands_ducklord, bands_devices
        if hook == Hook::RoundStart { self.passbook_hold(); }
        if hook == Hook::PrepEnd { let r = self.round; self.counters.insert("bondaddon:prepEndedRound".into(), json!(r)); }
        // 2. band (复奏: commandMetaHandler → commandPassive)
        // (JS frames: Match.dispatch, EffectDispatcher.dispatch, _call, the bandCommands wrapper, the handler)
        if self.band_id.is_some() { self.jsf_in(5, false); self.band_handler(hook, ev); self.jsf_out(5, false); }
        // 3. bonds in gd.bondIds order (JS frames: Match.dispatch, EffectDispatcher.dispatch, _call, the handler)
        let d = self.d;
        self.jsf_in(4, false);
        for &b in &d.bond_ids {
            let id = d.bond(b).id.as_str();
            match id {
                "victoriaShip" => if matches!(hook, Hook::Layers | Hook::ActiveBonds | Hook::RoundStart | Hook::PrepStart | Hook::PrepEnd | Hook::Buy | Hook::Gain | Hook::Sold | Hook::Merge) {
                    if hook == Hook::Layers && ev.bond_id != Some(b) { continue; }
                    self.pay_reward_equips(b, "bond:victoria:hammers", "bond:victoriaShip");
                },
                "kjeragShip" => if matches!(hook, Hook::Layers | Hook::ActiveBonds | Hook::RoundStart | Hook::PrepStart | Hook::PrepEnd | Hook::Buy | Hook::Gain | Hook::Sold | Hook::Merge) {
                    if hook == Hook::Layers && ev.bond_id != Some(b) { continue; }
                    self.pay_reward_equips(b, "bond:kjerag:ice", "bond:kjeragShip");
                },
                "deputShip" => if hook == Hook::PrepEnd { self.deput_prep_end(b); },
                "visiShip" => {
                    if hook == Hook::Layers { if ev.bond_id == Some(b) { self.visi_settle(b); } }
                    else if matches!(hook, Hook::ActiveBonds | Hook::RoundStart | Hook::PrepStart | Hook::PrepEnd | Hook::Buy | Hook::Gain | Hook::Sold | Hook::Merge) { self.visi_settle(b); }
                    else if hook == Hook::Price { self.visi_price(b, ev); }
                }
                "miraShip" => {
                    if hook == Hook::Layers { if ev.bond_id == Some(b) { self.mira_settle(b); } }
                    else if matches!(hook, Hook::ActiveBonds | Hook::RoundStart | Hook::PrepStart | Hook::PrepEnd | Hook::Buy | Hook::Gain | Hook::Sold | Hook::Merge) { self.mira_settle(b); }
                    else if hook == Hook::Refresh { self.mira_refresh(b, ev); }
                }
                "skillfulShip" => if hook == Hook::Refresh { self.skillful_refresh(b, ev); },
                _ => {}
            }
        }
        self.jsf_out(4, false);
        // 4. garrisons (onPrice ran first)
        if hook != Hook::Price { self.run_garrisons(hook, ev, refreshed); }
        // 5. equipped items (snapshot of [holder, item] pairs)
        if !matches!(hook, Hook::Equip | Hook::Art | Hook::Destroy) && matches!(hook, Hook::PrepEnd | Hook::RoundStart) {
            let mut pairs: Vec<(u32, u32)> = vec![];
            for h in self.all_chess() { for it in &self.piece(h).unwrap().items { pairs.push((h, it.uid)); } }
            for (h, iu) in pairs {
                let still = self.find(h).map(|l| self.at(l).items.iter().any(|x| x.uid == iu)).unwrap_or(false);
                if !still { continue; }
                let item = self.piece(iu).unwrap().clone();
                let k = item_key(&self.d.it(item.id).id);
                if hook == Hook::PrepEnd && k == "chess_item_2_08_e" { self.item_prep_end_act_bond(&item, h); }
                if hook == Hook::RoundStart && k == "chess_item_5_04_e" && self.d.it(item.id).raw["buffs"].as_array().map(|a| a.iter().any(|b| b["key"] == "equip_round_start_upgrade_char")).unwrap_or(false) {
                    self.call_guard(|g| { g.destroy_piece(iu); g.promote(h); });
                }
            }
        }
        // 6. persistent effects (snapshot; only these hooks have handlers below)
        let refs: Vec<Value> = if matches!(hook, Hook::RoundStart | Hook::Buy | Hook::PrepEnd) { self.effects.iter().map(|e| Value::Object(e.clone())).collect() } else { vec![] };
        for r in refs {
            let key = r.get("key").and_then(|x| x.as_str()).unwrap_or("").to_string();
            if Some(key.as_str()) == skip_key { continue; }
            let id = r.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
            match key.as_str() {
                "effect:builtin_round_coin" => if hook == Hook::RoundStart {
                    let n = bint(r.get("params").and_then(|p| p.get("count")), 0.0);
                    if n > 0.0 { self.add_funds(n); }
                },
                "effect:builtin_gift" => if hook == Hook::RoundStart {
                    // solo: no teammate → the gift is dropped (removeEffect) unless the chess record is gone too
                    self.remove_effect(&id);
                },
                "effect:builtin_next_buy_golden_item" => if hook == Hook::Buy {
                    if ev.kind == Some("item") { if let Some(p) = ev.piece.clone() { if !self.d.it(p.id).is_golden && self.upgrade_item(p.uid) { self.effect_counter_down(&id, &r); } } }
                },
                "effect:builtin_next_buy_elite" => if hook == Hook::Buy {
                    if ev.kind == Some("chess") { if let Some(p) = ev.piece.clone() { if !self.d.ch(p.id).is_golden && self.promote(p.uid) { self.effect_counter_down(&id, &r); } } }
                },
                k if k.starts_with("choice:") => if hook == Hook::PrepEnd { self.tactic_prep_end(&r); },
                _ => {}
            }
        }
        if defer { self.defer_item_merge -= 1; }
        self.dispatch_depth -= 1;
    }
    /// run a handler body at depth + 0 (handlers run inside the dispatcher's depth already)
    fn call_guard<F: FnOnce(&mut Self)>(&mut self, f: F) { f(self) }

    fn effect_counter_down(&mut self, id: &str, snap: &Value) {
        let cur = self.effects.iter().find(|e| e.get("id").and_then(|x| x.as_str()) == Some(id)).and_then(|e| e.get("counter").cloned()).unwrap_or_else(|| snap.get("counter").cloned().unwrap_or(Value::Null));
        let c = match cur.as_f64() { Some(x) if x != 0.0 && !x.is_nan() => x, _ => 1.0 };
        let next = (c - 1.0).max(0.0);
        if let Some(e) = self.effects.iter_mut().find(|e| e.get("id").and_then(|x| x.as_str()) == Some(id)) { e.insert("counter".into(), json!(next)); }
        if next <= 0.0 { self.remove_effect(id); }
    }
    pub fn remove_effect(&mut self, id: &str) -> bool {
        match self.effects.iter().position(|e| e.get("id").and_then(|x| x.as_str()) == Some(id)) { Some(i) => { self.effects.remove(i); true } None => false }
    }
    /// ctx.addEffect(ref)
    pub fn add_effect(&mut self, r: serde_json::Map<String, Value>) {
        let id = match r.get("id").and_then(|x| x.as_str()) { Some(s) => s.to_string(), None => return };
        if let Some(e) = self.effects.iter_mut().find(|e| e.get("id").and_then(|x| x.as_str()) == Some(id.as_str())) { for (k, v) in r { e.insert(k, v); } return; }
        let mut e = serde_json::Map::new();
        e.insert("iconKind".into(), json!("choice"));
        e.insert("battle".into(), json!(true));
        for (k, v) in r { e.insert(k, v); }
        self.effects.push(e);
    }

    /// dispatchItem(item, holder, hook, ev): the item's own handler (onEquip / onDestroy)
    /// Match.dispatchItem (EffectDispatcher.dispatchItem, _call, the handler) (the JS frame it is, for games.json diy.draws: crate::diy::Game::jsf)
    pub fn dispatch_item(&mut self, item: &Piece, holder: Option<u32>, hook: Hook, ev: &mut Ev) { self.jsf_in(4, false); let r = self.dispatch_item_js(item, holder, hook, ev); self.jsf_out(4, false); r }
    fn dispatch_item_js(&mut self, item: &Piece, holder: Option<u32>, hook: Hook, ev: &mut Ev) {
        if self.dispatch_depth >= MAX_DEPTH { return; }
        if !self.has_item_handler(item.id) { return; }
        self.dispatch_depth += 1;
        if hook == Hook::Equip { self.item_on_equip(item, holder.unwrap(), ev); }
        self.dispatch_depth -= 1;
    }
    pub fn has_item_handler(&self, id: IId) -> bool {
        matches!(item_key(&self.d.it(id).id).as_str(), "chess_item_1_03_e" | "chess_item_1_04_e" | "chess_item_2_02_e" | "chess_item_2_05_e" | "chess_item_2_06_e" | "chess_item_2_07_e" | "chess_item_2_08_e" | "chess_item_3_11_e" | "chess_item_3_15_e" | "chess_item_4_01_e" | "chess_item_4_15_e" | "chess_item_5_02_e" | "chess_item_5_03_e" | "chess_item_5_04_e" | "chess_item_5_06_e" | "chess_item_5_09_e" | "chess_item_6_02_e")
    }

    /// refreshPieces: board chess (reading order) then hand chess, with where each stood
    fn refresh_pieces(&self) -> Vec<(Piece, &'static str)> {
        let mut out = vec![];
        for k in self.board.order() { let p = self.board.get(k).unwrap(); if p.kind == Kind::Chess { out.push((p.clone(), "board")); } }
        for p in self.hand.iter().flatten() { if p.kind == Kind::Chess { out.push((p.clone(), "hand")); } }
        out
    }

    /// investRepeat
    fn invest_repeat(&self) -> i64 {
        let b = match self.d.bid("investShip") { Some(b) => b, None => return 1 };
        let st = match self.bonds[b as usize] { Some(s) if s.active => s, _ => return 1 };
        let bond = self.d.bond(b);
        let bb = bond.raw.get("bb");
        let base = match bb.and_then(|x| jsv::int_of(x.get("count"))) { Some(c) if c > 1 => c, _ => 2 };
        let ms = bond.raw.get("layerMilestones").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|x| jsv::to_number(x.get("layer")) > 0.0));
        let hi = match ms { Some(m) => jsv::to_number(m.get("layer")), None => match bb.and_then(|x| x.get("layer")).and_then(|x| x.as_f64()) { Some(l) if l.is_finite() && l > 0.0 => l, _ => 100.0 } };
        if st.layers >= hi { base + 1 } else { base }
    }

    /// _garrisons(ps, hook, ev, refreshed)
    /// _garrisons (Match.dispatch, EffectDispatcher.dispatch, _garrisons, run, _call, the handler) (the JS frame it is, for games.json diy.draws: crate::diy::Game::jsf)
    fn run_garrisons(&mut self, hook: Hook, ev: &mut Ev, refreshed: Option<Vec<(Piece, &'static str)>>) { self.jsf_in(6, false); let r = self.run_garrisons_js(hook, ev, refreshed); self.jsf_out(6, false); r }
    fn run_garrisons_js(&mut self, hook: Hook, ev: &mut Ev, refreshed: Option<Vec<(Piece, &'static str)>>) {
        if hook == Hook::Gain || hook == Hook::Sold {
            if let Some(p) = ev.piece.clone() { if p.kind == Kind::Chess { self.run_piece_garrisons(&p, if hook == Hook::Gain { "gained" } else { "sold" }, hook, ev); } }
            return;
        }
        if hook == Hook::Price {
            if let Some(s) = ev.slot.clone() { if s.kind == Kind::Chess {
                let p = Piece { uid: 0, kind: Kind::Chess, id: s.id, items: vec![], count: None, owner_uid: None, pool_copies: 0, bought_round: 0, meta: Default::default(), dir: None, defer_merge: false, pending_fusion: false, merged_into: None };
                self.run_piece_garrisons(&p, "shop", hook, ev);
            } }
            return;
        }
        if !matches!(hook, Hook::PrepStart | Hook::RoundStart | Hook::PrepEnd | Hook::Refresh | Hook::BattleResult) { return; }
        if let Some(list) = refreshed {
            for (snap, area) in list {
                match self.find(snap.uid) {
                    Some(l @ (Loc::Board(_) | Loc::Hand(_))) => { let p = self.at(l).clone(); self.run_piece_garrisons(&p, l.area(), hook, ev); }
                    Some(_) => {}
                    None => { if let Some(m) = self.merged_pieces.iter().find(|x| x.uid == snap.uid).cloned() { self.run_piece_garrisons(&m, area, hook, ev); } }
                }
            }
            return;
        }
        // SH_LIVE_LAYERS toplayer (crate::livefix::TOPLAYER, 2026-12-14): the real game runs the 休整期结束时 traits in its piece
        // order — the 整备区 first (slot 0 → 9), then the board from the lowest row, left to right (the server's position code
        // ascending: 整备区 -9…0, board (row − 7) << 16 | col). Evidence (official-game prep ends of 12-13 / 12-14, re-done
        // in the engine from the game's state), the traits that read the layers others add (夏栎 / 星源, the most-layer bond):
        //   m06 R13 星源 (整备区) +2 went to 莱塔尼亚 218 over 灵巧 217 — before the board's 隐德来希 +12 灵巧;
        //   m02 R6 夏栎 (整备区) +1 to 精准 20 over 灵巧 19 — before 卡达★ / 淬羽赫默 on the board;
        //   m10 R8 夏栎 (整备区) +1 to 奥术 26 > 灵巧 24, the board's 夏栎 (10,6) +1 to 灵巧 after 隐德来希 (9,3) +12;
        //   m03 R4 / R5, m06 R4 / R5: 夏栎★ +2 to 奇迹 before the 卡达 / 卡达★ (+灵巧) further on — 夏栎★ (10,5) / 卡达
        //   (10,7), (10,4) / (12,5), (10,6) / (11,6), (10,8) / (11,6); m06 R6: 卡达★ (10,5) before 夏栎★ (10,6), but 星源
        //   (整备区) had lifted 奇迹 17 → 19 over 灵巧 16 first, so 夏栎★ still found 奇迹 on top (real 奇迹 +6).
        // The engine's order mismatched all seven (the board's top row first, the 整备区 last); this order matches all 269 prep ends.
        // Off (0.4.1 order): the board top row first (board.js boardOrder), then the 整备区.
        if hook == Hook::PrepEnd && crate::livefix::on(crate::livefix::TOPLAYER) {
            for i in 0..HAND_SIZE {
                let p = match &self.hand[i] { Some(p) if p.kind == Kind::Chess => p.clone(), _ => continue };
                self.run_piece_garrisons(&p, "hand", hook, ev);
            }
            let snapshot: Vec<Piece> = self.board_pos_order().into_iter().map(|k| self.board.get(k).unwrap().clone()).filter(|p| p.kind == Kind::Chess).collect();
            for p in snapshot {
                let live = self.piece(p.uid).cloned().unwrap_or(p);
                self.run_piece_garrisons(&live, "board", hook, ev);
            }
            return;
        }
        let snapshot: Vec<Piece> = self.board.order().into_iter().map(|k| self.board.get(k).unwrap().clone()).filter(|p| p.kind == Kind::Chess).collect();
        for p in snapshot {
            let live = self.piece(p.uid).cloned().unwrap_or(p);
            self.run_piece_garrisons(&live, "board", hook, ev);
        }
        for i in 0..HAND_SIZE {
            let p = match &self.hand[i] { Some(p) if p.kind == Kind::Chess => p.clone(), _ => continue };
            self.run_piece_garrisons(&p, "hand", hook, ev);
        }
    }
    /// SH_LIVE_LAYERS toplayer: the board keys in the real game's position-code order (lowest row first, then column)
    fn board_pos_order(&self) -> Vec<Key> {
        let mut ks: Vec<Key> = self.board.v.iter().map(|x| x.0).collect();
        ks.sort();
        ks
    }
    fn run_piece_garrisons(&mut self, piece: &Piece, area: &'static str, hook: Hook, ev: &mut Ev) {
        let gids = self.d.ch(piece.id).garrisons.clone();
        for gid in gids {
            let gi = match self.d.garrison_ix.get(&gid) { Some(&g) => g, None => continue };
            let g = &self.d.garrisons[gi as usize];
            let key = g.effect_key.clone();
            if !has_garrison_handler(&key) { continue; }
            let et = g.raw.get("eventType").and_then(|x| x.as_str()).unwrap_or("");
            let want = garrison_hooks_override(&key).or_else(|| Hook::of_garrison_event(et));
            if want != Some(hook) { continue; }
            if let Some(named) = garrison_named_hook(&key) { if named != hook { continue; } }
            if area == "hand" && g.raw.get("bbStr").and_then(|b| b.get("conditionkey")).and_then(|x| x.as_str()) == Some("character_target_inboard") { continue; }
            let repeat = if hook == Hook::Gain { self.invest_repeat() } else { 1 };
            let src = Src::Garrison { piece: piece.clone(), gid: gi, area, copied_from: None, trigger: false };
            for _ in 0..repeat { self.garrison_handler(&key, &src, hook, ev); }
        }
    }
    /// triggerGarrisons(piece, eventType, { asPiece })
    pub fn trigger_garrisons(&mut self, uid: u32, event_type: &str, as_uid: Option<u32>) -> i64 {
        let piece = match self.piece(uid) { Some(p) if p.kind == Kind::Chess => p.clone(), _ => return 0 };
        let hook = if event_type == "SERVER_PRICE" { None } else { Hook::of_garrison_event(event_type) };
        let hook = match hook { Some(h) => h, None => return 0 };
        if self.dispatch_depth >= MAX_DEPTH { return 0; }
        let as_piece = match as_uid { Some(a) => match self.piece(a) { Some(p) if p.kind == Kind::Chess => Some(p.clone()), _ => return 0 }, None => None };
        let selfp = as_piece.clone().unwrap_or(piece.clone());
        let mut n = 0;
        self.dispatch_depth += 1;
        for gid in self.d.ch(piece.id).garrisons.clone() {
            let gi = match self.d.garrison_ix.get(&gid) { Some(&g) => g, None => continue };
            let g = &self.d.garrisons[gi as usize];
            if g.raw.get("eventType").and_then(|x| x.as_str()) != Some(event_type) { continue; }
            let key = g.effect_key.clone();
            if !has_garrison_handler(&key) { continue; }
            let mut ev = match hook {
                Hook::Gain => Ev { piece: Some(selfp.clone()), kind: Some("chess"), source: Some("trigger".into()), ..Default::default() },
                Hook::Sold => Ev { piece: Some(selfp.clone()), gain: 0.0, ..Default::default() },
                Hook::Refresh => Ev { free: true, price: 0.0, trigger: true, ..Default::default() },
                _ => Ev { round: Some(self.round), trigger: true, ..Default::default() },
            };
            let repeat = if hook == Hook::Gain { self.invest_repeat() } else { 1 };
            let area: &'static str = match self.find(selfp.uid) { Some(l) => l.area(), None => "trigger" };
            let src = Src::Garrison { piece: selfp.clone(), gid: gi, area, copied_from: if as_piece.is_some() { Some(piece.clone()) } else { None }, trigger: true };
            // a named-hook handler only answers its own hook (onRefresh handler on SERVER_REFRESH_SHOP …)
            let ok = match garrison_named_hook(&key) { Some(h) => h == hook, None => true };
            if ok { for _ in 0..repeat { self.garrison_handler(&key, &src, hook, &mut ev); } }
            n += 1;
        }
        self.dispatch_depth -= 1;
        n
    }

    // ======================================================================= ctx helpers
    fn src_piece(src: &Src) -> &Piece { match src { Src::Garrison { piece, .. } => piece, Src::Item { piece, .. } => piece, _ => panic!("no piece") } }
    /// selfView: the live board / hand location of the source piece (with row/col on the board), else the piece itself
    fn self_view(&self, p: &Piece) -> (Piece, Option<BView>) {
        if p.uid > 0 {
            if let Some(l) = self.find(p.uid) {
                let live = self.at(l).clone();
                if let Loc::Board(k) = l { let v = BView { uid: live.uid, r: k.0, c: k.1, dir: live.dir.unwrap_or(Dir::Right), id: live.id, kind: live.kind }; return (live, Some(v)); }
                return (live, None);
            }
        }
        (p.clone(), None)
    }
    pub fn board_views(&self) -> Vec<BView> {
        self.board.order().into_iter().map(|k| { let p = self.board.get(k).unwrap(); BView { uid: p.uid, r: k.0, c: k.1, dir: p.dir.unwrap_or(Dir::Right), id: p.id, kind: p.kind } }).collect()
    }
    fn piece_at_view(&self, r: i32, c: i32) -> Option<BView> { self.board_views().into_iter().find(|v| v.r == r && v.c == c) }
    /// frontPiece(ctx, p, k)
    fn front_piece(&self, me: &BView, k: i32) -> Option<BView> { let (a, b) = me.dir.vec(); self.piece_at_view(me.r + a * k, me.c + b * k) }
    /// ctx.pieceBonds(uid, fallback): the live piece's bonds (own + morph), else the source's
    pub(crate) fn meta_bonds_uid(&self, uid: u32, fallback: Option<&Piece>) -> Vec<BId> {
        if let Some(p) = self.piece(uid) { if p.kind == Kind::Chess { return crate::bonds::piece_bonds(self.d, p); } return vec![]; }
        match fallback { Some(p) if p.uid == uid && p.kind == Kind::Chess => crate::bonds::piece_bonds(self.d, p), _ => vec![] }
    }
    fn bond_count(&self, b: BId) -> f64 { self.bonds[b as usize].map(|s| s.count).unwrap_or(0.0) }
    /// ctx.convertTempLayers(bondId, n): take up to n of the settle's temporary layers of a bond
    fn convert_temp_layers(&mut self, bond: &str, n: f64) -> f64 {
        let bi = match self.d.bid(bond) { Some(b) => b, None => return 0.0 };
        let tl = match self.temp_layers.as_mut() { Some(t) => t, None => return 0.0 };
        let i = match tl.iter().position(|x| x.0 == bi) { Some(i) => i, None => return 0.0 };
        let have = tl[i].1;
        if !(have > 0.0) || !(n > 0.0) || !n.is_finite() { return 0.0; }
        let take = have.floor().min(n.floor());
        if !(take > 0.0) { return 0.0; }
        let left = have - take;
        if left > 0.0 { tl[i].1 = left; } else { tl.remove(i); }
        take
    }
    fn add_all(&mut self, bonds: &[String], n: f64, ra: bool) -> f64 {
        if !(n > 0.0) { return 0.0; }
        let mut t = 0.0;
        for b in bonds { if let Some(bi) = self.d.bid(b) { t += self.add_layers(bi, n, ra, ""); } }
        t
    }
    fn add_all_b(&mut self, bonds: &[BId], n: f64, ra: bool) -> f64 {
        if !(n > 0.0) { return 0.0; }
        let mut t = 0.0;
        for &b in bonds { t += self.add_layers(b, n, ra, ""); }
        t
    }
    pub fn counter(&self, k: &str) -> f64 { self.counters.get(k).and_then(|x| x.as_f64()).filter(|x| x.is_finite()).unwrap_or(0.0) }
    pub fn set_counter(&mut self, k: &str, v: f64) { if v.is_finite() { self.counters.insert(k.to_string(), json!(v)); } }
    pub fn inc_counter(&mut self, k: &str, n: f64) -> f64 { let v = self.counter(k) + n; self.counters.insert(k.to_string(), json!(v)); v }
    /// ctx.incPieceCounter(uid, key): live piece, or the source copy a merge consumed during this dispatch
    fn inc_piece_counter(&mut self, uid: u32, key: &str, src_piece: &Piece) -> f64 {
        if self.find(uid).is_some() { return self.bump_piece_round_count(uid, key, 1.0); }
        if src_piece.uid == uid && src_piece.merged_into.is_some() || self.merged_pieces.iter().any(|m| m.uid == uid) {
            if let Some(i) = self.merged_pieces.iter().position(|m| m.uid == uid) {
                let round = self.round;
                let mut p = self.merged_pieces[i].clone();
                let v = self.piece_round_count(&p, key) + 1.0;
                let fresh = !matches!(p.meta.get("round"), Some(rc) if rc.get("r").and_then(|x| x.as_f64()) == Some(round as f64));
                if fresh { p.meta.insert("round".into(), json!({"r": round, "n": {}})); }
                p.meta.get_mut("round").unwrap()["n"].as_object_mut().unwrap().insert(key.to_string(), json!(v));
                self.merged_pieces[i] = p;
                return v;
            }
        }
        0.0
    }
    fn grant_free_refresh(&mut self, n: f64) -> i64 { let v = if n.is_finite() { n.trunc() } else { 0.0 }; if v > 0.0 { self.shop.free_refreshes += v as i64; } self.shop.free_refreshes }
    fn add_pending_funds(&mut self, n: f64) -> f64 { let v = if n.is_finite() { n.trunc() } else { 0.0 }; if v > 0.0 { self.pending_funds += v; v } else { 0.0 } }
    /// ctx.grantChess(id, opts)
    /// ctx.grantChess (the JS frame it is, for games.json diy.draws: crate::diy::Game::jsf)
    pub fn grant_chess(&mut self, c: CId, golden: bool, require_pool: bool, source: &str) -> Option<u32> { self.jsf_in(1, false); let r = self.grant_chess_js(c, golden, require_pool, source); self.jsf_out(1, false); r }
    fn grant_chess_js(&mut self, c: CId, golden: bool, require_pool: bool, source: &str) -> Option<u32> {
        if !self.alive { return None; }
        let id = if golden { self.d.golden_chess(c).unwrap_or(c) } else { c };
        let base = self.d.base_chess(id);
        // a pool chess needs a free copy (a 自选 piece: one of the seat's own stock — poolOf)
        if require_pool && self.pool_has(base) && self.pool_left(base) < 1 { return None; }
        self.acquire_chess(id, source, true, false)
    }
    /// ctx.grantItem(id, { requirePool })
    pub fn grant_item(&mut self, i: IId, require_pool: bool, source: &str) -> Option<u32> {
        if !self.alive { return None; }
        let defer = self.defer_item_merge > 0;
        self.acquire_item(i, source, false, defer, require_pool, false)
    }
    /// ctx.rollChess(opts) on rngMeta
    /// ctx.rollChess (the JS frame it is, for games.json diy.draws: crate::diy::Game::jsf)
    pub fn roll_chess(&mut self, max_tier: i64, tier: Option<i64>, bond: Option<BId>, filter: Option<&dyn Fn(CId) -> bool>, ignore_counts: bool, tier_exempt: &[CId]) -> Option<CId> { self.jsf_in(1, false); let r = self.roll_chess_js(max_tier, tier, bond, filter, ignore_counts, tier_exempt); self.jsf_out(1, false); r }
    fn roll_chess_js(&mut self, max_tier: i64, tier: Option<i64>, bond: Option<BId>, filter: Option<&dyn Fn(CId) -> bool>, ignore_counts: bool, tier_exempt: &[CId]) -> Option<CId> {
        let d = self.d;
        let f = |c: CId| { if let Some(b) = bond { if !d.ch(c).bonds.contains(&b) { return false; } } filter.map(|f| f(c)).unwrap_or(true) };
        // eligible: pool entries, then tier-exempt extra entries
        let mut el: Vec<(CId, i64)> = vec![];
        for &c in &self.pool.order {
            let e = self.pool.entries[c as usize].unwrap();
            if !ignore_counts && e.left <= 0 { continue; }
            match tier { Some(t) => if e.tier != t { continue; }, None => if e.tier > max_tier { continue; } }
            if !f(c) { continue; }
            el.push((c, if ignore_counts { 1 } else { e.left }));
        }
        // the seat's 自选 stock (diyStockEntries) after the pool, under the same tier gate and filter
        for (c, left, et) in self.diy_stock_entries() {
            if !ignore_counts && left <= 0 { continue; }
            match tier { Some(t) => if et != t { continue; }, None => if et > max_tier { continue; } }
            if !f(c) { continue; }
            el.push((c, if ignore_counts { 1 } else { left }));
        }
        let mut seen: Vec<CId> = vec![];
        for &c in tier_exempt {
            if seen.contains(&c) { continue; }
            seen.push(c);
            let rec = d.ch(c);
            if rec.raw.get("recruitTierExempt").and_then(|x| x.as_bool()) != Some(true) || !rec.is_hidden || rec.is_golden || rec.is_diy || self.pool.has(c) || self.chess_excluded(c) { continue; }
            let left = d.pool_copies(c);
            let et = d.chess_tier(c);
            if !ignore_counts && left <= 0 { continue; }
            match tier { Some(t) => if et != t { continue; }, None => {} } // tierExempt bypasses maxTier only
            if !f(c) { continue; }
            el.push((c, if ignore_counts { 1 } else { left }));
        }
        let total: i64 = el.iter().map(|x| x.1).sum();
        if total <= 0 { return None; }
        let mut r = self.rng_meta.next() * total as f64;
        let mut got = el.last().unwrap().0;
        for &(c, n) in &el { r -= n as f64; if r < 0.0 { got = c; break; } }
        self.diy_drawn(Some(got), "grant");
        Some(got)
    }
    /// SharedItemPool.pick(rngMeta, ids, weights)
    fn item_pick_meta(&mut self, ids: &[IId], weights: Option<&[(IId, f64)]>) -> Option<IId> {
        let mut list: Vec<IId> = vec![];
        for &id in ids { if !list.contains(&id) && self.item_can_gain(id) { list.push(id); } }
        let pairs: Vec<(IId, f64)> = list.iter().map(|&id| (id, crate::game::item_w(&self.d.it(id).id) * match weights { Some(w) => { let x = w.iter().rev().find(|p| p.0 == id).map(|p| p.1).unwrap_or(0.0); if x.is_nan() { 0.0 } else { x.max(0.0) } } None => 1.0 })).collect();
        let total: f64 = pairs.iter().map(|p| p.1.max(0.0)).sum();
        if !(total > 0.0) { return None; }
        let mut r = self.rng_meta.next() * total;
        for &(id, w) in &pairs { r -= w.max(0.0); if r < 0.0 { return Some(id); } }
        pairs.last().map(|p| p.0)
    }
    fn shop_items_range(&self, lo: i64, hi: i64) -> Vec<IId> { let mut out = vec![]; for t in lo..=hi { if (0..7).contains(&t) { out.extend(self.d.shop_items_by_tier[t as usize].iter().copied()); } } out }
    /// Match.rollItemId({ pool, tier, maxTier, shopLevel, exclude })
    pub fn roll_item_id(&mut self, pool: Option<&str>, tier: Option<i64>, max_tier: i64, shop_level: i64, exclude: &[IId]) -> Option<IId> {
        let p = pool.and_then(|id| self.d.file("choices").and_then(|c| c.get("pools")).and_then(|ps| ps.get(id))).cloned();
        let also: Vec<IId> = p.as_ref().and_then(|p| p.get("also")).and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().and_then(|s| self.d.iid(s))).collect()).unwrap_or_default();
        let with_also = |list: Vec<IId>| { let mut out = list; for &id in &also { if !out.contains(&id) { out.push(id); } } out };
        let filt = |v: Vec<IId>| v.into_iter().filter(|id| !exclude.contains(id)).collect::<Vec<_>>();
        if let Some(p) = &p {
            if p.get("kind").and_then(|x| x.as_str()) == Some("equip") {
                if let Some(w) = p.get("weighted").and_then(|x| x.as_array()).filter(|a| !a.is_empty()) {
                    let mut pairs: Vec<(IId, f64)> = w.iter().filter_map(|x| { let a = x.as_array()?; let id = self.d.iid(a.first()?.as_str()?)?; if !self.item_can_gain(id) { return None; } Some((id, jsv::to_number(a.get(1)))) }).collect();
                    for &id in &also { if !pairs.iter().any(|x| x.0 == id) { pairs.push((id, 1.0)); } }
                    let ids: Vec<IId> = filt(pairs.iter().map(|x| x.0).collect());
                    return self.item_pick_meta(&ids, Some(&pairs));
                }
                if let Some(items) = p.get("items").and_then(|x| x.as_array()).filter(|a| !a.is_empty()) {
                    let list: Vec<IId> = items.iter().filter_map(|x| x.as_str().and_then(|s| self.d.iid(s))).collect();
                    let ids = filt(with_also(list));
                    return self.item_pick_meta(&ids, None);
                }
                let list = if let Some(ts) = p.get("tiers").and_then(|x| x.as_array()).filter(|a| !a.is_empty()) {
                    let mut v = vec![]; for t in ts { if let Some(t) = t.as_i64() { if (0..7).contains(&t) { v.extend(self.d.shop_items_by_tier[t as usize].iter().copied()); } } } v
                } else { let hi = if p.get("maxTier").and_then(|x| x.as_str()) == Some("shopLevel") { 1.max(6.min(shop_level)) } else { 6 }; self.shop_items_range(1, hi) };
                let ids = filt(with_also(list));
                return self.item_pick_meta(&ids, None);
            }
        }
        let list = match tier { Some(t) => self.shop_items_range(t, t), None => self.shop_items_range(1, 1.max(6.min(max_tier))) };
        let ids = filt(list);
        self.item_pick_meta(&ids, None)
    }
    /// Match.rollPool(poolId, { shopLevel }) → (chess?, id, golden)
    /// ctx.rollPool → Match.rollPool (the JS frame it is, for games.json diy.draws: crate::diy::Game::jsf)
    pub fn roll_pool(&mut self, pool_id: &str) -> Option<(Kind, u16, bool)> { self.jsf_in(2, false); let r = self.roll_pool_js(pool_id); self.jsf_out(2, false); r }
    fn roll_pool_js(&mut self, pool_id: &str) -> Option<(Kind, u16, bool)> {
        let p = self.d.file("choices").and_then(|c| c.get("pools")).and_then(|ps| ps.get(pool_id)).filter(|v| v.is_object()).cloned()?;
        let lvl = 1.max(6.min(self.shop.level));
        let kind = p.get("kind").and_then(|x| x.as_str()).unwrap_or("");
        if kind == "equip" { return self.roll_item_id(Some(pool_id), None, 6, lvl, &[]).map(|i| (Kind::Item, i, false)); }
        if kind != "chess" { return None; }
        let free = |g: &Game, id: &str| -> Option<CId> {
            let c = g.d.cid(id)?;
            if g.chess_excluded(c) { return None; }
            let base = g.d.base_chess(c);
            if !g.pool.has(base) || g.pool.left(base) > 0 { Some(c) } else { None }
        };
        let id: Option<CId> = if let Some(w) = p.get("weighted").and_then(|x| x.as_array()).filter(|a| !a.is_empty()) {
            let pairs: Vec<(CId, f64)> = w.iter().filter_map(|x| { let a = x.as_array()?; let c = free(self, a.first()?.as_str()?)?; Some((c, jsv::to_number(a.get(1)))) }).collect();
            if pairs.is_empty() { None } else { crate::waves::weighted_pick(&mut self.rng_meta, &pairs) }
        } else if let Some(items) = p.get("items").and_then(|x| x.as_array()).filter(|a| !a.is_empty()) {
            let list: Vec<CId> = items.iter().filter_map(|x| x.as_str().and_then(|s| free(self, s))).collect();
            if list.is_empty() { None } else { let i = (self.rng_meta.next() * list.len() as f64).floor() as usize; Some(list[i]) }
        } else {
            let max_tier = if p.get("maxTier").and_then(|x| x.as_str()) == Some("shopLevel") { lvl } else { jsv::int_of(p.get("maxTier")).unwrap_or(6) };
            let min_tier = jsv::int_of(p.get("minTier")).unwrap_or(1);
            let bond = p.get("bond").and_then(|x| x.as_str()).and_then(|s| self.d.bid(s));
            let tier = jsv::int_of(p.get("tier"));
            let d = self.d;
            let f = move |c: CId| d.chess_tier(c) >= min_tier && bond.map(|b| d.ch(c).bonds.contains(&b)).unwrap_or(true);
            // the seat's 自选 stock joins the shared-pool draw, its bonds read through the seat's view
            let extra = self.diy_stock_entries();
            let id = self.pool.roll_ex(&mut self.rng_meta, max_tier, tier, Some(&f), &extra);
            self.diy_drawn(id, "grant");
            id
        };
        let id = id?;
        let golden = jsv::truthy(p.get("golden"));
        Some((Kind::Chess, if golden { self.d.golden_chess(id).unwrap_or(id) } else { id }, golden))
    }
    /// ctx.offerChess(ids, opts): label is not traced; source defaults to the dispatch source's key
    fn offer_chess(&mut self, ids: Option<Vec<CId>>, source: &str, tier: Option<i64>, picks: Option<i64>) -> bool { self.push_reward_offer(source, tier, ids, None, picks) }
    /// ctx.destroyPiece(uid)
    pub fn destroy_piece(&mut self, uid: u32) -> bool {
        let l = match self.find(uid) { Some(l) => l, None => return false };
        let mut p = self.detach(l);
        if p.kind == Kind::Chess {
            self.remove_tokens_of(p.uid);
            let mut lost = vec![];
            for it in std::mem::take(&mut p.items) { let c = it.clone(); if self.stow(it, true, None).is_none() { lost.push(c); } }
            self.return_copies(&mut p);
            self.check_item_merges(false);
            for it in lost { self.release_item_stock(&it); }
        } else if p.kind == Kind::Item { self.release_item_stock(&p); }
        self.recompute();
        true
    }
    /// ctx.unequipDirect(uid)
    fn unequip_direct(&mut self, uid: u32) -> bool {
        let l = match self.find(uid) { Some(l @ Loc::Equipped { .. }) if self.at(l).kind == Kind::Item => l, _ => return false };
        let p = self.detach(l);
        if self.stow(p, true, None).is_none() { return false; }
        self.recompute();
        true
    }
    /// PlayerAcquire.upgradeItem (in place, needs a free second copy)
    pub fn upgrade_item(&mut self, uid: u32) -> bool {
        let id = match self.piece(uid) { Some(p) if p.kind == Kind::Item => p.id, _ => return false };
        let rec = self.d.it(id);
        if rec.is_golden { return false; }
        let r = &rec.raw;
        let g = r.get("upgradeChessId").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).or_else(|| r.get("goldenId").and_then(|x| x.as_str()).filter(|s| !s.is_empty())).and_then(|s| self.d.iid(s));
        let g = match g { Some(g) => g, None => return false };
        if self.item_left(id) < 1.0 { return false; }
        self.piece_mut(uid).unwrap().id = g;
        self.recompute();
        true
    }
    /// ctx.setShopSlot(i, slot)
    fn set_shop_slot(&mut self, i: usize, slot: Option<(Kind, u16, Option<f64>, Option<bool>)>) -> bool {
        if i >= self.shop.slots.len() { return false; }
        let (kind, id, price, frozen) = match slot { None => { self.shop.slots[i] = None; return true; } Some(s) => s };
        if kind == Kind::Chess && self.chess_excluded(id) { return false; }
        let base_price = match price { Some(p) if p.is_finite() => p.trunc().max(0.0), _ => if kind == Kind::Chess { self.d.chess_price(id) } else { self.d.item_price(id) } };
        let fz = frozen.unwrap_or(self.shop.frozen);
        self.shop.slots[i] = Some(Slot { kind, id, base_price, frozen: fz, sold: false });
        true
    }

    // ======================================================================= globals / band / bonds
    fn passbook_hold(&mut self) {
        let mut walk: Vec<u32> = vec![];
        for p in self.hand.iter().chain(self.temp.iter()).flatten() {
            if p.kind != Kind::Item { continue; }
            let rec = self.d.it(p.id);
            if !rec.raw.get("buffs").and_then(|b| b.as_array()).map(|a| a.iter().any(|b| b.get("key").and_then(|k| k.as_str()) == Some("equip_destory_gain_coin"))).unwrap_or(false) { continue; }
            walk.push(p.uid);
        }
        for uid in walk {
            let id = self.piece(uid).unwrap().id;
            let params = self.d.it(id).raw.get("params");
            let delta = bint(params.and_then(|p| p.get("delta")), 1.0);
            let n = 1f64.max(bint(params.and_then(|p| p.get("n")), 1.0));
            let step = delta * n;
            if step != 0.0 { self.inc_counter(&format!("passbook:{}", uid), step); }
        }
    }
    /// commandMetaHandler: the band's prep keys read from the live row (bands/meta.js: 华法琳 prep_finish_char_bond_add_layer
    /// on onPrepEnd, crate::command), then commandPassive (复奏: promote_char_extra_award on onMerge; the item onPrice
    /// discount, none queued)
    fn band_handler(&mut self, hook: Hook, ev: &mut Ev) {
        match hook {
            Hook::PrepEnd => self.band_prep_end(),
            Hook::Merge => {
                if ev.kind == Some("chess") {
                    for (n, count) in self.command_buffs("promote_char_extra_award") {
                        let k = self.rc_bump("command:promote");
                        if k <= n { for _ in 0..count as i64 { self.push_reward_offer("command", None, None, None, None); } }
                    }
                }
            }
            Hook::Price => { if ev.kind == Some("item") { modify_price(ev, -0.0); } }
            _ => {}
        }
    }
    /// the live command skill's buffs of `key` → (n, count)
    fn command_buffs(&self, key: &str) -> Vec<(f64, f64)> {
        let eff = match self.command.as_ref().and_then(|c| c.current_effect_id.clone()) { Some(e) => e, None => return vec![] };
        let mut out = vec![];
        for b in self.d.file("bands").and_then(|x| x.as_object()).map(|o| o.values().collect::<Vec<_>>()).unwrap_or_default() {
            for s in b.get("skills").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                if s.get("effectId").and_then(|x| x.as_str()) != Some(eff.as_str()) { continue; }
                for bf in s.get("buffs").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                    if bf.get("key").and_then(|x| x.as_str()) == Some(key) { out.push((bnum(bf.get("bb").and_then(|x| x.get("n")), 0.0), bnum(bf.get("bb").and_then(|x| x.get("count")), 0.0))); }
                }
                return out;
            }
        }
        out
    }
    /// ps.round[`command:key`] += 1 (a per-round counter of the command module)
    fn rc_bump(&mut self, key: &str) -> f64 {
        let v = self.rc.extra.iter().find(|x| x.0 == key).map(|x| x.1).unwrap_or(0.0) + 1.0;
        if let Some(x) = self.rc.extra.iter_mut().find(|x| x.0 == key) { x.1 = v; } else { self.rc.extra.push((key.to_string(), v)); }
        v
    }
    fn bond_buff(&self, b: BId, key: &str) -> Option<serde_json::Map<String, Value>> {
        for bf in self.d.bond(b).raw.get("buffs").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
            let bbk = bf.get("bbStr").and_then(|s| s.get("key")).and_then(|x| x.as_str());
            if bf.get("key").and_then(|x| x.as_str()) == Some(key) || bbk == Some(key) {
                let mut p = bf.get("bb").and_then(|x| x.as_object()).cloned().unwrap_or_default();
                for (k, v) in bf.get("bbStr").and_then(|x| x.as_object()).cloned().unwrap_or_default() { p.insert(k, v); }
                return Some(p);
            }
        }
        None
    }
    /// 维多利亚 payHammers / 谢拉格 payKjeragIce: every `layer` layers pay `count` items of `pool` once
    fn pay_reward_equips(&mut self, b: BId, counter: &str, source: &str) {
        if !self.bond_active(b) { return; }
        let p = match self.bond_buff(b, "bond_layer_added_reward_equip") { Some(p) => p, None => return };
        let step = bnum(p.get("layer"), 0.0).floor();
        if !(step > 0.0) { return; }
        let due = (self.layers_of(b) / step).floor();
        let count = 240f64.min(bnum(p.get("count"), 1.0).floor().max(0.0));
        let pool = p.get("pool").and_then(|x| x.as_str()).map(|s| s.to_string());
        for _ in 0..100 {
            let paid = self.counter(counter);
            if paid >= due { break; }
            self.set_counter(counter, paid + 1.0);
            for _ in 0..count as i64 {
                let id = self.roll_item_id(pool.as_deref(), None, 6, 6, &[]);
                if let Some(id) = id { self.grant_item(id, true, source); }
            }
        }
    }
    fn deput_prep_end(&mut self, b: BId) {
        let me = match self.bonds[b as usize] { Some(s) if s.active => s, _ => return };
        let p = self.bond_buff(b, "bond_activated_add_layer").unwrap_or_default();
        let add = if me.tier >= 2 { bnum_n(p.get("more_layer"), bnum_n(p.get("layer"), 0.0)) } else { bnum_n(p.get("layer"), 0.0) };
        if !(add > 0.0) { return; }
        let active: Vec<BId> = self.d.bond_ids.iter().copied().filter(|&x| self.bonds[x as usize].map(|s| s.active).unwrap_or(false)).collect();
        for x in active { self.add_layers(x, add, true, "bond:deputShip"); }
    }
    fn settle_coins(&mut self, b: BId, counter: &str) {
        if !self.bond_active(b) { return; }
        let p = self.bond_buff(b, "bond_layer_gain_coin").unwrap_or_default();
        let step = bnum_n(p.get("layer"), 0.0); let count = bnum_n(p.get("count"), 0.0);
        if !(step > 0.0) || !(count > 0.0) { return; }
        let due = (self.layers_of(b) / step).floor();
        let paid = self.counter(counter);
        if due <= paid { return; }
        self.set_counter(counter, due);
        let gain = (due - paid) * count;
        let prep_ended = self.phase == Phase::Prep && self.counter("bondaddon:prepEndedRound") == self.round as f64;
        if prep_ended { self.add_pending_funds(gain); } else { self.add_funds(gain); }
    }
    fn visi_settle(&mut self, b: BId) {
        self.settle_coins(b, "bondaddon:visi:paid");
        // latchVisiDiscount (tier2 mode in V3_1: layer_list "80,150")
        if !self.bond_active(b) { return; }
        let p = self.bond_buff(b, "bond_goods_disc_tier2").unwrap_or_default();
        if p.get("layer_list").map(|x| !x.is_null()).unwrap_or(false) {
            let mut tiers: Vec<f64> = p["layer_list"].as_str().map(|s| s.to_string()).unwrap_or_else(|| p["layer_list"].to_string()).split(',').map(|s| jsv::str_to_number(s.trim())).filter(|x| x.is_finite()).collect();
            tiers.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let l = self.layers_of(b);
            let reached = tiers.iter().filter(|&&t| l >= t).count() as f64;
            if reached > self.counter("bondaddon:visi:disc") { self.set_counter("bondaddon:visi:disc", reached); }
        }
    }
    fn visi_price(&mut self, b: BId, ev: &mut Ev) {
        if ev.kind != Some("chess") { return; }
        let t = self.counter("bondaddon:visi:disc");
        if t <= 0.0 { return; }
        let p = self.bond_buff(b, "bond_goods_disc_tier2").unwrap_or_default();
        let disc = bnum_n(p.get("discount"), 0.0);
        if !(disc > 0.0) { return; }
        let bond = p.get("bond").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).unwrap_or("visiShip").to_string();
        let id = match &ev.slot { Some(s) => s.id, None => return };
        let bid = self.d.bid(&bond);
        if !bid.map(|x| self.d.ch(id).bonds.contains(&x)).unwrap_or(false) { return; }
        modify_price(ev, -disc * t);
    }
    fn mira_settle(&mut self, b: BId) { self.settle_coins(b, "bondaddon:mira:paid"); }
    fn mira_refresh(&mut self, b: BId, ev: &mut Ev) {
        if ev.trigger || !self.bond_active(b) { return; }
        // forceShopTier
        let st = self.bond_buff(b, "bond_layer_shop_same_tier").unwrap_or_default();
        if st.get("layer").map(|x| !x.is_null()).unwrap_or(false) && self.layers_of(b) >= bnum_n(st.get("layer"), f64::INFINITY) {
            let tier = self.shop.level;
            for i in 0..self.shop.slots.len() {
                if let Some(s) = self.shop.slots[i].clone() { if s.kind == Kind::Chess && !s.sold {
                    if let Some(id) = self.roll_chess(6, Some(tier), None, None, false, &[]) { self.set_shop_slot(i, Some((Kind::Chess, id, None, Some(s.frozen)))); }
                    break;
                } }
            }
        }
        if self.grant_free_refresh(0.0) > 0 { return; }
        let p = self.bond_buff(b, "bond_refresh_shop_next_free").unwrap_or_default();
        let chance = 0f64.max(1f64.min(bnum_n(p.get("baseprob"), 0.0) + bnum_n(p.get("prob"), 0.0) * self.layers_of(b)));
        if self.rng_meta.next() < chance { self.grant_free_refresh(1.0); }
    }
    fn skillful_refresh(&mut self, b: BId, ev: &mut Ev) {
        if ev.trigger || !self.bond_active(b) || self.rc.refreshes != 1 { return; }
        let p = self.bond_buff(b, "bond_layer_refresh_shop_award_equip").unwrap_or_default();
        if self.layers_of(b) < bnum_n(p.get("layer"), f64::INFINITY) { return; }
        let mut left = bnum_n(p.get("count"), 0.0);
        let price = bnum_n(p.get("price"), 0.0);
        for i in 0..self.shop.slots.len() {
            if left <= 0.0 { break; }
            if let Some(s) = self.shop.slots[i].clone() { if s.kind == Kind::Item && !s.sold { self.set_shop_slot(i, Some((Kind::Item, s.id, Some(price), Some(s.frozen)))); left -= 1.0; } }
        }
    }

    // ======================================================================= garrisons/meta.js
    fn garrison_handler(&mut self, key: &str, src: &Src, hook: Hook, ev: &mut Ev) {
        let (piece, gid, copied_from) = match src { Src::Garrison { piece, gid, copied_from, .. } => (piece.clone(), *gid, copied_from.clone()), _ => return };
        let g = self.d.garrisons[gid as usize].clone();
        let bb = g.raw.get("bb").cloned().unwrap_or(json!({}));
        let bbs = g.raw.get("bbStr").cloned().unwrap_or(json!({}));
        let ra = require_active_of(&g.desc);
        let event_type = g.raw.get("eventType").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let key_s = format!("garrison:{}", key);
        match key {
            "SERVER_ADD_BOND_CHESS_ALL" => {
                // V3_1_1 (镜匠 / 截云 …): the piece's own bonds +count (meta.js addAll(metaBonds(piece), count, requireActive))
                let bonds = self.meta_bonds_uid(piece.uid, Some(&piece));
                self.add_all_b(&bonds, bnum(bb.get("count"), 0.0), ra);
            }
            "SERVER_ADD_BOND" => {
                let (_, me) = self.self_view(&piece);
                if !self.row_condition(&bb, &bbs, me, copied_from.as_ref(), &event_type, &piece) { return; }
                let bonds = ids(bbs.get("bond"));
                let mut covered: Vec<String> = vec![];
                for gid2 in self.d.ch(piece.id).garrisons.clone() {
                    if let Some(g2) = self.d.garrison(&gid2) {
                        if g2.id != g.id && g2.raw.get("effectType").and_then(|x| x.as_str()) == Some("SERVER_ADD_MULTIPLE_BOND") && g2.raw.get("eventType") == g.raw.get("eventType") && g2.desc == g.desc {
                            covered.extend(ids(g2.raw.get("bbStr").and_then(|b| b.get("bond"))));
                        }
                    }
                }
                let list: Vec<String> = bonds.into_iter().filter(|b| !covered.contains(b)).collect();
                self.add_all(&list, bnum(bb.get("count"), 0.0), ra);
            }
            "SERVER_ADD_BOND_METHOD" => {
                let multi = bnum(bb.get("multi"), 1.0);
                let bonds = ids(bbs.get("bond"));
                let (_, me) = self.self_view(&piece);
                let capped = |n: f64| if has_key(&bb, "max") { n.min(bnum(bb.get("max"), 0.0)) } else { n };
                match bbs.get("add_method").and_then(|x| x.as_str()).unwrap_or("") {
                    "shoplv" => { let n = capped(self.shop.level as f64 * multi); self.add_all(&bonds, n, ra); }
                    "round_gain_char" => { let n = capped(self.rc.gained_chess as f64 * multi); self.add_all(&bonds, n, ra); }
                    "hand_count" => { let c = self.hand.iter().flatten().filter(|p| p.kind == Kind::Chess).count() as f64; let n = capped(c * multi); self.add_all(&bonds, n, ra); }
                    "same_row" => { let n = capped(self.same_row_count(me) as f64 * multi); self.add_all(&bonds, n, ra); }
                    // SH_LIVE_LAYERS difflv (crate::livefix::DIFFLV, 2026-12-14): the real game counts the distinct tiers of the
                    // board's operators of the FIRST listed bond only (维娜·维多利亚 garrison_86: 「场上每有一名不同阶的【维多利亚】
                    // 干员」) and gives that count × multi to every listed bond (【维多利亚】【奇迹】). Evidence, the official-game prep ends
                    // re-done in the engine: every round with 维娜 on the board — m06 R11 /
                    // R12, m12 R9 (one 维多利亚 tier, 维娜's 5; 奇迹 also has 复奏 or 云迹★ at tier 2 there): real 奇迹 +2, the
                    // engine +4; m10 R8 / R9 (same, + 镜匠★'s +1): real +3, the engine +5. Off: each listed bond counts its
                    // own members' tiers (upstream meta.js, as 0.4.1).
                    "same_bond_diff_lv" if crate::livefix::on(crate::livefix::DIFFLV) => {
                        let first = bonds.first().and_then(|b| self.d.bid(b));
                        let mut tiers: Vec<i64> = vec![];
                        if let Some(bi) = first {
                            for v in self.board_views() { if v.kind == Kind::Chess && self.meta_bonds_uid(v.uid, None).contains(&bi) { let t = self.d.ch(v.id).tier.unwrap_or(1); if !tiers.contains(&t) { tiers.push(t); } } }
                        }
                        let n = capped(tiers.len() as f64 * multi);
                        for b in &bonds { if self.d.bid(b).is_some() { self.add_all(&[b.clone()], n, ra); } }
                    }
                    "same_bond_diff_lv" => {
                        for b in &bonds {
                            let bi = match self.d.bid(b) { Some(x) => x, None => continue };
                            let mut tiers: Vec<i64> = vec![];
                            for v in self.board_views() { if v.kind == Kind::Chess && self.meta_bonds_uid(v.uid, None).contains(&bi) { let t = self.d.ch(v.id).tier.unwrap_or(1); if !tiers.contains(&t) { tiers.push(t); } } }
                            let n = capped(tiers.len() as f64 * multi);
                            self.add_all(&[b.clone()], n, ra);
                        }
                    }
                    _ => {}
                }
            }
            "SERVER_ADD_BOND_ACTIVATED_MOST_LAYER" => {
                // SH_LIVE_LAYERS toplayer (crate::livefix::TOPLAYER): a tie goes to the bond met first on the board in the real game's
                // piece order (lowest row first, left to right; each operator's bonds in their order), the rest after in bond id
                // order. Evidence (official-game prep ends), the three ties seen (no layers before the prep end): m03 R4 灵巧 = 奇迹,
                // 星极 (9,3) first → 奇迹 (real); m06 R4 灵巧 = 奇迹, 复奏 (10,5) before 云迹 (10,7) / 卡达 (11,6) → 奇迹;
                // m06 R3 助力 = 奇迹, 星源 (10,4) 助力 before its 奇迹 → 助力 (real 助力 +5 = 2 + 夏栎 1 + 星源 2). Off: the earlier bond id.
                let order: Vec<BId> = if crate::livefix::on(crate::livefix::TOPLAYER) {
                    let mut o: Vec<BId> = vec![];
                    for k in self.board_pos_order() {
                        let p = match self.board.get(k) { Some(p) if p.kind == Kind::Chess => p.uid, _ => continue };
                        for b in self.meta_bonds_uid(p, None) { if !o.contains(&b) { o.push(b); } }
                    }
                    for &b in &self.d.bond_ids { if !o.contains(&b) { o.push(b); } }
                    o
                } else { self.d.bond_ids.clone() };
                let mut best = None; let mut bl = -1.0;
                // topActiveBondMeta (0.4.1: a 规程 noStack bond is never the top one)
                for b in order { if !self.bond_active(b) || self.d.no_layers(b) { continue; } let l = self.layers_of(b); if l > bl { bl = l; best = Some(b); } }
                if let Some(b) = best { self.add_layers(b, bnum(bb.get("count"), 0.0), true, &key_s); }
            }
            "SERVER_ADD_BOND_IN_HAND" => {
                let n = bnum(bb.get("count"), 0.0);
                for i in 0..HAND_SIZE {
                    let p = match &self.hand[i] { Some(p) if p.kind == Kind::Chess => p.clone(), _ => continue };
                    for b in self.meta_bonds_uid(p.uid, Some(&p)) { if self.bond_active(b) { self.add_layers(b, n, true, &key_s); } }
                }
            }
            "SERVER_ADD_BOND_POSITION" | "SERVER_ADD_BOND_POSITION_COUNT_SELL_PRICE" => {
                let (_, me) = self.self_view(&piece);
                let me = match me { Some(m) => m, None => return };
                let other = if bbs.get("dir").and_then(|x| x.as_str()) == Some("behind") { self.front_piece(&me, -1) } else { self.front_piece(&me, 1) };
                let mut targets = vec![me];
                if let Some(o) = other { if o.kind == Kind::Chess && o.uid != me.uid { targets.push(o); } }
                for t in targets {
                    let n = if key == "SERVER_ADD_BOND_POSITION" { bnum(bb.get("count"), 0.0) } else {
                        let sp = self.piece(t.uid).map(|p| self.sell_price_of(p)).unwrap_or(0.0);
                        let n = sp * bnum(bb.get("multi"), 1.0);
                        if !(n > 0.0) { continue; }
                        n
                    };
                    for b in self.meta_bonds_uid(t.uid, None) { if self.bond_active(b) { self.add_layers(b, n, true, &key_s); } }
                }
            }
            "SERVER_ADD_BOND_ROUND_COIN_COST" => {
                let per = 1f64.max(bnum(bb.get("count"), 1.0));
                let spent = crate::jsmath::to_i32(self.rc.spent) as f64;
                let mut n = (spent / per).floor() * bnum(bb.get("layer"), 0.0);
                if has_key(&bb, "max") { n = n.min(bnum(bb.get("max"), 0.0)); }
                self.add_all(&ids(bbs.get("bond")), n, ra);
            }
            "SERVER_ADD_REFRESH_CNT_MULTIPLIER_BOND_LAYER" => {
                let mut n = self.rc.refreshes as f64 * bnum(bb.get("multiplier"), 0.0);
                if bnum(bb.get("max_layer"), 0.0) > 0.0 { n = n.min(bnum(bb.get("max_layer"), 0.0)); }
                self.add_all(&ids(bbs.get("bond")), n, ra);
            }
            "SERVER_GAIN_BOND_LAYER_BY_REFRESH_CNT" => {
                if ev.trigger { return; }
                if piece.uid == 0 { return; }
                let k = "garrison:SERVER_GAIN_BOND_LAYER_BY_REFRESH_CNT:refreshes";
                if self.inc_piece_counter(piece.uid, k, &piece) != bnum(bb.get("refresh_cnt"), 1.0) { return; }
                self.add_all(&ids(bbs.get("bond")), bnum(bb.get("layer"), 0.0), ra);
            }
            "SERVER_CHESS_PRICE" => {
                if let Some(p) = bb.get("price").and_then(|x| x.as_f64()) { if p.is_finite() { modify_price(ev, -p); } }
            }
            "SERVER_GAIN_EQUIP" => {
                let it = match bbs.get("chess").and_then(|x| x.as_str()).and_then(|s| self.d.iid(s)) { Some(i) => i, None => return };
                let n = 10f64.min(bnum(bb.get("count"), 1.0));
                let mut i = 0.0; while i < n { self.grant_item(it, false, &key_s); i += 1.0; }
            }
            "SERVER_GAIN_FREE_REFRESH_COUNT" => { self.grant_free_refresh(bnum(bb.get("count"), 1.0)); }
            "SERVER_POOL_EQUIP" => {
                let golden = g.id.ends_with("_b");
                let pool = bbs.get("pool").and_then(|x| x.as_str()).unwrap_or("").to_string();
                let n = 10f64.min(bnum(bb.get("count"), 1.0));
                let mut i = 0.0; while i < n { if let Some(id) = self.roll_equip(&pool, golden) { self.grant_item(id, true, &key_s); } i += 1.0; }
            }
            "SERVER_POOL_CHAR" => {
                let (_, me) = self.self_view(&piece);
                if !self.row_condition(&bb, &bbs, me, copied_from.as_ref(), &event_type, &piece) { return; }
                let pool = bbs.get("pool").and_then(|x| x.as_str()).unwrap_or("").to_string();
                let n = 10f64.min(bnum(bb.get("count"), 1.0));
                let mut i = 0.0;
                while i < n { if let Some((Kind::Chess, id, golden)) = self.roll_pool(&pool) { self.grant_chess(id, golden, true, &key_s); } i += 1.0; }
            }
            "SERVER_MOST_BOND" => {
                let (live, me) = self.self_view(&piece);
                if !self.row_condition(&bb, &bbs, me, copied_from.as_ref(), &event_type, &piece) { return; }
                // SH_DEV_FIXES=mostbond (upstream f53a69e4): the count-only bonds (countMode BOARD_ALL_CHESS, 绝技 — no member
                // operators to draw) are skipped on every trigger, the prep-start ones (机械师 garrison_174) too, so 4 elites on
                // the board no longer make 机械师 pick 绝技 and grant nothing. Off = 0.4.1: skipped on the sale trigger (伊桑) only.
                let sold = event_type == "SERVER_CHESS_SOLD";
                let skip_count_only = sold || crate::devfix::on(crate::devfix::MOSTBOND);
                let mut best: Vec<BId> = vec![]; let mut bc = 0.0;
                for &b in &self.d.bond_ids {
                    if skip_count_only && self.d.bond(b).raw.get("countMode").and_then(|x| x.as_str()) == Some("BOARD_ALL_CHESS") { continue; }
                    let c = self.bond_count(b);
                    if c > bc { bc = c; best = vec![b]; } else if c == bc && c > 0.0 { best.push(b); }
                }
                let order = if best.len() > 1 { let mut v = best.clone(); self.rng_meta.shuffle(&mut v); v } else { best };
                let no_self = g.desc.contains("自身除外") || g.desc.contains("无法获得自身");
                let _ = me; let self_base = if no_self { Some(self.d.base_chess(live.id)) } else { None };
                let max_tier = 1.max(6.min(self.shop.level));
                for bond in order {
                    let d = self.d;
                    let f = move |c: CId| self_base.map(|s| d.base_chess(c) != s).unwrap_or(true);
                    let id = self.roll_chess(max_tier, None, Some(bond), if self_base.is_some() { Some(&f) } else { None }, false, &[]);
                    if let Some(id) = id { if self.grant_chess(id, false, true, &key_s).is_some() { return; } }
                }
            }
            "SERVER_ONCE_GOLD" => { self.add_pending_funds(bnum(bb.get("count"), 0.0)); }
            "SERVER_SELL_CHESS_GAIN_SPECIAL_GOODS" => {
                let pool_id = bbs.get(&format!("pool{}", self.shop.level)).and_then(|x| x.as_str()).filter(|s| !s.is_empty()).or_else(|| bbs.get("max_pool").and_then(|x| x.as_str())).unwrap_or("").to_string();
                let pool = self.d.file("choices").and_then(|c| c.get("pools")).and_then(|p| p.get(&pool_id)).cloned();
                let tier = pool.as_ref().and_then(|p| jsv::int_of(p.get("tier")));
                let count = 1.max(self.d.reward_offer().0);
                let mut list: Vec<CId> = vec![];
                let mut i = 0;
                while i < count * 4 && (list.len() as i64) < count {
                    if let Some((Kind::Chess, id, _)) = self.roll_pool(&pool_id) { if !list.contains(&id) { list.push(id); } }
                    i += 1;
                }
                if !list.is_empty() { self.offer_chess(Some(list), &key_s, tier, None); }
                else if tier.map(|t| t != 0).unwrap_or(false) { self.offer_chess(None, &key_s, tier, None); }
            }
            "SERVER_TRIGGER_ANOTHER" => {
                let event = bbs.get("event").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).unwrap_or("SERVER_GAIN").to_string();
                let (_, me) = self.self_view(&piece);
                if bbs.get("scope").and_then(|x| x.as_str()) == Some("front") {
                    let me = match me { Some(m) => m, None => return };
                    if let Some(f) = self.front_piece(&me, 1) { if f.kind == Kind::Chess && f.uid != me.uid { self.trigger_garrisons(f.uid, &event, None); } }
                    return;
                }
                let self_uid = self.find(piece.uid).map(|_| piece.uid);
                let mut cands: Vec<BView> = self.board_views().into_iter().filter(|p| p.kind == Kind::Chess && Some(p.uid) != self_uid && self.has_event(p.id, &event)).collect();
                cands.sort_by(|a, b| b.r.cmp(&a.r).then(b.c.cmp(&a.c)));
                if let Some(c) = cands.first() { self.trigger_garrisons(c.uid, &event, None); }
            }
            "SERVER_TRIGGER_FRONT_COUNT" => {
                let (_, me) = self.self_view(&piece);
                let me = match me { Some(m) => m, None => return };
                let event = bbs.get("event").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).unwrap_or("SERVER_GAIN").to_string();
                let n = 8f64.min(bnum(bb.get("count"), 1.0));
                let mut k = 1.0;
                while k <= n {
                    if let Some(f) = self.front_piece(&me, k as i32) { if f.kind == Kind::Chess && f.uid != me.uid { self.trigger_garrisons(f.uid, &event, None); } }
                    k += 1.0;
                }
            }
            "SERVER_FRONT_SAME_EFFECT_PREP_FIN" => {
                let (_, me) = self.self_view(&piece);
                let me = match me { Some(m) => m, None => return };
                let mut target = self.front_piece(&me, 1);
                let mut i = 0;
                while i < 8 {
                    let t = match target { Some(t) if t.kind == Kind::Chess => t, _ => break };
                    let gs: Vec<String> = self.d.ch(t.id).garrisons.iter().filter_map(|x| self.d.garrison(x)).filter(|x| x.raw.get("eventType").and_then(|e| e.as_str()) == Some("SERVER_PREP_FIN")).map(|x| x.effect_key.clone()).collect();
                    if gs.is_empty() { return; }
                    if !gs.iter().all(|k| k == "SERVER_FRONT_SAME_EFFECT_PREP_FIN") { break; }
                    target = self.front_piece(&t, 1);
                    i += 1;
                }
                let t = match target { Some(t) if t.kind == Kind::Chess && t.uid != me.uid => t, _ => return };
                self.trigger_garrisons(t.uid, "SERVER_PREP_FIN", Some(me.uid));
            }
            "SERVER_SELF_SELL_PRICE_DELTA" => {
                let (_, me) = self.self_view(&piece);
                if me.is_none() { return; }
                let cur_meta = self.piece(piece.uid).map(|p| p.meta.clone()).unwrap_or(piece.meta.clone());
                let cur = cur_meta.get("sellPrice").and_then(|x| x.as_f64()).filter(|x| x.is_finite()).unwrap_or_else(|| self.d.sell_price(piece.id));
                let sb = cur_meta.get("sellBonus").and_then(|x| x.as_f64()).filter(|x| *x != 0.0 && !x.is_nan()).unwrap_or(0.0);
                let mut add = bnum(bb.get("count"), 0.0);
                if has_key(&bb, "max") { add = add.min(0f64.max(bnum(bb.get("max"), 0.0) - sb)); }
                add = add.max(0.0);
                let mut next = cur + add;
                if let Some(cap) = text_cap(&g.desc) { next = cap.min(next); }
                if next < cur { next = cur; }
                if let Some(p) = self.piece_mut(piece.uid) {
                    p.meta.insert("sellBonus".into(), json!(sb + (next - cur)));
                    p.meta.insert("sellPrice".into(), json!(next));
                }
            }
            "SERVER_SELF_SELL_PRICE_FIXED" => {
                let price = bnum(bb.get("price"), 0.0);
                if let Some(p) = self.piece_mut(piece.uid) {
                    p.meta.insert("sellPrice".into(), json!(price));
                    p.meta.insert("sellBonus".into(), json!(0));
                    p.meta.insert("sellFixed".into(), json!(true));
                }
            }
            "SERVER_GAIN_RANDOM_EQUIP" => {
                let cnt = if has_key(&bb, "count") { bnum(bb.get("count"), 1.0) } else { 1.0 }; // 0.4.1: no 两 / 二 text rule
                let n = 10f64.min(cnt.max(0.0));
                let mut i = 0.0;
                while i < n { let lvl = self.shop.level; if let Some(id) = self.roll_item_id(None, None, lvl, 6, &[]) { self.grant_item(id, true, &key_s); } i += 1.0; }
            }
            "SERVER_GAIN_SPECIAL_REFRESH_BOND_CHAR" => {
                let count = bnum(bb.get("count"), 1.0);
                if let Some(b) = bbs.get("bond").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                    if count > 0.0 { let n = count.trunc(); if n > 0.0 { if let Some(bi) = self.d.bid(b) { self.shop.bond_refresh.push((bi, n as i64)); } } }
                }
            }
            "SERVER_UPGRADE_SELF_EQUIP" => {
                let (_, me) = self.self_view(&piece);
                if me.is_none() { return; }
                let items: Vec<(u32, IId)> = self.piece(piece.uid).map(|p| p.items.iter().map(|x| (x.uid, x.id)).collect()).unwrap_or_default();
                for (iu, iid) in items {
                    let rec = self.d.it(iid);
                    if rec.is_golden { continue; }
                    let next = rec.raw.get("upgradeChessId").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).or_else(|| rec.raw.get("goldenId").and_then(|x| x.as_str()).filter(|s| !s.is_empty())).and_then(|s| self.d.iid(s));
                    let next = match next { Some(n) => n, None => continue };
                    if let Some(p) = self.piece_mut(iu) { p.id = next; }
                    if !self.unequip_direct(iu) { if let Some(p) = self.piece_mut(iu) { p.id = iid; } }
                }
            }
            "SERVER_ADD_BOND_UPGRADE_LAYER" | "SERVER_GAIN_FREE_REFRESH_UPGRADE_COUNT" => {
                let base = self.d.base_chess(copied_from.as_ref().unwrap_or(&piece).id);
                let ck = format!("garrison:upgrade:{}:{}", self.d.ch(base).id, key);
                let fired = self.counter(&ck).floor().max(0.0);
                let base_n = bnum(bb.get("count"), 0.0); let delta = bnum(bb.get("delta_count"), 0.0);
                let cap = base_n + if has_key(&bb, "max_count") { bnum(bb.get("max_count"), 0.0) } else { f64::INFINITY };
                let interval = 1f64.max(bnum(bb.get("n"), 1.0).floor());
                let give = 0f64.max((base_n + (fired / interval).floor() * delta).min(cap));
                self.inc_counter(&ck, 1.0);
                if give > 0.0 { if key == "SERVER_ADD_BOND_UPGRADE_LAYER" { self.add_all(&ids(bbs.get("bond")), give, ra); } else { self.grant_free_refresh(give); } }
            }
            "SERVER_ADD_ACTIVATED_BOND_BY_ALIVE_CHAR" => {
                // the empty battle: every fielded operator ends alive (unitsEnd of chess records)
                let living = self.battle_living_chess as f64;
                if !(living > 0.0) { return; }
                let counted = if has_key(&bb, "max_count") { living.min(bnum(bb.get("max_count"), 0.0)) } else { living };
                let n = counted * bnum(bb.get("count"), 0.0);
                if !(n > 0.0) { return; }
                let listed = ids(bbs.get("bond"));
                let bonds: Vec<BId> = if listed.len() == 1 && listed[0] == "SELF" { self.meta_bonds_uid(piece.uid, Some(&piece)).into_iter().filter(|&b| self.bond_active(b)).collect() }
                    else { listed.iter().filter_map(|b| self.d.bid(b)).filter(|&b| self.bond_active(b)).collect() };
                self.add_all_b(&bonds, n, true);
            }
            "SERVER_CONVERT_TEMP_BOND" => {
                // the last battle's temporary layers (real battles; none after an empty one), at onPrepStart
                let bond = match bbs.get("bond").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) { Some(b) => b.to_string(), None => return };
                let n = bnum(bb.get("count"), 0.0);
                if !(n > 0.0) { return; }
                let take = self.convert_temp_layers(&bond, n);
                if take > 0.0 { if let Some(bi) = self.d.bid(&bond) { self.add_layers(bi, take, false, ""); } }
            }
            "SERVER_CONVERT_TEMP_BOND_BY_BOND_CHAR" => {
                // bond: the temp pool; bond2 (else bond): the on-board operators counted; count per such operator
                let pool = match bbs.get("bond").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) { Some(b) => b.to_string(), None => return };
                let filter = bbs.get("bond2").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(|s| s.to_string()).unwrap_or_else(|| pool.clone());
                let fb = self.d.bid(&filter);
                let members = self.board_views().into_iter().filter(|v| v.kind == Kind::Chess).filter(|v| fb.map(|f| self.meta_bonds_uid(v.uid, None).contains(&f)).unwrap_or(false)).count() as f64;
                let want = members * bnum(bb.get("count"), 0.0);
                if !(want > 0.0) { return; }
                let take = self.convert_temp_layers(&pool, want);
                if take > 0.0 { if let Some(bi) = self.d.bid(&pool) { self.add_layers(bi, take, false, ""); } }
            }
            "SERVER_ADD_BOND_BOARD_SELL_PRICE" => {
                // SH_DEV_FIXES=thorns (upstream 811854b8, round 96): bbStr.bond may list several bonds (棘刺 V3_1_1 garrison_32:
                // "iberiaShip,arcaneShip"); every listed bond gets the same capped total (sum of the board's sell prices ×
                // multi, at most max), an inactive one is skipped on its own (addAll, requireActive per bond; reason = the
                // source key). Off = 0.4.1: the whole string is looked up as one bond id, which does not exist, so 棘刺
                // grants nothing.
                if crate::devfix::on(crate::devfix::THORNS) {
                    let bonds = ids(bbs.get("bond"));
                    if bonds.is_empty() { return; }
                    let mut sum = 0.0;
                    for v in self.board_views() { if v.kind == Kind::Chess { sum += self.piece(v.uid).map(|p| self.sell_price_of(p)).unwrap_or(0.0); } }
                    let mut n = sum * bnum(bb.get("multi"), 1.0);
                    if has_key(&bb, "max") { n = n.min(bnum(bb.get("max"), 0.0)); }
                    if n > 0.0 { for b in &bonds { if let Some(bi) = self.d.bid(b) { self.add_layers(bi, n, ra, &key_s); } } }
                    return;
                }
                let bond = match bbs.get("bond").and_then(|x| x.as_str()).and_then(|s| self.d.bid(s)) { Some(b) => b, None => return };
                if ra && !self.bond_active(bond) { return; }
                let mut sum = 0.0;
                for v in self.board_views() { if v.kind == Kind::Chess { sum += self.piece(v.uid).map(|p| self.sell_price_of(p)).unwrap_or(0.0); } }
                let mut n = sum * bnum(bb.get("multi"), 1.0);
                if has_key(&bb, "max") { n = n.min(bnum(bb.get("max"), 0.0)); }
                if n > 0.0 { self.add_layers(bond, n, ra, &key_s); }
            }
            "SERVER_ADD_BOND_BOARD_EQUIP_CHAR" => {
                let bonds = ids(bbs.get("bond"));
                let n = bnum(bb.get("count"), 0.0);
                if !(n > 0.0) || bonds.is_empty() { return; }
                for v in self.board_views() {
                    if v.kind != Kind::Chess { continue; }
                    if self.piece(v.uid).map(|p| p.items.is_empty()).unwrap_or(true) { continue; }
                    self.add_all(&bonds, n, ra);
                }
            }
            _ => {}
        }
        let _ = hook;
    }
    fn has_event(&self, c: CId, event: &str) -> bool { self.d.ch(c).garrisons.iter().filter_map(|x| self.d.garrison(x)).any(|g| g.raw.get("eventType").and_then(|e| e.as_str()) == Some(event)) }
    fn same_row_count(&self, me: Option<BView>) -> i64 { match me { Some(m) => self.board_views().into_iter().filter(|p| p.kind == Kind::Chess && p.r == m.r).count() as i64, None => 0 } }
    fn row_condition(&self, bb: &Value, bbs: &Value, me: Option<BView>, copied_from: Option<&Piece>, event_type: &str, piece: &Piece) -> bool {
        if let Some(from) = copied_from {
            let me_id = me.map(|m| m.id).unwrap_or(piece.id);
            if event_type == "SERVER_PREP_START" && self.d.ch(me_id).char_id.as_deref() == Some("char_128_plosis") && matches!(self.d.ch(from.id).char_id.as_deref(), Some("char_474_glady") | Some("char_2026_yu")) { return true; }
        }
        if bbs.get("conditionkey").and_then(|x| x.as_str()) == Some("character_same_row") { return self.same_row_count(me) as f64 >= bnum(bb.get("check_count"), 0.0); }
        true
    }
    fn roll_equip(&mut self, pool_id: &str, golden: bool) -> Option<IId> {
        let pool = self.d.file("choices").and_then(|c| c.get("pools")).and_then(|p| p.get(pool_id)).cloned();
        if golden {
            if let Some(p) = &pool {
                if let (Some(w), Some(gw)) = (p.get("weighted").and_then(|x| x.as_array()), p.get("goldenWeights").and_then(|x| x.as_array())) {
                    if gw.len() == w.len() {
                        let pairs: Vec<(IId, f64)> = w.iter().enumerate().filter_map(|(i, x)| { let id = self.d.iid(x.get(0)?.as_str()?)?; let wt = bnum(gw.get(i), 0.0).max(0.0); if wt > 0.0 { Some((id, wt)) } else { None } }).collect();
                        let total: f64 = pairs.iter().map(|x| x.1).sum();
                        if total > 0.0 {
                            let mut r = self.rng_meta.next() * total;
                            for &(id, wt) in &pairs { r -= wt; if r < 0.0 { return Some(id); } }
                            return pairs.last().map(|x| x.0);
                        }
                    }
                }
            }
        }
        match self.roll_pool(pool_id) { Some((Kind::Item, id, _)) => Some(id), _ => None }
    }

    // ======================================================================= builtinMeta.js items
    fn item_on_equip(&mut self, item: &Piece, target: u32, ev: &mut Ev) {
        let rec = self.d.it(item.id);
        let params = rec.raw.get("params").cloned().unwrap_or(json!({}));
        let buffs: Vec<String> = rec.raw.get("buffs").and_then(|b| b.as_array()).map(|a| a.iter().filter_map(|b| b.get("key").and_then(|k| k.as_str()).map(|s| s.to_string())).collect()).unwrap_or_default();
        for bk in buffs {
            match bk.as_str() {
                "equip_destory_gain_random_coin" => {
                    let lo = bint(params.get("min"), 1.0);
                    let hi = lo.max(bint(params.get("max"), lo));
                    let r = self.rng_meta.int(hi - lo + 1.0);
                    self.add_funds(lo + r);
                }
                "use_equip_bond_layer" => {
                    let n = bint(params.get("layer"), 3.0);
                    for b in self.meta_bonds_uid(target, None) { self.add_layers(b, n, false, "item"); }
                }
                "use_equip_take_shop" => {
                    // 0.4.1: grant first; a slot whose chess cannot be gained stays (tried) and does not use up a take
                    let n = 1f64.max(bint(params.get("count"), 1.0));
                    let mut k = 0.0;
                    let mut tried: Vec<usize> = vec![];
                    while k < n {
                        let idx: Vec<usize> = (0..self.shop.slots.len()).filter(|&i| !tried.contains(&i) && matches!(&self.shop.slots[i], Some(s) if s.kind == Kind::Chess && !s.sold)).collect();
                        if idx.is_empty() { break; }
                        let i = idx[self.rng_meta.pick_idx(idx.len()).unwrap()];
                        let id = self.shop.slots[i].as_ref().unwrap().id;
                        if self.grant_chess(id, false, true, "item:chess_item_2_02_e").is_some() { self.set_shop_slot(i, None); k += 1.0; }
                        else { tried.push(i); }
                    }
                }
                "gain_coin_when_round_start" => {
                    let n = bint(params.get("count"), 1.0);
                    let mut r = serde_json::Map::new();
                    r.insert("id".into(), json!(format!("doll:{}", item.uid)));
                    r.insert("key".into(), json!("effect:builtin_round_coin"));
                    r.insert("name".into(), json!(rec.name));
                    r.insert("desc".into(), rec.raw.get("desc").cloned().unwrap_or(json!("")));
                    r.insert("iconKind".into(), json!("item"));
                    r.insert("iconId".into(), rec.raw.get("iconId").filter(|x| jsv::truthy(Some(x))).cloned().unwrap_or(json!(rec.id)));
                    r.insert("battle".into(), json!(false));
                    r.insert("params".into(), json!({"count": n}));
                    self.add_effect(r);
                }
                "equip_destory_first_bond_char" => {
                    let n = 1f64.max(bint(params.get("count"), 1.0));
                    if let Some(&first) = self.meta_bonds_uid(target, None).first() {
                        let tid = self.piece(target).map(|p| p.id).unwrap_or(0);
                        let exempt = vec![self.d.base_chess(tid)];
                        // SH_DEV_FIXES=comm (upstream #1088, 296bcc21, §37.509): each draw first rolls among the first bond's
                        // operators other than the holder's own (charId differs); only when that finds nobody (no rng drawn:
                        // an empty roll returns before it) the old roll, which may give the holder's operator again. Off =
                        // 0.4.1: one roll over the whole bond, the holder included (复奏 drew herself 2 times in 3).
                        let own: Option<String> = if crate::devfix::on(crate::devfix::COMM) { self.d.ch(tid).char_id.clone().filter(|c| !c.is_empty()) } else { None };
                        let mut k = 0.0;
                        while k < n {
                            let lvl = self.shop.level;
                            let mut got = None;
                            if let Some(o) = own.as_deref() {
                                let d = self.d;
                                let other = move |c: CId| d.ch(c).char_id.as_deref() != Some(o);
                                got = self.roll_chess(lvl, None, Some(first), Some(&other), false, &exempt);
                            }
                            if got.is_none() { got = self.roll_chess(lvl, None, Some(first), None, false, &exempt); }
                            if let Some(id) = got { self.grant_chess(id, false, true, "item:chess_item_2_06_e"); }
                            k += 1.0;
                        }
                    }
                }
                "use_equip_next_gold" => { self.add_pending_funds(bint(params.get("count"), 2.0)); }
                "equip_destory_gain_coin" => {
                    let grown = self.counter(&format!("passbook:{}", item.uid));
                    let pay = bint(params.get("value"), 0.0) + grown;
                    if pay > 0.0 { self.add_funds(pay); }
                }
                "use_equip_spe_goods_first_bond" => {
                    let n = 1f64.max(bint(params.get("option_count"), 3.0));
                    let picks = 1f64.max(bint(params.get("select_count"), 1.0));
                    let first = match self.meta_bonds_uid(target, None).first() { Some(&f) => f, None => continue };
                    let mut list: Vec<CId> = vec![];
                    let mut k = 0.0;
                    while k < n {
                        let lvl = self.shop.level; let d = self.d; let l2 = list.clone();
                        let f = move |c: CId| d.ch(c).bonds.contains(&first) && !l2.contains(&c);
                        if let Some(id) = self.roll_chess(lvl, None, None, Some(&f), false, &[]) { list.push(id); }
                        k += 1.0;
                    }
                    if !list.is_empty() { let p = (picks as i64).min(list.len() as i64); self.offer_chess(Some(list), "item", None, Some(p)); }
                }
                "use_equip_spe_goods_equip" => {
                    let n = 1f64.max(bint(params.get("option_count"), 3.0));
                    let picks = 1f64.max(bint(params.get("select_count"), 1.0));
                    let mut list: Vec<IId> = vec![];
                    let mut k = 0.0;
                    while k < n {
                        let cap = 1.max(self.shop.level);
                        let mut cand: Vec<IId> = vec![];
                        for t in 1..=cap { if (t as usize) < 7 { for &id in &self.d.shop_items_by_tier[t as usize] { if !list.contains(&id) { cand.push(id); } } } }
                        if !cand.is_empty() { let i = self.rng_meta.pick_idx(cand.len()).unwrap(); list.push(cand[i]); }
                        k += 1.0;
                    }
                    if !list.is_empty() { let p = (picks as i64).min(list.len() as i64); self.push_item_offer(&list, "item", None, None, Some(p)); }
                }
                "equip_tier_recr_gift" => {
                    let t = match self.piece(target) { Some(p) => p.clone(), None => continue };
                    // a 自选 carrier is refused (chessIsDiy: its slot cannot move to a teammate)
                    if self.d.ch(t.id).is_diy { ev.error = Some("BAD_TARGET"); return; }
                    let tier = self.d.chess_tier(t.id);
                    let n = 1f64.max(bint(params.get("refresh_cnt"), 2.0));
                    let picks = 1f64.max(bint(params.get("choice_cnt"), 1.0));
                    self.destroy_piece(target);
                    let mut list: Vec<CId> = vec![];
                    let mut k = 0.0;
                    while k < n {
                        let mut id = None; let mut tt = tier;
                        while tt >= 1 && id.is_none() { let l2 = list.clone(); let f = move |c: CId| !l2.contains(&c); id = self.roll_chess(6, Some(tt), None, Some(&f), false, &[]); tt -= 1; }
                        if let Some(id) = id { list.push(id); }
                        k += 1.0;
                    }
                    if !list.is_empty() { let p = (picks as i64).min(list.len() as i64); self.offer_chess(Some(list), "item", Some(tier), Some(p)); }
                    // solo: no teammate → no gift
                }
                "use_equip_reward_same_tier" => {
                    let tid = match self.piece(target) { Some(p) => p.id, None => continue };
                    let base = self.d.base_chess(tid);
                    let mut owned = 0;
                    for v in self.board_views() { if v.kind == Kind::Chess && !self.d.ch(v.id).is_golden && self.d.base_chess(v.id) == base { owned += 1; } }
                    for p in self.hand.iter().chain(self.temp.iter()).flatten() { if p.kind == Kind::Chess && !self.d.ch(p.id).is_golden && self.d.base_chess(p.id) == base { owned += 1; } }
                    if owned >= 2 { self.grant_chess(base, false, false, "item:chess_item_5_03_e"); continue; }
                    let tier = self.d.chess_tier(tid);
                    let d = self.d;
                    let f = move |c: CId| d.chess_tier(c) == tier;
                    if let Some(id) = self.roll_chess(6, Some(tier), None, Some(&f), true, &[]) { self.grant_chess(id, false, false, "item:chess_item_5_03_e"); }
                }
                "equip_round_start_upgrade_char" => {
                    let tid = self.piece(target).map(|p| p.id).unwrap_or(0);
                    if self.d.ch(tid).is_golden { ev.error = Some("BAD_TARGET"); return; }
                    ev.keep = true;
                }
                "use_equip_upgrade_char" => {
                    let tid = self.piece(target).map(|p| p.id).unwrap_or(0);
                    if self.d.ch(tid).is_golden { ev.error = Some("BAD_TARGET"); return; }
                    self.promote(target);
                }
                "equip_destory_skill_pool" => { /* 复奏 has a passive command only: skill_change_1 opens a draft of the other ACTIVE rows */
                    let name = params.get("choice_event").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).unwrap_or("skill_change_1").to_string();
                    self.open_skill_change_draft(&name);
                }
                "equip_use_main_bond" => {
                    let first = self.meta_bonds_uid(target, None).first().copied();
                    let max_tier = self.shop.level;
                    let n = self.shop.slots.len();
                    let chess_count = self.d.shop_slots(max_tier).0 as usize;
                    let mut used: Vec<CId> = vec![];
                    for i in 0..n {
                        if i >= chess_count {
                            let id = self.roll_item_id(None, None, max_tier, 6, &[]);
                            self.set_shop_slot(i, id.map(|x| (Kind::Item, x, None, None)));
                            continue;
                        }
                        let u2 = used.clone();
                        let f = move |c: CId| !u2.contains(&c);
                        let mut id = if let Some(b) = first { self.roll_chess(max_tier, None, Some(b), Some(&f), false, &[]) } else { None };
                        if id.is_none() { let u3 = used.clone(); let f2 = move |c: CId| !u3.contains(&c); id = self.roll_chess(max_tier, None, None, Some(&f2), false, &[]); }
                        if id.is_none() { id = self.roll_chess(max_tier, None, None, None, false, &[]); }
                        if let Some(x) = id { used.push(x); }
                        self.set_shop_slot(i, id.map(|x| (Kind::Chess, x, None, None)));
                    }
                }
                "equip_use_deploy" => {
                    let v = bint(params.get("count"), 9.0);
                    if v > self.deploy_cap_min as f64 { self.deploy_cap_min = (v as i64).min(12); }
                }
                _ => {}
            }
        }
    }
    /// 卫戍推荐信 prep_end_act_bond
    fn item_prep_end_act_bond(&mut self, item: &Piece, holder: u32) {
        let n = 1f64.max(bint(self.d.it(item.id).raw.get("params").and_then(|p| p.get("count")), 1.0));
        for b in self.meta_bonds_uid(holder, None) { self.add_layers(b, n, true, "item"); }
    }
    /// bandCommands.js isUnlocked(ps, s): the row's unlock condition (round / shop level / gold spent / bond count)
    pub(crate) fn command_unlocked(&self, s: &Value) -> bool {
        let p = s.get("unlockParam").and_then(|x| x.as_array());
        let (a, b) = (p.and_then(|v| v.first()), p.and_then(|v| v.get(1)));
        let n = |x: Option<&Value>| crate::jsv::to_number(x);
        match s.get("unlockType").and_then(|x| x.as_str()) {
            Some("band_skill_load_by_round") => self.round as f64 >= n(a),
            Some("band_skill_load_by_shop_lv") => self.shop.level as f64 >= n(a),
            Some("band_skill_load_by_coin_cost") => self.stats.gold >= n(a),
            Some("band_skill_load_by_bond_act_count") => {
                let cnt = a.and_then(|x| x.as_str()).and_then(|id| self.d.bid(id)).and_then(|bi| self.bonds[bi as usize]).map(|st| st.count as f64).unwrap_or(0.0);
                cnt >= n(b)
            }
            _ => false,
        }
    }
    /// bandCommands.js openSkillChangeDraft (0.4.1 poolRow): one row per other band — its first row followed up the
    /// unlocked `next` chain — when ACTIVE or PASSIVE and not a replace / pool-gain row
    fn open_skill_change_draft(&mut self, choice_id: &str) -> bool {
        if choice_id != "skill_change_1" && choice_id != "skill_change_2" { return false; }
        self.sync_command();
        let cur = match self.command.as_ref() { Some(c) => c.current_effect_id.clone(), None => return false };
        let bands: Vec<Value> = self.d.file("bands").and_then(|x| x.as_object()).map(|o| crate::jsv::js_entries(o).into_iter().map(|(_, v)| v.clone()).collect::<Vec<_>>()).unwrap_or_default();
        let all_rows: Vec<Value> = bands.iter().flat_map(|b| b.get("skills").and_then(|x| x.as_array()).cloned().unwrap_or_default()).collect();
        let eid = |r: &Value| r.get("effectId").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let mut pool: Vec<String> = vec![];
        for b in &bands {
            let rows: Vec<Value> = b.get("skills").and_then(|x| x.as_array()).cloned().unwrap_or_default();
            if rows.is_empty() || rows.iter().any(|r| Some(eid(r)) == cur) { continue; }
            let mut c = rows[0].clone();
            let mut seen: Vec<String> = vec![];
            let mut n = 0;
            while n < 74 {
                let next = match c.get("next").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) { Some(x) => x.to_string(), None => break };
                if seen.contains(&eid(&c)) { break; }
                seen.push(eid(&c));
                if !self.command_unlocked(&c) { break; }
                let nx = rows.iter().find(|r| eid(r) == next).or_else(|| all_rows.iter().find(|r| eid(r) == next)).cloned();
                match nx { Some(x) if !seen.contains(&eid(&x)) => c = x, _ => break }
                n += 1;
            }
            let ty = c.get("type").and_then(|x| x.as_str());
            if ty != Some("ACTIVE") && ty != Some("PASSIVE") { continue; }
            if c.get("buffs").and_then(|x| x.as_array()).map(|a| a.iter().any(|bf| matches!(bf.get("key").and_then(|x| x.as_str()), Some("auto_chess_effect_replace") | Some("gain_band_skill_from_pool_in_prep")))).unwrap_or(false) { continue; }
            pool.push(eid(&c));
        }
        self.rng_meta.shuffle(&mut pool);
        pool.truncate(if choice_id == "skill_change_1" { 3 } else { 2 });
        if pool.is_empty() { return false; }
        let id = format!("command.{}", self.next_uid());
        self.command_drafts.push(json!({"id": id, "choiceId": choice_id, "cards": pool}));
        true
    }

    // ======================================================================= content/choices.js TACTIC onPrepEnd
    fn tactic_prep_end(&mut self, r: &Value) {
        let eff_id = r.get("data").and_then(|d| d.get("effectId")).and_then(|x| x.as_str()).map(|s| s.to_string()).unwrap_or_else(|| r.get("key").and_then(|x| x.as_str()).unwrap_or("").trim_start_matches("choice:").to_string());
        let gate = crate::choices::gate_of(self.d, &eff_id);
        if gate.0 != "benchAtLeast" && gate.0 != "benchAtMost" { return; }
        let n = self.hand.iter().flatten().count() + self.temp.iter().flatten().count();
        let ok = if gate.0 == "benchAtLeast" { n as i64 >= gate.1 } else { n as i64 <= gate.1 };
        let mut params = r.get("params").and_then(|x| x.as_object()).cloned().unwrap_or_default();
        params.insert("prepOk".into(), json!(ok));
        params.insert("bench".into(), json!(n));
        let mut upd = serde_json::Map::new();
        upd.insert("id".into(), r["id"].clone());
        upd.insert("params".into(), Value::Object(params));
        self.add_effect(upd);
    }
}

/// ctx.modifyPrice(delta) on an onPrice event
pub fn modify_price(ev: &mut Ev, delta: f64) {
    if !delta.is_finite() { return; }
    let p = if ev.price.is_nan() { 0.0 } else { ev.price };
    ev.price = 0f64.max(p + delta);
}
/// bonds/addon/meta.js n(v, d): numbers only
fn bnum_n(v: Option<&Value>, d: f64) -> f64 { match v.and_then(|x| x.as_f64()) { Some(x) if x.is_finite() => x, _ => d } }
fn text_cap(desc: &str) -> Option<f64> {
    let i = desc.find("至多为")?;
    let rest = &desc[i + "至多为".len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() { None } else { digits.parse().ok() }
}
