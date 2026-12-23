//! One numeric interface, two widths.
//!
//! Every field equation in the engine is written once, generically over
//! [`Lane`]. Instantiated with `f32` it shades one pixel; instantiated with
//! [`Wide`] it shades four neighbours at once. Each operation here is the same
//! correctly rounded IEEE-754 operation at both widths. There is no fused
//! multiply-add and no reciprocal estimate, because either would round
//! differently. The two instantiations therefore produce the same bits, and a
//! browser without WebAssembly SIMD draws exactly the picture that one with it
//! draws, only slower.
//!
//! Branches become masks. Code that would `return` or `break` for one pixel
//! records which lanes are finished, freezes them with [`Lane::select`], and
//! leaves early only when no lane still needs the work. At width one, that is
//! the original scalar control flow.

use core::ops::{Add, Div, Mul, Neg, Sub};

/// Widest lane any build uses, for sizing per-lane scratch arrays.
pub(crate) const MAX_LANES: usize = 4;

/// The outcome of a lane-by-lane comparison.
pub(crate) trait Mask: Copy {
    /// The same answer in every lane.
    fn splat(value: bool) -> Self;
    fn and(self, other: Self) -> Self;
    fn or(self, other: Self) -> Self;
    fn xor(self, other: Self) -> Self;
    fn not(self) -> Self;
    /// Whether any lane is set.
    fn any(self) -> bool;
}

/// Unsigned 32-bit integers with wrapping arithmetic, for the hash functions.
pub(crate) trait Bits: Copy {
    type Mask: Mask;

    fn splat(value: u32) -> Self;
    fn add(self, other: Self) -> Self;
    fn mul(self, factor: u32) -> Self;
    fn xor(self, other: Self) -> Self;
    fn and(self, mask: u32) -> Self;
    fn shift_right<const BY: u32>(self) -> Self;
    fn eq(self, other: Self) -> Self::Mask;
    fn select(mask: Self::Mask, yes: Self, no: Self) -> Self;
    /// The lanes in pixel order; entries past the width repeat the last lane.
    fn to_array(self) -> [u32; MAX_LANES];
}

/// `f32`, or several of them operated on together.
pub(crate) trait Lane:
    Copy
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<Output = Self>
    + Div<Output = Self>
    + Neg<Output = Self>
    + Add<f32, Output = Self>
    + Sub<f32, Output = Self>
    + Mul<f32, Output = Self>
    + Div<f32, Output = Self>
{
    type Mask: Mask;
    type Bits: Bits<Mask = Self::Mask>;

    /// Pixels carried by one value.
    const WIDTH: usize;

    fn splat(value: f32) -> Self;
    /// Build a value lane by lane. `lane` is called with `0..WIDTH`.
    fn from_fn(lane: impl FnMut(usize) -> f32) -> Self;
    /// The lanes in pixel order; entries past `WIDTH` repeat the last lane.
    fn to_array(self) -> [f32; MAX_LANES];

    fn floor(self) -> Self;
    fn sqrt(self) -> Self;
    fn abs(self) -> Self;

    fn lt(self, other: Self) -> Self::Mask;
    fn le(self, other: Self) -> Self::Mask;
    /// `mask ? yes : no`, lane by lane. The value not chosen is discarded, so it
    /// may be infinite or NaN.
    fn select(mask: Self::Mask, yes: Self, no: Self) -> Self;

    /// Truncate to a signed integer, saturating, with NaN becoming zero. This is
    /// what Rust's `as i32` does; the result is returned as its bit pattern.
    fn truncate(self) -> Self::Bits;
    /// Convert integers below 2^31, which is every hash fragment we make.
    fn from_int(bits: Self::Bits) -> Self;
    /// `2^-n` for a whole number `n >= 0`. Lanes below zero hold an unspecified
    /// power of two.
    fn exp2_neg_whole(self) -> Self;

    /// Add the first `count` lanes to `total`, strictly in pixel order, so a
    /// running total rounds exactly as a one-pixel loop would.
    fn accumulate(self, total: f32, count: usize) -> f32;
    /// Quantise channels already clamped to `0..=1` and write opaque RGBA.
    /// `out` may be shorter than `WIDTH` pixels at the end of a row.
    fn store_rgb(r: Self, g: Self, b: Self, out: &mut [u8]);

    #[inline(always)]
    fn gt(self, other: Self) -> Self::Mask {
        other.lt(self)
    }

    #[inline(always)]
    fn ge(self, other: Self) -> Self::Mask {
        other.le(self)
    }

    /// The value, or `floor` where it is lower (or NaN).
    #[inline(always)]
    fn at_least(self, floor: f32) -> Self {
        let floor = Self::splat(floor);
        Self::select(self.gt(floor), self, floor)
    }

    /// The smaller of two values; `other` wins if `self` is NaN.
    #[inline(always)]
    fn smaller(self, other: Self) -> Self {
        Self::select(self.lt(other), self, other)
    }

    /// The larger of two values; `other` wins if `self` is NaN.
    #[inline(always)]
    fn larger(self, other: Self) -> Self {
        Self::select(self.gt(other), self, other)
    }

    /// Apply a scalar function to each lane, for the rare library call that has
    /// no lane-wise form.
    #[inline(always)]
    fn map(self, function: impl Fn(f32) -> f32) -> Self {
        let lanes = self.to_array();
        Self::from_fn(|lane| function(lanes[lane]))
    }

    /// The angle of the point `(x, self)`.
    #[inline(always)]
    fn atan2(self, x: Self) -> Self {
        let (y, x) = (self.to_array(), x.to_array());
        Self::from_fn(|lane| libm::atan2f(y[lane], x[lane]))
    }
}

// --- One pixel -------------------------------------------------------------

impl Mask for bool {
    #[inline(always)]
    fn splat(value: bool) -> Self {
        value
    }
    #[inline(always)]
    fn and(self, other: Self) -> Self {
        self & other
    }
    #[inline(always)]
    fn or(self, other: Self) -> Self {
        self | other
    }
    #[inline(always)]
    fn xor(self, other: Self) -> Self {
        self ^ other
    }
    #[inline(always)]
    fn not(self) -> Self {
        !self
    }
    #[inline(always)]
    fn any(self) -> bool {
        self
    }
}

impl Bits for u32 {
    type Mask = bool;

    #[inline(always)]
    fn splat(value: u32) -> Self {
        value
    }
    #[inline(always)]
    fn add(self, other: Self) -> Self {
        self.wrapping_add(other)
    }
    #[inline(always)]
    fn mul(self, factor: u32) -> Self {
        self.wrapping_mul(factor)
    }
    #[inline(always)]
    fn xor(self, other: Self) -> Self {
        self ^ other
    }
    #[inline(always)]
    fn and(self, mask: u32) -> Self {
        self & mask
    }
    #[inline(always)]
    fn shift_right<const BY: u32>(self) -> Self {
        self >> BY
    }
    #[inline(always)]
    fn eq(self, other: Self) -> bool {
        self == other
    }
    #[inline(always)]
    fn select(mask: bool, yes: Self, no: Self) -> Self {
        if mask { yes } else { no }
    }
    #[inline(always)]
    fn to_array(self) -> [u32; MAX_LANES] {
        [self; MAX_LANES]
    }
}

impl Lane for f32 {
    type Mask = bool;
    type Bits = u32;
    const WIDTH: usize = 1;

    #[inline(always)]
    fn splat(value: f32) -> Self {
        value
    }
    #[inline(always)]
    fn from_fn(mut lane: impl FnMut(usize) -> f32) -> Self {
        lane(0)
    }
    #[inline(always)]
    fn to_array(self) -> [f32; MAX_LANES] {
        [self; MAX_LANES]
    }
    #[inline(always)]
    fn floor(self) -> Self {
        libm::floorf(self)
    }
    #[inline(always)]
    fn sqrt(self) -> Self {
        libm::sqrtf(self)
    }
    #[inline(always)]
    fn abs(self) -> Self {
        f32::from_bits(self.to_bits() & 0x7fff_ffff)
    }
    #[inline(always)]
    fn lt(self, other: Self) -> bool {
        self < other
    }
    #[inline(always)]
    fn le(self, other: Self) -> bool {
        self <= other
    }
    #[inline(always)]
    fn select(mask: bool, yes: Self, no: Self) -> Self {
        if mask { yes } else { no }
    }
    #[inline(always)]
    fn truncate(self) -> u32 {
        self as i32 as u32
    }
    #[inline(always)]
    fn from_int(bits: u32) -> Self {
        bits as i32 as f32
    }
    #[inline(always)]
    fn exp2_neg_whole(self) -> Self {
        let biased = 127_i32.saturating_sub(self as i32).clamp(1, 254);
        f32::from_bits((biased as u32) << 23)
    }
    #[inline(always)]
    fn accumulate(self, total: f32, _count: usize) -> f32 {
        total + self
    }
    #[inline(always)]
    fn store_rgb(r: Self, g: Self, b: Self, out: &mut [u8]) {
        out[0] = (r * 255.0) as u8;
        out[1] = (g * 255.0) as u8;
        out[2] = (b * 255.0) as u8;
        out[3] = 255;
    }
}

// --- Four pixels -----------------------------------------------------------

/// Implements each operator for `Wide op Wide` and `Wide op f32`.
#[cfg(any(not(target_arch = "wasm32"), target_feature = "simd128"))]
macro_rules! wide_operators {
    ($($op:ident :: $method:ident = $function:path;)*) => {$(
        impl $op for Wide {
            type Output = Wide;
            #[inline(always)]
            fn $method(self, other: Wide) -> Wide {
                Wide($function(self.0, other.0))
            }
        }

        impl $op<f32> for Wide {
            type Output = Wide;
            #[inline(always)]
            fn $method(self, other: f32) -> Wide {
                self.$method(Wide::splat(other))
            }
        }
    )*};
}

/// Write whole pixels, or just the ones that fit at the end of a row.
#[cfg(any(not(target_arch = "wasm32"), target_feature = "simd128"))]
#[inline(always)]
fn write_pixels(pixels: [u8; 16], out: &mut [u8]) {
    if let Some(whole) = out.first_chunk_mut::<16>() {
        *whole = pixels;
    } else {
        let len = out.len();
        out.copy_from_slice(&pixels[..len]);
    }
}

#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
pub(crate) use simd128::Wide;

/// WebAssembly 128-bit SIMD.
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
mod simd128 {
    use super::{Bits, Lane, MAX_LANES, Mask, write_pixels};
    use core::arch::wasm32::*;
    use core::ops::{Add, Div, Mul, Neg, Sub};

    #[derive(Clone, Copy)]
    pub(crate) struct Wide(v128);

    #[derive(Clone, Copy)]
    pub(crate) struct WideBits(v128);

    #[derive(Clone, Copy)]
    pub(crate) struct WideMask(v128);

    wide_operators! {
        Add::add = f32x4_add;
        Sub::sub = f32x4_sub;
        Mul::mul = f32x4_mul;
        Div::div = f32x4_div;
    }

    impl Neg for Wide {
        type Output = Wide;
        #[inline(always)]
        fn neg(self) -> Wide {
            Wide(f32x4_neg(self.0))
        }
    }

    impl Mask for WideMask {
        #[inline(always)]
        fn splat(value: bool) -> Self {
            WideMask(i32x4_splat(-i32::from(value)))
        }
        #[inline(always)]
        fn and(self, other: Self) -> Self {
            WideMask(v128_and(self.0, other.0))
        }
        #[inline(always)]
        fn or(self, other: Self) -> Self {
            WideMask(v128_or(self.0, other.0))
        }
        #[inline(always)]
        fn xor(self, other: Self) -> Self {
            WideMask(v128_xor(self.0, other.0))
        }
        #[inline(always)]
        fn not(self) -> Self {
            WideMask(v128_not(self.0))
        }
        #[inline(always)]
        fn any(self) -> bool {
            v128_any_true(self.0)
        }
    }

    impl Bits for WideBits {
        type Mask = WideMask;

        #[inline(always)]
        fn splat(value: u32) -> Self {
            WideBits(u32x4_splat(value))
        }
        #[inline(always)]
        fn add(self, other: Self) -> Self {
            WideBits(i32x4_add(self.0, other.0))
        }
        #[inline(always)]
        fn mul(self, factor: u32) -> Self {
            WideBits(i32x4_mul(self.0, u32x4_splat(factor)))
        }
        #[inline(always)]
        fn xor(self, other: Self) -> Self {
            WideBits(v128_xor(self.0, other.0))
        }
        #[inline(always)]
        fn and(self, mask: u32) -> Self {
            WideBits(v128_and(self.0, u32x4_splat(mask)))
        }
        #[inline(always)]
        fn shift_right<const BY: u32>(self) -> Self {
            WideBits(u32x4_shr(self.0, BY))
        }
        #[inline(always)]
        fn eq(self, other: Self) -> WideMask {
            WideMask(i32x4_eq(self.0, other.0))
        }
        #[inline(always)]
        fn select(mask: WideMask, yes: Self, no: Self) -> Self {
            WideBits(v128_bitselect(yes.0, no.0, mask.0))
        }
        #[inline(always)]
        fn to_array(self) -> [u32; MAX_LANES] {
            [
                u32x4_extract_lane::<0>(self.0),
                u32x4_extract_lane::<1>(self.0),
                u32x4_extract_lane::<2>(self.0),
                u32x4_extract_lane::<3>(self.0),
            ]
        }
    }

    impl Lane for Wide {
        type Mask = WideMask;
        type Bits = WideBits;
        const WIDTH: usize = 4;

        #[inline(always)]
        fn splat(value: f32) -> Self {
            Wide(f32x4_splat(value))
        }
        #[inline(always)]
        fn from_fn(mut lane: impl FnMut(usize) -> f32) -> Self {
            Wide(f32x4(lane(0), lane(1), lane(2), lane(3)))
        }
        #[inline(always)]
        fn to_array(self) -> [f32; MAX_LANES] {
            [
                f32x4_extract_lane::<0>(self.0),
                f32x4_extract_lane::<1>(self.0),
                f32x4_extract_lane::<2>(self.0),
                f32x4_extract_lane::<3>(self.0),
            ]
        }
        #[inline(always)]
        fn floor(self) -> Self {
            Wide(f32x4_floor(self.0))
        }
        #[inline(always)]
        fn sqrt(self) -> Self {
            Wide(f32x4_sqrt(self.0))
        }
        #[inline(always)]
        fn abs(self) -> Self {
            Wide(f32x4_abs(self.0))
        }
        #[inline(always)]
        fn lt(self, other: Self) -> WideMask {
            WideMask(f32x4_lt(self.0, other.0))
        }
        #[inline(always)]
        fn le(self, other: Self) -> WideMask {
            WideMask(f32x4_le(self.0, other.0))
        }
        #[inline(always)]
        fn select(mask: WideMask, yes: Self, no: Self) -> Self {
            Wide(v128_bitselect(yes.0, no.0, mask.0))
        }
        #[inline(always)]
        fn truncate(self) -> WideBits {
            WideBits(i32x4_trunc_sat_f32x4(self.0))
        }
        #[inline(always)]
        fn from_int(bits: WideBits) -> Self {
            Wide(f32x4_convert_i32x4(bits.0))
        }
        #[inline(always)]
        fn exp2_neg_whole(self) -> Self {
            let biased = i32x4_sub(i32x4_splat(127), i32x4_trunc_sat_f32x4(self.0));
            let clamped = i32x4_min(i32x4_max(biased, i32x4_splat(1)), i32x4_splat(254));
            Wide(i32x4_shl(clamped, 23))
        }
        #[inline(always)]
        fn accumulate(self, mut total: f32, count: usize) -> f32 {
            for value in self.to_array().into_iter().take(count) {
                total += value;
            }
            total
        }
        #[inline(always)]
        fn store_rgb(r: Self, g: Self, b: Self, out: &mut [u8]) {
            let scale = f32x4_splat(255.0);
            let r = i32x4_trunc_sat_f32x4(f32x4_mul(r.0, scale));
            let g = i32x4_trunc_sat_f32x4(f32x4_mul(g.0, scale));
            let b = i32x4_trunc_sat_f32x4(f32x4_mul(b.0, scale));
            let rg = v128_or(r, i32x4_shl(g, 8));
            let ba = v128_or(i32x4_shl(b, 16), u32x4_splat(0xff00_0000));
            let packed = v128_or(rg, ba);
            let (low, high) = (
                u64x2_extract_lane::<0>(packed).to_le_bytes(),
                u64x2_extract_lane::<1>(packed).to_le_bytes(),
            );
            let mut pixels = [0_u8; 16];
            pixels[..8].copy_from_slice(&low);
            pixels[8..].copy_from_slice(&high);
            write_pixels(pixels, out);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use portable::Wide;

/// Four lanes in plain Rust, for native builds. The optimiser turns these loops
/// into NEON or SSE, and `cargo test` can hold the wide path against the scalar
/// one without a browser.
#[cfg(not(target_arch = "wasm32"))]
mod portable {
    use super::{Bits, Lane, MAX_LANES, Mask, write_pixels};
    use core::array::from_fn;
    use core::ops::{Add, Div, Mul, Neg, Sub};

    #[derive(Clone, Copy)]
    pub(crate) struct Wide([f32; 4]);

    #[derive(Clone, Copy)]
    pub(crate) struct WideBits([u32; 4]);

    /// All ones where set, as SIMD hardware represents it.
    #[derive(Clone, Copy)]
    pub(crate) struct WideMask([u32; 4]);

    #[inline(always)]
    fn zip(a: [f32; 4], b: [f32; 4], f: impl Fn(f32, f32) -> f32) -> [f32; 4] {
        from_fn(|i| f(a[i], b[i]))
    }

    #[inline(always)]
    fn add(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
        zip(a, b, |a, b| a + b)
    }
    #[inline(always)]
    fn sub(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
        zip(a, b, |a, b| a - b)
    }
    #[inline(always)]
    fn mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
        zip(a, b, |a, b| a * b)
    }
    #[inline(always)]
    fn div(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
        zip(a, b, |a, b| a / b)
    }

    wide_operators! {
        Add::add = add;
        Sub::sub = sub;
        Mul::mul = mul;
        Div::div = div;
    }

    impl Neg for Wide {
        type Output = Wide;
        #[inline(always)]
        fn neg(self) -> Wide {
            Wide(from_fn(|i| -self.0[i]))
        }
    }

    #[inline(always)]
    fn mask(lanes: impl Fn(usize) -> bool) -> WideMask {
        WideMask(from_fn(|i| if lanes(i) { u32::MAX } else { 0 }))
    }

    impl Mask for WideMask {
        #[inline(always)]
        fn splat(value: bool) -> Self {
            mask(|_| value)
        }
        #[inline(always)]
        fn and(self, other: Self) -> Self {
            WideMask(from_fn(|i| self.0[i] & other.0[i]))
        }
        #[inline(always)]
        fn or(self, other: Self) -> Self {
            WideMask(from_fn(|i| self.0[i] | other.0[i]))
        }
        #[inline(always)]
        fn xor(self, other: Self) -> Self {
            WideMask(from_fn(|i| self.0[i] ^ other.0[i]))
        }
        #[inline(always)]
        fn not(self) -> Self {
            WideMask(from_fn(|i| !self.0[i]))
        }
        #[inline(always)]
        fn any(self) -> bool {
            self.0[0] | self.0[1] | self.0[2] | self.0[3] != 0
        }
    }

    impl Bits for WideBits {
        type Mask = WideMask;

        #[inline(always)]
        fn splat(value: u32) -> Self {
            WideBits([value; 4])
        }
        #[inline(always)]
        fn add(self, other: Self) -> Self {
            WideBits(from_fn(|i| self.0[i].wrapping_add(other.0[i])))
        }
        #[inline(always)]
        fn mul(self, factor: u32) -> Self {
            WideBits(from_fn(|i| self.0[i].wrapping_mul(factor)))
        }
        #[inline(always)]
        fn xor(self, other: Self) -> Self {
            WideBits(from_fn(|i| self.0[i] ^ other.0[i]))
        }
        #[inline(always)]
        fn and(self, mask: u32) -> Self {
            WideBits(from_fn(|i| self.0[i] & mask))
        }
        #[inline(always)]
        fn shift_right<const BY: u32>(self) -> Self {
            WideBits(from_fn(|i| self.0[i] >> BY))
        }
        #[inline(always)]
        fn eq(self, other: Self) -> WideMask {
            mask(|i| self.0[i] == other.0[i])
        }
        #[inline(always)]
        fn select(mask: WideMask, yes: Self, no: Self) -> Self {
            WideBits(from_fn(|i| (yes.0[i] & mask.0[i]) | (no.0[i] & !mask.0[i])))
        }
        #[inline(always)]
        fn to_array(self) -> [u32; MAX_LANES] {
            self.0
        }
    }

    impl Lane for Wide {
        type Mask = WideMask;
        type Bits = WideBits;
        const WIDTH: usize = 4;

        #[inline(always)]
        fn splat(value: f32) -> Self {
            Wide([value; 4])
        }
        #[inline(always)]
        fn from_fn(lane: impl FnMut(usize) -> f32) -> Self {
            Wide(from_fn(lane))
        }
        #[inline(always)]
        fn to_array(self) -> [f32; MAX_LANES] {
            self.0
        }
        #[inline(always)]
        fn floor(self) -> Self {
            Wide(from_fn(|i| self.0[i].floor()))
        }
        #[inline(always)]
        fn sqrt(self) -> Self {
            Wide(from_fn(|i| self.0[i].sqrt()))
        }
        #[inline(always)]
        fn abs(self) -> Self {
            Wide(from_fn(|i| self.0[i].abs()))
        }
        #[inline(always)]
        fn lt(self, other: Self) -> WideMask {
            mask(|i| self.0[i] < other.0[i])
        }
        #[inline(always)]
        fn le(self, other: Self) -> WideMask {
            mask(|i| self.0[i] <= other.0[i])
        }
        #[inline(always)]
        fn select(mask: WideMask, yes: Self, no: Self) -> Self {
            Wide(from_fn(|i| {
                f32::from_bits((yes.0[i].to_bits() & mask.0[i]) | (no.0[i].to_bits() & !mask.0[i]))
            }))
        }
        #[inline(always)]
        fn truncate(self) -> WideBits {
            WideBits(from_fn(|i| self.0[i] as i32 as u32))
        }
        #[inline(always)]
        fn from_int(bits: WideBits) -> Self {
            Wide(from_fn(|i| bits.0[i] as i32 as f32))
        }
        #[inline(always)]
        fn exp2_neg_whole(self) -> Self {
            Wide(from_fn(|i| <f32 as Lane>::exp2_neg_whole(self.0[i])))
        }
        #[inline(always)]
        fn accumulate(self, mut total: f32, count: usize) -> f32 {
            for value in self.0.into_iter().take(count) {
                total += value;
            }
            total
        }
        #[inline(always)]
        fn store_rgb(r: Self, g: Self, b: Self, out: &mut [u8]) {
            let mut pixels = [255_u8; 16];
            for (i, pixel) in pixels.chunks_exact_mut(4).enumerate() {
                pixel[0] = (r.0[i] * 255.0) as u8;
                pixel[1] = (g.0[i] * 255.0) as u8;
                pixel[2] = (b.0[i] * 255.0) as u8;
            }
            write_pixels(pixels, out);
        }
    }
}

/// The width this build renders with.
#[cfg(any(not(target_arch = "wasm32"), target_feature = "simd128"))]
pub(crate) type Widest = Wide;
#[cfg(all(target_arch = "wasm32", not(target_feature = "simd128")))]
pub(crate) type Widest = f32;

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLES: [f32; 12] = [
        0.0,
        -0.0,
        1.0,
        -1.5,
        0.499_999_97,
        7.999_999,
        -3.000_000_2,
        1e-30,
        2.4e9,
        -9.9e12,
        f32::INFINITY,
        f32::NAN,
    ];

    /// Every ordered pair of samples, four at a time.
    fn each_pair(mut check: impl FnMut([f32; 4], [f32; 4])) {
        let pairs: Vec<_> = SAMPLES
            .iter()
            .flat_map(|a| SAMPLES.iter().map(move |b| (*a, *b)))
            .collect();
        for chunk in pairs.chunks_exact(4) {
            check(
                core::array::from_fn(|i| chunk[i].0),
                core::array::from_fn(|i| chunk[i].1),
            );
        }
    }

    fn same(wide: Wide, scalar: impl Fn(usize) -> f32, what: &str) {
        for (lane, value) in wide.to_array().into_iter().enumerate() {
            let expected = scalar(lane);
            assert!(
                value.to_bits() == expected.to_bits() || (value.is_nan() && expected.is_nan()),
                "{what}: lane {lane} gave {value}, scalar gave {expected}"
            );
        }
    }

    #[test]
    fn wide_arithmetic_rounds_exactly_like_scalar() {
        each_pair(|a, b| {
            let (x, y) = (Wide::from_fn(|i| a[i]), Wide::from_fn(|i| b[i]));
            same(x + y, |i| a[i] + b[i], "add");
            same(x - y, |i| a[i] - b[i], "sub");
            same(x * y, |i| a[i] * b[i], "mul");
            same(x / y, |i| a[i] / b[i], "div");
            same(x.at_least(b[0]), |i| a[i].at_least(b[0]), "at_least");
            same(x.smaller(y), |i| a[i].smaller(b[i]), "smaller");
            same(x.larger(y), |i| a[i].larger(b[i]), "larger");
            same(x.atan2(y), |i| libm::atan2f(a[i], b[i]), "atan2");
            same(-x, |i| -a[i], "neg");
            same(Lane::floor(x), |i| libm::floorf(a[i]), "floor");
            same(Lane::sqrt(x), |i| libm::sqrtf(a[i]), "sqrt");
            same(Lane::abs(x), |i| a[i].abs(), "abs");
        });
    }

    #[test]
    fn powers_of_two_are_exact_over_the_normal_range() {
        for n in 0..=126 {
            let expected = 2.0_f32.powi(-n);
            assert_eq!(Lane::exp2_neg_whole(n as f32), expected);
            same(
                Wide::splat(n as f32).exp2_neg_whole(),
                |_| expected,
                "exp2_neg_whole",
            );
        }
    }

    #[test]
    fn comparisons_and_selection_agree_even_for_nan() {
        each_pair(|a, b| {
            let (x, y) = (Wide::from_fn(|i| a[i]), Wide::from_fn(|i| b[i]));
            let (yes, no) = (Wide::splat(1.0), Wide::splat(2.0));
            let pick = |set: bool| if set { 1.0 } else { 2.0 };
            same(Wide::select(x.lt(y), yes, no), |i| pick(a[i] < b[i]), "lt");
            same(Wide::select(x.le(y), yes, no), |i| pick(a[i] <= b[i]), "le");
            same(Wide::select(x.gt(y), yes, no), |i| pick(a[i] > b[i]), "gt");
            same(Wide::select(x.ge(y), yes, no), |i| pick(a[i] >= b[i]), "ge");
            assert_eq!(x.lt(y).any(), (0..4).any(|i| a[i] < b[i]));
            same(
                Wide::select(x.lt(y).not().and(x.le(y)), yes, no),
                |i| pick(a[i] == b[i]),
                "mask algebra",
            );
        });
    }

    #[test]
    fn integer_lanes_wrap_and_convert_like_scalar() {
        each_pair(|a, b| {
            let (x, y) = (Wide::from_fn(|i| a[i]), Wide::from_fn(|i| b[i]));
            let wide = x
                .truncate()
                .mul(0x9e37_79b1)
                .xor(y.truncate().mul(0x85eb_ca77))
                .add(WideBitsOf::splat(0x1234_5678))
                .shift_right::<16>()
                .and(0xfff7);
            same(
                Wide::from_int(wide),
                |i| {
                    let mixed = (a[i] as i32 as u32).wrapping_mul(0x9e37_79b1)
                        ^ (b[i] as i32 as u32).wrapping_mul(0x85eb_ca77);
                    ((mixed.wrapping_add(0x1234_5678) >> 16) & 0xfff7) as f32
                },
                "hash pipeline",
            );
        });
    }

    type WideBitsOf = <Wide as Lane>::Bits;

    #[test]
    fn a_short_row_end_receives_only_its_own_pixels() {
        let ramp = |scale: f32| Wide::from_fn(|i| i as f32 * scale);
        let mut whole = [7_u8; 16];
        Wide::store_rgb(ramp(0.1), ramp(0.2), ramp(0.3), &mut whole);
        assert!(whole.chunks(4).all(|pixel| pixel[3] == 255));

        for pixels in 1..4 {
            let mut buffer = [7_u8; 20];
            Wide::store_rgb(ramp(0.1), ramp(0.2), ramp(0.3), &mut buffer[..pixels * 4]);
            assert_eq!(buffer[..pixels * 4], whole[..pixels * 4]);
            assert!(buffer[pixels * 4..].iter().all(|byte| *byte == 7));
        }
    }

    #[test]
    fn accumulation_follows_pixel_order() {
        // Chosen so that any other order of addition rounds differently.
        let values = [1.0e8_f32, 3.0, -1.0e8, 5.0];
        let wide = Wide::from_fn(|i| values[i]);
        for count in 0..=4 {
            let expected = values[..count].iter().fold(0.25_f32, |sum, v| sum + v);
            assert_eq!(wide.accumulate(0.25, count).to_bits(), expected.to_bits());
        }
    }
}
