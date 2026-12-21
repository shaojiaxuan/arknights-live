//! kits/ops/chess_char_3_19-vigil.js — 伺夜 (char_427_vigil): the 狼群 援军 (wolfKit), its 战术点形态 (tokens.js
//! installWolfTacticalPoint / wolfReturnNow / wolfTimerReturn), the TAC-Y pack mark, 狼群天性 and S3 领袖的尊严.
//! S1 / S2 (installCall / installGift) are todo. Also the kit of a 狼群 the player placed (content/tokens.js wolfPack,
//! 2026-12-18): wolf_piece_kit.
use super::{num, up, selected_skill_id};
use crate::sim::attack::DmgOpts;
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// textCount(text, /pre(\d+|[一二两三四五])suf/, fallback): the leftmost match, CN digits as their value
pub fn text_count_cn(text: &str, pre: &str, suf: &str, fallback: f64) -> f64 {
    const CN: [(char, f64); 5] = [('一', 1.0), ('二', 2.0), ('两', 2.0), ('三', 3.0), ('四', 4.0)];
    let cn = |c: char| if c == '五' { Some(5.0) } else { CN.iter().find(|x| x.0 == c).map(|x| x.1) };
    for (i, _) in text.char_indices() {
        if !text[i..].starts_with(pre) { continue; }
        let s0 = i + pre.len();
        let rest = &text[s0..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() && rest[digits.len()..].starts_with(suf) {
            let n: f64 = digits.parse().unwrap_or(f64::INFINITY);
            return if n.is_finite() { n.min(64.0) } else { 64.0 };
        }
        if let Some(c) = rest.chars().next() { if let Some(v) = cn(c) { if rest[c.len_utf8()..].starts_with(suf) { return v; } } }
    }
    fallback.max(0.0).min(64.0)
}

struct Tac { seq: u64, timer: Option<SchedRef> }
#[derive(Default)]
struct WolfSt { wolves: f64, ret: bool, tac: Option<Tac>, tac_seq: u64 }
type Wolves = Rc<RefCell<Vec<(UId, Rc<RefCell<WolfSt>>)>>>;

fn st_of(map: &Wolves, w: UId) -> Option<Rc<RefCell<WolfSt>>> { map.borrow().iter().find(|x| x.0 == w).map(|x| x.1.clone()) }
/// tokens.js wolfTacticalPoint(unit): in its 战术点形态 (the seq)
fn tac_seq(b: &Battle, w: UId, st: &Rc<RefCell<WolfSt>>) -> Option<u64> {
    let s = st.borrow();
    match &s.tac { Some(t) if !b.units[w].alive && !b.units[w].removed => Some(t.seq), _ => None }
}
/// wolfOwnerStands(u)
fn owner_stands(b: &Battle, w: UId) -> bool { match b.units[w].owner_unit { None => true, Some(o) => b.units[o].alive && b.units[o].deployed } }

/// tokens.js wolfReturnNow(battle, unit, src)
fn return_now(b: &mut Battle, w: UId, st: &Rc<RefCell<WolfSt>>) -> bool {
    let seq = match tac_seq(b, w, st) { Some(s) => s, None => return false };
    if b.finished || !owner_stands(b, w) { return false; }
    st.borrow_mut().ret = true;
    let ok = b.redeploy(w, true, None, false);
    st.borrow_mut().ret = false;
    if !ok { return false; }
    let t = { let mut s = st.borrow_mut(); if s.tac.as_ref().map(|t| t.seq) == Some(seq) { s.tac.take() } else { None } };
    if let Some(t) = t { if let Some(tm) = t.timer { tm.borrow_mut().cancelled = true; } }
    true
}
/// tokens.js wolfTimerReturn(battle, unit, seq): another try every 0.25 s while its tile is taken
fn timer_return(b: &mut Battle, w: UId, st: Rc<RefCell<WolfSt>>, seq: u64) {
    if tac_seq(b, w, &st) != Some(seq) || b.finished { return; }
    if return_now(b, w, &st) { return; }
    let st2 = st.clone();
    let tm = b.after(0.25, Rc::new(move |bt: &mut Battle, _s: &SchedRef| timer_return(bt, w, st2.clone(), seq)), Owner::Unit(w), false);
    if let Some(t) = st.borrow_mut().tac.as_mut() { t.timer = Some(tm); }
}

/// tokens.js talentWith(def, key)
fn talent_with(def: &Value, key: &str) -> Option<Value> {
    def.get("talents").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|t| t.get("bb").and_then(|bb| bb.get(key)).map(|v| !v.is_null()).unwrap_or(false)).cloned())
}
/// tokens.js wolfShadowInterval(def)
fn shadow_interval(def: &Value) -> f64 {
    let leader = talent_with(def, "vigil_wolf_t_1_enhance[trigger].max_stack_cnt").or_else(|| def.get("talents").and_then(|x| x.get(0)).cloned());
    let lb = leader.and_then(|t| t.get("bb").cloned()).unwrap_or(json!({}));
    let v = lb.get("vigil_wolf_t_1_enhance[trigger].interval").filter(|v| !v.is_null()).or(lb.get("interval"));
    crate::jsmath::max(0.0, num(v, 0.0))
}

fn wolf_kit(map: Wolves, max_wolves: f64, initial: f64) -> Kit {
    let st: Rc<RefCell<WolfSt>> = Default::default();
    let st_h = st.clone();
    let hits_fn: crate::sim::professions::HitsFn = Rc::new(move |_b: &mut Battle, _w: UId, _i: &crate::sim::ai::HitInfo| {
        let n = st_h.borrow().wolves; crate::jsmath::max(1.0, if n == 0.0 || n.is_nan() { 1.0 } else { n })
    });
    let install = Rc::new(move |b: &mut Battle, w: UId| {
        map.borrow_mut().push((w, st.clone()));
        let def = b.units[w].def.op().v.clone();
        let wb = def.get("talents").and_then(|x| x.get(0)).and_then(|t| t.get("bb")).cloned().unwrap_or(json!({}));
        let per = num(wb.get("block_cnt"), num(wb.get("vigil_wolf_t_1_enhance[trigger].block_cnt"), 1.0));
        let grow = shadow_interval(&def);
        let s1 = st.clone();
        let apply: Rc<dyn Fn(&mut Battle)> = Rc::new(move |bt: &mut Battle| {
            let n = s1.borrow().wolves;
            let mut bs = BuffSpec::new("token:wolves"); bs.mods = Some(vec![("blockCnt".into(), per * n)]); bs.allow_dead = true;
            bt.add_buff(w, bs);
        });
        let (s2, ap2) = (st.clone(), apply.clone());
        let add_wolf: Rc<dyn Fn(&mut Battle) -> bool> = Rc::new(move |bt: &mut Battle| {
            if !bt.units[w].alive || s2.borrow().wolves >= max_wolves { return false; }
            s2.borrow_mut().wolves += 1.0;
            ap2(bt);
            true
        });
        // every deployment: the initial count — or one 狼影 back from the 战术点形态 — and a fresh growth cycle
        let (s3, ap3, aw3) = (st.clone(), apply.clone(), add_wolf.clone());
        b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(w) { return; }
            let back = s3.borrow().ret;
            s3.borrow_mut().wolves = if back { 1.0 } else { crate::jsmath::max(1.0, crate::jsmath::min(max_wolves, initial)) };
            ap3(bt);
            let seq = bt.units[w].deploy_seq;
            if grow > 0.0 {
                let aw = aw3.clone();
                bt.every(grow, Rc::new(move |b2: &mut Battle, sched: &SchedRef| {
                    if !b2.units[w].alive || b2.units[w].deploy_seq != seq { sched.borrow_mut().cancelled = true; return; }
                    aw(b2);
                }), Owner::Unit(w), false);
            }
        }), 20.0, Owner::Unit(w), false);
        // fatal with more than one wolf: one is lost, full HP
        let (s4, ap4) = (st.clone(), apply.clone());
        b.on("fatal", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(w) || crate::jsv::truthy(c.extra.get("prevented")) || s4.borrow().wolves <= 1.0 { return; }
            s4.borrow_mut().wolves -= 1.0;
            ap4(bt);
            c.extra.insert("prevented".into(), true.into());
            let mh = bt.units[w].s().max_hp; bt.units[w].hp = mh;
        }), 0.0, Owner::Unit(w), false);
        // installWolfTacticalPoint(battle, w, { onEnter })
        let (s5, ap5) = (st.clone(), apply.clone());
        b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let r = c.reason.as_deref().unwrap_or("");
            if c.unit != Some(w) || bt.finished || !(r == "killed" || r == "retreat" || r == "forcedExit") || !owner_stands(bt, w) { return; }
            bt.units[w].removed = false;
            let t = if shadow_interval(&bt.units[w].def.op().v) != 0.0 { shadow_interval(&bt.units[w].def.op().v) } else { crate::jsmath::max(0.0, bt.units[w].base.respawn_time) };
            let seq = s5.borrow().tac_seq + 1;
            { let mut s = s5.borrow_mut(); s.tac_seq = seq; s.tac = Some(Tac { seq, timer: None }); }
            s5.borrow_mut().wolves = 0.0;
            ap5(bt);
            let s6 = s5.clone();
            let tm = bt.after(t, Rc::new(move |b2: &mut Battle, _s: &SchedRef| timer_return(b2, w, s6.clone(), seq)), Owner::Unit(w), false);
            if let Some(tp) = s5.borrow_mut().tac.as_mut() { tp.timer = Some(tm); }
        }), -10.0, Owner::Unit(w), false);
        let s7 = st.clone();
        b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if tac_seq(bt, w, &s7).is_none() { return; }
            let o = match bt.units[w].owner_unit { Some(o) => o, None => return };
            if c.unit != Some(o) { return; }
            let t = s7.borrow_mut().tac.take();
            if let Some(Tac { timer: Some(tm), .. }) = t { tm.borrow_mut().cancelled = true; }
        }), 0.0, Owner::Unit(w), false);
        // the 精锐 module (token talent damage_scale): the pack takes less damage from the enemies it blocks
        if let Some(m) = def.get("talents").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|t| t.get("bb").and_then(|bb| bb.get("damage_scale")).map(|v| !v.is_null()).unwrap_or(false)).cloned()) {
            let ds = num(m["bb"].get("damage_scale"), 1.0);
            b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.target == Some(w) { if let Some(s) = c.source { if bt.units[s].blocked_by == Some(w) { if let Some(i) = &c.info { i.borrow_mut().mul *= ds; } } } }
            }), 0.0, Owner::Unit(w), false);
        }
    });
    Kit { trait_: Some(ProfileOv { hits_fn: Some(hits_fn), ..Default::default() }), install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- the 狼群 board piece (content/tokens.js wolfPack)
/// tokens.js wolfTacticalPoint(unit) of a 狼群 board piece (its kit below keeps `mem.wolfTac` while the form lasts)
pub fn piece_in_tac(b: &Battle, w: UId) -> bool { crate::jsv::truthy(b.units[w].mem.get("wolfTac")) && !b.units[w].alive && !b.units[w].removed }
/// textCount(text, /初始(两|二|\d+)只/, fallback): the leftmost match (两 / 二 = 2)
fn initial_pack(text: &str, fallback: f64) -> f64 {
    for (i, _) in text.char_indices() {
        if !text[i..].starts_with("初始") { continue; }
        let rest = &text[i + "初始".len()..];
        for cn in ["两", "二"] { if rest.starts_with(cn) && rest[cn.len()..].starts_with("只") { return 2.0; } }
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() && rest[digits.len()..].starts_with("只") { let n: f64 = digits.parse().unwrap_or(f64::INFINITY); return if n.is_finite() { n.min(64.0) } else { 64.0 }; }
    }
    fallback.max(0.0).min(64.0)
}
/// tokens.js wolfPack(bb, raw, def): the kit of a 狼群 the player placed (token_10028_vigil_wolf as a board piece) — its “狼影”
/// (buff `wolf:shadows`: +block and one more bite each, one more every talent interval up to the maximum), a fatal hit costs
/// one 狼影 instead (full HP), the last one puts it in its 战术点形态 (installWolfTacticalPoint: off the fight, its tile
/// kept, back with one 狼影 after the 狼影 interval), the module's damage cut from the enemies it blocks. With a hand-authored
/// 伺夜 kit (managed) 狼群天性 and the S3 bonus are that kit's; the unmanaged forms are here as in tokens.js.
pub fn wolf_piece_kit(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op_rc();
    let def = d.v.clone();
    let leader = talent_with(&def, "vigil_wolf_t_1_enhance[trigger].max_stack_cnt").or_else(|| def.get("talents").and_then(|x| x.get(0)).cloned());
    let lb = leader.as_ref().and_then(|t| t.get("bb").cloned()).unwrap_or(json!({}));
    let interval = shadow_interval(&def);
    let per_block = num(lb.get("vigil_wolf_t_1_enhance[trigger].block_cnt").filter(|v| !v.is_null()).or(lb.get("block_cnt")), 1.0);
    let ldesc = leader.as_ref().and_then(|t| t.get("description")).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let max_shadows = super::text_count(&ldesc, "至多", "只", 1.0 + num(lb.get("vigil_wolf_t_1_enhance[trigger].max_stack_cnt"), 0.0));
    let def_pen = num(talent_with(&def, "def_penetrate_fixed").as_ref().and_then(|t| t.get("bb")).and_then(|bb| bb.get("def_penetrate_fixed")), 0.0);
    let guard_mul = num(talent_with(&def, "prob").as_ref().and_then(|t| t.get("bb")).and_then(|bb| bb.get("damage_scale")), 1.0);
    let s3_scale = d.skill.as_ref().and_then(|s| s.bb.iter().find(|(k, _)| k.ends_with("atk_scale")).map(|(_, v)| num(Some(v), 0.0))).unwrap_or(0.0);
    let st: Rc<RefCell<WolfSt>> = Default::default();
    let st_h = st.clone();
    let hits_fn: crate::sim::professions::HitsFn = Rc::new(move |_b: &mut Battle, _w: UId, _i: &crate::sim::ai::HitInfo| crate::jsmath::max(1.0, st_h.borrow().wolves));
    let managed = |bt: &Battle, w: UId| match bt.units[w].owner_unit { Some(o) => bt.units[o].kit.as_ref().map(|k| !k.generic).unwrap_or(false), None => false };
    let owner_of = |bt: &Battle, w: UId| bt.units[w].owner_unit.filter(|&o| bt.units[o].side == Side::Ally);
    let install = Rc::new(move |b: &mut Battle, w: UId| {
        let s0 = st.clone();
        let set_shadows: Rc<dyn Fn(&mut Battle, f64)> = Rc::new(move |bt: &mut Battle, n: f64| {
            s0.borrow_mut().wolves = n;
            bt.units[w].mem.insert("shadows".into(), json!(n));
            let mut bs = BuffSpec::new("wolf:shadows"); bs.persist = true; bs.allow_dead = true; bs.refresh = Some(Refresh::Replace); bs.mods = Some(vec![("blockCnt".into(), n * per_block)]);
            bt.add_buff(w, bs);
        });
        b.units[w].mem.insert("wolfCapacity".into(), json!(max_shadows));
        // initial shadows: 伺夜's talent text ("初始两只"), else one below the maximum
        let ot: String = owner_of(b, w).map(|o| b.units[o].def.op().v.get("talents").and_then(|x| x.as_array()).map(|a| a.iter().map(|t| t.get("description").and_then(|x| x.as_str()).unwrap_or("").to_string()).collect::<Vec<_>>().join(" ")).unwrap_or_default()).unwrap_or_default();
        let init_shadows = crate::jsmath::max(1.0, crate::jsmath::min(max_shadows, initial_pack(&ot, max_shadows - 1.0)));
        let (s1, ss1) = (st.clone(), set_shadows.clone());
        b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(w) { return; }
            // back from its 战术点形态: one 狼影 and a fresh growth cycle; any other deployment: the initial count
            let back = s1.borrow().ret;
            ss1(bt, if back { 1.0 } else { init_shadows });
            let mh = bt.units[w].s().max_hp; bt.units[w].hp = mh;
            let seq = bt.units[w].deploy_seq;
            if interval > 0.0 {
                let (s2, ss2) = (s1.clone(), ss1.clone());
                bt.every(interval, Rc::new(move |b2: &mut Battle, sched: &SchedRef| {
                    if !b2.units[w].alive || b2.units[w].deploy_seq != seq { sched.borrow_mut().cancelled = true; return; }
                    let n = s2.borrow().wolves;
                    if n < max_shadows { ss2(b2, n + 1.0); }
                }), Owner::Unit(w), false);
            }
            if let Some(o) = owner_of(bt, w) { if bt.units[o].profile.as_ref().and_then(|p| p.sub.clone()).as_deref() == Some("tactician") { bt.units[o].reinforcement = Some(w); } }
        }), 20.0, Owner::Unit(w), false);
        // fatal with more than one 狼影: one is lost, full HP; on the last one the knock-out goes through — 战术点形态
        let (s3, ss3) = (st.clone(), set_shadows.clone());
        b.on("fatal", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(w) || crate::jsv::truthy(c.extra.get("prevented")) || !(s3.borrow().wolves > 1.0) { return; }
            c.extra.insert("prevented".into(), true.into());
            let n = s3.borrow().wolves;
            ss3(bt, n - 1.0);
            let mh = bt.units[w].s().max_hp; bt.units[w].hp = mh;
        }), -50.0, Owner::Unit(w), false);
        // installWolfTacticalPoint(battle, unit, { onEnter: 狼影 0 })
        let (s5, ss5) = (st.clone(), set_shadows.clone());
        b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let r = c.reason.as_deref().unwrap_or("");
            if c.unit != Some(w) || bt.finished || !(r == "killed" || r == "retreat" || r == "forcedExit") || !owner_stands(bt, w) { return; }
            bt.units[w].removed = false;
            let si = shadow_interval(&bt.units[w].def.op().v);
            let t = if si != 0.0 { si } else { crate::jsmath::max(0.0, bt.units[w].base.respawn_time) };
            let seq = s5.borrow().tac_seq + 1;
            { let mut s = s5.borrow_mut(); s.tac_seq = seq; s.tac = Some(Tac { seq, timer: None }); }
            bt.units[w].mem.insert("wolfTac".into(), json!(true));
            ss5(bt, 0.0);
            let s6 = s5.clone();
            let tm = bt.after(t, Rc::new(move |b2: &mut Battle, _s: &SchedRef| piece_timer_return(b2, w, s6.clone(), seq)), Owner::Unit(w), false);
            if let Some(tp) = s5.borrow_mut().tac.as_mut() { tp.timer = Some(tm); }
        }), -10.0, Owner::Unit(w), false);
        // its owner leaving ends the form without a return: the piece waits for the owner's redeploy
        let s7 = st.clone();
        b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if tac_seq(bt, w, &s7).is_none() { return; }
            let o = match bt.units[w].owner_unit { Some(o) => o, None => return };
            if c.unit != Some(o) { return; }
            let t = s7.borrow_mut().tac.take();
            bt.units[w].mem.remove("wolfTac");
            if let Some(Tac { timer: Some(tm), .. }) = t { tm.borrow_mut().cancelled = true; }
        }), 0.0, Owner::Unit(w), false);
        // 狼群天性 (unmanaged) and the module's guard (intrinsic)
        if def_pen > 0.0 || guard_mul != 1.0 {
            b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let info = match &c.info { Some(i) => i.clone(), None => return };
                let pack_or_owner = c.source == Some(w) || (c.source.is_some() && c.source == owner_of(bt, w));
                if def_pen > 0.0 { if let Some(t) = c.target { if bt.units[t].blocked_by == Some(w) && bt.units[w].alive && pack_or_owner && info.borrow().is_attack && !managed(bt, w) { info.borrow_mut().def_ignore_flat += def_pen; } } }
                if c.target == Some(w) && guard_mul != 1.0 { if let Some(s) = c.source { if bt.units[s].blocked_by == Some(w) { info.borrow_mut().mul *= guard_mul; } } }
            }), 0.0, Owner::Unit(w), false);
        }
        // the owner's S3 bonus on the enemies the pack blocks (unmanaged: a hand-authored 伺夜 kit applies it itself)
        if s3_scale > 0.0 {
            b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let (e, o) = match (c.target, owner_of(bt, w)) { (Some(e), Some(o)) => (e, o), _ => return };
                let is_attack = c.info.as_ref().map(|i| i.borrow().is_attack).unwrap_or(false);
                let pack_or_owner = c.source == Some(w) || c.source == Some(o);
                if !is_attack || !pack_or_owner || bt.units[e].side != Side::Enemy || !bt.units[e].alive || bt.units[e].blocked_by != Some(w) { return; }
                let timed = bt.units[o].skill.as_ref().map(|s| s.active && s.is_timed()).unwrap_or(false);
                if !bt.units[w].alive || !bt.units[o].alive || !timed || managed(bt, w) { return; }
                let atk = bt.units[o].s().atk;
                bt.deal_damage(c.source, e, DmgOpts { amount: atk * s3_scale, typ: "arts".into(), is_skill: true, can_dodge: Some(false), tags: vec!["vigil".into()], ..Default::default() });
            }), 0.0, Owner::Unit(w), false);
        }
        // the 援军 leaves with its tactician (unmanaged: a hand-authored 伺夜 kit does it for its pack)
        b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let tactician = owner_of(bt, w).map(|o| bt.units[o].profile.as_ref().and_then(|p| p.sub.clone()).as_deref() == Some("tactician")).unwrap_or(false);
            if c.unit.is_none() || c.unit != bt.units[w].owner_unit || !bt.units[w].alive || managed(bt, w) || !tactician { return; }
            bt.retreat(w, "expired", true, false);
        }), 0.0, Owner::Unit(w), false);
    });
    Kit { skill: None, trait_: Some(ProfileOv { hits_fn: Some(hits_fn), ..Default::default() }), install: Some(install), ..Default::default() }
}
/// wolfReturnNow for the board piece (its 战术点形态 is also marked in `mem.wolfTac`)
fn piece_return_now(b: &mut Battle, w: UId, st: &Rc<RefCell<WolfSt>>) -> bool {
    let ok = return_now(b, w, st);
    if ok && st.borrow().tac.is_none() { b.units[w].mem.remove("wolfTac"); }
    ok
}
/// wolfTimerReturn for the board piece
fn piece_timer_return(b: &mut Battle, w: UId, st: Rc<RefCell<WolfSt>>, seq: u64) {
    if tac_seq(b, w, &st) != Some(seq) || b.finished { return; }
    if piece_return_now(b, w, &st) { return; }
    let st2 = st.clone();
    let tm = b.after(0.25, Rc::new(move |bt: &mut Battle, _s: &SchedRef| piece_timer_return(bt, w, st2.clone(), seq)), Owner::Unit(w), false);
    if let Some(t) = st.borrow_mut().tac.as_mut() { t.timer = Some(tm); }
}

/// the standing pack (wolfOf)
fn wolf_of(b: &Battle, u: UId) -> Option<UId> { b.units[u].reinforcement.filter(|&w| b.units[w].alive) }
/// the pack in either form (packOf)
fn pack_of(b: &Battle, u: UId, map: &Wolves) -> Option<UId> {
    let w = b.units[u].reinforcement?;
    if b.units[w].alive { return Some(w); }
    match st_of(map, w) { Some(st) if tac_seq(b, w, &st).is_some() => Some(w), None if piece_in_tac(b, w) => Some(w), _ => None }
}

/// installPackMark: the TAC-Y taunt level of the pack on the enemies it blocks
fn install_pack_mark(b: &mut Battle, unit: UId) {
    let cur: Rc<RefCell<Vec<UId>>> = Default::default();
    let level_of = move |bt: &Battle, w: Option<UId>| -> f64 {
        match w {
            Some(w) if up(bt, w) && up(bt, unit) => {
                let t = bt.units[w].def.op().v.get("talents").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|t| t.get("bb").and_then(|bb| bb.get("taunt_level")).map(|v| !v.is_null()).unwrap_or(false)).cloned());
                t.map(|t| num(t["bb"].get("taunt_level"), 0.0)).unwrap_or(0.0)
            }
            _ => 0.0,
        }
    };
    let mark = |bt: &mut Battle, e: UId, w: UId, lvl: f64| {
        let mut bs = BuffSpec::new("token:pack_mark"); bs.duration = Some(0.25); bs.refresh = Some(Refresh::Extend); bs.mods = Some(vec![("taunt".into(), lvl)]);
        bs.source = Some(w); bs.visible = true;
        bt.add_buff(e, bs);
    };
    let c1 = cur.clone();
    b.on("blocked", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let w = wolf_of(bt, unit);
        let lvl = if c.unit.is_some() && c.unit == w { level_of(bt, w) } else { 0.0 };
        let e = match c.enemy { Some(e) => e, None => return };
        if lvl != 0.0 && !lvl.is_nan() && bt.units[e].alive { mark(bt, e, w.unwrap(), lvl); if !c1.borrow().contains(&e) { c1.borrow_mut().push(e); } }
    }), 0.0, Owner::Unit(unit), false);
    let c2 = cur.clone();
    b.every(0.1, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
        let w = wolf_of(bt, unit);
        let lvl = level_of(bt, w);
        let mut next = vec![];
        if lvl != 0.0 && !lvl.is_nan() {
            let w = w.unwrap();
            for e in bt.units[w].blocking.clone() {
                if !bt.units[e].alive || bt.units[e].side != Side::Enemy || bt.units[e].blocked_by != Some(w) { continue; }
                mark(bt, e, w, lvl);
                if !next.contains(&e) { next.push(e); }
            }
        }
        let old = std::mem::take(&mut *c2.borrow_mut());
        for e in old { if next.contains(&e) { continue; } if let Some(bf) = bt.units[e].find_buff("token:pack_mark") { bt.remove_buff(e, &bf); } }
        *c2.borrow_mut() = next;
    }), Owner::Unit(unit), true);
}

pub fn vigil(b: &mut Battle, u: UId) -> Kit {
    let d = b.units[u].def.op().v.clone();
    let sel = selected_skill_id(b, u);
    if sel.as_deref() != Some("skchr_vigil_3") { todo!("vigil skill {:?} (installCall / installGift)", sel); }
    let t0 = d.get("talents").and_then(|x| x.get(0)).cloned().unwrap_or(json!({}));
    let t1 = d.get("talents").and_then(|x| x.get(1)).and_then(|t| t.get("bb")).cloned().unwrap_or(json!({}));
    let bb = d.get("skill").and_then(|s| s.get("bb")).cloned().unwrap_or(json!({}));
    let wolf_id: String = t0.get("tokenKey").and_then(|x| x.as_str()).map(|s| s.to_string())
        .or_else(|| d.get("tokens").and_then(|x| x.as_array()).and_then(|a| a.iter().filter_map(|t| t.as_str()).find(|t| t.contains("wolf")).map(|s| s.to_string())))
        .unwrap_or_else(|| "token_10028_vigil_wolf".into());
    let t0d = t0.get("description").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let initial = text_count_cn(&t0d, "初始", "只", 2.0);
    let max_wolves = text_count_cn(&t0d, "至多", "只", 3.0);
    let hits = text_count_cn(d.get("skill").and_then(|s| s.get("description")).and_then(|x| x.as_str()).unwrap_or(""), "", "连击", 3.0);
    let bonus = num(bb.get("attack@vigil_s_3.atk_scale"), 0.0);
    let pen = num(t1.get("def_penetrate_fixed"), 0.0);
    let map: Wolves = Default::default();

    // trait.install: the pack summoned at each deployment of 伺夜
    let (m1, wid) = (map.clone(), wolf_id.clone());
    let trait_install = Rc::new(move |b: &mut Battle, unit: UId| {
        let (m2, wid2) = (m1.clone(), wid.clone());
        b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) { return; }
            if !up(bt, unit) || pack_of(bt, unit, &m2).is_some() { return; }
            let pieces: Vec<UId> = bt.ally_units.iter().copied().filter(|&t| { let x = &bt.units[t]; x.kind == Kind::Token && x.def_id == wid2 && x.owner_unit == Some(unit) && !crate::jsv::truthy(x.mem.get("isClone")) }).collect();
            if let Some(&live) = pieces.iter().find(|&&t| bt.units[t].alive) { bt.units[unit].reinforcement = Some(live); return; }
            if let Some(&waiting) = pieces.iter().find(|&&t| !bt.units[t].alive && !bt.units[t].removed) {
                if bt.redeploy(waiting, true, None, false) { bt.units[unit].reinforcement = Some(waiting); return; }
            }
            // tier3.js tacticalPoint(battle, unit, prefer): the board piece's tile (the player's choice) when usable — free,
            // standable ground inside her initial range —, else the shared tactical point
            let prefer = pieces.iter().find(|&&t| bt.units[t].uid.is_some()).map(|&t| (bt.units[t].home_r, bt.units[t].home_c)).filter(|&(r, c)| {
                let in_range = { let x = &bt.units[unit]; x.base_range_keys.as_ref().unwrap_or(&x.range_keys).contains(&(r * crate::sim::COLS + c)) };
                bt.grid.in_rect(r, c) && !bt.is_reserved_tile(r, c) && bt.grid.ground_passable(r, c, false) && bt.grid.can_stand(r, c, false) && in_range
            });
            let tile = match prefer { Some(t) => t, None => match bt.find_tactical_point(unit) { Some(t) => t, None => return } };
            let w = bt.spawn_token(unit, &wid2, tile.0, tile.1, Some(wolf_kit(m2.clone(), max_wolves, initial)));
            bt.units[unit].reinforcement = w;
        }), 0.0, Owner::Unit(unit), false);
        install_pack_mark(b, unit);
        // 持有者离场后强制撤退场上的狼群
        b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) { return; }
            if let Some(w) = wolf_of(bt, unit) { bt.retreat(w, "expired", true, false); }
        }), 0.0, Owner::Unit(unit), false);
    });

    // S3 领袖的尊严: DP over the duration, 三连击
    let (acc, dp) = (Rc::new(Cell::new(0.0)), Rc::new(Cell::new(0.0)));
    let (iv, step, cap, value) = (num(bb.get("interval"), 1.5), num(bb.get("cost"), 1.0), num(bb.get("value"), 0.0), num(bb.get("value"), 0.0));
    let (a1, d1) = (acc.clone(), dp.clone());
    let (a2, d2) = (acc.clone(), dp.clone());
    let d3 = dp.clone();
    let skill = SkillSpec {
        kind: Some("duration".into()),
        attack: Some(ProfileOv { hits: Some(hits), ..Default::default() }),
        on_start: Some(Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| { a1.set(0.0); d1.set(0.0); })),
        on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            // (stepOf leaves the official 1.5 / 1 as they are)
            if !(iv > 0.0) || !(step > 0.0) { return; }
            a2.set(a2.get() + c.dt);
            let mut guard = 0;
            while a2.get() >= iv - 1e-9 && d2.get() + step <= cap + 1e-9 && guard < 8 {
                guard += 1;
                a2.set(a2.get() - iv);
                d2.set(d2.get() + step);
                let oid = bt.units[c.unit].owner_id.clone();
                bt.add_dp(oid.as_deref(), step);
            }
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let rest = value - d3.get();
            if c.reason == "duration" && rest > 1e-9 { let oid = bt.units[c.unit].owner_id.clone(); bt.add_dp(oid.as_deref(), rest); d3.set(d3.get() + rest); }
        })),
        ..Default::default()
    };
    let skill = super::select_spec(b, u, Some(skill), vec![]);

    // 狼群天性 + the S3 bonus arts damage
    let t1_install = Rc::new(move |b: &mut Battle, unit: UId| {
        b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let w = match wolf_of(bt, unit) { Some(w) => w, None => return };
            let info = match &c.info { Some(i) => i.clone(), None => return };
            if pen <= 0.0 || !info.borrow().is_attack || (c.source != Some(unit) && c.source != Some(w)) { return; }
            let t = match c.target { Some(t) => t, None => return };
            if bt.units[t].blocked_by != Some(w) { return; }
            info.borrow_mut().def_ignore_flat += pen;
        }), 0.0, Owner::Unit(unit), false);
        b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let w = match wolf_of(bt, unit) { Some(w) => w, None => return };
            let active = bt.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false);
            let is_attack = c.info.as_ref().map(|i| i.borrow().is_attack).unwrap_or(false);
            if !(bonus > 0.0) || !active || !is_attack || (c.source != Some(unit) && c.source != Some(w)) { return; }
            let e = match c.target { Some(e) => e, None => return };
            if bt.units[e].side != Side::Enemy || !bt.units[e].alive || bt.units[e].blocked_by != Some(w) { return; }
            let atk = bt.units[unit].s().atk;
            bt.deal_damage(c.source, e, DmgOpts { amount: atk * bonus, typ: "arts".into(), can_dodge: Some(false), is_skill: true, tags: vec!["skill".into(), "vigilBonus".into()], ..Default::default() });
        }), 0.0, Owner::Unit(unit), false);
    });
    Kit {
        skill,
        talents: vec![Rc::new(|_b: &mut Battle, _u: UId| {}), t1_install],
        install: None,
        trait_: Some(ProfileOv { install: Some(trait_install), ..Default::default() }),
        generic: false, from_tokens: false,
    }
}
