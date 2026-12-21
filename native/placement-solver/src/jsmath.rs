//! JavaScript (V8) numeric semantics that Rust's std does not reproduce bit for bit.
//!
//! * `exp`, `log`, `log1p`: V8's `base::ieee754` (fdlibm ports, src/base/ieee754.cc) as Node's binary computes them:
//!   clang's default `-ffp-contract=on` fuses `a*b ± c` inside one expression into an FMA (the LHS product first), so the
//!   same fusions are written out with `mul_add` here (verified bit for bit against Node 25 / V8 14.1 on 10^6 inputs).
//! * `hypot`: V8's Math.hypot (normalise by the max, Kahan-compensated sum of squares, sqrt × max).
//! * `round`: Math.round (ties toward +∞, computed from ceil so x + 0.5 never rounds).
//! * `to_fixed`: Number.prototype.toFixed (exact decimal value, ties away from zero → the larger magnitude).
//! * `num_to_string`: Number.prototype.toString(10) / JSON.stringify of a number.

#[inline]
fn hi(x: f64) -> i32 { (x.to_bits() >> 32) as i32 }
#[inline]
fn lo(x: f64) -> u32 { x.to_bits() as u32 }
#[inline]
fn with_hi(x: f64, h: i32) -> f64 { f64::from_bits(((h as u32 as u64) << 32) | (x.to_bits() & 0xffff_ffff)) }
#[inline]
fn from_words(h: u32, l: u32) -> f64 { f64::from_bits(((h as u64) << 32) | l as u64) }

/// V8 `base::ieee754::exp` (fdlibm e_exp.c, with V8's exact exp(1) special case).
pub fn exp(x: f64) -> f64 {
    const ONE: f64 = 1.0;
    const HALF: [f64; 2] = [0.5, -0.5];
    const O_THRESHOLD: f64 = 7.09782712893383973096e+02;
    const U_THRESHOLD: f64 = -7.45133219101941108420e+02;
    const LN2HI: [f64; 2] = [6.93147180369123816490e-01, -6.93147180369123816490e-01];
    const LN2LO: [f64; 2] = [1.90821492927058770002e-10, -1.90821492927058770002e-10];
    const INVLN2: f64 = 1.44269504088896338700e+00;
    const P1: f64 = 1.66666666666666019037e-01;
    const P2: f64 = -2.77777777770155933842e-03;
    const P3: f64 = 6.61375632143793436117e-05;
    const P4: f64 = -1.65339022054652515390e-06;
    const P5: f64 = 4.13813679705723846039e-08;
    const E: f64 = 2.718281828459045;
    const HUGE: f64 = 1.0e+300;
    const TWOM1000: f64 = 9.33263618503218878990e-302;
    const TWO1023: f64 = 8.988465674311579539e307;

    let mut x = x;
    let mut hi_ = 0.0f64;
    let mut lo_ = 0.0f64;
    let mut k: i32 = 0;
    let mut hx = hi(x) as u32;
    let xsb = ((hx >> 31) & 1) as usize;
    hx &= 0x7FFF_FFFF;

    if hx >= 0x4086_2E42 {
        if hx >= 0x7FF0_0000 {
            let lx = lo(x);
            if ((hx & 0xFFFFF) | lx) != 0 {
                return x + x;
            }
            return if xsb == 0 { x } else { 0.0 };
        }
        if x > O_THRESHOLD {
            return HUGE * HUGE;
        }
        if x < U_THRESHOLD {
            return TWOM1000 * TWOM1000;
        }
    }

    if hx > 0x3FD6_2E42 {
        if hx < 0x3FF0_A2B2 {
            if x == 1.0 {
                return E;
            }
            hi_ = x - LN2HI[xsb];
            lo_ = LN2LO[xsb];
            k = 1 - xsb as i32 - xsb as i32;
        } else {
            k = INVLN2.mul_add(x, HALF[xsb]) as i32;
            let t = k as f64;
            hi_ = (-t).mul_add(LN2HI[0], x);
            lo_ = t * LN2LO[0];
        }
        x = hi_ - lo_;
    } else if hx < 0x3E30_0000 {
        if HUGE + x > ONE {
            return ONE + x;
        }
    } else {
        k = 0;
    }

    let t = x * x;
    let twopk = if k >= -1021 {
        from_words((0x3FF0_0000i32 + (k << 20)) as u32, 0)
    } else {
        from_words((0x3FF0_0000i32 + ((k + 1000) << 20)) as u32, 0)
    };
    let c = (-t).mul_add(t.mul_add(t.mul_add(t.mul_add(t.mul_add(P5, P4), P3), P2), P1), x);
    if k == 0 {
        return ONE - ((x * c) / (c - 2.0) - x);
    }
    let y = ONE - ((lo_ - (x * c) / (2.0 - c)) - hi_);
    if k >= -1021 {
        if k == 1024 {
            return y * 2.0 * TWO1023;
        }
        y * twopk
    } else {
        y * twopk * TWOM1000
    }
}

/// V8 `base::ieee754::log` (fdlibm e_log.c).
pub fn log(x: f64) -> f64 {
    const LN2_HI: f64 = 6.93147180369123816490e-01;
    const LN2_LO: f64 = 1.90821492927058770002e-10;
    const TWO54: f64 = 1.80143985094819840000e+16;
    const LG1: f64 = 6.666666666666735130e-01;
    const LG2: f64 = 3.999999999940941908e-01;
    const LG3: f64 = 2.857142874366239149e-01;
    const LG4: f64 = 2.222219843214978396e-01;
    const LG5: f64 = 1.818357216161805012e-01;
    const LG6: f64 = 1.531383769920937332e-01;
    const LG7: f64 = 1.479819860511658591e-01;

    let mut x = x;
    let mut hx = hi(x);
    let lx = lo(x);
    let mut k: i32 = 0;
    if hx < 0x0010_0000 {
        if ((hx & 0x7FFF_FFFF) as u32 | lx) == 0 {
            return f64::NEG_INFINITY;
        }
        if hx < 0 {
            return f64::NAN;
        }
        k -= 54;
        x *= TWO54;
        hx = hi(x);
    }
    if hx >= 0x7FF0_0000 {
        return x + x;
    }
    k += (hx >> 20) - 1023;
    hx &= 0x000F_FFFF;
    let i = (hx + 0x95F64) & 0x10_0000;
    x = with_hi(x, hx | (i ^ 0x3FF0_0000));
    k += i >> 20;
    let f = x - 1.0;
    if (0x000F_FFFF & (2 + hx)) < 3 {
        if f == 0.0 {
            if k == 0 {
                return 0.0;
            }
            let dk = k as f64;
            return dk.mul_add(LN2_HI, dk * LN2_LO);
        }
        let r = f * f * (-0.33333333333333333f64).mul_add(f, 0.5);
        if k == 0 {
            return f - r;
        }
        let dk = k as f64;
        return dk.mul_add(LN2_HI, -((-dk).mul_add(LN2_LO, r) - f));
    }
    let s = f / (2.0 + f);
    let dk = k as f64;
    let z = s * s;
    let mut i = hx - 0x6147A;
    let w = z * z;
    let j = 0x6B851 - hx;
    let t1 = w * w.mul_add(w.mul_add(LG6, LG4), LG2);
    let t2 = z * w.mul_add(w.mul_add(w.mul_add(LG7, LG5), LG3), LG1);
    i |= j;
    let r = t2 + t1;
    if i > 0 {
        let hfsq = 0.5 * f * f;
        if k == 0 {
            f - (-s).mul_add(hfsq + r, hfsq)
        } else {
            dk.mul_add(LN2_HI, -((hfsq - s.mul_add(hfsq + r, dk * LN2_LO)) - f))
        }
    } else if k == 0 {
        (-s).mul_add(f - r, f)
    } else {
        dk.mul_add(LN2_HI, -(s.mul_add(f - r, -(dk * LN2_LO)) - f))
    }
}

/// V8 `base::ieee754::log1p` (fdlibm s_log1p.c).
pub fn log1p(x: f64) -> f64 {
    const LN2_HI: f64 = 6.93147180369123816490e-01;
    const LN2_LO: f64 = 1.90821492927058770002e-10;
    const TWO54: f64 = 1.80143985094819840000e+16;
    const LP1: f64 = 6.666666666666735130e-01;
    const LP2: f64 = 3.999999999940941908e-01;
    const LP3: f64 = 2.857142874366239149e-01;
    const LP4: f64 = 2.222219843214978396e-01;
    const LP5: f64 = 1.818357216161805012e-01;
    const LP6: f64 = 1.531383769920937332e-01;
    const LP7: f64 = 1.479819860511658591e-01;

    let hx = hi(x);
    let ax = hx & 0x7FFF_FFFF;
    let mut k: i32 = 1;
    let mut f = 0.0f64;
    let mut hu: i32 = 0;
    let mut c = 0.0f64;
    if hx < 0x3FDA_827A {
        if ax >= 0x3FF0_0000 {
            if x == -1.0 {
                return f64::NEG_INFINITY;
            }
            return f64::NAN;
        }
        if ax < 0x3E20_0000 {
            if TWO54 + x > 0.0 && ax < 0x3C90_0000 {
                return x;
            }
            return (-(x * x)).mul_add(0.5, x);
        }
        if hx > 0 || hx <= 0xBFD2_BEC4u32 as i32 {
            k = 0;
            f = x;
            hu = 1;
        }
    }
    if hx >= 0x7FF0_0000 {
        return x + x;
    }
    if k != 0 {
        let mut u;
        if hx < 0x4340_0000 {
            u = 1.0 + x;
            hu = hi(u);
            k = (hu >> 20) - 1023;
            c = if k > 0 { 1.0 - (u - x) } else { x - (u - 1.0) };
            c /= u;
        } else {
            u = x;
            hu = hi(u);
            k = (hu >> 20) - 1023;
            c = 0.0;
        }
        hu &= 0x000F_FFFF;
        if hu < 0x6A09E {
            u = with_hi(u, hu | 0x3FF0_0000);
        } else {
            k += 1;
            u = with_hi(u, hu | 0x3FE0_0000);
            hu = (0x0010_0000 - hu) >> 2;
        }
        f = u - 1.0;
    }
    let hfsq = 0.5 * f * f;
    let kf = k as f64;
    if hu == 0 {
        if f == 0.0 {
            if k == 0 {
                return 0.0;
            }
            c = kf.mul_add(LN2_LO, c);
            return kf.mul_add(LN2_HI, c);
        }
        let r = hfsq * (-0.66666666666666666f64).mul_add(f, 1.0);
        if k == 0 {
            return f - r;
        }
        return kf.mul_add(LN2_HI, -((r - kf.mul_add(LN2_LO, c)) - f));
    }
    let s = f / (2.0 + f);
    let z = s * s;
    let r = z * z.mul_add(z.mul_add(z.mul_add(z.mul_add(z.mul_add(z.mul_add(LP7, LP6), LP5), LP4), LP3), LP2), LP1);
    if k == 0 {
        f - (-s).mul_add(hfsq + r, hfsq)
    } else {
        kf.mul_add(LN2_HI, -((hfsq - s.mul_add(hfsq + r, kf.mul_add(LN2_LO, c))) - f))
    }
}

/// V8 Math.hypot.
pub fn hypot(args: &[f64]) -> f64 {
    if args.is_empty() {
        return 0.0;
    }
    let mut max = 0.0f64;
    let mut nan = false;
    let mut abs = Vec::with_capacity(args.len());
    for &v in args {
        if v.is_nan() {
            nan = true;
            abs.push(0.0);
        } else {
            let a = v.abs();
            abs.push(a);
            if a > max {
                max = a;
            }
        }
    }
    if max == f64::INFINITY {
        return f64::INFINITY;
    }
    if nan {
        return f64::NAN;
    }
    if max == 0.0 {
        return 0.0;
    }
    let mut sum = 0.0f64;
    let mut comp = 0.0f64;
    for a in abs {
        let n = a / max;
        let summand = n * n - comp;
        let prelim = sum + summand;
        comp = (prelim - sum) - summand;
        sum = prelim;
    }
    sum.sqrt() * max
}

/// Math.round (V8: ceil, then step down when the ceiling is more than ½ above).
#[inline]
pub fn round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let r = x.ceil();
    if r - 0.5 > x { r - 1.0 } else { r }
}

/// Math.max over two numbers (NaN propagates, +0 > −0).
#[inline]
pub fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    if a == b && a == 0.0 {
        return if a.is_sign_negative() && b.is_sign_negative() { -0.0 } else { 0.0 };
    }
    if a > b { a } else { b }
}
/// Math.min over two numbers.
#[inline]
pub fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    if a == b && a == 0.0 {
        return if a.is_sign_negative() || b.is_sign_negative() { -0.0 } else { 0.0 };
    }
    if a < b { a } else { b }
}

/// `x >>> 0` (ToUint32).
#[inline]
pub fn to_u32(x: f64) -> u32 {
    if !x.is_finite() {
        return 0;
    }
    let t = x.trunc();
    let m = t.rem_euclid(4294967296.0);
    m as u32
}
/// `x | 0` (ToInt32).
#[inline]
pub fn to_i32(x: f64) -> i32 { to_u32(x) as i32 }

// ------------------------------------------------------------------------------------------------ number → string
/// Shortest round-trip decimal digits of a positive finite double: (digits, exponent n) with value = 0.d1d2… × 10^n,
/// i.e. JS's (s, k, n) from Number::toString (n = position of the decimal point).
fn shortest_digits(v: f64) -> (Vec<u8>, i32) {
    // `{:e}` prints the shortest round-trip representation (Grisu/Ryū in core) as d.ddde±x
    let s = format!("{:e}", v);
    let (mant, exp) = s.split_once('e').unwrap();
    let e: i32 = exp.parse().unwrap();
    let digits: Vec<u8> = mant.bytes().filter(|c| c.is_ascii_digit()).collect();
    // strip trailing zeros (core never emits them, but be safe)
    let mut d = digits;
    while d.len() > 1 && *d.last().unwrap() == b'0' {
        d.pop();
    }
    (d, e + 1)
}

/// Number.prototype.toString() — also the JSON.stringify form of a finite number.
pub fn num_to_string(v: f64) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v == 0.0 {
        return "0".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    let neg = v < 0.0;
    let (d, n) = shortest_digits(v.abs());
    let k = d.len() as i32;
    let ds = String::from_utf8(d).unwrap();
    let body = if k <= n && n <= 21 {
        let mut s = ds.clone();
        for _ in 0..(n - k) {
            s.push('0');
        }
        s
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &ds[..n as usize], &ds[n as usize..])
    } else if -6 < n && n <= 0 {
        let mut s = String::from("0.");
        for _ in 0..(-n) {
            s.push('0');
        }
        s.push_str(&ds);
        s
    } else {
        let e = n - 1;
        let es = if e >= 0 { format!("+{}", e) } else { format!("{}", e) };
        if k == 1 {
            format!("{}e{}", ds, es)
        } else {
            format!("{}.{}e{}", &ds[..1], &ds[1..], es)
        }
    };
    if neg { format!("-{}", body) } else { body }
}

/// Number.prototype.toFixed(f) for |x| < 1e21 (exact decimal expansion, a tie takes the larger n).
pub fn to_fixed(x: f64, f: usize) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.abs() >= 1e21 {
        return num_to_string(x);
    }
    let neg = x < 0.0 || (x == 0.0 && false);
    let a = x.abs();
    // exact decimal of `a` via a big-integer expansion: a = m × 2^e
    let bits = a.to_bits();
    let exp_bits = ((bits >> 52) & 0x7ff) as i32;
    let frac = bits & ((1u64 << 52) - 1);
    let (m, e) = if exp_bits == 0 { (frac, -1074) } else { (frac | (1u64 << 52), exp_bits - 1075) };
    // n = round_half_up(a × 10^f) computed exactly with u128 / big arithmetic
    let n_str = scaled_round_half_up(m, e, f as u32);
    let mut s = n_str;
    if f > 0 {
        if s.len() <= f {
            let pad = f + 1 - s.len();
            s = "0".repeat(pad) + &s;
        }
        let p = s.len() - f;
        s = format!("{}.{}", &s[..p], &s[p..]);
    }
    // JS: (-0).toFixed → "0"; a negative that rounds to zero keeps its sign ("-0.000")
    if neg && x != 0.0 { format!("-{}", s) } else { s }
}

/// floor(m × 2^e × 10^f + 1/2) as a decimal string (m < 2^53).
fn scaled_round_half_up(m: u64, e: i32, f: u32) -> String {
    // big unsigned integer as little-endian u32 limbs
    let mut num: Vec<u32> = vec![m as u32, (m >> 32) as u32];
    big_mul_small_pow(&mut num, 10, f);
    if e >= 0 {
        big_shl(&mut num, e as u32);
        return big_to_dec(&num);
    }
    // divide by 2^(-e) with rounding half up: (num + 2^(-e-1)) >> (-e)
    let sh = (-e) as u32;
    let mut half = vec![0u32; 1];
    big_set_bit(&mut half, sh - 1);
    big_add(&mut num, &half);
    big_shr(&mut num, sh);
    big_to_dec(&num)
}
fn big_trim(a: &mut Vec<u32>) { while a.len() > 1 && *a.last().unwrap() == 0 { a.pop(); } }
fn big_mul_small_pow(a: &mut Vec<u32>, b: u32, p: u32) {
    for _ in 0..p {
        let mut carry = 0u64;
        for x in a.iter_mut() {
            let v = *x as u64 * b as u64 + carry;
            *x = v as u32;
            carry = v >> 32;
        }
        if carry > 0 { a.push(carry as u32); }
    }
}
fn big_shl(a: &mut Vec<u32>, s: u32) {
    let words = (s / 32) as usize;
    let bits = s % 32;
    if bits > 0 {
        let mut carry = 0u32;
        for x in a.iter_mut() {
            let v = ((*x as u64) << bits) | carry as u64;
            *x = v as u32;
            carry = (v >> 32) as u32;
        }
        if carry > 0 { a.push(carry); }
    }
    for _ in 0..words { a.insert(0, 0); }
    big_trim(a);
}
fn big_shr(a: &mut Vec<u32>, s: u32) {
    let words = (s / 32) as usize;
    let bits = s % 32;
    if words >= a.len() { *a = vec![0]; return; }
    a.drain(0..words);
    if bits > 0 {
        let n = a.len();
        for i in 0..n {
            let hi_ = if i + 1 < n { a[i + 1] } else { 0 };
            a[i] = (a[i] >> bits) | (hi_ << (32 - bits));
        }
    }
    big_trim(a);
}
fn big_set_bit(a: &mut Vec<u32>, bit: u32) {
    let w = (bit / 32) as usize;
    while a.len() <= w { a.push(0); }
    a[w] |= 1 << (bit % 32);
}
fn big_add(a: &mut Vec<u32>, b: &[u32]) {
    if a.len() < b.len() { a.resize(b.len(), 0); }
    let mut carry = 0u64;
    for i in 0..a.len() {
        let v = a[i] as u64 + if i < b.len() { b[i] as u64 } else { 0 } + carry;
        a[i] = v as u32;
        carry = v >> 32;
    }
    if carry > 0 { a.push(carry as u32); }
}
fn big_to_dec(a: &[u32]) -> String {
    let mut x: Vec<u32> = a.to_vec();
    big_trim(&mut x);
    if x.len() == 1 && x[0] == 0 { return "0".into(); }
    let mut out = Vec::new();
    while !(x.len() == 1 && x[0] == 0) {
        let mut rem = 0u64;
        for i in (0..x.len()).rev() {
            let v = (rem << 32) | x[i] as u64;
            x[i] = (v / 1_000_000_000) as u32;
            rem = v % 1_000_000_000;
        }
        big_trim(&mut x);
        let chunk = format!("{:09}", rem);
        out.push(chunk);
    }
    let mut s: String = out.iter().rev().cloned().collect::<Vec<_>>().join("");
    let t = s.trim_start_matches('0').to_string();
    s = if t.is_empty() { "0".into() } else { t };
    s
}

/// `+x.toFixed(f)` — the JS idiom used for every rounded output number.
pub fn fixed_num(x: f64, f: usize) -> f64 {
    to_fixed(x, f).parse::<f64>().unwrap_or(f64::NAN)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn to_string_forms() {
        assert_eq!(num_to_string(1.0), "1");
        assert_eq!(num_to_string(0.1), "0.1");
        assert_eq!(num_to_string(-2.5), "-2.5");
        assert_eq!(num_to_string(1e21), "1e+21");
        assert_eq!(num_to_string(123456789012345680000.0), "123456789012345680000");
        assert_eq!(num_to_string(1e-7), "1e-7");
        assert_eq!(num_to_string(0.000001), "0.000001");
        assert_eq!(num_to_string(1.5e-7), "1.5e-7");
    }
    #[test]
    fn fixed() {
        assert_eq!(to_fixed(0.0625, 3), "0.063");
        assert_eq!(to_fixed(1.005, 2), "1.00");
        assert_eq!(to_fixed(2.5, 0), "3");
        assert_eq!(to_fixed(-1.5, 0), "-2");
        assert_eq!(to_fixed(123.456, 1), "123.5");
        assert_eq!(to_fixed(-0.0001, 3), "-0.000");
        assert_eq!(to_fixed(0.0, 3), "0.000");
    }
    #[test]
    fn rounding() {
        assert_eq!(round(2.5), 3.0);
        assert_eq!(round(-2.5), -2.0);
        assert_eq!(round(0.49999999999999994), 0.0);
    }
}
