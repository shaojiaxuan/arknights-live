//! stronghold-rl/econ/score7.mjs scoreLineup (the per-operator breakdown `src` is display-only and left out).
use super::tabs::Tabs;
use crate::data::{BId, CId, Data};
use crate::game::*;
use crate::jsmath;
use serde_json::Value;
use std::collections::HashMap;

const S_W: f64 = 2.5;
const BATTLE_S: f64 = 90.0;
const CORE: [&str; 10] = ["yanShip", "sargonShip", "victoriaShip", "kjeragShip", "egirShip", "siracusaShip", "kazimierzShip", "ursusShip", "iberiaShip", "lethaniaShip"];

#[derive(Clone, Copy, Debug, Default)]
pub struct Rider { pub arts: f64, pub tru: f64, pub iberia: f64 }
#[derive(Clone, Copy, Debug, Default)]
pub struct ZRow { pub l: f64, pub atk: f64, pub atk_raw: f64, pub aspd: f64, pub amp: f64, pub pen: f64, pub rider: Rider }
pub type Tiers = Vec<(String, Vec<ZRow>)>; // tier key ("1", "2") → rows

pub struct Score {
    pub pairs: Vec<(String, f64, f64)>,
    pub norm_dps: f64,
    pub zf: HashMap<String, Vec<(String, Tiers)>>, // tk → bond → tiers
    pub zg: HashMap<String, Tiers>,
    pub zbase: HashMap<String, (f64, f64)>, // tk → (base.atk, base.cold)
}
fn res_f(r: f64) -> f64 { jsmath::max(0.05, 1.0 - r / 100.0) }
fn shred_at(l: f64) -> f64 { jsmath::min(100.0, 30.0 + 0.05 * l) }
fn sat(x: f64, k: f64) -> f64 { 1.0 - jsmath::exp(-jsmath::max(0.0, x) / k) }

impl Score {
    pub fn load(tabs: &Tabs) -> Score {
        let pairs: Vec<(String, f64, f64)> = tabs.pairs.iter().map(|k| { let mut it = k.split('/'); let d: f64 = it.next().unwrap().parse().unwrap(); let r: f64 = it.next().unwrap().parse().unwrap(); (k.clone(), d, r) }).collect();
        let mut a: Vec<f64> = tabs.ops.iter().filter(|(k, _)| !k.starts_with("diy:")).filter_map(|(_, o)| o.t.get("300/30").and_then(|r| r.first()).copied()).filter(|x| *x > 0.0).collect();
        a.sort_by(|x, y| x.partial_cmp(y).unwrap());
        let norm_dps = a[a.len() >> 1];
        let mut s = Score { pairs, norm_dps, zf: HashMap::new(), zg: HashMap::new(), zbase: HashMap::new() };
        let zj = &tabs.zones;
        let zl: Vec<f64> = zj["layers"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
        // ZF in file order (Object.entries)
        let mut zf_order: Vec<String> = vec![];
        for (tk, op) in crate::jsv::js_entries(zj["ops"].as_object().unwrap()) {
            if let Some(b) = op.get("base") { s.zbase.insert(tk.to_string(), (b.get("atk").and_then(|x| x.as_f64()).unwrap_or(f64::NAN), b.get("cold").and_then(|x| x.as_f64()).unwrap_or(0.0))); }
            if crate::jsv::truthy(op.get("err")) || !(op.get("base").and_then(|b| b.get("main")).and_then(|x| x.as_f64()).unwrap_or(0.0) > 0.0) { continue; }
            let t1 = s.dps_at(tabs, tk, "300/30", 1.0, false);
            let self_pct = op["base"].get("selfPct").and_then(|x| x.as_f64()).filter(|x| *x != 0.0).unwrap_or(0.0);
            let mut bonds: Vec<(String, Tiers)> = vec![];
            for (b, tiers) in crate::jsv::js_entries(op["bonds"].as_object().unwrap()) {
                let mut ts: Tiers = vec![];
                for (ti, rows) in crate::jsv::js_entries(tiers.as_object().unwrap()) {
                    let tin: f64 = ti.parse().unwrap_or(f64::NAN);
                    let rs: Vec<ZRow> = rows.as_array().unwrap().iter().map(|r| {
                        let ratk = r["atk"].as_f64().unwrap(); let raspd = r["aspd"].as_f64().unwrap(); let rl = r["L"].as_f64().unwrap();
                        let pred = (if t1 > 0.0 { s.dps_at(tabs, tk, "300/30", ratk, false) / t1 } else { ratk }) * aspd_curve(tabs.ops.get(tk), raspd, true).unwrap();
                        let mut amp = if pred > 0.0 { r["main"].as_f64().unwrap() / pred } else { 1.0 };
                        amp = jsmath::min(10.0, jsmath::max(0.3, amp));
                        if b == "preciShip" { amp = 1.0; }
                        let mut rider = Rider::default();
                        if let Some(ro) = r.get("rider").and_then(|x| x.as_object()) {
                            for (k, v) in crate::jsv::js_entries(ro) {
                                let v = v.as_f64().unwrap();
                                let mut it = k.splitn(2, '|'); let ty = it.next().unwrap(); let tag = it.next();
                                let res_meas = if b == "arcaneShip" && tin >= 2.0 { res_f(jsmath::max(0.0, 30.0 - shred_at(rl))) } else { res_f(30.0) };
                                if tag == Some("bond:iberia") { rider.iberia += v / res_f(30.0); } else if ty == "arts" { rider.arts += v / res_meas; } else { rider.tru += v; }
                            }
                        }
                        ZRow { l: rl, atk: ratk, atk_raw: (ratk - 1.0) * (1.0 + self_pct), aspd: raspd, amp, pen: r.get("pen").and_then(|x| x.as_f64()).filter(|x| *x != 0.0).unwrap_or(0.0), rider }
                    }).collect();
                    ts.push((ti.to_string(), rs));
                }
                bonds.push((b.to_string(), ts));
            }
            s.zf.insert(tk.to_string(), bonds);
            zf_order.push(tk.to_string());
        }
        // ZG: medians per bond / tier / layer index
        let mut acc: Vec<(String, Vec<(String, Vec<[Vec<f64>; 8]>)>)> = vec![];
        for tk in &zf_order {
            for (b, tiers) in &s.zf[tk] {
                let bi = match acc.iter().position(|x| &x.0 == b) { Some(i) => i, None => { acc.push((b.clone(), vec![])); acc.len() - 1 } };
                for (ti, rows) in tiers {
                    let ti_i = match acc[bi].1.iter().position(|x| &x.0 == ti) { Some(i) => i, None => { acc[bi].1.push((ti.clone(), zl.iter().map(|_| Default::default()).collect())); acc[bi].1.len() - 1 } };
                    for (i, r) in rows.iter().enumerate() {
                        let g = &mut acc[bi].1[ti_i].1[i];
                        g[0].push(r.atk); g[1].push(r.atk_raw); g[2].push(r.aspd); g[3].push(r.amp); g[4].push(r.pen); g[5].push(r.rider.arts); g[6].push(r.rider.tru); g[7].push(r.rider.iberia);
                    }
                }
            }
        }
        let med = |a: &Vec<f64>| { let mut s = a.clone(); s.sort_by(|x, y| x.partial_cmp(y).unwrap()); if s.is_empty() { 0.0 } else { s[s.len() >> 1] } };
        for (b, tiers) in acc {
            // JS: for (const ti of Object.keys(tiers)) — integer-like tier keys ascending
            let mut ts: Tiers = tiers.into_iter().map(|(ti, gs)| (ti, gs.iter().enumerate().map(|(i, g)| ZRow { l: zl[i], atk: med(&g[0]), atk_raw: med(&g[1]), aspd: med(&g[2]), amp: med(&g[3]), pen: med(&g[4]), rider: Rider { arts: med(&g[5]), tru: med(&g[6]), iberia: med(&g[7]) } }).collect())).collect();
            ts.sort_by_key(|x| x.0.parse::<u32>().unwrap_or(u32::MAX));
            s.zg.insert(b, ts);
        }
        s
    }
    /// dpsAt(id, k, m, table)
    pub fn dps_at(&self, tabs: &Tabs, id: &str, k: &str, m: f64, weak: bool) -> f64 {
        let op = match tabs.ops.get(id) { Some(o) => o, None => return 0.0 };
        let row = match if weak { op.weak.get(k) } else { op.t.get(k) } { Some(r) => r, None => return 0.0 };
        let mults = &tabs.mults;
        if m <= mults[0] { return jsmath::max(0.0, row[0] * m); }
        for i in 1..mults.len() { if m <= mults[i] { let f = (m - mults[i - 1]) / (mults[i] - mults[i - 1]); return row[i - 1] + f * (row[i] - row[i - 1]); } }
        let n = mults.len() - 1;
        let slope = (row[n] - row[n - 1]) / (mults[n] - mults[n - 1]);
        row[n] + slope * (m - mults[n])
    }
    fn zone_of(&self, tk: &str, b: &str, tier: i64, l: f64, generic: bool) -> Option<ZRow> {
        let t = (1.max(tier)).to_string();
        let own = self.zf.get(tk).and_then(|bs| bs.iter().find(|x| x.0 == b)).map(|x| &x.1);
        let src = match own { Some(s) => s, None => if generic { self.zg.get(b)? } else { return None } };
        let rows = src.iter().find(|x| x.0 == t).or_else(|| src.iter().find(|x| x.0 == "1")).map(|x| &x.1)?;
        Some(zone_rows(rows, l))
    }
    fn pair_of(&self, d: &Data, boss: Option<&str>) -> (String, f64, f64, String) {
        let st = boss.and_then(|b| d.rec("bosses", b)).and_then(|b| b.get("enemyKey")).and_then(|k| k.as_str()).and_then(|k| d.rec("enemies", k)).and_then(|e| e.get("stats")).filter(|s| s.is_object());
        match st {
            None => ("300/30".into(), 300.0, 30.0, "300/30".into()),
            Some(s) => {
                let (def, res) = (crate::jsv::to_number(s.get("def")), crate::jsv::to_number(s.get("res")));
                let near = |dd: f64, rr: f64| { let mut best = &self.pairs[0]; let mut bd = f64::INFINITY; for p in &self.pairs { let x = (p.1 - dd).abs() + 10.0 * (p.2 - rr).abs(); if x < bd { bd = x; best = p; } } best.0.clone() };
                (near(def, res), def, res, near(0.7 * def, 0.7 * res))
            }
        }
    }
}
fn zone_rows(rows: &[ZRow], l: f64) -> ZRow {
    let mut i = 1;
    while i < rows.len() - 1 && l > rows[i].l { i += 1; }
    let (a, b) = (rows[i - 1], rows[i]);
    let f = (l - a.l) / jsmath::max(1e-9, b.l - a.l);
    let lerp = |x: f64, y: f64| x + (y - x) * f;
    ZRow { l, atk: jsmath::max(0.0, lerp(a.atk, b.atk)), atk_raw: lerp(a.atk_raw, b.atk_raw), aspd: lerp(a.aspd, b.aspd), amp: jsmath::max(0.3, lerp(a.amp, b.amp)), pen: jsmath::max(a.pen, b.pen),
        rider: Rider { arts: jsmath::max(0.0, lerp(a.rider.arts, b.rider.arts)), tru: jsmath::max(0.0, lerp(a.rider.tru, b.rider.tru)), iberia: jsmath::max(0.0, lerp(a.rider.iberia, b.rider.iberia)) } }
}
/// aspdCurve(op, aspd, field) — None = null (aps without a curve)
pub fn aspd_curve(op: Option<&super::tabs::OpTab>, aspd: f64, dps: bool) -> Option<f64> {
    let c = op.and_then(|o| o.aspd.as_ref());
    let l = c.map(|c| &c.levels).filter(|l| !l.is_empty());
    let v = c.and_then(|c| if dps { c.dps.as_ref() } else { c.aps.as_ref() });
    match (l, v) {
        (Some(l), Some(v)) if v.first().map(|x| *x > 0.0).unwrap_or(false) => {
            let y = |i: usize| if dps { v[i] / v[0] } else { v[i] };
            let out = if aspd <= l[1] { y(0) + (y(1) - y(0)) * (aspd - l[0]) / (l[1] - l[0]) } else { y(1) + (y(2) - y(1)) * (aspd - l[1]) / (l[2] - l[1]) };
            Some(jsmath::max(if dps { 0.2 } else { 0.0 }, out))
        }
        _ => if dps { Some(jsmath::max(0.2, (100.0 + aspd) / 100.0)) } else { None },
    }
}

#[derive(Clone, Debug)]
struct Op {
    uid: u32, id: CId, tk: String, r: i32, c: i32, dir: Dir, key: Key,
    atk: f64, hp: f64, def: f64, bat: f64, aps: f64, sps: f64, reach: f64, elite: bool, healer: bool, ranged: bool, melee: bool,
    bonds: Vec<String>, items: Vec<u16>, z_atk: f64, cold: f64,
    atk_z: f64, r_a: f64, r_t: f64, r_i: f64, atk_pct: f64, atk_flat: f64, atk_x: f64, aspd: f64, amp: f64, x_magic: f64, x_true: f64, pen: f64, weak: bool, sp_boost: f64,
    hp_pct: f64, def_pct: f64, dmg_red: f64, heal_scale: f64, cold_item: f64, dmg_type: Option<String>, dps: f64, atk_abs: f64, rp: f64,
}
#[derive(Clone, Debug, Default)]
pub struct ScoreOut { pub total: f64, pub dmg: f64, pub surv: f64, pub pen: f64, pub per: Vec<(String, String, f64, f64)> }

impl<'d> Game<'d> {
    /// scoreLineup(gd, ps, { round, enemies, bossId })
    pub fn score_lineup(&self, tabs: &Tabs, sc: &Score, enemies: f64) -> ScoreOut {
        let d = self.d;
        let round = self.round as f64;
        let (bp_key, bp_def, bp_res, bp_pen) = sc.pair_of(d, self.boss_id.as_deref());
        let _ = bp_def;
        let bst = |b: &str| d.bid(b).and_then(|x| self.bonds[x as usize]);
        let act = |b: &str| bst(b).map(|s| s.active).unwrap_or(false);
        let tier = |b: &str| bst(b).map(|s| s.tier).unwrap_or(0);
        let lay = |b: &str| bst(b).map(|s| s.layers).filter(|x| *x != 0.0 && !x.is_nan()).unwrap_or(0.0);
        let n_active = d.bond_ids.iter().filter(|&&b| self.bonds[b as usize].map(|s| s.active).unwrap_or(false)).count() as f64;
        let mut board: Vec<Op> = vec![];
        for (k, p) in &self.board.v {
            if p.kind != Kind::Chess { continue; }
            let rec = d.ch(p.id);
            let st = &rec.stats;
            let sn = |f: &str| st.get(f).and_then(|x| x.as_f64()).filter(|x| *x != 0.0 && !x.is_nan());
            let pos = d.econ().chess_place_class(p.id);
            let items: Vec<u16> = p.items.iter().map(|x| x.id).collect();
            let tk = self.tab_key(p.id); // score7 tabKey: a 自选 piece is diy:<tier>:<charId>:<elite>
            let op = tabs.ops.get(&tk);
            let mut bonds: Vec<String> = rec.bond_names.clone();
            for b in crate::bonds::granted_bonds_by_morph(d, &items) { let s = d.bond(b).id.clone(); if !bonds.contains(&s) { bonds.push(s); } }
            let mut reach = 0.0f64;
            let grid: Vec<(f64, f64)> = if rec.range_grid.is_empty() && rec.raw.get("rangeGrid").map(|x| !x.is_array()).unwrap_or(true) { vec![(0.0, 0.0)] } else { rec.range_grid.clone() };
            for (a, b) in grid { reach = jsmath::max(reach, jsmath::hypot(&[a, b])); }
            let bat = sn("bat").unwrap_or(1.2);
            let zb = sc.zbase.get(&tk);
            board.push(Op {
                uid: p.uid, id: p.id, tk: tk.clone(), r: k.0, c: k.1, dir: p.dir.unwrap_or(Dir::Right), key: *k,
                atk: sn("atk").unwrap_or(0.0), hp: sn("maxHp").unwrap_or(0.0), def: sn("def").unwrap_or(0.0), bat,
                aps: op.map(|o| o.aps).filter(|x| *x != 0.0 && !x.is_nan()).unwrap_or(1.0 / bat), sps: op.map(|o| o.sps).filter(|x| *x != 0.0 && !x.is_nan()).unwrap_or(0.0), reach,
                elite: rec.is_golden, healer: rec.profession == "MEDIC" || rec.dmg_type.as_deref() == Some("heal"),
                ranged: rec.position.to_uppercase() == "RANGED" || pos == "ranged", melee: rec.position.to_uppercase() == "MELEE",
                bonds, items, z_atk: zb.map(|z| z.0).filter(|x| *x != 0.0 && !x.is_nan()).unwrap_or(sn("atk").unwrap_or(0.0)), cold: zb.map(|z| z.1).filter(|x| *x != 0.0 && !x.is_nan()).unwrap_or(0.0),
                atk_z: 0.0, r_a: 0.0, r_t: 0.0, r_i: 0.0, atk_pct: 0.0, atk_flat: 0.0, atk_x: 1.0, aspd: 0.0, amp: 1.0, x_magic: 0.0, x_true: 0.0, pen: 0.0, weak: false, sp_boost: 0.0,
                hp_pct: 0.0, def_pct: 0.0, dmg_red: 0.0, heal_scale: 0.0, cold_item: 0.0, dmg_type: rec.dmg_type.clone(), dps: 0.0, atk_abs: 0.0, rp: 0.0,
            });
        }
        // 调和
        if act("maniShip") { for o in board.iter_mut() { if o.bonds.iter().any(|b| b == "maniShip") { for b in CORE { if act(b) && !o.bonds.iter().any(|x| x == b) { o.bonds.push(b.to_string()); } } } } }
        let at = |board: &Vec<Op>, r: i32, c: i32| board.iter().position(|o| o.r == r && o.c == c);
        let member_idx = |board: &Vec<Op>, b: &str| -> Vec<usize> { (0..board.len()).filter(|&i| board[i].bonds.iter().any(|x| x == b)).collect() };
        // ---- equipment
        let mut heal = 0.0; let mut item_revives = 0.0;
        for oi in 0..board.len() {
            for &iid in &board[oi].items.clone() {
                let it = d.it(iid);
                let base = d.it(it.base);
                let eff = base.effect_id.clone().filter(|s| !s.is_empty()).or_else(|| it.effect_id.clone()).unwrap_or_default();
                let mut bb = serde_json::Map::new();
                for b in it.raw.get("buffs").and_then(|x| x.as_array()).cloned().unwrap_or_default() { if let Some(o) = b.get("bb").and_then(|x| x.as_object()) { for (k, v) in o { bb.insert(k.clone(), v.clone()); } } }
                let n = |k: &str, dd: f64| { match bb.get(k) { None => dd, Some(v) => { let x = crate::jsv::to_number(Some(v)); if x.is_finite() { x } else { dd } } } };
                let o = &mut board[oi];
                match eff.as_str() {
                    "eff_acarm041" | "eff_acarm045" | "eff_acarm043" | "eff_acarm125" | "eff_acarm117" => o.atk_pct += n("atk", 0.0),
                    "eff_acarm044" | "eff_acarm153" | "eff_acarm046" => { o.atk_pct += n("atk", 0.0); o.aspd += n("attack_speed", 0.0); }
                    "eff_acarm140" | "eff_acarm042" => { o.atk_pct += n("atk", 0.0); if eff == "eff_acarm042" && o.dmg_type.as_deref() == Some("arts") { o.amp *= 1.0 + 0.5 * n("damage_scale", 0.0); } }
                    "eff_acarm067" => { o.atk_pct += n("atk", 0.0); o.weak = true; }
                    "eff_acarm155" => { o.atk_pct += 0.4; o.aspd += n("attack_speed", 0.0); }
                    "eff_acarm138" => o.atk_pct += n("atk_cell", 0.0),
                    "eff_acarm141" => { let k = jsmath::min(n("max_layer", 8.0), n_active); o.atk_pct += n("atk", 0.0) * k; o.hp_pct += n("hp", 0.0) * k; }
                    "eff_acarm040" => o.atk_pct += n("atk", 0.0) * jsmath::min(n("atk_buff_cnt", 10.0), o.sps * BATTLE_S / 2.0),
                    "eff_acarm063" => { if o.reach >= 3.0 - 1e-6 { o.amp *= n("damage_scale", 1.0); } }
                    "eff_acarm119" => { let s = n("damage_scale", 1.0) - 1.0; let win = n("interval", 15.0); let dec = -n("damage_scale_minus", -0.04); let step = n("ex_interval", 0.5); o.amp *= 1.0 + (s * win + if dec > 0.0 { s * s / dec * step / 2.0 } else { 0.0 }) / BATTLE_S; }
                    "eff_acarm144" => o.amp *= 1.0 + 0.15 * (n("damage_scale", 1.0) - 1.0),
                    "eff_acarm150" => o.atk_x *= 1.0 + n("prob", 0.0) * (n("atk_scale", 1.0) - 1.0),
                    "eff_acarm149" => o.aspd += n("attack_speed", 0.0) * jsmath::min(n("layer_max", 60.0), o.aps * BATTLE_S / 2.0),
                    "eff_acarm132" => o.aspd += n("attack_speed", 0.0) * n("atk_speed_layer_max", 20.0) * if o.ranged { 0.75 } else { 0.25 },
                    "eff_acarm121" => {
                        o.aspd += 15.0;
                        let (r, c, dir) = (o.r, o.c, o.dir);
                        let side: [(i32, i32); 2] = if dir == Dir::Left || dir == Dir::Right { [(r - 1, c), (r + 1, c)] } else { [(r, c - 1), (r, c + 1)] };
                        let add = n("attack_speed", 10.0);
                        for (sr, scc) in side { if let Some(j) = at(&board, sr, scc) { board[j].aspd += add; } }
                    }
                    "eff_acarm133" => o.x_magic += n("atk_scale", 0.0),
                    "eff_acarm050" => o.sp_boost += n("sp_recovery_per_sec", 0.0),
                    "eff_acarm137" => o.sp_boost += 0.25 * 0.5,
                    "eff_acarm051" => o.amp *= 1.04,
                    "eff_acarm152" => o.heal_scale = n("heal_scale", 0.0),
                    "eff_acarm047" => o.def_pct += n("def", 0.0),
                    "eff_acarm127" | "eff_acarm056" | "eff_acarm054" | "eff_acarm118" => o.hp_pct += n("max_hp", 0.0),
                    "eff_acarm049" => o.hp_pct += n("init_max_hp", 0.0) + 0.5 * n("ex_max_hp", 0.0),
                    "eff_acarm147" => { o.hp_pct += n("hp_cell", 0.0); o.def_pct += n("def_cell", 0.0); }
                    "eff_acarm126" => heal += n("value", 0.0),
                    "eff_acarm068" => item_revives += 1.0,
                    "eff_acarm062" => o.cold_item = jsmath::max(if o.cold_item != 0.0 { o.cold_item } else { 0.0 }, n("prob", 0.12)),
                    _ => {}
                }
            }
        }
        for o in board.iter_mut() { if o.sp_boost != 0.0 && !o.sp_boost.is_nan() { o.sps *= 1.0 + o.sp_boost; } }
        let apply_z = |o: &mut Op, z: Option<ZRow>| { if let Some(z) = z { o.atk_z += z.atk_raw; o.aspd += z.aspd; o.amp *= z.amp; o.pen = jsmath::max(o.pen, z.pen); o.r_a += z.rider.arts; o.r_t += z.rider.tru; o.r_i = jsmath::max(o.r_i, z.rider.iberia); } };
        for b in ["yanShip", "siracusaShip", "lethaniaShip", "iberiaShip", "preciShip", "swiftShip", "suntShip", "raidShip", "docShip"] {
            if !act(b) { continue; }
            for o in board.iter_mut() {
                if b == "suntShip" && !o.elite { continue; }
                let mem = o.bonds.iter().any(|x| x == b);
                let z = sc.zone_of(&o.tk, b, tier(b), lay(b), mem);
                apply_z(o, z);
            }
        }
        if act("kazimierzShip") {
            let kz = jsmath::min(0.5 + 0.01 * lay("kazimierzShip"), 0.2 * board.len() as f64);
            for i in member_idx(&board, "kazimierzShip") {
                let z = sc.zone_of(&board[i].tk, "kazimierzShip", tier("kazimierzShip"), lay("kazimierzShip"), true);
                let z2 = match z { Some(mut z) => { z.atk_raw = kz; z } None => ZRow { atk_raw: kz, amp: 1.0, ..Default::default() } };
                apply_z(&mut board[i], Some(z2));
            }
        }
        if act("arcaneShip") {
            for o in board.iter_mut() {
                let mem = o.bonds.iter().any(|x| x == "arcaneShip");
                let z = match sc.zone_of(&o.tk, "arcaneShip", tier("arcaneShip"), lay("arcaneShip"), mem) { Some(z) => z, None => continue };
                let z1 = sc.zone_of(&o.tk, "arcaneShip", 1, lay("arcaneShip"), mem);
                let mut z3 = z; z3.amp = z1.map(|x| x.amp).unwrap_or(1.0);
                apply_z(o, Some(z3));
            }
        }
        let shred = if act("arcaneShip") && tier("arcaneShip") >= 2 { shred_at(lay("arcaneShip")) } else { 0.0 };
        if act("ursusShip") {
            let cap = 0.7 * enemies * if tier("ursusShip") >= 2 { 4.0 } else { 2.0 };
            let ursus_temp = cap * (1.0 - 60.0 / (2.0 * BATTLE_S));
            let le = lay("ursusShip") + ursus_temp;
            for i in member_idx(&board, "ursusShip") {
                let z = sc.zone_of(&board[i].tk, "ursusShip", tier("ursusShip"), le, true);
                apply_z(&mut board[i], z);
                board[i].hp_pct += 0.1 + 0.003 * le;
                if tier("ursusShip") >= 2 { board[i].dmg_red += jsmath::min(0.5, 0.15 + 0.0005 * le); }
            }
        }
        if act("soloShip") {
            let ms = member_idx(&board, "soloShip");
            let mut bases: Vec<CId> = vec![]; for &i in &ms { let b = d.base_chess(board[i].id); if !bases.contains(&b) { bases.push(b); } }
            if bases.len() == 1 { for i in ms { let z = sc.zone_of(&board[i].tk, "soloShip", 1, lay("soloShip"), true); apply_z(&mut board[i], z); board[i].hp_pct += 0.6; } }
        }
        if act("sargonShip") {
            let ms = member_idx(&board, "sargonShip");
            let rate: f64 = ms.iter().fold(0.0, |s, &i| s + board[i].sps);
            let t = 5.0 + 0.22 * lay("sargonShip");
            let mut s = 0.0; let n = 120;
            for i in 0..n { let tt = (i as f64 + 0.5) * BATTLE_S / n as f64; s += jsmath::min(25.0, rate * jsmath::min(tt, t)); }
            let stacks = s / n as f64;
            for i in ms { board[i].aspd += 12.0 * stacks; }
        }
        if act("kjeragShip") {
            let mut free = 1.0;
            for o in &board { let c = jsmath::max(o.cold, if o.cold_item != 0.0 && !o.cold_item.is_nan() { 1.0 - jsmath::exp(-o.cold_item * o.aps * 1.5) } else { 0.0 }); free *= 1.0 - jsmath::min(1.0, c); }
            let u = 1.0 - free; let hi = 1.35 + 0.01 * lay("kjeragShip");
            for i in member_idx(&board, "kjeragShip") { board[i].amp *= (1.25 + (jsmath::max(1.25, hi) - 1.25) * u) * if tier("kjeragShip") >= 2 { 1.1 } else { 1.0 }; }
        }
        if act("victoriaShip") {
            for i in member_idx(&board, "victoriaShip") {
                if !board[i].items.is_empty() { board[i].amp *= 1.25 + 0.008 * lay("victoriaShip"); }
                if tier("victoriaShip") >= 2 && !board[i].items.is_empty() { let add = board[i].items.iter().fold(0.0, |s, it| s + if d.it(*it).is_golden { 0.8 } else { 0.4 }); board[i].atk_pct += add; }
            }
        }
        if act("raidShip") { for i in member_idx(&board, "raidShip") { board[i].atk_pct += 0.6 * (0.25 + 0.01 * lay("raidShip")); board[i].hp_pct += 0.6 * (0.25 + 0.01 * lay("raidShip")); } }
        let mut summons = 0.0;
        if act("lethaniaShip") { summons += if tier("lethaniaShip") >= 2 { 20.0 } else { 10.0 }; }
        let mut egir_revives = 0.0;
        let mut devoured: Vec<usize> = vec![];
        if act("egirShip") {
            let ms = member_idx(&board, "egirShip");
            for &i in &ms { board[i].hp_pct += 0.35 + 0.01 * lay("egirShip"); }
            if ms.len() >= 2 {
                let dmg_of = |o: &Op| if o.healer { 0.0 } else { tabs.t0(&o.tk, &bp_key) };
                let mut sorted = ms.clone();
                sorted.sort_by(|&x, &y| { let v = dmg_of(&board[y]) - dmg_of(&board[x]); v.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal) });
                let a = sorted[0];
                let mut chain: Vec<usize> = ms.iter().copied().filter(|&i| i != a).collect();
                chain.sort_by(|&x, &y| { let v = board[y].hp * (1.0 + board[y].hp_pct) - board[x].hp * (1.0 + board[x].hp_pct); v.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal) });
                chain.truncate(4);
                let add = chain.iter().fold(0.0, |s, &i| s + board[i].atk);
                board[a].atk_flat += add;
                for &i in &chain { if board[i].hp * (1.0 + board[i].hp_pct) <= 5000.0 { devoured.push(i); } }
            }
            if tier("egirShip") >= 2 { egir_revives = 3.0; }
        }
        if act("skillfulShip") {
            let l = lay("skillfulShip"); let v = 10.0 + l; let wide = l >= 40.0;
            let mut got: Vec<usize> = vec![];
            for s in member_idx(&board, "skillfulShip") {
                if !got.contains(&s) { got.push(s); }
                for dr in -1..=1 { for dc in -1..=1 { if dr == 0 && dc == 0 { continue; } if !wide && dr != 0 && dc != 0 { continue; } if let Some(j) = at(&board, board[s].r + dr, board[s].c + dc) { if !got.contains(&j) { got.push(j); } } } }
            }
            for i in got { board[i].aspd += v; }
        }
        if act("emptyShip") { for o in board.iter_mut() { o.dmg_red += 0.2; if o.bonds.iter().any(|b| b == "emptyShip") { o.amp *= if o.elite { 1.4 } else { 1.2 }; } } }
        if act("steadShip") { for o in board.iter_mut() { o.hp_pct += 0.25 + 0.012 * lay("steadShip"); } }
        if act("deputShip") { for o in board.iter_mut() { o.def_pct += 0.15 + 0.012 * lay("deputShip"); } }
        if act("docShip") {
            for s in member_idx(&board, "docShip") {
                let rec = d.ch(board[s].id);
                let grid: Vec<(f64, f64)> = if rec.range_grid.is_empty() && rec.raw.get("rangeGrid").map(|x| !x.is_array()).unwrap_or(true) { vec![(0.0, 0.0)] } else { rec.range_grid.clone() };
                let keys: Vec<Key> = grid.iter().map(|&(dr, dc)| { let (a, b) = rotate_offset(dr as i32, dc as i32, board[s].dir); (board[s].r + a, board[s].c + b) }).collect();
                let in_range: Vec<usize> = (0..board.len()).filter(|&i| keys.contains(&board[i].key)).collect();
                heal += (0.16 + 0.0012 * lay("docShip")) * board[s].atk * in_range.len() as f64;
                if tier("docShip") >= 2 { for i in in_range { board[i].dmg_red += 0.15 + 0.0008 * lay("docShip"); } }
            }
        }
        // ---- damage
        let mut dmg = 0.0;
        let mut per = vec![];
        let pair_r = |k: &str| sc.pairs.iter().find(|p| p.0 == k).map(|p| p.2);
        for i in 0..board.len() {
            let o = board[i].clone();
            let m_a = (1.0 + o.atk_flat / jsmath::max(1.0, o.atk)) * jsmath::max(0.0, 1.0 + o.atk_z + o.atk_pct) * o.atk_x;
            let k = if o.pen > 0.0 { bp_pen.clone() } else { bp_key.clone() };
            let rp = jsmath::max(0.0, bp_res - shred) * (1.0 - o.pen);
            let rk = pair_r(&k).unwrap_or(bp_res);
            let mut main = sc.dps_at(tabs, &o.tk, &k, m_a, false);
            if shred > 0.0 && o.dmg_type.as_deref() == Some("arts") { main *= res_f(rp) / res_f(rk); }
            if o.weak && tabs.ops.get(&o.tk).map(|x| x.weak.contains_key(&bp_key)).unwrap_or(false) { main = jsmath::max(main, sc.dps_at(tabs, &o.tk, &bp_key, m_a, true)); }
            let op = tabs.ops.get(&o.tk);
            let aspd_f = aspd_curve(op, o.aspd, true).unwrap();
            let aps_now = aspd_curve(op, o.aspd, false).unwrap_or(o.aps * aspd_f);
            let aps0 = aspd_curve(op, 0.0, false).unwrap_or(o.aps);
            let atk_abs = o.z_atk * m_a;
            let riders = (if aps0 > 0.0 { aps_now / aps0 } else { aspd_f }) * atk_abs * (o.r_a * res_f(rp) + o.r_t) + aps_now * atk_abs * (o.x_magic * res_f(rp) + o.x_true);
            let counts = !o.healer && !devoured.contains(&i) && (o.dmg_type.as_deref().map(|s| !s.is_empty()).unwrap_or(false) || main > 0.0);
            let dps = if counts { (main * aspd_f + riders) * o.amp } else { 0.0 };
            board[i].dps = dps; board[i].atk_abs = atk_abs; board[i].rp = rp;
            let dd = dps / sc.norm_dps;
            dmg += dd;
            per.push((d.ch(o.id).id.clone(), key_str(o.key), jsmath::round(dps), jsmath::fixed_num(dd, 3)));
        }
        if act("iberiaShip") {
            let ib: Vec<usize> = (0..board.len()).filter(|&i| board[i].r_i > 0.0 && !board[i].healer && !devoured.contains(&i)).collect();
            if !ib.is_empty() {
                let val = |o: &Op| o.r_i * o.atk_abs * res_f(o.rp) * o.amp;
                let mut top = ib[0];
                for &j in &ib[1..] { if val(&board[j]) > val(&board[top]) { top = j; } }
                let dot = val(&board[top]);
                dmg += dot / sc.norm_dps;
                if let Some(row) = per.iter_mut().find(|x| x.1 == key_str(board[top].key)) { row.3 = jsmath::fixed_num(row.3 + dot / sc.norm_dps, 3); }
            }
        }
        for o in &board { if o.heal_scale != 0.0 && !o.heal_scale.is_nan() && o.dps != 0.0 && !o.dps.is_nan() { heal += o.heal_scale * o.dps; } }
        // ---- survival
        let tank = board.iter().fold(0.0, |s, o| s + o.hp * (1.0 + o.hp_pct) * (1.0 + 0.5 * o.def_pct) * (1.0 + 0.004 * o.def) / jsmath::max(0.2, 1.0 - jsmath::min(0.6, o.dmg_red)));
        let healers: Vec<&Op> = board.iter().filter(|o| o.healer).collect();
        heal += healers.iter().fold(0.0, |s, o| s + (o.atk / o.bat) * jsmath::max(0.0, 1.0 + o.atk_pct));
        let redeploy = if act("indomShip") { jsmath::min(1.0, 0.18 + 0.004 * lay("indomShip")) * board.iter().filter(|o| o.melee).count() as f64 } else { 0.0 };
        let share = if act("steadShip") && tier("steadShip") >= 2 { 1.0 } else { 0.0 };
        let revives = egir_revives + item_revives;
        let need = 0.6 + 0.12 * round;
        let mut surv = S_W * (2.0 * sat(tank / 20000.0, need) + 1.5 * sat(heal / 300.0, 1.0) + 0.6 * sat(redeploy, 2.0) + 0.6 * sat(summons, 10.0) + 0.4 * sat(revives, 2.0) + 0.3 * share);
        surv = jsmath::min(surv, 0.5 * dmg + 1.0);
        let mut pen = 0.0;
        if round >= 8.0 {
            if healers.is_empty() && heal < 100.0 { pen += S_W * (0.4 + 0.1 * (round - 8.0)); }
            if tank / 20000.0 < 0.35 * need { pen += S_W * (0.3 + 0.05 * (round - 8.0)); }
        }
        let _ = BId::default();
        ScoreOut { total: dmg + surv - pen, dmg, surv, pen, per }
    }
}
#[allow(dead_code)]
fn _v(_: &Value) {}
