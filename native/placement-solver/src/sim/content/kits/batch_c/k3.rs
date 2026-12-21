//! kits/ops chess_char_3_03 swire (诗怀雅), 3_05 skadi (斯卡蒂), 3_12 blemsh (瑕光), 3_14 slbell (初雪), 3_16 snakek (蛇屠箱), 3_18 vulpis (忍冬),
//! 3_20 kjera (耶拉) — tier3 helpers.
use super::super::{select_spec, up};
use super::{alive3, n3, need_skill, sel_bb, tbb, trait_bb_def, while_true};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::Value;
use std::rc::Rc;

/// 深海掠食者 targets (kits/ops/chess_char_3_05-skadi.js ABYSSAL)
const ABYSSAL: [&str; 6] = ["char_263_skadi", "char_143_ghost", "char_218_cuttle", "char_474_glady", "char_1023_ghost2", "char_4145_ulpia"];
fn has(v: &Value, k: &str) -> bool { v.get(k).map(|x| !x.is_null()).unwrap_or(false) }

/// 3_05 斯卡蒂: S2 跃浪击 (on deploy: ATK + for `duration` s), 深海掠食者, 迅捷出击, DRE-Y tide (once a lethal hit), DRE-X ×blocked
pub fn skadi(b: &mut Battle, u: UId) -> Kit {
    need_skill(b, u, "skadi", &["skchr_skadi_2", "skchr_skadi_3"]);
    let bb = sel_bb(b, u);
    let (t0, t1) = (tbb(b, u, 0), tbb(b, u, 1));
    let tb = trait_bb_def(b, u);
    let s2 = SkillSpec { kind: Some("duration".into()), activate_on_deploy: true, duration: Some(n3(bb.get("duration"), 20.0)), sp_cost: Some(0.0), sp_type: Some("none".into()),
        trigger_rule: Some("NEVER".into()), mods: Some(vec![("atkPct".into(), n3(bb.get("atk"), 0.0))]), ..Default::default() };
    // 涌潮悲歌: the `skill` spec, also keyed so it still runs when it is not the chess default (规程)
    let s3 = SkillSpec { kind: Some("duration".into()), mods: Some(vec![("atkPct".into(), n3(bb.get("atk"), 0.0)), ("defPct".into(), n3(bb.get("def"), 0.0)), ("hpPct".into(), n3(bb.get("max_hp"), 0.0))]), ..Default::default() };
    let skill = select_spec(b, u, None, vec![("skchr_skadi_2", s2), ("skchr_skadi_3", s3)]);
    let (patk, rt) = (n3(t0.get("atk"), 0.0), n3(t1.get("respawn_time"), 0.0));
    let tide = has(&tb, "value") || has(&tb, "hp_ratio");
    let hp_mul = if has(&tb, "value") { 1.0 - n3(tb.get("value"), 0.0) } else { n3(tb.get("max_hp"), 0.4) };
    let (t_aspd, t_ratio) = (n3(tb.get("attack_speed"), 0.0), n3(tb.get("hp_ratio"), 1.0));
    let ascale = n3(tb.get("atk_scale"), 0.0);
    let ascale1 = n3(tb.get("atk_scale"), 1.0);
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 编入队伍时: every Abyssal Hunter of this player
                let list = bt.ally_units.clone();
                for a in list {
                    let ok = bt.units[a].kind == Kind::Op && bt.units[a].owner_id == bt.units[unit].owner_id
                        && bt.units[a].def.op().char_id.as_deref().map(|c| ABYSSAL.contains(&c)).unwrap_or(false);
                    if !ok { continue; }
                    let mut bs = BuffSpec::new("talent:skadi_predator"); bs.mods = Some(vec![("atkPct".into(), patk)]); bs.persist = true; bs.allow_dead = true; bs.source = Some(unit);
                    bt.add_buff(a, bs);
                }
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| {
                if crate::jsv::truthy(bt.units[unit].mem.get("skadiSwift")) { return; }
                bt.units[unit].mem.insert("skadiSwift".into(), true.into());
                let r = bt.units[unit].base.respawn_time;
                bt.units[unit].base.respawn_time = crate::jsmath::max(0.0, r + rt);
            }),
        ],
        install: if tide { Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) { b2.units[unit].mem.insert("tideUsed".into(), false.into()); } }), 0.0, Owner::Unit(unit), false);
            bt.on("fatal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let prevented = c.extra.get("prevented").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false);
                if c.unit != Some(unit) || prevented || crate::jsv::truthy(b2.units[unit].mem.get("tideUsed")) { return; }
                b2.units[unit].mem.insert("tideUsed".into(), true.into());
                c.extra.insert("prevented".into(), true.into());
                let mut bs = BuffSpec::new("trait:skadi_tide"); bs.mods = Some(vec![("hpMul".into(), crate::jsmath::max(0.05, hp_mul)), ("aspd".into(), t_aspd)]); bs.visible = true;
                b2.add_buff(unit, bs);
                let mh = b2.units[unit].s().max_hp;
                b2.units[unit].hp = crate::jsmath::max(1.0, mh * t_ratio);
            }), -50.0, Owner::Unit(unit), false);
        })) } else { None },
        trait_: if ascale > 0.0 { Some(ProfileOv { dmg_mul_fn: Some(Rc::new(move |b2: &mut Battle, _x: UId, t: UId| if b2.units[t].blocked_by.is_some() { ascale1 } else { 1.0 })), ..Default::default() }) } else { None },
        ..Default::default()
    }
}
/// tier3 NINE
const NINE: [(f64, f64); 9] = [(1.0, -1.0), (1.0, 0.0), (1.0, 1.0), (0.0, -1.0), (0.0, 0.0), (0.0, 1.0), (-1.0, -1.0), (-1.0, 0.0), (-1.0, 1.0)];
/// tier3 gridKeys(grid, u)
fn grid_keys(b: &Battle, grid: &[(f64, f64)], u: UId) -> Vec<i32> { let x = &b.units[u]; crate::sim::queries::absolute_range_keys(grid, x.tile_r, x.tile_c, x.dir, 0.0) }

/// 3_12 瑕光: S3 先贤化身 (ATK / DEF, bonus arts per hit, heals another nearby ally per attack), 剑盾骑士 (hurt-SP allies gain SP
/// on attack), 仁慈 (sleepers first, ×atk_scale), GUA-Y damage taken −, GUA-X heals ×
pub fn blemsh(b: &mut Battle, u: UId) -> Kit {
    need_skill(b, u, "blemsh", &["skchr_blemsh_3"]);
    let d = b.units[u].def.op_rc();
    let bb = sel_bb(b, u);
    let (t0, t1) = (tbb(b, u, 0), tbb(b, u, 1));
    let tb = trait_bb_def(b, u);
    let bonus = n3(bb.get("attack@blemsh_s_3_extra_dmg[magic].atk_scale"), 0.0);
    let heal = n3(bb.get("heal_scale"), 0.0);
    let heal_grid: Vec<(f64, f64)> = d.skill.as_ref().and_then(|s| s.range_grid.clone()).filter(|g| !g.is_empty()).unwrap_or_else(|| NINE.to_vec());
    let mercy = n3(t1.get("atk_scale"), 1.0);
    let sk = SkillSpec {
        kind: Some("duration".into()), trigger_rule: Some("DEFAULT".into()),
        mods: Some(vec![("atkPct".into(), n3(bb.get("atk"), 0.0)), ("defPct".into(), n3(bb.get("def"), 0.0))]), heal: Some(false),
        attack: Some(ProfileOv { on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let t = match c.target { Some(t) => t, None => return };
            if bonus > 0.0 && bt.units[t].alive {
                let atk = bt.units[c.unit].s().atk;
                bt.deal_damage(Some(c.unit), t, crate::sim::attack::DmgOpts { amount: atk * bonus, typ: "arts".into(), is_skill: true, tags: vec!["skill".into(), "blemshBonus".into()], ..Default::default() });
            }
        })), ..Default::default() }),
        on_attack: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            if !(heal > 0.0) { return; }
            let unit = c.unit;
            let keys = grid_keys(bt, &heal_grid, unit);
            let ally = bt.injured_allies_in_keys(&keys, unit, false).into_iter().find(|&a| a != unit);
            if let Some(a) = ally { let atk = bt.units[unit].s().atk; bt.heal(unit, a, atk * heal, Default::default()); }
        })),
        ..Default::default()
    };
    let skill = select_spec(b, u, Some(sk), vec![]);
    let sp = n3(t0.get("sp"), 1.0);
    let dr = n3(tb.get("damage_resistance"), 0.0);
    let (ths, thr) = (n3(tb.get("heal_scale"), 0.0), n3(tb.get("hp_ratio"), 0.5));
    let ths1 = n3(tb.get("heal_scale"), 1.0);
    let install: Option<crate::sim::content::InstallFn> = if dr > 0.0 {
        Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            let mut bs = BuffSpec::new("trait:blemsh_guard"); bs.mods = Some(vec![("dmgTakenMul".into(), 1.0 - dr)]); bs.persist = true; bs.allow_dead = true;
            bt.add_buff(unit, bs);
        }))
    } else if ths > 0.0 {
        Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            bt.on("heal", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.source != Some(unit) { return; }
                let t = match c.target { Some(t) => t, None => return };
                if b2.units[t].hp_ratio() < thr { c.amount *= ths1; }
            }), 0.0, Owner::Unit(unit), false);
        }))
    } else { None };
    Kit {
        skill,
        trait_: Some(ProfileOv { hit_sleep: Some(true), ..Default::default() }),
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| {
                bt.units[unit].mem.insert("blemshKnight".into(), true.into());
                bt.on("attack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let a = match c.attacker { Some(a) => a, None => return };
                    if b2.units[a].kind != Kind::Op || b2.units[a].owner_id != b2.units[unit].owner_id || !b2.units[a].skill.as_ref().map(|s| s.sp_type == "hurt").unwrap_or(false) { return; }
                    if !alive3(b2, unit) || !super::super::chess2::is_leader(b2, unit, "blemshKnight") { return; }
                    super::super::chess2::give_sp3(b2, a, sp, "talent");
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| {
                bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.attacker != Some(unit) { return; }
                    // sleepersInRange(battle, unit)
                    let keys = b2.units[unit].range_keys.clone();
                    let es = b2.enemies.clone();
                    let mut s: Vec<UId> = vec![];
                    for e in es {
                        if !b2.units[e].alive || b2.units[e].hidden { continue; }
                        let f = b2.units[e].s().flags;
                        if !f.has("sleep") || f.has("untargetable") || b2.units[e].is_flying() || !super::super::body_in_range(b2, e, &keys) { continue; }
                        s.push(e);
                    }
                    if let Some(&s0) = s.first() {
                        let n = c.targets.len().max(1);
                        let mut t = vec![s0]; t.extend(c.targets.iter().copied().filter(|&x| x != s0));
                        t.truncate(n);
                        c.targets = t;
                    }
                }), 0.0, Owner::Unit(unit), false);
                bt.on("hit", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.source != Some(unit) { return; }
                    let t = match c.target { Some(t) => t, None => return };
                    if b2.units[t].side == Side::Enemy && b2.units[t].s().flags.has("sleep") { if let Some(d) = &c.info { d.borrow_mut().amount *= mercy; } } // 攻击力提升至 atk_scale, before DEF
                }), 0.0, Owner::Unit(unit), false);
            }),
        ],
        install,
        ..Default::default()
    }
}
/// tier3 onTiles(x, set): an ally by its tile, an enemy by its body
fn on_tiles(b: &Battle, x: UId, keys: &[i32]) -> bool {
    if b.units[x].side == Side::Ally { keys.contains(&(b.units[x].tile_r * crate::sim::COLS + b.units[x].tile_c)) } else { super::super::body_in_range(b, x, keys) }
}
type ModsOf = Rc<dyn Fn(&mut Battle, UId) -> Option<Mods>>;
/// tier3 aura(battle, unit, o): state of one tile aura (update() / update.clear())
struct Aura3 { unit: UId, key: String, ally: bool, dur: f64, filter: Option<Rc<dyn Fn(&mut Battle, UId) -> bool>>, mods: ModsOf, cur: std::cell::RefCell<Vec<UId>>,
    /// o.tiles(): None = the unit's current range (unit.rangeKeySet)
    tiles: Option<Rc<dyn Fn(&mut Battle) -> Vec<i32>>> }
impl Aura3 {
    fn drop_on(&self, b: &mut Battle, x: UId) {
        if let Some(bf) = b.units[x].find_buff(&self.key) { if bf.borrow().source == Some(self.unit) { b.remove_buff(x, &bf); } }
    }
    fn update(&self, b: &mut Battle) {
        let unit = self.unit;
        let mut next: Vec<UId> = vec![];
        if alive3(b, unit) {
            let keys = match &self.tiles { Some(f) => f(b), None => b.units[unit].range_keys.clone() };
            let list = if self.ally { b.ally_units.clone() } else { b.enemies.clone() };
            for x in list {
                { let u = &b.units[x]; if !u.alive || !u.deployed || u.hidden || u.kind == Kind::Device { continue; } }
                if self.ally && !(x == unit || !b.units[x].s().flags.has("isolated")) { continue; }
                if !on_tiles(b, x, &keys) { continue; }
                if let Some(f) = &self.filter { if !f(b, x) { continue; } }
                let m = match (self.mods)(b, x) { Some(m) => m, None => continue };
                let mut bs = BuffSpec::new(&self.key); bs.duration = Some(self.dur); bs.refresh = Some(Refresh::Extend); bs.mods = Some(m); bs.source = Some(unit); bs.tags = vec!["aura".into()];
                b.add_buff(x, bs);
                next.push(x);
            }
        }
        let cur = std::mem::take(&mut *self.cur.borrow_mut());
        for x in cur { if !next.contains(&x) { self.drop_on(b, x); } }
        *self.cur.borrow_mut() = next;
    }
    fn clear(&self, b: &mut Battle) {
        let cur = std::mem::take(&mut *self.cur.borrow_mut());
        for x in cur { self.drop_on(b, x); }
    }
}
/// aura(battle, unit, { key, side, interval, tiles: () => unit.rangeKeySet, filter, mods }); interval 0: the caller updates
fn aura3(b: &mut Battle, unit: UId, key: &str, ally: bool, iv: f64, filter: Option<Rc<dyn Fn(&mut Battle, UId) -> bool>>, mods: ModsOf) -> Rc<Aura3> {
    aura3_tiles(b, unit, key, ally, iv, filter, mods, None)
}
/// aura(battle, unit, { key, side, interval, tiles, filter, mods }) with its own tiles() (None: the unit's range)
#[allow(clippy::too_many_arguments)]
fn aura3_tiles(b: &mut Battle, unit: UId, key: &str, ally: bool, iv: f64, filter: Option<Rc<dyn Fn(&mut Battle, UId) -> bool>>, mods: ModsOf, tiles: Option<Rc<dyn Fn(&mut Battle) -> Vec<i32>>>) -> Rc<Aura3> {
    let dur = crate::jsmath::max(iv * 2.0, 0.1) + 0.05;
    let a = Rc::new(Aura3 { unit, key: key.to_string(), ally, dur, filter, mods, cur: std::cell::RefCell::new(vec![]), tiles });
    if iv > 0.0 { let a2 = a.clone(); b.every(iv, Rc::new(move |bt: &mut Battle, _s| a2.update(bt)), Owner::Unit(unit), true); }
    a
}

/// 3_03 诗怀雅 (kits/ops/chess_char_3_03-swire.js): S1 指挥调度 (the talent on the skill's range at ×talent_scale while it
/// runs), S2 协同作战 (ATK +, the talent ×talent_scale; also authored under `skills`: 规程·序列Ⅰ V3_1_1 makes S1 the
/// default), 近距离作战指导 (melee allies on the talent grid: ATK +)
pub fn swire(b: &mut Battle, u: UId) -> Kit {
    const S1: &str = "skchr_swire_1";
    const S2: &str = "skchr_swire_2";
    let d = b.units[u].def.op_rc();
    let bb = sel_bb(b, u);
    let t0 = tbb(b, u, 0);
    let t_grid: Vec<(f64, f64)> = d.talents.first().and_then(|t| t.range_grid.clone()).filter(|g| !g.is_empty()).unwrap_or_else(|| NINE.to_vec());
    let scale = n3(bb.get("talent_scale"), 1.0);
    // "第一天赋生效范围扩大" (talent_range_flag): the selected skill's range replaces the talent's while it is active
    let skill_t_grid: Option<Vec<(f64, f64)>> = if n3(bb.get("talent_range_flag"), 0.0) > 0.0 { d.skill.as_ref().and_then(|s| s.range_grid.clone()).filter(|g| !g.is_empty()) } else { None };
    // unit.mem.swireAura (the talent's aura update), refreshed at a skill's start / end
    let aura: Rc<std::cell::RefCell<Option<Rc<Aura3>>>> = Rc::new(std::cell::RefCell::new(None));
    let refresh = |a: &Rc<std::cell::RefCell<Option<Rc<Aura3>>>>| -> crate::sim::skills::SkillFn {
        let a = a.clone();
        Rc::new(move |bt: &mut Battle, _c: &mut SkillCtx| { let x = a.borrow().clone(); if let Some(x) = x { x.update(bt); } })
    };
    let s2 = |sbb: &Value| SkillSpec { kind: Some("duration".into()), mods: Some(vec![("atkPct".into(), n3(sbb.get("atk"), 0.0))]),
        on_start: Some(refresh(&aura)), on_end: Some(refresh(&aura)), ..Default::default() };
    // altSkills: skillData(id) — the selected skill with the kit's bb, any other its own chess.skills record
    let sel = super::super::selected_skill_id(b, u);
    let s2bb = if sel.as_deref() == Some(S2) && d.skill.is_some() { bb.clone() } else {
        d.raw.get("skills").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|s| s.get("skillId").and_then(|x| x.as_str()) == Some(S2)))
            .and_then(|s| s.get("bb")).filter(|x| x.is_object()).cloned().unwrap_or(Value::Object(Default::default()))
    };
    let s1 = SkillSpec { kind: Some("duration".into()), on_start: Some(refresh(&aura)), on_end: Some(refresh(&aura)), ..Default::default() };
    let skill = select_spec(b, u, Some(s2(&bb)), vec![(S1, s1), (S2, s2(&s2bb))]);
    let atk0 = n3(t0.get("atk"), 0.0);
    Kit {
        skill,
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            let (tg, sg) = (t_grid.clone(), skill_t_grid.clone());
            let tiles: Rc<dyn Fn(&mut Battle) -> Vec<i32>> = Rc::new(move |b2: &mut Battle| {
                let g = match &sg { Some(g) if super::skill_on(b2, unit) => g, _ => &tg };
                grid_keys(b2, g, unit)
            });
            let filter: Rc<dyn Fn(&mut Battle, UId) -> bool> = Rc::new(|b2: &mut Battle, a: UId| {
                // String(a.def?.position ?? 'MELEE').toUpperCase() === 'MELEE'
                let pos = match &b2.units[a].def { Def::Op(d) => d.v.get("position").cloned(), Def::Device(v) => v.get("position").cloned(), Def::Enemy(d) => d.v.get("position").cloned() };
                match pos { None | Some(Value::Null) => true, Some(Value::String(s)) => s.to_uppercase() == "MELEE", Some(_) => false }
            });
            let a = aura3_tiles(bt, unit, "talent:swire_guide", true, 0.2, Some(filter),
                Rc::new(move |b2: &mut Battle, _x: UId| Some(vec![("atkPct".into(), atk0 * if super::skill_on(b2, unit) { scale } else { 1.0 })])), Some(tiles));
            *aura.borrow_mut() = Some(a);
        })],
        ..Default::default()
    }
}

/// 3_14 初雪: S2 自然震慑 (DEF / RES shred on the enemies in range), 虚弱化 (low-HP enemies in range fragile), 双响 targets
pub fn slbell(b: &mut Battle, u: UId) -> Kit {
    need_skill(b, u, "slbell", &["skchr_slbell_2"]);
    let bb = sel_bb(b, u);
    let (t0, t1) = (tbb(b, u, 0), tbb(b, u, 1));
    let mr = n3(bb.get("magic_resistance"), 0.0);
    let mut shred: Mods = vec![("defPct".into(), n3(bb.get("def"), 0.0))];
    if mr != 0.0 { if mr.abs() < 1.0 { shred.push(("resMul".into(), crate::jsmath::max(0.0, 1.0 + mr))); } else { shred.push(("resFlat".into(), mr)); } }
    let mt = n3(t1.get("attack@max_target"), 1.0).floor();
    let st: Rc<std::cell::RefCell<Option<Rc<Aura3>>>> = Rc::new(std::cell::RefCell::new(None));
    let (s1, s2, s3) = (st.clone(), st.clone(), st);
    let sk = SkillSpec {
        kind: Some("duration".into()),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            if s1.borrow().is_none() { let m = shred.clone(); let a = aura3(bt, c.unit, "skill:slbell_shred", false, 0.0, None, Rc::new(move |_b, _x| Some(m.clone()))); *s1.borrow_mut() = Some(a); }
            let a = s1.borrow().clone().unwrap(); a.update(bt);
        })),
        on_tick: Some(Rc::new(move |bt: &mut Battle, _c: &mut SkillCtx| { let a = s2.borrow().clone(); if let Some(a) = a { a.update(bt); } })),
        on_end: Some(Rc::new(move |bt: &mut Battle, _c: &mut SkillCtx| { let a = s3.borrow().clone(); if let Some(a) = a { a.clear(bt); } })),
        ..Default::default()
    };
    let skill = select_spec(b, u, Some(sk), vec![]);
    let (hr, ds) = (n3(t0.get("hp_ratio"), 0.4), n3(t0.get("damage_scale"), 1.0));
    Kit {
        skill,
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            aura3(bt, unit, "talent:weak_fragile", false, 0.1, Some(Rc::new(move |b2: &mut Battle, e: UId| b2.units[e].hp_ratio() < hr)), Rc::new(move |_b, _x| Some(vec![("dmgTakenMul".into(), ds)])));
        })],
        trait_: if mt > 1.0 { Some(ProfileOv { max_targets: Some(mt), ..Default::default() }) } else { None },
        ..Default::default()
    }
}

/// 3_16 蛇屠箱: S2 壳状防御 (no attack, block +, DEF +, regen), 防御专精 DEF +, PRO-X DEF + while blocking
pub fn snakek(b: &mut Battle, u: UId) -> Kit {
    need_skill(b, u, "snakek", &["skchr_snakek_2"]);
    let bb = sel_bb(b, u);
    let t0 = tbb(b, u, 0);
    let tb = trait_bb_def(b, u);
    let sk = SkillSpec {
        kind: Some("duration".into()),
        mods: Some(vec![("defPct".into(), n3(bb.get("def"), 0.0)), ("blockCnt".into(), n3(bb.get("block_cnt"), 0.0)), ("hpRegenRatio".into(), n3(bb.get("hp_recovery_per_sec_by_max_hp_ratio"), 0.0))]),
        attack: Some(ProfileOv { no_attack: Some(true), ..Default::default() }),
        ..Default::default()
    };
    let skill = select_spec(b, u, Some(sk), vec![]);
    let def0 = n3(t0.get("def"), 0.0);
    let tdef = n3(tb.get("def"), 0.0);
    Kit {
        skill,
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            let mut bs = BuffSpec::new("talent:snakek_def"); bs.mods = Some(vec![("defPct".into(), def0)]); bs.persist = true; bs.allow_dead = true;
            bt.add_buff(unit, bs);
        })],
        install: if tdef > 0.0 { Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            while_true(bt, unit, "trait:snakek_block", Rc::new(move |b2: &mut Battle| !b2.units[unit].blocking.is_empty()), vec![("defPct".into(), tdef)]);
        })) } else { None },
        ..Default::default()
    }
}

/// 忍冬 S3's 迷彩 key
const CAMOU_KEY: &str = "vulpis:camou";

/// 3_18 忍冬: S3 隐狐之艺 (+DP, ATK, decaying ASPD, hits all blocked, stun per hit, 迷彩 after a kill), 追凶 (bonus arts on
/// marked enemies), 蓄势 (DP regen + out-of-combat regen), SOL-X ATK / DEF while blocking
pub fn vulpis(b: &mut Battle, u: UId) -> Kit {
    need_skill(b, u, "vulpis", &["skchr_vulpis_3"]);
    let d = b.units[u].def.op_rc();
    let bb = sel_bb(b, u);
    let (t0, t1) = (tbb(b, u, 0), tbb(b, u, 1));
    let tb = trait_bb_def(b, u);
    let skill_grid = d.skill.as_ref().and_then(|s| s.range_grid.clone()).filter(|g| !g.is_empty());
    let aspd0 = n3(bb.get("attack_speed"), 0.0);
    let dp = n3(bb.get("cost"), 0.0);
    let sk = SkillSpec {
        kind: Some("duration".into()), mods: Some(vec![("atkPct".into(), n3(bb.get("atk"), 0.0))]),
        attack: Some(ProfileOv { hit_all_blocked: Some(true), on_hit_status: Some(crate::sim::professions::OnHitStatus { key: "stun".into(), duration: n3(bb.get("attack@stun"), 0.2), value: None }), ..Default::default() }),
        targeting: skill_grid.map(|g| Targeting { range_grid: Some(g), ..Default::default() }),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            bt.remove_buff_key(unit, CAMOU_KEY);
            bt.units[unit].mem.insert("vulpisKill".into(), false.into());
            if dp > 0.0 { let o = bt.units[unit].owner_id.clone(); bt.add_dp(o.as_deref(), dp); }
            let mut bs = BuffSpec::new("skill:vulpis_aspd"); bs.mods = Some(vec![("aspd".into(), aspd0)]); bt.add_buff(unit, bs);
            let tl = bt.units[unit].skill.as_ref().unwrap().time_left;
            bt.units[unit].mem.insert("vulpisDur".into(), tl.into());
        })),
        on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let bf = bt.units[unit].find_buff("skill:vulpis_aspd");
            let (tl, sd) = { let s = bt.units[unit].skill.as_ref().unwrap(); (s.time_left, s.duration) };
            let md = super::mem_f(bt, unit, "vulpisDur").unwrap_or(0.0);
            let dur = if md != 0.0 && !md.is_nan() { md } else if sd != 0.0 && !sd.is_nan() { sd } else { 1.0 };
            if let Some(bf) = bf { bf.borrow_mut().mods = Some(vec![("aspd".into(), aspd0 * crate::jsmath::max(0.0, tl) / dur)]); bt.units[unit].mark_dirty(); }
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            bt.remove_buff_key(unit, "skill:vulpis_aspd");
            if c.reason != "death" && bt.units[unit].alive && crate::jsv::truthy(bt.units[unit].mem.get("vulpisKill")) {
                let mut bs = BuffSpec::new(CAMOU_KEY); bs.flags = Some(Flags::of(&["camou"])); bs.status = Some("camou".into()); bs.source = Some(unit);
                bt.add_buff(unit, bs);
            }
        })),
        ..Default::default()
    };
    let skill = select_spec(b, u, Some(sk), vec![]);
    let (iv0, sc0) = (n3(t0.get("interval"), 10.0), n3(t0.get("atk_scale"), 0.0));
    let bonus = n3(t1.get("delta_cost_increase_time"), 1.0) - 1.0;
    let quiet = n3(t1.get("interval"), 4.0);
    let regen = n3(t1.get("vulpis_t_2[heal][interval].hp_recovery_per_sec_by_max_hp_ratio"), 0.0);
    let (tatk, tdef) = (n3(tb.get("atk"), 0.0), n3(tb.get("def"), 0.0));
    Kit {
        skill,
        talents: vec![
            Rc::new(move |bt: &mut Battle, unit: UId| { // 追凶
                let marks: Rc<std::cell::RefCell<Vec<(u32, f64)>>> = Rc::new(std::cell::RefCell::new(vec![]));
                let busy = Rc::new(std::cell::Cell::new(false));
                bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    let e = match c.target { Some(e) => e, None => return };
                    let elem = c.extra.get("type").and_then(|x| x.as_str()) == Some("element");
                    let hunt = c.info.as_ref().map(|d| d.borrow().tags.iter().any(|t| t == "vulpisHunt")).unwrap_or(false);
                    if busy.get() || c.source != Some(unit) || b2.units[e].side != Side::Enemy || elem || hunt { return; }
                    // vulpis_t_1 filters incoming ADDITION (upstream 517917c2)
                    if c.info.as_ref().map(|d| d.borrow().attack_type == "ADDITION").unwrap_or(false) { return; }
                    let eid = b2.units[e].id;
                    let prev = marks.borrow().iter().find(|x| x.0 == eid).map(|x| x.1);
                    let t = match prev { Some(t) => t, None => { let t = b2.time; marks.borrow_mut().push((eid, t)); t } };
                    if b2.time - t <= iv0 + 1e-9 && b2.units[e].alive {
                        busy.set(true);
                        let atk = b2.units[unit].s().atk;
                        b2.deal_damage(Some(unit), e, crate::sim::attack::DmgOpts { amount: atk * sc0, typ: "arts".into(), can_dodge: Some(false), attack_type: Some("ADDITION".into()), apply_way: Some("NONE".into()), tags: vec!["talent".into(), "vulpisHunt".into(), "addition".into()], ..Default::default() });
                        busy.set(false);
                    }
                }), 0.0, Owner::Unit(unit), false);
                bt.on("kill", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if c.killer == Some(unit) && b2.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) { b2.units[unit].mem.insert("vulpisKill".into(), true.into()); }
                }), 0.0, Owner::Unit(unit), false);
            }),
            Rc::new(move |bt: &mut Battle, unit: UId| { // 蓄势
                bt.units[unit].mem.insert("vulpisDp".into(), true.into());
                bt.on("tick", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                    if !alive3(b2, unit) { return; }
                    if bonus > 0.0 && super::super::chess2::is_leader(b2, unit, "vulpisDp") { let o = b2.units[unit].owner_id.clone(); let n = b2.flags.dp_per_sec * c.dt * bonus; b2.add_dp(o.as_deref(), n); }
                    let on = b2.time - b2.units[unit].last_hit_at >= quiet && regen > 0.0;
                    let has = b2.units[unit].find_buff("talent:vulpis_regen").is_some();
                    if on && !has { let mut bs = BuffSpec::new("talent:vulpis_regen"); bs.mods = Some(vec![("hpRegenRatio".into(), regen)]); b2.add_buff(unit, bs); }
                    else if !on && has { b2.remove_buff_key(unit, "talent:vulpis_regen"); }
                }), 0.0, Owner::Unit(unit), false);
            }),
        ],
        install: if tatk > 0.0 || tdef > 0.0 { Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            while_true(bt, unit, "trait:vulpis_block", Rc::new(move |b2: &mut Battle| !b2.units[unit].blocking.is_empty()), vec![("atkPct".into(), tatk), ("defPct".into(), tdef)]);
        })) } else { None },
        ..Default::default()
    }
}
const DRONE_TAG: &str = "kjera:drone";
#[derive(Clone, Copy)]
struct Drone { lock: Option<UId>, scale: Option<f64> }
/// unit.mem.kjeraRel
struct Rel { mul: Option<crate::sim::professions::DmgMulFn>, ramp: Vec<(u32, f64, f64)>, cd: f64, target: Option<u32>, scale: Option<f64>, drones: Vec<Drone> }
/// stepMap(ramp, id, time, f)
fn step_map(ramp: &mut Vec<(u32, f64, f64)>, id: u32, time: f64, f: (f64, f64, f64)) -> f64 {
    let prev = ramp.iter().position(|x| x.0 == id);
    if let Some(i) = prev { if ramp[i].2 == time { return ramp[i].1; } }
    let s = match prev { None => f.0, Some(i) => crate::jsmath::min(f.2, ramp[i].1 + f.1) };
    match prev { Some(i) => { ramp[i].1 = s; ramp[i].2 = time; } None => ramp.push((id, s, time)) }
    s
}
/// acquire(battle, unit, rel)
fn acquire(b: &mut Battle, unit: UId, rel: &mut Rel) {
    let prof = b.units[unit].profile.clone().unwrap();
    let rule = prof.rule();
    let keys = b.units[unit].range_keys.clone();
    let mut cands = b.enemies_in_keys(&keys, Some(unit), Some(rule));
    for e in b.blocked_targets(unit, Some(rule)) { if !cands.contains(&e) { cands.push(e); } }
    b.sort_enemy_targets(unit, &mut cands, prof.priority.as_deref());
    let ok = |b: &mut Battle, e: UId| b.units[e].alive && b.can_target_enemy(Some(unit), e, Some(rule));
    let usable: Vec<UId> = cands.into_iter().filter(|&e| ok(b, e)).collect();
    let mut held: Vec<UId> = vec![];
    for d in rel.drones.iter_mut() {
        match d.lock { Some(l) if ok(b, l) => { if !held.contains(&l) { held.push(l); } } _ => { d.lock = None; d.scale = None; } }
    }
    for i in 0..rel.drones.len() {
        if rel.drones[i].lock.is_some() { continue; }
        let e = usable.iter().copied().find(|x| !held.contains(x)).or(usable.first().copied()).or_else(|| rel.drones.iter().find(|x| x.lock.is_some()).and_then(|x| x.lock));
        let e = match e { Some(e) => e, None => continue };
        if !held.contains(&e) { held.push(e); }
        rel.drones[i].lock = Some(e); rel.drones[i].scale = None;
    }
}

/// 3_20 耶拉: S2 心随意动 (kjeraRelease, restart false: +attack@cnt drones locked per enemy, ATK +, cold rolls), 低眉 ATK +
pub fn kjera(b: &mut Battle, u: UId) -> Kit {
    need_skill(b, u, "kjera", &["skchr_kjera_2"]);
    let bb = sel_bb(b, u);
    let t0 = tbb(b, u, 0);
    let n = 1 + crate::jsmath::max(0.0, n3(bb.get("attack@cnt"), 0.0).floor()) as usize;
    let (prob, cold) = (n3(bb.get("attack@prob"), 0.0), n3(bb.get("attack@cold"), 0.0));
    let st: Rc<std::cell::RefCell<Option<Rc<std::cell::RefCell<Rel>>>>> = Rc::new(std::cell::RefCell::new(None));
    let (s1, s2, s3, s4) = (st.clone(), st.clone(), st.clone(), st);
    let sk = SkillSpec {
        kind: Some("duration".into()), mods: Some(vec![("atkPct".into(), n3(bb.get("atk"), 0.0))]),
        on_start: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            // key: the kit trait's funnelMul (a function) — kept aside, the profile's set to null
            let mut p = (**bt.units[unit].profile.as_ref().unwrap()).clone();
            let mul = p.funnel_mul.take();
            p.pid = crate::sim::professions::new_pid();
            bt.units[unit].profile = Some(Rc::new(p));
            let ramp = bt.units[unit].funnel_map.clone().unwrap_or_default();
            let x = &bt.units[unit];
            let rel = Rel { mul, ramp, cd: 0.0, target: x.funnel_target, scale: x.funnel_scale, drones: vec![Drone { lock: None, scale: None }; n] };
            *s1.borrow_mut() = Some(Rc::new(std::cell::RefCell::new(rel)));
        })),
        on_tick: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let rc = match s2.borrow().clone() { Some(r) => r, None => return };
            if !bt.units[unit].alive || !bt.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) { return; }
            { let mut rel = rc.borrow_mut(); rel.cd = crate::jsmath::max(0.0, rel.cd - c.dt); acquire(bt, unit, &mut rel); }
            { let rel = rc.borrow(); if !rel.drones.iter().any(|d| d.lock.is_some()) || rel.cd > 1e-9 { return; } }
            let iv = bt.units[unit].s().interval;
            rc.borrow_mut().cd = iv;
            let f = bt.units[unit].profile.as_ref().and_then(|p| p.funnel).unwrap_or((0.2, 0.15, 1.1));
            let nd = rc.borrow().drones.len();
            for i in 0..nd {
                let l = match rc.borrow().drones[i].lock { Some(l) => l, None => continue };
                if !bt.units[l].alive { continue; }
                let lid = bt.units[l].id;
                let scale = { let mut rel = rc.borrow_mut(); step_map(&mut rel.ramp, lid, bt.time, f) };
                let (atk, asm) = { let s = bt.units[unit].s(); (s.atk, s.atk_scale_mul) };
                bt.deal_damage(Some(unit), l, crate::sim::attack::DmgOpts { amount: atk * asm * scale, typ: "arts".into(), is_skill: true, is_attack: false, tags: vec!["skill".into(), "drone".into(), DRONE_TAG.into()], ..Default::default() });
                if bt.units[l].alive && cold > 0.0 && bt.rng.chance(prob) {
                    bt.apply_status(l, "cold", crate::sim::status::StatusOpts { duration: Some(cold), source: Some(unit), ..Default::default() });
                }
            }
        })),
        on_end: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            let rc = match s3.borrow_mut().take() { Some(r) => r, None => return };
            let rel = rc.borrow();
            bt.units[unit].funnel_target = rel.target;
            bt.units[unit].funnel_scale = rel.scale;
            bt.units[unit].funnel_map = Some(rel.ramp.clone());
            if let Some(p) = bt.units[unit].profile.clone() { let mut p = (*p).clone(); p.funnel_mul = rel.mul.clone(); p.pid = crate::sim::professions::new_pid(); bt.units[unit].profile = Some(Rc::new(p)); }
        })),
        ..Default::default()
    };
    let skill = select_spec(b, u, Some(sk), vec![]);
    let (cnt, atk_hi, atk_lo) = (n3(t0.get("cnt"), 2.0), n3(t0.get("kjera_t_1[high].atk"), n3(t0.get("atk"), 0.0)), n3(t0.get("atk"), 0.0));
    Kit {
        skill,
        trait_: Some(ProfileOv { funnel_mul_fn: Some(Rc::new(super::super::chess3::funnel_map)), ..Default::default() }),
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            super::super::chess3::install_funnel_prune(bt, unit);
            let s4 = s4.clone();
            bt.on("damaged", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                let t = match c.target { Some(t) => t, None => return };
                let d = match &c.info { Some(d) => d.clone(), None => return };
                if s4.borrow().is_none() || c.source != Some(unit) || !b2.units[t].alive { return; }
                let d = d.borrow();
                if !d.is_attack || d.is_skill { return; }
                if d.tags.iter().any(|x| x == "addition" || x == "funnel" || x == DRONE_TAG) { return; }
                drop(d);
                if !(cold > 0.0) || !b2.rng.chance(prob) { return; }
                b2.apply_status(t, "cold", crate::sim::status::StatusOpts { duration: Some(cold), source: Some(unit), ..Default::default() });
            }), 0.0, Owner::Unit(unit), false);
        })),
        talents: vec![Rc::new(move |bt: &mut Battle, unit: UId| {
            bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(unit) { return; }
                let mut low = 0.0;
                for k in b2.units[unit].base_range_keys.clone().unwrap_or_default() {
                    let (r, cc) = (k / crate::sim::COLS, k % crate::sim::COLS);
                    if b2.grid.in_rect(r, cc) && b2.grid.is_low(r, cc) { low += 1.0; }
                }
                let atk = if low >= cnt { atk_hi } else { atk_lo };
                let mut bs = BuffSpec::new("talent:kjera_brow"); bs.mods = Some(vec![("atkPct".into(), atk)]); b2.add_buff(unit, bs);
            }), 0.0, Owner::Unit(unit), false);
        })],
        ..Default::default()
    }
}
