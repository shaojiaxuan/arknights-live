//! server/sim/units.js (Unit, stat aggregation) + server/sim/buffs.js (Buff, makeBuff, aggregateMods, mod / flag keys).
use super::defs::{EnemyDef, Grid, OpDef};
use super::detmath::powi;
use serde_json::{Map, Value};
use std::cell::RefCell;
use std::rc::Rc;

pub type UId = usize;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side { Ally, Enemy }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind { Op, Token, Enemy, Device }

pub const ASPD_MIN: f64 = 20.0;
pub const ASPD_MAX: f64 = 600.0;

// ---------------------------------------------------------------------------------------------------------------
// flags (buffs.js FLAG_KEYS + `taunt` as a flag)
pub const FLAG_KEYS: [&str; 41] = [
    "stun", "freeze", "sleep", "silence", "disarm", "stealth", "invulnerable", "unblockable", "levitate", "fear",
    "cold", "reveal", "bind", "noHeal", "untargetable", "blockFly", "noMove", "noSp", "burstLock", "hidden",
    "noBlock", "tremble", "hitCount", "hitCountArts", "attract", "float", "noDisplace", "isolated", "camou", "liftoff",
    "selfBound", "healFree", "stealthOff", "groundbind", "taunt", "palsy", "resist", "noNewBlock", "undying", "exile", "nightmare",
];
/// the bit of a flag (FLAG_KEYS order); inlined so a constant name folds to a constant
#[inline(always)]
pub fn flag_bit(k: &str) -> u64 {
    1u64 << match k { "stun" => 0, "freeze" => 1, "sleep" => 2, "silence" => 3, "disarm" => 4, "stealth" => 5, "invulnerable" => 6, "unblockable" => 7, "levitate" => 8, "fear" => 9, "cold" => 10, "reveal" => 11, "bind" => 12, "noHeal" => 13, "untargetable" => 14, "blockFly" => 15, "noMove" => 16, "noSp" => 17, "burstLock" => 18, "hidden" => 19, "noBlock" => 20, "tremble" => 21, "hitCount" => 22, "hitCountArts" => 23, "attract" => 24, "float" => 25, "noDisplace" => 26, "isolated" => 27, "camou" => 28, "liftoff" => 29, "selfBound" => 30, "healFree" => 31, "stealthOff" => 32, "groundbind" => 33, "taunt" => 34, "palsy" => 35, "resist" => 36, "noNewBlock" => 37, "undying" => 38, "exile" => 39, "nightmare" => 40, _ => panic!("unknown buff flag {}", k) }
}
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Flags(pub u64);
impl Flags {
    pub fn of(keys: &[&str]) -> Flags { Flags(keys.iter().fold(0, |a, k| a | flag_bit(k))) }
    #[inline(always)]
    pub fn has(&self, k: &str) -> bool { self.0 & flag_bit(k) != 0 }
    pub fn set(&mut self, k: &str, on: bool) { if on { self.0 |= flag_bit(k) } else { self.0 &= !flag_bit(k) } }
    pub fn is_empty(&self) -> bool { self.0 == 0 }
}

// ---------------------------------------------------------------------------------------------------------------
// buffs
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refresh { Replace, Extend, Stack, Independent, Keep }
impl Refresh { pub fn parse(s: &str) -> Refresh { match s { "extend" => Refresh::Extend, "stack" => Refresh::Stack, "independent" => Refresh::Independent, "keep" => Refresh::Keep, _ => Refresh::Replace } } }

/// a buff callback: (battle, unit, buff, dt)
pub type BuffFn = Rc<dyn Fn(&mut super::Battle, UId, &BuffRef, f64)>;
/// a buff's injury(event) callback (伤判效果)
pub type InjuryFn = Rc<dyn Fn(&mut super::Battle, &mut super::attack::InjuryEvent)>;
/// a buff's observeInjury(event) callback (sees every instance after its own injury step, cancelled ones included)
pub type ObserveFn = Rc<dyn Fn(&mut super::Battle, &super::attack::ObserveEvent)>;
pub type BuffRef = Rc<RefCell<Buff>>;
/// mods: (key, value) in insertion order (JS object of numbers)
pub type Mods = Vec<(String, f64)>;

pub struct Buff {
    pub key: String, pub source: Option<UId>, pub duration: f64, pub time_left: f64, pub stacks: f64, pub max_stacks: f64,
    pub refresh: Refresh, pub mods: Option<Mods>, pub flags: Option<Flags>, pub on_tick: Option<BuffFn>, pub interval: f64, pub acc: f64,
    /// firstTick (buffs.js, 12-20 dev): battle time of an interval buff's first onTick (None: one interval after the add)
    pub first_at: Option<f64>,
    pub on_expire: Option<BuffFn>, pub on_remove: Option<BuffFn>, pub injury_fn: Option<InjuryFn>, pub observe_fn: Option<ObserveFn>,
    pub injury: Option<Value>, pub observe_injury: Option<Value>, pub damage_reduction: Option<Value>, pub reduction_group: Option<String>,
    pub tags: Vec<String>, pub shield: f64, pub shield_hits: f64, pub keep_empty_shield: bool, pub injury_priority: f64,
    pub shield_type: Option<Value>, pub persist: bool, pub status: Option<String>, pub visible: bool, pub data: Map<String, Value>, pub seq: u64,
}
/// a buff descriptor (the object content passes to addBuff)
#[derive(Clone, Default)]
pub struct BuffSpec {
    pub key: String, pub source: Option<UId>, pub duration: Option<f64>, pub stacks: Option<f64>, pub max_stacks: Option<f64>,
    pub refresh: Option<Refresh>, pub mods: Option<Mods>, pub flags: Option<Flags>, pub on_tick: Option<BuffFn>, pub interval: f64,
    pub on_expire: Option<BuffFn>, pub on_remove: Option<BuffFn>, pub injury_fn: Option<InjuryFn>, pub injury: Option<Value>, pub observe_injury: Option<Value>,
    pub observe_fn: Option<ObserveFn>,
    pub damage_reduction: Option<Value>, pub reduction_group: Option<String>, pub tags: Vec<String>, pub shield: Option<f64>,
    pub shield_hits: f64, pub keep_empty_shield: bool, pub injury_priority: f64, pub shield_type: Option<Value>, pub persist: bool,
    pub status: Option<String>, pub visible: bool, pub data: Map<String, Value>, pub allow_dead: bool,
    /// firstTick (s from the add to an interval buff's first onTick)
    pub first_tick: Option<f64>,
}
impl BuffSpec {
    pub fn new(key: &str) -> BuffSpec { BuffSpec { key: key.to_string(), ..Default::default() } }
}
/// makeBuff(b)
pub fn make_buff(b: &BuffSpec, seq: u64) -> Buff {
    let dur = b.duration.unwrap_or(f64::INFINITY);
    let dur = if dur.is_finite() || dur == f64::INFINITY { dur } else { f64::INFINITY };
    let shield = b.shield.or_else(|| b.mods.as_ref().and_then(|m| m.iter().find(|x| x.0 == "shield").map(|x| x.1))).unwrap_or(0.0);
    Buff {
        key: b.key.clone(), source: b.source, duration: dur, time_left: dur, stacks: b.stacks.unwrap_or(1.0).max(1.0), max_stacks: b.max_stacks.unwrap_or(1.0).max(1.0),
        refresh: b.refresh.unwrap_or(Refresh::Replace), mods: b.mods.clone(), flags: b.flags, on_tick: b.on_tick.clone(), interval: b.interval, acc: 0.0, first_at: None,
        on_expire: b.on_expire.clone(), on_remove: b.on_remove.clone(), injury_fn: b.injury_fn.clone(), observe_fn: b.observe_fn.clone(), injury: b.injury.clone(), observe_injury: b.observe_injury.clone(),
        damage_reduction: b.damage_reduction.clone(), reduction_group: b.reduction_group.clone(), tags: b.tags.clone(), shield, shield_hits: b.shield_hits,
        keep_empty_shield: b.keep_empty_shield, injury_priority: if b.injury_priority.is_finite() { b.injury_priority } else { 0.0 },
        shield_type: b.shield_type.clone(), persist: b.persist, status: b.status.clone(), visible: b.visible, data: b.data.clone(), seq,
    }
}

/// aggregateMods(buffs)
/// the summed / multiplied buff mods. Only the keys a reader asks for exist (recalc, and the two kits that re-aggregate
/// a subset); a key no reader names is skipped. Per key the sum / product runs in buff order, as JS does.
pub struct Agg { pub add: [f64; 28], pub mul: [f64; 22], pub flags: Flags, pub shield: f64, pub perm_range_extend: f64 }
#[inline(always)]
fn add_idx(k: &str) -> Option<usize> {
    match k {
        "hpFlat" => Some(0),
        "hpPct" => Some(1),
        "atkFlat" => Some(2),
        "atkPct" => Some(3),
        "atkFinal" => Some(4),
        "defFlat" => Some(5),
        "defPct" => Some(6),
        "resFlat" => Some(7),
        "aspd" => Some(8),
        "batPct" => Some(9),
        "taunt" => Some(10),
        "blockCnt" => Some(11),
        "moveFlat" => Some(12),
        "rangeExtend" => Some(13),
        "blockRadiusScale" => Some(14),
        "massFlat" => Some(15),
        "maxTargets" => Some(16),
        "dodgePhys" => Some(17),
        "dodgeArts" => Some(18),
        "defIgnoreFlat" => Some(19),
        "defIgnorePct" => Some(20),
        "resIgnoreFlat" => Some(21),
        "resIgnorePct" => Some(22),
        "artsAttackAddition" => Some(23),
        "spRecoveryFlat" => Some(24),
        "spCostFlat" => Some(25),
        "hpRegen" => Some(26),
        "hpRegenRatio" => Some(27),
        _ => None,
    }
}
#[inline(always)]
fn mul_idx(k: &str) -> Option<usize> {
    match k {
        "hpMul" => Some(0),
        "atkMul" => Some(1),
        "defMul" => Some(2),
        "resMul" => Some(3),
        "moveMul" => Some(4),
        "dmgDealtMul" => Some(5),
        "physDealtMul" => Some(6),
        "artsDealtMul" => Some(7),
        "dmgTakenMul" => Some(8),
        "physTakenMul" => Some(9),
        "artsTakenMul" => Some(10),
        "trueTakenMul" => Some(11),
        "elemTakenMul" => Some(12),
        "elementalTakenMul" => Some(13),
        "healingDealtMul" => Some(14),
        "healingTakenMul" => Some(15),
        "atkScaleMul" => Some(16),
        "spRecoveryMul" => Some(17),
        "redeployMul" => Some(18),
        "costMul" => Some(19),
        // SH_DEV_FIXES=tumor (upstream dcdda806, buffs.js MUL_KEYS): only 畸变恶性瘤's slow carries it — with none, ΠaspdMul = 1
        "aspdMul" => Some(20),
        "hpRegenMul" => Some(21),
        _ => None,
    }
}
impl Agg {
    #[inline(always)] pub fn a(&self, k: &str) -> f64 { match add_idx(k) { Some(i) => self.add[i], None => panic!("Agg::a: unknown mod key {}", k) } }
    #[inline(always)] pub fn m(&self, k: &str) -> f64 { match mul_idx(k) { Some(i) => self.mul[i], None => panic!("Agg::m: unknown mod key {}", k) } }
}
pub fn aggregate_mods(buffs: &[BuffRef]) -> Agg {
    let mut add = [0.0f64; 28]; let mut mul = [1.0f64; 22];
    let mut flags = Flags::default(); let mut shield = 0.0; let mut perm = 0.0;
    // dodge: (n, p, miss)
    let mut dodge: [Option<(f64, f64, f64)>; 2] = [None, None];
    for b in buffs {
        let b = b.borrow();
        let st = b.stacks;
        if let Some(m) = &b.mods {
            for (k, v) in m {
                let v = *v;
                if !v.is_finite() || k == "shield" { continue; }
                if k.ends_with("Mul") { if let Some(i) = mul_idx(k) { let f = if st == 1.0 { v } else { powi(v, st) }; mul[i] *= f; } }
                else if (k == "dodgePhys" || k == "dodgeArts") && v > 0.0 {
                    let i = if k == "dodgePhys" { 0 } else { 1 };
                    let p = v.min(1.0);
                    match &mut dodge[i] { None => dodge[i] = Some((st, p, powi(1.0 - p, st))), Some(d) => { d.0 += st; d.2 *= powi(1.0 - p, st); } }
                } else {
                    let add_v = v * st;
                    if let Some(i) = add_idx(k) { add[i] += add_v; }
                    if k == "rangeExtend" && b.persist && b.duration == f64::INFINITY { perm += v * st; }
                }
            }
        }
        if let Some(f) = b.flags { flags.0 |= f.0; }
        if b.shield > 0.0 { shield += b.shield; }
    }
    for (i, k) in ["dodgePhys", "dodgeArts"].iter().enumerate() {
        if let Some(d) = dodge[i] { let v = if d.0 == 1.0 { d.1 } else { 1.0 - d.2 }; add[add_idx(k).unwrap()] += v; }
    }
    Agg { add, mul, flags, shield, perm_range_extend: perm }
}

// ---------------------------------------------------------------------------------------------------------------
// units
#[derive(Clone, Copy, Default, Debug)]
pub struct Base {
    pub max_hp: f64, pub atk: f64, pub def: f64, pub res: f64, pub aspd: f64, pub bat: f64, pub block_cnt: f64, pub move_speed: f64,
    pub sp_recovery: f64, pub taunt_level: f64, pub mass_level: f64, pub hp_recovery_per_sec: f64, pub cost: f64, pub respawn_time: f64, pub range_radius: f64,
}
impl Base {
    pub fn default_js() -> Base { Base { max_hp: 1.0, aspd: 100.0, bat: 1.0, sp_recovery: 1.0, ..Default::default() } }
}

/// the aggregated stats (units.js `_recalc`)
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub max_hp: f64, pub atk: f64, pub def: f64, pub res: f64, pub aspd: f64, pub bat: f64, pub interval: f64, pub interval_exact: f64, pub block_cnt: f64,
    pub move_speed: f64, pub range_extend: f64, pub block_radius_scale: f64, pub base_range_extend: f64, pub mass_level: f64,
    pub max_targets: f64, pub taunt: f64, pub dodge_phys: f64, pub dodge_arts: f64, pub def_ignore_flat: f64, pub def_ignore_pct: f64,
    pub res_ignore_flat: f64, pub res_ignore_pct: f64, pub dmg_dealt_mul: f64, pub phys_dealt_mul: f64, pub arts_dealt_mul: f64,
    pub dmg_taken_mul: f64, pub phys_taken_mul: f64, pub arts_attack_addition: f64, pub arts_taken_mul: f64, pub true_taken_mul: f64,
    pub elem_taken_mul: f64, pub elemental_taken_mul: f64, pub healing_dealt_mul: f64, pub healing_taken_mul: f64, pub atk_scale_mul: f64,
    pub sp_recovery: f64, pub sp_cost_flat: f64, pub redeploy_mul: f64, pub cost_mul: f64, pub hp_regen: f64, pub shield: f64, pub flags: Flags,
    /// version counter (the JS stats object identity: Unit.isFlying's cache)
    pub ver: u64,
}

fn clamp(v: f64, a: f64, b: f64) -> f64 { if v < a { a } else if v > b { b } else { v } }
fn fin(v: f64, d: f64) -> f64 { if v.is_finite() { v } else { d } }
fn jsround(x: f64) -> f64 { crate::jsmath::round(x) }

#[derive(Clone)]
pub enum Def { Op(Rc<OpDef>), Enemy(Rc<EnemyDef>), Device(Rc<Value>) }
impl Def {
    pub fn op(&self) -> &OpDef { match self { Def::Op(d) => d, _ => panic!("not an operator def") } }
    pub fn enemy(&self) -> &EnemyDef { match self { Def::Enemy(d) => d, _ => panic!("not an enemy def") } }
    /// the shared enemy def (a pointer copy — `enemy().clone()` deep-copies the def and its raw JSON)
    pub fn enemy_rc(&self) -> Rc<EnemyDef> { match self { Def::Enemy(d) => d.clone(), _ => panic!("not an enemy def") } }
    /// the shared operator / token def (a pointer copy)
    pub fn op_rc(&self) -> Rc<OpDef> { match self { Def::Op(d) => d.clone(), _ => panic!("not an operator def") } }
    pub fn immune_has(&self, k: &str) -> bool { match self { Def::Op(d) => d.immune.iter().any(|x| x == k), Def::Enemy(d) => d.immune.iter().any(|x| x == k), Def::Device(v) => v.get("immune").and_then(|x| x.as_array()).map(|a| a.iter().any(|x| x.as_str() == Some(k))).unwrap_or(false) } }
}

pub struct Unit {
    pub id: u32, pub side: Side, pub kind: Kind, pub def: Def, pub def_id: String, pub name: String, pub owner_id: Option<String>,
    pub uid: Option<i64>, pub skin: Value, pub owner_unit: Option<UId>, pub x: f64, pub y: f64, pub tile_r: i32, pub tile_c: i32,
    pub home_r: i32, pub home_c: i32, pub body: Option<(i32, i32)>, pub dir: crate::game::Dir, pub base: Base, pub buffs: Vec<BuffRef>,
    pub dirty: bool, pub stats: Option<Stats>, pub stats_ver: u64, pub fly_cache: Option<(u64, String, bool)>,
    pub hp: f64, pub alive: bool, pub deployed: bool, pub removed: bool, pub blocking: Vec<UId>, pub blocked_by: Option<UId>, pub eb_multi: bool,
    pub motion: String, pub atk_cd: f64, pub last_attack_at: f64, pub last_hit_at: f64, pub deployed_at: f64, pub death_at: f64, pub respawn_at: f64,
    pub deploy_seq: u64, pub aggro_seq: i64, pub spawn_seq: u64, pub elem: [f64; 6], pub burst_pending: Option<Value>, pub tags: Vec<String>,
    /// mem.lethaniaPursuit (only ever set to true), mirrored for the per-tick blocking scan
    pub leth_pursuit: bool,
    pub mem: super::mem::Mem, pub countdown: Option<(f64, f64)>, pub down_at_home: bool, pub ustats: UStats,
    pub hidden: bool, pub moving: bool, pub form: Option<String>, pub anim: f64, pub persist_redeploy_mul: f64, pub persist_free_redeploys: f64,
    pub is_boss: bool, pub in_total: bool, pub boss_pool: bool, pub cultivate: Option<i64>, pub cult_mul: Option<(f64, f64, f64)>,
    pub rate_dirty: bool, pub rate_sent: Option<f64>, pub range_grid: Grid,
    pub range_keys: Vec<i32>, pub base_range_keys: Option<Vec<i32>>, pub range_extend_seen: Option<(f64, f64)>,
    /// effectiveProfile memo: (base profile, skill spec, result) — both inputs are immutable once shared (held here so
    /// their addresses cannot be reused while the memo lives)
    pub eff_cache: std::cell::RefCell<Option<(Rc<super::professions::Profile>, Rc<super::skills::SkillSpec>, Rc<super::professions::Profile>)>>,
    // allies
    pub player: Option<usize>, pub items: Vec<String>, pub item_progress: Value, pub carry: Value, pub defer_deploy: bool, pub removing: bool,
    pub remove_reason: Option<String>, pub ground: bool, pub regen_acc: f64, pub prof_installed: bool,
    pub kit: Option<Rc<super::content::Kit>>, pub profile: Option<Rc<super::professions::Profile>>, pub skill: Option<Box<super::skills::SkillRuntime>>,
    // enemies
    pub block_weight: f64, pub hit_area: Option<super::body::HitArea>, pub lpr: f64, pub mods: Value, pub tag: Option<String>, pub bounty: Value,
    pub source_player_id: Option<String>, pub spawn_x: f64, pub spawn_y: f64, pub pause_until: f64, pub atk_stand_until: f64,
    pub unbalance_until: f64, pub atk_stand_cut_at: f64, pub swing: bool, pub swing_targets: Option<Vec<UId>>,
    /// an operator's / summon's swing under way (12-20 dev ai.js u.swing object; enemies keep `swing`) and the tick its attack
    /// countdown last ran (u._cdTick, restartAttackCycle)
    pub aswing: Option<Box<super::ai::AllySwing>>, pub cd_tick: u64, pub eprofile: EnemyProfile, pub route: super::ai::RouteState,
    pub counted: bool, pub unite_runtime: bool, pub unite_token: bool,
    /// unit.trait.funnelTarget / funnelScale (驭械术师 drone ramp)
    pub funnel_target: Option<u32>, pub funnel_scale: Option<f64>, /// trait.reinforcement (战术家 援军)
    pub reinforcement: Option<UId>,
    /// trait.boomerangsOut (回环射手)
    pub boomerangs_out: f64, pub trait_ammo: Option<f64>, pub trait_reload_acc: f64,
    /// e.mem.fearMove (fear.js)
    pub fear_move: Option<Box<super::fear::FearMove>>,
    /// unit.trait.stored (秘术师 energies)
    pub trait_stored: f64,
    /// 莱塔尼亚 pursuer state (bonds/lethania.js mem.lethania*)
    pub leth: Option<super::content::lethania::LethState>,
    /// unit.trait.funnelMap: (target id, scale, time) in insertion order
    pub funnel_map: Option<Vec<(u32, f64, f64)>>,
}
#[derive(Clone, Copy, Default, Debug)]
pub struct UStats { pub dmg: f64, pub kills: f64, pub heal: f64, pub taken: f64, pub attacks: f64 }
#[derive(Clone, Debug, Default)]
pub struct EnemyProfile { pub no_attack: bool, pub max_targets: f64, pub atk_scale: f64, pub dmg_type: Option<String>, pub block_free: bool }

impl Unit {
    pub fn new(id: u32, side: Side, kind: Kind, def: Def, def_id: String, name: String, x: f64, y: f64, base: Base) -> Unit {
        let tile_r = jsround(y) as i32; let tile_c = jsround(x) as i32;
        Unit {
            id, side, kind, def, def_id, name, owner_id: None, uid: None, skin: Value::Null, owner_unit: None, x, y, tile_r, tile_c,
            home_r: tile_r, home_c: tile_c, body: None, dir: crate::game::Dir::Right, base, buffs: vec![], dirty: true, stats: None, stats_ver: 0, fly_cache: None,
            hp: base.max_hp, alive: true, deployed: false, removed: false, blocking: vec![], blocked_by: None, eb_multi: false,
            motion: "GROUND".into(), atk_cd: 0.0, last_attack_at: f64::NEG_INFINITY, last_hit_at: f64::NEG_INFINITY, deployed_at: f64::NEG_INFINITY,
            death_at: f64::NEG_INFINITY, respawn_at: f64::INFINITY, deploy_seq: 0, aggro_seq: 0, spawn_seq: 0, elem: [0.0; 6], burst_pending: None,
            tags: vec![], leth_pursuit: false, mem: super::mem::Mem::new(), countdown: None, down_at_home: false, ustats: UStats::default(), hidden: false, moving: false, form: None,
            anim: 0.0, persist_redeploy_mul: 1.0, persist_free_redeploys: 0.0, is_boss: false, in_total: false, boss_pool: false, cultivate: None,
            cult_mul: None, rate_dirty: false, rate_sent: None, range_grid: vec![], range_keys: vec![], base_range_keys: None, range_extend_seen: None, eff_cache: Default::default(), player: None, items: vec![], item_progress: Value::Null,
            carry: Value::Null, defer_deploy: false, removing: false, remove_reason: None, ground: false, regen_acc: 0.0, prof_installed: false,
            kit: None, profile: None, skill: None, block_weight: 1.0, hit_area: None, lpr: 1.0, mods: Value::Null, tag: None, bounty: Value::Null,
            source_player_id: None, spawn_x: x, spawn_y: y, pause_until: f64::NEG_INFINITY, atk_stand_until: f64::NEG_INFINITY,
            unbalance_until: f64::NEG_INFINITY, atk_stand_cut_at: f64::NEG_INFINITY, swing: false, swing_targets: None, aswing: None, cd_tick: u64::MAX, eprofile: EnemyProfile::default(),
            route: super::ai::RouteState::default(), counted: false, unite_runtime: false, unite_token: false, funnel_target: None, funnel_scale: None, reinforcement: None, boomerangs_out: 0.0, trait_ammo: None, trait_reload_acc: 0.0, fear_move: None, trait_stored: 0.0, leth: None, funnel_map: None,
        }
    }
    pub fn mark_dirty(&mut self) { self.dirty = true; }
    /// `u.s` (lazy aggregation; may rescale hp when maxHp changed)
    pub fn s(&mut self) -> &Stats {
        if self.dirty { self.recalc(); }
        self.stats.as_ref().unwrap()
    }
    pub fn recalc(&mut self) {
        /// units.js frameInterval(seconds): whole frames, half up, at least one
        fn frame_interval(sec: f64) -> f64 { crate::jsmath::max(1.0, (sec / super::TICK + 0.5 + 1e-7).floor()) * super::TICK }
        let prev_max = self.stats.as_ref().map(|s| s.max_hp).unwrap_or(self.base.max_hp);
        let ag = aggregate_mods(&self.buffs);
        let a = |k: &str| ag.a(k); let m = |k: &str| ag.m(k);
        let b = self.base;
        let (cm_atk, cm_def, cm_hp) = self.cult_mul.unwrap_or((1.0, 1.0, 1.0));
        let b_hp = if fin(b.max_hp, 1.0) > 0.0 { fin(b.max_hp, 1.0) } else { 1.0 };
        let max_hp = crate::jsmath::max(1.0, fin((b_hp + a("hpFlat")) * crate::jsmath::max(0.0, 1.0 + a("hpPct")) * m("hpMul") * cm_hp, b_hp));
        let atk = crate::jsmath::max(0.0, fin(((b.atk + a("atkFlat")) * crate::jsmath::max(0.0, 1.0 + a("atkPct")) + a("atkFinal")) * m("atkMul") * cm_atk, fin(b.atk, 0.0)));
        let def = crate::jsmath::max(0.0, fin((b.def + a("defFlat")) * crate::jsmath::max(0.0, 1.0 + a("defPct")) * m("defMul") * cm_def, fin(b.def, 0.0)));
        let res = clamp(fin((b.res + a("resFlat")) * m("resMul"), fin(b.res, 0.0)), 0.0, 100.0);
        // aspd = clamp((base + Σaspd) × ΠaspdMul, 20, 600) (upstream dcdda806 units.js; the formula note of cb54c00b): ΠaspdMul is 1
        // unless a buff carries aspdMul (SH_DEV_FIXES=tumor's slow only), and x × 1 is x bit for bit — 0.4.1's clamp(base + Σaspd)
        let aspd = clamp(fin((b.aspd + a("aspd")) * m("aspdMul"), 100.0), ASPD_MIN, ASPD_MAX);
        let b_bat = if fin(b.bat, 1.0) > 0.0 { fin(b.bat, 1.0) } else { 1.0 };
        let bat = fin(b_bat * crate::jsmath::max(0.1, 1.0 + a("batPct")), b_bat);
        let speed = fin((b.move_speed + a("moveFlat")) * m("moveMul"), fin(b.move_speed, 0.0));
        let msf = self.mem.get("moveSpeedFloor").and_then(|x| x.as_f64()).unwrap_or_else(|| {
            if self.side == Side::Enemy && speed > 0.0 && crate::realfix::on(crate::realfix::SPEEDFLOOR) { 0.1 } else { 0.0 }
        });
        let mut flags = ag.flags;
        let taunt = (if b.taunt_level.is_finite() { b.taunt_level } else { 0.0 }) + a("taunt") + if flags.has("taunt") { 1.0 } else { 0.0 };
        let stun = flags.has("stun") || flags.has("freeze") || flags.has("sleep") || flags.has("levitate") || flags.has("exile") || flags.has("nightmare");
        flags.set("stun", stun);
        self.stats_ver += 1;
        let s = Stats {
            max_hp, atk, def, res, aspd, bat,
            // rounded to whole frames (units.js frameInterval, §37.521); the exact stat is intervalExact
            interval: frame_interval(if crate::realfix::on(crate::realfix::FPINTERVAL) { super::fixed::interval(bat, aspd).unwrap_or_else(|| (bat * 100.0) / aspd) } else { (bat * 100.0) / aspd }),
            interval_exact: (bat * 100.0) / aspd,
            block_cnt: crate::jsmath::max(0.0, fin(jsround(b.block_cnt + a("blockCnt")), 0.0)),
            move_speed: crate::jsmath::max(msf, speed),
            range_extend: crate::jsmath::max(0.0, jsround(a("rangeExtend"))),
            block_radius_scale: crate::jsmath::max(0.0, fin(a("blockRadiusScale"), 0.0)),
            base_range_extend: crate::jsmath::max(0.0, fin(jsround(ag.perm_range_extend), 0.0)),
            mass_level: crate::jsmath::max(0.0, fin(fin(b.mass_level, 0.0) + a("massFlat"), 0.0)),
            max_targets: a("maxTargets"), taunt,
            dodge_phys: clamp(a("dodgePhys"), 0.0, 1.0), dodge_arts: clamp(a("dodgeArts"), 0.0, 1.0),
            def_ignore_flat: a("defIgnoreFlat"), def_ignore_pct: clamp(a("defIgnorePct"), 0.0, 1.0),
            res_ignore_flat: a("resIgnoreFlat"), res_ignore_pct: clamp(a("resIgnorePct"), 0.0, 1.0),
            dmg_dealt_mul: m("dmgDealtMul"), phys_dealt_mul: m("physDealtMul"), arts_dealt_mul: m("artsDealtMul"), dmg_taken_mul: m("dmgTakenMul"),
            phys_taken_mul: m("physTakenMul"), arts_attack_addition: a("artsAttackAddition"), arts_taken_mul: m("artsTakenMul"),
            true_taken_mul: m("trueTakenMul"), elem_taken_mul: m("elemTakenMul"), elemental_taken_mul: m("elementalTakenMul"),
            healing_dealt_mul: m("healingDealtMul"), healing_taken_mul: m("healingTakenMul"), atk_scale_mul: m("atkScaleMul"),
            sp_recovery: crate::jsmath::max(0.0, fin((b.sp_recovery + a("spRecoveryFlat")) * m("spRecoveryMul"), 0.0)),
            sp_cost_flat: a("spCostFlat"), redeploy_mul: m("redeployMul"), cost_mul: m("costMul"),
            hp_regen: fin((b.hp_recovery_per_sec + a("hpRegen") + a("hpRegenRatio") * max_hp) * m("hpRegenMul"), 0.0),
            shield: ag.shield, flags, ver: self.stats_ver,
        };
        if self.stats.as_ref().map(|o| (o.interval - s.interval).abs() > 1e-9).unwrap_or(true) { self.rate_dirty = true; }
        self.stats = Some(s);
        self.fly_cache = None;
        self.dirty = false;
        if self.alive && prev_max > 0.0 && (prev_max - max_hp).abs() > 1e-9 {
            self.hp = clamp(fin(self.hp * (max_hp / prev_max), max_hp), 0.0, max_hp);
        }
    }
    /// Unit.isFlying
    pub fn is_flying(&mut self) -> bool {
        if self.side != Side::Enemy { return self.motion == "FLY"; }
        let (ver, f) = { let s = self.s(); (s.ver, s.flags) };
        if let Some((v, m, r)) = &self.fly_cache { if *v == ver && *m == self.motion { return *r; } }
        let v = if f.has("levitate") { true } else if f.has("groundbind") { false } else { self.motion == "FLY" || f.has("float") };
        self.fly_cache = Some((ver, self.motion.clone(), v));
        v
    }
    pub fn has_flag(&mut self, k: &str) -> bool { self.s().flags.has(k) }
    pub fn can_act(&mut self) -> bool { self.alive && self.deployed && !self.hidden && !self.s().flags.has("stun") }
    pub fn hp_ratio(&mut self) -> f64 { let mh = self.s().max_hp; if mh > 0.0 { self.hp / mh } else { 0.0 } }
    pub fn find_buff(&self, key: &str) -> Option<BuffRef> { self.buffs.iter().find(|b| b.borrow().key == key).cloned() }
    pub fn has_buff(&self, key: &str) -> bool { self.buffs.iter().any(|b| b.borrow().key == key) }
    pub fn is_enemy_entity(&self) -> bool { self.kind == Kind::Enemy || self.def_id.starts_with("enemy_") }
    pub fn weight(&mut self) -> f64 { self.s().mass_level }
    pub fn facing(&self) -> f64 { if self.dir == crate::game::Dir::Left { -1.0 } else { 1.0 } }
}
