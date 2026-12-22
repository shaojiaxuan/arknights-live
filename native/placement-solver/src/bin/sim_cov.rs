//! Content coverage harness: synthetic battles built from a recorded rehearsal spec, one per content item, run until
//! the battle ends (or a tick cap); every panic (`todo!`) is tallied with the items that hit it.
//!   sim_cov <simdata.json> <template battles .jsonl> [--line K] [--mode chess|default|piece|enemy|item|bond|band|mark|choice|all]
//!           [--ticks N] [--only S] [--hpmul X] [--emit out.jsonl]
//!           [--bond-tier T] [--bond-layers L] [--bond-count N] [--bond-inactive]
//! band: each band command row / BAND_SKILL effect with a battle part (bandId + commandEffectId), plain and with 2 elites;
//! mark: 规程 指令 marks (commandMarks / commandReserves); choice: 机变 EffectRefs (playerEffects) and ENEMY_GAIN bounty spawns.
//! diy (only when asked: `--mode diy`): each 自选 def of the simdata (`diy`, gen_simdata --diy) in place of a template unit
//! of its position, as the battle input's `diy` pick (potential of the key, 练度 3), facing as the template unit;
//! `--with S` also fields the first other 自选 def whose key contains S on the next template unit of its position.
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::rc::Rc;
use stronghold_rs::sim::{defs::SimData, Battle};

thread_local! { static EMIT: std::cell::RefCell<Option<(std::fs::File, String)>> = std::cell::RefCell::new(None); }
fn run(data: &Rc<SimData>, spec: &Value, ticks: usize) -> Result<usize, String> {
    let emitted = EMIT.with(|e| {
        if let Some((f, name)) = e.borrow_mut().as_mut() {
            use std::io::Write;
            writeln!(f, "{}", json!({ "r": 0, "i": 0, "name": name, "seed": spec["seed"], "spec": spec, "cap": ticks })).unwrap();
            true
        } else { false }
    });
    if emitted { return Ok(0); }
    let d2 = data.clone(); let spec = spec.clone();
    let seed = spec["seed"].as_u64().unwrap_or(1) as u32;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let mut b = Battle::new(d2, &spec, seed, "r:ai_0");
        let mut t = 0;
        while t < ticks && !b.finished { b.step(); t += 1; }
        t
    })).map_err(|e| e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opt = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    let data = Rc::new(SimData::load(&args[0]));
    let raw: Value = serde_json::from_str(&std::fs::read_to_string(&args[0]).unwrap()).unwrap();
    let line: usize = opt("--line").map(|x| x.parse().unwrap()).unwrap_or(0);
    let tpl: Value = serde_json::from_str(std::fs::read_to_string(&args[1]).unwrap().lines().nth(line).unwrap()).unwrap();
    let tpl = tpl["spec"].clone();
    let mode = opt("--mode").unwrap_or("all".into());
    let ticks: usize = opt("--ticks").map(|x| x.parse().unwrap()).unwrap_or(2400);
    let only = opt("--only");
    std::panic::set_hook(Box::new(|_| {}));
    let mut tally: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut ok = 0usize; let mut n = 0usize;
    let emit = opt("--emit");
    if let Some(p) = &emit { let f = std::fs::File::create(p).unwrap(); EMIT.with(|e| *e.borrow_mut() = Some((f, String::new()))); }
    let set_name = |n: &str| EMIT.with(|e| { if let Some(x) = e.borrow_mut().as_mut() { x.1 = n.to_string(); } });
    let mut note = |name: String, r: Result<usize, String>, tally: &mut BTreeMap<String, Vec<String>>| {
        n += 1;
        match r { Ok(_) => ok += 1, Err(m) => { let m = m.split(" at ").next().unwrap_or("").chars().take(140).collect::<String>(); tally.entry(m).or_default().push(name); } }
    };
    let units0 = tpl["players"][0]["units"].as_array().cloned().unwrap_or_default();
    let pos_of = |cid: &str| -> String { raw["chess"].as_object().unwrap().iter().find(|(k, _)| k.starts_with(&format!("{}|", cid))).and_then(|(_, c)| c.get("position").and_then(|x| x.as_str()).map(|s| s.to_string())).unwrap_or_default() };
    let tile_pos: Vec<String> = units0.iter().map(|u| pos_of(u["chessId"].as_str().unwrap_or(""))).collect();
    let unit_of = |key: &str, uid: u64, row: &Value, col: &Value| -> Value {
        let parts: Vec<&str> = key.split('|').collect();
        let module = parts.get(2).filter(|m| !m.is_empty()).map(|m| json!(m)).unwrap_or(Value::Null);
        json!({ "uid": uid, "kind": "chess", "chessId": parts[0], "row": row, "col": col, "dir": "RIGHT", "items": [],
            "skillIndex": parts.get(1).and_then(|s| s.parse::<i64>().ok()), "moduleId": module, "potential": 6, "cultivate": 3 })
    };
    let chess = raw["chess"].as_object().unwrap().clone();
    let loadout_keys: Vec<String> = chess.keys().filter(|k| !k.ends_with("|default")).cloned().collect();
    // chess: each bot-loadout variant in place of a template unit of the same position (melee / ranged)
    let default_keys: Vec<String> = chess.keys().filter(|k| k.ends_with("|default")).cloned().collect();
    if mode == "chess" || mode == "default" || mode == "all" {
        for key in if mode == "default" { &default_keys } else { &loadout_keys } {
            if let Some(o) = &only { if !key.contains(o.as_str()) { continue; } }
            let pos = chess[key].get("position").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let slot = tile_pos.iter().position(|p| *p == pos).unwrap_or(0);
            let mut spec = tpl.clone();
            let us = spec["players"][0]["units"].as_array_mut().unwrap();
            let (row, col) = (us[slot]["row"].clone(), us[slot]["col"].clone());
            us[slot] = unit_of(key, 900, &row, &col);
            set_name(&format!("chess {}", key)); let r = run(&data, &spec, ticks);
            note(format!("chess {}", key), r, &mut tally);
        }
    }
    // pieces: each summoner (loadout record) whose tokens are board pieces (data `placeable`) in place of a template unit
    // of its position, with one piece of each such token on a free board tile next to it (the match's PlayerBattleInput
    // token unit { uid, kind: 'token', tokenId, ownerUid, row, col, dir } — server/match/player/round.js); `--pieces N`
    // places N pieces of each (default 1)
    if mode == "piece" || mode == "all" {
        let placeable = |tid: &str| raw["tokens"].as_object().unwrap().iter().any(|(k, t)| k.split('|').next() == Some(tid) && t["raw"]["placeable"].as_bool() == Some(true));
        let tok_pos = |tid: &str| raw["tokens"].as_object().unwrap().iter().find(|(k, _)| k.split('|').next() == Some(tid)).and_then(|(_, t)| t["position"].as_str().map(|s| s.to_string())).unwrap_or_default();
        let per: usize = opt("--pieces").and_then(|x| x.parse().ok()).unwrap_or(1);
        for key in &loadout_keys {
            if let Some(o) = &only { if !key.contains(o.as_str()) { continue; } }
            let toks: Vec<String> = chess[key].get("tokens").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|t| t.as_str().map(|s| s.to_string()).or_else(|| t.get("tokenId").and_then(|x| x.as_str()).map(|s| s.to_string()))).collect()).unwrap_or_default();
            let toks: Vec<String> = toks.into_iter().filter(|t| placeable(t)).collect();
            if toks.is_empty() { continue; }
            let pos = chess[key].get("position").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let slot = tile_pos.iter().position(|p| *p == pos).unwrap_or(0);
            let mut spec = tpl.clone();
            let us = spec["players"][0]["units"].as_array_mut().unwrap();
            let (row, col) = (us[slot]["row"].clone(), us[slot]["col"].clone());
            us[slot] = unit_of(key, 900, &row, &col);
            // the stage grid from a probe battle (the template itself: same stage), for the pieces' standable tiles
            let probe = { let d2 = data.clone(); let s2 = tpl.clone(); let seed = s2["seed"].as_u64().unwrap_or(1) as u32;
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || { let mut b = Battle::new(d2, &s2, seed, "r:ai_0");
                    b.step(); // the stage's devices (crates …) stand after the first tick
                    let dev: Vec<(i32, i32)> = b.units.iter().filter(|x| x.kind == stronghold_rs::sim::unit::Kind::Device && x.alive).map(|x| (x.tile_r, x.tile_c)).collect();
                    let mut ok = vec![];
                    for r in 9..=12 { for c in 2..=10 { let free = !dev.contains(&(r, c)); ok.push((r, c, free && b.grid.can_stand(r, c, false), free && b.grid.can_stand(r, c, true))); } }
                    ok })).ok() };
            let (r0, c0) = (row.as_i64().unwrap_or(0) as i32, col.as_i64().unwrap_or(0) as i32);
            let mut taken: Vec<(i32, i32)> = us.iter().map(|u| (u["row"].as_i64().unwrap_or(-1) as i32, u["col"].as_i64().unwrap_or(-1) as i32)).collect();
            let mut pieces = vec![];
            let mut uid = 990u64;
            for t in &toks {
                let ranged = tok_pos(t) == "RANGED";
                for _ in 0..per {
                    // nearest free board tile (Manhattan — a side tile first, as 涤火杰西卡's 机动盾牌 must be — then row-major)
                    // the piece can stand on
                    let mut best: Option<(i32, i32, i32)> = None;
                    for r in 9..=12 { for c in 2..=10 {
                        if taken.contains(&(r, c)) { continue; }
                        if let Some(p) = &probe { if !p.iter().any(|x| x.0 == r && x.1 == c && if ranged { x.3 } else { x.2 }) { continue; } }
                        let d = (r - r0).abs() + (c - c0).abs();
                        if best.map(|b| d < b.0).unwrap_or(true) { best = Some((d, r, c)); }
                    } }
                    let (_, r, c) = match best { Some(b) => b, None => break };
                    taken.push((r, c));
                    pieces.push(json!({ "uid": uid, "kind": "token", "tokenId": t, "ownerUid": 900, "row": r, "col": c, "dir": "RIGHT" }));
                    uid += 1;
                }
            }
            us.extend(pieces);
            set_name(&format!("piece {}", key)); let r = run(&data, &spec, ticks);
            note(format!("piece {}", key), r, &mut tally);
        }
    }
    // 自选 picks: each `diy` def (slot|diy|charId|skillIndex|uniEquipId|pP) in place of a template unit of its position
    if mode == "diy" {
        let diy = raw["diy"].as_object().cloned().unwrap_or_default();
        let with = opt("--with");
        let diy_unit = |key: &str, uid: u64, tpl_u: &Value| -> Value {
            let p: Vec<&str> = key.split('|').collect();
            let pick = json!({ "charId": p[2], "skillIndex": p[3].parse::<i64>().ok(), "uniEquipId": if p[4].is_empty() { Value::Null } else { json!(p[4]) } });
            let pot = p[5].trim_start_matches('p').parse::<i64>().unwrap_or(6);
            json!({ "uid": uid, "kind": "chess", "chessId": p[0], "row": tpl_u["row"], "col": tpl_u["col"], "dir": tpl_u["dir"], "items": [], "diy": pick, "potential": pot, "cultivate": 3 })
        };
        let pos_of_def = |d: &Value| d.get("position").and_then(|x| x.as_str()).unwrap_or("").to_string();
        for (key, d) in &diy {
            if d.is_null() { continue; }
            if let Some(o) = &only { if !key.contains(o.as_str()) { continue; } }
            let pos = pos_of_def(d);
            let slot = tile_pos.iter().position(|p| *p == pos).unwrap_or(0);
            let mut spec = tpl.clone();
            let us = spec["players"][0]["units"].as_array_mut().unwrap();
            us[slot] = diy_unit(key, 900, &us[slot].clone());
            let mut name = format!("diy {}", key);
            if let Some(w) = &with {
                if let Some((k2, d2)) = diy.iter().find(|(k2, d2)| *k2 != key && !d2.is_null() && k2.contains(w.as_str())) {
                    let pos2 = pos_of_def(d2);
                    if let Some(s2) = tile_pos.iter().enumerate().position(|(i, p)| *p == pos2 && i != slot) {
                        us[s2] = diy_unit(k2, 901, &us[s2].clone());
                        name = format!("{} + {}", name, k2);
                    }
                }
            }
            // `--at R,C`: the first 自选 unit on that board tile instead; `--solo`: the 自选 units alone (the rest of the
            // template's units dropped); `--hpmul X`: every spawn's HP × X
            if let Some(at) = opt("--at") {
                let rc: Vec<i64> = at.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                if rc.len() == 2 { if let Some(u0) = us.iter_mut().find(|x| x["uid"] == 900) { u0["row"] = json!(rc[0]); u0["col"] = json!(rc[1]); } }
            }
            if args.iter().any(|a| a == "--solo") { us.retain(|x| x["uid"] == 900 || x["uid"] == 901); }
            if let Some(k) = opt("--hpmul").and_then(|x| x.parse::<f64>().ok()) {
                for s in spec["spawns"].as_array_mut().unwrap() { let h = s["mods"]["hpMul"].as_f64().unwrap_or(1.0); s["mods"]["hpMul"] = json!(h * k); }
            }
            set_name(&name); let r = run(&data, &spec, ticks);
            note(name, r, &mut tally);
        }
    }
    // enemies: the template's spawns replaced by two of each enemy key on its first spawn's route
    if mode == "enemy" || mode == "all" {
        let sp0 = tpl["spawns"][0].clone();
        for key in raw["enemies"].as_object().unwrap().keys() {
            if let Some(o) = &only { if !key.contains(o.as_str()) { continue; } }
            let mut spec = tpl.clone();
            let mut s = sp0.clone(); s["enemyKey"] = json!(key); s["count"] = json!(2); s["time"] = json!(1); s["interval"] = json!(3);
            if let Some(k) = opt("--hpmul").and_then(|x| x.parse::<f64>().ok()) { let h = s["mods"]["hpMul"].as_f64().unwrap_or(1.0); s["mods"]["hpMul"] = json!(h * k); }
            spec["spawns"] = json!([s]);
            set_name(&format!("enemy {}", key)); let r = run(&data, &spec, ticks);
            note(format!("enemy {}", key), r, &mut tally);
        }
    }
    // items: each item on the template's first unit
    if mode == "item" || mode == "all" {
        for (id, it) in raw["game"]["items"].as_object().unwrap() {
            if let Some(o) = &only { if !id.contains(o.as_str()) { continue; } }
            if it.get("itemType").and_then(|x| x.as_str()).map(|t| t != "EQUIP").unwrap_or(false) { continue; }
            let mut spec = tpl.clone();
            spec["players"][0]["units"][0]["items"] = json!([id]);
            set_name(&format!("item {}", id)); let r = run(&data, &spec, ticks);
            note(format!("item {}", id), r, &mut tally);
        }
    }
    // bonds: each bond active at its top tier with up to as many members as the template has tiles
    if mode == "bond" || mode == "all" {
        let bonds: Vec<String> = raw["game"]["bonds"].as_object().unwrap().keys().cloned().collect();
        for bid in bonds {
            if let Some(o) = &only { if !bid.contains(o.as_str()) { continue; } }
            let members: Vec<&String> = loadout_keys.iter().filter(|k| chess[k.as_str()].get("bonds").and_then(|b| b.as_array()).map(|a| a.iter().any(|x| x.as_str() == Some(bid.as_str()))).unwrap_or(false)).collect();
            if members.is_empty() { continue; }
            // members whose kit is ported only: a probe battle (the template with that member on the first tile) must
            // set up without a panic (an unported kit would stop the run before the bond is reached); all of them
            // when none passes (the run then reports the kit)
            let probe_ok = |m: &String| -> bool {
                let mut spec = tpl.clone();
                let us = spec["players"][0]["units"].as_array_mut().unwrap();
                let (row, col) = (us[0]["row"].clone(), us[0]["col"].clone());
                us[0] = unit_of(m, 900, &row, &col);
                let d2 = data.clone(); let seed = spec["seed"].as_u64().unwrap_or(1) as u32;
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || { let _ = Battle::new(d2, &spec, seed, "r:ai_0"); })).is_ok()
            };
            let ported: Vec<&String> = members.iter().copied().filter(|m| probe_ok(m)).collect();
            let members = if ported.is_empty() { members } else { ported };
            let mut spec = tpl.clone();
            let us = spec["players"][0]["units"].as_array_mut().unwrap();
            let mut used: Vec<String> = vec![];
            let mut k = 0;
            for m in &members {
                let base = m.split('|').next().unwrap().trim_end_matches("_a").trim_end_matches("_b").to_string();
                if used.contains(&base) || k >= us.len() { continue; }
                used.push(base);
                let (row, col) = (us[k]["row"].clone(), us[k]["col"].clone());
                us[k] = unit_of(m, 900 + k as u64, &row, &col);
                k += 1;
            }
            let tier = raw["game"]["bonds"][&bid].get("tiers").or(raw["game"]["bonds"][&bid].get("levels")).and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(3).max(1);
            // --bond-tier / --bond-layers / --bond-count override the top tier, 30 layers and the member count
            let tier = opt("--bond-tier").and_then(|x| x.parse::<usize>().ok()).unwrap_or(tier);
            let layers = opt("--bond-layers").and_then(|x| x.parse::<f64>().ok()).unwrap_or(30.0);
            let count = opt("--bond-count").and_then(|x| x.parse::<usize>().ok()).unwrap_or(k);
            spec["players"][0]["bonds"][&bid] = json!({ "count": count, "active": true, "tier": tier, "layers": layers });
            set_name(&format!("bond {}", bid)); let r = run(&data, &spec, ticks);
            note(format!("bond {}", bid), r, &mut tally);
        }
    }
    let effects = raw["game"]["effects"].as_object().cloned().unwrap_or_default();
    let pid0 = tpl["players"][0]["playerId"].clone();
    let round = tpl["round"].clone();
    // the template's units turned elite (精锐: the `_b` record's bot loadout), the first `n` that have one
    let elite = |spec: &mut Value, n: usize| {
        let us = spec["players"][0]["units"].as_array_mut().unwrap();
        let mut k = 0;
        for u in us.iter_mut() {
            if k >= n { break; }
            let id = u["chessId"].as_str().unwrap_or("").to_string();
            if id.ends_with("_b") { k += 1; continue; }
            let gid = format!("{}_b", id.trim_end_matches("_a"));
            if let Some(key) = loadout_keys.iter().find(|x| x.starts_with(&format!("{}|", gid))) { let (uid, row, col) = (u["uid"].as_u64().unwrap_or(0), u["row"].clone(), u["col"].clone()); *u = unit_of(key, uid, &row, &col); k += 1; }
        }
    };
    // bands: each band's command row (and each BAND_SKILL effect) with an IN_BATTLE part, as the match sends it —
    // players[0].bandId + commandEffectId (+ contentInfo.matchBands); once as the template is, once with 2 elites
    if mode == "band" || mode == "all" {
        const KEYS: [&str; 12] = ["attr_common_global_buff", "act1autochess_band2_buff", "act1autochess_band28_buff", "act1autochess_band13_buff", "act1autochess_band16_buff",
            "act1autochess_band17_buff", "act1autochess_band18_buff", "act1autochess_band15_buff", "act1autochess_band19_buff", "act1autochess_band31_buff", "act2autochess_band12_buff", "act2autochess_band3_buff"];
        let has_part = |e: &Value| e["buffs"].as_array().map(|a| a.iter().any(|bf| bf["bbStr"]["key"].as_str().map(|k| KEYS.contains(&k)).unwrap_or(false)
            || (bf["key"] == "auto_chess_change_map" && bf["bb"].as_object().map(|o| o.keys().any(|k| (k.starts_with("char_") || k.starts_with("trap_")) && k.contains('#'))).unwrap_or(false)))).unwrap_or(false);
        let bands = raw["game"]["bands"].as_object().cloned().unwrap_or_default();
        let mut cases: Vec<(String, String)> = vec![];
        for (bid, bd) in &bands { for s in bd["skills"].as_array().cloned().unwrap_or_default() { let eid = s["effectId"].as_str().unwrap_or("").to_string(); if effects.get(&eid).map(|e| has_part(e)).unwrap_or(false) { cases.push((bid.clone(), eid)); } } }
        for (eid, e) in &effects {
            if e["effectType"] != "BAND_SKILL" || !has_part(e) || cases.iter().any(|c| &c.1 == eid) { continue; }
            let owner = bands.iter().find(|(_, bd)| bd["skills"].as_array().map(|a| a.iter().any(|s| s["buffs"].as_array().map(|l| l.iter().any(|x| x["bbStr"]["tag"].as_str() == Some(eid.as_str()))).unwrap_or(false))).unwrap_or(false)).map(|x| x.0.clone());
            cases.push((owner.unwrap_or_else(|| "band_bonus".into()), eid.clone()));
        }
        for (bid, eid) in cases {
            if let Some(o) = &only { if !bid.contains(o.as_str()) && !eid.contains(o.as_str()) { continue; } }
            for el in [0usize, 2] {
                let mut spec = tpl.clone();
                if el > 0 { elite(&mut spec, el); }
                let p0 = &mut spec["players"][0];
                p0["bandId"] = json!(bid); p0["commandEffectId"] = json!(eid);
                if p0["contentInfo"].is_object() { p0["contentInfo"]["matchBands"] = json!([bid]); }
                // a band that names a bond (克莱门莎 bond_id): one member on the first tile, the bond active
                let bond = effects[&eid]["buffs"].as_array().and_then(|a| a.iter().find_map(|bf| bf["bbStr"]["bond_id"].as_str().map(|s| s.to_string())));
                if let Some(bond) = bond {
                    if let Some(m) = loadout_keys.iter().find(|k| chess[k.as_str()].get("bonds").and_then(|b| b.as_array()).map(|a| a.iter().any(|x| x.as_str() == Some(bond.as_str()))).unwrap_or(false)) {
                        let us = spec["players"][0]["units"].as_array_mut().unwrap();
                        let (uid, row, col) = (us[0]["uid"].as_u64().unwrap_or(0), us[0]["row"].clone(), us[0]["col"].clone());
                        us[0] = unit_of(m, uid, &row, &col);
                    }
                    // active unless --bond-inactive (a core bond whose battle effect is not ported yet stops the run)
                    let act = !args.iter().any(|a| a == "--bond-inactive");
                    spec["players"][0]["bonds"][&bond] = json!({ "count": 1, "active": act, "tier": if act { 1 } else { 0 }, "layers": 0 });
                }
                let name = format!("band {} {}{}", bid, eid, if el > 0 { " +elite" } else { "" });
                set_name(&name); let r = run(&data, &spec, ticks);
                note(name, r, &mut tally);
            }
        }
    }
    // 规程 指令 marks (players[0].commandMarks, as match/bandCommands.js commandBattleInput sends them): unit marks on the
    // first operator, tile marks on a free tile of the enemies' ground path (the chest also off the path), the 消解空间
    // reserve (commandReserves), a layer-cap bonus
    if mode == "mark" || mode == "all" {
        let us0 = tpl["players"][0]["units"].as_array().cloned().unwrap_or_default();
        let ops: Vec<&Value> = us0.iter().filter(|u| u["kind"] == "chess").collect();
        // tiles free after the start (stage crates, the deployed board): the path one nearest the first spawn's route start
        let (path_tile, free_tile) = {
            let mut b = Battle::new(data.clone(), &tpl, tpl["seed"].as_u64().unwrap_or(1) as u32, "r:ai_0");
            b.step();
            let path = b.ground_path_tiles();
            let st = tpl["routes"][tpl["spawns"][0]["routeIndex"].as_u64().unwrap_or(0) as usize]["start"].clone();
            let (sr, sc) = (st[0].as_f64().unwrap_or(9.0), st[1].as_f64().unwrap_or(10.0));
            let mut on: Option<(i64, i64, f64)> = None; let mut off = None;
            for r in 9..=12i64 { for c in 2..=10i64 {
                if b.unit_at(r as i32, c as i32).is_some() || !b.grid.ground_passable(r as i32, c as i32, false) { continue; }
                let k = (r * 21 + c) as i32;
                let d = (r as f64 - sr).hypot(c as f64 - sc);
                if path.contains(&k) { if on.map(|x| d < x.2).unwrap_or(true) { on = Some((r, c, d)); } } else if off.is_none() { off = Some((r, c)); }
            } }
            (on.map(|x| (x.0, x.1)), off)
        };
        let mut cases: Vec<(String, Value, Option<Value>)> = vec![("baseline".into(), Value::Null, None)];
        // 消解空间 on a melee operator (the first to take damage), else the second one
        let mut ops = ops;
        if let Some(i) = ops.iter().position(|u| pos_of(u["chessId"].as_str().unwrap_or("")) == "MELEE") { if i != 1 && ops.len() > 1 { let m = ops.remove(i); ops.insert(1, m); } }
        if let Some(u) = ops.first() {
            for tag in ["eff_band12", "eff_band17", "eff_band18"] { cases.push((tag.into(), json!({ "id": 501, "round": round, "uid": u["uid"], "tag": tag }), None)); }
            // 坚雷: on an operator with a per-battle-capped garrison (max_add_count_per_battle), else the first one
            let capped = |c: &str| -> bool { chess.iter().find(|(k, _)| k.starts_with(&format!("{}|", c))).map(|(_, v)| v["raw"]["garrisonIds"].as_array().cloned().unwrap_or_default().iter()
                .any(|g| raw["game"]["garrisons"][g.as_str().unwrap_or("")]["bb"]["max_add_count_per_battle"].as_f64().map(|m| m > 0.0).unwrap_or(false))).unwrap_or(false) };
            let cu = ops.iter().find(|x| capped(x["chessId"].as_str().unwrap_or(""))).unwrap_or(u);
            cases.push(("layerCapBonus".into(), json!({ "id": 504, "round": round, "uid": cu["uid"], "layerCapBonus": round }), None));
        }
        if let Some(u) = ops.get(1) {
            // the reserve: a bot-loadout chess of the marked operator's position (match: the bench's rightmost legal one)
            let pos = pos_of(u["chessId"].as_str().unwrap_or(""));
            let used: Vec<&str> = ops.iter().filter_map(|x| x["chessId"].as_str()).collect();
            let key = loadout_keys.iter().find(|k| chess[k.as_str()].get("position").and_then(|x| x.as_str()) == Some(pos.as_str()) && !used.iter().any(|c| k.starts_with(&format!("{}|", c))) && k.ends_with('|')).or(loadout_keys.first()).unwrap();
            let mut res = unit_of(key, 990, &u["row"], &u["col"]);
            res["dir"] = u["dir"].clone(); res["commandReserveFor"] = u["uid"].clone();
            cases.push(("eff_band22".into(), json!({ "id": 502, "round": round, "uid": u["uid"], "tag": "eff_band22" }), Some(res)));
            cases.push(("eff_band22 noreserve".into(), json!({ "id": 502, "round": round, "uid": u["uid"], "tag": "eff_band22" }), None));
        }
        if let Some((r, c)) = path_tile {
            cases.push(("eff_band19".into(), json!({ "id": 503, "round": round, "row": r, "col": c, "tag": "eff_band19" }), None));
            cases.push(("chest path".into(), json!({ "id": 505, "round": round, "row": r, "col": c, "enemyId": "enemy_9038_achest", "coin": 1, "persistent": true }), None));
        }
        if let Some((r, c)) = free_tile { cases.push(("chest off".into(), json!({ "id": 506, "round": round, "row": r, "col": c, "enemyId": "enemy_9038_achest", "coin": 1, "persistent": true }), None)); }
        for (name, mark, reserve) in cases {
            if let Some(o) = &only { if !name.contains(o.as_str()) { continue; } }
            let mut spec = tpl.clone();
            spec["players"][0]["commandMarks"] = if mark.is_null() { json!([]) } else { json!([mark]) };
            if let Some(r) = reserve { spec["players"][0]["commandReserves"] = json!([r]); }
            let name = format!("mark {}", name);
            set_name(&name); let r = run(&data, &spec, ticks);
            note(name, r, &mut tally);
        }
    }
    // 机变 cards: each BUFF_GAIN / ENEMY effect with a battle part as a players[0].playerEffects EffectRef shaped like
    // server/match/choices.js applyTactic's (bench gates: params.prepOk true); each ENEMY_GAIN bounty as its spawn
    // (match/waves.js bountyPlan: tag 'bounty', the picker's ownerPlayerId, kill payout) on the template's first route
    if mode == "choice" || mode == "all" {
        const PREP: [&str; 11] = ["global_special_choice_gain_equip", "global_special_choice_bond_addlayer", "global_special_choice_gain_coin", "global_special_choice_refresh_free",
            "single_special_choice_gloden_equip_chess", "single_special_choice_gloden_char_chess", "single_special_choice_gain_bond_chess",
            "global_special_choice_all_activated", "global_special_choice_prep_finish_bench_at_least", "global_special_choice_prep_finish_bench_at_most", "global_special_choice_prep_finish_same_row_at_least"];
        const BOUNTY: [&str; 3] = ["add_enemy_kill_gain_coin", "add_enemy_selfbattle_win_gain_coin", "next_battle_add_enemy_win_gain_coin"];
        let sp0 = tpl["spawns"][0].clone();
        let int = |v: &Value, d: i64| v.as_f64().filter(|x| x.is_finite()).map(|x| x.trunc() as i64).unwrap_or(d);
        if only.as_deref().map(|o| "baseline".contains(o)).unwrap_or(true) { set_name("choice baseline"); let r = run(&data, &tpl, ticks); note("choice baseline".into(), r, &mut tally); }
        for (eid, e) in &effects {
            let ty = e["effectType"].as_str().unwrap_or("");
            if !["BUFF_GAIN", "ENEMY", "ENEMY_GAIN"].contains(&ty) { continue; }
            if let Some(o) = &only { if !eid.contains(o.as_str()) && !e["name"].as_str().map(|n| n.contains(o.as_str())).unwrap_or(false) && !serde_json::to_string(&e["buffs"]).unwrap().contains(o.as_str()) { continue; } }
            let buffs = e["buffs"].as_array().cloned().unwrap_or_default();
            let mut spec = tpl.clone();
            if ty == "ENEMY_GAIN" {
                let mut list: Vec<&Value> = buffs.iter().filter(|b| b["key"].as_str().map(|k| BOUNTY.contains(&k)).unwrap_or(false) && b["bbStr"]["enemy_id"].is_string()).collect();
                if list.is_empty() { continue; }
                list.sort_by_key(|b| BOUNTY.iter().position(|k| b["key"] == *k).unwrap());
                let bf = list[0];
                let coin = int(&bf["bb"]["coin"], int(&e["enemyPrice"], 0)).max(0);
                let count = int(&bf["bb"]["count"], 1).max(1).min(20);
                let mut s = sp0.clone();
                s["enemyKey"] = bf["bbStr"]["enemy_id"].clone(); s["count"] = json!(count); s["interval"] = json!(if count > 1 { 2 } else { 0 });
                s["tag"] = json!("bounty"); s["ownerPlayerId"] = pid0.clone(); s["mods"]["bountyId"] = json!(format!("bounty:{}", eid));
                if let Some(k) = opt("--hpmul").and_then(|x| x.parse::<f64>().ok()) { let h = s["mods"]["hpMul"].as_f64().unwrap_or(1.0); s["mods"]["hpMul"] = json!(h * k); }
                if bf["key"] == "add_enemy_kill_gain_coin" && coin > 0 { s["bounty"] = json!({ "coins": coin, "ownerPlayerId": pid0 }); }
                spec["spawns"].as_array_mut().unwrap().push(s);
            } else {
                if !buffs.iter().any(|b| b["key"].as_str().map(|k| !k.is_empty() && !PREP.contains(&k)).unwrap_or(false)) { continue; }
                let bench = buffs.iter().any(|b| b["key"] == "global_special_choice_prep_finish_bench_at_least" || b["key"] == "global_special_choice_prep_finish_bench_at_most");
                let params = if bench { json!({ "prepOk": true }) } else { json!({}) };
                let rf = json!({ "id": format!("choice:{}#1", eid), "key": format!("choice:{}", eid), "source": "choice", "params": params, "counter": null,
                    "data": { "effectId": eid, "tacticKind": null, "team": false, "round": round } });
                spec["players"][0]["playerEffects"].as_array_mut().unwrap().push(rf);
            }
            let name = format!("choice {} {}", eid, e["name"].as_str().unwrap_or(""));
            set_name(&name); let r = run(&data, &spec, ticks);
            note(name, r, &mut tally);
        }
    }
    let mut v: Vec<(&String, &Vec<String>)> = tally.iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1.len()));
    for (m, who) in v { println!("{:4}× {}\n      {}", who.len(), m, who.iter().take(6).cloned().collect::<Vec<_>>().join(", ")); }
    println!("{} runs, {} clean", n, ok);
}
