//! Battle differential check against `tools/jsref.mjs --battles=N`: rebuilds every recorded battle in Rust (sim::Battle
//! from its spec + seed), steps it tick by tick and compares the state digest with the JS one. Reports per battle the
//! first differing tick (and the full-state difference at the nearest recorded checkpoint), or the todo!() it reached.
//!   sim_check <simdata.json> <battles dir or .jsonl> [--max N] [--line K] [--seed S] [--all]
//!   sim_check <simdata.json> <out>/boss [--boss …]: the Final Assault / Hidden Core fields of `jsref --boss`, driven as
//!   the match's FieldRunner does (CreditPool over the round's pool, team LP from leaks / lpLoss / the overtime drain,
//!   the team-LP force end, the hard cap); the team LP is compared after every step too
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;
use serde_json::Value;
use std::rc::Rc;
use std::cell::Cell;
use stronghold_rs::sim::{Battle, defs::SimData, boss::BossPool, hooks::Owner};

/// a boss field as server/match/match/bossRounds.js runs it with no human authority: (steps, first differing step,
/// detail); the team LP after each step is part of the comparison
/// a teacher2 boss rehearsal (jsref --teach --teach-hashes record without the live field's pool / LP): evalBoss's run —
/// layer gains on, a fresh shared pool of spec.boss.poolHp — checked tick by tick against the JS hashes
fn run_teach_boss(data: Rc<SimData>, rec: &Value, trace: Option<(u64, u64)>, dump: Option<usize>) -> (usize, Option<usize>, Vec<String>) {
    let hashes: Vec<u32> = rec["hashes"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u32).collect();
    let mut run = rec["spec"].clone();
    run["flags"]["layerGainsEnabled"] = Value::Bool(true);
    let seed = run["seed"].as_u64().unwrap() as u32;
    let pool_hp = run["boss"]["poolHp"].as_f64().unwrap();
    let mut b = Battle::with_pool(data, &run, seed, "rb:ai_0", Some(BossPool::shared(pool_hp)));
    if let Some((t0, t1)) = trace {
        b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut stronghold_rs::sim::hooks::Ctx| {
            let t = bt.tick_count + 1; if t < t0 || t > t1 { return; }
            let id = |u: Option<usize>| u.map(|x| Value::from(bt.units[x].id)).unwrap_or(Value::Null);
            let typ = c.extra.get("type").cloned().unwrap_or(Value::Null);
            let tags = c.info.as_ref().map(|d| serde_json::json!(d.borrow().tags)).unwrap_or(Value::Null);
            println!("{}", serde_json::json!(["dmg", t, id(c.source), id(c.credit), id(c.target), c.amount, typ, tags]));
        }), -100000.0, Owner::Tag("trace".into()), false);
    }
    let full = &rec["full"];
    let n = rec["ticks"].as_u64().unwrap_or(hashes.len() as u64) as usize;
    let (mut steps, mut first, mut detail) = (0usize, None, vec![]);
    while steps < n + 1 && !b.finished && b.shared_boss.as_ref().map(|p| p.hp()).unwrap_or(0.0) > 0.0 {
        b.step(); steps += 1;
        if let Ok(w) = std::env::var("WATCH") { let (id, t0): (u32, usize) = { let v: Vec<&str> = w.split(':').collect(); (v[0].parse().unwrap(), v[1].parse().unwrap()) };
            if steps >= t0 && steps <= t0 + 420 { if let Some(ix) = b.units.iter().position(|x| x.id == id) { let (aspd, bat, iv, ba) = { let s = b.units[ix].s(); (s.aspd, s.bat, s.interval, b.units[ix].base.aspd) }; let u = &b.units[ix]; println!("W {} x={} y={} atkCd={} moving={} stand={} blockedBy={:?} aspd={} bat={} iv={} baseAspd={} buffs={:?}", steps, u.x, u.y, u.atk_cd, u.moving, u.atk_stand_until, u.blocked_by.map(|x| b.units[x].id), aspd, bat, iv, ba, u.buffs.iter().map(|x| (x.borrow().key.clone(), x.borrow().mods.clone())).collect::<Vec<_>>()); } } }
        if dump == Some(steps) { println!("{}", serde_json::json!(full_state(&mut b))); }
        if first.is_none() && hashes.get(steps - 1).map(|&h| h != b.digest()).unwrap_or(true) {
            first = Some(steps);
            if let Some(js) = full.get(&steps.to_string()) { detail.extend(cmp_state(js, &full_state(&mut b))); }
        }
        if first.is_some() && dump.map(|d| steps >= d).unwrap_or(true) { break; }
    }
    (steps, first, detail)
}

fn run_boss(data: Rc<SimData>, rec: &Value, trace: Option<(u64, u64)>, dump: Option<usize>) -> (usize, Option<usize>, Vec<String>) {
    if rec.get("pool").is_none() { return run_teach_boss(data, rec, trace, dump); }
    let hashes: Vec<u32> = rec["hashes"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u32).collect();
    let lps: Vec<f64> = rec["lp"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap_or(f64::NAN)).collect();
    let spec = &rec["spec"];
    let seed = spec["seed"].as_u64().unwrap() as u32;
    let pool = rec["pool"].as_object().map(|p| BossPool::credit(p["maxHp"].as_f64().unwrap(), p["hp"].as_f64().unwrap()));
    let mut b = Battle::with_pool(data, spec, seed, spec["fieldId"].as_str().unwrap_or("b1"), pool);
    let team = Rc::new(Cell::new(rec["teamLp"].as_f64().unwrap_or(f64::NAN)));
    // Match._teamLpLoss(amount)
    let loss = { let team = team.clone(); Rc::new(move |n: f64| { if team.get().is_nan() || !n.is_finite() || !(n > 0.0) { return; } team.set(stronghold_rs::jsmath::max(0.0, team.get() - n)); }) };
    let l1 = loss.clone();
    b.on("enemyLeak", Rc::new(move |bt: &mut Battle, c: &mut stronghold_rs::sim::hooks::Ctx| {
        if let Some(e) = c.enemy { let lpr = bt.units[e].lpr; l1(if lpr.is_finite() && lpr >= 0.0 { lpr } else { 1.0 }); }
    }), -1000.0, Owner::Tag("match".into()), false);
    let l2 = loss.clone();
    b.on("lpLoss", Rc::new(move |_bt: &mut Battle, c: &mut stronghold_rs::sim::hooks::Ctx| { l2(c.amount); }), -1000.0, Owner::Tag("match".into()), false);
    if let Some((t0, t1)) = trace {
        b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut stronghold_rs::sim::hooks::Ctx| {
            let t = bt.tick_count + 1; if t < t0 || t > t1 { return; }
            let id = |u: Option<usize>| u.map(|x| Value::from(bt.units[x].id)).unwrap_or(Value::Null);
            let typ = c.extra.get("type").cloned().unwrap_or(Value::Null);
            let tags = c.info.as_ref().map(|d| serde_json::json!(d.borrow().tags)).unwrap_or(Value::Null);
            println!("{}", serde_json::json!(["dmg", t, id(c.source), id(c.credit), id(c.target), c.amount, typ, tags]));
        }), -100000.0, Owner::Tag("trace".into()), false);
    }
    let (scale, after_real, drain) = (rec["timeScale"].as_f64().unwrap(), rec["overtimeStartReal"].as_f64().unwrap(), rec["drainReal"].as_f64().unwrap());
    let cap = (rec["hardCap"].as_f64().unwrap() / b.dt).ceil() as usize;
    let full = &rec["full"];
    let (mut ticks, mut steps, mut applied) = (0usize, 0usize, 0.0f64);
    let mut first: Option<usize> = None; let mut detail = vec![]; let mut pending: Option<usize> = None;
    while ticks < cap {
        ticks += 1;
        if !b.finished {
            b.step(); steps += 1;
            if dump == Some(steps) { println!("{}", serde_json::json!(full_state(&mut b))); }
            if first.is_none() {
                let hd = hashes.get(steps - 1).map(|&h| h != b.digest()).unwrap_or(true);
                let ld = lps.get(steps - 1).map(|&l| l != team.get()).unwrap_or(true);
                if hd || ld {
                    first = Some(steps);
                    if ld && !hd { detail.push(format!("team LP js {:?} rust {}", lps.get(steps - 1), team.get())); }
                    if let Some(js) = full.get(&steps.to_string()) { detail.extend(cmp_state(js, &full_state(&mut b))); }
                    else if hd { pending = Some((steps / 30 + 1) * 30); }
                }
            } else if pending == Some(steps) {
                pending = None;
                if let Some(js) = full.get(&steps.to_string()) { detail.push(format!("at checkpoint {}:", steps)); detail.extend(cmp_state(js, &full_state(&mut b))); }
            }
        }
        // Match._bossTick: the overtime drain on the runner clock, then the team-LP force end
        let over = ticks as f64 * b.dt / scale - after_real;
        let due = if over >= 1.0 { over.floor() * drain } else { 0.0 };
        if due > applied { let d = due - applied; applied = due; loss(d); }
        if team.get() <= 0.0 && b.shared_boss.as_ref().map(|p| p.hp() > 0.0).unwrap_or(false) { b.force_end("forced"); break; }
        if b.finished { break; }
    }
    if !b.finished { b.force_end("timeout"); }
    if first.is_none() {
        let js_reason = rec["reason"].as_str().unwrap_or("");
        if b.reason.as_deref() != Some(js_reason) { detail.push(format!("reason js {} rust {:?}", js_reason, b.reason)); first = Some(steps); }
        let d = cmp_state(&rec["end"], &full_state(&mut b));
        if !d.is_empty() { detail.push("end state:".into()); detail.extend(d); first = Some(steps); }
    }
    (steps, first, detail)
}

fn full_state(b: &mut Battle) -> Vec<Value> {
    (0..b.units.len()).map(|i| {
        let sp = b.units[i].skill.as_ref().map(|s| Value::from(s.sp)).unwrap_or(Value::Null);
        let u = &b.units[i];
        let kind = match u.kind { stronghold_rs::sim::Kind::Op => "op", stronghold_rs::sim::Kind::Token => "token", stronghold_rs::sim::Kind::Enemy => "enemy", stronghold_rs::sim::Kind::Device => "device" };
        let buffs: Vec<Value> = u.buffs.iter().map(|x| { let x = x.borrow(); serde_json::json!([x.key, x.stacks, if x.time_left.is_finite() { Value::from(x.time_left) } else { Value::Null }]) }).collect();
        let mut v = serde_json::json!([u.id, kind, u.def_id, if u.alive { 1 } else { 0 }, if u.deployed { 1 } else { 0 }, u.x, u.y, u.hp, sp, buffs]);
        if std::env::var("XDUMP").is_ok() {
            let sk = u.skill.as_ref();
            let a = v.as_array_mut().unwrap();
            a.push(serde_json::json!(u.atk_cd)); a.push(u.aswing.as_ref().map(|w| Value::from(w.at)).unwrap_or(Value::Null));
            a.push(sk.map(|s| Value::from(s.active)).unwrap_or(Value::Null)); a.push(sk.and_then(|s| s.cast.as_ref()).map(|c| Value::from(c.until)).unwrap_or(Value::Null));
            a.push(sk.map(|s| Value::from(s.charges)).unwrap_or(Value::Null));
        }
        v
    }).collect()
}
/// JSON equality with numbers compared as f64 (serde_json tells 1 from 1.0)
fn same(x: &Value, y: &Value) -> bool {
    match (x, y) {
        (Value::Number(p), Value::Number(q)) => p.as_f64() == q.as_f64(),
        (Value::Array(p), Value::Array(q)) => p.len() == q.len() && p.iter().zip(q.iter()).all(|(a, b)| same(a, b)),
        (Value::Object(p), Value::Object(q)) => p.len() == q.len() && p.iter().all(|(k, a)| q.get(k).map(|b| same(a, b)).unwrap_or(false)),
        _ => x == y,
    }
}
fn cmp_state(js: &Value, rs: &[Value]) -> Vec<String> {
    let mut out = vec![];
    let ja = js.as_array().cloned().unwrap_or_default();
    if ja.len() != rs.len() { out.push(format!("unit count js {} rust {}", ja.len(), rs.len())); }
    for (a, b) in ja.iter().zip(rs.iter()) {
        let (aa, ba) = (a.as_array().unwrap(), b.as_array().unwrap());
        let names = ["id", "kind", "defId", "alive", "deployed", "x", "y", "hp", "sp", "buffs"];
        for k in 0..names.len() {
            let (x, y) = (&aa[k], &ba[k]);
            if !same(x, y) { out.push(format!("unit {} {}: js {} rust {}", aa[0], names[k], x, y)); }
        }
        if out.len() > 8 { break; }
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data = Rc::new(SimData::load(&args[0]));
    let path = std::path::Path::new(&args[1]);
    let opt = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    let all = args.iter().any(|a| a == "--all");
    let mut files: Vec<std::path::PathBuf> = if path.is_dir() { std::fs::read_dir(path).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().map(|x| x == "jsonl").unwrap_or(false)).collect() } else { vec![path.to_path_buf()] };
    files.sort();
    if let Some(s) = opt("--seed") { files.retain(|p| p.file_stem().unwrap().to_str().unwrap() == s); }
    let max: usize = opt("--max").map(|x| x.parse().unwrap()).unwrap_or(usize::MAX);
    let only_line: Option<usize> = opt("--line").map(|x| x.parse().unwrap());
    let (mut ok, mut bad, mut n) = (0, 0, 0);
    let mut panics: std::collections::BTreeMap<String, usize> = Default::default();
    std::panic::set_hook(Box::new(|_| {}));
    'outer: for f in &files {
        for (k, line) in std::fs::read_to_string(f).unwrap().lines().enumerate() {
            if only_line.map(|l| l != k).unwrap_or(false) { continue; }
            if n >= max { break 'outer; }
            n += 1;
            let rec: Value = serde_json::from_str(line).unwrap();
            let tag = format!("{}:{} r{}", f.file_stem().unwrap().to_str().unwrap(), k, rec["r"]);
            if rec["errors"].as_u64().unwrap_or(0) > 0 { println!("{}: JS battle has {} handler errors — skipped", tag, rec["errors"]); continue; }
            if rec.get("kind").and_then(|x| x.as_str()).map(|k| k == "boss" || k == "hidden").unwrap_or(false) {
                let tag = format!("{} {} {}", tag, rec["kind"].as_str().unwrap(), rec["spec"]["bossId"].as_str().unwrap_or("?"));
                let d2 = data.clone(); let hl = rec["hashes"].as_array().unwrap().len();
                let trace = opt("--trace").map(|t| { let v: Vec<u64> = t.split('-').map(|x| x.parse().unwrap()).collect(); (v[0], v[1]) });
                let dump = opt("--dump").map(|x| x.parse().unwrap());
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_boss(d2, &rec, trace, dump)));
                match r {
                    Ok((t, None, _)) if t == hl => { ok += 1; if all { println!("{}: identical ({} ticks)", tag, t); } }
                    Ok((t, first, detail)) => { bad += 1; println!("{}: first difference at tick {:?} (ticks js {} rust {}) {}", tag, first, hl, t, detail.join(" | ")); }
                    Err(e) => {
                        bad += 1;
                        let msg = e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                        *panics.entry(msg.clone()).or_default() += 1;
                        if all { println!("{}: panicked: {}", tag, msg); }
                    }
                }
                continue;
            }
            let hashes: Vec<u64> = rec["hashes"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect();
            let cap = rec["cap"].as_u64().unwrap() as usize;
            let seed = rec["seed"].as_u64().unwrap() as u32;
            let d2 = data.clone(); let spec = rec["spec"].clone(); let full = rec["full"].clone(); let hl = hashes.len();
            let fid: Option<String> = rec["fieldId"].as_str().map(|s| s.to_string()); // a dumped live battle (SH_DUMP_BATTLES)
            let ndump: Option<usize> = opt("--dump").map(|x| x.parse().unwrap());
            let ntrace = opt("--trace").map(|t| { let v: Vec<u64> = t.split('-').map(|x| x.parse().unwrap()).collect(); (v[0], v[1]) });
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                let mut b = Battle::new(d2, &spec, seed, fid.as_deref().unwrap_or("r:ai_0"));
                if let Some((t0, t1)) = ntrace {
                    b.on("death", Rc::new(move |bt: &mut Battle, c: &mut stronghold_rs::sim::hooks::Ctx| {
                        let t = bt.tick_count + 1; if t < t0 || t > t1 { return; }
                        let id = |u: Option<usize>| u.map(|x| Value::from(bt.units[x].id)).unwrap_or(Value::Null);
                        println!("{}", serde_json::json!(["death", t, id(c.unit), c.reason.clone(), id(c.killer), c.unit.map(|u| bt.units[u].def_id.clone())]));
                    }), -100000.0, Owner::Tag("trace".into()), false);
                    b.on("damaged", Rc::new(move |bt: &mut Battle, c: &mut stronghold_rs::sim::hooks::Ctx| {
                        let t = bt.tick_count + 1; if t < t0 || t > t1 { return; }
                        let id = |u: Option<usize>| u.map(|x| Value::from(bt.units[x].id)).unwrap_or(Value::Null);
                        let typ = c.extra.get("type").cloned().unwrap_or(Value::Null);
                        let tags = c.info.as_ref().map(|d| serde_json::json!(d.borrow().tags)).unwrap_or(Value::Null);
                        println!("{}", serde_json::json!(["dmg", t, id(c.source), id(c.credit), id(c.target), c.amount, typ, tags]));
                    }), -100000.0, Owner::Tag("trace".into()), false);
                }
                let mut t = 0usize; let mut first: Option<usize> = None; let mut detail = vec![];
                while t < cap && !b.finished {
                    b.step(); t += 1;
                    if ndump == Some(t) { println!("{}", serde_json::to_string(&full_state(&mut b)).unwrap()); }
                    if first.is_none() && hashes.get(t - 1).map(|&h| h as u32 != b.digest()).unwrap_or(true) {
                        first = Some(t);
                        if let Some(js) = full.get(&t.to_string()) { detail = cmp_state(js, &full_state(&mut b)); }
                        else { detail.push(format!("(no JS checkpoint at {}; next one at {})", t, (t / 30 + 1) * 30)); }
                    }
                }
                (t, first, detail)
            }));
            match r {
                Ok((t, None, _)) if t == hl => { ok += 1; if all { println!("{}: identical ({} ticks)", tag, t); } }
                Ok((t, first, detail)) => { bad += 1; println!("{}: first difference at tick {:?} (ticks js {} rust {}) {}", tag, first, hl, t, detail.join(" | ")); }
                Err(e) => {
                    bad += 1;
                    let msg = e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                    *panics.entry(msg.clone()).or_default() += 1;
                    if all { println!("{}: panicked: {}", tag, msg); }
                }
            }
        }
    }
    for (m, c) in &panics { println!("{:4}× {}", c, m); }
    println!("{} identical, {} different", ok, bad);
}
