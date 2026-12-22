//! det `f32` math; canonicalizes `-0.0`, `NaN`, and `±Inf` under `-fp-contract=off`

/// maps `NaN`/`±Inf` to `fallback` (or `0.0`) and `-0.0` to `+0.0`
pub fn sanitize_f32(x: f32, fallback: f32) -> f32 {
    if x.is_finite() {
        x + 0.0
    } else if fallback.is_finite() {
        fallback + 0.0
    } else {
        0.0
    }
}

/// clamps to `[lo, hi]` without nan propagation; falls back to sanitized `lo` if `lo > hi`
pub fn clamp_finite(x: f32, lo: f32, hi: f32) -> f32 {
    let slo = sanitize_f32(lo, 0.0);
    let shi = sanitize_f32(hi, 0.0);
    if !x.is_finite() || slo > shi {
        return slo;
    }
    sanitize_f32(x.max(slo).min(shi), slo)
}

/// `ln(max(k, 1))`
pub fn lnf_u16(k: u16) -> f32 {
    lnf(k.max(1) as f32)
}

pub fn sinf(x: f32) -> f32 {
    if x.is_finite() {
        sanitize_f32(libm::sinf(x), 0.0)
    } else {
        0.0
    }
}

pub fn cosf(x: f32) -> f32 {
    if x.is_finite() {
        sanitize_f32(libm::cosf(x), 1.0)
    } else {
        1.0
    }
}

/// pure-rust `expf`, clamped to `[-80, 80]`, rel err `< 2e-6`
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

/// pure-rust `exp2f`, clamped to `[-120, 120]`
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

/// returns `0.0` for non-finite or `x <= 0.0`
pub fn lnf(x: f32) -> f32 {
    checked_lnf(x).unwrap_or(0.0)
}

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

/// returns `0.0` for non-finite or `x <= -1.0`
pub fn ln_1pf(x: f32) -> f32 {
    checked_ln_1pf(x).unwrap_or(0.0)
}

pub fn checked_ln_1pf(x: f32) -> Option<f32> {
    if !x.is_finite() || x <= -1.0 {
        return None;
    }
    let v = libm::log1pf(x);
    v.is_finite().then_some(v + 0.0)
}

pub fn powf(base: f32, exp: f32) -> f32 {
    checked_powf(base, exp).unwrap_or(0.0)
}

pub fn checked_powf(base: f32, exp: f32) -> Option<f32> {
    if !base.is_finite() || !exp.is_finite() {
        return None;
    }
    let v = libm::powf(base, exp);
    v.is_finite().then_some(v + 0.0)
}

pub fn cbrtf(x: f32) -> f32 {
    if x.is_finite() {
        sanitize_f32(libm::cbrtf(x), 0.0)
    } else {
        0.0
    }
}

pub fn sqrtf(x: f32) -> f32 {
    checked_sqrtf(x).unwrap_or(0.0)
}

pub fn checked_sqrtf(x: f32) -> Option<f32> {
    if !x.is_finite() || x < 0.0 {
        return None;
    }
    let v = x.sqrt();
    v.is_finite().then_some(v + 0.0)
}

pub fn atan2f(y: f32, x: f32) -> f32 {
    if y.is_finite() && x.is_finite() {
        sanitize_f32(libm::atan2f(y, x), 0.0)
    } else {
        0.0
    }
}
