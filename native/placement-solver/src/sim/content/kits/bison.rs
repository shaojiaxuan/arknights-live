//! kits/ops/ver-bison.js — 拜松 (char_325_bison, 守护者): talent flat DEF (self, and an aura on the 先锋 / 近卫 behind),
//! module DEF while blocking, S1 (DEF), S2 (no attack, DEF + taunt, DEF aura on its skill range).
use super::{grid_of, install_aura, num, pos_dur, rec_bb, selected_skill_id, skill_rec, talent_bb, talent_grid, toggle_buff, trait_bb};
use crate::sim::content::{Kit, ProfileOv};
use crate::sim::defs::Grid;
use crate::sim::skills::{SkillSpec, Targeting};
use crate::sim::unit::*;
use crate::sim::{Battle, COLS};
use std::rc::Rc;

const S1: &str = "skcom_def_up[3]";
const S2: &str = "skchr_bison_2";

fn on_grid(b: &Battle, unit: UId, grid: &Grid, ally: UId) -> bool {
    if ally == unit { return false; }
    let u = &b.units[unit];
    let keys = crate::sim::queries::absolute_range_keys(grid, u.tile_r, u.tile_c, u.dir, 0.0);
    keys.contains(&(b.units[ally].tile_r * COLS + b.units[ally].tile_c))
}

pub fn kit(b: &mut Battle, u: UId) -> Kit {
    let chess = b.units[u].def.op().raw.clone();
    let t0 = talent_bb(&chess, 0);
    let tb = trait_bb(&chess);
    let behind = talent_grid(&chess, 0);
    let s2rec = skill_rec(&chess, S2);
    let s2grid = grid_of(s2rec.as_ref());
    let s2bb = rec_bb(s2rec.as_ref());
    let flat = num(t0.get("def"), 0.0);
    let ally_pct = num(s2bb.get("bison_s_2[ally].def"), 0.0);
    let sid = selected_skill_id(b, u);
    let build = |id: &str| -> SkillSpec {
        let rec = skill_rec(&chess, id);
        let sbb = rec_bb(rec.as_ref());
        if id == S1 { return SkillSpec { id: Some(id.into()), kind: Some("duration".into()), duration: pos_dur(rec.as_ref()), mods: Some(vec![("defPct".into(), num(sbb.get("def"), 0.0))]), ..Default::default() }; }
        if id == S2 {
            let g = grid_of(rec.as_ref());
            return SkillSpec { id: Some(id.into()), kind: Some("duration".into()), duration: pos_dur(rec.as_ref()), attack: Some(ProfileOv { no_attack: Some(true), ..Default::default() }),
                mods: Some(vec![("defPct".into(), num(sbb.get("bison_s_2[self].def"), 0.0)), ("taunt".into(), num(sbb.get("bison_s_2[self].taunt_level"), 0.0))]),
                targeting: g.map(|g| Targeting { range_grid: Some(g), ..Default::default() }), ..Default::default() };
        }
        SkillSpec { id: Some(id.into()), kind: Some("instant".into()), ..Default::default() }
    };
    let skill = sid.as_deref().map(|id| Rc::new(build(id)));
    let module_pct = tb.get("def").filter(|x| !x.is_null()).map(|x| num(Some(x), 0.0)).filter(|x| *x != 0.0);
    Kit {
        skill,
        install: Some(Rc::new(move |bt: &mut Battle, unit: UId| {
            if flat != 0.0 { toggle_buff(bt, unit, "bison:self", Rc::new(|_b: &mut Battle, _x: UId| true), vec![("defFlat".into(), flat)]); }
            if let (Some(g), true) = (behind.clone(), flat != 0.0) {
                install_aura(bt, unit, "bison:behind", flat.abs() + 1.0, 0.5, Rc::new(move |b2: &mut Battle, a: UId| {
                    on_grid(b2, unit, &g, a) && b2.units[a].kind == Kind::Op && { let p = b2.units[a].def.op().profession.as_str(); p == "PIONEER" || p == "WARRIOR" }
                }), vec![("defFlat".into(), flat)]);
            }
            if let Some(mp) = module_pct { toggle_buff(bt, unit, "bison:module", Rc::new(|b2: &mut Battle, x: UId| !b2.units[x].blocking.is_empty()), vec![("defPct".into(), mp)]); }
            if let (Some(g), true) = (s2grid.clone(), ally_pct != 0.0) {
                install_aura(bt, unit, "bison:s2", ally_pct.abs() + 1.0, 0.5, Rc::new(move |b2: &mut Battle, a: UId| {
                    a != unit && b2.units[a].kind != Kind::Device && b2.units[unit].skill.as_ref().map(|s| s.active && s.id == S2).unwrap_or(false) && on_grid(b2, unit, &g, a)
                }), vec![("defPct".into(), ally_pct)]);
            }
        })),
        ..Default::default()
    }
}
