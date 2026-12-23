//! The glow and colour grade the page adds on the GPU, done on the CPU, so that
//! a file from here looks like an image saved there.
//!
//! `web/src/renderer.ts` is the original. Its upscaling pass is left out: here
//! the engine always draws at the final size.

use crate::draw::for_each_strip;

const BLOOM_HEIGHT: usize = 196;
const BLOOM_LEVELS: usize = 6;

type Rgb = [f32; 3];

/// A small image of unclamped colours.
struct Plane {
    width: usize,
    height: usize,
    texels: Vec<Rgb>,
}

impl Plane {
    fn new(width: usize, height: usize, texel: impl Fn(usize, usize) -> Rgb + Sync) -> Self {
        let mut texels = vec![[0.0; 3]; width * height];
        for_each_strip(&mut texels, width, |first_row, strip| {
            for (index, out) in strip.iter_mut().enumerate() {
                *out = texel(index % width, first_row + index / width);
            }
        });
        Self {
            width,
            height,
            texels,
        }
    }

    /// Fill a plane from a function of `0..=1` coordinates.
    fn scaled(width: usize, height: usize, texel: impl Fn(f32, f32) -> Rgb + Sync) -> Self {
        Self::new(width, height, |x, y| {
            texel(
                (x as f32 + 0.5) / width as f32,
                (y as f32 + 0.5) / height as f32,
            )
        })
    }

    fn sample(&self, u: f32, v: f32) -> Rgb {
        bilinear(self.width, self.height, u, v, |x, y| {
            self.texels[y * self.width + x]
        })
    }

    /// Weighted sum of samples around a point, `reach` of this plane's texels
    /// apart.
    fn gather(&self, u: f32, v: f32, taps: &[(f32, f32, f32)]) -> Rgb {
        let (step_x, step_y) = (1.0 / self.width as f32, 1.0 / self.height as f32);
        let mut sum = [0.0; 3];
        for (dx, dy, weight) in taps {
            let tap = self.sample(u + dx * step_x, v + dy * step_y);
            for (total, value) in sum.iter_mut().zip(tap) {
                *total += value * weight;
            }
        }
        sum
    }
}

const DOWN: [(f32, f32, f32); 5] = [
    (0.0, 0.0, 0.5),
    (-1.0, -1.0, 0.125),
    (1.0, -1.0, 0.125),
    (-1.0, 1.0, 0.125),
    (1.0, 1.0, 0.125),
];

const UP: [(f32, f32, f32); 9] = [
    (0.0, 0.0, 0.25),
    (-1.0, 0.0, 0.125),
    (1.0, 0.0, 0.125),
    (0.0, -1.0, 0.125),
    (0.0, 1.0, 0.125),
    (-1.0, -1.0, 0.0625),
    (1.0, -1.0, 0.0625),
    (-1.0, 1.0, 0.0625),
    (1.0, 1.0, 0.0625),
];

/// Add glow, grade and dither to an RGBA frame, in place.
pub fn finish(frame: &mut [u8], width: usize, height: usize, glow: f32) {
    let bloom = (glow > 0.0).then(|| bloom(frame, width, height));
    let strength = glow * 0.42;

    for_each_strip(frame, width * 4, |first_row, strip| {
        for (row, pixels) in strip.chunks_exact_mut(width * 4).enumerate() {
            let y = first_row + row;
            let v = (y as f32 + 0.5) / height as f32;

            for (x, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let halo = bloom.as_ref().map_or([0.0; 3], |bloom| {
                    bloom
                        .sample((x as f32 + 0.5) / width as f32, v)
                        .map(|value| value * strength)
                });
                let colour = [pixel[0], pixel[1], pixel[2]].map(|byte| f32::from(byte) / 255.0);
                // The GPU counts rows from the bottom.
                let noise = (dither(x as f32 + 0.5, (height - y) as f32 - 0.5) - 0.5) / 255.0;

                for (byte, value) in pixel.iter_mut().zip(grade(colour, halo)) {
                    *byte = ((value + noise).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                }
            }
        }
    });
}

/// Sample a grid at `0..=1` coordinates as a GPU does, holding the edge beyond
/// them.
fn bilinear(
    width: usize,
    height: usize,
    u: f32,
    v: f32,
    read: impl Fn(usize, usize) -> Rgb,
) -> Rgb {
    let across = |at: f32, size: usize| {
        let at = (at * size as f32 - 0.5).clamp(0.0, (size - 1) as f32);
        let near = at as usize;
        (near, (near + 1).min(size - 1), at - near as f32)
    };
    let (x0, x1, fx) = across(u, width);
    let (y0, y1, fy) = across(v, height);
    let row = |y: usize| blend(read(x0, y), read(x1, y), fx);
    blend(row(y0), row(y1), fy)
}

/// The frame shrunk to `width` x `height` as a GPU shrinks it: by blending its
/// two nearest mipmaps, each half the size of the one before.
///
/// A plain average is close, but bright details then glow visibly more than
/// they do on the page.
fn shrink(frame: &[u8], from: (usize, usize), width: usize, height: usize) -> Plane {
    let rate = (from.0 as f32 / width as f32).max(from.1 as f32 / height as f32);
    let level = rate.log2().max(0.0);
    let read = |x: usize, y: usize| {
        let at = (y * from.0 + x) * 4;
        [frame[at], frame[at + 1], frame[at + 2]].map(|byte| f32::from(byte) / 255.0)
    };
    let half = |size: usize| (size / 2).max(1);

    // The full-size level is only ever copied when the frame is a small one.
    let mut near = if level < 1.0 {
        Plane::new(from.0, from.1, read)
    } else {
        Plane::scaled(half(from.0), half(from.1), |u, v| {
            bilinear(from.0, from.1, u, v, read)
        })
    };
    for _ in 1..level as usize {
        near = Plane::scaled(half(near.width), half(near.height), |u, v| {
            near.sample(u, v)
        });
    }
    let far = Plane::scaled(half(near.width), half(near.height), |u, v| {
        near.sample(u, v)
    });

    Plane::scaled(width, height, |u, v| {
        blend(near.sample(u, v), far.sample(u, v), level.fract())
    })
}

/// Blurred copy of the frame's bright parts, always 196 rows tall so that glow
/// is as wide in a 4K still as in a small preview.
fn bloom(frame: &[u8], width: usize, height: usize) -> Plane {
    let bloom_width = (BLOOM_HEIGHT as f32 * width as f32 / height as f32).round() as usize;
    let mut bright = shrink(frame, (width, height), bloom_width.max(2), BLOOM_HEIGHT);
    for texel in &mut bright.texels {
        let kept = smoothstep(0.32, 0.95, peak(*texel));
        *texel = texel.map(|value| value * kept);
    }

    let mut levels = vec![bright];
    for level in 1..BLOOM_LEVELS {
        let finer = &levels[level - 1];
        let (w, h) = (
            (bloom_width >> level).max(2),
            (BLOOM_HEIGHT >> level).max(2),
        );
        levels.push(resample(finer, w, h, &DOWN));
    }

    // Each level adds itself to the finer one above it.
    let mut result = levels.pop().expect("there are six levels");
    while let Some(mut finer) = levels.pop() {
        let spread = resample(&result, finer.width, finer.height, &UP);
        for (texel, added) in finer.texels.iter_mut().zip(spread.texels) {
            for (value, more) in texel.iter_mut().zip(added) {
                *value += more;
            }
        }
        result = finer;
    }
    result
}

fn resample(source: &Plane, width: usize, height: usize, taps: &[(f32, f32, f32)]) -> Plane {
    Plane::scaled(width, height, |u, v| source.gather(u, v, taps))
}

fn grade(colour: Rgb, halo: Rgb) -> Rgb {
    let energy = dot(colour, [0.299, 0.587, 0.114]);
    let c = colour.map(|value| mix(value, value * (0.92 + energy * 0.18), 0.35));
    let grey = dot(c, [0.213, 0.715, 0.072]);
    let c = c
        .map(|value| mix(grey, value, 1.18).max(0.0))
        .map(|value| ((value - 0.5) * 1.05 + 0.5).max(0.0));

    let mut lit = [0.0; 3];
    for ((out, value), halo) in lit.iter_mut().zip(c).zip(halo) {
        *out = value + halo * (1.0 - value.min(1.0) * 0.65);
    }

    // Roll the shoulder off so glow brightens without clipping to flat colour.
    let shoulder = smoothstep(0.75, 1.6, peak(lit));
    if shoulder > 0.0 {
        lit = lit.map(|value| mix(value, 1.0 - (-value * 1.9).exp(), shoulder));
    }
    lit
}

/// Noise that hides banding in dark gradients.
fn dither(x: f32, y: f32) -> f32 {
    let fract = |value: f32| value - value.floor();
    let mut q = [x, y, x].map(|value| fract(value * 0.1031));
    let shift = q[0] * (q[1] + 33.33) + q[1] * (q[2] + 33.33) + q[2] * (q[0] + 33.33);
    q = q.map(|value| value + shift);
    fract((q[0] + q[1]) * q[2])
}

fn blend(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [mix(a[0], b[0], t), mix(a[1], b[1], t), mix(a[2], b[2], t)]
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn dot(a: Rgb, b: Rgb) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn peak(c: Rgb) -> f32 {
    c[0].max(c[1]).max(c[2])
}

fn smoothstep(low: f32, high: f32, value: f32) -> f32 {
    let t = ((value - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(width: usize, height: usize, rgb: [u8; 3]) -> Vec<u8> {
        [rgb[0], rgb[1], rgb[2], 255].repeat(width * height)
    }

    #[test]
    fn black_stays_black_and_opaque() {
        let mut frame = flat(64, 40, [0; 3]);
        finish(&mut frame, 64, 40, 1.0);
        assert!(frame.chunks(4).all(|p| p[..3] == [0; 3] && p[3] == 255));
    }

    #[test]
    fn a_bright_spot_glows_onto_its_surroundings() {
        let (width, height) = (200, 120);
        let mut frame = flat(width, height, [30, 30, 30]);
        for y in 55..65 {
            for x in 95..105 {
                frame[(y * width + x) * 4..][..3].fill(255);
            }
        }
        let mut without = frame.clone();
        finish(&mut frame, width, height, 1.0);
        finish(&mut without, width, height, 0.0);
        let at = |frame: &[u8], x: usize, y: usize| i32::from(frame[(y * width + x) * 4]);
        assert!(at(&frame, 108, 60) > at(&without, 108, 60) + 8);
        // It fades with distance.
        assert!(at(&frame, 108, 60) > at(&frame, 130, 60));
    }

    #[test]
    fn glow_is_as_wide_at_any_size() {
        let lit = |scale: usize| {
            let (width, height) = (160 * scale, 98 * scale);
            let mut frame = flat(width, height, [20; 3]);
            for y in 40 * scale..58 * scale {
                for x in 70 * scale..90 * scale {
                    frame[(y * width + x) * 4..][..3].fill(255);
                }
            }
            finish(&mut frame, width, height, 1.0);
            i32::from(frame[(49 * scale * width + 97 * scale) * 4])
        };
        assert!((lit(2) - lit(8)).abs() <= 4, "{} and {}", lit(2), lit(8));
    }

    #[test]
    fn tiny_and_extreme_frames_are_handled() {
        for (width, height) in [(1, 1), (1, 300), (300, 1), (3, 2)] {
            let mut frame = flat(width, height, [200, 120, 40]);
            finish(&mut frame, width, height, 1.0);
            assert!(frame.chunks(4).all(|p| p[3] == 255 && p[0] > 0));
        }
    }
}
