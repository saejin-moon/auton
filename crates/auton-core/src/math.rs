//! Deterministic `f32` math primitives with `-0.0`, `NaN`, and `±Inf` canonicalization.
//!
//! Every function guarantees a finite, non-`-0.0` result under `-fp-contract=off`.

/// Canonicalizes `NaN`, `±Inf`, and `-0.0` (to `+0.0`).
///
/// If `fallback` is itself non-finite or `-0.0`, returns `+0.0`.
pub fn sanitize_f32(x: f32, fallback: f32) -> f32 {
    if x.is_finite() {
        x + 0.0
    } else if fallback.is_finite() {
        fallback + 0.0
    } else {
        0.0
    }
}

/// Clamps `x` to `[lo, hi]` without `NaN` propagation.
///
/// Bounds are sanitized; if `x` is non-finite or `lo > hi`, returns sanitized `lo`.
pub fn clamp_finite(x: f32, lo: f32, hi: f32) -> f32 {
    let slo = sanitize_f32(lo, 0.0);
    let shi = sanitize_f32(hi, 0.0);
    if !x.is_finite() || slo > shi {
        return slo;
    }
    sanitize_f32(x.max(slo).min(shi), slo)
}

/// Returns `ln(max(k, 1))`, using a precomputed fast path for small integers.
pub fn lnf_u16(k: u16) -> f32 {
    lnf(k.max(1) as f32)
}

/// Deterministic `sinf` with finite sanitization (fallback `0.0`).
pub fn sinf(x: f32) -> f32 {
    if x.is_finite() {
        sanitize_f32(libm::sinf(x), 0.0)
    } else {
        0.0
    }
}

/// Deterministic `cosf` with finite sanitization (fallback `1.0`).
pub fn cosf(x: f32) -> f32 {
    if x.is_finite() {
        sanitize_f32(libm::cosf(x), 1.0)
    } else {
        1.0
    }
}

/// Deterministic pure-Rust `expf` (clamped input range; relative error `< 2e-6`).
pub fn expf(x: f32) -> f32 {
    let xc = clamp_finite(x, -80.0, 80.0);
    if xc == 0.0 {
        return 1.0;
    }
    let y = xc * core::f32::consts::LOG2_E;
    let kf = y.round();
    let f = y - kf;
    let t = f * core::f32::consts::LN_2;
    let p = 1.0
        + t * (1.0
            + t * (0.5
                + t * ((1.0 / 6.0)
                    + t * ((1.0 / 24.0) + t * ((1.0 / 120.0) + t * (1.0 / 720.0))))));
    let ki = kf as i32;
    let scale = f32::from_bits(((ki + 127) as u32) << 23);
    sanitize_f32(scale * p, 0.0)
}

/// Deterministic pure-Rust `exp2f` (clamped input range).
pub fn exp2f_det(x: f32) -> f32 {
    let xc = clamp_finite(x, -120.0, 120.0);
    if xc == 0.0 {
        return 1.0;
    }
    let kf = xc.round();
    let t = (xc - kf) * core::f32::consts::LN_2;
    let p = 1.0
        + t * (1.0
            + t * (0.5
                + t * ((1.0 / 6.0)
                    + t * ((1.0 / 24.0) + t * ((1.0 / 120.0) + t * (1.0 / 720.0))))));
    let ki = kf as i32;
    let scale = f32::from_bits(((ki + 127) as u32) << 23);
    sanitize_f32(scale * p, 0.0)
}

/// Deterministic pure-Rust `lnf`; returns `0.0` for non-finite or `x <= 0.0`.
pub fn lnf(x: f32) -> f32 {
    checked_lnf(x).unwrap_or(0.0)
}

/// Checked deterministic `lnf`; returns `None` for non-finite or `x <= 0.0`.
pub fn checked_lnf(x: f32) -> Option<f32> {
    if !x.is_finite() || x <= 0.0 {
        return None;
    }
    if x == 1.0 {
        return Some(0.0);
    }
    let mut bits = x.to_bits();
    let mut exp = ((bits >> 23) as i32) - 127;
    if exp == -127 {
        bits = (x * 8_388_608.0).to_bits();
        exp = ((bits >> 23) as i32) - 150;
    }
    let mut m = f32::from_bits((bits & 0x007F_FFFF) | 0x3F80_0000);
    if m > core::f32::consts::SQRT_2 {
        m *= 0.5;
        exp += 1;
    }
    let u = (m - 1.0) / (m + 1.0);
    let u2 = u * u;
    let poly = 1.0 + u2 * ((1.0 / 3.0) + u2 * (0.2 + u2 * ((1.0 / 7.0) + u2 * (1.0 / 9.0))));
    let ln_m = 2.0 * u * poly;
    Some(sanitize_f32((exp as f32) * core::f32::consts::LN_2 + ln_m, 0.0))
}

/// Deterministic `log1pf`; returns `0.0` for non-finite or `x <= -1.0`.
pub fn ln_1pf(x: f32) -> f32 {
    checked_ln_1pf(x).unwrap_or(0.0)
}

/// Checked deterministic `log1pf`; returns `None` for non-finite or `x <= -1.0`.
pub fn checked_ln_1pf(x: f32) -> Option<f32> {
    if !x.is_finite() || x <= -1.0 {
        return None;
    }
    let v = libm::log1pf(x);
    v.is_finite().then_some(v + 0.0)
}

/// Deterministic `powf`; returns `0.0` if either argument or the result is non-finite.
pub fn powf(base: f32, exp: f32) -> f32 {
    checked_powf(base, exp).unwrap_or(0.0)
}

/// Checked deterministic `powf`; returns `None` if either argument or the result is non-finite.
pub fn checked_powf(base: f32, exp: f32) -> Option<f32> {
    if !base.is_finite() || !exp.is_finite() {
        return None;
    }
    let v = libm::powf(base, exp);
    v.is_finite().then_some(v + 0.0)
}

/// Deterministic `cbrtf` with finite sanitization (fallback `0.0`).
pub fn cbrtf(x: f32) -> f32 {
    if x.is_finite() {
        sanitize_f32(libm::cbrtf(x), 0.0)
    } else {
        0.0
    }
}

/// IEEE-754 `sqrtf`; returns `0.0` for non-finite or `x <= 0.0`.
pub fn sqrtf(x: f32) -> f32 {
    checked_sqrtf(x).unwrap_or(0.0)
}

/// Checked IEEE-754 `sqrtf`; returns `None` for non-finite or `x < 0.0`.
pub fn checked_sqrtf(x: f32) -> Option<f32> {
    if !x.is_finite() || x < 0.0 {
        return None;
    }
    let v = x.sqrt();
    v.is_finite().then_some(v + 0.0)
}

/// Deterministic `atan2f` with finite sanitization (fallback `0.0`).
pub fn atan2f(y: f32, x: f32) -> f32 {
    if y.is_finite() && x.is_finite() {
        sanitize_f32(libm::atan2f(y, x), 0.0)
    } else {
        0.0
    }
}
