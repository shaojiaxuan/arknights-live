//! The attention economy net's forward (stronghold-rl econ/full/attn/model.py AttnNet, exported by attn/export.py): token
//! embeddings → pre-norm transformer → value and candidate logits. f32 throughout; matches PyTorch to rounding level
//! (`sh_env attn-check`). Weights: `<net>` (f32 LE) + `<net>.json` {"kind": "attn", config, "tensors": [[name, shape], …]}.
//! Every int column goes through the spec's `off` table (embedding row = off[type][column] + value; −1 = the net does not
//! read the column): a net exported before a section existed — 'hcboss' (global column 5), 'stage' (global column 6,
//! SH_MAP_FEAT) — ignores that column, and the float columns it never trained on are zeroed by attn/zero_inputs.py.
//! 联合模拟 (2026-12-16): a net exported with the teammate pathway (spec "team", tensors tm_board / tm_lin / tm_proj) adds
//! tm_proj(Σ_j u_j + tm_lin(features_j)) to the global token before the encoder when the step carries the team input (Toks.tm,
//! crate::econ::team); without either, the forward is the one before. tm_proj starts at zero (model.py), so a widened net plays
//! as the net it came from.
use super::cands::Cand;
use super::team::{Team, TM_F, TM_N, TM_UI, TM_UNITS};
use super::tokens::{Toks, TF, TI};
use serde_json::Value;

const NTYPE: usize = 5;
const EPS: f32 = 1e-5;

/// y = W x + b with W stored transposed (in × out) so the inner loop is an axpy over the outputs
pub struct Lin { pub i: usize, pub o: usize, pub t: Vec<f32>, pub b: Vec<f32> }
impl Lin {
    fn new(w: &(Vec<usize>, Vec<f32>), b: Option<&(Vec<usize>, Vec<f32>)>) -> Lin {
        let (o, i) = (w.0[0], w.0[1]);
        let mut t = vec![0f32; o * i];
        for j in 0..o { for k in 0..i { t[k * o + j] = w.1[j * i + k]; } }
        Lin { i, o, t, b: b.map(|b| b.1.clone()).unwrap_or_else(|| vec![0.0; o]) }
    }
    /// rows of x (n × i) → y (n × o); the kernel is built twice: AVX2 (8 lanes, picked at run time on x86_64) and the baseline
    fn fwd(&self, x: &[f32], n: usize, y: &mut Vec<f32>) {
        y.clear(); y.resize(n * self.o, 0.0);
        for r in 0..n { y[r * self.o..(r + 1) * self.o].copy_from_slice(&self.b); }
        #[cfg(target_arch = "x86_64")]
        { if std::is_x86_feature_detected!("avx2") { unsafe { lin_avx2(&self.t, self.i, self.o, x, n, y) }; return; } }
        lin_kernel(&self.t, self.i, self.o, x, n, y);
    }
}
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn lin_avx2(t: &[f32], i: usize, o: usize, x: &[f32], n: usize, y: &mut [f32]) { lin_kernel(t, i, o, x, n, y) }
/// y += x · t (t: i × o), four rows at a time so each weight row is read once per block; no reassociation, so every build
/// gives the same sums
#[inline(always)]
fn lin_kernel(t: &[f32], i: usize, o: usize, x: &[f32], n: usize, y: &mut [f32]) {
    let mut r = 0;
    while r + 4 <= n {
        let (y0, rest) = y[r * o..(r + 4) * o].split_at_mut(o);
        let (y1, rest) = rest.split_at_mut(o);
        let (y2, y3) = rest.split_at_mut(o);
        for k in 0..i {
            let (a0, a1, a2, a3) = (x[r * i + k], x[(r + 1) * i + k], x[(r + 2) * i + k], x[(r + 3) * i + k]);
            if a0 == 0.0 && a1 == 0.0 && a2 == 0.0 && a3 == 0.0 { continue; }
            let w = &t[k * o..(k + 1) * o];
            for j in 0..o { let wv = w[j]; y0[j] += a0 * wv; y1[j] += a1 * wv; y2[j] += a2 * wv; y3[j] += a3 * wv; }
        }
        r += 4;
    }
    for r in r..n {
        let yr = &mut y[r * o..(r + 1) * o];
        for k in 0..i {
            let xv = x[r * i + k];
            if xv == 0.0 { continue; }
            let w = &t[k * o..(k + 1) * o];
            for (a, &wv) in yr.iter_mut().zip(w) { *a += xv * wv; }
        }
    }
}
pub struct Ln { w: Vec<f32>, b: Vec<f32> }
impl Ln {
    fn apply(&self, x: &[f32], n: usize, y: &mut Vec<f32>) {
        let d = self.w.len();
        y.clear(); y.resize(n * d, 0.0);
        for r in 0..n {
            let xr = &x[r * d..(r + 1) * d];
            let m = xr.iter().sum::<f32>() / d as f32;
            let v = xr.iter().map(|&a| (a - m) * (a - m)).sum::<f32>() / d as f32;
            let s = 1.0 / (v + EPS).sqrt();
            for k in 0..d { y[r * d + k] = (xr[k] - m) * s * self.w[k] + self.b[k]; }
        }
    }
}
struct Layer { ln1: Ln, qkv: Lin, out: Lin, ln2: Ln, f1: Lin, f2: Lin }

pub struct AttnNet {
    pub d: usize, pub heads: usize, pub dyn_w: usize,
    emb: Vec<f32>, temb: Vec<f32>, fproj: Lin, off: [[i32; TI]; NTYPE], chess_off: usize, item_off: usize,
    layers: Vec<Layer>, ln: Ln, v1: Lin, v2: Lin,
    ctemb: Vec<f32>, yemb: Vec<f32>, la: Lin, lb: Lin, li: Lin, ldyn: Lin, q1: Lin, q2: Lin, qln: Ln, xq: Lin, xk: Lin, xv: Lin, xout: Lin,
    oln: Ln, o1: Lin, o2: Lin,
    /// 联合模拟's teammate pathway (crate::econ::team; spec "team"): tm_board (d), tm_lin (TM_F → d), tm_proj (d → d); None: a net without it
    team: Option<(Vec<f32>, Lin, Lin)>,
    /// SH_POOL_FEAT's input (crate::econ::tokens pool_feat; tensor pool_emb.weight, NTYPE × d): token t gets p_t · pool_emb[type]; None: a net without it
    pool: Option<Vec<f32>>,
}

/// 0.5 x (1 + erf(x / √2)) (PyTorch's exact GELU); erf by Abramowitz–Stegun 7.1.28 (|error| ≤ 3e-7, no exp: four squarings)
fn gelu(x: f32) -> f32 {
    let z = (x * std::f32::consts::FRAC_1_SQRT_2).abs();
    let p = 1.0 + z * (0.0705230784 + z * (0.0422820123 + z * (0.0092705272 + z * (0.0001520143 + z * (0.0002765672 + z * 0.0000430638)))));
    let p2 = p * p; let p4 = p2 * p2; let p8 = p4 * p4; let p16 = p8 * p8;
    let e = 1.0 - 1.0 / p16;
    0.5 * x * (1.0 + if x < 0.0 { -e } else { e })
}
fn symlog(x: f32) -> f32 { x.signum() * x.abs().ln_1p() }
/// the f16 rounding the training samples went through (tf.f16, cd.f16): the net sees the inputs it was trained on
fn h16(x: f32) -> f32 { half::f16::from_f32(x).to_f32() }

/// multi-head attention of queries q (nq × d) over keys / values k, v (nk × d), all already projected → o (nq × d)
fn mha(q: &[f32], k: &[f32], v: &[f32], nq: usize, nk: usize, d: usize, heads: usize, o: &mut Vec<f32>, s: &mut Vec<f32>) {
    let hd = d / heads;
    let sc = 1.0 / (hd as f32).sqrt();
    o.clear(); o.resize(nq * d, 0.0);
    s.clear(); s.resize(nk, 0.0);
    for h in 0..heads {
        for i in 0..nq {
            let qi = &q[i * d + h * hd..i * d + (h + 1) * hd];
            let mut mx = f32::NEG_INFINITY;
            for j in 0..nk {
                let kj = &k[j * d + h * hd..j * d + (h + 1) * hd];
                let mut a = 0f32; for t in 0..hd { a += qi[t] * kj[t]; }
                s[j] = a * sc; if s[j] > mx { mx = s[j]; }
            }
            let mut z = 0f32; for j in 0..nk { s[j] = (s[j] - mx).exp(); z += s[j]; }
            let oi = &mut o[i * d + h * hd..i * d + (h + 1) * hd];
            for j in 0..nk {
                let p = s[j] / z;
                let vj = &v[j * d + h * hd..j * d + (h + 1) * hd];
                for t in 0..hd { oi[t] += p * vj[t]; }
            }
        }
    }
}

#[derive(Default)]
pub struct AttnWork { x: Vec<f32>, y: Vec<f32>, z: Vec<f32>, qkv: Vec<f32>, q: Vec<f32>, k: Vec<f32>, v: Vec<f32>, a: Vec<f32>, s: Vec<f32>, c: Vec<f32>, e: Vec<f32> }

impl AttnNet {
    pub fn is_attn(path: &str) -> bool {
        std::fs::read_to_string(format!("{}.json", path)).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).map(|v| v["kind"] == "attn").unwrap_or(false)
    }
    /// the net reads the 联合模拟 teammate input (crate::econ::team)
    pub fn has_team(&self) -> bool { self.team.is_some() }
    pub fn load(path: &str) -> AttnNet {
        let spec: Value = serde_json::from_str(&std::fs::read_to_string(format!("{}.json", path)).expect("attn spec")).unwrap();
        let buf = std::fs::read(path).expect("attn weights");
        let f: Vec<f32> = buf.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
        let mut off = 0usize;
        let mut ts: std::collections::HashMap<String, (Vec<usize>, Vec<f32>)> = Default::default();
        for t in spec["tensors"].as_array().unwrap() {
            let name = t[0].as_str().unwrap().to_string();
            let shape: Vec<usize> = t[1].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).collect();
            let n: usize = shape.iter().product::<usize>().max(1);
            ts.insert(name, (shape, f[off..off + n].to_vec()));
            off += n;
        }
        assert_eq!(off, f.len(), "attn net size mismatch");
        let g = |n: &str| ts.get(n).unwrap_or_else(|| panic!("attn net: no tensor {}", n));
        let lin = |n: &str| Lin::new(g(&format!("{}.weight", n)), ts.get(&format!("{}.bias", n)));
        let ln = |n: &str| Ln { w: g(&format!("{}.weight", n)).1.clone(), b: g(&format!("{}.bias", n)).1.clone() };
        let u = |k: &str| spec[k].as_u64().unwrap_or_else(|| panic!("attn spec: no {}", k)) as usize;
        let (d, heads, nl) = (u("d"), u("heads"), u("layers"));
        // ECON_CMD_CAND=1 offers T_CMD = 13: the candidate-type table must have that row (the attention nets carry 16 rows, the
        // unused ones at their init: rl/widen_cmd.py sets row 13)
        let nct = g("ctemb.weight").0[0];
        if super::cands::cmd_cand() && nct <= super::cands::T_CMD as usize { panic!("{}: ECON_CMD_CAND=1 needs {} candidate-type rows (T_CMD = {}), the net has {}: widen it with rl/widen_cmd.py", path, super::cands::T_CMD + 1, super::cands::T_CMD, nct); }
        let mut offt = [[-1i32; TI]; NTYPE];
        for (t, row) in spec["off"].as_array().unwrap().iter().enumerate() { for (c, x) in row.as_array().unwrap().iter().enumerate() { offt[t][c] = x.as_i64().unwrap() as i32; } }
        // the teammate pathway (attn/model.py team=True): its sizes must be this build's
        let team = if ts.contains_key("tm_proj.weight") {
            let t = &spec["team"];
            let want = [("n", TM_N), ("units", TM_UNITS), ("ui", TM_UI), ("f", TM_F)];
            for (k, v) in want { if t[k].as_u64() != Some(v as u64) { panic!("{}: the net's team input {} = {}, this build has {}", path, k, t[k], v); } }
            Some((g("tm_board").1.clone(), lin("tm_lin"), lin("tm_proj")))
        } else { None };
        let layers = (0..nl).map(|l| {
            let p = format!("enc.layers.{}", l);
            Layer { ln1: ln(&format!("{}.norm1", p)), qkv: Lin::new(g(&format!("{}.self_attn.in_proj_weight", p)), ts.get(&format!("{}.self_attn.in_proj_bias", p))),
                out: lin(&format!("{}.self_attn.out_proj", p)), ln2: ln(&format!("{}.norm2", p)), f1: lin(&format!("{}.linear1", p)), f2: lin(&format!("{}.linear2", p)) }
        }).collect();
        // the cross-attention's in_proj (3d × d) as its query / key / value linears
        let xpart = |p: usize| {
            let (w, b) = (g("xattn.in_proj_weight"), g("xattn.in_proj_bias"));
            Lin::new(&(vec![d, d], w.1[p * d * d..(p + 1) * d * d].to_vec()), Some(&(vec![d], b.1[p * d..(p + 1) * d].to_vec())))
        };
        AttnNet {
            d, heads, dyn_w: u("dyn"),
            emb: g("emb.weight").1.clone(), temb: g("temb.weight").1.clone(), fproj: lin("fproj"), off: offt,
            chess_off: u("chess_off"), item_off: u("item_off"),
            layers, ln: ln("ln"), v1: lin("vhead.0"), v2: lin("vhead.2"),
            ctemb: g("ctemb.weight").1.clone(), yemb: g("yemb.weight").1.clone(), la: lin("la"), lb: lin("lb"), li: lin("li"), ldyn: lin("ldyn"),
            q1: lin("qmlp.0"), q2: lin("qmlp.2"), qln: ln("qln"),
            xq: xpart(0), xk: xpart(1), xv: xpart(2), xout: lin("xattn.out_proj"),
            oln: ln("out.0"), o1: lin("out.1"), o2: lin("out.3"),
            team, pool: ts.get("pool_emb.weight").map(|t| { assert_eq!(t.0, vec![NTYPE, d], "{}: pool_emb.weight shape", path); t.1.clone() }),
        }
    }

    fn row<'a>(t: &'a [f32], d: usize, r: usize) -> &'a [f32] { &t[r * d..(r + 1) * d] }

    /// (candidate logits, value) for one decision: its tokens (ids `ti` n × TI, features `tf` n × TF, pointers per
    /// candidate) and candidates
    pub fn forward(&self, w: &mut AttnWork, ti: &[i16], tf: &[f32], ptr: &[[i16; 2]], cands: &[Cand], tm: Option<&Team>, pool: Option<&[f32]>) -> (Vec<f32>, f32) {
        let d = self.d;
        let n = ti.len() / TI;
        // ---- token embeddings
        let mut x = std::mem::take(&mut w.x);
        x.clear(); x.resize(n * d, 0.0);
        let mut fin = std::mem::take(&mut w.e);
        fin.clear(); fin.resize(n * NTYPE * TF, 0.0);
        for t in 0..n {
            let ty = (ti[t * TI] as usize).min(NTYPE - 1);
            let xr = &mut x[t * d..(t + 1) * d];
            for (a, &b) in xr.iter_mut().zip(Self::row(&self.temb, d, ty)) { *a += b; }
            for c in 0..TI {
                let (o, v) = (self.off[ty][c], ti[t * TI + c]);
                if o >= 0 && v > 0 { for (a, &b) in xr.iter_mut().zip(Self::row(&self.emb, d, (o + v as i32) as usize)) { *a += b; } }
            }
            for k in 0..TF { fin[t * NTYPE * TF + ty * TF + k] = symlog(h16(tf[t * TF + k])); }
        }
        self.fproj.fwd(&fin, n, &mut w.y);
        for (a, &b) in x.iter_mut().zip(&w.y) { *a += b; }
        w.e = fin;
        // ---- SH_POOL_FEAT: p_t · pool_emb[type] (the value as tp.f16 stores it), when the net has pool_emb and the step the input
        if let (Some(pw), Some(p)) = (&self.pool, pool) {
            for t in 0..n {
                let v = h16(p[t]);
                if v == 0.0 { continue; }
                let ty = (ti[t * TI] as usize).min(NTYPE - 1);
                for (a, &b) in x[t * d..(t + 1) * d].iter_mut().zip(Self::row(pw, d, ty)) { *a += v * b; }
            }
        }
        // ---- 联合模拟: the teammates (crate::econ::team) into the global token, when the net has the pathway and the step the input
        if let (Some((board, tl, tp)), Some(t)) = (&self.team, tm) {
            let fin: Vec<f32> = t.f.iter().map(|&v| h16(v)).collect();
            let mut s = Vec::new();
            tl.fwd(&fin, TM_N, &mut s);
            let mut sum = vec![0f32; d];
            let mut v = vec![0f32; d];
            for j in 0..TM_N {
                let mut u = vec![0f32; d]; let mut nu = 0usize;
                for k in 0..TM_UNITS {
                    let r = &t.u[(j * TM_UNITS + k) * TM_UI..(j * TM_UNITS + k + 1) * TM_UI];
                    if r[0] <= 0 { continue; }
                    nu += 1;
                    v.copy_from_slice(Self::row(&self.emb, d, self.chess_off + r[0] as usize));
                    for &it in &r[1..4] { if it > 0 { for (a, &b) in v.iter_mut().zip(Self::row(&self.emb, d, self.item_off + it as usize)) { *a += b; } } }
                    let ob = r[4] as f32;
                    for (a, &b) in v.iter_mut().zip(board) { *a += ob * b; }
                    for (a, &b) in u.iter_mut().zip(&v) { *a += b; }
                }
                let nf = nu.max(1) as f32;
                for k in 0..d { sum[k] += u[k] / nf + s[j * d + k]; }
            }
            let mut add = Vec::new();
            tp.fwd(&sum, 1, &mut add);
            for (a, &b) in x[..d].iter_mut().zip(&add) { *a += b; }
        }
        // ---- encoder (pre-norm)
        for l in &self.layers {
            l.ln1.apply(&x, n, &mut w.y);
            l.qkv.fwd(&w.y, n, &mut w.qkv);
            w.q.clear(); w.k.clear(); w.v.clear();
            for t in 0..n { let r = &w.qkv[t * 3 * d..(t + 1) * 3 * d]; w.q.extend_from_slice(&r[..d]); w.k.extend_from_slice(&r[d..2 * d]); w.v.extend_from_slice(&r[2 * d..]); }
            mha(&w.q, &w.k, &w.v, n, n, d, self.heads, &mut w.a, &mut w.s);
            l.out.fwd(&w.a, n, &mut w.z);
            for (a, &b) in x.iter_mut().zip(&w.z) { *a += b; }
            l.ln2.apply(&x, n, &mut w.y);
            l.f1.fwd(&w.y, n, &mut w.z);
            for a in w.z.iter_mut() { *a = gelu(*a); }
            l.f2.fwd(&w.z, n, &mut w.y);
            for (a, &b) in x.iter_mut().zip(&w.y) { *a += b; }
        }
        let mut h = Vec::new();
        self.ln.apply(&x, n, &mut h);
        w.x = x;
        // ---- value: global ⊕ mean of the units ⊕ units / 10
        let mut vin = vec![0f32; 2 * d + 1];
        vin[..d].copy_from_slice(&h[..d]);
        let units: Vec<usize> = (0..n).filter(|&t| ti[t * TI] == 1).collect();
        for &t in &units { for k in 0..d { vin[d + k] += h[t * d + k]; } }
        if !units.is_empty() { for k in 0..d { vin[d + k] /= units.len() as f32; } }
        vin[2 * d] = units.len() as f32 / 10.0;
        self.v1.fwd(&vin, 1, &mut w.y);
        for a in w.y.iter_mut() { *a = gelu(*a); }
        let mut vo = Vec::new();
        self.v2.fwd(&w.y, 1, &mut vo);
        let value = vo[0];
        // ---- candidates
        let kc = cands.len();
        let mut lg = vec![0f32; kc];
        if kc == 0 { return (lg, value); }
        let zero = vec![0f32; d];
        let erow = |sec: usize, v: u16| -> &[f32] { if v > 0 { Self::row(&self.emb, d, sec + v as usize) } else { &zero } };
        // la · ch(cA), lb · ch(cB), li · it(cI), ldyn · symlog(dyn) as four batched linears
        let mut ea = vec![0f32; kc * d]; let mut eb = vec![0f32; kc * d]; let mut ei = vec![0f32; kc * d];
        let mut dy = vec![0f32; kc * self.dyn_w];
        for (j, c) in cands.iter().enumerate() {
            ea[j * d..(j + 1) * d].copy_from_slice(erow(self.chess_off, c.a));
            eb[j * d..(j + 1) * d].copy_from_slice(erow(self.chess_off, c.b));
            ei[j * d..(j + 1) * d].copy_from_slice(erow(self.item_off, c.i));
            for (k, &v) in c.dy[..self.dyn_w].iter().enumerate() { dy[j * self.dyn_w + k] = symlog(h16(v)); }
        }
        let mut q0 = Vec::new(); let mut tmp = Vec::new();
        self.la.fwd(&ea, kc, &mut q0);
        self.lb.fwd(&eb, kc, &mut tmp); for (a, &b) in q0.iter_mut().zip(&tmp) { *a += b; }
        self.li.fwd(&ei, kc, &mut tmp); for (a, &b) in q0.iter_mut().zip(&tmp) { *a += b; }
        self.ldyn.fwd(&dy, kc, &mut tmp); for (a, &b) in q0.iter_mut().zip(&tmp) { *a += b; }
        let mut qin = vec![0f32; kc * 4 * d];
        for (j, c) in cands.iter().enumerate() {
            let r = &mut qin[j * 4 * d..(j + 1) * 4 * d];
            for k in 0..d { r[k] = q0[j * d + k] + self.ctemb[c.t as usize * d + k] + self.yemb[c.y as usize * d + k]; }
            for (s, p) in ptr[j].iter().enumerate() { if *p >= 0 { r[(1 + s) * d..(2 + s) * d].copy_from_slice(Self::row(&h, d, *p as usize)); } }
            r[3 * d..].copy_from_slice(&h[..d]);
        }
        self.q1.fwd(&qin, kc, &mut tmp);
        for a in tmp.iter_mut() { *a = gelu(*a); }
        self.q2.fwd(&tmp, kc, &mut w.z);
        let mut q = Vec::new();
        self.qln.apply(&w.z, kc, &mut q);
        // cross-attention: queries from the candidates, keys / values from the tokens
        self.xq.fwd(&q, kc, &mut w.q); self.xk.fwd(&h, n, &mut w.k); self.xv.fwd(&h, n, &mut w.v);
        mha(&w.q, &w.k, &w.v, kc, n, d, self.heads, &mut w.a, &mut w.s);
        self.xout.fwd(&w.a, kc, &mut w.c);
        for (a, &b) in q.iter_mut().zip(&w.c) { *a += b; }
        self.oln.apply(&q, kc, &mut w.z);
        self.o1.fwd(&w.z, kc, &mut tmp);
        for a in tmp.iter_mut() { *a = gelu(*a); }
        self.o2.fwd(&tmp, kc, &mut w.y);
        lg.copy_from_slice(&w.y[..kc]);
        (lg, value)
    }
}

/// forward on an SH_TOK token set (crate::econ::tokens::Toks)
pub fn forward_toks(net: &AttnNet, w: &mut AttnWork, tk: &Toks, cands: &[Cand]) -> (Vec<f32>, f32) { net.forward(w, &tk.i, &tk.f, &tk.ptr, cands, tk.tm.as_deref(), if tk.p.is_empty() { None } else { Some(&tk.p) }) }
