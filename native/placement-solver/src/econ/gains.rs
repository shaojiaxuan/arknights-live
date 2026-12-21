//! stronghold-rl/econ/gains.mjs: the estimated in-battle layers of one skipped battle. Object key orders are kept
//! (insertion-ordered Vec maps): the injection adds layers in that order.
use crate::data::{CId, Data};
use serde_json::Value;
use std::collections::HashMap;

pub const KNOCKDOWNS: f64 = 5.0;

#[derive(Clone, Debug)]
pub struct Gain { pub ty: &'static str, pub add: f64, pub cap: Option<f64>, pub bonds: Option<Vec<String>> }
#[derive(Clone, Debug)]
pub enum Link { Prep { behind: bool }, Grant { add: f64, cap: f64 }, Amiya { add: f64 }, Cap { around: bool, factor: f64, bonds: Option<Vec<String>> }, Pepe { add: f64, cap: f64 } }
#[derive(Clone, Debug, Default)]
pub struct Traits { pub gain: Vec<Gain>, pub link: Option<Link>, pub vivi: f64 }
impl Link { pub fn kind(&self) -> &'static str { match self { Link::Prep { .. } => "prep", Link::Grant { .. } => "grant", Link::Amiya { .. } => "amiya", Link::Cap { .. } => "cap", Link::Pepe { .. } => "pepe" } } }

pub type VMap = Vec<(String, Vec<f64>)>;
pub struct Gains {
    pub rates: HashMap<String, VMap>,
    pub user: HashMap<String, VMap>,
    pub skill: HashMap<String, f64>,
    pub traits: Vec<Traits>,
}
fn read(f: &str) -> Value { std::fs::read_to_string(crate::version::econ_path(f)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Object(Default::default())) }
fn vmap(v: &Value) -> VMap { v.as_object().map(|o| crate::jsv::js_entries(o).into_iter().map(|(k, a)| (k.to_string(), a.as_array().map(|x| x.iter().map(|y| y.as_f64().unwrap_or(f64::NAN)).collect()).unwrap_or_default())).collect()).unwrap_or_default() }
/// gains.mjs num: Number.isFinite(+x) ? +x : d
fn num(v: Option<&Value>, d: f64) -> f64 { let x = crate::jsv::to_number(v); if v.is_none() { return d; } if x.is_finite() { x } else { d } }
fn num_s(s: Option<&str>, d: f64) -> f64 { match s { Some(s) => { let x = crate::jsv::str_to_number(s); if x.is_finite() { x } else { d } } None => d } }

impl Gains {
    pub fn load(d: &Data) -> Gains {
        let r = read("rates.json"); let u = read("rates_user.json"); let s = read("rates_skillref.json");
        let rates = r.as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), vmap(v))).collect()).unwrap_or_default();
        let user = u.as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), vmap(v))).collect()).unwrap_or_default();
        let skill = s.as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), num(v.get("in60s"), 0.0))).collect()).unwrap_or_default();
        let traits = (0..d.chess.len()).map(|c| parse_traits(d, c as CId)).collect();
        Gains { rates, user, skill, traits }
    }
    pub fn skill_acts(&self, d: &Data, c: CId) -> f64 { self.skill.get(&d.ch(c).id).copied().unwrap_or(0.0) }
    /// baseRates(gd, cid)
    pub fn base_rates(&self, d: &Data, c: CId) -> VMap {
        let rec = d.ch(c);
        let base_id = &d.ch(rec.base).id;
        let r: VMap = if rec.is_golden && self.user.contains_key(base_id) {
            self.user[base_id].iter().map(|(b, v)| (b.clone(), v.iter().map(|x| 2.0 * x).collect())).collect()
        } else {
            let mut r: VMap = self.rates.get(&rec.id).cloned().unwrap_or_default();
            for (b, v) in self.user.get(&rec.id).cloned().unwrap_or_default() { if let Some(x) = r.iter_mut().find(|x| x.0 == b) { x.1 = v; } else { r.push((b, v)); } }
            r
        };
        let tr = &self.traits[c as usize];
        let cap_of = |b: &str| { let mut cc = 0.0; let mut any = false; for g in &tr.gain { if let Some(cap) = g.cap { if g.bonds.as_ref().map(|bs| bs.iter().any(|x| x == b)).unwrap_or(true) { cc += cap; any = true; } } } if any { Some(cc) } else { None } };
        r.into_iter().map(|(b, v)| { let c = cap_of(&b); let v2 = match c { None => v, Some(c) => v.iter().map(|x| crate::jsmath::min(c, *x)).collect() }; (b, v2) }).collect()
    }
}

/// traitsOf(gd, cid): the in-battle traits parsed from the garrison texts
fn parse_traits(d: &Data, c: CId) -> Traits {
    let mut out = Traits::default();
    let bond_by_name = |name: &str| -> Option<String> {
        for (_, b) in crate::jsv::js_entries(d.file("bonds").unwrap().as_object().unwrap()) { if b.get("name").and_then(|x| x.as_str()) == Some(name) { return b.get("bondId").and_then(|x| x.as_str()).map(|s| s.to_string()); } }
        None
    };
    for gid in &d.ch(c).garrisons {
        let g = match d.garrison(gid) { Some(g) => g, None => continue };
        let desc = g.desc.as_str(); let k = g.effect_key.as_str(); let bb = &g.bb;
        let mut named: Vec<String> = vec![];
        let mut rest = desc;
        while let Some(i) = rest.find('【') {
            let after = &rest[i + '【'.len_utf8()..];
            match after.find('】') { Some(j) => { let name = &after[..j]; if !name.is_empty() { if let Some(b) = bond_by_name(name) { named.push(b); } } rest = &after[j + '】'.len_utf8()..]; } None => break }
        }
        let named_opt = if named.is_empty() { None } else { Some(named.clone()) };
        let bbg = |key: &str| bb.get(key);
        let first_num_after = |pat: &str| -> Option<String> { let i = desc.find(pat)?; let s: String = desc[i + pat.len()..].chars().take_while(|c| c.is_ascii_digit()).collect(); if s.is_empty() { None } else { Some(s) } };
        if k.contains("SERVER_ADD_BOND_POSITION") { out.link = Some(Link::Prep { behind: desc.contains("身后") }); }
        else if k == "ADD_BOND" && desc.contains("获得特质") {
            // a = d.match(/\+(\d+)/): the first "+digits"
            let a = { let mut r = None; let mut s = desc; while let Some(i) = s.find('+') { let t: String = s[i + 1..].chars().take_while(|c| c.is_ascii_digit()).collect(); if !t.is_empty() { r = Some(t); break; } s = &s[i + 1..]; } r };
            out.link = Some(Link::Grant { add: num_s(a.as_deref(), 1.0), cap: num_s(first_num_after("至多叠加").as_deref(), 7.0) });
        }
        else if k == "ADD_BOND" && desc.contains("额外") { out.link = Some(Link::Amiya { add: num_s(first_num_after("额外+").as_deref(), 1.0) }); }
        else if k.contains("bondstackmax") && crate::jsv::truthy(bbg("max_factor")) { out.link = Some(Link::Cap { around: desc.contains("周围八格"), factor: num(bbg("max_factor"), f64::NAN), bonds: named_opt.clone() }); }
        else if k.contains("bondstackmax") && crate::jsv::truthy(bbg("max_add")) { out.vivi = num(bbg("max_add"), f64::NAN); }
        else if k.contains("sleepstun") && desc.contains("身后") && crate::jsv::truthy(bbg("bond_add_count")) {
            out.link = Some(Link::Pepe { add: num(bbg("bond_add_count"), 1.0), cap: num(bbg("max_add_count_per_battle"), 9.0) });
            if desc.contains("自身及") { out.gain.push(Gain { ty: "other", add: num(bbg("bond_add_count"), 1.0), cap: Some(num(bbg("max_add_count_per_battle"), 9.0)), bonds: named_opt.clone() }); }
        }
        let bac = bbg("bond_add_count");
        if desc.contains("战斗中") && bac.map(|x| !x.is_null()).unwrap_or(false) && !k.contains("sleepstun") {
            let ty = if k.contains("useskill") { "skill" } else if k.contains("onstart") && desc.contains("部署时") && !desc.contains("我方干员部署") { "deploy" } else { "other" };
            let cap = match bbg("max_add_count_per_battle") { Some(x) if !x.is_null() => Some(num(Some(x), f64::NAN)), _ => None };
            out.gain.push(Gain { ty, add: num(bac, 1.0), cap, bonds: named_opt.clone() });
        }
    }
    out
}

#[derive(Clone, Debug)]
pub struct OpSnap { pub uid: u32, pub id: CId, pub key: (i32, i32), pub elite: bool, pub bonds: Vec<String> }

/// battleGains(gd, snap) → total (insertion-ordered)
pub fn battle_gains(gn: &Gains, d: &Data, round: i64, ops: &[OpSnap], active: &[String], links: &[(u32, Vec<u32>)], indom_active: bool, indom_layers: f64) -> Vec<(String, f64)> {
    let k = if round <= 5 { 0 } else if round <= 9 { 1 } else { 2 };
    let p = if indom_active { crate::jsmath::min(1.0, 0.18 + 0.004 * indom_layers) } else { 0.0 };
    let deploys = 1.0 + KNOCKDOWNS * p;
    let is_active = |b: &str| active.iter().any(|x| x == b);
    let set = |m: &mut Vec<(String, f64)>, b: &str, v: f64| { if let Some(x) = m.iter_mut().find(|x| x.0 == b) { x.1 = v; } else { m.push((b.to_string(), v)); } };
    let get = |m: &Vec<(String, f64)>, b: &str| m.iter().find(|x| x.0 == b).map(|x| x.1);
    let mut per_op: Vec<(u32, Vec<(String, f64)>)> = vec![];
    let mut potential: Vec<Vec<(String, f64)>> = vec![];
    let mut caps: Vec<Vec<(String, f64)>> = vec![];
    for o in ops {
        let tr = &gn.traits[o.id as usize];
        let base = gn.base_rates(d, o.id);
        let mut g: Vec<(String, f64)> = vec![]; let mut pot = vec![]; let mut cp: Vec<(String, f64)> = vec![];
        for (b, v) in &base { if is_active(b) { let x = v.get(k).copied().unwrap_or(f64::NAN); set(&mut g, b, x); set(&mut pot, b, x * 1.5); } }
        for t in &tr.gain {
            let targets: Vec<String> = t.bonds.clone().unwrap_or_else(|| o.bonds.clone()).into_iter().filter(|b| is_active(b)).collect();
            for b in targets {
                if let Some(c) = t.cap { let cur = get(&cp, &b).unwrap_or(0.0); set(&mut cp, &b, cur + c); }
                if t.ty == "deploy" { let v = t.add * deploys; set(&mut g, &b, crate::jsmath::min(t.cap.unwrap_or(f64::INFINITY), v)); set(&mut pot, &b, v); }
                else if t.ty == "skill" && gn.skill_acts(d, o.id) > 0.0 { let v = t.add * gn.skill_acts(d, o.id); set(&mut g, &b, crate::jsmath::min(t.cap.unwrap_or(f64::INFINITY), v)); set(&mut pot, &b, v); }
            }
        }
        per_op.push((o.uid, g)); potential.push(pot); caps.push(cp);
    }
    let idx_of = |uid: u32| ops.iter().position(|o| o.uid == uid);
    let links_of = |uid: u32| links.iter().find(|x| x.0 == uid).map(|x| x.1.clone()).unwrap_or_default();
    // 2. cap raisers
    let mut cap_mul: Vec<(u32, Vec<(String, f64)>)> = vec![];
    let mut cap_add: Vec<(u32, f64)> = vec![];
    for o in ops {
        let tr = &gn.traits[o.id as usize];
        if let Some(Link::Cap { factor, bonds, .. }) = &tr.link {
            for t in links_of(o.uid) {
                if !cap_mul.iter().any(|x| x.0 == t) { cap_mul.push((t, vec![])); }
                let ti = match idx_of(t) { Some(i) => i, None => continue };
                let keys: Vec<String> = bonds.clone().unwrap_or_else(|| per_op[ti].1.iter().map(|x| x.0.clone()).collect());
                let m = &mut cap_mul.iter_mut().find(|x| x.0 == t).unwrap().1;
                for b in keys { let cur = m.iter().find(|x| x.0 == b).map(|x| x.1).unwrap_or(0.0); let nv = crate::jsmath::max(if cur != 0.0 { cur } else { 0.0 }, *factor); if let Some(x) = m.iter_mut().find(|x| x.0 == b) { x.1 = nv; } else { m.push((b, nv)); } }
            }
        }
        if tr.vivi != 0.0 && !tr.vivi.is_nan() {
            for t in ops { if t.uid != o.uid && t.bonds.iter().any(|b| o.bonds.contains(b)) { let cur = cap_add.iter().find(|x| x.0 == t.uid).map(|x| x.1).unwrap_or(0.0); let nv = crate::jsmath::max(cur, tr.vivi); if let Some(x) = cap_add.iter_mut().find(|x| x.0 == t.uid) { x.1 = nv; } else { cap_add.push((t.uid, nv)); } } }
        }
    }
    for (i, o) in ops.iter().enumerate() {
        let mul = cap_mul.iter().find(|x| x.0 == o.uid).map(|x| x.1.clone()).unwrap_or_default();
        let add = cap_add.iter().find(|x| x.0 == o.uid).map(|x| x.1).unwrap_or(0.0);
        let keys: Vec<String> = per_op[i].1.iter().map(|x| x.0.clone()).collect();
        for b in keys {
            let c = match get(&caps[i], &b) { Some(c) => c, None => continue };
            let mb = mul.iter().find(|x| x.0 == b).map(|x| x.1).unwrap_or(0.0);
            if mb == 0.0 && add == 0.0 { continue; }
            let gb = get(&per_op[i].1, &b).unwrap();
            if gb >= 0.95 * c { let pv = get(&potential[i], &b).unwrap_or(gb); let nv = crate::jsmath::min(c * (1.0 + mb) + add, pv); set(&mut per_op[i].1, &b, nv); }
        }
    }
    // 3. gifts
    for o in ops {
        let tr = &gn.traits[o.id as usize];
        let lk = match &tr.link { Some(l) => l.clone(), None => continue };
        for t in links_of(o.uid) {
            let ti = match idx_of(t) { Some(i) => i, None => continue };
            let own: Vec<String> = ops[ti].bonds.iter().filter(|b| is_active(b)).cloned().collect();
            match lk {
                Link::Amiya { add } => {
                    let tt = &gn.traits[ops[ti].id as usize];
                    let per = tt.gain.first().map(|g| if g.add != 0.0 && !g.add.is_nan() { g.add } else { 1.0 }).unwrap_or(1.0);
                    for e in per_op[ti].1.iter_mut() { e.1 += add * e.1 / per; }
                }
                Link::Grant { add, cap } => {
                    let v = crate::jsmath::min(cap, add * gn.skill_acts(d, ops[ti].id));
                    for b in &own { let cur = get(&per_op[ti].1, b).unwrap_or(0.0); set(&mut per_op[ti].1, b, cur + v); }
                }
                Link::Pepe { cap, .. } => {
                    let oi = idx_of(o.uid).unwrap();
                    let mut mine = 0.0; for (_, v) in &per_op[oi].1 { mine = crate::jsmath::max(mine, *v); }
                    for b in &own { let cur = get(&per_op[ti].1, b).unwrap_or(0.0); set(&mut per_op[ti].1, b, cur + crate::jsmath::min(cap, mine)); }
                }
                _ => {}
            }
        }
    }
    let mut total: Vec<(String, f64)> = vec![];
    for (_, g) in &per_op { for (b, v) in g { if *v > 0.0 { let cur = get(&total, b).unwrap_or(0.0); set(&mut total, b, cur + v); } } }
    total
}
