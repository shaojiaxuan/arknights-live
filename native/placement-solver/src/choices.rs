//! server/match/choices.js generateDraft (the 规程 schedule: R3 bounty initial, R9 bounty boss, R11 bounty hunter / 机密
//! 商店 / 战术决策) + the content handlers that apply a pick (content/choices.js BOUNTY / ITEM / TACTIC). Cards are JSON
//! objects in the JS key order (the trace compares them as strings).
use crate::data::{CId, Data};
use crate::game::*;
use crate::jsv;
use crate::rng::Rng;
use crate::waves::weighted_pick;
use serde_json::{json, Map, Value};

fn choices(d: &Data) -> &Value { d.file("choices").unwrap() }

/// bountyText: a multi-round card reads "接下来两场作战" (MULTI_ROUND_BOUNTY_BATTLES = 2)
fn bounty_text(text: Option<&str>, c: &Value) -> Value {
    let t = match text { Some(t) if !t.is_empty() => t, _ => return text.map(|s| json!(s)).unwrap_or(Value::Null) };
    if !is_multi_round(c) { return json!(t); }
    let battles = "两场作战";
    let mut s = t.to_string();
    for pre in ["之后的", "后续的", "后续"] { s = s.replace(&format!("{}<@ba.vdown>每场</>作战", pre), &format!("接下来<@ba.vup>{}</>", battles)); }
    for pre in ["之后的", "后续的", "后续"] { s = s.replace(&format!("{}每场作战", pre), &format!("接下来{}", battles)); }
    json!(s)
}
fn is_multi_round(c: &Value) -> bool { c.get("multiRound").and_then(|x| x.as_bool()) == Some(true) || jsv::to_number(c.get("rounds")) >= 90.0 }
pub fn bounty_battles(c: &Value) -> i64 {
    if is_multi_round(c) { return 2; }
    let r = jsv::to_number(c.get("rounds"));
    1.max(99.min(if r.is_finite() && r.trunc() == r { r as i64 } else { 1 }))
}
/// bountyCard(gd, c)
pub fn bounty_card(d: &Data, c: &Value) -> Value {
    let eff = c.get("effectId").and_then(|x| x.as_str()).and_then(|e| d.rec("effects", e));
    let mut o = Map::new();
    o.insert("kind".into(), json!("bounty"));
    o.insert("id".into(), c.get("effectId").cloned().unwrap_or(Value::Null));
    o.insert("name".into(), c.get("name").cloned().unwrap_or(Value::Null));
    o.insert("desc".into(), bounty_text(Some(c.get("desc").and_then(|x| x.as_str()).unwrap_or("")), c));
    o.insert("descRaw".into(), bounty_text(eff.and_then(|e| e.get("descRaw")).and_then(|x| x.as_str()), c));
    o.insert("tier".into(), c.get("tier").cloned().unwrap_or(Value::Null));
    o.insert("coin".into(), c.get("coin").cloned().unwrap_or(Value::Null));
    o.insert("payout".into(), c.get("payout").cloned().unwrap_or(Value::Null));
    o.insert("rounds".into(), json!(bounty_battles(c)));
    o.insert("enemyKey".into(), c.get("enemyKey").cloned().unwrap_or(Value::Null));
    o.insert("count".into(), c.get("count").cloned().unwrap_or(Value::Null));
    // JSON.stringify drops undefined values
    for k in ["name", "tier", "coin", "payout", "enemyKey", "count", "id"] { if c.get(if k == "id" { "effectId" } else { k }).is_none() { o.remove(k); } }
    Value::Object(o)
}
fn item_card(d: &Data, id: u16) -> Value {
    let it = d.it(id);
    json!({"kind": "item", "id": it.id, "name": it.name, "desc": it.raw.get("desc").and_then(|x| x.as_str()).unwrap_or(""), "tier": it.tier.unwrap_or(1), "price": 0})
}
fn tactic_card(c: &Value) -> Value {
    json!({"kind": "tactic", "id": c["effectId"], "name": c["name"], "desc": c.get("desc").and_then(|x| x.as_str()).unwrap_or(""), "tier": null, "team": jsv::truthy(c.get("team")), "tacticKind": c.get("kind").cloned().unwrap_or(Value::Null)})
}

/// drawWeighted(rng, list, weights, k)
fn draw_weighted(rng: &mut Rng, list: &[Value], weights: Option<&[Value]>, k: i64) -> Vec<Value> {
    let mut pool: Vec<(usize, f64)> = list.iter().enumerate().map(|(i, _)| { let w = weights.and_then(|w| w.get(i)).map(|x| jsv::to_number(Some(x))).unwrap_or(f64::NAN); (i, if w.is_nan() || w == 0.0 { 1.0 } else { w.max(0.0) }) }).collect();
    // JS: Math.max(0, Number(w) || 1): NaN / 0 → 1, negatives → 0
    for (i, w) in pool.iter_mut() { let raw = weights.and_then(|ws| ws.get(*i)).map(|x| jsv::to_number(Some(x))).unwrap_or(f64::NAN); *w = if raw.is_nan() || raw == 0.0 { 1.0 } else { raw.max(0.0) }; }
    let mut out = vec![];
    while (out.len() as i64) < k && !pool.is_empty() {
        let c = weighted_pick(rng, &pool).unwrap();
        out.push(list[c].clone());
        let at = pool.iter().position(|x| x.0 == c).unwrap();
        pool.remove(at);
    }
    out
}
fn series(c: &Value) -> Option<f64> { c.get("series").and_then(|x| x.as_f64()) }
/// initialRuleSet
fn initial_rule_set(rng: &mut Rng, rule: &Value, all: &[Value]) -> Vec<Value> {
    let per_series = jsv::int_of(rule.get("perSeries")).unwrap_or(1);
    let prefer: Vec<String> = jsv::strs(rule.get("prefer"));
    let series_set: Vec<f64> = jsv::arr(rule.get("series")).map(|a| a.iter().filter_map(|x| x.as_f64()).collect()).unwrap_or_default();
    let pref_tiers: Vec<f64> = all.iter().filter(|c| prefer.iter().any(|p| Some(p.as_str()) == c["effectId"].as_str())).filter_map(|c| c.get("tier").and_then(|x| x.as_f64())).collect();
    let mut tiers: Vec<Value> = jsv::arr(rule.get("tiers")).cloned().unwrap_or_default();
    rng.shuffle(&mut tiers);
    let mut ordered: Vec<f64> = tiers.iter().filter_map(|t| t.as_f64()).filter(|t| pref_tiers.contains(t)).collect();
    ordered.extend(tiers.iter().filter_map(|t| t.as_f64()).filter(|t| !pref_tiers.contains(t)));
    let mut out: Vec<Value> = vec![];
    for tier in ordered {
        let of_series = |out: &Vec<Value>, s: Option<f64>| out.iter().filter(|c| series(c) == s).count() as i64;
        let ok = |c: &Value, out: &Vec<Value>| !out.contains(c) && c.get("tier").and_then(|x| x.as_f64()) == Some(tier) && series(c).map(|s| series_set.contains(&s)).unwrap_or(false) && of_series(out, series(c)) < per_series;
        let pref: Vec<Value> = all.iter().filter(|c| prefer.iter().any(|p| Some(p.as_str()) == c["effectId"].as_str()) && ok(c, &out)).cloned().collect();
        let list: Vec<Value> = if !pref.is_empty() { pref } else { all.iter().filter(|c| ok(c, &out)).cloned().collect() };
        if let Some(i) = rng.pick_idx(list.len()) { out.push(list[i].clone()); }
    }
    out
}
/// hunterFill
fn hunter_fill(rng: &mut Rng, rule: &Value, list: &[Value], by_id: &[(String, Value)]) -> Vec<Value> {
    let get = |id: &str| by_id.iter().find(|x| x.0 == id).map(|x| x.1.clone());
    let mut out: Vec<Value> = list.to_vec();
    let size = jsv::int_of(rule.get("size")).unwrap_or(7) as usize;
    let giants: Vec<Value> = jsv::strs(rule.get("giants")).iter().filter_map(|id| get(id)).collect();
    let one_per: Vec<f64> = jsv::arr(rule.get("onePerSeries")).map(|a| a.iter().filter_map(|x| x.as_f64()).collect()).unwrap_or_default();
    let max16 = jsv::int_of(rule.get("maxSeries16")).unwrap_or(2) as usize;
    if out.len() < size && !out.iter().any(|c| giants.contains(c)) {
        let cand: Vec<Value> = giants.iter().filter(|c| !out.contains(c)).cloned().collect();
        if let Some(i) = rng.pick_idx(cand.len()) { out.push(cand[i].clone()); }
    }
    let mut cards: Vec<Value> = jsv::strs(rule.get("cards")).iter().filter_map(|id| get(id)).collect();
    rng.shuffle(&mut cards);
    for c in cards {
        if out.len() >= size { break; }
        let s = series(&c);
        let fits = !out.contains(&c) && if s.map(|x| one_per.contains(&x)).unwrap_or(false) { !out.iter().any(|x| series(x) == s) } else { s != Some(16.0) || out.iter().filter(|x| series(x) == Some(16.0) && !giants.contains(x)).count() < max16 };
        if fits { out.push(c); }
    }
    out
}
fn structured_bounty(rng: &mut Rng, kind: &str, spec: &Value, by_id: &[(String, Value)]) -> Vec<Value> {
    let count = jsv::int_of(spec.get("count")).unwrap_or(6);
    let groups: Vec<Value> = jsv::arr(spec.get("groups")).cloned().unwrap_or_default();
    let group: Option<Value> = if spec.get("pick").and_then(|x| x.as_str()) == Some("seen") {
        let pairs: Vec<(usize, f64)> = groups.iter().enumerate().map(|(i, g)| { let n = jsv::arr(g.get("seen")).map(|a| a.iter().filter(|x| jsv::is_int(Some(x))).count()).unwrap_or(0); (i, if n == 0 { 1.0 } else { n as f64 }) }).collect();
        weighted_pick(rng, &pairs).map(|i| groups[i].clone())
    } else {
        let slots = groups.len().max(jsv::int_of(spec.get("slots")).unwrap_or(0).max(0) as usize);
        let slot = if slots > 0 { rng.int(slots as f64) as usize } else { 0 };
        groups.get(slot).cloned()
    };
    let rule = spec.get("rule").cloned().unwrap_or(json!({}));
    let get = |id: &str| by_id.iter().find(|x| x.0 == id).map(|x| x.1.clone());
    let (list, weights): (Vec<Value>, Option<Vec<Value>>) = if let Some(g) = &group {
        let mut list = vec![]; let mut weights = vec![];
        let gw = jsv::arr(g.get("weights")).cloned();
        for (i, id) in jsv::arr(g.get("cards")).cloned().unwrap_or_default().iter().enumerate() {
            if let Some(c) = id.as_str().and_then(|s| get(s)) { list.push(c); weights.push(gw.as_ref().map(|w| w.get(i).cloned().unwrap_or(Value::Null)).unwrap_or(json!(1))); }
        }
        if kind == "hunter" && jsv::to_number(g.get("open")) > 0.0 {
            let mut r2 = rule.clone();
            r2.as_object_mut().unwrap().insert("size".into(), json!(list.len() as f64 + jsv::to_number(g.get("open"))));
            list = hunter_fill(rng, &r2, &list, by_id);
        }
        (list, Some(weights))
    } else if kind == "initial" {
        let all: Vec<Value> = by_id.iter().map(|x| x.1.clone()).collect();
        (initial_rule_set(rng, &rule, &all), None)
    } else if kind == "hunter" { (hunter_fill(rng, &rule, &[], by_id), None) } else { (vec![], None) };
    draw_weighted(rng, &list, weights.as_deref(), count)
}

/// generateDraft(gd, rngDraft, round, { stageId, bondAvailable, itemAvailable }) → (family, cards)
pub fn generate_draft(g: &mut Game, round: i64) -> Option<(String, Vec<Value>)> {
    let d = g.d;
    let sch = choices(d).get("schedule").and_then(|s| s.get(&d.mode_id)).and_then(|s| s.get("rounds")).and_then(|r| r.get(round.to_string())).cloned()?;
    let fams: Vec<(String, f64)> = jsv::arr(sch.get("families")).map(|a| a.iter().map(|f| (f["family"].as_str().unwrap_or("").to_string(), jsv::to_number(f.get("weight")))).collect()).unwrap_or_default();
    let mut family = weighted_pick(&mut g.rng_draft, &fams).unwrap_or_else(|| "supply".into());
    let n = match jsv::int_of(sch.get("cards")) { Some(c) if c > 0 => c.min(6), _ => 3 };
    let mut cards = build_cards(g, &family, n, &sch, round);
    if cards.is_empty() && family != "supply" { family = "supply".into(); cards = build_cards(g, &family, n, &sch, round); }
    if cards.is_empty() { return None; }
    for (i, c) in cards.iter_mut().enumerate() { let o = c.as_object_mut().unwrap(); o.insert("idx".into(), json!(i)); o.insert("family".into(), json!(family)); }
    let events = sch.get("events").and_then(|e| e.get(&family)).and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
    if events > 0 { let _ = (g.rng_draft.next() * events as f64).floor(); }
    Some((family, cards))
}
fn build_cards(g: &mut Game, family: &str, n: i64, sch: &Value, round: i64) -> Vec<Value> {
    let d = g.d;
    if family == "bounty" {
        let kind = sch.get("bountyDraft").and_then(|x| x.as_str()).map(|s| s.to_string()).unwrap_or_else(|| if round < 8 { "initial".into() } else if round < 11 { "boss".into() } else { "hunter".into() });
        let all: Vec<Value> = choices(d).get("cards").and_then(|c| c.get("bounty")).and_then(|x| x.as_array()).cloned().unwrap_or_default();
        let draft_ok = |c: &Value| -> bool {
            if let Some(dp) = c.get("draftPool").and_then(|x| x.as_str()) { if dp != kind { return false; } }
            if let Some(b) = c.get("draft").and_then(|x| x.as_bool()) { return b; }
            c.get("payout").and_then(|x| x.as_str()) != Some("perfect")
        };
        let eligible: Vec<Value> = all.into_iter().filter(|c| draft_ok(c) && c.get("enemyKey").and_then(|x| x.as_str()).and_then(|k| d.rec("enemies", k)).is_some()).collect();
        let mut by_id: Vec<(String, Value)> = vec![];
        for c in &eligible { let id = c["effectId"].as_str().unwrap_or("").to_string(); if let Some(x) = by_id.iter_mut().find(|x| x.0 == id) { x.1 = c.clone(); } else { by_id.push((id, c.clone())); } }
        let spec = choices(d).get("bountyDrafts").and_then(|b| b.get(&kind)).cloned();
        let mut out = match &spec { Some(s) => structured_bounty(&mut g.rng_draft, &kind, s, &by_id), None => vec![] };
        if (out.len() as i64) < n {
            let mut taken = out.clone();
            let mut list = eligible.clone();
            g.rng_draft.shuffle(&mut list);
            let mut add = vec![];
            for c in list { if add.len() as i64 >= n - out.len() as i64 { break; } if taken.contains(&c) { continue; } taken.push(c.clone()); add.push(c); }
            out.extend(add);
        }
        g.rng_draft.shuffle(&mut out);
        return out.into_iter().take(n as usize).map(|c| bounty_card(d, &c)).collect();
    }
    if family == "shop" {
        if let Some(cards) = shop_draft_cards(g, n, round) { return cards; }
    }
    if family == "supply" || family == "shop" {
        let (mut lo, mut hi) = (1, 6);
        if family == "supply" { if let Some(t) = sch.get("supplyTiers").and_then(|x| x.as_array()).filter(|a| a.len() == 2) { lo = t[0].as_i64().unwrap_or(1); hi = t[1].as_i64().unwrap_or(6); } }
        let range = |lo: i64, hi: i64| { let mut v = vec![]; for t in lo..=hi { if (0..7).contains(&t) { v.extend(d.shop_items_by_tier[t as usize].iter().copied()); } } v };
        let mut list: Vec<u16> = range(lo, hi).into_iter().filter(|&i| g.item_can_gain(i)).collect();
        if list.is_empty() { list = range(1, 6); }
        list.retain(|&i| g.item_can_gain(i));
        let mut out = vec![];
        let mut i = 0;
        while i < n && !list.is_empty() { let k = (g.rng_draft.next() * list.len() as f64).floor() as usize; out.push(item_card(d, list[k])); i += 1; }
        return out;
    }
    if family == "tactic" { return tactic_draft_cards(g, n, round); }
    vec![]
}
fn shop_draft_cards(g: &mut Game, n: i64, round: i64) -> Option<Vec<Value>> {
    let d = g.d;
    let spec = choices(d).get("shopDraft")?.clone();
    let slots: Vec<Value> = jsv::arr(spec.get("slots")).map(|a| a.iter().filter(|x| x.is_object()).cloned().collect()).unwrap_or_default();
    if slots.is_empty() { return None; }
    if let Some(r) = spec.get("rounds").and_then(|x| x.as_array()) { if !r.iter().any(|x| x.as_i64() == Some(round)) { return None; } }
    let w = spec.get("itemWeights").and_then(|x| x.as_object()).cloned().unwrap_or_default();
    let coin = spec.get("coin").and_then(|x| x.as_str()).and_then(|s| d.iid(s));
    let mut out = vec![];
    for slot in slots {
        let o = slot.as_object().unwrap();
        let kinds: Vec<(String, f64)> = jsv::js_entries(o).into_iter().filter(|(k, _)| if *k == "coin" { coin.is_some() } else { k.parse::<f64>().map(|x| x.trunc() == x).unwrap_or(false) }).map(|(k, v)| (k.to_string(), jsv::to_number(Some(v)))).collect();
        let kind = match weighted_pick(&mut g.rng_draft, &kinds) { Some(k) => k, None => continue };
        let list: Vec<u16> = if kind == "coin" { vec![coin.unwrap()] } else {
            let t: i64 = kind.parse().unwrap();
            let mut found = vec![];
            let mut k = t;
            while k >= 1 { let l: Vec<u16> = d.shop_items_by_tier.get(k as usize).cloned().unwrap_or_default().into_iter().filter(|&i| g.item_can_gain(i)).collect(); if !l.is_empty() { found = l; break; } k -= 1; }
            if found.is_empty() { for t2 in 1..=6usize { found.extend(d.shop_items_by_tier[t2].iter().copied().filter(|&i| g.item_can_gain(i))); } }
            found
        };
        let pairs: Vec<(u16, f64)> = list.iter().map(|&i| (i, w.get(&d.it(i).id).map(|x| jsv::to_number(Some(x))).unwrap_or(1.0))).collect();
        if let Some(id) = weighted_pick(&mut g.rng_draft, &pairs) { out.push(item_card(d, id)); }
    }
    g.rng_draft.shuffle(&mut out);
    out.truncate(n.max(0) as usize);
    Some(out)
}
/// cardTargetBonds(gd, effectId)
fn card_target_bonds(d: &Data, eff_id: &str) -> Option<Vec<String>> {
    let eff = d.rec("effects", eff_id)?;
    let buffs: Vec<Value> = eff.get("buffs").and_then(|x| x.as_array()).map(|a| a.iter().filter(|b| !b.is_null()).cloned().collect()).unwrap_or_default();
    if buffs.is_empty() { return None; }
    let mut out = vec![];
    for b in buffs {
        let key = b.get("key").and_then(|x| x.as_str()).unwrap_or("");
        let bs = b.get("bbStr");
        if key == "single_special_choice_gain_bond_chess" && bs.and_then(|x| x.get("bond")).and_then(|x| x.as_str()).is_some() { out.push(bs.unwrap()["bond"].as_str().unwrap().to_string()); }
        else if key == "global_special_choice_bond_addlayer" { out.extend(bs.and_then(|x| x.get("bond_list")).and_then(|x| x.as_str()).unwrap_or("").split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty())); }
        else { return None; }
    }
    if out.is_empty() { None } else { Some(out) }
}
fn tactic_draft_cards(g: &mut Game, n: i64, round: i64) -> Vec<Value> {
    let d = g.d;
    let bond_ok = |g: &Game, c: &Value| -> bool {
        match card_target_bonds(d, c["effectId"].as_str().unwrap_or("")) { None => true, Some(bs) => bs.iter().any(|b| d.bid(b).map(|bi| g.bond_live(bi)).unwrap_or(false)) }
    };
    let list: Vec<Value> = choices(d).get("cards").and_then(|c| c.get("tactic")).and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let stage = g.stage_id.clone();
    let pool: Vec<Value> = list.into_iter().filter(|c| (c.get("kind").and_then(|x| x.as_str()) != Some("terrain") || (stage.is_some() && c.get("stageId").and_then(|x| x.as_str()) == stage.as_deref())) && c.get("effectId").and_then(|x| x.as_str()).and_then(|e| d.rec("effects", e)).is_some() && bond_ok(g, c)).collect();
    let spec = choices(d).get("tacticDraft").filter(|x| x.is_object()).cloned();
    let official = spec.as_ref().map(|s| match s.get("rounds").and_then(|x| x.as_array()) { None => true, Some(r) => r.iter().any(|x| x.as_i64() == Some(round)) }).unwrap_or(false);
    let kinds: Option<Vec<String>> = if official { spec.as_ref().and_then(|s| s.get("kinds")).and_then(|x| x.as_array()).filter(|a| !a.is_empty()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()) } else { None };
    let w = if official { spec.as_ref().and_then(|s| s.get("weights")).and_then(|x| x.as_object()).cloned().unwrap_or_default() } else { Map::new() };
    let of_kinds: Vec<Value> = match &kinds { Some(k) => pool.iter().filter(|c| c.get("kind").and_then(|x| x.as_str()).map(|x| k.iter().any(|y| y == x)).unwrap_or(false)).cloned().collect(), None => pool.clone() };
    let src = if !of_kinds.is_empty() { of_kinds } else { pool };
    let pairs: Vec<(usize, f64)> = src.iter().enumerate().map(|(i, c)| (i, w.get(c["effectId"].as_str().unwrap_or("")).map(|x| jsv::to_number(Some(x))).unwrap_or(1.0))).collect();
    let mut out = vec![];
    let mut i = 0;
    while i < n && !pairs.is_empty() { let k = weighted_pick(&mut g.rng_draft, &pairs).unwrap(); out.push(tactic_card(&src[k])); i += 1; }
    out
}

/// gateOf(effect) → (kind, count)
pub fn gate_of(d: &Data, eff_id: &str) -> (&'static str, i64) {
    let eff = match d.rec("effects", eff_id) { Some(e) => e, None => return ("always", 0) };
    for b in eff.get("buffs").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
        let key = b.get("key").and_then(|x| x.as_str()).unwrap_or("");
        let mut p = b.get("bb").and_then(|x| x.as_object()).cloned().unwrap_or_default();
        for (k, v) in b.get("bbStr").and_then(|x| x.as_object()).cloned().unwrap_or_default() { p.insert(k, v); }
        let cnt = |d0: f64| { let n = crate::effects::bnum(p.get("count"), f64::NAN); if n.is_finite() { n.trunc() } else { d0 } };
        match key {
            "global_special_choice_prep_finish_bench_at_least" => return ("benchAtLeast", 0f64.max(cnt(0.0)) as i64),
            "global_special_choice_prep_finish_bench_at_most" => return ("benchAtMost", 0f64.max(cnt(0.0)) as i64),
            "global_special_choice_prep_finish_same_row_at_least" => return ("sameRow", 1f64.max(cnt(3.0)) as i64),
            _ => {}
        }
    }
    ("always", 0)
}

impl<'d> Game<'d> {
    /// Match.bondLive (a bond not in the mode's static off list, with chess left in the pool)
    pub fn bond_live(&self, b: u8) -> bool {
        if self.d.mode_inactive_bonds.contains(&b) || self.static_inactive_bonds.contains(&b) { return false; }
        self.pool.order.iter().any(|&c| self.d.ch(c).bonds.contains(&b) && self.pool.left(c) > 0)
    }
    /// choices.js applyCard (the registered content handler, then the observer dispatch, then recompute)
    pub fn apply_card(&mut self, card: &Value) {
        let kind = card.get("kind").and_then(|x| x.as_str()).unwrap_or("");
        let id = card.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
        if self.dispatch_depth < 6 {
            self.dispatch_depth += 1;
            match kind {
                "bounty" => self.choice_bounty(&id),
                "item" => { if let Some(i) = self.d.iid(&id) { self.grant_item(i, true, "choice"); } }
                "tactic" => self.apply_tactic(&id, card),
                _ => {}
            }
            self.dispatch_depth -= 1;
        }
        let mut ev = crate::ev::Ev { card: Some(card.clone()), ..Default::default() };
        let skip = format!("choice:{}", id);
        self.dispatch_skip(crate::ev::Hook::ChoicePick, &mut ev, Some(&skip));
        self.recompute();
    }
    fn choice_bounty(&mut self, id: &str) {
        let d = self.d;
        let card_rec = choices(d).get("cards").and_then(|c| c.get("bounty")).and_then(|x| x.as_array()).and_then(|a| a.iter().find(|c| c.get("effectId").and_then(|x| x.as_str()) == Some(id))).cloned();
        let spec = d.rec("effects", id).and_then(|e| bounty_of(e, card_rec.as_ref())).or(card_rec);
        let spec = match spec { Some(s) => s, None => return };
        if spec.get("enemyKey").and_then(|x| x.as_str()).and_then(|k| d.rec("enemies", k)).is_none() { return; }
        self.add_bounty(&spec);
    }
    /// Match.addBounty (+ the rules.mjs wrapper of the battle-free rules: payout 'kill', _econPick = round; with real
    /// battles the card keeps its payout: 'perfect' pays at a perfect settle)
    pub fn add_bounty(&mut self, card: &Value) -> Option<String> {
        if card.get("enemyKey").and_then(|x| x.as_str()).and_then(|k| self.d.rec("enemies", k)).is_none() { return None; }
        let rounds = bounty_battles(card);
        let id = format!("bounty:{}", self.next_uid());
        let cnt = card.get("count").and_then(|x| x.as_f64()).filter(|x| x.trunc() == *x).unwrap_or(1.0);
        let b = Bounty {
            id: id.clone(),
            card: json!({
                "effectId": card.get("effectId").filter(|x| !x.is_null()).or(card.get("id")).cloned().unwrap_or(Value::Null),
                "name": card.get("name").filter(|x| !x.is_null()).cloned().unwrap_or(json!("悬赏")),
                "desc": card.get("desc").filter(|x| !x.is_null()).cloned().unwrap_or(json!("")),
                "tier": card.get("tier").filter(|x| !x.is_null()).cloned().unwrap_or(json!(1)),
                "coin": 0f64.max(jsv::to_number(card.get("coin")).trunc().max(if jsv::to_number(card.get("coin")).is_nan() { 0.0 } else { f64::NEG_INFINITY })),
                "payout": if self.real_battles && card.get("payout").and_then(|x| x.as_str()) == Some("perfect") { "perfect" } else { "kill" },
                "rounds": rounds, "multiRound": is_multi_round(card), "enemyKey": card["enemyKey"],
                "count": 1f64.max(20f64.min(cnt)),
            }),
            rounds_left: rounds, chooser: None, econ_pick: Some(self.round),
        };
        self.bounties.push(b);
        Some(id)
    }
    fn apply_tactic(&mut self, id: &str, card: &Value) {
        let d = self.d;
        let eff = match d.rec("effects", id) { Some(e) => e.clone(), None => return };
        let crec = choices(d).get("cards").and_then(|c| c.get("tactic")).and_then(|x| x.as_array()).and_then(|a| a.iter().find(|c| c.get("effectId").and_then(|x| x.as_str()) == Some(id))).cloned();
        let team = crec.as_ref().map(|c| jsv::truthy(c.get("team"))).unwrap_or(jsv::truthy(card.get("team")));
        let name = eff.get("name").cloned().filter(|x| !x.is_null()).or(card.get("name").cloned()).unwrap_or(json!(id));
        let desc = eff.get("desc").cloned().filter(|x| !x.is_null()).or(card.get("desc").cloned()).unwrap_or(json!(""));
        let icon_kind = if team { "team" } else { "choice" };
        let icon_id = eff.get("decoIconId").filter(|x| jsv::truthy(Some(x))).cloned().unwrap_or(json!(id));
        let tk = crec.as_ref().map(|c| c.get("kind").cloned().unwrap_or(Value::Null)).unwrap_or(card.get("tacticKind").cloned().unwrap_or(Value::Null));
        let data = json!({"effectId": id, "tacticKind": tk, "team": team, "round": self.round});
        let mut prep_keys_seen = false;
        let mut battle = false;
        for b in eff.get("buffs").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
            if b.is_null() { continue; }
            let key = b.get("key").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let mut p = b.get("bb").and_then(|x| x.as_object()).cloned().unwrap_or_default();
            for (k, v) in b.get("bbStr").and_then(|x| x.as_object()).cloned().unwrap_or_default() { p.insert(k, v); }
            let count = { let n = crate::effects::bnum(p.get("count"), f64::NAN); 0f64.max(if n.is_finite() { n.trunc() } else { 1.0 }) };
            match key.as_str() {
                "global_special_choice_gain_equip" => {
                    let gain = count.min(240.0);
                    let mut i = 0.0;
                    while i < gain {
                        let r = p.get("pool").and_then(|x| x.as_str()).map(|s| s.to_string()).and_then(|pl| self.roll_pool(&pl));
                        let item = match r { Some((Kind::Item, iid, _)) => Some(iid), _ => self.roll_item_id(None, Some(1), 6, 6, &[]) };
                        if let Some(iid) = item { self.grant_item(iid, true, "choice"); }
                        i += 1.0;
                    }
                    prep_keys_seen = true;
                }
                "global_special_choice_bond_addlayer" => {
                    for bid in p.get("bond_list").and_then(|x| x.as_str()).unwrap_or("").split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) { if let Some(bi) = d.bid(bid) { self.add_layers(bi, count, false, "choice"); } }
                    prep_keys_seen = true;
                }
                "global_special_choice_gain_coin" => { self.add_funds(count); prep_keys_seen = true; }
                "global_special_choice_refresh_free" => { if count > 0.0 { self.shop.free_refreshes += count as i64; } prep_keys_seen = true; }
                "single_special_choice_gloden_equip_chess" | "single_special_choice_gloden_char_chess" => {
                    if count > 0.0 {
                        let n = self.inc_counter("choices:refSeq", 1.0);
                        let mut r = serde_json::Map::new();
                        r.insert("id".into(), json!(format!("choice:{}#{}", id, crate::jsmath::num_to_string(n))));
                        r.insert("key".into(), json!(if key == "single_special_choice_gloden_equip_chess" { "effect:builtin_next_buy_golden_item" } else { "effect:builtin_next_buy_elite" }));
                        r.insert("name".into(), name.clone()); r.insert("desc".into(), desc.clone());
                        r.insert("iconKind".into(), json!(icon_kind)); r.insert("iconId".into(), icon_id.clone());
                        r.insert("counter".into(), json!(count)); r.insert("battle".into(), json!(false));
                        r.insert("params".into(), json!({"count": count})); r.insert("data".into(), data.clone());
                        self.add_effect(r);
                    }
                    prep_keys_seen = true;
                }
                "single_special_choice_gain_bond_chess" => {
                    if let Some(bond) = p.get("bond").and_then(|x| x.as_str()).and_then(|s| d.bid(s)) {
                        let gain = count.min(240.0);
                        let mut i = 0.0;
                        while i < gain {
                            let lvl = 1.max(self.shop.level);
                            let c = self.roll_chess(lvl, None, Some(bond), None, false, &[]).or_else(|| self.roll_chess(6, None, Some(bond), None, false, &[]));
                            if let Some(c) = c { self.grant_chess(c, false, true, "choice"); }
                            i += 1.0;
                        }
                    }
                    prep_keys_seen = true;
                }
                "global_special_choice_all_activated" | "global_special_choice_prep_finish_bench_at_least" | "global_special_choice_prep_finish_bench_at_most" | "global_special_choice_prep_finish_same_row_at_least" => {}
                _ => { battle = true; }
            }
        }
        let _ = prep_keys_seen;
        // auto_chess_change_map aliases: device toggles (none in the ally cards of R11) — the battle-part ref
        let has_map = eff.get("buffs").and_then(|x| x.as_array()).map(|a| a.iter().any(|b| b.get("key").and_then(|x| x.as_str()) == Some("auto_chess_change_map"))).unwrap_or(false);
        if has_map || battle {
            let gate = gate_of(d, id);
            let mut params = serde_json::Map::new();
            if gate.0 == "benchAtLeast" || gate.0 == "benchAtMost" {
                let nb = (self.hand.iter().flatten().count() + self.temp.iter().flatten().count()) as i64;
                params.insert("prepOk".into(), json!(if gate.0 == "benchAtLeast" { nb >= gate.1 } else { nb <= gate.1 }));
            }
            let n = self.inc_counter("choices:refSeq", 1.0);
            let mut r = serde_json::Map::new();
            r.insert("id".into(), json!(format!("choice:{}#{}", id, crate::jsmath::num_to_string(n))));
            r.insert("key".into(), json!(format!("choice:{}", id)));
            r.insert("name".into(), name); r.insert("desc".into(), desc);
            r.insert("iconKind".into(), json!(icon_kind)); r.insert("iconId".into(), icon_id);
            r.insert("battle".into(), json!(true)); r.insert("params".into(), Value::Object(params)); r.insert("data".into(), data);
            self.add_effect(r);
        }
    }
}

/// content/choices.js bountyOf(effect, card)
pub fn bounty_of(effect: &Value, card: Option<&Value>) -> Option<Value> {
    const KEYS: [&str; 3] = ["add_enemy_kill_gain_coin", "add_enemy_selfbattle_win_gain_coin", "next_battle_add_enemy_win_gain_coin"];
    let mut list: Vec<Value> = effect.get("buffs")?.as_array()?.iter().filter(|b| b.get("key").and_then(|k| k.as_str()).map(|k| KEYS.contains(&k)).unwrap_or(false) && b.get("bbStr").and_then(|s| s.get("enemy_id")).and_then(|x| x.as_str()).is_some()).cloned().collect();
    if list.is_empty() { return None; }
    list.sort_by_key(|b| KEYS.iter().position(|k| Some(*k) == b["key"].as_str()).unwrap());
    let b = &list[0];
    let bb = b.get("bb").cloned().unwrap_or(json!({}));
    let int = |v: Option<&Value>, d: f64| { let n = crate::effects::bnum(v, f64::NAN); if n.is_finite() { n.trunc() } else { d } };
    let coin = 0f64.max(int(bb.get("coin"), int(effect.get("enemyPrice"), 0.0)));
    let key = b["key"].as_str().unwrap();
    let rounds = if key == "next_battle_add_enemy_win_gain_coin" { 1.0 } else { 1f64.max(99f64.min(int(bb.get("round"), 1.0))) };
    let tier = match card.and_then(|c| c.get("tier")).and_then(|x| x.as_f64()).filter(|x| x.trunc() == *x) { Some(t) => t, None => 1f64.max(3f64.min(if coin != 0.0 { coin } else { 1.0 })) };
    Some(json!({
        "effectId": effect.get("effectId").cloned().unwrap_or(Value::Null),
        "name": effect.get("name").filter(|x| !x.is_null()).cloned().or_else(|| card.and_then(|c| c.get("name").cloned())).unwrap_or(json!("悬赏")),
        "desc": effect.get("desc").filter(|x| !x.is_null()).cloned().or_else(|| card.and_then(|c| c.get("desc").cloned())).unwrap_or(json!("")),
        "tier": tier, "coin": coin, "payout": if key == "add_enemy_kill_gain_coin" { "kill" } else { "perfect" },
        "rounds": rounds, "multiRound": rounds > 1.0, "enemyKey": b["bbStr"]["enemy_id"], "count": 1f64.max(int(bb.get("count"), 1.0)),
    }))
}
#[allow(dead_code)]
fn _unused(_c: CId) {}
