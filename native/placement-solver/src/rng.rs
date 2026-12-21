//! The remake's seeded PRNG (server/sim/rng.js: mulberry32 + helpers), deriveSeed, and the env's LCG streams.

/// mulberry32 stream (createRng). All helpers draw exactly like the JS ones.
#[derive(Clone, Debug)]
pub struct Rng {
    s: u32,
}

impl Rng {
    /// `createRng(seed)`: seed coerced to uint32, 0 → 0x9e3779b9.
    pub fn new(seed: u32) -> Rng { Rng { s: if seed == 0 { 0x9e37_79b9 } else { seed } } }
    pub fn from_state(s: u32) -> Rng { Rng { s } }
    pub fn state(&self) -> u32 { self.s }

    /// next() → [0, 1)
    #[inline]
    pub fn next(&mut self) -> f64 {
        self.s = self.s.wrapping_add(0x6d2b_79f5);
        let mut t = self.s;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        ((t ^ (t >> 14)) as f64) / 4294967296.0
    }
    /// rng.int(n): floor(next() × max(0, n))
    pub fn int(&mut self, n: f64) -> f64 { (self.next() * n.max(0.0)).floor() }
    /// rng.range(a, b)
    pub fn range(&mut self, a: f64, b: f64) -> f64 { a + self.next() * (b - a) }
    /// rng.chance(p)
    pub fn chance(&mut self, p: f64) -> bool { self.next() < p }
    /// rng.pick(arr): index of the picked element (None for an empty slice; no draw then)
    pub fn pick_idx(&mut self, len: usize) -> Option<usize> {
        if len == 0 { return None; }
        Some((self.next() * len as f64).floor() as usize)
    }
    /// in-place Fisher–Yates (rng.shuffle)
    pub fn shuffle<T>(&mut self, arr: &mut [T]) {
        let n = arr.len();
        if n < 2 { return; }
        for i in (1..n).rev() {
            let j = (self.next() * (i as f64 + 1.0)).floor() as usize;
            arr.swap(i, j);
        }
    }
    /// rng.weighted(arr, weightFn): index, None when the total weight ≤ 0 (one draw only when total > 0)
    pub fn weighted_idx(&mut self, weights: &[f64]) -> Option<usize> {
        let mut total = 0.0;
        for &w in weights { total += w.max(0.0); }
        if total <= 0.0 { return None; }
        let mut r = self.next() * total;
        for (i, &w) in weights.iter().enumerate() {
            r -= w.max(0.0);
            if r < 0.0 { return Some(i); }
        }
        Some(weights.len() - 1)
    }
}

/// deriveSeed(seed, salt)
pub fn derive_seed(seed: u32, salt: &str) -> u32 {
    let mut h: u32 = seed ^ 0x85eb_ca6b;
    for ch in salt.encode_utf16() {
        h = (h ^ ch as u32).wrapping_mul(0x9e37_79b1);
        h ^= h >> 13;
    }
    h
}

/// The env's rules stream (`wrs`): Math.imul LCG.
#[derive(Clone, Debug)]
pub struct ImulLcg { pub s: u32 }
impl ImulLcg {
    #[inline]
    pub fn next(&mut self) -> f64 {
        self.s = self.s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.s as f64 / 4294967296.0
    }
}

/// The env's sampling stream (`rs`): `rs = (rs * 1664525 + 1013904223) >>> 0` — a DOUBLE multiplication (not imul), so
/// products above 2^53 are rounded before the modulo.
#[derive(Clone, Debug)]
pub struct DoubleLcg { pub s: u32 }
impl DoubleLcg {
    #[inline]
    pub fn next(&mut self) -> f64 {
        let v = self.s as f64 * 1_664_525.0 + 1_013_904_223.0;
        self.s = crate::jsmath::to_u32(v);
        self.s as f64 / 4294967296.0
    }
}
