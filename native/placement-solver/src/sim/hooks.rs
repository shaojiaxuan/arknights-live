//! server/sim/battle/hooks.js: the hook bus (on / off / offOwner / emit), timers (after / every, run at each tick
//! start) and the callback depth guard. Content handlers are Rc closures; their state lives in captured RefCells.
use super::{Battle, UId};
use serde_json::{Map, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// who registered a hook / timer (JS `opts.owner`: a unit or any other object)
#[derive(Clone, Debug, PartialEq)]
pub enum Owner { None, Unit(UId), Tag(Rc<str>) }

/// the event object handlers read and write (JS: a per-event plain object)
#[derive(Default, Clone)]
pub struct Ctx {
    pub unit: Option<UId>, pub source: Option<UId>, pub target: Option<UId>, pub killer: Option<UId>, pub victim: Option<UId>,
    pub enemy: Option<UId>, pub attacker: Option<UId>, pub credit: Option<UId>, pub targets: Vec<UId>, pub initial: bool, pub reason: Option<String>,
    pub dying: bool, pub dt: f64, pub status: Option<String>, pub duration: f64, pub value: Value, pub entered: bool,
    pub cancel: bool, pub stop_propagation: bool, pub keep: bool, pub is_skill: bool, pub amount: f64,
    pub info: Option<Rc<RefCell<super::attack::DamageInfo>>>, pub buff: Option<super::BuffRef>, pub result: Option<Value>,
    pub extra: super::mem::Mem,
    /// hpDamage ctx.transfers (attack/transfer.js reserveTransfer): the shares reserved from this hit
    pub transfers: Option<Rc<RefCell<super::attack::Transfers>>>,
}

pub type HookFn = Rc<dyn Fn(&mut Battle, &mut Ctx)>;
pub struct Hook { pub name: String, pub f: HookFn, pub priority: f64, pub owner: Owner, pub seq: u64, pub removed: Cell<bool>, pub once: bool }
pub type HookRef = Rc<Hook>;

/// FxHash (rustc-hash's): hook names are short ASCII keys looked up on every event
#[derive(Default, Clone, Copy)]
pub struct FxHasher(u64);
impl std::hash::Hasher for FxHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        let mut it = bytes.chunks_exact(8);
        for c in &mut it { h = (h.rotate_left(5) ^ u64::from_le_bytes(c.try_into().unwrap())).wrapping_mul(0x517cc1b727220a95); }
        for &b in it.remainder() { h = (h.rotate_left(5) ^ b as u64).wrapping_mul(0x517cc1b727220a95); }
        self.0 = h;
    }
    #[inline]
    fn write_u8(&mut self, i: u8) { self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x517cc1b727220a95); }
    #[inline]
    fn finish(&self) -> u64 { self.0 }
}
pub type FxBuild = std::hash::BuildHasherDefault<FxHasher>;
/// the hook lists by event name; a list is copy-on-write (emit iterates a snapshot by sharing the Rc — on / off copy
/// it only while an emit holds it)
pub struct Hooks { pub map: HashMap<String, Rc<Vec<HookRef>>, FxBuild> }
impl Default for Hooks { fn default() -> Self { Hooks { map: HashMap::default() } } }
impl Hooks { pub fn has(&self, name: &str) -> bool { self.map.contains_key(name) } }

pub type SchedFn = Rc<dyn Fn(&mut Battle, &SchedRef)>;
pub struct SchedState { pub due: f64, pub cancelled: bool, pub count: u64 }
pub struct Sched { pub f: SchedFn, pub owner: Owner, pub interval: f64, pub seq: u64, pub holds_battle: bool, pub st: Rc<RefCell<SchedState>> }
pub type SchedRef = Rc<RefCell<SchedState>>;

impl Battle {
    /// on(name, fn, { priority, owner, once })
    pub fn on(&mut self, name: &str, f: HookFn, priority: f64, owner: Owner, once: bool) -> HookRef {
        self.hook_seq += 1;
        let h = Rc::new(Hook { name: name.to_string(), f, priority, owner, seq: self.hook_seq, removed: Cell::new(false), once });
        let list = Rc::make_mut(self.hooks.map.entry(name.to_string()).or_default());
        let mut i = list.len();
        while i > 0 && list[i - 1].priority < h.priority { i -= 1; }
        list.insert(i, h.clone());
        h
    }
    /// off(handle)
    pub fn off_handle(&mut self, h: &HookRef) {
        h.removed.set(true);
        if let Some(rc) = self.hooks.map.get_mut(&h.name) {
            if let Some(i) = rc.iter().position(|x| Rc::ptr_eq(x, h)) { Rc::make_mut(rc).remove(i); }
            let empty = rc.is_empty();
            if empty { self.hooks.map.remove(&h.name); }
        }
    }
    /// offOwner(owner): every hook and scheduled callback registered with `owner`
    pub fn off_owner(&mut self, owner: &Owner) {
        let names: Vec<String> = self.hooks.map.keys().cloned().collect();
        for n in names {
            let rc = self.hooks.map.get_mut(&n).unwrap();
            if !rc.iter().any(|h| &h.owner == owner) { continue; }
            let list = Rc::make_mut(rc);
            let mut i = list.len();
            while i > 0 { i -= 1; if &list[i].owner == owner { list[i].removed.set(true); list.remove(i); } }
            if list.is_empty() { self.hooks.map.remove(&n); }
        }
        for s in &self.sched { if &s.owner == owner { s.st.borrow_mut().cancelled = true; } }
    }
    pub fn has_hook(&self, name: &str) -> bool { self.hooks.has(name) }
    /// emit(name, ctx): over a snapshot of the list (handlers may add / remove hooks); depth-guarded
    pub fn emit(&mut self, name: &str, ctx: &mut Ctx) {
        if self.lc_on { crate::layercap::note_event(self, name, ctx); }
        let list = match self.hooks.map.get(name) { Some(l) => Rc::clone(l), None => return };
        if self.emit_depth >= super::MAX_HOOK_DEPTH { self.handler_error(&format!("hookDepth:{}", name)); return; }
        self.emit_depth += 1;
        for h in list.iter() {
            if h.removed.get() { continue; }
            (h.f.clone())(self, ctx);
            if h.once { self.off_handle(h); }
            if ctx.stop_propagation { break; }
        }
        self.emit_depth -= 1;
    }
    /// _safe(fn): a content callback inside the shared depth guard
    pub fn safe<R>(&mut self, label: &str, f: impl FnOnce(&mut Battle) -> R) -> Option<R> {
        if self.emit_depth >= super::MAX_HOOK_DEPTH { self.handler_error(&format!("hookDepth:{}", label)); return None; }
        self.emit_depth += 1;
        let r = f(self);
        self.emit_depth -= 1;
        Some(r)
    }
    /// after(seconds, fn, { owner, holdsBattle })
    pub fn after(&mut self, seconds: f64, f: SchedFn, owner: Owner, holds_battle: bool) -> SchedRef {
        self.sched_seq += 1;
        let st = Rc::new(RefCell::new(SchedState { due: self.time + crate::jsmath::max(0.0, if seconds.is_nan() { 0.0 } else { seconds }), cancelled: false, count: 0 }));
        self.sched.push(Sched { f, owner, interval: 0.0, seq: self.sched_seq, holds_battle, st: st.clone() });
        st
    }
    /// every(seconds, fn, { owner, immediate })
    pub fn every(&mut self, seconds: f64, f: SchedFn, owner: Owner, immediate: bool) -> SchedRef {
        let iv = crate::jsmath::max(self.dt, if seconds.is_nan() || seconds == 0.0 { self.dt } else { seconds });
        self.sched_seq += 1;
        let st = Rc::new(RefCell::new(SchedState { due: self.time + if immediate { 0.0 } else { iv }, cancelled: false, count: 0 }));
        self.sched.push(Sched { f, owner, interval: iv, seq: self.sched_seq, holds_battle: false, st: st.clone() });
        st
    }
    /// _runScheduled()
    #[inline(never)] pub fn run_scheduled(&mut self) {
        if self.sched.is_empty() { return; }
        let now = self.time + 1e-9;
        let mut cancelled = 0;
        let mut due: Vec<(f64, u64, usize)> = vec![];
        for (i, s) in self.sched.iter().enumerate() {
            let st = s.st.borrow();
            if st.cancelled { cancelled += 1; continue; }
            if st.due <= now { due.push((st.due, s.seq, i)); }
        }
        if due.is_empty() { if cancelled > 0 { self.compact_due(); } return; }
        due.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap().then(a.1.cmp(&b.1)));
        let entries: Vec<(SchedFn, f64, SchedRef)> = due.iter().map(|&(_, _, i)| (self.sched[i].f.clone(), self.sched[i].interval, self.sched[i].st.clone())).collect();
        for (f, interval, st) in entries {
            if st.borrow().cancelled { continue; }
            if interval > 0.0 {
                let mut n = 0;
                while st.borrow().due <= now && !st.borrow().cancelled && n < 8 {
                    n += 1;
                    st.borrow_mut().count += 1;
                    let s2 = st.clone();
                    self.safe("every", |b| f(b, &s2));
                    st.borrow_mut().due += interval;
                }
                if st.borrow().due <= now { st.borrow_mut().due = self.time + interval; }
            } else {
                st.borrow_mut().cancelled = true;
                let s2 = st.clone();
                self.safe("after", |b| f(b, &s2));
            }
        }
        self.compact_due();
    }
    fn compact_due(&mut self) { self.sched.retain(|s| !s.st.borrow().cancelled); }
    pub fn has_pending_enemy_schedules(&self) -> bool { self.sched.iter().any(|s| !s.st.borrow().cancelled && s.holds_battle) }
}
