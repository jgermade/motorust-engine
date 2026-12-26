//! The flagstones of a white city's street (see [`Paving::Flagstones`]):
//! cream slabs from wall to wall, chevrons of sea-green stone let into the
//! middle of them, pointing the way of the race, a course of it across every
//! so often, and a border of darker blocks along each side.
//!
//! [`Paving::Flagstones`]: super::Paving::Flagstones

use bevy::mesh::VertexAttributeValues;
use bevy::prelude::*;

use super::{CARBON, PAINT_LIFT, Road, ribbon};
use crate::geometry::random01;
use crate::track::Track;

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
/// The same under the sea: mother-of-pearl, washed blue and green.
const PEARL: [Color; 4] = [
    Color::srgb(0.6, 0.69, 0.68),
    Color::srgb(0.53, 0.63, 0.65),
    Color::srgb(0.66, 0.73, 0.71),
    Color::srgb(0.56, 0.62, 0.68),
];
/// What recharges, under the sea: dark, for its bars of light.
const DEEP: Color = Color::srgb(0.12, 0.24, 0.27);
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
/// Curled up more than this (1/m), a road is of glass but for a path as wide
/// as this share of it: half of its slabs.
const GLAZED: f32 = 0.05;
const PATH: f32 = 0.5;
/// The courses across it: every how many points.
const COURSE_EVERY: usize = 42;

/// Sets a column of slabs' texture, laid in squares as wide as they are, a
/// point of the lap so many of them long, to begin where its slabs do and
/// be repeated a whole number of times along each.
fn fit_flags(laid: &mut Mesh, point: f32, column: usize) {
    let times = (LONG as f32 * point).round().max(1.0);
    let begun = (column % 2) as f32;
    if let Some(VertexAttributeValues::Float32x2(on)) = laid.attribute_mut(Mesh::ATTRIBUTE_UV_0) {
        for at in on {
            at[1] = (at[1] / point + begun) / LONG as f32 * times;
        }
    }
}

/// How far either side of the middle the stone goes at point `index` (m):
/// the whole width, but where the road is curled up into a tube of glass,
/// where it is a path along its bottom and the glass goes on from there.
pub fn glazed_from(line: &Track, index: usize) -> f32 {
    let half = line.half_width();
    match line.roll_at(index).min(line.roll_at(index + 1)) > GLAZED {
        true => half * PATH,
        false => half,
    }
}

/// Which of `count` shades the slab `row` along and `column` across is of.
fn shade(row: usize, column: usize, count: usize) -> usize {
    (random01((row * 31 + column * 7 + 5) as u32) * count as f32) as usize % count
}

/// Lays the flagstones of `road`: `at` says of each of its points whether it
/// is paved there, and whether it fills the nitro, where its middle is black
/// under the bars of light. Under the sea (`sunken`) they are of
/// mother-of-pearl; and in a tube only as wide as [`glazed_from`] says.
pub fn lay(
    spawn: &mut impl FnMut(Mesh, StandardMaterial),
    road: Road,
    sunken: Option<&Handle<Image>>,
    at: impl Fn(usize) -> (bool, bool),
) {
    let line = road.line();
    let slabs = if sunken.is_some() { PEARL } else { CREAM };
    let (half, wall) = (line.half_width(), line.wall() + 0.3);
    let stone = || StandardMaterial {
        perceptual_roughness: 0.82,
        reflectance: 0.3,
        ..default()
    };
    let slab = 2.0 * half / ACROSS as f32;
    for column in 0..ACROSS {
        let from = -half + column as f32 * slab;
        let paved = |index: usize| match at(index) {
            (false, _) => None,
            _ if (from + 0.5 * slab).abs() > glazed_from(line, index) => None,
            (true, true) if sunken.is_some() => Some(DEEP),
            (true, true) => Some(CARBON),
            // (Each row of them begun half a slab from the one beside it.)
            (true, false) => {
                let row = (index + column % 2) / LONG;
                let course = index.is_multiple_of(COURSE_EVERY);
                Some(match course {
                    true => SEA_GREEN,
                    false => slabs[shade(row, column, slabs.len())],
                })
            }
        };
        let mut laid = ribbon(road, from, from + slab, 0.0, slab, paved);
        let flags = StandardMaterial {
            base_color_texture: sunken.cloned(),
            perceptual_roughness: if sunken.is_some() { 0.6 } else { 0.82 },
            ..stone()
        };
        if sunken.is_some() {
            fit_flags(&mut laid, line.step_length() / slab, column);
        }
        spawn(laid, flags);
    }
    for (side, (from, to)) in [(half, wall), (-wall, -half)].into_iter().enumerate() {
        let blocks = |index: usize| {
            (at(index).0 && glazed_from(line, index) >= half)
                .then(|| BORDER[shade(index, 20 + side, BORDER.len())])
        };
        spawn(ribbon(road, from, to, 0.0, 1.0, blocks), stone());
    }
    // (None under the sea: its flags are enough to tell one's speed by.)
    let strips = if sunken.is_some() { 0 } else { STRIPS };
    for strip in 0..strips {
        let across = |k: usize| half * CHEVRON * k as f32 / STRIPS as f32;
        let (inner, outer) = (across(strip), across(strip + 1));
        for (from, to) in [(inner, outer), (-outer, -inner)] {
            let chevron = |index: usize| {
                let (paved, fills) = at(index);
                (paved && !fills && (index + strip) % CHEVRON_EVERY < CHEVRON_LONG)
                    .then_some(SEA_GREEN)
            };
            spawn(ribbon(road, from, to, PAINT_LIFT, 1.0, chevron), stone());
        }
    }
}
