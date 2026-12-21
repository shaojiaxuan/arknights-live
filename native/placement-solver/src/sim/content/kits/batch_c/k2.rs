//! kits/ops chess_char_2_05 harold (哈洛德), 2_11 kazema (风丸), 2_19 tinman (锡人).
use super::super::{num, select_spec, talent_bb, up};
use super::{need_skill, sel_bb};
use crate::sim::attack::DamageInfo;
use crate::sim::content::Kit;
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use std::cell::RefCell;
use std::rc::{Rc, Weak};

/// constants.js ELEMENT_GAUGE_MAX
const ELEMENT_GAUGE_MAX: f64 = 1000.0;
/// elemLoad(a): the largest element gauge
fn elem_load(b: &Battle, a: UId) -> f64 { let e = b.units[a].elem; crate::jsmath::max(e[0], crate::jsmath::max(e[1], crate::jsmath::max(e[2], crate::jsmath::max(e[3], crate::jsmath::max(e[4], e[5]))))) }
/// `d.haroldCut` (a field the JS kit writes on the DamageInfo): kept beside it, weakly keyed
type Cuts = RefCell<Vec<(Weak<RefCell<DamageInfo>>, f64)>>;
fn cuts(b: &mut Battle) -> Rc<Cuts> {
    if !b.ext.contains_key("harold:cut") { b.ext.insert("harold:cut", Rc::new(Cuts::new(vec![]))); }
    b.ext.get("harold:cut").cloned().unwrap().downcast::<Cuts>().ok().unwrap()
}

/// 2_05 哈洛德: S2 重症优先 (ASPD, heaviest element load first, extra element recovery on half-full gauges), 我即军营
pub fn harold(b: &mut Battle, u: UId) -> Kit {
    need_skill(b, u, "harold", &["skchr_harold_2"]);
    let chess = b.units[u].def.op().raw.clone();
    let bb = sel_bb(b, u);
    let t = talent_bb(&chess, 0);
    let s2 = super::super::t1x::on_default_skill(&chess);
    let half = ELEMENT_GAUGE_MAX / 2.0;
    let ts = num(bb.get("trait_scale"), 1.0);
    let half_set: Rc<RefCell<Option<Vec<u32>>>> = Rc::new(RefCell::new(None));
    let h1 = half_set.clone();
    let sk = SkillSpec {
        kind: Some("duration".into()), heal: Some(true), mods: Some(vec![("aspd".into(), num(bb.get("attack_speed"), 0.0))]),
        on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let tg = match c.target { Some(t) => t, None => return };
            let tid = bt.units[tg].id;
            if !h1.borrow().as_ref().map(|s| s.contains(&tid)).unwrap_or(false) || !(ts > 1.0) { return; }
            let unit = c.unit;
            let ehr = bt.units[unit].profile.as_ref().and_then(|p| p.heal.as_ref()).and_then(|h| h.element_heal_ratio).unwrap_or(0.0);
            let atk = bt.units[unit].s().atk;
            bt.heal_element(tg, atk * ehr * (ts - 1.0), None);
        })),
        ..Default::default()
    };
    let skill = select_spec(b, u, Some(sk), vec![]);
    let r = crate::jsmath::max(0.0, crate::jsmath::min(1.0, num(t.get("ep_damage_resistance"), 0.0)));
    Kit {
        skill,
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            if s2 {
                let h2 = half_set.clone();
                bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.attacker != Some(unit) || !b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) { return; }
                    let keys = b2.units[unit].range_keys.clone();
                    let cands = b2.injured_allies_in_keys(&keys, unit, true);
                    let mut keyed: Vec<(UId, f64, f64, f64)> = cands.into_iter().map(|a| (a, elem_load(b2, a), b2.units[a].hp_ratio(), b2.units[a].deploy_seq as f64)).collect();
                    keyed.sort_by(|x, y| crate::sim::queries::js_chain(&[y.1 - x.1, x.2 - y.2, x.3 - y.3]));
                    if !keyed.is_empty() { let n = c.targets.len().max(1); c.targets = keyed.iter().take(n).map(|k| k.0).collect(); }
                    let set: Vec<u32> = c.targets.iter().filter(|&&a| elem_load(b2, a) > half).map(|&a| b2.units[a].id).collect();
                    *h2.borrow_mut() = Some(set);
                }), 0.0, Owner::Unit(unit), false);
            }
            if r > 0.0 {
                bt.on("elementHit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let a = match c.target { Some(a) => a, None => return };
                    let d = match &c.info { Some(d) => d.clone(), None => return };
                    if !up(b2, unit) || b2.units[a].side != Side::Ally || d.borrow().typ != "element" || !(elem_load(b2, a) > half) { return; }
                    let k = b2.units[a].tile_r * COLS + b2.units[a].tile_c;
                    if !b2.units[unit].range_keys.contains(&k) { return; }
                    let cs = cuts(b2);
                    let prev = cs.borrow().iter().find(|x| x.0.upgrade().map(|p| Rc::ptr_eq(&p, &d)).unwrap_or(false)).map(|x| x.1).unwrap_or(0.0);
                    if r <= prev { return; }
                    d.borrow_mut().mul *= (1.0 - r) / (1.0 - prev);
                    let mut l = cs.borrow_mut();
                    l.retain(|x| x.0.upgrade().map(|p| !Rc::ptr_eq(&p, &d)).unwrap_or(false));
                    l.push((Rc::downgrade(&d), r));
                }), 20.0, Owner::Unit(unit), false);
            }
        })],
        ..Default::default()
    }
}

/// tier1.js freeTileAround(battle, unit, ok): the first free tile of Chebyshev ring 1 (front first, rotated by its direction)
fn free_tile_around(b: &Battle, u: UId, ok: impl Fn(&Battle, i32, i32) -> bool) -> Option<(i32, i32)> {
    const ORDER: [(i32, i32); 8] = [(0, 1), (1, 1), (-1, 1), (1, 0), (-1, 0), (0, -1), (1, -1), (-1, -1)];
    let (tr, tc, d) = (b.units[u].tile_r, b.units[u].tile_c, b.units[u].dir);
    for (dr, dc) in ORDER {
        let (a, c2) = crate::game::rotate_offset(dr, dc, d);
        let (r, c) = (tr + a, tc + c2);
        if !b.grid.in_rect(r, c) || b.is_reserved_tile(r, c) { continue; }
        if ok(b, r, c) { return Some((r, c)); }
    }
    None
}
/// 折纸生花: enemies on the 8 tiles around `src` take atk × damage_scale arts (air units too)
fn origami(b: &mut Battle, src: UId, atk: f64, ds: f64) {
    if !(ds > 0.0) { return; }
    let mut __li = 0usize; while __li < b.enemies.len() { let e = b.enemies[__li]; __li += 1;
        if !b.units[e].alive || b.units[e].hidden || b.units[e].s().flags.has("untargetable") || super::super::cheb(b, src, e) > 1.0 { continue; }
        b.deal_damage(Some(src), e, crate::sim::attack::DmgOpts { amount: atk * ds, typ: "arts".into(), is_skill: true, can_dodge: Some(false), tags: vec!["talent".into()], ..Default::default() });
    }
}

/// 2_11 风丸: S2 纸艺·双影 (lose HP, ATK +, the <替身> token beside her for the skill), 折纸生花 (arts around every <替身> that
/// appears), the 傀儡师 trait (professions.rs dollkeeper) with her <替身> stats, PUM-X ATK while substituted
pub fn kazema(b: &mut Battle, u: UId) -> Kit {
    need_skill(b, u, "kazema", &["skchr_kazema_2"]);
    let chess = b.units[u].def.op().raw.clone();
    let bb = sel_bb(b, u);
    let t = talent_bb(&chess, 0);
    let tb = super::super::trait_bb(&chess);
    let tok_id: String = chess.get("skill").and_then(|s| s.get("overrideTokenKey")).and_then(|x| x.as_str()).map(|s| s.to_string())
        .or_else(|| chess.get("tokens").and_then(|x| x.as_array()).and_then(|a| a.iter().map(|x| match x { serde_json::Value::String(s) => s.clone(), o => o.to_string() }).find(|x| x.contains("shadow") || x.contains("doll"))))
        .unwrap_or_else(|| "token_10022_kazema_shadow".into());
    let ds = num(t.get("damage_scale"), 0.0);
    let (atk, hp_ratio) = (num(bb.get("atk"), 0.0), num(bb.get("hp_ratio"), 0.0));
    let doll: Rc<RefCell<Option<UId>>> = Rc::new(RefCell::new(None));
    let (d1, d2, tk1) = (doll.clone(), doll, tok_id.clone());
    let sk = SkillSpec {
        kind: Some("duration".into()), mods: Some(vec![("atkPct".into(), atk)]),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let loss = bt.units[unit].hp * hp_ratio;
            if loss > 0.0 && bt.units[unit].hp - loss >= 1.0 { bt.deal_hp_lose(unit, loss, Some(unit), vec![], false); }
            let tile = match free_tile_around(bt, unit, |b2, r, c| b2.grid.can_stand(r, c, false)) { Some(t) => t, None => return };
            let dl = match bt.spawn_token(unit, &tk1, tile.0, tile.1, None) { Some(d) => d, None => return };
            *d1.borrow_mut() = Some(dl);
            let a = bt.units[dl].s().atk;
            origami(bt, dl, a, ds);
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, _c: &mut SkillCtx| {
            let d = d2.borrow_mut().take();
            if let Some(d) = d { if bt.units[d].alive { bt.retreat(d, "expired", true, false); } }
        })),
        ..Default::default()
    };
    let skill = select_spec(b, u, Some(sk), vec![]);
    let bonus = num(tb.get("atk"), 0.0);
    Kit {
        skill,
        trait_: Some(crate::sim::content::ProfileOv { doll_hits_fly: Some(true), ..Default::default() }),
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            let tok_id = tok_id.clone();
            bt.on("tick", Rc::new(move |b2: &mut Battle, _c: &mut Ctx| {
                let sub = up(b2, unit) && b2.units[unit].find_buff("trait:substitute").is_some();
                let kz = crate::jsv::truthy(b2.units[unit].mem.get("kzSub"));
                if sub && !kz {
                    b2.units[unit].mem.insert("kzSub".into(), true.into());
                    let odef = b2.units[unit].def_id.clone();
                    let ts = b2.data.get_token(&tok_id, Some(&odef)).map(|d| d.stats);
                    let mut mods: Mods = vec![];
                    if let Some(ts) = ts { if ts.atk > 0.0 { mods.push(("atkFlat".into(), ts.atk - b2.units[unit].base.atk)); } }
                    if let Some(ts) = ts { if ts.def.is_finite() { mods.push(("defFlat".into(), ts.def - b2.units[unit].base.def)); } }
                    if bonus > 0.0 { mods.push(("atkPct".into(), bonus)); }
                    let mut bs = BuffSpec::new("kazema:doll"); bs.mods = Some(mods); bs.tags = vec!["trait".into()];
                    b2.add_buff(unit, bs);
                    let a = b2.units[unit].s().atk;
                    origami(b2, unit, a, ds);
                } else if !sub && kz {
                    b2.units[unit].mem.insert("kzSub".into(), false.into());
                    b2.remove_buff_key(unit, "kazema:doll");
                }
            }), 0.0, Owner::Unit(unit), false);
        })],
        ..Default::default()
    }
}
/// refreshTinmanWither(battle, target, source, zone, duration, mul): one 凋敝魂灵 copy per zone, the strongest applies (×mul on BUFF damage)
fn refresh_wither(b: &mut Battle, target: UId, source: UId, zone: &str, mul: f64) -> Option<BuffRef> {
    if !(mul > 1.0) { return None; }
    const KEY: &str = "tinman:wither";
    let old = b.units[target].buffs.iter().find(|x| { let x = x.borrow(); x.key == KEY && x.data.get("zone").and_then(|z| z.as_str()) == Some(zone) }).cloned();
    if let Some(o) = old { { let mut x = o.borrow_mut(); x.time_left = f64::INFINITY; x.duration = f64::INFINITY; } return Some(o); }
    let mut bs = BuffSpec::new(KEY); bs.source = Some(source); bs.duration = Some(f64::INFINITY); bs.refresh = Some(Refresh::Independent); bs.max_stacks = Some(9007199254740991.0);
    bs.data.insert("mul".into(), mul.into()); bs.data.insert("zone".into(), zone.into());
    bs.injury_fn = Some(Rc::new(move |bt: &mut Battle, ev: &mut crate::sim::attack::InjuryEvent| {
        if ev.dmg.borrow().attack_type != "BUFF" { return; }
        let mut best: Option<BuffRef> = None;
        for x in bt.units[ev.target].buffs.iter().filter(|x| x.borrow().key == KEY) {
            let better = match &best { None => true, Some(bb) => { let (xm, xs) = { let y = x.borrow(); (y.data.get("mul").and_then(|v| v.as_f64()).unwrap_or(f64::NAN), y.seq) }; let (bm, bsq) = { let y = bb.borrow(); (y.data.get("mul").and_then(|v| v.as_f64()).unwrap_or(f64::NAN), y.seq) }; xm > bm || (xm == bm && xs < bsq) } };
            if better { best = Some(x.clone()); }
        }
        if best.map(|x| Rc::ptr_eq(&x, &ev.buff)).unwrap_or(false) { ev.amount *= mul; }
    }));
    b.add_buff(target, bs)
}
type Held = Rc<RefCell<Vec<(UId, Option<BuffRef>)>>>;
/// startTinmanCoverage's sync(): 凋敝魂灵 on the ground foes inside, the zone's hpRegen on the allies inside, both dropped outside
fn tin_sync(b: &mut Battle, source: UId, key: &str, x: f64, y: f64, radius: f64, mul: f64, regen: f64, held: &Held) {
    let mut covered: Vec<UId> = vec![];
    let set = |held: &Held, t: UId, bf: Option<BuffRef>| { let mut h = held.borrow_mut(); match h.iter_mut().find(|e| e.0 == t) { Some(e) => e.1 = bf, None => h.push((t, bf)) } };
    if mul > 1.0 {
        for t in b.foes_in_radius(x, y, radius, false) {
            if b.units[t].is_flying() { continue; }
            covered.push(t);
            let bf = refresh_wither(b, t, source, key, mul);
            set(held, t, bf);
        }
    }
    if regen > 0.0 {
        for t in b.allies_in_radius(x, y, radius, None, false) {
            if !(t == source || !b.units[t].s().flags.has("isolated")) { continue; }
            covered.push(t);
            let cur = held.borrow().iter().find(|e| e.0 == t).and_then(|e| e.1.clone());
            let on = cur.map(|c| b.units[t].buffs.iter().any(|x| Rc::ptr_eq(x, &c))).unwrap_or(false);
            if !on { let mut bs = BuffSpec::new(key); bs.source = Some(source); bs.mods = Some(vec![("hpRegen".into(), regen)]); let bf = b.add_buff(t, bs); set(held, t, bf); }
        }
    }
    let list = held.borrow().clone();
    for (t, bf) in list {
        if covered.contains(&t) { continue; }
        if let Some(bf) = bf { b.remove_buff(t, &bf); }
        held.borrow_mut().retain(|e| e.0 != t);
    }
}
/// startTinmanCoverage(battle, source, { key, x, y, radius, duration, mul, regen }): the landed unit's coverage for `duration` s
fn start_tin_coverage(b: &mut Battle, source: UId, key: String, x: f64, y: f64, radius: f64, duration: f64, mul: f64, regen: f64) -> Rc<dyn Fn(&mut Battle)> {
    let held: Held = Rc::new(RefCell::new(vec![]));
    let (h1, k1) = (held.clone(), key.clone());
    let sync: Rc<dyn Fn(&mut Battle)> = Rc::new(move |bt: &mut Battle| tin_sync(bt, source, &k1, x, y, radius, mul, regen, &h1));
    let mut hooks = vec![];
    if mul > 1.0 || regen > 0.0 { for ev in ["tick", "hit"] { let s = sync.clone(); hooks.push(b.on(ev, Rc::new(move |bt: &mut Battle, _c: &mut Ctx| s(bt)), 0.0, Owner::None, false)); } }
    let z = b.units[source].mem.get("tinZones").and_then(|v| v.as_f64()).unwrap_or(0.0);
    b.units[source].mem.insert("tinZones".into(), (z + 1.0).into());
    let h2 = held;
    b.after(duration, Rc::new(move |bt: &mut Battle, _s| {
        for h in &hooks { bt.off_handle(h); }
        let list = std::mem::take(&mut *h2.borrow_mut());
        for (t, bf) in list { if let Some(bf) = bf { bt.remove_buff(t, &bf); } }
        let z = bt.units[source].mem.get("tinZones").and_then(|v| v.as_f64()).unwrap_or(1.0);
        bt.units[source].mem.insert("tinZones".into(), crate::jsmath::max(0.0, z - 1.0).into());
    }), Owner::None, false);
    sync(b);
    sync
}

/// 2_19 锡人: S2 “大拉里” (tinmanKit: an alchemy unit at the target — arts per second to ground foes, hpRegen to allies,
/// 凋敝魂灵 ×BUFF damage inside, module SP while a unit exists)
pub fn tinman(b: &mut Battle, u: UId) -> Kit {
    need_skill(b, u, "tinman", &["skchr_tinman_2"]);
    let d = b.units[u].def.op_rc();
    let chess = d.raw.clone();
    let bb = sel_bb(b, u);
    let dur = num(bb.get("projectile_delay_time"), 10.0);
    let radius = num(bb.get("projectile_range"), 1.5);
    let dmg_scale = num(bb.get("atk_scale"), 0.0);
    let heal_ratio = num(bb.get("hp_recovery_per_sec_ratio"), 0.0);
    let wither = num(talent_bb(&chess, 1).get("skill@damage_scale"), 1.0);
    let sp_bonus = num(super::super::module_bb(&chess).get("sp_recovery_per_sec"), 0.0);
    let kind = if d.skill.as_ref().map(|s| s.max_charges).unwrap_or(1.0) > 1.0 { "charges" } else { "instant" };
    let sk = SkillSpec {
        kind: Some(kind.into()),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let tgt = super::super::enemies_in_grid(bt, unit, None, 1, None, true, true).first().copied().or_else(|| super::super::enemies_in_grid(bt, unit, None, 1, None, true, false).first().copied());
            let (fr, fc) = bt.units[unit].dir.vec();
            let (x, y) = match tgt { Some(t) => (bt.units[t].x, bt.units[t].y), None => (bt.units[unit].x + fc as f64, bt.units[unit].y + fr as f64) };
            let atk = bt.units[unit].s().atk;
            let seq = bt.units[unit].mem.get("tinZoneSeq").and_then(|v| v.as_f64()).unwrap_or(0.0) + 1.0;
            bt.units[unit].mem.insert("tinZoneSeq".into(), seq.into());
            let key = format!("tinman:zone:{}:{}", bt.units[unit].id, seq);
            let sync = start_tin_coverage(bt, unit, key, x, y, radius, dur, wither, atk * heal_ratio);
            super::super::t1x::make_zone(bt, dur, 1.0, Rc::new(move |b2: &mut Battle| {
                sync(b2);
                for e in b2.foes_in_radius(x, y, radius, false) {
                    if b2.units[e].is_flying() || b2.units[e].s().flags.has("untargetable") { continue; }
                    b2.deal_damage_req(None, Some(unit), e, crate::sim::attack::DmgOpts { amount: atk * dmg_scale, typ: "arts".into(), attack_type: Some("BUFF".into()),
                        calculation: Some("precomputed".into()), is_skill: true, tags: vec!["dot".into(), "zone".into()], ..Default::default() }, None);
                }
            }));
        })),
        ..Default::default()
    };
    let skill = select_spec(b, u, Some(sk), vec![]);
    Kit {
        skill,
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            super::super::t1x::sp_time_bonus(bt, unit, sp_bonus, Rc::new(move |b2: &mut Battle| b2.units[unit].mem.get("tinZones").and_then(|v| v.as_f64()).unwrap_or(0.0) > 0.0));
        })],
        ..Default::default()
    }
}
