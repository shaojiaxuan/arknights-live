//! The game data of one version (data/versions/act3autochess-v3_1/*.json, server/data.js loadData) and the remake's
//! GameData view for one mode (server/match/gamedata.js). Records keep their raw JSON for rarely read fields; the hot
//! fields are typed. Ids are interned: chess / items / bonds / garrisons / tokens / bands / enemies get table indices in
//! file (= JS Object.keys) order.
use crate::jsv::{self, Obj};
use serde_json::Value;
use std::collections::HashMap;

/// the data directory: `SH_DATA_DIR` when set (another version / a rebalanced copy), else ECON_DATA_DIR, else
/// <SP_REPO or the checkout>/data/versions/<slug of ECON_VERSION> (crate::version)
pub fn version_dir() -> String { crate::version::data_dir() }

pub type CId = u16;
pub type IId = u16;
pub type BId = u8;

#[derive(Debug, Clone)]
pub struct Chess {
    pub id: String,
    pub raw: Value,
    pub base: CId,
    pub golden: Option<CId>,
    pub is_golden: bool,
    pub tier: Option<i64>,
    pub visible: bool,
    pub is_diy: bool,
    pub is_hidden: bool,
    pub bonds: Vec<BId>,
    pub bond_names: Vec<String>,
    pub garrisons: Vec<String>,
    pub price: Option<f64>,
    pub sell_price: Option<f64>,
    pub upgrade_num: Option<i64>,
    pub profession: String,
    pub position: String,
    pub dmg_type: Option<String>,
    pub name: String,
    pub char_id: Option<String>,
    pub range_grid: Vec<(f64, f64)>,
    pub tokens: Vec<String>,
    pub equip_slot_num: Option<i64>,
    pub stats: Value,
}

impl Chess {
    /// a data/chess.json record (or a composed 自选 record of the seat's data view, crate::diy) with its typed fields
    pub fn parse(k: &str, v: &Value, chess_ix: &HashMap<String, CId>, bond_ix: &HashMap<String, BId>) -> Chess {
        let is_golden = jsv::truthy(jsv::get(v, "isGolden"));
        let base_id = match jsv::str_(jsv::get(v, "baseId")) { Some(b) if !b.is_empty() => b.to_string(), _ => if is_golden { regex_tail(k, "_b", "_a") } else { k.to_string() } };
        let bn = jsv::strs(jsv::get(v, "bonds"));
        Chess {
            id: k.to_string(), raw: v.clone(),
            base: *chess_ix.get(&base_id).unwrap_or(&u16::MAX),
            golden: jsv::str_(jsv::get(v, "goldenId")).and_then(|g| chess_ix.get(g).copied()),
            is_golden,
            tier: jsv::int_of(jsv::get(v, "tier")),
            visible: jsv::truthy(jsv::get(v, "visible")),
            is_diy: jsv::truthy(jsv::get(v, "isDiy")),
            is_hidden: jsv::truthy(jsv::get(v, "isHidden")),
            bonds: bn.iter().filter_map(|b| bond_ix.get(b).copied()).collect(),
            bond_names: bn,
            garrisons: jsv::strs(jsv::get(v, "garrisonIds")),
            price: jsv::num(jsv::get(v, "price")),
            sell_price: jsv::num(jsv::get(v, "sellPrice")),
            upgrade_num: jsv::int_of(jsv::get(v, "upgradeNum")),
            profession: jsv::str_(jsv::get(v, "profession")).unwrap_or("").to_string(),
            position: jsv::str_(jsv::get(v, "position")).unwrap_or("").to_string(),
            dmg_type: jsv::str_(jsv::get(v, "dmgType")).map(|s| s.to_string()),
            name: jsv::str_(jsv::get(v, "name")).unwrap_or("").to_string(),
            char_id: jsv::str_(jsv::get(v, "charId")).map(|s| s.to_string()),
            range_grid: jsv::arr(jsv::get(v, "rangeGrid")).map(|a| a.iter().filter_map(|p| p.as_array().map(|q| (jsv::to_number(q.first()), jsv::to_number(q.get(1))))).collect()).unwrap_or_default(),
            tokens: jsv::strs(jsv::get(v, "tokens")),
            equip_slot_num: jsv::int_of(jsv::get(v, "equipSlotNum")),
            stats: jsv::get(v, "stats").cloned().unwrap_or(Value::Null),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Item {
    pub id: String,
    pub raw: Value,
    pub base: IId,
    pub golden: Option<IId>,
    pub is_golden: bool,
    pub tier: Option<i64>,
    pub item_type: String,
    pub kind: Option<String>,
    pub price: Option<f64>,
    pub effect_id: Option<String>,
    pub give_bond: Option<String>,
    pub name: String,
    pub shop: bool,
}

#[derive(Debug, Clone)]
pub struct Bond {
    pub id: String,
    pub raw: Value,
    pub is_core: bool,
    pub weight: f64,
    pub thresholds: Vec<f64>,
    pub identifier: f64,
    pub name: String,
    /// bonds.json `noStack` (独行, 协防干员, …): under 规程 (`regulation_layers`) such a bond holds no layers (0.4.1)
    pub no_stack: bool,
}

#[derive(Debug, Clone)]
pub struct Garrison {
    pub id: String,
    pub raw: Value,
    pub effect_key: String,
    pub desc: String,
    pub bb: Value,
}

pub struct Data {
    pub raw: HashMap<String, Value>,
    pub chess: Vec<Chess>,
    pub chess_ix: HashMap<String, CId>,
    pub items: Vec<Item>,
    pub item_ix: HashMap<String, IId>,
    pub bonds: Vec<Bond>,
    pub bond_ix: HashMap<String, BId>,
    pub garrisons: Vec<Garrison>,
    pub garrison_ix: HashMap<String, u16>,
    pub token_ix: HashMap<String, u16>,
    pub token_ids: Vec<String>,
    // ---- GameData (mode mode_single_20)
    pub mode_id: String,
    pub config: Value,
    pub mode: Value,
    pub economy: Value,
    /** visible, shop-eligible base chess ids, sorted */
    pub visible_chess: Vec<CId>,
    pub shop_items_by_tier: [Vec<IId>; 7],
    /** bond ids by identifier then id */
    pub bond_ids: Vec<BId>,
    pub mode_inactive_bonds: Vec<BId>,
    pub inactive_enemies: Vec<String>,
    pub fixed_gift_items: Vec<IId>,
    pub econ: crate::econ::tables::EconTables,
    /// cands.rs base_index (lazy)
    pub base_index_cache: std::sync::OnceLock<Vec<CId>>,
}

fn read_json(path: &str) -> Value {
    let s = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {}", path, e));
    serde_json::from_str(&s).unwrap_or_else(|e| panic!("parse {}: {}", path, e))
}

impl Data {
    pub fn load(dir: &str, mode_id: &str) -> Data {
        let mut raw = HashMap::new();
        let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.to_lowercase().ends_with(".json") && n.to_lowercase() != "local-fx.json").collect();
        names.sort();
        for n in &names { raw.insert(n[..n.len() - 5].to_string(), read_json(&format!("{}/{}", dir, n))); }

        // ---- bonds (needed by chess)
        let bonds_obj = raw.get("bonds").and_then(|v| v.as_object()).cloned().unwrap_or_default();
        let mut bonds = Vec::new();
        let mut bond_ix = HashMap::new();
        for (k, v) in jsv::js_entries(&bonds_obj) {
            if !v.is_object() { continue; }
            bond_ix.insert(k.to_string(), bonds.len() as BId);
            bonds.push(Bond {
                id: k.to_string(), raw: v.clone(),
                is_core: jsv::truthy(jsv::get(v, "isCore")),
                weight: jsv::to_number(jsv::get(v, "weight")),
                thresholds: jsv::arr(jsv::get(v, "thresholds")).map(|a| a.iter().map(|x| jsv::to_number(Some(x))).collect()).unwrap_or_default(),
                identifier: jsv::num_or(jsv::get(v, "identifier"), 99.0),
                name: jsv::str_(jsv::get(v, "name")).unwrap_or("").to_string(),
                no_stack: jsv::get(v, "noStack").and_then(|x| x.as_bool()) == Some(true),
            });
        }
        // ---- chess
        let chess_obj = raw.get("chess").and_then(|v| v.as_object()).cloned().unwrap_or_default();
        let ckeys: Vec<String> = jsv::js_keys(&chess_obj).into_iter().map(|s| s.to_string()).collect();
        let mut chess_ix = HashMap::new();
        for (i, k) in ckeys.iter().enumerate() { chess_ix.insert(k.clone(), i as CId); }
        let mut chess = Vec::new();
        for k in &ckeys { chess.push(Chess::parse(k, &chess_obj[k], &chess_ix, &bond_ix)); }
        // ---- items
        let items_obj = raw.get("items").and_then(|v| v.as_object()).cloned().unwrap_or_default();
        let ikeys: Vec<String> = jsv::js_keys(&items_obj).into_iter().map(|s| s.to_string()).collect();
        let mut item_ix = HashMap::new();
        for (i, k) in ikeys.iter().enumerate() { item_ix.insert(k.clone(), i as IId); }
        let mut items = Vec::new();
        for k in &ikeys {
            let v = &items_obj[k];
            let is_golden = jsv::truthy(jsv::get(v, "isGolden"));
            let base_id = match jsv::str_(jsv::get(v, "baseId")) { Some(b) if !b.is_empty() => b.to_string(), _ => if is_golden { regex_tail(k, "_b", "_a") } else { k.clone() } };
            let shop = !is_golden && !jsv::truthy(jsv::get(v, "hideInShop")) && !jsv::truthy(jsv::get(v, "shopExcluded")) && jsv::str_(jsv::get(v, "itemType")) == Some("EQUIP") && jsv::is_int(jsv::get(v, "tier"));
            items.push(Item {
                id: k.clone(), raw: v.clone(),
                base: *item_ix.get(&base_id).unwrap_or(&u16::MAX),
                golden: jsv::str_(jsv::get(v, "goldenId")).and_then(|g| item_ix.get(g).copied()),
                is_golden,
                tier: jsv::int_of(jsv::get(v, "tier")),
                item_type: jsv::str_(jsv::get(v, "itemType")).unwrap_or("").to_string(),
                kind: jsv::str_(jsv::get(v, "kind")).map(|s| s.to_string()),
                price: jsv::num(jsv::get(v, "price")),
                effect_id: jsv::str_(jsv::get(v, "effectId")).map(|s| s.to_string()),
                give_bond: jsv::str_(jsv::get(v, "giveBondId")).map(|s| s.to_string()),
                name: jsv::str_(jsv::get(v, "name")).unwrap_or("").to_string(),
                shop,
            });
        }
        // ---- garrisons, tokens
        let gar_obj = raw.get("garrisons").and_then(|v| v.as_object()).cloned().unwrap_or_default();
        let mut garrisons = Vec::new();
        let mut garrison_ix = HashMap::new();
        for (k, v) in jsv::js_entries(&gar_obj) {
            if !v.is_object() { continue; }
            garrison_ix.insert(k.to_string(), garrisons.len() as u16);
            garrisons.push(Garrison { id: k.to_string(), raw: v.clone(), effect_key: jsv::str_(jsv::get(v, "effectKey")).unwrap_or("").to_string(), desc: jsv::str_(jsv::get(v, "desc")).unwrap_or("").to_string(), bb: jsv::get(v, "bb").cloned().unwrap_or(Value::Null) });
        }
        let tok_obj = raw.get("tokens").and_then(|v| v.as_object()).cloned().unwrap_or_default();
        let token_ids: Vec<String> = jsv::js_keys(&tok_obj).into_iter().map(|s| s.to_string()).collect();
        let token_ix = token_ids.iter().enumerate().map(|(i, k)| (k.clone(), i as u16)).collect();

        // ---- GameData(data, modeId)
        let config0 = raw.get("config").cloned().unwrap_or(Value::Null);
        let mode = jsv::own(config0.get("modes"), mode_id).cloned().unwrap_or(Value::Object(Obj::new()));
        // mode-level globals inherit field by field (mergeData); mode_single_20 overrides none of the global keys we read
        let mut config = config0.clone();
        if let (Some(c), Some(m)) = (config.as_object_mut(), mode.as_object()) {
            let keys: Vec<String> = c.keys().filter(|k| k.as_str() != "modes" && m.contains_key(k.as_str())).cloned().collect();
            for k in keys { merge_into(c.get_mut(&k).unwrap(), &m[&k]); }
        }
        let economy = config.get("economy").filter(|v| v.is_object()).cloned().unwrap_or(Value::Object(Obj::new()));
        let mut visible: Vec<&Chess> = chess.iter().filter(|c| c.visible && !c.is_golden && !c.is_diy && !c.is_hidden && c.tier.is_some()).collect();
        visible.sort_by(|a, b| js_str_cmp(&a.id, &b.id));
        let visible_chess = visible.iter().map(|c| chess_ix[&c.id]).collect();
        let mut shop_items_by_tier: [Vec<IId>; 7] = Default::default();
        for (i, it) in items.iter().enumerate() {
            if !it.shop { continue; }
            let t = it.tier.unwrap() as usize;
            if t < 7 { shop_items_by_tier[t].push(i as IId); }
        }
        for v in shop_items_by_tier.iter_mut() { v.sort_by(|a, b| js_str_cmp(&items[*a as usize].id, &items[*b as usize].id)); }
        let mut bond_ids: Vec<BId> = (0..bonds.len() as BId).collect();
        bond_ids.sort_by(|a, b| {
            let (x, y) = (&bonds[*a as usize], &bonds[*b as usize]);
            let d = x.identifier - y.identifier;
            if d != 0.0 { return d.partial_cmp(&0.0).unwrap(); }
            if x.id < y.id { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater }
        });
        let mode_inactive_bonds = jsv::strs(mode.get("inactiveBondIds")).iter().filter_map(|b| bond_ix.get(b).copied()).collect();
        let inactive_enemies = jsv::strs(mode.get("inactiveEnemyKeys"));
        let fixed_gift_items: Vec<IId> = garrisons.iter().filter(|g| g.effect_key == "SERVER_GAIN_EQUIP").filter_map(|g| g.raw.get("bbStr").and_then(|b| b.get("chess")).and_then(|x| x.as_str()).and_then(|s| item_ix.get(s).copied())).collect();
        let mut econ = crate::econ::tables::EconTables::load(&chess_ix, chess.len(), &token_ix, token_ids.len());
        econ.is_diy = chess.iter().map(|c| c.is_diy).collect();
        Data { raw, chess, chess_ix, items, item_ix, bonds, bond_ix, garrisons, garrison_ix, token_ix, token_ids, mode_id: mode_id.to_string(), config, mode, economy, visible_chess, shop_items_by_tier, bond_ids, mode_inactive_bonds, inactive_enemies, fixed_gift_items, econ, base_index_cache: Default::default() }
    }

    pub fn econ(&self) -> &crate::econ::tables::EconTables { &self.econ }
    /// (count, tierOffset, maxTier, price)
    pub fn reward_offer(&self) -> (i64, i64, i64, f64) {
        let r = self.economy.get("rewardOffer");
        let count = jsv::pos_int_or(r.and_then(|r| r.get("count")), 3).min(6);
        let off = jsv::int_of(r.and_then(|r| r.get("tierOffset"))).unwrap_or(1);
        let mt = jsv::pos_int_or(r.and_then(|r| r.get("maxTier")), 6);
        let price = crate::jsmath::max(0.0, jsv::num_or(r.and_then(|r| r.get("price")), 0.0));
        (count, off, mt, price)
    }
    pub fn is_unlimited_gift_item(&self, i: IId) -> bool { let b = self.it(i).base; self.fixed_gift_items.contains(&b) }
    /// shared/itemRules.js itemForbidsDiy: the build flag `noDiy`, or 「无法装备给自编干员」 / 「无法装备给自选干员」 in the text
    pub fn item_forbids_diy(&self, i: IId) -> bool {
        let r = &self.it(i).raw;
        if r.get("noDiy").and_then(|x| x.as_bool()) == Some(true) { return true; }
        let t = |k: &str| r.get(k).and_then(|x| x.as_str()).map(|s| s.contains("无法装备给自编干员") || s.contains("无法装备给自选干员")).unwrap_or(false);
        t("desc") || t("descRaw")
    }
    // ---- lookups
    pub fn cid(&self, id: &str) -> Option<CId> { self.chess_ix.get(id).copied() }
    pub fn iid(&self, id: &str) -> Option<IId> { self.item_ix.get(id).copied() }
    pub fn bid(&self, id: &str) -> Option<BId> { self.bond_ix.get(id).copied() }
    /// the chess record of `c` as the seat reads it (PlayerState `ps.gd`): a 自选 slot the seat brought is its composed
    /// record (the data view of crate::diy, ECON_DIY); every other id, and a slot without a pick, is the data's own
    #[inline]
    pub fn ch(&self, c: CId) -> &Chess {
        let r = &self.chess[c as usize];
        if r.is_diy { if let Some(f) = crate::diy::view_form(c) { return &f.chess; } }
        r
    }
    /// the data's own record of `c` (the match's GameData, `m.gd`): a 自选 slot is 甄选干员 whatever the seat brought
    pub fn ch_raw(&self, c: CId) -> &Chess { &self.chess[c as usize] }
    pub fn it(&self, i: IId) -> &Item { &self.items[i as usize] }
    pub fn bond(&self, b: BId) -> &Bond { &self.bonds[b as usize] }
    pub fn garrison(&self, id: &str) -> Option<&Garrison> { self.garrison_ix.get(id).map(|&i| &self.garrisons[i as usize]) }
    pub fn file(&self, name: &str) -> Option<&Value> { self.raw.get(name) }
    pub fn rec(&self, file: &str, id: &str) -> Option<&Value> { jsv::own(self.raw.get(file), id) }

    // ---- gamedata.js
    pub fn is_solo(&self) -> bool { jsv::str_(self.mode.get("type")) == Some("SINGLE") || self.mode_id.starts_with("mode_single_") }
    pub fn difficulty(&self) -> String { jsv::str_(self.mode.get("difficulty")).map(|s| s.to_string()).unwrap_or_else(|| self.mode_id.rsplit('_').next().unwrap_or("").to_uppercase()) }
    pub fn last_round(&self) -> i64 { match jsv::int_of(self.mode.get("lastRound")) { Some(x) if x > 0 => x, _ => if self.mode_id == "mode_single_funny" { 9 } else { 14 } } }
    pub fn boss_round(&self) -> i64 { match jsv::int_of(self.mode.get("bossRound")) { Some(x) if x > 0 => x, _ => self.last_round() } }
    pub fn hidden_round(&self) -> Option<i64> { match jsv::int_of(self.mode.get("hiddenRound")) { Some(x) if x > 0 => Some(x), _ => None } }
    pub fn max_shop_level(&self) -> i64 { jsv::pos_int_or(self.mode.get("maxShopLevel"), 6) }
    pub fn round_cfg(&self, r: i64) -> Option<&Value> { self.mode.get("rounds").and_then(|x| x.get(r.to_string())).filter(|v| v.is_object()) }
    pub fn sp_rounds(&self) -> Vec<i64> { jsv::arr(self.mode.get("spRounds")).map(|a| a.iter().filter_map(|x| jsv::int_of(Some(x))).collect()).unwrap_or_default() }
    pub fn upgrade_prices(&self) -> Vec<f64> {
        match jsv::arr(self.mode.get("upgradePrices")) {
            Some(a) => a.iter().map(|v| crate::jsmath::max(0.0, jsv::num_or(Some(v), 99.0))).collect(),
            None => vec![5.0, 8.0, 11.0, 12.0, 13.0],
        }
    }
    /// base price from `level` to level + 1 (None at max)
    pub fn upgrade_base(&self, level: i64) -> Option<f64> {
        if level >= self.max_shop_level() { return None; }
        Some(*self.upgrade_prices().get((level - 1) as usize).unwrap_or(&99.0))
    }
    pub fn shop_slots(&self, level: i64) -> (i64, i64) {
        let d = match level { 1 => (3, 1), 2 | 3 => (4, 1), _ => (5, 1) };
        let s = self.mode.get("shopSlots").and_then(|x| x.get(level.to_string())).filter(|v| v.is_object());
        match s {
            None => d,
            Some(s) => {
                let c = match jsv::int_of(s.get("chess")) { Some(x) if x >= 0 => x, _ => d.0 };
                let i = match jsv::int_of(s.get("item")) { Some(x) if x >= 0 => x, _ => d.1 };
                (c.min(8), i.min(4))
            }
        }
    }
    pub fn income(&self, round: i64) -> f64 {
        let cap = jsv::num_or(self.economy.get("incomeCap"), 12.0);
        let v = jsv::arr(self.economy.get("income")).and_then(|a| a.get(round as usize)).and_then(|x| x.as_f64());
        match v { Some(x) if x.is_finite() && x >= 0.0 => x, _ => crate::jsmath::max(0.0, crate::jsmath::min(cap, 3.0 + round as f64)) }
    }
    pub fn chess_tier(&self, c: CId) -> i64 { self.ch(c).tier.unwrap_or(1) }
    pub fn item_tier(&self, i: IId) -> i64 { self.it(i).tier.unwrap_or(1) }
    fn mode_price_override(&self, table: &str, tier: i64, golden: bool) -> Option<f64> {
        let v = self.mode.get("economy")?.get(table)?.get(tier.to_string())?.get(if golden { "golden" } else { "normal" })?.as_f64()?;
        if v.is_finite() && v >= 0.0 { Some(v) } else { None }
    }
    pub fn chess_price(&self, c: CId) -> f64 {
        let r = self.ch(c);
        let tier = self.chess_tier(c);
        if let Some(o) = self.mode_price_override("chessPrice", tier, r.is_golden) { return o; }
        if let Some(p) = r.price { if p.is_finite() && p >= 0.0 { return p; } }
        let dflt = match tier { 1 => 2.0, 5 | 6 => 4.0, _ => 3.0 };
        match self.economy.get("chessPrice").and_then(|x| x.get(tier.to_string())).filter(|v| v.is_object()) {
            Some(row) => jsv::num_or(row.get(if r.is_golden { "golden" } else { "normal" }), dflt),
            None => dflt,
        }
    }
    pub fn sell_price(&self, c: CId) -> f64 {
        let r = self.ch(c);
        let tier = self.chess_tier(c);
        if let Some(o) = self.mode_price_override("chessSell", tier, r.is_golden) { return o; }
        if let Some(p) = r.sell_price { if p.is_finite() && p >= 0.0 { return p; } }
        match self.economy.get("chessSell").and_then(|x| x.get(tier.to_string())).filter(|v| v.is_object()) {
            Some(row) => jsv::num_or(row.get(if r.is_golden { "golden" } else { "normal" }), 1.0),
            None => 1.0,
        }
    }
    pub fn item_price(&self, i: IId) -> f64 { match self.it(i).price { Some(p) if p.is_finite() && p >= 0.0 => p, _ => 2.0 } }
    pub fn refresh_price(&self) -> f64 { crate::jsmath::max(0.0, jsv::num_or(self.economy.get("refreshPrice"), 1.0)) }
    pub fn deploy_cap(&self) -> i64 { jsv::pos_int_or(self.economy.get("deployCap"), 8) }
    pub fn equip_per_chess(&self) -> i64 { jsv::pos_int_or(self.economy.get("equipPerChess"), 2) }
    pub fn equip_slots(&self, c: CId) -> i64 { match self.ch(c).equip_slot_num { Some(x) if x > 0 => x, _ => self.equip_per_chess() } }
    pub fn golden_copies(&self) -> i64 { jsv::pos_int_or(self.economy.get("goldenCopies"), 3) }
    pub fn item_merge_count(&self) -> i64 { jsv::pos_int_or(self.economy.get("itemMergeCount"), 2) }
    pub fn pool_copies(&self, base: CId) -> i64 {
        let tier = self.chess_tier(base);
        let ov = self.economy.get("poolCopiesOverrides").and_then(|o| jsv::int_of(o.get(&self.ch(base).id)));
        let v = match ov { Some(x) if x >= 0 => Some(x), _ => jsv::int_of(self.economy.get("poolCopies").and_then(|p| p.get(tier.to_string()))) };
        let dflt = match tier { 1 => 12, 2 => 14, 3 => 18, 4 => 16, 5 => 8, 6 => 5, _ => 10 };
        let base_n = match v { Some(x) if x >= 0 => x, _ => dflt };
        let mult = if self.is_solo() { 1 } else { jsv::pos_int_or(self.economy.get("coopPoolMultiplier"), 1) };
        base_n * mult
    }
    pub fn item_pool_copies(&self, i: IId) -> Option<i64> {
        let b = self.it(i).base;
        if b == u16::MAX { return None; }
        let rec = self.it(b);
        if !rec.shop { return None; }
        let ov = self.economy.get("itemPoolCopiesOverrides").and_then(|o| o.get(&rec.id));
        let v = match ov { Some(x) if !x.is_null() => jsv::int_of(Some(x)), _ => jsv::int_of(self.economy.get("itemPoolCopies").and_then(|p| p.get(rec.tier.unwrap_or(1).to_string()))) };
        match v { Some(x) if x >= 0 => Some(x), _ => None }
    }
    /// copies needed to merge (0 = never: golden)
    pub fn merge_count(&self, c: CId) -> i64 {
        let r = self.ch(c);
        if r.is_golden { return 0; }
        if let Some(u) = r.upgrade_num { if u > 0 { return u; } }
        if let Some(o) = self.economy.get("mergeCountOverrides").and_then(|o| jsv::int_of(o.get(&r.id))) { return o; }
        jsv::pos_int_or(self.economy.get("mergeCount"), 3)
    }
    pub fn base_chess(&self, c: CId) -> CId { self.ch(c).base }
    pub fn golden_chess(&self, c: CId) -> Option<CId> {
        let b = self.ch(self.base_chess(c));
        if let Some(g) = b.golden { return Some(g); }
        let alt = regex_tail(&self.ch(c).id, "_a", "_b");
        self.cid(&alt)
    }
    /// gamedata.js `regulationLayers`: 规程 (config.version.family) gives noStack bonds no hidden layer balance
    pub fn regulation_layers(&self) -> bool { self.config.get("version").and_then(|v| v.get("family")).and_then(|x| x.as_str()) == Some("regulation") }
    /// `gd.regulationLayers && gd.bond(id)?.noStack`: the bond takes no layers from any source (bot.js !layerCredit)
    pub fn no_layers(&self, b: BId) -> bool { self.bonds[b as usize].no_stack && self.regulation_layers() }
    /// finalAssault.js bossLayerGainsEnabled(gd): config.finalAssault.layerGainsEnabled === true (0.4.1: true in v3_1)
    pub fn boss_layer_gains_enabled(&self) -> bool { self.config.get("finalAssault").and_then(|f| f.get("layerGainsEnabled")).and_then(|x| x.as_bool()) == Some(true) }
    pub fn regulation_bond_draw(&self) -> bool { self.config.get("version").and_then(|v| v.get("rules")).and_then(|r| r.get("bondDraw")).and_then(|x| x.as_str()) == Some("regulation") }
    pub fn equip_hand(&self) -> bool { self.config.get("version").and_then(|v| v.get("rules")).and_then(|r| r.get("equipHand")).map(|x| jsv::truthy(Some(x))).unwrap_or(false) }
    /// regulation: core bonds decide when present; otherwise all add-ons must be off
    pub fn bonds_exclude(&self, c: CId, off: &[bool]) -> bool {
        let bonds = &self.ch(c).bonds;
        if !self.regulation_bond_draw() { return !bonds.is_empty() && bonds.iter().all(|b| off[*b as usize]); }
        let core: Vec<BId> = bonds.iter().copied().filter(|b| self.bond(*b).is_core).collect();
        let rel = if core.is_empty() { bonds.clone() } else { core };
        !rel.is_empty() && rel.iter().all(|b| off[*b as usize])
    }
    pub fn bans(&self, difficulty: &str) -> (i64, i64) {
        let d = match difficulty { "FUNNY" => (0, 1), _ => (3, 4) };
        match self.config.get("bans").and_then(|b| b.get(difficulty)).filter(|v| v.is_object()) {
            None => d,
            Some(b) => (match jsv::int_of(b.get("core")) { Some(x) if x >= 0 => x, _ => d.0 }, match jsv::int_of(b.get("addon")) { Some(x) if x >= 0 => x, _ => d.1 }),
        }
    }
    pub fn boss_weights(&self, hidden: bool) -> Vec<(String, f64)> {
        let w = self.mode.get(if hidden { "hiddenBossWeights" } else { "bossWeights" });
        match w.and_then(|x| x.as_object()) {
            None => vec![],
            Some(o) => jsv::js_entries(o).into_iter().filter(|(id, v)| self.rec("bosses", id).is_some() && jsv::to_number(Some(v)) > 0.0).map(|(id, v)| (id.to_string(), jsv::to_number(Some(v)))).collect(),
        }
    }
    pub fn band_allowed(&self, band: &str) -> bool {
        let b = match self.rec("bands", band) { Some(b) => b, None => return false };
        if let Some(a) = jsv::arr(b.get("inactiveModeIds")) { if a.iter().any(|x| x.as_str() == Some(&self.mode_id)) { return false; } }
        match jsv::arr(b.get("modeTypeList")) { None => true, Some(l) => l.iter().any(|x| x.as_str() == Some(if self.is_solo() { "SINGLE" } else { "MULTI" })) }
    }
    pub fn band_ids(&self) -> Vec<String> {
        let bands = self.raw.get("bands").and_then(|v| v.as_object()).cloned().unwrap_or_default();
        let mut ids: Vec<String> = jsv::js_keys(&bands).into_iter().filter(|id| self.band_allowed(id)).map(|s| s.to_string()).collect();
        ids.sort_by(|a, b| {
            let d = jsv::num_or(bands[a].get("sortId"), 99.0) - jsv::num_or(bands[b].get("sortId"), 99.0);
            if d != 0.0 { return d.partial_cmp(&0.0).unwrap(); }
            if a < b { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater }
        });
        ids
    }
    pub fn start_lp(&self, band: &str) -> i64 {
        match self.rec("bands", band).and_then(|b| jsv::int_of(b.get("totalHp"))) { Some(x) if x > 0 => x, _ => jsv::pos_int_or(self.economy.get("defaultStartLp"), 28) }
    }
    pub fn lp_cap_per_round(&self) -> i64 { jsv::pos_int_or(self.config.get("lpCapPerRound"), 10) }
    /** combat limit of round r in game seconds */
    pub fn combat_time_limit(&self, r: i64) -> f64 {
        let real = match self.round_cfg(r).and_then(|rc| rc.get("combatTimeLimit")).and_then(|x| x.as_f64()) {
            Some(v) if v.is_finite() && v > 0.0 => v,
            _ => match self.mode.get("combatTimeLimit").and_then(|m| m.get(r.to_string())).and_then(|x| x.as_f64()) { Some(v) if v.is_finite() && v > 0.0 => v, _ => 60.0 },
        };
        let k = jsv::num_or(self.config.get("combatTimeScale"), 2.0);
        real * if k > 0.0 { k } else { 2.0 }
    }
}

/// JS default string order (UTF-16 code units); the ids here are ASCII, where it equals byte order.
pub fn js_str_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let x: Vec<u16> = a.encode_utf16().collect();
    let y: Vec<u16> = b.encode_utf16().collect();
    x.cmp(&y)
}

/// `id.replace(/<from>$/, to)`
pub fn regex_tail(id: &str, from: &str, to: &str) -> String {
    if let Some(s) = id.strip_suffix(from) { format!("{}{}", s, to) } else { id.to_string() }
}

/// shared/plugins/dataUtils.js mergeData for plain objects (deep merge, arrays replaced)
fn merge_into(dst: &mut Value, src: &Value) {
    match (dst.as_object_mut(), src.as_object()) {
        (Some(d), Some(s)) => { for (k, v) in s { match d.get_mut(k) { Some(x) if x.is_object() && v.is_object() => merge_into(x, v), _ => { d.insert(k.clone(), v.clone()); } } } }
        _ => *dst = src.clone(),
    }
}
