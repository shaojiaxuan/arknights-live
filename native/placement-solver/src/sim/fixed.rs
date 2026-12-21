//! Fixed-point boundaries for combat calculations. Keep the surrounding f64
//! storage and fall back to the legacy path for nonfinite/out-of-range inputs.
use super::{Stats, FP_SCALE};
use crate::realfix;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Q(i64);
impl Q {
    const ONE: Q = Q(1 << 32);
    const HUNDRED: Q = Q(100 << 32);
    fn from(x: f64) -> Option<Self> {
        let raw = x * FP_SCALE;
        if raw >= i64::MIN as f64 && raw < -(i64::MIN as f64) {
            Some(Self(raw as i64))
        } else {
            None
        }
    }
    fn value(self) -> f64 {
        self.0 as f64 / FP_SCALE
    }
    fn sub(self, rhs: Q) -> Option<Self> {
        Some(Self(self.0.checked_sub(rhs.0)?))
    }
    fn mul(self, rhs: Q) -> Option<Self> {
        let raw = (self.0 as i128 * rhs.0 as i128) >> 32;
        Some(Self(raw.try_into().ok()?))
    }
    fn div(self, rhs: Q) -> Option<Self> {
        if rhs.0 == 0 {
            return None;
        }
        let numerator = (self.0 as i128).abs() << 32;
        let denominator = (rhs.0 as i128).abs();
        let raw = (numerator + denominator / 2) / denominator;
        let signed = if (self.0 < 0) ^ (rhs.0 < 0) {
            -raw
        } else {
            raw
        };
        Some(Self(signed.try_into().ok()?))
    }
}

pub(super) fn mitigate(
    amount: f64,
    kind: &str,
    s: &Stats,
    dif: f64,
    dip: f64,
    rif: f64,
    rip: f64,
    elemental_res: f64,
) -> Option<f64> {
    let effective = |stat, flat, ratio: f64| -> Option<Q> {
        Q::from(stat)?
            .sub(Q::from(flat)?)?
            .max(Q(0))
            .mul(Q::ONE.sub(Q::from(ratio.clamp(0., 1.))?)?)
    };
    let amount = Q::from(amount)?;
    let net = match kind {
        "phys" => amount.sub(effective(s.def, dif, dip)?)?,
        "arts" | "elemental" => {
            let res = if kind == "arts" {
                effective(s.res, rif, rip)?.min(Q::HUNDRED)
            } else {
                Q::from(elemental_res.clamp(0., 100.))?
            };
            amount.mul(Q::ONE.sub(res.div(Q::HUNDRED)?)?)?
        }
        _ => return None,
    };
    Some(net.max(amount.mul(Q::from(0.05_f32 as f64)?)?).value())
}

pub(super) fn interval(bat: f64, aspd: f64) -> Option<f64> {
    let scale = Q::from(aspd)?.div(Q::HUNDRED)?;
    Some(Q::from(bat)?.div(scale)?.value())
}

#[inline]
pub(super) fn distance(speed: f64, dt: f64) -> f64 {
    if realfix::on(realfix::FPMOVE) {
        if let Some(d) = Q::from(speed).and_then(|v| v.mul(Q::from(dt)?)) {
            return d.value();
        }
    }
    speed * dt
}
#[inline]
pub(super) fn time_left(dist: f64, speed: f64) -> f64 {
    if realfix::on(realfix::FPMOVE) {
        if let Some(t) = Q::from(dist).and_then(|v| v.div(Q::from(speed)?)) {
            return t.value();
        }
    }
    dist / speed
}
#[inline]
pub(crate) fn length(dx: f64, dy: f64) -> f64 {
    if realfix::on(realfix::FPMOVE) {
        if let (Some(Q(x)), Some(Q(y))) = (Q::from(dx), Q::from(dy)) {
            let sq = |v: i64| (v.unsigned_abs() as u128).pow(2);
            let raw = (sq(x) + sq(y)).isqrt();
            if raw <= i64::MAX as u128 {
                return Q(raw as i64).value();
            }
        }
    }
    crate::detmath::hypot(dx, dy)
}
#[inline]
pub(super) fn offset(axis: f64, delta: f64, len: f64, step: f64) -> f64 {
    if realfix::on(realfix::FPMOVE) {
        let fixed = || -> Option<Q> {
            let inc = Q::from(delta)?.div(Q::from(len)?)?.mul(Q::from(step)?)?;
            Some(Q(Q::from(axis)?.0.checked_add(inc.0)?))
        };
        if let Some(pos) = fixed() {
            return pos.value();
        }
    }
    axis + (delta / len) * step
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boundaries_and_signed_arithmetic() {
        assert_eq!(Q::from(f64::NAN), None);
        assert_eq!(Q::from(2147483648.), None);
        assert_eq!(Q(i64::MAX).mul(Q::HUNDRED), None);
        assert_eq!(Q::ONE.div(Q(0)), None);
        assert_eq!(Q::ONE.div(Q(3 << 32)), Some(Q(1431655765)));
        assert_eq!(Q(-2 << 32).div(Q(3 << 32)), Some(Q(-2863311531)));
        assert_eq!(Q(-1).mul(Q(1 << 31)), Some(Q(-1)));
        assert_eq!(Q::from(0.05_f32 as f64), Some(Q(214748368)));
    }
    #[test]
    fn damage_boundaries() {
        let s = Stats {
            def: 500.,
            res: 80.,
            ..Default::default()
        };
        let f = |t| mitigate(100., t, &s, 0., 0., 0., 0., 100.);
        assert_eq!(f("phys"), Some(100. * 0.05_f32 as f64));
        assert_eq!(f("elemental"), f("phys"));
        assert_eq!(f("arts"), Some(85899345900. / FP_SCALE));
        assert_eq!(f("true"), None);
        assert_eq!(interval(1., 0.), None);
    }
}
