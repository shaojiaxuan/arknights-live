//! sh_place: 卫戍协议站位求解（AlphaArk 站位生成器 + 打分器 + 战斗模拟验证），给普通玩家用的单机小工具。
//!
//! 输入一份 JSON（地图、回合、敌人、干员和装备），按引擎的规则把这一回合的休整期局面搭出来，然后：
//!   1. 站位生成器（placement-v0.2.0.genrs，gen.rs）给出贪心布局和 K 个采样布局；
//!   2. 打分器（placement-scorer-v0.1.0.bin）给每个候选打分；
//!   3. 用复刻版的战斗模拟把候选各打 S 局（不同随机种子），按模拟成绩排序。
//! 不碰真实游戏客户端，只做计算。
//!
//! 引擎（本仓库 engine/）的其余部分保持原样；这里只用到它的数据加载、对局规则（上场、装备、盟约）、敌人波次、
//! state_of、生成器 / 打分器和教师的单场战斗评估（Teacher::eval_normal / eval_boss）。
use crate::data::Data;
use crate::game::*;
use crate::teach::{self, Plan, TeachCfg, Teacher, WaveJs};
use crate::waves::Pick;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const VERSION: &str = "act3autochess@V3_1_1";

fn usage() -> ! {
    eprintln!("用法:
  sh_place solve <输入.json> [--root <目录>] [--k 16] [--seeds 8] [--top 5] [--threads N] [--json <输出.json>]
  sh_place solve-json <输入.json|-> [--root <目录>] [--k 16] [--seeds 8] [--top 3] [--threads N]   （只输出一行 JSON，给程序调用）
  sh_place maps  [--root <目录>]
  sh_place enemies <回合> [--root <目录>]
  sh_place find <名字片段> [--root <目录>]
  sh_place example [--root <目录>] > example.json

--root：放 data/ 和 models/ 的目录，默认是程序所在目录的上一级（发布包的根目录），找不到时用当前目录。");
    std::process::exit(2)
}

fn opt(args: &[String], k: &str) -> Option<String> { args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned() }

/// the package root: --root, else the directory that holds data/ next to or above the executable, else the cwd
fn find_root(args: &[String]) -> PathBuf {
    if let Some(r) = opt(args, "--root") { return PathBuf::from(r); }
    let mut cands: Vec<PathBuf> = vec![];
    if let Ok(exe) = std::env::current_exe() {
        let mut p = exe.parent().map(|p| p.to_path_buf());
        for _ in 0..5 { if let Some(q) = p { cands.push(q.clone()); p = q.parent().map(|x| x.to_path_buf()); } }
    }
    if let Ok(c) = std::env::current_dir() { cands.push(c); }
    cands.into_iter().find(|p| p.join("data").join("tables_v3_1_1.json").exists()).unwrap_or_else(|| PathBuf::from("."))
}

/// every switch the formal test and training run with (formal_test.sh / env.sh defaults), set before anything reads them
fn set_env(root: &Path) {
    let p = |rel: &str| root.join(rel).to_string_lossy().to_string();
    let defaults: Vec<(&str, String)> = vec![
        ("ECON_VERSION", VERSION.into()),
        ("SH_DATA_DIR", p("data/remake/act3autochess-v3_1_1")),
        ("SH_TABLES", p("data/tables_v3_1_1.json")),
        ("SH_LOADOUT", p("data/loadout_v3_1_1.json")),
        ("SH_SIMDATA", p("data/simdata_v3_1_1_diy_p1.json")),
        ("SH_DIY", p("data/diy_v3_1_1.json")),
        ("ECON_DIY_POOL", p("data/diy_pool.json")),
        ("SH_ENEMY_BUFFS", "".into()),
        ("ECON_GEN_RS", p("models/placement-v0.2.0.genrs")),
        ("ECON_GEN_SCORER", p("models/placement-scorer-v0.1.0.bin")),
        ("SH_ITEM_ROW", "1".into()), ("SH_COCOON_FIX", "1".into()), ("SH_NO_AUTOSELL", "1".into()),
        ("SH_DEV_FIXES", "all".into()), ("SH_OFFER_LOCK", "1".into()), ("SH_LIVE_LAYERS", "all".into()), ("SH_REAL_FIXES", "all".into()),
        ("ECON_NO_ITEM_SELL", "1".into()), ("ECON_OFFER_WAIT", "1".into()),
        ("ECON_POTENTIAL", "1".into()), ("ECON_CULTIVATE", "6=3,*=0".into()), ("ECON_MORPHFEAT", "1".into()),
    ];
    for (k, v) in defaults { if std::env::var(k).map(|x| x.is_empty()).unwrap_or(true) { std::env::set_var(k, v); } }
}

fn load_data() -> &'static Data { load_data_mode("mode_single_20") }
fn load_data_mode(mode: &str) -> &'static Data { Box::leak(Box::new(Data::load(&crate::data::version_dir(), mode))) }

/// the game mode of an input ("mode": the live game's mode id; default 规程 20 solo) and its enemy-strength tables: the official
/// per-round buffs where AlphaArk has them (规程 20 solo, 终极模拟), else the remake's own table
fn mode_of(root: &Path, inp: &Value) -> String {
    let m = inp.get("mode").and_then(|x| x.as_str()).filter(|x| !x.is_empty()).unwrap_or("mode_single_20").to_string();
    let p = |rel: &str| root.join(rel).to_string_lossy().to_string();
    // enemy strength (2026-12-23, qx): the remake's own per-round table (config enemyScale, 12-20 values), the one arknights-live's
    // forecast uses, so the shortlist and the forecast judge the same enemies; AlphaArk's real-game buff tables only on request
    // (SH_ENEMY_BUFFS_REAL=1)
    if std::env::var("SH_ENEMY_BUFFS_FIXED").is_err() {
        let real = std::env::var("SH_ENEMY_BUFFS_REAL").map(|v| v == "1").unwrap_or(false);
        match (real, m.as_str()) {
            (true, "mode_single_20") => std::env::set_var("SH_ENEMY_BUFFS", p("data/enemy_buffs_single20.json")),
            (true, "mode_multi_abyss") => { std::env::set_var("SH_ENEMY_BUFFS", p("data/enemy_buffs_multi_abyss.json")); std::env::set_var("SH_BOSSRULES", p("data/bossrules_mode_multi_abyss.json")); }
            _ => std::env::set_var("SH_ENEMY_BUFFS", ""),
        }
    }
    m
}

/// "waveEnemies": the enemy keys of the live wave (arknights-live's waveActions ids) → the round's pick (special + normal + elite)
fn infer_enemy(d: &Data, inp: &Value, round: i64) -> Result<Option<Value>, String> {
    let ids: Vec<String> = match inp.get("waveEnemies").and_then(|x| x.as_array()) {
        Some(a) => a.iter().filter_map(|x| x.as_str().map(|s| s.to_string()).or_else(|| x.get("id").and_then(|k| k.as_str()).map(|s| s.to_string()))).collect(),
        None => return Ok(None),
    };
    if ids.is_empty() { return Ok(None); }
    let half = round <= d.file("factions").and_then(|f| f.get("generation")).and_then(|g| g.get("firstHalfMaxRound")).and_then(|x| x.as_i64()).unwrap_or(7);
    let entries = d.file("factions").and_then(|f| f.get("entries")).and_then(|x| x.as_object()).cloned().unwrap_or_default();
    let list = |e: &Value, k: &str| -> Vec<String> { e.get(k).and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string()).or_else(|| x.get("key").and_then(|k| k.as_str()).map(|s| s.to_string()))).collect()).unwrap_or_default() };
    let mut best: Option<(i32, Value)> = None;
    for e in entries.values() {
        let key = match e.get("key").and_then(|k| k.as_str()) { Some(k) => k, None => continue };
        if !ids.iter().any(|i| i == key) { continue; }
        let n = list(e, "N").into_iter().find(|k| ids.contains(k));
        let el = list(e, "E").into_iter().find(|k| ids.contains(k));
        let score = 4 + if crate::jsv::truthy(e.get("firstHalf")) == half { 2 } else { 0 } + n.is_some() as i32 + el.is_some() as i32;
        if best.as_ref().map(|b| score > b.0).unwrap_or(true) {
            let mut o = json!({ "special": key });
            if let Some(n) = n { o["normal"] = json!(n); }
            if let Some(x) = el { o["elite"] = json!(x); }
            best = Some((score, o));
        }
    }
    Ok(best.map(|b| b.1))
}

// ------------------------------------------------------------------------------------------------ name lookups

fn stage_ids(d: &Data) -> Vec<String> {
    crate::jsv::strs(d.mode.get("stages")).into_iter().filter(|id| d.rec("stages", id).map(|s| s.get("active").and_then(|a| a.as_bool()) != Some(false)).unwrap_or(false)).collect()
}
fn stage_name(d: &Data, id: &str) -> String { d.rec("stages", id).and_then(|s| s.get("name")).and_then(|x| x.as_str()).unwrap_or(id).to_string() }
/// "m09" / "09" / "9" / "act3autochess_m09" / "战场#09"
fn find_stage(d: &Data, q: &str) -> Result<String, String> {
    let q = q.trim();
    let ids = stage_ids(d);
    let num: Option<u32> = q.trim_start_matches(|c: char| !c.is_ascii_digit()).trim_end_matches(|c: char| !c.is_ascii_digit()).parse().ok();
    for id in &ids {
        if id == q || id.ends_with(&format!("_{}", q)) || stage_name(d, id) == q { return Ok(id.clone()); }
        if let (Some(n), Some(m)) = (num, id.rsplit('m').next().and_then(|x| x.parse::<u32>().ok())) { if n == m { return Ok(id.clone()); } }
    }
    Err(format!("找不到地图 {:?}，可选：{}", q, ids.iter().map(|i| format!("{}（{}）", i.trim_start_matches("act3autochess_"), stage_name(d, i))).collect::<Vec<_>>().join("、")))
}

fn enemy_name(d: &Data, key: &str) -> String { crate::waves::enemy(d, key).and_then(|e| e.get("name")).and_then(|x| x.as_str()).unwrap_or(key).to_string() }
fn find_enemy_key(d: &Data, q: &str) -> Result<String, String> {
    if crate::waves::enemy(d, q).is_some() { return Ok(q.to_string()); }
    let all = d.file("enemies").and_then(|e| e.as_object()).cloned().unwrap_or_default();
    let hits: Vec<String> = all.iter().filter(|(_, v)| v.get("name").and_then(|x| x.as_str()) == Some(q)).map(|(k, _)| k.clone()).collect();
    match hits.len() { 1 => Ok(hits[0].clone()), 0 => Err(format!("找不到敌人 {:?}", q)), _ => Err(format!("敌人名 {:?} 有多个：{}，请写 key", q, hits.join("、"))) }
}

/// the 卫戍协议 roster: base (not 升阶) visible operators, by name or chess id
fn find_chess(d: &Data, q: &str) -> Result<crate::data::CId, String> {
    if let Some(c) = d.cid(q) { return Ok(d.ch(c).base); }
    let mut hits: Vec<crate::data::CId> = vec![];
    for i in 0..d.chess.len() {
        let c = &d.chess[i];
        if c.name == q && !c.is_golden && !c.is_hidden { if !hits.contains(&c.base) { hits.push(c.base); } }
    }
    if hits.is_empty() { for i in 0..d.chess.len() { let c = &d.chess[i]; if c.name == q && !hits.contains(&c.base) { hits.push(c.base); } } }
    match hits.len() {
        1 => Ok(hits[0]),
        0 => Err(format!("找不到干员 {:?}（可以先用 sh_place find 查名字）", q)),
        _ => Err(format!("干员名 {:?} 对应多张卡：{}，请写 chess id", q, hits.iter().map(|c| d.ch(*c).id.clone()).collect::<Vec<_>>().join("、"))),
    }
}
fn find_item(d: &Data, q: &str, golden: bool) -> Result<crate::data::IId, String> {
    let base = match d.iid(q) {
        Some(i) => i,
        None => {
            let hits: Vec<crate::data::IId> = (0..d.items.len() as u16).filter(|&i| d.it(i).name == q && !d.it(i).is_golden).collect();
            match hits.len() { 0 => return Err(format!("找不到装备 {:?}", q)), 1 => hits[0], _ => return Err(format!("装备名 {:?} 有多个，请写 id", q)) }
        }
    };
    if !golden || d.it(base).is_golden { return Ok(base); }
    let gid = d.it(base).raw.get("goldenId").and_then(|x| x.as_str()).and_then(|s| d.iid(s));
    gid.ok_or_else(|| format!("装备 {:?} 没有升级版", q))
}

fn dir_cn(d: Dir) -> &'static str { match d { Dir::Up => "上", Dir::Right => "右", Dir::Down => "下", Dir::Left => "左" } }
fn dir_arrow(d: Dir) -> &'static str { match d { Dir::Up => "^", Dir::Right => ">", Dir::Down => "v", Dir::Left => "<" } }

// ------------------------------------------------------------------------------------------------ the prep

struct Built { g: Game<'static>, wave: WaveJs, boss: Option<bool>, notes: Vec<String>, names: Vec<(u32, String)>, ext: Vec<(u32, Value)>, current: bool,
    /// 休整期结束时 extra runs this round (苏苏洛 【强制休整】 used on these pieces)
    extra_fin: Vec<u32> }

fn build(d: &'static Data, inp: &Value) -> Result<Built, String> {
    let mut notes = vec![];
    let round = inp.get("round").and_then(|x| x.as_i64()).ok_or("缺少 round（回合，1–15）")?;
    if round < 1 || round > d.hidden_round().unwrap_or(d.boss_round()).max(d.boss_round()) { return Err(format!("round {} 不在 1–{} 之间", round, d.hidden_round().unwrap_or(15))); }
    let seed = inp.get("seed").and_then(|x| x.as_u64()).unwrap_or(1) as u32;
    let mut g = Game::new(d, seed);
    // no bond bans unless asked (the real match draws some; list the ones of your match in "bannedBonds")
    let mut bans: Vec<crate::data::BId> = vec![];
    for b in inp.get("bannedBonds").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
        let s = b.as_str().unwrap_or("");
        let id = d.bid(s).or_else(|| (0..d.bonds.len()).find(|&i| d.bond(i as crate::data::BId).raw.get("name").and_then(|x| x.as_str()) == Some(s)).map(|i| i as crate::data::BId));
        match id { Some(i) => bans.push(i), None => return Err(format!("找不到盟约 {:?}", s)) }
    }
    g.disabled_bonds = bans.clone();
    g.bond_choice = None;
    g.banned_chess = crate::pool::banned_chess_for_bonds(d, &bans, &g.static_inactive_bonds);
    g.pool = crate::pool::SharedPool::new(d, &g.banned_chess);
    // the map
    let stage = find_stage(d, inp.get("map").and_then(|x| x.as_str()).ok_or("缺少 map（地图，例如 \"m09\"）")?)?;
    g.stage_id = Some(stage.clone());
    g.setup.stage_id = Some(stage.clone());
    g.deploy_map = None;
    // the leaders of the boss rounds
    if let Some(b) = inp.get("boss").and_then(|x| x.as_str()) { g.boss_id = Some(b.to_string()); g.setup.boss_id = Some(b.to_string()); }
    if let Some(b) = inp.get("hiddenBoss").and_then(|x| x.as_str()) { g.setup.hidden_boss_id = Some(b.to_string()); }
    // the round's enemies: "enemy" {special, normal, elite} (names or keys); without it the seed's draw
    let boss_round = round == d.boss_round() || Some(round) == d.hidden_round();
    let inferred = if !boss_round { infer_enemy(d, inp, round)? } else { None };
    let enemy_in = inp.get("enemy").filter(|x| !x.is_null()).cloned().or(inferred);
    if let Some(e) = enemy_in.as_ref() {
        let e = &e.clone();
        if boss_round { notes.push("首领回合不用 enemy，敌人由首领决定（boss / hiddenBoss）".into()); }
        let special = e.get("special").or_else(|| if e.is_string() { Some(e) } else { None }).and_then(|x| x.as_str()).ok_or("enemy.special 缺少")?;
        let key = find_enemy_key(d, special)?;
        let half = round <= d.file("factions").and_then(|f| f.get("generation")).and_then(|g| g.get("firstHalfMaxRound")).and_then(|x| x.as_i64()).unwrap_or(7);
        let entries = d.file("factions").and_then(|f| f.get("entries")).and_then(|x| x.as_object()).cloned().unwrap_or_default();
        let ent = entries.values().find(|v| v.get("key").and_then(|k| k.as_str()) == Some(&key) && crate::jsv::truthy(v.get("firstHalf")) == half)
            .or_else(|| entries.values().find(|v| v.get("key").and_then(|k| k.as_str()) == Some(&key)))
            .ok_or_else(|| format!("{}（{}）不是这个模式里的特殊敌人，可用 sh_place enemies {} 看这一回合能出哪些", enemy_name(d, &key), key, round))?;
        if crate::jsv::truthy(ent.get("firstHalf")) != half { notes.push(format!("{} 一般出现在{}，这里照样按第 {} 回合算", enemy_name(d, &key), if half { "后半程" } else { "前半程" }, round)); }
        let list = |k: &str| -> Vec<String> { ent.get(k).and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string()).or_else(|| x.get("key").and_then(|k| k.as_str()).map(|s| s.to_string()))).collect()).unwrap_or_default() };
        let pick_of = |field: &str, k: &str| -> Result<Option<String>, String> {
            let opts = list(k);
            match e.get(field).and_then(|x| x.as_str()) {
                Some(q) => { let key = find_enemy_key(d, q)?; if !opts.contains(&key) { return Err(format!("{} 不是 {} 的{}敌人，可选：{}", q, enemy_name(d, ent["key"].as_str().unwrap()), if k == "N" { "普通" } else { "精英" }, opts.iter().map(|o| enemy_name(d, o)).collect::<Vec<_>>().join("、"))); } Ok(Some(key)) }
                None => Ok(opts.first().cloned()),
            }
        };
        let pick = Pick { round, ty: ent.get("type").and_then(|t| t.as_str()).unwrap_or("").to_string(), key: key.clone(), normal: pick_of("normal", "N")?, elite: pick_of("elite", "E")?,
            fly: ent.get("fly").and_then(|x| x.as_bool()).unwrap_or_else(|| crate::waves::is_fly_key(d, &key)), first_half: half };
        while g.setup.picks.len() <= round as usize { g.setup.picks.push(None); }
        g.setup.picks[round as usize] = Some(pick);
    } else if boss_round {
        let has = if round == d.boss_round() { inp.get("boss").is_some() } else { inp.get("hiddenBoss").is_some() };
        if !has { notes.push(format!("没写{}，首领按 seed={} 随机抽（和你这局可能不一样），可用 sh_place enemies {} 查首领 id", if round == d.boss_round() { " boss" } else { " hiddenBoss" }, seed, round)); }
    } else {
        notes.push(format!("没写 enemy，这一回合的敌人按 seed={} 随机抽（和你这局可能不一样）", seed));
    }
    // the strategy and LP
    let band = inp.get("band").and_then(|x| x.as_str()).unwrap_or(crate::env::DEFAULT_BAND).to_string();
    let band = if d.band_ids().contains(&band) { band } else {
        d.band_ids().into_iter().find(|b| d.rec("bands", b).and_then(|r| r.get("name")).and_then(|x| x.as_str()) == Some(band.as_str())).ok_or_else(|| format!("找不到策略 {:?}", band))?
    };
    let band_name = d.rec("bands", &band).and_then(|r| r.get("name")).and_then(|x| x.as_str()).unwrap_or(&band).to_string();
    if !crate::env::PORTED_BANDS.contains(&band.as_str()) && band != "band_prepfin" { notes.push(format!("策略「{}」的效果求解器没有做，按没有策略效果算", band_name)); }
    g.band_id = Some(band.clone());
    g.lp = inp.get("lp").and_then(|x| x.as_f64()).unwrap_or(d.start_lp(&band) as f64);
    // ROUND_START → PREP, as env.rs plays a round (no economy decisions)
    g.phase = Phase::RoundStart;
    g.round = round;
    g.preps_ended = round - 1;
    g.wave = None; g.boss_wave = None;
    let hidden = Some(round) == d.hidden_round() && round != d.boss_round();
    if round == d.boss_round() { let bid = g.boss_id.clone().unwrap_or_default(); g.boss_wave = Some(crate::waves::build_boss_wave(d, &g.setup, round, &bid, true)); }
    else if hidden { let bid = g.setup.hidden_boss_id.clone().unwrap_or_default(); g.boss_wave = Some(crate::waves::build_boss_wave(d, &g.setup, round, &bid, true)); }
    else { g.wave = Some(crate::waves::build_normal_wave(d, &g.setup, round)); }
    g.ps_start_round(round);
    let mut ev = crate::ev::Ev { round: Some(round), ..Default::default() };
    g.dispatch(crate::ev::Hook::RoundStart, &mut ev);
    g.recompute();
    g.phase = Phase::Prep;
    g.ready = false;
    g.begin_command_prep();
    g.check_item_merges(true);
    g.recompute();
    let mut ev = crate::ev::Ev { round: Some(round), ..Default::default() };
    g.dispatch(crate::ev::Hook::PrepStart, &mut ev);
    g.temp_layers = None;
    g.recompute();
    // clear whatever the round start gave (the shop is irrelevant; the hand should hold only the user's pieces)
    for i in 0..HAND_SIZE { if let Some(p) = g.hand[i].clone() { if p.kind == Kind::Chess { let _ = g.sell(p.uid); } } }
    if inp.get("deployCap").and_then(|x| x.as_i64()).is_some() { let c = inp["deployCap"].as_i64().unwrap(); g.deploy_cap_bonus = c - d.deploy_cap(); }
    // the operators
    let ops = inp.get("operators").and_then(|x| x.as_array()).cloned().ok_or("缺少 operators（干员列表）")?;
    let mut names: Vec<(u32, String)> = vec![];
    let mut ext: Vec<(u32, Value)> = vec![];
    let mut current_n = 0usize;
    let field_any = |g: &mut Game<'static>, uid: u32| -> Result<(), String> {
        for r in FIELD_R0..=FIELD_R1 { for c in FIELD_C0..=FIELD_C1 {
            if g.board.has((r, c)) { continue; }
            if g.move_to_board(uid, r, c, Dir::Right).is_ok() { return Ok(()); }
        } }
        Err(format!("没有空格能放下它（上场 {} / 上限 {}）", g.deploy_count(), g.deploy_cap()))
    };
    for (i, o) in ops.iter().enumerate() {
        let (q, golden, items, bench) = match o {
            Value::String(s) => (s.clone(), false, vec![], false),
            _ => (o.get("chessId").or_else(|| o.get("name")).or_else(|| o.get("id")).and_then(|x| x.as_str()).ok_or_else(|| format!("operators[{}] 缺少 name", i))?.to_string(),
                  o.get("golden").or_else(|| o.get("elite")).map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false),
                  o.get("items").and_then(|x| x.as_array()).cloned().unwrap_or_default(),
                  o.get("bench").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false)),
        };
        // an exact chess id keeps its form (升阶 or not); a name is the base card, `golden` the 升阶 one
        let want = match d.cid(&q) {
            Some(c) => c,
            None => { let base = find_chess(d, &q)?; if golden { d.ch(base).golden.ok_or_else(|| format!("{} 没有升阶版", q))? } else { base } }
        };
        let golden = d.ch(want).is_golden;
        let uid = g.acquire_chess(want, "inspect", false, true).ok_or_else(|| format!("{}：引擎不让加入（整备区满了，或是被禁用盟约的干员）", q))?;
        let label = format!("{}{}", d.ch(want).name, if golden { "(升阶)" } else { "" });
        if let Some(u) = o.get("uid") { ext.push((uid, u.clone())); }
        // the tile it stands on now ("at": [row, col] or "r,c"; rows 9–12 bottom to top, cols 2–10), "dir" UP / RIGHT / DOWN / LEFT
        let at: Option<(i32, i32)> = match o.get("at") {
            Some(Value::Array(a)) if a.len() == 2 => Some((a[0].as_i64().unwrap_or(0) as i32, a[1].as_i64().unwrap_or(0) as i32)),
            Some(Value::String(t)) => t.split_once(',').and_then(|(r, c)| Some((r.trim().parse().ok()?, c.trim().parse().ok()?))),
            _ => None,
        };
        let dir = o.get("dir").and_then(|x| x.as_str()).and_then(Dir::parse).unwrap_or(Dir::Right);
        if !bench {
            match at {
                Some((r, c)) => {
                    if g.move_to_board(uid, r, c, dir).is_ok() { current_n += 1; }
                    else { notes.push(format!("{} 的当前位置 {},{} 引擎不接受，换到了别的格子", label, r, c)); field_any(&mut g, uid).map_err(|e| format!("{}：{}", label, e))?; }
                }
                None => field_any(&mut g, uid).map_err(|e| format!("{}：{}", label, e))?,
            }
        }
        for it in items {
            let (iq, ig) = match &it { Value::String(s) => (s.clone(), false), _ => (it.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string(), it.get("golden").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false)) };
            let iid = find_item(d, &iq, ig)?;
            let iu = g.acquire_item(iid, "inspect", true, true, false, false).ok_or_else(|| format!("装备 {} 没能加入（装备栏满了？）", iq))?;
            g.equip(iu, uid).map_err(|e| format!("{} 装不到 {} 身上：{:?}", iq, label, e))?;
        }
        names.push((uid, label));
    }
    // the bond layers the match has built up so far (they change some operators' strength in battle)
    if let Some(ls) = inp.get("layers").and_then(|x| x.as_object()) {
        for (k, v) in ls {
            let b = d.bid(k).or_else(|| (0..d.bonds.len()).find(|&i| d.bond(i as crate::data::BId).raw.get("name").and_then(|x| x.as_str()) == Some(k.as_str())).map(|i| i as crate::data::BId)).ok_or_else(|| format!("找不到盟约 {:?}", k))?;
            g.set_layers(b, v.as_f64().unwrap_or(0.0));
        }
    }
    g.recompute();
    if g.deploy_count() == 0 { return Err("场上没有干员".into()); }
    // the remake's own bot layout (bot.js planLayout, as env.rs lays out every prep): the baseline the generator starts from,
    // unless the input gave the operators' current tiles (then the current layout is the baseline)
    let current = current_n > 0;
    if !current {
    let chosen: Vec<Piece> = g.board.v.iter().filter(|x| x.1.kind == Kind::Chess).map(|x| x.1.clone()).collect();
    let plan = g.plan_layout(&chosen);
    let tokens: Vec<u32> = g.board.v.iter().filter(|x| x.1.kind == Kind::Token).map(|x| x.1.uid).collect();
    for t in tokens { if let Some(i) = g.hand.iter().position(|x| x.is_none()) { let _ = g.move_to_hand(t, i); } }
    for _pass in 0..3 {
        let mut moved = false;
        for p in &chosen {
            let (k, dir) = match plan.iter().find(|x| x.0 == p.uid) { Some(x) => (x.1, x.2), None => continue };
            let loc = match g.find(p.uid) { Some(l) => l, None => continue };
            let cur_dir = g.piece(p.uid).map(|q| q.dir.unwrap_or(Dir::Right)).unwrap_or(Dir::Right);
            if loc == Loc::Board(k) && cur_dir == dir { continue; }
            if g.move_to_board(p.uid, k.0, k.1, dir).is_ok() && loc != Loc::Board(k) { moved = true; }
        }
        if !moved { break; }
    }
    }
    g.recompute();
    let gone: Vec<String> = names.iter().filter(|(u, _)| g.find(*u).is_none()).map(|x| x.1.clone()).collect();
    if !gone.is_empty() { notes.push(format!("这些卡被引擎合并或吃掉了：{}（同名卡凑够 3 张会自动升阶）", gone.join("、"))); }
    let boss = if g.wave.is_none() { Some(hidden) } else { None };
    let wave = match boss {
        Some(_) => { let bid = if hidden { g.setup.hidden_boss_id.clone() } else { g.boss_id.clone() }.unwrap_or_default(); teach::boss_wave(d, &g.setup, round, &bid) }
        None => teach::normal_wave(d, &g.setup, round),
    };
    // arknights-live's live wave: "wave" [{id, count, index}] (the server's actions this round) replaces the template drawn above
    let mut wave = wave;
    if boss.is_none() {
        if let Some(arr) = inp.get("wave").and_then(|x| x.as_array()).filter(|a| !a.is_empty()) {
            let acts: Vec<(usize, String, i64)> = arr.iter().filter_map(|a| Some((a.get("index")?.as_u64()? as usize, a.get("id")?.as_str()?.to_string(), a.get("count").and_then(|c| c.as_i64()).unwrap_or(1)))).collect();
            let (lw, missing) = teach::live_wave(d, round, &acts);
            if !missing.is_empty() { notes.push(format!("这些敌人在求解器的数据里对不上，没算进模拟：{}", missing.iter().map(|k| enemy_name(d, k)).collect::<Vec<_>>().join("、"))); }
            if lw.spawns.is_empty() { notes.push("识别到的敌人波次一个都没对上，改用模板推断的波次".into()); }
            else { wave = lw; }
        }
    }
    // the round's extra enemies: "extraEnemies" [{id, count, reward}] (the server's own list: bounties in force, 鸭爵's
    // replacements) or, without it, "bounties" [effect id] (the bounty cards held)
    g.bounties.clear();
    let extra: Vec<Value> = inp.get("extraEnemies").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    if inp.get("extraEnemies").is_some() {
        for (i, e) in extra.iter().enumerate() {
            let id = match e.get("id").and_then(|x| x.as_str()) { Some(k) => k.to_string(), None => continue };
            if crate::waves::enemy(d, &id).is_none() { notes.push(format!("追加敌人 {} 在求解器的数据里对不上，没算进模拟", id)); continue; }
            let count = e.get("count").and_then(|x| x.as_i64()).unwrap_or(1).max(1);
            let coin = e.get("reward").and_then(|x| x.as_f64()).unwrap_or(0.0).max(0.0);
            g.bounties.push(crate::game::Bounty { id: format!("extra-{}", i), card: json!({ "enemyKey": id, "count": count, "coin": coin, "payout": "kill" }), rounds_left: 1, chooser: None, econ_pick: None });
        }
    } else if let Some(ids) = inp.get("bounties").and_then(|x| x.as_array()) {
        for (i, x) in ids.iter().enumerate() {
            let eid = match x.as_str() { Some(k) => k, None => continue };
            match d.rec("effects", eid).and_then(|eff| crate::choices::bounty_of(eff, None)) {
                Some(card) => g.bounties.push(crate::game::Bounty { id: format!("bounty-{}", i), card, rounds_left: 1, chooser: None, econ_pick: None }),
                None => notes.push(format!("悬赏 {} 在求解器的数据里对不上，没算进模拟", eid)),
            }
        }
    }
    // the commands used this round: "commandUses" [{id, target}] (arknights-live's cmdUses: effect id, the target's uid).
    // A row of skill_garr_event_extra_exec (苏苏洛 【强制休整】) runs the target's 休整期结束时 traits once more at prep end.
    let mut extra_fin = vec![];
    let prepfin_band = g.band_id.as_deref().and_then(|b| d.rec("bands", b)).and_then(|r| r.get("skills")).and_then(|x| x.as_array())
        .map(|a| a.iter().any(|sk| sk.get("buffs").and_then(|x| x.as_array()).map(|bs| bs.iter().any(|b| b.get("key").and_then(|k| k.as_str()) == Some("skill_garr_event_extra_exec"))).unwrap_or(false))).unwrap_or(false);
    let mut used = false;
    for u in inp.get("commandUses").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
        let id = match u.get("id").and_then(|x| x.as_str()) { Some(k) => k, None => continue };
        let row = match g.skill_row(id) { Some(r) => r, None => continue };
        let extra = row.get("buffs").and_then(|x| x.as_array()).map(|bs| bs.iter().any(|b| b.get("key").and_then(|k| k.as_str()) == Some("skill_garr_event_extra_exec"))).unwrap_or(false);
        if !extra { continue; }
        used = true;
        let target = match u.get("target") { Some(t) if !t.is_null() => t.clone(), _ => continue };
        match ext.iter().find(|e| e.1 == target) {
            Some(e) => { extra_fin.push(e.0); notes.push(format!("{}：按你本回合对 {} 用过算，它的休整期结束时特质多触发一次", row.get("desc").and_then(|x| x.as_str()).and_then(|t| t.lines().next()).unwrap_or("强制休整"), names.iter().find(|n| n.0 == e.0).map(|n| n.1.clone()).unwrap_or_default())); }
            None => notes.push("强制休整用过了，但目标干员不在这次的棋盘和备战席里，没算".into()),
        }
    }
    if prepfin_band && !used { notes.push("本回合还没用【强制休整】，求解没算它的额外触发".into()); }
    Ok(Built { g, wave, boss, notes, names, ext, current, extra_fin })
}

fn parse_plan(v: &Value) -> Option<Plan> {
    let mut out = vec![];
    for e in v.as_array()? {
        let a = e.as_array()?;
        let u = a.first()?.as_f64()? as u32;
        let ks = a.get(1)?.as_str()?; let (r, c) = ks.split_once(',')?;
        let dd = a.get(2)?.as_str().and_then(Dir::parse)?;
        out.push((u, (r.trim().parse().ok()?, c.trim().parse().ok()?), dd));
    }
    Some(out)
}

struct Cand { plan: Plan, src: String, score: Option<f32>, rows: Vec<[f64; 5]>, v: Option<f64>, pos: f64 }

fn draw(b: &Built, plan: &Plan, labels: &[(u32, String)]) -> String {
    let d = b.g.d;
    let field = if b.boss.is_some() { "bossL" } else { "normal" };
    let dm: Vec<(Key, bool)> = crate::board::build_deploy_map(d, b.g.stage_id.as_deref(), field);
    let stage = b.g.stage_id.as_deref().and_then(|s| d.rec("stages", s));
    let rows = stage.and_then(|s| s.get("rows")).and_then(|r| r.as_array());
    let mut s = String::new();
    s.push_str("      ");
    for c in FIELD_C0..=FIELD_C1 { s.push_str(&format!("{:>3}", c)); }
    s.push('\n');
    // the game's screen has row numbers growing upwards (UP = row + 1)
    for r in (FIELD_R0..=FIELD_R1).rev() {
        s.push_str(&format!("  {:>2}  ", r));
        for c in FIELD_C0..=FIELD_C1 {
            let cell = if let Some((i, (_, _, dd))) = plan.iter().enumerate().find(|(_, x)| x.1 == (r, c)) {
                let n = labels.iter().position(|l| l.0 == plan[i].0).map(|x| x + 1).unwrap_or(0);
                format!("{}{}", n, dir_arrow(*dd))
            } else if let Some(x) = dm.iter().find(|x| x.0 == (r, c)) { if x.1 { " .".into() } else { " ^".into() } }
            else {
                let (sr, sc) = crate::board::field_tile(field, r, c);
                let gch = rows.and_then(|rs| rs.get(sr as usize)).and_then(|l| l.as_str()).and_then(|l| l.chars().nth(sc as usize)).unwrap_or(' ');
                let t = stage.and_then(|st| st.get("tiles")).and_then(|t| t.get(gch.to_string()));
                let road = t.map(|t| t.get("groundPassable").and_then(|x| x.as_bool()).unwrap_or(false)).unwrap_or(false);
                if road { " -".into() } else { "  ".into() }
            };
            s.push_str(&format!("{:>3}", cell));
        }
        s.push('\n');
    }
    s
}

struct Solved { b: Built, cands: Vec<Cand>, order: Vec<usize>, labels: Vec<(u32, String)>, st: Value, ns: usize, secs: f64, scorer_note: Option<String>, sim_note: Option<String>, base_src: &'static str }

fn read_input(args: &[String]) -> Result<Value, String> {
    let path = args.get(2).filter(|a| !a.starts_with("--")).ok_or("请给出输入文件：sh_place solve <输入.json>（solve-json 可用 - 表示从标准输入读）")?;
    let txt = if path == "-" { let mut t = String::new(); std::io::Read::read_to_string(&mut std::io::stdin(), &mut t).map_err(|e| format!("读不了标准输入：{}", e))?; t }
              else { std::fs::read_to_string(path).map_err(|e| format!("读不了 {}：{}", path, e))? };
    serde_json::from_str(txt.trim_start_matches('\u{feff}')).map_err(|e| format!("{} 不是合法的 JSON：{}", path, e))
}

fn compute(root: &Path, inp: &Value, k: usize, ns: usize, threads: usize) -> Result<Solved, String> {
    let mode = mode_of(root, inp);
    // "enemyScale": arknights-live's forecast's own enemy scale for this round (server effects or remake table), used as is
    crate::teach::set_scale_override(
        inp.get("round").and_then(|x| x.as_i64()).unwrap_or(0),
        inp.get("enemyScale").and_then(|x| x.as_object()).cloned(),
    );
    let d = load_data_mode(&mode);
    let t0 = std::time::Instant::now();
    let mut b = build(d, inp)?;
    // "unitFields": { <operator uid>: { potential, cultivate, skillIndex, moduleId, diy, standIn } } from arknights-live's forecast
    let uf = inp.get("unitFields").and_then(|x| x.as_object()).map(|m| {
        let mut out = std::collections::HashMap::new();
        for (internal, ext) in &b.ext {
            let key = match ext { Value::String(s) => s.clone(), v => v.to_string() };
            if let Some(f) = m.get(&key).and_then(|x| x.as_object()) { out.insert(*internal, f.clone()); }
        }
        out
    });
    crate::teach::set_unit_fields(uf);
    // list the battle's units in the input's operator order (arknights-live's snapshot order), like the forecast does
    crate::teach::set_input_order(Some(b.ext.iter().enumerate().map(|(i, (uid, _))| (*uid, i)).collect()));
    let round = b.g.round;
    let base_src: &'static str = if b.current { "当前站位" } else { "复刻版自带排法" };
    let gm = crate::gen::rs().ok_or("没有找到站位生成器 models/placement-v0.2.0.genrs")?;
    let st = teach::state_of(&mut b.g, &b.wave, b.boss.is_some());
    let start = crate::fachain::board_plan(&b.g);
    let seed = inp.get("seed").and_then(|x| x.as_u64()).unwrap_or(1) as u32;
    let gseed = (seed ^ 0x2545f491).wrapping_mul(2654435761) ^ (round as u32).wrapping_add(1).wrapping_mul(0x9e3779b9);
    let r = gm.respond(&json!({ "state": st.clone(), "seed": gseed, "mode": "a", "K": k, "plans": true }))?;
    let plans: Vec<Value> = r.get("plans").and_then(|p| p.as_array()).cloned().unwrap_or_default();
    // the candidates: the baseline layout first (as the generator's list has it), then greedy and the samples
    let mut cands: Vec<Cand> = vec![];
    for (i, p) in plans.iter().enumerate() {
        let plan = match parse_plan(p) { Some(x) => x, None => continue };
        if teach::gen_check(&mut b.g, p.as_array().map(|a| a.as_slice()).unwrap_or(&[])).is_some() { continue; }
        let src = if i == 0 { base_src.to_string() } else if i == 1 { "生成器贪心".to_string() } else { format!("生成器采样{}", i - 1) };
        cands.push(Cand { plan, src, score: None, rows: vec![], v: None, pos: 0.0 });
    }
    if !cands.iter().any(|c| c.src == base_src) { cands.insert(0, Cand { plan: start.clone(), src: base_src.into(), score: None, rows: vec![], v: None, pos: 0.0 }); }
    // the scorer
    let mut scorer_note = None;
    if let Some(sc) = crate::gen::scorer() {
        let pl: Vec<Vec<Value>> = cands.iter().map(|c| teach::plan_out(&c.plan).as_array().cloned().unwrap()).collect();
        match sc.heads(gm, &st, &pl) {
            Ok(h) => for (c, x) in cands.iter_mut().zip(h) {
                c.score = Some(if b.boss.is_some() { sc.objective_b(&x.1) } else { sc.objective(&x.0, teach::prep_positional_x(&b.g, &c.plan, &b.extra_fin)) });
            },
            Err(e) => scorer_note = Some(format!("打分器没能用：{}", e)),
        }
    }
    // the battles: each candidate's layout on a copy, the prep ended there, then S fights. Every (candidate, seed) fight is
    // independent and deterministic, so they run on all cores (each worker thread loads its own battle data, as serve.rs does)
    let seeds: Vec<u32> = (1..=ns as u32).map(|s| s.wrapping_mul(7919).wrapping_add(seed)).collect();
    let tc = TeachCfg::from_env();
    let mut sim_note = None;
    if ns > 0 {
        let mut prepared: Vec<Option<(crate::serve::SendGame, Plan)>> = vec![];
        for c in cands.iter() {
            let mut g = b.g.clone();
            if !teach::apply_plan(&mut g, &teach::plan_out(&c.plan), 8) { prepared.push(None); continue; }
            crate::fachain::prep_end(&mut g);
            if !b.extra_fin.is_empty() {
                for &u in &b.extra_fin { g.trigger_garrisons(u, "SERVER_PREP_FIN", None); }
                g.resolve_stash();
                g.recompute();
            }
            let plan = crate::fachain::board_plan(&g);
            prepared.push(Some((crate::serve::SendGame::of(&g), plan)));
        }
        let mut jobs: Vec<(usize, usize, crate::serve::SendGame, Plan)> = vec![];
        for (ci, p) in prepared.iter().enumerate() {
            if let Some((g, plan)) = p { for si in 0..seeds.len() { jobs.push((ci, si, crate::serve::SendGame::of(&g.0), plan.clone())); } }
        }
        jobs.reverse();
        let nj = jobs.len();
        let threads = threads.max(1).min(nj.max(1));
        let queue = std::sync::Mutex::new(jobs);
        let out: std::sync::Mutex<Vec<(usize, usize, Option<([f64; 5], f64)>)>> = std::sync::Mutex::new(Vec::with_capacity(nj));
        let boss = b.boss;
        let run = |wave: WaveJs| {
            let sim = crate::env::sim_ctx();
            loop {
                let job = queue.lock().unwrap().pop();
                let (ci, si, mut g, plan) = match job { Some(j) => j, None => break };
                let mut t = Teacher::new(tc.clone(), false);
                let e = match boss { None => Some(t.eval_normal(&mut g.0, &sim, &wave, &plan, &[seeds[si]])), Some(h) => t.eval_boss(&mut g.0, &sim, &wave, &plan, &[seeds[si]], h) };
                out.lock().unwrap().push((ci, si, e.map(|e| (e.res[0], e.pos))));
            }
        };
        if threads <= 1 { run(b.wave.clone()); }
        else {
            std::thread::scope(|sc| {
                for i in 0..threads {
                    let w = b.wave.clone();
                    let run = &run;
                    std::thread::Builder::new().name(format!("sim{}", i)).stack_size(64 << 20).spawn_scoped(sc, move || run(w)).expect("spawn");
                }
            });
        }
        let mut rows: Vec<Vec<Option<[f64; 5]>>> = vec![vec![None; seeds.len()]; cands.len()];
        let mut poss: Vec<f64> = vec![0.0; cands.len()];
        let mut missing = false;
        for (ci, si, r) in out.into_inner().unwrap() {
            match r { Some((row, pos)) => { rows[ci][si] = Some(row); poss[ci] = pos; } None => missing = true }
        }
        if missing { sim_note = Some("这个首领回合引擎没有可用的模拟".to_string()); }
        for (ci, c) in cands.iter_mut().enumerate() {
            if rows[ci].iter().any(|x| x.is_none()) { continue; }
            let rs: Vec<[f64; 5]> = rows[ci].iter().map(|x| x.unwrap()).collect();
            let pos = poss[ci];
            let v = match boss {
                None => rs.iter().fold(0.0, |a, r| a - r[0] + tc.lam * (r[2] + r[4] + pos) + 0.001 * r[3]),
                Some(_) => rs.iter().fold(0.0, |a, r| a + r[0] + if r[1] != 0.0 { 0.2 * crate::jsmath::max(0.0, 1.0 - r[2] / 900.0) } else { 0.0 }),
            } / rs.len() as f64;
            // 强制休整: the extra positional layers of the target's second run, at the same weight as the rest
            let extra_pos = if b.extra_fin.is_empty() || boss.is_some() { 0.0 } else { teach::prep_positional_x(&b.g, &c.plan, &b.extra_fin) - teach::prep_positional(&b.g, &c.plan) };
            let v = v + tc.lam * extra_pos;
            c.rows = rs; c.v = Some(v); c.pos = teach::prep_positional_x(&b.g, &c.plan, &b.extra_fin);
        }
    } else {
        // --seeds 0: no battles here (arknights-live's forecast scores every candidate); keep the layouts that apply, with
        // their positional layers (the prep's own effect, the same every fight)
        cands.retain(|c| { let mut g = b.g.clone(); c.src == base_src || teach::apply_plan(&mut g, &teach::plan_out(&c.plan), 8) });
        for c in cands.iter_mut() { c.pos = teach::prep_positional_x(&b.g, &c.plan, &b.extra_fin); }
    }
    // rank: the simulation's mean value, then the scorer's; the baseline wins a tie (no move for nothing)
    let mut order: Vec<usize> = (0..cands.len()).collect();
    order.sort_by(|&a, &bb| {
        let ka = (cands[a].v.unwrap_or(f64::NEG_INFINITY), (cands[a].src == base_src) as i32, cands[a].score.unwrap_or(f32::NEG_INFINITY));
        let kb = (cands[bb].v.unwrap_or(f64::NEG_INFINITY), (cands[bb].src == base_src) as i32, cands[bb].score.unwrap_or(f32::NEG_INFINITY));
        kb.partial_cmp(&ka).unwrap_or(std::cmp::Ordering::Equal)
    });
    // dedupe by layout (same tiles and facings, operators of one name interchangeable)
    let sig = |p: &Plan| { let mut v: Vec<String> = p.iter().map(|(u, k, dd)| format!("{}@{},{}:{}", b.names.iter().find(|n| n.0 == *u).map(|n| n.1.clone()).unwrap_or_else(|| u.to_string()), k.0, k.1, dd.as_str())).collect(); v.sort(); v.join(" ") };
    let mut seen = std::collections::HashSet::new();
    order.retain(|&i| seen.insert(sig(&cands[i].plan)));
    let labels: Vec<(u32, String)> = b.g.board.v.iter().filter(|x| x.1.kind == Kind::Chess).map(|x| (x.1.uid, b.names.iter().find(|n| n.0 == x.1.uid).map(|n| n.1.clone()).unwrap_or_else(|| d.ch(x.1.id).name.clone()))).collect();
    Ok(Solved { b, cands, order, labels, st, ns, secs: t0.elapsed().as_secs_f64(), scorer_note, sim_note, base_src })
}

/// --threads N; default as arknights-live's own battle worker pool: the cores less 2 (the game keeps them), 2 to 12
fn threads_opt(args: &[String]) -> usize {
    opt(args, "--threads").and_then(|x| x.parse::<usize>().ok()).filter(|n| *n > 0).map(|n| n.min(64))
        .unwrap_or_else(|| std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).saturating_sub(2).clamp(2, 12))
}

fn mean(rows: &[[f64; 5]], i: usize) -> f64 { if rows.is_empty() { f64::NAN } else { rows.iter().map(|r| r[i]).sum::<f64>() / rows.len() as f64 } }
fn jnum(x: f64) -> Value { if x.is_finite() { json!((x * 1000.0).round() / 1000.0) } else { Value::Null } }

fn cand_json(sv: &Solved, i: usize) -> Value {
    let (b, c) = (&sv.b, &sv.cands[i]);
    let d = b.g.d;
    let layout: Vec<Value> = c.plan.iter().map(|(u, kk, dd)| {
        let piece = b.g.board.v.iter().find(|x| x.1.uid == *u).map(|x| &x.1);
        json!({ "uid": b.ext.iter().find(|e| e.0 == *u).map(|e| e.1.clone()).unwrap_or(Value::Null), "name": sv.labels.iter().find(|l| l.0 == *u).map(|l| l.1.clone()),
                "chessId": piece.map(|p| if p.kind == Kind::Chess { d.ch(p.id).id.clone() } else { String::new() }), "row": kk.0, "col": kk.1, "dir": dd.as_str() })
    }).collect();
    let sim = if b.boss.is_none() { json!({ "lpLost": jnum(mean(&c.rows, 0)), "leaks": jnum(mean(&c.rows, 1)), "battleLayers": jnum(mean(&c.rows, 2) + mean(&c.rows, 4)), "kills": jnum(mean(&c.rows, 3)) }) }
              else { json!({ "poolShare": jnum(mean(&c.rows, 0)), "killRate": jnum(mean(&c.rows, 1)), "seconds": jnum(mean(&c.rows, 2)) }) };
    json!({ "source": c.src, "isBaseline": c.src == sv.base_src, "value": c.v.map(jnum), "scorer": c.score.map(|x| jnum(x as f64)), "positionalLayers": jnum(c.pos), "sim": sim, "layout": layout })
}

fn solved_json(sv: &Solved, top: usize) -> Value {
    let d = sv.b.g.d;
    let en = sv.st.get("wave").and_then(|w| w.get("enemies")).cloned().unwrap_or(Value::Null);
    let mut notes = sv.b.notes.clone();
    notes.extend(sv.scorer_note.iter().cloned()); notes.extend(sv.sim_note.iter().cloned());
    let base = sv.order.iter().position(|&i| sv.cands[i].src == sv.base_src);
    // the enemies the battles ran: the wave's spawns (by key, in order of first appearance), then the extra enemies
    let mut enemy_list: Vec<(String, i64, bool)> = vec![];
    for sp in &sv.b.wave.spawns {
        let k = match sp.get("enemyKey").and_then(|x| x.as_str()) { Some(k) => k.to_string(), None => continue };
        let n = sp.get("count").and_then(|x| x.as_i64()).unwrap_or(1);
        match enemy_list.iter_mut().find(|e| e.0 == k && !e.2) { Some(e) => e.1 += n, None => enemy_list.push((k, n, false)) }
    }
    for bo in &sv.b.g.bounties {
        let k = match bo.card.get("enemyKey").and_then(|x| x.as_str()) { Some(k) => k.to_string(), None => continue };
        let n = bo.card.get("count").and_then(|x| x.as_i64()).unwrap_or(1);
        match enemy_list.iter_mut().find(|e| e.0 == k && e.2) { Some(e) => e.1 += n, None => enemy_list.push((k, n, true)) }
    }
    let enemy_list: Vec<Value> = enemy_list.into_iter().map(|(k, n, extra)| json!({ "id": k, "name": enemy_name(d, &k), "count": n, "extra": extra })).collect();
    json!({ "ok": true, "enemyList": enemy_list, "map": sv.b.g.stage_id, "mapName": stage_name(d, sv.b.g.stage_id.as_deref().unwrap_or("")), "round": sv.b.g.round,
            "kind": match sv.b.boss { Some(true) => "hidden", Some(false) => "boss", None => "normal" }, "enemies": en, "notes": notes,
            "seeds": sv.ns, "candidateCount": sv.cands.len(), "seconds": jnum(sv.secs),
            "baselineRank": base.map(|x| x + 1), "baseline": base.map(|x| cand_json(sv, sv.order[x])),
            "candidates": sv.order.iter().take(top).enumerate().map(|(r, &i)| { let mut v = cand_json(sv, i); v["rank"] = json!(r + 1); v }).collect::<Vec<_>>() })
}

fn solve_json(root: &Path, args: &[String]) -> Result<(), String> {
    let out = match read_input(args).and_then(|inp| {
        let k: usize = opt(args, "--k").and_then(|x| x.parse().ok()).unwrap_or(16);
        let ns: usize = opt(args, "--seeds").and_then(|x| x.parse().ok()).unwrap_or(8);
        let top: usize = opt(args, "--top").and_then(|x| x.parse().ok()).unwrap_or(3);
        compute(root, &inp, k, ns, threads_opt(args)).map(|sv| solved_json(&sv, top))
    }) { Ok(v) => v, Err(e) => json!({ "ok": false, "error": e }) };
    println!("{}", out);
    Ok(())
}

fn solve(root: &Path, args: &[String]) -> Result<(), String> {
    let inp = read_input(args)?;
    let k: usize = opt(args, "--k").and_then(|x| x.parse().ok()).unwrap_or(16);
    let ns: usize = opt(args, "--seeds").and_then(|x| x.parse().ok()).unwrap_or(8);
    let top: usize = opt(args, "--top").and_then(|x| x.parse().ok()).unwrap_or(5);
    let sv = compute(root, &inp, k, ns, threads_opt(args))?;
    let (b, cands, order, labels) = (&sv.b, &sv.cands, &sv.order, &sv.labels);
    let d = b.g.d;
    let round = b.g.round;
    let wave_desc = {
        let en = sv.st.get("wave").and_then(|w| w.get("enemies")).and_then(|x| x.as_object()).cloned().unwrap_or_default();
        en.iter().map(|(k, v)| format!("{}×{}", enemy_name(d, k), v)).collect::<Vec<_>>().join("、")
    };
    println!("地图：{}　第 {} 回合{}　生命 {}　敌人：{}", stage_name(d, b.g.stage_id.as_deref().unwrap_or("")), round,
        match b.boss { Some(true) => "（隐藏核心）", Some(false) => "（最终突袭）", None => "" }, b.g.lp, wave_desc);
    let act: Vec<String> = b.g.bonds.iter().enumerate().filter_map(|(i, s)| s.filter(|s| s.active).map(|s| format!("{}{}", d.bond(i as crate::data::BId).raw.get("name").and_then(|x| x.as_str()).unwrap_or(&d.bond(i as crate::data::BId).id), if s.layers > 0.0 { format!("({}层)", s.layers) } else { String::new() }))).collect();
    println!("激活的盟约：{}", if act.is_empty() { "无".into() } else { act.join("、") });
    for n in &b.notes { println!("提示：{}", n); }
    if let Some(n) = &sv.scorer_note { println!("提示：{}", n); }
    if let Some(n) = &sv.sim_note { println!("提示：{}", n); }
    println!("干员编号：{}", labels.iter().enumerate().map(|(i, l)| format!("{}={}", i + 1, l.1)).collect::<Vec<_>>().join("  "));
    println!("候选 {} 个（去重后 {} 个），每个模拟 {} 局，用时 {:.1} 秒\n", cands.len(), order.len(), sv.ns, sv.secs);
    if let Some(bi) = order.iter().position(|&i| cands[i].src == sv.base_src) {
        let c = &cands[order[bi]];
        if b.boss.is_none() { println!("对照：{}排第 {} 名，平均掉血 {:.2}，综合 {:.3}\n", sv.base_src, bi + 1, mean(&c.rows, 0), c.v.unwrap_or(f64::NAN)); }
        else { println!("对照：{}排第 {} 名，首领血池打掉 {:.1}%，综合 {:.3}\n", sv.base_src, bi + 1, 100.0 * mean(&c.rows, 0), c.v.unwrap_or(f64::NAN)); }
    }
    for (rank, &i) in order.iter().take(top).enumerate() {
        let c = &cands[i];
        if b.boss.is_none() {
            println!("第 {} 名（{}）　模拟：平均掉血 {:.2}　漏怪 {:.2}　战斗加层 {:.2}　击杀 {:.1}　站位加层 {}　综合 {:.3}　打分器 {}",
                rank + 1, c.src, mean(&c.rows, 0), mean(&c.rows, 1), mean(&c.rows, 2) + mean(&c.rows, 4), mean(&c.rows, 3), c.pos, c.v.unwrap_or(f64::NAN), c.score.map(|x| format!("{:.3}", x)).unwrap_or("-".into()));
        } else {
            println!("第 {} 名（{}）　模拟：首领血池打掉 {:.1}%　击杀率 {:.0}%　用时 {:.0} 秒　综合 {:.3}　打分器 {}",
                rank + 1, c.src, 100.0 * mean(&c.rows, 0), 100.0 * mean(&c.rows, 1), mean(&c.rows, 2), c.v.unwrap_or(f64::NAN), c.score.map(|x| format!("{:.3}", x)).unwrap_or("-".into()));
        }
        print!("{}", draw(b, &c.plan, labels));
        for (u, kk, dd) in &c.plan {
            let name = labels.iter().find(|l| l.0 == *u).map(|l| l.1.clone()).unwrap_or_else(|| format!("召唤物{}", u));
            println!("    {:<12} 第{}行 第{}列 朝{}", name, kk.0, kk.1, dir_cn(*dd));
        }
        println!();
    }
    println!("图例：数字=干员编号，后面的符号是朝向（^上 >右 v下 <左）；. 地面格　^ 高台格　- 敌人走的路。行号越大越靠屏幕上方。");
    if let Some(p) = opt(args, "--json") {
        std::fs::write(&p, serde_json::to_string_pretty(&solved_json(&sv, top)).unwrap()).map_err(|e| format!("写不了 {}：{}", p, e))?;
    }
    Ok(())
}

fn list_enemies(args: &[String]) -> Result<(), String> {
    let round: i64 = args.get(2).and_then(|x| x.parse().ok()).ok_or("用法：sh_place enemies <回合>")?;
    let d = load_data();
    let half = round <= d.file("factions").and_then(|f| f.get("generation")).and_then(|g| g.get("firstHalfMaxRound")).and_then(|x| x.as_i64()).unwrap_or(7);
    let types = d.file("factions").and_then(|f| f.get("types")).cloned().unwrap_or(Value::Null);
    let entries = d.file("factions").and_then(|f| f.get("entries")).and_then(|x| x.as_object()).cloned().unwrap_or_default();
    println!("第 {} 回合（{}）可能出现的特殊敌人；solve 的 enemy.special 填名字或 key，normal / elite 不填就用第一个：", round, if half { "前半程" } else { "后半程" });
    let mut v: Vec<&Value> = entries.values().filter(|e| crate::jsv::truthy(e.get("firstHalf")) == half && e.get("key").and_then(|k| k.as_str()).map(|k| crate::waves::enemy(d, k).is_some() && !d.inactive_enemies.iter().any(|x| x == k)).unwrap_or(false)).collect();
    v.sort_by(|a, b| a["type"].as_str().cmp(&b["type"].as_str()).then(a["key"].as_str().cmp(&b["key"].as_str())));
    let names = |e: &Value, k: &str| e.get(k).and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string()).or_else(|| x.get("key").and_then(|k| k.as_str()).map(|s| s.to_string()))).map(|k| enemy_name(d, &k)).collect::<Vec<_>>().join("/")).unwrap_or_default();
    for e in v {
        let ty = e["type"].as_str().unwrap_or("");
        let tn = types.get(ty).and_then(|t| t.get("name")).and_then(|x| x.as_str()).unwrap_or(ty);
        println!("  [{}] {}（{}）　普通：{}　精英：{}", tn, enemy_name(d, e["key"].as_str().unwrap()), e["key"].as_str().unwrap(), names(e, "N"), names(e, "E"));
    }
    if round == d.boss_round() || Some(round) == d.hidden_round() {
        println!("这是首领回合，用 boss（第 {} 回合）/ hiddenBoss（第 {:?} 回合）指定首领：", d.boss_round(), d.hidden_round());
        for (id, _) in d.boss_weights(round != d.boss_round()) { println!("  {}（{}）", id, d.rec("bosses", &id).and_then(|b| b.get("name")).and_then(|x| x.as_str()).unwrap_or("")); }
    }
    Ok(())
}

fn find_names(args: &[String]) -> Result<(), String> {
    let q = args.get(2).ok_or("用法：sh_place find <名字片段>")?;
    let d = load_data();
    for i in 0..d.chess.len() {
        let c = &d.chess[i];
        if c.name.contains(q.as_str()) && !c.is_hidden { println!("干员  {}{}　{}　{}阶　{}", c.name, if c.is_golden { "(升阶)" } else { "" }, c.id, c.tier.unwrap_or(0), c.bond_names.join("/")); }
    }
    for i in 0..d.items.len() as u16 { let it = d.it(i); if it.name.contains(q.as_str()) { println!("装备  {}{}　{}", it.name, if it.is_golden { "(升级)" } else { "" }, it.id); } }
    for i in 0..d.bonds.len() { let b = d.bond(i as crate::data::BId); let n = b.raw.get("name").and_then(|x| x.as_str()).unwrap_or(""); if n.contains(q.as_str()) || b.id.contains(q.as_str()) { println!("盟约  {}　{}", n, b.id); } }
    let all = d.file("enemies").and_then(|e| e.as_object()).cloned().unwrap_or_default();
    for (k, v) in all.iter() { if v.get("name").and_then(|x| x.as_str()).map(|n| n.contains(q.as_str())).unwrap_or(false) { println!("敌人  {}　{}", v["name"].as_str().unwrap_or(""), k); } }
    Ok(())
}

pub fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 { usage(); }
    let root = find_root(&args);
    set_env(&root);
    let r = match args[1].as_str() {
        "solve" => solve(&root, &args),
        "solve-json" => solve_json(&root, &args),
        "maps" => { let d = load_data(); for id in stage_ids(d) { println!("{}　{}", id.trim_start_matches("act3autochess_"), stage_name(d, &id)); } Ok(()) }
        "enemies" => list_enemies(&args),
        "find" => find_names(&args),
        "example" => { println!("{}", include_str!("../place_example.json")); Ok(()) }
        _ => usage(),
    };
    if let Err(e) = r { eprintln!("出错：{}", e); std::process::exit(1); }
}
