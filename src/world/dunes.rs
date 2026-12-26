//! A desert's dunes (see [`Dunes`]): ridges of sand across the wind, rising
//! slowly on the side it blows from and falling steeply on the other, their
//! crests sharp, bent and broken, no two alike, with smaller ones across
//! them; and the colours of its sand.

use bevy::prelude::*;
use serde::Deserialize;

use crate::geometry::{fbm, smoothstep, value_noise};

/// The dunes of a circuit's open land, up to `height` metres from their
/// hollows to their crests and about `length` metres from one crest to the
/// next, the wind blowing `toward` that way (x, z).
#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(deny_unknown_fields)]
pub struct Dunes {
    pub height: f32,
    pub length: f32,
    pub toward: Vec2,
}

/// How much of a dune is the slope the wind blows up.
const WINDWARD: f32 = 0.72;
/// How far the crests bend, in dunes, and over how many of them.
const BENT: f32 = 0.8;
const BENT_LENGTH: f32 = 2.6;
/// The smaller ones across them: how much shorter and lower, and how far
/// their wind is turned (rad).
const SMALL: (f32, f32) = (0.36, 0.2);
const SMALL_TURN: f32 = 0.65;
/// How near fresh water a desert is green (m), give or take.
const FERTILE: f32 = 26.0;
const FERTILE_VARIES: f32 = 26.0;

/// How high a dune stands `u` of the way through it, 0 to 1.
fn profile(u: f32) -> f32 {
    let through = u.rem_euclid(1.0);
    if through < WINDWARD {
        // From the hollow, ever steeper but for its last stretch.
        let up = through / WINDWARD;
        0.35 * up + 0.65 * up * up * (1.5 - 0.5 * up)
    } else {
        // Down the slip face, easing at its foot.
        let down = 1.0 - (through - WINDWARD) / (1.0 - WINDWARD);
        down.powf(1.25)
    }
}

impl Dunes {
    /// How high they stand at `point` (m).
    pub fn height(&self, point: Vec2) -> f32 {
        let wind = self.toward.normalize_or(Vec2::X);
        let row = |wind: Vec2, length: f32, seed: f32| {
            let bend = fbm(point / (BENT_LENGTH * length) + Vec2::splat(seed), 3) - 0.5;
            profile(point.dot(wind) / length + 2.0 * BENT * bend)
        };
        // Here high, there hardly any.
        let much = smoothstep(
            0.22,
            0.7,
            fbm(point / (3.3 * self.length) + Vec2::splat(31.0), 2),
        );
        let small = Vec2::from_angle(SMALL_TURN).rotate(wind);
        self.height
            * ((0.25 + 0.75 * much) * row(wind, self.length, 7.0)
                + SMALL.1 * row(small, SMALL.0 * self.length, 53.0))
            / (1.0 + SMALL.1)
    }
}

/// Whether a desert is bare sand at `point`, `water` metres from its fresh
/// water: green only near it.
pub fn barren(point: Vec2, water: f32) -> bool {
    water > FERTILE + FERTILE_VARIES * 2.0 * (fbm(point / 38.0, 2) - 0.5)
}

/// The colour of a desert's sand at `p` (x, height, z), facing `normal`, as a
/// tint over its texture (linear RGBA): golden, paler up the slopes the sun
/// is on and warmer down the others, in broad drifts; darker and damp by
/// the water.
pub fn sand_color(p: Vec3, normal: Vec3, wet: f32) -> [f32; 4] {
    let at = Vec2::new(p.x, p.z);
    let drift = fbm(at / 70.0, 3);
    let grain = value_noise(at / 6.0);
    let golden = Color::srgb(1.05, 0.92, 0.72);
    let pale = Color::srgb(1.14, 1.04, 0.87);
    let warm = Color::srgb(0.95, 0.77, 0.56);
    let slope = (1.0 - normal.y) * 2.2;
    let base = golden
        .mix(&pale, (0.9 * drift + 0.2 * (grain - 0.5)).clamp(0.0, 0.8))
        .mix(&warm, slope.clamp(0.0, 0.6));
    base.mix(&Color::srgb(0.66, 0.53, 0.38), 0.8 * wet.clamp(0.0, 1.0))
        .to_linear()
        .to_f32_array()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DUNES: Dunes = Dunes {
        height: 14.0,
        length: 120.0,
        toward: Vec2::new(1.0, 0.4),
    };

    #[test]
    fn a_dune_rises_slowly_with_the_wind_and_falls_steeply_past_its_crest() {
        assert!(profile(0.0) < 0.01 && profile(0.999) < 0.02);
        assert!((profile(WINDWARD) - 1.0).abs() < 1e-3);
        let steps = 200;
        for k in 0..steps {
            let (a, b) = (k as f32 / steps as f32, (k + 1) as f32 / steps as f32);
            if b < WINDWARD {
                assert!(profile(b) >= profile(a), "up to its crest, at {a}");
            }
            if a > WINDWARD {
                assert!(profile(b) <= profile(a), "down from it, at {a}");
            }
        }
    }

    #[test]
    fn dunes_stand_as_high_as_said_and_no_steeper_than_sand_lies() {
        let (mut highest, mut steepest) = (0.0f32, 0.0f32);
        for k in 0..40_000 {
            let point = Vec2::new((k % 200) as f32 * 5.0, (k / 200) as f32 * 5.0);
            let here = DUNES.height(point);
            assert!(here >= 0.0);
            highest = highest.max(here);
            let there = DUNES.height(point + Vec2::X * 3.5);
            steepest = steepest.max((there - here).abs() / 3.5);
        }
        assert!((10.0..=14.0).contains(&highest), "{highest}");
        assert!(steepest < 0.95, "{steepest}");
    }

    #[test]
    fn a_desert_is_green_only_by_the_water() {
        let points = (0..400).map(|k| Vec2::new(k as f32 * 17.0, k as f32 * -11.0));
        for point in points {
            assert!(!barren(point, 2.0) && barren(point, 70.0));
        }
    }
}
