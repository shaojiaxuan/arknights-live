//! server/sim/skills.js: SkillSpec (a kit's skill description) and SkillRuntime (SP, charges, trigger rules, kinds).
//! The runtime's data lives on the unit (`Unit.skill`); its methods are Battle methods taking the unit.
use super::content::ProfileOv;
use super::defs::{Bb, Grid, SkillDef};
use super::hooks::Ctx;
use super::unit::*;
use super::{Battle, AUTO_OP_COOLDOWN, COLS};
use std::rc::Rc;

/// spec callback ctx: { battle, unit, skill, bb, target?, dealt?, targets?, dt?, reason?, noAmmo? }
#[derive(Default, Clone)]
pub struct SkillCtx { pub unit: UId, pub target: Option<UId>, pub targets: Vec<UId>, pub dealt: f64, pub heal: f64, pub x: f64, pub y: f64, pub dt: f64, pub reason: String, pub no_ammo: bool,
    /// onEachHit: the victim's kind ('main' | 'splash' | 'chain'), the main target, the attack id
    pub kind: String, pub main: Option<UId>, pub attack_id: u64, pub is_skill: bool,
    /// onCast: the hit's index and the clip's hit count
    pub hit: usize, pub hits: usize }
pub type SkillFn = Rc<dyn Fn(&mut Battle, &mut SkillCtx)>;
pub type SkillHitFn = SkillFn;

#[derive(Clone, Default)]
pub struct Targeting { pub max_targets: Option<f64>, pub range_grid: Option<Grid>, pub priority: Option<String>, pub all_in_range: Option<bool>, pub range_extend: f64, pub no_range_extend: bool, pub show_own_range: bool, pub can_hit_fly: Option<bool> }

#[derive(Clone, Default)]
pub struct SkillSpec {
    pub id: Option<String>, pub name: Option<String>, pub kind: Option<String>, pub duration: Option<f64>, pub ammo: f64, pub sp_cost: Option<f64>,
    pub init_sp: Option<f64>, pub charges: Option<f64>, pub sp_type: Option<String>, pub trigger_rule: Option<String>, pub trigger_grid: Option<Grid>,
    pub trigger_allies: bool, pub trigger_enemies: bool, pub trigger_hp_at_most: Option<f64>,
    pub mods: Option<Mods>, pub flags: Option<Flags>, pub targeting: Option<Targeting>, pub attack: Option<ProfileOv>, pub heal: Option<bool>,
    pub ally_targets: Option<bool>, pub activate_on_deploy: bool,
    pub on_start: Option<SkillFn>, pub on_end: Option<SkillFn>, pub on_hit: Option<SkillFn>, pub on_attack: Option<SkillFn>, pub on_tick: Option<SkillFn>,
    /// SkillSpec `cast` { time, hit | hits, keepSp } (12-20 dev skills.js header Kinds): an instant / charge skill with no
    /// attack of its own becomes a cast clip — on for `time` s (no attack, no other cast, no SP unless keepSp), `on_cast` at
    /// each hit, lost when the unit cannot act then. None = a moment.
    pub cast: Option<CastSpec>, pub on_cast: Option<SkillFn>,
    /// SkillSpec `windup` (s, or a fn of the cast's ctx): a timed skill's 前摇 — the 黄条 starts that long after the cast
    pub windup: Option<CastVal>,
    /// SkillSpec `ammoTail`: None = 'cycle' (one attack interval from the last attack's swing), Some(s) from the strike
    pub ammo_tail: Option<f64>,
    /// SkillSpec `castIf(ctx)`: the skill's own cast condition (every activation refused while false)
    pub cast_if: Option<Rc<dyn Fn(&mut Battle, &mut SkillCtx) -> bool>>,
}
/// a number of a SkillSpec `cast` / `windup`, or a function of the cast's ctx
#[derive(Clone)]
pub enum CastVal { N(f64), F(Rc<dyn Fn(&mut Battle, &mut SkillCtx) -> f64>) }
#[derive(Clone)]
pub enum CastHits { V(Vec<f64>), F(Rc<dyn Fn(&mut Battle, &mut SkillCtx) -> Vec<f64>>) }
#[derive(Clone)]
pub struct CastSpec { pub time: CastVal, pub hit: CastVal, pub hits: Option<CastHits>, pub keep_sp: bool }
impl CastSpec { pub fn new(time: f64, hit: f64) -> CastSpec { CastSpec { time: CastVal::N(time), hit: CastVal::N(hit), hits: None, keep_sp: false } } }
/// a running cast clip / windup / ammo tail (skills.js this.cast): battle times of the hits, the next hit, the end
#[derive(Clone)]
pub struct CastClip { pub hits_at: Vec<f64>, pub next: usize, pub until: f64, pub keep_sp: bool, pub windup: bool, pub tail: bool, pub reason: String, pub id: u64 }

/// a content trigger range entry (an addTriggerRange fn's list items): an ally unit (its current range while it is on the
/// field), absolute tile keys (any targetable enemy, flyers included), or tile keys with the enemy profile the effect
/// selects by ({ keys, profile })
pub enum TrigEntry { Unit(UId), Keys(Vec<i32>), Prof(Vec<i32>, super::queries::TargetRule) }
/// addTriggerRange(fn): fn(battle, unit) → entries
pub type TriggerRangeFn = Rc<dyn Fn(&mut Battle, UId) -> Vec<TrigEntry>>;

const TICK_RULES: [&str; 6] = ["SP_FULL", "SEARCH", "CUSTOM_RANGE", "SKILL_RANGE", "ACTIVE_RANGE", "GDGLOW_SKILL_2"];
fn changes_range(tg: &Option<Targeting>) -> bool { tg.as_ref().map(|t| t.range_grid.is_some() || t.range_extend != 0.0 || t.no_range_extend).unwrap_or(false) }

pub struct SkillRuntime {
    pub def: Option<SkillDef>, pub spec: Option<Rc<SkillSpec>>, pub bb: Bb, pub id: String, pub kind: String, pub duration: f64, pub ammo: f64,
    pub base_sp_cost: f64, pub init_sp: f64, pub max_charges: f64, pub sp_type: String, pub rule: String, pub trigger_grid: Option<Grid>,
    pub trigger_allies: bool, pub trigger_enemies: bool, pub trigger_hp_at_most: f64, pub heal_skill: bool, pub manual: bool,
    pub op_ready_at: f64, pub next_cast_at: f64, pub sp_cost_mul: f64, pub sp: f64, pub charges: f64, pub active: bool, pub time_left: f64,
    pub ammo_left: f64, pub ammo_max: f64, pub pending: bool, pub activations: u64, pub last_start: f64, pub buff_key: String,
    pub trig_keys: Option<(Vec<i32>, i32, crate::game::Dir, f64)>, pub no_skill: bool, pub before_attack: bool,
    /// content trigger ranges (addTriggerRange): (handle, fn, attackOnly) in registration order, and the handle counter
    pub trigger_ranges: Vec<(u64, TriggerRangeFn, bool)>, pub trigger_range_seq: u64,
    /// a kit's own `activate` wrapper (Object.defineProperty(sk, 'activate', …): W S2 / 艾丽妮 S2 / 莎草 S2): every
    /// activation is refused (false, the SP kept) while it says no
    pub activate_guard: Option<Rc<dyn Fn(&mut Battle, UId) -> bool>>,
    /// SkillSpec `cast` / `windup` / `ammoTail` running (skills.js this.cast)
    pub cast: Option<CastClip>, pub cast_seq: u64,
    /// battle.tickCount of the end of a skill that held SP: no natural SP in that tick (§37.521)
    pub sp_held_at: u64,
}
impl SkillRuntime {
    pub fn new(b: &mut Battle, u: UId, def: Option<SkillDef>, spec: Option<Rc<SkillSpec>>) -> SkillRuntime {
        let s = spec.clone().unwrap_or_default();
        let bb = def.as_ref().map(|d| d.bb.clone()).unwrap_or_default();
        let dd = def.clone();
        let kind = s.kind.clone().unwrap_or_else(|| "instant".into());
        let duration = s.duration.filter(|x| x.is_finite()).unwrap_or_else(|| dd.as_ref().map(|d| if d.duration > 0.0 { d.duration } else { 0.0 }).unwrap_or(0.0));
        let mut base = crate::jsmath::max(0.0, s.sp_cost.filter(|x| x.is_finite()).unwrap_or_else(|| dd.as_ref().map(|d| d.sp_cost).unwrap_or(0.0)));
        let init_sp = crate::jsmath::max(0.0, s.init_sp.filter(|x| x.is_finite()).unwrap_or_else(|| dd.as_ref().map(|d| d.init_sp).unwrap_or(0.0)));
        let max_charges = crate::jsmath::max(1.0, s.charges.or(dd.as_ref().map(|d| d.max_charges)).unwrap_or(1.0).floor());
        let sp_type = s.sp_type.clone().or(dd.as_ref().map(|d| d.sp_type.clone())).unwrap_or_else(|| "time".into());
        // trigger: the spec's, else the def's (the grid: trig.grid ?? d.trigger?.grid — a kit's own rule keeps the def's grid)
        let (mut rule, grid, allies) = match &s.trigger_rule {
            Some(r) => (r.clone(), s.trigger_grid.clone().or_else(|| dd.as_ref().and_then(|d| d.trigger_grid.clone())), s.trigger_allies),
            None => match &dd { Some(d) => (d.trigger_rule.clone(), d.trigger_grid.clone(), d.trigger_allies), None => ("DEFAULT".into(), None, false) },
        };
        rule = if rule.is_empty() { "DEFAULT".into() } else { rule.to_uppercase() };
        if rule == "ALWAYS" { rule = "SP_FULL".into(); }
        if rule == "MANUAL" { rule = "NEVER".into(); }
        if rule.starts_with("CUSTOM_RANGE") { rule = "CUSTOM_RANGE".into(); }
        let prof = b.units[u].profile.clone();
        let heal_skill = s.heal.unwrap_or_else(|| prof.as_ref().map(|p| p.dmg_type == "heal" && p.heal.is_some()).unwrap_or(false));
        let manual = dd.as_ref().map(|d| d.skill_type.to_uppercase()).unwrap_or_else(|| "MANUAL".into()) == "MANUAL";
        if kind == "passive" { base = 0.0; }
        let id = s.id.clone().or(dd.as_ref().map(|d| d.id.clone())).unwrap_or_else(|| "skill".into());
        SkillRuntime {
            def, no_skill: spec.is_none(), spec, bb, id, kind, duration, ammo: crate::jsmath::max(0.0, s.ammo.floor()), base_sp_cost: base, init_sp, max_charges,
            sp_type, rule, trigger_grid: grid, trigger_allies: allies, trigger_enemies: s.trigger_enemies,
            trigger_hp_at_most: s.trigger_hp_at_most.filter(|x| *x > 0.0).unwrap_or(1.0), heal_skill, manual, op_ready_at: f64::NEG_INFINITY,
            next_cast_at: f64::NEG_INFINITY, sp_cost_mul: 1.0, sp: 0.0, charges: 0.0, active: false, time_left: 0.0, ammo_left: 0.0, ammo_max: 0.0,
            pending: false, activations: 0, last_start: f64::NEG_INFINITY, buff_key: format!("skill:{}", b.units[u].id), trig_keys: None,
            trigger_ranges: vec![], trigger_range_seq: 0, before_attack: false, activate_guard: None, cast: None, cast_seq: 0, sp_held_at: u64::MAX,
        }
    }
    pub fn is_timed(&self) -> bool { self.kind == "duration" || self.kind == "ammo" || self.kind == "toggle" }
    pub fn ready(&self) -> bool { !self.no_skill && self.kind != "passive" && self.charges >= 1.0 }
    /// _castLocksSp(): a running clip / windup / tail stops SP, not a clip with keepSp
    pub fn cast_locks_sp(&self) -> bool { self.cast.as_ref().map(|c| !c.keep_sp).unwrap_or(false) }
    fn new_cast(&mut self, hits_at: Vec<f64>, until: f64, keep_sp: bool, windup: bool, tail: bool, reason: &str) {
        self.cast_seq += 1;
        self.cast = Some(CastClip { hits_at, next: 0, until, keep_sp, windup, tail, reason: reason.into(), id: self.cast_seq });
    }
    pub fn spec(&self) -> Rc<SkillSpec> { self.spec.clone().unwrap_or_default() }
}

fn sk(b: &mut Battle, u: UId) -> &mut SkillRuntime { b.units[u].skill.as_mut().unwrap() }

impl Battle {
    /// skill.spCost
    pub fn skill_sp_cost(&mut self, u: UId) -> f64 {
        let flat = self.units[u].s().sp_cost_flat;
        let s = self.units[u].skill.as_ref().unwrap();
        let c = (s.base_sp_cost * s.sp_cost_mul + flat).floor();
        if c.is_finite() { crate::jsmath::max(0.0, c) } else { s.base_sp_cost }
    }
    pub fn skill_sp_total(&mut self, u: UId) -> f64 {
        let (ns, kind) = { let s = self.units[u].skill.as_ref().unwrap(); (s.no_skill, s.kind.clone()) };
        if ns || kind == "passive" { return 0.0; }
        let cost = self.skill_sp_cost(u);
        let s = self.units[u].skill.as_ref().unwrap();
        if s.charges >= s.max_charges { s.max_charges * cost } else { s.charges * cost + s.sp }
    }
    /// skill.setSpTotal(total): charges rebuilt silently (a passive skill, or a running timed one, is left alone)
    pub fn skill_set_sp_total(&mut self, u: UId, total: f64) {
        { let s = sk(self, u); if s.no_skill || s.kind == "passive" || (s.active && s.is_timed()) || s.cast.as_ref().map(|c| c.windup).unwrap_or(false) || !total.is_finite() { return; } s.sp = 0.0; s.charges = 0.0; }
        self.skill_gain_sp(u, crate::jsmath::max(0.0, total), "init", true, false);
        if self.skill_sp_cost(u) <= 0.0 { let s = sk(self, u); s.charges = s.max_charges; }
    }
    /// unitsEnd `sp`: round(spTotal × 100) / 100 (0 without a skill)
    pub fn skill_sp_total_report(&mut self, u: UId) -> f64 {
        match self.units[u].skill.as_ref() { Some(s) if !s.no_skill => {}, _ => return 0.0 }
        crate::jsmath::round(self.skill_sp_total(u) * 100.0) / 100.0
    }
    fn skill_call(&mut self, u: UId, f: Option<SkillFn>, mut ctx: SkillCtx) -> SkillCtx {
        if let Some(f) = f { ctx.unit = u; self.safe("skill.call", |b| f(b, &mut ctx)); }
        ctx
    }
    /// reset(carry)
    pub fn skill_reset(&mut self, u: UId, carry: Option<serde_json::Value>) {
        { let s = sk(self, u); s.active = false; s.pending = false; s.cast = None; s.time_left = 0.0; s.ammo_left = 0.0; s.ammo_max = 0.0; s.charges = 0.0; s.sp = 0.0;
          s.trig_keys = None; s.op_ready_at = f64::NEG_INFINITY; s.next_cast_at = f64::NEG_INFINITY; s.sp_held_at = u64::MAX; if s.no_skill { return; } }
        if sk(self, u).kind == "passive" { self.skill_start_passive(u); return; }
        sk(self, u).sp = 0.0;
        let init = carry.as_ref().and_then(|c| c.get("sp")).and_then(|x| x.as_f64()).filter(|x| x.is_finite()).unwrap_or(sk(self, u).init_sp);
        self.skill_gain_sp(u, init, "init", true, false);
        if self.skill_sp_cost(u) <= 0.0 { let m = sk(self, u).max_charges; sk(self, u).charges = m; }
        if sk(self, u).spec().activate_on_deploy { self.skill_activate(u, "deploy", false); }
    }
    fn skill_start_passive(&mut self, u: UId) {
        sk(self, u).active = true;
        self.skill_apply_mods(u);
        let f = sk(self, u).spec().on_start.clone();
        self.skill_call(u, f, SkillCtx { reason: "passive".into(), ..Default::default() });
    }
    fn skill_apply_mods(&mut self, u: UId) {
        let spec = sk(self, u).spec();
        if spec.mods.is_some() || spec.flags.is_some() {
            let mut bs = BuffSpec::new(&sk(self, u).buff_key.clone());
            bs.mods = spec.mods.clone(); bs.flags = spec.flags; bs.tags = vec!["skill".into()];
            self.add_buff(u, bs);
        }
        if changes_range(&spec.targeting) { self.refresh_range(u); }
    }
    fn skill_remove_mods(&mut self, u: UId) {
        let k = sk(self, u).buff_key.clone();
        self.remove_buff_key(u, &k);
        if changes_range(&sk(self, u).spec().targeting) { self.refresh_range(u); }
    }
    /// gainSp(amount, reason, silent, { ignoreLock })
    pub fn skill_gain_sp(&mut self, u: UId, amount: f64, reason: &str, silent: bool, ignore_lock: bool) -> f64 {
        { let s = sk(self, u); if s.no_skill || s.kind == "passive" || !(amount > 0.0) { return 0.0; } if ((s.active && s.is_timed()) || s.cast_locks_sp()) && reason != "init" && !ignore_lock { return 0.0; } }
        if reason != "init" && !ignore_lock && self.units[u].s().flags.has("noSp") { return 0.0; }
        let mut cost = self.skill_sp_cost(u);
        { let s = sk(self, u); if s.charges >= s.max_charges && s.sp >= cost { return 0.0; } }
        let mut amt = amount;
        if !silent && self.has_hook("spGain") {
            let mut c = Ctx { unit: Some(u), amount: amt, reason: Some(reason.into()), ..Default::default() };
            self.emit("spGain", &mut c);
            amt = if c.amount.is_finite() { c.amount } else { 0.0 };
            if !(amt > 0.0) { return 0.0; }
            { let s = sk(self, u); if s.kind == "passive" || s.no_skill { return 0.0; } }
            cost = self.skill_sp_cost(u);
            let s = sk(self, u); if s.charges >= s.max_charges && s.sp >= cost { return 0.0; }
        }
        if cost <= 0.0 { return 0.0; }
        // crate::layercap: SP per unit and reason (the casts a fight allowed), when a log is attached
        if let Some(l) = self.ext.get("layercap:log").cloned() { crate::layercap::note_sp(&l, u, reason, amt); }
        let s = sk(self, u);
        s.sp += amt;
        while s.sp > cost - 1e-9 && s.charges < s.max_charges {
            s.charges += 1.0;
            if s.charges < s.max_charges { s.sp = crate::jsmath::max(0.0, s.sp - cost); } else { s.sp = cost; }
        }
        if s.charges >= s.max_charges { s.sp = cost; }
        amt
    }
    fn skill_normalize(&mut self, u: UId) {
        { let s = sk(self, u); if s.no_skill || s.kind == "passive" { return; } }
        let cost = self.skill_sp_cost(u);
        let s = sk(self, u);
        if cost <= 0.0 { if s.sp > 0.0 { s.sp = 0.0; s.charges = s.max_charges; } return; }
        while s.sp > cost - 1e-9 && s.charges < s.max_charges { s.charges += 1.0; s.sp = if s.charges < s.max_charges { crate::jsmath::max(0.0, s.sp - cost) } else { cost }; }
        if s.sp > cost { s.sp = cost; }
    }
    /// tick(dt)
    #[inline(never)] pub fn skill_tick(&mut self, u: UId, dt: f64) {
        if sk(self, u).no_skill { return; }
        let cost = self.skill_sp_cost(u);
        if sk(self, u).kind != "passive" && sk(self, u).sp > cost { self.skill_normalize(u); }
        // a 黄条 that starts in this tick (the end of a `windup`) counts from the next one, as one cast directly
        let winding = sk(self, u).cast.as_ref().map(|c| c.windup).unwrap_or(false);
        if sk(self, u).cast.is_some() { self.skill_cast_tick(u); }
        let (active, kind) = { let s = sk(self, u); (s.active, s.kind.clone()) };
        if winding && sk(self, u).cast.is_none() {
        } else if active && kind != "passive" {
            let f = sk(self, u).spec().on_tick.clone();
            if f.is_some() { self.skill_call(u, f, SkillCtx { dt, ..Default::default() }); }
            let s = sk(self, u);
            if s.kind == "duration" || (s.kind == "ammo" && s.time_left.is_finite()) {
                s.time_left -= dt;
                if s.time_left <= 1e-9 { self.skill_end(u, "duration"); }
            }
        } else if active && kind == "passive" {
            let f = sk(self, u).spec().on_tick.clone();
            if f.is_some() { self.skill_call(u, f, SkillCtx { dt, ..Default::default() }); }
        }
        let tc = self.tick_count;
        let timed_active = { let s = sk(self, u); (s.active && s.is_timed()) || s.cast_locks_sp() || s.sp_held_at == tc };
        if sk(self, u).sp_type == "time" && !timed_active && !self.units[u].s().flags.has("noSp") && self.units[u].alive && self.units[u].deployed && !self.units[u].hidden {
            let rate = self.units[u].s().sp_recovery;
            if rate > 0.0 { self.skill_gain_sp(u, rate * dt, "time", false, false); }
        }
        if !self.units[u].can_act() { return; }
        if sk(self, u).rule == "AUTO_STOP" { todo!("AUTO_STOP rule"); }
        // a DEFAULT cast bound to an ally condition is withdrawn when the condition failed before its attack
        if sk(self, u).pending && sk(self, u).trigger_allies && sk(self, u).rule != "SKILL_RANGE" && !self.skill_ally_trigger_satisfied(u) {
            self.skill_end(u, "withdrawn");
            self.skill_add_charge(u, 1.0);
        }
        if !sk(self, u).ready() || self.units[u].s().flags.has("silence") { return; }
        { let s = sk(self, u); if (s.active && s.is_timed()) || s.cast.is_some() { return; } }
        if sk(self, u).pending || self.skill_op_cooling(u) { return; }
        { let t = self.time; let s = sk(self, u); let has_attack = s.spec().attack.is_some(); if !s.is_timed() && !has_attack && t < s.next_cast_at - 1e-9 { return; } }
        let rule = sk(self, u).rule.clone();
        if TICK_RULES.contains(&rule.as_str()) {
            if self.skill_tick_rule_satisfied(u) { self.skill_activate(u, &rule, false); }
        } else if rule != "TAKE_DAMAGE" && rule != "NEVER" {
            let prof = self.units[u].profile.clone();
            let active = sk(self, u).active;
            let no_attack = prof.map(|p| p.no_attack || (p.no_attack_unless_skill && !active)).unwrap_or(false);
            if no_attack { if self.skill_default_condition(u, None) { self.skill_activate(u, "DEFAULT", false); } }
            // content trigger ranges are checked every tick for everyone (nothing may be in the unit's own range)
            else if !sk(self, u).trigger_ranges.is_empty() && !sk(self, u).heal_skill && self.skill_extra_trigger_satisfied(u, false) { self.skill_activate(u, "DEFAULT", false); }
        }
    }
    /// _allyTriggerSatisfied(): an injured healable ally of the trigger grid (else the initial range) at ≤ triggerHpAtMost
    pub fn skill_ally_trigger_satisfied(&mut self, u: UId) -> bool {
        let keys = if sk(self, u).trigger_grid.is_some() { self.skill_trigger_keys(u) } else { self.units[u].base_range_keys.clone().unwrap_or_else(|| self.units[u].range_keys.clone()) };
        let lim = sk(self, u).trigger_hp_at_most + 1e-9;
        let l = self.injured_allies_in_keys(&keys, u, false);
        l.into_iter().any(|a| self.units[a].hp_ratio() <= lim)
    }
    pub fn skill_op_cooling(&mut self, u: UId) -> bool { let t = self.time; let s = sk(self, u); s.manual && t < s.op_ready_at - 1e-9 }
    fn skill_tick_rule_satisfied(&mut self, u: UId) -> bool {
        let rule = sk(self, u).rule.clone();
        match rule.as_str() {
            "SP_FULL" => true,
            "SEARCH" => self.skill_default_condition(u, None),
            "ACTIVE_RANGE" => { let k = if sk(self, u).trigger_grid.is_some() { Some(self.skill_trigger_keys(u)) } else { None }; self.skill_default_condition(u, k) }
            "CUSTOM_RANGE" => {
                if sk(self, u).trigger_grid.is_none() { return self.skill_default_condition(u, None); }
                let keys = self.skill_trigger_keys(u);
                !self.enemies_in_keys(&keys, Some(u), Some(super::queries::TargetRule { can_hit_fly: true, ..Default::default() })).is_empty() || self.skill_ally_target_in(u, &keys)
            }
            "SKILL_RANGE" => {
                if sk(self, u).trigger_allies { return self.skill_ally_trigger_satisfied(u); }
                if sk(self, u).trigger_grid.is_none() { return self.skill_default_condition(u, None); }
                let keys = self.skill_trigger_keys(u);
                self.any_enemy_in_keys(&keys, u) || self.skill_ally_target_in(u, &keys)
            }
            "GDGLOW_SKILL_2" => {
                if sk(self, u).heal_skill {
                    let all: Vec<i32> = (0..(super::ROWS * COLS)).collect();
                    let el = self.units[u].profile.as_ref().and_then(|p| p.heal.as_ref()).and_then(|h| h.element_heal_ratio).map(|x| x != 0.0 && !x.is_nan()).unwrap_or(false);
                    return !self.injured_allies_in_keys(&all, u, el).is_empty();
                }
                let es = self.enemies.clone();
                es.into_iter().any(|e| self.can_target_enemy(Some(u), e, Some(super::queries::TargetRule { can_hit_fly: true, ..Default::default() })))
                    || (self.mem_bits & 1 != 0 && { let all: Vec<i32> = (0..(super::ROWS * COLS)).collect(); self.skill_ally_target_in(u, &all) })
            }
            o => todo!("tick trigger rule {}", o),
        }
    }
    /// skills.js allyTargetsOk: does this skill act on a registered ally target, so that one may start it? Never a heal skill.
    /// SkillSpec `ally_targets` answers for a kit; without it: a skill that acts through the unit's own attacks — a timed one
    /// that keeps attacking or a cast that is the next attack — on a unit that attacks
    fn skill_ally_targets_ok(&mut self, u: UId) -> bool {
        let no_attack = self.units[u].profile.as_ref().map(|p| p.no_attack).unwrap_or(false);
        let s = sk(self, u);
        if s.heal_skill || s.no_skill || s.kind == "passive" { return false; }
        let spec = s.spec.clone();
        if let Some(v) = spec.as_ref().and_then(|x| x.ally_targets) { return v; }
        if no_attack { return false; }
        let at = spec.as_ref().and_then(|x| x.attack.as_ref());
        if at.and_then(|a| a.no_attack).unwrap_or(false) { return false; }
        s.is_timed() || at.is_some()
    }
    /// skills.js _allyTargetIn(keys): a registered ally target (白铁's 铁钳号·原型机) on `keys` counts like an enemy for the
    /// automatic start of a skill that acts on it
    fn skill_ally_target_in(&mut self, u: UId, keys: &[i32]) -> bool {
        if self.mem_bits & 1 == 0 || !self.skill_ally_targets_ok(u) { return false; }
        !self.ally_targets_in_keys(keys, u).is_empty()
    }
    /// _defaultCondition(range)
    fn skill_default_condition(&mut self, u: UId, range: Option<Vec<i32>>) -> bool {
        if self.range_changed(u) { self.refresh_range(u); }
        let keys = range.unwrap_or_else(|| self.units[u].base_range_keys.clone().unwrap_or_else(|| self.units[u].range_keys.clone()));
        let heal_skill = sk(self, u).heal_skill;
        let prof = self.units[u].profile.clone().unwrap();
        if heal_skill {
            let el = prof.heal.as_ref().and_then(|h| h.element_heal_ratio).map(|x| x != 0.0).unwrap_or(false);
            if !self.injured_allies_in_keys(&keys, u, el).is_empty() { return true; }
            if sk(self, u).trigger_enemies { todo!("triggerEnemies"); }
            return false;
        }
        // canTargetEnemy with unit.profile: its skipEnemy(e) (矩 / 嵯峨 kit trait) too
        let skip = prof.skip_enemy.clone();
        let el = self.enemies_in_keys(&keys, Some(u), Some(prof.rule()));
        if el.into_iter().any(|e| !skip.as_ref().map(|f| f(self, e)).unwrap_or(false)) { return true; }
        if self.skill_ally_target_in(u, &keys) { return true; }
        if prof.fortress { todo!("fortress default condition"); }
        if !self.units[u].blocking.is_empty() && self.blocked_targets(u, Some(prof.rule())).into_iter().any(|e| !skip.as_ref().map(|f| f(self, e)).unwrap_or(false)) { return true; }
        !sk(self, u).trigger_ranges.is_empty() && self.skill_extra_trigger_satisfied(u, true)
    }
    /// addTriggerRange(fn, { attackOnly }): an extra DEFAULT-trigger range; returns the handle its unregister fn removes
    pub fn skill_add_trigger_range(&mut self, u: UId, f: TriggerRangeFn, attack_only: bool) -> u64 {
        let s = sk(self, u);
        s.trigger_range_seq += 1;
        let id = s.trigger_range_seq;
        s.trigger_ranges.push((id, f, attack_only));
        id
    }
    /// the unregister fn addTriggerRange returned
    pub fn skill_remove_trigger_range(&mut self, u: UId, id: u64) { sk(self, u).trigger_ranges.retain(|x| x.0 != id); }
    /// _extraTriggerSatisfied(allowAttackOnly): an enemy inside one of the content trigger ranges
    fn skill_extra_trigger_satisfied(&mut self, u: UId, allow_attack_only: bool) -> bool {
        let list: Vec<(TriggerRangeFn, bool)> = sk(self, u).trigger_ranges.iter().map(|x| (x.1.clone(), x.2)).collect();
        for (f, attack_only) in list {
            if !allow_attack_only && attack_only { continue; }
            let entries = match self.safe("skill.triggerRange", |bt| f(bt, u)) { Some(l) => l, None => continue };
            for x in entries {
                let any = super::queries::TargetRule { can_hit_fly: true, ..Default::default() };
                let (keys, prof) = match x {
                    TrigEntry::Unit(a) => { let y = &self.units[a]; if y.side == Side::Ally && y.alive && y.deployed && !y.hidden { (y.range_keys.clone(), any) } else { continue } }
                    TrigEntry::Keys(k) => (k, any),
                    TrigEntry::Prof(k, p) => (k, p),
                };
                if keys.is_empty() { continue; }
                if !self.enemies_in_keys(&keys, Some(u), Some(prof)).is_empty() { return true; }
                // _allyTargetIn(keys): a registered ally target (Battle.setAllyTarget) on those tiles
                if self.skill_ally_target_in(u, &keys) { return true; }
            }
        }
        false
    }
    /// onAboutToAttack(): true when the skill fired
    pub fn skill_on_about_to_attack(&mut self, u: UId) -> bool {
        if !sk(self, u).ready() || self.units[u].s().flags.has("silence") { return false; }
        { let s = sk(self, u); if (s.active && s.is_timed()) || s.cast.is_some() { return false; } if s.rule == "TAKE_DAMAGE" || s.rule == "NEVER" || TICK_RULES.contains(&s.rule.as_str()) { return false; } }
        if sk(self, u).pending || self.skill_op_cooling(u) { return false; }
        // guardian charged heals supply their own attack target: no enemy is required (#406)
        if sk(self, u).trigger_allies { if !self.skill_ally_trigger_satisfied(u) { return false; } }
        else if !self.skill_default_condition(u, None) { return false; }
        sk(self, u).before_attack = true;
        let r = self.skill_activate(u, "DEFAULT", false);
        sk(self, u).before_attack = false;
        r
    }
    /// onDamaged()
    pub fn skill_on_damaged(&mut self, u: UId) {
        if self.units[u].skill.as_ref().map(|s| s.no_skill).unwrap_or(true) { return; }
        { let s = sk(self, u); if s.sp_type == "hurt" && !(s.active && s.is_timed()) { self.skill_gain_sp(u, 1.0, "hurt", false, false); } }
        let s = sk(self, u);
        if s.rule == "TAKE_DAMAGE" && s.ready() && !s.pending && !(s.active && s.is_timed()) && self.units[u].can_act() && !self.units[u].s().flags.has("silence") && !self.skill_op_cooling(u) {
            self.skill_activate(u, "TAKE_DAMAGE", false);
        }
    }
    /// activate(reason, { free })
    pub fn skill_activate(&mut self, u: UId, reason: &str, free: bool) -> bool {
        if let Some(g) = sk(self, u).activate_guard.clone() { if !g(self, u) { return false; } }
        { let s = sk(self, u); if s.no_skill || s.kind == "passive" { return false; } if !free && !s.ready() { return false; } if (s.active && s.is_timed()) || s.cast.is_some() { return false; } }
        if !self.units[u].alive || !self.units[u].deployed { return false; }
        if let Some(ci) = sk(self, u).spec().cast_if.clone() {
            let mut c = SkillCtx { unit: u, reason: reason.into(), ..Default::default() };
            let ok = self.safe("skill.castIf", |bt| ci(bt, &mut c)).unwrap_or(false);
            if !ok { return false; }
        }
        if !free { if let Some(l) = self.ext.get("layercap:log").cloned() { let c = self.skill_sp_cost(u); crate::layercap::note_cost(&l, u, c); } }
        let t = self.time;
        { let s = sk(self, u);
          if !free { let was_full = s.charges >= s.max_charges; s.charges -= 1.0; if s.max_charges == 1.0 || was_full { s.sp = 0.0; } }
          s.activations += 1; s.last_start = t; if s.manual { s.op_ready_at = t + AUTO_OP_COOLDOWN; } }
        if free { if let Some(l) = self.ext.get("layercap:log").cloned() { crate::layercap::note_sp(&l, u, "@free", 1.0); } }
        if sk(self, u).is_timed() {
            // SkillSpec `windup` (前摇): the SP is spent now, the 黄条 starts `windup` s later (skill_windup_end)
            let w = match sk(self, u).spec().windup.clone() {
                Some(CastVal::N(x)) => x,
                Some(CastVal::F(f)) => { let mut c = SkillCtx { unit: u, reason: reason.into(), ..Default::default() }; self.safe("skill.windup", |bt| f(bt, &mut c)).unwrap_or(f64::NAN) }
                None => 0.0,
            };
            if w > 0.0 { sk(self, u).new_cast(vec![], t + w, false, true, false, reason); }
            else { self.skill_begin_timed(u); }
        } else {
            let spec = sk(self, u).spec();
            let s = sk(self, u);
            s.active = true; s.pending = spec.attack.is_some();
            if spec.mods.is_some() || spec.flags.is_some() || spec.targeting.is_some() { self.skill_apply_mods(u); }
            // a cast clip (SkillSpec `cast`): the skill stays on until the clip ends, its effect at the hit (skill_cast_tick)
            if let (Some(c), false) = (spec.cast.clone(), sk(self, u).pending) {
                let mut ctx = SkillCtx { unit: u, reason: reason.into(), ..Default::default() };
                let raw_hits: Option<Vec<f64>> = match &c.hits { Some(CastHits::V(v)) => Some(v.clone()), Some(CastHits::F(f)) => self.safe("skill.cast.hits", |bt| f(bt, &mut ctx)), None => None };
                let raw_hit = match &c.hit { CastVal::N(x) => *x, CastVal::F(f) => self.safe("skill.cast.hit", |bt| f(bt, &mut ctx)).unwrap_or(f64::NAN) };
                let list = match raw_hits { Some(v) if !v.is_empty() => v, _ => vec![raw_hit] };
                let mut hits: Vec<f64> = list.into_iter().map(|h| t + crate::jsmath::max(0.0, if h.is_nan() { 0.0 } else { h })).collect();
                hits.sort_by(|a, b| a.partial_cmp(b).unwrap());
                let len = match &c.time { CastVal::N(x) => *x, CastVal::F(f) => self.safe("skill.cast.time", |bt| f(bt, &mut ctx)).unwrap_or(f64::NAN) };
                sk(self, u).new_cast(hits, t + crate::jsmath::max(0.0, if len.is_nan() { 0.0 } else { len }), c.keep_sp, false, false, reason);
            }
        }
        if sk(self, u).cast.as_ref().map(|c| c.windup).unwrap_or(false) { return true; }
        let f = sk(self, u).spec().on_start.clone();
        self.skill_call(u, f, SkillCtx { reason: reason.into(), ..Default::default() });
        if self.has_hook("skillStart") { let mut c = Ctx { unit: Some(u), reason: Some(reason.into()), ..Default::default() }; self.emit("skillStart", &mut c); }
        { let s = sk(self, u); if s.active && s.ammo_left > s.ammo_max { s.ammo_max = s.ammo_left; } }
        // a zero-length clip: hit and end now
        { let now = self.time; let s = sk(self, u); if s.active && s.cast.as_ref().map(|c| c.until <= now + 1e-9).unwrap_or(false) { self.skill_cast_tick(u); } }
        if !sk(self, u).is_timed() && !sk(self, u).pending && sk(self, u).cast.is_none() {
            self.skill_end(u, "instant");
            let has_attack = sk(self, u).spec().attack.is_some();
            if !sk(self, u).active && !has_attack && !sk(self, u).before_attack && self.units[u].alive {
                let iv = self.units[u].s().interval;
                if iv > 0.0 { let t = self.time; sk(self, u).next_cast_at = t + iv; }
            }
        }
        true
    }
    /// onAttackPerformed(targets, usedOverride, noAmmo, windup)
    pub fn skill_on_attack_performed(&mut self, u: UId, targets: &[UId], used_override: bool, no_ammo: bool, windup: f64) {
        if sk(self, u).no_skill { return; }
        let mut no_ammo = no_ammo;
        let skill_attack = { let s = sk(self, u); s.active && (s.is_timed() || (used_override && s.pending)) };
        let on_attack = { let s = sk(self, u); if s.active { s.spec().on_attack.clone() } else { None } };
        if let Some(f) = on_attack { let c = self.skill_call(u, Some(f), SkillCtx { targets: targets.to_vec(), no_ammo, ..Default::default() }); no_ammo = c.no_ammo; }
        let (active, kind, pending, timed) = { let s = sk(self, u); (s.active, s.kind.clone(), s.pending, s.is_timed()) };
        let in_tail = sk(self, u).cast.as_ref().map(|c| c.tail).unwrap_or(false);
        if active && kind == "ammo" && (no_ammo || in_tail) {
        } else if active && kind == "ammo" {
            sk(self, u).ammo_left -= 1.0;
            if self.has_hook("ammoUsed") { let mut c = Ctx { unit: Some(u), ..Default::default() }; c.extra.insert("left".into(), sk(self, u).ammo_left.into()); self.emit("ammoUsed", &mut c); }
            if sk(self, u).ammo_left <= 0.0 {
                // SkillSpec `ammoTail` ('cycle' unless the spec says otherwise): the rest of the last attack's cycle
                let tail = match sk(self, u).spec().ammo_tail { None => crate::jsmath::max(0.0, self.units[u].s().interval - windup), Some(x) => x };
                if tail > 0.0 && sk(self, u).cast.is_none() { let t = self.time; sk(self, u).new_cast(vec![], t + tail, false, false, true, ""); }
                else { self.skill_end(u, "ammo"); }
            }
        } else if used_override && pending && !timed {
            sk(self, u).pending = false;
            self.skill_end(u, "instant");
        }
        let s = sk(self, u);
        if s.sp_type == "attack" && !skill_attack && !(s.active && s.is_timed()) { self.skill_gain_sp(u, 1.0, "attack", false, false); }
    }
    /// _castTick(): `on_cast` at each hit (not for a unit that cannot act then: the hit is lost), and the end of the clip
    /// (the windup's 黄条, or the skill's end) when it runs out — first in the skill tick
    fn skill_cast_tick(&mut self, u: UId) {
        let id = match sk(self, u).cast.as_ref() { Some(c) => c.id, None => return };
        let same = |b: &mut Battle| b.units[u].skill.as_ref().and_then(|s| s.cast.as_ref()).map(|c| c.id == id).unwrap_or(false);
        loop {
            let now = self.time;
            let (hit, n) = { let c = sk(self, u).cast.as_mut().unwrap(); if !(c.next < c.hits_at.len() && now + 1e-9 >= c.hits_at[c.next]) { break; } c.next += 1; (c.next - 1, c.hits_at.len()) };
            if self.units[u].alive && self.units[u].can_act() { let f = sk(self, u).spec().on_cast.clone(); self.skill_call(u, f, SkillCtx { hit, hits: n, ..Default::default() }); }
            if !same(self) { break; }
        }
        if same(self) && self.time + 1e-9 >= sk(self, u).cast.as_ref().unwrap().until {
            let c = sk(self, u).cast.take().unwrap();
            if c.windup { self.skill_windup_end(u, &c.reason); }
            else {
                if !c.keep_sp { let tc = self.tick_count; sk(self, u).sp_held_at = tc; }
                self.skill_end(u, if c.tail { "ammo" } else { "instant" });
            }
        }
    }
    /// _beginTimed(): the timed skill's 黄条 (a swing under way is cut)
    fn skill_begin_timed(&mut self, u: UId) {
        super::ai::cut_swing(self, u);
        let s = sk(self, u);
        s.active = true;
        s.time_left = if s.kind == "duration" { crate::jsmath::max(0.01, s.duration) } else if s.kind == "ammo" && s.duration > 0.0 { s.duration } else { f64::INFINITY };
        s.ammo_left = if s.kind == "ammo" { crate::jsmath::max(1.0, s.ammo) } else { 0.0 };
        s.ammo_max = s.ammo_left;
        self.skill_apply_mods(u);
    }
    /// _windupEnd(reason)
    fn skill_windup_end(&mut self, u: UId, reason: &str) {
        if !self.units[u].alive || !self.units[u].deployed { return; }
        self.skill_begin_timed(u);
        let t = self.time; sk(self, u).last_start = t;
        let f = sk(self, u).spec().on_start.clone();
        self.skill_call(u, f, SkillCtx { reason: reason.into(), ..Default::default() });
        if self.has_hook("skillStart") { let mut c = Ctx { unit: Some(u), reason: Some(reason.into()), ..Default::default() }; self.emit("skillStart", &mut c); }
        let s = sk(self, u); if s.active && s.ammo_left > s.ammo_max { s.ammo_max = s.ammo_left; }
    }
    /// end(reason)
    pub fn skill_end(&mut self, u: UId, reason: &str) {
        { let tc = self.tick_count; let s = sk(self, u); if !s.active || (s.kind == "passive" && reason != "death") { return; } if s.is_timed() || s.cast_locks_sp() { s.sp_held_at = tc; } s.active = false; s.pending = false; s.cast = None; s.time_left = 0.0; s.ammo_left = 0.0; s.ammo_max = 0.0; }
        let n = sk(self, u).activations;
        let f = sk(self, u).spec().on_end.clone();
        self.skill_call(u, f, SkillCtx { reason: reason.into(), ..Default::default() });
        if sk(self, u).active || sk(self, u).activations != n { return; }
        self.skill_remove_mods(u);
        if self.has_hook("skillEnd") { let mut c = Ctx { unit: Some(u), reason: Some(reason.into()), ..Default::default() }; self.emit("skillEnd", &mut c); }
    }
    /// attackOverride()
    pub fn skill_attack_override(&self, u: UId) -> Option<ProfileOv> {
        let s = self.units[u].skill.as_ref()?;
        if !s.active { return None; }
        if s.is_timed() || s.kind == "passive" { return s.spec().attack.clone(); }
        if s.pending { s.spec().attack.clone() } else { None }
    }
    /// targetingOverride()
    pub fn skill_targeting_override(&self, u: UId) -> Option<Targeting> {
        let s = self.units[u].skill.as_ref()?;
        if !s.active { return None; }
        let tg = s.spec().targeting.clone()?;
        if !s.is_timed() && s.kind != "passive" && !s.pending { return None; }
        Some(tg)
    }
    pub fn skill_trigger_allies(&self, u: UId) -> bool { self.units[u].skill.as_ref().map(|s| s.trigger_allies).unwrap_or(false) }
    /// _triggerKeys(): the trigger grid at the unit's tile / direction (cached); ACTIVE_RANGE grows it by baseRangeExtend
    fn skill_trigger_keys(&mut self, u: UId) -> Vec<i32> {
        let tile = self.units[u].tile_r * COLS + self.units[u].tile_c;
        let no_ext = sk(self, u).spec().targeting.as_ref().map(|t| t.no_range_extend).unwrap_or(false);
        let ext = if sk(self, u).rule == "ACTIVE_RANGE" && !no_ext { let e = self.units[u].s().base_range_extend; if e.is_nan() { 0.0 } else { e } } else { 0.0 };
        let dir = self.units[u].dir;
        if let Some((k, t, d, e)) = &sk(self, u).trig_keys { if *t == tile && *d == dir && *e == ext { return k.clone(); } }
        let grid = sk(self, u).trigger_grid.clone().unwrap_or_default();
        let keys = super::queries::absolute_range_keys(&grid, self.units[u].tile_r, self.units[u].tile_c, dir, ext);
        sk(self, u).trig_keys = Some((keys.clone(), tile, dir, ext));
        keys
    }
    /// setTrigger(rule, grid)
    pub fn skill_set_trigger(&mut self, u: UId, rule: &str, grid: Option<Grid>) {
        let s = sk(self, u);
        s.rule = rule.to_uppercase();
        s.trigger_grid = grid.filter(|g| !g.is_empty());
        s.trig_keys = None;
    }
    /// addCharge(n)
    pub fn skill_add_charge(&mut self, u: UId, n: f64) {
        if !n.is_finite() { return; }
        if n > 0.0 { if let Some(l) = self.ext.get("layercap:log").cloned() { crate::layercap::note_sp(&l, u, "@charge", n); } }
        let cost = self.skill_sp_cost(u);
        let s = sk(self, u);
        s.charges = crate::jsmath::max(0.0, crate::jsmath::min(s.max_charges, s.charges + n));
        if s.charges >= s.max_charges { s.sp = cost; }
    }
}
