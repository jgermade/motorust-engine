//! Banks of earth along a motocross track (see [`WallStyle::Bank`]): thrown
//! up by the machines either side, over a rider's head, steep towards the
//! track and gentler behind, so that it runs in a trench and the earth goes
//! by close at hand.
//!
//! [`WallStyle::Bank`]: super::WallStyle::Bank

use bevy::prelude::*;

use super::Road;
use super::dirt::{Sheet, earth_color, tint};
use crate::geometry::{fbm, smoothstep};
use crate::track::Dust;
use crate::world::scenery::Side;
use crate::world::terrain::Terrain;

/// How high it stands (m), and how much of it higher or lower here and
/// there, over how long (m).
const HEIGHT: f32 = 2.6;
const VARIES: f32 = 0.2;
const VARIES_LENGTH: f32 = 14.0;
/// How far past the bikes' wall its foot is (m): where the track's own earth
/// goes under the grass, so that none shows between them.
const FOOT: f32 = 0.0;
/// It rises from nothing over this much of the track at its ends (m).
const ENDS: f32 = 10.0;
/// Across it, from its foot out (m), how much of its height it has.
const PROFILE: [(f32, f32); 11] = [
    (0.0, 0.0),
    (0.3, 0.1),
    (1.0, 0.4),
    (1.65, 0.7),
    (2.25, 0.91),
    (2.9, 1.0),
    (3.7, 0.97),
    (4.7, 0.75),
    (5.7, 0.46),
    (6.7, 0.18),
    (7.7, 0.0),
];
/// How far out from the bikes' wall a bank reaches (m).
pub const REACH: f32 = FOOT + PROFILE[PROFILE.len() - 1].0;
/// How far its feet go into the ground (m).
const SINK: f32 = 0.12;
/// How far lumps stand out of it (m), and the gullies the rain cuts down
/// its face go in.
const LUMPS: f32 = 0.35;
const GULLIES: f32 = 0.3;

/// How much of its height a bank has at each point of the centre line: 0
/// where there is none, all of it past its ends.
fn rises(there: &[bool], step: f32, lap: bool) -> Vec<f32> {
    let count = there.len();
    let reach = (ENDS / step).ceil() as usize;
    let stands = |index: usize, off: usize, ahead: bool| {
        let at = match ahead {
            true => index + off,
            false => index + count - off,
        };
        // A road that is no lap ends at its last point.
        (lap || (count..2 * count).contains(&(at + if ahead { count } else { 0 })))
            && there[at % count]
    };
    (0..count)
        .map(|index| {
            let off = (0..=reach)
                .find(|&off| !stands(index, off, true) || !stands(index, off, false))
                .unwrap_or(reach);
            smoothstep(0.0, ENDS, off as f32 * step)
        })
        .collect()
}

/// The banks along each side of `road` where `wanted` says, on `terrain`,
/// in the colour of `dust` over a texture whose mean colour is `texture`:
/// `None` if there are none.
pub(super) fn banks(
    road: Road,
    terrain: &Terrain,
    dust: Dust,
    texture: Color,
    wanted: impl Fn(usize, Side) -> bool,
) -> Option<Mesh> {
    let line = road.line();
    let count = line.sample_count();
    let mut sheet = Sheet::new(PROFILE.len());
    for side in [Side::Left, Side::Right] {
        let there: Vec<bool> = (0..count)
            .map(|index| {
                // As a railing: none where another road runs over its line.
                let foot = side.sign() * (line.wall_at(index) + FOOT);
                wanted(index, side)
                    && !road.between_other_walls(line.offset_point(index, foot), index)
            })
            .collect();
        let rises = rises(&there, line.step_length(), road.number == 0);
        for index in 0..=line.segment_count() {
            let here = index % count;
            // Only where it stands, and to its very ends.
            let next = (here + 1) % count;
            let joined = index < line.segment_count() && (there[here] || there[next]);
            let before = there[here] || there[next] || there[(here + count - 1) % count];
            if !before {
                continue;
            }
            let along = here as f32 * line.step_length();
            let uneven = 2.0 * fbm(Vec2::new(along / VARIES_LENGTH, side.sign() * 40.0), 2) - 1.0;
            let height = HEIGHT * rises[here] * (1.0 + 2.0 * VARIES * uneven);
            for (k, (out, share)) in PROFILE.into_iter().enumerate() {
                let point =
                    line.offset_point(here, side.sign() * (line.wall_at(here) + FOOT + out));
                let ground = terrain.height(point);
                // On its slopes, not along its feet nor so much on its top.
                let slope = share.min(1.0) * rises[here];
                let lumps = LUMPS * (2.0 * fbm(point / 1.9, 2) - 1.0);
                let gully = match k < 6 {
                    true => smoothstep(
                        0.55,
                        0.75,
                        fbm(Vec2::new(along / 1.7, 7.0 * side.sign()), 2),
                    ),
                    false => 0.0,
                };
                let up = height * share + slope * (lumps - GULLIES * gully * (1.0 - share));
                let sunk = SINK * (1.0 - smoothstep(0.0, 0.2, share * rises[here]));
                sheet
                    .positions
                    .push(Vec3::new(point.x, ground + up - sunk, point.y));
                // Damp at its foot, dry on its top; darker down the gullies.
                let mottled = 0.72 + 0.5 * fbm(point / 2.3, 3);
                let shade = mottled + 0.22 * share - 0.25 * gully * (1.0 - share);
                sheet
                    .colors
                    .push(tint(earth_color(dust), texture, shade.max(0.15)));
            }
            if joined {
                let row = sheet.positions.len() / PROFILE.len() - 1;
                sheet.joined.push(row);
            }
        }
    }
    (!sheet.joined.is_empty()).then(|| sheet.build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::Track;
    use bevy::mesh::VertexAttributeValues;

    #[test]
    fn a_bank_stands_past_the_bikes_wall_over_a_riders_head_and_down_to_the_ground() {
        let track = Track::new(&crate::testing::motocross_oval(&[]));
        let scenery = crate::testing::ramparts(&[]);
        let terrain = Terrain::new(&track, &scenery);
        let road = Road {
            track: &track,
            number: 0,
        };
        let lap = track.lap_length();
        let span = crate::world::scenery::span(40.0, 160.0);
        let wanted = |index: usize, side: Side| {
            side == Side::Left && span.contains(index as f32 * track.step_length(), lap)
        };
        let mesh = banks(road, &terrain, Dust::Earth, Color::WHITE, wanted).expect("a bank");
        let Some(VertexAttributeValues::Float32x3(points)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("it has points")
        };
        let mut tallest = 0.0f32;
        for row in points.chunks(PROFILE.len()) {
            let up = |k: usize| {
                let [x, y, z] = row[k];
                let nearest = track.nearest(Vec2::new(x, z));
                assert!(nearest.lateral > track.wall() - 0.05, "in the bikes' way");
                assert!(nearest.distance < track.wall() + REACH + 0.2);
                y - terrain.height(Vec2::new(x, z))
            };
            assert!(up(0) < 0.0 && up(PROFILE.len() - 1) < 0.0, "off the ground");
            let along = track.along(&track.nearest(Vec2::new(row[5][0], row[5][2])));
            let top = up(5);
            tallest = tallest.max(top);
            if (55.0..145.0).contains(&along) {
                assert!(top > 1.7, "only {top} m high at {along}");
            }
            if !(43.0..157.0).contains(&along) {
                assert!(top < 1.0, "{top} m high at its end, at {along}");
            }
        }
        assert!(tallest > 2.4 && tallest < 3.9, "{tallest}");
        // None where none is wanted.
        assert!(banks(road, &terrain, Dust::Earth, Color::WHITE, |_, _| false).is_none());
    }

    #[test]
    fn a_bank_rises_from_nothing_at_its_ends_and_goes_on_over_the_line() {
        let all = rises(&[true; 40], 1.0, true);
        assert!(all.iter().all(|&rise| rise == 1.0));
        // A road that is no lap has its ends too.
        let road = rises(&[true; 40], 1.0, false);
        assert!(road[0] < 0.1 && road[20] == 1.0 && road[39] < 0.1);
        // From 30, over the line, to 10.
        let there: Vec<bool> = (0..60).map(|k| !(10..30).contains(&k)).collect();
        let over = rises(&there, 1.0, true);
        assert_eq!((over[0], over[20]), (1.0, 0.0));
        assert!(over[30] < 0.2 && over[9] < 0.2);
    }
}
