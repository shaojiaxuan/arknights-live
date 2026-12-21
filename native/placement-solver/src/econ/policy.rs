//! stronghold-rl/econ/full/policy.mjs: loadPolicy + forwardFast (sparse, f64 accumulation in ascending input order,
//! f32 storage — bit-identical to the dense reference) + sample.
use super::cands::Cand;
use super::tabs::Vocab;
use serde_json::Value;

pub struct Lin { pub o: usize, pub i: usize, pub t: Vec<f32>, pub b: Vec<f32> } // t: transposed [in][out]
pub struct Policy {
    pub layers: Vec<Lin>,
    pub v_w: Vec<f32>, pub v_b: f32,
    pub c1s: Lin, pub c1x: Lin, pub c2: Lin,
    pub c3_w: Vec<f32>, pub c3_b: f32,
    pub emb_t: Vec<f32>, pub emb_c: Vec<f32>, pub emb_i: Vec<f32>, pub emb_y: Vec<f32>,
    pub dt: usize, pub dc: usize, pub di: usize, pub dy: usize,
    pub cs: usize, pub is: usize,
    pub chess_static: Vec<Vec<f32>>, pub item_static: Vec<Vec<f32>>,
    pub in_dim: usize,
}

impl Policy {
    pub fn load(path: &str, v: &Vocab) -> Policy {
        let spec: Value = serde_json::from_str(&std::fs::read_to_string(format!("{}.json", path)).expect("policy spec")).unwrap();
        let buf = std::fs::read(path).expect("policy weights");
        let f: Vec<f32> = buf.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
        let mut off = 0usize;
        let mut ts: Vec<(String, Vec<usize>, Vec<f32>)> = vec![];
        for t in spec["tensors"].as_array().unwrap() {
            let name = t[0].as_str().unwrap().to_string();
            let shape: Vec<usize> = t[1].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).collect();
            let n: usize = shape.iter().product();
            ts.push((name, shape, f[off..off + n].to_vec()));
            off += n;
        }
        assert_eq!(off, f.len(), "policy size mismatch");
        let get = |n: &str| ts.iter().find(|x| x.0 == n).map(|x| (x.1.clone(), x.2.clone()));
        let tr = |w: (Vec<usize>, Vec<f32>), b: Vec<f32>| { let (o, i) = (w.0[0], w.0[1]); let mut t = vec![0f32; o * i]; for j in 0..o { for k in 0..i { t[k * o + j] = w.1[j * i + k]; } } Lin { o, i, t, b } };
        let mut layers = vec![];
        let mut l = 0;
        while let Some(w) = get(&format!("s{}.w", l)) { let b = get(&format!("s{}.b", l)).unwrap().1; layers.push(tr(w, b)); l += 1; }
        let in_dim = layers[0].i;
        let (vw, vb) = (get("v.w").unwrap().1, get("v.b").unwrap().1[0]);
        let c1s = tr(get("c1s.w").unwrap(), get("c1.b").unwrap().1);
        let c1x = tr(get("c1x.w").unwrap(), vec![]);
        let c2 = tr(get("c2.w").unwrap(), get("c2.b").unwrap().1);
        let (et, ec, ei, ey) = (get("embT").unwrap(), get("embC").unwrap(), get("embI").unwrap(), get("embY").unwrap());
        // ECON_CMD_CAND=1 offers T_CMD = 13: embT needs 14 rows (rl/widen_cmd.py)
        if super::cands::cmd_cand() && et.0[0] <= super::cands::T_CMD as usize { panic!("{}: ECON_CMD_CAND=1 needs {} candidate-type rows (T_CMD = {}), the net has {}: widen it with rl/widen_cmd.py", path, super::cands::T_CMD + 1, super::cands::T_CMD, et.0[0]); }
        // policy.mjs loadPolicy: the dyn width the net reads must be the candidates' (48, or 92 with ECON_MORPHFEAT=1)
        let dyn_net = c1x.i as i64 - (et.0[1] + 2 * (ec.0[1] + v.cs) + ei.0[1] + v.is + ey.0[1]) as i64;
        if dyn_net != super::cands::dyn_w() as i64 {
            panic!("{}: the net reads {} dyn features, the candidates carry {}: ECON_MORPHFEAT=1 needs a net widened by rl/widen_morph.py (and such a net needs ECON_MORPHFEAT=1)", path, dyn_net, super::cands::dyn_w());
        }
        Policy {
            layers, v_w: vw, v_b: vb, c1s, c1x, c2, c3_w: get("c3.w").unwrap().1, c3_b: get("c3.b").unwrap().1[0],
            dt: et.0[1], dc: ec.0[1], di: ei.0[1], dy: ey.0[1], emb_t: et.1, emb_c: ec.1, emb_i: ei.1, emb_y: ey.1,
            cs: v.cs, is: v.is,
            chess_static: v.chess_static.iter().map(|r| r.iter().map(|x| *x as f32).collect()).collect(),
            item_static: v.item_static.iter().map(|r| r.iter().map(|x| *x as f32).collect()).collect(),
            in_dim,
        }
    }
}

/// forwardFast in two builds of one body (`fwd_variant!`): the accumulator type A and the register block BLK.
/// - `f64v` (default): f64 accumulation, BLK 16 — bit-identical to policy.mjs (the JS reference and every comparison).
/// - `f32v` (SH_FWD32=1): f32 accumulation, BLK 64. The weights are stored as f32 and trained in f32; f32 sums differ from
///   the f64 ones at rounding level (stronghold-rl NOTES 2026-11-30: 2997/3000 sampled games identical, greedy 1000/1000).
///   BLK 64 because 16 f32 accumulators fill only 4 vector registers and the adds stall on their latency (f32 BLK 16 is
///   slower than f64 BLK 16).
macro_rules! fwd_variant { ($m:ident, $A:ty, $BLK:expr) => { mod $m {
use super::{Cand, Lin, Policy};
type A = $A;
const BLK: usize = $BLK;
/// sparseLinear: y = act(init + W·x) over the nonzero inputs (ascending), f64 accumulation, f32 result.
/// Register-blocked: BLK outputs at a time stay in registers while the nonzero inputs are added in ascending order, so
/// every output sees exactly the reference's sequence of f64 operations (bit-identical, no FMA).
fn sparse_linear(l: &Lin, init: &[f32], x: &[f32], relu: bool, nz: &mut Vec<(usize, A)>, y: &mut Vec<f32>) {
    nz.clear();
    for (k, &xv) in x.iter().enumerate() { if xv != 0.0 { nz.push((k, xv as A)); } }
    let o = l.o;
    y.clear(); y.resize(o, 0.0);
    let act = |s: A| if relu && s < 0.0 { 0.0 } else { s as f32 };
    let mut j0 = 0;
    while j0 + BLK <= o {
        let mut a = [0.0 as A; BLK];
        for j in 0..BLK { a[j] = init[j0 + j] as A; }
        for &(k, xv) in nz.iter() {
            let row: &[f32; BLK] = l.t[k * o + j0..k * o + j0 + BLK].try_into().unwrap();
            for j in 0..BLK { a[j] += (row[j] as A) * xv; }
        }
        for j in 0..BLK { y[j0 + j] = act(a[j]); }
        j0 += BLK;
    }
    for j in j0..o {
        let mut s = init[j] as A;
        for &(k, xv) in nz.iter() { s += (l.t[k * o + j] as A) * xv; }
        y[j] = act(s);
    }
}

/// add the nonzero inputs x[k], k in [k0, k1) ascending, to the f64 accumulators (register-blocked like sparse_linear:
/// each output sees the same sequence of operations as one ascending pass over all of x)
fn accumulate(l: &Lin, acc: &mut [A], x: &[f32], k0: usize, k1: usize, nz: &mut Vec<(usize, A)>) {
    nz.clear();
    for k in k0..k1 { let xv = x[k]; if xv != 0.0 { nz.push((k, xv as A)); } }
    if nz.is_empty() { return; }
    let o = l.o;
    let mut j0 = 0;
    while j0 + BLK <= o {
        let mut a: [A; BLK] = acc[j0..j0 + BLK].try_into().unwrap();
        for &(k, xv) in nz.iter() {
            let row: &[f32; BLK] = l.t[k * o + j0..k * o + j0 + BLK].try_into().unwrap();
            for j in 0..BLK { a[j] += (row[j] as A) * xv; }
        }
        acc[j0..j0 + BLK].copy_from_slice(&a);
        j0 += BLK;
    }
    for j in j0..o { let mut s = acc[j]; for &(k, xv) in nz.iter() { s += (l.t[k * o + j] as A) * xv; } acc[j] = s; }
}

pub struct Work {
    acc: Vec<(usize, A)>, a: Vec<f32>, b: Vec<f32>, x: Vec<f32>, h1: Vec<f32>, h2: Vec<f32>, hs: Vec<f32>,
    /// c1x prefix accumulators of this step: (segment level, packed ids) → arena slot
    pre: std::collections::HashMap<(u8, u64), usize>, arena: Vec<A>, cur: Vec<A>,
}
impl Work { pub fn new() -> Work { Work { acc: vec![], a: vec![], b: vec![], x: vec![], h1: vec![], h2: vec![], hs: vec![], pre: Default::default(), arena: vec![], cur: vec![] } } }

/// forwardFast(pol, obs, cands) → (logits f32, value f32).
/// The candidate input is [embT(t) | embC(a) chess(a) | embC(b) chess(b) | embI(i) item(i) | embY(y) | dyn], added in
/// ascending input order onto hs: the accumulator at a segment boundary depends only on hs and the ids before it, so
/// candidates of one step that share a prefix (t), (t,a), … (t,a,b,i,y) reuse it — the same f64 operations per output.
pub fn forward(p: &Policy, w: &mut Work, obs: &[f32], cands: &[Cand]) -> (Vec<f32>, f32) {
    w.a.clear(); w.a.extend_from_slice(obs);
    for l in &p.layers { let (a, b) = (&w.a, &mut w.b); sparse_linear(l, &l.b, a, true, &mut w.acc, b); std::mem::swap(&mut w.a, &mut w.b); }
    // value = linear(v.w, v.b, s) (dense, f64, f32 result)
    let mut s = p.v_b as A;
    for (k, &xv) in w.a.iter().enumerate() { s += (p.v_w[k] as A) * (xv as A); }
    let value = s as f32;
    let (a, hs) = (&w.a, &mut w.hs);
    sparse_linear(&p.c1s, &p.c1s.b, a, false, &mut w.acc, hs);
    let xdim = p.c1x.i;
    let o1 = p.c1x.o;
    let bounds = [0, p.dt, p.dt + p.dc + p.cs, p.dt + 2 * (p.dc + p.cs), p.dt + 2 * (p.dc + p.cs) + p.di + p.is, p.dt + 2 * (p.dc + p.cs) + p.di + p.is + p.dy];
    w.pre.clear(); w.arena.clear();
    let mut logits = Vec::with_capacity(cands.len());
    for c in cands {
        w.x.clear(); w.x.resize(xdim, 0.0);
        let mut o = 0;
        w.x[o..o + p.dt].copy_from_slice(&p.emb_t[c.t as usize * p.dt..(c.t as usize + 1) * p.dt]); o += p.dt;
        for id in [c.a, c.b] {
            if id > 0 {
                let id = id as usize;
                w.x[o..o + p.dc].copy_from_slice(&p.emb_c[id * p.dc..(id + 1) * p.dc]);
                w.x[o + p.dc..o + p.dc + p.cs].copy_from_slice(&p.chess_static[id - 1][..p.cs]);
            }
            o += p.dc + p.cs;
        }
        if c.i > 0 {
            let id = c.i as usize;
            w.x[o..o + p.di].copy_from_slice(&p.emb_i[id * p.di..(id + 1) * p.di]);
            w.x[o + p.di..o + p.di + p.is].copy_from_slice(&p.item_static[id - 1][..p.is]);
        }
        o += p.di + p.is;
        w.x[o..o + p.dy].copy_from_slice(&p.emb_y[c.y as usize * p.dy..(c.y as usize + 1) * p.dy]); o += p.dy;
        let dv = c.dyv(); w.x[o..o + dv.len()].copy_from_slice(dv);
        // packed ids per prefix level 1..=5: t | a | b | i | y
        let ids = [c.t as u64, c.a as u64, c.b as u64, c.i as u64, c.y as u64];
        let shift = [56u32, 40, 24, 8, 0];
        let mut keys = [0u64; 6];
        { let mut k = 0u64; for lv in 1..=5 { k |= ids[lv - 1] << shift[lv - 1]; keys[lv] = k; } }
        // deepest cached prefix
        let mut lv0 = 0;
        for lv in (1..=5).rev() { if let Some(&slot) = w.pre.get(&(lv as u8, keys[lv])) { lv0 = lv; w.cur.clear(); w.cur.extend_from_slice(&w.arena[slot * o1..(slot + 1) * o1]); break; } }
        if lv0 == 0 { w.cur.clear(); w.cur.extend(w.hs.iter().map(|&v| v as A)); }
        for lv in lv0 + 1..=5 {
            accumulate(&p.c1x, &mut w.cur, &w.x, bounds[lv - 1], bounds[lv], &mut w.acc);
            let slot = w.arena.len() / o1;
            w.arena.extend_from_slice(&w.cur);
            w.pre.insert((lv as u8, keys[lv]), slot);
        }
        accumulate(&p.c1x, &mut w.cur, &w.x, bounds[5], xdim, &mut w.acc);
        w.h1.clear(); w.h1.extend(w.cur.iter().map(|&s| if s < 0.0 { 0.0 } else { s as f32 }));
        let (h1, h2) = (&w.h1, &mut w.h2);
        sparse_linear(&p.c2, &p.c2.b, h1, true, &mut w.acc, h2);
        let mut s = p.c3_b as A;
        for (k, &v) in w.h2.iter().enumerate() { s += (p.c3_w[k] as A) * (v as A); }
        logits.push(s as f32);
    }
    (logits, value)
}
} } }
fwd_variant!(f64v, f64, 16);
fwd_variant!(f32v, f32, 64);

/// SH_FWD32=1: the f32 forward (read once per process)
pub fn fwd32() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("SH_FWD32").map(|v| v == "1").unwrap_or(false))
}
/// the forward's scratch buffers (one variant is used per process: fwd32())
pub struct Fwd { w64: f64v::Work, w32: f32v::Work, pub attn: super::attn::AttnWork }
impl Fwd { pub fn new() -> Fwd { Fwd { w64: f64v::Work::new(), w32: f32v::Work::new(), attn: Default::default() } } }
/// forwardFast(pol, obs, cands) → (logits f32, value f32): f64 (bit-identical to JS) unless SH_FWD32=1
pub fn forward(p: &Policy, w: &mut Fwd, obs: &[f32], cands: &[Cand]) -> (Vec<f32>, f32) {
    if fwd32() { f32v::forward(p, &mut w.w32, obs, cands) } else { f64v::forward(p, &mut w.w64, obs, cands) }
}

/// sample(logits, rnd, greedy) → (a, logp f64)
pub fn sample(logits: &[f32], rnd: &mut dyn FnMut() -> f64, greedy: bool) -> (usize, f64) {
    let mut mx = f64::NEG_INFINITY;
    for &v in logits { if (v as f64) > mx { mx = v as f64; } }
    let p: Vec<f64> = logits.iter().map(|&v| crate::jsmath::exp(v as f64 - mx)).collect();
    let mut z = 0.0; for &x in &p { z += x; }
    let mut a = 0usize;
    if greedy { let mut bv = -1.0; for (i, &x) in p.iter().enumerate() { if x > bv { bv = x; a = i; } } }
    else { let mut u = rnd() * z; for (i, &x) in p.iter().enumerate() { u -= x; a = i; if u <= 0.0 { break; } } }
    (a, crate::jsmath::log(p[a] / z))
}
