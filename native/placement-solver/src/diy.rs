//! 选择自编 (ECON_DIY=1, stronghold-rl 7e41bc2: econ/full/diy.mjs + env_full.mjs; the remake's player/diy.js, phases.js
//! enterCustomCheck / _applyDiyBring, shared/diy.js): the policy decides at CUSTOM_CHECK which 自选 operators the seat
//! brings — tier 5 then tier 6, up to the tier's cap (config diyBringLimits: 2), or STOP — and the game's own 自选 stock,
//! shop rolls, promotion reward and random grants follow.
//!
//! The candidate table (every (operator, skill) of a tier with its pick, module, bonds, the static 48 dyn and Y) and the
//! composed records of the seat's data view are data: `tools/gen_diy.mjs` exports them with diy.mjs's own makeDiy and the
//! remake's setDiy — nothing about the pool is hard-coded here. The pool follows ECON_DIY_POOL as diy.mjs loadPoolConfig
//! (stronghold-rl 150abbb): unset → diy_<tag>.json (the default pool file diy_pool.json), `all` → diy_<tag>_all.json, a
//! pool file → SH_DIY naming a table exported with it; SH_DIY overrides the path, and a table whose `pool` is not the
//! configured one is refused.
//!
//! The seat's data view (PlayerState.setDiy → diyGameData: `ps.gd.chess(slot)` is the composed record of a slotted slot,
//! both forms) is a per-thread view consulted by `Data::ch` and the EconTables rows for the 自选 slot ids only
//! (`view_form`): set when the seat's bring is applied, cleared when the game ends (`ViewGuard`). Every economy rule reads
//! the seat's records through it, as the JS reads `ps.gd`; `Data::ch_raw` is the match's own record (`m.gd`). A game
//! runs on one thread from start to end (sh_env); `sh_env serve` with ECON_DIY is refused.
use crate::data::{CId, Chess, Data};
use crate::econ::cands::{hash_y, Act, Cand, BONDS, DYN, DYN_MAX, MISC};
use crate::game::*;
use serde_json::{json, Value};
use std::cell::RefCell;

/// diy.mjs DIY_OBS: the observation block after the ban block (a widened net's input, rl/widen_diy.py)
pub const DIY_OBS: usize = 62;
/// cands.mjs T.DIY (one past the vocab's 12 types)
pub const T_DIY: u8 = 12;
/// cands.mjs Y_DIY_STOP
pub const Y_DIY_STOP: u8 = 5;
/// diy.mjs DIY_TIERS
pub const DIY_TIERS: [i64; 2] = [5, 6];
/// ECON_DIY_TIERS=<comma list> (2026-12-09; the evaluation uses 5): only these tiers are offered at CUSTOM_CHECK;
/// unset = every tier (5, 6). A left-out tier gets no decision, as a full one.
pub fn tier_on(tier: i64) -> bool {
    static C: std::sync::OnceLock<Option<Vec<i64>>> = std::sync::OnceLock::new();
    C.get_or_init(|| std::env::var("ECON_DIY_TIERS").ok().filter(|s| !s.trim().is_empty())
        .map(|s| s.split(',').map(|x| x.trim().parse::<i64>().expect("ECON_DIY_TIERS: comma list of tiers")).collect()))
        .as_ref().map(|v| v.contains(&tier)).unwrap_or(true)
}

/// cands.mjs diyHashY: hashY stepping over the STOP bucket
pub fn diy_hash_y(s: &str) -> u8 { let y = hash_y(s); if y == Y_DIY_STOP { Y_DIY_STOP + 1 } else { y } }

/// one form (normal / elite) of a pick in one slot: the composed record and the rows tools/gen_tables.mjs computes for a
/// preset chess (placement class, base position class, placeable summons, the loadout's attack range, bot.js rangeRec)
pub struct DiyForm {
    pub chess: Chess,
    pub place: &'static str,
    pub base_pos: &'static str,
    pub tokens: Vec<(u16, i64)>,
    pub owner_grid: Vec<(i32, i32)>,
    pub range_rec: Option<Vec<(i32, i32)>>,
    /// cultivationFor: (potential, 练度) of an owned pick; None for a prototype (shared/potential.js cultivationOf)
    pub cult: Option<(i64, i64)>,
}
/// a candidate of diy.mjs makeDiy (one (operator, skill) of a tier)
pub struct DiyCand {
    pub char_id: String,
    pub name: String,
    pub proto: bool,
    /// the checked pick (checkDiyPick: a prototype's locked skill / module)
    pub skill_index: i64,
    pub uni_equip_id: Option<String>,
    pub bonds: Vec<String>,
    pub y: u8,
    pub f: [f32; DYN],
    /// forms[slot index within the tier][0 normal, 1 elite]
    pub forms: Vec<[DiyForm; 2]>,
}
pub struct DiyTier {
    pub tier: i64,
    /// diyBringCap of the tier
    pub cap: usize,
    /// the tier's slot base ids, data order (diySlotIds filtered by tier)
    pub slots: Vec<CId>,
    /// shared/diy.js diySlot(…).shopLevel per slot
    pub shop_level: Vec<i64>,
    pub cands: Vec<DiyCand>,
}
pub struct DiyTable { pub tiers: Vec<DiyTier> }

fn cls(s: &str) -> &'static str { match s { "melee" => "melee", "ranged" => "ranged", "high" => "high", _ => "all" } }
fn grid(v: &Value) -> Option<Vec<(i32, i32)>> { v.as_array().map(|a| a.iter().map(|p| (p[0].as_f64().unwrap() as i32, p[1].as_f64().unwrap() as i32)).collect()) }

/// The 自选 pool config (stronghold-rl 150abbb diy.mjs loadPoolConfig, env ECON_DIY_POOL): unset / '' = the default pool
/// file (econ/full/diy_pool.json), `all` (any case, trimmed) = the whole pool the game offers, else a
/// pool file. The candidates live in the exported table, which records its pool (`pool`: "all" or the file's basename).
#[derive(Clone, Debug, PartialEq)]
pub enum PoolCfg { Default, All, File(String) }
/// diy.mjs DEFAULT_POOL_FILE's basename (what a default-pool table records)
pub const DEFAULT_POOL_FILE: &str = "diy_pool.json";
pub fn pool_cfg() -> PoolCfg {
    match std::env::var("ECON_DIY_POOL") {
        Err(_) => PoolCfg::Default,
        Ok(v) => { let t = v.trim(); if t.is_empty() { PoolCfg::Default } else if t.to_lowercase() == "all" { PoolCfg::All } else { PoolCfg::File(t.to_string()) } }
    }
}
impl PoolCfg {
    /// the `pool` field of a table exported with this config (diy.mjs: `D.pool === 'all' ? 'all' : path.basename(D.pool)`)
    pub fn tag(&self) -> String {
        match self { PoolCfg::Default => DEFAULT_POOL_FILE.into(), PoolCfg::All => "all".into(),
            PoolCfg::File(f) => std::path::Path::new(f).file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_else(|| f.clone()) }
    }
}
/// The table of the pool config: SH_DIY when set; else diy_<tag>.json (default pool) / diy_<tag>_all.json (ECON_DIY_POOL=all)
/// next to the tables (crate::econ::tables); a pool file needs SH_DIY naming a table exported with it.
pub fn diy_path() -> String {
    let cfg = pool_cfg();
    if let Some(p) = std::env::var("SH_DIY").ok().filter(|s| !s.is_empty()) { return p; }
    let tag = crate::version::tag();
    match cfg {
        PoolCfg::Default => crate::econ::tables::TABLES_PATH.replace("tables.json", &format!("diy_{}.json", tag)),
        PoolCfg::All => crate::econ::tables::TABLES_PATH.replace("tables.json", &format!("diy_{}_all.json", tag)),
        PoolCfg::File(f) => panic!("ECON_DIY_POOL={}: set SH_DIY to a table exported with that pool (ECON_DIY_POOL={} node tools/gen_diy.mjs <out> --version <ECON_VERSION>)", f, f),
    }
}

impl DiyTable {
    /// the exported table of this data version; the records get the ids of every slot a pick can take (0..cap)
    pub fn load(d: &mut Data) -> DiyTable {
        let path = diy_path();
        let txt = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("missing {} — run: node tools/gen_diy.mjs {} --version <ECON_VERSION> (or set SH_DIY)", path, path));
        let v: Value = serde_json::from_str(&txt).unwrap();
        // the table must be the pool ECON_DIY_POOL names (diy.mjs exports `pool`; a table without it predates the config)
        let want = pool_cfg().tag();
        match v.get("pool").and_then(|x| x.as_str()) {
            Some(p) if p == want => {}
            got => panic!("{}: exported with the 自选 pool {:?}, but ECON_DIY_POOL asks for {:?} — re-export it (ECON_DIY_POOL=… node tools/gen_diy.mjs {} --version <ECON_VERSION>) or point SH_DIY at the right table", path, got, want, path),
        }
        // the 自选 summons (data/backups.json `tokens`, the seat's view gd.token) join the token table after the data's own
        if let Some(tk) = v.get("tokens").and_then(|x| x.as_object()) {
            for (id, r) in tk {
                if d.token_ix.contains_key(id) { continue; }
                let k = d.token_ids.len() as u16;
                d.token_ids.push(id.clone()); d.token_ix.insert(id.clone(), k);
                d.econ.token_place.push(cls(r["place"].as_str().unwrap_or("all")));
                d.econ.token_owner_range.push(r["ownerRange"].as_bool().unwrap_or(false));
                d.econ.token_owner_range_outside.push(r["ownerRangeOutside"].as_bool().unwrap_or(false));
            }
        }
        let d: &Data = d;
        let ver = d.config.get("version").and_then(|x| x.get("id")).and_then(|x| x.as_str()).unwrap_or("");
        if v["version"].as_str() != Some(ver) { panic!("{} is for {:?}, the data is {}", path, v["version"], ver); }
        let limits = v.get("bringLimits").filter(|x| x.is_object()).unwrap_or_else(|| panic!("{}: this data version has no 选择自编 step (no diyBringLimits)", path));
        let backups = d.file("backups").and_then(|b| b.get("diy")).and_then(|x| x.get("slots")).cloned().unwrap_or(Value::Null);
        let mut tiers = vec![];
        for tier in DIY_TIERS {
            let t = &v["tiers"][tier.to_string()];
            let cap = limits.get(tier.to_string()).and_then(|x| x.as_u64()).unwrap_or(0) as usize;
            let slots: Vec<CId> = t["slots"].as_array().map(|a| a.iter().map(|x| d.cid(x.as_str().unwrap()).expect("diy slot")).collect()).unwrap_or_default();
            let shop_level: Vec<i64> = slots.iter().map(|&s| match backups.get(&d.ch_raw(s).id).and_then(|x| x.get("shopLevel")).and_then(|x| x.as_i64()) { Some(l) if l > 0 => l, _ => tier }).collect();
            let used = cap.min(slots.len());
            let mut cands = vec![];
            for c in t["cands"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
                let mut f = [0f32; DYN];
                for (i, x) in c["f"].as_array().unwrap().iter().enumerate() { f[i] = x.as_f64().unwrap() as f32; }
                let jf = c["forms"].as_array().unwrap();
                let mut forms = vec![];
                for &slot in &slots[..used] {
                    let form = |k: usize| -> DiyForm {
                        let src = &jf[k];
                        let id_c = if k == 0 { slot } else { d.ch_raw(slot).golden.expect("diy golden") };
                        // the composed record of the tier's first slot, with this slot's ids (gen_diy.mjs checks the rest is equal)
                        let mut rec = src["rec"].clone();
                        let own = &d.ch_raw(id_c).raw;
                        for key in ["chessId", "baseId", "goldenId", "upgradeChessId", "identifier", "shopSortId"] { rec[key] = own.get(key).cloned().unwrap_or(Value::Null); }
                        rec["diyFor"] = json!(d.ch_raw(slot).id);
                        DiyForm {
                            chess: Chess::parse(&d.ch_raw(id_c).id, &rec, &d.chess_ix, &d.bond_ix),
                            place: cls(src["place"].as_str().unwrap_or("all")), base_pos: cls(src["basePos"].as_str().unwrap_or("all")),
                            tokens: src["tokens"].as_array().unwrap().iter().filter_map(|x| d.token_ix.get(x[0].as_str().unwrap()).map(|&ti| (ti, x[1].as_i64().unwrap()))).collect(),
                            owner_grid: grid(&src["ownerGrid"]).unwrap_or_default(),
                            range_rec: grid(&src["rangeRecGrid"]),
                            cult: src["cult"].as_array().map(|a| (a[0].as_i64().unwrap(), a[1].as_i64().unwrap())),
                        }
                    };
                    forms.push([form(0), form(1)]);
                }
                cands.push(DiyCand {
                    char_id: c["charId"].as_str().unwrap().to_string(), name: c["name"].as_str().unwrap_or("").to_string(), proto: c["proto"].as_bool().unwrap_or(false),
                    skill_index: c["skillIndex"].as_i64().unwrap_or(0), uni_equip_id: c["uniEquipId"].as_str().map(|s| s.to_string()),
                    bonds: c["bonds"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default(),
                    y: c["Y"].as_u64().unwrap() as u8, f, forms,
                });
            }
            tiers.push(DiyTier { tier, cap, slots, shop_level, cands });
        }
        DiyTable { tiers }
    }
    pub fn tier_ix(&self, tier: i64) -> Option<usize> { self.tiers.iter().position(|t| t.tier == tier) }
}

// ---------------------------------------------------------------------------------------------------------------
// the seat's data view (per thread)

thread_local! {
    static VIEW: RefCell<Vec<(CId, &'static DiyForm)>> = const { RefCell::new(Vec::new()) };
}
/// the composed record (and rows) of 自选 slot id `c` (normal or elite) in the seat's data view, None when not brought
#[inline]
pub fn view_form(c: CId) -> Option<&'static DiyForm> { VIEW.with(|v| v.borrow().iter().find(|x| x.0 == c).map(|x| x.1)) }
fn set_view(v: Vec<(CId, &'static DiyForm)>) { VIEW.with(|x| *x.borrow_mut() = v); }
pub fn clear_view() { VIEW.with(|x| x.borrow_mut().clear()); }
/// the thread's view as it is (联合模拟: each seat keeps its own; crate::coop swaps it with the acting seat)
pub type View = Vec<(CId, &'static DiyForm)>;
pub fn take_view() -> View { VIEW.with(|x| std::mem::take(&mut *x.borrow_mut())) }
pub fn put_view(v: View) { set_view(v); }
/// the seat's data view of a game's bring on this thread (crate::serve evaluates captured games on its worker threads, where
/// the game's own view, set by diy_apply on the game thread, does not exist): the same (slot, form) pairs diy_apply sets
pub fn restore_view(st: &DiyState) { set_view(view_of(st)); }
/// the data view restore_view sets, as a value (crate::coop keeps one per seat)
pub fn view_of(st: &DiyState) -> View {
    let mut view: Vec<(CId, &'static DiyForm)> = vec![];
    for p in &st.roster { let fs = &st.tab.tiers[p.ti].cands[p.ci].forms[p.si]; view.push((p.base, &fs[0])); view.push((p.golden, &fs[1])); }
    view
}
/// clears the view when the game that set it ends (or panics)
pub struct ViewGuard;
impl ViewGuard { pub fn new() -> ViewGuard { clear_view(); ViewGuard } }
impl Default for ViewGuard { fn default() -> Self { Self::new() } }
impl Drop for ViewGuard { fn drop(&mut self) { clear_view(); } }

// ---------------------------------------------------------------------------------------------------------------
// the seat's state

/// one slotted slot (ps.diy): the slot ids, the tier / candidate / slot index into the table
#[derive(Clone, Copy, Debug)]
pub struct DiyPick { pub base: CId, pub golden: CId, pub tier: i64, pub ti: usize, pub ci: usize, pub si: usize }
/// DiyStock entry { cap, left, tier, shopLevel }
#[derive(Clone, Copy, Debug)]
pub struct DiyEntry { pub cap: i64, pub left: i64, pub tier: i64, pub shop_level: i64 }

#[derive(Clone)]
pub struct DiyState {
    pub tab: &'static DiyTable,
    /// ps.diy in its key order (the data's slot order)
    pub roster: Vec<DiyPick>,
    /// ps.diyStock.entries (roster order)
    pub stock: Vec<(CId, DiyEntry)>,
    /// diy.mjs summary of the bring (ps._econDiySum): picks per tier, prototypes, bonds per tier (0.5 per operator)
    pub n5: f64, pub n6: f64, pub protos: f64, pub bonds5: [f32; 26], pub bonds6: [f32; 26],
    /// games.json diy.draws: where the brought pieces came from, by caller and tier (insertion order)
    pub draws: Vec<(String, i64)>,
}
impl DiyState {
    pub fn cand(&self, p: &DiyPick) -> &'static DiyCand { &self.tab.tiers[p.ti].cands[p.ci] }
}

/// the bring step in progress (diy.mjs `st`)
pub struct BringSt { pub tier: i64, pub picks: Vec<DiyPick>, pub used_owned: Vec<String>, pub off: Vec<bool>, pub tab: &'static DiyTable }

/// diy.mjs summary(picks)
fn summary(tab: &DiyTable, picks: &[DiyPick]) -> (f64, f64, f64, [f32; 26], [f32; 26]) {
    let (mut n5, mut n6, mut protos) = (0.0, 0.0, 0.0);
    let (mut b5, mut b6) = ([0f32; 26], [0f32; 26]);
    for p in picks {
        let c = &tab.tiers[p.ti].cands[p.ci];
        if p.tier == 5 { n5 += 1.0 } else { n6 += 1.0 }
        if c.proto { protos += 1.0; }
        for b in &c.bonds { if let Some(i) = BONDS.iter().position(|x| x == b) { if p.tier == 5 { b5[i] += 0.5 } else { b6[i] += 0.5 } } }
    }
    (n5, n6, protos, b5, b6)
}

/// GameData.bondsExclude(rec, off) for a record with `bonds`
fn bonds_exclude_names(d: &Data, bonds: &[String], off: &[bool]) -> bool {
    let is_off = |b: &str| d.bid(b).map(|x| off[x as usize]).unwrap_or(false);
    if !d.regulation_bond_draw() { return !bonds.is_empty() && bonds.iter().all(|b| is_off(b)); }
    let core: Vec<&String> = bonds.iter().filter(|b| d.bid(b).map(|x| d.bond(x).is_core).unwrap_or(false)).collect();
    let rel: Vec<&String> = if core.is_empty() { bonds.iter().collect() } else { core };
    !rel.is_empty() && rel.iter().all(|b| is_off(b))
}

impl<'d> Game<'d> {
    /// Match._diyOff: the drawn bans + the mode's static list
    pub fn diy_off(&self) -> Vec<bool> {
        let mut off = vec![false; self.d.bonds.len()];
        for b in self.disabled_bonds.iter().chain(self.static_inactive_bonds.iter()) { off[*b as usize] = true; }
        off
    }
    /// diyPickOf(id): the slotted slot (normal or elite) `c` belongs to
    pub fn diy_pick_of(&self, c: CId) -> Option<DiyPick> {
        let s = self.diy.as_ref()?;
        s.roster.iter().find(|p| p.base == c || p.golden == c).copied()
    }
    /// `rec.isDiy && !rec.diyFor`: a 自选 slot this seat has not filled (甄选干员, no body to gain)
    pub fn diy_unfilled(&self, c: CId) -> bool { self.d.ch_raw(c).is_diy && self.diy_pick_of(c).is_none() }
    fn diy_entry(&mut self, base: CId) -> Option<&mut DiyEntry> { self.diy.as_mut()?.stock.iter_mut().find(|x| x.0 == base).map(|x| &mut x.1) }
    /// poolOf(base).take(base, n, { overdraw })
    pub fn pool_take(&mut self, base: CId, n: f64, overdraw: bool) -> i64 {
        if let Some(e) = self.diy_entry(base) {
            if !(n > 0.0) { return 0; }
            let k = if overdraw { n.floor() as i64 } else { (e.left.max(0) as f64).min(n.floor()) as i64 };
            e.left -= k;
            return k;
        }
        self.pool.take(base, n, overdraw)
    }
    /// poolOf(base).give(base, n)
    pub fn pool_give(&mut self, base: CId, n: f64) -> i64 {
        if let Some(e) = self.diy_entry(base) {
            if !(n > 0.0) { return 0; }
            let k = ((e.cap - e.left) as f64).min(n.floor()) as i64;
            e.left += k;
            return k;
        }
        self.pool.give(base, n)
    }
    fn diy_stock_of(&self, base: CId) -> Option<DiyEntry> { self.diy.as_ref()?.stock.iter().find(|x| x.0 == base).map(|x| x.1) }
    /// poolOf(base).has(base)
    pub fn pool_has(&self, base: CId) -> bool { if self.diy_stock_of(base).is_some() { true } else { self.pool.has(base) } }
    /// poolOf(base).left(base)
    pub fn pool_left(&self, base: CId) -> i64 { match self.diy_stock_of(base) { Some(e) => e.left.max(0), None => self.pool.left(base) } }
    /// diyRollEntries: [base, left, tier] of the stock the ordinary shop draws now (copies left, 调度中心 ≥ shopLevel)
    pub fn diy_roll_entries(&self) -> Vec<(CId, i64, i64)> {
        match &self.diy { Some(s) => s.stock.iter().filter(|(_, e)| e.left > 0 && self.shop.level >= e.shop_level).map(|(id, e)| (*id, e.left, e.tier)).collect(), None => vec![] }
    }
    /// diyStockEntries: every slotted piece with copies left (the promotion reward, random grants)
    pub fn diy_stock_entries(&self) -> Vec<(CId, i64, i64)> {
        match &self.diy { Some(s) => s.stock.iter().filter(|(_, e)| e.left > 0).map(|(id, e)| (*id, e.left, e.tier)).collect(), None => vec![] }
    }
    /// enter / leave `n` JS frames (econ: one of them is a player/economy.js method) — only kept with a 自选 roster
    #[inline]
    pub fn jsf_in(&mut self, n: i32, econ: bool) { if self.diy.is_some() { self.jsd += n; if econ { self.econ_d.push(self.jsd); } } }
    #[inline]
    pub fn jsf_out(&mut self, n: i32, econ: bool) { if self.diy.is_some() { if econ { self.econ_d.pop(); } self.jsd -= n; } }
    /// env_full's m.pool.roll wrapper (games.json diy.draws): a draw that returns a brought piece, by its caller — 'shop'
    /// when a player/economy.js frame is among the 10 frames of `new Error().stack` (the wrapper is frame 0, the roller
    /// frame 1: an economy.js frame `jsd + 1 − depth` deep), else 'reward' (pushRewardOffer rolled) or 'grant'
    pub fn diy_drawn(&mut self, id: Option<CId>, roller: &str) {
        let c = match id { Some(c) => c, None => return };
        if self.diy_pick_of(c).is_none() { return; }
        let caller = if roller == "shop" || self.econ_d.iter().any(|&e| self.jsd + 1 - e <= 9) { "shop" } else { roller };
        let k = format!("{}{}", caller, self.d.chess_tier(c));
        let s = self.diy.as_mut().unwrap();
        if let Some(x) = s.draws.iter_mut().find(|x| x.0 == k) { x.1 += 1; } else { s.draws.push((k, 1)); }
    }
    /// cands.mjs / score7.mjs tabKey: a 自选 slot is `diy:<tier>:<charId>:<elite>` (the pick the slot holds)
    pub fn tab_key(&self, c: CId) -> String {
        let rec = self.d.ch(c);
        if !rec.id.contains("_diy") { return rec.id.clone(); }
        let char_id = self.diy_pick_of(c).map(|p| self.diy.as_ref().unwrap().cand(&p).char_id.clone()).or_else(|| rec.char_id.clone());
        let tier = rec.tier.map(|t| t.to_string()).unwrap_or_else(|| "undefined".into());
        format!("diy:{}:{}:{}", tier, char_id.unwrap_or_else(|| "null".into()), if rec.is_golden { 1 } else { 0 })
    }

    /// diy.mjs encode: the observation block (DIY_OBS columns); `st` = the bring step in progress
    pub fn encode_diy(&self, st: Option<&BringSt>, out: &mut [f32]) {
        for x in out.iter_mut() { *x = 0.0; }
        let (n5, n6, protos, b5, b6) = match (st, &self.diy) {
            (Some(st), _) => summary(st.tab, &st.picks),
            (None, Some(s)) => (s.n5, s.n6, s.protos, s.bonds5, s.bonds6),
            (None, None) => (0.0, 0.0, 0.0, [0f32; 26], [0f32; 26]),
        };
        if let Some(st) = st { out[0] = 1.0; out[if st.tier == 5 { 1 } else { 2 }] = 1.0; }
        out[3] = (n5 / 2.0) as f32; out[4] = (n6 / 2.0) as f32;
        if let Some(s) = &self.diy { if !s.stock.is_empty() {
            let (mut cap, mut left, mut open) = ([0i64; 2], [0i64; 2], [0f32; 2]);
            for (_, e) in &s.stock {
                let k = match e.tier { 5 => 0, 6 => 1, _ => continue };
                cap[k] += e.cap; left[k] += e.left.max(0);
                if e.left > 0 && self.shop.level >= e.shop_level { open[k] = 1.0; }
            }
            out[5] = if cap[0] != 0 { (left[0] as f64 / cap[0] as f64) as f32 } else { 0.0 };
            out[6] = if cap[1] != 0 { (left[1] as f64 / cap[1] as f64) as f32 } else { 0.0 };
            out[8] = open[0]; out[9] = open[1];
        } }
        out[7] = (protos / 4.0) as f32;
        out[10..36].copy_from_slice(&b5);
        out[36..62].copy_from_slice(&b6);
    }

    /// diy.mjs candidates: every legal (operator, skill) for the tier's next slot, then STOP (alone when the tier is full
    /// or has nothing left to bring)
    pub fn diy_candidates(&self, tabs: &crate::econ::tabs::Tabs, st: &BringSt) -> Vec<Cand> {
        let tab = st.tab;
        let ti = tab.tier_ix(st.tier);
        let in_tier: Vec<&DiyPick> = st.picks.iter().filter(|p| p.tier == st.tier).collect();
        let cap = ti.map(|i| tab.tiers[i].cap).unwrap_or(0);
        let mut out = vec![];
        let mut stop = Cand { t: T_DIY, a: 0, b: 0, i: 0, y: Y_DIY_STOP, dy: [0.0; DYN_MAX], act: Act::DiyStop };
        stop.dy[if st.tier == 5 { 0 } else { 1 }] = 1.0;
        stop.dy[MISC] = 1.0;
        stop.dy[MISC + 1] = (in_tier.len() as f64 / (cap.max(1) as f64)) as f32;
        stop.dy[MISC + 2] = (st.picks.len() as f64 / 4.0) as f32;
        if let Some(ti) = ti {
            let t = &tab.tiers[ti];
            if let Some(&slot) = t.slots.get(in_tier.len()) { if in_tier.len() < cap {
                let a = tabs.vocab.chess_idx[slot as usize];
                for (ci, c) in t.cands.iter().enumerate() {
                    if in_tier.iter().any(|p| t.cands[p.ci].char_id == c.char_id) || (!c.proto && st.used_owned.contains(&c.char_id)) { continue; }
                    if bonds_exclude_names(self.d, &c.bonds, &st.off) { continue; }
                    // the table keeps the 48 (ECON_MORPHFEAT: columns 48–91 stay 0)
                    let mut dy = [0f32; DYN_MAX]; dy[..DYN].copy_from_slice(&c.f);
                    let mut grey = 0.0f64;
                    for b in &c.bonds {
                        let i = match BONDS.iter().position(|x| x == b) { Some(i) => i, None => continue };
                        if self.d.bid(b).map(|x| st.off[x as usize]).unwrap_or(false) { dy[16 + i] = -1.0; grey += 1.0; } else { dy[16 + i] = 1.0; }
                    }
                    dy[MISC + 1] = stop.dy[MISC + 1]; dy[MISC + 2] = stop.dy[MISC + 2]; dy[MISC + 5] = (grey / 2.0) as f32;
                    out.push(Cand { t: T_DIY, a, b: 0, i: 0, y: c.y, dy, act: Act::Diy(ti, ci) });
                }
            } }
        }
        out.push(stop);
        out
    }

    /// The bring is decided (diy.mjs bring after the policy's steps): PlayerState.setDiy(picks, { allowBot }) — the
    /// seat's data view — then Match._applyDiyBring (diyBring = the slots, buildDiyStock). Returns games.json's
    /// diy.picks [tier, charId, skill, module, slot].
    pub fn diy_apply(&mut self, st: &BringSt) -> Vec<Value> {
        let tab = st.tab;
        let d = self.d;
        // checkDiyPicks keeps the picks in the data's slot order (tier 5 then 6: the order they were made)
        let mut roster = st.picks.clone();
        roster.sort_by_key(|p| (p.tier, p.si));
        let mut view: Vec<(CId, &'static DiyForm)> = vec![];
        for p in &roster { let fs = &tab.tiers[p.ti].cands[p.ci].forms[p.si]; view.push((p.base, &fs[0])); view.push((p.golden, &fs[1])); }
        set_view(view);
        // buildDiyStock (off: the bring already left the bond-excluded picks out; bring = the roster)
        let off = self.diy_off();
        let mut stock = vec![];
        for p in &roster {
            let c = &tab.tiers[p.ti].cands[p.ci];
            if bonds_exclude_names(d, &c.bonds, &off) { continue; }
            let cap = d.pool_copies(p.base);
            if !(cap > 0) { continue; }
            stock.push((p.base, DiyEntry { cap, left: cap, tier: d.chess_tier(p.base), shop_level: tab.tiers[p.ti].shop_level[p.si] }));
        }
        let (n5, n6, protos, bonds5, bonds6) = summary(tab, &st.picks);
        let rec: Vec<Value> = st.picks.iter().map(|p| { let c = &tab.tiers[p.ti].cands[p.ci]; json!([p.tier, c.char_id, c.skill_index, c.uni_equip_id, d.ch_raw(p.base).id]) }).collect();
        self.diy = Some(Box::new(DiyState { tab, roster, stock, n5, n6, protos, bonds5, bonds6, draws: vec![] }));
        rec
    }
    /// games.json diy.stock: ps.diyStock.snapshot() ({ slot: left })
    pub fn diy_stock_json(&self) -> Value {
        let mut m = serde_json::Map::new();
        if let Some(s) = &self.diy { for (id, e) in &s.stock { m.insert(self.d.ch_raw(*id).id.clone(), json!(e.left.max(0))); } }
        Value::Object(m)
    }
}
