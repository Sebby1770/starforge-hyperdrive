//! Spreads a frame over every core.

use std::sync::Mutex;
use std::thread;

use starforge_hyperdrive::Picture;

/// Rows a thread takes at a time. Rows differ widely in cost, a black hole
/// against the sky above it, so threads come back for more as they finish.
const STRIP_ROWS: usize = 8;

/// Images smaller than this finish sooner than threads can start.
const WORTH_SHARING: usize = 20_000;

pub fn threads() -> usize {
    thread::available_parallelism().map_or(1, usize::from)
}

/// Run `work(first_row, strip)` over an image's rows, in no particular order.
pub fn for_each_strip<T: Send>(
    image: &mut [T],
    row_len: usize,
    work: impl Fn(usize, &mut [T]) + Sync,
) {
    if image.len() < WORTH_SHARING {
        work(0, image);
        return;
    }

    let strips = Mutex::new(image.chunks_mut(row_len * STRIP_ROWS).enumerate());
    let take = || strips.lock().expect("no thread panicked").next();

    thread::scope(|scope| {
        for _ in 0..threads() {
            scope.spawn(|| {
                while let Some((index, strip)) = take() {
                    work(index * STRIP_ROWS, strip);
                }
            });
        }
    });
}

/// Draw a whole picture into an RGBA frame of its size.
pub fn draw(picture: &Picture, elapsed_ms: f32, frame: &mut [u8]) {
    let row_bytes = picture.width as usize * 4;
    for_each_strip(frame, row_bytes, |first_row, strip| {
        let rows = first_row..first_row + strip.len() / row_bytes;
        picture.draw_rows(elapsed_ms, rows, strip);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::Link;

    #[test]
    fn a_frame_drawn_across_threads_matches_one_drawn_in_order() {
        for scene in ["singularity", "aurora"] {
            let picture = Link::parse(scene).unwrap().picture((203, 101));
            let mut together = vec![0; 203 * 101 * 4];
            let mut in_order = together.clone();
            draw(&picture, 6000.0, &mut together);
            picture.draw_rows(6000.0, 0..101, &mut in_order);
            assert!(together == in_order, "{scene}");
        }
    }
}
