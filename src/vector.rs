//! The four-lane operations that [`Wide`](crate::lane::Wide) is built from, for
//! each architecture. Every one rounds exactly as the scalar operation does.

#[cfg(target_arch = "aarch64")]
pub(crate) use neon::*;
#[cfg(not(any(target_arch = "aarch64", target_arch = "wasm32")))]
pub(crate) use plain::*;
#[cfg(target_arch = "wasm32")]
pub(crate) use simd128::*;

/// Declares functions small enough that they must vanish into the pixel loop.
macro_rules! operations {
    ($(
        $name:ident $(<const $by:ident>)? ($($argument:ident: $kind:ty),*) -> $result:ty = $body:expr;
    )*) => {$(
        #[inline(always)]
        pub(crate) fn $name $(<const $by: u32>)? ($($argument: $kind),*) -> $result {
            $body
        }
    )*};
}

/// WebAssembly 128-bit SIMD.
#[cfg(target_arch = "wasm32")]
mod simd128 {
    use core::arch::wasm32::*;

    pub(crate) type Floats = v128;
    /// Unsigned integers, or a mask with all bits set in the chosen lanes.
    pub(crate) type Ints = v128;

    operations! {
        splat(value: f32) -> Floats = f32x4_splat(value);
        from_array(v: [f32; 4]) -> Floats = f32x4(v[0], v[1], v[2], v[3]);
        to_array(v: Floats) -> [f32; 4] = [
            f32x4_extract_lane::<0>(v),
            f32x4_extract_lane::<1>(v),
            f32x4_extract_lane::<2>(v),
            f32x4_extract_lane::<3>(v),
        ];
        add(a: Floats, b: Floats) -> Floats = f32x4_add(a, b);
        sub(a: Floats, b: Floats) -> Floats = f32x4_sub(a, b);
        mul(a: Floats, b: Floats) -> Floats = f32x4_mul(a, b);
        div(a: Floats, b: Floats) -> Floats = f32x4_div(a, b);
        neg(v: Floats) -> Floats = f32x4_neg(v);
        abs(v: Floats) -> Floats = f32x4_abs(v);
        floor(v: Floats) -> Floats = f32x4_floor(v);
        sqrt(v: Floats) -> Floats = f32x4_sqrt(v);
        lt(a: Floats, b: Floats) -> Ints = f32x4_lt(a, b);
        le(a: Floats, b: Floats) -> Ints = f32x4_le(a, b);
        select(mask: Ints, yes: Floats, no: Floats) -> Floats = v128_bitselect(yes, no, mask);
        truncate(v: Floats) -> Ints = i32x4_trunc_sat_f32x4(v);
        from_signed(v: Ints) -> Floats = f32x4_convert_i32x4(v);
        from_bits(v: Ints) -> Floats = v;

        splat_int(value: u32) -> Ints = u32x4_splat(value);
        int_array(v: Ints) -> [u32; 4] = [
            u32x4_extract_lane::<0>(v),
            u32x4_extract_lane::<1>(v),
            u32x4_extract_lane::<2>(v),
            u32x4_extract_lane::<3>(v),
        ];
        add_int(a: Ints, b: Ints) -> Ints = u32x4_add(a, b);
        sub_int(a: Ints, b: Ints) -> Ints = u32x4_sub(a, b);
        mul_int(a: Ints, b: Ints) -> Ints = u32x4_mul(a, b);
        eq_int(a: Ints, b: Ints) -> Ints = u32x4_eq(a, b);
        clamp_signed(v: Ints, low: i32, high: i32) -> Ints =
            i32x4_min(i32x4_max(v, i32x4_splat(low)), i32x4_splat(high));
        select_int(mask: Ints, yes: Ints, no: Ints) -> Ints = v128_bitselect(yes, no, mask);
        and(a: Ints, b: Ints) -> Ints = v128_and(a, b);
        or(a: Ints, b: Ints) -> Ints = v128_or(a, b);
        xor(a: Ints, b: Ints) -> Ints = v128_xor(a, b);
        not(v: Ints) -> Ints = v128_not(v);
        any(v: Ints) -> bool = v128_any_true(v);
        shift_left<const BY>(v: Ints) -> Ints = u32x4_shl(v, BY);
        shift_right<const BY>(v: Ints) -> Ints = u32x4_shr(v, BY);
    }
}

/// Arm NEON, for native builds on Apple silicon and other 64-bit Arm.
#[cfg(target_arch = "aarch64")]
mod neon {
    use core::arch::aarch64::*;
    use core::mem::transmute;

    pub(crate) type Floats = float32x4_t;
    /// Unsigned integers, or a mask with all bits set in the chosen lanes.
    pub(crate) type Ints = uint32x4_t;

    /// The same table, for intrinsics that are only sound where NEON exists.
    macro_rules! neon_operations {
        ($(
            $name:ident $(<const $by:ident>)? ($($argument:ident: $kind:ty),*) -> $result:ty = $body:expr;
        )*) => {
            operations! {$(
                // SAFETY: NEON is part of every aarch64 target this can build
                // for, and none of these operations touches memory. The
                // transmutes are between vectors and arrays of the same size.
                $name $(<const $by>)? ($($argument: $kind),*) -> $result = unsafe { $body };
            )*}
        };
    }

    neon_operations! {
        splat(value: f32) -> Floats = vdupq_n_f32(value);
        from_array(v: [f32; 4]) -> Floats = transmute::<[f32; 4], Floats>(v);
        to_array(v: Floats) -> [f32; 4] = transmute::<Floats, [f32; 4]>(v);
        add(a: Floats, b: Floats) -> Floats = vaddq_f32(a, b);
        sub(a: Floats, b: Floats) -> Floats = vsubq_f32(a, b);
        mul(a: Floats, b: Floats) -> Floats = vmulq_f32(a, b);
        div(a: Floats, b: Floats) -> Floats = vdivq_f32(a, b);
        neg(v: Floats) -> Floats = vnegq_f32(v);
        abs(v: Floats) -> Floats = vabsq_f32(v);
        floor(v: Floats) -> Floats = vrndmq_f32(v);
        sqrt(v: Floats) -> Floats = vsqrtq_f32(v);
        lt(a: Floats, b: Floats) -> Ints = vcltq_f32(a, b);
        le(a: Floats, b: Floats) -> Ints = vcleq_f32(a, b);
        select(mask: Ints, yes: Floats, no: Floats) -> Floats = vbslq_f32(mask, yes, no);
        truncate(v: Floats) -> Ints = vreinterpretq_u32_s32(vcvtq_s32_f32(v));
        from_signed(v: Ints) -> Floats = vcvtq_f32_s32(vreinterpretq_s32_u32(v));
        from_bits(v: Ints) -> Floats = vreinterpretq_f32_u32(v);

        splat_int(value: u32) -> Ints = vdupq_n_u32(value);
        int_array(v: Ints) -> [u32; 4] = transmute::<Ints, [u32; 4]>(v);
        add_int(a: Ints, b: Ints) -> Ints = vaddq_u32(a, b);
        sub_int(a: Ints, b: Ints) -> Ints = vsubq_u32(a, b);
        mul_int(a: Ints, b: Ints) -> Ints = vmulq_u32(a, b);
        eq_int(a: Ints, b: Ints) -> Ints = vceqq_u32(a, b);
        clamp_signed(v: Ints, low: i32, high: i32) -> Ints = vreinterpretq_u32_s32(vminq_s32(
            vmaxq_s32(vreinterpretq_s32_u32(v), vdupq_n_s32(low)),
            vdupq_n_s32(high),
        ));
        select_int(mask: Ints, yes: Ints, no: Ints) -> Ints = vbslq_u32(mask, yes, no);
        and(a: Ints, b: Ints) -> Ints = vandq_u32(a, b);
        or(a: Ints, b: Ints) -> Ints = vorrq_u32(a, b);
        xor(a: Ints, b: Ints) -> Ints = veorq_u32(a, b);
        not(v: Ints) -> Ints = vmvnq_u32(v);
        any(v: Ints) -> bool = vmaxvq_u32(v) != 0;
        // A negative count shifts right. Both fold to immediate shifts.
        shift_left<const BY>(v: Ints) -> Ints = vshlq_u32(v, vdupq_n_s32(BY as i32));
        shift_right<const BY>(v: Ints) -> Ints = vshlq_u32(v, vdupq_n_s32(-(BY as i32)));
    }
}

/// Plain Rust, for other native targets. It draws the same picture, but the
/// optimiser rarely turns it into vector instructions, so expect scalar speed.
#[cfg(not(any(target_arch = "aarch64", target_arch = "wasm32")))]
mod plain {
    use core::array::from_fn;

    pub(crate) type Floats = [f32; 4];
    /// Unsigned integers, or a mask with all bits set in the chosen lanes.
    pub(crate) type Ints = [u32; 4];

    fn mask(set: bool) -> u32 {
        if set { u32::MAX } else { 0 }
    }

    operations! {
        splat(value: f32) -> Floats = [value; 4];
        from_array(v: [f32; 4]) -> Floats = v;
        to_array(v: Floats) -> [f32; 4] = v;
        add(a: Floats, b: Floats) -> Floats = from_fn(|i| a[i] + b[i]);
        sub(a: Floats, b: Floats) -> Floats = from_fn(|i| a[i] - b[i]);
        mul(a: Floats, b: Floats) -> Floats = from_fn(|i| a[i] * b[i]);
        div(a: Floats, b: Floats) -> Floats = from_fn(|i| a[i] / b[i]);
        neg(v: Floats) -> Floats = v.map(|lane| -lane);
        abs(v: Floats) -> Floats = v.map(f32::abs);
        floor(v: Floats) -> Floats = v.map(f32::floor);
        sqrt(v: Floats) -> Floats = v.map(f32::sqrt);
        lt(a: Floats, b: Floats) -> Ints = from_fn(|i| mask(a[i] < b[i]));
        le(a: Floats, b: Floats) -> Ints = from_fn(|i| mask(a[i] <= b[i]));
        select(mask: Ints, yes: Floats, no: Floats) -> Floats =
            from_bits(select_int(mask, yes.map(f32::to_bits), no.map(f32::to_bits)));
        truncate(v: Floats) -> Ints = v.map(|lane| lane as i32 as u32);
        from_signed(v: Ints) -> Floats = v.map(|lane| lane as i32 as f32);
        from_bits(v: Ints) -> Floats = v.map(f32::from_bits);

        splat_int(value: u32) -> Ints = [value; 4];
        int_array(v: Ints) -> [u32; 4] = v;
        add_int(a: Ints, b: Ints) -> Ints = from_fn(|i| a[i].wrapping_add(b[i]));
        sub_int(a: Ints, b: Ints) -> Ints = from_fn(|i| a[i].wrapping_sub(b[i]));
        mul_int(a: Ints, b: Ints) -> Ints = from_fn(|i| a[i].wrapping_mul(b[i]));
        eq_int(a: Ints, b: Ints) -> Ints = from_fn(|i| mask(a[i] == b[i]));
        clamp_signed(v: Ints, low: i32, high: i32) -> Ints =
            v.map(|lane| (lane as i32).clamp(low, high) as u32);
        select_int(mask: Ints, yes: Ints, no: Ints) -> Ints =
            from_fn(|i| (yes[i] & mask[i]) | (no[i] & !mask[i]));
        and(a: Ints, b: Ints) -> Ints = from_fn(|i| a[i] & b[i]);
        or(a: Ints, b: Ints) -> Ints = from_fn(|i| a[i] | b[i]);
        xor(a: Ints, b: Ints) -> Ints = from_fn(|i| a[i] ^ b[i]);
        not(v: Ints) -> Ints = v.map(|lane| !lane);
        any(v: Ints) -> bool = v[0] | v[1] | v[2] | v[3] != 0;
        shift_left<const BY>(v: Ints) -> Ints = v.map(|lane| lane << BY);
        shift_right<const BY>(v: Ints) -> Ints = v.map(|lane| lane >> BY);
    }
}
