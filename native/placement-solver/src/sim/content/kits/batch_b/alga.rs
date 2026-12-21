//! ver-alga.js — 奥尔佳 (char_4245_alga): S2 (bot loadout); talent aura on the talent grid (+ an elite enemy in range,
//! ×talent_scale during S2); the elite-first target pick.
use super::{install_aura_fn, mods, skill_on};
use crate::sim::content::kits::{grid_of, num, pos_dur, rec_bb, selected_skill_id, skill_rec, talent_bb, talent_grid};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::queries::{absolute_range_keys, TargetRule};
use crate::sim::skills::{SkillCtx, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use std::rc::Rc;

const S2: &str = "skchr_alga_2";

fn is_elite(b: &Battle, e: UId) -> bool {
    let x = &b.units[e];
    x.alive && (x.is_boss || matches!(&x.def, Def::Enemy(d) if d.rank == "ELITE" || d.rank == "BOSS"))
}
fn elite_in_range(b: &mut Battle, unit: UId) -> bool {
    let keys = b.units[unit].range_keys.clone();
    if keys.is_empty() { return false; }
    for e in b.enemies_in_keys(&keys, Some(unit), Some(TargetRule { can_hit_fly: true, ..Default::default() })) { if is_elite(b, e) { return true; } }
    false
}

pub fn alga(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let sid = selected_skill_id(b, u);
    if sid.as_deref() != Some(S2) { todo!("alga skill {:?}", sid); }
    let t0 = talent_bb(&chess, 0);
    let aura_grid = talent_grid(&chess, 0).filter(|g| !g.is_empty());
    let base_up = num(t0.get("alga[atk_up].atk"), 0.0);
    let check = num(t0.get("alga[check_enemy].atk"), 0.0);
    let rec = skill_rec(&chess, S2); let sbb = rec_bb(rec.as_ref());
    let g = grid_of(rec.as_ref());
    let dur = num(sbb.get("attack@debuff_duration"), 0.0);
    let taunt = num(sbb.get("attack@taunt_level"), 0.0);
    let s2 = SkillSpec {
        kind: Some("duration".into()), duration: pos_dur(rec.as_ref()),
        mods: Some(mods(&[("atkPct", num(sbb.get("atk"), 0.0))])),
        targeting: g.map(|g| Targeting { range_grid: Some(g), ..Default::default() }),
        attack: Some(ProfileOv { on_hit: Some(Rc::new(move |bt: &mut Battle, c: &mut SkillCtx| {
            let t = match c.target { Some(t) if bt.units[t].alive => t, _ => return };
            if dur > 0.0 { bt.apply_status(t, "sluggish", StatusOpts { duration: Some(dur), source: Some(c.unit), ..Default::default() }); }
            if taunt != 0.0 { bt.apply_status(t, "taunt", StatusOpts { value: Some(taunt), duration: if dur > 0.0 { Some(dur) } else { None }, source: Some(c.unit), ..Default::default() }); }
        })), ..Default::default() }),
        ..Default::default()
    };
    let skill = crate::sim::content::kits::select_spec(b, u, None, vec![(S2, s2)]);
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if let Some(grid) = aura_grid.clone() {
                if base_up != 0.0 || check != 0.0 {
                    let g2 = grid.clone();
                    install_aura_fn(bt, unit, "alga:aura", base_up.abs() + check.abs() + 1.0, 0.5,
                        Rc::new(move |b2: &mut Battle, a: UId| {
                            if b2.units[a].kind != Kind::Op { return false; }
                            let keys = absolute_range_keys(&g2, b2.units[unit].tile_r, b2.units[unit].tile_c, b2.units[unit].dir, 0.0);
                            keys.contains(&(b2.units[a].tile_r * COLS + b2.units[a].tile_c))
                        }),
                        Rc::new(move |b2: &mut Battle, _a: UId| {
                            let mut pct = base_up;
                            if check != 0.0 && elite_in_range(b2, unit) { pct += check; }
                            if skill_on(b2, unit, S2) {
                                let ts = num(b2.units[unit].skill.as_ref().unwrap().bb.get("talent_scale"), 1.0);
                                pct *= ts;
                            }
                            mods(&[("atkPct", pct)])
                        }));
                }
            }
            bt.on("beforeAttack", Rc::new(move |b2: &mut Battle, c: &mut Ctx| {
                if c.attacker != Some(unit) { return; }
                let prof = crate::sim::ai::effective_profile(b2, unit);
                let keys = b2.units[unit].range_keys.clone();
                let mut cands = b2.enemies_in_keys(&keys, Some(unit), Some(prof.rule()));
                for e in b2.blocked_targets(unit, Some(prof.rule())) { if !cands.contains(&e) { cands.push(e); } }
                let mut best: Option<UId> = None;
                for e in cands {
                    if !is_elite(b2, e) { continue; }
                    let ea = b2.units[e].s().atk;
                    let better = match best { None => true, Some(bb) => { let ba = b2.units[bb].s().atk; ea > ba + 1e-9 || ((ea - ba).abs() <= 1e-9 && b2.units[e].id < b2.units[bb].id) } };
                    if better { best = Some(e); }
                }
                if let Some(bb) = best { c.targets = vec![bb]; }
            }), 0.0, Owner::Unit(unit), false);
        })),
        ..Default::default()
    }
}
