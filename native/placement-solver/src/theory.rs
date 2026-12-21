//! The theoretical optimum of the predicted layers in the engine (ECON_STAKE, 2026-12-18): training/train/gen/theory.py
//! (lp_inspect's 「理论最优」, theory_opt) line by line, on the frozen table of `stake_tab.py export` (ECON_STAKE_TAB). It
//! replaces the Python layer servers (stake_lp.py) of the battle-free training.
//!
//! The value of a layout = layerpot.potential's permanent + temporary layers (crate::lpfeat::LpEval, the generator input's
//! port, parity-tested 12-17) + common.prep_positional. Steepest ascent over whole layouts from the board as it stands: an
//! operator to a free legal tile, two operators swapped, a holder (front / behind trait or a positional prep trait) turned,
//! and the link in one step; the best improving neighbour (ties to fewer moved operators, Python's stable sort) is taken
//! while the time cap lasts; at the end every move the value does not need is undone. A board with a summon on it is left
//! as it is (online.plan_legal's summon range rule is not ported; summons are benched at this point of the training).
use crate::lpfeat::{LpEval, LpTab, LpUnit};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const DIRS: [&str; 4] = ["UP", "RIGHT", "DOWN", "LEFT"];
const VEC: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];
fn dir_ix(s: &str) -> Option<usize> { DIRS.iter().position(|d| *d == s) }

struct PGar { k: String, et: String, count: f64, multi: f64, behind: bool, bond: Vec<String> }
struct PChess { sell: f64, g: Vec<String>, bonds: Vec<String> }
pub struct Tab { pub lp: LpTab, gar: HashMap<String, PGar>, chess: HashMap<String, PChess>, posk: Vec<String>, place_c: HashMap<String, String>, place_t: HashMap<String, String> }

fn strs(v: Option<&Value>) -> Vec<String> { v.and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default() }

impl Tab {
    pub fn from_json(v: &Value) -> Result<Tab, String> {
        let lp = LpTab::from_json(v.get("lp").ok_or("stake tab: lp")?)?;
        let p = v.get("prep").ok_or("stake tab: prep")?;
        let gar = p.get("gar").and_then(|x| x.as_object()).ok_or("stake tab: prep.gar")?.iter().map(|(k, g)| (k.clone(), PGar {
            k: g.get("k").and_then(|x| x.as_str()).unwrap_or("").to_string(), et: g.get("et").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            count: g.get("count").and_then(|x| x.as_f64()).unwrap_or(0.0), multi: g.get("multi").and_then(|x| x.as_f64()).unwrap_or(1.0),
            behind: g.get("dir").and_then(|x| x.as_str()) == Some("behind"), bond: strs(g.get("bond")) })).collect();
        let chess = p.get("chess").and_then(|x| x.as_object()).ok_or("stake tab: prep.chess")?.iter().map(|(k, c)| (k.clone(), PChess {
            sell: c.get("sell").and_then(|x| x.as_f64()).unwrap_or(1.0), g: strs(c.get("g")), bonds: strs(c.get("bonds")) })).collect();
        let posk = strs(p.get("posk"));
        let pl = v.get("place").ok_or("stake tab: place")?;
        let m = |k: &str| pl.get(k).and_then(|x| x.as_object()).map(|o| o.iter().map(|(a, b)| (a.clone(), b.as_str().unwrap_or("all").to_string())).collect()).unwrap_or_default();
        Ok(Tab { lp, gar, chess, posk, place_c: m("chess"), place_t: m("tokens") })
    }
    pub fn load(path: &str) -> Result<Tab, String> {
        let s = std::fs::read_to_string(path).map_err(|e| format!("{}: {}", path, e))?;
        let v: Value = serde_json::from_str(&s).map_err(|e| format!("{}: {}", path, e))?;
        Tab::from_json(&v)
    }
}

/// ECON_STAKE_TAB's table (None: unset — the layer servers are used)
pub fn tab() -> Option<&'static Tab> {
    static T: std::sync::OnceLock<Option<Tab>> = std::sync::OnceLock::new();
    T.get_or_init(|| std::env::var("ECON_STAKE_TAB").ok().filter(|s| !s.is_empty()).map(|p| Tab::load(&p).unwrap_or_else(|e| panic!("ECON_STAKE_TAB: {}", e)))).as_ref()
}

type Tile = (i32, i32);
fn tile_of(v: &Value) -> Option<Tile> {
    let s = v.as_str()?;
    let mut it = s.split(',').map(|x| x.trim().parse::<i32>());
    let r = it.next()?.ok()?; let c = it.next()?.ok()?;
    if it.next().is_some() { return None; }
    Some((r, c))
}
fn truthy_str(v: Option<&Value>) -> bool { match v { None | Some(Value::Null) => false, Some(Value::String(s)) => !s.is_empty(), Some(Value::Bool(b)) => *b, Some(Value::Number(n)) => n.as_f64().map(|x| x != 0.0).unwrap_or(false), _ => true } }
/// Python `p.get('rec')` truthy: a non-empty object
fn rec_of(p: &Value) -> Option<&Value> { p.get("rec").filter(|r| r.as_object().map(|o| !o.is_empty()).unwrap_or(false)) }

/// the result (stake_tab.py ref's fields)
pub struct Out { pub plan: Vec<(i64, Tile, usize)>, pub perm: Vec<(String, f64)>, pub total: f64, pub temp: f64, pub pos: f64, pub sum: f64, pub moved: usize, pub evals: usize, pub ms: f64, pub skipped: Option<&'static str> }
impl Out {
    pub fn plan_json(&self) -> Value { Value::Array(self.plan.iter().map(|(u, t, d)| json!([u, format!("{},{}", t.0, t.1), DIRS[*d]])).collect()) }
    pub fn json(&self) -> Value {
        json!({ "plan": self.plan_json(), "perm": Value::Object(self.perm.iter().map(|(b, v)| (b.clone(), json!(v))).collect()), "total": self.total, "temp": self.temp,
                "pos": self.pos, "sum": self.sum, "moved": self.moved, "evals": self.evals, "ms": self.ms, "skipped": self.skipped })
    }
}

/// common.prep_positional for the chess pieces at `at` (plan order: (piece, tile, dir))
fn prep_positional(tab: &Tab, active: &HashSet<String>, at: &[(&Value, Tile, usize)]) -> f64 {
    let bonds_of = |p: &Value| -> usize {
        let b: Vec<String> = match rec_of(p) { Some(r) => strs(r.get("bonds")), None => tab.chess.get(p["id"].as_str().unwrap_or("")).map(|c| c.bonds.clone()).unwrap_or_default() };
        b.iter().filter(|x| active.contains(*x)).count()
    };
    let gars = |p: &Value| -> Vec<&PGar> { tab.chess.get(p["id"].as_str().unwrap_or("")).map(|c| c.g.iter().filter_map(|g| tab.gar.get(g)).collect()).unwrap_or_default() };
    // the Python dict: tile → the last entry on it, iterated in first-insertion order
    let mut keys: Vec<Tile> = vec![];
    for x in at { if !keys.contains(&x.1) { keys.push(x.1); } }
    let get = |t: Tile| at.iter().rev().find(|x| x.1 == t);
    let front = |x: &(&Value, Tile, usize), k: i32| { let (fr, fc) = VEC[x.2]; get((x.1 .0 + fr * k, x.1 .1 + fc * k)) };
    let add_bond = |g: &PGar| g.bond.iter().filter(|b| active.contains(*b)).count() as f64 * g.count;
    let position = |x: &(&Value, Tile, usize), g: &PGar, amount: f64| -> f64 {
        let mut n = bonds_of(x.0) as f64 * amount;
        if let Some(o) = front(x, if g.behind { -1 } else { 1 }) { if o.0["uid"] != x.0["uid"] { n += bonds_of(o.0) as f64 * amount; } }
        n
    };
    let mut total = 0.0;
    for t in keys {
        let x = get(t).unwrap();
        for g in gars(x.0) {
            match g.k.as_str() {
                "SERVER_ADD_BOND_POSITION" => total += position(x, g, g.count),
                "SERVER_ADD_BOND_POSITION_COUNT_SELL_PRICE" => { let sell = tab.chess.get(x.0["id"].as_str().unwrap_or("")).map(|c| c.sell).unwrap_or(1.0); total += position(x, g, sell * g.multi); }
                "SERVER_FRONT_SAME_EFFECT_PREP_FIN" | "SERVER_FRONT_SAME_EFFECT_PREP_START" => {
                    let ev = if g.k.ends_with("FIN") { "SERVER_PREP_FIN" } else { "SERVER_PREP_START" };
                    let o = match front(x, 1) { Some(o) => o, None => continue };
                    for h in gars(o.0) {
                        if h.et != ev { continue; }
                        if h.k == "SERVER_ADD_BOND" { total += add_bond(h); } else if h.k == "SERVER_ADD_BOND_POSITION" { total += position(x, h, h.count); }
                    }
                }
                "SERVER_TRIGGER_ANOTHER" => {
                    let o = match front(x, 1) { Some(o) => o, None => continue };
                    for h in gars(o.0) { if h.et == "SERVER_GAIN" && h.k == "SERVER_ADD_BOND" { total += add_bond(h); } }
                }
                _ => {}
            }
        }
    }
    total
}

/// a change of the layout: (index into the plan order, tile, dir), at most three
type Ch = Vec<(usize, Tile, usize)>;

/// theory.theory_opt(state, base, cap) on a teach::state_of state (its `start` or, without one, the board as it stands)
pub fn opt_state(tab: &Tab, st: &Value, cap: f64) -> Result<Out, String> {
    let t0 = std::time::Instant::now();
    let pieces = st.get("pieces").and_then(|x| x.as_array()).ok_or("state: pieces")?;
    let on_board: Vec<&Value> = pieces.iter().filter(|p| truthy_str(p.get("at"))).collect();
    let by = |u: i64| on_board.iter().rev().find(|p| p["uid"].as_i64() == Some(u)).copied();
    let by_all = |u: i64| pieces.iter().rev().find(|p| p["uid"].as_i64() == Some(u));
    // the base plan
    let mut base: Vec<(i64, Tile, Option<usize>)> = vec![];
    let start = st.get("start").and_then(|x| x.as_array()).filter(|a| !a.is_empty());
    let mut bad = false;
    match start {
        Some(a) => for e in a {
            let u = e[0].as_i64().ok_or("start: uid")?; let t = tile_of(&e[1]).ok_or("start: tile")?;
            let d = match e.get(2).and_then(|x| x.as_str()).filter(|s| !s.is_empty()) { Some(s) => dir_ix(s), None => Some(1) };
            if d.is_none() { bad = true; }
            base.push((u, t, d));
        },
        None => for p in &on_board {
            let u = p["uid"].as_i64().ok_or("piece: uid")?; let t = tile_of(&p["at"]).ok_or("piece: at")?;
            let d = match p.get("d").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) { Some(s) => dir_ix(s), None => Some(1) };
            if d.is_none() { bad = true; }
            base.push((u, t, d));
        },
    }
    // the Python dict b0.where: one entry per uid (the last), in first-insertion order
    let mut order: Vec<i64> = vec![]; let mut w: Vec<(Tile, usize)> = vec![];
    for (u, t, d) in &base {
        let d = d.unwrap_or(1);
        match order.iter().position(|x| x == u) { Some(i) => w[i] = (*t, d), None => { order.push(*u); w.push((*t, d)); } }
    }
    let dm: HashMap<Tile, bool> = st.get("deployMap").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|e| Some((tile_of(&e[0])?, e[1].as_str() == Some("melee")))).collect()).unwrap_or_default();
    let mut tiles: Vec<Tile> = dm.keys().copied().collect(); tiles.sort();
    let kind_of = |p: &Value| p.get("kind").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(|s| s.to_string());
    let mov: Vec<usize> = (0..order.len()).filter(|&i| by(order[i]).map(|p| kind_of(p).is_none()).unwrap_or(false)).collect();
    let movset: HashSet<usize> = mov.iter().copied().collect();
    let place = |p: &Value| -> String {
        if kind_of(p).as_deref() == Some("token") { return tab.place_t.get(p["id"].as_str().unwrap_or("")).cloned().unwrap_or_else(|| "all".into()); }
        if let Some(r) = p.get("rec").filter(|r| !r.is_null()) {
            let melee = r.get("position").and_then(|x| x.as_str()).unwrap_or("ALL").to_uppercase() == "MELEE" && r.get("placeOnRanged") != Some(&Value::Bool(true));
            return if melee { "melee".into() } else { "all".into() };
        }
        tab.place_c.get(p["id"].as_str().unwrap_or("")).cloned().unwrap_or_else(|| "all".into())
    };
    let places: Vec<String> = order.iter().map(|u| by(*u).map(place).unwrap_or_else(|| "all".into())).collect();
    let okt = |i: usize, t: Tile| -> bool { match dm.get(&t) { None => false, Some(&m) => match places[i].as_str() { "melee" => m, "high" => !m, _ => true } } };
    // online.plan_legal on the base (every board piece once, tiles once, valid dirs, the place classes)
    let tokens = on_board.iter().any(|p| kind_of(p).as_deref() == Some("token"));
    let legal_base = !bad && {
        let set: HashSet<i64> = order.iter().copied().collect();
        let bset: HashSet<i64> = on_board.iter().filter_map(|p| p["uid"].as_i64()).collect();
        let uniq_u = base.iter().map(|x| x.0).collect::<HashSet<_>>().len() == base.len();
        let uniq_t = base.iter().map(|x| x.1).collect::<HashSet<_>>().len() == base.len();
        set == bset && uniq_u && uniq_t && (0..order.len()).all(|i| {
            let p = match by(order[i]) { Some(p) => p, None => return false };
            match kind_of(p).as_deref() { Some(k) if k != "token" => true, _ => okt(i, w[i].0) }
        })
    };
    // the lineup
    let units: Vec<LpUnit> = mov.iter().map(|&i| {
        let p = by_all(order[i]).unwrap();
        LpUnit { form: p["id"].as_str().unwrap_or("").to_string(), t: p.get("t").and_then(|x| x.as_f64()).filter(|x| *x != 0.0),
            items: strs(p.get("it")), rec_bonds: rec_of(p).map(|r| strs(r.get("bonds"))) }
    }).collect();
    let round = st.get("round").and_then(|x| x.as_i64()).filter(|x| *x != 0).unwrap_or(1);
    let kind = if truthy_str(st.get("hidden")) { "hidden" } else if truthy_str(st.get("boss")) { "final" } else { "normal" };
    let at0: Vec<(i32, i32, usize)> = mov.iter().map(|&i| (w[i].0 .0, w[i].0 .1, w[i].1)).collect();
    let mut ev = LpEval::new(&tab.lp, &units, &at0, st.get("bonds"), round, kind);
    let active: HashSet<String> = st.get("bonds").and_then(|x| x.as_object()).map(|o| o.iter().filter(|(_, v)| v.as_array().map(|a| !a.is_empty() && a.get(1).and_then(|y| y.as_f64()).map(|t| t > 0.0).unwrap_or(false)).unwrap_or(false)).map(|(k, _)| k.clone()).collect()).unwrap_or_default();
    let posh: HashSet<usize> = mov.iter().copied().filter(|&i| tab.chess.get(by(order[i]).unwrap()["id"].as_str().unwrap_or("")).map(|c| c.g.iter().any(|g| tab.gar.get(g).map(|r| tab.posk.contains(&r.k)).unwrap_or(false))).unwrap_or(false)).collect();
    let hk: HashMap<usize, u8> = mov.iter().map(|&i| (i, tab.lp.hk(by(order[i]).unwrap()["id"].as_str().unwrap_or("")))).collect();
    let faces: HashSet<usize> = mov.iter().copied().filter(|i| matches!(hk[i], 1 | 2) || posh.contains(i)).collect();
    let base_w = w.clone();
    let mut cache: HashMap<Vec<(i32, i32, u8)>, f64> = HashMap::new();
    let mut nev = 0usize;
    let chess_at = |w: &[(Tile, usize)]| -> Vec<(&Value, Tile, usize)> { mov.iter().map(|&i| (by_all(order[i]).unwrap(), w[i].0, w[i].1)).collect() };
    let mut parts = |ev: &mut LpEval, w: &[(Tile, usize)]| -> (f64, f64, f64) {
        for (j, &i) in mov.iter().enumerate() { ev.set(j, w[i].0 .0, w[i].0 .1, w[i].1); }
        let (t, m) = ev.sums();
        (t, m, if posh.is_empty() { 0.0 } else { prep_positional(tab, &active, &chess_at(w)) })
    };
    let mut val = |ev: &mut LpEval, w: &[(Tile, usize)], cache: &mut HashMap<Vec<(i32, i32, u8)>, f64>, nev: &mut usize| -> f64 {
        let key: Vec<(i32, i32, u8)> = mov.iter().map(|&i| (w[i].0 .0, w[i].0 .1, if faces.contains(&i) { w[i].1 as u8 } else { 255 })).collect();
        if let Some(v) = cache.get(&key) { return *v; }
        *nev += 1;
        let (t, m, p) = parts(ev, w);
        let v = 0.0 + t + m + p;
        cache.insert(key, v);
        v
    };
    let nmoved = |w: &[(Tile, usize)]| mov.iter().filter(|&&i| w[i] != base_w[i]).count();
    let apply = |w: &[(Tile, usize)], ch: &Ch| -> Vec<(Tile, usize)> { let mut w2 = w.to_vec(); for &(i, t, d) in ch { w2[i] = (t, d); } w2 };
    let nbrs = |w: &[(Tile, usize)]| -> Vec<Ch> {
        let mut at: HashMap<Tile, usize> = HashMap::new();
        for (i, x) in w.iter().enumerate() { at.insert(x.0, i); }
        let mut out: Vec<Ch> = vec![];
        for &u in &mov {
            let (t, d) = w[u];
            let face = faces.contains(&u);
            let dirs: Vec<usize> = if face { vec![0, 1, 2, 3] } else { vec![d] };
            if face { for d2 in 0..4 { if d2 != d { out.push(vec![(u, t, d2)]); } } }
            for &t2 in &tiles {
                if t2 == t || !okt(u, t2) { continue; }
                match at.get(&t2) {
                    None => { for &d2 in &dirs { out.push(vec![(u, t2, d2)]); } }
                    Some(&occ) => if movset.contains(&occ) && okt(occ, t) { for &d2 in &dirs { out.push(vec![(u, t2, d2), (occ, t, w[occ].1)]); } },
                }
            }
            if face {
                let sign = if hk[&u] == 2 { -1 } else { 1 };
                for d2 in 0..4 {
                    let x = (t.0 + VEC[d2].0 * sign, t.1 + VEC[d2].1 * sign);
                    if !dm.contains_key(&x) { continue; }
                    let occ = at.get(&x).copied();
                    if let Some(o) = occ { if !movset.contains(&o) { continue; } }
                    for &w2 in &mov {
                        if w2 == u || Some(w2) == occ || !okt(w2, x) { continue; }
                        let (tw, dw) = w[w2];
                        let mut ch: Ch = vec![(u, t, d2), (w2, x, dw)];
                        if let Some(o) = occ { if !okt(o, tw) { continue; } ch.push((o, tw, w[o].1)); }
                        out.push(ch);
                    }
                }
            }
        }
        out
    };
    let mut skipped = None;
    let mut w = base_w.clone();
    let v_end;
    if tokens { skipped = Some("tokens"); v_end = val(&mut ev, &w, &mut cache, &mut nev); }
    else if !legal_base { skipped = Some("illegal"); v_end = val(&mut ev, &w, &mut cache, &mut nev); }
    else {
        let mut cur = val(&mut ev, &w, &mut cache, &mut nev);
        while t0.elapsed().as_secs_f64() < cap {
            let mut cands: Vec<(f64, usize, Vec<(Tile, usize)>)> = vec![];
            for ch in nbrs(&w) {
                let w2 = apply(&w, &ch);
                let v = val(&mut ev, &w2, &mut cache, &mut nev);
                if v > cur + 1e-9 { let nm = nmoved(&w2); cands.push((v, nm, w2)); }
            }
            if cands.is_empty() { break; }
            cands.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
            let (v, _, w2) = cands.swap_remove(0);
            w = w2; cur = v;
        }
        v_end = cur;
        // stay close to the base: undo every move the value does not need
        let mut again = true;
        while again {
            again = false;
            for &u in &mov {
                if w[u] == base_w[u] { continue; }
                let ((tb, db), (tu, du)) = (base_w[u], w[u]);
                let mut at: HashMap<Tile, usize> = HashMap::new();
                for (i, x) in w.iter().enumerate() { at.insert(x.0, i); }
                let mut trials: Vec<Ch> = vec![];
                match at.get(&tb).copied() {
                    None => trials.push(vec![(u, tb, db)]),
                    Some(o) if o == u => trials.push(vec![(u, tb, db)]),
                    Some(o) => if movset.contains(&o) && okt(o, tu) { trials.push(vec![(u, tb, db), (o, tu, w[o].1)]); },
                }
                if du != db { trials.push(vec![(u, tu, db)]); }
                for ch in trials {
                    let w2 = apply(&w, &ch);
                    if nmoved(&w2) < nmoved(&w) && val(&mut ev, &w2, &mut cache, &mut nev) >= v_end - 1e-9 { w = w2; again = true; break; }
                }
            }
        }
    }
    let _ = v_end;
    for (j, &i) in mov.iter().enumerate() { ev.set(j, w[i].0 .0, w[i].0 .1, w[i].1); }
    let (total, temp, perm) = ev.full();
    let pos = if posh.is_empty() { 0.0 } else { prep_positional(tab, &active, &chess_at(&w)) };
    let plan: Vec<(i64, Tile, usize)> = order.iter().enumerate().map(|(i, u)| (*u, w[i].0, w[i].1)).collect();
    Ok(Out { plan, perm, total, temp, pos, sum: total + temp + pos, moved: nmoved(&w), evals: nev, ms: t0.elapsed().as_secs_f64() * 1000.0, skipped })
}
