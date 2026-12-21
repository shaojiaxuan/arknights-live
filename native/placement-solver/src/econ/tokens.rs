//! SH_TOK=1: the attention net's input (stronghold-rl econ/full/attn/DESIGN.md): per decision a set of tokens — one
//! global, one per operator (board, hand, overflow), one per shop slot, one per main bond, one per item card — and per
//! candidate up to two pointers into that set. Written next to the usual step files (sh_env: tn.u8, ti.i16, tf.f16,
//! cp.i16, lg.f32); reading the game state only (no RNG, no state change), so the games are the same with or without it.
//!
//! Int columns (TI), by token type:
//!   0 type: 0 global, 1 unit, 2 shop, 3 bond, 4 item card
//!   1 id: global boss family + 1 · unit / shop chess vocab index (1-based) · bond index + 1 (BONDS order) · item vocab index
//!   2 global leader pair + 1 (11 = other) · unit item 1 · shop item vocab index (item slots)
//!   3 global round · unit item 2
//!   4 global phase (1 econ, 2 offer, 3 card, 4 diy) · unit item 3
//!   5 global hidden core + 1 from the Hidden Core round on (HIDDEN order; 0 before) · unit board cell 1 + (r − 9) × 9 + (c − 2)
//!     (0 off the board) · shop slot + 1
//!   6 global stage + 1 (STAGES order; 0 unknown) with SH_MAP_FEAT=1, else 0 · unit facing (1 up, 2 right, 3 down, 4 left; 0 none)
//!   7–10 unit / shop chess: its bonds + 1 (BONDS order, morph-granted included for units; up to 4)
//!   11 unit / item card: where (1 board, 2 hand, 3 overflow / temp)
//!   7–11 global, SH_MAP_FEAT=1: the special tiles of the field of the coming fight counted over its deployable cells (board.rs
//!     build_deploy_map) — every kind k with n > 0 cells (kind order, ≤ 5) as (k − 1) × CNT_CAP + min(n, CNT_CAP) (1–120); kinds:
//!     1 沼泽 mire, 2 烟雾 smog, 3 深水 deepsea, 4 活性源石 infection, 5 加速 speedup, 6 草丛 duelGrass, 7 another special floor
//!     (a legend `special` / `terrain` / tile key not known here), 8 a blower's airflow (气流); 0 after the last; 0 without the switch
//! Float columns (TF): see the fill blocks below (global, units, shop slots, bonds, item cards). Columns added later, 0 unless
//! their switch is on (a net trained without them has untrained fproj weights there: zero them, stronghold-rl attn/zero_inputs.py /
//! ppo_attn.py ECON_ZERO_IN; fproj column = token type × 32 + float column):
//!   global 30 / 31   ECON_OFFER_FEAT (2026-12-12): a reward offer waiting for room — its best open slot's tier / 6, a merge
//!   unit 22, item 7  ECON_MERGE_FEAT (2026-12-12): a 拟态物质-like item completes this operator's merge / this card does
//!   unit 23–31       SH_MAP_FEAT (2026-12-15), board units only: the special tile under the operator on the field of the coming
//!                    fight (Game::deploy_field_of: the normal board, or the boss field's left half in the leader rounds) —
//!                    23–29 the kind one-hot (column 22 + kind 1–7 above), 30 on a blower's airflow, 31 the airflow's ATK change
//!                    for the operator's facing (blower_s_character[equal|vertical|opposite].atk: +0.3 / 0 / −0.3 in V3_1);
//!                    fproj columns 55–63.
//! SH_MAP_FEAT=1's int columns (global 6 the stage, 7–11 the tile counts) are the 'stage' and 'tilecnt' embedding sections of
//! attn/model.py, read through the exported net's `off` table: a net exported without them ignores the columns. Every cell comes
//! from the stage data (rows + tiles legend + blower devices; sh_env map-tiles dumps them). Unset: byte-identical tokens.
use super::cands::{lg, Act, Cand, Ctx, BONDS};
use super::encode::St;
use super::tabs::Tabs;
use crate::data::CId;
use crate::game::*;

pub const TI: usize = 12;
pub const TF: usize = 32;
pub const TY_GLOBAL: i16 = 0;
pub const TY_UNIT: i16 = 1;
pub const TY_SHOP: i16 = 2;
pub const TY_BOND: i16 = 3;
pub const TY_ITEM: i16 = 4;
const BOSSES: [&str; 10] = ["boss_1", "boss_2", "boss_3", "boss_4", "boss_6", "boss_7", "boss_11", "boss_12", "boss_13", "boss_17"];
/// the hidden cores (mode hiddenBossWeights): 胄 铳 管 械 茧 鳍
const HIDDEN: [&str; 6] = ["boss_8", "boss_9", "boss_10", "boss_14", "boss_15", "boss_16"];
const LEADER_PAIRS: [&str; 10] = ["1000/25", "1100/60", "700/50", "500/50", "1030/20", "800/40", "600/30", "800/30", "1000/10", "1200/30"];
const RULE_LEVEL: [f64; 16] = [1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 5.0, 5.0, 5.0, 5.0, 5.0, 5.0, 5.0, 5.0];

/// every act3autochess_m* stage of the game data (V3_1 / V3_1_1 stages.json order, the multi-player / 终极 modes' included: the
/// same ten in every mode list). The stage column holds the index + 1 (0: no stage or another one). Stable: a new stage goes at
/// the end (the 'stage' section of attn/model.py then grows by a zero row, as pad_emb pads it).
pub const STAGES: [&str; 10] = ["act3autochess_m01", "act3autochess_m02", "act3autochess_m03", "act3autochess_m04", "act3autochess_m05",
    "act3autochess_m06", "act3autochess_m09", "act3autochess_m10", "act3autochess_m11", "act3autochess_m12"];
/// the special floors' fixed ids (grid.rs Tile.terrain = sim devices.rs codes 1–6): 1 mire 2 smog 3 deepsea 4 infection 5 speedup
/// 6 duelGrass; 7 (TILE_OTHER) any other special floor; 8 (TILE_AIRFLOW, counts only) a blower's airflow
pub const TERRAINS: [&str; 6] = ["mire", "smog", "deepsea", "infection", "speedup", "duelGrass"];
pub const TILE_OTHER: u8 = 7;
pub const TILE_AIRFLOW: u8 = 8;
/// the plain tile keys of every data version (act1–act3 stages.json): another key, or a legend `special` that is neither one of
/// TERRAINS nor a start / end / teleport mark, is TILE_OTHER
const PLAIN_TILES: [&str; 11] = ["tile_forbidden", "tile_road", "tile_floor", "tile_wall", "tile_fence_bound", "tile_achand", "tile_acbag",
    "tile_start", "tile_end", "tile_telin", "tile_telout"];
const PLAIN_SPECIAL: [&str; 4] = ["start", "end", "telin", "telout"];
/// the global token's tile-count columns 7–11: value = (kind − 1) × CNT_CAP + min(count, CNT_CAP)
pub const CNT_CAP: usize = 15;
/// deploy fields (board.rs field_tile) in MapTiles.counts order
pub const FIELDS: [&str; 3] = ["normal", "bossL", "bossR"];

/// SH_TOK == "1"
pub fn on() -> bool { static M: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *M.get_or_init(|| std::env::var("SH_TOK").ok().as_deref() == Some("1")) }
/// SH_MAP_FEAT == "1" (2026-12-15): the stage and the field's special-tile counts (global int columns 6–11) and the special tile
/// under each board unit (unit float columns 23–31); unset, the tokens are byte-identical to before
pub fn map_feat() -> bool { static M: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *M.get_or_init(|| std::env::var("SH_MAP_FEAT").ok().as_deref() == Some("1")) }
/// SH_POOL_FEAT == "1" (2026-12-16, the public count a strong player tracks): Toks.p, one more float per token — for every unit
/// token and every shop slot holding an operator, the copies of its base chess still in the shared pool as the acting seat can
/// infer them: (cap − the copies its teammates held at the last team snapshot (crate::econ::team, co-op only) − its own copies now)
/// ÷ cap, clamped to [0, 1]; 0 for the other tokens and for a chess not in the pool. Not a TF column (every unit column is taken):
/// sh_env writes it as tp.f16 (one value per token) and the net reads it through its own tensor pool_emb.weight (NTYPE × d, model.py
/// pool=True, zero at the start), so a net without pool_emb — or with it at zero — plays exactly as before. Unset: Toks.p is empty
/// and every output is byte-identical.
pub fn pool_feat() -> bool { static M: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *M.get_or_init(|| std::env::var("SH_POOL_FEAT").ok().as_deref() == Some("1")) }

/// the stage column's value: STAGES index + 1, 0 for none / another stage (an unlisted act3autochess_m* stage is reported once)
pub fn stage_code(stage: Option<&str>) -> i16 {
    let s = match stage { Some(s) => s, None => return 0 };
    match STAGES.iter().position(|x| *x == s) {
        Some(i) => i as i16 + 1,
        None => {
            static W: std::sync::Once = std::sync::Once::new();
            if s.starts_with("act3autochess_m") { W.call_once(|| eprintln!("tokens: stage {} is not in tokens::STAGES (stage column 0)", s)); }
            0
        }
    }
}

/// one stage's special tiles by stage tile (r × COLS + c): the kind (1–7, 0 none: the battle grid's terrain, else the legend
/// entry's `special`; an unknown special, terrain or tile key → TILE_OTHER) and the blowers' airflow (sim devices.rs install: active blowers,
/// their rangeTiles; a later blower overwrites a tile) — its direction and blower_s_character[equal / vertical / opposite].atk;
/// per deploy field (FIELDS) the count of each kind 1–8 on its deployable cells (board.rs build_deploy_map, as the game builds it)
pub struct MapTiles { pub kind: Vec<u8>, pub flow: Vec<Option<(Dir, [f64; 3])>>, pub counts: [[u8; 8]; 3] }

fn build_map_tiles(d: &crate::data::Data, stage_id: &str) -> MapTiles {
    use crate::grid::{Grid, COLS, ROWS};
    let n = (ROWS * COLS) as usize;
    let mut m = MapTiles { kind: vec![0; n], flow: vec![None; n], counts: [[0; 8]; 3] };
    let st = match d.rec("stages", stage_id) { Some(s) => s, None => return m };
    let g = Grid::new(st, (0, ROWS - 1, 0, COLS - 1));
    let tid = |x: &str| TERRAINS.iter().position(|y| *y == x).map(|i| i as u8 + 1);
    for (k, t) in g.tiles.iter().enumerate() {
        m.kind[k] = t.terrain.as_deref().and_then(tid)
            .or_else(|| t.special.as_deref().and_then(tid))
            .or_else(|| match t.special.as_deref() { Some(x) if !x.is_empty() && !PLAIN_SPECIAL.contains(&x) => Some(TILE_OTHER), _ => None })
            .or_else(|| if t.terrain.as_deref().map(|x| !x.is_empty()).unwrap_or(false) { Some(TILE_OTHER) } else { None })
            .or_else(|| if PLAIN_TILES.contains(&t.key.as_str()) { None } else { Some(TILE_OTHER) })
            .unwrap_or(0);
    }
    let num = |v: Option<&serde_json::Value>| { let x = crate::jsv::to_number(v); if x.is_finite() { x } else { 0.0 } };
    let sp_bb = st.get("special").and_then(|s| s.get("blower")).and_then(|b| b.get("bb")).filter(|x| !x.is_null()).cloned();
    for dv in st.get("devices").and_then(|x| x.as_array()).map(|a| a.as_slice()).unwrap_or(&[]) {
        if dv.get("role").and_then(|x| x.as_str()) != Some("blower") { continue; }
        let active = match dv.get("active").and_then(|a| a.as_bool()) { Some(a) => a, None => !crate::jsv::truthy(dv.get("hidden")) };
        if !active { continue; }
        let dir = match Dir::parse(&dv.get("dir").and_then(|x| x.as_str()).unwrap_or("UP").to_uppercase()) { Some(x) => x, None => continue };
        let bb = dv.get("skill").and_then(|s| s.get("bb")).filter(|x| !x.is_null()).cloned().or(sp_bb.clone()).unwrap_or(serde_json::Value::Null);
        let atk = ["equal", "vertical", "opposite"].map(|rel| num(bb.get(&format!("blower_s_character[{}].atk", rel))));
        for p in dv.get("rangeTiles").and_then(|x| x.as_array()).map(|a| a.as_slice()).unwrap_or(&[]) {
            let (r, c) = match (p.get(0).and_then(|x| x.as_f64()), p.get(1).and_then(|x| x.as_f64())) { (Some(r), Some(c)) => (r, c), _ => continue };
            if r.fract() != 0.0 || c.fract() != 0.0 || !Grid::in_bounds(r as i32, c as i32) { continue; }
            m.flow[(r as i32 * COLS + c as i32) as usize] = Some((dir, atk));
        }
    }
    for (fi, field) in FIELDS.iter().enumerate() {
        for ((r, c), _) in crate::board::build_deploy_map(d, Some(stage_id), field) {
            let (sr, sc) = crate::board::field_tile(field, r, c);
            if !Grid::in_bounds(sr, sc) { continue; }
            let k = (sr * COLS + sc) as usize;
            if m.kind[k] > 0 { let x = &mut m.counts[fi][m.kind[k] as usize - 1]; *x = x.saturating_add(1); }
            if m.flow[k].is_some() { let x = &mut m.counts[fi][TILE_AIRFLOW as usize - 1]; *x = x.saturating_add(1); }
        }
    }
    m
}

/// MapTiles of a stage of `d`, built once per thread
pub fn map_tiles(d: &crate::data::Data, stage: &str) -> std::rc::Rc<MapTiles> {
    thread_local! { static C: std::cell::RefCell<Vec<(usize, String, std::rc::Rc<MapTiles>)>> = const { std::cell::RefCell::new(Vec::new()) }; }
    let dk = d as *const crate::data::Data as usize;
    C.with(|c| {
        if let Some(x) = c.borrow().iter().find(|x| x.0 == dk && x.1 == stage) { return x.2.clone(); }
        let m = std::rc::Rc::new(build_map_tiles(d, stage));
        c.borrow_mut().push((dk, stage.to_string(), m.clone()));
        m
    })
}

/// SH_MAP_FEAT's unit float columns 23–31 (index 0 = column 23) of an operator on board tile (r, c) facing `dir`, deployed on
/// `field` ('normal' / 'bossL' / 'bossR', board.rs field_tile): 23–29 the kind one-hot (column 22 + kind), 30 airflow, 31 the
/// airflow's ATK change for the facing (the battle's default facing RIGHT when none)
pub fn tile_feats(m: &MapTiles, field: &str, r: i32, c: i32, dir: Option<Dir>) -> [f32; 9] {
    use crate::grid::{Grid, COLS};
    let mut out = [0f32; 9];
    let (sr, sc) = crate::board::field_tile(field, r, c);
    if !Grid::in_bounds(sr, sc) { return out; }
    let k = (sr * COLS + sc) as usize;
    let t = m.kind[k] as usize;
    if t > 0 { out[t - 1] = 1.0; }
    if let Some((fd, atk)) = m.flow[k] {
        let ud = dir.unwrap_or(Dir::Right);   // the battle's default facing (teach.rs chess_unit)
        out[7] = 1.0;
        out[8] = (if ud == fd { atk[0] } else if ud == fd.opposite() { atk[2] } else { atk[1] }) as f32;
    }
    out
}

/// SH_MAP_FEAT's global int columns 7–11 for deploy field `field`: every kind (1–8) with deployable cells there, in kind order, as
/// (kind − 1) × CNT_CAP + min(count, CNT_CAP); 0 after the last (more than five kinds: the rest dropped, reported once)
pub fn tile_counts(m: &MapTiles, field: &str) -> [i16; 5] {
    let fi = FIELDS.iter().position(|f| *f == field).unwrap_or(0);
    let mut out = [0i16; 5]; let mut j = 0;
    for (k, &n) in m.counts[fi].iter().enumerate() {
        if n == 0 { continue; }
        if j == 5 { static W: std::sync::Once = std::sync::Once::new(); W.call_once(|| eprintln!("tokens: more than 5 special tile kinds on a field (the rest not in the global token)")); break; }
        out[j] = (k * CNT_CAP + (n as usize).min(CNT_CAP)) as i16; j += 1;
    }
    out
}

/// one decision's tokens (n = i.len() / TI) and per candidate two pointers (token index, −1 none)
#[derive(Clone, Debug, Default)]
pub struct Toks { pub i: Vec<i16>, pub f: Vec<f32>, pub ptr: Vec<[i16; 2]>,
    /// 联合模拟: the acting seat's teammates as of the last snapshot (crate::econ::team); None in solo games
    pub tm: Option<std::sync::Arc<super::team::Team>>,
    /// SH_POOL_FEAT=1: per token the pool-copies input (pool_feat); empty without the switch
    pub p: Vec<f32> }
impl Toks {
    pub fn n(&self) -> usize { self.i.len() / TI }
    fn push(&mut self) -> (usize, usize) { let t = self.n(); self.i.extend_from_slice(&[0; TI]); self.f.extend_from_slice(&[0.0; TF]); (t * TI, t * TF) }
}

fn dir_code(d: Option<Dir>) -> i16 { match d { Some(Dir::Up) => 1, Some(Dir::Right) => 2, Some(Dir::Down) => 3, Some(Dir::Left) => 4, None => 0 } }
fn bond_code(b: &str) -> i16 { BONDS.iter().position(|x| *x == b).map(|i| i as i16 + 1).unwrap_or(0) }
fn z(x: f64) -> f64 { if x.is_finite() { x } else { 0.0 } }

impl<'d> Game<'d> {
    /// the tokens of the decision now (`cands` as enumerated, `phase` econ / offer / card / diy, `score` the prep's last
    /// lineup score as encodeExtra takes it)
    pub fn tokens(&mut self, tabs: &Tabs, ctx: &Ctx, st: &St, phase: &str, score: Option<(f64, f64, f64, f64)>, cands: &[Cand]) -> Toks {
        let d = self.d;
        let n = d.chess.len();
        let mut tk = Toks::default();
        // owned copies per base (gfexec view: board + hand + overflow chess)
        let pieces = self.all_chess();
        let mut normal = vec![0i64; n]; let mut elite = vec![false; n]; let mut healers = 0i64;
        for &u in &pieces {
            let id = self.piece(u).unwrap().id; let b = d.base_chess(id) as usize;
            if d.ch(id).is_golden { elite[b] = true; } else { normal[b] += 1; }
            if d.ch(id).profession == "MEDIC" { healers += 1; }
        }
        let mut board_bases = vec![0i64; n];
        for (_, p) in &self.board.v { if p.kind == Kind::Chess { board_bases[d.base_chess(p.id) as usize] += 1; } }
        let hand_free = self.hand.iter().filter(|x| x.is_none()).count() as f64;
        let r = self.round;
        // ECON_MERGE_FEAT: an equippable 拟态物质-like item (整备区 or the equipment row; the overflow too unless SH_ITEM_ROW) and
        // the bases it would complete a merge for (≥ 2 normal copies, the next one merging)
        let mimic = |id: u16| d.it(id).raw.get("buffs").and_then(|b| b.as_array()).map(|a| a.iter().any(|b| b.get("key").and_then(|k| k.as_str()) == Some("use_equip_reward_same_tier"))).unwrap_or(false);
        let mimic_uids: Vec<u32> = if super::cands::merge_feat() {
            self.hand.iter().flatten().chain(self.temp.iter().enumerate().filter(|(i, _)| *i < TEMP_SIZE || !crate::game::item_row_only()).filter_map(|(_, p)| p.as_ref()))
                .filter(|p| p.kind == Kind::Item && mimic(p.id)).map(|p| p.uid).collect()
        } else { vec![] };
        let merge_by_mimic = |b: usize| !mimic_uids.is_empty() && normal[b] >= 2 && normal[b] + 1 >= d.merge_count(b as CId);
        let any_mimic_merge = !mimic_uids.is_empty() && (0..n).any(|b| merge_by_mimic(b));
        // ---- global
        {
            let (oi, of) = tk.push();
            fn fam(b: &str) -> &str { match b { "boss_8" => "boss_1", "boss_9" => "boss_2", "boss_10" => "boss_3", "boss_14" => "boss_11", "boss_15" => "boss_12", "boss_16" => "boss_13", x => x } }
            tk.i[oi] = TY_GLOBAL;
            tk.i[oi + 1] = self.boss_id.as_deref().and_then(|b| BOSSES.iter().position(|x| *x == fam(b))).map(|i| i as i16 + 1).unwrap_or(0);
            tk.i[oi + 2] = LEADER_PAIRS.iter().position(|x| *x == ctx.pair).map(|i| i as i16 + 1).unwrap_or(11);
            tk.i[oi + 3] = r.clamp(0, 16) as i16;
            tk.i[oi + 4] = match phase { "econ" => 1, "offer" => 2, "card" => 3, "diy" => 4, _ => 0 };
            // the hidden core (HIDDEN order + 1) from the Hidden Core round on: the game shows it at that round's prep (since
            // 2026-12-06); 0 before. A net without the 'hcboss' section (stronghold-rl attn/model.py) does not read the column.
            tk.i[oi + 5] = if d.hidden_round().map(|h| r >= h).unwrap_or(false) { self.setup.hidden_boss_id.as_deref().and_then(|b| HIDDEN.iter().position(|x| *x == b)).map(|i| i as i16 + 1).unwrap_or(0) } else { 0 };
            // SH_MAP_FEAT: the stage (STAGES order + 1), shown from the match start ('stage' section of attn/model.py), and the special
            // tiles of the field of the coming fight, counted over its deployable cells (columns 7–11, 'tilecnt' section)
            if map_feat() {
                tk.i[oi + 6] = stage_code(self.stage_id.as_deref());
                if let Some(s) = self.stage_id.as_deref() { for (j, v) in tile_counts(&map_tiles(d, s), self.deploy_field_of()).iter().enumerate() { tk.i[oi + 7 + j] = *v; } }
            }
            let up = crate::jsmath::max(0.0, self.shop.upgrade_price);
            let (t, dm, sv, pn) = score.unwrap_or((0.0, 0.0, 0.0, 0.0));
            let mut items_on = 0usize; for (_, p) in &self.board.v { if p.kind == Kind::Chess { items_on += p.items.len(); } }
            let temp_chess = self.temp.iter().skip(TEMP_SIZE).flatten().filter(|p| p.kind == Kind::Chess).count();
            let g = [r as f64 / 14.0, self.funds / 20.0, self.lp / 40.0, self.shop.level as f64 / 6.0, up / 15.0, self.shop.free_refreshes as f64 / 3.0,
                st.refreshes as f64 / 16.0, st.buys as f64 / 10.0, st.sells as f64 / 3.0, hand_free / 10.0, self.deploy_cap() as f64 / 10.0, healers as f64 / 3.0,
                pieces.len() as f64 / 18.0, if self.funds >= up { 1.0 } else { 0.0 }, RULE_LEVEL[(r.clamp(0, 15)) as usize] / 6.0, st.steps as f64 / 40.0,
                self.deploy_count() as f64 / crate::jsmath::max(1.0, self.deploy_cap() as f64), self.offers.len() as f64 / 2.0,
                z(t) / 50.0, z(dm) / 50.0, z(sv) / 10.0, z(pn) / 5.0, self.bounties.len() as f64 / 3.0, items_on as f64 / 10.0,
                if self.shop.frozen { 1.0 } else { 0.0 }, self.item_cards().len() as f64 / 6.0, temp_chess as f64 / 5.0,
                if self.shop.level < d.max_shop_level() { 1.0 } else { 0.0 }, self.econ_links.len() as f64 / 3.0, 1.0];
            for (k, x) in g.iter().enumerate() { tk.f[of + k] = *x as f32; }
            // ECON_OFFER_FEAT: a reward offer waiting for room (econ decisions with the first offer blocked): best open slot's
            // tier / 6, and whether an open operator slot completes a merge
            if super::cands::offer_feat() && phase == "econ" && super::cands::offer_wait() && self.offer_blocked() {
                let o = &self.offers[0];
                let mut best = 0f64; let mut merge = false;
                for sl in o.slots.iter().filter(|s| !s.sold) {
                    let t = if sl.kind == Kind::Chess { d.chess_tier(sl.id) as f64 } else { d.it(sl.id).tier.unwrap_or(1) as f64 };
                    if t > best { best = t; }
                    if sl.kind == Kind::Chess && self.completes_chess_merge(sl.id) { merge = true; }
                }
                tk.f[of + 30] = (best / 6.0) as f32; tk.f[of + 31] = if merge { 1.0 } else { 0.0 };
            }
        }
        // ---- units: board (top row first, then column), hand, overflow
        let mut uid_tok: Vec<(u32, i16)> = vec![];
        let mut units: Vec<(Piece, i16, Option<Key>)> = vec![];
        for k in self.board.order() { let p = self.board.get(k).unwrap(); if p.kind == Kind::Chess { units.push((p.clone(), 1, Some(k))); } }
        for p in self.hand.iter().flatten() { if p.kind == Kind::Chess { units.push((p.clone(), 2, None)); } }
        for p in self.temp.iter().skip(TEMP_SIZE).flatten() { if p.kind == Kind::Chess { units.push((p.clone(), 3, None)); } }
        let link_src: Vec<u32> = self.econ_links.iter().map(|x| x.0).collect();
        let link_tgt: Vec<u32> = self.econ_links.iter().map(|x| x.1).collect();
        // SH_MAP_FEAT: the special tiles of this stage on the field of the coming fight
        let map = if map_feat() { self.stage_id.clone().map(|s| (map_tiles(d, &s), self.deploy_field_of())) } else { None };
        for (p, wh, key) in &units {
            let id = p.id; let b = d.base_chess(id) as usize; let rec = d.ch(id);
            let items: Vec<u16> = p.items.iter().map(|x| x.id).collect();
            let (oi, of) = tk.push();
            uid_tok.push((p.uid, (oi / TI) as i16));
            tk.i[oi] = TY_UNIT;
            tk.i[oi + 1] = tabs.vocab.chess_idx[id as usize] as i16;
            for (j, it) in items.iter().take(3).enumerate() { tk.i[oi + 2 + j] = tabs.vocab.item_idx[*it as usize] as i16; }
            if let Some((kr, kc)) = key { if in_field(*kr, *kc) { tk.i[oi + 5] = (1 + (kr - FIELD_R0) * 9 + (kc - FIELD_C0)) as i16; } }
            tk.i[oi + 6] = if *wh == 1 { dir_code(p.dir) } else { 0 };
            let bl = self.piece_bonds_c(id, &items, None);
            for (j, bd) in bl.iter().take(4).enumerate() { tk.i[oi + 7 + j] = bond_code(&d.bond(*bd).id); }
            tk.i[oi + 11] = *wh;
            let sp = self.sell_price_of(p);
            let mc = d.merge_count(b as CId).max(1) as f64;
            let free = d.equip_slots(id) as f64 - items.len() as f64;
            let fv = [if rec.is_golden { 1.0 } else { 0.0 }, d.chess_tier(id) as f64 / 6.0, normal[b] as f64 / 2.0, if elite[b] { 1.0 } else { 0.0 },
                if rec.profession == "MEDIC" { 1.0 } else { 0.0 }, items.len() as f64 / 2.0, (r - p.bought_round) as f64 / 14.0,
                if self.banned_chess.contains(&(b as CId)) { 1.0 } else { 0.0 }, z(sp) / 6.0, lg(tabs.t0(&self.tab_key(id), &ctx.pair)),
                if rec.is_diy { 1.0 } else { 0.0 }, free / 3.0, normal[b] as f64 / mc, board_bases[b] as f64 / 2.0,
                if *wh == 1 { 1.0 } else { 0.0 }, if *wh == 2 { 1.0 } else { 0.0 }, if *wh == 3 { 1.0 } else { 0.0 },
                if link_src.contains(&p.uid) { 1.0 } else { 0.0 }, if link_tgt.contains(&p.uid) { 1.0 } else { 0.0 },
                key.map(|k| (k.0 - FIELD_R0) as f64 / 3.0).unwrap_or(0.0), key.map(|k| (k.1 - FIELD_C0) as f64 / 8.0).unwrap_or(0.0), 1.0];
            for (k, x) in fv.iter().enumerate() { tk.f[of + k] = *x as f32; }
            if !rec.is_golden && merge_by_mimic(b) { tk.f[of + 22] = 1.0; }   // ECON_MERGE_FEAT (column 22, unused before)
            // SH_MAP_FEAT (columns 23–31, unused before): the special tile under a board unit
            if let (Some((m, field)), Some((kr, kc))) = (&map, key) {
                if *wh == 1 && in_field(*kr, *kc) { for (j, x) in tile_feats(m, field, *kr, *kc, p.dir).iter().enumerate() { tk.f[of + 23 + j] = *x; } }
            }
        }
        // ---- shop slots (sold and empty slots too: the slot's state is the information)
        let mut shop_tok = [-1i16; 8];
        for k in 0..self.shop.slots.len().min(8) {
            let s = self.shop.slots[k].clone();
            let (oi, of) = tk.push();
            shop_tok[k] = (oi / TI) as i16;
            tk.i[oi] = TY_SHOP; tk.i[oi + 5] = k as i16 + 1;
            let s = match s { Some(s) => s, None => { tk.f[of + 15] = 1.0; continue } };
            let price = self.price_of(&s);
            let mut fv = [0f64; 16];
            fv[2] = price / 5.0; fv[3] = if price <= self.funds { 1.0 } else { 0.0 }; fv[4] = if s.frozen { 1.0 } else { 0.0 }; fv[5] = if s.sold { 1.0 } else { 0.0 };
            if s.kind == Kind::Chess {
                let b = d.base_chess(s.id) as usize; let rec = d.ch(s.id);
                tk.i[oi + 1] = tabs.vocab.chess_idx[s.id as usize] as i16;
                for (j, bd) in rec.bonds.iter().take(4).enumerate() { tk.i[oi + 7 + j] = bond_code(&d.bond(*bd).id); }
                let t = d.chess_tier(s.id) as f64;
                fv[0] = 1.0; fv[6] = t / 6.0; fv[7] = normal[b] as f64 / 2.0; fv[8] = if elite[b] { 1.0 } else { 0.0 };
                fv[9] = if rec.profession == "MEDIC" { 1.0 } else { 0.0 }; fv[10] = if self.completes_chess_merge(s.id) { 1.0 } else { 0.0 };
                fv[11] = lg(tabs.t0(&self.tab_key(s.id), &ctx.pair)); fv[12] = if self.banned_chess.contains(&(b as CId)) { 1.0 } else { 0.0 };
                // gfexec slotScore / 40 (RULE_W, no plan)
                let owned = elite[b] || normal[b] > 0;
                let mut sc = 3.0 * t;
                if !elite[b] { if (normal[b] + 1) as f64 >= d.merge_count(b as CId) as f64 { sc += 26.0; } else if normal[b] >= 1 { sc += 3.0; } } else { sc -= 20.0; }
                if rec.profession == "MEDIC" { sc += if healers >= 1 { -25.0 } else if r >= 3 { 8.0 } else { 0.0 }; }
                for bd in &rec.bonds { if let Some(st2) = self.bonds[*bd as usize] { if st2.count > 0.0 && !owned { sc += 3.0; } } }
                fv[13] = sc / 40.0;
            } else { tk.i[oi + 2] = tabs.vocab.item_idx[s.id as usize] as i16; fv[1] = 1.0; }
            fv[14] = 1.0;
            for (j, x) in fv.iter().enumerate() { tk.f[of + j] = *x as f32; }
        }
        // ---- main bonds: state now, greyed (mode-disabled), the share of their operators still in the pool
        let off: Vec<u8> = self.disabled_bonds.iter().chain(self.static_inactive_bonds.iter()).copied().collect();
        let mut tot = [0f64; 26]; let mut live = [0f64; 26];
        for &id in &d.visible_chess {
            let rec = d.ch(id);
            if rec.is_golden { continue; }
            let in_pool = self.pool.has(id);
            for bn in &rec.bond_names { if let Some(i) = BONDS.iter().position(|x| x == bn) { tot[i] += 1.0; if in_pool { live[i] += 1.0; } } }
        }
        for (i, bn) in BONDS.iter().enumerate() {
            let (oi, of) = tk.push();
            tk.i[oi] = TY_BOND; tk.i[oi + 1] = i as i16 + 1;
            let bid = d.bid(bn);
            let s = bid.and_then(|b| self.bonds[b as usize]);
            let (count, active, tier, layers) = s.map(|s| (s.count, s.active, s.tier as f64, s.layers)).unwrap_or((0.0, false, 0.0, 0.0));
            let th: Vec<f64> = bid.map(|b| d.bond(b).thresholds.clone()).unwrap_or_default();
            let next = th.iter().copied().find(|&x| count < x);
            let fv = [count / 6.0, if active { 1.0 } else { 0.0 }, tier / 2.0, crate::jsmath::min(3.0, z(layers) / 100.0),
                if bid.map(|b| off.contains(&b)).unwrap_or(false) { 1.0 } else { 0.0 }, if tot[i] != 0.0 { live[i] / tot[i] } else { 0.0 },
                th.first().copied().unwrap_or(0.0) / 6.0, next.map(|x| (x - count) / 6.0).unwrap_or(0.0), if next.is_none() && !th.is_empty() { 1.0 } else { 0.0 },
                if s.is_none() { 1.0 } else { 0.0 }, 1.0];
            for (k, x) in fv.iter().enumerate() { tk.f[of + k] = *x as f32; }
        }
        // ---- item cards (hand, then the equipment row)
        let mut item_tok: Vec<(u32, i16)> = vec![];
        let cards: Vec<(Piece, i16)> = self.hand.iter().flatten().filter(|p| p.kind == Kind::Item).map(|p| (p.clone(), 2)).chain(self.temp.iter().flatten().filter(|p| p.kind == Kind::Item).map(|p| (p.clone(), 3))).collect();
        for (p, wh) in &cards {
            let rec = d.it(p.id);
            let (oi, of) = tk.push();
            item_tok.push((p.uid, (oi / TI) as i16));
            tk.i[oi] = TY_ITEM; tk.i[oi + 1] = tabs.vocab.item_idx[p.id as usize] as i16; tk.i[oi + 11] = *wh;
            let consume = rec.kind.as_deref().map(|k| k.starts_with("consume_on_equip")).unwrap_or(false);
            let fv = [if rec.item_type == "EQUIP" { 1.0 } else { 0.0 }, if consume { 1.0 } else { 0.0 }, if rec.is_golden { 1.0 } else { 0.0 },
                rec.tier.unwrap_or(1) as f64 / 6.0, z(self.sell_price_of(p)) / 6.0, if *wh == 3 { 1.0 } else { 0.0 }, 1.0];
            for (k, x) in fv.iter().enumerate() { tk.f[of + k] = *x as f32; }
            if any_mimic_merge && mimic_uids.contains(&p.uid) { tk.f[of + 7] = 1.0; }   // ECON_MERGE_FEAT (column 7, unused before)
        }
        // ---- candidate pointers
        let ut = |u: u32| uid_tok.iter().find(|x| x.0 == u).map(|x| x.1).unwrap_or(-1);
        let it = |u: u32| item_tok.iter().find(|x| x.0 == u).map(|x| x.1).unwrap_or(-1);
        for c in cands {
            tk.ptr.push(match c.act {
                Act::Buy(i) => [shop_tok.get(i).copied().unwrap_or(-1), -1],
                Act::Sell(u) => { let t = ut(u); if t >= 0 { [t, -1] } else { [it(u), -1] } }
                Act::Field(u) | Act::Bench(u) => [ut(u), -1],
                Act::Link(s, t) => [ut(s), ut(t)],
                Act::Equip(i, t) => [ut(t), it(i)],
                _ => [-1, -1],
            });
        }
        tk.tm = super::team::current();
        // ---- SH_POOL_FEAT: the pool copies left per unit / shop operator as the seat can infer them (pool_feat)
        if pool_feat() {
            let mut own = vec![0i64; n];
            for &u in &pieces { if let Some(p) = self.piece(u) { own[d.base_chess(p.id) as usize] += p.pool_copies; } }
            let others: &[i64] = tk.tm.as_ref().map(|t| t.held.as_slice()).unwrap_or(&[]);
            let rem = |id: CId| -> f32 {
                let b = d.base_chess(id);
                let cap = self.pool.cap(b);
                if cap <= 0 { return 0.0; }
                let o = others.get(b as usize).copied().unwrap_or(0);
                ((cap - o - own[b as usize]) as f64 / cap as f64).clamp(0.0, 1.0) as f32
            };
            let mut p = vec![0f32; tk.n()];
            for (pc, _, _) in &units { if let Some(&(_, t)) = uid_tok.iter().find(|x| x.0 == pc.uid) { p[t as usize] = rem(pc.id); } }
            for k in 0..self.shop.slots.len().min(8) {
                if let Some(s) = self.shop.slots[k].as_ref() { if s.kind == Kind::Chess && !s.sold && shop_tok[k] >= 0 { p[shop_tok[k] as usize] = rem(s.id); } }
            }
            tk.p = p;
        }
        tk
    }
}
