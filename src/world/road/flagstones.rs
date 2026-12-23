//! The flagstones of a white city's street (see [`Paving::Flagstones`]):
//! cream slabs from wall to wall, chevrons of sea-green stone let into the
//! middle of them, pointing the way of the race, a course of it across every
//! so often, and a border of darker blocks along each side.
//!
//! [`Paving::Flagstones`]: super::Paving::Flagstones

use bevy::prelude::*;

use super::{CARBON, PAINT_LIFT, Road, ribbon};
use crate::geometry::random01;

/// The slabs: how many there are across the road, how many points of the lap
/// each is long, and their shades.
const ACROSS: usize = 8;
const LONG: usize = 2;
const CREAM: [Color; 4] = [
    Color::srgb(0.8, 0.775, 0.72),
    Color::srgb(0.755, 0.73, 0.67),
    Color::srgb(0.83, 0.81, 0.76),
    Color::srgb(0.72, 0.695, 0.64),
];
/// The border's blocks, past the road's edges.
const BORDER: [Color; 2] = [
    Color::srgb(0.5, 0.465, 0.41),
    Color::srgb(0.44, 0.41, 0.365),
];
/// The chevrons: their stone, how far across they reach, as a share of the
/// road's half width, in how many strips each side, how long each is and how
/// far from the next (points of the lap).
const SEA_GREEN: Color = Color::srgb(0.36, 0.53, 0.51);
const CHEVRON: f32 = 0.42;
const STRIPS: usize = 4;
const CHEVRON_LONG: usize = 2;
const CHEVRON_EVERY: usize = 14;
/// The courses across it: every how many points.
const COURSE_EVERY: usize = 42;

/// Which of `count` shades the slab `row` along and `column` across is of.
fn shade(row: usize, column: usize, count: usize) -> usize {
    (random01((row * 31 + column * 7 + 5) as u32) * count as f32) as usize % count
}

/// Lays the flagstones of `road`: `at` says of each of its points whether it
/// is paved there, and whether it fills the nitro, where its middle is black
/// under the bars of light.
pub fn lay(
    spawn: &mut impl FnMut(Mesh, StandardMaterial),
    road: Road,
    at: impl Fn(usize, [Vec2; 4]) -> (bool, bool),
) {
    let line = road.line();
    let (half, wall) = (line.half_width(), line.wall() + 0.3);
    let stone = || StandardMaterial {
        perceptual_roughness: 0.82,
        reflectance: 0.3,
        ..default()
    };
    let slab = 2.0 * half / ACROSS as f32;
    for column in 0..ACROSS {
        let from = -half + column as f32 * slab;
        let paved = |index: usize, corners| match at(index, corners) {
            (false, _) => None,
            (true, true) => Some(CARBON),
            // (Each row of them begun half a slab from the one beside it.)
            (true, false) => {
                let row = (index + column % 2) / LONG;
                let course = index.is_multiple_of(COURSE_EVERY);
                Some(match course {
                    true => SEA_GREEN,
                    false => CREAM[shade(row, column, CREAM.len())],
                })
            }
        };
        spawn(ribbon(road, from, from + slab, 0.0, 1.0, paved), stone());
    }
    for (side, (from, to)) in [(half, wall), (-wall, -half)].into_iter().enumerate() {
        let blocks = |index: usize, corners| {
            at(index, corners)
                .0
                .then(|| BORDER[shade(index, 20 + side, BORDER.len())])
        };
        spawn(ribbon(road, from, to, 0.0, 1.0, blocks), stone());
    }
    for strip in 0..STRIPS {
        let across = |k: usize| half * CHEVRON * k as f32 / STRIPS as f32;
        let (inner, outer) = (across(strip), across(strip + 1));
        for (from, to) in [(inner, outer), (-outer, -inner)] {
            let chevron = |index: usize, corners| {
                let (paved, fills) = at(index, corners);
                (paved && !fills && (index + strip) % CHEVRON_EVERY < CHEVRON_LONG)
                    .then_some(SEA_GREEN)
            };
            spawn(ribbon(road, from, to, PAINT_LIFT, 1.0, chevron), stone());
        }
    }
}
