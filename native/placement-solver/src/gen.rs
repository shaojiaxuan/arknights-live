//! The placement generator in process (ECON_GEN_RS=<bundle>, 2026-12-03): stronghold-rl train/gen's autoregressive
//! Transformer (rl1_final, model.Generator) decodes the layout of a prep's fielded set in the game thread instead of a
//! request to serve_gen.py over HTTP. The bundle is written by stronghold-rl train/gen/export_gen_rs.py: the weights and
//! every table serve_gen's feature construction reads (features.py / online.py, for one ECON_VERSION and SH_TABLES).
//!
//! `GenRs::respond` answers a serve_gen request {state, seed, mode, K, plans} as serve_gen.py process() does with
//! --max-batch 1:
//!   mode b          the greedy layout (per step the joint argmax over piece × tile × facing), checked by online.plan_legal,
//!                   else the built-in layout with the reason as `fallback`
//!   mode a + plans  the greedy layout and K samples (temperature 1; the uniforms of numpy default_rng(seed), inverse CDF as
//!                   serve_gen.inv_cdf), the legal ones deduplicated after the built-in layout: the battle search's candidates
//!                   (teach.rs gen_pick_or_search, ECON_GEN_SEARCH)
//! Not ported: serve_gen's v5r rating — mode b's vStart / vPick / gain come back null (real.picks' gain column), and mode a
//! without "plans" (the v5r pick) still needs a server.
//!
//! Terrain (2026-12-15, stronghold-rl train/terrain.py): a bundle with the tensor `teremb.weight` [tile-type ids, d] adds the
//! embedding of each deploy tile's type (special floor — mire, infection, speedup, duelGrass, … —, else blower airflow, else
//! road / low ground enemies do not walk on / high) to its tile token (after tile_in, as model.forward) — the generator — and of each piece's
//! cell to its token (after tok, as scorer_ref.Scorer) — the scorer. The type of a cell comes from the bundle's own table
//! (`terrain`: id names, stage names, per stage [[board index, id], …]), the stage by the state's name (an unknown stage: the
//! first row, as features.STI.get(stage, 0)). A bundle without the tensor (every export before it) runs as before. A bundle
//! with non-zero terrain weights starts with SHGENRS2 / SHSCORE2 (a binary from before refuses it rather than ignore them).
//!
//! Layer potential (2026-12-17, stronghold-rl train/gen/lpfeat.py, src/lpfeat.rs): a bundle with `lpg.weight` [dh, 2] /
//! `lpp.weight` [d, 4] and the frozen table `tab.lp` (SHGENRS3) computes per state the pair values of the position-dependent
//! 卫戍 traits (lpfeat::pair_table: lpv [P × P], lpk [P]) and per step (model.lp_step, the same sums in the same order) adds
//! lpp(each fielded unit's best value as holder / as target, the values where it stands now) to its token after piece_in and
//! lpg(g_hold, g_tgt) to the place head's sum after gg: g_hold = V[p, the operator p would reach from (tile, facing)] (the one
//! in front / behind, Σ of the 8 around), g_tgt = Σ over the placed holders whose reach covers the tile of V[h, p]. A bundle
//! without them runs as before.
//!
//! Summons (2026-12-18, stronghold-rl train/gen model.py / policy.py / online.py "the summon phase"): a bundle with
//! `sumemb.weight` [64, d] and `gate` [1, 2d] (SHGENRS4; tab.sumids, tab.tok_range) answers a state that carries "summons"
//! (teach::summon_info) with a layout that fields the summons too: every copy of a summon whose summoner the generator places is a
//! slot after the operators (`late`), off the board at the start; once no operator is selectable the summon slots are — a step
//! then has one more action, tile·4 index NT·4 = the summon stays in the 整备区 (the only one when no tile is legal), with
//! log p = log σ(−g) and log σ(g) added to the tiles' (g: the gate on [the slot's state, the global state]); a ranged summon's
//! legal tiles are the ones inside its summoner's range where the summoner stands now. The plan names a board summon by its uid
//! and a stack copy by the stack's uid (one row per copy fielded); a summon left out goes back to the 整备区
//! (teach::realize_plan). A state without "summons", or a bundle without the phase, runs as before.
//!
//! Numerics: float32 as torch on the CPU. Matrix products sum over the inner dimension in order with fused multiply-adds
//! from zero and add the bias last (an sgemm micro-kernel's order), identically on every instruction set (scalar, AVX2,
//! AVX-512, NEON) and whatever the batch, so a layout does not depend on the node; the attention softmax sums in f64 (torch's
//! masked softmax), the GELU's erf is torch's vectorised Abramowitz–Stegun 7.1.26, exp is correctly rounded but for ~1e-7.
//! Layouts still differ from torch's in near ties (float rounding of the logits): NOTES.md has the measured rate.
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

pub const T: usize = 24;
const NR: i32 = 19;
const NC: i32 = 21;
const G: usize = (NR * NC) as usize;
const GEO: usize = 7;
const K_PAD: u8 = 0;
const K_BENCH: u8 = 1;
const K_FIELD: u8 = 2;
const K_TOKEN: u8 = 3;
const C_MELEE: u8 = 0;
const C_ANY: u8 = 1;
const C_HIGH: u8 = 2;
const T_MELEE: u8 = 1;
const T_RANGED: u8 = 2;
const DIRS: [&str; 4] = ["UP", "RIGHT", "DOWN", "LEFT"];
/// model.DVEC: (dr, dc) of UP RIGHT DOWN LEFT
const DVEC: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];
const NEG: f32 = -1e9;

fn di(d: &str) -> Option<usize> { DIRS.iter().position(|x| *x == d) }

// ---------------------------------------------------------------------------------------------------------------
// weights

/// a weight matrix W[k][o] (the transpose of torch's Linear weight) in panels of 16 columns: [np][k][16], then the last
/// o mod 16 columns as [k][rem]
pub struct Packed { pub k: usize, pub o: usize, np: usize, data: Vec<f32> }
impl Packed {
    /// from W[k][o] row-major
    pub fn from_kxo(w: &[f32], k: usize, o: usize) -> Packed {
        let np = o / 16;
        let rem = o - np * 16;
        let mut data = Vec::with_capacity(k * o);
        for p in 0..np { for kk in 0..k { data.extend_from_slice(&w[kk * o + p * 16..kk * o + p * 16 + 16]); } }
        for kk in 0..k { data.extend_from_slice(&w[kk * o + np * 16..kk * o + np * 16 + rem]); }
        Packed { k, o, np, data }
    }
    /// from torch's Linear weight [o][k]
    fn from_oxk(w: &[f32], o: usize, k: usize) -> Packed {
        let mut t = vec![0f32; k * o];
        for j in 0..o { for kk in 0..k { t[kk * o + j] = w[j * k + kk]; } }
        Packed::from_kxo(&t, k, o)
    }
}
pub struct Lin { pub w: Packed, pub b: Vec<f32> }
impl Lin { fn i(&self) -> usize { self.w.k } }
struct Ln { g: Vec<f32>, b: Vec<f32> }
struct Layer { ln1: Ln, qkv: Lin, out: Lin, ln2: Ln, ff1: Lin, ff2: Lin }
struct Net {
    d: usize, heads: usize, dh: usize, fs: usize, fg: usize, fe: usize, nb: usize,
    idemb: Vec<f32>, kemb: Vec<f32>, remb: Vec<f32>, cemb: Vec<f32>, demb: Vec<f32>, clsemb: Vec<f32>, pclsemb: Vec<f32>, semb: Vec<f32>, bemb: Vec<f32>, typ: Vec<f32>,
    piece_in: (Lin, Lin), tile_in: (Lin, Lin), glob_in: (Lin, Lin), layers: Vec<Layer>, norm: Ln, piece_head: (Lin, Lin),
    pu: Lin, tv: Lin, gg: Lin, dd: Vec<f32>, fr: Lin, bh: Lin, gc: Lin, ph_ln: Ln, ph2: Lin, ph4: Lin,
    /// the terrain embedding [ids][d] (None: a bundle from before the terrain input)
    teremb: Option<Vec<f32>>,
    /// the layer-potential linears (no bias): place head 2 → dh, unit tokens 4 → d (None: a bundle without the lp input)
    lpg: Option<Packed>, lpp: Option<Packed>,
    /// the summon phase: the summon identity embedding [SUMMON_ROWS][d] and the field-or-stay gate 2d → 1 (None: a bundle without it)
    sumemb: Option<Vec<f32>>, gate: Option<Lin>,
}
/// model.SUMMON_ROWS / online.KO
const SUMMON_ROWS: usize = 64;
const KO: usize = 16;

// ---------------------------------------------------------------------------------------------------------------
// tables (export_gen_rs.py `tab`)

struct ChessRec { sid: usize, tier: Option<f64>, position: Option<String>, hitfly: bool, bonds: Vec<String>, gk: Vec<usize>, rg: Vec<(i32, i32)>, pcls: u8 }
struct TabChess { place: String, tokens: Vec<String>, owner: Vec<(i32, i32)> }
struct Tab {
    bi: HashMap<String, usize>, nbond: usize, ngk: usize, basei: HashMap<String, usize>, eki: HashMap<String, usize>, ne: usize,
    sti: HashMap<String, usize>, bosses: Vec<String>, chess: HashMap<String, ChessRec>, stages: HashMap<String, HashMap<String, Vec<(i32, i32)>>>,
    tab_chess: HashMap<String, TabChess>, tab_tokens: HashMap<String, String>, tok_inside: HashSet<String>, tok_outside: HashSet<String>, adj_token: String,
    log1p: Vec<f32>,
    /// terrain id of every board cell (G + 1: the last = off the board) per stage index (the rows of `sti`)
    terrain: Vec<Vec<u8>>,
    /// the frozen layer-potential table (`tab.lp`; None: no lp input)
    lp: Option<crate::lpfeat::LpTab>,
    /// the summon phase: token id → row of the summon embedding (online.sum_row), and each token's own range grid — its default
    /// and per summoner id (online.token_range)
    sumrow: HashMap<String, usize>, tok_range: HashMap<String, (Vec<(i32, i32)>, HashMap<String, Vec<(i32, i32)>>)>,
}

/// an export's `terrain` field (train/terrain.py export_field) → (stage names, per stage the terrain id of each board cell + an
/// off-board 0); None when the field is missing
fn terrain_field(v: &Value) -> Option<(Vec<String>, Vec<Vec<u8>>)> {
    let names = strs(v.get("stages")?);
    let cells = v.get("cells")?.as_array()?;
    let mut rows = vec![vec![0u8; G + 1]; names.len()];
    for (i, row) in rows.iter_mut().enumerate() {
        for e in cells.get(i).and_then(|x| x.as_array()).cloned().unwrap_or_default() {
            let (j, id) = (e[0].as_u64()? as usize, e[1].as_u64()? as u8);
            if j < G { row[j] = id; }
        }
    }
    Some((names, rows))
}

pub struct GenRs { net: Net, tab: Tab, pub path: String, pub version: String, isa: IsaKind }

fn pairs(v: &Value) -> Vec<(i32, i32)> {
    v.as_array().map(|a| a.iter().filter_map(|x| { let x = x.as_array()?; Some((x.first()?.as_f64()? as i32, x.get(1)?.as_f64()? as i32)) }).collect()).unwrap_or_default()
}
fn strs(v: &Value) -> Vec<String> { v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default() }

impl GenRs {
    /// read an export_gen_rs.py bundle
    pub fn load(path: &str) -> Result<GenRs, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("ECON_GEN_RS {}: {}", path, e))?;
        // SHGENRS2: the same format with trained terrain weights (so an sh_env from before the terrain input refuses it);
        // SHGENRS3: with the layer-potential input
        if bytes.len() < 16 || (&bytes[..8] != b"SHGENRS1" && &bytes[..8] != b"SHGENRS2" && &bytes[..8] != b"SHGENRS3" && &bytes[..8] != b"SHGENRS4") { return Err(format!("ECON_GEN_RS {}: not an export_gen_rs.py bundle", path)); }
        let hl = u64::from_le_bytes(bytes[8..16].try_into().unwrap()) as usize;
        let head: Value = serde_json::from_slice(&bytes[16..16 + hl]).map_err(|e| format!("ECON_GEN_RS {}: header: {}", path, e))?;
        let blob = &bytes[16 + hl..];
        let floats: Vec<f32> = blob.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
        let cfg = &head["cfg"];
        let u = |k: &str| cfg[k].as_u64().unwrap_or_else(|| panic!("ECON_GEN_RS: cfg.{}", k)) as usize;
        let (d, heads, dh, fs, fg, fe, nb, nl) = (u("d"), u("heads"), u("dh"), u("FS"), u("FG"), u("FE"), u("NB"), u("L"));
        if cfg["cond_start"].as_u64().unwrap_or(0) != 0 { return Err("ECON_GEN_RS: cond_start generators are not ported".into()); }
        let mut tens: HashMap<String, (Vec<usize>, usize)> = HashMap::new();
        for t in head["tensors"].as_array().unwrap() {
            let a = t.as_array().unwrap();
            tens.insert(a[0].as_str().unwrap().to_string(), (a[1].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).collect(), a[2].as_u64().unwrap() as usize));
        }
        let get = |name: &str, shape: &[usize]| -> Vec<f32> {
            let (s, off) = tens.get(name).unwrap_or_else(|| panic!("ECON_GEN_RS: no tensor {}", name));
            assert_eq!(s.as_slice(), shape, "ECON_GEN_RS: {} shape", name);
            let n: usize = s.iter().product();
            floats[*off..*off + n].to_vec()
        };
        let lin = |name: &str, i: usize, o: usize| Lin { w: Packed::from_oxk(&get(&format!("{}.weight", name), &[o, i]), o, i), b: get(&format!("{}.bias", name), &[o]) };
        let ln = |name: &str, n: usize| Ln { g: get(&format!("{}.weight", name), &[n]), b: get(&format!("{}.bias", name), &[n]) };
        let layers = (0..nl).map(|l| {
            let p = format!("enc.layers.{}", l);
            Layer { ln1: ln(&format!("{}.norm1", p), d), qkv: Lin { w: Packed::from_oxk(&get(&format!("{}.self_attn.in_proj_weight", p), &[3 * d, d]), 3 * d, d), b: get(&format!("{}.self_attn.in_proj_bias", p), &[3 * d]) },
                out: lin(&format!("{}.self_attn.out_proj", p), d, d), ln2: ln(&format!("{}.norm2", p), d), ff1: lin(&format!("{}.linear1", p), d, 4 * d), ff2: lin(&format!("{}.linear2", p), 4 * d, d) }
        }).collect();
        let pin = 32 + fs + 8 + 8 + 1 + 16 + 16 + 8 + GEO;
        let net = Net { d, heads, dh, fs, fg, fe, nb,
            idemb: get("idemb.weight", &[nb, 32]), kemb: get("kemb.weight", &[4, 8]), remb: get("remb.weight", &[NR as usize + 1, 16]), cemb: get("cemb.weight", &[NC as usize + 1, 16]),
            demb: get("demb.weight", &[5, 8]), clsemb: get("clsemb.weight", &[3, 8]), pclsemb: get("pclsemb.weight", &[3, 8]), semb: get("semb.weight", &[16, 16]), bemb: get("bemb.weight", &[20, 16]),
            typ: get("typ.weight", &[3, d]),
            piece_in: (lin("piece_in.0", pin, d), lin("piece_in.2", d, d)), tile_in: (lin("tile_in.0", 46, d), lin("tile_in.2", d, d)),
            glob_in: (lin("glob_in.0", fg + fe + 16 + 16 + 2, d), lin("glob_in.2", d, d)), layers, norm: ln("norm", d),
            piece_head: (lin("piece_head.0", 2 * d, d), lin("piece_head.2", d, 1)),
            pu: lin("pu", d, dh), tv: lin("tv", d, dh), gg: lin("gg", GEO + 2, dh), dd: get("dd.weight", &[4, dh]), fr: lin("fr", d, dh), bh: lin("bh", d, dh), gc: lin("gc", d, dh),
            ph_ln: ln("place_head.0", dh), ph2: lin("place_head.2", dh, dh), ph4: lin("place_head.4", dh, 1),
            teremb: tens.get("teremb.weight").map(|(s, _)| s.clone()).map(|s| { assert!(s.len() == 2 && s[1] == d, "ECON_GEN_RS: teremb.weight shape {:?}", s); get("teremb.weight", &s) }),
            lpg: if tens.contains_key("lpg.weight") { Some(Packed::from_oxk(&get("lpg.weight", &[dh, 2]), dh, 2)) } else { None },
            lpp: if tens.contains_key("lpp.weight") { Some(Packed::from_oxk(&get("lpp.weight", &[d, 4]), d, 4)) } else { None },
            sumemb: if tens.contains_key("sumemb.weight") { Some(get("sumemb.weight", &[SUMMON_ROWS, d])) } else { None },
            gate: if tens.contains_key("gate.weight") { Some(lin("gate", 2 * d, 1)) } else { None } };
        if net.sumemb.is_some() != net.gate.is_some() { return Err(format!("ECON_GEN_RS {}: sumemb.weight and gate go together", path)); }
        if net.lpg.is_some() != net.lpp.is_some() { return Err(format!("ECON_GEN_RS {}: lpg.weight and lpp.weight go together", path)); }
        let t = &head["tab"];
        let bond = strs(&t["bond"]);
        let mut chess = HashMap::new();
        for (cid, c) in t["chess"].as_object().unwrap() {
            chess.insert(cid.clone(), ChessRec { sid: c["sid"].as_u64().unwrap() as usize, tier: c["tier"].as_f64(), position: c["position"].as_str().map(|s| s.to_string()),
                hitfly: c["hitfly"].as_bool().unwrap_or(false), bonds: strs(&c["bonds"]), gk: c["gk"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).collect(),
                rg: pairs(&c["rg"]), pcls: c["pcls"].as_u64().unwrap() as u8 });
        }
        let mut stages = HashMap::new();
        for (sid, st) in t["stages"].as_object().unwrap() {
            stages.insert(sid.clone(), st.as_object().unwrap().iter().map(|(k, v)| (k.clone(), pairs(v))).collect());
        }
        let mut tab_chess = HashMap::new();
        for (cid, c) in t["tab_chess"].as_object().unwrap() {
            tab_chess.insert(cid.clone(), TabChess { place: c["place"].as_str().unwrap_or("all").to_string(), tokens: strs(&c["tokens"]), owner: pairs(&c["owner"]) });
        }
        let idx = |v: &Value| -> HashMap<String, usize> { v.as_object().unwrap().iter().map(|(k, x)| (k.clone(), x.as_u64().unwrap() as usize)).collect() };
        let stages_idx = strs(&t["stages_idx"]);
        // the terrain table in the rows of stages_idx (a stage the table lacks: no terrain)
        let terrain: Vec<Vec<u8>> = match t.get("terrain").and_then(terrain_field) {
            Some((names, rows)) => stages_idx.iter().map(|s| names.iter().position(|x| x == s).map(|i| rows[i].clone()).unwrap_or_else(|| vec![0u8; G + 1])).collect(),
            None if net.teremb.is_some() => return Err(format!("ECON_GEN_RS {}: a terrain tensor without the terrain table", path)),
            None => vec![],
        };
        if let Some(te) = &net.teremb { let n = te.len() / d; if terrain.iter().any(|r| r.iter().any(|&x| x as usize >= n)) { return Err(format!("ECON_GEN_RS {}: terrain ids past the embedding", path)); } }
        let lp = match (t.get("lp").filter(|x| x.is_object()), net.lpg.is_some()) {
            (Some(v), true) => Some(crate::lpfeat::LpTab::from_json(v).map_err(|e| format!("ECON_GEN_RS {}: {}", path, e))?),
            (None, true) => return Err(format!("ECON_GEN_RS {}: lp weights without the lp table", path)),
            _ => None,
        };
        let tab = Tab { bi: bond.iter().enumerate().map(|(i, b)| (b.clone(), i)).collect(), nbond: bond.len(), ngk: t["ngk"].as_u64().unwrap() as usize,
            basei: idx(&t["basei"]), eki: idx(&t["eki"]), ne: t["ne"].as_u64().unwrap() as usize,
            sti: stages_idx.into_iter().enumerate().map(|(i, s)| (s, i)).collect(), bosses: strs(&t["bosses"]), chess, stages, tab_chess,
            tab_tokens: t["tab_tokens"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("all").to_string())).collect(),
            tok_inside: strs(&t["tok_inside"]).into_iter().collect(), tok_outside: strs(&t["tok_outside"]).into_iter().collect(), adj_token: t["adj_token"].as_str().unwrap().to_string(),
            log1p: t["log1p"].as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap() as f32).collect()).unwrap_or_default(), terrain, lp,
            sumrow: strs(&t["sumids"]).into_iter().enumerate().filter(|(i, _)| i + 1 < SUMMON_ROWS).map(|(i, k)| (k, i + 1)).collect(),
            tok_range: t.get("tok_range").and_then(|x| x.as_object()).map(|m| m.iter().map(|(k, v)| (k.clone(), (pairs(&v["g"]),
                v["v"].as_object().map(|o| o.iter().map(|(ok, ov)| (ok.clone(), pairs(ov))).collect()).unwrap_or_default()))).collect()).unwrap_or_default() };
        if net.gate.is_some() && t.get("sumids").is_none() { return Err(format!("ECON_GEN_RS {}: the summon phase without tab.sumids", path)); }
        if net.fs != 8 + tab.nbond + tab.ngk || net.fg != 8 + 3 * tab.nbond || net.fe != tab.ne { return Err("ECON_GEN_RS: the tables do not match the weights".into()); }
        Ok(GenRs { net, tab, path: path.to_string(), version: t["version"].as_str().unwrap_or("?").to_string(), isa: IsaKind::detect() })
    }
}

impl GenRs {
    /// the matrix-product kernel this CPU runs (the numbers are the same on all of them)
    pub fn isa_name(&self) -> &'static str { match self.isa { IsaKind::Scalar => "scalar", IsaKind::Avx2 => "avx2", IsaKind::Avx512 => "avx512", IsaKind::Neon => "neon" } }
    /// the bundle has the terrain input (teremb)
    pub fn has_terrain(&self) -> bool { self.net.teremb.is_some() }
    /// the bundle has the layer-potential input (lpg / lpp and its table)
    pub fn has_lp(&self) -> bool { self.net.lpg.is_some() }
    /// the bundle has the summon phase (sumemb / gate): a state with "summons" gets a layout that fields them
    pub fn has_summon(&self) -> bool { self.net.gate.is_some() }
}

fn load_env(var: &str) -> Option<GenRs> {
    let p = std::env::var(var).ok().filter(|s| !s.is_empty())?;
    let g = GenRs::load(&p).unwrap_or_else(|e| panic!("{}", e));
    let want = crate::version::version();
    if g.version != want { panic!("{} {}: exported for {}, this run is {}", var, p, g.version, want); }
    Some(g)
}

/// ECON_GEN_RS=<bundle>: the process's generator (loaded on first use; a bad bundle stops the run)
pub fn rs() -> Option<&'static GenRs> {
    static G: std::sync::OnceLock<Option<GenRs>> = std::sync::OnceLock::new();
    G.get_or_init(|| load_env("ECON_GEN_RS")).as_ref()
}

/// ECON_GEN_RS_NORMAL=<bundle> (2026-12-13, placement plan step 2): a second generator for the normal rounds' preps (ECON_GEN_RS
/// keeps the leader rounds), so a generator trained on normal-round labels leaves the leader fights' layouts as they were.
/// Unset: ECON_GEN_RS everywhere (the earlier behaviour).
pub fn rs_normal() -> Option<&'static GenRs> {
    static G: std::sync::OnceLock<Option<GenRs>> = std::sync::OnceLock::new();
    G.get_or_init(|| load_env("ECON_GEN_RS_NORMAL")).as_ref()
}

// ---------------------------------------------------------------------------------------------------------------
// features (online.feats + features.encode_state + common.route_map, one state)

struct Feats {
    /// real slots: pieces[:T]
    sn: usize,
    sid: Vec<usize>, sf: Vec<f32>, kind: Vec<u8>, pcls: Vec<u8>, rg: Vec<Vec<(i32, i32)>>, tok: Vec<i32>, tokd: Vec<i32>, ys: Vec<i32>, ds: Vec<i32>,
    gl: Vec<f32>, ecnt: Vec<f32>, stage: usize, bossid: usize,
    tiles: Vec<i32>, tcls: Vec<u8>, route: Vec<[f32; 3]>,
    fsl: Vec<usize>, xm: Option<Vec<bool>>, prio: Vec<bool>, pinned: Vec<bool>,
    /// layer potential (a bundle with the lp table): the fielded operators' pair values lpv [P × P] (lpfeat::scaled) and holder
    /// kinds lpk [P]; empty without
    lpv: Vec<f32>, lpk: Vec<u8>,
    /// the summon phase (sm_on: the bundle has it and the state carries "summons"): the pieces in slot order (the board, the
    /// stacks' copies, the bench — online.feats' s_enc), per fielded slot late / the summoner's index in fsl (−1) / the range rule
    /// (0 none, 1 inside, 2 outside) / the summoner's range grid, per slot the summon embedding row and its plan row
    sm_on: bool, #[allow(dead_code)] pieces: Vec<Value>, late: Vec<bool>, sm_own: Vec<i32>, sm_rule: Vec<u8>, sm_grid: Vec<Vec<(i32, i32)>>, smid: Vec<usize>, rows: Vec<Row>,
}
/// online.feats' rows: how a slot enters the plan
#[derive(Clone)]
enum Row { None, Fix(Value, String, String), Op(Value), Sm(Value) }
/// one summon copy a layout may field (online.summon_copies)
struct SmCopy { uid: Value, id: String, own: Value, at: Option<String>, j: usize }

fn tile_index(k: &str) -> Option<i32> {
    let (a, b) = k.split_once(',')?;
    Some(a.trim().parse::<i32>().ok()? * NC + b.trim().parse::<i32>().ok()?)
}
fn rc_of(k: &str) -> Option<(i32, i32)> { let (a, b) = k.split_once(',')?; Some((a.trim().parse().ok()?, b.trim().parse().ok()?)) }
fn tile_key(i: i32) -> String { format!("{},{}", i.div_euclid(NC), i.rem_euclid(NC)) }
/// features.rot (= stronghold-rs rotate_offset)
fn rot(dr: i32, dc: i32, d: &str) -> (i32, i32) {
    match d { "UP" => (dc, -dr), "LEFT" => (-dr, -dc), "DOWN" => (-dc, dr), _ => (dr, dc) }
}
/// Python str() of a JSON number in an f-string (features.route_tiles' path keys)
fn py_num(v: &Value) -> String {
    match v {
        Value::Number(n) if n.is_i64() || n.is_u64() => n.to_string(),
        Value::Number(n) => { let x = n.as_f64().unwrap(); if x.fract() == 0.0 && x.abs() < 1e16 { format!("{:.1}", x) } else { format!("{}", x) } }
        other => other.to_string(),
    }
}
fn truthy(v: Option<&Value>) -> bool { crate::jsv::truthy(v) }
fn pstr<'a>(p: &'a Value, k: &str) -> Option<&'a str> { p.get(k).and_then(|x| x.as_str()) }
fn pdir(p: &Value) -> &str { match p.get("d") { Some(Value::String(s)) if !s.is_empty() => s.as_str(), _ => "RIGHT" } }
fn is_kind(p: &Value) -> bool { truthy(p.get("kind")) }
fn at_of(p: &Value) -> Option<&str> { if truthy(p.get("at")) { p.get("at").and_then(|x| x.as_str()) } else { None } }

impl Tab {
    fn rec_of<'a>(&self, p: &'a Value) -> Option<&'a Value> { p.get("rec").filter(|r| r.as_object().map(|o| !o.is_empty()).unwrap_or(false)) }
    /// online.piece_class
    fn piece_class(&self, p: &Value) -> u8 {
        match self.rec_of(p) {
            None => self.chess.get(pstr(p, "id").unwrap_or("")).map(|c| c.pcls).unwrap_or(C_ANY),
            Some(r) => {
                let pos = r.get("position").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).unwrap_or("ALL").to_uppercase();
                if pos == "MELEE" && r.get("placeOnRanged") != Some(&Value::Bool(true)) { C_MELEE } else { C_ANY }
            }
        }
    }
    /// online.range_row as offsets
    fn range_of(&self, p: &Value) -> Vec<(i32, i32)> {
        if let Some(r) = self.rec_of(p) { let g = pairs(r.get("rangeGrid").unwrap_or(&Value::Null)); if !g.is_empty() { return g; } }
        match self.chess.get(pstr(p, "id").unwrap_or("")) { Some(c) => c.rg.clone(), None => vec![(0, 0)] }
    }
    /// online.piece_place
    fn piece_place(&self, p: &Value) -> String {
        if pstr(p, "kind") == Some("token") { return self.tab_tokens.get(pstr(p, "id").unwrap_or("")).cloned().unwrap_or_else(|| "all".into()); }
        if self.rec_of(p).is_some() { return if self.piece_class(p) == C_MELEE { "melee".into() } else { "all".into() }; }
        self.tab_chess.get(pstr(p, "id").unwrap_or("")).map(|c| c.place.clone()).unwrap_or_else(|| "all".into())
    }
    /// online.owner_cells
    fn owner_cells(&self, owner_id: &str, token_id: &str, r: i32, c: i32, d: &str) -> Vec<(i32, i32)> {
        let adj = [(0, 1), (1, 0), (0, -1), (-1, 0)];
        let grid: Vec<(i32, i32)> = if token_id == self.adj_token { adj.to_vec() } else { self.tab_chess.get(owner_id).map(|x| x.owner.clone()).unwrap_or_default() };
        grid.iter().map(|&(dr, dc)| { let (a, b) = rot(dr, dc, d); (r + a, c + b) }).collect()
    }
    /// online.token_owners: (token piece index, owner piece indices, how) for the board summons with a range rule; how:
    /// 0 none, 1 one, 2 start, 3 pin (several candidates stay where they are)
    fn token_owners(&self, pieces: &[Value]) -> Vec<(usize, Vec<usize>, u8)> {
        let mut out = vec![];
        let field: Vec<usize> = (0..pieces.len()).filter(|&i| !is_kind(&pieces[i]) && at_of(&pieces[i]).is_some()).collect();
        for (ti, t) in pieces.iter().enumerate() {
            if pstr(t, "kind") != Some("token") || at_of(t).is_none() { continue; }
            let tid = pstr(t, "id").unwrap_or("");
            if !self.tok_inside.contains(tid) && !self.tok_outside.contains(tid) { continue; }
            let cands: Vec<usize> = field.iter().copied().filter(|&i| self.tab_chess.get(pstr(&pieces[i], "id").unwrap_or("")).map(|c| c.tokens.iter().any(|x| x == tid)).unwrap_or(false)).collect();
            if cands.is_empty() { out.push((ti, vec![], 0)); continue; }
            if cands.len() == 1 { out.push((ti, cands, 1)); continue; }
            let (tr, tc) = rc_of(at_of(t).unwrap()).unwrap_or((-99, -99));
            let inside = self.tok_inside.contains(tid);
            let fit: Vec<usize> = cands.iter().copied().filter(|&i| {
                let p = &pieces[i];
                let (pr, pc) = rc_of(at_of(p).unwrap()).unwrap_or((-99, -99));
                self.owner_cells(pstr(p, "id").unwrap_or(""), tid, pr, pc, pdir(p)).contains(&(tr, tc)) == inside
            }).collect();
            if fit.len() == 1 { out.push((ti, fit, 2)); } else { out.push((ti, cands, 3)); }
        }
        out
    }
    /// features.route_tiles
    fn route_tiles(&self, stage: &str, r: &Value) -> Result<Vec<(i32, i32)>, String> {
        let (s, e) = (r.get("s"), r.get("e"));
        if !truthy(s) || !truthy(e) { return Ok(vec![]); }
        let (s, e) = (s.unwrap(), e.unwrap());
        let gp = self.stages.get(stage).ok_or_else(|| format!("error KeyError('{}')", stage))?;
        let key = format!("{},{}->{},{}", py_num(&s[0]), py_num(&s[1]), py_num(&e[0]), py_num(&e[1]));
        if pstr(r, "m") != Some("FLY") { if let Some(p) = gp.get(&key) { return Ok(p.clone()); } }
        let f = |v: &Value| v.as_f64().unwrap_or(0.0);
        let (s0, s1, e0, e1) = (f(&s[0]), f(&s[1]), f(&e[0]), f(&e[1]));
        let n = (e0 - s0).abs().max((e1 - s1).abs());
        let n = if n == 0.0 { 1.0 } else { n };
        Ok((0..=(n as i64)).map(|k| { let k = k as f64; ((s0 + (e0 - s0) * k / n).round_ties_even() as i32, (s1 + (e1 - s1) * k / n).round_ties_even() as i32) }).collect())
    }

    /// online.token_range: a summon's own attack range (its summoner's variant, the elite's `_a` too; else the token's; else its tile)
    fn token_range(&self, tid: &str, owner_id: &str) -> Vec<(i32, i32)> {
        let (dflt, vars) = match self.tok_range.get(tid) { Some(x) => x, None => return vec![(0, 0)] };
        let alt = if owner_id.ends_with("_b") { format!("{}_a", &owner_id[..owner_id.len() - 2]) } else { owner_id.to_string() };
        for k in [owner_id, alt.as_str()] { if let Some(g) = vars.get(k).filter(|g| !g.is_empty()) { return g.clone(); } }
        if dflt.is_empty() { vec![(0, 0)] } else { dflt.clone() }
    }
    /// online.token_class
    fn token_class(&self, tid: &str) -> u8 { match self.tab_tokens.get(tid).map(|s| s.as_str()) { Some("melee") => C_MELEE, Some("high") => C_HIGH, _ => C_ANY } }
    /// online.summon_copies
    fn summon_copies(&self, s: &Value) -> Vec<SmCopy> {
        let dm: HashSet<&str> = s["deployMap"].as_array().map(|a| a.iter().filter_map(|e| e[0].as_str()).collect()).unwrap_or_default();
        let field: Vec<String> = s["pieces"].as_array().map(|a| a.iter().filter(|p| !is_kind(p) && at_of(p).map(|k| dm.contains(k)).unwrap_or(false)).map(uid_str).collect()).unwrap_or_default();
        let mut out = vec![];
        for m in s["summons"].as_array().cloned().unwrap_or_default() {
            if !field.contains(&m.get("own").map(vstr).unwrap_or_default()) || m.get("sim") == Some(&Value::Bool(false)) { continue; }
            let at = at_of(&m).map(|x| x.to_string());
            if let Some(a) = &at { if !dm.contains(a.as_str()) { continue; } }
            let n = m.get("n").and_then(|x| x.as_f64()).filter(|x| *x != 0.0).unwrap_or(1.0) as i64;
            for j in 0..n.max(1) as usize { out.push(SmCopy { uid: m["uid"].clone(), id: pstr(&m, "id").unwrap_or("").to_string(), own: m["own"].clone(), at: at.clone(), j }); }
        }
        out
    }

    fn feats(&self, s: &Value, sm: bool) -> Result<Feats, String> {
        let orig = s["pieces"].as_array().ok_or("error KeyError('pieces')")?;
        // the summon phase: the stacks' copies get slots of their own, right after the board pieces (the bench operators follow)
        let sm_on = sm && s.get("summons").map(|x| !x.is_null()).unwrap_or(false);
        let cps: Vec<SmCopy> = if sm_on { self.summon_copies(s) } else { vec![] };
        let enc: Vec<Value> = if sm_on {
            let mut v: Vec<Value> = orig.iter().filter(|p| at_of(p).is_some()).cloned().collect();
            for (ci, c) in cps.iter().enumerate() { if c.at.is_none() { v.push(json!({ "uid": ["stack", c.uid, c.j], "id": c.id, "kind": "token", "at": null, "_sm": ci })); } }
            v.extend(orig.iter().filter(|p| at_of(p).is_none()).cloned());
            v
        } else { orig.clone() };
        let pieces_all = &enc;
        let sn = pieces_all.len().min(T);
        let pieces = &pieces_all[..sn];
        let fs = 8 + self.nbond + self.ngk;
        let pos_i = |p: Option<&str>| -> usize { match p.filter(|s| !s.is_empty()).unwrap_or("ALL").to_uppercase().as_str() { "MELEE" => 0, "RANGED" => 1, _ => 2 } };
        // encode_state: static piece features
        let mut sid = vec![0usize; sn];
        let mut sf = vec![0f32; sn * fs];
        for (i, p) in pieces.iter().enumerate() {
            let row = &mut sf[i * fs..(i + 1) * fs];
            if is_kind(p) && pstr(p, "kind") != Some("chess") { row[0] = 1.0; continue; }
            let id = pstr(p, "id").unwrap_or("");
            let c = self.chess.get(id);
            let rec = self.rec_of(p);
            sid[i] = match c { Some(c) => c.sid, None => self.basei.get(id).copied().unwrap_or(0) };
            row[1] = p.get("e").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
            let t = p.get("t").and_then(|x| x.as_f64()).filter(|x| *x != 0.0).or_else(|| c.and_then(|c| c.tier).filter(|x| *x != 0.0)).unwrap_or(0.0);
            row[2] = (t / 6.0) as f32;
            row[3] = (p.get("it").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0) as f64 / 3.0) as f32;
            let (position, hitfly, bonds): (Option<String>, bool, Vec<String>) = match rec {
                Some(r) => (r.get("position").and_then(|x| x.as_str()).map(|s| s.to_string()), truthy(r.get("canHitFly")), strs(r.get("bonds").unwrap_or(&Value::Null))),
                None => match c { Some(c) => (c.position.clone(), c.hitfly, c.bonds.clone()), None => (None, false, vec![]) },
            };
            row[4 + pos_i(position.as_deref())] = 1.0;
            row[7] = if hitfly { 1.0 } else { 0.0 };
            for b in &bonds { if let Some(&j) = self.bi.get(b) { row[8 + j] = 1.0; } }
            if let Some(c) = c { for &j in &c.gk { row[8 + self.nbond + j] = 1.0; } }
        }
        // global
        let num = |k: &str| s.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0);
        let mut gl = vec![0f32; 8 + 3 * self.nbond];
        gl[0] = (num("round") / 15.0) as f32;
        gl[1] = if truthy(s.get("boss")) { 1.0 } else { 0.0 };
        gl[2] = (num("lp") / 30.0) as f32;
        gl[3] = (num("lvl") / 6.0) as f32;
        gl[4] = (num("cap") / 10.0) as f32;
        gl[5] = (num("actLayers") / 350.0) as f32;
        gl[6] = if truthy(s.get("hidden")) { 1.0 } else { 0.0 };
        if let Some(b) = s.get("bonds").and_then(|x| x.as_object()) {
            for (k, v) in b { if let Some(&j) = self.bi.get(k) { let j = 8 + 3 * j; let f = |i: usize| v.get(i).and_then(|x| x.as_f64()).unwrap_or(0.0); gl[j] = (f(0) / 6.0) as f32; gl[j + 1] = (f(1) / 3.0) as f32; gl[j + 2] = (f(2) / 200.0) as f32; } }
        }
        let mut ecnt = vec![0f32; self.ne];
        if let Some(en) = s["wave"].get("enemies").and_then(|x| x.as_object()) {
            for (k, n) in en { if let Some(&j) = self.eki.get(k) { ecnt[j] += n.as_f64().unwrap_or(0.0) as f32; } }
        }
        for v in ecnt.iter_mut() {
            *v = if *v >= 0.0 && v.fract() == 0.0 && (*v as usize) < self.log1p.len() { self.log1p[*v as usize] } else { (*v as f64).ln_1p() as f32 };
        }
        let stage_s = pstr(s, "stage").unwrap_or("");
        let stage = self.sti.get(stage_s).copied().unwrap_or(0);
        let bossid = pstr(s, "bossId").and_then(|b| self.bosses.iter().position(|x| x == b)).unwrap_or(0);
        // deploy map, sorted by tile
        let mut dmap: Vec<(i32, u8)> = vec![];
        for e in s["deployMap"].as_array().ok_or("error KeyError('deployMap')")? {
            let k = e[0].as_str().ok_or("error bad deployMap")?;
            dmap.push((tile_index(k).ok_or("error bad deployMap")?, if e[1].as_str() == Some("melee") { T_MELEE } else { T_RANGED }));
        }
        dmap.sort();
        let mut tpos: HashMap<i32, usize> = HashMap::new();
        for (j, (t, _)) in dmap.iter().enumerate() { tpos.insert(*t, j); }
        let mut kind = vec![K_PAD; sn];
        let mut pcls = vec![C_ANY; sn];
        let mut rg: Vec<Vec<(i32, i32)>> = vec![vec![(0, 0)]; sn];
        let (mut tok, mut tokd, mut ys, mut ds) = (vec![-1i32; sn], vec![0i32; sn], vec![-1i32; sn], vec![0i32; sn]);
        for p in &pieces_all[sn..] { if at_of(p).is_some() { return Err("board piece past slot 24".into()); } }
        let mut ssl: Vec<(usize, usize)> = vec![];   // (slot, copy index) of the summons the layout places
        let mut smid = vec![0usize; sn];
        let mut rows: Vec<Row> = vec![Row::None; sn];
        let id_of_uid = |u: &Value| -> String { let us = vstr(u); orig.iter().find(|p| uid_str(p) == us).and_then(|p| pstr(p, "id")).unwrap_or("").to_string() };
        for (i, p) in pieces.iter().enumerate() {
            let at = at_of(p);
            if is_kind(p) {
                let c = p.get("_sm").and_then(|x| x.as_u64()).map(|x| x as usize).or_else(|| { let us = uid_str(p); cps.iter().position(|c| c.at.is_some() && vstr(&c.uid) == us) });
                let tid = pstr(p, "id").unwrap_or("");
                if sm_on && pstr(p, "kind") == Some("token") { smid[i] = self.sumrow.get(tid).copied().unwrap_or(0); }
                if let Some(ci) = c {   // a summon the layout places: off the board until its step
                    kind[i] = K_TOKEN; pcls[i] = self.token_class(tid);
                    rg[i] = self.token_range(tid, &id_of_uid(&cps[ci].own));
                    ssl.push((i, ci)); rows[i] = Row::Sm(cps[ci].uid.clone());
                    continue;
                }
                kind[i] = if at.is_some() { K_TOKEN } else { K_PAD };
                if let Some(at) = at {
                    rows[i] = Row::Fix(p["uid"].clone(), at.to_string(), pdir(p).to_string());
                    if let Some(&j) = tile_index(at).and_then(|t| tpos.get(&t)) { tok[i] = j as i32; tokd[i] = di(pdir(p)).unwrap_or(1) as i32; }
                }
                continue;
            }
            let at = match at { None => { kind[i] = K_BENCH; pcls[i] = self.piece_class(p); rg[i] = self.range_of(p); continue; } Some(a) => a };
            pcls[i] = self.piece_class(p);
            rg[i] = self.range_of(p);
            let j = match tile_index(at).and_then(|t| tpos.get(&t)) { None => { kind[i] = K_TOKEN; rows[i] = Row::Fix(p["uid"].clone(), at.to_string(), pdir(p).to_string()); continue; } Some(&j) => j };
            kind[i] = K_FIELD; rows[i] = Row::Op(p["uid"].clone());
            let tc = dmap[j].1;
            let legal = match pcls[i] { C_MELEE => tc == T_MELEE, C_HIGH => tc == T_RANGED, _ => true };
            if !legal { pcls[i] = C_ANY; }
            ys[i] = j as i32;
            ds[i] = di(pdir(p)).unwrap_or(1) as i32;
        }
        let mut fsl: Vec<usize> = (0..sn).filter(|&i| kind[i] == K_FIELD).collect();
        if fsl.is_empty() { return Err("no operator on the board".into()); }
        let tiles: Vec<i32> = dmap.iter().map(|x| x.0).collect();
        let tcls: Vec<u8> = dmap.iter().map(|x| x.1).collect();
        let nt = tiles.len();
        let p_n = fsl.len();
        let u2s: HashMap<i64, usize> = pieces.iter().enumerate().filter_map(|(i, p)| p.get("uid").and_then(|u| u.as_i64()).map(|u| (u, i))).collect();
        let fq = |slot: usize| fsl.iter().position(|&x| x == slot);
        let (mut xm, mut prio, mut pinned): (Option<Vec<bool>>, Vec<bool>, Vec<bool>) = (None, vec![false; p_n], vec![false; p_n]);
        for (ti, own, how) in (if sm_on { vec![] } else { self.token_owners(pieces_all) }) {
            if own.is_empty() { continue; }
            if how == 3 {
                for o in own { if let Some(q) = pieces_all[o].get("uid").and_then(|u| u.as_i64()).and_then(|u| u2s.get(&u)).and_then(|&s| fq(s)) { pinned[q] = true; } }
                continue;
            }
            let o = &pieces_all[own[0]];
            let q = match o.get("uid").and_then(|u| u.as_i64()).and_then(|u| u2s.get(&u)).and_then(|&s| fq(s)) { Some(q) => q, None => continue };
            prio[q] = true;
            let x = xm.get_or_insert_with(|| vec![true; p_n * nt * 4]);
            let t = &pieces_all[ti];
            let (tr, tc) = rc_of(at_of(t).unwrap()).unwrap_or((-99, -99));
            let tid = pstr(t, "id").unwrap_or("");
            let inside = self.tok_inside.contains(tid);
            for j in 0..nt {
                let (r, c) = (tiles[j].div_euclid(NC), tiles[j].rem_euclid(NC));
                for d in 0..4 {
                    if self.owner_cells(pstr(o, "id").unwrap_or(""), tid, r, c, DIRS[d]).contains(&(tr, tc)) != inside { x[(q * nt + j) * 4 + d] = false; }
                }
            }
        }
        // route map → float16 (online.Batch)
        let mut m = vec![[0f32; 3]; G + 1];
        for r in s["wave"].get("routes").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
            if !truthy(Some(&r)) || r.as_object().map(|o| o.is_empty()).unwrap_or(false) { continue; }
            let tl = self.route_tiles(stage_s, &r)?;
            let l = (tl.len() as i64 - 1).max(1) as f64;
            let fly = pstr(&r, "m") == Some("FLY");
            for (k, &(a, b)) in tl.iter().enumerate() {
                if !(0..NR).contains(&a) || !(0..NC).contains(&b) { continue; }
                let i = (a * NC + b) as usize;
                if fly { m[i][2] += 1.0; } else { m[i][0] += 1.0; let v = k as f64 / l; if v > m[i][1] as f64 { m[i][1] = v as f32; } }
            }
        }
        for row in m.iter_mut() { for v in row.iter_mut() { *v = half::f16::from_f32(*v).to_f32(); } }
        // layer potential (lpfeat.state_table): the fielded pieces as layerpot.ops_from_state reads them
        let (lpv, lpk) = match &self.lp {
            None => (vec![], vec![]),
            Some(lt) => {
                let units: Vec<crate::lpfeat::LpUnit> = fsl.iter().map(|&i| {
                    let p = &pieces[i];
                    crate::lpfeat::LpUnit { form: pstr(p, "id").unwrap_or("").to_string(), t: p.get("t").and_then(|x| x.as_f64()).filter(|x| *x != 0.0),
                        items: strs(p.get("it").unwrap_or(&Value::Null)), rec_bonds: self.rec_of(p).map(|r| strs(r.get("bonds").unwrap_or(&Value::Null))) }
                }).collect();
                let round = if truthy(s.get("round")) { s["round"].as_f64().unwrap_or(1.0) as i64 } else { 1 };
                let kind = if truthy(s.get("hidden")) { "hidden" } else if truthy(s.get("boss")) { "final" } else { "normal" };
                let (v, hk) = crate::lpfeat::pair_table(lt, &units, s.get("bonds"), round, kind);
                (crate::lpfeat::scaled(&v, &hk), hk)
            }
        };
        // the summon slots follow the operators
        let (mut lpv, mut lpk) = (lpv, lpk);
        let nop = fsl.len();
        let pt = nop + ssl.len();
        let (mut late, mut sm_own, mut sm_rule, mut sm_grid) = (vec![false; pt], vec![-1i32; pt], vec![0u8; pt], vec![vec![]; pt]);
        if sm_on {
            for (k, &(_, ci)) in ssl.iter().enumerate() {
                let q = nop + k;
                let c = &cps[ci];
                late[q] = true;
                let os = c.own.as_i64().and_then(|u| u2s.get(&u)).and_then(|&sl| fsl[..nop].iter().position(|&x| x == sl)).ok_or("error summoner without a slot")?;
                sm_own[q] = os as i32;
                sm_rule[q] = if self.tok_inside.contains(&c.id) { 1 } else if self.tok_outside.contains(&c.id) { 2 } else { 0 };
                if sm_rule[q] != 0 {
                    let mut g: Vec<(i32, i32)> = if c.id == self.adj_token { vec![(0, 1), (1, 0), (0, -1), (-1, 0)] } else { self.tab_chess.get(&id_of_uid(&c.own)).map(|x| x.owner.clone()).unwrap_or_default() };
                    g.truncate(KO);
                    sm_grid[q] = g;
                }
            }
            fsl.extend(ssl.iter().map(|x| x.0));
            prio = vec![false; pt]; pinned = vec![false; pt];
            if !lpk.is_empty() {   // the pair table of the operators; a summon holds and receives nothing
                let mut v2 = vec![0f32; pt * pt];
                for h in 0..nop { for w in 0..nop { v2[h * pt + w] = lpv[h * nop + w]; } }
                lpv = v2; lpk.resize(pt, 0);
            }
        }
        Ok(Feats { sn, sid, sf, kind, pcls, rg, tok, tokd, ys, ds, gl, ecnt, stage, bossid, tiles, tcls, route: m, fsl, xm, prio, pinned, lpv, lpk,
            sm_on, pieces: enc.clone(), late, sm_own, sm_rule, sm_grid, smid, rows })
    }
}

// ---------------------------------------------------------------------------------------------------------------
// numerics

#[derive(Clone, Copy, Debug, PartialEq)]
enum IsaKind { Scalar, #[allow(dead_code)] Avx2, #[allow(dead_code)] Avx512, #[allow(dead_code)] Neon }
impl IsaKind {
    fn detect() -> IsaKind {
        match std::env::var("SH_GEN_ISA").ok().as_deref() { Some("scalar") => return IsaKind::Scalar, Some("avx2") => return IsaKind::Avx2, _ => {} }
        #[cfg(target_arch = "x86_64")]
        {
            if is_x86_feature_detected!("avx512f") && is_x86_feature_detected!("fma") && is_x86_feature_detected!("avx2") { return IsaKind::Avx512; }
            if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") { return IsaKind::Avx2; }
        }
        #[cfg(target_arch = "aarch64")]
        { return IsaKind::Neon; }
        #[allow(unreachable_code)]
        IsaKind::Scalar
    }
}

trait Isa {
    unsafe fn gemm(x: &[f32], rows: usize, w: &Packed, bias: Option<&[f32]>, y: &mut [f32]);
    /// v ← gelu(v)
    #[inline(always)]
    unsafe fn gelu(v: &mut [f32]) { for x in v.iter_mut() { *x = gelu(*x); } }
    /// v ← expf(v − m)
    #[inline(always)]
    unsafe fn exps(v: &mut [f32], m: f32) { for x in v.iter_mut() { *x = expf(*x - m); } }
}
struct Scalar;
impl Isa for Scalar { #[inline(always)] unsafe fn gemm(x: &[f32], rows: usize, w: &Packed, bias: Option<&[f32]>, y: &mut [f32]) { gemm_scalar(x, rows, w, bias, y) } }

/// the panels' columns of one row block, scalar: acc_j = Σ_k x_k · w_kj (fused, k ascending, from 0), then + bias_j
#[inline(always)]
fn gemm_scalar(x: &[f32], rows: usize, w: &Packed, bias: Option<&[f32]>, y: &mut [f32]) {
    let (k, o) = (w.k, w.o);
    for p in 0..w.np {
        let wp = &w.data[p * k * 16..(p + 1) * k * 16];
        for r in 0..rows {
            let xr = &x[r * k..r * k + k];
            let mut acc = [0f32; 16];
            for kk in 0..k { let xv = xr[kk]; let wr = &wp[kk * 16..kk * 16 + 16]; for j in 0..16 { acc[j] = xv.mul_add(wr[j], acc[j]); } }
            let yr = &mut y[r * o + p * 16..r * o + p * 16 + 16];
            match bias { Some(b) => for j in 0..16 { yr[j] = acc[j] + b[p * 16 + j]; }, None => yr.copy_from_slice(&acc) }
        }
    }
    gemm_rem(x, rows, w, bias, y);
}
/// the last o mod 16 columns (four rows at a time: independent chains)
#[inline(always)]
fn gemm_rem(x: &[f32], rows: usize, w: &Packed, bias: Option<&[f32]>, y: &mut [f32]) {
    let (k, o, c0) = (w.k, w.o, w.np * 16);
    let rem = o - c0;
    if rem == 0 { return; }
    let wr = &w.data[c0 * k..];
    for j in 0..rem {
        let mut r = 0;
        while r + 4 <= rows {
            let (mut a0, mut a1, mut a2, mut a3) = (0f32, 0f32, 0f32, 0f32);
            for kk in 0..k {
                let wv = wr[kk * rem + j];
                a0 = x[r * k + kk].mul_add(wv, a0); a1 = x[(r + 1) * k + kk].mul_add(wv, a1); a2 = x[(r + 2) * k + kk].mul_add(wv, a2); a3 = x[(r + 3) * k + kk].mul_add(wv, a3);
            }
            for (q, a) in [a0, a1, a2, a3].into_iter().enumerate() { y[(r + q) * o + c0 + j] = match bias { Some(b) => a + b[c0 + j], None => a }; }
            r += 4;
        }
        while r < rows {
            let mut a = 0f32;
            for kk in 0..k { a = x[r * k + kk].mul_add(wr[kk * rem + j], a); }
            y[r * o + c0 + j] = match bias { Some(b) => a + b[c0 + j], None => a };
            r += 1;
        }
    }
}

#[cfg(target_arch = "x86_64")]
mod x86 {
    use super::{gemm_rem, Packed};
    use std::arch::x86_64::*;
    /// R rows × the 16 columns of one panel (2R ymm accumulators); bias added after the sum
    macro_rules! blk2 { ($R:literal, $xp:expr, $wp:expr, $k:expr, $r:expr, $yp:expr, $o:expr, $p:expr, $bias:expr) => {{
        let mut a = [_mm256_setzero_ps(); 2 * $R];
        let x0 = $xp.add($r * $k);
        for kk in 0..$k {
            let w0 = _mm256_loadu_ps($wp.add(kk * 16));
            let w1 = _mm256_loadu_ps($wp.add(kk * 16 + 8));
            for q in 0..$R { let v = _mm256_set1_ps(*x0.add(q * $k + kk)); a[2 * q] = _mm256_fmadd_ps(v, w0, a[2 * q]); a[2 * q + 1] = _mm256_fmadd_ps(v, w1, a[2 * q + 1]); }
        }
        for q in 0..$R {
            let (mut v0, mut v1) = (a[2 * q], a[2 * q + 1]);
            if let Some(b) = $bias { v0 = _mm256_add_ps(v0, _mm256_loadu_ps(b.as_ptr().add($p * 16))); v1 = _mm256_add_ps(v1, _mm256_loadu_ps(b.as_ptr().add($p * 16 + 8))); }
            let yq = $yp.add(($r + q) * $o + $p * 16);
            _mm256_storeu_ps(yq, v0); _mm256_storeu_ps(yq.add(8), v1);
        }
    }}; }
    /// blocks of 6 rows, then 4, 2, 1 for the rest
    #[target_feature(enable = "avx2,fma")]
    #[inline]
    pub unsafe fn gemm_avx2(x: &[f32], rows: usize, w: &Packed, bias: Option<&[f32]>, y: &mut [f32]) {
        let (k, o) = (w.k, w.o);
        assert!(x.len() >= rows * k && y.len() >= rows * o);
        let (xp, yp) = (x.as_ptr(), y.as_mut_ptr());
        for p in 0..w.np {
            let wp = w.data.as_ptr().add(p * k * 16);
            let mut r = 0;
            while r + 6 <= rows { blk2!(6, xp, wp, k, r, yp, o, p, bias); r += 6; }
            if r + 4 <= rows { blk2!(4, xp, wp, k, r, yp, o, p, bias); r += 4; }
            if r + 2 <= rows { blk2!(2, xp, wp, k, r, yp, o, p, bias); r += 2; }
            if r < rows { blk2!(1, xp, wp, k, r, yp, o, p, bias); }
        }
        gemm_rem(x, rows, w, bias, y);
    }
    /// R rows × two panels (32 columns, 2R zmm accumulators)
    macro_rules! blk512x2 { ($R:literal, $xp:expr, $wa:expr, $wb:expr, $k:expr, $r:expr, $yp:expr, $o:expr, $p:expr, $bias:expr) => {{
        let mut a = [_mm512_setzero_ps(); 2 * $R];
        let x0 = $xp.add($r * $k);
        for kk in 0..$k {
            let w0 = _mm512_loadu_ps($wa.add(kk * 16));
            let w1 = _mm512_loadu_ps($wb.add(kk * 16));
            for q in 0..$R { let v = _mm512_set1_ps(*x0.add(q * $k + kk)); a[2 * q] = _mm512_fmadd_ps(v, w0, a[2 * q]); a[2 * q + 1] = _mm512_fmadd_ps(v, w1, a[2 * q + 1]); }
        }
        for q in 0..$R {
            let (mut v0, mut v1) = (a[2 * q], a[2 * q + 1]);
            if let Some(b) = $bias { v0 = _mm512_add_ps(v0, _mm512_loadu_ps(b.as_ptr().add($p * 16))); v1 = _mm512_add_ps(v1, _mm512_loadu_ps(b.as_ptr().add($p * 16 + 16))); }
            let yq = $yp.add(($r + q) * $o + $p * 16);
            _mm512_storeu_ps(yq, v0); _mm512_storeu_ps(yq.add(16), v1);
        }
    }}; }
    /// R rows × one panel (R zmm accumulators)
    macro_rules! blk512 { ($R:literal, $xp:expr, $wa:expr, $k:expr, $r:expr, $yp:expr, $o:expr, $p:expr, $bias:expr) => {{
        let mut a = [_mm512_setzero_ps(); $R];
        let x0 = $xp.add($r * $k);
        for kk in 0..$k { let w0 = _mm512_loadu_ps($wa.add(kk * 16)); for q in 0..$R { a[q] = _mm512_fmadd_ps(_mm512_set1_ps(*x0.add(q * $k + kk)), w0, a[q]); } }
        for q in 0..$R {
            let mut v0 = a[q];
            if let Some(b) = $bias { v0 = _mm512_add_ps(v0, _mm512_loadu_ps(b.as_ptr().add($p * 16))); }
            _mm512_storeu_ps($yp.add(($r + q) * $o + $p * 16), v0);
        }
    }}; }
    /// pairs of panels in blocks of 6 rows (then 4, 2, 1), then a last single panel the same way
    #[target_feature(enable = "avx512f,avx2,fma")]
    #[inline]
    pub unsafe fn gemm_avx512(x: &[f32], rows: usize, w: &Packed, bias: Option<&[f32]>, y: &mut [f32]) {
        let (k, o) = (w.k, w.o);
        assert!(x.len() >= rows * k && y.len() >= rows * o);
        let (xp, yp) = (x.as_ptr(), y.as_mut_ptr());
        let mut p = 0;
        while p + 2 <= w.np {
            let (wa, wb) = (w.data.as_ptr().add(p * k * 16), w.data.as_ptr().add((p + 1) * k * 16));
            let mut r = 0;
            while r + 6 <= rows { blk512x2!(6, xp, wa, wb, k, r, yp, o, p, bias); r += 6; }
            if r + 4 <= rows { blk512x2!(4, xp, wa, wb, k, r, yp, o, p, bias); r += 4; }
            if r + 2 <= rows { blk512x2!(2, xp, wa, wb, k, r, yp, o, p, bias); r += 2; }
            if r < rows { blk512x2!(1, xp, wa, wb, k, r, yp, o, p, bias); }
            p += 2;
        }
        if p < w.np {
            let wa = w.data.as_ptr().add(p * k * 16);
            let mut r = 0;
            while r + 6 <= rows { blk512!(6, xp, wa, k, r, yp, o, p, bias); r += 6; }
            if r + 4 <= rows { blk512!(4, xp, wa, k, r, yp, o, p, bias); r += 4; }
            if r + 2 <= rows { blk512!(2, xp, wa, k, r, yp, o, p, bias); r += 2; }
            if r < rows { blk512!(1, xp, wa, k, r, yp, o, p, bias); }
        }
        gemm_rem(x, rows, w, bias, y);
    }

    /// super::expf on 4 lanes: the same IEEE operations in the same order (no contraction), so the same bits
    #[inline(always)]
    unsafe fn expf4(x: __m128) -> __m128 {
        const LOG2E: f64 = std::f64::consts::LOG2_E;
        const LN2_HI: f64 = 6.93147180369123816490e-01;
        const LN2_LO: f64 = 1.90821492927058770002e-10;
        const MAGIC: f64 = 6755399441055744.0;
        let xd = _mm256_cvtps_pd(x);
        let xd = _mm256_blendv_pd(xd, _mm256_set1_pd(-200.0), _mm256_cmp_pd::<_CMP_LT_OQ>(xd, _mm256_set1_pd(-200.0)));
        let xd = _mm256_blendv_pd(xd, _mm256_set1_pd(100.0), _mm256_cmp_pd::<_CMP_GT_OQ>(xd, _mm256_set1_pd(100.0)));
        let t = _mm256_add_pd(_mm256_mul_pd(xd, _mm256_set1_pd(LOG2E)), _mm256_set1_pd(MAGIC));
        let n = _mm256_sub_pd(t, _mm256_set1_pd(MAGIC));
        let ni = _mm256_sub_epi64(_mm256_castpd_si256(t), _mm256_set1_epi64x(MAGIC.to_bits() as i64));
        let r = _mm256_sub_pd(_mm256_sub_pd(xd, _mm256_mul_pd(n, _mm256_set1_pd(LN2_HI))), _mm256_mul_pd(n, _mm256_set1_pd(LN2_LO)));
        let c = |v: f64| _mm256_set1_pd(v);
        let h = |a: __m256d, k: f64| _mm256_add_pd(c(k), _mm256_mul_pd(r, a));
        let p = _mm256_add_pd(c(1.0 / 3628800.0), _mm256_mul_pd(r, c(1.0 / 39916800.0)));
        let p = h(p, 1.0 / 362880.0);
        let p = h(p, 1.0 / 40320.0);
        let p = h(p, 1.0 / 5040.0);
        let p = h(p, 1.0 / 720.0);
        let p = h(p, 1.0 / 120.0);
        let p = h(p, 1.0 / 24.0);
        let p = h(p, 1.0 / 6.0);
        let p = h(p, 0.5);
        let p = h(p, 1.0);
        let p = h(p, 1.0);
        let scale = _mm256_slli_epi64::<52>(_mm256_add_epi64(ni, _mm256_set1_epi64x(1023)));
        _mm256_cvtpd_ps(_mm256_mul_pd(p, _mm256_castsi256_pd(scale)))
    }
    /// super::gelu on 8 lanes, operation for operation
    #[inline(always)]
    unsafe fn gelu8(v: __m256) -> __m256 {
        let sign = _mm256_set1_ps(-0.0);
        let x = _mm256_mul_ps(v, _mm256_set1_ps(std::f32::consts::FRAC_1_SQRT_2));
        let one = _mm256_set1_ps(1.0);
        let t = _mm256_div_ps(one, _mm256_fmadd_ps(_mm256_set1_ps(0.3275911), _mm256_andnot_ps(sign, x), one));
        let r = _mm256_fmadd_ps(_mm256_set1_ps(1.061405429), t, _mm256_set1_ps(-1.453152027));
        let r = _mm256_fmadd_ps(r, t, _mm256_set1_ps(1.421413741));
        let r = _mm256_fmadd_ps(r, t, _mm256_set1_ps(-0.284496736));
        let r = _mm256_fmadd_ps(r, t, _mm256_set1_ps(0.254829592));
        let nx2 = _mm256_xor_ps(_mm256_mul_ps(x, x), sign);
        let e = _mm256_set_m128(expf4(_mm256_extractf128_ps::<1>(nx2)), expf4(_mm256_castps256_ps128(nx2)));
        let y = _mm256_fmadd_ps(_mm256_mul_ps(_mm256_xor_ps(e, sign), t), r, one);
        let erf = _mm256_xor_ps(y, _mm256_and_ps(x, sign));
        _mm256_mul_ps(_mm256_mul_ps(v, _mm256_set1_ps(0.5)), _mm256_add_ps(one, erf))
    }
    #[target_feature(enable = "avx2,fma")]
    #[inline]
    pub unsafe fn gelu_avx2(v: &mut [f32]) {
        let n8 = v.len() / 8 * 8;
        let p = v.as_mut_ptr();
        let mut i = 0;
        while i < n8 { _mm256_storeu_ps(p.add(i), gelu8(_mm256_loadu_ps(p.add(i)))); i += 8; }
        for x in v[n8..].iter_mut() { *x = super::gelu(*x); }
    }
    #[target_feature(enable = "avx2,fma")]
    #[inline]
    pub unsafe fn exps_avx2(v: &mut [f32], m: f32) {
        let n4 = v.len() / 4 * 4;
        let p = v.as_mut_ptr();
        let mm = _mm_set1_ps(m);
        let mut i = 0;
        while i < n4 { _mm_storeu_ps(p.add(i), expf4(_mm_sub_ps(_mm_loadu_ps(p.add(i)), mm))); i += 4; }
        for x in v[n4..].iter_mut() { *x = super::expf(*x - m); }
    }
}
#[cfg(target_arch = "x86_64")]
struct Avx2;
#[cfg(target_arch = "x86_64")]
impl Isa for Avx2 {
    #[inline(always)] unsafe fn gemm(x: &[f32], rows: usize, w: &Packed, bias: Option<&[f32]>, y: &mut [f32]) { x86::gemm_avx2(x, rows, w, bias, y) }
    #[inline(always)] unsafe fn gelu(v: &mut [f32]) { x86::gelu_avx2(v) }
    #[inline(always)] unsafe fn exps(v: &mut [f32], m: f32) { x86::exps_avx2(v, m) }
}
#[cfg(target_arch = "x86_64")]
struct Avx512;
#[cfg(target_arch = "x86_64")]
impl Isa for Avx512 {
    #[inline(always)] unsafe fn gemm(x: &[f32], rows: usize, w: &Packed, bias: Option<&[f32]>, y: &mut [f32]) { x86::gemm_avx512(x, rows, w, bias, y) }
    #[inline(always)] unsafe fn gelu(v: &mut [f32]) { x86::gelu_avx2(v) }
    #[inline(always)] unsafe fn exps(v: &mut [f32], m: f32) { x86::exps_avx2(v, m) }
}

/// NEON: R rows × the 16 columns of one panel (4R q-register accumulators)
#[cfg(target_arch = "aarch64")]
macro_rules! neon_blk { ($R:literal, $xp:expr, $wp:expr, $k:expr, $r:expr, $yp:expr, $o:expr, $p:expr, $bias:expr) => {{
    use std::arch::aarch64::*;
    let mut a = [vdupq_n_f32(0.0); 4 * $R];
    let x0 = $xp.add($r * $k);
    for kk in 0..$k {
        let wv = [vld1q_f32($wp.add(kk * 16)), vld1q_f32($wp.add(kk * 16 + 4)), vld1q_f32($wp.add(kk * 16 + 8)), vld1q_f32($wp.add(kk * 16 + 12))];
        for q in 0..$R { let v = vdupq_n_f32(*x0.add(q * $k + kk)); for c in 0..4 { a[4 * q + c] = vfmaq_f32(a[4 * q + c], v, wv[c]); } }
    }
    for q in 0..$R {
        for c in 0..4 {
            let mut v = a[4 * q + c];
            if let Some(b) = $bias { v = vaddq_f32(v, vld1q_f32(b.as_ptr().add($p * 16 + 4 * c))); }
            vst1q_f32($yp.add(($r + q) * $o + $p * 16 + 4 * c), v);
        }
    }
}}; }
#[cfg(target_arch = "aarch64")]
struct Neon;
#[cfg(target_arch = "aarch64")]
impl Isa for Neon {
    /// blocks of 4 rows, then 2, 1
    #[inline(always)]
    unsafe fn gemm(x: &[f32], rows: usize, w: &Packed, bias: Option<&[f32]>, y: &mut [f32]) {
        let (k, o) = (w.k, w.o);
        assert!(x.len() >= rows * k && y.len() >= rows * o);
        let (xp, yp) = (x.as_ptr(), y.as_mut_ptr());
        for p in 0..w.np {
            let wp = w.data.as_ptr().add(p * k * 16);
            let mut r = 0;
            while r + 4 <= rows { neon_blk!(4, xp, wp, k, r, yp, o, p, bias); r += 4; }
            if r + 2 <= rows { neon_blk!(2, xp, wp, k, r, yp, o, p, bias); r += 2; }
            if r < rows { neon_blk!(1, xp, wp, k, r, yp, o, p, bias); }
        }
        gemm_rem(x, rows, w, bias, y);
    }
}

/// exp of a float32, rounded to float32 from an f64 evaluation (Taylor to r^11 after the reduction by ln 2: relative
/// error < 1e-14, so all but ~1e-7 of the results are the correctly rounded ones); branch-free (vectorises)
#[inline(always)]
fn expf(x: f32) -> f32 {
    const LOG2E: f64 = std::f64::consts::LOG2_E;
    const LN2_HI: f64 = 6.93147180369123816490e-01;
    const LN2_LO: f64 = 1.90821492927058770002e-10;
    const MAGIC: f64 = 6755399441055744.0; // 1.5 · 2^52: the sum rounds to an integer
    // clamped with compares, not f64::max / min (maxnum): those keep the x86 vectoriser off this loop
    let xd = x as f64;
    let xd = if xd < -200.0 { -200.0 } else { xd };
    let xd = if xd > 100.0 { 100.0 } else { xd };
    let t = xd * LOG2E + MAGIC;
    let n = t - MAGIC;
    let ni = (t.to_bits() as i64).wrapping_sub(MAGIC.to_bits() as i64);
    let r = (xd - n * LN2_HI) - n * LN2_LO;
    let p = 1.0 + r * (1.0 + r * (0.5 + r * (1.0 / 6.0 + r * (1.0 / 24.0 + r * (1.0 / 120.0 + r * (1.0 / 720.0 + r * (1.0 / 5040.0 + r * (1.0 / 40320.0 + r * (1.0 / 362880.0 + r * (1.0 / 3628800.0 + r * (1.0 / 39916800.0)))))))))));
    (p * f64::from_bits(((ni + 1023) << 52) as u64)) as f32
}
/// nn.GELU() as torch's vectorised CPU kernel: x · 0.5 · (1 + erf(x / √2)), erf by Abramowitz–Stegun 7.1.26 with fused
/// multiply-adds (ATen vec256 Vectorized<float>::erf)
#[inline(always)]
fn gelu(v: f32) -> f32 {
    const P: f32 = 0.3275911;
    const P1: f32 = 0.254829592;
    const P2: f32 = -0.284496736;
    const P3: f32 = 1.421413741;
    const P4: f32 = -1.453152027;
    const P5: f32 = 1.061405429;
    let x = v * std::f32::consts::FRAC_1_SQRT_2;
    let t = 1.0 / P.mul_add(x.abs(), 1.0);
    let r = P5.mul_add(t, P4).mul_add(t, P3).mul_add(t, P2).mul_add(t, P1);
    let e = expf(-(x * x));
    let y = (-e * t).mul_add(r, 1.0);
    let erf = f32::from_bits(y.to_bits() ^ (x.to_bits() & 0x8000_0000));
    (v * 0.5) * (1.0 + erf)
}
/// nn.LayerNorm (eps 1e-5) of each row: moments in f64 rounded to float, then (x·rstd + (−rstd·mean))·γ + β in float
#[inline(always)]
fn layer_norm(x: &[f32], rows: usize, ln: &Ln, y: &mut [f32]) {
    let d = ln.g.len();
    for r in 0..rows {
        let xr = &x[r * d..(r + 1) * d];
        // four f64 partial sums (element i into sum i mod 4: one f64x4 vector add per chunk); d is a multiple of 4
        let mut s = [0f64; 4];
        for c in xr.chunks_exact(4) { for l in 0..4 { s[l] += c[l] as f64; } }
        let mean = (s[0] + s[1] + s[2] + s[3]) / d as f64;
        let mut q = [0f64; 4];
        for c in xr.chunks_exact(4) { for l in 0..4 { let e = c[l] as f64 - mean; q[l] += e * e; } }
        let var = ((q[0] + q[1] + q[2] + q[3]) / d as f64) as f32;
        let rstd = 1.0f32 / (var + 1e-5f32).sqrt();
        let bias = -rstd * (mean as f32);
        let yr = &mut y[r * d..(r + 1) * d];
        for j in 0..d { yr[j] = (xr[j] * rstd + bias) * ln.g[j] + ln.b[j]; }
    }
}
/// torch's masked softmax on the CPU (host_softmax): max, float exps, their sum in f64, each times 1/sum in f64
#[inline(always)]
unsafe fn softmax_row<I: Isa>(s: &mut [f32]) {
    let mut m = s[0];
    for &v in s.iter() { if v > m { m = v; } }
    I::exps(s, m);
    let mut sum = 0f64;
    for v in s.iter() { sum += *v as f64; }
    let inv = 1.0 / sum;
    for v in s.iter_mut() { *v = (*v as f64 * inv) as f32; }
}
/// log-softmax normaliser of the entries `xs` (the unmasked ones; masked entries are exp(−1e9 − max) = 0): (max, log Σ exp)
#[inline(always)]
unsafe fn log_norm<I: Isa>(xs: &[f32]) -> (f32, f32) {
    let mut m = f32::NEG_INFINITY;
    for &v in xs { if v > m { m = v; } }
    let mut e = xs.to_vec();
    I::exps(&mut e, m);
    let mut s = 0f64;
    for v in &e { s += *v as f64; }
    (m, ((s as f32) as f64).ln() as f32)
}

// ---------------------------------------------------------------------------------------------------------------
// the model (model.Generator.forward + policy.step_dists), one decoding sequence

/// per request: the features and what does not change while the pieces are placed
struct Ctx<'a> {
    f: &'a Feats,
    /// fielded pieces' placement class, range-grid geometry [P][NT][4][7] (model.geometry)
    fpcls: Vec<u8>, geo: Vec<f32>,
    /// board index → deploy-tile index (NT: none)
    lut: Vec<usize>,
    /// terrain id of each deploy tile (empty: no terrain input)
    ter: Vec<usize>,
}
struct StepOut {
    /// selectable fielded pieces (policy.step_dists `sel`), log p(i) over them
    sel: Vec<bool>, lpp: Vec<f32>,
    /// per selectable piece: (tile·4 + facing, log p(td | i)) of its legal entries, ascending
    rows: Vec<Vec<(u32, f32)>>,
    /// the raw logits (piece head; place head per selectable piece) — sh_gen --debug
    plog: Vec<f32>, raw: Vec<Vec<(u32, f32)>>,
    /// layer potential (empty without): per legal entry (piece, tile·4 + facing, g_hold, g_tgt), the unit features [sn × 4], the
    /// lpg contribution of each entry [entries × dh] and the lpp contribution of each slot [sn × d] — sh_gen --debug
    lf: Vec<(usize, u32, f32, f32)>, fs: Vec<f32>, lpgz: Vec<f32>, lppz: Vec<f32>,
    /// the summon phase: the gate's logit of each selectable summon slot (NEG elsewhere); its row then ends with the stay action
    /// (index NT·4) and its tiles carry log σ(g)
    glog: Vec<f32>,
}
/// torch's float32 log σ(x) = min(x, 0) − log1p(exp(−|x|))
fn logsigmoid(x: f32) -> f32 { x.min(0.0) - (-(x.abs())).exp().ln_1p() }

/// the 8 cells around a tile in layerpot GRIDS x-4 order (without the centre): lpfeat.O8
const O8: [(i32, i32); 8] = [(-1, -1), (-1, 0), (-1, 1), (0, -1), (0, 1), (1, -1), (1, 0), (1, 1)];

impl GenRs {
    fn ctx<'a>(&self, f: &'a Feats) -> Ctx<'a> {
        let nt = f.tiles.len();
        let fpcls: Vec<u8> = f.fsl.iter().map(|&s| f.pcls[s]).collect();
        let mut geo = vec![0f32; f.fsl.len() * nt * 4 * GEO];
        for (p, &s) in f.fsl.iter().enumerate() {
            let off = &f.rg[s];
            let n = off.len();
            for j in 0..nt {
                let (tr, tc) = (f.tiles[j] / NC, f.tiles[j] % NC);
                let sv = f.route[f.tiles[j] as usize];
                for d in 0..4 {
                    let (mut cov_g, mut wsum, mut prog, mut cov_f) = (0f32, 0f32, 0f32, 0f32);
                    for &(dr, dc) in off {
                        let (a, b) = match d { 0 => (dc, -dr), 1 => (dr, dc), 2 => (-dc, dr), _ => (-dr, -dc) };
                        let (rr, cc) = (tr + a, tc + b);
                        if !(0..NR).contains(&rr) || !(0..NC).contains(&cc) { continue; }
                        let v = f.route[(rr * NC + cc) as usize];
                        if v[0] > 0.0 { cov_g += 1.0; }
                        wsum += v[0];
                        if v[1] > prog { prog = v[1]; }
                        if v[2] > 0.0 { cov_f += 1.0; }
                    }
                    let g = &mut geo[((p * nt + j) * 4 + d) * GEO..((p * nt + j) * 4 + d + 1) * GEO];
                    g.copy_from_slice(&[cov_g / 8.0, wsum / 16.0, prog, cov_f / 8.0, if sv[0] > 0.0 { 1.0 } else { 0.0 }, sv[1], n as f32 / 20.0]);
                }
            }
        }
        let mut lut = vec![nt; G + 1];
        for (j, &t) in f.tiles.iter().enumerate() { lut[t as usize] = j; }
        let ter: Vec<usize> = if self.net.teremb.is_some() { f.tiles.iter().map(|&t| self.tab.terrain.get(f.stage).map(|r| r[t as usize] as usize).unwrap_or(0)).collect() } else { vec![] };
        Ctx { f, fpcls, geo, lut, ter }
    }

    /// one decoding step at the placement (cur_t, cur_d) (deploy-tile index / facing per slot, −1 off the board)
    #[inline(always)]
    unsafe fn step<I: Isa>(&self, c: &Ctx, cur_t: &[i32], cur_d: &[i32]) -> StepOut {
        let n = &self.net;
        let f = c.f;
        let (d, sn, nt, pn) = (n.d, f.sn, f.tiles.len(), f.fsl.len());
        let placed = |s: usize| cur_t[s] >= 0;
        let rcd = |s: usize| -> (i32, i32, i32) { if placed(s) { let b = f.tiles[cur_t[s] as usize]; (b / NC, b % NC, cur_d[s]) } else { (NR, NC, 4) } };
        // piece tokens
        let pin = n.piece_in.0.i();
        let mut px = vec![0f32; sn * pin];
        for s in 0..sn {
            let row = &mut px[s * pin..(s + 1) * pin];
            let (r, cc, dd) = rcd(s);
            let mut o = 0;
            let mut put = |v: &[f32]| { row[o..o + v.len()].copy_from_slice(v); o += v.len(); };
            put(&n.idemb[f.sid[s].min(n.nb - 1) * 32..][..32]);
            put(&f.sf[s * n.fs..(s + 1) * n.fs]);
            put(&n.kemb[f.kind[s] as usize * 8..][..8]);
            put(&n.pclsemb[f.pcls[s] as usize * 8..][..8]);
            put(&[if placed(s) { 1.0 } else { 0.0 }]);
            put(&n.remb[r as usize * 16..][..16]);
            put(&n.cemb[cc as usize * 16..][..16]);
            put(&n.demb[dd as usize * 8..][..8]);
            if let Some(p) = f.fsl.iter().position(|&x| x == s) {
                if placed(s) { let g = ((p * nt + cur_t[s] as usize) * 4 + cur_d[s] as usize) * GEO; put(&c.geo[g..g + GEO]); }
            }
        }
        let nn = 1 + sn + nt;
        let mut x = vec![0f32; nn * d];
        {
            let mut h1 = vec![0f32; sn * d];
            I::gemm(&px, sn, &n.piece_in.0.w, Some(&n.piece_in.0.b), &mut h1);
            I::gelu(&mut h1);
            I::gemm(&h1, sn, &n.piece_in.1.w, Some(&n.piece_in.1.b), &mut x[d..(1 + sn) * d]);
        }
        // the summon phase: hp = piece_in(px) + sumemb(the slot's summon kind) (row 0: not a summon, zeros)
        if let (true, Some(se)) = (f.sm_on, &n.sumemb) {
            for s in 0..sn { if f.smid[s] != 0 { for (v, w) in x[(1 + s) * d..(2 + s) * d].iter_mut().zip(&se[f.smid[s] * d..(f.smid[s] + 1) * d]) { *v = *v + *w; } } }
        }
        // the slot standing on each tile (usize::MAX: none)
        let mut slot_at = vec![usize::MAX; nt];
        for s in 0..sn { if placed(s) { slot_at[cur_t[s] as usize] = s; } }
        // layer potential (model.lp_step): the pair values, the operator each placement reaches, the placed holders' reach
        let lp_on = n.lpp.is_some() && f.lpk.len() == pn;
        let (mut lf, mut fsv, mut lppz): (Vec<(usize, u32, f32, f32)>, Vec<f32>, Vec<f32>) = (vec![], vec![], vec![]);
        let inv: Vec<usize> = (0..sn).map(|s| f.fsl.iter().position(|&x| x == s).unwrap_or(pn)).collect();
        let vv = |h: usize, w: usize| -> f32 { if w < pn { f.lpv[h * pn + w] } else { 0.0 } };
        let occ_at = |rr: i32, cc: i32| -> usize {
            if !(0..NR).contains(&rr) || !(0..NC).contains(&cc) { return pn; }
            let tj = c.lut[(rr * NC + cc) as usize];
            if tj >= nt { return pn; }
            match slot_at[tj] { usize::MAX => pn, s => inv[s] }
        };
        let g_hold = |p: usize, j: usize, dd: usize| -> f32 {
            let (tr, tc) = (f.tiles[j] / NC, f.tiles[j] % NC);
            match f.lpk[p] {
                1 => vv(p, occ_at(tr + DVEC[dd].0, tc + DVEC[dd].1)),
                2 => vv(p, occ_at(tr - DVEC[dd].0, tc - DVEC[dd].1)),
                3 => { let mut a = vv(p, occ_at(tr + O8[0].0, tc + O8[0].1)); for q in 1..8 { a = a + vv(p, occ_at(tr + O8[q].0, tc + O8[q].1)); } a }
                _ => 0.0,
            }
        };
        // g_tgt [P × NT]: Σ over the placed holders h (ascending) whose reach covers tile j of V[h, p]
        let mut tgt = vec![0f32; if lp_on { pn * nt } else { 0 }];
        if lp_on {
            let mut reach: Vec<Vec<usize>> = vec![vec![]; pn];
            for h in 0..pn {
                let s = f.fsl[h];
                if !placed(s) || f.lpk[h] == 0 { continue; }
                let b = f.tiles[cur_t[s] as usize];
                let (hr, hc) = (b / NC, b % NC);
                let dv = DVEC[cur_d[s].clamp(0, 3) as usize];
                let cells: Vec<(i32, i32)> = match f.lpk[h] { 1 => vec![(hr + dv.0, hc + dv.1)], 2 => vec![(hr - dv.0, hc - dv.1)], _ => O8.iter().map(|o| (hr + o.0, hc + o.1)).collect() };
                for (rr, cc) in cells {
                    if !(0..NR).contains(&rr) || !(0..NC).contains(&cc) { continue; }
                    let tj = c.lut[(rr * NC + cc) as usize];
                    if tj < nt { reach[h].push(tj); }
                }
            }
            for p in 0..pn { for j in 0..nt { let mut a = 0f32; for h in 0..pn { if reach[h].contains(&j) { a = a + vv(h, p); } } tgt[p * nt + j] = a; } }
            // unit tokens: hp = piece_in(px) + lpp([max_q V[p,q], max_h V[h,p], g_hold / g_tgt where p stands now])
            fsv = vec![0f32; sn * 4];
            for s in 0..sn {
                let p = inv[s];
                if p >= pn { continue; }
                let (mut bh, mut bt) = (0f32, 0f32);
                for q in 0..pn { if vv(p, q) > bh { bh = vv(p, q); } if vv(q, p) > bt { bt = vv(q, p); } }
                let (rh, rt) = if placed(s) { let j = cur_t[s] as usize; (g_hold(p, j, cur_d[s] as usize), tgt[p * nt + j]) } else { (0.0, 0.0) };
                fsv[s * 4..s * 4 + 4].copy_from_slice(&[bh, bt, rh, rt]);
            }
            lppz = vec![0f32; sn * d];
            I::gemm(&fsv, sn, n.lpp.as_ref().unwrap(), None, &mut lppz);
            for (v, w) in x[d..(1 + sn) * d].iter_mut().zip(&lppz) { *v = *v + *w; }
        }
        // tile tokens: occupancy, the pieces facing into / backing onto each tile (board-index arithmetic as model.py)
        let mut occ = vec![0f32; nt];
        let mut into = vec![0f32; nt];
        let mut back = vec![0f32; nt];
        for s in 0..sn {
            if !placed(s) { continue; }
            occ[cur_t[s] as usize] += 1.0;
            let (r, cc, dd) = rcd(s);
            let dv = DVEC[dd.clamp(0, 3) as usize];
            let fb = (r + dv.0) * NC + (cc + dv.1);
            let bb = (r - dv.0) * NC + (cc - dv.1);
            for j in 0..nt { if f.tiles[j] == fb { into[j] += 1.0; } if f.tiles[j] == bb { back[j] += 1.0; } }
        }
        let tin = n.tile_in.0.i();
        let mut tx = vec![0f32; nt * tin];
        for j in 0..nt {
            let row = &mut tx[j * tin..(j + 1) * tin];
            let (tr, tc) = (f.tiles[j] / NC, f.tiles[j] % NC);
            let rt = f.route[f.tiles[j] as usize];
            row[..16].copy_from_slice(&n.remb[tr as usize * 16..][..16]);
            row[16..32].copy_from_slice(&n.cemb[tc as usize * 16..][..16]);
            row[32..40].copy_from_slice(&n.clsemb[f.tcls[j] as usize * 8..][..8]);
            row[40..46].copy_from_slice(&[rt[0] / 8.0, rt[1], rt[2] / 8.0, occ[j], into[j], back[j]]);
        }
        {
            let mut h1 = vec![0f32; nt * d];
            I::gemm(&tx, nt, &n.tile_in.0.w, Some(&n.tile_in.0.b), &mut h1);
            I::gelu(&mut h1);
            I::gemm(&h1, nt, &n.tile_in.1.w, Some(&n.tile_in.1.b), &mut x[(1 + sn) * d..]);
        }
        // terrain: ht = tile_in(tx) + teremb(terrain of the tile), before the place head's copy and the token type
        if let Some(te) = &n.teremb {
            for j in 0..nt { for (v, w) in x[(1 + sn + j) * d..(2 + sn + j) * d].iter_mut().zip(&te[c.ter[j] * d..(c.ter[j] + 1) * d]) { *v += *w; } }
        }
        // model.forward's place head reads the tile tokens before the encoder (`s.tv(ht)`, ht = tile_in(tx)), not h_t
        let ht0 = x[(1 + sn) * d..].to_vec();
        // global token
        {
            let npl = f.fsl.iter().filter(|&&s| placed(s)).count();
            let mut gx = Vec::with_capacity(n.glob_in.0.i());
            gx.extend_from_slice(&f.gl);
            gx.extend_from_slice(&f.ecnt);
            gx.extend_from_slice(&n.semb[f.stage.min(15) * 16..][..16]);
            gx.extend_from_slice(&n.bemb[f.bossid.min(19) * 16..][..16]);
            gx.push(pn as f32 / 10.0);
            gx.push(npl as f32 / 10.0);
            let mut h1 = vec![0f32; d];
            I::gemm(&gx, 1, &n.glob_in.0.w, Some(&n.glob_in.0.b), &mut h1);
            I::gelu(&mut h1);
            I::gemm(&h1, 1, &n.glob_in.1.w, Some(&n.glob_in.1.b), &mut x[..d]);
        }
        for t in 0..nn {
            let ty = if t == 0 { 0 } else if t <= sn { 1 } else { 2 };
            for (v, w) in x[t * d..(t + 1) * d].iter_mut().zip(&n.typ[ty * d..(ty + 1) * d]) { *v += *w; }
        }
        // encoder (pre-norm layers, ReLU feed-forward), then the final norm
        let (hd, nh) = (d / n.heads, n.heads);
        let inv = (1.0f64 / (hd as f32).sqrt() as f64) as f32;
        let mut a = vec![0f32; nn * d];
        let mut qkv = vec![0f32; nn * 3 * d];
        let mut ctxv = vec![0f32; nn * d];
        let mut o = vec![0f32; nn * d];
        let mut ff = vec![0f32; nn * 4 * d];
        let (mut qh, mut kt, mut vh, mut sc, mut ch) = (vec![0f32; nn * hd], vec![0f32; hd * nn], vec![0f32; nn * hd], vec![0f32; nn * nn], vec![0f32; nn * hd]);
        for l in &n.layers {
            layer_norm(&x, nn, &l.ln1, &mut a);
            I::gemm(&a, nn, &l.qkv.w, Some(&l.qkv.b), &mut qkv);
            for h in 0..nh {
                for t in 0..nn {
                    for e in 0..hd {
                        qh[t * hd + e] = qkv[t * 3 * d + h * hd + e] * inv;
                        kt[e * nn + t] = qkv[t * 3 * d + d + h * hd + e];
                        vh[t * hd + e] = qkv[t * 3 * d + 2 * d + h * hd + e];
                    }
                }
                let kp = Packed::from_kxo(&kt, hd, nn);
                I::gemm(&qh, nn, &kp, None, &mut sc);
                for t in 0..nn { softmax_row::<I>(&mut sc[t * nn..(t + 1) * nn]); }
                let vp = Packed::from_kxo(&vh, nn, hd);
                I::gemm(&sc, nn, &vp, None, &mut ch);
                for t in 0..nn { ctxv[t * d + h * hd..t * d + (h + 1) * hd].copy_from_slice(&ch[t * hd..(t + 1) * hd]); }
            }
            I::gemm(&ctxv, nn, &l.out.w, Some(&l.out.b), &mut o);
            for (xv, ov) in x.iter_mut().zip(&o) { *xv = *ov + *xv; }
            layer_norm(&x, nn, &l.ln2, &mut a);
            I::gemm(&a, nn, &l.ff1.w, Some(&l.ff1.b), &mut ff);
            for v in ff.iter_mut() { if *v < 0.0 { *v = 0.0; } }
            I::gemm(&ff, nn, &l.ff2.w, Some(&l.ff2.b), &mut o);
            for (xv, ov) in x.iter_mut().zip(&o) { *xv = *ov + *xv; }
        }
        let mut h = vec![0f32; nn * d];
        layer_norm(&x, nn, &n.norm, &mut h);
        let hg = &h[..d];
        let hp = |s: usize| &h[(1 + s) * d..(2 + s) * d];
        // legality (model.forward + policy.step_dists): free deploy tile, class-compatible, piece not placed, the summon rule
        let free: Vec<bool> = occ.iter().map(|&v| v < 0.5).collect();
        // (a summon the layout left in the 整备区 has cur_t = −2: decided, not remaining)
        let remaining: Vec<bool> = f.fsl.iter().map(|&s| cur_t[s] == -1).collect();
        // a ranged summon: the tiles inside (rule 1) / outside (2) its summoner's range where the summoner stands now
        let rmask: Vec<Option<Vec<bool>>> = (0..pn).map(|p| {
            if !f.sm_on || f.sm_rule[p] == 0 { return None; }
            let mut inr = vec![false; nt];
            let os = f.fsl[f.sm_own[p] as usize];
            if placed(os) {
                let b = f.tiles[cur_t[os] as usize];
                let dn = DIRS[cur_d[os].clamp(0, 3) as usize];
                for &(dr, dc) in &f.sm_grid[p] {
                    let (a, b2) = rot(dr, dc, dn);
                    let (rr, cc) = (b / NC + a, b % NC + b2);
                    if !(0..NR).contains(&rr) || !(0..NC).contains(&cc) { continue; }
                    let tj = c.lut[(rr * NC + cc) as usize];
                    if tj < nt { inr[tj] = true; }
                }
            }
            Some(if f.sm_rule[p] == 1 { inr } else { inr.iter().map(|x| !x).collect() })
        }).collect();
        let legal = |p: usize, j: usize, dd: usize| -> bool {
            let (pc, tc) = (c.fpcls[p], f.tcls[j]);
            let comp = (pc == 1 && tc > 0) || (pc == 0 && tc == 1) || (pc == 2 && tc == 2);
            comp && free[j] && remaining[p] && rmask[p].as_ref().map(|m| m[j]).unwrap_or(true) && f.xm.as_ref().map(|x| x[(p * nt + j) * 4 + dd]).unwrap_or(true)
        };
        let has: Vec<bool> = (0..pn).map(|p| remaining[p] && (0..nt).any(|j| (0..4).any(|dd| legal(p, j, dd)))).collect();
        let late = |p: usize| f.sm_on && f.late[p];
        // a summon with no legal tile is still decided (it stays); the operators first
        let mut sel: Vec<bool> = (0..pn).map(|p| remaining[p] && (has[p] || late(p))).collect();
        if (0..pn).any(|p| sel[p] && f.prio[p]) { for p in 0..pn { sel[p] = sel[p] && f.prio[p]; } }
        if f.sm_on && (0..pn).any(|p| sel[p] && !f.late[p]) { for p in 0..pn { sel[p] = sel[p] && !f.late[p]; } }
        let sp: Vec<usize> = (0..pn).filter(|&p| sel[p]).collect();
        if sp.is_empty() { return StepOut { sel, lpp: vec![NEG; pn], rows: vec![vec![]; pn], plog: vec![NEG; pn], raw: vec![vec![]; pn], lf, fs: fsv, lpgz: vec![], lppz, glog: vec![NEG; pn] }; }
        // piece head over the selectable pieces
        let mut plog = vec![NEG; pn];
        {
            let mut hin = vec![0f32; sp.len() * 2 * d];
            for (q, &p) in sp.iter().enumerate() { hin[q * 2 * d..q * 2 * d + d].copy_from_slice(hp(f.fsl[p])); hin[q * 2 * d + d..(q + 1) * 2 * d].copy_from_slice(hg); }
            let mut h1 = vec![0f32; sp.len() * d];
            I::gemm(&hin, sp.len(), &n.piece_head.0.w, Some(&n.piece_head.0.b), &mut h1);
            I::gelu(&mut h1);
            let mut out = vec![0f32; sp.len()];
            I::gemm(&h1, sp.len(), &n.piece_head.1.w, Some(&n.piece_head.1.b), &mut out);
            for (q, &p) in sp.iter().enumerate() { plog[p] = out[q]; }
        }
        let spl: Vec<f32> = sp.iter().map(|&p| plog[p]).collect();
        let (pm, pz) = log_norm::<I>(&spl);
        let lpp: Vec<f32> = (0..pn).map(|p| if sel[p] { (plog[p] - pm) - pz } else { NEG }).collect();
        // place head on the legal (piece, tile, facing) entries of the selectable pieces
        let dh = n.dh;
        let mut pu = vec![0f32; sp.len() * dh];
        { let mut hin = vec![0f32; sp.len() * d]; for (q, &p) in sp.iter().enumerate() { hin[q * d..(q + 1) * d].copy_from_slice(hp(f.fsl[p])); } I::gemm(&hin, sp.len(), &n.pu.w, Some(&n.pu.b), &mut pu); }
        let mut tv = vec![0f32; nt * dh];
        I::gemm(&ht0, nt, &n.tv.w, Some(&n.tv.b), &mut tv);
        let mut gc = vec![0f32; dh];
        I::gemm(hg, 1, &n.gc.w, Some(&n.gc.b), &mut gc);
        // fr / bh of each real slot (row sn: no slot, the bias); slot_at above
        let mut frs = vec![0f32; (sn + 1) * dh];
        let mut bhs = vec![0f32; (sn + 1) * dh];
        I::gemm(&h[d..(1 + sn) * d], sn, &n.fr.w, Some(&n.fr.b), &mut frs[..sn * dh]);
        I::gemm(&h[d..(1 + sn) * d], sn, &n.bh.w, Some(&n.bh.b), &mut bhs[..sn * dh]);
        { let z = vec![0f32; d]; I::gemm(&z, 1, &n.fr.w, Some(&n.fr.b), &mut frs[sn * dh..]); I::gemm(&z, 1, &n.bh.w, Some(&n.bh.b), &mut bhs[sn * dh..]); }
        let nb = |j: usize, dd: usize, sign: i32| -> usize {
            let (rr, cc) = (f.tiles[j] / NC + sign * DVEC[dd].0, f.tiles[j] % NC + sign * DVEC[dd].1);
            if !(0..NR).contains(&rr) || !(0..NC).contains(&cc) { return sn; }
            let tj = c.lut[(rr * NC + cc) as usize];
            if tj >= nt { return sn; }
            let s = slot_at[tj];
            if s == usize::MAX { sn } else { s }
        };
        let mut ent: Vec<(usize, u32)> = vec![];   // (index into sp, td)
        let mut nbs: Vec<(usize, usize)> = vec![];  // (slot in front, slot behind), sn: none
        let mut gf: Vec<f32> = vec![];              // gfeat rows: the geometry, in front, behind
        for (q, &p) in sp.iter().enumerate() {
            for j in 0..nt {
                for dd in 0..4 {
                    if !legal(p, j, dd) { continue; }
                    ent.push((q, (j * 4 + dd) as u32));
                    let (sf_, sb) = (nb(j, dd, 1), nb(j, dd, -1));
                    nbs.push((sf_, sb));
                    gf.extend_from_slice(&c.geo[((p * nt + j) * 4 + dd) * GEO..][..GEO]);
                    gf.push(if sf_ < sn { 1.0 } else { 0.0 });
                    gf.push(if sb < sn { 1.0 } else { 0.0 });
                    if lp_on { lf.push((p, (j * 4 + dd) as u32, g_hold(p, j, dd), tgt[p * nt + j])); }
                }
            }
        }
        let mut gg = vec![0f32; ent.len() * dh];
        I::gemm(&gf, ent.len(), &n.gg.w, Some(&n.gg.b), &mut gg);
        let mut lpgz = vec![];
        if lp_on {
            let lfr: Vec<f32> = lf.iter().flat_map(|e| [e.2, e.3]).collect();
            lpgz = vec![0f32; ent.len() * dh];
            I::gemm(&lfr, ent.len(), n.lpg.as_ref().unwrap(), None, &mut lpgz);
        }
        let mut z = vec![0f32; ent.len() * dh];
        for (i, &(q, td)) in ent.iter().enumerate() {
            let (j, dd) = (td as usize / 4, td as usize % 4);
            let (sf_, sb) = nbs[i];
            let zr = &mut z[i * dh..(i + 1) * dh];
            for e in 0..dh {
                // model.forward's sum order: (((((pu + tv) + gg) [+ lpg]) + dd) + (fr + bh)) + gc
                let v = pu[q * dh + e] + tv[j * dh + e];
                let v = v + gg[i * dh + e];
                let v = if lp_on { v + lpgz[i * dh + e] } else { v };
                let v = v + n.dd[dd * dh + e];
                let v = v + (frs[sf_ * dh + e] + bhs[sb * dh + e]);
                zr[e] = v + gc[e];
            }
        }
        let nr = ent.len();
        let mut zl = vec![0f32; nr * dh];
        layer_norm(&z, nr, &n.ph_ln, &mut zl);
        I::gelu(&mut zl);
        let mut z2 = vec![0f32; nr * dh];
        I::gemm(&zl, nr, &n.ph2.w, Some(&n.ph2.b), &mut z2);
        I::gelu(&mut z2);
        let mut ll = vec![0f32; nr];
        I::gemm(&z2, nr, &n.ph4.w, Some(&n.ph4.b), &mut ll);
        let mut rows: Vec<Vec<(u32, f32)>> = vec![vec![]; pn];
        let mut raw: Vec<Vec<(u32, f32)>> = vec![vec![]; pn];
        let mut i0 = 0;
        while i0 < nr {
            let q = ent[i0].0;
            let mut i1 = i0;
            while i1 < nr && ent[i1].0 == q { i1 += 1; }
            let (m, lz) = log_norm::<I>(&ll[i0..i1]);
            rows[sp[q]] = (i0..i1).map(|i| (ent[i].1, (ll[i] - m) - lz)).collect();
            raw[sp[q]] = (i0..i1).map(|i| (ent[i].1, ll[i])).collect();
            i0 = i1;
        }
        // the summon phase (policy._step_dists_sm): the gate of each selectable summon slot — log σ(g) on its tiles, and the stay
        // action (NT·4) with log σ(−g); without a legal tile it stays with probability 1
        let mut glog = vec![NEG; pn];
        if let (true, Some(gate)) = (f.sm_on, &n.gate) {
            let lp: Vec<usize> = sp.iter().copied().filter(|&p| f.late[p]).collect();
            if !lp.is_empty() {
                let mut hin = vec![0f32; lp.len() * 2 * d];
                for (q, &p) in lp.iter().enumerate() { hin[q * 2 * d..q * 2 * d + d].copy_from_slice(hp(f.fsl[p])); hin[q * 2 * d + d..(q + 1) * 2 * d].copy_from_slice(hg); }
                let mut out = vec![0f32; lp.len()];
                I::gemm(&hin, lp.len(), &gate.w, Some(&gate.b), &mut out);
                for (q, &p) in lp.iter().enumerate() {
                    let g = out[q];
                    glog[p] = g;
                    let (lgf, lgs) = if has[p] { (logsigmoid(g), logsigmoid(-g)) } else { (NEG, 0.0) };
                    for e in rows[p].iter_mut() { e.1 = e.1 + lgf; }
                    rows[p].push(((nt * 4) as u32, lgs));
                }
            }
        }
        StepOut { sel, lpp, rows, plog, raw, lf, fs: fsv, lpgz, lppz, glog }
    }

    /// the inputs and one decoding step of one state (sh_gen --debug, against export_gen_rs.py ref --feats): the placement of
    /// online.Batch.init_cur (summons, items, fixed pieces, pinned owners) with the first k fielded operators on their built-in
    /// tiles (export_gen_rs.py ref --step k); lpz: also the lp linears' contributions (large)
    pub fn debug_step(&self, s: &Value, k: usize, lpz: bool) -> Value {
        let f = match self.tab.feats(s, self.has_summon()) { Ok(f) => f, Err(e) => return json!({ "fb": e }) };
        let c = self.ctx(&f);
        let mut cur_t: Vec<i32> = (0..f.sn).map(|s| if f.kind[s] == K_TOKEN { f.tok[s] } else { -1 }).collect();
        let mut cur_d: Vec<i32> = (0..f.sn).map(|s| if f.kind[s] == K_TOKEN { f.tokd[s] } else { 0 }).collect();
        for (q, &sl) in f.fsl.iter().enumerate() { if (f.pinned[q] || q < k) && f.ys[sl] >= 0 { cur_t[sl] = f.ys[sl]; cur_d[sl] = f.ds[sl]; } }
        let so = unsafe { self.step::<Scalar>(&c, &cur_t, &cur_d) };
        let mut out = json!({ "sid": f.sid, "sf": f.sf, "kind": f.kind, "pcls": f.pcls, "tiles": f.tiles, "tcls": f.tcls, "fsl": f.fsl, "gl": f.gl, "ecnt": f.ecnt, "stage": f.stage, "bossid": f.bossid,
            "tok": f.tok, "tokd": f.tokd, "prio": f.prio, "pinned": f.pinned, "xm": f.xm.is_some(), "route": f.route.iter().map(|r| r.to_vec()).collect::<Vec<_>>(), "geo": c.geo,
            "step": k, "cur_t": cur_t, "cur_d": cur_d,
            "sel": so.sel, "plog": so.plog, "lpp": so.lpp, "raw": so.raw.iter().map(|r| r.iter().map(|x| json!([x.0, x.1])).collect::<Vec<_>>()).collect::<Vec<_>>() });
        if f.sm_on {
            let o = out.as_object_mut().unwrap();
            o.insert("late".into(), json!(f.late)); o.insert("sm_own".into(), json!(f.sm_own)); o.insert("sm_rule".into(), json!(f.sm_rule)); o.insert("smid".into(), json!(f.smid));
            o.insert("rg".into(), json!(f.fsl.iter().map(|&sl| f.rg[sl].iter().map(|x| vec![x.0, x.1]).collect::<Vec<_>>()).collect::<Vec<_>>()));
            o.insert("glog".into(), json!(so.glog));
            o.insert("rows".into(), json!(so.rows.iter().map(|r| r.iter().map(|x| json!([x.0, x.1])).collect::<Vec<_>>()).collect::<Vec<_>>()));
        }
        if !f.lpk.is_empty() {
            let o = out.as_object_mut().unwrap();
            o.insert("lpv".into(), json!(f.lpv)); o.insert("lpk".into(), json!(f.lpk));
            o.insert("lf".into(), json!(so.lf.iter().map(|e| json!([e.0, e.1, e.2, e.3])).collect::<Vec<_>>()));
            o.insert("fs".into(), json!(so.fs));
            if lpz {
                let dh = self.net.dh;
                o.insert("lpgz".into(), json!(so.lf.iter().enumerate().map(|(i, e)| json!([e.0, e.1, so.lpgz[i * dh..(i + 1) * dh].to_vec()])).collect::<Vec<_>>()));
                o.insert("lppz".into(), json!(so.lppz));
            }
        }
        out
    }

    /// place every fielded piece (serve_gen decode_mixed, one row): greedy, or sampled with the uniforms u [P][2]
    #[inline(always)]
    unsafe fn decode<I: Isa>(&self, c: &Ctx, greedy: bool, u: &[f32]) -> (Vec<i32>, Vec<i32>) {
        let f = c.f;
        let (sn, pn) = (f.sn, f.fsl.len());
        let mut cur_t: Vec<i32> = (0..sn).map(|s| if f.kind[s] == K_TOKEN { f.tok[s] } else { -1 }).collect();
        let mut cur_d: Vec<i32> = (0..sn).map(|s| if f.kind[s] == K_TOKEN { f.tokd[s] } else { 0 }).collect();
        for (q, &s) in f.fsl.iter().enumerate() { if f.pinned[q] { cur_t[s] = f.ys[s]; cur_d[s] = f.ds[s]; } }
        for k in 0..pn {
            let so = self.step::<I>(c, &cur_t, &cur_d);
            if !so.sel.iter().any(|x| *x) { break; }
            let (i, td) = if greedy {
                let (mut best, mut bi, mut bt) = (f32::NEG_INFINITY, 0usize, 0u32);
                for p in 0..pn {
                    if !so.sel[p] { continue; }
                    for &(td, l) in &so.rows[p] { let v = so.lpp[p] + l; if v > best { best = v; bi = p; bt = td; } }
                }
                (bi, bt)
            } else {
                // inv_cdf over the pieces, then over the chosen piece's (tile, facing) entries (the masked ones weigh 0)
                let mut pw = vec![0f32; pn];
                for p in 0..pn { if so.sel[p] { pw[p] = expf(so.lpp[p]); } }
                let i = inv_cdf(&pw, u[k * 2]);
                let row = &so.rows[i];
                let nt4 = f.tiles.len() * 4 + if f.sm_on { 1 } else { 0 };   // the summon phase: one more column, the stay action
                let mut tw = vec![0f32; nt4];
                for &(td, l) in row { tw[td as usize] = expf(l); }
                (i, inv_cdf(&tw, u[k * 2 + 1]) as u32)
            };
            let s = f.fsl[i];
            if td as usize >= f.tiles.len() * 4 { cur_t[s] = -2; cur_d[s] = 0; }   // the summon stays in the 整备区 (policy.td_place)
            else { cur_t[s] = (td / 4) as i32; cur_d[s] = (td % 4) as i32; }
        }
        (cur_t, cur_d)
    }

    /// inlined into the run_* entry points, so the whole decode (GELU, norms, softmax: their mul_add) compiles with that
    /// entry's instruction set
    #[inline(always)]
    unsafe fn decode_isa<I: Isa>(&self, c: &Ctx, rows: &[(bool, Vec<f32>)]) -> Vec<(Vec<i32>, Vec<i32>)> {
        // a plain loop: a closure (rows.iter().map(…)) is its own function, compiled without the entry's target features
        let mut out = Vec::with_capacity(rows.len());
        for (g, u) in rows { out.push(self.decode::<I>(c, *g, u)); }
        out
    }
    /// decode the rows (greedy flag, uniforms) on this CPU's instruction set (the same numbers on all of them)
    fn decode_rows(&self, c: &Ctx, rows: &[(bool, Vec<f32>)]) -> Vec<(Vec<i32>, Vec<i32>)> {
        unsafe {
            match self.isa {
                #[cfg(target_arch = "x86_64")]
                IsaKind::Avx512 => run_avx512(self, c, rows),
                #[cfg(target_arch = "x86_64")]
                IsaKind::Avx2 => run_avx2(self, c, rows),
                #[cfg(target_arch = "aarch64")]
                IsaKind::Neon => self.decode_isa::<Neon>(c, rows),
                _ => self.decode_isa::<Scalar>(c, rows),
            }
        }
    }
}
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn run_avx2(g: &GenRs, c: &Ctx, rows: &[(bool, Vec<f32>)]) -> Vec<(Vec<i32>, Vec<i32>)> { g.decode_isa::<Avx2>(c, rows) }
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f,avx2,fma")]
unsafe fn run_avx512(g: &GenRs, c: &Ctx, rows: &[(bool, Vec<f32>)]) -> Vec<(Vec<i32>, Vec<i32>)> { g.decode_isa::<Avx512>(c, rows) }

/// serve_gen.inv_cdf of one row: cumulative sums in f64 stored as float (torch's CPU cumsum), v = max(u, 1e-7) · total in
/// float, the first index whose sum reaches v (searchsorted, left), at most n − 1
fn inv_cdf(p: &[f32], u: f32) -> usize {
    let mut c = Vec::with_capacity(p.len());
    let mut acc = 0f64;
    for &x in p { acc += x as f64; c.push(acc as f32); }
    let v = u.max(1e-7) * c[c.len() - 1];
    c.iter().position(|&x| x >= v).unwrap_or(p.len()).min(p.len() - 1)
}

// ---------------------------------------------------------------------------------------------------------------
// numpy default_rng(seed).random(): SeedSequence → PCG64 (XSL-RR), doubles from the top 53 bits

struct Pcg64 { state: u128, inc: u128 }
impl Pcg64 {
    const MULT: u128 = 0x2360ED051FC65DA44385DF649FCCF645;
    fn step(&mut self) { self.state = self.state.wrapping_mul(Self::MULT).wrapping_add(self.inc); }
    fn new(seed: u32) -> Pcg64 {
        let w = seed_seq(&[seed], 8);
        let v: Vec<u64> = (0..4).map(|i| w[2 * i] as u64 | ((w[2 * i + 1] as u64) << 32)).collect();
        let (s, i) = (((v[0] as u128) << 64) | v[1] as u128, ((v[2] as u128) << 64) | v[3] as u128);
        let mut r = Pcg64 { state: 0, inc: (i << 1) | 1 };
        r.step();
        r.state = r.state.wrapping_add(s);
        r.step();
        r
    }
    fn next_u64(&mut self) -> u64 { self.step(); let s = self.state; (((s >> 64) as u64) ^ (s as u64)).rotate_right((s >> 122) as u32) }
    fn next_f64(&mut self) -> f64 { (self.next_u64() >> 11) as f64 * (1.0 / 9007199254740992.0) }
}
/// numpy SeedSequence(entropy).generate_state(n_words, uint32) (pool size 4, no spawn key)
fn seed_seq(entropy: &[u32], n_words: usize) -> Vec<u32> {
    const INIT_A: u32 = 0x43b0d7e5;
    const MULT_A: u32 = 0x931e8875;
    const INIT_B: u32 = 0x8b51f9dd;
    const MULT_B: u32 = 0x58f38ded;
    const MIX_L: u32 = 0xca01f9dd;
    const MIX_R: u32 = 0x4973f715;
    let mut hc = INIT_A;
    let mut hash = |v: u32| -> u32 { let mut v = v ^ hc; hc = hc.wrapping_mul(MULT_A); v = v.wrapping_mul(hc); v ^ (v >> 16) };
    let mix = |x: u32, y: u32| -> u32 { let r = MIX_L.wrapping_mul(x).wrapping_sub(MIX_R.wrapping_mul(y)); r ^ (r >> 16) };
    let mut pool = [0u32; 4];
    for i in 0..4 { pool[i] = hash(*entropy.get(i).unwrap_or(&0)); }
    for s in 0..4 { for dst in 0..4 { if s != dst { let h = hash(pool[s]); pool[dst] = mix(pool[dst], h); } } }
    for &e in entropy.iter().skip(4) { for dst in 0..4 { let h = hash(e); pool[dst] = mix(pool[dst], h); } }
    let mut hb = INIT_B;
    (0..n_words).map(|i| { let mut v = pool[i % 4] ^ hb; hb = hb.wrapping_mul(MULT_B); v = v.wrapping_mul(hb); v ^ (v >> 16) }).collect()
}

// ---------------------------------------------------------------------------------------------------------------
// plans (online.plan_of / plan_legal, serve_gen start_of / plan_sig)

/// str() of a uid (a JSON number)
fn vstr(v: &Value) -> String { match v { Value::Number(n) => n.to_string(), Value::String(s) => s.clone(), other => other.to_string() } }
fn uid_str(p: &Value) -> String { p.get("uid").map(vstr).unwrap_or_else(|| "None".into()) }
fn sig(plan: &[Value]) -> String {
    let mut v: Vec<String> = plan.iter().map(|e| format!("{}@{}:{}", vstr(&e[0]), e[1].as_str().unwrap_or(""), e[2].as_str().unwrap_or(""))).collect();
    v.sort();
    v.join(" ")
}
fn start_of(s: &Value) -> Vec<Value> {
    s["pieces"].as_array().map(|a| a.iter().filter(|p| at_of(p).is_some()).map(|p| json!([p["uid"], at_of(p).unwrap(), pdir(p)])).collect()).unwrap_or_default()
}

impl GenRs {
    /// online.plan_of: None when an operator was left unplaced
    fn plan_of(&self, s: &Value, f: &Feats, cur_t: &[i32], cur_d: &[i32]) -> Option<Vec<Value>> {
        let mut plan = vec![];
        if f.sm_on {   // online.plan_of with rows: the fixed pieces and the operators in slot order, then the summons fielded
            let mut late = vec![];
            for (i, r) in f.rows.iter().enumerate() {
                let (u, op) = match r { Row::None => continue, Row::Fix(u, at, d) => { plan.push(json!([u, at, d])); continue; } Row::Op(u) => (u, true), Row::Sm(u) => (u, false) };
                if cur_t[i] < 0 { if op { return None; } continue; }
                let row = json!([u, tile_key(f.tiles[cur_t[i] as usize]), DIRS[cur_d[i] as usize]]);
                if op { plan.push(row); } else { late.push(row); }
            }
            plan.extend(late);
            return Some(plan);
        }
        for (i, p) in s["pieces"].as_array()?.iter().enumerate() {
            let at = match at_of(p) { Some(a) => a, None => continue };
            if i >= T || f.kind[i] != K_FIELD { plan.push(json!([p["uid"], at, pdir(p)])); continue; }
            if cur_t[i] < 0 { return None; }
            plan.push(json!([p["uid"], tile_key(f.tiles[cur_t[i] as usize]), DIRS[cur_d[i] as usize]]));
        }
        Some(plan)
    }
    /// online.plan_legal: None when the plan passes the evaluator's checks (but the 指令 marks), else the reason
    /// online._plan_legal_sm: a state with "summons" — the operators exactly once; a board summon at most once, a stack at most
    /// once per copy, each where its class and its summoner's range (at the summoner's planned place) allow
    fn plan_legal_sm(&self, s: &Value, plan: &[Value]) -> Option<String> {
        let pieces = s["pieces"].as_array()?;
        let board: Vec<(String, &Value)> = pieces.iter().filter(|p| at_of(p).is_some()).map(|p| (uid_str(p), p)).collect();
        let bget = |u: &str| board.iter().rev().find(|x| x.0 == u).map(|x| x.1);
        let dm: HashMap<String, String> = s["deployMap"].as_array()?.iter().filter_map(|e| Some((e[0].as_str()?.to_string(), e[1].as_str()?.to_string()))).collect();
        let ops: Vec<&String> = board.iter().filter(|x| !is_kind(x.1)).map(|x| &x.0).collect();
        let sm: Vec<(String, &Value)> = s["summons"].as_array()?.iter().map(|m| (m.get("uid").map(vstr).unwrap_or_default(), m)).collect();
        let sget = |u: &str| sm.iter().rev().find(|x| x.0 == u).map(|x| x.1);
        let own_of = |u: &str| sget(u).and_then(|m| m.get("own")).map(vstr).unwrap_or_else(|| "None".into());
        let (mut used, mut occ): (Vec<(String, usize)>, Vec<String>) = (vec![], vec![]);
        let mut wh: Vec<(String, String, String)> = vec![];
        for e in plan {
            let u = vstr(&e[0]);
            let (k, d) = (e[1].as_str().unwrap_or("").to_string(), e[2].as_str().unwrap_or("").to_string());
            let on = bget(&u).is_some();
            if !on && sget(&u).map(|m| at_of(m).is_some()).unwrap_or(true) { return Some(format!("{} not on the board", u)); }
            let n = used.iter().find(|x| x.0 == u).map(|x| x.1).unwrap_or(0);
            if on && n > 0 { return Some(format!("{} twice", u)); }
            if !on {
                let m = sget(&u).unwrap();
                if !ops.contains(&&own_of(&u)) { return Some(format!("summon {} has no summoner on the board", u)); }
                if m.get("sim") == Some(&Value::Bool(false)) { return Some(format!("summon {} cannot be fielded (no battle kit)", u)); }
                let cnt = m.get("n").and_then(|x| x.as_f64()).filter(|x| *x != 0.0).unwrap_or(1.0) as usize;
                if n >= cnt { return Some(format!("summon stack {} has {} copies", u, cnt)); }
            }
            if occ.contains(&k) { return Some(format!("{} taken twice", k)); }
            if di(&d).is_none() { return Some(format!("bad dir {}", d)); }
            match used.iter_mut().find(|x| x.0 == u) { Some(x) => x.1 += 1, None => used.push((u.clone(), 1)) }
            occ.push(k.clone());
            if on { wh.retain(|x| x.0 != u); wh.push((u, k, d)); }
        }
        for (u, p) in &board {
            if used.iter().any(|x| &x.0 == u) { continue; }
            if pstr(p, "kind") == Some("token") && ops.contains(&&own_of(u)) { continue; }
            return Some("missing pieces".into());
        }
        for e in plan {
            let u = vstr(&e[0]);
            let k = e[1].as_str().unwrap_or("");
            let tok = json!({ "id": sget(&u).and_then(|m| pstr(m, "id")).unwrap_or(""), "kind": "token" });
            let p = bget(&u).unwrap_or(&tok);
            if is_kind(p) && pstr(p, "kind") != Some("token") { continue; }
            let pl = self.tab.piece_place(p);
            let t = match dm.get(k) { None => return Some(format!("{} off the deploy map at {}", u, k)), Some(t) => t };
            if pl == "melee" && t != "melee" { return Some(format!("{} melee on {}", u, k)); }
            if pl == "high" && t == "melee" { return Some(format!("{} high on {}", u, k)); }
            if pstr(p, "kind") != Some("token") { continue; }
            let tid = pstr(p, "id").unwrap_or("");
            let own = own_of(&u);
            let (inside, outside) = (self.tab.tok_inside.contains(tid), self.tab.tok_outside.contains(tid));
            let w = match wh.iter().find(|x| x.0 == own) { Some(w) if inside || outside => w, _ => continue };
            let ((r, c), (tr, tc)) = (rc_of(&w.1)?, rc_of(k)?);
            let oid = bget(&own).and_then(|o| pstr(o, "id")).unwrap_or("");
            if self.tab.owner_cells(oid, tid, r, c, &w.2).contains(&(tr, tc)) != inside { return Some(format!("summon {} out of its owner's range rule", u)); }
        }
        None
    }
    fn plan_legal(&self, s: &Value, plan: &[Value]) -> Option<String> {
        if s.get("summons").map(|x| !x.is_null()).unwrap_or(false) { return self.plan_legal_sm(s, plan); }
        let pieces = s["pieces"].as_array()?;
        let by: Vec<(String, usize)> = pieces.iter().enumerate().filter(|(_, p)| at_of(p).is_some()).map(|(i, p)| (uid_str(p), i)).collect();
        let byi = |u: &str| by.iter().rev().find(|x| x.0 == u).map(|x| x.1);
        let dm: HashMap<String, String> = s["deployMap"].as_array()?.iter().filter_map(|e| Some((e[0].as_str()?.to_string(), e[1].as_str()?.to_string()))).collect();
        let (mut seen, mut occ): (Vec<String>, Vec<String>) = (vec![], vec![]);
        let mut wh: Vec<(String, String, String)> = vec![];
        for e in plan {
            let u = vstr(&e[0]);
            let (k, d) = (e[1].as_str().unwrap_or("").to_string(), e[2].as_str().unwrap_or("").to_string());
            if byi(&u).is_none() { return Some(format!("{} not on the board", u)); }
            if seen.contains(&u) { return Some(format!("{} twice", u)); }
            if occ.contains(&k) { return Some(format!("{} taken twice", k)); }
            if di(&d).is_none() { return Some(format!("bad dir {}", d)); }
            seen.push(u.clone()); occ.push(k.clone());
            wh.retain(|x| x.0 != u);
            wh.push((u, k, d));
        }
        let mut su: Vec<&String> = seen.iter().collect(); su.sort(); su.dedup();
        let mut bu: Vec<&String> = by.iter().map(|x| &x.0).collect(); bu.sort(); bu.dedup();
        if su != bu { return Some("missing pieces".into()); }
        for (u, k, _) in &wh {
            let p = &pieces[byi(u).unwrap()];
            if is_kind(p) && pstr(p, "kind") != Some("token") { continue; }
            let pl = self.tab.piece_place(p);
            let t = match dm.get(k) { None => return Some(format!("{} off the deploy map at {}", u, k)), Some(t) => t };
            if pl == "melee" && t != "melee" { return Some(format!("{} melee on {}", u, k)); }
            if pl == "high" && t == "melee" { return Some(format!("{} high on {}", u, k)); }
        }
        let where_ = |p: &Value| -> Option<(i32, i32, String)> { let u = uid_str(p); let w = wh.iter().find(|x| x.0 == u)?; let (r, c) = rc_of(&w.1)?; Some((r, c, w.2.clone())) };
        for (ti, own, how) in self.tab.token_owners(pieces) {
            if how == 0 { continue; }
            let t = &pieces[ti];
            let tid = pstr(t, "id").unwrap_or("");
            let (tr, tc, _) = where_(t)?;
            let inside = self.tab.tok_inside.contains(tid);
            let ok_any = own.iter().any(|&o| { let op = &pieces[o]; match where_(op) { Some((r, c, d)) => self.tab.owner_cells(pstr(op, "id").unwrap_or(""), tid, r, c, &d).contains(&(tr, tc)) == inside, None => false } });
            if !ok_any { return Some(format!("summon {} out of its owner's range rule", uid_str(t))); }
        }
        None
    }

    /// serve_gen.py process() for one request (see the module notes) → its reply; Err: a request this port does not serve
    pub fn respond(&self, req: &Value) -> Result<Value, String> {
        let t0 = std::time::Instant::now();
        let s = &req["state"];
        let mode = req.get("mode").and_then(|x| x.as_str()).filter(|m| !m.is_empty()).unwrap_or("b");
        let plans_wanted = truthy(req.get("plans"));
        if mode == "a" && !plans_wanted { return Err("mode a without plans needs serve_gen's v5r scorer".into()); }
        if mode != "a" && mode != "b" { return Err(format!("mode {}", mode)); }
        let k = if mode == "a" { req.get("K").and_then(|x| x.as_f64()).map(|x| x as usize).unwrap_or(16) } else { 0 };
        let start = start_of(s);
        let reply = |plan: &Vec<Value>, src: &str, fb: Value, nill: usize, plans: Value| -> Value {
            json!({ "plan": plan, "src": src, "changed": sig(plan) != sig(&start), "mode": mode, "vStart": null, "vPick": null, "gain": null,
                "fallback": fb, "illegal": nill, "ms": ((t0.elapsed().as_secs_f64() * 1e4).round() / 10.0), "plans": plans })
        };
        let f = match self.tab.feats(s, self.has_summon()) { Ok(f) => f, Err(why) => return Ok(reply(&start, "start", json!(format!("feats: {}", why)), 0, Value::Null)) };
        let c = self.ctx(&f);
        let pn = f.fsl.len();
        let mut rows: Vec<(bool, Vec<f32>)> = vec![(true, vec![0.5; pn * 2])];
        if k > 0 {
            let seed = req.get("seed").and_then(|x| x.as_f64()).map(|x| (x as i64 as u64 & 0xffff_ffff) as u32).unwrap_or(0);
            let mut rng = Pcg64::new(seed);
            let all: Vec<f32> = (0..(1 + k) * pn * 2).map(|_| rng.next_f64() as f32).collect();
            for q in 1..=k { rows.push((false, all[q * pn * 2..(q + 1) * pn * 2].to_vec())); }
        }
        let dec = self.decode_rows(&c, &rows);
        // proposals: (plan or None, why)
        let props: Vec<(Option<Vec<Value>>, Option<String>)> = dec.iter().map(|(ct, cd)| match self.plan_of(s, &f, ct, cd) {
            None => (None, Some("unplaced".to_string())),
            Some(p) => match self.plan_legal(s, &p) { None => (Some(p), None), Some(w) => (None, Some(w)) },
        }).collect();
        let nill = props.iter().filter(|x| x.0.is_none()).count();
        if mode == "b" {
            return Ok(match &props[0] {
                (Some(p), _) => reply(p, "greedy", Value::Null, nill, Value::Null),
                (None, why) => reply(&start, "start", json!(format!("greedy {}", why.as_deref().unwrap_or(""))), nill, Value::Null),
            });
        }
        let mut cand: Vec<Vec<Value>> = vec![start.clone()];
        let mut seen: HashSet<String> = [sig(&start)].into_iter().collect();
        for (p, _) in &props { if let Some(p) = p { if seen.insert(sig(p)) { cand.push(p.clone()); } } }
        let (plan, src) = match &props[0].0 { Some(p) => (p.clone(), "greedy"), None => (start.clone(), "start") };
        let fb = if cand.len() > 1 || nill == 0 { Value::Null } else { json!(format!("no legal proposal ({})", props.iter().find_map(|x| x.1.clone()).unwrap_or_default())) };
        Ok(reply(&plan, src, fb, nill, json!(cand)))
    }
}

// ---------------------------------------------------------------------------------------------------------------
// the placement scorer (stronghold-rl train/gen/scorer_ref.Scorer, export_scorer_rs.py; 2026-12-13, placement plan step 2:
// a scorer trained on the ECON_GEN_LABEL candidates picks a normal round's layout among the generator's proposals)

struct ScNet {
    d: usize, heads: usize, nb: usize, fs: usize, fg: usize, fe: usize,
    idemb: Vec<f32>, temb: Vec<f32>, demb: Vec<f32>, semb: Vec<f32>, bemb: Vec<f32>,
    tok: (Lin, Lin), glob: (Lin, Lin), layers: Vec<Layer>, head_n: (Lin, Lin), head_b: (Lin, Lin),
    ys: [f32; 4], lam: f32, leader_w: f32,
    /// the terrain embedding [ids][d] and the bundle's terrain table (stage names, per stage G + 1 ids); None: no terrain input
    teremb: Option<Vec<f32>>, ter_stages: Vec<String>, ter: Vec<Vec<u8>>,
}
/// ECON_GEN_SCORER=<export_scorer_rs.py bundle>: the scorer; its state features come from the generator's tables (Tab::feats,
/// features.encode_state), so the run needs ECON_GEN_RS too
pub struct ScorerRs { net: ScNet, pub path: String, isa: IsaKind }

impl ScorerRs {
    pub fn load(path: &str) -> Result<ScorerRs, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("ECON_GEN_SCORER {}: {}", path, e))?;
        // SHSCORE2: the same format with trained terrain weights (so an sh_env from before the terrain input refuses it)
        if bytes.len() < 16 || (&bytes[..8] != b"SHSCORE1" && &bytes[..8] != b"SHSCORE2") { return Err(format!("ECON_GEN_SCORER {}: not an export_scorer_rs.py bundle", path)); }
        let hl = u64::from_le_bytes(bytes[8..16].try_into().unwrap()) as usize;
        let head: Value = serde_json::from_slice(&bytes[16..16 + hl]).map_err(|e| format!("ECON_GEN_SCORER {}: header: {}", path, e))?;
        let floats: Vec<f32> = bytes[16 + hl..].chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
        let cfg = &head["cfg"];
        let u = |k: &str| cfg[k].as_u64().unwrap_or_else(|| panic!("ECON_GEN_SCORER: cfg.{}", k)) as usize;
        let (d, nl, heads, nb, fs, fg, fe) = (u("d"), u("L"), u("heads"), u("nb"), u("FS"), u("FG"), u("FE"));
        if u("G") != G { return Err("ECON_GEN_SCORER: board size".into()); }
        let mut tens: HashMap<String, (Vec<usize>, usize)> = HashMap::new();
        for t in head["tensors"].as_array().unwrap() {
            let a = t.as_array().unwrap();
            tens.insert(a[0].as_str().unwrap().to_string(), (a[1].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).collect(), a[2].as_u64().unwrap() as usize));
        }
        let get = |name: &str, shape: &[usize]| -> Vec<f32> {
            let (s, off) = tens.get(name).unwrap_or_else(|| panic!("ECON_GEN_SCORER: no tensor {}", name));
            assert_eq!(s.as_slice(), shape, "ECON_GEN_SCORER: {} shape", name);
            let n: usize = s.iter().product();
            floats[*off..*off + n].to_vec()
        };
        let lin = |name: &str, i: usize, o: usize| Lin { w: Packed::from_oxk(&get(&format!("{}.weight", name), &[o, i]), o, i), b: get(&format!("{}.bias", name), &[o]) };
        let ln = |name: &str, n: usize| Ln { g: get(&format!("{}.weight", name), &[n]), b: get(&format!("{}.bias", name), &[n]) };
        let layers = (0..nl).map(|l| {
            let p = format!("enc.layers.{}", l);
            Layer { ln1: ln(&format!("{}.norm1", p), d), qkv: Lin { w: Packed::from_oxk(&get(&format!("{}.self_attn.in_proj_weight", p), &[3 * d, d]), 3 * d, d), b: get(&format!("{}.self_attn.in_proj_bias", p), &[3 * d]) },
                out: lin(&format!("{}.self_attn.out_proj", p), d, d), ln2: ln(&format!("{}.norm2", p), d), ff1: lin(&format!("{}.linear1", p), d, 4 * d), ff2: lin(&format!("{}.linear2", p), 4 * d, d) }
        }).collect();
        let tin = 32 + fs + 16 + 4 + 1 + GEO + 2 * (32 + fs);
        let ysv: Vec<f32> = cfg["YS"].as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap() as f32).collect()).unwrap_or_else(|| vec![10.0, 20.0, 10.0, 50.0]);
        let net = ScNet { d, heads, nb, fs, fg, fe,
            idemb: get("idemb.weight", &[nb, 32]), temb: get("temb.weight", &[G + 1, 16]), demb: get("demb.weight", &[4, 4]), semb: get("semb.weight", &[16, 16]), bemb: get("bemb.weight", &[20, 16]),
            tok: (lin("tok.0", tin, d), lin("tok.2", d, d)), glob: (lin("glob.0", fg + fe + 32, d), lin("glob.2", d, d)), layers,
            head_n: (lin("head_n.0", 2 * d, d), lin("head_n.2", d, 4)), head_b: (lin("head_b.0", 2 * d, d), lin("head_b.2", d, 3)),
            ys: [ysv[0], ysv[1], ysv[2], ysv[3]], lam: cfg["LAM"].as_f64().unwrap_or(0.5) as f32, leader_w: cfg["LEADER_W"].as_f64().unwrap_or(0.2) as f32,
            teremb: tens.get("teremb.weight").map(|(s, _)| s.clone()).map(|s| { assert!(s.len() == 2 && s[1] == d, "ECON_GEN_SCORER: teremb.weight shape {:?}", s); get("teremb.weight", &s) }),
            ter_stages: vec![], ter: vec![] };
        let mut net = net;
        if let Some(te) = &net.teremb {
            let (names, rows) = head.get("terrain").and_then(terrain_field).ok_or_else(|| format!("ECON_GEN_SCORER {}: a terrain tensor without the terrain table", path))?;
            if rows.iter().any(|r| r.iter().any(|&x| x as usize >= te.len() / d)) { return Err(format!("ECON_GEN_SCORER {}: terrain ids past the embedding", path)); }
            net.ter_stages = names; net.ter = rows;
        }
        Ok(ScorerRs { net, path: path.to_string(), isa: IsaKind::detect() })
    }

    /// the bundle has the terrain input (teremb)
    pub fn has_terrain(&self) -> bool { self.net.teremb.is_some() }

    /// the network's raw heads (normal [4], leader [3]) for each plan of a state (scorer_ref.rate before the objective);
    /// `gen` supplies the state features (its tables must have the scorer's dimensions)
    pub fn heads(&self, gen: &GenRs, s: &Value, plans: &[Vec<Value>]) -> Result<Vec<([f32; 4], [f32; 3])>, String> {
        let n = &self.net;
        let f = gen.tab.feats(s, false)?;
        if n.fs != 8 + gen.tab.nbond + gen.tab.ngk || n.fg != 8 + 3 * gen.tab.nbond || n.fe != gen.tab.ne { return Err("ECON_GEN_SCORER: the scorer's dimensions differ from the generator's tables".into()); }
        let pieces = s["pieces"].as_array().ok_or("error KeyError('pieces')")?;
        let sn = f.sn;
        let mut u2s: HashMap<String, usize> = HashMap::new();
        for (i, p) in pieces[..sn].iter().enumerate() { u2s.insert(uid_str(p), i); }
        let h16 = |v: f32| half::f16::from_f32(v).to_f32();
        // terrain row of the state's stage (features.STI.get(stage, 0): an unknown stage reads the first row)
        let ter_row: Option<&Vec<u8>> = if n.teremb.is_some() { let st = pstr(s, "stage").unwrap_or(""); n.ter.get(n.ter_stages.iter().position(|x| x == st).unwrap_or(0)) } else { None };
        let mut out = Vec::with_capacity(plans.len());
        for plan in plans {
            // features.encode_cand
            let (mut tile, mut dirs, mut front, mut behind) = (vec![-1i32; sn], vec![0usize; sn], vec![-1i32; sn], vec![-1i32; sn]);
            let mut geo = vec![0f32; sn * GEO];
            let mut at: Vec<((i32, i32), usize)> = vec![];
            for e in plan {
                let a = match e.as_array() { Some(a) if a.len() >= 3 => a, _ => continue };
                let i = match u2s.get(&vstr(&a[0])) { Some(&i) => i, None => continue };
                let (r, c) = match rc_of(&vstr(&a[1])) { Some(x) => x, None => continue };
                tile[i] = if (0..NR).contains(&r) && (0..NC).contains(&c) { r * NC + c } else { -1 };
                dirs[i] = a[2].as_str().and_then(di).unwrap_or(1);
                match at.iter_mut().find(|x| x.0 == (r, c)) { Some(x) => x.1 = i, None => at.push(((r, c), i)) }
            }
            let at_of_rc = |rc: (i32, i32)| -> i32 { at.iter().find(|x| x.0 == rc).map(|x| x.1 as i32).unwrap_or(-1) };
            for &((r, c), i) in &at {
                let dd = dirs[i];
                let dv = DVEC[dd];
                front[i] = at_of_rc((r + dv.0, c + dv.1)); behind[i] = at_of_rc((r - dv.0, c - dv.1));
                let route = |rr: i32, cc: i32| -> Option<[f32; 3]> { if (0..NR).contains(&rr) && (0..NC).contains(&cc) { Some(f.route[(rr * NC + cc) as usize]) } else { None } };
                let (mut cov_g, mut wsum, mut prog, mut cov_f) = (0f32, 0f32, 0f32, 0f32);
                for &(dr, dc) in &f.rg[i] {
                    let (a, b) = match dd { 0 => (dc, -dr), 1 => (dr, dc), 2 => (-dc, dr), _ => (-dr, -dc) };
                    if let Some(v) = route(r + a, c + b) {
                        if v[0] > 0.0 { cov_g += 1.0; wsum += v[0]; if v[1] > prog { prog = v[1]; } }
                        if v[2] > 0.0 { cov_f += 1.0; }
                    }
                }
                let g0 = route(r, c).filter(|v| v[0] > 0.0);
                let gv = [cov_g / 8.0, wsum / 16.0, prog, cov_f / 8.0, if g0.is_some() { 1.0 } else { 0.0 }, g0.map(|v| v[1]).unwrap_or(0.0), f.rg[i].len() as f32 / 20.0];
                for (k, v) in gv.iter().enumerate() { geo[i * GEO + k] = h16(*v); }
            }
            // terrain of each slot's cell (off the board: none)
            let ter: Vec<u8> = match ter_row { Some(r) => tile.iter().map(|&t| if t >= 0 { r[t as usize] } else { 0 }).collect(), None => vec![] };
            out.push(unsafe {
                match self.isa {
                    #[cfg(target_arch = "x86_64")]
                    IsaKind::Avx512 => sc_avx512(self, &f, &tile, &dirs, &front, &behind, &geo, &ter),
                    #[cfg(target_arch = "x86_64")]
                    IsaKind::Avx2 => sc_avx2(self, &f, &tile, &dirs, &front, &behind, &geo, &ter),
                    #[cfg(target_arch = "aarch64")]
                    IsaKind::Neon => self.forward::<Neon>(&f, &tile, &dirs, &front, &behind, &geo, &ter),
                    _ => self.forward::<Scalar>(&f, &tile, &dirs, &front, &behind, &geo, &ter),
                }
            });
        }
        Ok(out)
    }

    /// scorer_ref.rate's objective of a leader round: share + LEADER_W × the kill-speed head (LEADER_W from the bundle, 0.2 for
    /// v5r-era scorers, 0.5 with the linear leader objective of the ECON_GEN_LABEL_LEADER labels)
    pub fn objective_b(&self, pb: &[f32; 3]) -> f32 { pb[0] + self.net.leader_w * pb[1] }
    /// scorer_ref.rate's objective of a normal round: −LP + LAM × (layers + temp + pos), float32 as torch
    pub fn objective(&self, pn: &[f32; 4], pos: f64) -> f32 {
        let y: Vec<f32> = (0..4).map(|k| pn[k] * self.net.ys[k]).collect();
        -y[0] + self.net.lam * (y[1] + y[2] + pos as f32)
    }

    #[inline(always)]
    unsafe fn forward<I: Isa>(&self, f: &Feats, tile: &[i32], dirs: &[usize], front: &[i32], behind: &[i32], geo: &[f32], ter: &[u8]) -> ([f32; 4], [f32; 3]) {
        let n = &self.net;
        let (d, sn) = (n.d, f.sn);
        let bw = 32 + n.fs;
        let base = |s: usize, row: &mut Vec<f32>| { row.extend_from_slice(&n.idemb[f.sid[s].min(n.nb - 1) * 32..][..32]); row.extend_from_slice(&f.sf[s * n.fs..(s + 1) * n.fs]); };
        let tin = n.tok.0.i();
        let mut px = Vec::with_capacity(sn * tin);
        for s in 0..sn {
            let t0 = px.len();
            base(s, &mut px);
            let ti = if tile[s] < 0 { G } else { tile[s] as usize };
            px.extend_from_slice(&n.temb[ti * 16..][..16]);
            px.extend_from_slice(&n.demb[dirs[s] * 4..][..4]);
            px.push(if ti < G { 1.0 } else { 0.0 });
            px.extend_from_slice(&geo[s * GEO..(s + 1) * GEO]);
            for &nbr in &[front[s], behind[s]] { if nbr >= 0 { base(nbr as usize, &mut px); } else { px.extend(std::iter::repeat(0f32).take(bw)); } }
            debug_assert_eq!(px.len() - t0, tin);
        }
        let nn = 1 + sn;
        let mut x = vec![0f32; nn * d];
        {
            let mut h1 = vec![0f32; sn * d];
            I::gemm(&px, sn, &n.tok.0.w, Some(&n.tok.0.b), &mut h1);
            I::gelu(&mut h1);
            I::gemm(&h1, sn, &n.tok.1.w, Some(&n.tok.1.b), &mut x[d..]);
            // terrain: x = tok(…) + teremb(terrain of the slot's cell)
            if let Some(te) = &n.teremb {
                for s in 0..sn { let k = ter[s] as usize; for (v, w) in x[(1 + s) * d..(2 + s) * d].iter_mut().zip(&te[k * d..(k + 1) * d]) { *v += *w; } }
            }
            let mut gx = Vec::with_capacity(n.glob.0.i());
            gx.extend_from_slice(&f.gl);
            gx.extend_from_slice(&f.ecnt);
            gx.extend_from_slice(&n.semb[f.stage.min(15) * 16..][..16]);
            gx.extend_from_slice(&n.bemb[f.bossid.min(19) * 16..][..16]);
            let mut g1 = vec![0f32; d];
            I::gemm(&gx, 1, &n.glob.0.w, Some(&n.glob.0.b), &mut g1);
            I::gelu(&mut g1);
            I::gemm(&g1, 1, &n.glob.1.w, Some(&n.glob.1.b), &mut x[..d]);
        }
        // encoder: pre-norm layers, ReLU feed-forward, no final norm (nn.TransformerEncoder without norm); padding slots are
        // left out (their keys are masked in torch)
        let (hd, nh) = (d / n.heads, n.heads);
        let inv = (1.0f64 / (hd as f32).sqrt() as f64) as f32;
        let mut a = vec![0f32; nn * d];
        let mut qkv = vec![0f32; nn * 3 * d];
        let mut ctxv = vec![0f32; nn * d];
        let mut o = vec![0f32; nn * d];
        let mut ff = vec![0f32; nn * 4 * d];
        let (mut qh, mut kt, mut vh, mut sc, mut ch) = (vec![0f32; nn * hd], vec![0f32; hd * nn], vec![0f32; nn * hd], vec![0f32; nn * nn], vec![0f32; nn * hd]);
        for l in &n.layers {
            layer_norm(&x, nn, &l.ln1, &mut a);
            I::gemm(&a, nn, &l.qkv.w, Some(&l.qkv.b), &mut qkv);
            for h in 0..nh {
                for t in 0..nn {
                    for e in 0..hd {
                        qh[t * hd + e] = qkv[t * 3 * d + h * hd + e] * inv;
                        kt[e * nn + t] = qkv[t * 3 * d + d + h * hd + e];
                        vh[t * hd + e] = qkv[t * 3 * d + 2 * d + h * hd + e];
                    }
                }
                let kp = Packed::from_kxo(&kt, hd, nn);
                I::gemm(&qh, nn, &kp, None, &mut sc);
                for t in 0..nn { softmax_row::<I>(&mut sc[t * nn..(t + 1) * nn]); }
                let vp = Packed::from_kxo(&vh, nn, hd);
                I::gemm(&sc, nn, &vp, None, &mut ch);
                for t in 0..nn { ctxv[t * d + h * hd..t * d + (h + 1) * hd].copy_from_slice(&ch[t * hd..(t + 1) * hd]); }
            }
            I::gemm(&ctxv, nn, &l.out.w, Some(&l.out.b), &mut o);
            for (xv, ov) in x.iter_mut().zip(&o) { *xv = *ov + *xv; }
            layer_norm(&x, nn, &l.ln2, &mut a);
            I::gemm(&a, nn, &l.ff1.w, Some(&l.ff1.b), &mut ff);
            for v in ff.iter_mut() { if *v < 0.0 { *v = 0.0; } }
            I::gemm(&ff, nn, &l.ff2.w, Some(&l.ff2.b), &mut o);
            for (xv, ov) in x.iter_mut().zip(&o) { *xv = *ov + *xv; }
        }
        // pooled: the global token and the mean over the slots on the board
        let mut pooled = vec![0f32; 2 * d];
        pooled[..d].copy_from_slice(&x[..d]);
        let mut cnt = 0f32;
        for s in 0..sn { if tile[s] >= 0 { cnt += 1.0; for j in 0..d { pooled[d + j] += x[(1 + s) * d + j]; } } }
        let cnt = cnt.max(1.0);
        for j in 0..d { pooled[d + j] /= cnt; }
        let head = |hl: &(Lin, Lin), k: usize| -> Vec<f32> {
            let mut h1 = vec![0f32; d];
            I::gemm(&pooled, 1, &hl.0.w, Some(&hl.0.b), &mut h1);
            I::gelu(&mut h1);
            let mut y = vec![0f32; k];
            I::gemm(&h1, 1, &hl.1.w, Some(&hl.1.b), &mut y);
            y
        };
        let (yn, yb) = (head(&n.head_n, 4), head(&n.head_b, 3));
        ([yn[0], yn[1], yn[2], yn[3]], [yb[0], yb[1], yb[2]])
    }
}
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn sc_avx2(s: &ScorerRs, f: &Feats, t: &[i32], d: &[usize], fr: &[i32], bh: &[i32], g: &[f32], te: &[u8]) -> ([f32; 4], [f32; 3]) { s.forward::<Avx2>(f, t, d, fr, bh, g, te) }
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f,avx2,fma")]
unsafe fn sc_avx512(s: &ScorerRs, f: &Feats, t: &[i32], d: &[usize], fr: &[i32], bh: &[i32], g: &[f32], te: &[u8]) -> ([f32; 4], [f32; 3]) { s.forward::<Avx512>(f, t, d, fr, bh, g, te) }

/// ECON_GEN_SCORER=<bundle>: the process's scorer (loaded on first use; a bad bundle stops the run)
pub fn scorer() -> Option<&'static ScorerRs> {
    static S: std::sync::OnceLock<Option<ScorerRs>> = std::sync::OnceLock::new();
    S.get_or_init(|| {
        let p = std::env::var("ECON_GEN_SCORER").ok().filter(|s| !s.is_empty())?;
        Some(ScorerRs::load(&p).unwrap_or_else(|e| panic!("{}", e)))
    }).as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numpy_default_rng() {
        // numpy 2.4: np.random.default_rng(12345).random(4), default_rng(0).random(2), default_rng(889522291).random(2)
        let mut r = Pcg64::new(12345);
        let v: Vec<f64> = (0..4).map(|_| r.next_f64()).collect();
        assert_eq!(v, vec![0.22733602246716966, 0.31675833970975287, 0.7973654573327341, 0.6762546707509746]);
        let mut r = Pcg64::new(0);
        assert_eq!((r.next_f64(), r.next_f64()), (0.6369616873214543, 0.2697867137638703));
    }
    #[test]
    fn expf_close() {
        for i in -2000..2000 {
            let x = i as f32 * 0.0437;
            let a = expf(x);
            let b = (x as f64).exp() as f32;
            assert_eq!(a, b, "{}", x);
        }
        assert_eq!(expf(-1e9), 0.0);
    }
}
