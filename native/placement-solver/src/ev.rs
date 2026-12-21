//! Dispatcher hooks and the mutable event object handlers read / write (effectsMeta.js HOOKS; `ev` is a plain JS object
//! there — here one struct with the fields any hook uses).
use crate::game::{Piece, Slot};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hook {
    RoundStart, Income, PrepStart, PrepEnd, Gain, Sold, Refresh, Price, Buy, Spend, Merge, LevelUp, BattleStart, BattleResult,
    ChoicePick, Equip, Art, Destroy, Layers, ActiveBonds,
}
impl Hook {
    pub fn name(&self) -> &'static str {
        match self {
            Hook::RoundStart => "onRoundStart", Hook::Income => "onIncome", Hook::PrepStart => "onPrepStart", Hook::PrepEnd => "onPrepEnd",
            Hook::Gain => "onGain", Hook::Sold => "onSold", Hook::Refresh => "onRefresh", Hook::Price => "onPrice", Hook::Buy => "onBuy",
            Hook::Spend => "onSpend", Hook::Merge => "onMerge", Hook::LevelUp => "onLevelUp", Hook::BattleStart => "onBattleStart",
            Hook::BattleResult => "onBattleResult", Hook::ChoicePick => "onChoicePick", Hook::Equip => "onEquip", Hook::Art => "onArt",
            Hook::Destroy => "onDestroy", Hook::Layers => "onLayers", Hook::ActiveBonds => "onActiveBonds",
        }
    }
    /// garrison eventType → hook (GARRISON_HOOK)
    pub fn of_garrison_event(t: &str) -> Option<Hook> {
        match t {
            "SERVER_GAIN" => Some(Hook::Gain), "SERVER_PREP_START" => Some(Hook::PrepStart), "SERVER_PREP_FIN" => Some(Hook::PrepEnd),
            "SERVER_CHESS_SOLD" => Some(Hook::Sold), "SERVER_PRICE" => Some(Hook::Price), "SERVER_REFRESH_SHOP" => Some(Hook::Refresh),
            "SERVER_BATTLE_FIN" => Some(Hook::BattleResult), _ => None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Ev {
    pub round: Option<i64>,
    /// onGain / onSold / onBuy / onMerge / onTraitDeploy: the piece (a snapshot: JS hands the live object, handlers read
    /// its id / uid / items; a handler that needs the live piece looks it up by uid)
    pub piece: Option<Piece>,
    pub kind: Option<&'static str>,
    pub source: Option<String>,
    /// onIncome
    pub income: f64,
    pub pending: f64,
    /// onPrice
    pub slot: Option<Slot>,
    pub price: f64,
    /// onSold
    pub gain: f64,
    /// onRefresh
    pub free: bool,
    pub trigger: bool,
    /// onSpend
    pub amount: f64,
    pub reason: String,
    pub total: f64,
    /// onLevelUp
    pub level: i64,
    /// onLayers
    pub bond_id: Option<u8>,
    pub from: f64,
    pub to: f64,
    /// onActiveBonds
    pub activated: Vec<u8>,
    pub deactivated: Vec<u8>,
    /// onMerge
    pub consumed: Vec<u32>,
    pub area: Option<&'static str>,
    pub base_id: Option<u16>,
    pub item_id: Option<u16>,
    /// onEquip / onDestroy (item hooks)
    pub item: Option<Piece>,
    pub target_uid: Option<u32>,
    pub holder_uid: Option<u32>,
    pub golden: bool,
    pub keep: bool,
    pub error: Option<&'static str>,
    pub consumed_flag: bool,
    /// onBattleResult
    pub lp_loss: f64,
    pub perfect: bool,
    /// onChoicePick: the card (JSON)
    pub card: Option<Value>,
    /// onBattleStart: spawns etc. are not modelled (the battle is empty); handlers that edit them have no economy effect
    pub battle_kind: Option<&'static str>,
}
