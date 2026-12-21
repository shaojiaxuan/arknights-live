//! ver-robrta.js — 罗比菈塔 (char_484_robrta): S2 (bot loadout: no attack, block / DEF, a device recharged and deployed
//! at its end); the 工匠 stock (op-ironmn.js deviceState / devicesUp / rechargeDevices / devicesLeaveWithOwner); the
//! 全自动造型仪 kit (DEF + shield layers on the melee operator it faces).
use super::mods;
use crate::sim::content::kits::{num, pos_dur, rec_bb, selected_skill_id, skill_rec, talent_bb, trait_bb, up};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::skills::{SkillCtx, SkillSpec};
use crate::sim::summons::SpawnOpts;
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use crate::game::Dir;
use std::cell::RefCell;
use std::rc::Rc;

const S2: &str = "skchr_robrta_2";
const TOKEN: &str = "token_10018_robrta_mach";

/// op-ironmn.js deviceState(unit): { stock, cap, devices } (unit.mem.craftsman)
#[derive(Default)]
pub struct Craft { pub stock: f64, pub cap: f64, pub devices: Vec<UId> }
pub type CraftRef = Rc<RefCell<Craft>>;
fn devices_up(b: &Battle, st: &CraftRef) -> Vec<UId> { st.borrow().devices.iter().copied().filter(|&d| up(b, d)).collect() }
/// rechargeDevices(unit, n)
fn recharge(st: &CraftRef, n: f64) { let mut s = st.borrow_mut(); s.stock = crate::jsmath::min(s.cap, s.stock + crate::jsmath::max(0.0, n)); }

/// Battle.unitAt(r, c): this._occ[r * COLS + c] (a living unit)
fn unit_at(b: &Battle, r: i32, c: i32) -> Option<UId> {
    let k = r * COLS + c;
    if k < 0 || k as usize >= b.occ.len() { return None; }
    b.occ[k as usize].filter(|&u| b.units[u].alive)
}
fn offset_tile(r: i32, c: i32, dr: i32, dc: i32, d: Dir) -> (i32, i32) { let (a, bb) = crate::game::rotate_offset(dr, dc, d); (r + a, c + bb) }
/// tier1.js summonTileFree(battle, r, c)
fn summon_tile_free(b: &Battle, r: i32, c: i32) -> bool { b.grid.in_rect(r, c) && !b.is_reserved_tile(r, c) }
fn face_owner(b: &Battle, r: i32, c: i32, owner: UId) -> Dir {
    let (tr, tc) = (b.units[owner].tile_r, b.units[owner].tile_c);
    if tr == r + 1 && tc == c { return Dir::Up; }
    if tr == r - 1 && tc == c { return Dir::Down; }
    if tc == c + 1 && tr == r { return Dir::Right; }
    if tc == c - 1 && tr == r { return Dir::Left; }
    b.units[owner].dir
}
fn device_tile(b: &Battle, unit: UId) -> Option<(i32, i32)> {
    for (dr, dc) in [(0, -1), (0, 1), (1, 0), (-1, 0)] {
        let (r, c) = offset_tile(b.units[unit].tile_r, b.units[unit].tile_c, dr, dc, b.units[unit].dir);
        if summon_tile_free(b, r, c) { return Some((r, c)); }
    }
    None
}

/// machineKit(owner): no attack; on its deployment, DEF + shield layers on the melee operator in front of it
fn machine_kit(owner: UId) -> Kit {
    Kit {
        trait_: Some(ProfileOv { no_attack: Some(true), ..Default::default() }),
        install: Some(Rc::new(move |bt: &mut Battle, dev: UId| {
            bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(dev) { return; }
                // tokenTalent(battle, owner): the token def's talent with a def or duration key
                let odef = b2.units[owner].def_id.clone();
                let td = b2.data.get_token(TOKEN, Some(&odef));
                let talent = td.as_ref().and_then(|d| d.talents.iter().find(|t| t.bb.get("def").map(|x| !x.is_null()).unwrap_or(false) || t.bb.get("duration").map(|x| !x.is_null()).unwrap_or(false)).cloned());
                let def_pct = num(talent.as_ref().and_then(|t| t.bb.get("def")), 0.0);
                let dur = num(talent.as_ref().and_then(|t| t.bb.get("duration")), 0.0);
                // shieldLayers(talent.desc) || shieldLayers(talent.descRaw): a normalised token talent carries neither ⇒ 2
                let layers = 2.0;
                let (r, cc) = offset_tile(b2.units[dev].tile_r, b2.units[dev].tile_c, 0, 1, b2.units[dev].dir);
                let a = match unit_at(b2, r, cc) { Some(a) if b2.units[a].kind == Kind::Op && b2.units[a].side == Side::Ally => a, _ => return };
                let melee = b2.units[a].def.op().position == "MELEE" || b2.units[a].profile.as_ref().map(|p| p.attack == "melee").unwrap_or(false);
                if !melee { return; }
                if !(dur > 0.0) { return; }
                if def_pct > 0.0 {
                    let mut bs = BuffSpec::new("robrta:def"); bs.mods = Some(mods(&[("defPct", def_pct)])); bs.duration = Some(dur); bs.refresh = Some(Refresh::Replace); bs.source = Some(dev); bs.tags = vec!["talent".into()];
                    b2.add_buff(a, bs);
                }
                if layers > 0.0 {
                    let mut bs = BuffSpec::new("robrta:shield"); bs.shield_hits = layers; bs.duration = Some(dur); bs.refresh = Some(Refresh::Replace); bs.visible = true; bs.source = Some(dev); bs.tags = vec!["talent".into()];
                    b2.add_buff(a, bs);
                }
            }), 0.0, Owner::Unit(dev), false);
        })),
        ..Default::default()
    }
}

/// placeDevice(battle, unit)
fn place_device(b: &mut Battle, unit: UId, st: &CraftRef) -> Option<UId> {
    let field = b.units[unit].mem.get("robrtaField").and_then(|x| x.as_f64()).filter(|x| *x != 0.0).unwrap_or(1.0);
    if st.borrow().stock <= 0.0 || devices_up(b, st).len() as f64 >= field { return None; }
    let (r, c) = device_tile(b, unit)?;
    st.borrow_mut().stock -= 1.0;
    let dir = face_owner(b, r, c, unit);
    let dev = b.spawn_token_with(unit, TOKEN, r, c, SpawnOpts { dir: Some(dir), untargetable: true, kit: Some(machine_kit(unit)), ..Default::default() });
    let dev = match dev { Some(d) => d, None => { st.borrow_mut().stock += 1.0; return None; } };
    if !st.borrow().devices.contains(&dev) { st.borrow_mut().devices.push(dev); }
    Some(dev)
}

pub fn robrta(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S2) { todo!("robrta skill {:?}", sid); }
    let stock_cap = crate::jsmath::max(1.0, (num(talent_bb(&chess, 0).get("cnt"), 3.0) + num(trait_bb(&chess).get("cnt"), 0.0)).floor());
    let rec = skill_rec(&chess, S2); let sbb = rec_bb(rec.as_ref());
    let st: CraftRef = Default::default();
    let n = num(sbb.get("robrta_s_2[recharge].cnt"), 0.0);
    let s2 = SkillSpec {
        kind: Some("duration".into()), duration: pos_dur(rec.as_ref()),
        mods: Some(mods(&[("blockCnt", num(sbb.get("block_cnt"), 0.0)), ("defPct", num(sbb.get("def"), 0.0))])),
        attack: Some(ProfileOv { no_attack: Some(true), ..Default::default() }),
        on_end: Some({ let st = st.clone(); Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            if !up(bt, c.unit) { return; }
            recharge(&st, n);
            place_device(bt, c.unit, &st);
        }) }),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, None, vec![(S2, s2)]);
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            let odef = bt.units[unit].def_id.clone();
            let td = bt.data.get_token(TOKEN, Some(&odef));
            let lim = td.as_ref().and_then(|d| d.v.get("stats").and_then(|s| s.get("deployLimit")).filter(|x| !x.is_null()).or(d.v.get("deployLimit")).cloned());
            let field = crate::jsmath::max(1.0, num(lim.as_ref(), 3.0).floor());
            bt.units[unit].mem.insert("robrtaField".into(), serde_json::json!(field));
            { let st = st.clone(); bt.on("deploy", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(unit) { return; }
                if devices_up(b2, &st).is_empty() { let mut s = st.borrow_mut(); s.cap = stock_cap; s.stock = stock_cap; }
                place_device(b2, unit, &st);
            }), 0.0, Owner::Unit(unit), false); }
            // devicesLeaveWithOwner(battle, unit)
            let st = st.clone();
            bt.on("death", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.unit != Some(unit) { return; }
                for d in devices_up(b2, &st) { b2.units[d].mem.insert("withOwner".into(), serde_json::json!(true)); b2.retreat(d, "expired", false, false); }
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}
