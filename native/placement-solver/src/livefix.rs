//! SH_LIVE_LAYERS (2026-12-14): opt-in rule fixes for the bond layers an operator trait gives during the prep, found by
//! re-doing every prep step of official-game matches in the engine (22 single 规程20 matches of 12-13/12-14, 3074 in-prep steps — buys, refreshes, sales, item uses, merges — and 269 prep ends,
//! each from the real state before the step). Every in-prep step already matched; the rules below are the prep-end
//! mismatches (12 of 269); each call site's doc comment has the real numbers.
//! The value is `all` / `1` or a comma list of the short names below; unset or empty = every fix off, i.e. the engine as
//! before bit for bit (the training default). An unknown name panics, so a typo cannot silently leave a fix off.

/// short names, in bit order
const NAMES: &[&str] = &["difflv", "toplayer"];

/// `difflv`: 维娜·维多利亚's 「场上每有一名不同阶的【维多利亚】干员，使已激活的【维多利亚】【奇迹】层数+2」 counts the distinct tiers of
/// the board's 维多利亚 operators only (the first bond of bbStr.bond) and gives that count × multi to each listed bond; off,
/// each listed bond counts its own members' tiers (奇迹 then counts 复奏 / 云迹 too) — effects.rs SERVER_ADD_BOND_METHOD
pub const DIFFLV: u32 = 1 << 0;
/// `toplayer`: the 休整期结束时 traits run in the real game's piece order — the 整备区 first (slot 0 → 9), then the board row by row
/// from the lowest row, left to right (the server's position code ascending) — and 夏栎 / 星源's 「使当前已激活且层数最多的盟约层数
/// +N」 breaks a tie by the board in that order (the first bond met); off, the board first (top row first) then the 整备区, a tie
/// to the earlier bond id — effects.rs run_garrisons (onPrepEnd), SERVER_ADD_BOND_ACTIVATED_MOST_LAYER
pub const TOPLAYER: u32 = 1 << 1;

fn mask() -> u32 {
    static M: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *M.get_or_init(|| {
        let v = std::env::var("SH_LIVE_LAYERS").unwrap_or_default();
        let mut m = 0u32;
        for name in v.split(',').map(|x| x.trim()).filter(|x| !x.is_empty()) {
            if name == "all" || name == "1" { m |= (1u32 << NAMES.len()) - 1; continue; }
            match NAMES.iter().position(|n| *n == name) {
                Some(i) => m |= 1 << i,
                None => panic!("SH_LIVE_LAYERS: unknown fix {:?} (known: all, 1, {})", name, NAMES.join(", ")),
            }
        }
        m
    })
}

/// is the fix `bit` (DIFFLV, …) on
#[inline]
pub fn on(bit: u32) -> bool { mask() & bit != 0 }
