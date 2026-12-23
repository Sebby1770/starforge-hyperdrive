//! Deep-space scenes: modes 12 and up.
//!
//! The twelve classic modes share one field equation and differ in how they mix
//! it. Each scene here is its own picture instead: a traced black hole, a ringed
//! planet with real shadows, a spiral galaxy. They live apart from the classic
//! path so that path stays bit-identical, because a share link is a promise
//! about pixels.
//!
//! The banding contract still holds. A pixel depends only on its coordinate and
//! on per-frame constants, so scenes split across workers exactly.

use core::cell::Cell;
use core::ops::{Add, Mul, Sub};

use crate::fastmath::{abs, cos, exp_neg, sin};
use crate::{
    CHANNELS, RenderState, clamp, field_zoom, fract, mix, mix_seed, seed_components, smoothstep,
    to_byte, tonemap,
};

/// First mode index handled by this module.
pub(crate) const FIRST_SCENE: u32 = 12;
/// Number of scenes in this module.
pub(crate) const SCENE_COUNT: u32 = 8;

#[derive(Clone, Copy)]
struct V3 {
    x: f32,
    y: f32,
    z: f32,
}

const TURN: f32 = core::f32::consts::TAU;
const BLACK: V3 = v3(0.0, 0.0, 0.0);

const fn v3(x: f32, y: f32, z: f32) -> V3 {
    V3 { x, y, z }
}

impl Add for V3 {
    type Output = V3;
    #[inline(always)]
    fn add(self, o: V3) -> V3 {
        v3(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}

impl Sub for V3 {
    type Output = V3;
    #[inline(always)]
    fn sub(self, o: V3) -> V3 {
        v3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}

impl Mul<f32> for V3 {
    type Output = V3;
    #[inline(always)]
    fn mul(self, k: f32) -> V3 {
        v3(self.x * k, self.y * k, self.z * k)
    }
}

#[inline(always)]
fn dot(a: V3, b: V3) -> f32 {
    a.x * b.x + a.y * b.y + a.z * b.z
}

#[inline(always)]
fn cross(a: V3, b: V3) -> V3 {
    v3(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    )
}

#[inline(always)]
fn normalize(a: V3) -> V3 {
    a * (1.0 / libm::sqrtf(dot(a, a)).max(1e-6))
}

#[inline(always)]
fn blend(a: V3, b: V3, t: f32) -> V3 {
    a + (b - a) * t
}

#[inline(always)]
fn rotate(x: f32, y: f32, cs: f32, sn: f32) -> (f32, f32) {
    (x * cs - y * sn, x * sn + y * cs)
}

/// Per-frame constants shared by every scene.
struct Frame {
    time: f32,
    pointer_x: f32,
    pointer_y: f32,
    down: f32,
    seed: u32,
    /// Seed components in 0..1, for choosing angles, tilts and tints.
    a: f32,
    b: f32,
    /// Height of one pixel in field units, so point stars never shrink below
    /// the sampling grid and flicker at the lower tiers.
    pixel: f32,
    /// Three rows of the hue rotation about the grey axis.
    hue: [V3; 3],
    eye: V3,
    distance: f32,
    forward: V3,
    right: V3,
    up: V3,
    light: V3,
    ring_normal: V3,
    ring_u: V3,
    ring_v: V3,
    julia: (f32, f32),
    julia_spin: (f32, f32),
    /// Crystal sites around the last visited cell. Neighbouring pixels nearly
    /// always share a cell; the sites depend on nothing else, so reusing them
    /// cannot change a pixel whatever order pixels are visited in.
    sites: Cell<Option<CrystalSites>>,
}

impl Frame {
    fn new(state: &RenderState, elapsed_ms: f32) -> Self {
        let time = elapsed_ms * 0.001;
        let (sx, sy) = seed_components(state.seed);
        let (a, b) = (fract(sx), fract(sy));
        let (px, py) = (state.pointer_x, state.pointer_y);

        // Black hole camera: the pointer orbits it, pressing moves in.
        let azimuth = a * TURN + time * 0.045 + px * 0.55;
        let height = clamp(
            0.17 + 0.05 * sin(time * 0.11 + b * 6.0) - py * 0.5,
            -0.9,
            0.9,
        );
        let distance = 14.0 - state.pointer_down * 3.5;
        let level = cos(height);
        let eye = v3(
            cos(azimuth) * level * distance,
            sin(height) * distance,
            sin(azimuth) * level * distance,
        );
        let forward = normalize(eye * -1.0);
        // A small seeded roll keeps the disk off the horizontal.
        let flat = normalize(cross(forward, v3(0.0, 1.0, 0.0)));
        let above = cross(flat, forward);
        let roll = (a - 0.5) * 0.7;
        let right = flat * cos(roll) + above * sin(roll);
        let up = cross(right, forward);

        let ring_normal = normalize(v3(
            (a - 0.5) * 0.9,
            0.92,
            0.24 + b * 0.22 + 0.03 * sin(time * 0.13),
        ));
        let ring_u = normalize(cross(ring_normal, v3(0.0, 0.0, 1.0)));

        let theta = a * TURN + time * 0.05;
        let reach = 1.012 + 0.018 * sin(time * 0.17 + b * 6.0);
        let julia = (
            (0.5 * cos(theta) - 0.25 * cos(theta * 2.0)) * reach + px * 0.035,
            (0.5 * sin(theta) - 0.25 * sin(theta * 2.0)) * reach + py * 0.035,
        );
        let spin = b * TURN + time * 0.03;

        Frame {
            time,
            pointer_x: px,
            pointer_y: py,
            down: state.pointer_down,
            seed: state.seed,
            a,
            b,
            pixel: 2.0 / (state.height.min(state.width)) as f32,
            hue: hue_rotation(state.hue),
            eye,
            distance,
            forward,
            right,
            up,
            light: normalize(v3(-0.75 + px * 0.7, 0.32 - py * 0.7, 0.5)),
            ring_normal,
            ring_u,
            ring_v: cross(ring_normal, ring_u),
            julia,
            julia_spin: (cos(spin), sin(spin)),
            sites: Cell::new(None),
        }
    }

    fn turn_hue(&self, c: V3) -> V3 {
        v3(
            dot(self.hue[0], c).max(0.0),
            dot(self.hue[1], c).max(0.0),
            dot(self.hue[2], c).max(0.0),
        )
    }
}

/// Rotation about the (1,1,1) axis: greys stay grey while colours turn.
fn hue_rotation(turns: f32) -> [V3; 3] {
    // Exact identity at the default, so an unrotated scene carries no
    // approximation error from the fast trigonometry.
    if turns <= 0.0 || turns >= 1.0 {
        return [v3(1.0, 0.0, 0.0), v3(0.0, 1.0, 0.0), v3(0.0, 0.0, 1.0)];
    }

    let angle = turns * TURN;
    let cs = cos(angle);
    let third = (1.0 - cs) / 3.0;
    let skew = sin(angle) * 0.577_350_26;
    let (d, m, p) = (cs + third, third - skew, third + skew);
    [v3(d, m, p), v3(p, d, m), v3(m, p, d)]
}

/// Render rows `y_start..y_end` of a scene; `origin` is the frame row stored at
/// the start of `framebuffer`. Returns the summed exposure of those rows.
pub(crate) fn render_rows(
    framebuffer: &mut [u8],
    elapsed_ms: f32,
    state: RenderState,
    y_start: usize,
    y_end: usize,
    origin: usize,
) -> f32 {
    let frame = Frame::new(&state, elapsed_ms);
    let scene = match state.mode - FIRST_SCENE {
        0 => hyperdrive,
        1 => singularity,
        2 => galaxy,
        3 => supernova,
        4 => julia,
        5 => titan,
        6 => shard,
        _ => horizon,
    } as fn(f32, f32, &Frame) -> V3;

    let aspect = state.width as f32 / state.height as f32;
    let zoom = field_zoom(aspect);
    let inv_width = 1.0 / state.width as f32;
    let inv_height = 1.0 / state.height as f32;
    let mut flux_total = 0.0_f32;

    for y in y_start..y_end {
        let ny = (y as f32 * inv_height - 0.5) * 2.0 * zoom;
        let row = (y - origin) * state.width * CHANNELS;

        for x in 0..state.width {
            let nx = (x as f32 * inv_width - 0.5) * 2.0 * aspect * zoom;
            let light = frame.turn_hue(scene(nx, ny, &frame)) * (state.intensity * 1.3);
            let luminance = light.x * 0.299 + light.y * 0.587 + light.z * 0.114;
            flux_total += clamp(luminance, 0.0, 1.6);

            let idx = row + x * CHANNELS;
            framebuffer[idx] = to_byte(tonemap(light.x));
            framebuffer[idx + 1] = to_byte(tonemap(light.y));
            framebuffer[idx + 2] = to_byte(tonemap(light.z));
            framebuffer[idx + 3] = 255;
        }
    }

    flux_total
}

// --- Noise -----------------------------------------------------------------

#[inline(always)]
fn cell_hash(x: i32, y: i32, salt: u32) -> u32 {
    mix_seed((x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77) ^ salt)
}

/// Top 16 bits of a hash as 0..1.
#[inline(always)]
fn unit(hash: u32) -> f32 {
    (hash >> 16) as f32 * (1.0 / 65_536.0)
}

/// Bottom 16 bits of a hash as 0..1, independent of `unit`.
#[inline(always)]
fn unit_low(hash: u32) -> f32 {
    (hash & 0xffff) as f32 * (1.0 / 65_536.0)
}

#[inline(always)]
fn value_noise(x: f32, y: f32, salt: u32) -> f32 {
    let (fx, fy) = (libm::floorf(x), libm::floorf(y));
    let (ix, iy) = (fx as i32, fy as i32);
    let (tx, ty) = (x - fx, y - fy);
    let ux = tx * tx * (3.0 - 2.0 * tx);
    let uy = ty * ty * (3.0 - 2.0 * ty);
    let corner = |dx: i32, dy: i32| unit(cell_hash(ix.wrapping_add(dx), iy.wrapping_add(dy), salt));

    mix(
        mix(corner(0, 0), corner(1, 0), ux),
        mix(corner(0, 1), corner(1, 1), ux),
        uy,
    )
}

/// Fractal noise in 0..1. Octaves are rotated so the lattice never lines up.
#[inline(always)]
fn cloud(mut x: f32, mut y: f32, salt: u32, octaves: u32) -> f32 {
    let (mut sum, mut amp, mut norm) = (0.0, 0.5, 0.0);

    for octave in 0..octaves {
        sum += value_noise(x, y, salt.wrapping_add(octave)) * amp;
        norm += amp;
        amp *= 0.5;
        let (rx, ry) = rotate(x, y, 0.8, 0.6);
        x = rx * 2.03 + 5.3;
        y = ry * 2.03 - 2.7;
    }

    sum / norm
}

/// One star per occupied cell of a unit grid, kept clear of the cell edges so
/// no neighbour lookups are needed.
#[inline(always)]
fn star_cell(x: f32, y: f32, salt: u32, density: f32, radius: f32, time: f32) -> V3 {
    let (fx, fy) = (libm::floorf(x), libm::floorf(y));
    let hash = cell_hash(fx as i32, fy as i32, salt);

    if unit(hash) > density {
        return BLACK;
    }

    let place = mix_seed(hash ^ 0x51ed_270b);
    let dx = x - fx - (0.3 + 0.4 * unit(place));
    let dy = y - fy - (0.3 + 0.4 * unit_low(place));
    let d2 = dx * dx + dy * dy;
    let window = 1.0 - d2 * (1.0 / 0.09);

    if window <= 0.0 {
        return BLACK;
    }

    let u = unit_low(hash);
    // A steep curve: many faint stars, a few brilliant ones.
    let magnitude = u * u * u * u * u;
    let r2 = radius * radius * (0.7 + 2.4 * magnitude);
    let core = r2 / (d2 + r2);
    let twinkle = 0.82 + 0.18 * sin(time * (1.0 + u * 3.0) + u * 40.0);
    let level = core * core * window * window * (0.22 + 3.0 * magnitude) * twinkle;
    let tint = blend(
        v3(1.0, 0.76, 0.52),
        v3(0.62, 0.78, 1.0),
        unit(mix_seed(place)),
    );
    tint * level
}

fn starfield(x: f32, y: f32, f: &Frame) -> V3 {
    let salt = f.seed ^ 0x2f6e_2b1d;
    let near = star_cell(
        x * 7.0,
        y * 7.0,
        salt,
        0.55,
        (f.pixel * 4.4).max(0.035),
        f.time,
    );
    let far = star_cell(
        x * 17.0 + 3.7,
        y * 17.0 - 1.9,
        salt ^ 0x77,
        0.5,
        (f.pixel * 9.0).max(0.055),
        f.time,
    );
    near * 1.5 + far * 0.6
}

/// The sky along a direction, for rays that have been bent. Projects onto a
/// cube so stars are not stretched at the poles.
fn sky(d: V3, f: &Frame) -> V3 {
    let (ax, ay, az) = (abs(d.x), abs(d.y), abs(d.z));
    let (u, v, face) = if ax >= ay && ax >= az {
        (d.y / ax, d.z / ax, if d.x > 0.0 { 0.0 } else { 10.0 })
    } else if ay >= az {
        (d.x / ay, d.z / ay, if d.y > 0.0 { 20.0 } else { 30.0 })
    } else {
        (d.x / az, d.y / az, if d.z > 0.0 { 40.0 } else { 50.0 })
    };
    let haze = cloud(
        d.x * 2.1 + d.z * 1.3,
        d.y * 2.6 - d.z * 0.9,
        f.seed ^ 0x91,
        3,
    );
    let glow = smoothstep(0.48, 0.9, haze);
    // Neighbouring faces hold different stars, so fade them out at the seam
    // rather than slice one in half.
    let seam = smoothstep(1.0, 0.95, abs(u).max(abs(v)));
    starfield(u * 1.7 + face, v * 1.7, f) * seam
        + blend(v3(0.05, 0.03, 0.14), v3(0.16, 0.05, 0.1), haze) * glow
}

#[inline(always)]
fn cosine_palette(t: f32, offsets: V3) -> V3 {
    let wave = |o: f32| 0.5 + 0.5 * cos(TURN * (t + o));
    v3(wave(offsets.x), wave(offsets.y), wave(offsets.z))
}

// --- Scenes ----------------------------------------------------------------

/// Stars streaking past at speed. The pointer steers the vanishing point and
/// pressing stretches the streaks into a jump.
fn hyperdrive(nx: f32, ny: f32, f: &Frame) -> V3 {
    let x = nx - f.pointer_x * 0.35;
    let y = ny - f.pointer_y * 0.35;
    let r = libm::sqrtf(x * x + y * y).max(1e-3);
    let turn = libm::atan2f(y, x) * (0.5 * core::f32::consts::FRAC_1_PI) + 0.5;
    let mut light = BLACK;

    for layer in 0..6_u32 {
        let sectors = 38.0 + 17.0 * layer as f32;
        let along = fract(turn + layer as f32 * 0.137 + f.a) * sectors;
        let sector = libm::floorf(along);
        let hash = cell_hash(sector as i32, layer as i32, f.seed);
        let other = mix_seed(hash ^ 0x6d2b_79f5);

        // A star sits `lateral` off-axis and flies from depth 1 to 0, appearing
        // at radius lateral / depth. Inverting that gives the depth this pixel
        // is looking at along the sector.
        let lateral = 0.035 + 0.3 * unit(hash) * unit(other);
        let depth = 1.0 - fract(unit_low(hash) + f.time * (0.16 + 0.2 * unit_low(other)));
        let trail = 0.07 + 0.1 * unit(other) + f.down * 0.42;
        let seen = lateral / r;
        let behind = seen - depth;

        if behind < -0.012 || behind > trail {
            continue;
        }

        let body = 1.0 - clamp(behind / trail, 0.0, 1.0);
        let head = smoothstep(-0.012, 0.004, behind);
        let offset = abs(along - sector - 0.5) * (TURN / sectors) * r;
        let width = (0.0022 + 0.0075 * r * (1.0 - depth * 0.6)).max(f.pixel * 0.8);
        let across = clamp(1.0 - offset / width, 0.0, 1.0);
        let level =
            head * body * body * across * across * (1.15 - depth) * (0.5 + 2.6 * unit(other));
        let tint = blend(v3(0.42, 0.66, 1.0), v3(1.0, 0.9, 0.82), body * body);
        light = light + tint * (level * smoothstep(1.0, 0.8, seen));
    }

    // Shocked gas lining the tunnel, sampled by direction so it never seams.
    let (dx, dy) = (x / r, y / r);
    let run = 0.42 / (r + 0.12) + f.time * 0.55;
    let gas = cloud(dx * 2.2 + run, dy * 2.2 - run * 0.6, f.seed ^ 0x3a, 4);
    let wall = smoothstep(0.42, 0.92, gas) * smoothstep(0.04, 0.75, r) * smoothstep(2.3, 0.7, r);
    let shell = blend(
        v3(0.08, 0.1, 0.62),
        v3(0.52, 0.09, 0.5),
        smoothstep(0.35, 0.75, gas),
    );
    let core = exp_neg(r * (9.0 - f.down * 4.5));

    light + shell * (wall * 0.62) + v3(0.55, 0.74, 1.0) * (core * (0.8 + f.down * 1.2))
}

/// Outer edge of the accretion disk, in horizon radii.
const DISK_OUTER: f32 = 9.2;

/// Focal length of the black hole camera, in field units.
const LENS: f32 = 1.75;

/// A black hole, traced. Each ray is integrated through the Schwarzschild
/// photon equation, so the arched far side of the disk, the photon ring and the
/// bent starfield all fall out of the physics rather than being painted on.
fn singularity(nx: f32, ny: f32, f: &Frame) -> V3 {
    // Rays passing this close to the photon sphere loop the hole and draw a ring
    // thinner than a pixel, which one ray per pixel would break into dashes.
    const RING: core::ops::Range<f32> = 2.55..2.75;
    const TAPS: u32 = 4;

    // The camera faces the hole, so a ray's closest aim depends only on how far
    // its pixel is from the centre of the frame.
    let radius = libm::sqrtf(nx * nx + ny * ny);
    let aim = f.distance * radius / libm::sqrtf(radius * radius + LENS * LENS);
    let margin = f.distance * f.pixel / LENS;

    if aim < RING.start - margin || aim > RING.end + margin {
        return trace(nx, ny, f);
    }

    // Average across the ring; along it nothing changes within a pixel.
    let mut light = BLACK;
    for tap in 0..TAPS {
        let offset = ((tap as f32 + 0.5) / TAPS as f32 - 0.5) * f.pixel;
        let scale = 1.0 + offset / radius;
        light = light + trace(nx * scale, ny * scale, f);
    }
    light * (1.0 / TAPS as f32)
}

/// The light arriving along one ray.
fn trace(nx: f32, ny: f32, f: &Frame) -> V3 {
    // Where the path has turned inward past here, inside every bound orbit and
    // the disk, it can only fall in. The photon sphere is at u = 2/3.
    const CAPTURED: f32 = 0.7;
    const HALF_TURN: f32 = TURN * 0.5;

    let ray = normalize(f.forward * LENS + f.right * nx - f.up * ny);
    // Light round a black hole keeps to one plane, so its path is a curve
    // r(phi) in polar coordinates, phi counted from the camera. With u = 1/r
    // and the horizon at radius 1 it obeys u'' = 1.5 u^2 - u.
    let start = f.distance;
    let outward = f.eye * (1.0 / start);
    let inward = -dot(ray, outward);
    let sideways = ray + outward * inward;
    let sine = libm::sqrtf(dot(sideways, sideways)).max(1e-4);
    let across = sideways * (1.0 / sine);
    let mut u = 1.0 / start;
    let mut du = inward * u / sine;
    let mut phi = 0.0_f32;

    // The path meets the disk's plane at one angle and every half turn after.
    let (rise, lean) = (outward.y, across.y);
    let scale = 1.0 / libm::sqrtf(rise * rise + lean * lean).max(1e-6);
    let side = if rise > 0.0 { -scale } else { scale };
    let (cs, sn) = (lean * side, -rise * side);
    let mut crossing = libm::atan2f(sn, cs);
    let mut out = outward * cs + across * sn;
    let mut along = across * cs - outward * sn;

    let mut light = BLACK;
    let mut clear = 1.0_f32;

    for _ in 0..64 {
        // Nearly radial paths cover all their distance in a sliver of angle.
        let h = if du > 0.5 { 0.2 / du } else { ORBIT_STEP };
        let (next_u, next_du) = orbit_step(u, du, h);
        // Cubic through both ends of the step, matching their slopes.
        let rest = next_u - u - du * h;
        let bow = (next_du - du) * h;
        let (c2, c3) = (3.0 * rest - bow, bow - 2.0 * rest);
        let at = |t: f32| u + t * (du * h + t * (c2 + t * c3));
        let slope = |t: f32| du * h + t * (2.0 * c2 + t * 3.0 * c3);

        // u reaching zero is the ray reaching the sky.
        let end = if next_u <= 0.0 {
            let t = u / (u - next_u);
            let t = t - at(t) / slope(t);
            t - at(t) / slope(t)
        } else {
            1.0
        };

        while crossing < phi + end * h {
            let t = (crossing - phi) / h;
            let r = 1.0 / at(t).max(1e-4);
            let heading = along - out * (slope(t) / h * r);
            let (glow, opacity) = accretion(out * r, heading, f);
            light = light + glow * clear;
            clear *= 1.0 - opacity;

            if clear < 0.02 {
                return light;
            }

            crossing += HALF_TURN;
            out = out * -1.0;
            along = along * -1.0;
        }

        if next_u <= 0.0 {
            let angle = phi + end * h;
            let away = outward * libm::cosf(angle) + across * libm::sinf(angle);
            return light + sky(away, f) * clear;
        }
        if next_u > CAPTURED && next_du > 0.0 {
            return light;
        }

        u = next_u;
        du = next_du;
        phi += h;
    }

    light
}

/// Angle covered by one step of a ray, in radians. Longer steps start to show
/// in the photon ring first.
const ORBIT_STEP: f32 = 0.4;

/// One fourth-order Runge-Kutta step of `u'' = 1.5 u^2 - u`.
#[inline(always)]
fn orbit_step(u: f32, du: f32, h: f32) -> (f32, f32) {
    let pull = |u: f32| (1.5 * u - 1.0) * u;
    let half = h * 0.5;
    let a1 = pull(u);
    let v2 = du + a1 * half;
    let a2 = pull(u + du * half);
    let v3 = du + a2 * half;
    let a3 = pull(u + v2 * half);
    let v4 = du + a3 * h;
    let a4 = pull(u + v3 * h);
    (
        u + (du + (v2 + v3) * 2.0 + v4) * (h / 6.0),
        du + (a1 + (a2 + a3) * 2.0 + a4) * (h / 6.0),
    )
}

/// Emission and opacity of the accretion disk where a ray crosses it.
fn accretion(hit: V3, ray: V3, f: &Frame) -> (V3, f32) {
    const INNER: f32 = 2.5;
    const OUTER: f32 = DISK_OUTER;
    let r = libm::sqrtf(hit.x * hit.x + hit.z * hit.z);

    if !(INNER..=OUTER).contains(&r) {
        return (BLACK, 0.0);
    }

    // Inner gas laps outer gas, which would wind any texture up without limit.
    // Two copies that reset half a period apart hide the reset.
    let rate = 3.1 / (r * libm::sqrtf(r));
    let mut gas = 0.0;
    for copy in 0..2_u32 {
        let phase = fract(f.time * 0.05 + copy as f32 * 0.5);
        let angle = rate * (phase - 0.5) * 20.0;
        let (x, z) = rotate(hit.x, hit.z, cos(angle), sin(angle));
        let weight = 1.0 - abs(phase * 2.0 - 1.0);
        gas += weight * cloud(x * 0.95, z * 0.95, f.seed ^ (0x40 + copy * 8), 3);
    }

    let lanes = value_noise(r * 5.5, 0.5, f.seed ^ 0x66);
    let density = smoothstep(0.2, 0.72, gas * 0.68 + lanes * 0.36);
    let rim = smoothstep(INNER, INNER + 0.5, r) * smoothstep(OUTER, OUTER * 0.55, r);
    let heat = INNER / r;

    // Relativistic beaming: the side turning toward the camera is brighter.
    let toward = (hit.x * -ray.z + hit.z * ray.x) / (r * libm::sqrtf(dot(ray, ray)));
    let beam = 1.0 + toward * 0.86 / libm::sqrtf(r);
    let boost = beam * beam * beam;

    let cool = v3(0.9, 0.2, 0.045);
    let warm = v3(1.0, 0.58, 0.24);
    let hot = v3(0.92, 0.94, 1.0);
    let temperature = clamp(heat * beam * 1.12, 0.0, 1.2);
    let tint = if temperature < 0.6 {
        blend(cool, warm, smoothstep(0.15, 0.6, temperature))
    } else {
        blend(warm, hot, smoothstep(0.6, 1.15, temperature))
    };
    let level = rim * (0.12 + density) * heat * heat.max(0.3) * boost * 4.2;

    (tint * level, clamp(rim * (0.25 + density), 0.0, 0.94))
}

/// A tilted two-armed spiral with dust lanes and star-forming knots.
fn galaxy(nx: f32, ny: f32, f: &Frame) -> V3 {
    let lean = f.a * TURN * 0.5 + f.pointer_x * 0.25;
    let (gx, gy) = rotate(nx, ny, cos(lean), sin(lean));
    let squash = clamp(0.44 + f.b * 0.24 - f.pointer_y * 0.2, 0.26, 0.95);
    let (px, py) = (gx, gy / squash);
    let r = libm::sqrtf(px * px + py * py) * (1.0 - f.down * 0.25) + 1e-3;
    let theta = libm::atan2f(py, px);
    let spin = f.time * 0.05;
    let (qx, qy) = rotate(px, py, cos(spin), -sin(spin));
    let billow = cloud(qx * 3.1, qy * 3.1, f.seed ^ 0x11, 5);

    let pitch = 3.4 + f.b * 1.9;
    let phase = theta * 2.0 - libm::logf(r + 0.045) * pitch - spin * 2.0 + (billow - 0.5) * 3.2;
    let crest = 0.5 + 0.5 * cos(phase);
    let arm = crest * crest * crest;
    // Dust gathers on the inner edge of an arm, a little ahead in phase.
    let trailing = 0.5 + 0.5 * cos(phase + 1.15);
    let filaments = cloud(qx * 6.2 + 9.0, qy * 6.2, f.seed ^ 0x22, 4);
    let dust = trailing * trailing * smoothstep(0.38, 0.72, filaments) * smoothstep(0.05, 0.3, r);

    let disk = exp_neg(r * 2.5) * smoothstep(1.75, 0.9, r);
    let bulge_r = libm::sqrtf(gx * gx + (gy / (squash * 0.5 + 0.5)) * (gy / (squash * 0.5 + 0.5)));
    let bulge = exp_neg(bulge_r * 8.0);
    let old = v3(1.0, 0.72, 0.42) * (disk * 0.75);
    let young =
        v3(0.34, 0.56, 1.0) * (arm * (0.35 + billow) * disk * 3.6 * smoothstep(0.03, 0.35, r));
    let knots = smoothstep(0.64, 0.8, filaments) * arm * disk * smoothstep(0.12, 0.3, r);
    let grain = star_cell(
        qx * 26.0,
        qy * 26.0,
        f.seed ^ 0x33,
        0.75,
        (f.pixel * 15.0).max(0.1),
        f.time,
    ) * (arm * disk * 5.0);

    let body = (old + young + v3(1.0, 0.2, 0.42) * (knots * 3.4) + grain) * (1.0 - dust * 0.82);
    body + v3(1.0, 0.83, 0.6) * (bulge * 2.3)
        + starfield(nx, ny, f) * (1.0 - clamp(disk * 1.6, 0.0, 0.9))
}

/// A supernova remnant: ridged filaments on an expanding, broken shell.
fn supernova(nx: f32, ny: f32, f: &Frame) -> V3 {
    let x = nx - f.pointer_x * 0.12;
    let y = ny - f.pointer_y * 0.12;
    let drift = f.time * 0.035;
    let wx = cloud(x * 1.7 + drift, y * 1.7, f.seed ^ 0x51, 3) - 0.5;
    let wy = cloud(x * 1.7, y * 1.7 - drift, f.seed ^ 0x52, 3) - 0.5;
    let r = libm::sqrtf(x * x * 0.8 + y * y) + wx * 0.42;
    let edge = 0.78 + 0.05 * sin(f.time * 0.23 + f.a * 6.0) + f.down * 0.14;

    let ridge = |n: f32| {
        let k = 1.0 - abs(n * 2.0 - 1.0);
        let k4 = k * k * k * k;
        k4 * k4
    };
    let coarse = ridge(cloud(
        x * 2.3 + wx * 2.4,
        y * 2.3 + wy * 2.4,
        f.seed ^ 0x53,
        4,
    ));
    let fine = ridge(cloud(
        x * 4.9 + wy * 3.6,
        y * 4.9 - wx * 3.6 + drift,
        f.seed ^ 0x54,
        4,
    ));

    let ring = (r - edge) * 6.0;
    let shell = exp_neg(ring * ring);
    let inside = smoothstep(edge + 0.1, edge * 0.25, r);
    let hydrogen =
        v3(1.0, 0.17, 0.12) * ((coarse * 1.5 + fine * 0.8) * (shell * 1.5 + inside * 0.35));
    let oxygen = v3(0.1, 0.78, 0.86) * ((fine * 1.1 + coarse * 0.35) * inside * 1.5);
    let sulphur = v3(1.0, 0.62, 0.2) * (coarse * fine * (shell + inside) * 2.2);
    let mist =
        blend(v3(0.2, 0.06, 0.42), v3(0.06, 0.2, 0.4), wy + 0.5) * (inside * 0.5 + shell * 0.22);

    // The collapsed core left behind, spinning.
    let d2 = x * x + y * y;
    let beat = 0.72 + 0.28 * sin(f.time * 5.2);
    let remnant = v3(0.72, 0.86, 1.0) * (0.0011 / (d2 + 0.0007) * beat);

    hydrogen + oxygen + sulphur + mist + remnant + starfield(nx, ny, f) * (1.0 - inside * 0.55)
}

/// A Julia set whose constant walks the edge of the main cardioid, where the
/// sets are always intricate. The pointer nudges the constant.
fn julia(nx: f32, ny: f32, f: &Frame) -> V3 {
    const LIMIT: u32 = 110;
    let zoom = 1.16 - f.down * 0.4;
    let (mut zx, mut zy) = rotate(nx * zoom, ny * zoom, f.julia_spin.0, f.julia_spin.1);
    let (cx, cy) = f.julia;
    let mut trap = 1e9_f32;
    let mut cross_trap = 1e9_f32;
    let mut count = LIMIT;
    let mut size = 0.0;

    for i in 0..LIMIT {
        let next = zx * zx - zy * zy + cx;
        zy = 2.0 * zx * zy + cy;
        zx = next;
        size = zx * zx + zy * zy;

        if size > 256.0 {
            count = i;
            break;
        }

        trap = trap.min(size);
        cross_trap = cross_trap.min(abs(zx).min(abs(zy)));
    }

    let ember = exp_neg(libm::sqrtf(trap) * 5.0);
    let wire = exp_neg(cross_trap * 60.0);

    if count == LIMIT {
        // Slow-escaping points sit next to trapped ones here, so the inside is
        // kept to one dark, continuous ramp rather than a second palette.
        let inner = cosine_palette(f.a + 0.42, v3(0.0, 0.14, 0.31));
        return inner * (0.02 + ember * 0.5) + v3(1.0, 0.86, 0.6) * (wire * 0.12);
    }

    // Fractional escape count, so bands become a gradient.
    let smooth = count as f32 + 1.0 - libm::log2f(libm::logf(size) * 0.5);
    let level = clamp(smooth / 46.0, 0.0, 1.0);
    let glow = libm::sqrtf(level);
    let hue = cosine_palette(glow * 1.15 + f.a + f.time * 0.012, v3(0.0, 0.14, 0.31));
    hue * (0.05 + glow * glow * 1.6 + ember * 0.25) + v3(1.0, 0.9, 0.75) * (wire * level * 0.4)
}

/// A ringed gas giant. The planet shadows its rings and the rings shadow the
/// planet; the pointer moves the sun.
fn titan(nx: f32, ny: f32, f: &Frame) -> V3 {
    const RADIUS: f32 = 0.5;
    // Field coordinates grow downward; the scene is built with up positive.
    let x = nx;
    let y = -ny;
    let distance = libm::sqrtf(x * x + y * y);
    // How much of this pixel the disc covers. Only the limb is in between, and
    // only there are both sides worked out and mixed.
    let coverage = clamp((RADIUS - distance) / f.pixel + 0.5, 0.0, 1.0);

    let n = f.ring_normal;
    let plane_z = -(n.x * x + n.y * y) / n.z;
    let ring_point = v3(x, y, plane_z);
    let ring_r = libm::sqrtf(dot(ring_point, ring_point)) / RADIUS;
    let density = ring_density(ring_r, f);
    let over = |base: V3| {
        if density > 0.0 {
            blend(
                base,
                ring_ice(ring_point, ring_r, density, RADIUS, f),
                density * 0.92,
            )
        } else {
            base
        }
    };

    let sky = if coverage < 1.0 {
        // Air glow just past the limb, only on the lit side.
        let rim = (distance - RADIUS).max(0.0);
        let facing = clamp((x * f.light.x + y * f.light.y) / distance + 0.35, 0.0, 1.0);
        over(starfield(nx, ny, f) + v3(0.4, 0.62, 1.0) * (exp_neg(rim * 34.0) * facing * 0.55))
    } else {
        BLACK
    };

    if coverage <= 0.0 {
        return sky;
    }

    let depth = libm::sqrtf((RADIUS * RADIUS - distance * distance).max(0.0));
    let surface = planet_surface(v3(x, y, depth), RADIUS, f);
    let planet = if plane_z > depth {
        over(surface)
    } else {
        surface
    };
    blend(sky, planet, coverage)
}

/// Light from the rings at a point, dark where the planet blocks the sun.
fn ring_ice(point: V3, r: f32, density: f32, planet: f32, f: &Frame) -> V3 {
    let along = dot(point, f.light);
    let miss = point - f.light * along;
    let gap = libm::sqrtf(dot(miss, miss));
    let lit = if along < 0.0 {
        smoothstep(planet * 0.97, planet * 1.05, gap)
    } else {
        1.0
    };
    let hue = blend(
        v3(0.95, 0.78, 0.56),
        v3(0.7, 0.74, 0.86),
        value_noise(r * 9.0, 2.5, f.seed ^ 0x72),
    );
    hue * ((0.03 + lit * 0.95) * (0.45 + density * 0.75))
}

/// Opacity of the rings at `r` planet radii: fine ringlets with a clean gap.
#[inline(always)]
fn ring_density(r: f32, f: &Frame) -> f32 {
    if !(1.28..2.45).contains(&r) {
        return 0.0;
    }

    let coarse = value_noise(r * 13.0, 0.5, f.seed ^ 0x70);
    let fine = value_noise(r * 58.0, 1.5, f.seed ^ 0x71);
    let edges = smoothstep(1.28, 1.36, r) * smoothstep(2.45, 2.36, r);
    let division = 1.94 + 0.12 * (f.a - 0.5);
    let gap = smoothstep(0.022, 0.05, abs(r - division));
    clamp(0.2 + coarse * 0.6 + fine * 0.35, 0.0, 1.0) * edges * gap
}

fn planet_surface(p: V3, radius: f32, f: &Frame) -> V3 {
    let normal = p * (1.0 / radius);
    let latitude = dot(normal, f.ring_normal);
    let spin = f.time * 0.07;
    let (u, w) = rotate(
        dot(normal, f.ring_u),
        dot(normal, f.ring_v),
        cos(spin),
        sin(spin),
    );
    let swirl = cloud(
        u * 3.2 + latitude * 2.0,
        w * 3.2 - latitude * 9.0,
        f.seed ^ 0x73,
        5,
    );
    let band = latitude * 7.0 + (swirl - 0.5) * 1.25;
    let stripe = value_noise(band, 0.5, f.seed ^ 0x74);
    let detail = value_noise(band * 4.0, 7.5, f.seed ^ 0x75);
    let warm = cosine_palette(f.b, v3(0.02, 0.1, 0.22)) * 0.5 + v3(0.5, 0.36, 0.24);
    let dark = cosine_palette(f.b + 0.12, v3(0.0, 0.16, 0.34)) * 0.34 + v3(0.12, 0.08, 0.08);
    let colour = blend(
        dark,
        warm,
        clamp(stripe * 0.95 + detail * 0.3 - 0.1, 0.0, 1.0),
    );

    let sun = dot(normal, f.light);
    let mut lit = smoothstep(-0.08, 0.75, sun) * 1.35;

    // Trace toward the sun: rings in the way cast their ringlets on the clouds.
    let rate = dot(f.ring_normal, f.light);
    if abs(rate) > 0.02 {
        let t = -dot(f.ring_normal, p) / rate;
        if t > 0.0 {
            let hit = p + f.light * t;
            let r = libm::sqrtf(dot(hit, hit)) / radius;
            lit *= 1.0 - ring_density(r, f) * 0.72;
        }
    }

    let limb = 1.0 - normal.z;
    let air = v3(0.36, 0.58, 1.0) * (limb * limb * limb * smoothstep(-0.25, 0.6, sun) * 0.9);
    colour * (lit + 0.012) + air
}

/// Positions of the 5 x 5 block of crystal sites around a cell, relative to
/// that cell's corner, with each site's hash.
#[derive(Clone, Copy)]
struct CrystalSites {
    cell: (i32, i32),
    at: [(f32, f32, u32); 25],
}

fn crystal_sites(ix: i32, iy: i32, f: &Frame) -> CrystalSites {
    let mut at = [(0.0, 0.0, 0); 25];

    for (index, slot) in at.iter_mut().enumerate() {
        let (gx, gy) = (index as i32 % 5 - 2, index as i32 / 5 - 2);
        let hash = cell_hash(ix.wrapping_add(gx), iy.wrapping_add(gy), f.seed ^ 0x81);
        let sway = f.time * (0.25 + 0.3 * unit(hash)) + unit_low(hash) * TURN;
        *slot = (
            gx as f32 + 0.5 + 0.38 * sin(sway),
            gy as f32 + 0.5 + 0.38 * cos(sway * 0.83 + unit(hash) * TURN),
            hash,
        );
    }

    CrystalSites { cell: (ix, iy), at }
}

/// Drifting crystal: a Voronoi mosaic with lit facets and hot seams.
fn shard(nx: f32, ny: f32, f: &Frame) -> V3 {
    let (qx, qy) = rotate(nx, ny, cos(f.a * 6.0), sin(f.a * 6.0));
    let px = qx * 2.6 + f.time * 0.07;
    let py = qy * 2.6 + f.b * 10.0;
    let (fx, fy) = (libm::floorf(px), libm::floorf(py));
    let (ix, iy) = (fx as i32, fy as i32);
    let sites = match f.sites.get() {
        Some(cached) if cached.cell == (ix, iy) => cached,
        _ => {
            let fresh = crystal_sites(ix, iy, f);
            f.sites.set(Some(fresh));
            fresh
        }
    };
    let (ox, oy) = (px - fx, py - fy);

    let mut nearest = 0;
    let mut nearest_d = 99.0_f32;
    for (index, &(sx, sy, _)) in sites.at.iter().enumerate() {
        let (dx, dy) = (sx - ox, sy - oy);
        let d = dx * dx + dy * dy;
        if d < nearest_d {
            nearest_d = d;
            nearest = index;
        }
    }

    // True distance to the nearest seam rather than the usual F2 - F1 estimate,
    // so seams keep an even width.
    let (bx, by, hash) = sites.at[nearest];
    let (dx, dy) = (bx - ox, by - oy);
    let mut seam = 9.0_f32;
    for (index, &(sx, sy, _)) in sites.at.iter().enumerate() {
        if index != nearest {
            let (ex, ey) = (sx - bx, sy - by);
            let mid = 0.5 * ((sx - ox + dx) * ex + (sy - oy + dy) * ey);
            seam = seam.min(mid / libm::sqrtf((ex * ex + ey * ey).max(1e-5)));
        }
    }

    let tilt = unit(hash) * TURN;
    let facet = 0.5 + 0.5 * clamp((dx * cos(tilt) + dy * sin(tilt)) * 1.7, -1.0, 1.0);
    let hue = f.b + unit_low(hash) * 0.42 + f.time * 0.01;
    let glass = cosine_palette(hue, v3(0.55, 0.36, 0.12));
    let (lx, ly) = (nx - f.pointer_x, ny - f.pointer_y);
    let lamp = exp_neg((lx * lx + ly * ly) * (1.5 - f.down * 0.9));
    let sheen = smoothstep(0.86, 1.0, facet) * 0.7;
    let depth = smoothstep(0.0, 0.34, seam);
    let wire = exp_neg(seam / (0.014 + f.pixel) * 0.8);
    let halo = exp_neg(seam * 11.0);

    glass * ((0.07 + facet * facet * 0.55) * (0.35 + 0.65 * depth) * (0.4 + lamp * 1.5))
        + v3(0.8, 0.92, 1.0) * (sheen * lamp * depth)
        + blend(glass, v3(1.0, 1.0, 1.0), 0.45) * ((wire * 1.15 + halo * 0.32) * (0.4 + lamp * 1.3))
}

/// A giant star setting over an ocean. The water is a second look at the same
/// sky through moving waves, so the reflection is always consistent.
fn horizon(nx: f32, ny: f32, f: &Frame) -> V3 {
    let line = 0.2 + f.pointer_y * 0.1;
    let below = ny - line;

    if below <= 0.0 {
        return dusk(nx, below, f);
    }

    let depth = 0.24 / (below + 0.012);
    let wx = nx * depth;
    let swell = cloud(
        wx * 2.2 + f.time * 0.12,
        depth * 5.0 + f.time * 0.85,
        f.seed ^ 0x92,
        3,
    ) - 0.5;
    let chop = value_noise(
        wx * 9.0 - f.time * 0.4,
        depth * 21.0 + f.time * 1.9,
        f.seed ^ 0x93,
    ) - 0.5;
    // Distant waves fall below a pixel; fade them instead of letting them alias.
    let steady = smoothstep(0.0, 0.16, below) * 0.8 + 0.2;
    let tilt = (swell * 0.62 + chop * 0.3 * steady) * (0.5 + f.down * 0.6);
    let seen = dusk(
        nx + tilt * 0.16,
        -(below * 0.92 + abs(tilt) * 0.42 * steady),
        f,
    );
    let facing = 0.86 - 0.52 * smoothstep(0.0, 0.85, below);
    let crest = smoothstep(0.24, 0.5, swell + chop * 0.35);

    seen * facing + v3(0.012, 0.03, 0.07) + v3(1.0, 0.5, 0.36) * (crest * 0.1 * steady)
}

/// Sky above the horizon line; `h` is negative upward.
fn dusk(x: f32, h: f32, f: &Frame) -> V3 {
    let up = -h;
    let sun_x = x - (f.a - 0.5) * 0.7 - f.pointer_x * 0.2;
    let sun_y = up - 0.27;
    let r = libm::sqrtf(sun_x * sun_x + sun_y * sun_y);
    let low = exp_neg(up * 3.4);
    let air = blend(v3(0.035, 0.03, 0.17), v3(0.95, 0.26, 0.3), low * 0.82)
        + v3(1.0, 0.45, 0.14) * (exp_neg(up * 11.0) * 0.5);

    // Cloud bars, stretched wide and thinning with height.
    let bars = cloud(x * 1.3 + f.time * 0.02, up * 8.5, f.seed ^ 0x94, 4);
    let cover =
        smoothstep(0.5, 0.74, bars) * smoothstep(0.95, 0.15, up) * smoothstep(0.0, 0.07, up);
    let disc = smoothstep(0.345, 0.345 - f.pixel * 1.6 - 0.002, r);
    let boil = cloud(sun_x * 7.0, sun_y * 7.0 + f.time * 0.08, f.seed ^ 0x95, 3);
    let face = blend(
        v3(1.0, 0.24, 0.2),
        v3(1.0, 0.8, 0.36),
        smoothstep(-0.3, 0.32, sun_y),
    ) * (1.35 + boil * 0.75);
    let corona = v3(1.0, 0.36, 0.26) * (exp_neg((r - 0.33).max(0.0) * 4.6) * 0.7);
    let night = starfield(x, h, f) * (smoothstep(0.25, 1.0, up) * (1.0 - cover));

    let open = blend(air + corona * (1.0 - disc) + night, face, disc);
    let lining = v3(1.0, 0.42, 0.28) * (exp_neg(r * 2.6) * 0.75) + v3(0.09, 0.04, 0.16);
    blend(open, lining, cover * 0.86)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DEFAULT_STATE, MODE_COUNT};

    fn state(mode: u32) -> RenderState {
        RenderState {
            mode,
            intensity: 0.9,
            seed: 1770,
            ..DEFAULT_STATE
        }
    }

    fn draw(state: RenderState, t: f32) -> (Vec<u8>, f32) {
        let mut frame = vec![0; state.width * state.height * CHANNELS];
        let sum = render_rows(&mut frame, t, state, 0, state.height, 0);
        (frame, sum)
    }

    #[test]
    fn orbit_steps_conserve_the_impact_parameter() {
        // du^2 + u^2 - u^3 is constant along a photon path, at 1 / b^2. Paths
        // aimed inside b = sqrt(27)/2 fall in; the rest swing past.
        for (b, falls) in [(2.4_f32, true), (2.75, false), (4.0, false), (9.0, false)] {
            let mut u = 1.0 / 14.0_f32;
            let mut du = (1.0 / (b * b) - u * u + u * u * u).sqrt();
            let mut captured = false;

            for _ in 0..64 {
                (u, du) = orbit_step(u, du, ORBIT_STEP);
                captured = u > 0.7 && du > 0.0;
                if captured || u <= 0.0 {
                    break;
                }
                let kept = du * du + u * u - u * u * u;
                assert!((kept * b * b - 1.0).abs() < 0.01, "b {b} drifted to {kept}");
            }

            assert_eq!(captured, falls, "impact parameter {b}");
        }
    }

    #[test]
    fn strips_reassemble_every_scene_exactly() {
        for mode in FIRST_SCENE..MODE_COUNT {
            let state = state(mode);
            let (whole, total) = draw(state, 6200.0);
            let row = state.width * CHANNELS;
            let mut stitched = Vec::new();
            let mut sum = 0.0;

            for (y0, y1) in [(0, 61), (61, 62), (62, 150), (150, state.height)] {
                let mut strip = vec![0xAB; (y1 - y0) * row];
                sum += render_rows(&mut strip, 6200.0, state, y0, y1, y0);
                stitched.extend(strip);
            }

            assert!(
                stitched == whole,
                "mode {mode} changed when split into strips"
            );
            assert!(
                (sum - total).abs() < total * 1e-3 + 1.0,
                "mode {mode} flux drifted"
            );
        }
    }

    #[test]
    fn scenes_stay_lit_and_finite_at_the_extremes() {
        // Corner pointers, late clocks and the largest seed are where a stray
        // division would first show up as NaN, which quantises to black.
        for mode in FIRST_SCENE..MODE_COUNT {
            for (x, y, down, seed, t) in [
                (0.0, 0.0, 0.0, 0, 0.0),
                (2.0, -2.0, 1.0, u32::MAX, 3.6e6),
                (-2.0, 2.0, 1.0, 1, 12.0),
            ] {
                let state = RenderState {
                    pointer_x: x,
                    pointer_y: y,
                    pointer_down: down,
                    seed,
                    ..state(mode)
                };
                let (frame, sum) = draw(state, t);
                assert!(
                    sum.is_finite() && sum > 0.0,
                    "mode {mode} flux {sum} at t={t}"
                );
                let lit = frame
                    .as_chunks::<CHANNELS>()
                    .0
                    .iter()
                    .filter(|p| p[0] > 24 || p[1] > 24 || p[2] > 24)
                    .count();
                assert!(
                    lit * 100 > state.width * state.height,
                    "mode {mode} is black at t={t}"
                );
            }
        }
    }

    #[test]
    fn scenes_respond_to_seed_hue_and_pointer() {
        for mode in FIRST_SCENE..MODE_COUNT {
            let base = state(mode);
            let (frame, _) = draw(base, 4000.0);
            for (label, other) in [
                ("seed", RenderState { seed: 1771, ..base }),
                ("hue", RenderState { hue: 0.4, ..base }),
                (
                    "pointer",
                    RenderState {
                        pointer_x: 0.5,
                        pointer_y: 0.2,
                        ..base
                    },
                ),
            ] {
                let (changed, _) = draw(other, 4000.0);
                let delta = frame.iter().zip(&changed).filter(|(a, b)| a != b).count();
                assert!(delta * 20 > frame.len(), "mode {mode} ignores {label}");
            }
        }
    }

    #[test]
    fn hue_rotation_keeps_greys_grey() {
        for step in 0..=12 {
            let rows = hue_rotation(step as f32 / 12.0);
            for row in rows {
                assert!((row.x + row.y + row.z - 1.0).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn the_black_hole_casts_a_shadow() {
        let (frame, _) = draw(state(FIRST_SCENE + 1), 6000.0);
        let centre = (98 * 320 + 160 - 320 * 12) * CHANNELS;
        assert_eq!(&frame[centre..centre + 3], &[0, 0, 0]);
    }
}
