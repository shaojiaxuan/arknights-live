//! server/sim/battle/status.js + buffs.js STATUS: addBuff (refresh rules) / removeBuff, the per-tick buff pass (onTick,
//! expiry, natural regeneration), catalogue statuses (applyStatus) and "同名效果取最高".
use super::hooks::Ctx;
use super::unit::*;
use super::Battle;
use serde_json::Value;
use std::rc::Rc;

/// the mods(value) of a 同名效果取最高 effect
pub type ValMods = Rc<dyn Fn(Option<f64>) -> Option<Mods>>;
pub const RESIST_STATUSES: [&str; 14] = ["stun", "freeze", "cold", "sleep", "fear", "tremble", "attract", "levitate", "bind", "silence", "disarm", "sluggish", "slow", "groundbind"];
pub const COLD_FREEZE_DURATION: f64 = 3.0;
pub const LEVITATE_HALF_WEIGHT: f64 = 3.0;
pub const RESIST_DEFAULT: f64 = 0.5;
pub const RESIST_PALSY_DECAY: f64 = 5.0;

/// a STATUS catalogue entry
pub struct StatusTpl { pub flags: Option<Flags>, pub mods: Option<fn(Option<f64>) -> Option<Mods>>, pub fixed_mods: Option<Mods>, pub valued: Option<f64>, pub immune: Option<&'static str>, pub enemy_only_mods: bool, pub palsy: bool, pub attract: bool }
fn clamp01(v: f64) -> f64 { if v < 0.0 { 0.0 } else if v > 1.0 { 1.0 } else { v } }
fn m1(k: &str, v: f64) -> Option<Mods> { Some(vec![(k.to_string(), v)]) }
pub fn status_tpl(key: &str) -> Option<StatusTpl> {
    let extra = |name| crate::realfix::on(crate::realfix::STATUSIMMUNE).then_some(name);
    let t = |flags: &[&str], immune: Option<&'static str>| StatusTpl { flags: if flags.is_empty() { None } else { Some(Flags::of(flags)) }, mods: None, fixed_mods: None, valued: None, immune, enemy_only_mods: false, palsy: false, attract: false };
    Some(match key {
        "stun" => t(&["stun", "noBlock"], Some("stun")),
        "freeze" => StatusTpl { fixed_mods: m1("resFlat", -15.0), enemy_only_mods: true, ..t(&["freeze", "stun"], Some("frozen")) },
        "cold" => StatusTpl { fixed_mods: m1("aspd", -30.0), ..t(&["cold"], None) },
        "sleep" => t(&["sleep", "noBlock"], Some("sleep")),
        "slow" => StatusTpl { mods: Some(|v| m1("moveMul", 1.0 - clamp01(v.unwrap_or(0.5)))), valued: Some(0.5), ..t(&[], None) },
        "sluggish" => StatusTpl { fixed_mods: m1("moveMul", 0.2), ..t(&[], None) },
        "bind" => StatusTpl { fixed_mods: m1("moveMul", 0.0), ..t(&["bind", "noMove"], None) },
        "fragile" => StatusTpl { mods: Some(|v| m1("dmgTakenMul", 1.0 + v.unwrap_or(0.3))), valued: Some(0.3), ..t(&[], None) },
        "artsFragile" => StatusTpl { mods: Some(|v| m1("artsTakenMul", 1.0 + v.unwrap_or(0.3))), valued: Some(0.3), ..t(&[], None) },
        "physFragile" => StatusTpl { mods: Some(|v| m1("physTakenMul", 1.0 + v.unwrap_or(0.3))), valued: Some(0.3), ..t(&[], None) },
        "elemFragile" => StatusTpl { mods: Some(|v| m1("elementalTakenMul", 1.0 + v.unwrap_or(0.2))), valued: Some(0.2), ..t(&[], None) },
        "silence" => t(&["silence"], Some("silence")),
        "fear" => t(&["fear", "unblockable"], Some("feared")),
        "tremble" => t(&["tremble"], Some("feared")),
        "disarm" => t(&["disarm"], extra("disarmedcombat")),
        "stealth" => t(&["stealth"], None),
        "camou" => t(&["camou"], None),
        "reveal" => t(&["reveal"], None),
        "invulnerable" => t(&["invulnerable"], None),
        "levitate" => t(&["levitate", "stun", "unblockable", "noDisplace"], Some("levitate")),
        "groundbind" => StatusTpl { fixed_mods: m1("moveMul", 0.0), ..t(&["groundbind", "noMove"], extra("groundbound")) },
        "palsy" => StatusTpl { palsy: true, ..t(&[], Some("palsy")) },
        "taunt" => StatusTpl { mods: Some(|v| m1("taunt", v.unwrap_or(1.0))), ..t(&[], None) },
        "weaken" => StatusTpl { mods: Some(|v| m1("atkMul", 1.0 - clamp01(v.unwrap_or(0.3)))), valued: Some(0.3), ..t(&[], None) },
        "aspdDown" => StatusTpl { mods: Some(|v| m1("aspd", v.unwrap_or(-30.0))), valued: Some(-30.0), ..t(&[], None) },
        "defDown" => StatusTpl { mods: Some(|v| m1("defMul", 1.0 - clamp01(v.unwrap_or(0.3)))), valued: Some(0.3), ..t(&[], None) },
        "resDown" => StatusTpl { mods: Some(|v| m1("resFlat", -v.unwrap_or(20.0))), valued: Some(20.0), ..t(&[], None) },
        "unblockable" => t(&["unblockable"], None),
        "attract" => StatusTpl { attract: true, ..t(&["attract", "unblockable"], extra("attract")) },
        // 抵抗: valued (strongest wins), no mods; the buff loses one 麻痹 stack every RESIST_PALSY_DECAY s (valued_buff)
        "resist" => StatusTpl { mods: Some(|_v| None), valued: Some(RESIST_DEFAULT), ..t(&[], None) },
        "burnBurst" | "neuralBurst" | "necrosisBurst" | "apoptosisBurst" | "erosionBurst" | "angerBurst" => t(&["burstLock"], None),
        _ => return None,
    })
}

/// applyStatus opts
#[derive(Default, Clone)]
pub struct StatusOpts { pub duration: Option<f64>, pub source: Option<UId>, pub value: Option<f64>, pub force: bool, pub refresh: Option<Refresh>, pub point: Option<Value>, pub resist_applied: bool, pub stack_as: Option<f64>, pub reenter: bool, pub ignore_select: bool }

impl Battle {
    pub fn add_buff(&mut self, unit: UId, b: BuffSpec) -> Option<BuffRef> {
        if !self.units[unit].alive && !b.allow_dead { return None; }
        self.buff_seq += 1;
        let mut buff = make_buff(&b, self.buff_seq);
        if let Some(ft) = b.first_tick.filter(|x| x.is_finite() && *x >= 0.0) { if buff.interval > 0.0 { buff.first_at = Some(self.time + ft); } }
        let idx = self.units[unit].buffs.iter().position(|x| x.borrow().key == buff.key);
        if let (Some(i), true) = (idx, buff.refresh != Refresh::Independent) {
            let old = self.units[unit].buffs[i].clone();
            match buff.refresh {
                Refresh::Keep => return Some(old),
                Refresh::Stack => {
                    { let mut o = old.borrow_mut();
                      o.stacks = (o.stacks + buff.stacks).min(o.max_stacks.max(buff.max_stacks));
                      o.max_stacks = o.max_stacks.max(buff.max_stacks); o.time_left = buff.duration; o.duration = buff.duration;
                      if buff.mods.is_some() { o.mods = buff.mods.clone(); } if buff.flags.is_some() { o.flags = buff.flags; } }
                    self.units[unit].mark_dirty();
                    return Some(old);
                }
                Refresh::Extend => {
                    { let mut o = old.borrow_mut();
                      o.time_left = o.time_left.max(buff.duration); o.duration = o.duration.max(buff.duration);
                      if buff.mods.is_some() { o.mods = buff.mods.clone(); } if buff.flags.is_some() { o.flags = buff.flags; }
                      if buff.shield > o.shield { o.shield = buff.shield; } if buff.shield_hits > o.shield_hits { o.shield_hits = buff.shield_hits; } }
                    self.units[unit].mark_dirty();
                    return Some(old);
                }
                _ => { let r = Rc::new(std::cell::RefCell::new(buff)); self.units[unit].buffs[i] = r.clone(); self.units[unit].mark_dirty(); return Some(r); }
            }
        }
        if buff.refresh == Refresh::Independent {
            let same: Vec<(u64, BuffRef)> = self.units[unit].buffs.iter().filter(|x| x.borrow().key == buff.key).map(|x| (x.borrow().seq, x.clone())).collect();
            if same.len() as f64 >= buff.max_stacks {
                let oldest = same.iter().fold(&same[0], |a, c| if a.0 < c.0 { a } else { c }).1.clone();
                let i = self.units[unit].buffs.iter().position(|x| Rc::ptr_eq(x, &oldest)).unwrap();
                self.remove_buff_at(unit, i, true);
            }
        }
        let vis = buff.visible || buff.status.is_some();
        let r = Rc::new(std::cell::RefCell::new(buff));
        self.units[unit].buffs.push(r.clone());
        self.units[unit].mark_dirty();
        let _ = vis; // status events are display only
        Some(r)
    }
    /// removeBuff(unit, key)
    pub fn remove_buff_key(&mut self, unit: UId, key: &str) -> usize {
        let matches: Vec<BuffRef> = self.units[unit].buffs.iter().filter(|b| b.borrow().key == key).cloned().rev().collect();
        let mut n = 0;
        for b in matches { if let Some(i) = self.units[unit].buffs.iter().position(|x| Rc::ptr_eq(x, &b)) { self.remove_buff_at(unit, i, true); n += 1; } }
        n
    }
    /// removeBuff(unit, buff)
    pub fn remove_buff(&mut self, unit: UId, b: &BuffRef) -> usize {
        match self.units[unit].buffs.iter().position(|x| Rc::ptr_eq(x, b)) { Some(i) => { self.remove_buff_at(unit, i, true); 1 } None => 0 }
    }
    pub fn remove_buff_at(&mut self, unit: UId, i: usize, call_remove: bool) {
        if i >= self.units[unit].buffs.len() { return; }
        let b = self.units[unit].buffs.remove(i);
        self.units[unit].mark_dirty();
        if call_remove { if let Some(f) = b.borrow().on_remove.clone() { self.safe("buff.onRemove", |bt| f(bt, unit, &b, 0.0)); } }
    }
    /// _tickBuffs(dt)
    #[inline(never)] pub fn tick_buffs(&mut self, dt: f64) {
        let n = self.units.len();
        for i in 0..n {
            if !self.units[i].alive || self.units[i].removed { continue; }
            // fast path: no onTick and nothing expiring this tick — the loop below would only count each timer down
            // (no callback runs, the list does not change), so do that in place
            let quiet = !self.units[i].buffs.is_empty() && self.units[i].buffs.iter().all(|b| { let x = b.borrow(); x.on_tick.is_none() && (x.time_left == f64::INFINITY || x.time_left - dt > 1e-9) });
            if quiet {
                for b in &self.units[i].buffs { let mut x = b.borrow_mut(); if x.time_left != f64::INFINITY { x.time_left -= dt; } }
            } else if !self.units[i].buffs.is_empty() {
                // a snapshot of the list (the callbacks may add / remove buffs); the buffer is reused across units / ticks
                let mut arr: Vec<BuffRef> = std::mem::take(&mut self.buff_scratch);
                arr.clear(); arr.extend(self.units[i].buffs.iter().cloned());
                for b in arr.drain(..) {
                    if !self.units[i].alive { break; }
                    if !self.units[i].buffs.iter().any(|x| Rc::ptr_eq(x, &b)) { continue; }
                    let on_tick = b.borrow().on_tick.clone();
                    if let Some(f) = on_tick {
                        let interval = b.borrow().interval;
                        let first = b.borrow().first_at;
                        if interval > 0.0 && first.is_some() {
                            if self.time + 1e-9 >= first.unwrap() { { let mut bm = b.borrow_mut(); bm.first_at = None; bm.acc = 0.0; } self.safe("buff.onTick", |bt| f(bt, i, &b, interval)); }
                        } else if interval > 0.0 {
                            b.borrow_mut().acc += dt;
                            let mut k = 0;
                            while b.borrow().acc >= interval - 1e-9 && k < 8 { k += 1; b.borrow_mut().acc -= interval; self.safe("buff.onTick", |bt| f(bt, i, &b, interval)); }
                        } else { self.safe("buff.onTick", |bt| f(bt, i, &b, dt)); }
                    }
                    let tl = b.borrow().time_left;
                    if tl != f64::INFINITY {
                        b.borrow_mut().time_left -= dt;
                        if b.borrow().time_left <= 1e-9 {
                            if let Some(j) = self.units[i].buffs.iter().position(|x| Rc::ptr_eq(x, &b)) {
                                self.remove_buff_at(i, j, false);
                                if let Some(f) = b.borrow().on_expire.clone() { self.safe("buff.onExpire", |bt| f(bt, i, &b, 0.0)); }
                            }
                        }
                    }
                }
                self.buff_scratch = arr;
            }
            // natural HP regeneration
            if self.units[i].alive && self.units[i].deployed && !self.units[i].boss_pool {
                let regen = self.units[i].s().hp_regen;
                let mh = self.units[i].s().max_hp;
                if regen > 0.0 && self.units[i].hp < mh {
                    self.units[i].regen_acc += regen * dt;
                    let acc = self.units[i].regen_acc;
                    let mh = self.units[i].s().max_hp;
                    if acc >= 1.0 || self.units[i].hp + acc >= mh {
                        self.heal(i, i, acc, super::attack::HealOpts { self_: true, silent: true, regen: true, ..Default::default() });
                        self.units[i].regen_acc = 0.0;
                    }
                }
            }
        }
    }
    /// resistOf(unit)
    pub fn resist_of(&self, unit: UId) -> f64 {
        let mut r: f64 = 0.0;
        for b in &self.units[unit].buffs {
            let b = b.borrow();
            if b.status.as_deref() != Some("resist") { continue; }
            let v = b.data.get("value").and_then(|x| x.as_f64()).filter(|x| x.is_finite()).unwrap_or(RESIST_DEFAULT);
            if v > r { r = v; }
        }
        r.min(0.95)
    }
    /// applyStatus(target, key, opts)
    pub fn apply_status(&mut self, target: UId, key: &str, opts: StatusOpts) -> bool {
        if !self.units[target].alive { return false; }
        let src = opts.source;
        if let Some(s) = src { if self.units[s].side != self.units[target].side { let f = self.units[target].s().flags; if f.has("invulnerable") && f.has("untargetable") { return false; } } }
        // a ground enemy's status never lands on an airborne 起飞 ally (evadesGround) unless opts.ignoreSelect
        if !opts.ignore_select && self.units[target].s().flags.has("liftoff") && self.evades_ground(src, target) { return false; }
        let tpl = match status_tpl(key) { Some(t) => t, None => todo!("applyStatus with a non-catalogue key {}", key) };
        let mut duration = opts.duration.unwrap_or(f64::INFINITY);
        let mut value = opts.value;
        if !(duration > 0.0) { return false; }
        if !opts.force { if let Some(im) = tpl.immune { if self.units[target].def.immune_has(im) { return false; } } }
        if !opts.force && self.units[target].side == Side::Enemy
            && matches!(key, "stun" | "freeze" | "levitate" | "fear" | "sleep")
            && self.units[target].find_buff(super::content::DIGEST).is_some() { return false; }
        if key == "levitate" { let fl = self.units[target].s().flags; if (self.units[target].motion == "FLY" && !fl.has("groundbind")) || fl.has("levitate") { return false; } }
        if self.has_hook("beforeStatus") {
            let mut c = Ctx { source: opts.source, target: Some(target), status: Some(key.into()), duration, value: value.map(|v| v.into()).unwrap_or(Value::Null), ..Default::default() };
            self.emit("beforeStatus", &mut c);
            if c.cancel || !self.units[target].alive { return false; }
            let d = c.duration;
            if d == f64::INFINITY || (d.is_finite() && d > 0.0) { duration = d; } else if d.is_finite() && d <= 0.0 { return false; }
            value = c.value.as_f64();
        }
        if RESIST_STATUSES.contains(&key) && !opts.resist_applied { let rv = self.resist_of(target); if rv > 0.0 { duration *= 1.0 - rv; } }
        if (key == "levitate" || key == "groundbind") && self.units[target].s().mass_level > LEVITATE_HALF_WEIGHT { duration /= 2.0; }
        if !(duration > 0.0) { return false; }
        if key == "cold" && self.units[target].find_buff("cold").is_some() && !self.units[target].def.immune_has("frozen") {
            // 友方寒冷 pairs into 冻结 for the longer of the two durations; on an enemy the pair BECOMES the freeze
            let prev = self.units[target].find_buff("cold").unwrap().borrow().time_left;
            let spans: Vec<f64> = [prev, duration].into_iter().filter(|t| *t == f64::INFINITY || (t.is_finite() && *t > 0.0)).collect();
            let freeze_for = if spans.is_empty() { COLD_FREEZE_DURATION } else { spans.iter().copied().fold(f64::NEG_INFINITY, crate::jsmath::max) };
            let froze = self.apply_status(target, "freeze", StatusOpts { duration: Some(freeze_for), source: opts.source, force: opts.force, resist_applied: !spans.is_empty(), ..Default::default() });
            if !self.units[target].alive { return false; }
            if froze && self.units[target].side == Side::Enemy { self.remove_buff_key(target, "cold"); return true; }
        }
        let source = opts.source;
        let mut entered = true;
        if !opts.reenter { for b in &self.units[target].buffs { let b = b.borrow(); if b.status.as_deref().unwrap_or(&b.key) == key { entered = false; break; } } }
        if tpl.palsy {
            // palsyBuff(value ?? 1): stacks, ≤ PALSY_MAX (3)
            let n = value.unwrap_or(1.0); let n = if n.is_finite() { n } else { 1.0 };
            let mut bs = BuffSpec::new("palsy"); bs.refresh = Some(Refresh::Stack); bs.stacks = Some(crate::jsmath::max(1.0, crate::jsmath::min(3.0, n.floor()))); bs.max_stacks = Some(3.0);
            bs.visible = true; bs.status = Some("palsy".into()); bs.duration = Some(duration); bs.source = source;
            self.add_buff(target, bs);
        }
        else if tpl.valued.is_some() && tpl.mods.is_some() && opts.refresh.is_none() {
            if opts.stack_as.is_some() { todo!("valued status stackAs"); }
            let v = value.unwrap_or(tpl.valued.unwrap());
            self.apply_valued_status(target, key, tpl.mods.unwrap(), tpl.flags, tpl.valued.unwrap(), duration, v, source);
        }
        else {
            let is_enemy = self.units[target].side == Side::Enemy;
            let mods = if tpl.enemy_only_mods && !is_enemy { None } else if let Some(f) = tpl.mods { f(value) } else { tpl.fixed_mods.clone() };
            let mut bs = BuffSpec::new(key);
            bs.duration = Some(duration); bs.refresh = Some(opts.refresh.unwrap_or(Refresh::Extend)); bs.mods = mods; bs.flags = tpl.flags;
            bs.status = Some(key.into()); bs.visible = true; bs.source = source;
            let b = self.add_buff(target, bs);
            if tpl.attract { if let Some(bf) = &b { let pt = opts.point.clone(); self.set_attract_point(bf, pt.as_ref(), source); } }
            if key == "fear" && is_enemy { if let Some(bf) = &b { super::fear::stamp_fear(self, target, bf, source); } }
        }
        if let Some(f) = tpl.flags {
            let side = self.units[target].side;
            if side == Side::Enemy && (f.has("levitate") || f.has("unblockable") || f.has("fear") || f.has("sleep")) { self.unblock(target); }
            if side == Side::Ally && f.has("noBlock") { self.release_blocked(target); }
        }
        if self.has_hook("statusApplied") {
            let mut c = Ctx { source, target: Some(target), status: Some(key.into()), duration, value: value.map(|v| v.into()).unwrap_or(Value::Null), entered, ..Default::default() };
            self.emit("statusApplied", &mut c);
        }
        true
    }
    /// _applyValuedStatus(target, key, tpl, duration, value, source): "同名效果取最高" — the strongest value holds, weaker
    /// applications wait in `data.tail` (decreasing strength, increasing expiry) and resume at the stronger one's end
    /// applyStrongest(target, key, { duration, value, mods, source }): the plain (non-status) "同名效果取最高"
    pub fn apply_strongest(&mut self, target: UId, key: &str, duration: f64, value: f64, mods: ValMods, source: Option<UId>) -> bool {
        if !self.units[target].alive || !(duration > 0.0) || !value.is_finite() { return false; }
        self.apply_valued(target, key, mods, None, value, duration, value, source, true);
        true
    }
    pub fn apply_valued_status(&mut self, target: UId, key: &str, mods: fn(Option<f64>) -> Option<Mods>, flags: Option<Flags>, valued: f64, duration: f64, value: f64, source: Option<UId>) {
        self.apply_valued(target, key, Rc::new(mods), flags, valued, duration, value, source, false)
    }
    fn apply_valued(&mut self, target: UId, key: &str, mods: ValMods, flags: Option<Flags>, valued: f64, duration: f64, value: f64, source: Option<UId>, plain: bool) {
        let old = self.units[target].buffs.iter().find(|b| { let b = b.borrow(); b.key == key && (plain || b.status.as_deref() == Some(key)) }).cloned();
        let old = match old { None => { let bs = valued_buff(key, mods.clone(), flags, valued, value, duration, Value::Null, source, plain); self.add_buff(target, bs); return; } Some(o) => o };
        let strength = |v: f64| v.abs();
        let (old_v, old_end, old_tail, old_left) = { let b = old.borrow(); (b.data.get("value").and_then(|x| x.as_f64()).filter(|x| x.is_finite()).unwrap_or(valued), self.time + b.time_left, b.data.get("tail").cloned().unwrap_or(Value::Null), b.time_left) };
        let new_end = self.time + duration;
        if strength(value) > strength(old_v) + 1e-12 {
            let tail = tail_after(&serde_json::json!({ "value": old_v, "until": old_end, "tail": old_tail }), new_end);
            let bs = valued_buff(key, mods.clone(), flags, valued, value, duration, tail, source, plain);
            self.add_buff(target, bs);
        } else if strength(value) < strength(old_v) - 1e-12 {
            if new_end > old_end { let t = insert_tail(&old_tail, serde_json::json!({ "value": value, "until": new_end })); let mut b = old.borrow_mut(); b.data.insert("value".into(), old_v.into()); b.data.insert("tail".into(), t); }
        } else if duration > old_left {
            let mut b = old.borrow_mut();
            b.time_left = duration; b.duration = crate::jsmath::max(b.duration, duration);
            b.data.insert("tail".into(), tail_after(&old_tail, new_end));
        }
    }
}

fn tail_until(t: &Value) -> f64 { t.get("until").and_then(|x| x.as_f64()).unwrap_or(f64::NAN) }
/// after(tail, until): drop the waiting effects that end by `until`
fn tail_after(tail: &Value, until: f64) -> Value {
    let mut t = tail;
    while !t.is_null() && tail_until(t) <= until { t = t.get("tail").unwrap_or(&Value::Null); }
    t.clone()
}
/// insertTail(tail, incoming)
fn insert_tail(tail: &Value, incoming: Value) -> Value {
    if tail.is_null() { return incoming; }
    let sv = |x: &Value| x.get("value").and_then(|v| v.as_f64()).unwrap_or(f64::NAN).abs();
    let diff = sv(&incoming) - sv(tail);
    let with_tail = |base: &Value, t: Value| { let mut o = base.as_object().cloned().unwrap_or_default(); o.insert("tail".into(), t); Value::Object(o) };
    if diff > 1e-12 { let t = tail_after(tail, tail_until(&incoming)); return with_tail(&incoming, t); }
    if diff < -1e-12 {
        if tail_until(&incoming) <= tail_until(tail) { return tail.clone(); }
        let rest = insert_tail(tail.get("tail").unwrap_or(&Value::Null), incoming);
        return with_tail(tail, rest);
    }
    let kept = if tail_until(&incoming) > tail_until(tail) { incoming } else { tail.clone() };
    let t = tail_after(tail.get("tail").unwrap_or(&Value::Null), tail_until(&kept));
    with_tail(&kept, t)
}
/// make(v, dur, tail): the status buff of one strength, resuming its tail on expiry
fn valued_buff(key: &str, mods: ValMods, flags: Option<Flags>, valued: f64, v: f64, dur: f64, tail: Value, source: Option<UId>, plain: bool) -> BuffSpec {
    let mut bs = BuffSpec::new(key);
    bs.duration = Some(dur); bs.refresh = Some(Refresh::Replace); bs.mods = (mods)(Some(v)); bs.flags = flags; bs.status = if plain { None } else { Some(key.into()) }; bs.visible = !plain; bs.source = source;
    bs.data.insert("value".into(), v.into()); bs.data.insert("tail".into(), tail);
    if key == "resist" && !plain {
        // STATUS.resist.buff: { interval: RESIST_PALSY_DECAY, onTick: resistPalsyDecay }
        bs.interval = RESIST_PALSY_DECAY;
        bs.on_tick = Some(Rc::new(|bt: &mut Battle, unit: UId, _b: &BuffRef, _dt: f64| {
            let p = match bt.units[unit].find_buff("palsy") { Some(p) => p, None => return };
            let left = { let mut x = p.borrow_mut(); x.stacks -= 1.0; x.stacks };
            if left <= 0.0 { bt.remove_buff(unit, &p); } else { bt.units[unit].mark_dirty(); }
        }));
    }
    let k = key.to_string();
    bs.on_expire = Some(Rc::new(move |bt: &mut Battle, unit: UId, buff: &BuffRef, _dt: f64| {
        let tail = buff.borrow().data.get("tail").cloned().unwrap_or(Value::Null);
        let t = tail_after(&tail, bt.time + 1e-6);
        if !t.is_null() && bt.units[unit].alive {
            let tv = t.get("value").and_then(|x| x.as_f64()).unwrap_or(valued);
            let bs = valued_buff(&k, mods.clone(), flags, valued, tv, tail_until(&t) - bt.time, t.get("tail").cloned().unwrap_or(Value::Null), source, plain);
            bt.add_buff(unit, bs);
        }
    }));
    bs
}

impl Battle {
    /// _setAttractPoint(target, buff, point, source): the 诱导 target tile (the point, else the source's position), inside the rect
    pub fn set_attract_point(&mut self, buff: &BuffRef, point: Option<&Value>, source: Option<UId>) {
        let fin = |v: Option<&Value>| v.and_then(|x| x.as_f64()).filter(|x| x.is_finite());
        let mut rc: Option<(f64, f64)> = None;
        if let Some(Value::Array(a)) = point { if let (Some(r), Some(c)) = (fin(a.first()), fin(a.get(1))) { rc = Some((r, c)); } }
        if rc.is_none() { if let Some(Value::Object(o)) = point { if let (Some(x), Some(y)) = (fin(o.get("x")), fin(o.get("y"))) { rc = Some((y, x)); } } }
        if rc.is_none() { if let Some(s) = source { let (x, y) = (self.units[s].x, self.units[s].y); if x.is_finite() && y.is_finite() { rc = Some((y, x)); } } }
        let (r, c) = match rc { Some(p) => p, None => { let mut bf = buff.borrow_mut(); if !crate::jsv::truthy(bf.data.get("attract")) { bf.data.insert("attract".into(), Value::Null); } return; } };
        let rect = self.rect;
        let r = crate::jsmath::max(rect.r0 as f64, crate::jsmath::min(rect.r1 as f64, crate::jsmath::round(r)));
        let c = crate::jsmath::max(rect.c0 as f64, crate::jsmath::min(rect.c1 as f64, crate::jsmath::round(c)));
        buff.borrow_mut().data.insert("attract".into(), serde_json::json!({ "r": r, "c": c, "pts": null, "i": 0, "ver": -1 }));
    }
}
