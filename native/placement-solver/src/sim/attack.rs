//! server/sim/attack.js + attack/{helpers,calculation,hit,effects,health,heal,legacy}.js and battle/combat.js:
//! the damage pipeline (dealDamage → resolveDamage → injury effects → applyHpDecrease) and healing.
use super::hooks::Ctx;
use super::unit::*;
use super::Battle;
use std::cell::RefCell;
use std::rc::Rc;
use serde_json::Value;

pub const MIN_DAMAGE_RATIO: f64 = 0.05;

/// a damage request (the legacy positional `dmg` object content and the engine pass)
#[derive(Clone, Default)]
pub struct DmgOpts {
    pub amount: f64, pub typ: String, pub is_attack: bool, pub is_skill: bool, pub is_splash: bool, pub is_projectile: bool,
    pub tags: Vec<String>, pub attack_id: u64, pub mul: Option<f64>, pub no_sp: bool, pub ignore_sleep: bool, pub ignore_select: bool,
    pub can_dodge: Option<bool>, pub sourceless: bool, pub def_ignore_pct: f64,
    /// object-form requests: attackType (default NORMAL there), applyWay, calculation stage
    pub attack_type: Option<String>, pub apply_way: Option<String>, pub calculation: Option<String>,
    /// the element of an 'element' (gauge) or 'elemental' (元素伤害) instance
    pub element: Option<String>,
    /// request.origin: the damage this instance rides on (玛恩纳 counts the kills of his attack's carried damage by it)
    pub origin: Option<Rc<RefCell<DamageInfo>>>,
}
/// DamageInfo (makeDamageInfo)
#[derive(Clone, Debug, Default)]
pub struct DamageInfo {
    pub amount: f64, pub typ: String, pub element: Option<String>, pub atk_scale: f64, pub def_ignore_flat: f64, pub def_ignore_pct: f64,
    pub res_ignore_flat: f64, pub res_ignore_pct: f64, pub mul: f64, pub can_dodge: bool, pub apply_way: String, pub attack_type: String,
    pub is_skill: bool, pub is_splash: bool, pub is_attack: bool, pub is_projectile: bool, pub tags: Vec<String>, pub cancel: bool,
    pub no_sp: bool, pub ignore_sleep: bool, pub ignore_select: bool, pub sourceless: bool, pub attack_id: u64, pub silent: bool,
    pub calculation: Option<String>, pub missed: bool, pub origin: Option<Rc<RefCell<DamageInfo>>>,
}
pub fn make_damage_info(d: &DmgOpts) -> DamageInfo {
    let typ = if d.typ.is_empty() { "phys".to_string() } else { d.typ.clone() };
    let apply_way = d.apply_way.clone().unwrap_or_else(|| if d.is_projectile { "RANGED" } else if d.is_attack { "MELEE" } else { "NONE" }.to_string());
    let attack_type = d.attack_type.clone().unwrap_or_else(|| if d.is_splash { "SPLASH" } else if d.tags.iter().any(|t| t == "dot" || t == "necrosis" || t == "apoptosis") { "BUFF" } else { "NORMAL" }.to_string());
    DamageInfo {
        amount: if d.amount.is_finite() { d.amount } else { 0.0 }, can_dodge: d.can_dodge.unwrap_or(typ != "element"), sourceless: d.sourceless, typ, atk_scale: 1.0, mul: d.mul.unwrap_or(1.0),
        apply_way, attack_type, is_skill: d.is_skill, is_splash: d.is_splash, is_attack: d.is_attack, is_projectile: d.is_projectile,
        tags: d.tags.clone(), no_sp: d.no_sp, ignore_sleep: d.ignore_sleep, ignore_select: d.ignore_select, attack_id: d.attack_id, calculation: d.calculation.clone(), element: d.element.clone(), def_ignore_pct: d.def_ignore_pct, origin: d.origin.clone(), ..Default::default()
    }
}
/// the keys of `Unit.elem`, in its JS order (units.js; constants.js ELEMENTS, the plugin list, has the first five only —
/// 狂躁 `rampage` came with 规程 V3_1_1)
pub const ELEMENTS: [&str; 6] = ["burn", "neural", "necrosis", "apoptosis", "erosion", "rampage"];
pub fn elem_idx(el: &str) -> Option<usize> { ELEMENTS.iter().position(|x| *x == el) }
fn clamp01(v: f64) -> f64 { if v < 0.0 { 0.0 } else if v > 1.0 { 1.0 } else { v } }
/// mitigate(amount, type, stats, ign)
pub fn mitigate(amount: f64, typ: &str, s: &Stats, dif: f64, dip: f64, rif: f64, rip: f64, elemental_res: f64) -> f64 {
    if crate::realfix::on(crate::realfix::FPDAMAGE) {
        if let Some(hit) = super::fixed::mitigate(amount, typ, s, dif, dip, rif, rip, elemental_res) { return hit; }
    }
    match typ {
        "phys" => { let eff = crate::jsmath::max(0.0, s.def - dif) * (1.0 - clamp01(dip)); crate::jsmath::max(amount - eff, MIN_DAMAGE_RATIO * amount) }
        "arts" => { let eff = crate::jsmath::max(0.0, s.res - rif) * (1.0 - clamp01(rip)); crate::jsmath::max(amount * (1.0 - crate::jsmath::min(100.0, eff) / 100.0), MIN_DAMAGE_RATIO * amount) }
        "elemental" => { let d = crate::jsmath::max(0.0, crate::jsmath::min(100.0, if elemental_res.is_finite() { elemental_res } else { 0.0 })); crate::jsmath::max(amount * (1.0 - d / 100.0), MIN_DAMAGE_RATIO * amount) }
        _ => amount,
    }
}
fn ep_dmg_res(b: &Battle, t: UId) -> f64 { match &b.units[t].def { Def::Enemy(d) => d.ep_damage_resistance, _ => 0.0 } }

/// the injury(event) of a buff: { source, target, buff, amount, type, block() }
/// the observeInjury event: a value snapshot of the instance after the observer's own step
type OnApplied = RefCell<Vec<(Rc<RefCell<DamageInfo>>, Rc<dyn Fn(&mut Battle)>)>>;
pub struct ObserveEvent { pub source: Option<UId>, pub credit: Option<UId>, pub target: UId, pub buff: BuffRef, pub amount: f64, pub typ: String, pub dmg: Rc<RefCell<DamageInfo>>, pub cancelled: bool }
pub struct InjuryEvent { pub source: Option<UId>, pub target: UId, pub buff: BuffRef, pub amount: f64, pub typ: String, pub dmg: Rc<RefCell<DamageInfo>>, pub cancelled: bool, pub rest: f64,
    /// defer(callback): cleanup that runs after this instance settles (settleEffects), even when it is cancelled
    pub after: Vec<Rc<dyn Fn(&mut Battle)>>,
    /// the instance's credit (the 'dodge' hook's attacker) and its dodgeMode (damageDodgeMode: 'normal' | 'ignore' | 'uncancellable')
    pub credit: Option<UId>, pub dodge_mode: String }
impl InjuryEvent {
    pub fn defer(&mut self, f: Rc<dyn Fn(&mut Battle)>) { self.after.push(f); }
    /// block(probability): cancels the instance (true when it did)
    pub fn block(&mut self, b: &mut Battle, prob: Option<f64>) -> bool {
        if self.cancelled || !(self.rest > 0.0) { return false; }
        if let Some(p) = prob { if !(p.is_finite() && p > 0.0 && b.rng.next() < p.min(1.0)) { return false; } }
        self.cancelled = true; self.rest = 0.0;
        if b.has_hook("block") { todo!("block hook"); }
        true
    }
    /// dodge(probability): the instance's dodge (effects.js `dodge`; hit.js onDodge emits 'dodge'); without a probability it
    /// always succeeds (no draw). True when it dodged (under 'uncancellable' the damage stays).
    pub fn dodge(&mut self, b: &mut Battle, prob: Option<f64>) -> bool {
        if self.cancelled || !(self.rest > 0.0) || self.dodge_mode == "ignore" { return false; }
        if let Some(p) = prob { if !(p.is_finite() && p > 0.0 && b.rng.next() < p.min(1.0)) { return false; } }
        let cancelled = self.dodge_mode != "uncancellable";
        if cancelled { self.cancelled = true; self.rest = 0.0; }
        if b.has_hook("dodge") { let mut c = Ctx { source: self.source, target: Some(self.target), attacker: self.credit, info: Some(self.dmg.clone()), cancel: cancelled, ..Default::default() }; b.emit("dodge", &mut c); }
        true
    }
}

/// a reserved transfer share's apply(amount, tags)
pub type TransferFn = Rc<dyn Fn(&mut Battle, f64, &[String])>;
/// transfer.js ctx.transfers: { base, entries: [{ amount, tag, apply }] }
#[derive(Clone)]
pub struct Transfers { pub base: f64, pub entries: Vec<(f64, String, TransferFn)> }
/// transfer.js reserveTransfer(ctx, ratio, tag, apply): take min(amount, base × ratio) off an hpDamage ctx for `apply`
/// (once per tag); the shares run after the hook, before the hit's own HP decrease
pub fn reserve_transfer(c: &mut Ctx, ratio: f64, tag: &str, apply: TransferFn) -> f64 {
    if !(c.amount > 0.0) || !(ratio > 0.0) { return 0.0; }
    let g = c.transfers.get_or_insert_with(|| Rc::new(RefCell::new(Transfers { base: c.amount, entries: vec![] }))).clone();
    if g.borrow().entries.iter().any(|e| e.1 == tag) { return 0.0; }
    let amount = c.amount.min(g.borrow().base * ratio.min(1.0));
    c.amount -= amount;
    g.borrow_mut().entries.push((amount, tag.to_string(), apply));
    amount
}

/// heal(…, opts); `lifesteal`: an item's lifesteal (汲取者之喙 / 之镰, upstream f5135bb3 opts.lifesteal) — only 遥 S2 reads it,
/// under SH_DEV_FIXES=haruka
#[derive(Default, Clone)]
pub struct HealOpts { pub self_: bool, pub silent: bool, pub regen: bool, pub restore: bool, pub ignore_heal_free: bool, pub overheal: bool, pub hot: bool, pub aura: bool, pub skill_heal: bool, pub lifesteal: bool }

impl Battle {
    /// element.js gaugeMax (Unit): leaders 2000, else 1000
    pub fn gauge_max(&self, u: UId) -> f64 { let x = &self.units[u]; if x.is_enemy_entity() && (x.is_boss || matches!(&x.def, Def::Enemy(d) if d.rank == "BOSS")) { 2000.0 } else { 1000.0 } }
    pub fn burst_locked(&mut self, t: UId) -> bool {
        if let Some(Value::Object(p)) = &self.units[t].burst_pending { if p.values().any(|v| v.as_bool() == Some(true)) { return true; } }
        self.units[t].s().flags.has("burstLock")
    }
    /// element.js applyElement(battle, ctx): fill the target's gauge (× elemTakenMul × (1 − 损伤抗性)); a full one bursts
    pub fn apply_element(&mut self, source: Option<UId>, credit: Option<UId>, target: UId, dmg: &Rc<RefCell<DamageInfo>>) -> f64 {
        let el = match dmg.borrow().element.clone() { Some(e) => e, None => return 0.0 };
        let i = match elem_idx(&el) { Some(i) => i, None => return 0.0 };
        if !self.has_hp(target) { return 0.0; }
        let d0 = dmg.borrow().clone();
        if self.units[target].s().flags.has("invulnerable") || self.sleep_blocks(target, source, &d0) { return 0.0; }
        if self.units[target].s().flags.has("liftoff") && !d0.ignore_select && self.evades_ground(source, target) { return 0.0; }
        if self.burst_locked(target) { return 0.0; }
        if self.has_hook("elementHit") {
            let mut c = Ctx { source, credit, target: Some(target), info: Some(dmg.clone()), ..Default::default() }; c.extra.insert("credit".into(), credit.map(|x| (x as u64).into()).unwrap_or(Value::Null));
            self.emit("elementHit", &mut c);
            if dmg.borrow().cancel || !self.units[target].alive || !self.units[target].deployed || self.burst_locked(target) { return 0.0; }
            if dmg.borrow().typ != "element" { let sl = dmg.borrow().sourceless; return self.resolve_damage(if sl { None } else { source }, credit, target, dmg.clone()); }
        }
        let d0 = dmg.borrow().clone();
        let max = self.gauge_max(target);
        let res = match &self.units[target].def { Def::Enemy(d) => d.ep_resistance, _ => 0.0 };
        let intake = self.units[target].s().elem_taken_mul * crate::jsmath::max(MIN_DAMAGE_RATIO, 1.0 - clamp01(res / 100.0));
        let amt = d0.amount * d0.mul * intake;
        if !(amt > 0.0) || !amt.is_finite() { return 0.0; }
        let before = self.units[target].elem[i];
        self.units[target].elem[i] = crate::jsmath::min(max, before + amt);
        if self.has_hook("modifierApplied") {
            let mut c = Ctx { source, credit, target: Some(target), amount: amt, info: Some(dmg.clone()), ..Default::default() };
            c.extra.insert("kind".into(), "elementDamage".into()); c.extra.insert("gaugeAdded".into(), (self.units[target].elem[i] - before).into());
            self.emit("modifierApplied", &mut c);
        }
        if self.has_hook("damaged") { let mut c = Ctx { source, credit, target: Some(target), amount: amt, info: Some(dmg.clone()), ..Default::default() }; c.extra.insert("type".into(), "element".into()); c.extra.insert("credit".into(), credit.map(|x| (x as u64).into()).unwrap_or(Value::Null)); self.emit("damaged", &mut c); }
        if self.has_hook("elementApplied") { todo!("elementApplied hook"); }
        if self.units[target].elem[i] >= max && self.units[target].alive { self.element_burst(source, target, &el, credit); }
        amt
    }
    /// element.js healElement(target, amount, el): recover element gauges (every one, in ELEMENTS order, without `el`)
    pub fn heal_element(&mut self, target: UId, amount: f64, el: Option<&str>) -> f64 {
        if self.burst_locked(target) || !(amount > 0.0) { return 0.0; }
        let mut removed = 0.0;
        let idx: Vec<usize> = match el { Some(e) => elem_idx(e).into_iter().collect(), None => (0..6).collect() };
        for i in idx { let take = crate::jsmath::min(self.units[target].elem[i], amount); if take > 0.0 { self.units[target].elem[i] -= take; removed += take; } }
        removed
    }
    /// element.js elementBurst(battle, source, target, el, credit)
    pub fn element_burst(&mut self, source: Option<UId>, target: UId, el: &str, credit: Option<UId>) {
        if elem_idx(el).is_none() || !self.units[target].alive || self.burst_locked(target) { return; }
        let set = |b: &mut Battle, on: bool| { let p = b.units[target].burst_pending.get_or_insert_with(|| Value::Object(Default::default())); if let Value::Object(m) = p { m.insert(el.to_string(), on.into()); } };
        set(self, true);
        self.resolve_burst(source, target, el, credit);
        set(self, false);
    }
    fn resolve_burst(&mut self, source: Option<UId>, target: UId, el: &str, credit: Option<UId>) {
        let i = elem_idx(el).unwrap();
        self.units[target].elem[i] = self.gauge_max(target);
        if self.has_hook("elementBurst") { let mut c = Ctx { source, credit, target: Some(target), ..Default::default() }; c.extra.insert("element".into(), el.into()); c.extra.insert("credit".into(), credit.map(|x| (x as u64).into()).unwrap_or(Value::Null)); self.emit("elementBurst", &mut c); }
        let reset: BuffFn = Rc::new(|b: &mut Battle, u: UId, _bf: &BuffRef, _dt: f64| { b.units[u].elem = [0.0; 6]; });
        if !self.units[target].alive { self.units[target].elem = [0.0; 6]; return; }
        let el_s = el.to_string();
        let hit = move |b: &mut Battle, amount: f64, typ: &str, no_sp: bool, attack_type: Option<&str>, dot: bool| {
            let mut tags = vec!["burst".to_string(), el_s.clone()]; if dot { tags.push("dot".into()); }
            let d = Rc::new(RefCell::new(make_damage_info(&DmgOpts { amount, typ: typ.into(), element: Some(el_s.clone()), tags, no_sp, sourceless: true, attack_type: Some(attack_type.unwrap_or("NORMAL").into()), ..Default::default() })));
            b.resolve_damage(None, credit, target, d);
        };
        let lock = |b: &mut Battle, dur: f64, mods: Option<Mods>, extra_flags: &[&str], interval: f64, on_tick: Option<BuffFn>| {
            if !(dur > 0.0) { b.units[target].elem = [0.0; 6]; return; }
            let mut fl = vec!["burstLock"]; fl.extend_from_slice(extra_flags);
            let mut bs = BuffSpec::new(&format!("{}Burst", el)); bs.duration = Some(dur); bs.visible = true; bs.on_expire = Some(reset.clone()); bs.on_remove = Some(reset.clone());
            bs.mods = mods; bs.flags = Some(Flags::of(&fl)); bs.interval = interval; bs.on_tick = on_tick;
            b.add_buff(target, bs);
        };
        let enemy = self.units[target].is_enemy_entity();
        match el {
            // ELEMENT.necrosis (both sides): 12 s of ATK −20 % and 100 source-less true BUFF damage per second
            "necrosis" => lock(self, 12.0, Some(vec![("atkMul".into(), 1.0 - 0.2)]), &[], 1.0, Some(Rc::new(move |b: &mut Battle, _u: UId, _bf: &BuffRef, _dt: f64| {
                let d = Rc::new(RefCell::new(make_damage_info(&DmgOpts { amount: 100.0, typ: "true".into(), attack_type: Some("BUFF".into()), tags: vec!["burst".into(), "necrosis".into()], sourceless: true, ..Default::default() })));
                b.resolve_damage(None, credit, target, d);
            }))),
            "burn" => { if enemy { lock(self, 10.0, Some(vec![("resFlat".into(), -20.0)]), &[], 0.0, None); hit(self, 7000.0, "elemental", false, None, false); } else { lock(self, 10.0, Some(vec![("resFlat".into(), -20.0)]), &[], 0.0, None); hit(self, 1200.0, "arts", false, None, false); } }
            "erosion" => {
                let (dur, def, dmg, typ) = if enemy { (8.0, 120.0, 5000.0, "elemental") } else { (10.0, 100.0, 800.0, "phys") };
                lock(self, dur, None, &[], 0.0, None);
                let mut bs = BuffSpec::new("erosionDown"); bs.refresh = Some(Refresh::Stack); bs.stacks = Some(1.0); bs.max_stacks = Some(1e6); bs.mods = Some(vec![("defFlat".into(), -def)]); bs.visible = true; self.add_buff(target, bs);
                hit(self, dmg, typ, false, None, false);
            }
            "apoptosis" => {
                if enemy {
                    let h2 = hit.clone();
                    lock(self, 15.0, Some(vec![("atkMul".into(), 0.5)]), &[], 1.0, Some(Rc::new(move |b: &mut Battle, u: UId, bf: &BuffRef, _dt: f64| {
                        let tl = bf.borrow().time_left; bf.borrow_mut().mods = Some(vec![("atkMul".into(), 1.0 - 0.5 * crate::jsmath::max(0.0, tl) / 15.0)]);
                        b.units[u].mark_dirty();
                        h2(b, 800.0, "elemental", true, Some("BUFF"), true);
                    })));
                } else {
                    // 15 s of 阻回 (noSp) + 静默, −1 official SP (setSpTotal) and 100 arts damage per second
                    let h2 = hit.clone();
                    lock(self, 15.0, None, &["silence", "noSp"], 1.0, Some(Rc::new(move |b: &mut Battle, u: UId, _bf: &BuffRef, _dt: f64| {
                        let ok = match b.units[u].skill.as_ref() { Some(s) => !s.no_skill && s.kind != "passive" && !(s.active && s.is_timed()), None => false };
                        if ok { let t = b.skill_sp_total(u); if t > 0.0 { b.skill_set_sp_total(u, crate::jsmath::max(0.0, t - 1.0)); } }
                        h2(b, 100.0, "arts", true, Some("BUFF"), true);
                    })));
                }
            }
            "neural" => {
                lock(self, 10.0, None, &[], 0.0, None);
                if enemy {
                    self.apply_status(target, "palsy", super::status::StatusOpts { value: Some(3.0), source, ..Default::default() });
                    if self.units[target].alive { hit(self, 6000.0, "elemental", false, None, false); }
                } else {
                    self.apply_status(target, "stun", super::status::StatusOpts { duration: Some(10.0), source, force: true, ..Default::default() });
                    if self.units[target].alive { hit(self, 1000.0, "true", false, None, false); }
                }
            }
            // ELEMENT.rampage (狂躁): 15 s of ASPD + and one hit a second, the first one second after the burst
            "rampage" => {
                if enemy {
                    // 元素伤害 X from 160, +130 before each hit, never 受击回复 (noSp)
                    let x = Rc::new(std::cell::Cell::new(160.0));
                    let h2 = hit.clone();
                    lock(self, 15.0, Some(vec![("aspd".into(), 20.0)]), &[], 1.0, Some(Rc::new(move |b: &mut Battle, _u: UId, _bf: &BuffRef, _dt: f64| {
                        x.set(x.get() + 130.0);
                        h2(b, x.get(), "elemental", true, Some("BUFF"), true);
                    })));
                } else {
                    // operators: true damage X (the lock's data x, from 100), raised by rampageCounter, at most 600; 受击回复 kept
                    self.rampage_counter();
                    let h2 = hit.clone();
                    let mut bs = BuffSpec::new("rampageBurst"); bs.duration = Some(15.0); bs.visible = true; bs.on_expire = Some(reset.clone()); bs.on_remove = Some(reset.clone());
                    bs.mods = Some(vec![("aspd".into(), 50.0)]); bs.flags = Some(Flags::of(&["burstLock"])); bs.interval = 1.0;
                    bs.data.insert("x".into(), 100.0.into()); bs.data.insert("step".into(), 50.0.into()); bs.data.insert("max".into(), 600.0.into());
                    // SH_DEV_FIXES=rampage (upstream 3fb192b2, r104 §37.485): ep_break_anger_char is a plain NoSourceDamage — PURE,
                    // attack type NORMAL, no dot tag (it counts for 受击 SP and can open a TAKE_DAMAGE skill like any hit). Off =
                    // ad43be96's tick: attack type BUFF with the dot tag (the enemy side keeps those: BleedingDamagePerSec).
                    let plain = crate::devfix::on(crate::devfix::RAMPAGE);
                    bs.on_tick = Some(Rc::new(move |b: &mut Battle, _u: UId, bf: &BuffRef, _dt: f64| {
                        let x = bf.borrow().data.get("x").and_then(|v| v.as_f64()).unwrap_or(100.0);
                        if plain { h2(b, crate::jsmath::min(600.0, x), "true", false, None, false); } else { h2(b, crate::jsmath::min(600.0, x), "true", false, Some("BUFF"), true); }
                    }));
                    self.add_buff(target, bs);
                }
            }
            o => todo!("element burst {}", o),
        }
    }
    /// element.js rampageCounter(battle): 狂躁 on an operator — X (the rampageBurst buff's data) grows by `step` (at most
    /// `max`) on each `attack` / `skillStart` of the bursting unit; registered once per battle, at the first such burst
    fn rampage_counter(&mut self) {
        if crate::jsv::truthy(self.mem.get("_rampageCounter")) { return; }
        self.mem.insert("_rampageCounter".into(), true.into());
        fn bump(b: &mut Battle, u: Option<UId>) {
            let u = match u { Some(u) => u, None => return };
            let bf = match b.units[u].find_buff("rampageBurst") { Some(x) => x, None => return };
            let mut bm = bf.borrow_mut();
            let x = bm.data.get("x").and_then(|v| v.as_f64());
            let step = bm.data.get("step").and_then(|v| v.as_f64()).unwrap_or(f64::NAN);
            let max = bm.data.get("max").and_then(|v| v.as_f64()).unwrap_or(f64::NAN);
            if let Some(x) = x.filter(|x| x.is_finite()) { bm.data.insert("x".into(), crate::jsmath::min(max, x + step).into()); }
        }
        self.on("attack", Rc::new(|b: &mut Battle, c: &mut Ctx| bump(b, c.attacker)), 0.0, super::hooks::Owner::None, false);
        // SH_DEV_FIXES=rampage (upstream 02a798fc / 3fb192b2, §37.485): the ramp follows the unit's attack events only — once
        // per attack, skill attacks and heals included, no step at a skill's start [ASSUMED upstream]. Off = ad43be96: a step
        // on each skillStart too.
        if !crate::devfix::on(crate::devfix::RAMPAGE) { self.on("skillStart", Rc::new(|b: &mut Battle, c: &mut Ctx| bump(b, c.unit)), 0.0, super::hooks::Owner::None, false); }
    }
    /// dealDamage(source, target, dmg, opts) (legacy positional)
    pub fn deal_damage(&mut self, source: Option<UId>, target: UId, d: DmgOpts) -> f64 {
        { let t = &self.units[target]; if !t.alive || t.removed || t.hidden || !t.deployed { return 0.0; } }
        let dmg = Rc::new(RefCell::new(make_damage_info(&d)));
        // legacyDamage: a sourceless instance hides its source from the hooks (source null) but keeps it as the credit
        let src = if d.sourceless { None } else { source };
        self.resolve_damage(src, source, target, dmg)
    }
    fn sleep_blocks(&mut self, t: UId, src: Option<UId>, dmg: &DamageInfo) -> bool {
        self.units[t].s().flags.has("sleep") && !dmg.ignore_sleep && !src.and_then(|s| self.units[s].profile.as_ref().map(|p| p.hit_sleep)).unwrap_or(false)
    }
    /// resolveDamage(battle, { source, credit, target, dmg })
    pub fn resolve_damage(&mut self, source: Option<UId>, credit: Option<UId>, target: UId, dmg: Rc<RefCell<DamageInfo>>) -> f64 {
        { let t = &self.units[target]; if !t.alive || t.removed || t.hidden || !t.deployed { return 0.0; } }
        if dmg.borrow().typ == "element" { return self.apply_element(source, credit, target, &dmg); }
        let inv = self.units[target].s().flags.has("invulnerable");
        let d0 = dmg.borrow().clone();
        if inv || self.sleep_blocks(target, source, &d0) { return 0.0; }
        if self.units[target].s().flags.has("liftoff") && !d0.ignore_select && self.evades_ground(source, target) { return 0.0; }
        let mk = |b: &Battle| Ctx { source, credit, target: Some(target), info: Some(dmg.clone()), ..Default::default() }.tap(|c| { let _ = b; c.extra.insert("credit".into(), credit.map(|x| (x as u64).into()).unwrap_or(serde_json::Value::Null)); });
        if self.has_hook("hit") {
            let mut c = mk(self); self.emit("hit", &mut c);
            if dmg.borrow().cancel || !self.units[target].alive || !self.units[target].deployed { return 0.0; }
            if dmg.borrow().typ == "element" { return self.apply_element(source, credit, target, &dmg); }
            let d1 = dmg.borrow().clone();
            if self.units[target].s().flags.has("invulnerable") || self.sleep_blocks(target, source, &d1) { return 0.0; }
        }
        if dmg.borrow().calculation.as_deref() != Some("resolved") {
            if source.is_some() && dmg.borrow().calculation.as_deref() != Some("precomputed") && self.has_hook("damageCalculate") {
                let mut c = mk(self); self.emit("damageCalculate", &mut c);
                if dmg.borrow().cancel || !self.units[target].alive || !self.units[target].deployed { return 0.0; }
            }
            if self.has_hook("damageCalculateTarget") {
                let mut c = mk(self); self.emit("damageCalculateTarget", &mut c);
                if dmg.borrow().cancel || !self.units[target].alive || !self.units[target].deployed { return 0.0; }
            }
            if dmg.borrow().typ == "element" { return self.apply_element(source, credit, target, &dmg); }
            let aaa = self.units[target].s().arts_attack_addition;
            { let mut d = dmg.borrow_mut(); if d.typ == "arts" && aaa.is_finite() { d.amount += aaa; } }
            let d2 = dmg.borrow().clone();
            if self.units[target].s().flags.has("invulnerable") || self.sleep_blocks(target, source, &d2) { return 0.0; }
        }
        let typ = dmg.borrow().typ.clone();
        let ts = self.units[target].s().clone();
        let ss = source.map(|s| self.units[s].s().clone());
        let mut fin = self.calculate_base_damage(&dmg.borrow(), &typ, &ts, ss.as_ref(), target);
        if self.has_hook("damageOutput") {
            let mut c = mk(self); c.amount = fin; self.emit("damageOutput", &mut c);
            fin = if c.amount.is_finite() { crate::jsmath::max(0.0, c.amount) } else { 0.0 };
            if dmg.borrow().cancel || !self.units[target].alive || !self.units[target].deployed { return 0.0; }
        }
        let expected = { let d = dmg.borrow(); let base = mitigate(d.amount, &typ, &ts, 0.0, 0.0, 0.0, 0.0, if typ == "elemental" { ep_dmg_res(self, target) } else { 0.0 }); let mul = if d.mul.is_finite() { d.mul } else { 1.0 }; let e = base * mul; if e.is_finite() && e > 0.0 { e } else { 0.0 } };
        let _ = expected;
        if source.is_some() && self.has_hook("damageBeforeApply") {
            let mut c = mk(self); c.amount = fin; self.emit("damageBeforeApply", &mut c);
            fin = if c.amount.is_finite() { crate::jsmath::max(0.0, c.amount) } else { 0.0 };
            if dmg.borrow().cancel || !self.units[target].alive || !self.units[target].deployed { return 0.0; }
        }
        if self.has_hook("damageApplying") {
            let mut c = mk(self); c.amount = fin; self.emit("damageApplying", &mut c);
            fin = if c.amount.is_finite() { crate::jsmath::max(0.0, c.amount) } else { 0.0 };
            if dmg.borrow().cancel || !self.units[target].alive || !self.units[target].deployed { return 0.0; }
        }
        let ts2 = self.units[target].s().clone();
        // calculation.js estimateTargetDamage: the general and the typed damage-taken multipliers (741428e3)
        let estimate = {
            let typed = match typ.as_str() { "phys" => ts2.phys_taken_mul, "arts" => ts2.arts_taken_mul, "elemental" => ts2.elemental_taken_mul, _ => ts2.true_taken_mul };
            let mul = (if typ == "elemental" { 1.0 } else { ts2.dmg_taken_mul }) * typed;
            let f = fin * mul; if f > 0.0 && f.is_finite() { f } else { 0.0 }
        };
        if estimate > 0.0 && self.leader_hit_cancelled(target, estimate) { return 0.0; }
        // injury effects, then the HP decrease
        let dodge_mode = { let d = dmg.borrow(); if d.can_dodge { "normal" } else { "ignore" }.to_string() };
        let (rest, cancelled, notify_zero, after) = self.injury_effects(target, fin, &typ, &dodge_mode, source, credit, &dmg);
        // settleEffects: apply, then the deferred cleanups whatever happened
        let r = if cancelled && !notify_zero { 0.0 } else { self.apply_damage(source, credit, target, dmg, rest) };
        for f in after { self.safe("injury.cleanup", |bt| f(bt)); }
        r
    }
    fn calculate_base_damage(&self, d: &DamageInfo, typ: &str, ts: &Stats, ss: Option<&Stats>, target: UId) -> f64 {
        let mut fin = if d.calculation.as_deref() == Some("resolved") { d.amount } else {
            mitigate(d.amount, typ, ts, d.def_ignore_flat + ss.map(|s| s.def_ignore_flat).unwrap_or(0.0), d.def_ignore_pct + ss.map(|s| s.def_ignore_pct).unwrap_or(0.0),
                d.res_ignore_flat + ss.map(|s| s.res_ignore_flat).unwrap_or(0.0), d.res_ignore_pct + ss.map(|s| s.res_ignore_pct).unwrap_or(0.0),
                if typ == "elemental" { ep_dmg_res(self, target) } else { 0.0 })
        };
        let mut mul = d.mul;
        if let (Some(s), false) = (ss, d.calculation.as_deref() == Some("resolved")) { mul *= s.dmg_dealt_mul * if typ == "phys" { s.phys_dealt_mul } else if typ == "arts" { s.arts_dealt_mul } else { 1.0 }; }
        fin *= mul;
        if fin > 0.0 && fin.is_finite() { fin } else { 0.0 }
    }
    /// injuryEffects(battle, target, amount, type, { dodgeMode }) → (rest, cancelled, notifyZero)
    fn injury_effects(&mut self, target: UId, amount: f64, typ: &str, dodge_mode: &str, source: Option<UId>, credit: Option<UId>, dmg: &Rc<RefCell<DamageInfo>>) -> (f64, bool, bool, Vec<Rc<dyn Fn(&mut Battle)>>) {
        let mut rest = amount; let mut changed = false; let mut cancelled = false; let mut notify_zero = false;
        let mut after: Vec<Rc<dyn Fn(&mut Battle)>> = vec![];
        let taken_key = match typ { "phys" => "physTakenMul", "arts" => "artsTakenMul", "elemental" => "elementalTakenMul", _ => "trueTakenMul" };
        let has_mod = |b: &Buff, k: &str| b.mods.as_ref().map(|m| m.iter().any(|x| x.0 == k)).unwrap_or(false);
        let modv = |b: &Buff, k: &str| b.mods.as_ref().and_then(|m| m.iter().find(|x| x.0 == k).map(|x| x.1));
        let mut buffs: Vec<BuffRef> = self.units[target].buffs.iter().filter(|b| { let b = b.borrow();
            b.injury.is_some() || b.observe_injury.is_some() || dr_of(&b, typ) > 0.0 || b.shield_hits > 0.0 || b.shield > 0.0
            || modv(&b, "dodgePhys").map(|x| x > 0.0).unwrap_or(false) || modv(&b, "dodgeArts").map(|x| x > 0.0).unwrap_or(false)
            || has_mod(&b, "dmgTakenMul") || has_mod(&b, taken_key) || b.injury_fn.is_some() || b.observe_fn.is_some() }).cloned().collect();
        buffs.sort_by(|a, b| { let (a, b) = (a.borrow(), b.borrow()); super::queries::js_chain(&[b.injury_priority - a.injury_priority, a.seq as f64 - b.seq as f64]) });
        if buffs.iter().any(|b| { let b = b.borrow(); b.injury.is_some() || b.observe_injury.is_some() }) { todo!("injury callbacks (Value form)"); }
        // PRTS 伤害减免: per name (reductionGroup, else the key) only the strongest reduction of this type subtracts
        let mut strongest: Vec<(String, BuffRef, f64)> = vec![];
        for buff in &buffs {
            let (v, name) = { let b = buff.borrow(); (dr_of(&b, typ), b.reduction_group.clone().unwrap_or_else(|| b.key.clone())) };
            if !(v > 0.0) || !v.is_finite() { continue; }
            match strongest.iter_mut().find(|x| x.0 == name) { Some(h) => { if v > h.2 { h.1 = buff.clone(); h.2 = v; } } None => strongest.push((name, buff.clone(), v)) }
        }
        for buff in &buffs {
            if !self.units[target].buffs.iter().any(|x| Rc::ptr_eq(x, buff)) { continue; }
            if rest > 0.0 && !cancelled {
                let mut consumed = false;
                let (mult, stacks) = { let b = buff.borrow(); let m = |k: &str| modv(&b, k).filter(|x| x.is_finite()).unwrap_or(1.0); ((if typ == "elemental" { 1.0 } else { m("dmgTakenMul") }) * m(taken_key), b.stacks) };
                let mut i = 0.0; while i < stacks { rest *= mult; i += 1.0; }
                if !rest.is_finite() || rest < 0.0 { rest = 0.0; }
                if let Some(h) = strongest.iter().find(|x| Rc::ptr_eq(&x.1, buff)) { rest = crate::jsmath::max(0.0, rest - h.2); }
                let before_shield = rest;
                let _ = before_shield;
                { let mut b = buff.borrow_mut();
                  let absorbs = match &b.shield_type { None | Some(serde_json::Value::Null) => true, Some(serde_json::Value::Array(a)) => a.iter().any(|x| x.as_str() == Some(typ)), Some(v) => v.as_str() == Some(typ) };
                  if rest > 0.0 && absorbs && b.shield_hits > 0.0 { b.shield_hits -= 1.0; rest = 0.0; changed = true; consumed = true; }
                  else if rest > 0.0 && absorbs && b.shield > 0.0 { let take = b.shield.min(rest); b.shield -= take; rest -= take; if b.shield <= 1e-9 { b.shield = 0.0; } changed = true; consumed = true; } }
                if consumed && !(rest > 0.0) { cancelled = true; notify_zero = true; if self.has_hook("block") { todo!("block hook"); } }
                let remove = { let b = buff.borrow(); consumed && !b.keep_empty_shield && !(b.shield > 0.0) && !(b.shield_hits > 0.0) && b.mods.is_none() && b.flags.is_none() && b.injury_fn.is_none() && b.observe_fn.is_none() && b.damage_reduction.is_none() };
                if remove { let i = self.units[target].buffs.iter().position(|x| Rc::ptr_eq(x, buff)).unwrap(); self.remove_buff_at(target, i, true); }
                let inj = buff.borrow().injury_fn.clone();
                if let (true, Some(f)) = (rest > 0.0, inj) {
                    let mut ev = InjuryEvent { source, target, buff: buff.clone(), amount: rest, typ: typ.to_string(), dmg: dmg.clone(), cancelled, rest, after: vec![], credit, dodge_mode: dodge_mode.to_string() };
                    self.safe("injury", |bt| f(bt, &mut ev));
                    after.extend(ev.after.drain(..));
                    cancelled = ev.cancelled;
                    rest = if cancelled { 0.0 } else if ev.amount.is_finite() { crate::jsmath::max(0.0, ev.amount) } else { 0.0 };
                }
                let prob = { let b = buff.borrow(); match typ { "phys" => modv(&b, "dodgePhys"), "arts" => modv(&b, "dodgeArts"), _ => None }.unwrap_or(0.0) };
                if rest > 0.0 && !cancelled && prob > 0.0 {
                    let mut k = 0.0;
                    while k < stacks {
                        k += 1.0;
                        if cancelled || !(rest > 0.0) || dodge_mode == "ignore" { break; }
                        if !(prob.is_finite() && prob > 0.0 && self.rng.next() < prob.min(1.0)) { continue; }
                        cancelled = dodge_mode != "uncancellable";
                        if cancelled { rest = 0.0; }
                        // emit('dodge', { source, target, dmg, credit, cancelled }): credit → ctx.attacker, cancelled → ctx.cancel
                        if self.has_hook("dodge") { let mut c = Ctx { source, target: Some(target), attacker: credit, info: Some(dmg.clone()), cancel: cancelled, ..Default::default() }; self.emit("dodge", &mut c); }
                        break;
                    }
                }
            }
            let obs = buff.borrow().observe_fn.clone();
            if let Some(f) = obs {
                let ev = ObserveEvent { source, credit, target, buff: buff.clone(), amount: rest, typ: typ.to_string(), dmg: dmg.clone(), cancelled };
                self.safe("injury.observe", |bt| f(bt, &ev));
            }
        }
        if changed { self.units[target].mark_dirty(); }
        (rest, cancelled, notify_zero, after)
    }
    fn apply_damage(&mut self, source: Option<UId>, credit: Option<UId>, target: UId, dmg: Rc<RefCell<DamageInfo>>, mut fin: f64) -> f64 {
        if fin > 0.0 && self.has_hook("hpDamage") {
            let mut c = Ctx { source, credit, target: Some(target), amount: fin, info: Some(dmg.clone()), ..Default::default() };
            self.emit("hpDamage", &mut c);
            if c.amount.is_finite() { fin = crate::jsmath::max(0.0, fin.min(c.amount)); }
            // transfer.js applyTransfers(battle, ctx): every reserved share, with the hit's tags and every share's tag
            if let Some(tr) = c.transfers.take() {
                let entries: Vec<(f64, String, TransferFn)> = tr.borrow().entries.clone();
                let mut tags: Vec<String> = vec![];
                for t in dmg.borrow().tags.iter().cloned().chain(entries.iter().map(|e| e.1.clone())) { if !tags.contains(&t) { tags.push(t); } }
                for (amount, _tag, f) in entries { self.safe("transfer", |bt| f(bt, amount, &tags)); }
            }
        }
        self.apply_hp_decrease(source, credit, target, dmg, fin, true)
    }
    /// applyHpDecrease(battle, ctx, amount, mark)
    pub fn apply_hp_decrease(&mut self, source: Option<UId>, credit: Option<UId>, target: UId, dmg: Rc<RefCell<DamageInfo>>, amount: f64, is_damage: bool) -> f64 {
        if !self.units[target].alive { return 0.0; }
        let mut hp_amount = amount;
        if is_damage && amount > 0.0 {
            let f = self.units[target].s().flags;
            if f.has("hitCount") || f.has("hitCountArts") { let t = dmg.borrow().typ.clone(); hp_amount = if f.has("hitCount") || t == "arts" || t == "true" { 1.0 } else { 0.0 }; }
        }
        let dealt = if self.units[target].boss_pool {
            // Check the final damage as well as the pre-injury estimate. Explicit HP loss
            // (including noHitLimit) remains a separate path.
            if is_damage && crate::realfix::on(crate::realfix::HITROUND) {
                hp_amount = super::boss::integer_hit(hp_amount);
                if hp_amount >= super::boss::BOSS_HIT_LIMIT { return 0.0; }
            }
            self.pool_hp_decrease(credit, target, hp_amount)
        } else {
            let before = self.units[target].hp;
            self.units[target].hp -= hp_amount;
            if self.units[target].hp <= 0.0 {
                self.units[target].hp = 0.0;
                if self.has_hook("fatal") {
                    let mut c = Ctx { unit: Some(target), source, credit, info: Some(dmg.clone()), amount, ..Default::default() };
                    self.emit("fatal", &mut c);
                    if c.extra.get("prevented").and_then(|x| x.as_bool()) == Some(true) && self.units[target].alive { if self.units[target].hp < 1.0 { let mh = self.units[target].s().max_hp; self.units[target].hp = mh.min(1.0); } }
                }
            }
            crate::jsmath::max(0.0, before - crate::jsmath::max(0.0, self.units[target].hp))
        };
        if let Some(c) = credit { if self.units[c].side != self.units[target].side {
            self.units[c].ustats.dmg += dealt;
            if self.units[c].side == Side::Ally { let oid = self.units[c].owner_id.clone(); if oid.is_some() { if let Some(pp) = self.pp(oid.as_deref()) { pp.damage_dealt += dealt; } } }
        } }
        self.units[target].ustats.taken += dealt;
        self.units[target].last_hit_at = self.time;
        let typ = dmg.borrow().typ.clone();
        if dealt > 0.0 && self.has_hook("hpChanged") { let mut c = Ctx { source, credit, target: Some(target), amount, info: Some(dmg.clone()), ..Default::default() }; c.extra.insert("delta".into(), (-dealt).into()); self.emit("hpChanged", &mut c); }
        if is_damage && amount > 0.0 && self.has_hook("modifierApplied") { let mut c = Ctx { source, credit, target: Some(target), amount, info: Some(dmg.clone()), ..Default::default() }; self.emit("modifierApplied", &mut c); }
        if is_damage && amount > 0.0 && self.has_hook("damageApplied") { let mut c = Ctx { source, credit, target: Some(target), amount, info: Some(dmg.clone()), ..Default::default() }; self.emit("damageApplied", &mut c); }
        if self.has_hook("damaged") { let mut c = Ctx { source, credit, target: Some(target), amount, info: Some(dmg.clone()), ..Default::default() }; c.extra.insert("type".into(), typ.clone().into()); self.emit("damaged", &mut c); }
        if self.units[target].side == Side::Ally && self.units[target].skill.is_some() && !dmg.borrow().no_sp && typ != "element" { self.skill_on_damaged(target); }
        let dead = self.hp_gone(target);
        if dead && self.units[target].alive { self.kill(target, credit); }
        // a request's onApplied rider (attack/health.js: after a successful settlement, even of zero points)
        if is_damage && amount > 0.0 {
            let f = self.ext.get("attack:onApplied").cloned().and_then(|x| x.downcast::<OnApplied>().ok()).and_then(|l| { let mut l = l.borrow_mut(); l.iter().position(|x| Rc::ptr_eq(&x.0, &dmg)).map(|i| l.remove(i).1) });
            if let Some(f) = f { self.safe("damage.onApplied", |bt| f(bt)); }
        }
        dealt
    }
    /// dealDamage({ source, credit, target, …, onApplied }): the object request with a rider after its settlement
    pub fn deal_damage_req(&mut self, source: Option<UId>, credit: Option<UId>, target: UId, d: DmgOpts, on_applied: Option<Rc<dyn Fn(&mut Battle)>>) -> f64 {
        { let t = &self.units[target]; if !t.alive || t.removed || t.hidden || !t.deployed { return 0.0; } }
        let dmg = Rc::new(RefCell::new(make_damage_info(&DmgOpts { sourceless: source.is_none(), attack_type: Some(d.attack_type.clone().unwrap_or("NORMAL".into())), ..d })));
        let reg = on_applied.map(|f| {
            if !self.ext.contains_key("attack:onApplied") { self.ext.insert("attack:onApplied", Rc::new(RefCell::new(Vec::<(Rc<RefCell<DamageInfo>>, Rc<dyn Fn(&mut Battle)>)>::new()))); }
            let l = self.ext.get("attack:onApplied").cloned().unwrap().downcast::<OnApplied>().ok().unwrap();
            l.borrow_mut().push((dmg.clone(), f));
            l
        });
        let r = self.resolve_damage(source, credit, target, dmg.clone());
        if let Some(l) = reg { l.borrow_mut().retain(|x| !Rc::ptr_eq(&x.0, &dmg)); }
        r
    }
    /// dealHPLose(target, amount, { source, tags, sourceless }) (legacyHPLose → health.js loseHp): a 流失 of true HP —
    /// no injury effects, no SP; `damaged` still runs
    pub fn deal_hp_lose(&mut self, target: UId, amount: f64, source: Option<UId>, tags: Vec<String>, sourceless: bool) -> f64 {
        self.deal_hp_lose_from(target, amount, source, tags, sourceless, false, None)
    }
    /// legacyHPLose(target, amount, { source, tags, from, sourceless, noHitLimit }): `from` (a damage the loss passes on) adds its
    /// tags and its 无来源
    pub fn deal_hp_lose_from(&mut self, target: UId, amount: f64, source: Option<UId>, tags: Vec<String>, sourceless: bool, no_hit_limit: bool, from: Option<&DamageInfo>) -> f64 {
        if !self.units[target].alive || !(amount > 0.0) || !amount.is_finite() { return 0.0; }
        let mut tg = vec!["hpLoss".to_string()];
        for t in from.map(|f| f.tags.clone()).unwrap_or_default().into_iter().chain(tags) { if !tg.contains(&t) { tg.push(t); } }
        let sourceless = sourceless || from.map(|f| f.sourceless).unwrap_or(false);
        let dmg = Rc::new(RefCell::new(make_damage_info(&DmgOpts { typ: "true".into(), tags: tg, no_sp: true, sourceless, ..Default::default() })));
        if !no_hit_limit && self.leader_hit_cancelled(target, amount) { return 0.0; }
        self.apply_hp_decrease(if sourceless { None } else { source }, source, target, dmg, amount, false)
    }
    /// heal(source, target, amount, opts) (attack/heal.js)
    pub fn heal(&mut self, source: UId, target: UId, amount: f64, o: HealOpts) -> f64 { self.heal_opt(Some(source), target, amount, o) }
    /// heal(source | null, target, amount, opts): a sourceless heal (no healingDealtMul, no healer stats)
    pub fn heal_opt(&mut self, source: Option<UId>, target: UId, amount: f64, o: HealOpts) -> f64 {
        { let t = &self.units[target]; if !t.alive || t.removed || !t.deployed || t.boss_pool { return 0.0; } }
        let restore = o.restore;
        let self_ = source == Some(target) || o.self_;
        let through = source.and_then(|s| self.units[s].profile.as_ref().and_then(|p| p.heal_through.clone()).map(|f| f(self, s, target))).unwrap_or(false);
        let tf = self.units[target].s().flags;
        if !restore && !self_ && ((tf.has("noHeal") && !through) || self.units[target].profile.as_ref().map(|p| p.no_heal).unwrap_or(false)) { return 0.0; }
        let regen = o.regen;
        let bypass = regen || restore;
        if tf.has("healFree") && !bypass && !o.ignore_heal_free && !through { return 0.0; }
        let mut amt = if bypass { amount } else { let sd = match source { Some(s) => self.units[s].s().healing_dealt_mul, None => 1.0 }; let tt = self.units[target].s().healing_taken_mul; amount * sd * tt };
        if !(amt > 0.0) || !amt.is_finite() { return 0.0; }
        if !restore && self.has_hook("heal") {
            let mut c = Ctx { source, target: Some(target), amount: amt, ..Default::default() };
            for (k, on) in [("hot", o.hot), ("aura", o.aura), ("regen", o.regen), ("skillHeal", o.skill_heal), ("self", o.self_), ("lifesteal", o.lifesteal)] { if on { c.extra.insert(k.into(), true.into()); } }
            self.emit("heal", &mut c);
            if !regen { amt = if c.amount.is_finite() { crate::jsmath::max(0.0, c.amount) } else { 0.0 }; }
            if !self.units[target].alive || !self.units[target].deployed { return 0.0; }
        }
        let max = self.units[target].s().max_hp;
        let actual = crate::jsmath::max(0.0, amt.min(max - self.units[target].hp));
        self.units[target].hp = max.min(self.units[target].hp + actual);
        if !restore && o.overheal && amt > actual { todo!("overheal"); }
        if let (Some(source), false) = (source, restore) {
            self.units[source].ustats.heal += actual;
            if self.units[source].side == Side::Ally { let oid = self.units[source].owner_id.clone(); if oid.is_some() { if let Some(pp) = self.pp(oid.as_deref()) { pp.healing_done += actual; } } }
        }
        if actual > 0.0 && self.has_hook("hpChanged") { let mut c = Ctx { source, target: Some(target), amount: actual, ..Default::default() }; c.extra.insert("delta".into(), actual.into()); self.emit("hpChanged", &mut c); }
        if !bypass && amt > 0.0 && self.has_hook("modifierApplied") { let mut c = Ctx { source, target: Some(target), amount: amt, ..Default::default() }; c.extra.insert("kind".into(), "heal".into()); self.emit("modifierApplied", &mut c); }
        actual
    }
}

trait Tap: Sized { fn tap(mut self, f: impl FnOnce(&mut Self)) -> Self { f(&mut self); self } }
impl Tap for Ctx {}

/// buff.damageReduction?.[type] (the 伤害减免 value of one HP damage type)
fn dr_of(b: &Buff, typ: &str) -> f64 { b.damage_reduction.as_ref().and_then(|d| d.get(typ)).and_then(|x| x.as_f64()).unwrap_or(0.0) }
