//! A stretch of the lap over the water itself (see
//! [`super::scenery::BridgeStyle::Water`]): no deck, only what floats beside
//! it to show the way: rows of buoys joined by a line of light, two broken
//! lines of light where the edges of a road would be, and, every so often, a
//! beacon with a lamp, on one side and then the other. The water has glints
//! all over it, long and thin the way the lap runs: still and dark, with
//! nothing on it going by, it looks as if one was not moving at all.

use std::f32::consts::TAU;

use bevy::prelude::*;

use super::lamps::Lamp;
use super::quads::MeshBuilder;
use super::scenery::{BridgeStyle, Scenery};
use crate::geometry::random01;
use crate::track::Track;

/// A buoy every so many points of the lap, how far past the wall (m) it
/// floats, how wide it is at the water and at its top, and how high it
/// stands (m).
const BUOY_EVERY: usize = 5;
const BUOY_OUT: f32 = 0.45;
const BUOY_WIDE: (f32, f32) = (0.55, 0.28);
const BUOY_HEIGHT: f32 = 1.15;
/// Its light: how tall over its top and how far out from its middle (m).
const BUOY_LIGHT: (f32, f32) = (0.3, 0.2);
/// The faces of its body and its rings.
const BUOY_SIDES: usize = 6;
/// The line of light from buoy to buoy: how high (m), and how thick.
const LINE_HEIGHT: f32 = 0.55;
const LINE_THICK: f32 = 0.09;
/// The broken lines on the water: how far in from the walls (m), how wide,
/// how far over the water, and how many points of the lap on and off.
const DASH_IN: f32 = 2.6;
const DASH_WIDE: f32 = 0.35;
const DASH_LIFT: f32 = 0.05;
const DASH: (usize, usize) = (3, 3);
/// A beacon every so many points, how far past the wall it floats (m), how
/// high its lamp is, how thick its mast, and how bright its lamp.
const BEACON_EVERY: usize = 24;
const BEACON_OUT: f32 = 2.4;
const BEACON_HEIGHT: f32 = 9.0;
const BEACON_MAST: f32 = 0.4;
const BEACON_LUMENS: f32 = 1_200_000.0;
/// The glints on the water: how many begin at each point of the lap, how
/// many points long they are (from, and how many more at most), how wide
/// (m), how far in from the walls the outermost are (m), how far over the
/// water, and how bright they are.
const GLINTS: u32 = 3;
const GLINT_LONG: (usize, usize) = (1, 3);
const GLINT_WIDE: (f32, f32) = (0.05, 0.15);
const GLINT_IN: f32 = 3.4;
const GLINT_LIFT: f32 = 0.04;
const GLINT_BRIGHT: (f32, f32) = (0.12, 0.6);

const HULL: Color = Color::srgb(0.13, 0.14, 0.17);
const BAND: Color = Color::srgb(0.98, 0.62, 0.08);

/// Whether road number `number` runs where the lap is over the water at its
/// point `index`: the lap itself, or a way off it beside it.
pub fn is_over_water(track: &Track, scenery: &Scenery, number: usize, index: usize) -> bool {
    let along = track.road(number).lap_along_at(index);
    let lap = track.lap_length();
    scenery
        .bridges
        .iter()
        .any(|bridge| bridge.style == BridgeStyle::Water && bridge.span.contains(along, lap))
}

/// Whether road number `number` is the water itself at its point `index`: a
/// way off the lap, until their walls part and it climbs onto a deck of its
/// own.
pub fn is_afloat(track: &Track, scenery: &Scenery, number: usize, index: usize) -> bool {
    is_over_water(track, scenery, number, index)
        && (number == 0 || track.road(number).apart_at(index) <= 0.0)
}

/// What floats along a stretch over the water.
pub struct Afloat {
    /// The buoys and the beacons.
    pub bodies: Mesh,
    /// What shines of them, white: its colour is its material's.
    pub lights: Mesh,
    /// The glints on the water, each as bright as it is.
    pub glints: Mesh,
    pub lamps: Vec<Lamp>,
}

/// The stretches, as (fractional) places in a list of `count` points, where
/// `clear` (m) says they are clear of something: to where each ends to a
/// hair.
fn stretches(count: usize, clear: impl Fn(usize) -> f32) -> Vec<(f32, f32)> {
    let clears: Vec<f32> = (0..count).map(clear).collect();
    let mut found: Vec<(f32, f32)> = Vec::new();
    for k in 1..count {
        let (from, to) = (clears[k - 1], clears[k]);
        let cross = (k - 1) as f32 + from / (from - to);
        match (from > 0.0, to > 0.0) {
            (false, false) => {}
            (false, true) => found.push((cross, k as f32)),
            (true, after) => {
                let end = if after { k as f32 } else { cross };
                match found.last_mut() {
                    Some(last) if last.1 == (k - 1) as f32 => last.1 = end,
                    _ => found.push(((k - 1) as f32, end)),
                }
            }
        }
    }
    found
}

/// What floats along the points `indices` of road number `number` of
/// `track`, its lamps in `color`. Where another road meets it, its buoys and
/// its lines go up to that one's, and none across it.
pub fn afloat(track: &Track, number: usize, indices: &[usize], color: Color) -> Afloat {
    let mut bodies = MeshBuilder::default();
    let mut lights = MeshBuilder::default();
    let mut lamps = Vec::new();
    let line = track.road(number);
    let at = |i: usize, side: f32, out: f32| {
        track.surface_point_on(number, i, side * (line.wall_at(i) + out))
    };
    let clear = |i: usize, side: f32, out: f32| {
        let here = at(i, side, out);
        let only = |_: usize| true;
        track
            .clear_of_other_roads(
                number,
                Vec2::new(here.x, here.z),
                here.y,
                only,
                |road, near| road.wall_at(near.index) + out,
            )
            .min(20.0)
    };
    // Some way on from a point of the list to the next.
    let between = |s: f32, side: f32, out: f32| {
        let k = (s as usize).min(indices.len() - 2);
        at(indices[k], side, out).lerp(at(indices[k + 1], side, out), s - k as f32)
    };
    for side in [1.0, -1.0] {
        let edges = stretches(indices.len(), |k| clear(indices[k], side, BUOY_OUT));
        for (from, to) in edges {
            // One at each end, and evenly between.
            let mut buoys = vec![from];
            let first = (from as usize / BUOY_EVERY + 1) * BUOY_EVERY;
            buoys.extend(
                (first..indices.len())
                    .step_by(BUOY_EVERY)
                    .map(|k| k as f32)
                    .take_while(|&s| s < to - 1.0),
            );
            buoys.push(to);
            for &s in &buoys {
                buoy(&mut bodies, &mut lights, between(s, side, BUOY_OUT));
            }
            for pair in buoys.windows(2) {
                let [a, b] =
                    [pair[0], pair[1]].map(|s| between(s, side, BUOY_OUT) + Vec3::Y * LINE_HEIGHT);
                lights.beam(a, b, LINE_THICK, LINE_THICK, Color::WHITE);
            }
        }
        // The broken lines on the water.
        for (k, pair) in indices.windows(2).enumerate() {
            if k % (DASH.0 + DASH.1) >= DASH.0
                || pair.iter().any(|&i| clear(i, side, -DASH_IN) < 0.0)
            {
                continue;
            }
            let edge =
                |i: usize, out: f32| at(i, side, -DASH_IN + out * DASH_WIDE) + Vec3::Y * DASH_LIFT;
            lights.quad(
                [
                    (edge(pair[0], 0.0), Vec2::ZERO),
                    (edge(pair[1], 0.0), Vec2::Y),
                    (edge(pair[1], 1.0), Vec2::ONE),
                    (edge(pair[0], 1.0), Vec2::X),
                ],
                Vec3::Y,
                Color::WHITE,
            );
        }
    }
    // The beacons, along the lap.
    let beacons = indices.iter().step_by(BEACON_EVERY).enumerate();
    for (count, &i) in beacons.filter(|_| number == 0) {
        let side = if count % 2 == 0 { 1.0 } else { -1.0 };
        // (Not where another road goes by there.)
        if clear(i, side, BEACON_OUT) < 0.0 {
            continue;
        }
        let foot = at(i, side, BEACON_OUT);
        let top = foot + Vec3::Y * BEACON_HEIGHT;
        ring(&mut bodies, foot - Vec3::Y * 0.6, (1.3, 1.1), 1.2, HULL);
        lid(&mut bodies, foot + Vec3::Y * 0.6, 1.1, BAND);
        bodies.beam(foot, top, BEACON_MAST, BEACON_MAST, HULL);
        // Its lamp on an arm in over the lap.
        let over = at(i, side, -2.0) + Vec3::Y * BEACON_HEIGHT;
        bodies.beam(top, over, 0.25, 0.25, HULL);
        lights.beam(
            top.lerp(over, 0.35) - Vec3::Y * 0.2,
            over - Vec3::Y * 0.2,
            0.4,
            0.16,
            Color::WHITE,
        );
        lamps.push(Lamp {
            at: over - Vec3::Y * 0.4,
            color: color.mix(&Color::WHITE, 0.5),
            lumens: BEACON_LUMENS,
        });
    }
    Afloat {
        bodies: bodies.build(),
        lights: lights.build(),
        glints: match number {
            0 => glints(track, indices),
            _ => MeshBuilder::default().build(),
        },
        lamps,
    }
}

/// The glints on the water along the points `indices` of the lap.
fn glints(track: &Track, indices: &[usize]) -> Mesh {
    let mut mesh = MeshBuilder::default();
    for (k, _) in indices.iter().enumerate() {
        for number in 0..GLINTS {
            let random = |what: u32| {
                random01(
                    (k as u32 * GLINTS + number)
                        .wrapping_mul(5)
                        .wrapping_add(what),
                )
            };
            let between = |(from, to): (f32, f32), at: f32| from + (to - from) * at;
            let end = k + GLINT_LONG.0 + (random(0) * GLINT_LONG.1 as f32) as usize;
            if end >= indices.len() {
                continue;
            }
            // As far across at both ends, so that it runs as the lap does,
            // and wide in its middle only.
            let across = 2.0 * random(1) - 1.0;
            let half = between(GLINT_WIDE, random(2)) / 2.0;
            let at = |j: usize, out: f32| {
                let i = indices[j];
                let lateral = across * (track.wall_at(i) - GLINT_IN) + out;
                track.surface_point(i, lateral) + Vec3::Y * GLINT_LIFT
            };
            // (Few of them bright.)
            let bright = between(GLINT_BRIGHT, random(3).powi(3));
            let color = Color::linear_rgb(bright, bright, bright);
            let (from, to) = (at(k, 0.0), at(end, 0.0));
            let (left, right) = (
                (at(k, half) + at(end, half)) / 2.0,
                (at(k, -half) + at(end, -half)) / 2.0,
            );
            mesh.quad(
                [
                    (from, Vec2::ZERO),
                    (left, Vec2::Y),
                    (to, Vec2::ONE),
                    (right, Vec2::X),
                ],
                Vec3::Y,
                color,
            );
        }
    }
    mesh.build()
}

/// A buoy floating at `foot`: a body narrowing upwards, banded, and a light
/// on it.
fn buoy(bodies: &mut MeshBuilder, lights: &mut MeshBuilder, foot: Vec3) {
    let (wide, narrow) = BUOY_WIDE;
    let banded = 0.35 * BUOY_HEIGHT;
    let middle = wide + (narrow - wide) * 0.35;
    ring(bodies, foot - Vec3::Y * 0.5, (wide, wide), 0.5, HULL);
    ring(bodies, foot, (wide, middle), banded, BAND);
    ring(
        bodies,
        foot + Vec3::Y * banded,
        (middle, narrow),
        BUOY_HEIGHT - banded,
        HULL,
    );
    let top = foot + Vec3::Y * BUOY_HEIGHT;
    lid(bodies, top, narrow, HULL);
    let (tall, out) = BUOY_LIGHT;
    ring(lights, top, (out, out), tall, Color::WHITE);
    lid(lights, top + Vec3::Y * tall, out, Color::WHITE);
}

/// The corners of a ring `radius` metres out round `middle`.
fn corners(middle: Vec3, radius: f32) -> [Vec3; BUOY_SIDES] {
    std::array::from_fn(|k| {
        let angle = k as f32 / BUOY_SIDES as f32 * TAU;
        middle + radius * Vec3::new(angle.cos(), 0.0, angle.sin())
    })
}

/// The side of a body standing on `foot`, `radii.0` out at its foot and
/// `radii.1` at its top, `height` m up.
fn ring(mesh: &mut MeshBuilder, foot: Vec3, radii: (f32, f32), height: f32, color: Color) {
    let low = corners(foot, radii.0);
    let high = corners(foot + Vec3::Y * height, radii.1);
    for k in 0..BUOY_SIDES {
        let next = (k + 1) % BUOY_SIDES;
        let out = (low[k] + low[next]) / 2.0 - foot;
        mesh.quad(
            [
                (low[k], Vec2::ZERO),
                (low[next], Vec2::X),
                (high[next], Vec2::ONE),
                (high[k], Vec2::Y),
            ],
            out,
            color,
        );
    }
}

/// The top of a body, `radius` m out round `middle`.
fn lid(mesh: &mut MeshBuilder, middle: Vec3, radius: f32, color: Color) {
    let rim = corners(middle, radius);
    for k in 0..BUOY_SIDES {
        mesh.triangle(
            [
                (middle, Vec2::ZERO),
                (rim[k], Vec2::X),
                (rim[(k + 1) % BUOY_SIDES], Vec2::Y),
            ],
            Vec3::Y,
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_buoys_ends_where_another_road_begins() {
        // Clear for two points and a half, then not until half a point on.
        let clear = [3.0, 2.0, 1.0, -1.0, -1.0, 1.0, 4.0];
        assert_eq!(stretches(7, |k| clear[k]), [(0.0, 2.5), (4.5, 6.0)]);
        assert_eq!(stretches(4, |_| 1.0), [(0.0, 3.0)]);
        assert!(stretches(4, |_| -1.0).is_empty());
    }

    #[test]
    fn what_floats_by_a_stretch_over_the_water_leaves_it_clear() {
        let circuit = crate::testing::demo_circuit();
        let track = Track::new(&circuit.layout);
        let indices: Vec<usize> = (100..260).collect();
        let afloat = afloat(&track, 0, &indices, Color::WHITE);
        assert_eq!(afloat.lamps.len(), indices.len().div_ceil(BEACON_EVERY));
        for (mesh, name) in [
            (&afloat.bodies, "bodies"),
            (&afloat.lights, "lights"),
            (&afloat.glints, "glints"),
        ] {
            let points = mesh
                .attribute(Mesh::ATTRIBUTE_POSITION)
                .and_then(|points| points.as_float3())
                .unwrap();
            assert!(!points.is_empty());
            for &[x, y, z] in points {
                let nearest = track.nearest(Vec2::new(x, z));
                let over = y - track.height_beside(&nearest);
                // Within the walls, only lines on the water and the arms of
                // the beacons, high over the bikes.
                assert!(
                    nearest.distance > track.wall_at(nearest.index) - 0.3
                        || !(0.1..=6.0).contains(&over),
                    "{name}: {over} m over the water, {} m from its middle",
                    nearest.distance
                );
            }
        }
    }
}
