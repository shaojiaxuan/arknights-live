//! The placement generator's layer-potential input (2026-12-17, placement plan B): stronghold-rl train/gen/lpfeat.py, the
//! same operations in the same order (f64), on the frozen table the bundle carries (`tab.lp`, layerpot.export_table()).
//!
//! Per state, the fielded operators (gen.rs Feats::fsl order) stand on a scattered layout (operator i at (0, 4 i) facing
//! RIGHT, no trait reaching another); base = the layout's ex-ante layer potential (layerpot.potential with the geometry,
//! unknown event rates counting 0); V[h][w] = the potential with w moved onto holder h's acting tile (front (0, 4h+1),
//! behind (0, 4h−1), around (1, 4h)) − base. Holder kinds (per form, from the table): 1 front (华法琳 / 阿米娅 grants,
//! 凛御银灰's 1-1 cap raise), 2 behind (佩佩 bond_allinrange b-4), 3 around (Mon3tr's x-4 cap raise). The generator reads
//! lpv = min(V, 64) / 16 (f64, then f32) and lpk (gen.rs step: the per-step gathers).
//!
//! The potential (layerpot.py): garrison_add_bond instances (own, and copies granted to the operator in front / itself /
//! all members), extra counts (act3autochess_gar_effect_ex_bond_cnt), per-battle caps raised by bondstackmax children
//! (flat / factor, grids, bond filters), targets per bond type (self, by id, the operators in range, the top bond); per
//! instance base = min(cap, n × triggers), events = min(triggers, ⌈cap / n⌉), + extra × events per target bond. Triggers:
//! skill casts (the table's casts per form and fight length, at suntShip's sp_ratio for elite operators when 绝技 is at
//! tier 2), 1 for battle-start traits, else the table's mean events per fight of the garrison id (none: 0).
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub const VMAX: f64 = 64.0;
pub const VSCALE: f64 = 16.0;
/// UP RIGHT DOWN LEFT: (dr, dc)
const VEC: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

fn rotate(dr: i32, dc: i32, d: usize) -> (i32, i32) {
    match d { 0 => (dc, -dr), 3 => (-dr, -dc), 2 => (-dc, dr), _ => (dr, dc) }
}
fn strs(v: Option<&Value>) -> Vec<String> { v.and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default() }
fn ostr(v: Option<&Value>) -> Option<String> { v.and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(|s| s.to_string()) }
fn bl(v: Option<&Value>) -> bool { v.and_then(|x| x.as_bool()).unwrap_or(false) }
fn of64(v: Option<&Value>) -> Option<f64> { v.and_then(|x| x.as_f64()) }

/// a bondstackmax child (cap raises)
struct Sm { glob: bool, rid: Option<String>, need: Vec<String>, by_self: bool, flat: Option<f64>, fac: Option<f64>, excl: bool }
/// a compact garrison record (layerpot.export_table `gar`)
struct Gar {
    ib: bool, ab: bool, ex: Option<f64>, gr: Option<String>, chk: Option<String>, all: bool, rowr: bool, sf: bool,
    ev: String, n: f64, cap: f64, bt: String, bids: Vec<String>, brid: Option<String>, tmp: bool, lvl: bool, sm: Option<Sm>,
}
struct Piece { g: Vec<String>, gold: bool, tier: f64, bonds: Vec<String>, hk: u8 }

pub struct LpTab {
    t: HashSet<String>,
    casts: HashMap<String, HashMap<String, [f64; 2]>>,
    rates: HashMap<String, HashMap<String, f64>>,
    gar: HashMap<String, Gar>,
    pieces: HashMap<String, Piece>,
    items: HashMap<String, (bool, Option<String>)>,
    grids: HashMap<String, Vec<(i32, i32)>>,
    core: Vec<String>,
}

/// one fielded operator: chess form, the piece's tier (`t`, None when 0 / missing), items, a 自选 piece's record bonds
#[derive(Clone, Debug)]
pub struct LpUnit { pub form: String, pub t: Option<f64>, pub items: Vec<String>, pub rec_bonds: Option<Vec<String>> }

impl LpTab {
    pub fn from_json(v: &Value) -> Result<LpTab, String> {
        let o = v.as_object().ok_or("lp table: not an object")?;
        let t: HashSet<String> = o.get("T").and_then(|x| x.as_object()).ok_or("lp table: T")?.keys().cloned().collect();
        let mut casts = HashMap::new();
        for (f, m) in o.get("casts").and_then(|x| x.as_object()).ok_or("lp table: casts")? {
            let mut mm = HashMap::new();
            for (k, a) in m.as_object().ok_or("lp table: casts row")? {
                let a = a.as_array().ok_or("lp table: casts pair")?;
                mm.insert(k.clone(), [a[0].as_f64().ok_or("lp table: casts value")?, a[1].as_f64().ok_or("lp table: casts value")?]);
            }
            casts.insert(f.clone(), mm);
        }
        let mut rates = HashMap::new();
        for (k, m) in o.get("rates").and_then(|x| x.as_object()).ok_or("lp table: rates")? {
            rates.insert(k.clone(), m.as_object().ok_or("lp table: rates row")?.iter().filter_map(|(g, r)| r.as_f64().map(|r| (g.clone(), r))).collect());
        }
        let mut gar = HashMap::new();
        for (gid, g) in o.get("gar").and_then(|x| x.as_object()).ok_or("lp table: gar")? {
            let sm = g.get("sm").filter(|x| x.is_object()).map(|s| Sm {
                glob: bl(s.get("glob")), rid: ostr(s.get("rid")), need: strs(s.get("need")), by_self: bl(s.get("self")),
                flat: of64(s.get("flat")), fac: of64(s.get("fac")), excl: bl(s.get("excl")) });
            gar.insert(gid.clone(), Gar {
                ib: bl(g.get("ib")), ab: bl(g.get("ab")), ex: of64(g.get("ex")), gr: ostr(g.get("gr")), chk: ostr(g.get("chk")),
                all: bl(g.get("all")), rowr: bl(g.get("rowr")), sf: bl(g.get("sf")), ev: ostr(g.get("ev")).unwrap_or_default(),
                n: of64(g.get("n")).unwrap_or(0.0), cap: of64(g.get("cap")).unwrap_or(f64::INFINITY), bt: ostr(g.get("bt")).unwrap_or_else(|| "bond_by_id".into()),
                bids: strs(g.get("bids")), brid: ostr(g.get("brid")), tmp: bl(g.get("tmp")), lvl: bl(g.get("lvl")), sm });
        }
        let mut pieces = HashMap::new();
        for (f, p) in o.get("pieces").and_then(|x| x.as_object()).ok_or("lp table: pieces")? {
            pieces.insert(f.clone(), Piece { g: strs(p.get("g")), gold: bl(p.get("gold")), tier: of64(p.get("tier")).unwrap_or(1.0), bonds: strs(p.get("bonds")),
                hk: p.get("hk").and_then(|x| x.as_u64()).unwrap_or(0) as u8 });
        }
        let items = o.get("items").and_then(|x| x.as_object()).map(|m| m.iter().map(|(k, r)| (k.clone(), (bl(r.get("c")), ostr(r.get("b"))))).collect()).unwrap_or_default();
        let mut grids = HashMap::new();
        for (k, g) in o.get("grids").and_then(|x| x.as_object()).ok_or("lp table: grids")? {
            grids.insert(k.clone(), g.as_array().map(|a| a.iter().filter_map(|x| { let x = x.as_array()?; Some((x[0].as_i64()? as i32, x[1].as_i64()? as i32)) }).collect()).unwrap_or_default());
        }
        Ok(LpTab { t, casts, rates, gar, pieces, items, grids, core: strs(o.get("core")) })
    }

    /// the holder kind of a form (0 none, 1 front, 2 behind, 3 around)
    pub fn hk(&self, form: &str) -> u8 { self.pieces.get(form).map(|p| p.hk).unwrap_or(0) }

    /// layerpot.T_for's key
    fn tkey(&self, round: i64, kind: &str) -> String {
        let k = format!("{}:{}", kind, round);
        if self.t.contains(&k) { return k; }
        if kind != "normal" && self.t.contains(kind) { return kind.to_string(); }
        "default".to_string()
    }

    fn cells(&self, rid: &str, r: i32, c: i32, d: usize) -> Vec<(i32, i32)> {
        let mut out: Vec<(i32, i32)> = vec![];
        if let Some(g) = self.grids.get(rid) {
            for &(dr, dc) in g { let (a, b) = rotate(dr, dc, d); if !out.contains(&(r + a, c + b)) { out.push((r + a, c + b)); } }
        }
        out
    }

    /// layerpot.piece_bonds
    fn piece_bonds(&self, u: &LpUnit) -> Vec<String> {
        let mut out: Vec<String> = match &u.rec_bonds { Some(b) => b.clone(), None => self.pieces.get(&u.form).map(|p| p.bonds.clone()).unwrap_or_default() };
        if u.items.len() >= 2 {
            let recs: Vec<(bool, Option<String>)> = u.items.iter().map(|i| self.items.get(i).cloned().unwrap_or((false, None))).collect();
            if recs.iter().any(|r| r.0) {
                let mut gb: Vec<String> = vec![];
                for r in &recs { if r.0 { continue; } if let Some(b) = &r.1 { if !gb.contains(b) { gb.push(b.clone()); } } }
                for b in gb { if !out.contains(&b) { out.push(b); } }
            }
        }
        out
    }
}

struct Inst<'a> { gid: &'a str, g: &'a Gar, cap: f64 }
struct Op<'a> {
    form: &'a str, r: i32, c: i32, dir: usize, tier: f64, gold: bool, g: Vec<(&'a str, &'a Gar)>,
    bonds: Vec<String>, active: Vec<String>, extra: f64, insts: Vec<Inst<'a>>,
}

fn is_member(tab: &LpTab, o: &Op, bond: &str, active: &HashSet<String>) -> bool {
    if o.bonds.iter().any(|b| b == bond) { return true; }
    tab.core.iter().any(|b| b == bond) && o.bonds.iter().any(|b| b == "maniShip") && active.contains("maniShip")
}

/// layerpot.build with the geometry
fn build<'a>(tab: &'a LpTab, ops: &mut [Op<'a>], active: &HashSet<String>) {
    for o in ops.iter_mut() { o.insts.clear(); o.extra = 0.0; }
    for o in ops.iter_mut() {
        let gs = o.g.clone();
        for (gid, g) in gs {
            if g.ab { o.insts.push(Inst { gid, g, cap: g.cap }); } else if let Some(e) = g.ex { o.extra += e; }
        }
    }
    // grants: (target, inst or extra) in loop order, applied in that order
    enum Add<'a> { I(Inst<'a>), E(f64) }
    let mut adds: Vec<(usize, Add)> = vec![];
    let mut owned: HashSet<(usize, &str, Option<usize>)> = HashSet::new();
    for (oi, o) in ops.iter().enumerate() {
        for &(_, g) in &o.g {
            let give = match &g.gr { Some(x) => x.as_str(), None => continue };
            let (give, g2) = match tab.gar.get_key_value(give) { Some((k, v)) => (k.as_str(), v), None => continue };
            if !g2.ib { continue; }
            let ok = |t: &Op| match &g.chk { None => true, Some(need) => is_member(tab, t, need, active) };
            let mut targets: Vec<usize> = vec![];
            if g.all { targets = (0..ops.len()).filter(|&t| ok(&ops[t])).collect(); }
            else if g.rowr { continue; }
            else {
                if g.sf && ok(o) { targets.push(oi); }
                let (a, b) = VEC[o.dir];
                // layerpot's `at` dict: the last operator on the tile
                if let Some(f) = ops.iter().rposition(|t| t.r == o.r + a && t.c == o.c + b) { if ok(&ops[f]) { targets.push(f); } }
            }
            for t in targets {
                let key = (t, give, if t != oi { Some(oi) } else { None });
                if !owned.insert(key) { continue; }
                if g2.ab { adds.push((t, Add::I(Inst { gid: give, g: g2, cap: g2.cap }))); } else if let Some(e) = g2.ex { adds.push((t, Add::E(e))); }
            }
        }
    }
    for (t, a) in adds { match a { Add::I(i) => ops[t].insts.push(i), Add::E(e) => ops[t].extra += e } }
    // cap raises (battle start, in lineup order)
    for oi in 0..ops.len() {
        let (orc, odir, obonds, gs) = ((ops[oi].r, ops[oi].c), ops[oi].dir, ops[oi].bonds.clone(), ops[oi].g.clone());
        for (_, g) in gs {
            let sm = match &g.sm { Some(s) => s, None => continue };
            if !sm.glob && sm.rid.is_none() { continue; }
            let cs: Option<Vec<(i32, i32)>> = if sm.glob { None } else {
                let mut cs = tab.cells(sm.rid.as_deref().unwrap(), orc.0, orc.1, odir);
                if sm.excl { cs.retain(|x| *x != orc); }
                Some(cs)
            };
            for ti in 0..ops.len() {
                if sm.by_self && (ti == oi || !ops[ti].bonds.iter().any(|b| obonds.contains(b))) { continue; }
                if !sm.need.is_empty() && !sm.need.iter().any(|b| is_member(tab, &ops[ti], b, active)) { continue; }
                if let Some(cs) = &cs { if !cs.contains(&(ops[ti].r, ops[ti].c)) { continue; } }
                for inst in ops[ti].insts.iter_mut() {
                    if !inst.cap.is_finite() { continue; }
                    if let Some(f) = sm.flat { inst.cap = inst.cap + f; } else if let Some(f) = sm.fac { inst.cap = (inst.cap * (1.0 + f)).floor(); }
                }
            }
        }
    }
}

/// layerpot._targets with the geometry: the number of distinct target bonds (each adds the instance's bound once)
fn n_targets(tab: &LpTab, oi: usize, inst: &Inst, ops: &[Op], active: &HashSet<String>) -> usize {
    let o = &ops[oi];
    let g = inst.g;
    let mut out: Vec<&str> = vec![];
    match g.bt.as_str() {
        "bond_self" => { for b in &o.active { if !out.contains(&b.as_str()) { out.push(b); } } }
        "bond_allinrange" => {
            let mut cs = tab.cells(g.brid.as_deref().unwrap_or("b-4"), o.r, o.c, o.dir);
            cs.retain(|x| *x != (o.r, o.c));
            for (ti, t) in ops.iter().enumerate() {
                if ti == oi || !cs.contains(&(t.r, t.c)) { continue; }
                for b in &t.active { if !out.contains(&b.as_str()) { out.push(b); } }
            }
        }
        "bond_actived_maxstack" => { return if o.active.is_empty() { 0 } else { 1 }; }
        _ => { for b in &g.bids { if active.contains(b) && !out.contains(&b.as_str()) { out.push(b); } } }
    }
    out.len()
}

/// layerpot.potential(…, geometry=True, unknown='zero')['total']
fn potential<'a>(tab: &'a LpTab, ops: &mut [Op<'a>], active: &HashSet<String>, tk: &str, kind: &str, sunt_on: bool) -> f64 {
    build(tab, ops, active);
    let mut total = 0f64;
    let rt = tab.rates.get(kind);
    for oi in 0..ops.len() {
        let o = &ops[oi];
        for inst in &o.insts {
            let g = inst.g;
            let n = g.n * (if g.lvl { o.tier } else { 1.0 });
            if n <= 0.0 { continue; }
            let nt = n_targets(tab, oi, inst, ops, active);
            if nt == 0 { continue; }
            let k: Option<f64> = match g.ev.as_str() {
                "gar_event_useskill" => Some(tab.casts.get(o.form).and_then(|m| m.get(tk)).map(|a| a[if o.gold && sunt_on { 1 } else { 0 }]).unwrap_or(0.0)),
                "gar_event_battlestart" | "gar_event_onstart" => Some(1.0),
                _ => rt.and_then(|m| m.get(inst.gid)).copied(),
            };
            if g.tmp { continue; }
            let cap = inst.cap;
            let (base, events) = match k {
                None => (0.0, 0.0),
                Some(k) => {
                    let nk = n * k;
                    let base = if nk < cap { nk } else { cap };
                    let events = if cap.is_finite() { let c = (cap / n).ceil(); if c < k { c } else { k } } else { k };
                    (base, events)
                }
            };
            let ex = o.extra * events;
            for _ in 0..nt { total += base + ex; }
        }
    }
    total
}

/// lpfeat.pair_table: (V [P × P] f64, holder kinds [P]). bonds: the state's `bonds` ({bond: [·, tier, ·]}).
pub fn pair_table(tab: &LpTab, units: &[LpUnit], bonds: Option<&Value>, round: i64, kind: &str) -> (Vec<f64>, Vec<u8>) {
    let p = units.len();
    let hk: Vec<u8> = units.iter().map(|u| tab.hk(&u.form)).collect();
    let mut v = vec![0f64; p * p];
    if p < 2 || hk.iter().all(|&k| k == 0) { return (v, hk); }
    let mut active: HashSet<String> = HashSet::new();
    let mut sunt = 0f64;
    if let Some(b) = bonds.and_then(|x| x.as_object()) {
        for (k, x) in b {
            let t = x.as_array().and_then(|a| a.get(1)).and_then(|y| y.as_f64());
            if crate::jsv::truthy(Some(x)) && t.map(|t| t > 0.0).unwrap_or(false) { active.insert(k.clone()); }
            if k == "suntShip" { sunt = t.unwrap_or(0.0); }
        }
    }
    let sunt_on = sunt >= 2.0;
    let tk = tab.tkey(round, kind);
    let mut ops: Vec<Op> = units.iter().enumerate().map(|(i, u)| {
        let pc = tab.pieces.get(&u.form);
        let bonds = tab.piece_bonds(u);
        let active_b: Vec<String> = bonds.iter().filter(|b| active.contains(*b)).cloned().collect();
        Op { form: &u.form, r: 0, c: 4 * i as i32, dir: 1, tier: u.t.unwrap_or_else(|| pc.map(|p| p.tier).unwrap_or(1.0)),
            gold: pc.map(|p| p.gold).unwrap_or(false) || u.form.ends_with("_b"),
            g: pc.map(|p| p.g.iter().filter_map(|g| tab.gar.get_key_value(g.as_str()).map(|(k, r)| (k.as_str(), r))).collect()).unwrap_or_default(),
            bonds, active: active_b, extra: 0.0, insts: vec![] }
    }).collect();
    let base = potential(tab, &mut ops, &active, &tk, kind, sunt_on);
    for h in 0..p {
        let at = match hk[h] { 1 => (0, 4 * h as i32 + 1), 2 => (0, 4 * h as i32 - 1), 3 => (1, 4 * h as i32), _ => continue };
        for w in 0..p {
            if w == h { continue; }
            ops[w].r = at.0; ops[w].c = at.1;
            v[h * p + w] = potential(tab, &mut ops, &active, &tk, kind, sunt_on) - base;
            ops[w].r = 0; ops[w].c = 4 * w as i32;
        }
    }
    (v, hk)
}

/// the generator's inputs: lpv = min(V, 64) / 16 as f32 (rows of non-holders 0), lpk
pub fn scaled(v: &[f64], hk: &[u8]) -> Vec<f32> {
    let p = hk.len();
    let mut out = vec![0f32; p * p];
    for h in 0..p { if hk[h] == 0 { continue; } for w in 0..p { let x = v[h * p + w]; out[h * p + w] = ((if x < VMAX { x } else { VMAX }) / VSCALE) as f32; } }
    out
}

/// layerpot._targets with the geometry, as (bond, number of target operators) in the Python dict's order
fn targets_full<'t>(tab: &LpTab, oi: usize, inst: &'t Inst<'t>, ops: &'t [Op<'t>], active: &HashSet<String>) -> Vec<(&'t str, usize)> {
    let o = &ops[oi];
    let g = inst.g;
    let mut out: Vec<(&'t str, usize)> = vec![];
    let mut add = |b: &'t str, n: usize, out: &mut Vec<(&'t str, usize)>| { if let Some(x) = out.iter_mut().find(|x| x.0 == b) { x.1 += n; } else { out.push((b, n)); } };
    match g.bt.as_str() {
        "bond_self" => { for b in &o.active { if !out.iter().any(|x| x.0 == b.as_str()) { out.push((b.as_str(), 1)); } } }
        "bond_allinrange" => {
            let mut cs = tab.cells(g.brid.as_deref().unwrap_or("b-4"), o.r, o.c, o.dir);
            cs.retain(|x| *x != (o.r, o.c));
            for (ti, t) in ops.iter().enumerate() {
                if ti == oi || !cs.contains(&(t.r, t.c)) { continue; }
                for b in &t.active { add(b.as_str(), 1, &mut out); }
            }
        }
        "bond_actived_maxstack" => { if let Some(b) = o.active.first() { out.push((b.as_str(), 1)); } }
        _ => { for b in &g.bids { if active.contains(b) && !out.iter().any(|x| x.0 == b.as_str()) { out.push((b.as_str(), 1)); } } }
    }
    out
}

/// layerpot.potential(…, geometry=True, unknown='zero') in full: (total, temp, by_bond in first-gain order). `by` false skips
/// the per-bond map (the hill climb needs only the sums).
fn potential_full<'a>(tab: &'a LpTab, ops: &mut [Op<'a>], active: &HashSet<String>, tk: &str, kind: &str, sunt_on: bool, by: bool) -> (f64, f64, Vec<(String, f64)>) {
    build(tab, ops, active);
    let (mut total, mut temp) = (0f64, 0f64);
    let mut by_bond: Vec<(String, f64)> = vec![];
    let rt = tab.rates.get(kind);
    for oi in 0..ops.len() {
        let o = &ops[oi];
        for inst in &o.insts {
            let g = inst.g;
            let n = g.n * (if g.lvl { o.tier } else { 1.0 });
            if n <= 0.0 { continue; }
            let tg = targets_full(tab, oi, inst, ops, active);
            if tg.is_empty() { continue; }
            if g.tmp { for (_, c) in &tg { temp += n * *c as f64; } continue; }
            let k: Option<f64> = match g.ev.as_str() {
                "gar_event_useskill" => Some(tab.casts.get(o.form).and_then(|m| m.get(tk)).map(|a| a[if o.gold && sunt_on { 1 } else { 0 }]).unwrap_or(0.0)),
                "gar_event_battlestart" | "gar_event_onstart" => Some(1.0),
                _ => rt.and_then(|m| m.get(inst.gid)).copied(),
            };
            let cap = inst.cap;
            let (base, events) = match k {
                None => (0.0, 0.0),
                Some(k) => {
                    let nk = n * k;
                    let base = if nk < cap { nk } else { cap };
                    let events = if cap.is_finite() { let c = (cap / n).ceil(); if c < k { c } else { k } } else { k };
                    (base, events)
                }
            };
            let ex = o.extra * events;
            for (b, _) in &tg {
                let v = base + ex;
                total += v;
                if by { if let Some(x) = by_bond.iter_mut().find(|x| x.0 == *b) { x.1 += v; } else { by_bond.push((b.to_string(), v)); } }
            }
        }
    }
    (total, temp, by_bond)
}

/// a lineup on a movable layout (engine/src/theory.rs, ECON_STAKE): layerpot.potential of the operators at their tiles
pub struct LpEval<'a> { tab: &'a LpTab, ops: Vec<Op<'a>>, active: HashSet<String>, tk: String, kind: String, sunt_on: bool }
impl<'a> LpEval<'a> {
    /// units at (r, c, dir 0–3 UP RIGHT DOWN LEFT) in plan order; bonds: the state's `bonds`
    pub fn new(tab: &'a LpTab, units: &'a [LpUnit], at: &[(i32, i32, usize)], bonds: Option<&Value>, round: i64, kind: &str) -> LpEval<'a> {
        let mut active: HashSet<String> = HashSet::new();
        let mut sunt = 0f64;
        if let Some(b) = bonds.and_then(|x| x.as_object()) {
            for (k, x) in b {
                let t = x.as_array().and_then(|a| a.get(1)).and_then(|y| y.as_f64());
                let nonempty = x.as_array().map(|a| !a.is_empty()).unwrap_or(false);
                if nonempty && t.map(|t| t > 0.0).unwrap_or(false) { active.insert(k.clone()); }
                if k == "suntShip" { sunt = t.unwrap_or(0.0); }
            }
        }
        let ops: Vec<Op> = units.iter().zip(at.iter()).map(|(u, &(r, c, d))| {
            let pc = tab.pieces.get(&u.form);
            let bonds = tab.piece_bonds(u);
            let active_b: Vec<String> = bonds.iter().filter(|b| active.contains(*b)).cloned().collect();
            Op { form: &u.form, r, c, dir: d, tier: u.t.unwrap_or_else(|| pc.map(|p| p.tier).unwrap_or(1.0)),
                gold: pc.map(|p| p.gold).unwrap_or(false) || u.form.ends_with("_b"),
                g: pc.map(|p| p.g.iter().filter_map(|g| tab.gar.get_key_value(g.as_str()).map(|(k, r)| (k.as_str(), r))).collect()).unwrap_or_default(),
                bonds, active: active_b, extra: 0.0, insts: vec![] }
        }).collect();
        let tk = tab.tkey(round, kind);
        LpEval { tab, ops, active, tk, kind: kind.to_string(), sunt_on: sunt >= 2.0 }
    }
    pub fn set(&mut self, i: usize, r: i32, c: i32, d: usize) { let o = &mut self.ops[i]; o.r = r; o.c = c; o.dir = d; }
    /// (permanent total, temporary total)
    pub fn sums(&mut self) -> (f64, f64) { let (t, m, _) = potential_full(self.tab, &mut self.ops, &self.active, &self.tk, &self.kind, self.sunt_on, false); (t, m) }
    /// (permanent total, temporary total, permanent per bond)
    pub fn full(&mut self) -> (f64, f64, Vec<(String, f64)>) { potential_full(self.tab, &mut self.ops, &self.active, &self.tk, &self.kind, self.sunt_on, true) }
}
