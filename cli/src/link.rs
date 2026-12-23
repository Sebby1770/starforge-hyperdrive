//! Reads the same links the web page writes. `web/src/instrument-state.ts` owns
//! the format; the tests here hold this copy of it to that file.

use starforge_hyperdrive::Picture;

pub const SCENES: [&str; starforge_hyperdrive::MODE_COUNT as usize] = [
    "aurora",
    "solar",
    "circuit",
    "tunnel",
    "nebula",
    "lattice",
    "prism",
    "vortex",
    "tide",
    "pulsar",
    "forge",
    "eclipse",
    "hyperdrive",
    "singularity",
    "galaxy",
    "supernova",
    "julia",
    "titan",
    "shard",
    "horizon",
];

const DEFAULT_INTENSITY: f64 = 76.0;
const DEFAULT_SEED: f64 = 1770.0;
const DEFAULT_SPEED: f64 = 100.0;
const DEFAULT_GLOW: f64 = 45.0;
/// The moment drawn when a link names none; the page's thumbnails use it too.
const DEFAULT_MOMENT_MS: f64 = 6000.0;
const MAX_MOMENT_MS: f64 = 36_000_000.0;

/// A composition, in the engine's units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub mode: u32,
    pub seed: u32,
    pub intensity: f32,
    pub hue: f32,
    pub pointer: [f32; 2],
    /// Clock rate: 1.0 is normal speed.
    pub speed: f64,
    /// Strength of the bloom, `0.0..=1.0`.
    pub glow: f32,
    pub moment_ms: f64,
}

impl Link {
    /// Read a whole link, only its query, or just the name of a scene.
    ///
    /// As on the page, a number that is missing or malformed takes its default
    /// and one out of range is clamped. An unknown scene is an error, because
    /// here it is most likely a typing mistake.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let query = text.split_once('?').map_or(text, |(_, query)| query);
        let query = query.split_once('#').map_or(query, |(query, _)| query);
        let find = |key: &str| {
            query
                .split('&')
                .filter_map(|pair| pair.split_once('='))
                .find_map(|(name, value)| (name == key).then_some(value))
        };
        let number = |key: &str, min: f64, max: f64, fallback: f64| {
            find(key)
                .and_then(|value| value.trim().parse::<f64>().ok())
                .filter(|value| value.is_finite())
                .map_or(fallback, |value| value.clamp(min, max))
        };
        // The page rounds halves up; `f64::round` would send -0.5 to -1.
        let whole = |key, min, max, fallback| (number(key, min, max, fallback) + 0.5).floor();
        let pointer = |key| (number(key, -2.0, 2.0, 0.0) * 1000.0 + 0.5).floor() / 1000.0;

        let scene = match find("mode") {
            Some(name) => name,
            None if query.contains('=') || query.is_empty() => "singularity",
            None => query,
        }
        .to_lowercase();
        let mode = SCENES
            .iter()
            .position(|name| *name == scene)
            .ok_or_else(|| {
                format!(
                    "there is no scene called \"{scene}\". Try one of: {}.",
                    SCENES.join(", ")
                )
            })?;

        Ok(Self {
            mode: mode as u32,
            seed: whole("seed", 0.0, f64::from(u32::MAX), DEFAULT_SEED) as u32,
            intensity: (whole("intensity", 15.0, 135.0, DEFAULT_INTENSITY) / 100.0) as f32,
            hue: (whole("hue", 0.0, 360.0, 0.0) / 360.0) as f32,
            pointer: [pointer("x") as f32, pointer("y") as f32],
            speed: whole("speed", 0.0, 300.0, DEFAULT_SPEED) / 100.0,
            glow: (whole("glow", 0.0, 100.0, DEFAULT_GLOW) / 100.0) as f32,
            moment_ms: whole("t", 0.0, MAX_MOMENT_MS, DEFAULT_MOMENT_MS),
        })
    }

    pub fn picture(&self, (width, height): (u32, u32)) -> Picture {
        Picture {
            width,
            height,
            mode: self.mode,
            seed: self.seed,
            intensity: self.intensity,
            hue: self.hue,
            pointer: self.pointer,
            pointer_down: false,
        }
    }

    pub fn name(&self) -> String {
        format!("starforge-{}-{}", SCENES[self.mode as usize], self.seed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = include_str!("../../web/src/instrument-state.ts");

    #[test]
    fn scenes_match_the_page_in_name_and_order() {
        let start = PAGE.find("export const MODES = [").unwrap();
        let list = &PAGE[start..start + PAGE[start..].find(']').unwrap()];
        let names: Vec<String> = list
            .split('"')
            .skip(1)
            .step_by(2)
            .map(str::to_lowercase)
            .collect();
        assert_eq!(names, SCENES);
    }

    #[test]
    fn defaults_match_the_page() {
        let start = PAGE.find("export const DEFAULT_STATE").unwrap();
        let block = &PAGE[start..start + PAGE[start..].find("};").unwrap()];
        for (key, value) in [
            ("intensity", DEFAULT_INTENSITY),
            ("seed", DEFAULT_SEED),
            ("speed", DEFAULT_SPEED),
            ("hue", 0.0),
            ("glow", DEFAULT_GLOW),
        ] {
            assert!(block.contains(&format!("{key}: {value},")), "{key}");
        }
    }

    #[test]
    fn a_full_link_a_query_and_a_name_all_work() {
        let full = Link::parse(
            "https://example.com/app/?mode=titan&intensity=94&seed=12&hue=180&glow=0&t=2500&x=0.25&y=-0.5#top",
        )
        .unwrap();
        assert_eq!(
            full,
            Link {
                mode: 17,
                seed: 12,
                intensity: 0.94,
                hue: 0.5,
                pointer: [0.25, -0.5],
                speed: 1.0,
                glow: 0.0,
                moment_ms: 2500.0,
            }
        );
        assert_eq!(Link::parse("mode=Titan&seed=12").unwrap().seed, 12);
        assert_eq!(Link::parse("Titan").unwrap().mode, 17);
        // A link with no scene opens where the page does.
        assert_eq!(Link::parse("?seed=5").unwrap().mode, 13);
    }

    #[test]
    fn numbers_clamp_round_and_fall_back_as_the_page_does() {
        let link =
            Link::parse("mode=aurora&intensity=999&seed=-3&hue=nope&speed=&glow=12.5").unwrap();
        assert_eq!(link.intensity, 1.35);
        assert_eq!(link.seed, 0);
        assert_eq!(link.hue, 0.0);
        assert_eq!(link.speed, 1.0);
        assert_eq!(link.glow, 0.13);
        assert_eq!(
            Link::parse("mode=aurora&seed=4294967295").unwrap().seed,
            u32::MAX
        );
        assert_eq!(Link::parse("mode=aurora&x=inf").unwrap().pointer[0], 0.0);
    }

    #[test]
    fn a_misspelt_scene_is_named_in_the_error() {
        let error = Link::parse("titann").unwrap_err();
        assert!(error.contains("titann") && error.contains("singularity"));
    }
}
