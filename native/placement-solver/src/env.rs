//! One episode of env_full.mjs (policy mode): the match flow of the remake for one bot seat (Match.js / phases.js /
//! spDraft.js / prep.js / combat.js / settle.js) with the env's strategy (policy decisions, legacy layout, score).
use crate::data::Data;
use crate::econ::cands::{Act, Cand, EnumExtra};
use crate::econ::encode::{EncCache, St};
use crate::econ::gains::Gains;
use crate::econ::policy::{self, Fwd, Policy};
use crate::econ::score::{Score, ScoreOut};
use crate::econ::tabs::Tabs;
use crate::ev::{Ev, Hook};
use crate::game::*;
use crate::rng::{derive_seed, DoubleLcg, ImulLcg, Rng};
use serde_json::{json, Value};

pub struct Shared { pub d: Data, pub tabs: Tabs, pub score: Score, pub gains: Gains, pub policy: Option<Policy>,
    /// the attention net (stronghold-rl econ/full/attn; a net whose spec says "kind": "attn") in place of `policy`
    pub attn: Option<crate::econ::attn::AttnNet>,
    /// ECON_DIY=1: the 选择自编 candidate table and the composed 自选 records of this data version (crate::diy)
    pub diy: Option<&'static crate::diy::DiyTable> }
impl Shared {
    pub fn load(net: Option<&str>) -> Shared { Shared::load_mode(net, "mode_single_20") }
    /// the shared tables for a mode (联合模拟: ECON_MODE=mode_multi_abyss, crate::coop)
    pub fn load_mode(net: Option<&str>, mode: &str) -> Shared {
        let mut d = Data::load(&crate::data::version_dir(), mode);
        // ECON_DIY=1: the table lives for the process (the seat's data view hands out 'static records)
        let diy = if std::env::var("ECON_DIY").map(|v| v == "1").unwrap_or(false) { Some(&*Box::leak(Box::new(crate::diy::DiyTable::load(&mut d)))) } else { None };
        let tabs = Tabs::load(&d);
        let score = Score::load(&tabs);
        let gains = Gains::load(&d);
        let is_attn = net.map(crate::econ::attn::AttnNet::is_attn).unwrap_or(false);
        let attn = if is_attn { net.map(crate::econ::attn::AttnNet::load) } else { None };
        if let Some(a) = &attn { if a.dyn_w != crate::econ::cands::dyn_w() { panic!("{}: the attention net reads {} dyn features, the candidates carry {} (ECON_MORPHFEAT)", net.unwrap(), a.dyn_w, crate::econ::cands::dyn_w()); } }
        // ECON_INFER_SOCK: the forward goes to the GPU server (crate::econ::remote); the CPU copy stays for the core-group values
        if let Some(a) = &attn { crate::econ::remote::init(net.unwrap(), a.dyn_w); }
        let policy = if is_attn { None } else { net.map(|p| Policy::load(p, &tabs.vocab)) };
        Shared { d, tabs, score, gains, policy, attn, diy }
    }
}

#[derive(Clone, Debug)]
pub struct Cfg { pub greedy: bool, pub phi: f64, pub no_hunt: bool, pub hard_ban: f64, pub salt: f64, pub trace: bool,
    /// ECON_TEACH=1: teacher2's placement labels (crate::teach); `teach_battles` keeps every teacher battle for diffing
    pub teach: Option<crate::teach::TeachCfg>, pub teach_battles: bool,
    /// ECON_REAL=1: real battles (no battle-skip rules), the match played out; R = real_scale × (FA + HC)
    pub real: bool, pub real_scale: f64,
    /// ECON_REAL=1 + ECON_REAL_TB_MODE linear | inverse (stronghold-rl 4ff7abd): `real` also carries the leader fights'
    /// kill time on the in-game countdown (faSec / faRem / hcSec / hcRem); off: `real` as before
    pub real_tb: bool,
    /// ECON_REAL + ECON_PICK: the scorer picker after the layout (boss rounds, or every round with ECON_REAL_PICK=all)
    pub pick: Option<crate::teach::PickCfg>,
    /// ECON_GEN (with ECON_REAL=1): the generator servers pick the layout; ECON_PICK is then ignored
    pub gen: Option<crate::teach::GenCfg>,
    /// ECON_LINEUP14=1 (with ECON_REAL=1; stronghold-rl c6cd510): `real.l14`, the compact lineup at the end of the round-14 prep,
    /// and real.lp [round, LP, shop level, fielded, cap, active layers at the fight]
    pub l14: bool,
    /// ECON_DIY=1: the policy decides the 选择自编 bring (crate::diy); needs a widened net (13 types, the 62-column block)
    pub diy: bool,
    /// ECON_BAND (env_full.mjs: the strategy the seat takes at BAND_DRAFT, default band_bonus 复奏); only PORTED_BANDS run
    pub band: String }

/// the strategies (bands) whose effects are ported (command, opening strategy, the band's own rules): 复奏, 阿米娅 (battle
/// side: sim/content/misc.rs act1autochess_band2_buff), 华法琳 (effects.rs prep_finish_char_bond_add_layer + the shop-level
/// command upgrades of sync_command), 小贾斯汀 (crate::command use_command; a policy candidate with ECON_CMD_CAND=1)
pub const PORTED_BANDS: [&str; 4] = ["band_bonus", "band_amiya", "band_takecare", "band_fund"];
/// env_full.mjs ECON_BAND default
pub const DEFAULT_BAND: &str = "band_bonus";

pub struct Step { pub obs: Vec<f32>, pub cands: Vec<Cand>, pub a: i16, pub logp: f32, pub value: f32, pub round: i16, pub phi: f32,
    /// SH_TOK=1: the decision's tokens (crate::econ::tokens) and the policy's candidate logits (0 for a single candidate)
    pub tok: Option<Box<crate::econ::tokens::Toks>>, pub lg: Vec<f32> }
pub struct GameOut {
    pub seed: u32, pub hard_ban: bool, pub rounds: i64, pub scores: Vec<(i64, f64, f64, f64, f64)>, pub err: Option<String>,
    pub bounty: f64, pub steps: Vec<Step>, pub trace: Vec<String>, pub obs_dim: usize,
    /// ECON_TEACH: the labelled states (without `match`), the lpTrack, the teacher battles (JSON lines)
    pub pdata: Vec<Value>, pub lp_track: Vec<(i64, f64, f64)>, pub teach: Vec<String>,
    /// ECON_TEACH: the games[] entry's `fin` (JSON) and the last scored round of R / final (the leader round)
    pub fin: Option<String>, pub score_cut: Option<i64>,
    /// ECON_REAL: the games[] entry's `real` (JSON) and R
    pub real: Option<String>, pub r_real: Option<f64>,
    /// the seat's strategy (games[].band)
    pub band: String,
    /// ECON_DIY: the games[] entry's `diy` { picks, steps, draws?, stock }
    pub diy: Option<Value>,
    /// SH_HC_BRANCH: the Hidden Core branches (None: the game did not reach that round's start, or no branching)
    pub branches: Option<Branches>,
    /// SH_DETAIL=1: the per-round records (round_detail + the fight's outcome) of the game's own path
    pub detail: Vec<Value>,
}
/// SH_HC_BRANCH: the match copied at the Hidden Core round's start and played on against other hidden cores. `steps` holds the
/// trunk (`trunk_n` steps), the game's own hidden core to the end (through `prim_n`), then each extra branch's steps.
pub struct Branches { pub trunk_n: usize, pub prim_n: usize, pub hc0: String, pub w0: f64, pub extra: Vec<BranchOut> }
/// one extra branch: its hidden core, weight, first step (index into GameOut.steps), steps and `real` record (the whole
/// match's, as if this had been the game's hidden core)
pub struct BranchOut { pub hc: String, pub w: f64, pub start: usize, pub n: usize, pub real: String, pub detail: Vec<Value> }
/// the round loop's state at the Hidden Core round's start (SH_HC_BRANCH)
struct Snap<'d> { g: Game<'d>, wrs: ImulLcg, rs: DoubleLcg, trnd_s: u32, lp_real: Vec<Vec<Value>>, fa_lp: Option<f64>, share_fa: Option<(f64, f64)>,
    share_hc: Option<f64>, tb_fa: Option<(f64, f64)>, tb_hc: Option<(f64, f64)>, l14: Option<Value>, st_fight: Vec<(i64, Value)>, picks: Vec<Value>,
    pick_ms: f64, probes: Vec<Value>, probe_ms: f64, scores: Vec<(i64, f64, f64, f64, f64)>, phi: f64, st: St, last_score: Option<ScoreOut>,
    dec_n: usize, layout_n: usize, team_lp: f64, outcome: Option<(bool, bool, bool)>, det: Vec<Value> }
thread_local! {
    /// the battle data of this thread (SH_SIMDATA, default scratch/simdata.json): the sim's defs are not Send
    static SIM: std::cell::RefCell<Option<std::rc::Rc<crate::teach::SimCtx>>> = const { std::cell::RefCell::new(None) };
}
thread_local! {
    /// 联合模拟 ECON_COOP_NETS (crate::coop): the acting seat's own net, in place of `Shared::attn` for its decisions
    static NET_OV: std::cell::RefCell<Option<std::sync::Arc<crate::econ::attn::AttnNet>>> = const { std::cell::RefCell::new(None) };
}
/// the net `decide` uses on this thread in place of `Shared::attn` (None: Shared's own); crate::coop sets it around a seat's
/// decisions. With one set, the forward stays on the CPU (no ECON_INFER_SOCK batcher: it serves the main net only).
pub fn set_net_override(n: Option<std::sync::Arc<crate::econ::attn::AttnNet>>) { NET_OV.with(|c| *c.borrow_mut() = n); }
pub fn net_override() -> Option<std::sync::Arc<crate::econ::attn::AttnNet>> { NET_OV.with(|c| c.borrow().clone()) }
thread_local! {
    /// 联合模拟 ECON_COOP_POOL_EPS (crate::coop): the acting seat's probability of a uniformly random candidate in place of its net's
    static RAND_EPS: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}
/// the probability with which `decide` on this thread replaces the net's choice by a uniformly random candidate (0: never); crate::coop
/// sets it around a seat's decisions (a pool seat: ECON_COOP_POOL_EPS, every other seat 0)
pub fn set_rand_eps(e: f64) { RAND_EPS.with(|c| c.set(e)); }
pub fn rand_eps() -> f64 { RAND_EPS.with(|c| c.get()) }
pub fn sim_ctx() -> std::rc::Rc<crate::teach::SimCtx> {
    SIM.with(|s| s.borrow_mut().get_or_insert_with(|| std::rc::Rc::new(crate::teach::SimCtx::load(&std::env::var("SH_SIMDATA").unwrap_or_else(|_| "scratch/simdata.json".into())))).clone())
}

/// replay hooks for differential testing: forced actions / layouts from a JS trace
pub struct Replay { pub actions: Vec<usize>, pub layouts: Vec<Vec<(u32, Key, Dir)>>, pub use_actions: bool, pub use_layouts: bool }

impl<'d> Game<'d> {
    /// new Match(opts) for one bot seat (Match.js constructor: rng streams, setupMatchWaves, drawDisabledBonds, pools)
    pub fn new(d: &'d Data, seed: u32) -> Game<'d> {
        let seed = if seed == 0 { 1 } else { seed };
        let mk = |n: &str| Rng::new(derive_seed(seed, n));
        let mut rng_setup = mk("setup");
        let setup = crate::waves::setup_match_waves(d, &mut rng_setup);
        let bans = crate::pool::draw_disabled_bonds(d, &mut rng_setup);
        let pool = crate::pool::SharedPool::new(d, &bans.banned);
        let mut g = Game {
            d, seed, round: 0, phase: Phase::Lobby, rng_setup, rng_shop: mk("shop"), rng_waves: mk("waves"), rng_draft: mk("draft"), rng_bots: mk("bots"), rng_meta: mk("meta"),
            stage_id: setup.stage_id.clone(), boss_id: setup.boss_id.clone(), setup,
            disabled_bonds: bans.drawn, static_inactive_bonds: bans.static_off, banned_chess: bans.banned, bond_choice: bans.choice.map(|c| (c, None)),
            pool, item_debt: Default::default(), uid_seq: 0, wave: None, boss_wave: None, hidden_layer_sum: 0.0, dispatch_depth: 0,
            band_id: None, lp: 0.0, alive: true, ready: false, funds: 0.0, pending_funds: 0.0,
            shop: Shop { level: 1, upgrade_price: d.upgrade_base(1).unwrap_or(0.0), slots: vec![], frozen: false, free_refreshes: 0, layout: None, bond_refresh: vec![] },
            offers: vec![], hand: Default::default(), temp: vec![None, None, None, None, None], preps_ended: 0, temp_due: vec![], board: Board::default(),
            layers: vec![], bonds: vec![None; d.bonds.len()], bond_count_bonus: vec![], effects: vec![], bounties: vec![], counters: Default::default(), rc: Default::default(),
            deploy_cap_bonus: 0, deploy_cap_min: 0, stats: Default::default(), credited_kills: 0.0, command: None, command_marks: vec![], command_drafts: vec![],
            loadout: vec![], deploy_map: None, deploy_field: None, legality_stale: false, temp_layers: None, defer_item_merge: 0,
            econ_acc: vec![], econ_snap: None, econ_links: vec![], econ_bounty: 0.0, bot_fa_hunt: None, bot_focus: None, bot_focus_id: None, fm_cache: Default::default(), ended: false, merged_pieces: vec![], battle_living_chess: 0, todo_hits: 0, wrs_s: 0, real_battles: false, diy: None, jsd: 0, econ_d: vec![],
        };
        g.bonds = g.compute_bonds();
        g
    }
    /// bandCommands.js syncCommand: the opening band's first row, then the `next` upgrades whose unlock holds (华法琳:
    /// band_skill_load_by_shop_lv 3 → aceffect_band_32, 5 → aceffect_band_33); monotonic, run on every recompute / spend
    pub fn sync_command(&mut self) {
        let d = self.d;
        let band = match self.band_id.as_ref().and_then(|b| d.rec("bands", b)) { Some(b) => b, None => { self.command = None; return; } };
        let skills: &[Value] = band.get("skills").and_then(|x| x.as_array()).map(|v| v.as_slice()).unwrap_or(&[]);
        if skills.is_empty() { self.command = None; return; }
        if self.command.as_ref().map(|c| Some(&c.band_id) != self.band_id.as_ref()).unwrap_or(true) {
            let bid = self.band_id.clone().unwrap();
            let s = &skills[0];
            let eff = s["effectId"].as_str().unwrap().to_string();
            self.command = Some(Command { band_id: bid, current_effect_id: Some(eff.clone()), records: vec![CommandRecord { effect_id: eff, current_cost: crate::jsv::to_number(s.get("cost")), used: 0, round: self.round, ready_round: 0, total_used: 0 }], swapped: false });
        }
        for _ in 0..74 {
            let s = match self.command_skill() { Some(s) => s, None => break };
            // `!s?.next`: null / "" ends the chain
            let next = match s.get("next").and_then(|x| x.as_str()).filter(|x| !x.is_empty()) { Some(x) => x, None => break };
            if !self.command_unlocked(s) { break; }
            let nx = match self.skill_row(next) { Some(x) => x, None => break };
            let cur = s.get("effectId").and_then(|x| x.as_str()).unwrap_or("");
            let round = self.round;
            let c = self.command.as_mut().unwrap();
            let old = c.records.iter().find(|r| r.effect_id == cur).cloned();
            // activate(ps, next): the upgrade keeps an earlier record of that row (||=)
            c.current_effect_id = Some(next.to_string());
            if !c.records.iter().any(|r| r.effect_id == next) {
                c.records.push(CommandRecord { effect_id: next.to_string(), current_cost: crate::jsv::to_number(nx.get("cost")), used: 0, round, ready_round: 0, total_used: 0 });
            }
            let st = c.records.iter_mut().find(|r| r.effect_id == next).unwrap();
            if st.round != round { st.round = round; st.used = 0; }
            // [ASSUMED] (remake) the upgrade keeps the uses already spent this round
            if let Some(o) = old { if o.round == round { st.used = o.used; } }
        }
    }
    /// bandCommands.js beginCommandPrep: syncCommand, the per-round use counts reset, this round's marks kept
    pub fn begin_command_prep(&mut self) {
        self.sync_command();
        let r = self.round;
        if let Some(c) = self.command.as_mut() { for st in c.records.iter_mut() { if st.round != r { st.round = r; st.used = 0; } } }
        let r2 = self.round;
        self.command_marks.retain(|m| crate::jsv::truthy(m.get("persistent")) || m.get("round").and_then(|x| x.as_i64()) == Some(r2));
    }
    /// PlayerState.startRound(r)
    pub(crate) fn ps_start_round(&mut self, r: i64) {
        self.rc = Default::default();
        if r > 1 { self.shop.upgrade_price = crate::jsmath::max(0.0, self.shop.upgrade_price - 1.0); }
        let mut ev = Ev { round: Some(r), income: self.d.income(r), pending: self.pending_funds, ..Default::default() };
        self.pending_funds = 0.0;
        self.dispatch(Hook::Income, &mut ev);
        let nn = |v: f64| if v.is_finite() && v > 0.0 { v.trunc() } else { 0.0 };
        self.add_funds(nn(ev.income) + nn(ev.pending));
        self.ready = false;
        let owners: Vec<u32> = self.board.v.iter().filter(|x| x.1.kind == Kind::Chess).map(|x| x.1.uid).collect();
        for u in owners { self.grant_tokens_for(u); }
        self.roll_shop(true);
        self.shop.frozen = false;
        for s in self.shop.slots.iter_mut().flatten() { s.frozen = false; }
        self.recompute();
    }
    /// PlayerState.endPrep
    pub(crate) fn ps_end_prep(&mut self) {
        self.resolve_stash();
        // 0.4.1 round.js lapseOffers: a queued offer not picked by its due prep lapses
        let pe = self.preps_ended;
        self.offers.retain(|o| o.due > pe);
        self.preps_ended += 1;
        let live: Vec<u32> = self.temp.iter().flatten().map(|p| p.uid).collect();
        self.temp_due.retain(|x| live.contains(&x.0));
        self.clear_unfrozen_shop();
        if !self.keeps_funds() { self.funds = 0.0; } // none of the ported bands keeps funds
        self.ready = true;
    }
    /// bot.js resolveTemp (the hunt is off: ps._botFaHunt = round)
    pub(crate) fn bot_resolve_temp(&mut self) {
        for uid in self.temp_pieces() {
            if !self.temp_pieces().contains(&uid) { continue; }
            let kind = match self.piece(uid) { Some(p) => p.kind, None => continue };
            if let Some(idx) = self.hand_slot(kind) {
                let ok = if kind == Kind::Item { self.move_item_to_temp(uid, idx) } else { self.move_to_hand(uid, idx).is_ok() };
                if ok { continue; }
            }
            if kind == Kind::Chess {
                if !self.sell_weakest_hand(true, false) { let _ = self.sell(uid); }
            } else if kind == Kind::Item {
                // (突变细胞 and a human's item under AI 托管 make hand room first: neither occurs for the env's 复奏 bot seat)
                let _ = self.destroy_item(uid);
            }
        }
        // anything left (e.g. sells failed, or a hand sale made room the piece was not moved into): final sweep — chess
        // sold, items destroyed; then the seat's own resolveTemp (equipHand: _resolveStash) when temp is still not empty
        for uid in self.temp_pieces() {
            if !self.temp_pieces().contains(&uid) { continue; }
            match self.piece(uid).map(|p| p.kind) {
                Some(Kind::Chess) => { let _ = self.sell(uid); }
                Some(Kind::Item) => { let _ = self.destroy_item(uid); }
                _ => {}
            }
        }
        if !self.temp_empty() { self.resolve_stash(); }
    }
    /// items.js destroy(uid): an unequipped item is destroyed (its stock released, onDestroy reason 'player'). Also the econ
    /// seat's 销毁 (ECON_ITEM_DESTROY), whose candidates offer only the 整备区 and the equipment row.
    pub fn destroy_item(&mut self, uid: u32) -> bool {
        if self.gate().is_err() { return false; }
        let loc = match self.find(uid) { Some(l) => l, None => return false };
        if matches!(loc, Loc::Equipped { .. }) || self.at(loc).kind != Kind::Item { return false; }
        let p = self.detach(loc);
        self.release_item_stock(&p);
        let mut ev = crate::ev::Ev { item: Some(p.clone()), holder_uid: None, reason: "player".into(), ..Default::default() };
        self.dispatch_item(&p, None, crate::ev::Hook::Destroy, &mut ev);
        self.recompute();
        true
    }
    /// g.move item → equipment row slot (placement.js, equipHand)
    fn move_item_to_temp(&mut self, uid: u32, idx: usize) -> bool {
        if self.gate().is_err() { return false; }
        let loc = match self.find(uid) { Some(l) => l, None => return false };
        let src = match loc { Loc::Temp(i) => i, _ => return false };
        let occ = self.temp.get(idx).cloned().flatten();
        if occ.as_ref().map(|o| o.uid) == Some(uid) { return true; }
        let due = self.temp_due(uid);
        let p = self.detach(loc);
        if occ.is_some() { self.temp[idx] = None; }
        self.put_temp(idx, p);
        if let Some(o) = occ { let ou = o.uid; self.put_temp(src, o); if src >= TEMP_SIZE { self.temp_due_delete(ou); self.temp_due.push((ou, due as i64)); } }
        self.recompute();
        true
    }
}

/// the layout-evaluation server's state capture (crate::serve): called at the teacher's points of an ECON_TEACH game —
/// every sampled normal round (trnd < pn, board not empty) and every leader round with a board (the Final Assault's LP
/// possibly set low first, as the teacher does) — with the prep-end Game, the round's wave, the kind (None = normal,
/// Some(hidden)) and the LP set; the teacher's hill-climb is skipped and the leader fights use the vanilla layout
pub type CaptureFn<'a, 'd> = &'a mut dyn FnMut(&Game<'d>, &crate::teach::WaveJs, Option<bool>, Option<f64>);
/// SH_NO_AUTOSELL=1 (2026-12-13): no automatic sale of the weakest 整备区 piece at the prep end when the 整备区 is full (the
/// real game keeps it full); off = env_full's rule
pub(crate) fn no_autosell() -> bool { static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *C.get_or_init(|| std::env::var("SH_NO_AUTOSELL").map(|v| v == "1").unwrap_or(false)) }
pub fn run_game(sh: &Shared, cfg: &Cfg, seed: u32, replay: Option<&Replay>) -> GameOut { run_game_cap(sh, cfg, seed, replay, None) }
/// run_game with a state capture (the teacher must be on: cfg.teach; its pn / boss_low_lp drive the sampling)
pub fn run_game_cap<'d>(sh: &'d Shared, cfg: &Cfg, seed: u32, replay: Option<&Replay>, mut capture: Option<CaptureFn<'_, 'd>>) -> GameOut {
    let d = &sh.d;
    // the seat's 自选 data view (crate::diy) lives on this thread until the game ends
    let _view = crate::diy::ViewGuard::new();
    // SH_ENEMY_BLEND: the game's enemy-strength position t (teach::enemy_scale), on this thread until the game ends
    let _blend = crate::teach::BlendGuard::new(seed);
    let mut g = Game::new(d, seed);
    let mut tr: Vec<String> = vec![];
    let mut wrs = ImulLcg { s: (((seed ^ 0x27d4_eb2f).wrapping_mul(2246822519)) ^ 0x9e37_79b9) };
    g.wrs_s = wrs.s;
    let rs0 = { let prod = seed as f64 * 2654435761.0; let a = crate::jsmath::to_u32(prod); let b = (cfg.salt as i64 as i32 as u32).wrapping_mul(0x9e37_79b1); a ^ b };
    let mut rs = DoubleLcg { s: rs0 };
    let mut trnd = crate::teach::TeachRng::new(seed);
    let mut teacher = cfg.teach.clone().map(|c| crate::teach::Teacher::new(c, cfg.teach_battles));
    let real = cfg.real;
    g.real_battles = real;
    let sim = if cfg.teach.is_some() || real { Some(sim_ctx()) } else { None };
    // ECON_REAL: [round, LP at prep start, shop level, fielded, deploy cap] per prep; LP at the end of the Final Assault prep;
    // the leader pool share depleted and the team LP when each boss field ends (the wrapped _finishFinal)
    let mut lp_real: Vec<Vec<Value>> = vec![];
    let (mut auto_sold, mut auto_full): (Vec<i64>, Vec<i64>) = (vec![], vec![]);
    let mut det: Vec<Value> = vec![]; let mut det_acts: Vec<Value> = vec![]; // SH_DETAIL
    let mut det_seen: std::collections::BTreeSet<u16> = Default::default(); // SH_DETAIL: the shop's operators this prep
    let mut det_oseen: std::collections::BTreeSet<u16> = Default::default(); // SH_DETAIL: the offers' operators this prep
    let mut fa_lp: Option<f64> = None;
    let (mut share_fa, mut share_hc): (Option<(f64, f64)>, Option<f64>) = (None, None);
    // the time bonus's (sec, rem) per leader fight, set with its share (env_full's _finishFinal wrapper, W.realTime)
    let (mut tb_fa, mut tb_hc): (Option<(f64, f64)>, Option<(f64, f64)>) = (None, None);
    let mut l14: Option<Value> = None;
    let mut st_fight: Vec<(i64, Value)> = vec![];   // ECON_LAYOUT14: the leader fights' layouts (round, teach::state_of)
    let mut picks: Vec<Value> = vec![];
    let mut pick_ms = 0.0f64;
    let mut probes: Vec<Value> = vec![];   // SH_PROBE: [round, strength] per prep
    let mut probe_ms = 0.0f64;
    let mut pdata: Vec<Value> = vec![];
    let mut lp_track: Vec<(i64, f64, f64)> = vec![];
    // SH_BAN_W=<bondId>:<w>,… (training curriculum): the game's non-core bans drawn again, as many as
    // it has, weighted (listed bonds w, the other eligible non-core bonds 1; without replacement), from the seed's own hash
    // (the game's RNG stream is untouched). The core bans (the briefing's other group) stay.
    if let Some(bw) = ban_w_cfg() {
        let eligible: Vec<u8> = d.bond_ids.iter().copied().filter(|b| d.bond(*b).weight > 0.0 && !d.mode_inactive_bonds.contains(b) && !d.bond(*b).is_core).collect();
        let n = g.disabled_bonds.iter().filter(|b| eligible.contains(b)).count();
        let mut pool: Vec<(u8, f64)> = eligible.iter().map(|b| (*b, bw.iter().find(|x| x.0 == d.bond(*b).id).map(|x| x.1).unwrap_or(1.0))).filter(|x| x.1 > 0.0).collect();
        let mut h: u32 = seed.wrapping_mul(0x2c1b_3c6d) ^ 0x297a_2d39;
        let mut rnd = || { h = h.wrapping_mul(1664525).wrapping_add(1013904223); (h >> 8) as f64 / 16777216.0 };
        let mut drawn: Vec<u8> = g.disabled_bonds.iter().copied().filter(|b| !eligible.contains(b)).collect();
        for _ in 0..n {
            let tot: f64 = pool.iter().map(|x| x.1).sum();
            if pool.is_empty() || tot <= 0.0 { break; }
            let mut u = rnd() * tot; let mut k = pool.len() - 1;
            for (i, x) in pool.iter().enumerate() { if u < x.1 { k = i; break; } u -= x.1; }
            drawn.push(pool.remove(k).0);
        }
        drawn.sort_by(|a, b| crate::data::js_str_cmp(&d.bond(*a).id, &d.bond(*b).id));
        g.disabled_bonds = drawn;
        g.banned_chess = crate::pool::banned_chess_for_bonds(d, &g.disabled_bonds, &g.static_inactive_bonds);
        g.pool = crate::pool::SharedPool::new(d, &g.banned_chess);
    }
    // SH_CORE_BAN_W=<bondId>:<w>,… (the formal test's banned-key run): the briefing's two core groups split
    // again, the second (the one group 0 bans) drawn with weights (listed cores w, the others 1; without replacement), from the
    // seed's own hash
    if let Some(cw) = core_ban_w_cfg() {
        if let Some(([g0, g1], None)) = g.bond_choice.clone() {
            let all: Vec<u8> = g0.iter().chain(g1.iter()).copied().collect();
            let mut pool: Vec<(u8, f64)> = all.iter().map(|b| (*b, cw.iter().find(|x| x.0 == d.bond(*b).id).map(|x| x.1).unwrap_or(1.0))).filter(|x| x.1 > 0.0).collect();
            let mut h: u32 = seed.wrapping_mul(0x165e_d3a1) ^ 0x3c6e_f372;
            let mut rnd = || { h = h.wrapping_mul(1664525).wrapping_add(1013904223); (h >> 8) as f64 / 16777216.0 };
            let mut second: Vec<u8> = vec![];
            for _ in 0..g1.len() {
                let tot: f64 = pool.iter().map(|x| x.1).sum();
                if pool.is_empty() || tot <= 0.0 { break; }
                let mut u = rnd() * tot; let mut k = pool.len() - 1;
                for (i, x) in pool.iter().enumerate() { if u < x.1 { k = i; break; } u -= x.1; }
                second.push(pool.remove(k).0);
            }
            let first: Vec<u8> = all.iter().copied().filter(|b| !second.contains(b)).collect();
            g.bond_choice = Some(([first, second], None));
        }
    }
    // hard-ban curriculum (env_full ECON_HARDBAN)
    let mut hard_ban = false;
    if cfg.hard_ban > 0.0 && ((seed ^ 0x5bd1_e995).wrapping_mul(2654435761) as f64 / 4294967296.0) < cfg.hard_ban {
        let want: Vec<u8> = ["preciShip", "arcaneShip"].iter().filter_map(|b| d.bid(b)).collect();
        let mut drawn = g.disabled_bonds.clone();
        let mut h: u32 = seed.wrapping_mul(0x27d4_eb2f);
        for &b in &want {
            if drawn.contains(&b) { continue; }
            let others: Vec<usize> = (0..drawn.len()).filter(|&i| !want.contains(&drawn[i])).collect();
            if others.is_empty() { drawn.push(b); continue; }
            drawn[others[(h as usize) % others.len()]] = b;
            h = h.wrapping_mul(1664525).wrapping_add(1013904223);
        }
        drawn.sort_by(|a, b| crate::data::js_str_cmp(&d.bond(*a).id, &d.bond(*b).id));
        g.disabled_bonds = drawn;
        g.banned_chess = crate::pool::banned_chess_for_bonds(d, &g.disabled_bonds, &g.static_inactive_bonds);
        g.pool = crate::pool::SharedPool::new(d, &g.banned_chess);
        hard_ban = true;
    }
    // ECON_DYNBAN: dynamic bans by the policy's reliance (an external controller writes ECON_DYNBAN_FILE)
    if let Some((p, w)) = dyn_ban_cfg() {
        if ((seed ^ 0x6a09_e667).wrapping_mul(2246822519) as f64 / 4294967296.0) < *p {
            let mut h: u32 = seed.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
            let mut rnd = || { h = h.wrapping_mul(1664525).wrapping_add(1013904223); (h >> 8) as f64 / 16777216.0 };
            let n = if rnd() < 0.5 { 1 } else { 2 };
            let mut pool: Vec<(u8, f64)> = w.iter().filter_map(|(b, x)| d.bid(b).map(|i| (i, *x))).filter(|x| x.1 > 0.0).collect();
            let all = dyn_ban_all();
            let mut targets: Vec<u8> = if all { pool.iter().map(|x| x.0).collect() } else { vec![] };
            for _ in 0..(if all { 0 } else { n }) {
                let tot: f64 = pool.iter().map(|x| x.1).sum();
                if pool.is_empty() || tot <= 0.0 { break; }
                let mut u = rnd() * tot; let mut k = pool.len() - 1;
                for (i, x) in pool.iter().enumerate() { if u < x.1 { k = i; break; } u -= x.1; }
                targets.push(pool.remove(k).0);
            }
            let mut drawn = g.disabled_bonds.clone(); let mut changed = false;
            for &b in &targets {
                if let Some((groups, _)) = g.bond_choice.as_mut() {
                    if let Some(i) = groups[0].iter().position(|x| *x == b) {
                        if all {
                            // _all: swap with a disabled-group core that is not itself a target (keeps every target disabled)
                            let free: Vec<usize> = (0..groups[1].len()).filter(|&k| !targets.contains(&groups[1][k])).collect();
                            if !free.is_empty() { let j = free[((rnd() * free.len() as f64) as usize).min(free.len() - 1)]; let o = groups[1][j]; groups[1][j] = b; groups[0][i] = o; }
                            continue;
                        }
                        let j = ((rnd() * groups[1].len() as f64) as usize).min(groups[1].len().saturating_sub(1));
                        if !groups[1].is_empty() { let o = groups[1][j]; groups[1][j] = b; groups[0][i] = o; }
                        continue;
                    }
                    if groups[1].contains(&b) { continue; }
                }
                if drawn.contains(&b) { continue; }
                let others: Vec<usize> = (0..drawn.len()).filter(|&i| !targets.contains(&drawn[i])).collect();
                if others.is_empty() { drawn.push(b); } else { drawn[others[((rnd() * others.len() as f64) as usize).min(others.len() - 1)]] = b; }
                changed = true;
            }
            if changed {
                drawn.sort_by(|a, b| crate::data::js_str_cmp(&d.bond(*a).id, &d.bond(*b).id));
                g.disabled_bonds = drawn;
                g.banned_chess = crate::pool::banned_chess_for_bonds(d, &g.disabled_bonds, &g.static_inactive_bonds);
                g.pool = crate::pool::SharedPool::new(d, &g.banned_chess);
            }
        }
    }
    // ---- m.start(): INFO_CHECK — the bot takes core group 0 (rules.forceBondGroup)
    g.phase = Phase::InfoCheck;
    let mut core_rec: Option<Value> = None;
    if let Some((groups, None)) = g.bond_choice.clone() {
        // SH_CORE_GROUP=<bondId>[,<bondId>…] (the official briefing lets the player switch groups): keep the group holding the
        // first listed core (else group 0, the bot default)
        let mut pick = core_group_pref().iter().find_map(|id| groups.iter().position(|gr| gr.iter().any(|b| d.bond(*b).id == *id))).unwrap_or(0);
        // SH_CORE_CHOICE: probe = group 0 still, the net's value of each group recorded (training: the forced
        // group is a random half, so every game teaches the value what a core set is worth); model = the group the net values more
        let mode = core_choice_cfg();
        if mode != CoreChoice::Off {
            let v = core_group_values(&g, sh, cfg, &groups).unwrap_or_else(|| panic!("SH_CORE_CHOICE needs the attention net and ECON_DIY=1 (the value is read at the 选择自编 step)"));
            if mode == CoreChoice::Model { pick = if v[1] > v[0] { 1 } else { 0 }; }
            core_rec = Some(json!({ "pick": pick, "v": [crate::teach::jn(v[0] as f64), crate::teach::jn(v[1] as f64)],
                "groups": [groups[0].iter().map(|b| d.bond(*b).id.clone()).collect::<Vec<_>>(), groups[1].iter().map(|b| d.bond(*b).id.clone()).collect::<Vec<_>>()] }));
        }
        let mut drawn = g.disabled_bonds.clone(); drawn.extend(groups[1 - pick].iter().copied());
        drawn.sort_by(|a, b| crate::data::js_str_cmp(&d.bond(*a).id, &d.bond(*b).id));
        g.banned_chess = crate::pool::banned_chess_for_bonds(d, &drawn, &g.static_inactive_bonds);
        g.pool = crate::pool::SharedPool::new(d, &g.banned_chess);
        g.disabled_bonds = drawn;
        g.bond_choice = Some((groups, Some(pick)));
    }
    // BAND_DRAFT: the env's strategy (env_full pickBand: ECON_BAND when the data offers it; the solo seat takes it)
    g.phase = Phase::BandDraft;
    if !PORTED_BANDS.contains(&cfg.band.as_str()) { panic!("ECON_BAND={}: this strategy's effects are not ported (ported: {})", cfg.band, PORTED_BANDS.join(", ")); }
    if !d.band_ids().contains(&cfg.band) { panic!("ECON_BAND={}: not a strategy of this mode (bot.js botPickBand is not ported)", cfg.band); }
    g.band_id = Some(cfg.band.clone());
    g.lp = d.start_lp(&cfg.band) as f64;
    g.phase = Phase::CustomCheck;
    g.phase = Phase::BattleCheck;
    let pol = sh.policy.as_ref();
    let mut fwd = Fwd::new();
    let mut ec: EncCache = g.enc_cache();
    let base = g.obs_base_size(); let ext = Game::extra_size(&sh.tabs); let ban = Game::ban_size(&sh.tabs);
    // the match's bans when the net's input has room for them; a widened net (rl/widen_diy.py) has the 选择自编 block after
    // them (zeros without ECON_DIY)
    // the attention net reads tokens; the flat observation is still written, with bans and the 选择自编 block under ECON_DIY
    let diy_obs = pol.map(|p| p.in_dim == base + ext + ban + crate::diy::DIY_OBS).unwrap_or(sh.attn.is_some() && cfg.diy);
    let bans_on = pol.map(|p| p.in_dim == base + ext + ban || diy_obs).unwrap_or(sh.attn.is_some());
    if cfg.diy && pol.is_some() && !diy_obs { panic!("ECON_DIY=1: the net's input is {} wide, not {} (bans + 选择自编 block): widen it with rl/widen_diy.py", pol.unwrap().in_dim, base + ext + ban + crate::diy::DIY_OBS); }
    let obs_dim = base + ext + if bans_on { ban } else { 0 } + if diy_obs { crate::diy::DIY_OBS } else { 0 };
    let mut steps: Vec<Step> = vec![];
    let mut scores: Vec<(i64, f64, f64, f64, f64)> = vec![];
    let mut phi = 0.0f64;
    let mut st = St::default();
    let mut last_score: Option<ScoreOut> = None;
    let mut dec_n = 0usize;
    let mut layout_n = 0usize;
    let mut err: Option<String> = None;
    tr.push(json!({"ev": "setup", "disabled": g.disabled_bonds.iter().map(|b| d.bond(*b).id.clone()).collect::<Vec<_>>()}).to_string());
    // ECON_TEACH plays the match out: the Final Assault and, when it opens, the Hidden Core (env_full.mjs)
    let last_round = if cfg.teach.is_some() || real { d.hidden_round().unwrap_or(d.boss_round()).max(d.boss_round()) } else { d.boss_round() };
    // ---- CUSTOM_CHECK (选择自编, ECON_DIY): the seat's bring is the policy's (env_full m._diyChoice → diy.mjs bring), decided
    // before round 1 on the policy stream; recorded at round 0 with every phase flag off and no score
    let mut diy_out: Option<(Vec<Value>, Vec<usize>)> = None;
    if cfg.diy {
        let tab = sh.diy.expect("ECON_DIY=1 without the 自选 table");
        let mut bst = crate::diy::BringSt { tier: 5, picks: vec![], used_owned: vec![], off: g.diy_off(), tab };
        let mut nsteps: Vec<usize> = vec![];
        for tier in crate::diy::DIY_TIERS {
            if !crate::diy::tier_on(tier) { continue; } // ECON_DIY_TIERS
            bst.tier = tier;
            loop {
                let cands = g.diy_candidates(&sh.tabs, &bst);
                if cands.len() == 1 { break; } // the tier is full or has nothing to bring: no decision
                let ctx = g.cctx(&sh.tabs);
                let k = decide(&mut g, sh, cfg, &ctx, "diy", &cands, &mut ec, &st, None, bans_on, diy_obs, Some(&bst), obs_dim, &mut fwd, &mut rs, &mut steps, phi, &mut tr, &mut dec_n, replay);
                nsteps.push(cands.len());
                let (ti, ci) = match cands[k].act { Act::Diy(ti, ci) => (ti, ci), _ => break };
                let si = bst.picks.iter().filter(|p| p.tier == tier).count();
                let t = &tab.tiers[ti];
                let base_c = t.slots[si];
                bst.picks.push(crate::diy::DiyPick { base: base_c, golden: d.ch_raw(base_c).golden.unwrap(), tier, ti, ci, si });
                if !t.cands[ci].proto { bst.used_owned.push(t.cands[ci].char_id.clone()); }
            }
        }
        let picks = g.diy_apply(&bst);
        diy_out = Some((picks, nsteps));
    }
    let mut team_lp = 0.0f64;
    let mut outcome: Option<(bool, bool, bool)> = None; // (victory, hiddenReached, hiddenCleared)
    let (mut fin_json, mut score_cut): (Option<String>, Option<i64>) = (None, None);
    let (mut real_json, mut r_real): (Option<String>, Option<f64>) = (None, None);
    // SH_HC_BRANCH (training): at the Hidden Core round's start the loop's state is kept; the game plays on against its own hidden
    // core, then the state is restored once per other hidden core of the plan and that round played again (its steps after the
    // game's). GameOut keeps the game's own outcome.
    // ECON_STAKE=1 (crate::stake, with ECON_REAL=1): no battle in rounds 1–14 (the theoretical-optimum layout and its predicted
    // layers, estimated bounty coins), round 15 a fight against a training dummy
    let stake = real && crate::stake::on() && cfg.teach.is_none() && replay.is_none();
    let mut stake_tally = crate::stake::Tally::default();
    let mut stake_out: Option<crate::stake::StakeOut> = None;
    let mut stake_gain: crate::stake::Gains = None;
    let br_cfg = if real && !stake && cfg.teach.is_none() && replay.is_none() { hc_branch_cfg().as_ref() } else { None };
    let mut snap: Option<Snap> = None;
    let mut br_todo: Vec<(String, f64)> = vec![];
    let mut br_out: Vec<BranchOut> = vec![];
    let mut br_cur: Option<(String, f64, usize)> = None;   // the extra branch being played: (hidden core, weight, its first step)
    let mut br_prim: Option<(Game<'d>, Vec<(i64, f64, f64, f64, f64)>, Option<String>, Option<f64>, usize, Vec<Value>)> = None;
    let (mut br_hc0, mut br_trunk_n) = (None::<(String, f64)>, 0usize);
    let mut r0 = 1;
    loop {
    for r in r0..=last_round {
        if let (Some((listed, w_other)), true) = (br_cfg, snap.is_none() && br_cur.is_none() && Some(r) == d.hidden_round()) {
            if let Some(h0) = g.setup.hidden_boss_id.clone() {
                // the plan: the listed hidden cores, and one of the others (the game's own when it drew one, else one from the
                // seed's hash)
                let all: Vec<String> = d.boss_weights(true).into_iter().map(|x| x.0).collect();
                if let Some(n) = hc_branch_random() {
                    // SH_HC_BRANCH=random:N: the game's own hidden core (drawn as the mode draws it, uniform in 规程20) and N − 1
                    // others drawn from the rest by the seed, each weighted 1 / (the plan's size)
                    let mut rest: Vec<String> = all.iter().filter(|h| **h != h0).cloned().collect();
                    let mut x = (seed ^ 0x51ed_270b).wrapping_mul(2654435761);
                    let mut plan = vec![h0.clone()];
                    while plan.len() < n && !rest.is_empty() {
                        x = x.wrapping_mul(2654435761).wrapping_add(0x9e37_79b9);
                        let i = ((x >> 7) as usize) % rest.len();
                        plan.push(rest.remove(i));
                    }
                    let w = 1.0 / plan.len() as f64;
                    br_hc0 = Some((h0.clone(), w));
                    br_todo = plan.into_iter().filter(|h| *h != h0).map(|h| (h, w)).rev().collect();
                } else {
                let others: Vec<String> = all.iter().filter(|h| !listed.iter().any(|l| &l.0 == *h)).cloned().collect();
                let w_of = |h: &str| listed.iter().find(|l| l.0 == h).map(|l| l.1).unwrap_or(*w_other);
                let mut plan: Vec<String> = listed.iter().map(|l| l.0.clone()).filter(|h| all.contains(h)).collect();
                if !plan.contains(&h0) { plan.push(h0.clone()); }
                else if !others.is_empty() && *w_other > 0.0 { plan.push(others[((seed ^ 0x51ed_270b).wrapping_mul(2654435761) >> 7) as usize % others.len()].clone()); }
                br_hc0 = Some((h0.clone(), w_of(&h0)));
                br_todo = plan.into_iter().filter(|h| *h != h0).map(|h| { let w = w_of(&h); (h, w) }).rev().collect();
                }
                br_trunk_n = steps.len();
                snap = Some(Snap { g: g.clone(), wrs: wrs.clone(), rs: rs.clone(), trnd_s: trnd.s, lp_real: lp_real.clone(), fa_lp, share_fa, share_hc, tb_fa, tb_hc,
                    l14: l14.clone(), st_fight: st_fight.clone(), picks: picks.clone(), pick_ms, probes: probes.clone(), probe_ms, scores: scores.clone(), phi, st,
                    last_score: last_score.clone(), dec_n, layout_n, team_lp, outcome, det: det.clone() });
            }
        }
        // ---- ROUND_START
        g.phase = Phase::RoundStart;
        g.round = r;
        g.wave = None; g.boss_wave = None;
        if r == d.boss_round() { let bid = g.boss_id.clone().unwrap_or_default(); g.boss_wave = Some(crate::waves::build_boss_wave(d, &g.setup, r, &bid, true)); }
        else if Some(r) == d.hidden_round() { let bid = g.setup.hidden_boss_id.clone().unwrap_or_default(); g.boss_wave = Some(crate::waves::build_boss_wave(d, &g.setup, r, &bid, true)); }
        else { g.wave = Some(crate::waves::build_normal_wave(d, &g.setup, r)); }
        g.ps_start_round(r);
        if !real { g.econ_inject(&sh.gains, &mut wrs); }
        g.wrs_s = wrs.s;
        let mut ev = Ev { round: Some(r), ..Default::default() };
        g.dispatch(Hook::RoundStart, &mut ev);
        g.recompute();
        // ---- SP_DRAFT
        if d.sp_rounds().contains(&r) {
            if let Some((_family, cards)) = crate::choices::generate_draft(&mut g, r) {
                g.phase = Phase::SpDraft;
                let available: Vec<usize> = cards.iter().filter(|c| c.get("kind").and_then(|x| x.as_str()) != Some("item") || c.get("id").and_then(|x| x.as_str()).and_then(|s| d.iid(s)).map(|i| g.item_can_gain(i)).unwrap_or(false)).map(|c| c["idx"].as_u64().unwrap() as usize).collect();
                if !available.is_empty() {
                    let ctx = g.cctx(&sh.tabs);
                    let kill = |gg: &mut Game, k: &Value| gg.bounty_kill_chance(k);
                    let cands = g.enumerate_cards(&sh.tabs, &cards, &available, &kill);
                    let pick = if cands.is_empty() { available[0] } else {
                        if cfg.trace { tr.push(json!({"ev": "cards", "r": r, "cards": cards.iter().map(|c| c.to_string()).collect::<Vec<_>>(), "available": available}).to_string()); }
                        let a = decide(&mut g, sh, cfg, &ctx, "card", &cands, &mut ec, &st, last_score.as_ref(), bans_on, diy_obs, None, obs_dim, &mut fwd, &mut rs, &mut steps, phi, &mut tr, &mut dec_n, replay);
                        match cands[a].act { Act::Card(i) => i, _ => available[0] }
                    };
                    let card = cards[pick].clone();
                    if detail_on() { det_acts.push(json!(["card", card.get("id").cloned().unwrap_or(Value::Null)])); }
                    g.apply_card(&card);
                }
            }
        }
        // ---- PREP
        g.phase = Phase::Prep;
        g.ready = false;
        g.begin_command_prep();
        g.check_item_merges(true);
        g.recompute();
        let mut ev = Ev { round: Some(r), ..Default::default() };
        g.dispatch(Hook::PrepStart, &mut ev);
        g.temp_layers = None; // 0.4.1 match/prep.js: the last battle's temp layers live until onPrepStart has run
        g.recompute();
        // prepBegin
        if real && g.alive { lp_real.push(vec![json!(r), crate::teach::jn(g.lp)]); }
        st = St::default();
        last_score = Some(g.score_lineup(&sh.tabs, &sh.score, enemies_now(&g)));
        if cfg.trace { tr.push(json!({"ev": "prep", "r": r, "st": g.state_json(&sh.tabs)}).to_string()); }
        let mut steps_n = 0; let mut fails = 0; let mut froze = false;
        let mut fielded: Vec<u32> = vec![]; let mut benched: Vec<u32> = vec![]; let mut linked: Vec<u32> = vec![];
        while steps_n < 160 {
            // SH_DETAIL (2026-12-18): every operator the shop showed in this prep (each shop state the seat decided on)
            if detail_on() && real {
                for s in g.shop.slots.iter().flatten() { if s.kind == Kind::Chess { det_seen.insert(s.id); } }
                for o in g.offers.iter() { for s in o.slots.iter() { if s.kind == Kind::Chess { det_oseen.insert(s.id); } } }
            }
            // ECON_OFFER_WAIT: an offer with no room for any slot waits while the seat makes room (econ decisions)
            let phase = if !g.offers.is_empty() && !(crate::econ::cands::offer_wait() && g.offer_blocked()) { "offer" } else { "econ" };
            let ctx = g.cctx(&sh.tabs);
            let cands = if phase == "offer" { g.enumerate_offer(&sh.tabs, &ctx) } else { g.enumerate_econ(&sh.tabs, &sh.gains, &ctx, &EnumExtra { froze, fielded: &fielded, benched: &benched, linked: &linked }) };
            let k = decide(&mut g, sh, cfg, &ctx, phase, &cands, &mut ec, &st, last_score.as_ref(), bans_on, diy_obs, None, obs_dim, &mut fwd, &mut rs, &mut steps, phi, &mut tr, &mut dec_n, replay);
            let act = cands[k].act.clone();
            steps_n += 1; st.steps += 1;
            if act == Act::End { break; }
            let ad = if detail_on() { act_detail(&g, &act) } else { None };
            let ok = g.apply_cand(&act);
            if ok { if let Some(a) = ad { det_acts.push(a); } }
            if act == Act::SkipOffer || (!ok && phase == "offer") { if !g.offers.is_empty() { g.offers.remove(0); } }
            if ok {
                match act { Act::Freeze => froze = true, Act::Field(u) => fielded.push(u), Act::Bench(u) => benched.push(u), Act::Link(s, _) => linked.push(s),
                    Act::Refresh => st.refreshes += 1, Act::Buy(_) => st.buys += 1, Act::Sell(_) => st.sells += 1, _ => {} }
                if matches!(act, Act::Field(_) | Act::Bench(_) | Act::Sell(_) | Act::Equip(..) | Act::Buy(_) | Act::Offer(_)) { last_score = Some(g.score_lineup(&sh.tabs, &sh.score, enemies_now(&g))); }
            } else { fails += 1; if fails > 12 { break; } }
            if cfg.trace { tr.push(json!({"ev": "act", "r": r, "ok": ok, "kind": act.kind()}).to_string()); }
        }
        // layoutOnly
        let chosen: Vec<Piece> = g.board.v.iter().filter(|x| x.1.kind == Kind::Chess).map(|x| x.1.clone()).collect();
        if !chosen.is_empty() {
            let plan = match replay { Some(rp) if rp.use_layouts => rp.layouts.get(layout_n).cloned().unwrap_or_default(), _ => g.plan_layout(&chosen) };
            layout_n += 1;
            let tokens: Vec<u32> = g.board.v.iter().filter(|x| x.1.kind == Kind::Token).map(|x| x.1.uid).collect();
            for t in tokens { if let Some(i) = g.hand.iter().position(|x| x.is_none()) { let _ = g.move_to_hand(t, i); } }
            for _pass in 0..3 {
                let mut moved = false;
                for p in &chosen {
                    let (k, dir) = match plan.iter().find(|x| x.0 == p.uid) { Some(x) => (x.1, x.2), None => continue };
                    let loc = match g.find(p.uid) { Some(l) => l, None => continue };
                    let cur_dir = g.piece(p.uid).unwrap().dir.unwrap_or(Dir::Right);
                    if loc == Loc::Board(k) && cur_dir == dir { continue; }
                    if g.move_to_board(p.uid, k.0, k.1, dir).is_ok() && loc != Loc::Board(k) { moved = true; }
                }
                if !moved { break; }
            }
            for p in &chosen { if let Some(l) = g.find(p.uid) { if !matches!(l, Loc::Board(_)) && g.deploy_count() < g.deploy_cap() { g.apply_cand(&Act::Field(p.uid)); } } }
            g.auto_links(&sh.gains);
            g.place_links(&sh.gains);
            if cfg.trace { tr.push(json!({"ev": "layout", "r": r, "plan": plan.iter().map(|x| json!([x.0, key_str(x.1)])).collect::<Vec<_>>(), "dirs": plan.iter().map(|x| json!([x.0, x.2.as_str()])).collect::<Vec<_>>(), "st": g.state_json(&sh.tabs)}).to_string()); }
        }
        // prepEnd
        if cfg.no_hunt { g.bot_fa_hunt = Some(r); }
        g.bot_resolve_temp();
        // env_full prepEnd: a full 整备区 → the bot sells its weakest piece (B.freeHandSlot). The real game has no such rule (seen
        // 2026-12-13: a full 整备区 stays full into the next round, offers and buys are blocked); SH_NO_AUTOSELL=1 drops it.
        // The rounds where it sold go to real.autoSell either way.
        if g.hand.iter().all(|x| x.is_some()) {
            if !no_autosell() { if g.sell_weakest_hand(true, false) && real && !auto_sold.contains(&r) { auto_sold.push(r); } }
            else if real && !auto_full.contains(&r) { auto_full.push(r); }
        }
        if real && g.wave.is_none() && r == d.boss_round() { fa_lp = Some(g.lp); }
        if real { if let Some(last) = lp_real.last_mut() { if last[0] == json!(r) { last.extend([json!(g.shop.level), json!(g.deploy_count()), json!(g.deploy_cap())]); } } }
        if let (true, Some(pc)) = (real, cfg.pick.as_ref()) {
            if pc.all || g.wave.is_none() {
                // ECON_REAL: the scorer moves / turns the fielded pieces (normal rounds only past the gate); the pick is played
                let t0 = std::time::Instant::now();
                match crate::teach::pick_noeval(&mut g, &mut trnd, pc) {
                    Ok(Some(p)) => {
                        let ok = if p.changed { crate::teach::apply_plan(&mut g, &crate::teach::plan_out(&p.pick), 4) } else { false };
                        picks.push(json!([r, if p.changed { 1 } else { 0 }, if ok { 1 } else { 0 }, crate::teach::jn(crate::jsmath::fixed_num(p.v_pick - p.v_start, 3))]));
                    }
                    Ok(None) => {}
                    Err(e) => picks.push(json!([r, -1, 0, 0, e.chars().take(200).collect::<String>()])),
                }
                pick_ms += t0.elapsed().as_secs_f64() * 1000.0;
            }
        }
        // ECON_STAKE: the battles before the hidden round are skipped; the layout is the theoretical optimum of the predicted layers
        let stake_skip = stake && Some(r) != d.hidden_round();
        if stake_skip { stake_gain = crate::stake::optimise(&mut g, &mut stake_tally); }
        if let (true, false, Some(gc)) = (real, stake_skip, cfg.gen.as_ref()) {
            if gc.all || g.wave.is_none() {
                // ECON_GEN: the generator server's layout (checked with the game's rules, applied; a failure keeps the built-in one)
                let t0 = std::time::Instant::now();
                match crate::teach::gen_pick_or_search(&mut g, gc) {
                    Ok(Some(rec)) => picks.push(rec),
                    Ok(None) => {}
                    Err(e) => picks.push(json!([r, -1, 0, 0, e.chars().take(200).collect::<String>()])),
                }
                pick_ms += t0.elapsed().as_secs_f64() * 1000.0;
            }
        }
        // ECON_GEN_MEASURE: measure only — the layout against the best of the generator's samples (teach::gen_measure)
        if let (true, Some(gc)) = (real, cfg.gen.as_ref()) { if crate::teach::gen_measure_on() { crate::teach::gen_measure(&mut g, gc); } }
        // ECON_GEN_LABEL: label only — normal-round records for the generator's expert iteration (teach::gen_label)
        if let (true, Some(gc)) = (real, cfg.gen.as_ref()) { if crate::teach::gen_label_on() { crate::teach::gen_label(&mut g, gc); } }
        // SH_SUMMON_PLACE: the placeable summons onto the board after the layout (bot::place_summons)
        if crate::bot::summon_place_on() { g.place_summons(); }
        if let (Some(cb), Some(t)) = (capture.as_mut(), teacher.as_ref()) {
            // the teacher's trnd draws in label_boss / label_normal order, without its hill-climb
            if g.wave.is_none() {
                let mut lp_set: Option<f64> = None;
                if r == d.boss_round() && trnd.next() < t.cfg.boss_low_lp { let v = 4.0 + (trnd.next() * 21.0).floor(); lp_set = Some(v); g.lp = crate::jsmath::min(g.lp, v); }
                if !g.board.v.is_empty() {
                    let hidden = Some(g.round) == d.hidden_round() && g.round != d.boss_round();
                    let bid = if hidden { g.setup.hidden_boss_id.clone() } else { g.boss_id.clone() }.unwrap_or_default();
                    let wave = crate::teach::boss_wave(d, &g.setup, g.round, &bid);
                    cb(&g, &wave, Some(hidden), lp_set);
                }
            } else if !g.board.v.is_empty() && trnd.next() < t.cfg.pn {
                let wave = crate::teach::normal_wave(d, &g.setup, g.round);
                cb(&g, &wave, None, None);
            }
        } else if let (Some(t), Some(sim)) = (teacher.as_mut(), sim.as_ref()) {
            if g.wave.is_none() {
                // half the Final Assaults at a random 4–24 LP (the boss fight's LP clock depends on it)
                let mut lp_set: Option<f64> = None;
                if r == d.boss_round() && trnd.next() < t.cfg.boss_low_lp { let v = 4.0 + (trnd.next() * 21.0).floor(); lp_set = Some(v); g.lp = crate::jsmath::min(g.lp, v); }
                if let Some(mut rec) = t.label_boss(&mut g, sim, &mut trnd) {
                    if let Some(v) = lp_set { rec.as_object_mut().unwrap().insert("lpSet".into(), crate::teach::jn(v)); }
                    let best = rec["best"].clone();
                    let applied = crate::teach::apply_plan(&mut g, &best, 4);
                    rec.as_object_mut().unwrap().insert("applied".into(), json!(applied));
                    pdata.push(rec);
                }
            } else {
            let (rec, lp, leaks) = t.label_normal(&mut g, sim, &mut trnd);
            if let (Some(lp), Some(lk)) = (lp, leaks) { lp_track.push((r, (lp * 100.0).round() / 100.0, (lk * 10.0).round() / 10.0)); }
            if let Some(rec) = rec { pdata.push(rec); }
            }
        }
        let sc = g.score_lineup(&sh.tabs, &sh.score, enemies_now(&g));
        scores.push((r, sc.total, sc.dmg, sc.surv, sc.pen));
        phi = cfg.phi * sc.total;
        // SH_PROBE=w[:m] (real battles): Φ = w × the board's hidden-core strength as it fights this round (teach::probe_hidden),
        // the potential of the next round's steps (ppo γΦ′−Φ shaping, ECON_PHI > 0 with ECON_COMP=0)
        if real { if let Some((w, m)) = crate::teach::probe_cfg() {
            let t0 = std::time::Instant::now();
            // on a copy: the rehearsal must leave the match exactly as it was (its caches and per-round state included)
            let v = { let mut gc = g.clone(); crate::teach::probe_hidden(&mut gc, m).unwrap_or(0.0) };
            phi = w * v;
            probes.push(json!([r, crate::teach::jn(crate::jsmath::fixed_num(v, 4))]));
            probe_ms += t0.elapsed().as_secs_f64() * 1000.0;
        } }
        // ECON_LINEUP14=1: the compact R14 lineup at the moment of dump's r = 14 entry (the first): the bonds dump keeps (active
        // or with layers) and the board's operators with their items
        if cfg.l14 && real && r == 14 && l14.is_none() { l14 = Some(lineup_json(&g)); }
        // ECON_LAYOUT14=1 (with ECON_LINEUP14=1): the Final Assault's / Hidden Core's layout as it fights (after the generator), in
        // the generator's state format (teach::state_of: pieces with tile and facing, the deploy map, the leader wave's routes); on
        // a copy, since state_of refreshes the deploy-map cache
        if cfg.l14 && real && layout14_on() && g.wave.is_none() && (r == d.boss_round() || Some(r) == d.hidden_round()) && !st_fight.iter().any(|x| x.0 == r) {
            let hidden = r != d.boss_round();
            let bid = if hidden { g.setup.hidden_boss_id.clone() } else { g.boss_id.clone() }.unwrap_or_default();
            let wave = crate::teach::boss_wave(d, &g.setup, g.round, &bid);
            let mut gc = g.clone();
            st_fight.push((r, crate::teach::state_of(&mut gc, &wave, true)));
        }
        if cfg.trace { tr.push(json!({"ev": "score", "r": r, "sc": {"total": sc.total, "dmg": sc.dmg, "surv": sc.surv, "pen": sc.pen}, "per": sc.per.iter().map(|p| json!([p.0, p.1, p.2, p.3])).collect::<Vec<_>>(), "st": g.state_json(&sh.tabs)}).to_string()); }
        if cfg.teach.is_none() && !real && r >= d.boss_round() { break; }
        let _ = g.set_ready(true);
        // ---- endPrep (0.4.1 match/prep.js: every live player's due temp pieces resolve before onPrepEnd)
        g.resolve_stash();
        // layercap's live collection: the bond layers before / after the prep end (traits that trigger there)
        let lc_pre = if crate::layercap::live_on() { Some(crate::layercap::layers_of(&g)) } else { None };
        let mut ev = Ev { round: Some(r), ..Default::default() };
        g.dispatch(Hook::PrepEnd, &mut ev);
        let offers_pre = if detail_on() && real { Some(offers_detail(&g)) } else { None };
        g.ps_end_prep();
        if detail_on() && real {
            let mut v = round_detail(&g, r, std::mem::take(&mut det_acts));
            if let (Some(o), Some(off)) = (v.as_object_mut(), offers_pre) { o.insert("offers".into(), off); }
            // SH_DETAIL (2026-12-18): "seen" = the operators the shop showed this prep; "pool45" = the shared pool's tier 4 / 5
            // operators still in the match (not banned) with the copies left, [name, tier, left]
            if let Some(o) = v.as_object_mut() {
                let d = g.d;
                let seen: Vec<Value> = std::mem::take(&mut det_seen).into_iter().map(|id| json!(d.ch(id).id.clone())).collect();
                o.insert("seen".into(), json!(seen));
                let oseen: Vec<Value> = std::mem::take(&mut det_oseen).into_iter().map(|id| json!(d.ch(id).id.clone())).collect();
                o.insert("oseen".into(), json!(oseen));
                let pool: Vec<Value> = g.pool.order.iter().filter_map(|&c| g.pool.entries[c as usize].filter(|e| e.tier >= 4).map(|e| json!([d.ch(c).id.clone(), e.tier, e.left]))).collect();
                o.insert("pool45".into(), json!(pool));
            }
            det.push(v);
        }
        if let Some(pre) = lc_pre { crate::layercap::live_push(json!({ "line": "prepEnd", "round": r, "before": pre, "after": crate::layercap::layers_of(&g) })); }
        // ECON_LINEUP14=1: real.lp's sixth column, the active bonds' layers the round's fight starts with (after onPrepEnd;
        // at the Final Assault the start of hidSum, which then adds the fight's layer gains (teach::finish_final); at the
        // Hidden Core after those gains and round 15's prep); env_full.mjs has no such column
        if cfg.l14 && real { if let Some(last) = lp_real.last_mut() { if last[0] == json!(r) && last.len() == 5 {
            let lay: f64 = g.bonds.iter().flatten().filter(|s| s.active).map(|s| s.layers).sum();
            last.push(crate::teach::jn(lay));
        } } }
        if stake_skip {
            // ---- ECON_STAKE: the skipped battle (normal round or Final Assault)
            if r == d.boss_round() { fa_lp = Some(g.lp); team_lp = crate::jsmath::max(0.0, g.lp); }
            crate::stake::skip_battle(&mut g, &sh.gains, stake_gain.take(), &mut stake_tally);
            if r == d.boss_round() { g.hidden_layer_sum = g.bonds.iter().flatten().filter(|s| s.active).map(|s| s.layers).sum(); share_fa = Some((1.0, team_lp)); }
            continue;
        }
        if stake && Some(r) == d.hidden_round() {
            // ---- ECON_STAKE: the hidden round's fight is the dummy's
            g.phase = Phase::HiddenCore;
            let so = crate::stake::run_stake(&mut g, sim.as_ref().unwrap());
            stake_out = Some(so);
            outcome = Some((true, true, false));
            break;
        }
        if r == d.boss_round() || Some(r) == d.hidden_round() {
            // ---- FINAL_ASSAULT / HIDDEN_CORE (ECON_TEACH only)
            let hidden = r != d.boss_round();
            let sim = sim.as_ref().unwrap();
            if !hidden {
                g.hidden_layer_sum = g.bonds.iter().flatten().filter(|s| s.active).map(|s| s.layers).sum();
                team_lp = crate::jsmath::max(0.0, g.lp);
            }
            g.phase = if hidden { Phase::HiddenCore } else { Phase::FinalAssault };
            let tp = crate::tprof::start();
            crate::layercap::live_arm();
            let out = crate::teach::run_final(&mut g, sim, hidden, &mut team_lp);
            crate::tprof::stop(tp, crate::tprof::FINAL); crate::tprof::battle(crate::tprof::FINAL, out.ticks);
            if cfg.teach_battles { if let Some(t) = teacher.as_mut() { t.battles.push(crate::teach::TeachBattle { r, kind: if hidden { "liveHidden" } else { "liveBoss" }, seed: out.spec["seed"].as_u64().unwrap() as u32, spec: out.spec.clone(), ticks: out.ticks, reason: out.reason.clone(), per_player: out.pp.clone() }); } }
            if real {
                // env_full's _finishFinal wrapper: the share of the leader pool depleted (and the team LP) when the field ends
                let (hp, mx) = out.pool;
                let sh = if mx > 0.0 { crate::jsmath::max(0.0, crate::jsmath::min(1.0, 1.0 - hp / mx)) } else { 0.0 };
                if cfg.real_tb && (if hidden { share_hc.is_none() } else { share_fa.is_none() }) {
                    // when the fight ended in seconds of the in-game clock (the field's master clock / combatTimeScale) and the
                    // share of the countdown (levelTime, else the overtime start) left at the kill, 0 without one
                    let sec = out.elapsed_real;
                    let rem = if out.victory { crate::jsmath::fixed_num(crate::jsmath::max(0.0, 1.0 - sec / out.lt), 4) } else { 0.0 };
                    let v = (crate::jsmath::fixed_num(sec, 2), rem);
                    if hidden { tb_hc = Some(v); } else { tb_fa = Some(v); }
                }
                if hidden { share_hc.get_or_insert(sh); } else { share_fa.get_or_insert((sh, team_lp)); }
            }
            if let Some((path, lim)) = fastboss_cfg().as_ref() {
                let sec = out.elapsed_real;
                if sec < *lim { fastboss_note(path, &g, seed, r, hidden, sec, out.victory, &out.tally, out.bseed, &out.spec); }
            }
            let eligible = crate::teach::finish_final(&mut g, sim, hidden, &out, team_lp);
            if detail_on() && real { if let Some(o) = det.last_mut().and_then(|v| v.as_object_mut()) { if o.get("r") == Some(&json!(r)) {
                let (hp, mx) = out.pool;
                let share = if mx > 0.0 { crate::jsmath::max(0.0, crate::jsmath::min(1.0, 1.0 - hp / mx)) } else { 0.0 };
                let sec = out.elapsed_real;
                o.insert("fight".into(), json!({ "win": out.victory, "share": crate::teach::jn(crate::jsmath::fixed_num(share, 4)), "sec": crate::teach::jn(crate::jsmath::fixed_num(sec, 2)) }));
                o.insert("lpAfter".into(), crate::teach::jn(g.lp)); o.insert("layersAfter".into(), crate::teach::jn(active_layers(&g)));
            } } }
            if hidden { outcome = Some((true, true, out.victory)); break; }
            if !eligible { outcome = Some((out.victory, false, false)); break; }
            continue;
        }
        if real {
            // ---- COMBAT: the round's own normal field, then SETTLE (settle.js); an emptied LP ends the match
            g.phase = Phase::Combat;
            let sim = sim.as_ref().unwrap();
            let tp = crate::tprof::start();
            crate::layercap::live_arm();
            let pp = crate::teach::run_normal_live(&mut g, sim);
            crate::tprof::stop(tp, crate::tprof::FINAL);
            g.phase = Phase::Settle;
            // layercap's live collection: the layers before / after the settle (the battle gains committed under
            // BOND_LAYER_CAP's room, onBattleResult)
            let lc_pre = if crate::layercap::live_on() { Some(crate::layercap::layers_of(&g)) } else { None };
            crate::teach::settle_normal(&mut g, &pp);
            if detail_on() { if let Some(o) = det.last_mut().and_then(|v| v.as_object_mut()) { if o.get("r") == Some(&json!(r)) {
                o.insert("lpAfter".into(), crate::teach::jn(g.lp)); o.insert("layersAfter".into(), crate::teach::jn(active_layers(&g)));
                // the normal fight (2026-12-12, failure analysis 0a): the counted leaks [enemy, boss], kills / total, own deaths
                let leaked: Vec<Value> = pp.get("leaked").and_then(|x| x.as_array()).map(|a| a.iter()
                    .filter(|l| l.is_object() && l.get("counted") != Some(&json!(false)))
                    .map(|l| json!([l.get("enemyKey").cloned().unwrap_or(Value::Null), if l.get("boss") == Some(&json!(true)) { 1 } else { 0 }])).collect()).unwrap_or_default();
                o.insert("fight".into(), json!({ "leaked": leaked, "killed": pp.get("killed").cloned().unwrap_or(Value::Null),
                    "total": pp.get("total").cloned().unwrap_or(Value::Null), "deaths": pp.get("deaths").cloned().unwrap_or(Value::Null) }));
            } } }
            if let Some(pre) = lc_pre { crate::layercap::live_push(json!({ "line": "settle", "round": r, "before": pre, "after": crate::layercap::layers_of(&g), "battle": pp.get("layerGains").cloned().unwrap_or(Value::Null) })); }
            if !g.alive { outcome = Some((false, false, false)); break; }
            continue;
        }
        // ---- COMBAT (empty battle)
        g.phase = Phase::Combat;
        g.deploy_map_now();
        if g.legality_stale { g.recompute(); }
        let mut ev = Ev { battle_kind: Some("normal"), round: Some(r), ..Default::default() };
        g.dispatch(Hook::BattleStart, &mut ev);
        g.econ_snap = Some(g.econ_snapshot(&sh.gains));
        g.battle_living_chess = g.board.v.iter().filter(|x| x.1.kind == Kind::Chess).count() as i64;
        // ---- SETTLE
        g.phase = Phase::Settle;
        g.stats.perfect_rounds += 1;
        g.stats.perfect_streak += 1;
        for b in g.bounties.iter_mut() { b.rounds_left -= 1; }
        g.bounties.retain(|b| b.rounds_left > 0);
        let mut ev = Ev { lp_loss: 0.0, perfect: true, ..Default::default() };
        g.dispatch(Hook::BattleResult, &mut ev);
        g.recompute();
    }
    if cfg.teach.is_some() {
        // env_full.mjs: R over the scored rounds up to the Final Assault; the match outcome on every labelled state
        let scored: Vec<&(i64, f64, f64, f64, f64)> = scores.iter().filter(|s| s.0 <= d.boss_round()).collect();
        let fin = scored.last().map(|s| s.1).unwrap_or(0.0);
        let late: f64 = scores.iter().filter(|s| s.0 >= 8 && s.0 <= 13).map(|s| s.4).sum();
        let (win, hidden, cleared) = match outcome { Some((v, h, c)) => (json!(v), h, json!(c)), None => (Value::Null, false, Value::Null) };
        let m = json!({ "seed": seed, "R": fin - late, "rounds": g.round, "win": win, "hidden": hidden, "hidSum": crate::teach::jn(g.hidden_layer_sum), "hiddenCleared": cleared });
        for p in pdata.iter_mut() { p.as_object_mut().unwrap().insert("match".into(), m.clone()); }
        fin_json = Some(json!({ "win": m["win"], "hidden": hidden, "hidSum": crate::teach::jn(g.hidden_layer_sum), "hiddenCleared": m["hiddenCleared"], "round": g.round,
            "lpTrack": lp_track.iter().map(|(r, lp, lk)| json!([r, crate::teach::jn(*lp), crate::teach::jn(*lk)])).collect::<Vec<_>>() }).to_string());
        score_cut = Some(d.boss_round());
    }
    if real {
        // env_full.mjs games[].real; R = ECON_REAL_SCALE × (FA + HC), each 1 when cleared, else the pool share depleted
        let (win, hid, hcl) = match outcome { Some((v, h, c)) => (Some(v), h, Some(c)), None => (None, false, None) };
        let fa = if win == Some(true) { 1.0 } else { share_fa.map(|x| x.0).unwrap_or(0.0) };
        let hc = if hcl == Some(true) { 1.0 } else { share_hc.unwrap_or(0.0) };
        r_real = Some(cfg.real_scale * (fa + hc));
        let ob = |x: Option<bool>| x.map(Value::Bool).unwrap_or(Value::Null);
        let on = |x: Option<f64>| x.map(crate::teach::jn).unwrap_or(Value::Null);
        // serde_json preserve_order: the keys in env_full's order (picks absent without a picker)
        let mut v = json!({ "win": ob(win), "hid": hid, "hcl": ob(hcl), "fa": crate::teach::jn(crate::jsmath::fixed_num(fa, 4)), "hc": crate::teach::jn(crate::jsmath::fixed_num(hc, 4)),
            "faLp": on(fa_lp), "faEndLp": on(share_fa.map(|x| x.1)), "hidSum": crate::teach::jn(g.hidden_layer_sum), "dead": !g.alive && g.round < d.boss_round(), "round": g.round,
            "lp": lp_real, "lvl": g.shop.level });
        let o = v.as_object_mut().unwrap();
        if !picks.is_empty() { o.insert("picks".into(), Value::Array(picks)); }
        if !auto_sold.is_empty() { o.insert("autoSell".into(), json!(auto_sold)); }
        if !auto_full.is_empty() { o.insert("handFull".into(), json!(auto_full)); }
        o.insert("pickMs".into(), json!(pick_ms.round() as i64));
        // SH_BOSSES=1: the leaders this game drew (Final Assault / Hidden Core boss ids), for per-leader slices
        if std::env::var("SH_BOSSES").map(|v| v == "1").unwrap_or(false) {
            o.insert("faBoss".into(), json!(g.boss_id.clone())); o.insert("hcBoss".into(), json!(g.setup.hidden_boss_id.clone()));
            o.insert("bans".into(), json!(g.disabled_bonds.iter().map(|b| g.d.bond(*b).id.clone()).collect::<Vec<_>>()));
        }
        if let Some(c) = core_rec.as_ref() { o.insert("core".into(), c.clone()); }
        if let Some(so) = stake_out.as_ref() { o.insert("stake".into(), crate::stake::json_of(so, &stake_tally)); }
        if !probes.is_empty() { o.insert("probe".into(), Value::Array(probes)); o.insert("probeMs".into(), json!(probe_ms.round() as i64)); }
        if cfg.real_tb {
            let f = |x: Option<(f64, f64)>, i: usize| x.map(|t| crate::teach::jn(if i == 0 { t.0 } else { t.1 })).unwrap_or(Value::Null);
            o.insert("faSec".into(), f(tb_fa, 0)); o.insert("faRem".into(), f(tb_fa, 1));
            o.insert("hcSec".into(), f(tb_hc, 0)); o.insert("hcRem".into(), f(tb_hc, 1));
        }
        // ECON_LINEUP14=1: `lend`, the lineup at the match end (after the Final Assault / Hidden Core layer gains), for the
        // games that wrote l14 (848537c)
        if let Some(l) = l14.take() { o.insert("l14".into(), l); o.insert("lend".into(), lineup_json(&g)); }
        // ECON_LAYOUT14=1: st14 / st15, the leader fights' layouts
        for (r, st) in st_fight.drain(..) { o.insert(format!("st{}", r), st); }
        real_json = Some(v.to_string());
    }
    // SH_HC_BRANCH: the branch that just ended, then the next one from the kept state, or the game's own outcome back
    if snap.is_none() { break; }
    match br_cur.take() {
        None => br_prim = Some((g.clone(), scores.clone(), real_json.clone(), r_real, steps.len(), std::mem::take(&mut det))),
        Some((hc, w, s0)) => { let hr = d.hidden_round().unwrap_or(i64::MAX); br_out.push(BranchOut { hc, w, start: s0, n: steps.len() - s0, real: real_json.clone().unwrap_or_else(|| "null".into()),
            detail: det.iter().filter(|v| v.get("r").and_then(|x| x.as_i64()).unwrap_or(0) >= hr).cloned().collect() }) }
    }
    if let Some((hc, w)) = br_todo.pop() {
        let sn = snap.as_ref().unwrap();
        g = sn.g.clone(); wrs = sn.wrs.clone(); rs = sn.rs.clone(); trnd.s = sn.trnd_s; lp_real = sn.lp_real.clone(); fa_lp = sn.fa_lp; share_fa = sn.share_fa;
        share_hc = sn.share_hc; tb_fa = sn.tb_fa; tb_hc = sn.tb_hc; l14 = sn.l14.clone(); st_fight = sn.st_fight.clone(); picks = sn.picks.clone(); pick_ms = sn.pick_ms;
        probes = sn.probes.clone(); probe_ms = sn.probe_ms; scores = sn.scores.clone(); phi = sn.phi; st = sn.st; last_score = sn.last_score.clone(); dec_n = sn.dec_n;
        layout_n = sn.layout_n; team_lp = sn.team_lp; outcome = sn.outcome; det = sn.det.clone(); det_acts.clear();
        g.setup.hidden_boss_id = Some(hc.clone());
        br_cur = Some((hc, w, steps.len()));
        r0 = d.hidden_round().unwrap();
        continue;
    }
    let (pg, ps, pr, prr, _, pdet) = br_prim.take().unwrap();
    g = pg; scores = ps; real_json = pr; r_real = prr; det = pdet;
    break;
    }
    let branches = match (snap.is_some(), br_hc0) {
        (true, Some((hc0, w0))) => {
            let prim_n = br_out.first().map(|b| b.start).unwrap_or(steps.len());
            Some(Branches { trunk_n: br_trunk_n, prim_n, hc0, w0, extra: br_out })
        }
        _ => None,
    };
    let teach = teacher.map(|t| t.battles.iter().map(|b| json!({ "r": b.r, "kind": b.kind, "seed": b.seed, "spec": b.spec, "ticks": b.ticks, "reason": b.reason, "result": { "perPlayer": { "ai_0": b.per_player } } }).to_string()).collect()).unwrap_or_default();
    // env_full games[].diy: the policy's bring { picks, steps }, the draws of the brought pieces (when any was brought) and
    // the stock left at the end
    let diy = diy_out.map(|(picks, nsteps)| {
        let mut o = serde_json::Map::new();
        o.insert("picks".into(), Value::Array(picks));
        o.insert("steps".into(), json!(nsteps));
        if let Some(s) = g.diy.as_ref() { if !s.roster.is_empty() { o.insert("draws".into(), Value::Object(s.draws.iter().map(|(k, v)| (k.clone(), json!(v))).collect())); } }
        o.insert("stock".into(), g.diy_stock_json());
        Value::Object(o)
    });
    GameOut { seed, hard_ban, rounds: g.round, scores, err, bounty: g.econ_bounty, steps, trace: tr, obs_dim, pdata, lp_track, teach, fin: fin_json, score_cut, real: real_json, r_real, diy, band: g.band_id.clone().unwrap_or_default(), branches, detail: det }
}

pub(crate) fn enemies_now(g: &Game) -> f64 { match (&g.wave, &g.boss_wave) { (Some(w), _) => w.enemies(), (None, Some(b)) => b.enemies(), _ => 0.0 } }

#[allow(clippy::too_many_arguments)]
pub(crate) fn decide(g: &mut Game, sh: &Shared, cfg: &Cfg, ctx: &crate::econ::cands::Ctx, phase: &str, cands: &[Cand], ec: &mut EncCache, st: &St, last: Option<&ScoreOut>, bans_on: bool, diy_obs: bool, bring: Option<&crate::diy::BringSt>, obs_dim: usize,
          fwd: &mut Fwd, rs: &mut DoubleLcg, steps: &mut Vec<Step>, phi: f64, tr: &mut Vec<String>, dec_n: &mut usize, replay: Option<&Replay>) -> usize {
    let base = g.obs_base_size(); let ext = Game::extra_size(&sh.tabs);
    let mut obs = vec![0f32; obs_dim];
    g.encode_gf(ec, st, &mut obs[..base]);
    g.encode_extra(&sh.tabs, ctx, phase, last.map(|s| (s.total, s.dmg, s.surv, s.pen)), &mut obs[base..base + ext]);
    let ban = Game::ban_size(&sh.tabs);
    if bans_on { if ec.ban.is_none() { ec.ban = Some(g.encode_bans(&sh.tabs)); } obs[base + ext..base + ext + ban].copy_from_slice(ec.ban.as_ref().unwrap()); }
    if diy_obs { g.encode_diy(bring, &mut obs[base + ext + ban..base + ext + ban + crate::diy::DIY_OBS]); }
    // tokens: for the attention net's forward and SH_TOK's output
    let ov = net_override();
    let attn = ov.as_deref().or(sh.attn.as_ref());
    let tok = if attn.is_some() || crate::econ::tokens::on() { Some(g.tokens(&sh.tabs, ctx, st, phase, last.map(|s| (s.total, s.dmg, s.surv, s.pen)), cands)) } else { None };
    let (a, logp, value, logits) = if cands.len() == 1 { (0usize, 0.0f64, 0.0f32, None) } else {
        let tp = crate::tprof::start();
        let (logits, value) = match attn {
            // the GPU batcher serves the main net, and only without the teammate input (its server has no team pathway)
            Some(an) => match crate::econ::remote::get().filter(|_| ov.is_none() && !(an.has_team() && tok.as_ref().map(|t| t.tm.is_some()).unwrap_or(false))) {
                Some(r) => r.forward(tok.as_ref().unwrap(), cands),
                None => crate::econ::attn::forward_toks(an, &mut fwd.attn, tok.as_ref().unwrap(), cands),
            },
            None => policy::forward(sh.policy.as_ref().expect("policy"), fwd, &obs, cands),
        };
        let mut logits = logits;
        if let Some((bid, bias)) = core_bias(g) {
            for (k, c) in cands.iter().enumerate() {
                let (cid, w): (Option<u16>, f32) = match c.act {
                    crate::econ::cands::Act::Buy(i) => (g.shop.slots.get(i).and_then(|s| s.as_ref()).filter(|s| matches!(s.kind, crate::game::Kind::Chess)).map(|s| s.id), 1.0),
                    crate::econ::cands::Act::Offer(i) => (g.offers.first().and_then(|o| o.slots.get(i)).filter(|s| matches!(s.kind, crate::game::Kind::Chess)).map(|s| s.id), 1.0),
                    crate::econ::cands::Act::Field(u) => (g.piece(u).filter(|p| matches!(p.kind, crate::game::Kind::Chess)).map(|p| p.id), 0.5),
                    crate::econ::cands::Act::Sell(u) => (g.piece(u).filter(|p| matches!(p.kind, crate::game::Kind::Chess)).map(|p| p.id), -1.0),
                    _ => (None, 0.0),
                };
                if let Some(cid) = cid { if g.d.chess.get(cid as usize).map(|ch| ch.bonds.contains(&bid)).unwrap_or(false) { logits[k] += bias * w; } }
            }
        }
        crate::tprof::stop(tp, crate::tprof::FWD);
        let mut rnd = || rs.next();
        let (mut a, logp) = policy::sample(&logits, &mut rnd, cfg.greedy);
        // ECON_COOP_POOL_EPS: a pool seat (a weaker teammate) takes a uniformly random candidate with that probability; the seat's own
        // stream draws it, so seats without it (eps 0) play exactly as before. Its steps are frozen (out of every update): logp stays the net's.
        let eps = rand_eps();
        if eps > 0.0 && rnd() < eps { a = ((rnd() * cands.len() as f64) as usize).min(cands.len() - 1); }
        if let Some(rp) = replay { if rp.use_actions { if let Some(&ja) = rp.actions.get(*dec_n) { if ja < cands.len() { a = ja; } } } }
        (a, logp, value, Some(logits))
    };
    if cfg.trace {
        let nz: Vec<Value> = obs.iter().enumerate().filter(|(_, v)| **v != 0.0).map(|(i, v)| json!([i, *v as f64])).collect();
        tr.push(json!({"ev": "dec", "r": g.round, "step": *dec_n, "k": cands.len(),
            "cands": cands.iter().map(|c| { let mut v = vec![json!(c.t), json!(c.a), json!(c.b), json!(c.i), json!(c.y)]; v.extend(c.dyv().iter().map(|x| json!(*x as f64))); v.push(json!(c.act.json())); Value::Array(v) }).collect::<Vec<_>>(),
            "obs": nz, "a": a, "logp": logp, "value": value as f64, "logits": logits.as_ref().map(|l| l.iter().map(|x| *x as f64).collect::<Vec<_>>()), "st": g.state_json(&sh.tabs)}).to_string());
    }
    *dec_n += 1;
    let (tok, lg) = if crate::econ::tokens::on() { (tok.map(Box::new), logits.unwrap_or_else(|| vec![0.0; cands.len()])) } else { (None, vec![]) };
    steps.push(Step { obs, cands: cands.to_vec(), a: a as i16, logp: logp as f32, value, round: g.round as i16, phi: phi as f32, tok, lg });
    a
}

/// ECON_LINEUP14's compact lineup (env_full l14 / lend): the bonds dump keeps (active or with layers) as [count, tier, layers]
/// and the board's operators with their items
fn lineup_json(g: &Game) -> Value {
    let d = g.d;
    let mut bonds = serde_json::Map::new();
    for (i, b) in g.bonds.iter().enumerate() {
        if let Some(s) = b { if s.active || (s.layers != 0.0 && !s.layers.is_nan()) { bonds.insert(d.bond(i as crate::data::BId).id.clone(), json!([crate::teach::jn(s.count), s.tier, crate::teach::jn(s.layers)])); } }
    }
    let board: Vec<Value> = g.board.v.iter().filter(|x| x.1.kind == Kind::Chess).map(|x| json!([d.ch(x.1.id).id, x.1.items.iter().map(|i| json!(d.it(i.id).id)).collect::<Vec<_>>()])).collect();
    json!({ "bonds": bonds, "board": board })
}

/// SH_DETAIL=1 (2026-12-11, for test analysis: each round's lineup, items, placement, layers and purchases): the per-round
/// records of every game go to <out>/detail.jsonl (sh_env), one line per game, with each Hidden Core branch's own last round.
/// Recording only reads the match: games are identical with or without it.
/// SH_FASTBOSS=<file> (2026-12-11, after the 薇薇安娜 AFT-D loop): every Final
/// Assault / Hidden Core fight (the HC branches too) that ends within SH_FASTBOSS_SEC (default 3) game seconds appends one JSON
/// line to that file — seed, round, leader, seconds, cleared, the board's operators with their items. Only writes; games unchanged.
fn fastboss_cfg() -> &'static Option<(String, f64)> {
    static C: std::sync::OnceLock<Option<(String, f64)>> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let p = std::env::var("SH_FASTBOSS").ok().filter(|s| !s.is_empty())?;
        let lim = std::env::var("SH_FASTBOSS_SEC").ok().and_then(|s| s.parse::<f64>().ok()).unwrap_or(3.0);
        Some((p, lim))
    })
}
fn fastboss_note(path: &str, g: &Game, seed: u32, r: i64, hidden: bool, sec: f64, win: bool, tally: &[Value], bseed: u32, spec: &Value) {
    use std::io::Write;
    let d = g.d;
    let board: Vec<Value> = g.board.v.iter().filter(|x| x.1.kind == Kind::Chess)
        .map(|(_, p)| json!([piece_name(d, p.kind, p.id), p.items.iter().map(|i| d.it(i.id).id.clone()).collect::<Vec<_>>()])).collect();
    let boss = if hidden { g.setup.hidden_boss_id.clone() } else { g.boss_id.clone() };
    // tally: the leader-pool damage per unit [name, dealt, hits, most hits at one time] (a loop shows as thousands at one time);
    // spec + bseed: the field as fought, to replay it (sim spec, e.g. the remake's createBattleFromSpec with a damage trace)
    let line = json!({ "seed": seed, "r": r, "hidden": hidden, "boss": boss, "sec": crate::teach::jn(crate::jsmath::fixed_num(sec, 2)), "win": win, "board": board,
        "tally": tally, "bseed": bseed, "spec": spec }).to_string() + "\n";
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) { let _ = f.write_all(line.as_bytes()); }
}

pub fn detail_on() -> bool {
    static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *C.get_or_init(|| std::env::var("SH_DETAIL").map(|v| v == "1").unwrap_or(false))
}
fn piece_name(d: &crate::data::Data, kind: Kind, id: u16) -> String {
    match kind { Kind::Chess => d.ch(id).id.clone(), Kind::Item => d.it(id).id.clone(), Kind::Token => d.token_ids.get(id as usize).cloned().unwrap_or_default() }
}
/// one action of the prep as [kind, the piece / slot it names …] (the names read before the action is applied)
fn act_detail(g: &Game, act: &Act) -> Option<Value> {
    let d = g.d;
    let pn = |u: u32| g.piece(u).map(|p| piece_name(d, p.kind, p.id));
    Some(match act {
        Act::End => return None,
        Act::Buy(i) => json!(["buy", g.shop.slots.get(*i).and_then(|s| s.as_ref()).map(|s| piece_name(d, s.kind, s.id))]),
        Act::Offer(i) => json!(["offer", g.offers.first().and_then(|o| o.slots.get(*i)).map(|s| piece_name(d, s.kind, s.id))]),
        Act::Sell(u) => json!(["sell", pn(*u)]),
        Act::Destroy(u) => json!(["destroy", pn(*u)]),
        Act::Field(u) => json!(["field", pn(*u)]),
        Act::Bench(u) => json!(["bench", pn(*u)]),
        // 4th: 1 when the item sits past the 5-slot equipment row (the overflow queue the real game does not let you equip from)
        Act::Equip(a, b) => json!(["equip", pn(*a), pn(*b), g.temp.iter().position(|p| p.as_ref().map(|q| q.uid) == Some(*a)).map(|i| if i >= crate::game::TEMP_SIZE { 1 } else { 0 }).unwrap_or(0)]),
        Act::Link(a, b) => json!(["link", pn(*a), pn(*b)]),
        a => json!([a.kind()]),
    })
}
/// a round as its fight starts (after the prep end): LP, funds, shop level, the board (operator, golden, row, column, facing,
/// items), the 整备区, the bonds (count, tier, layers; active or with layers) and the prep's actions
fn round_detail(g: &Game, r: i64, acts: Vec<Value>) -> Value {
    let d = g.d;
    let items = |p: &Piece| p.items.iter().map(|i| json!(d.it(i.id).id)).collect::<Vec<_>>();
    let board: Vec<Value> = g.board.v.iter().filter(|x| x.1.kind != Kind::Item).map(|(k, p)| {
        let golden = p.kind == Kind::Chess && d.ch(p.id).is_golden;
        json!([piece_name(d, p.kind, p.id), if golden { 1 } else { 0 }, k.0, k.1, p.dir.map(|x| x.as_str()), items(p)])
    }).collect();
    let hand: Vec<Value> = g.hand.iter().flatten().map(|p| {
        let golden = p.kind == Kind::Chess && d.ch(p.id).is_golden;
        json!([piece_name(d, p.kind, p.id), if golden { 1 } else { 0 }, items(p)])
    }).collect();
    let mut bonds = serde_json::Map::new();
    for (i, b) in g.bonds.iter().enumerate() {
        if let Some(s) = b { if s.active || (s.layers != 0.0 && !s.layers.is_nan()) { bonds.insert(d.bond(i as crate::data::BId).id.clone(), json!([crate::teach::jn(s.count), s.tier, crate::teach::jn(s.layers)])); } }
    }
    // the item row as the prep ends: [item, slot] (slot ≥ 5 = the overflow queue)
    let items: Vec<Value> = g.temp.iter().enumerate().filter_map(|(i, p)| p.as_ref().filter(|p| p.kind == Kind::Item).map(|p| json!([piece_name(d, p.kind, p.id), i]))).collect();
    let mut v = json!({ "r": r, "lp": crate::teach::jn(g.lp), "funds": crate::teach::jn(g.funds), "lvl": g.shop.level, "deploy": [g.deploy_count(), g.deploy_cap()],
            "board": board, "hand": hand, "items": items, "bonds": bonds, "acts": acts });
    // 2026-12-14 (for win rates per map and per enemy type): the map (round 1's record) and the round's enemy pick —
    // [type (factions.types: SPECIAL, FLY …), entry key (factions.entries), normal enemy, elite enemy, fly] — read only
    if let Some(o) = v.as_object_mut() {
        if r == 1 { o.insert("stage".into(), json!(g.stage_id)); }
        if let Some(Some(pk)) = g.setup.picks.get(r as usize) { o.insert("pick".into(), json!([pk.ty, pk.key, pk.normal, pk.elite, pk.fly])); }
    }
    v
}
/// the offers still pending as the prep ends, read before endPrep lapses them: their open slots, blocked (no room for any),
/// lapse (dropped at this prep's end)
fn offers_detail(g: &Game) -> Value {
    let d = g.d;
    Value::Array(g.offers.iter().map(|o| {
        let open: Vec<&crate::game::OfferSlot> = o.slots.iter().filter(|s| !s.sold).collect();
        json!({ "src": o.source, "tier": o.tier, "slots": open.iter().map(|s| piece_name(d, s.kind, s.id)).collect::<Vec<_>>(),
                "blocked": !open.is_empty() && open.iter().all(|s| g.hand_slot(s.kind).is_none()), "lapse": o.due <= g.preps_ended })
    }).collect())
}
fn active_layers(g: &Game) -> f64 { g.bonds.iter().flatten().filter(|s| s.active).map(|s| s.layers).sum() }

/// ECON_LAYOUT14=1 (with ECON_LINEUP14=1; real battles): real.st14 / real.st15, the leader fights' layouts (env_full has none)
fn layout14_on() -> bool {
    static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *C.get_or_init(|| std::env::var("ECON_LAYOUT14").map(|v| v == "1").unwrap_or(false))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CoreChoice { Off, Probe, Model }
/// SH_CORE_CHOICE: unset / 0 = group 0 (the bot default), probe = group 0 with both groups' values recorded, model = the net's pick
fn core_choice_cfg() -> CoreChoice {
    static C: std::sync::OnceLock<CoreChoice> = std::sync::OnceLock::new();
    *C.get_or_init(|| match std::env::var("SH_CORE_CHOICE").unwrap_or_default().trim() {
        "" | "0" | "off" => CoreChoice::Off, "probe" => CoreChoice::Probe, "model" | "1" => CoreChoice::Model,
        o => panic!("SH_CORE_CHOICE={}: expected off, probe or model", o),
    })
}
/// The net's value of the match with each core group kept, read where the match's first decision is read: the 选择自编 step
/// (round 0, its first tier; the value does not depend on the candidates). On copies; the game itself is untouched.
fn core_group_values<'d>(g: &Game<'d>, sh: &'d Shared, cfg: &Cfg, groups: &[Vec<crate::data::BId>; 2]) -> Option<[f32; 2]> {
    let an = sh.attn.as_ref()?;
    let tab = if cfg.diy { sh.diy? } else { return None };
    let d = g.d;
    let mut out = [0f32; 2];
    for pick in 0..2 {
        let mut gc = g.clone();
        let mut drawn = gc.disabled_bonds.clone(); drawn.extend(groups[1 - pick].iter().copied());
        drawn.sort_by(|a, b| crate::data::js_str_cmp(&d.bond(*a).id, &d.bond(*b).id));
        gc.banned_chess = crate::pool::banned_chess_for_bonds(d, &drawn, &gc.static_inactive_bonds);
        gc.pool = crate::pool::SharedPool::new(d, &gc.banned_chess);
        gc.disabled_bonds = drawn;
        gc.bond_choice = Some((groups.clone(), Some(pick)));
        gc.band_id = Some(cfg.band.clone());
        gc.lp = d.start_lp(&cfg.band) as f64;
        gc.phase = Phase::BattleCheck;
        let bst = crate::diy::BringSt { tier: crate::diy::DIY_TIERS[0], picks: vec![], used_owned: vec![], off: gc.diy_off(), tab };
        let cands = gc.diy_candidates(&sh.tabs, &bst);
        let ctx = gc.cctx(&sh.tabs);
        let tok = gc.tokens(&sh.tabs, &ctx, &St::default(), "diy", None, &cands);
        let mut w = crate::econ::attn::AttnWork::default();
        out[pick] = crate::econ::attn::forward_toks(an, &mut w, &tok, &cands).1;
    }
    Some(out)
}
/// SH_CORE_BAN_W: (bondId, weight) of the weighted core split, or None
fn core_ban_w_cfg() -> &'static Option<Vec<(String, f64)>> {
    static C: std::sync::OnceLock<Option<Vec<(String, f64)>>> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let v = std::env::var("SH_CORE_BAN_W").ok()?;
        let w: Vec<(String, f64)> = v.split(',').filter_map(|e| { let (b, x) = e.split_once(':')?; Some((b.trim().to_string(), x.trim().parse().ok()?)) }).collect();
        if w.is_empty() { panic!("SH_CORE_BAN_W={}: expected bondId:weight,…", v); }
        Some(w)
    })
}

/// SH_HC_BRANCH=<bossId>:<w>,…,*:<w> (training): the hidden cores each game also plays from the Hidden
/// Core round's start (the listed ones, and `*` = one of the others: the game's own when it drew one, else one from the seed's
/// hash), with their weights in the trunk's return (ppo_attn); (listed, weight of `*`) or None
/// SH_HC_BRANCH=random:N (2026-12-14; training uses random:2, the reward the mean of the two): N hidden cores per game — its own
/// and N − 1 others from the seed — each with weight 1 / N, no core weighted on its own
fn hc_branch_random() -> Option<usize> {
    static C: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    *C.get_or_init(|| { let v = std::env::var("SH_HC_BRANCH").ok()?; let n: usize = v.trim().strip_prefix("random:")?.trim().parse().ok()?; assert!(n >= 1, "SH_HC_BRANCH=random:N needs N ≥ 1"); Some(n) })
}
fn hc_branch_cfg() -> &'static Option<(Vec<(String, f64)>, f64)> {
    static C: std::sync::OnceLock<Option<(Vec<(String, f64)>, f64)>> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let v = std::env::var("SH_HC_BRANCH").ok()?;
        if hc_branch_random().is_some() { return Some((vec![], 1.0)); }
        let mut listed = vec![]; let mut other = 0.0;
        for e in v.split(',') {
            let (b, x) = e.split_once(':').unwrap_or_else(|| panic!("SH_HC_BRANCH={}: expected bossId:weight,…,*:weight", v));
            let x: f64 = x.trim().parse().unwrap_or_else(|_| panic!("SH_HC_BRANCH={}: bad weight {}", v, x));
            if b.trim() == "*" { other = x; } else { listed.push((b.trim().to_string(), x)); }
        }
        let tot: f64 = listed.iter().map(|x| x.1).sum::<f64>() + other;
        if (tot - 1.0).abs() > 1e-6 { panic!("SH_HC_BRANCH={}: the weights sum to {}, not 1", v, tot); }
        Some((listed, other))
    })
}

/// SH_BAN_W: (bondId, weight) of the weighted non-core ban draw, or None
fn ban_w_cfg() -> &'static Option<Vec<(String, f64)>> {
    static C: std::sync::OnceLock<Option<Vec<(String, f64)>>> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let v = std::env::var("SH_BAN_W").ok()?;
        let w: Vec<(String, f64)> = v.split(',').filter_map(|e| { let (b, x) = e.split_once(':')?; Some((b.trim().to_string(), x.trim().parse().ok()?)) }).collect();
        if w.is_empty() { panic!("SH_BAN_W={}: expected bondId:weight,…", v); }
        Some(w)
    })
}

/// SH_CORE_GROUP: the preferred cores, in order (empty: unset)
fn core_group_pref() -> &'static Vec<String> {
    static C: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    C.get_or_init(|| std::env::var("SH_CORE_GROUP").map(|v| v.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()).unwrap_or_default())
}

/// SH_CORE_BIAS=<bondId>:<bias> (diagnostic, ceiling test U3): (bond index, bias) or None
fn core_bias(g: &Game) -> Option<(crate::data::BId, f32)> {
    static CFG: std::sync::OnceLock<Option<(String, f32)>> = std::sync::OnceLock::new();
    let c = CFG.get_or_init(|| std::env::var("SH_CORE_BIAS").ok().and_then(|v| { let (b, x) = v.split_once(':')?; Some((b.trim().to_string(), x.trim().parse().ok()?)) }));
    let (b, x) = c.as_ref()?;
    Some((g.d.bid(b)?, *x))
}

/// ECON_DYNBAN=<p> + ECON_DYNBAN_FILE=<json {bondId: weight}> or None.
/// `"_all": 1` in the file bans every listed bond (weight > 0) in a drawn game instead of 1–2 of them (forced-ban slices)
fn dyn_ban_all() -> bool {
    static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *C.get_or_init(|| std::env::var("ECON_DYNBAN_FILE").ok().and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v.get("_all").and_then(|x| x.as_f64())).map(|x| x > 0.0).unwrap_or(false))
}
fn dyn_ban_cfg() -> &'static Option<(f64, Vec<(String, f64)>)> {
    static C: std::sync::OnceLock<Option<(f64, Vec<(String, f64)>)>> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let p: f64 = std::env::var("ECON_DYNBAN").ok()?.trim().parse().ok()?;
        if !(p > 0.0) { return None; }
        let f = std::env::var("ECON_DYNBAN_FILE").ok()?;
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&f).unwrap_or_else(|e| panic!("ECON_DYNBAN_FILE {}: {}", f, e))).unwrap_or_else(|e| panic!("ECON_DYNBAN_FILE {}: {}", f, e));
        let mut w: Vec<(String, f64)> = v.as_object().map(|o| o.iter().filter(|(k, _)| !k.starts_with('_')).filter_map(|(k, x)| x.as_f64().map(|x| (k.clone(), x))).collect()).unwrap_or_default();
        let p = v.get("_p").and_then(|x| x.as_f64()).unwrap_or(p);
        w.sort_by(|a, b| a.0.cmp(&b.0));
        Some((p, w))
    })
}
