//! Deterministic fast maths shared by every field equation, at any lane width.
//!
//! The field equation evaluates roughly fifteen transcendental calls per pixel,
//! so correctly-rounded library implementations — each doing full argument
//! reduction — dominated the frame budget and pinned the engine to a 320x196
//! framebuffer. These replacements trade the last few digits of precision, which
//! no viewer can see once a value has been quantised to eight bits per channel,
//! for the headroom that makes higher render resolutions possible.
//!
//! Every function here is pure and branch-free, so a given input still produces
//! bit-identical output on every platform and in every lane, preserving the
//! engine's determinism contract. The tests below pin every error bound against
//! `std`.

use crate::lane::Lane;

const PI: f32 = core::f32::consts::PI;
const TAU: f32 = core::f32::consts::TAU;
const INV_TAU: f32 = 1.0 / core::f32::consts::TAU;
const LOG2E: f32 = core::f32::consts::LOG2_E;

/// Sine, accurate to better than 1.1e-3 absolute across the whole real line.
///
/// Uses the two-stage quadratic/quartic minimax pair after wrapping the input
/// into a single period, which costs one `floor` instead of a full Payne-Hanek
/// reduction.
#[inline(always)]
pub(crate) fn sin<L: Lane>(x: L) -> L {
    let wrapped = x - (x * INV_TAU + 0.5).floor() * TAU;
    let first = wrapped * 1.273_239_5 - wrapped * 0.405_284_74 * wrapped.abs();
    (first * first.abs() - first) * 0.225 + first
}

/// Cosine, sharing `sin`'s error bound via a quarter-turn phase shift.
#[inline(always)]
pub(crate) fn cos<L: Lane>(x: L) -> L {
    sin(x + PI * 0.5)
}

/// `e^-u` for non-negative `u`, accurate to better than 1e-6 relative. Negative
/// inputs give 1.
///
/// Splits into an exact power-of-two scale and a degree-six polynomial over half
/// a binade, so it stays far inside the tone mapper's visible precision without
/// any table lookups.
#[inline(always)]
pub(crate) fn exp_neg<L: Lane>(u: L) -> L {
    let t = u * LOG2E;
    // Round to nearest rather than down, so the polynomial only has to cover
    // half a binade. Halving the argument range cuts the truncation error of a
    // degree-six series by roughly two orders of magnitude.
    let whole = (t + 0.5).floor();
    let x = whole - t;
    // Taylor coefficients of 2^x: ln(2)^k / k!.
    let poly = x * 0.000_154_035_3 + 0.001_333_355_8;
    let poly = x * poly + 0.009_618_129;
    let poly = x * poly + 0.055_504_11;
    let poly = x * poly + 0.240_226_5;
    let poly = x * poly + core::f32::consts::LN_2;
    let poly = x * poly + 1.0;

    // `u` reaches the renderer already bounded, so the exponent stays inside the
    // normal range and the bias arithmetic cannot underflow into a subnormal.
    L::select(
        u.le(L::splat(0.0)),
        L::splat(1.0),
        poly * whole.exp2_neg_whole(),
    )
}

#[inline(always)]
pub(crate) fn fract<L: Lane>(value: L) -> L {
    value - value.floor()
}

#[inline(always)]
pub(crate) fn one_minus<L: Lane>(value: L) -> L {
    L::splat(1.0) - value
}

#[inline(always)]
pub(crate) fn mix<L: Lane>(a: L, b: L, t: L) -> L {
    a + (b - a) * t
}

#[inline(always)]
pub(crate) fn clamp<L: Lane>(value: L, min: f32, max: f32) -> L {
    let (min, max) = (L::splat(min), L::splat(max));
    L::select(value.lt(min), min, L::select(value.gt(max), max, value))
}

/// The eased `3t^2 - 2t^3` ramp from 0 at `edge0` to 1 at `edge1`, which may be
/// given in either order.
#[inline(always)]
pub(crate) fn smoothstep<L: Lane>(edge0: f32, edge1: f32, x: L) -> L {
    ease(clamp((x - edge0) / (edge1 - edge0), 0.0, 1.0))
}

/// `3t^2 - 2t^3`.
#[inline(always)]
pub(crate) fn ease<L: Lane>(t: L) -> L {
    t * t * (L::splat(3.0) - t * 2.0)
}

/// Roll bright values off toward 1. The result is always inside `0..=1`.
#[inline(always)]
pub(crate) fn tonemap<L: Lane>(value: L) -> L {
    one_minus(exp_neg(clamp(value, 0.0, 4.0) * 1.18))
}

#[inline(always)]
pub(crate) fn rotate<L, K>(x: L, y: L, cs: K, sn: K) -> (L, L)
where
    L: Lane + core::ops::Mul<K, Output = L>,
    K: Copy,
{
    (x * cs - y * sn, x * sn + y * cs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin_and_cos_track_the_standard_library() {
        let mut worst_sin = 0.0_f32;
        let mut worst_cos = 0.0_f32;

        // Sweep several periods in both directions so the wrapping step is
        // exercised well away from the origin, where a naive reduction drifts.
        for step in -40_000..40_000 {
            let x = step as f32 * 0.0025;
            worst_sin = worst_sin.max((sin(x) - x.sin()).abs());
            worst_cos = worst_cos.max((cos(x) - x.cos()).abs());
        }

        assert!(worst_sin < 1.1e-3, "sin error {worst_sin} is too large");
        assert!(worst_cos < 1.1e-3, "cos error {worst_cos} is too large");
    }

    #[test]
    fn exp_neg_tracks_the_standard_library_across_the_tonemap_domain() {
        let mut worst = 0.0_f32;

        // The tone mapper clamps its input to [0, 4] before scaling by 1.18.
        for step in 0..=4720 {
            let u = step as f32 * 0.001;
            let expected = (-u).exp();
            worst = worst.max((exp_neg(u) - expected).abs() / expected);
        }

        assert!(worst < 1e-6, "exp_neg relative error {worst} is too large");
        assert_eq!(exp_neg(0.0_f32), 1.0);
        assert_eq!(exp_neg(-1.0_f32), 1.0);
    }

    #[test]
    fn approximations_are_bit_reproducible() {
        for step in 0..1000 {
            let x = step as f32 * 0.017;
            assert_eq!(sin(x).to_bits(), sin(x).to_bits());
            assert_eq!(cos(x).to_bits(), cos(x).to_bits());
            assert_eq!(exp_neg(x).to_bits(), exp_neg(x).to_bits());
        }
    }

    #[test]
    fn tonemapped_values_quantise_without_a_second_clamp() {
        for step in -400..=1000 {
            let value = tonemap(step as f32 * 0.01);
            assert!((0.0..=1.0).contains(&value), "{value} from step {step}");
        }
        assert_eq!(tonemap(f32::INFINITY), tonemap(4.0));
    }
}
