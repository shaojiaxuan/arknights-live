//! 自选 特种 / 辅助 / 狙击 kits: op-lmlee.js (老鲤 S2), op-weedy.js (温蒂 S3), op-ironmn.js (白铁 S3), op-cqbw.js (W S2, with
//! her summon 此面向敌) — with their talents, traits and modules. The other skills are todo; the summon pieces placed on
//! the board (温蒂's cannon, 白铁's devices) are todo with the board token pieces themselves.
use super::super::{body_in_range, give_sp, module_bb, num, select_spec, selected_skill_id, skill_rec, stat_buff, talent_bb, talent_grid, trait_bb, up};
use super::{any, bb_of, grid_lit, grid_val, ground, hp_loss, talent_at};
use crate::sim::attack::{DamageInfo, DmgOpts};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::displacement::PushOpts;
use crate::sim::hooks::{Ctx, Owner, SchedRef};
use crate::sim::queries::absolute_range_keys;
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::status::StatusOpts;
use crate::sim::summons::SpawnOpts;
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

const X4: [(i32, i32); 9] = [(1, -1), (1, 0), (1, 1), (0, -1), (0, 0), (0, 1), (-1, -1), (-1, 0), (-1, 1)];
fn is_token_of(b: &Battle, t: UId, def: &str, owner: UId) -> bool { let x = &b.units[t]; x.kind == Kind::Token && x.def_id == def && x.owner_unit == Some(owner) }

// ---------------------------------------------------------------- 老鲤 lmlee
const GUARD_KEY: &str = "lmlee:guard";
const BURST_TAG: &str = "lmlee:burst";
struct Mark { target: UId, n: f64, alive: bool, atk: f64, blocked: bool }
type MarkRef = Rc<RefCell<Mark>>;
#[derive(Clone, Copy)]
struct B2 { scale: f64, factor: f64 }
fn mark_key(b: &Battle, unit: UId) -> String { format!("lmlee:mark:{}", b.units[unit].id) }
/// dropMark(battle, unit, m)
fn drop_mark(b: &mut Battle, unit: UId, m: &MarkRef) {
    m.borrow_mut().alive = false;
    let (t, k) = (m.borrow().target, mark_key(b, unit));
    b.remove_buff_key(t, &k);
}
/// burstMark(battle, unit, m, b2, atk)
fn burst_mark(b: &mut Battle, unit: UId, m: &MarkRef, p: B2, atk: Option<f64>) {
    if !m.borrow().alive { return; }
    m.borrow_mut().alive = false;
    let t = m.borrow().target;
    let k = mark_key(b, unit);
    b.remove_buff_key(t, &k);
    let (x, y) = (b.units[t].x, b.units[t].y);
    let a = match atk { Some(a) => a, None => b.units[unit].s().atk };
    let amount = a * (p.scale + m.borrow().n * p.factor);
    if !(amount > 0.0) { return; }
    for e in b.foes_in_radius(x, y, 1.0, true) {
        if b.units[e].alive { b.deal_damage(Some(unit), e, DmgOpts { amount, typ: "arts".into(), is_skill: true, tags: vec!["skill".into(), BURST_TAG.into()], ..Default::default() }); }
    }
}
pub fn lmlee(b: &mut Battle, u: UId) -> Kit {
    const S2: &str = "skchr_lmlee_2";
    let chess = b.units[u].def.op().raw.clone();
    let (t0, t1) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let hidden = module_bb(&chess);
    let b2 = bb_of(&chess, S2);
    let taunt_lv = num(b2.get("taunt_level"), 1.0);
    let max_n = crate::jsmath::max(1.0, num(b2.get("max_stack_cnt"), 20.0).floor());
    let p = B2 { scale: num(b2.get("default_atk_scale"), 0.0), factor: num(b2.get("factor_atk_scale"), 0.0) };
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S2) { todo!("lmlee skill {:?}", sid); }
    let mark: Rc<RefCell<Option<MarkRef>>> = Default::default(); // mem.lmleeMark
    let dur = num(b2.get("paper_duration"), 5.0);
    let s2 = SkillSpec { kind: Some("instant".into()),
        on_start: Some({ let mark = mark.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let prof = crate::sim::ai::effective_profile(bt, unit);
            let t = crate::sim::ai::acquire_targets(bt, unit, &prof).into_iter().find(|&e| bt.units[e].side == Side::Enemy && bt.units[e].alive);
            let t = match t { Some(t) => t, None => return };
            let prev = mark.borrow().clone();
            if let Some(pm) = prev { if pm.borrow().alive { burst_mark(bt, unit, &pm, p, None); } }
            let atk = bt.units[unit].s().atk;
            let m: MarkRef = Rc::new(RefCell::new(Mark { target: t, n: 0.0, alive: true, atk, blocked: false }));
            *mark.borrow_mut() = Some(m.clone());
            let mut bs = BuffSpec::new(&mark_key(bt, unit)); bs.duration = Some(dur + 0.1); bs.mods = if taunt_lv != 0.0 { Some(vec![("taunt".into(), taunt_lv)]) } else { None };
            bs.source = Some(unit); bs.tags = vec!["skill".into()];
            bt.add_buff(t, bs);
            bt.after(dur, Rc::new(move |b2: &mut Battle, _s: &SchedRef| burst_mark(b2, unit, &m, p, None)), Owner::Unit(unit), false);
        }) }),
        ..Default::default() };
    let skill = select_spec(b, u, None, vec![(S2, s2)]);
    let peace = Rc::new(move |b: &mut Battle, unit: UId| {
        let (foe, slf) = (num(t0.get("lmlee_t_1[enemy].attack_speed"), 0.0), num(t0.get("lmlee_t_1[self].attack_speed"), 0.0));
        let alone = crate::jsmath::max(1.0, num(t0.get("cnt"), 1.0).floor());
        if foe == 0.0 && slf == 0.0 { return; }
        const SELF_KEY: &str = "talent:lmlee:self";
        let foe_key = format!("talent:lmlee:foe:{}", b.units[unit].id);
        b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
            let blocked: Vec<UId> = if up(bt, unit) { bt.units[unit].blocking.iter().copied().filter(|&e| bt.units[e].alive).collect() } else { vec![] };
            if blocked.is_empty() { if bt.units[unit].find_buff(SELF_KEY).is_some() { bt.remove_buff_key(unit, SELF_KEY); } return; }
            let around = { let x = &bt.units[unit]; absolute_range_keys(&grid_lit(&X4), x.tile_r, x.tile_c, x.dir, 0.0) };
            let mut n = 0.0;
            let mut __li = 0usize; while __li < bt.enemies.len() { let e = bt.enemies[__li]; __li += 1; if bt.units[e].alive && !bt.units[e].hidden && body_in_range(bt, e, &around) { n += 1.0; } }
            let k = if n == alone { 2.0 } else { 1.0 };
            let cur = bt.units[unit].find_buff(SELF_KEY);
            let same = cur.as_ref().map(|c| c.borrow().mods.as_ref().and_then(|m| m.iter().find(|x| x.0 == "aspd").map(|x| x.1)) == Some(slf * k)).unwrap_or(false);
            if slf != 0.0 && !same { let mut bs = BuffSpec::new(SELF_KEY); bs.mods = Some(vec![("aspd".into(), slf * k)]); bs.tags = vec!["talent".into()]; bt.add_buff(unit, bs); }
            if foe != 0.0 { for e in blocked { let mut bs = BuffSpec::new(&foe_key); bs.duration = Some(0.1); bs.mods = Some(vec![("aspd".into(), foe * k)]); bs.source = Some(unit); bs.tags = vec!["talent".into()]; bt.add_buff(e, bs); } }
        }), 0.0, Owner::Unit(unit), false);
    });
    let ready = Rc::new(move |b: &mut Battle, unit: UId| {
        let (pay, stun) = (num(t1.get("extra_cost"), 0.0).abs(), num(t1.get("stun"), 0.0));
        if !(pay > 0.0) { return; }
        b.on("merchantPay", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) || c.cancel || bt.units[unit].find_buff(GUARD_KEY).is_some() { return; }
            let oid = bt.units[unit].owner_id.clone();
            let pi = match bt.player_index(oid.as_deref()) { Some(p) => p, None => return };
            if bt.players[pi].dp + 1e-9 < pay { return; }
            c.extra.insert("cost".into(), pay.into());
            let mut bs = BuffSpec::new(GUARD_KEY); bs.tags = vec!["talent".into()]; bt.add_buff(unit, bs);
        }), 10.0, Owner::Unit(unit), false);
        b.on("beforeStatus", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            let st = c.status.clone().unwrap_or_default();
            if c.target != Some(unit) || c.cancel || (st != "stun" && st != "freeze") || bt.units[unit].find_buff(GUARD_KEY).is_none() { return; }
            c.cancel = true;
            bt.remove_buff_key(unit, GUARD_KEY);
            if let Some(src) = c.source { if stun > 0.0 && bt.units[src].side == Side::Enemy && bt.units[src].alive { bt.apply_status(src, "stun", StatusOpts { duration: Some(stun), source: Some(unit), ..Default::default() }); } }
        }), 0.0, Owner::Unit(unit), false);
    });
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        let ma = num(hidden.get("atk"), 0.0);
        if ma > 0.0 {
            let cap = crate::jsmath::max(1.0, num(hidden.get("max_stack_cnt"), 5.0).floor());
            b.on("merchantPay", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(unit) || c.cancel { return; }
                let oid = bt.units[unit].owner_id.clone();
                let cost = c.extra.get("cost").and_then(|x| x.as_f64()).filter(|x| x.is_finite()).map(|x| crate::jsmath::max(0.0, x)).unwrap_or(0.0);
                let pi = match bt.player_index(oid.as_deref()) { Some(p) => p, None => return };
                if bt.players[pi].dp < cost { return; }
                let mut bs = BuffSpec::new("trait:lmlee:merY"); bs.refresh = Some(Refresh::Stack); bs.stacks = Some(1.0); bs.max_stacks = Some(cap); bs.mods = Some(vec![("atkPct".into(), ma)]); bs.tags = vec!["trait".into()];
                bt.add_buff(unit, bs);
            }), -10.0, Owner::Unit(unit), false);
        }
        let sid = b.units[unit].skill.as_ref().map(|s| s.id.clone());
        if sid.as_deref() == Some(S2) {
            stat_buff(b, unit, "skill:lmlee:s2passive", vec![("aspd".into(), num(b2.get("attack_speed"), 0.0))]);
            { let mark = mark.clone();
              b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                  let m = match mark.borrow().clone() { Some(m) => m, None => return };
                  if !m.borrow().alive || c.target != Some(m.borrow().target) { return; }
                  let who = c.source.or(c.credit);
                  let d = match &c.info { Some(d) => d.clone(), None => return };
                  let ty = c.extra.get("type").and_then(|x| x.as_str()) == Some("element");
                  if who.map(|w| bt.units[w].side != Side::Ally).unwrap_or(true) || ty || hp_loss(&d.borrow()) || d.borrow().tags.iter().any(|t| t == BURST_TAG) { return; }
                  let n = crate::jsmath::min(max_n, m.borrow().n + 1.0);
                  m.borrow_mut().n = n;
                  if n >= max_n { burst_mark(bt, unit, &m, p, None); }
              }), -20.0, Owner::Unit(unit), false); }
            { let mark = mark.clone();
              b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
                  let m = match mark.borrow().clone() { Some(m) => m, None => return };
                  if !m.borrow().alive || !up(bt, unit) { return; }
                  let t = m.borrow().target;
                  let blocked = bt.units[t].blocked_by == Some(unit);
                  let atk = bt.units[unit].s().atk;
                  let mut mm = m.borrow_mut(); mm.blocked = blocked; mm.atk = atk;
              }), 0.0, Owner::Unit(unit), false); }
            let mark = mark.clone();
            b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let m = match mark.borrow().clone() { Some(m) => m, None => return };
                if !m.borrow().alive { return; }
                let killed = c.reason.as_deref() == Some("killed");
                if c.unit == Some(m.borrow().target) {
                    if killed { burst_mark(bt, unit, &m, p, None); } else { drop_mark(bt, unit, &m); }
                } else if c.unit == Some(unit) {
                    let (blocked, atk) = { let x = m.borrow(); (x.blocked, x.atk) };
                    if killed || blocked { burst_mark(bt, unit, &m, p, Some(atk)); } else { drop_mark(bt, unit, &m); }
                }
            }), 5.0, Owner::Unit(unit), false);
        }
    });
    Kit { skill, talents: vec![peace, ready], install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 温蒂 weedy
const CANNON: &str = "token_10009_weedy_cannon";
const RUPTURE_KEY: &str = "weedy:rupture";
/// rupture(battle, src, e, { duration, perTile, interval }): 移动创伤
fn rupture(b: &mut Battle, src: UId, e: UId, duration: f64, per_tile: f64, interval: f64) {
    if !b.units[e].alive || !(duration > 0.0) || !(per_tile > 0.0) { return; }
    if let Some(cur) = b.units[e].find_buff(RUPTURE_KEY) {
        let mut c = cur.borrow_mut();
        c.time_left = crate::jsmath::max(c.time_left, duration);
        c.duration = crate::jsmath::max(c.duration, duration);
        return;
    }
    // st: (x, y, moved, acc)
    let st = Rc::new(Cell::new((b.units[e].x, b.units[e].y, 0.0f64, 0.0f64)));
    let step = |bt: &Battle, u: UId, st: &Cell<(f64, f64, f64, f64)>| { let (x, y, m, a) = st.get(); let (ux, uy) = (bt.units[u].x, bt.units[u].y); st.set((ux, uy, m + crate::detmath::hypot(ux - x, uy - y), a)); };
    let flush = move |bt: &mut Battle, u: UId, st: &Cell<(f64, f64, f64, f64)>| {
        let (x, y, m, a) = st.get();
        st.set((x, y, 0.0, a));
        if !(m > 1e-9) || m > 4.0 || !bt.units[u].alive { return; }
        bt.deal_damage(Some(src), u, DmgOpts { amount: m * per_tile, typ: "true".into(), can_dodge: Some(false), is_skill: true, tags: vec!["skill".into(), "dot".into(), RUPTURE_KEY.into()], ..Default::default() });
    };
    let iv = if interval > 0.0 { interval } else { 0.066 };
    let mut bs = BuffSpec::new(RUPTURE_KEY); bs.duration = Some(duration); bs.source = Some(src); bs.tags = vec!["skill".into()];
    { let st = st.clone(); bs.on_tick = Some(Rc::new(move |bt: &mut Battle, u: UId, _b: &BuffRef, dt: f64| {
        step(bt, u, &st);
        let (x, y, m, a) = st.get(); let a = a + dt; st.set((x, y, m, a));
        if a + 1e-9 >= iv { st.set((x, y, m, a - iv)); flush(bt, u, &st); }
    })); }
    bs.on_expire = Some(Rc::new(move |bt: &mut Battle, u: UId, _b: &BuffRef, _dt: f64| { step(bt, u, &st); flush(bt, u, &st); }));
    b.add_buff(e, bs);
}
/// liquidNitrogen(battle, { shooter, src, atk, sbb, grid, force, pick })
fn liquid_nitrogen(b: &mut Battle, shooter: UId, src: UId, atk: f64, sbb: &serde_json::Value, grid: &Vec<(f64, f64)>, force: f64, nearest: bool) -> bool {
    let keys = { let x = &b.units[shooter]; absolute_range_keys(grid, x.tile_r, x.tile_c, x.dir, 0.0) };
    let cands = b.enemies_in_keys(&keys, Some(shooter), Some(any()));
    if cands.is_empty() { return false; }
    let mut target: Option<UId> = None; let mut best = f64::INFINITY;
    for e in cands {
        let v = if nearest { crate::detmath::hypot(b.units[e].x - b.units[shooter].x, b.units[e].y - b.units[shooter].y) } else { b.remaining_distance(e) };
        if v < best - 1e-9 || ((v - best).abs() <= 1e-9 && target.map(|t| b.units[e].spawn_seq < b.units[t].spawn_seq).unwrap_or(false)) { best = v; target = Some(e); }
    }
    let target = target.unwrap();
    let (x, y) = (b.units[target].x, b.units[target].y);
    let amount = atk * num(sbb.get("atk_scale"), 1.0);
    let (dur, per, iv) = (num(sbb.get("duration"), 0.0), num(sbb.get("value"), 0.0) * num(sbb.get("dist"), 1.0), num(sbb.get("interval"), 0.066));
    let (fr, fc) = b.units[shooter].dir.vec();
    for e in b.foes_in_radius(x, y, 1.2, true) {
        if !b.units[e].alive { continue; }
        b.deal_damage(Some(src), e, DmgOpts { amount, typ: "arts".into(), is_skill: true, tags: vec!["skill".into(), "weedy:nitro".into()], ..Default::default() });
        if !b.units[e].alive { continue; }
        rupture(b, src, e, dur, per, iv);
        b.push(e, force, PushOpts { from: Some(shooter), dir: Some((fc as f64, fr as f64)), ..Default::default() });
    }
    true
}
/// S3's / the cannon skill's 4-1 when the data carries no grid; how often a cannon tries to come back; its fallback life
const GRID_4_1: [(i32, i32); 5] = [(0, 0), (0, 1), (0, 2), (0, 3), (0, 4)];
const CANNON_RETRY: f64 = 0.25;
const CANNON_LIFE_FALLBACK: f64 = 20.0;
/// tokTalent(def, key, not): the first talent of the token def whose blackboard holds `key` (and not `not`)
fn tok_talent(b: &Battle, t: UId, key: &str, not: Option<&str>) -> serde_json::Value {
    let has = |bb: &crate::sim::defs::Bb, k: &str| bb.get(k).map(|v| !v.is_null()).unwrap_or(false);
    b.units[t].def.op().talents.iter().find(|x| has(&x.bb, key) && not.map(|n| !has(&x.bb, n)).unwrap_or(true)).map(|x| serde_json::Value::Object(x.bb.clone())).unwrap_or(serde_json::Value::Null)
}
/// beside(a, b): on one of the 4 tiles around
fn beside(b: &Battle, a: UId, c: UId) -> bool { (b.units[a].tile_r - b.units[c].tile_r).abs() + (b.units[a].tile_c - b.units[c].tile_c).abs() == 1 }
/// cannonsOf(battle, unit): 温蒂's deployed cannons
fn cannons_of(b: &Battle, unit: UId) -> Vec<UId> { b.ally_units.iter().copied().filter(|&a| { let x = &b.units[a]; x.kind == Kind::Token && x.def_id == CANNON && x.owner_unit == Some(unit) && x.alive && x.deployed }).collect() }
/// stepOf('interval', v, 1) (shared/plugins/steps.js): non-positive unchanged; a positive step at or above a tenth of a tick unchanged
fn cannon_step_of(v: f64) -> f64 { if !(v > 0.0) { return v; } if v < (1.0 / 30.0) / 10.0 { todo!("stepOf below a tenth of a tick"); } v }
/// cannonKit(t, owner): 工程蓄水炮 — its attack push, its skill, 蓄水炮强化 on 温蒂, its life and its redeploys
fn cannon_kit(b: &Battle, t: UId, owner: UId) -> Kit {
    let life = num(tok_talent(b, t, "duration", None).get("duration"), CANNON_LIFE_FALLBACK);
    let boost = tok_talent(b, t, "base_force_level", None);
    let force_up = num(boost.get("base_force_level"), 0.0);
    let every = cannon_step_of(num(boost.get("interval"), 0.0));
    let sp = num(boost.get("sp"), 0.0);
    let atk_up = num(tok_talent(b, t, "atk", Some("base_force_level")).get("atk"), 0.0);
    let sk = b.units[t].def.op().skill.clone();
    let skill = sk.as_ref().map(|sk| {
        let sbb = serde_json::Value::Object(sk.bb.clone());
        let grid = sk.range_grid.clone().unwrap_or_else(|| grid_lit(&GRID_4_1));
        Rc::new(SkillSpec { kind: Some("instant".into()), on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let atk = bt.units[owner].s().atk;
            liquid_nitrogen(bt, c.unit, owner, atk, &sbb, &grid, num(sbb.get("force"), 0.0) + force_up, true);
        })), ..Default::default() })
    });
    // "能攻击单个敌人并将其小力度地推开，该位移效果仅对前方三格内的地面敌方单位生效"
    let after_hit: crate::sim::professions::AfterHitFn = Rc::new(move |bt: &mut Battle, unit: UId, target: Option<UId>, _d: f64, _x: f64, _y: f64| {
        let tg = match target { Some(t) => t, None => return };
        if !bt.units[tg].alive || bt.units[tg].side != Side::Enemy || bt.units[tg].is_flying() { return; }
        let ahead = { let x = &bt.units[unit]; absolute_range_keys(&[(0.0, 1.0), (0.0, 2.0), (0.0, 3.0)], x.tile_r, x.tile_c, x.dir, 0.0) };
        if !body_in_range(bt, tg, &ahead) { return; }
        let (fr, fc) = bt.units[unit].dir.vec();
        bt.push(tg, force_up, PushOpts { from: Some(unit), dir: Some((fc as f64, fr as f64)), ..Default::default() });
    });
    let install = Rc::new(move |bt: &mut Battle, unit: UId| {
        let mut bs = BuffSpec::new("trait:weedyCannon"); bs.flags = Some(Flags::of(&["noHeal"])); bs.persist = true; bs.allow_dead = true; bt.add_buff(unit, bs); // 持有禁疗
        // 部署后20秒自动撤退 — a countdown summon
        bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) || !(life > 0.0) { return; }
            crate::sim::content::tokens::start_countdown(b2, unit, life);
            let seq = b2.units[unit].deploy_seq;
            b2.after(life, Rc::new(move |b3: &mut Battle, _h: &SchedRef| { if b3.units[unit].alive && b3.units[unit].deploy_seq == seq { b3.retreat(unit, "expired", true, false); } }), Owner::Unit(unit), false);
        }), 0.0, Owner::Unit(unit), false);
        // back on its tile after its redeploy time, paying its cost, while 温蒂 is on the field (the piece is kept)
        bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) || b2.finished { return; }
            b2.units[unit].removed = false;
            let at = b2.time + crate::jsmath::max(0.0, b2.units[unit].base.respawn_time);
            b2.every(CANNON_RETRY, Rc::new(move |b3: &mut Battle, sched: &SchedRef| {
                if b3.units[unit].alive || b3.units[unit].removed { sched.borrow_mut().cancelled = true; return; }
                if b3.time + 1e-9 < at || !up(b3, owner) { return; }
                if b3.redeploy(unit, false, None, false) { sched.borrow_mut().cancelled = true; }
            }), Owner::Unit(unit), false);
        }), -10.0, Owner::Unit(unit), false);
        // 蓄水炮强化 on 温蒂: +sp SP every `interval` s beside her; PUS-X stage 2+: her ATK +atk meanwhile
        let acc = Rc::new(Cell::new(0.0f64));
        let atk_key = format!("talent:weedy:cannonAtk:{}", bt.units[unit].id);
        bt.on("tick", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
            let on = up(b2, unit) && up(b2, owner) && beside(b2, unit, owner);
            if !on {
                acc.set(0.0);
                if atk_up != 0.0 && b2.units[owner].find_buff(&atk_key).is_some() { b2.remove_buff_key(owner, &atk_key); }
                return;
            }
            if atk_up != 0.0 && b2.units[owner].find_buff(&atk_key).is_none() {
                let mut bs = BuffSpec::new(&atk_key); bs.mods = Some(vec![("atkPct".into(), atk_up)]); bs.source = Some(unit); bs.tags = vec!["talent".into()]; b2.add_buff(owner, bs);
            }
            if !(every > 0.0) || !(sp > 0.0) { return; }
            acc.set(acc.get() + c.dt);
            let mut guard = 0;
            while acc.get() + 1e-9 >= every && { guard += 1; guard - 1 < 8 } { acc.set(acc.get() - every); give_sp(b2, owner, sp, "talent"); }
        }), 0.0, Owner::Unit(unit), false);
    });
    Kit { skill, install: Some(install), trait_: Some(ProfileOv { priority: Some("nearest".into()), after_hit: Some(after_hit), ..Default::default() }), ..Default::default() }
}
pub fn weedy(b: &mut Battle, u: UId) -> Kit {
    const S3: &str = "skchr_weedy_3";
    let chess = b.units[u].def.op().raw.clone();
    let tb = trait_bb(&chess);
    let b3 = bb_of(&chess, S3);
    let s3r = skill_rec(&chess, S3);
    let (block_cnt, block_force) = (num(tb.get("cnt"), 0.0), num(tb.get("base_force_level"), 0.0));
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S3) { todo!("weedy skill {:?}", sid); }
    let grid = grid_val(s3r.as_ref().and_then(|r| r.get("rangeGrid"))).unwrap_or_else(|| grid_lit(&[(0, 0), (0, 1), (0, 2), (0, 3), (0, 4)]));
    let bonus = move |n: f64| if block_force != 0.0 && block_cnt > 0.0 && n >= block_cnt { block_force } else { 0.0 };
    let s3 = SkillSpec { kind: Some("instant".into()), on_start: Some({ let b3 = b3.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
        let unit = c.unit;
        let atk = bt.units[unit].s().atk;
        let force = num(b3.get("force"), 0.0) + bonus(bt.units[unit].blocking.len() as f64);
        liquid_nitrogen(bt, unit, unit, atk, &b3, &grid, force, false);
        // "如果蓄水炮在周围4格内的话也会同样进行发射" (its own skill numbers and force, her ATK)
        for cn in cannons_of(bt, unit) {
            if !beside(bt, cn, unit) { continue; }
            let cs = bt.units[cn].def.op().skill.clone();
            let cbb = cs.as_ref().map(|s| serde_json::Value::Object(s.bb.clone())).unwrap_or_else(|| b3.clone());
            let up1 = num(tok_talent(bt, cn, "base_force_level", None).get("base_force_level"), 0.0);
            let cgrid = cs.as_ref().and_then(|s| s.range_grid.clone()).unwrap_or_else(|| grid_lit(&GRID_4_1));
            let atk = bt.units[unit].s().atk;
            liquid_nitrogen(bt, cn, unit, atk, &cbb, &cgrid, num(cbb.get("force"), 0.0) + up1, true);
        }
    }) }), ..Default::default() };
    let skill = select_spec(b, u, None, vec![(S3, s3)]);
    let cannon = Rc::new(move |b: &mut Battle, unit: UId| {
        for t in b.ally_units.clone() {
            let x = &b.units[t];
            if x.kind != Kind::Token || x.def_id != CANNON || x.owner_unit != Some(unit) || x.alive || x.deployed { continue; }
            if b.units[t].kit.is_some() { b.off_owner(&Owner::Unit(t)); }
            let k = cannon_kit(b, t, unit);
            b.setup_unit_with(t, Some(k));
        }
    });
    let boost = Rc::new(|_b: &mut Battle, _u: UId| {});
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        let blocked: Rc<Cell<Option<f64>>> = Default::default(); // mem.weedyBlocked (read by S1 / S2's pushes)
        if block_force != 0.0 {
            b.on("beforeAttack", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.attacker == Some(unit) { blocked.set(Some(bt.units[unit].blocking.len() as f64)); } }), 100.0, Owner::Unit(unit), false);
        }
        let back = num(tb.get("value"), 0.0);
        if back > 0.0 {
            b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(unit) || c.initial || bt.units[unit].ground { return; }
                let n = bt.units[unit].base.cost * back;
                let oid = bt.units[unit].owner_id.clone();
                bt.add_dp(oid.as_deref(), n);
            }), 0.0, Owner::Unit(unit), false);
        }
    });
    Kit { skill, talents: vec![cannon, boost], install: Some(install), ..Default::default() }
}

// ---------------------------------------------------------------- 白铁 ironmn
const DEVICES: [&str; 3] = ["token_10027_ironmn_pile1", "token_10027_ironmn_pile2", "token_10027_ironmn_pile3"];
const CRAB: &str = "token_10027_ironmn_pile3";
/// 铁钳号·原型机's skill: PRTS 备注 "伤害半径1.1"; projectile_chr_ironmn_pile3 `_speed` 10
const CRAB_SPLASH: f64 = 1.1;
const CRAB_SPEED: f64 = 10.0;
/// the statuses 铁钳号·原型机 is immune to
const CRAB_IMMUNE: [&str; 7] = ["stun", "cold", "freeze", "levitate", "bind", "silence", "sleep"];
/// seconds between two tries of a device waiting to come back (timer, stock, DP, tile)
const DEVICE_RETRY: f64 = 0.25;
/// deviceState(unit): a 工匠's <支援装置> for the battle — (stock 持有, cap 持有上限) and its device pieces (insertion order)
struct DevSt { stock: Cell<(f64, f64)>, devices: RefCell<Vec<UId>> }
type DevState = Rc<DevSt>;
fn recharge(st: &DevState, n: f64) { let (s, c) = st.stock.get(); st.stock.set((crate::jsmath::min(c, s + crate::jsmath::max(0.0, n)), c)); }
/// devicesUp(unit)
fn devices_up(b: &Battle, st: &DevState) -> Vec<UId> { st.devices.borrow().iter().copied().filter(|&d| up(b, d)).collect() }
/// tokBb(def, key): the blackboard of the first talent of a token def holding `key`
fn tok_bb_num(b: &Battle, dev: UId, key: &str) -> f64 {
    b.units[dev].def.op().talents.iter().find(|t| t.bb.get(key).map(|v| !v.is_null()).unwrap_or(false)).map(|t| num(t.bb.get(key), 0.0)).unwrap_or(0.0)
}
/// opsOn(battle, dev, keys, { ignoreSelect: true }): the operators of our side standing on `keys`
fn ops_on(b: &Battle, keys: &[i32]) -> Vec<UId> {
    b.ally_units.iter().copied().filter(|&a| { let x = &b.units[a]; up(b, a) && !x.hidden && x.kind == Kind::Op && x.side == Side::Ally && keys.contains(&(x.tile_r * COLS + x.tile_c)) }).collect()
}
/// the device's tile and the one behind it
fn crab_b1(b: &Battle, dev: UId) -> Vec<i32> {
    let x = &b.units[dev];
    let (a, c) = x.dir.vec();
    vec![x.tile_r * COLS + x.tile_c, (x.tile_r - a) * COLS + (x.tile_c - c)]
}
/// deviceAura(battle, dev, { key, select, mods }): buff `key` (one per device) on every operator `select` returns, exactly
/// while it does; removed from everyone when the device leaves
fn device_aura(b: &mut Battle, dev: UId, key: String, select: Rc<dyn Fn(&Battle) -> Vec<UId>>, mods: Mods) {
    let held: Rc<RefCell<Vec<UId>>> = Default::default();
    let drop_a = { let (held, key) = (held.clone(), key.clone()); Rc::new(move |bt: &mut Battle, a: UId| {
        if let Some(bf) = bt.units[a].find_buff(&key) { bt.remove_buff(a, &bf); }
        held.borrow_mut().retain(|&x| x != a);
    }) };
    { let (held, drop_a, key) = (held.clone(), drop_a.clone(), key.clone());
      b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
        if !up(bt, dev) { for a in { let h = held.borrow().clone(); h } { drop_a(bt, a); } return; }
        let want = select(bt);
        for a in { let h = held.borrow().clone(); h } { if !want.contains(&a) || !up(bt, a) { drop_a(bt, a); } }
        for a in want {
            if !up(bt, a) { continue; }
            if held.borrow().contains(&a) && bt.units[a].find_buff(&key).is_some() { continue; }
            if mods.is_empty() { drop_a(bt, a); continue; }
            let mut bs = BuffSpec::new(&key); bs.mods = Some(mods.clone()); bs.source = Some(dev); bs.tags = vec!["talent".into(), "device".into()];
            bt.add_buff(a, bs);
            if !held.borrow().contains(&a) { held.borrow_mut().push(a); }
        }
      }), 0.0, Owner::Unit(dev), false); }
    b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(dev) { for a in { let h = held.borrow().clone(); h } { drop_a(bt, a); } } }), 10.0, Owner::Unit(dev), false);
}
/// deviceKit(dev, owner) of 铁钳号·原型机 (S3), an enemy-camp summon: our attacks select it like an enemy, after every real one
/// (Battle::set_ally_target), enemies never; every damage it takes is cancelled and gives it 1 SP, +hp_ratio of its max HP
/// when the source is a 工匠 operator; 团结的力量 on the operator on its tile / behind it; its skill: a 流失 of its HP and a
/// projectile at the first enemy of its range — 白铁's ATK (at the cast) × atk_scale physical to it, × atk_scale_2 to the
/// other enemies within 1.1 of it
fn crab_kit(b: &Battle, dev: UId, owner: UId) -> Kit {
    let def = b.units[dev].def.op_rc();
    let tb = def.skill.as_ref().map(|s| s.bb.clone()).unwrap_or_default();
    let aspd = tok_bb_num(b, dev, "attack_speed");
    let grid: Vec<(f64, f64)> = { let g = b.units[dev].range_grid.clone(); if g.is_empty() { grid_lit(&[(0, 0), (0, 1)]) } else { g } };
    let dr = tok_bb_num(b, dev, "damage_resistance");
    let heal_ratio = num(def.trait_bb.get("hp_ratio"), 0.01);
    let (atk_scale, atk_scale2, loss) = (num(tb.get("atk_scale"), 1.0), num(tb.get("atk_scale_2"), 0.0), num(tb.get("hp_ratio"), 0.0));
    let skill_grid: Vec<(f64, f64)> = def.skill.as_ref().and_then(|s| s.range_grid.clone()).unwrap_or(grid);
    let skill = SkillSpec { kind: Some("instant".into()),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let atk = if up(bt, owner) { bt.units[owner].s().atk } else { 0.0 };
            let keys = { let x = &bt.units[unit]; absolute_range_keys(&skill_grid, x.tile_r, x.tile_c, x.dir, 0.0) };
            let mut list = bt.enemies_in_keys(&keys, Some(unit), Some(any()));
            bt.sort_enemy_targets(unit, &mut list, None);
            let target = list.first().copied();
            // 技能开启时自身流失2.5%的生命 (a 流失 its trait does not cancel)
            if loss > 0.0 { let mh = bt.units[unit].s().max_hp; bt.deal_hp_lose(unit, mh * loss, Some(unit), vec!["device".into()], false); }
            let target = match target { Some(t) if atk > 0.0 => t, _ => return };
            bt.add_projectile(crate::sim::projectiles::ProjSpec { from: unit, from_xy: None, target, speed: CRAB_SPEED, source: Some(unit), hit_dead: true, visual: "bomb",
                on_hit: Rc::new(move |b2: &mut Battle, t: Option<UId>, x: f64, y: f64| {
                    if let Some(t) = t { if b2.units[t].alive { b2.deal_damage(Some(unit), t, DmgOpts { amount: atk * atk_scale, typ: "phys".into(), is_skill: true, tags: vec!["summon".into(), "skill".into()], ..Default::default() }); } }
                    let (cx, cy) = match t { Some(t) => (b2.units[t].x, b2.units[t].y), None => (x, y) };
                    if atk_scale2 > 0.0 {
                        for e in b2.foes_in_radius(cx, cy, CRAB_SPLASH, true) {
                            if e == target || !b2.units[e].alive { continue; }
                            b2.deal_damage(Some(unit), e, DmgOpts { amount: atk * atk_scale2, typ: "phys".into(), is_skill: true, tags: vec!["summon".into(), "skill".into()], ..Default::default() });
                        }
                    }
                }) });
        })), ..Default::default() };
    let install = Rc::new(move |b: &mut Battle, dev: UId| {
        // common(battle)
        let mut bs = BuffSpec::new("ironmn:device"); bs.flags = Some(Flags::of(&["untargetable", "noHeal", "isolated", "noDisplace"])); bs.persist = true; bs.allow_dead = true;
        b.add_buff(dev, bs);
        // CRA-Y: the operators the device's talent reaches ASPD +attack_speed
        if aspd != 0.0 && !aspd.is_nan() { device_aura(b, dev, format!("ironmn:aspd:{}", b.units[dev].id), Rc::new(move |bt: &Battle| ops_on(bt, &crab_b1(bt, dev))), vec![("aspd".into(), aspd)]); }
        b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(dev) { bt.set_ally_target(dev, true); } }), 0.0, Owner::Unit(dev), false);
        b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(dev) { bt.set_ally_target(dev, false); } }), 5.0, Owner::Unit(dev), false);
        // trait: every damage cancelled; 受击回复 +1 SP; a 工匠 operator's damage heals it hp_ratio of its max HP
        b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.target != Some(dev) || !up(bt, dev) { return; }
            if let Some(i) = &c.info { i.borrow_mut().cancel = true; }
            if bt.units[dev].skill.as_ref().map(|s| !s.active).unwrap_or(false) { bt.skill_gain_sp(dev, 1.0, "hurt", false, false); }
            let src = c.source.or(c.credit);
            if let Some(s) = src {
                let craftsman = { let x = &bt.units[s]; x.kind == Kind::Op && x.def.op().profession == "SUPPORT" && x.profile.as_ref().and_then(|p| p.sub.clone()).as_deref() == Some("craftsman") };
                if craftsman && heal_ratio > 0.0 { let mh = bt.units[dev].s().max_hp; bt.heal(dev, dev, mh * heal_ratio, crate::sim::attack::HealOpts { self_: true, ignore_heal_free: true, ..Default::default() }); }
            }
        }), 100.0, Owner::Unit(dev), false);
        b.on("elementHit", Rc::new(move |_bt: &mut Battle, c: &mut Ctx| { if c.target == Some(dev) { if let Some(i) = &c.info { i.borrow_mut().cancel = true; } } }), 0.0, Owner::Unit(dev), false);   // 元素免疫
        b.on("beforeStatus", Rc::new(move |_bt: &mut Battle, c: &mut Ctx| { if c.target == Some(dev) && c.status.as_ref().map(|s| CRAB_IMMUNE.contains(&s.as_str())).unwrap_or(false) { c.cancel = true; } }), 0.0, Owner::Unit(dev), false);
        // 团结的力量: the operator on its tile / the one behind it — physical damage taken ×(1 − damage_resistance), per device
        if dr > 0.0 { device_aura(b, dev, format!("ironmn:crab:{}", b.units[dev].id), Rc::new(move |bt: &Battle| ops_on(bt, &crab_b1(bt, dev))), vec![("physTakenMul".into(), 1.0 - dr)]); }
    });
    Kit { skill: Some(Rc::new(skill)), trait_: Some(ProfileOv { no_attack: Some(true), can_hit_fly: Some(true), ..Default::default() }), talents: vec![], install: Some(install), ..Default::default() }
}
/// deviceReturn(battle, dev, owner, { onLeave }): once it left the field a device piece comes back on its own tile after its
/// redeploy time, paying its cost and spending one of the owner's stock, while the owner stands
fn device_return(b: &mut Battle, dev: UId, owner: UId, st: DevState, on_leave: Rc<dyn Fn(&mut Battle, UId)>) {
    b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        if c.unit != Some(dev) || bt.finished { return; }
        if !crate::jsv::truthy(bt.units[dev].mem.get("withOwner")) { on_leave(bt, dev); }
        bt.units[dev].mem.insert("withOwner".into(), serde_json::json!(false));
        bt.units[dev].removed = false;   // the piece stays its tile's: back there later
        let at = bt.time + crate::jsmath::max(0.0, { let r = bt.units[dev].base.respawn_time; if r.is_nan() { 0.0 } else { r } });
        let seq = bt.units[dev].mem.get("returnSeq").and_then(|x| x.as_f64()).unwrap_or(0.0) + 1.0;
        bt.units[dev].mem.insert("returnSeq".into(), serde_json::json!(seq));
        device_try_back(bt, dev, owner, st.clone(), at, seq, crate::jsmath::max(0.0, at - bt.time));
    }), -10.0, Owner::Unit(dev), false);
}
/// deviceReturn's tryBack, scheduled `delay` s from now
fn device_try_back(b: &mut Battle, dev: UId, owner: UId, st: DevState, at: f64, seq: f64, delay: f64) {
    b.after(delay, Rc::new(move |bt: &mut Battle, _s: &SchedRef| {
        if bt.finished || bt.units[dev].alive || bt.units[dev].removed || bt.units[dev].mem.get("returnSeq").and_then(|x| x.as_f64()) != Some(seq) { return; }
        if bt.time + 1e-9 >= at && up(bt, owner) && st.stock.get().0 > 0.0 {
            let cost = crate::jsmath::max(0.0, { let c = bt.units[dev].base.cost; if c.is_nan() { 0.0 } else { c } });
            let oid = bt.units[dev].owner_id.clone();
            if let Some(pi) = bt.player_index(oid.as_deref()) {
                if bt.players[pi].dp + 1e-9 >= cost && bt.redeploy(dev, true, None, false) {
                    bt.players[pi].dp = crate::jsmath::max(0.0, bt.players[pi].dp - cost);
                    let (s, c) = st.stock.get(); st.stock.set((s - 1.0, c));
                    return;
                }
            }
        }
        let d = crate::jsmath::max(DEVICE_RETRY, at - bt.time);
        device_try_back(bt, dev, owner, st.clone(), at, seq, d);
    }), Owner::Unit(dev), false);
}
pub fn ironmn(b: &mut Battle, u: UId) -> Kit {
    const S3: &str = "skchr_ironmn_3";
    let chess = b.units[u].def.op().raw.clone();
    let (t0, t1) = (talent_bb(&chess, 0), talent_bb(&chess, 1));
    let grid1 = talent_grid(&chess, 1).unwrap_or_else(|| grid_lit(&X4));
    let extra = num(trait_bb(&chess).get("cnt"), 0.0);
    let cnt = num(t0.get("cnt"), 3.0) + extra;
    let b3 = bb_of(&chess, S3);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S3) { todo!("ironmn skill {:?}", sid); }
    let st: DevState = Rc::new(DevSt { stock: Cell::new((0.0, 0.0)), devices: RefCell::new(vec![]) });
    let s3 = SkillSpec { kind: Some("duration".into()), mods: Some(vec![("atkPct".into(), num(b3.get("atk"), 0.0)), ("aspd".into(), num(b3.get("attack_speed"), 0.0))]),
        on_start: Some({ let st = st.clone(); Rc::new(move |_bt: &mut Battle, _c: &mut SkillCtx| recharge(&st, 1.0)) }), ..Default::default() };
    let skill = select_spec(b, u, None, vec![(S3, s3)]);
    let (prob, gain) = (num(t1.get("prob"), 0.0), num(t1.get("cnt"), 1.0));
    let engineer = { let (st, grid1) = (st.clone(), grid1.clone()); Rc::new(move |b: &mut Battle, unit: UId| {
        // 战地工程师: his device pieces run the device kits (set up here, before the battle starts); the stock refilled on each of
        // his deployments; his devices leave with him
        st.stock.set((st.stock.get().0, cnt));
        // 节约经费: a device of his leaving his x-4 ⇒ prob ⇒ +cnt
        let on_leave: Rc<dyn Fn(&mut Battle, UId)> = { let (st, grid1) = (st.clone(), grid1.clone()); Rc::new(move |bt: &mut Battle, dev: UId| {
            let keys = { let x = &bt.units[unit]; absolute_range_keys(&grid1, x.tile_r, x.tile_c, x.dir, 0.0) };
            if !up(bt, unit) || !keys.contains(&(bt.units[dev].tile_r * COLS + bt.units[dev].tile_c)) { return; }
            if !(prob > 0.0) || !bt.rng.chance(prob) { return; }
            recharge(&st, gain);
        }) };
        for t in b.ally_units.clone() {
            { let x = &b.units[t]; if x.kind != Kind::Token || !DEVICES.contains(&x.def_id.as_str()) || x.owner_unit != Some(unit) || x.alive || x.deployed { continue; } }
            if b.units[t].def_id != CRAB { todo!("ironmn device kit of {} (白铁™多功能平台: S1 / S2)", b.units[t].def_id); }
            if b.units[t].kit.is_some() { b.off_owner(&Owner::Unit(t)); }
            let kit = crab_kit(b, t, unit);
            b.setup_unit_with(t, Some(kit));
            device_return(b, t, unit, st.clone(), on_leave.clone());
            st.devices.borrow_mut().push(t);
        }
        { let st = st.clone(); b.on("deploy", Rc::new(move |_bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { recharge(&st, cnt); } }), 0.0, Owner::Unit(unit), false); }
        // devicesLeaveWithOwner: his devices on the field leave with him
        { let st = st.clone(); b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) { return; }
            for d in devices_up(bt, &st) { bt.units[d].mem.insert("withOwner".into(), serde_json::json!(true)); bt.retreat(d, "expired", false, false); }
        }), 0.0, Owner::Unit(unit), false); }
    }) };
    // 节约经费 (the roll is the device lifecycle's, above); CRA-X stage 2+: SP +0.2/s while a device of his stands on his x-4
    let saver = { let st = st.clone(); Rc::new(move |b: &mut Battle, unit: UId| {
        let sp_def = st.devices.borrow().iter().map(|&d| tok_bb_num(b, d, "sp_recovery_per_sec")).find(|v| *v > 0.0).unwrap_or(0.0);
        if !(sp_def > 0.0) { return; }
        let (st, grid1) = (st.clone(), grid1.clone());
        b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| {
            let area = { let x = &bt.units[unit]; absolute_range_keys(&grid1, x.tile_r, x.tile_c, x.dir, 0.0) };
            let want = up(bt, unit) && devices_up(bt, &st).iter().any(|&d| area.contains(&(bt.units[d].tile_r * COLS + bt.units[d].tile_c)));
            let has = bt.units[unit].find_buff("talent:ironmn:spRecover");
            if want && has.is_none() { let mut bs = BuffSpec::new("talent:ironmn:spRecover"); bs.mods = Some(vec![("spRecoveryFlat".into(), sp_def)]); bs.tags = vec!["talent".into()]; bt.add_buff(unit, bs); }
            else if !want { if let Some(bf) = has { bt.remove_buff(unit, &bf); } }
        }), 0.0, Owner::Unit(unit), false);
    }) };
    Kit { skill, talents: vec![engineer, saver], ..Default::default() }
}

// ---------------------------------------------------------------- W cqbw
const MINE: &str = "token_10008_cqbw_box";
const MINE_TAG: &str = "cqbw:mine";
const D12_TAG: &str = "cqbw:d12";
/// mineTiles(battle, unit): free deployable tiles of her current range
fn mine_tiles(b: &Battle, unit: UId) -> Vec<(i32, i32)> {
    let mut out = vec![];
    for &k in &b.units[unit].range_keys {
        let (r, c) = (k / COLS, k % COLS);
        if !b.grid.in_rect(r, c) || !b.grid.can_stand(r, c, true) || b.is_reserved_tile(r, c) { continue; }
        out.push((r, c));
    }
    out
}
/// mineTile(battle, unit)
fn mine_tile(b: &mut Battle, unit: UId) -> Option<(i32, i32)> {
    let tiles = mine_tiles(b, unit);
    if tiles.is_empty() { return None; }
    let mut foes: Vec<UId> = b.enemies.clone().into_iter().filter(|&e| b.can_target_enemy(Some(unit), e, Some(ground()))).collect();
    if foes.is_empty() { let i = b.rng.pick_idx(tiles.len()).unwrap(); return Some(tiles[i]); }
    b.sort_enemy_targets(unit, &mut foes, None);
    for &e in &foes {
        let k = (crate::jsmath::round(b.units[e].y) as i32, crate::jsmath::round(b.units[e].x) as i32);
        if let Some(t) = tiles.iter().find(|t| **t == k) { return Some(*t); }
    }
    let mut best: Vec<(i32, i32)> = vec![]; let mut bd = f64::INFINITY;
    for &t in &tiles {
        let mut d = f64::INFINITY;
        for &e in &foes { d = crate::jsmath::min(d, crate::detmath::hypot(b.units[e].x - t.1 as f64, b.units[e].y - t.0 as f64)); }
        if d < bd - 1e-9 { bd = d; best = vec![t]; } else if (d - bd).abs() <= 1e-9 { best.push(t); }
    }
    if best.len() == 1 { Some(best[0]) } else { let i = b.rng.pick_idx(best.len()).unwrap(); Some(best[i]) }
}
/// mineKit(owner, def): 此面向敌 (a passive skill: arms on a ground enemy within 1.35, bursts 1.5 s later)
fn mine_kit(owner: UId, def: &crate::sim::defs::OpDef) -> Kit {
    let sk = def.skill.as_ref().map(|s| serde_json::Value::Object(s.bb.clone())).unwrap_or(serde_json::Value::Object(Default::default()));
    let (scale, stun) = (num(sk.get("atk_scale"), 0.0), num(sk.get("stun"), 0.0));
    let blocked = num(def.trait_bb.get("atk_scale"), 1.0);
    let armed = Rc::new(Cell::new(false)); // unit.mem.armed
    let skill = SkillSpec { kind: Some("passive".into()), on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
        let unit = c.unit;
        if !bt.units[unit].alive || armed.get() { return; }
        let (x, y) = (bt.units[unit].x, bt.units[unit].y);
        if !bt.foes_in_radius(x, y, 1.35, true).into_iter().any(|e| !bt.units[e].is_flying()) { return; }
        armed.set(true);
        let atk = if up(bt, owner) { bt.units[owner].s().atk } else { 0.0 };
        bt.after(1.5, Rc::new(move |b2: &mut Battle, _s: &SchedRef| {
            if !b2.units[unit].alive { return; }
            let (x, y) = (b2.units[unit].x, b2.units[unit].y);
            for e in b2.foes_in_radius(x, y, 1.35, true) {
                if b2.units[e].is_flying() { continue; }
                let mul = if blocked != 1.0 && b2.units[e].blocked_by.is_some() { blocked } else { 1.0 };
                b2.deal_damage(Some(unit), e, DmgOpts { amount: atk * scale * mul, typ: "phys".into(), is_skill: true, tags: vec!["summon".into(), MINE_TAG.into()], ..Default::default() });
                if stun > 0.0 && b2.has_hp(e) { b2.apply_status(e, "stun", StatusOpts { duration: Some(stun), source: Some(unit), ..Default::default() }); }
            }
            b2.retreat(unit, "expired", true, false);
        }), Owner::Unit(unit), false);
    })), ..Default::default() };
    Kit { skill: Some(Rc::new(skill)), trait_: Some(ProfileOv { no_attack: Some(true), ..Default::default() }), ..Default::default() }
}
/// 落井下石's factor already applied to a damage instance (STUN_SCALED: battle-wide, the strongest of several W)
fn stun_scaled(b: &mut Battle) -> Rc<RefCell<Vec<(Weak<RefCell<DamageInfo>>, f64)>>> {
    type L = RefCell<Vec<(Weak<RefCell<DamageInfo>>, f64)>>;
    if let Some(s) = b.ext.get("cqbw:stunScaled").and_then(|x| x.clone().downcast::<L>().ok()) { return s; }
    let s: Rc<L> = Default::default();
    b.ext.insert("cqbw:stunScaled", s.clone());
    s
}
pub fn cqbw(b: &mut Battle, u: UId) -> Kit {
    const S2: &str = "skchr_cqbw_2"; const S3: &str = "skchr_cqbw_3";
    const AMBUSH_KEY: &str = "talent:cqbw:ambush"; const RAMP_KEY: &str = "talent:cqbw:ramp";
    let chess = b.units[u].def.op().raw.clone();
    let (t0, ramp, t1) = (talent_at(&chess, 0), talent_at(&chess, 2), talent_at(&chess, 1));
    let tb = trait_bb(&chess);
    let blocked = num(tb.get("atk_scale"), 1.0);
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S2) { todo!("cqbw skill {:?}", sid); }
    let cast_at: Rc<Cell<Option<f64>>> = Default::default(); // mem.cqbwCastAt
    let s2 = SkillSpec { kind: Some("instant".into()), on_start: Some({ let cast_at = cast_at.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
        let unit = c.unit;
        let tile = match mine_tile(bt, unit) { Some(t) => t, None => return };
        cast_at.set(Some(bt.time));
        let odef = bt.units[unit].def_id.clone();
        let def = bt.data.get_token(MINE, Some(&odef)).unwrap();
        let life = def.talents.iter().find(|t| t.bb.get("duration").map(|x| !x.is_null()).unwrap_or(false)).map(|t| num(t.bb.get("duration"), 120.0)).unwrap_or(120.0);
        let kit = mine_kit(unit, &def);
        bt.spawn_token_with(unit, MINE, tile.0, tile.1, SpawnOpts { kit: Some(kit), untargetable: true, duration: Some(life), ..Default::default() });
    }) }), ..Default::default() };
    let skill = select_spec(b, u, None, vec![(S2, s2)]);
    let ambush = Rc::new(move |b: &mut Battle, unit: UId| {
        let (iv, prob, taunt) = (crate::jsmath::max(0.0, num(t0.get("interval"), 0.0)), num(t0.get("prob"), 0.0), num(t0.get("taunt_level"), 0.0));
        let (per, cap) = (num(ramp.get("atk"), 0.0), num(ramp.get("max_stack_cnt"), 0.0).floor());
        b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
            if c.unit != Some(unit) { return; }
            let seq = bt.units[unit].deploy_seq;
            if prob > 0.0 || taunt != 0.0 {
                bt.after(iv, Rc::new(move |b2: &mut Battle, _s: &SchedRef| {
                    if !up(b2, unit) || b2.units[unit].deploy_seq != seq { return; }
                    let mut bs = BuffSpec::new(AMBUSH_KEY); bs.mods = Some(vec![("dodgePhys".into(), prob), ("dodgeArts".into(), prob), ("taunt".into(), taunt)]); bs.tags = vec!["talent".into()]; bs.visible = true;
                    b2.add_buff(unit, bs);
                }), Owner::Unit(unit), false);
            }
            if per > 0.0 && cap > 0.0 {
                bt.every(1.0, Rc::new(move |b2: &mut Battle, sc: &SchedRef| {
                    if !up(b2, unit) || b2.units[unit].deploy_seq != seq { sc.borrow_mut().cancelled = true; return; }
                    let mut bs = BuffSpec::new(RAMP_KEY); bs.refresh = Some(Refresh::Stack); bs.max_stacks = Some(cap); bs.mods = Some(vec![("atkPct".into(), per)]); bs.tags = vec!["talent".into()];
                    b2.add_buff(unit, bs);
                }), Owner::Unit(unit), false);
            }
        }), 0.0, Owner::Unit(unit), false);
        if per > 0.0 && cap > 0.0 {
            b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.target != Some(unit) || c.extra.get("type").and_then(|x| x.as_str()) == Some("element") || c.info.as_ref().map(|d| hp_loss(&d.borrow())).unwrap_or(false) { return; }
                if bt.units[unit].find_buff(RAMP_KEY).is_some() { bt.remove_buff_key(unit, RAMP_KEY); }
            }), 0.0, Owner::Unit(unit), false);
        }
    });
    let fallen = Rc::new(move |b: &mut Battle, unit: UId| {
        let (scale, sp) = (num(t1.get("damage_scale"), 1.0), num(t1.get("sp"), 0.0));
        if scale != 1.0 {
            let reg = stun_scaled(b);
            b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let e = match c.target { Some(e) => e, None => return };
                let d = match &c.info { Some(d) => d.clone(), None => return };
                if bt.units[e].side != Side::Enemy || d.borrow().typ != "phys" || !up(bt, unit) || bt.units[e].find_buff("stun").is_none() { return; }
                let keys = bt.units[unit].range_keys.clone();
                if !body_in_range(bt, e, &keys) { return; }
                let prev = { let mut l = reg.borrow_mut(); l.retain(|x| x.0.strong_count() > 0); l.iter().find(|x| x.0.upgrade().map(|p| Rc::ptr_eq(&p, &d)).unwrap_or(false)).map(|x| x.1).unwrap_or(1.0) };
                if !(scale > prev) { return; }
                d.borrow_mut().mul *= scale / prev;
                let mut l = reg.borrow_mut();
                match l.iter_mut().find(|x| x.0.upgrade().map(|p| Rc::ptr_eq(&p, &d)).unwrap_or(false)) { Some(x) => x.1 = scale, None => l.push((Rc::downgrade(&d), scale)) }
            }), 0.0, Owner::Unit(unit), false);
        }
        if sp > 0.0 {
            b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let e = match c.target { Some(e) => e, None => return };
                let d = match &c.info { Some(d) => d.clone(), None => return };
                if bt.units[e].side != Side::Enemy || c.extra.get("type").and_then(|x| x.as_str()) == Some("element") || bt.has_hp(e) || !up(bt, unit) || bt.units[unit].skill.is_none() { return; }
                let src = c.source;
                let shot = (src == Some(unit) && d.borrow().is_attack) || (c.credit.or(src) == Some(unit) && d.borrow().tags.iter().any(|t| t == D12_TAG));
                let mine = src.map(|s| is_token_of(bt, s, MINE, unit)).unwrap_or(false);
                let keys = bt.units[unit].range_keys.clone();
                if mine || (shot && body_in_range(bt, e, &keys)) { bt.skill_gain_sp(unit, sp, "init", false, false); }
            }), 0.0, Owner::Unit(unit), false);
        }
    });
    let install = Rc::new(move |b: &mut Battle, unit: UId| {
        let sid = b.units[unit].skill.as_ref().map(|s| s.id.clone());
        if blocked != 1.0 {
            b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                let t = match c.target { Some(t) => t, None => return };
                let d = match &c.info { Some(d) => d.clone(), None => return };
                if c.source != Some(unit) || bt.units[t].side != Side::Enemy || bt.units[t].blocked_by.is_none() || d.borrow().typ == "element" { return; }
                d.borrow_mut().amount *= blocked;
            }), 0.0, Owner::Unit(unit), false);
        }
        stat_buff(b, unit, "trait:cqbw:pierce", vec![("defIgnoreFlat".into(), num(tb.get("def_penetrate_fixed"), 0.0))]);
        if sid.as_deref() == Some(S2) || sid.as_deref() == Some(S3) {
            let cast_at = cast_at.clone();
            b.on("beforeAttack", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                // the attack whose swing the cast started — struck after its wind-up (12-20: ctx.startedAt)
                let started = c.extra.get("startedAt").and_then(|x| x.as_f64()).unwrap_or(bt.time);
                if c.attacker != Some(unit) || cast_at.get().map(|t| (started - t).abs() > 1e-6).unwrap_or(true) { return; }
                cast_at.set(None);
                c.targets = vec![];
            }), 100.0, Owner::Unit(unit), false);
        }
        if sid.as_deref() == Some(S2) {
            if let Some(sk) = b.units[unit].skill.as_mut() { if sk.activate_guard.is_none() { sk.activate_guard = Some(Rc::new(|bt: &mut Battle, x: UId| !mine_tiles(bt, x).is_empty())); } }
            b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(unit) { return; }
                for t in bt.ally_units.clone() { if bt.units[t].alive && is_token_of(bt, t, MINE, unit) { bt.retreat(t, "expired", true, false); } }
            }), 0.0, Owner::Unit(unit), false);
        }
    });
    Kit { skill, talents: vec![ambush, fallen], install: Some(install), trait_: Some(ProfileOv { splash_radius: Some(1.0), ..Default::default() }), ..Default::default() }
}
