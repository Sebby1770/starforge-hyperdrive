//! Deep-space scenes: modes 12 and up.
//!
//! The twelve classic modes share one field equation and differ in how they mix
//! it. Each scene here is its own picture instead: a traced black hole, a ringed
//! planet with real shadows, a spiral galaxy. They live apart from the classic
//! path so that path stays bit-identical, because a share link is a promise
//! about pixels.
//!
//! A scene is a function that does its per-frame work once and returns the
//! function that shades one group of pixels. Pixels in a group can disagree
//! about a branch, so both sides are computed and a mask picks between them;
//! `any()` skips a side that no pixel wants.
//!
//! The banding contract still holds. A pixel depends only on its coordinate and
//! on per-frame constants, so scenes split across workers exactly.

use core::ops::{Add, Mul, Sub};

use crate::fastmath::{
    clamp, cos, ease, exp_neg, fract, mix, one_minus, rotate, sin, smoothstep, tonemap,
};
use crate::lane::{Bits, Lane, Mask};
use crate::{RenderState, Shaded, View, mix_seed, seed_components};

/// First mode index handled by this module.
pub(crate) const FIRST_SCENE: u32 = 12;
/// Number of scenes in this module.
pub(crate) const SCENE_COUNT: u32 = 8;

const TURN: f32 = core::f32::consts::TAU;

/// Three coordinates or colour channels, for every pixel in a group.
#[derive(Clone, Copy)]
struct V3<L> {
    x: L,
    y: L,
    z: L,
}

/// The same vector for every pixel.
#[inline(always)]
fn v3<L: Lane>(x: f32, y: f32, z: f32) -> V3<L> {
    V3 {
        x: L::splat(x),
        y: L::splat(y),
        z: L::splat(z),
    }
}

impl V3<f32> {
    /// Repeat a per-frame vector across a group.
    #[inline(always)]
    fn lift<L: Lane>(self) -> V3<L> {
        v3(self.x, self.y, self.z)
    }
}

impl<L: Lane> V3<L> {
    /// Scale by a factor that every pixel shares.
    #[inline(always)]
    fn times(self, k: f32) -> Self {
        self * L::splat(k)
    }

    #[inline(always)]
    fn select(mask: L::Mask, yes: Self, no: Self) -> Self {
        V3 {
            x: L::select(mask, yes.x, no.x),
            y: L::select(mask, yes.y, no.y),
            z: L::select(mask, yes.z, no.z),
        }
    }
}

impl<L: Lane> Add for V3<L> {
    type Output = Self;
    #[inline(always)]
    fn add(self, o: Self) -> Self {
        V3 {
            x: self.x + o.x,
            y: self.y + o.y,
            z: self.z + o.z,
        }
    }
}

impl<L: Lane> Sub for V3<L> {
    type Output = Self;
    #[inline(always)]
    fn sub(self, o: Self) -> Self {
        V3 {
            x: self.x - o.x,
            y: self.y - o.y,
            z: self.z - o.z,
        }
    }
}

impl<L: Lane> Mul<L> for V3<L> {
    type Output = Self;
    #[inline(always)]
    fn mul(self, k: L) -> Self {
        V3 {
            x: self.x * k,
            y: self.y * k,
            z: self.z * k,
        }
    }
}

#[inline(always)]
fn dot<L: Lane>(a: V3<L>, b: V3<L>) -> L {
    a.x * b.x + a.y * b.y + a.z * b.z
}

#[inline(always)]
fn cross<L: Lane>(a: V3<L>, b: V3<L>) -> V3<L> {
    V3 {
        x: a.y * b.z - a.z * b.y,
        y: a.z * b.x - a.x * b.z,
        z: a.x * b.y - a.y * b.x,
    }
}

#[inline(always)]
fn normalize<L: Lane>(a: V3<L>) -> V3<L> {
    a * (L::splat(1.0) / dot(a, a).sqrt().at_least(1e-6))
}

#[inline(always)]
fn blend<L: Lane>(a: V3<L>, b: V3<L>, t: L) -> V3<L> {
    a + (b - a) * t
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
    hue: [V3<f32>; 3],
}

impl Frame {
    fn new(state: &RenderState, elapsed_ms: f32) -> Self {
        let (sx, sy) = seed_components(state.seed);

        Frame {
            time: elapsed_ms * 0.001,
            pointer_x: state.pointer_x,
            pointer_y: state.pointer_y,
            down: state.pointer_down,
            seed: state.seed,
            a: fract(sx),
            b: fract(sy),
            pixel: 2.0 / state.height.min(state.width) as f32,
            hue: hue_rotation(state.hue),
        }
    }

    #[inline(always)]
    fn turn_hue<L: Lane>(&self, c: V3<L>) -> V3<L> {
        let [x, y, z] = self.hue.map(|row| dot(row.lift(), c).at_least(0.0));
        V3 { x, y, z }
    }
}

/// Rotation about the (1,1,1) axis: greys stay grey while colours turn.
fn hue_rotation(turns: f32) -> [V3<f32>; 3] {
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

/// Paint `view` with a scene and return the summed exposure of its rows.
pub(crate) fn render<L: Lane>(view: View, elapsed_ms: f32, state: &RenderState) -> f32 {
    let frame = &Frame::new(state, elapsed_ms);
    let gain = state.intensity * 1.3;
    let develop = |light: V3<L>| {
        let light = frame.turn_hue(light).times(gain);
        let luminance = light.x * 0.299 + light.y * 0.587 + light.z * 0.114;

        Shaded {
            red: tonemap(light.x),
            green: tonemap(light.y),
            blue: tonemap(light.z),
            exposure: clamp(luminance, 0.0, 1.6),
        }
    };

    // One loop per scene, so the compiler can lift a scene's per-row work out
    // of its pixel loop.
    macro_rules! paint {
        ($scene:ident) => {{
            let mut shade = $scene::<L>(frame);
            view.paint(|nx, ny| develop(shade(nx, ny)))
        }};
    }

    match state.mode - FIRST_SCENE {
        0 => paint!(hyperdrive),
        1 => paint!(singularity),
        2 => paint!(galaxy),
        3 => paint!(supernova),
        4 => paint!(julia),
        5 => paint!(titan),
        6 => paint!(shard),
        _ => paint!(horizon),
    }
}

// --- Noise -----------------------------------------------------------------

/// Multipliers that spread a cell's column and row across all 32 bits.
const COLUMN: u32 = 0x9e37_79b1;
const ROW: u32 = 0x85eb_ca77;

#[inline(always)]
fn cell_hash<B: Bits>(x: B, y: B, salt: u32) -> B {
    mix_seed(x.mul(COLUMN).xor(y.mul(ROW)).xor(B::splat(salt)))
}

/// Top 16 bits of a hash as 0..1.
#[inline(always)]
fn unit<L: Lane>(hash: L::Bits) -> L {
    L::from_int(hash.shift_right::<16>()) * (1.0 / 65_536.0)
}

/// Bottom 16 bits of a hash as 0..1, independent of `unit`.
#[inline(always)]
fn unit_low<L: Lane>(hash: L::Bits) -> L {
    L::from_int(hash.and(0xffff)) * (1.0 / 65_536.0)
}

#[inline(always)]
fn value_noise<L: Lane>(x: L, y: L, salt: u32) -> L {
    let (fx, fy) = (x.floor(), y.floor());
    let (ux, uy) = (ease(x - fx), ease(y - fy));

    // `cell_hash` at the four corners. The products wrap, so stepping one cell
    // along is exactly one more addition of the multiplier.
    let west = fx.truncate().mul(COLUMN);
    let east = west.add(L::Bits::splat(COLUMN));
    let north = fy.truncate().mul(ROW);
    let south = north.add(L::Bits::splat(ROW));
    let salt = L::Bits::splat(salt);
    let (north, south) = (north.xor(salt), south.xor(salt));

    mix(
        mix(
            unit::<L>(mix_seed(west.xor(north))),
            unit::<L>(mix_seed(east.xor(north))),
            ux,
        ),
        mix(
            unit::<L>(mix_seed(west.xor(south))),
            unit::<L>(mix_seed(east.xor(south))),
            ux,
        ),
        uy,
    )
}

/// Fractal noise in 0..1. Octaves are rotated so the lattice never lines up.
#[inline(always)]
fn cloud<L: Lane>(mut x: L, mut y: L, salt: u32, octaves: u32) -> L {
    let mut sum = L::splat(0.0);
    let (mut amp, mut norm) = (0.5_f32, 0.0_f32);

    for octave in 0..octaves {
        sum = sum + value_noise(x, y, salt.wrapping_add(octave)) * amp;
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
fn star_cell<L: Lane>(x: L, y: L, salt: u32, density: f32, radius: f32, time: f32) -> V3<L> {
    let black = v3(0.0, 0.0, 0.0);
    let (fx, fy) = (x.floor(), y.floor());
    let hash = cell_hash(fx.truncate(), fy.truncate(), salt);
    let occupied = unit::<L>(hash).le(L::splat(density));

    if !occupied.any() {
        return black;
    }

    let place = mix_seed(hash.xor(L::Bits::splat(0x51ed_270b)));
    let dx = x - fx - (unit::<L>(place) * 0.4 + 0.3);
    let dy = y - fy - (unit_low::<L>(place) * 0.4 + 0.3);
    let d2 = dx * dx + dy * dy;
    let window = one_minus(d2 * (1.0 / 0.09));
    let lit = occupied.and(window.gt(L::splat(0.0)));

    if !lit.any() {
        return black;
    }

    let u = unit_low::<L>(hash);
    // A steep curve: many faint stars, a few brilliant ones.
    let magnitude = u * u * u * u * u;
    let r2 = (magnitude * 2.4 + 0.7) * (radius * radius);
    let core = r2 / (d2 + r2);
    let twinkle = sin((u * 3.0 + 1.0) * time + u * 40.0) * 0.18 + 0.82;
    let level = core * core * window * window * (magnitude * 3.0 + 0.22) * twinkle;
    let tint = blend(
        v3(1.0, 0.76, 0.52),
        v3(0.62, 0.78, 1.0),
        unit(mix_seed(place)),
    );
    V3::select(lit, tint * level, black)
}

#[inline(always)]
fn starfield<L: Lane>(x: L, y: L, f: &Frame) -> V3<L> {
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
    near.times(1.5) + far.times(0.6)
}

/// The sky along a direction, for rays that have been bent. Projects onto a
/// cube so stars are not stretched at the poles.
#[inline(always)]
fn sky<L: Lane>(d: V3<L>, f: &Frame) -> V3<L> {
    let (ax, ay, az) = (d.x.abs(), d.y.abs(), d.z.abs());
    let on_x = ax.ge(ay).and(ax.ge(az));
    let on_y = on_x.not().and(ay.ge(az));
    let pick = |x, y, z| L::select(on_x, x, L::select(on_y, y, z));
    let reach = pick(ax, ay, az);
    let u = pick(d.y, d.x, d.x) / reach;
    let v = pick(d.z, d.z, d.y) / reach;

    // Each face reads its own patch of the star map.
    let toward = pick(d.x, d.y, d.z).gt(L::splat(0.0));
    let face = pick(L::splat(0.0), L::splat(20.0), L::splat(40.0))
        + L::select(toward, L::splat(0.0), L::splat(10.0));

    let haze = cloud(
        d.x * 2.1 + d.z * 1.3,
        d.y * 2.6 - d.z * 0.9,
        f.seed ^ 0x91,
        3,
    );
    let glow = smoothstep(0.48, 0.9, haze);
    // Neighbouring faces hold different stars, so fade them out at the seam
    // rather than slice one in half.
    let seam = smoothstep(1.0, 0.95, u.abs().larger(v.abs()));
    starfield(u * 1.7 + face, v * 1.7, f) * seam
        + blend(v3(0.05, 0.03, 0.14), v3(0.16, 0.05, 0.1), haze) * glow
}

/// Three cosines a third of a wave or so apart, as red, green and blue.
#[inline(always)]
fn cosine_palette<L: Lane>(t: L, offsets: [f32; 3]) -> V3<L> {
    let [x, y, z] = offsets.map(|offset| cos((t + offset) * TURN) * 0.5 + 0.5);
    V3 { x, y, z }
}

// --- Scenes ----------------------------------------------------------------

/// Stars streaking past at speed. The pointer steers the vanishing point and
/// pressing stretches the streaks into a jump.
fn hyperdrive<L: Lane>(f: &Frame) -> impl FnMut(L, f32) -> V3<L> {
    move |nx, ny| {
        let x = nx - f.pointer_x * 0.35;
        let y = L::splat(ny - f.pointer_y * 0.35);
        let r = (x * x + y * y).sqrt().at_least(1e-3);
        let turn = y.atan2(x) * (0.5 * core::f32::consts::FRAC_1_PI) + 0.5;
        let mut light = v3(0.0, 0.0, 0.0);

        for layer in 0..6_u32 {
            let sectors = 38.0 + 17.0 * layer as f32;
            let along = fract(turn + layer as f32 * 0.137 + f.a) * sectors;
            let sector = along.floor();
            let hash = cell_hash(sector.truncate(), L::Bits::splat(layer), f.seed);
            let other = mix_seed(hash.xor(L::Bits::splat(0x6d2b_79f5)));
            let pace = unit::<L>(other);

            // A star sits `lateral` off-axis and flies from depth 1 to 0,
            // appearing at radius lateral / depth. Inverting that gives the
            // depth this pixel is looking at along the sector.
            let lateral = unit::<L>(hash) * 0.3 * pace + 0.035;
            let depth = one_minus(fract(
                unit_low::<L>(hash) + (unit_low::<L>(other) * 0.2 + 0.16) * f.time,
            ));
            let trail = pace * 0.1 + 0.07 + f.down * 0.42;
            let seen = lateral / r;
            let behind = seen - depth;
            let visible = behind.ge(L::splat(-0.012)).and(behind.le(trail));

            if !visible.any() {
                continue;
            }

            let body = one_minus(clamp(behind / trail, 0.0, 1.0));
            let head = smoothstep(-0.012, 0.004, behind);
            let offset = (along - sector - 0.5).abs() * (TURN / sectors) * r;
            let width = (r * 0.0075 * one_minus(depth * 0.6) + 0.0022).at_least(f.pixel * 0.8);
            let across = clamp(one_minus(offset / width), 0.0, 1.0);
            let level = head
                * body
                * body
                * across
                * across
                * (L::splat(1.15) - depth)
                * (pace * 2.6 + 0.5);
            let tint = blend(v3(0.42, 0.66, 1.0), v3(1.0, 0.9, 0.82), body * body);
            let lit = light + tint * (level * smoothstep(1.0, 0.8, seen));
            light = V3::select(visible, lit, light);
        }

        // Shocked gas lining the tunnel, sampled by direction so it never seams.
        let (dx, dy) = (x / r, y / r);
        let run = L::splat(0.42) / (r + 0.12) + f.time * 0.55;
        let gas = cloud(dx * 2.2 + run, dy * 2.2 - run * 0.6, f.seed ^ 0x3a, 4);
        let wall =
            smoothstep(0.42, 0.92, gas) * smoothstep(0.04, 0.75, r) * smoothstep(2.3, 0.7, r);
        let shell = blend(
            v3(0.08, 0.1, 0.62),
            v3(0.52, 0.09, 0.5),
            smoothstep(0.35, 0.75, gas),
        );
        let core = exp_neg(r * (9.0 - f.down * 4.5));

        light + shell * (wall * 0.62) + v3(0.55, 0.74, 1.0) * (core * (0.8 + f.down * 1.2))
    }
}

/// Inner and outer edge of the accretion disk, in horizon radii.
const DISK_INNER: f32 = 2.5;
const DISK_OUTER: f32 = 9.2;

/// Focal length of the black hole camera, in field units.
const LENS: f32 = 1.75;

/// Where the black hole is seen from. The camera faces the hole.
struct Camera {
    /// Distance from the hole, and the direction of the camera from it.
    distance: f32,
    outward: V3<f32>,
    ahead: V3<f32>,
    right: V3<f32>,
    up: V3<f32>,
}

/// A black hole, traced. Each ray is integrated through the Schwarzschild
/// photon equation, so the arched far side of the disk, the photon ring and the
/// bent starfield all fall out of the physics rather than being painted on.
fn singularity<L: Lane>(f: &Frame) -> impl FnMut(L, f32) -> V3<L> {
    // Rays passing this close to the photon sphere loop the hole and draw a ring
    // thinner than a pixel, which one ray per pixel would break into dashes.
    const RING: core::ops::Range<f32> = 2.55..2.75;
    const TAPS: u32 = 4;

    // The pointer orbits the hole, pressing moves in.
    let azimuth = f.a * TURN + f.time * 0.045 + f.pointer_x * 0.55;
    let height = clamp(
        0.17 + 0.05 * sin(f.time * 0.11 + f.b * 6.0) - f.pointer_y * 0.5,
        -0.9,
        0.9,
    );
    let distance = 14.0 - f.down * 3.5;
    let level = cos(height);
    let eye: V3<f32> = v3(
        cos(azimuth) * level * distance,
        sin(height) * distance,
        sin(azimuth) * level * distance,
    );
    let forward = normalize(eye.times(-1.0));
    // A small seeded roll keeps the disk off the horizontal.
    let flat = normalize(cross(forward, v3(0.0, 1.0, 0.0)));
    let above = cross(flat, forward);
    let roll = (f.a - 0.5) * 0.7;
    let right = flat.times(cos(roll)) + above.times(sin(roll));
    let camera = Camera {
        distance,
        outward: eye.times(1.0 / distance),
        ahead: forward.times(LENS),
        right,
        up: cross(right, forward),
    };
    let margin = distance * f.pixel / LENS;

    move |nx, ny| {
        let ny = L::splat(ny);
        // A ray's closest aim depends only on how far its pixel is from the
        // centre of the frame.
        let radius = (nx * nx + ny * ny).sqrt();
        let aim = radius * distance / (radius * radius + LENS * LENS).sqrt();
        let near = aim.lt(L::splat(RING.start - margin));
        let beyond = aim.gt(L::splat(RING.end + margin));
        let single = near.or(beyond);
        let ring = single.not();
        let mut light = v3(0.0, 0.0, 0.0);

        if single.any() {
            light = trace(nx, ny, single, &camera, f);
        }
        if ring.any() {
            // Average across the ring; along it nothing changes within a pixel.
            let mut sum = v3(0.0, 0.0, 0.0);
            for tap in 0..TAPS {
                let offset = ((tap as f32 + 0.5) / TAPS as f32 - 0.5) * f.pixel;
                let scale = L::splat(offset) / radius + 1.0;
                sum = sum + trace(nx * scale, ny * scale, ring, &camera, f);
            }
            light = V3::select(ring, sum.times(1.0 / TAPS as f32), light);
        }

        light
    }
}

/// The light arriving along one ray, in the lanes that are `wanted`.
fn trace<L: Lane>(nx: L, ny: L, wanted: L::Mask, camera: &Camera, f: &Frame) -> V3<L> {
    // Where the path has turned inward past here, inside every bound orbit and
    // the disk, it can only fall in. The photon sphere is at u = 2/3.
    const CAPTURED: f32 = 0.7;
    const HALF_TURN: f32 = TURN * 0.5;

    let zero = L::splat(0.0);
    let outward = camera.outward;
    let ray = normalize(camera.ahead.lift() + camera.right.lift() * nx - camera.up.lift() * ny);
    // Light round a black hole keeps to one plane, so its path is a curve
    // r(phi) in polar coordinates, phi counted from the camera. With u = 1/r
    // and the horizon at radius 1 it obeys u'' = 1.5 u^2 - u.
    let inward = -dot(ray, outward.lift());
    let sideways = ray + outward.lift() * inward;
    let sine = dot(sideways, sideways).sqrt().at_least(1e-4);
    let across = sideways * (L::splat(1.0) / sine);
    let mut u = L::splat(1.0 / camera.distance);
    let mut du = inward * u / sine;
    let mut phi = zero;

    // The path meets the disk's plane at one angle and every half turn after.
    let (rise, lean) = (outward.y, across.y);
    let scale = L::splat(1.0) / (lean * lean + rise * rise).sqrt().at_least(1e-6);
    let side = if rise > 0.0 { -scale } else { scale };
    let (cs, sn) = (lean * side, side * -rise);
    let mut crossing = sn.atan2(cs);
    let mut out = outward.lift() * cs + across * sn;
    let mut along = across * cs - outward.lift() * sn;

    let mut light = v3(0.0, 0.0, 0.0);
    let mut clear = L::splat(1.0);
    // Rays still travelling; rays that reached the sky, and the angle they left at.
    let mut travelling = wanted;
    let mut open = L::Mask::splat(false);
    let mut exit = zero;

    for _ in 0..64 {
        // Nearly radial paths cover all their distance in a sliver of angle.
        let steep = du.gt(L::splat(0.5));
        let h = L::select(steep, L::splat(0.2) / du, L::splat(ORBIT_STEP));
        let (next_u, next_du) = orbit_step(u, du, h);
        // Cubic through both ends of the step, matching their slopes.
        let rest = next_u - u - du * h;
        let bow = (next_du - du) * h;
        let (c2, c3) = (rest * 3.0 - bow, bow - rest * 2.0);
        let at = |t: L| u + t * (du * h + t * (c2 + t * c3));
        let slope = |t: L| du * h + t * (c2 * 2.0 + t * 3.0 * c3);

        // u reaching zero is the ray reaching the sky.
        let escaping = next_u.le(zero);
        let mut end = L::splat(1.0);
        if travelling.and(escaping).any() {
            let t = u / (u - next_u);
            let t = t - at(t) / slope(t);
            end = L::select(escaping, t - at(t) / slope(t), end);
        }
        let reach = phi + end * h;

        loop {
            let hit = travelling.and(crossing.lt(reach));
            if !hit.any() {
                break;
            }

            let t = (crossing - phi) / h;
            let r = L::splat(1.0) / at(t).at_least(1e-4);
            let heading = along - out * (slope(t) / h * r);
            let (glow, opacity) = accretion(out * r, heading, f);
            light = V3::select(hit, light + glow * clear, light);
            clear = L::select(hit, clear * one_minus(opacity), clear);
            travelling = travelling.and(hit.and(clear.lt(L::splat(0.02))).not());

            crossing = L::select(hit, crossing + HALF_TURN, crossing);
            let turned = L::select(hit, L::splat(-1.0), L::splat(1.0));
            out = out * turned;
            along = along * turned;
        }

        let left = travelling.and(escaping);
        exit = L::select(left, reach, exit);
        open = open.or(left);
        let captured = next_u.gt(L::splat(CAPTURED)).and(next_du.gt(zero));
        travelling = travelling.and(escaping.or(captured).not());

        if !travelling.any() {
            break;
        }

        u = next_u;
        du = next_du;
        phi = phi + h;
    }

    if !open.any() {
        return light;
    }
    let away = outward.lift() * exit.map(libm::cosf) + across * exit.map(libm::sinf);
    V3::select(open, light + sky(away, f) * clear, light)
}

/// Angle covered by one step of a ray, in radians. Longer steps start to show
/// in the photon ring first.
const ORBIT_STEP: f32 = 0.4;

/// One fourth-order Runge-Kutta step of `u'' = 1.5 u^2 - u`.
#[inline(always)]
fn orbit_step<L: Lane>(u: L, du: L, h: L) -> (L, L) {
    let pull = |u: L| (u * 1.5 - 1.0) * u;
    let half = h * 0.5;
    let sixth = h / 6.0;
    let a1 = pull(u);
    let v2 = du + a1 * half;
    let a2 = pull(u + du * half);
    let v3 = du + a2 * half;
    let a3 = pull(u + v2 * half);
    let v4 = du + a3 * h;
    let a4 = pull(u + v3 * h);
    (
        u + (du + (v2 + v3) * 2.0 + v4) * sixth,
        du + (a1 + (a2 + a3) * 2.0 + a4) * sixth,
    )
}

/// Emission and opacity of the accretion disk where a ray crosses it.
#[inline(always)]
fn accretion<L: Lane>(hit: V3<L>, ray: V3<L>, f: &Frame) -> (V3<L>, L) {
    let nothing = (v3(0.0, 0.0, 0.0), L::splat(0.0));
    let r = (hit.x * hit.x + hit.z * hit.z).sqrt();
    let inside = r.ge(L::splat(DISK_INNER)).and(r.le(L::splat(DISK_OUTER)));

    if !inside.any() {
        return nothing;
    }

    // Inner gas laps outer gas, which would wind any texture up without limit.
    // Two copies that reset half a period apart hide the reset.
    let rate = L::splat(3.1) / (r * r.sqrt());
    let mut gas = L::splat(0.0);
    for copy in 0..2_u32 {
        let phase = fract(f.time * 0.05 + copy as f32 * 0.5);
        let angle = rate * (phase - 0.5) * 20.0;
        let (x, z) = rotate(hit.x, hit.z, cos(angle), sin(angle));
        let weight = 1.0 - (phase * 2.0 - 1.0).abs();
        gas = gas + cloud(x * 0.95, z * 0.95, f.seed ^ (0x40 + copy * 8), 3) * weight;
    }

    let lanes = value_noise(r * 5.5, L::splat(0.5), f.seed ^ 0x66);
    let density = smoothstep(0.2, 0.72, gas * 0.68 + lanes * 0.36);
    let rim =
        smoothstep(DISK_INNER, DISK_INNER + 0.5, r) * smoothstep(DISK_OUTER, DISK_OUTER * 0.55, r);
    let heat = L::splat(DISK_INNER) / r;

    // Relativistic beaming: the side turning toward the camera is brighter.
    let toward = (hit.x * -ray.z + hit.z * ray.x) / (r * dot(ray, ray).sqrt());
    let beam = toward * 0.86 / r.sqrt() + 1.0;
    let boost = beam * beam * beam;

    let cool = v3(0.9, 0.2, 0.045);
    let warm = v3(1.0, 0.58, 0.24);
    let hot = v3(0.92, 0.94, 1.0);
    let temperature = clamp(heat * beam * 1.12, 0.0, 1.2);
    let tint = V3::select(
        temperature.lt(L::splat(0.6)),
        blend(cool, warm, smoothstep(0.15, 0.6, temperature)),
        blend(warm, hot, smoothstep(0.6, 1.15, temperature)),
    );
    let level = rim * (density + 0.12) * heat * heat.at_least(0.3) * boost * 4.2;

    (
        V3::select(inside, tint * level, nothing.0),
        L::select(inside, clamp(rim * (density + 0.25), 0.0, 0.94), nothing.1),
    )
}

/// A tilted two-armed spiral with dust lanes and star-forming knots.
fn galaxy<L: Lane>(f: &Frame) -> impl FnMut(L, f32) -> V3<L> {
    let lean = f.a * TURN * 0.5 + f.pointer_x * 0.25;
    let (lean_cos, lean_sin) = (cos(lean), sin(lean));
    let squash = clamp(0.44 + f.b * 0.24 - f.pointer_y * 0.2, 0.26, 0.95);
    let spin = f.time * 0.05;
    let (spin_cos, spin_sin) = (cos(spin), -sin(spin));
    let pitch = 3.4 + f.b * 1.9;

    move |nx, ny| {
        let (gx, gy) = rotate(nx, L::splat(ny), lean_cos, lean_sin);
        let (px, py) = (gx, gy / squash);
        let r = (px * px + py * py).sqrt() * (1.0 - f.down * 0.25) + 1e-3;
        let bulge_y = gy / (squash * 0.5 + 0.5);
        let bulge = exp_neg((gx * gx + bulge_y * bulge_y).sqrt() * 8.0);
        let halo = v3(1.0, 0.83, 0.6) * (bulge * 2.3);
        let stars = starfield(nx, L::splat(ny), f);
        let disk = exp_neg(r * 2.5) * smoothstep(1.75, 0.9, r);

        // Everything below scales with the disk, so past its rim there is
        // nothing to work out.
        if !disk.gt(L::splat(0.0)).any() {
            return halo + stars;
        }

        let theta = py.atan2(px);
        let (qx, qy) = rotate(px, py, spin_cos, spin_sin);
        let billow = cloud(qx * 3.1, qy * 3.1, f.seed ^ 0x11, 5);

        let phase =
            theta * 2.0 - (r + 0.045).map(libm::logf) * pitch - spin * 2.0 + (billow - 0.5) * 3.2;
        let crest = cos(phase) * 0.5 + 0.5;
        let arm = crest * crest * crest;
        // Dust gathers on the inner edge of an arm, a little ahead in phase.
        let trailing = cos(phase + 1.15) * 0.5 + 0.5;
        let filaments = cloud(qx * 6.2 + 9.0, qy * 6.2, f.seed ^ 0x22, 4);
        let dust =
            trailing * trailing * smoothstep(0.38, 0.72, filaments) * smoothstep(0.05, 0.3, r);

        let old = v3(1.0, 0.72, 0.42) * (disk * 0.75);
        let young =
            v3(0.34, 0.56, 1.0) * (arm * (billow + 0.35) * disk * 3.6 * smoothstep(0.03, 0.35, r));
        let knots = smoothstep(0.64, 0.8, filaments) * arm * disk * smoothstep(0.12, 0.3, r);
        let grain = star_cell(
            qx * 26.0,
            qy * 26.0,
            f.seed ^ 0x33,
            0.75,
            (f.pixel * 15.0).max(0.1),
            f.time,
        ) * (arm * disk * 5.0);

        let body =
            (old + young + v3(1.0, 0.2, 0.42) * (knots * 3.4) + grain) * one_minus(dust * 0.82);
        body + halo + stars * one_minus(clamp(disk * 1.6, 0.0, 0.9))
    }
}

/// A supernova remnant: ridged filaments on an expanding, broken shell.
fn supernova<L: Lane>(f: &Frame) -> impl FnMut(L, f32) -> V3<L> {
    let drift = f.time * 0.035;
    let edge = 0.78 + 0.05 * sin(f.time * 0.23 + f.a * 6.0) + f.down * 0.14;
    let beat = 0.72 + 0.28 * sin(f.time * 5.2);

    move |nx, ny| {
        let x = nx - f.pointer_x * 0.12;
        let y = L::splat(ny - f.pointer_y * 0.12);
        let wx = cloud(x * 1.7 + drift, y * 1.7, f.seed ^ 0x51, 3) - 0.5;
        let wy = cloud(x * 1.7, y * 1.7 - drift, f.seed ^ 0x52, 3) - 0.5;
        let r = (x * x * 0.8 + y * y).sqrt() + wx * 0.42;

        let ridge = |n: L| {
            let k = one_minus((n * 2.0 - 1.0).abs());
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
        let mist = blend(v3(0.2, 0.06, 0.42), v3(0.06, 0.2, 0.4), wy + 0.5)
            * (inside * 0.5 + shell * 0.22);

        // The collapsed core left behind, spinning.
        let d2 = x * x + y * y;
        let remnant = v3(0.72, 0.86, 1.0) * (L::splat(0.0011) / (d2 + 0.0007) * beat);

        hydrogen
            + oxygen
            + sulphur
            + mist
            + remnant
            + starfield(nx, L::splat(ny), f) * one_minus(inside * 0.55)
    }
}

/// A Julia set whose constant walks the edge of the main cardioid, where the
/// sets are always intricate. The pointer nudges the constant.
fn julia<L: Lane>(f: &Frame) -> impl FnMut(L, f32) -> V3<L> {
    const LIMIT: u32 = 110;
    const TINTS: [f32; 3] = [0.0, 0.14, 0.31];
    let theta = f.a * TURN + f.time * 0.05;
    let reach = 1.012 + 0.018 * sin(f.time * 0.17 + f.b * 6.0);
    let cx = (0.5 * cos(theta) - 0.25 * cos(theta * 2.0)) * reach + f.pointer_x * 0.035;
    let cy = (0.5 * sin(theta) - 0.25 * sin(theta * 2.0)) * reach + f.pointer_y * 0.035;
    let spin = f.b * TURN + f.time * 0.03;
    let (spin_cos, spin_sin) = (cos(spin), sin(spin));
    let zoom = 1.16 - f.down * 0.4;
    let depths = cosine_palette(f.a + 0.42, TINTS);

    move |nx, ny| {
        let (mut zx, mut zy) = rotate(nx * zoom, L::splat(ny * zoom), spin_cos, spin_sin);
        let (mut xx, mut yy) = (zx * zx, zy * zy);
        let mut trap = L::splat(1e9);
        let mut cross_trap = L::splat(1e9);
        let mut count = L::splat(0.0);
        let mut size = L::splat(0.0);
        let mut trapped = L::Mask::splat(true);

        for i in 0..LIMIT {
            zy = zx * 2.0 * zy + cy;
            zx = xx - yy + cx;
            (xx, yy) = (zx * zx, zy * zy);
            let reached = xx + yy;
            let escaping = trapped.and(reached.gt(L::splat(256.0)));

            if escaping.any() {
                count = L::select(escaping, L::splat(i as f32), count);
                size = L::select(escaping, reached, size);
                trapped = trapped.and(escaping.not());
                if !trapped.any() {
                    break;
                }
            }

            trap = L::select(trapped, trap.smaller(reached), trap);
            let axis = zx.abs().smaller(zy.abs());
            cross_trap = L::select(trapped, cross_trap.smaller(axis), cross_trap);
        }

        let ember = exp_neg(trap.sqrt() * 5.0);
        let wire = exp_neg(cross_trap * 60.0);
        // Slow-escaping points sit next to trapped ones here, so the inside is
        // kept to one dark, continuous ramp rather than a second palette.
        let inside = depths.lift() * (ember * 0.5 + 0.02) + v3(1.0, 0.86, 0.6) * (wire * 0.12);

        if !trapped.not().any() {
            return inside;
        }

        // Fractional escape count, so bands become a gradient.
        let smooth = count + 1.0 - (size.map(libm::logf) * 0.5).map(libm::log2f);
        let level = clamp(smooth / 46.0, 0.0, 1.0);
        let glow = level.sqrt();
        let hue = cosine_palette(glow * 1.15 + f.a + f.time * 0.012, TINTS);
        let outside = hue * (glow * glow * 1.6 + 0.05 + ember * 0.25)
            + v3(1.0, 0.9, 0.75) * (wire * level * 0.4);
        V3::select(trapped, inside, outside)
    }
}

/// Radius of the gas giant, in field units.
const PLANET: f32 = 0.5;

/// A ringed gas giant. The planet shadows its rings and the rings shadow the
/// planet; the pointer moves the sun.
fn titan<L: Lane>(f: &Frame) -> impl FnMut(L, f32) -> V3<L> {
    let orbit = Orbit::new(f);
    let surface = planet_surface::<L>(orbit, f);
    let (n, sun) = (orbit.pole, orbit.sun);

    move |nx, ny| {
        // Field coordinates grow downward; the scene is built with up positive.
        let x = nx;
        let y = L::splat(-ny);
        let zero = L::splat(0.0);
        let distance = (x * x + y * y).sqrt();
        // How much of this pixel the disc covers. Only the limb is in between,
        // and only there are both sides worked out and mixed.
        let coverage = clamp((L::splat(PLANET) - distance) / f.pixel + 0.5, 0.0, 1.0);

        let plane_z = -(x * n.x + y * n.y) / n.z;
        let ring_point = V3 { x, y, z: plane_z };
        let ring_r = dot(ring_point, ring_point).sqrt() / PLANET;
        let density = ring_density(ring_r, f);
        let ringed = density.gt(zero);
        let ice = if ringed.any() {
            ring_ice(ring_point, ring_r, density, orbit, f)
        } else {
            v3(0.0, 0.0, 0.0)
        };
        let over = |base: V3<L>, mask| V3::select(mask, blend(base, ice, density * 0.92), base);

        let mut sky = v3(0.0, 0.0, 0.0);
        let beyond = coverage.lt(L::splat(1.0));
        if beyond.any() {
            // Air glow just past the limb, only on the lit side.
            let rim = (distance - PLANET).at_least(0.0);
            let facing = clamp((x * sun.x + y * sun.y) / distance + 0.35, 0.0, 1.0);
            let glow = v3(0.4, 0.62, 1.0) * (exp_neg(rim * 34.0) * facing * 0.55);
            let behind = starfield(nx, L::splat(ny), f) + glow;
            sky = V3::select(beyond, over(behind, ringed), sky);
        }

        let covered = coverage.gt(zero);
        if !covered.any() {
            return sky;
        }

        let depth = (L::splat(PLANET * PLANET) - distance * distance)
            .at_least(0.0)
            .sqrt();
        let clouds = surface(V3 { x, y, z: depth });
        let planet = over(clouds, ringed.and(plane_z.gt(depth)));
        V3::select(covered, blend(sky, planet, coverage), sky)
    }
}

/// Directions shared by the planet and its rings.
#[derive(Clone, Copy)]
struct Orbit {
    /// Toward the sun.
    sun: V3<f32>,
    /// The planet's axis, square to the rings.
    pole: V3<f32>,
    /// Two axes in the ring plane.
    u: V3<f32>,
    v: V3<f32>,
}

impl Orbit {
    fn new(f: &Frame) -> Self {
        let pole = normalize(v3(
            (f.a - 0.5) * 0.9,
            0.92,
            0.24 + f.b * 0.22 + 0.03 * sin(f.time * 0.13),
        ));
        let u = normalize(cross(pole, v3(0.0, 0.0, 1.0)));

        Orbit {
            sun: normalize(v3(-0.75 + f.pointer_x * 0.7, 0.32 - f.pointer_y * 0.7, 0.5)),
            pole,
            u,
            v: cross(pole, u),
        }
    }
}

/// Light from the rings at a point, dark where the planet blocks the sun.
#[inline(always)]
fn ring_ice<L: Lane>(point: V3<L>, r: L, density: L, orbit: Orbit, f: &Frame) -> V3<L> {
    let sun = orbit.sun.lift();
    let along = dot(point, sun);
    let miss = point - sun * along;
    let gap = dot(miss, miss).sqrt();
    let lit = L::select(
        along.lt(L::splat(0.0)),
        smoothstep(PLANET * 0.97, PLANET * 1.05, gap),
        L::splat(1.0),
    );
    let hue = blend(
        v3(0.95, 0.78, 0.56),
        v3(0.7, 0.74, 0.86),
        value_noise(r * 9.0, L::splat(2.5), f.seed ^ 0x72),
    );
    hue * ((lit * 0.95 + 0.03) * (density * 0.75 + 0.45))
}

/// Opacity of the rings at `r` planet radii: fine ringlets with a clean gap.
#[inline(always)]
fn ring_density<L: Lane>(r: L, f: &Frame) -> L {
    let zero = L::splat(0.0);
    let inside = r.ge(L::splat(1.28)).and(r.lt(L::splat(2.45)));

    if !inside.any() {
        return zero;
    }

    let coarse = value_noise(r * 13.0, L::splat(0.5), f.seed ^ 0x70);
    let fine = value_noise(r * 58.0, L::splat(1.5), f.seed ^ 0x71);
    let edges = smoothstep(1.28, 1.36, r) * smoothstep(2.45, 2.36, r);
    let division = 1.94 + 0.12 * (f.a - 0.5);
    let gap = smoothstep(0.022, 0.05, (r - division).abs());
    let ringlets = clamp(coarse * 0.6 + 0.2 + fine * 0.35, 0.0, 1.0);
    L::select(inside, ringlets * edges * gap, zero)
}

/// Cloud bands, storms, the shadow of the rings and a rim of air.
#[inline(always)]
fn planet_surface<L: Lane>(orbit: Orbit, f: &Frame) -> impl Fn(V3<L>) -> V3<L> {
    let Orbit { sun, pole, u, v } = orbit;
    let spin = f.time * 0.07;
    let (spin_cos, spin_sin) = (cos(spin), sin(spin));
    let warm = cosine_palette(f.b, [0.02, 0.1, 0.22]).times(0.5) + v3(0.5, 0.36, 0.24);
    let dark = cosine_palette(f.b + 0.12, [0.0, 0.16, 0.34]).times(0.34) + v3(0.12, 0.08, 0.08);
    let rate = dot(pole, sun);

    move |p| {
        let normal = p.times(1.0 / PLANET);
        let latitude = dot(normal, pole.lift());
        let (east, north) = rotate(
            dot(normal, u.lift()),
            dot(normal, v.lift()),
            spin_cos,
            spin_sin,
        );
        let swirl = cloud(
            east * 3.2 + latitude * 2.0,
            north * 3.2 - latitude * 9.0,
            f.seed ^ 0x73,
            5,
        );
        let band = latitude * 7.0 + (swirl - 0.5) * 1.25;
        let stripe = value_noise(band, L::splat(0.5), f.seed ^ 0x74);
        let detail = value_noise(band * 4.0, L::splat(7.5), f.seed ^ 0x75);
        let colour = blend(
            dark.lift(),
            warm.lift(),
            clamp(stripe * 0.95 + detail * 0.3 - 0.1, 0.0, 1.0),
        );

        let facing = dot(normal, sun.lift());
        let mut lit = smoothstep(-0.08, 0.75, facing) * 1.35;

        // Trace toward the sun: rings in the way cast their ringlets on the
        // clouds.
        if rate.abs() > 0.02 {
            let t = -dot(pole.lift(), p) / rate;
            let toward = t.gt(L::splat(0.0));
            if toward.any() {
                let hit = p + sun.lift() * t;
                let r = dot(hit, hit).sqrt() / PLANET;
                let shaded = lit * one_minus(ring_density(r, f) * 0.72);
                lit = L::select(toward, shaded, lit);
            }
        }

        let limb = one_minus(normal.z);
        let air = v3(0.36, 0.58, 1.0) * (limb * limb * limb * smoothstep(-0.25, 0.6, facing) * 0.9);
        colour * (lit + 0.012) + air
    }
}

/// One crystal: its position relative to the corner of the cell being shaded,
/// and its hash.
#[derive(Clone, Copy)]
struct Site {
    x: f32,
    y: f32,
    hash: u32,
}

/// The 5 x 5 block of crystal sites around a cell.
#[derive(Clone, Copy)]
struct CrystalSites {
    cell: (u32, u32),
    at: [Site; 25],
}

impl CrystalSites {
    fn around(cell: (u32, u32), f: &Frame) -> Self {
        let at = core::array::from_fn(|index| {
            let (gx, gy) = (index as i32 % 5 - 2, index as i32 / 5 - 2);
            let hash = cell_hash(
                cell.0.wrapping_add_signed(gx),
                cell.1.wrapping_add_signed(gy),
                f.seed ^ 0x81,
            );
            let (early, late) = (unit::<f32>(hash), unit_low::<f32>(hash));
            let sway = f.time * (0.25 + 0.3 * early) + late * TURN;

            Site {
                x: gx as f32 + 0.5 + 0.38 * sin(sway),
                y: gy as f32 + 0.5 + 0.38 * cos(sway * 0.83 + early * TURN),
                hash,
            }
        });

        CrystalSites { cell, at }
    }
}

/// Drifting crystal: a Voronoi mosaic with lit facets and hot seams.
fn shard<L: Lane>(f: &Frame) -> impl FnMut(L, f32) -> V3<L> {
    let (turn_cos, turn_sin) = (cos(f.a * 6.0), sin(f.a * 6.0));
    // Neighbouring pixels nearly always share a cell. The sites depend on
    // nothing else, so keeping the last ones cannot change a pixel, whatever
    // order pixels are visited in.
    let mut sites = CrystalSites::around((0, 0), f);

    move |nx, ny| {
        let (qx, qy) = rotate(nx, L::splat(ny), turn_cos, turn_sin);
        let px = qx * 2.6 + f.time * 0.07;
        let py = qy * 2.6 + f.b * 10.0;
        let (fx, fy) = (px.floor(), py.floor());
        let (ix, iy) = (fx.truncate(), fy.truncate());
        let (ox, oy) = (px - fx, py - fy);
        let lamp = {
            let (lx, ly) = (nx - f.pointer_x, L::splat(ny - f.pointer_y));
            exp_neg((lx * lx + ly * ly) * (1.5 - f.down * 0.9))
        };

        // Shade once per distinct cell in the group, almost always once.
        let (columns, rows) = (ix.to_array(), iy.to_array());
        let mut light = v3(0.0, 0.0, 0.0);
        let mut pending = L::Mask::splat(true);
        for lane in 0..L::WIDTH {
            let cell = (columns[lane], rows[lane]);
            let here = ix
                .eq(L::Bits::splat(cell.0))
                .and(iy.eq(L::Bits::splat(cell.1)));

            if here.and(pending).any() {
                if sites.cell != cell {
                    sites = CrystalSites::around(cell, f);
                }
                light = V3::select(here, facet(ox, oy, lamp, &sites, f), light);
                pending = pending.and(here.not());
            }
        }

        light
    }
}

/// The crystal under a point `(ox, oy)` inside the cell that `sites` surrounds.
#[inline(always)]
fn facet<L: Lane>(ox: L, oy: L, lamp: L, sites: &CrystalSites, f: &Frame) -> V3<L> {
    let mut nearest = L::Bits::splat(0);
    let mut nearest_d = L::splat(99.0);
    for (index, site) in sites.at.iter().enumerate() {
        let (dx, dy) = (L::splat(site.x) - ox, L::splat(site.y) - oy);
        let d = dx * dx + dy * dy;
        let closer = d.lt(nearest_d);
        nearest_d = L::select(closer, d, nearest_d);
        nearest = L::Bits::select(closer, L::Bits::splat(index as u32), nearest);
    }

    let chosen = nearest
        .to_array()
        .map(|index| sites.at[index as usize % 25]);
    let bx = L::from_fn(|lane| chosen[lane].x);
    let by = L::from_fn(|lane| chosen[lane].y);
    let tone = L::from_fn(|lane| unit::<f32>(chosen[lane].hash));
    let tint = L::from_fn(|lane| unit_low::<f32>(chosen[lane].hash));

    // True distance to the nearest seam rather than the usual F2 - F1 estimate,
    // so seams keep an even width.
    let (dx, dy) = (bx - ox, by - oy);
    let mut seam = L::splat(9.0);
    for (index, site) in sites.at.iter().enumerate() {
        let (sx, sy) = (L::splat(site.x), L::splat(site.y));
        let (ex, ey) = (sx - bx, sy - by);
        let mid = ((sx - ox + dx) * ex + (sy - oy + dy) * ey) * 0.5;
        let distance = mid / (ex * ex + ey * ey).at_least(1e-5).sqrt();
        let same = nearest.eq(L::Bits::splat(index as u32));
        seam = L::select(same, seam, seam.smaller(distance));
    }

    let tilt = tone * TURN;
    let facing = clamp((dx * cos(tilt) + dy * sin(tilt)) * 1.7, -1.0, 1.0) * 0.5 + 0.5;
    let hue = tint * 0.42 + f.b + f.time * 0.01;
    let glass = cosine_palette(hue, [0.55, 0.36, 0.12]);
    let sheen = smoothstep(0.86, 1.0, facing) * 0.7;
    let depth = smoothstep(0.0, 0.34, seam);
    let wire = exp_neg(seam / (0.014 + f.pixel) * 0.8);
    let halo = exp_neg(seam * 11.0);

    glass * ((facing * facing * 0.55 + 0.07) * (depth * 0.65 + 0.35) * (lamp * 1.5 + 0.4))
        + v3(0.8, 0.92, 1.0) * (sheen * lamp * depth)
        + blend(glass, v3(1.0, 1.0, 1.0), L::splat(0.45))
            * ((wire * 1.15 + halo * 0.32) * (lamp * 1.3 + 0.4))
}

/// A giant star setting over an ocean. The water is a second look at the same
/// sky through moving waves, so the reflection is always consistent.
fn horizon<L: Lane>(f: &Frame) -> impl FnMut(L, f32) -> V3<L> {
    let line = 0.2 + f.pointer_y * 0.1;

    move |nx, ny| {
        let below = ny - line;

        if below <= 0.0 {
            return dusk(nx, L::splat(below), f);
        }

        let depth = 0.24 / (below + 0.012);
        let wx = nx * depth;
        let swell = cloud(
            wx * 2.2 + f.time * 0.12,
            L::splat(depth * 5.0 + f.time * 0.85),
            f.seed ^ 0x92,
            3,
        ) - 0.5;
        let chop = value_noise(
            wx * 9.0 - f.time * 0.4,
            L::splat(depth * 21.0 + f.time * 1.9),
            f.seed ^ 0x93,
        ) - 0.5;
        // Distant waves fall below a pixel; fade them instead of letting them
        // alias.
        let steady = smoothstep(0.0, 0.16, below) * 0.8 + 0.2;
        let tilt = (swell * 0.62 + chop * 0.3 * steady) * (0.5 + f.down * 0.6);
        let seen = dusk(
            nx + tilt * 0.16,
            -(tilt.abs() * 0.42 * steady + below * 0.92),
            f,
        );
        let facing = 0.86 - 0.52 * smoothstep(0.0, 0.85, below);
        let crest = smoothstep(0.24, 0.5, swell + chop * 0.35);

        seen.times(facing) + v3(0.012, 0.03, 0.07) + v3(1.0, 0.5, 0.36) * (crest * 0.1 * steady)
    }
}

/// Sky above the horizon line; `h` is negative upward.
#[inline(always)]
fn dusk<L: Lane>(x: L, h: L, f: &Frame) -> V3<L> {
    let black = v3(0.0, 0.0, 0.0);
    let zero = L::splat(0.0);
    let up = -h;
    let sun_x = x - (f.a - 0.5) * 0.7 - f.pointer_x * 0.2;
    let sun_y = up - 0.27;
    let r = (sun_x * sun_x + sun_y * sun_y).sqrt();
    let low = exp_neg(up * 3.4);
    let air = blend(v3(0.035, 0.03, 0.17), v3(0.95, 0.26, 0.3), low * 0.82)
        + v3(1.0, 0.45, 0.14) * (exp_neg(up * 11.0) * 0.5);

    // Cloud bars, stretched wide and thinning with height.
    let bars = cloud(x * 1.3 + f.time * 0.02, up * 8.5, f.seed ^ 0x94, 4);
    let cover =
        smoothstep(0.5, 0.74, bars) * smoothstep(0.95, 0.15, up) * smoothstep(0.0, 0.07, up);

    // The sun's face and the stars are skipped where their weight is zero.
    let disc = smoothstep(0.345, 0.345 - f.pixel * 1.6 - 0.002, r);
    let face = if disc.gt(zero).any() {
        let boil = cloud(sun_x * 7.0, sun_y * 7.0 + f.time * 0.08, f.seed ^ 0x95, 3);
        blend(
            v3(1.0, 0.24, 0.2),
            v3(1.0, 0.8, 0.36),
            smoothstep(-0.3, 0.32, sun_y),
        ) * (boil * 0.75 + 1.35)
    } else {
        black
    };
    let height = smoothstep(0.25, 1.0, up);
    let night = if height.gt(zero).any() {
        starfield(x, h, f) * (height * one_minus(cover))
    } else {
        black
    };
    let corona = v3(1.0, 0.36, 0.26) * (exp_neg((r - 0.33).at_least(0.0) * 4.6) * 0.7);

    let open = blend(air + corona * one_minus(disc) + night, face, disc);
    let lining = v3(1.0, 0.42, 0.28) * (exp_neg(r * 2.6) * 0.75) + v3(0.09, 0.04, 0.16);
    blend(open, lining, cover * 0.86)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CHANNELS, DEFAULT_STATE, MODE_COUNT, render_rows};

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
