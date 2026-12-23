//! The twelve classic modes: one field equation, mixed twelve ways.
//!
//! Share links made since v0.4 point at these pictures, so this arithmetic is
//! frozen. The golden checksums in `lib.rs` fail if any of it rounds
//! differently.

use crate::fastmath::{clamp, cos, ease, fract, mix, one_minus, rotate, sin, smoothstep, tonemap};
use crate::lane::Lane;
use crate::{RenderState, Shaded, seed_components};

const TAU: f32 = core::f32::consts::TAU;

/// Work out everything about the frame that no pixel changes, and return the
/// function that shades one group of pixels.
pub(crate) fn field<L: Lane>(state: RenderState, elapsed_ms: f32) -> impl Fn(L, f32) -> Shaded<L> {
    let RenderState {
        pointer_x,
        pointer_y,
        pointer_down,
        mode,
        intensity,
        hue,
        seed,
        ..
    } = state;
    let time = elapsed_ms * 0.001;
    let (seed_x, seed_y) = seed_components(seed);
    let warp_x_gain = 1.15 + 0.15 * sin(time + seed_x);
    let warp_y_gain = 1.05 + 0.12 * cos(time * 0.7 + seed_y);
    let spin_rate = time * (0.22 + intensity * 0.2);
    let lane_gain = 4.6 + intensity * 1.4;
    let ring_gain = 5.0 + intensity * 2.7;
    let palette_offset = seed_x * 0.013 + seed_y * 0.009 + hue;
    let (spark_seed_x, spark_seed_y) = (seed_x * 2.1, seed_y * 1.7);

    move |nx, ny| {
        let dx = nx - pointer_x;
        let dy = ny - pointer_y;
        let pointer_dist = (dx * dx + dy * dy).sqrt();
        let pull = L::splat(0.08 + pointer_down * 0.42) / (pointer_dist + 0.16);

        let spin = pointer_dist * (0.58 + pointer_down * 1.6) + spin_rate;
        let (cs, sn) = (cos(spin + pull), sin(spin + pull));
        let (sx, sy) = rotate(nx, L::splat(ny), cs, sn);
        let radius = (sx * sx + sy * sy).sqrt();

        let warp_x = sx * warp_x_gain + pull * pointer_x * 0.18;
        let warp_y = sy * warp_y_gain + pull * pointer_y * 0.18;
        let noise = fbm(
            warp_x * 1.4 + time * 0.09,
            warp_y * 1.4 - time * 0.05,
            seed_x,
            seed_y,
        );

        let lane_wave = sin(sx * lane_gain + sy * 2.8 + radius * 3.4 - time * 1.7 + seed_y);
        let lane = smoothstep(0.78, 1.0, lane_wave.abs());
        let rings = one_minus(ridge(0.12, radius * ring_gain - time * 0.34));

        let spark_hash = hash21(
            (warp_x * 44.0 + spark_seed_x).floor(),
            (warp_y * 44.0 - spark_seed_y).floor(),
        );
        let spark = smoothstep(0.974, 1.0, spark_hash)
            * smoothstep(0.25, 0.0, radius)
            * (sin(spark_hash * 31.0 + time * 7.0) * 0.35 + 0.65);

        let core = smoothstep(1.08, 0.04, radius + noise * 0.16);
        let cursor_bloom = smoothstep(0.42, 0.0, pointer_dist) * (0.22 + pointer_down * 0.7);
        let sample = Sample {
            noise,
            lane,
            rings,
            core,
            spark,
            cursor_bloom,
            radius,
            sx,
            sy,
            pointer_dist,
        };
        let energy = clamp(sample.energy(mode, ny, time), 0.0, 1.65);
        let phase = sample.colour_phase(mode, time) + palette_offset;

        let vignette = smoothstep(1.62, 0.1, radius);
        let exposure = clamp(energy * intensity * (vignette * 0.74 + 0.68), 0.0, 1.6);
        let [red, green, blue] = palette(mode, phase);

        Shaded {
            red: tonemap(red * exposure + spark * 0.8 + cursor_bloom * 0.28),
            green: tonemap(green * exposure + spark * 0.85 + cursor_bloom * 0.36),
            blue: tonemap(blue * exposure + spark * 1.0 + cursor_bloom * 0.46),
            exposure,
        }
    }
}

/// The field terms every mode mixes its picture from.
#[derive(Clone, Copy)]
struct Sample<L> {
    noise: L,
    lane: L,
    rings: L,
    core: L,
    spark: L,
    cursor_bloom: L,
    radius: L,
    sx: L,
    sy: L,
    pointer_dist: L,
}

impl<L: Lane> Sample<L> {
    /// Mode-specific field mix. Shared geometry (noise, lanes, rings) is weighted
    /// so each mode is a different instrument rather than a palette swap.
    #[inline(always)]
    fn energy(self, mode: u32, ny: f32, time: f32) -> L {
        let Sample {
            noise,
            lane,
            rings,
            core,
            spark,
            cursor_bloom,
            radius,
            sx,
            sy,
            pointer_dist,
        } = self;

        match mode {
            // Aurora: original balanced mix.
            0 => {
                noise * 0.74
                    + lane * 0.28
                    + rings * 0.18
                    + core * 0.58
                    + spark * 1.25
                    + cursor_bloom
            }
            // Solar: corona — core and rings, almost no lanes.
            1 => core * 1.15 + rings * 0.55 + spark * 0.85 + noise * 0.22 + cursor_bloom * 1.2,
            // Circuit: manhattan lanes, hard edges.
            2 => lane * 1.15 + noise * 0.35 + spark * 1.6 + core * 0.18 + cursor_bloom,
            // Tunnel: concentric rings dominate.
            3 => rings * 1.25 + core * 0.7 + noise * 0.2 + spark * 0.4 + cursor_bloom,
            // Nebula: soft fBm cloud, almost no structure.
            4 => noise * 1.22 + core * 0.28 + spark * 0.55 + cursor_bloom * 0.7,
            // Lattice: axis-aligned weave.
            5 => {
                let grid =
                    one_minus(ridge(0.08, sx.abs() * 7.0)) * one_minus(ridge(0.08, sy.abs() * 7.0));
                grid * 0.95 + noise * 0.4 + spark * 0.9 + cursor_bloom
            }
            // Prism: spectral split along radius.
            6 => radius * 0.55 + rings * 0.7 + noise * 0.35 + spark * 1.1 + cursor_bloom,
            // Vortex: angular arms.
            7 => {
                let arms = sin(sy.atan2(sx) * 3.0 + time).abs();
                one_minus(smoothstep(0.0, 0.18, arms)) * 0.9
                    + core * 0.45
                    + noise * 0.3
                    + spark * 0.7
                    + cursor_bloom
            }
            // Tide: horizontal swell.
            8 => {
                let swell = sin(noise * 2.0 + (ny * 9.0 + time * 1.4)) * 0.5 + 0.5;
                swell * 0.85 + noise * 0.4 + spark * 0.5 + cursor_bloom
            }
            // Pulsar: breathing core.
            9 => {
                let pulse = sin(radius * 4.0 + time * 6.2) * 0.45 + 0.55;
                core * pulse * 1.35
                    + rings * one_minus(pulse) * 0.8
                    + spark * pulse
                    + noise * 0.15
                    + cursor_bloom
            }
            // Forge: ember sparks and heat.
            10 => spark * 2.1 + core * 0.7 + noise * 0.45 + lane * 0.12 + cursor_bloom * 0.8,
            // Eclipse: dark disk, bright rim.
            _ => {
                let rim = smoothstep(0.55, 0.72, radius) * smoothstep(1.05, 0.78, radius);
                rim * 1.4
                    + one_minus(core) * rings * 0.35
                    + spark * 0.25
                    + cursor_bloom * 1.4
                    + smoothstep(0.2, 0.0, pointer_dist) * 0.3
            }
        }
    }

    /// Where on its palette each mode places a pixel.
    #[inline(always)]
    fn colour_phase(self, mode: u32, time: f32) -> L {
        let Sample {
            noise,
            rings,
            radius,
            sx,
            sy,
            ..
        } = self;

        match mode {
            0 => noise * 0.72 + radius * 0.52 + time * 0.045,
            1 => radius * 0.76 - noise * 0.28 + time * 0.055,
            2 => (sx - sy) * 0.34 + noise * 0.64 + time * 0.037,
            3 => (sx + sy) * 0.34 + rings * 0.4 + time * 0.064,
            4 => noise * 1.18 - radius * 0.22 + time * 0.029,
            5 => sx.abs() * 0.62 + sy.abs() * 0.62 + noise * 0.3 + time * 0.041,
            6 => radius * 1.24 - rings * 0.36 + noise * 0.18 - time * 0.048,
            7 => (sx * sy) * 0.9 + noise * 0.44 + time * 0.072,
            8 => sy * 0.85 + noise * 0.4 + time * 0.05,
            9 => radius * 0.4 + time * 0.11 + noise * 0.2,
            10 => noise * 0.55 + fract(sx.abs() * 3.1 + sy.abs() * 2.7) + time * 0.06,
            _ => radius * 0.9 - noise * 0.5 + time * 0.033,
        }
    }
}

/// One colour channel of a palette: `floor + gain * wave(offset)`.
type Channel = (f32, f32, f32);

const PALETTES: [[Channel; 3]; 12] = [
    // Aurora.
    [(0.08, 0.92, 0.96), (0.18, 0.72, 0.55), (0.34, 0.66, 0.22)],
    // Solar.
    [(0.62, 0.38, 0.02), (0.22, 0.78, 0.18), (0.08, 0.44, 0.48)],
    // Circuit.
    [(0.12, 0.64, 0.34), (0.44, 0.56, 0.04), (0.24, 0.76, 0.68)],
    // Tunnel.
    [(0.42, 0.58, 0.11), (0.2, 0.62, 0.77), (0.36, 0.64, 0.44)],
    // Nebula: magenta and teal with a deep violet floor.
    [(0.28, 0.62, 0.86), (0.1, 0.5, 0.31), (0.44, 0.56, 0.63)],
    // Lattice: cold green-on-steel, low red content.
    [(0.06, 0.4, 0.5), (0.38, 0.62, 0.12), (0.3, 0.52, 0.86)],
    // Prism: broad full-spectrum sweep, evenly spaced phases.
    [(0.24, 0.76, 0.0), (0.24, 0.76, 0.333), (0.24, 0.76, 0.667)],
    // Vortex: ember tones biased warm.
    [(0.5, 0.5, 0.07), (0.16, 0.56, 0.42), (0.05, 0.35, 0.71)],
    // Tide: deep teal and foam.
    [(0.05, 0.45, 0.6), (0.28, 0.62, 0.18), (0.42, 0.58, 0.04)],
    // Pulsar: ice-white with electric blue.
    [(0.55, 0.45, 0.0), (0.6, 0.4, 0.12), (0.85, 0.15, 0.55)],
    // Forge: molten iron.
    [(0.72, 0.28, 0.05), (0.18, 0.42, 0.22), (0.04, 0.18, 0.7)],
    // Eclipse: gold rim on a near-black floor.
    [(0.08, 0.72, 0.08), (0.05, 0.42, 0.2), (0.04, 0.22, 0.48)],
];

#[inline(always)]
fn palette<L: Lane>(mode: u32, t: L) -> [L; 3] {
    let channels = &PALETTES[(mode as usize).min(PALETTES.len() - 1)];

    channels.map(|(floor, gain, offset)| {
        let wave = cos((t + offset) * TAU) * 0.5 + 0.5;
        wave * gain + floor
    })
}

/// Distance from the middle of each unit interval, eased over `width`.
#[inline(always)]
fn ridge<L: Lane>(width: f32, position: L) -> L {
    smoothstep(0.0, width, (fract(position) - 0.5).abs())
}

/// Rotation cosines and sines for each fBm octave.
///
/// `rot` only ever took the values `0.52 + octave * 0.17`, so these are compile
/// -time constants; they were previously recomputed with two trig calls per
/// octave per pixel.
const FBM_ROTATIONS: [(f32, f32); 3] = [
    (0.867_819_2, 0.496_880_14),
    (0.771_246, 0.636_537_2),
    (0.652_437_5, 0.757_842_6),
];

#[inline(always)]
fn fbm<L: Lane>(mut x: L, mut y: L, seed_x: f32, seed_y: f32) -> L {
    let mut sum = L::splat(0.0);
    let mut amp = 0.55_f32;
    let mut norm = 0.0_f32;

    for (cs, sn) in FBM_ROTATIONS {
        sum = sum + noise2(x + seed_x * 0.11, y - seed_y * 0.07) * amp;
        norm += amp;
        let (nx, ny) = rotate(x, y, cs, sn);
        x = nx * 1.92 + 3.17;
        y = ny * 1.92 - 1.41;
        amp *= 0.48;
    }

    sum / norm
}

#[inline(always)]
fn noise2<L: Lane>(x: L, y: L) -> L {
    let (ix, iy) = (x.floor(), y.floor());
    let (ux, uy) = (ease(x - ix), ease(y - iy));

    let a = hash21(ix, iy);
    let b = hash21(ix + 1.0, iy);
    let c = hash21(ix, iy + 1.0);
    let d = hash21(ix + 1.0, iy + 1.0);

    mix(mix(a, b, ux), mix(c, d, ux), uy)
}

#[inline(always)]
fn hash21<L: Lane>(x: L, y: L) -> L {
    let p = fract(x * 0.1031 + y * 0.113_69);
    let q = p * (p + 33.33);
    fract((q + q) * (p + 19.19))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palettes_stay_in_displayable_ranges() {
        for mode in 0..PALETTES.len() as u32 {
            for step in -20..=20 {
                for channel in palette(mode, step as f32 / 3.0) {
                    assert!(
                        (0.0..=1.0).contains(&channel),
                        "mode {mode} produced {channel} outside the displayable range"
                    );
                }
            }
        }
    }
}
