#![cfg_attr(target_arch = "wasm32", no_std)]

#[cfg(target_arch = "wasm32")]
use core::panic::PanicInfo;

mod classic;
mod fastmath;
mod lane;
mod scenes;
#[cfg(any(not(target_arch = "wasm32"), target_feature = "simd128"))]
mod vector;

use core::ops::Range;
use core::ptr::addr_of_mut;

use fastmath::clamp;
use lane::{Bits, Lane, Widest};

/// Render resolutions are whole multiples of this tile so that every quality
/// tier keeps the instrument's 160:98 aspect ratio exactly. Sharing one aspect
/// across tiers means switching quality re-renders the same composition at more
/// detail rather than reframing it.
const TILE_WIDTH: usize = 160;
const TILE_HEIGHT: usize = 98;
pub const MIN_SCALE: u32 = 2;
pub const MAX_SCALE: u32 = 8;
const DEFAULT_SCALE: u32 = 2;

const MAX_WIDTH: usize = TILE_WIDTH * MAX_SCALE as usize;
const MAX_HEIGHT: usize = TILE_HEIGHT * MAX_SCALE as usize;
const CHANNELS: usize = 4;
const MAX_BUFFER_LEN: usize = MAX_WIDTH * MAX_HEIGHT * CHANNELS;

/// Number of distinct pictures the engine can draw.
pub const MODE_COUNT: u32 = scenes::FIRST_SCENE + scenes::SCENE_COUNT;

/// Largest frame edge the engine accepts.
pub const MAX_FRAME_EDGE: u32 = 8192;

#[derive(Clone, Copy, Debug, PartialEq)]
struct RenderState {
    pointer_x: f32,
    pointer_y: f32,
    pointer_down: f32,
    mode: u32,
    intensity: f32,
    hue: f32,
    seed: u32,
    width: usize,
    height: usize,
}

const DEFAULT_STATE: RenderState = RenderState {
    pointer_x: 0.0,
    pointer_y: 0.0,
    pointer_down: 0.0,
    mode: 0,
    intensity: 0.76,
    hue: 0.0,
    seed: 1337,
    width: TILE_WIDTH * DEFAULT_SCALE as usize,
    height: TILE_HEIGHT * DEFAULT_SCALE as usize,
};

/// The limits on every setting, shared by the exported setters and `Picture`.
impl RenderState {
    fn set_pointer(&mut self, x: f32, y: f32, down: bool) {
        self.pointer_x = clamp(x, -2.0, 2.0);
        self.pointer_y = clamp(y, -2.0, 2.0);
        self.pointer_down = if down { 1.0 } else { 0.0 };
    }

    fn set_mode(&mut self, mode: u32) {
        self.mode = mode % MODE_COUNT;
    }

    fn set_intensity(&mut self, value: f32) {
        self.intensity = clamp(value, 0.15, 1.35);
    }

    fn set_hue(&mut self, value: f32) {
        self.hue = clamp(value, 0.0, 1.0);
    }

    fn set_frame(&mut self, width: u32, height: u32) {
        self.width = width.clamp(1, MAX_FRAME_EDGE) as usize;
        self.height = height.clamp(1, MAX_FRAME_EDGE) as usize;
    }
}

/// A picture to draw, for Rust programs that link the engine instead of loading
/// its WebAssembly build.
///
/// Settings outside the engine's ranges are clamped, as the exported setters
/// clamp them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Which picture, below `MODE_COUNT`.
    pub mode: u32,
    pub seed: u32,
    /// `0.15..=1.35`.
    pub intensity: f32,
    /// Turns of the palette, `0.0..=1.0`.
    pub hue: f32,
    /// Pointer position in field units, `-2.0..=2.0`, with 0 at the centre.
    pub pointer: [f32; 2],
    pub pointer_down: bool,
}

impl Picture {
    /// Draw `rows` as they look at `elapsed_ms` into `out`, as RGBA, and return
    /// their summed exposure.
    ///
    /// A pixel depends only on its own position and these settings, so rows may
    /// be drawn in any order and on any thread.
    ///
    /// # Panics
    ///
    /// If `rows` leaves the frame, or `out` is not exactly their size.
    pub fn draw_rows(&self, elapsed_ms: f32, rows: Range<usize>, out: &mut [u8]) -> f32 {
        let mut state = DEFAULT_STATE;
        state.set_frame(self.width, self.height);
        state.set_mode(self.mode);
        state.set_intensity(self.intensity);
        state.set_hue(self.hue);
        state.set_pointer(self.pointer[0], self.pointer[1], self.pointer_down);
        state.seed = self.seed;
        assert!(rows.start <= rows.end && rows.end <= state.height);
        assert_eq!(out.len(), rows.len() * state.width * CHANNELS);
        render_rows(out, elapsed_ms, state, rows.start, rows.end, rows.start)
    }
}

/// Sized for `MAX_SCALE`, so `set_resolution` only ever hands the renderer a
/// prefix of a buffer that already exists. The array lives in `.bss`, which
/// costs nothing in the shipped module and removes any need for an allocator in
/// a `no_std` build.
static mut FRAMEBUFFER: [u8; MAX_BUFFER_LEN] = [0; MAX_BUFFER_LEN];
static mut STATE: RenderState = DEFAULT_STATE;
static mut FLUX: f32 = 0.0;

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    loop {}
}

#[unsafe(no_mangle)]
pub extern "C" fn width() -> u32 {
    unsafe { STATE.width as u32 }
}

#[unsafe(no_mangle)]
pub extern "C" fn height() -> u32 {
    unsafe { STATE.height as u32 }
}

#[unsafe(no_mangle)]
pub extern "C" fn max_width() -> u32 {
    MAX_WIDTH as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn max_height() -> u32 {
    MAX_HEIGHT as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn mode_count() -> u32 {
    MODE_COUNT
}

/// Select a render resolution of `scale` x (160 x 98).
///
/// Returns the scale actually applied, so the control surface can clamp its own
/// quality ladder to whatever this build supports rather than assuming a range.
#[unsafe(no_mangle)]
pub extern "C" fn set_resolution(scale: u32) -> u32 {
    let applied = scale.clamp(MIN_SCALE, MAX_SCALE);

    unsafe {
        STATE.width = TILE_WIDTH * applied as usize;
        STATE.height = TILE_HEIGHT * applied as usize;
    }

    applied
}

#[unsafe(no_mangle)]
pub extern "C" fn framebuffer_ptr() -> *const u8 {
    core::ptr::addr_of!(FRAMEBUFFER) as *const u8
}

#[unsafe(no_mangle)]
pub extern "C" fn set_pointer(x: f32, y: f32, down: u32) {
    unsafe {
        (*addr_of_mut!(STATE)).set_pointer(x, y, down != 0);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn set_mode(mode: u32) {
    unsafe {
        (*addr_of_mut!(STATE)).set_mode(mode);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn set_intensity(value: f32) {
    unsafe {
        (*addr_of_mut!(STATE)).set_intensity(value);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn reseed(value: u32) {
    unsafe {
        STATE.seed = value;
    }
}

/// Rotate the palette. `0.0` is the native hue of the mode; `1.0` is a full turn.
#[unsafe(no_mangle)]
pub extern "C" fn set_hue(value: f32) {
    unsafe {
        (*addr_of_mut!(STATE)).set_hue(value);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn render(elapsed_ms: f32) {
    let state = unsafe { STATE };
    let rows = state.height.min(strip_capacity(state.width));
    let len = state.width * rows * CHANNELS;
    let framebuffer =
        unsafe { core::slice::from_raw_parts_mut(addr_of_mut!(FRAMEBUFFER) as *mut u8, len) };

    let total = render_rows(framebuffer, elapsed_ms, state, 0, rows, 0);
    let flux = total / (state.width * rows) as f32;

    unsafe {
        FLUX = flux;
    }
}

/// Render rows `y_start..y_end` of the current frame and return their summed
/// exposure.
///
/// Every pixel depends only on its own coordinate and per-frame constants, so a
/// frame can be split into horizontal bands and rendered by several engine
/// instances in parallel with bit-identical pixels. Each band is written at its
/// absolute offset in the framebuffer, so a worker can copy out exactly its own
/// rows. The return value is a *sum*, not a mean: the caller adds the bands and
/// divides once by the full pixel count to recover `flux()`.
///
/// Out-of-range bounds are clamped to the active frame, and an empty band
/// renders nothing and returns zero.
#[unsafe(no_mangle)]
pub extern "C" fn render_band(elapsed_ms: f32, y_start: u32, y_end: u32) -> f32 {
    let state = unsafe { STATE };
    let rows = state.height.min(strip_capacity(state.width));
    let len = state.width * rows * CHANNELS;
    let framebuffer =
        unsafe { core::slice::from_raw_parts_mut(addr_of_mut!(FRAMEBUFFER) as *mut u8, len) };

    let end = (y_end as usize).min(rows);
    let start = (y_start as usize).min(end);
    render_rows(framebuffer, elapsed_ms, state, start, end, 0)
}

/// How far to widen the view so the subject of a portrait frame is not cut off.
///
/// Exactly 1.0 for anything at least as wide as it is tall, which covers every
/// tier of the resolution ladder and so leaves those pixels untouched.
fn field_zoom(aspect: f32) -> f32 {
    (1.0 / aspect).max(1.0)
}

/// Whole rows of `width` pixels that fit in the framebuffer at once.
fn strip_capacity(width: usize) -> usize {
    MAX_BUFFER_LEN / (width * CHANNELS)
}

/// Select an arbitrary frame size, for stills that are not on the tile ladder.
///
/// Edges clamp to `1..=8192`. The frame may be far larger than the framebuffer:
/// render it in strips of at most `max_strip_rows()` rows. The picture is never
/// stretched: wide frames reveal more at the sides, tall ones more above and
/// below (see `field_zoom`).
#[unsafe(no_mangle)]
pub extern "C" fn set_frame(width: u32, height: u32) {
    unsafe {
        (*addr_of_mut!(STATE)).set_frame(width, height);
    }
}

/// Most rows `render_strip` can produce per call at the current frame width.
#[unsafe(no_mangle)]
pub extern "C" fn max_strip_rows() -> u32 {
    unsafe { strip_capacity(STATE.width) as u32 }
}

/// Render rows `y_start..y_end` to the *start* of the framebuffer and return
/// their summed exposure.
///
/// Same pixels as `render_band`, different placement: a strip needs memory for
/// its own rows only, which is what lets a 4K still come out of a framebuffer
/// sized for 1280 x 784. Strips longer than `max_strip_rows()` are cut short.
#[unsafe(no_mangle)]
pub extern "C" fn render_strip(elapsed_ms: f32, y_start: u32, y_end: u32) -> f32 {
    let state = unsafe { STATE };
    let capacity = strip_capacity(state.width);
    let end = (y_end as usize).min(state.height);
    let start = (y_start as usize).min(end);
    let end = end.min(start + capacity);
    let len = state.width * (end - start) * CHANNELS;
    let framebuffer =
        unsafe { core::slice::from_raw_parts_mut(addr_of_mut!(FRAMEBUFFER) as *mut u8, len) };

    render_rows(framebuffer, elapsed_ms, state, start, end, start)
}

/// Mean per-pixel exposure of the most recent frame, in the range 0.0..=1.6.
///
/// The control surface reads this as live telemetry, so it is derived from the
/// same exposure term the renderer writes into the framebuffer rather than
/// being re-estimated on the JavaScript side.
#[unsafe(no_mangle)]
pub extern "C" fn flux() -> f32 {
    unsafe { FLUX }
}

/// Pixels this build shades at once: 4 with SIMD, 1 without. The picture is the
/// same either way.
#[unsafe(no_mangle)]
pub extern "C" fn lane_width() -> u32 {
    Widest::WIDTH as u32
}

/// What a picture says about one group of neighbouring pixels.
struct Shaded<L> {
    /// Channels in `0..=1`.
    red: L,
    green: L,
    blue: L,
    /// Unquantised brightness, for the flux meter.
    exposure: L,
}

/// Some rows of a frame, and the memory to paint them into.
struct View<'a> {
    framebuffer: &'a mut [u8],
    /// Size of the whole frame, not just of these rows.
    width: usize,
    height: usize,
    rows: Range<usize>,
    /// Frame row stored at the start of `framebuffer`.
    origin: usize,
}

impl View<'_> {
    /// Shade every pixel and return the summed exposure.
    ///
    /// `shade` maps field coordinates to colour: x for a group of neighbours,
    /// and the y they share.
    fn paint<L: Lane>(self, mut shade: impl FnMut(L, f32) -> Shaded<L>) -> f32 {
        let aspect = self.width as f32 / self.height as f32;
        let zoom = field_zoom(aspect);
        let inv_width = 1.0 / self.width as f32;
        let inv_height = 1.0 / self.height as f32;
        let row_len = self.width * CHANNELS;
        let mut flux_total = 0.0_f32;

        for y in self.rows {
            let ny = (y as f32 * inv_height - 0.5) * 2.0 * zoom;
            let start = (y - self.origin) * row_len;
            let row = &mut self.framebuffer[start..start + row_len];

            // The last group may overhang the row; only its pixels inside the
            // row are written or counted.
            for (group, pixels) in row.chunks_mut(L::WIDTH * CHANNELS).enumerate() {
                let x = L::from_fn(|lane| lane as f32) + (group * L::WIDTH) as f32;
                let nx = (x * inv_width - 0.5) * 2.0 * aspect * zoom;
                let Shaded {
                    red,
                    green,
                    blue,
                    exposure,
                } = shade(nx, ny);
                flux_total = exposure.accumulate(flux_total, pixels.len() / CHANNELS);
                L::store_rgb(red, green, blue, pixels);
            }
        }

        flux_total
    }
}

/// Render rows `y_start..y_end`, with frame row `origin` at the start of
/// `framebuffer`, and return the summed exposure of those rows.
fn render_rows(
    framebuffer: &mut [u8],
    elapsed_ms: f32,
    state: RenderState,
    y_start: usize,
    y_end: usize,
    origin: usize,
) -> f32 {
    render_rows_at::<Widest>(framebuffer, elapsed_ms, state, y_start..y_end, origin)
}

/// `render_rows` at a chosen lane width, so tests can hold the widths against
/// each other.
fn render_rows_at<L: Lane>(
    framebuffer: &mut [u8],
    elapsed_ms: f32,
    state: RenderState,
    rows: Range<usize>,
    origin: usize,
) -> f32 {
    let view = View {
        framebuffer,
        width: state.width,
        height: state.height,
        rows,
        origin,
    };

    if state.mode >= scenes::FIRST_SCENE {
        scenes::render::<L>(view, elapsed_ms, &state)
    } else {
        view.paint(classic::field::<L>(state, elapsed_ms))
    }
}

fn seed_components(seed: u32) -> (f32, f32) {
    // Each 16-bit half converts to f32 exactly. Independent integer avalanche
    // mixes then make neighbouring u32 seeds diverge without first collapsing
    // the full value into a lossy 24-bit f32 mantissa.
    let high = (seed >> 16) as f32 / 65_535.0;
    let low = (seed & 0xffff) as f32 / 65_535.0;
    let mixed_x = (mix_seed(seed ^ 0xa3c5_9ac3) & 0xffff) as f32 / 65_535.0;
    let mixed_y = (mix_seed(seed.rotate_left(16) ^ 0x3c6e_f372) & 0xffff) as f32 / 65_535.0;

    (
        0.25 + high * 7.0 + mixed_x * 29.0,
        0.5 + low * 11.0 + mixed_y * 31.0,
    )
}

#[inline(always)]
fn mix_seed<B: Bits>(value: B) -> B {
    let value = value.xor(value.shift_right::<16>()).mul(0x7feb_352d);
    let value = value.xor(value.shift_right::<15>()).mul(0x846c_a68b);
    value.xor(value.shift_right::<16>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard, OnceLock};

    /// Render a whole frame and return its mean exposure.
    fn render_frame(framebuffer: &mut [u8], elapsed_ms: f32, state: RenderState) -> f32 {
        let total = render_rows(framebuffer, elapsed_ms, state, 0, state.height, 0);
        total / (state.width * state.height) as f32
    }

    /// Serialises the tests that drive the exported ABI.
    ///
    /// `STATE`, `FLUX`, and `FRAMEBUFFER` are process-wide statics, so the
    /// tests that exercise the real exports would otherwise race each other
    /// under the default parallel test runner. Tests calling only the pure
    /// `render_frame` helper need no guard.
    fn engine_lock() -> MutexGuard<'static, ()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn buffer_len(state: RenderState) -> usize {
        state.width * state.height * CHANNELS
    }

    fn frame_for(state: RenderState, elapsed_ms: f32) -> Vec<u8> {
        let mut frame = vec![0; buffer_len(state)];
        render_frame(&mut frame, elapsed_ms, state);
        frame
    }

    fn flux_for(state: RenderState, elapsed_ms: f32) -> f32 {
        let mut frame = vec![0; buffer_len(state)];
        render_frame(&mut frame, elapsed_ms, state)
    }

    fn checksum(frame: &[u8]) -> u64 {
        frame.iter().enumerate().fold(0_u64, |sum, (index, value)| {
            sum.wrapping_add((*value as u64) * (index as u64 + 17))
        })
    }

    fn pixels(frame: &[u8]) -> &[[u8; CHANNELS]] {
        frame.as_chunks::<CHANNELS>().0
    }

    fn reset_state() {
        unsafe {
            STATE = DEFAULT_STATE;
        }
    }

    #[test]
    fn exported_dimensions_match_the_framebuffer_contract() {
        let _guard = engine_lock();
        reset_state();

        assert_eq!(width(), DEFAULT_STATE.width as u32);
        assert_eq!(height(), DEFAULT_STATE.height as u32);
        assert_eq!(max_width(), (TILE_WIDTH * MAX_SCALE as usize) as u32);
        assert_eq!(max_height(), (TILE_HEIGHT * MAX_SCALE as usize) as u32);
        assert_eq!(MAX_BUFFER_LEN, MAX_WIDTH * MAX_HEIGHT * CHANNELS);
        assert!(!framebuffer_ptr().is_null());
    }

    #[test]
    fn set_resolution_clamps_to_the_supported_scale_ladder() {
        let _guard = engine_lock();
        reset_state();

        for scale in MIN_SCALE..=MAX_SCALE {
            assert_eq!(set_resolution(scale), scale);
            assert_eq!(width(), (TILE_WIDTH * scale as usize) as u32);
            assert_eq!(height(), (TILE_HEIGHT * scale as usize) as u32);
            // Every tier must address memory the static framebuffer really has.
            assert!(width() as usize * height() as usize * CHANNELS <= MAX_BUFFER_LEN);
        }

        assert_eq!(set_resolution(0), MIN_SCALE);
        assert_eq!(width(), (TILE_WIDTH * MIN_SCALE as usize) as u32);
        assert_eq!(set_resolution(u32::MAX), MAX_SCALE);
        assert_eq!(width(), (TILE_WIDTH * MAX_SCALE as usize) as u32);

        reset_state();
    }

    #[test]
    fn every_tier_keeps_the_same_aspect_ratio() {
        let _guard = engine_lock();
        reset_state();
        let base = TILE_WIDTH as f32 / TILE_HEIGHT as f32;

        for scale in MIN_SCALE..=MAX_SCALE {
            set_resolution(scale);
            let ratio = width() as f32 / height() as f32;
            assert!(
                (ratio - base).abs() < 1e-6,
                "scale {scale} skewed the frame"
            );
        }

        reset_state();
    }

    #[test]
    fn render_never_writes_past_the_active_resolution() {
        let _guard = engine_lock();
        reset_state();

        // Poison the whole static, then render a small tier: anything the
        // renderer touches beyond its own frame shows up as a cleared sentinel.
        let buffer = unsafe {
            core::slice::from_raw_parts_mut(addr_of_mut!(FRAMEBUFFER) as *mut u8, MAX_BUFFER_LEN)
        };
        buffer.fill(0xAB);

        set_resolution(3);
        set_intensity(0.9);
        render(1500.0);

        let active = width() as usize * height() as usize * CHANNELS;
        assert!(
            active < MAX_BUFFER_LEN,
            "the test tier must not be the largest"
        );
        assert!(
            pixels(&buffer[..active]).iter().all(|px| px[3] == 255),
            "the active frame was left partly unwritten"
        );
        assert!(
            buffer[active..].iter().all(|byte| *byte == 0xAB),
            "the renderer wrote past the active resolution"
        );

        buffer.fill(0);
        reset_state();
    }

    #[test]
    fn public_state_setters_clamp_and_normalise_values() {
        let _guard = engine_lock();
        reset_state();

        set_pointer(9.0, -7.0, 42);
        set_mode(MODE_COUNT + 3);
        set_intensity(9.0);
        set_hue(4.0);
        reseed(u32::MAX);

        let upper_state = unsafe { STATE };
        assert_eq!(upper_state.pointer_x, 2.0);
        assert_eq!(upper_state.pointer_y, -2.0);
        assert_eq!(upper_state.pointer_down, 1.0);
        assert_eq!(upper_state.mode, 3);
        assert_eq!(upper_state.intensity, 1.35);
        assert_eq!(upper_state.hue, 1.0);
        assert_eq!(upper_state.seed, u32::MAX);

        set_pointer(-9.0, 7.0, 0);
        set_intensity(-4.0);
        set_hue(-1.0);
        let lower_state = unsafe { STATE };
        assert_eq!(lower_state.pointer_x, -2.0);
        assert_eq!(lower_state.pointer_y, 2.0);
        assert_eq!(lower_state.pointer_down, 0.0);
        assert_eq!(lower_state.intensity, 0.15);
        assert_eq!(lower_state.hue, 0.0);

        reset_state();
    }

    #[test]
    fn renderer_is_deterministic_nonblank_and_opaque() {
        let state = RenderState {
            pointer_x: 0.18,
            pointer_y: -0.24,
            pointer_down: 1.0,
            mode: 2,
            intensity: 0.94,
            seed: 1770,
            ..DEFAULT_STATE
        };
        let first = frame_for(state, 2400.0);
        let second = frame_for(state, 2400.0);

        assert_eq!(first, second);
        assert!(checksum(&first) > 0);
        assert!(pixels(&first).iter().all(|pixel| pixel[3] == 255));

        let dynamic_pixels = pixels(&first)
            .iter()
            .filter(|pixel| pixel[0] != pixel[1] || pixel[1] != pixel[2])
            .count();
        assert!(dynamic_pixels > state.width * state.height / 2);
    }

    #[test]
    fn a_picture_matches_the_exported_engine_and_shares_its_limits() {
        let _guard = engine_lock();
        reset_state();
        let picture = Picture {
            width: 150,
            height: 90,
            mode: MODE_COUNT + 13,
            seed: 42,
            intensity: 9.0,
            hue: -1.0,
            pointer: [5.0, -0.25],
            pointer_down: true,
        };
        let mut drawn = vec![0; 150 * 40 * CHANNELS];
        let sum = picture.draw_rows(900.0, 20..60, &mut drawn);

        set_frame(150, 90);
        set_mode(MODE_COUNT + 13);
        reseed(42);
        set_intensity(9.0);
        set_hue(-1.0);
        set_pointer(5.0, -0.25, 1);
        let exported_sum = render_strip(900.0, 20, 60);
        let exported = unsafe { core::slice::from_raw_parts(framebuffer_ptr(), drawn.len()) };

        assert!(drawn == exported);
        assert_eq!(sum, exported_sum);
        reset_state();
    }

    /// Frames chosen to be awkward: rows that end part-way through a group,
    /// portrait and letterbox shapes, single pixels, late clocks, corner
    /// pointers.
    fn awkward_states() -> [(RenderState, f32); 6] {
        let of = |width, height, seed, pointer_x, pointer_y, pointer_down| RenderState {
            width,
            height,
            seed,
            pointer_x,
            pointer_y,
            pointer_down,
            intensity: 0.94,
            hue: 0.2,
            ..DEFAULT_STATE
        };

        [
            (of(160, 98, 1770, 0.18, -0.24, 0.0), 2400.0),
            (of(133, 71, u32::MAX, -2.0, 2.0, 1.0), 3.6e6),
            (of(67, 142, 31, 1.4, 0.3, 1.0), 61_234.5),
            (of(202, 9, 0, 0.0, 0.0, 0.0), 0.0),
            (of(3, 5, 99, 0.0, 0.0, 0.0), 1000.0),
            (of(1, 1, 5, 0.0, 0.0, 1.0), 1000.0),
        ]
    }

    #[test]
    fn four_lanes_draw_exactly_what_one_lane_draws() {
        for mode in 0..MODE_COUNT {
            for (case, (state, elapsed_ms)) in awkward_states().into_iter().enumerate() {
                let state = RenderState { mode, ..state };
                let mut narrow = vec![0; buffer_len(state)];
                let mut wide = vec![1; buffer_len(state)];
                let rows = 0..state.height;
                let narrow_sum =
                    render_rows_at::<f32>(&mut narrow, elapsed_ms, state, rows.clone(), 0);
                let wide_sum = render_rows_at::<lane::Wide>(&mut wide, elapsed_ms, state, rows, 0);

                assert!(narrow == wide, "mode {mode}, case {case}: pixels differ");
                assert_eq!(
                    narrow_sum.to_bits(),
                    wide_sum.to_bits(),
                    "mode {mode}, case {case}: exposure differs"
                );
            }
        }
    }

    /// FNV-1a hashes of one frame per mode, taken from the scalar engine that
    /// shipped in v1.0.0, whose first twelve modes match v0.5.0. Singularity's is
    /// from v1.0.1, which gave it a better tracer.
    ///
    /// A share link promises the same picture forever. If a hash changes, every
    /// link to that mode has changed with it.
    const GOLDEN: [u64; MODE_COUNT as usize] = [
        0x1bb8_02d3_9e12_a011,
        0x5def_21e7_814f_81ab,
        0x9243_121e_92da_4fb9,
        0xf2b6_1374_7308_a33a,
        0xeb51_5940_ec2b_c307,
        0x4f9b_409a_5263_79ad,
        0xf80c_53d0_7a69_9d8e,
        0x31a7_60ee_25fd_5ed5,
        0x90bb_f1a4_f8fe_8881,
        0x7417_293b_c457_c4a2,
        0x8b0d_eb6c_a433_ffaf,
        0x6e89_2210_da21_65ef,
        0x7a3a_8c84_ace2_fa68,
        0x34fb_4ff2_eaa0_ab2d,
        0x2dc3_3431_0869_1135,
        0x1f60_b86a_1f0b_b4f4,
        0x865e_08bb_8af1_4a8e,
        0x238e_2c68_06f1_0f07,
        0xeb79_7901_170a_04d3,
        0x19c9_5c58_6494_6344,
    ];

    #[test]
    fn every_mode_still_draws_what_it_drew_when_released() {
        for (mode, expected) in GOLDEN.into_iter().enumerate() {
            let state = RenderState {
                mode: mode as u32,
                seed: 1770,
                intensity: 0.94,
                hue: 0.2,
                pointer_x: 0.18,
                pointer_y: -0.24,
                pointer_down: 1.0,
                ..DEFAULT_STATE
            };
            let hash = frame_for(state, 2400.0)
                .into_iter()
                .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                    (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
                });

            assert_eq!(hash, expected, "mode {mode} draws a different picture");
        }
    }

    #[test]
    fn every_mode_renders_a_distinct_lit_frame() {
        let base = RenderState {
            seed: 31,
            ..DEFAULT_STATE
        };
        let mut checksums = Vec::new();

        for mode in 0..MODE_COUNT {
            let frame = frame_for(RenderState { mode, ..base }, 1800.0);

            assert!(
                pixels(&frame).iter().any(|px| px[..3] != [0, 0, 0]),
                "mode {mode} rendered a black frame"
            );
            checksums.push(checksum(&frame));
        }

        for (left, right) in
            (0..checksums.len()).flat_map(|i| ((i + 1)..checksums.len()).map(move |j| (i, j)))
        {
            assert_ne!(
                checksums[left], checksums[right],
                "modes {left} and {right} render identically"
            );
        }
    }

    #[test]
    fn modes_seeds_and_pointer_input_materially_change_the_frame() {
        let base = RenderState {
            seed: 31,
            ..DEFAULT_STATE
        };
        let base_frame = frame_for(base, 1800.0);
        let mode_frame = frame_for(RenderState { mode: 3, ..base }, 1800.0);
        let seed_frame = frame_for(RenderState { seed: 98, ..base }, 1800.0);
        let pointer_frame = frame_for(
            RenderState {
                pointer_x: 0.7,
                pointer_y: -0.4,
                pointer_down: 1.0,
                ..base
            },
            1800.0,
        );

        assert_ne!(checksum(&base_frame), checksum(&mode_frame));
        assert_ne!(checksum(&base_frame), checksum(&seed_frame));
        assert_ne!(checksum(&base_frame), checksum(&pointer_frame));
    }

    #[test]
    fn raising_the_tier_adds_detail_rather_than_reframing() {
        let low = RenderState {
            seed: 7788,
            width: TILE_WIDTH * 2,
            height: TILE_HEIGHT * 2,
            ..DEFAULT_STATE
        };
        let high = RenderState {
            width: TILE_WIDTH * 4,
            height: TILE_HEIGHT * 4,
            ..low
        };

        let low_frame = frame_for(low, 2000.0);
        let high_frame = frame_for(high, 2000.0);

        // Sampling the high tier back down to the low grid must land near the
        // low-tier frame: the composition is the same, only sharper.
        let mut matched = 0;
        let mut compared = 0;

        for y in 0..low.height {
            for x in 0..low.width {
                let low_idx = (y * low.width + x) * CHANNELS;
                let high_idx = ((y * 2) * high.width + x * 2) * CHANNELS;

                for channel in 0..3 {
                    let delta = (low_frame[low_idx + channel] as i32
                        - high_frame[high_idx + channel] as i32)
                        .abs();
                    compared += 1;
                    if delta <= 24 {
                        matched += 1;
                    }
                }
            }
        }

        let agreement = matched as f32 / compared as f32;
        assert!(
            agreement > 0.9,
            "tiers disagree on the composition ({agreement} matched)"
        );
    }

    #[test]
    fn adjacent_high_u32_seeds_remain_distinct() {
        let penultimate = RenderState {
            seed: u32::MAX - 1,
            ..DEFAULT_STATE
        };
        let ultimate = RenderState {
            seed: u32::MAX,
            ..DEFAULT_STATE
        };
        let penultimate_frame = frame_for(penultimate, 2400.0);
        let ultimate_frame = frame_for(ultimate, 2400.0);
        let changed_pixels = pixels(&penultimate_frame)
            .iter()
            .zip(pixels(&ultimate_frame).iter())
            .filter(|(left, right)| left[..3] != right[..3])
            .count();

        assert_ne!(
            seed_components(penultimate.seed),
            seed_components(ultimate.seed)
        );
        assert_ne!(checksum(&penultimate_frame), checksum(&ultimate_frame));
        assert!(changed_pixels > penultimate.width * penultimate.height / 4);
    }

    #[test]
    fn flux_is_a_bounded_mean_exposure() {
        let flux = flux_for(DEFAULT_STATE, 1200.0);

        assert!(flux.is_finite(), "flux must be finite, got {flux}");
        assert!(
            (0.0..=1.6).contains(&flux),
            "flux must stay inside the exposure clamp, got {flux}"
        );
        assert!(flux > 0.0, "a lit frame must report non-zero flux");
    }

    #[test]
    fn hue_rotates_the_palette_without_blanking_the_frame() {
        let base = RenderState {
            seed: 44,
            ..DEFAULT_STATE
        };
        let shifted = RenderState { hue: 0.33, ..base };
        let a = frame_for(base, 1600.0);
        let b = frame_for(shifted, 1600.0);
        assert_ne!(checksum(&a), checksum(&b));
        assert!(pixels(&b).iter().any(|px| px[..3] != [0, 0, 0]));
    }

    #[test]
    fn flux_tracks_intensity() {
        let dim = flux_for(
            RenderState {
                intensity: 0.2,
                ..DEFAULT_STATE
            },
            900.0,
        );
        let bright = flux_for(
            RenderState {
                intensity: 1.3,
                ..DEFAULT_STATE
            },
            900.0,
        );

        assert!(
            bright > dim,
            "raising intensity must raise reported flux ({bright} !> {dim})"
        );
    }

    #[test]
    fn flux_is_comparable_across_resolution_tiers() {
        let low = flux_for(
            RenderState {
                width: TILE_WIDTH * 2,
                height: TILE_HEIGHT * 2,
                ..DEFAULT_STATE
            },
            1500.0,
        );
        let high = flux_for(
            RenderState {
                width: TILE_WIDTH * 6,
                height: TILE_HEIGHT * 6,
                ..DEFAULT_STATE
            },
            1500.0,
        );

        // Flux is a mean, so changing the sample count must not move the meter.
        assert!(
            f32::abs(low - high) < 0.05,
            "flux drifted between tiers ({low} vs {high})"
        );
    }

    #[test]
    fn banded_rendering_matches_the_whole_frame_exactly() {
        for scale in [MIN_SCALE, 3, 5, MAX_SCALE] {
            let state = RenderState {
                mode: 7,
                seed: 424_242,
                pointer_x: 0.3,
                pointer_y: -0.2,
                pointer_down: 1.0,
                width: TILE_WIDTH * scale as usize,
                height: TILE_HEIGHT * scale as usize,
                ..DEFAULT_STATE
            };
            let whole = frame_for(state, 3100.0);

            for bands in [1_usize, 3, 7, 8] {
                let mut stitched = vec![0_u8; buffer_len(state)];
                let mut sum = 0.0_f32;
                for band in 0..bands {
                    let y0 = band * state.height / bands;
                    let y1 = (band + 1) * state.height / bands;
                    sum += render_rows(&mut stitched, 3100.0, state, y0, y1, 0);
                }

                assert_eq!(whole, stitched, "scale {scale}, {bands} bands diverged");

                let banded_flux = sum / (state.width * state.height) as f32;
                let whole_flux = flux_for(state, 3100.0);
                assert!(
                    f32::abs(banded_flux - whole_flux) < 1e-3,
                    "scale {scale}, {bands} bands: flux {banded_flux} vs {whole_flux}"
                );
            }
        }
    }

    #[test]
    fn a_band_writes_only_its_own_rows() {
        let state = DEFAULT_STATE;
        let mut frame = vec![0xAB_u8; buffer_len(state)];
        let row_bytes = state.width * CHANNELS;

        render_rows(&mut frame, 1500.0, state, 40, 90, 0);

        assert!(frame[..40 * row_bytes].iter().all(|byte| *byte == 0xAB));
        assert!(frame[90 * row_bytes..].iter().all(|byte| *byte == 0xAB));
        assert!(
            pixels(&frame[40 * row_bytes..90 * row_bytes])
                .iter()
                .all(|pixel| pixel[3] == 255)
        );
    }

    #[test]
    fn render_band_clamps_its_bounds_to_the_active_frame() {
        let _guard = engine_lock();
        reset_state();

        assert_eq!(render_band(1000.0, 50, 50), 0.0);
        assert_eq!(render_band(1000.0, 90, 10), 0.0);
        assert_eq!(render_band(1000.0, height() + 5, height() + 50), 0.0);

        let clamped = render_band(1000.0, 0, 100_000);
        render(1000.0);
        let mean = clamped / (width() * height()) as f32;
        assert!(
            f32::abs(mean - flux()) < 1e-3,
            "clamped band {mean} vs frame {}",
            flux()
        );

        reset_state();
    }

    #[test]
    fn flux_export_reflects_the_last_rendered_frame() {
        let _guard = engine_lock();
        reset_state();
        set_intensity(0.2);
        render(900.0);
        let dim = flux();

        set_intensity(1.3);
        render(900.0);
        let bright = flux();

        assert!(dim > 0.0 && bright > 0.0);
        assert!(
            bright > dim,
            "the exported flux must follow engine state ({bright} !> {dim})"
        );

        reset_state();
    }

    #[test]
    fn oversized_frames_render_through_strips_without_leaving_the_buffer() {
        let _guard = engine_lock();
        reset_state();

        set_frame(3840, 2160);
        assert_eq!((width(), height()), (3840, 2160));
        let rows = max_strip_rows();
        assert!((1..2160).contains(&rows));
        assert!(rows as usize * 3840 * CHANNELS <= MAX_BUFFER_LEN);

        // Asking for the whole frame is cut to what fits, and `render` is safe.
        assert!(render_strip(500.0, 0, 2160) > 0.0);
        render(500.0);
        assert_eq!(render_strip(500.0, 2160, 9999), 0.0);

        set_frame(0, u32::MAX);
        assert_eq!((width(), height()), (1, MAX_FRAME_EDGE));
        reset_state();
    }

    #[test]
    fn a_strip_holds_the_same_pixels_as_its_band() {
        let _guard = engine_lock();
        reset_state();

        let read = |offset: usize, len: usize| unsafe {
            core::slice::from_raw_parts(
                (core::ptr::addr_of!(FRAMEBUFFER) as *const u8).add(offset),
                len,
            )
            .to_vec()
        };
        let row = width() as usize * CHANNELS;
        let band_sum = render_band(1200.0, 40, 71);
        let band = read(40 * row, 31 * row);
        let strip_sum = render_strip(1200.0, 40, 71);
        assert_eq!(band_sum, strip_sum);
        assert!(band == read(0, 31 * row));
        reset_state();
    }
}
