//! server/sim/detmath.js (used by grid.rs and the battle sim): engine-independent math (plain IEEE + − × ÷ sqrt; the JS source fuses nothing).
#![allow(clippy::excessive_precision)]

fn hi(x: f64) -> i32 { (x.to_bits() >> 32) as u32 as i32 }
fn lo(x: f64) -> u32 { x.to_bits() as u32 }
fn from_words(h: i32, l: u32) -> f64 { f64::from_bits(((h as u32 as u64) << 32) | l as u64) }
fn pow2(e: i32) -> f64 { from_words((e + 1023) << 20, 0) }

/// √(x² + y²), rescaled outside 2^±500
pub fn hypot(x: f64, y: f64) -> f64 {
    if !x.is_finite() || !y.is_finite() {
        if x.is_infinite() || y.is_infinite() { return f64::INFINITY; }
        return f64::NAN;
    }
    let (p500, pm500, p600, pm600) = (pow2(500), pow2(-500), pow2(600), pow2(-600));
    let m = x.abs().max(y.abs());
    if m > p500 { let (a, b) = (x * pm600, y * pm600); return (a * a + b * b).sqrt() * p600; }
    if m < pm500 && m != 0.0 { let (a, b) = (x * p600, y * p600); return (a * a + b * b).sqrt() * pm600; }
    (x * x + y * y).sqrt()
}

/// nearest integer, ties to even; never −0
pub fn round_half_even(x: f64) -> f64 {
    let f = x.floor();
    if x - f != 0.5 { return crate::jsmath::round(x) + 0.0; }
    (if f % 2.0 == 0.0 { f } else { f + 1.0 }) + 0.0
}

const SPLIT: f64 = 134217729.0;
fn mul2(ah: f64, al: f64, bh: f64, bl: f64) -> (f64, f64) {
    let p = ah * bh;
    let mut t = SPLIT * ah;
    let ahh = t - (t - ah); let ahl = ah - ahh;
    t = SPLIT * bh;
    let bhh = t - (t - bh); let bhl = bh - bhh;
    let e = ((ahh * bhh - p) + ahh * bhl + ahl * bhh) + ahl * bhl + (ah * bl + al * bh);
    let s = p + e;
    (s, e - (s - p))
}
/// xⁿ for an integer n (double-double square-and-multiply, one final rounding)
pub fn powi(x: f64, n: f64) -> f64 {
    if n.fract() != 0.0 || !n.is_finite() || !x.is_finite() || x.abs() > pow2(500) { return x.powf(n); }
    if x == 0.0 { let odd = n % 2.0 != 0.0; return if n == 0.0 { 1.0 } else if n > 0.0 { if odd { x } else { 0.0 } } else if odd { 1.0 / x } else { f64::INFINITY }; }
    if n < 0.0 { return 1.0 / powi(x, -n); }
    let (mut acc, mut base) = ((1.0, 0.0), (x, 0.0));
    let mut k = n;
    while k > 0.0 {
        if k % 2.0 == 1.0 { acc = mul2(acc.0, acc.1, base.0, base.1); }
        k = (k / 2.0).floor();
        if k > 0.0 { base = mul2(base.0, base.1, base.0, base.1); }
    }
    acc.0 + acc.1
}

const S1: f64 = -1.66666666666666324348e-01; const S2: f64 = 8.33333333332248946124e-03; const S3: f64 = -1.98412698298579493134e-04;
const S4: f64 = 2.75573137070700676789e-06; const S5: f64 = -2.50507602534068634195e-08; const S6: f64 = 1.58969099521155010221e-10;
fn k_sin(x: f64, y: f64, iy: i32) -> f64 {
    if (hi(x) & 0x7fffffff) < 0x3e400000 && x.trunc() == 0.0 { return x; }
    let z = x * x; let v = z * x;
    let r = S2 + z * (S3 + z * (S4 + z * (S5 + z * S6)));
    if iy == 0 { return x + v * (S1 + z * r); }
    x - ((z * (0.5 * y - v * r) - y) - v * S1)
}
const C1: f64 = 4.16666666666666019037e-02; const C2: f64 = -1.38888888888741095749e-03; const C3: f64 = 2.48015872894767294178e-05;
const C4: f64 = -2.75573143513906633035e-07; const C5: f64 = 2.08757232129817482790e-09; const C6: f64 = -1.13596475577881948265e-11;
fn k_cos(x: f64, y: f64) -> f64 {
    let ix = hi(x) & 0x7fffffff;
    if ix < 0x3e400000 && x.trunc() == 0.0 { return 1.0; }
    let z = x * x;
    let r = z * (C1 + z * (C2 + z * (C3 + z * (C4 + z * (C5 + z * C6)))));
    if ix < 0x3fd33333 { return 1.0 - (0.5 * z - (z * r - x * y)); }
    let qx = if ix > 0x3fe90000 { 0.28125 } else { from_words(ix - 0x00200000, 0) };
    (1.0 - qx) - ((0.5 * z - qx) - (z * r - x * y))
}
const NPIO2_HW: [i32; 32] = [
    0x3FF921FB, 0x400921FB, 0x4012D97C, 0x401921FB, 0x401F6A7A, 0x4022D97C, 0x4025FDBB, 0x402921FB, 0x402C463A, 0x402F6A7A,
    0x4031475C, 0x4032D97C, 0x40346B9C, 0x4035FDBB, 0x40378FDB, 0x403921FB, 0x403AB41B, 0x403C463A, 0x403DD85A, 0x403F6A7A,
    0x40407E4C, 0x4041475C, 0x4042106C, 0x4042D97C, 0x4043A28C, 0x40446B9C, 0x404534AC, 0x4045FDBB, 0x4046C6CB, 0x40478FDB,
    0x404858EB, 0x404921FB,
];
const INV_PIO2: f64 = 6.36619772367581382433e-01;
const PIO2_1: f64 = 1.57079632673412561417e+00; const PIO2_1T: f64 = 6.07710050650619224932e-11;
const PIO2_2: f64 = 6.07710050630396597660e-11; const PIO2_2T: f64 = 2.02226624879595063154e-21;
const PIO2_3: f64 = 2.02226624871116645580e-21; const PIO2_3T: f64 = 8.47842766036889956997e-32;
const TWO_PI: f64 = 6.283185307179586;
fn rem_pio2(x0: f64) -> (i32, f64, f64) {
    let mut x = x0;
    if (hi(x) & 0x7fffffff) > 0x413921fb { x %= TWO_PI; }
    let hx = hi(x); let ix = hx & 0x7fffffff;
    if ix <= 0x3fe921fb { return (0, x, 0.0); }
    if ix < 0x4002d97c {
        if hx > 0 {
            let mut z = x - PIO2_1;
            if ix != 0x3ff921fb { let y0 = z - PIO2_1T; return (1, y0, (z - y0) - PIO2_1T); }
            z -= PIO2_2; let y0 = z - PIO2_2T; return (1, y0, (z - y0) - PIO2_2T);
        }
        let mut z = x + PIO2_1;
        if ix != 0x3ff921fb { let y0 = z + PIO2_1T; return (-1, y0, (z - y0) + PIO2_1T); }
        z += PIO2_2; let y0 = z + PIO2_2T; return (-1, y0, (z - y0) + PIO2_2T);
    }
    let mut t = x.abs();
    let n = (t * INV_PIO2 + 0.5).trunc();
    let ni = n as i32;
    let mut r = t - n * PIO2_1; let mut w = n * PIO2_1T;
    let mut y0 = r - w;
    if !(ni < 32 && ix != NPIO2_HW[(ni - 1).max(0) as usize]) {
        let j = ix >> 20;
        if j - ((hi(y0) >> 20) & 0x7ff) > 16 {
            t = r; w = n * PIO2_2; r = t - w; w = n * PIO2_2T - ((t - r) - w); y0 = r - w;
            if j - ((hi(y0) >> 20) & 0x7ff) > 49 { t = r; w = n * PIO2_3; r = t - w; w = n * PIO2_3T - ((t - r) - w); y0 = r - w; }
        }
    }
    let y1 = (r - y0) - w;
    if hx < 0 { return (-ni, -y0, -y1); }
    (ni, y0, y1)
}
pub fn sin(x: f64) -> f64 {
    if !x.is_finite() { return f64::NAN; }
    if (hi(x) & 0x7fffffff) <= 0x3fe921fb { return k_sin(x, 0.0, 0); }
    let (n, y0, y1) = rem_pio2(x);
    match n & 3 { 0 => k_sin(y0, y1, 1), 1 => k_cos(y0, y1), 2 => -k_sin(y0, y1, 1), _ => -k_cos(y0, y1) }
}
pub fn cos(x: f64) -> f64 {
    if !x.is_finite() { return f64::NAN; }
    if (hi(x) & 0x7fffffff) <= 0x3fe921fb { return k_cos(x, 0.0); }
    let (n, y0, y1) = rem_pio2(x);
    match n & 3 { 0 => k_cos(y0, y1), 1 => -k_sin(y0, y1, 1), 2 => -k_cos(y0, y1), _ => k_sin(y0, y1, 1) }
}
const ATAN_HI: [f64; 4] = [4.63647609000806093515e-01, 7.85398163397448278999e-01, 9.82793723247329054082e-01, 1.57079632679489655800e+00];
const ATAN_LO: [f64; 4] = [2.26987774529616870924e-17, 3.06161699786838301793e-17, 1.39033110312309984516e-17, 6.12323399573676603587e-17];
const AT: [f64; 11] = [
    3.33333333333329318027e-01, -1.99999999998764832476e-01, 1.42857142725034663711e-01, -1.11111104054623557880e-01,
    9.09088713343650656196e-02, -7.69187620504482999495e-02, 6.66107313738753120669e-02, -5.83357013379057348645e-02,
    4.97687799461593236017e-02, -3.65315727442169155270e-02, 1.62858201153657823623e-02,
];
fn atan(x0: f64) -> f64 {
    let mut x = x0;
    let hx = hi(x); let ix = hx & 0x7fffffff;
    let id: i32;
    if ix >= 0x44100000 {
        if ix > 0x7ff00000 || (ix == 0x7ff00000 && lo(x) != 0) { return x + x; }
        return if hx > 0 { ATAN_HI[3] + ATAN_LO[3] } else { -ATAN_HI[3] - ATAN_LO[3] };
    }
    if ix < 0x3fdc0000 {
        if ix < 0x3e200000 { return x; }
        id = -1;
    } else {
        x = x.abs();
        if ix < 0x3ff30000 {
            if ix < 0x3fe60000 { id = 0; x = (2.0 * x - 1.0) / (2.0 + x); } else { id = 1; x = (x - 1.0) / (x + 1.0); }
        } else if ix < 0x40038000 { id = 2; x = (x - 1.5) / (1.0 + 1.5 * x); } else { id = 3; x = -1.0 / x; }
    }
    let z = x * x; let w = z * z;
    let s1 = z * (AT[0] + w * (AT[2] + w * (AT[4] + w * (AT[6] + w * (AT[8] + w * AT[10])))));
    let s2 = w * (AT[1] + w * (AT[3] + w * (AT[5] + w * (AT[7] + w * AT[9]))));
    if id < 0 { return x - x * (s1 + s2); }
    let r = ATAN_HI[id as usize] - ((x * (s1 + s2) - ATAN_LO[id as usize]) - x);
    if hx < 0 { -r } else { r }
}
const PI_O_4: f64 = 7.8539816339744827900E-01; const PI_O_2: f64 = 1.5707963267948965580E+00; const PI: f64 = 3.1415926535897931160E+00;
const PI_LO: f64 = 1.2246467991473532e-16;
pub fn atan2(y: f64, x: f64) -> f64 {
    if x.is_nan() || y.is_nan() { return f64::NAN; }
    let hx = hi(x); let ix = hx & 0x7fffffff; let lx = lo(x);
    let hy = hi(y); let iy = hy & 0x7fffffff; let ly = lo(y);
    if ((hx.wrapping_sub(0x3ff00000)) as u32 | lx) == 0 { return atan(y); }
    let mut m = (((hy as u32) >> 31) & 1) | (((hx as u32) >> 30) & 2);
    if (iy as u32 | ly) == 0 { return match m { 2 => PI, 3 => -PI, _ => y }; }
    if (ix as u32 | lx) == 0 { return if hy < 0 { -PI_O_2 } else { PI_O_2 }; }
    if ix == 0x7ff00000 {
        if iy == 0x7ff00000 { return [PI_O_4, -PI_O_4, 3.0 * PI_O_4, -3.0 * PI_O_4][m as usize]; }
        return [0.0, -0.0, PI, -PI][m as usize];
    }
    if iy == 0x7ff00000 { return if hy < 0 { -PI_O_2 } else { PI_O_2 }; }
    let k = (iy - ix) >> 20;
    let z;
    if k > 60 { z = PI_O_2 + 0.5 * PI_LO; m &= 1; }
    else if hx < 0 && k < -60 { z = 0.0; }
    else { z = atan((y / x).abs()); }
    match m { 0 => z, 1 => -z, 2 => PI - (z - PI_LO), _ => (z - PI_LO) - PI }
}
