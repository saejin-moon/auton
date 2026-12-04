//! Cross-platform bit-exact deterministic floating-point math (`libm` software IEEE-754).
//!
//! Avoids host OS C `libm` ULP divergence across Linux/macOS/Windows and sanitizes
//! NaN / `-0.0` before values enter persistent simulation state.

/// Sanitize a float to avoid `NaN`, `±inf`, and `-0.0`.
#[inline]
pub fn sanitize_f32(x: f32, fallback: f32) -> f32 {
    if !x.is_finite() {
        fallback
    } else if x == 0.0 {
        0.0
    } else {
        x
    }
}

/// Safe clamp that never propagates `NaN` (`f32::NAN.clamp(a, b)` returns `NaN` in Rust std).
#[inline]
pub fn clamp_finite(x: f32, lo: f32, hi: f32) -> f32 {
    if !x.is_finite() {
        lo
    } else if x < lo {
        lo
    } else if x > hi {
        hi
    } else if x == 0.0 {
        0.0
    } else {
        x
    }
}

#[inline]
pub fn sinf(x: f32) -> f32 {
    sanitize_f32(libm::sinf(x), 0.0)
}

#[inline]
pub fn cosf(x: f32) -> f32 {
    sanitize_f32(libm::cosf(x), 1.0)
}

#[inline]
pub fn expf(x: f32) -> f32 {
    sanitize_f32(libm::expf(clamp_finite(x, -80.0, 80.0)), 0.0)
}

#[inline]
pub fn lnf(x: f32) -> f32 {
    if !x.is_finite() || x <= 0.0 {
        return 0.0;
    }
    sanitize_f32(libm::logf(x), 0.0)
}

#[inline]
pub fn ln_1pf(x: f32) -> f32 {
    if !x.is_finite() || x <= -1.0 {
        return 0.0;
    }
    sanitize_f32(libm::log1pf(x), 0.0)
}

#[inline]
pub fn powf(base: f32, exp: f32) -> f32 {
    if !base.is_finite() || !exp.is_finite() {
        return 0.0;
    }
    sanitize_f32(libm::powf(base, exp), 0.0)
}

#[inline]
pub fn cbrtf(x: f32) -> f32 {
    sanitize_f32(libm::cbrtf(x), 0.0)
}

#[inline]
pub fn sqrtf(x: f32) -> f32 {
    if !x.is_finite() || x <= 0.0 {
        return 0.0;
    }
    sanitize_f32(libm::sqrtf(x), 0.0)
}

#[inline]
pub fn atan2f(y: f32, x: f32) -> f32 {
    sanitize_f32(libm::atan2f(y, x), 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_nan_and_negative_zero() {
        assert_eq!(sanitize_f32(f32::NAN, 1.0), 1.0);
        assert_eq!(sanitize_f32(-0.0, 1.0).to_bits(), 0.0_f32.to_bits());
        assert_eq!(clamp_finite(f32::NAN, 0.0, 5.0), 0.0);
        assert_eq!(sqrtf(-4.0), 0.0);
    }
}
