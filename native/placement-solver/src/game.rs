//! The match + its one player (solo 规程, one bot seat): server/match/Match.js + PlayerState.js state. Every method of the
//! remake that the economy path runs is ported onto `Game` (one struct, so effect handlers can touch anything without
//! borrow juggling). Field names follow the JS; comments name the JS function a block ports.
use crate::data::{BId, CId, Data, IId};
use crate::jsv::Obj;
use crate::pool::{ItemDebt, SharedPool};
use crate::rng::Rng;
use crate::waves::{Setup, Wave};
use serde_json::Value;

pub const HAND_SIZE: usize = 10;
pub const TEMP_SIZE: usize = 5;
/// SH_ITEM_ROW == "1" (2026-12-12, as in the real game): an item can be
/// equipped only from the 整备区 or the 5-slot equipment row, not from the overflow queue past it (the real game shows those at
/// positions ≤ −5 and lets them in when a row slot frees). Off: any unequipped item can be equipped (the remake 0.4.1).
/// SH_ITEM_W="<item id>:<w>,…" (2026-12-12, training only via ECON_TRAIN_ONLY: more 拟态物质 for the net to learn it from): the item's
/// weight in the shop's and the effects' item picks (default 1, which leaves the picks and their RNG use unchanged)
pub fn item_w(id: &str) -> f64 {
    static M: std::sync::OnceLock<Vec<(String, f64)>> = std::sync::OnceLock::new();
    let m = M.get_or_init(|| std::env::var("SH_ITEM_W").unwrap_or_default().split(',').filter_map(|kv| { let (k, v) = kv.split_once(':')?; Some((k.trim().to_string(), v.trim().parse::<f64>().ok()?)) }).collect());
    m.iter().find(|x| x.0 == id).map(|x| x.1.max(0.0)).unwrap_or(1.0)
}
pub fn item_row_only() -> bool { static M: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *M.get_or_init(|| std::env::var("SH_ITEM_ROW").ok().as_deref() == Some("1")) }
/// SH_OVERFLOW_STAY=1: an item in the overflow queue (past the 5-slot equipment row) stays there when the row frees a
/// slot (player::fill_split_hand); the real game does not pull it in (winpc live 12-15). Default off: t5i1398 and older
/// trained with the remake's refill (pieces.js _fillSplitHand)
pub fn overflow_stay() -> bool { static M: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *M.get_or_init(|| std::env::var("SH_OVERFLOW_STAY").ok().as_deref() == Some("1")) }
pub const FIELD_R0: i32 = 9;
pub const FIELD_R1: i32 = 12;
pub const FIELD_C0: i32 = 2;
pub const FIELD_C1: i32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind { Chess, Item, Token }
impl Kind { pub fn as_str(&self) -> &'static str { match self { Kind::Chess => "chess", Kind::Item => "item", Kind::Token => "token" } } }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir { Up, Right, Down, Left }
impl Dir {
    pub fn as_str(&self) -> &'static str { match self { Dir::Up => "UP", Dir::Right => "RIGHT", Dir::Down => "DOWN", Dir::Left => "LEFT" } }
    pub fn parse(s: &str) -> Option<Dir> { match s { "UP" => Some(Dir::Up), "RIGHT" => Some(Dir::Right), "DOWN" => Some(Dir::Down), "LEFT" => Some(Dir::Left), _ => None } }
    pub fn vec(&self) -> (i32, i32) { match self { Dir::Up => (1, 0), Dir::Right => (0, 1), Dir::Down => (-1, 0), Dir::Left => (0, -1) } }
    /// sim/dir.js mirrorDir: RIGHT ↔ LEFT
    pub fn mirror(&self) -> Dir { match self { Dir::Right => Dir::Left, Dir::Left => Dir::Right, d => *d } }
    pub fn opposite(&self) -> Dir { match self { Dir::Up => Dir::Down, Dir::Down => Dir::Up, Dir::Right => Dir::Left, Dir::Left => Dir::Right } }
}
/// sim/dir.js rotateOffset
pub fn rotate_offset(dr: i32, dc: i32, d: Dir) -> (i32, i32) {
    match d { Dir::Up => (dc, -dr), Dir::Left => (-dr, -dc), Dir::Down => (-dc, dr), Dir::Right => (dr, dc) }
}
/// sim/dir.js frontOf
pub fn front_of(r: i32, c: i32, d: Dir) -> (i32, i32) { let (a, b) = d.vec(); (r + a, c + b) }

pub type Key = (i32, i32);
pub fn key_str(k: Key) -> String { format!("{},{}", k.0, k.1) }
pub fn in_field(r: i32, c: i32) -> bool { r >= FIELD_R0 && r <= FIELD_R1 && c >= FIELD_C0 && c <= FIELD_C1 }

#[derive(Debug, Clone)]
pub struct Piece {
    pub uid: u32,
    pub kind: Kind,
    /// chess / item / token table index
    pub id: u16,
    /// equipped items (chess only; JS `undefined` for others → empty)
    pub items: Vec<Piece>,
    /// token stack count (JS: undefined for chess / items)
    pub count: Option<i64>,
    pub owner_uid: Option<u32>,
    pub pool_copies: i64,
    pub bought_round: i64,
    /// free-form JS object (sellPrice, sellBonus, sellFixed, round counters …), kept as JSON for exact traces
    pub meta: Obj,
    /// facing on the board (JS: undefined until placed)
    pub dir: Option<Dir>,
    pub defer_merge: bool,
    pub pending_fusion: bool,
    pub merged_into: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct Slot {
    pub kind: Kind, // chess | item
    pub id: u16,
    pub base_price: f64,
    pub frozen: bool,
    pub sold: bool,
}

#[derive(Debug, Clone)]
pub struct Shop {
    pub level: i64,
    pub upgrade_price: f64,
    pub slots: Vec<Option<Slot>>,
    pub frozen: bool,
    pub free_refreshes: i64,
    /// (chess, item) slot counts of the last roll (JS shop.layout; None until the first roll)
    pub layout: Option<(usize, usize)>,
    /// special-refresh charges (bond id, count); JS shop.bondRefresh (absent when empty)
    pub bond_refresh: Vec<(BId, i64)>,
}

#[derive(Debug, Clone)]
pub struct OfferSlot { pub kind: Kind, pub id: u16, pub price: f64, pub sold: bool }
#[derive(Debug, Clone)]
pub struct Offer {
    pub tier: Option<i64>,
    pub source: String,
    pub label: Option<String>,
    pub slots: Vec<OfferSlot>,
    pub picks: Option<i64>,
    pub taken: i64,
    /// 0.4.1 acquire.js `due` (_tempDueNow at the push): the offer lapses, unpicked, at the end of that prep (lapseOffers)
    pub due: i64,
}

#[derive(Debug, Clone)]
pub struct Bounty {
    pub id: String,
    /// the bounty card (JSON, as the draft built it; rules.mjs rewrites payout to 'kill')
    pub card: Value,
    pub rounds_left: i64,
    pub chooser: Option<String>,
    /// rules.mjs `_econPick`: the round it was picked
    pub econ_pick: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BondState { pub count: f64, pub active: bool, pub tier: i64, pub layers: f64, pub harmony: f64 }

#[derive(Debug, Clone, Default)]
pub struct RoundStats { pub refreshes: i64, pub buys: i64, pub sells: i64, pub spent: f64, pub gained_chess: i64, pub arts: i64, pub extra: Vec<(String, f64)> }
#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub dmg_dealt: f64, pub kills: f64, pub leaks: f64, pub gold: f64, pub refreshes: i64, pub merges: i64, pub item_merges: i64, pub items_equipped: i64,
    pub boss_damage: f64, pub lp_lost: f64, pub buys: i64, pub sells: i64, pub perfect_rounds: i64, pub funds_gained: f64, pub healing: f64, pub perfect_streak: i64,
}

#[derive(Debug, Clone)]
pub struct CommandRecord { pub effect_id: String, pub current_cost: f64, pub used: i64, pub round: i64, pub ready_round: i64, pub total_used: i64 }
#[derive(Debug, Clone)]
pub struct Command { pub band_id: String, pub current_effect_id: Option<String>, pub records: Vec<CommandRecord>, pub swapped: bool }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase { Lobby, InfoCheck, BandDraft, CustomCheck, BattleCheck, RoundStart, SpDraft, Prep, Combat, Settle, FinalAssault, HiddenCore, Result }
impl Phase {
    pub fn as_str(&self) -> &'static str {
        match self { Phase::Lobby => "LOBBY", Phase::InfoCheck => "INFO_CHECK", Phase::BandDraft => "BAND_DRAFT", Phase::CustomCheck => "CUSTOM_CHECK", Phase::BattleCheck => "BATTLE_CHECK", Phase::RoundStart => "ROUND_START", Phase::SpDraft => "SP_DRAFT", Phase::Prep => "PREP", Phase::Combat => "COMBAT", Phase::Settle => "SETTLE", Phase::FinalAssault => "FINAL_ASSAULT", Phase::HiddenCore => "HIDDEN_CORE", Phase::Result => "RESULT" }
    }
}

/// Where a piece is (PlayerState.find): hand / temp index, board key, or equipped on a holder (holder's location + item index).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loc { Hand(usize), Temp(usize), Board(Key), Equipped { holder: Holder, idx: usize } }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder { Hand(usize), Temp(usize), Board(Key) }
impl Loc {
    pub fn area(&self) -> &'static str { match self { Loc::Hand(_) => "hand", Loc::Temp(_) => "temp", Loc::Board(_) => "board", Loc::Equipped { .. } => "equipped" } }
}

/// Error codes of the remake's `fail()` (server/match/match/common.js); Ok = OK.
pub type R = Result<(), &'static str>;

/// The insertion-ordered board (a JS Map 'r,c' → piece)
#[derive(Debug, Clone, Default)]
pub struct Board { pub v: Vec<(Key, Piece)> }
impl Board {
    pub fn get(&self, k: Key) -> Option<&Piece> { self.v.iter().find(|x| x.0 == k).map(|x| &x.1) }
    pub fn get_mut(&mut self, k: Key) -> Option<&mut Piece> { self.v.iter_mut().find(|x| x.0 == k).map(|x| &mut x.1) }
    pub fn has(&self, k: Key) -> bool { self.v.iter().any(|x| x.0 == k) }
    /// Map.set: replace in place, else append
    pub fn set(&mut self, k: Key, p: Piece) { if let Some(x) = self.v.iter_mut().find(|x| x.0 == k) { x.1 = p; } else { self.v.push((k, p)); } }
    pub fn delete(&mut self, k: Key) -> Option<Piece> { let i = self.v.iter().position(|x| x.0 == k)?; Some(self.v.remove(i).1) }
    pub fn clear(&mut self) { self.v.clear(); }
    /// board.js boardOrder: top row first (row desc), then col asc — keys only
    pub fn order(&self) -> Vec<Key> {
        let mut ks: Vec<Key> = self.v.iter().map(|x| x.0).collect();
        ks.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        ks
    }
}

#[derive(Clone)]
pub struct Game<'d> {
    pub d: &'d Data,
    // ---- match
    pub seed: u32,
    pub round: i64,
    pub phase: Phase,
    pub rng_setup: Rng,
    pub rng_shop: Rng,
    pub rng_waves: Rng,
    pub rng_draft: Rng,
    pub rng_bots: Rng,
    pub rng_meta: Rng,
    pub setup: Setup,
    pub stage_id: Option<String>,
    pub boss_id: Option<String>,
    pub disabled_bonds: Vec<BId>,
    pub static_inactive_bonds: Vec<BId>,
    pub banned_chess: Vec<CId>,
    pub bond_choice: Option<([Vec<BId>; 2], Option<usize>)>,
    pub pool: SharedPool,
    pub item_debt: ItemDebt,
    pub uid_seq: u32,
    pub wave: Option<Wave>,
    pub boss_wave: Option<Wave>,
    pub hidden_layer_sum: f64,
    pub dispatch_depth: u32,
    // ---- player (PlayerState)
    pub band_id: Option<String>,
    pub lp: f64,
    pub alive: bool,
    pub ready: bool,
    pub funds: f64,
    pub pending_funds: f64,
    pub shop: Shop,
    pub offers: Vec<Offer>,
    pub hand: [Option<Piece>; HAND_SIZE],
    pub temp: Vec<Option<Piece>>,
    pub preps_ended: i64,
    pub temp_due: Vec<(u32, i64)>,
    pub board: Board,
    pub layers: Vec<(BId, f64)>,    // ps.layers (insertion-ordered object)
    pub bonds: Vec<Option<BondState>>, // computeBonds (None = omitted: mode-inactive)
    pub bond_count_bonus: Vec<(BId, i64)>,
    pub effects: Vec<Obj>,
    pub bounties: Vec<Bounty>,
    pub counters: Obj,
    pub rc: RoundStats,
    pub deploy_cap_bonus: i64,
    pub deploy_cap_min: i64,
    pub stats: Stats,
    pub credited_kills: f64,
    pub command: Option<Command>,
    pub command_marks: Vec<Value>,
    pub command_drafts: Vec<Value>,
    pub loadout: Vec<(CId, i64, Option<String>)>, // base chess → (skill index, module)
    pub deploy_map: Option<Vec<(Key, bool)>>,    // true = melee, false = ranged
    pub deploy_field: Option<&'static str>,
    pub legality_stale: bool,
    pub temp_layers: Option<Vec<(BId, f64)>>,
    pub defer_item_merge: i64,
    // ---- env (rules.mjs / env_full state attached to the player)
    pub econ_acc: Vec<(BId, f64)>,      // ps._econAcc
    pub econ_snap: Option<crate::econ::rules::Snap>,
    pub econ_links: Vec<(u32, u32)>,    // ps._econLinks (insertion-ordered Map source → target)
    pub econ_bounty: f64,
    pub bot_fa_hunt: Option<i64>,
    /// bot.js bondPlan memory: ps._botFocus (key, focus, second) and ps._botFocusId
    pub bot_focus: Option<(String, Option<crate::data::BId>, Option<crate::data::BId>)>,
    pub bot_focus_id: Option<crate::data::BId>,
    /// bot.rs field_model cache: (round, stage, normal wave?, wave template, spawn count) → model
    pub fm_cache: std::cell::RefCell<Option<((i64, Option<String>, bool, Option<String>, usize), std::rc::Rc<crate::bot::Model>)>>,
    pub ended: bool,
    /// pieces a merge consumed (JS keeps the objects: a refresh dispatch still runs their 特质, effectsMeta.js #627)
    pub merged_pieces: Vec<Piece>,
    /// chess units fielded in the last (empty) battle: its unitsEnd alive operators
    pub battle_living_chess: i64,
    /// ECON_REAL: the battle-skip rules are off (bounty cards keep their payout)
    pub real_battles: bool,
    /// calls of not-yet-ported legacy heuristics (sellWeakestHand)
    pub todo_hits: i64,
    /// the rules stream state (trace only)
    pub wrs_s: u32,
    /// 选择自编 (ECON_DIY): the seat's 自选 roster, stock and bring summary (crate::diy); None = nothing brought
    pub diy: Option<Box<crate::diy::DiyState>>,
    /// ECON_DIY: the JS call depth (frames) of the running code and the depths of the economy.js frames on it (crate::diy
    /// jsf_in / jsf_out: games.json diy.draws classifies a draw by env_full's 10-frame stack trace)
    pub jsd: i32, pub econ_d: Vec<i32>,
}
