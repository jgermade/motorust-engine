//! The land over a tunnel. The ground's grid comes down to the road all
//! along the lap, through its tunnels too: over one, it is drawn once more,
//! from the ground on one side of the tunnel over to that on the other, on
//! the same grid, of the same grass and rock and in the same colours, up to
//! the mouths, where it is cut off. The hill goes on over the road with no
//! seam; and where another road passes over the tunnel, up to that road and
//! under it.

use std::ops::Range;

use bevy::prelude::*;

use super::scenery::{Scenery, Soil};
use super::structures::{
    DECK_DROP, DECK_FLAT, DECK_SLOPE, TUNNEL_HEIGHT, TUNNEL_SHELL, indices, passing_over,
};
use super::terrain::{between, is_earth_realm};
use crate::geometry::{fbm, forward, smoothstep};
use crate::track::{SURFACE_Y, Track, WALL_DISTANCE};

/// How much ground there is over a tunnel's ceiling at least (m).
const COVER: f32 = 3.0;
/// How much it bulges between its two sides, at most (m).
const BULGE: f32 = 4.5;
/// How far along the tunnel (m) the ground in the middle takes the mean
/// height of its sides, so that their bumps do not go over it in ridges.
const EVENED: f32 = 18.0;
/// Where it becomes the ground beside the tunnel (m from the road's middle).
const JOINS: f32 = WALL_DISTANCE + 9.5;
/// How far past the mouths it is worked out (m), for the cells they cut and
/// the way the ground there faces.
const PAST: f32 = 10.0;

/// Which part of the ground over a tunnel is drawn.
pub(super) struct Over {
    /// Whether each point of its grid stands over the ground under it.
    raised: Vec<bool>,
    /// The tunnel's mouths: a point of each and the way out of it.
    mouths: [(Vec2, Vec2); 2],
}

impl Over {
    /// Whether the triangle of the grid whose corners are `indices` is.
    pub(super) fn drawn(&self, indices: [usize; 3]) -> bool {
        indices.iter().any(|&index| self.raised[index])
    }

    /// What of a piece of the triangle `corners` lies inside the tunnel's
    /// mouths, as triangles, corner by corner. The piece and what is left of
    /// it are given as weights of the triangle's corners.
    pub(super) fn within_mouths(&self, corners: [Vec3; 3], piece: [Vec3; 3]) -> Vec<Vec3> {
        let at = |w: Vec3| (corners[0] * w.x + corners[1] * w.y + corners[2] * w.z).xz();
        let mut left = piece.to_vec();
        for (mouth, outward) in self.mouths {
            // (Not the other end of a tunnel that comes back on itself.)
            if at(piece[0]).distance(mouth) > TUNNEL_SHELL + 3.0 * PAST {
                continue;
            }
            let out = |w: Vec3| (at(w) - mouth).dot(outward);
            let mut kept = Vec::with_capacity(left.len() + 1);
            for (k, &here) in left.iter().enumerate() {
                let next = left[(k + 1) % left.len()];
                let (a, b) = (out(here), out(next));
                if a <= 0.0 {
                    kept.push(here);
                }
                if (a <= 0.0) != (b <= 0.0) {
                    kept.push(here.lerp(next, a / (a - b)));
                }
            }
            left = kept;
        }
        (1..left.len().saturating_sub(1))
            .flat_map(|k| [left[0], left[k], left[k + 1]])
            .collect()
    }
}

/// The ground over a tunnel, on the grid's `columns` and `rows`.
pub(super) struct Roofed {
    pub columns: Range<usize>,
    pub rows: Range<usize>,
    pub heights: Vec<f32>,
    pub over: Over,
    /// The normals of the points of the whole grid beside it, as the ground
    /// goes on over the tunnel.
    pub banks: Vec<(usize, Vec3)>,
}

/// The ground over each of a circuit's tunnels, where the land goes on over
/// it, given the ground's grid: its `xs`, `zs` and heights by rows.
pub(super) fn roofed(
    track: &Track,
    scenery: &Scenery,
    grid: (&[f32], &[f32], &[f32]),
) -> Vec<Option<Roofed>> {
    // Not in a mine or a hall, whose rock is its own; nor where the ground is
    // made of blocks, a floor, a city's or the Moon's (but the Earth's, on a
    // lap that leaves it for the Moon).
    let land = matches!(
        scenery.soil,
        Soil::Rock
            | Soil::Granite
            | Soil::Karst
            | Soil::Isles
            | Soil::Dunes
            | Soil::Ice
            | Soil::Basalt
            | Soil::Checkered
    );
    let plain = scenery.excavation().is_none() && scenery.look.voxel_size().is_none();
    (scenery.tunnels.iter())
        .map(|&tunnel| {
            let indices = indices(track, tunnel, track.lap_length());
            let on_earth = |&index: &usize| is_earth_realm(track.offset_point(index, 0.0));
            let earth = indices.iter().all(on_earth);
            let land = land || (scenery.soil == Soil::Lunar && earth);
            (land && plain).then(|| roof(track, &indices, grid))
        })
        .collect()
}

fn roof(track: &Track, indices: &[usize], (xs, zs, ground): (&[f32], &[f32], &[f32])) -> Roofed {
    let step = track.step_length();
    let last = indices.len() - 1;
    let road = |k: usize| track.surface_point(indices[k], 0.0).y + SURFACE_Y;
    // The ground just past the rock of the tunnel, on either side.
    let edges: Vec<[f32; 2]> = (indices.iter().enumerate())
        .map(|(k, &index)| {
            [-1.0, 1.0].map(|side| {
                let beyond = track.offset_point(index, side * (TUNNEL_SHELL + 1.0));
                between(xs, zs, ground, beyond).max(road(k) + TUNNEL_HEIGHT + COVER)
            })
        })
        .collect();
    let top = |k: usize, t: f32, lateral: f32| {
        let inside = 1.0 - (lateral / TUNNEL_SHELL).powi(2);
        let near = (EVENED / step * inside).round() as usize;
        let around = k.saturating_sub(near)..=(k + near).min(last);
        let count = around.clone().count() as f32;
        let [right, left] = [0, 1].map(|side| {
            let mean = |k: usize| edges[k][side].lerp(edges[(k + 1).min(last)][side], t);
            around.clone().map(mean).sum::<f32>() / count
        });
        let across = (lateral / TUNNEL_SHELL + 1.0) / 2.0;
        let bulge = track.offset_point(indices[k], lateral) / 23.0;
        let bulge = BULGE * inside * (0.3 + 0.9 * fbm(bulge, 3));
        (right.lerp(left, across) + bulge).max(road(k) + TUNNEL_HEIGHT + COVER)
    };
    let mouths = [(0, -1.0), (last, 1.0)].map(|(k, way)| {
        let (at, heading) = track.pose_at(indices[k]);
        (at, forward(heading) * way)
    });
    // The part of the grid round it.
    let line = || indices.iter().map(|&index| track.centerline()[index]);
    let reach = Vec2::splat(TUNNEL_SHELL + 2.0 * PAST);
    let from = line().fold(Vec2::INFINITY, Vec2::min) - reach;
    let to = line().fold(Vec2::NEG_INFINITY, Vec2::max) + reach;
    let part = |axis: &[f32], from: f32, to: f32| {
        axis.partition_point(|&at| at < from)..axis.partition_point(|&at| at <= to)
    };
    let (columns, rows) = (part(xs, from.x, to.x), part(zs, from.y, to.y));
    let (width, depth) = (columns.len(), rows.len());
    let mut heights = Vec::with_capacity(width * depth);
    let mut raised = Vec::with_capacity(width * depth);
    // How far each point is from the middle of the road, and how far out of
    // the mouths (below nought, in the tunnel).
    let mut places = Vec::with_capacity(width * depth);
    for j in rows.clone() {
        for i in columns.clone() {
            let point = Vec2::new(xs[i], zs[j]);
            let here = ground[j * xs.len() + i];
            let near = track.nearest_among(point, indices[0], last);
            let k = (near.index + track.sample_count() - indices[0]) % track.sample_count();
            let past = |(mouth, outward): (Vec2, Vec2)| (point - mouth).dot(outward);
            let (lateral, out, k, t) = if k == 0 && near.t <= 0.0 {
                let left =
                    track.offset_point(indices[0], 1.0) - track.offset_point(indices[0], 0.0);
                ((point - mouths[0].0).dot(left), past(mouths[0]), 0, 0.0)
            } else if k + 1 == last && near.t >= 1.0 {
                let end = indices[last];
                let left = track.offset_point(end, 1.0) - track.offset_point(end, 0.0);
                ((point - mouths[1].0).dot(left), past(mouths[1]), last, 0.0)
            } else {
                (near.lateral, -1.0, k, near.t)
            };
            let away = lateral.abs();
            let height = if away < TUNNEL_SHELL && out < PAST {
                let mut over = top(k, t, lateral);
                if out > 0.0 {
                    // On as it was going.
                    let back = if k == 0 {
                        4.min(last)
                    } else {
                        last.saturating_sub(4)
                    };
                    let slope = (over - top(back, 0.0, lateral)) / (4.0 * step);
                    over += slope.clamp(-0.8, 0.8) * out;
                }
                // Up, or down, to the road that passes over it there, if any
                // does.
                let deck = passing_over(track, indices[0], last, point, road(k)).map(|above| {
                    let level = track.height_beside(&above) - DECK_DROP;
                    (level, above.distance)
                });
                if let Some((level, distance)) = deck {
                    let ends = DECK_FLAT + DECK_SLOPE;
                    over = level.lerp(over, smoothstep(DECK_FLAT, ends, distance));
                }
                let height = over
                    .lerp(here, smoothstep(JOINS, TUNNEL_SHELL, away))
                    .max(here);
                // (Never through it.)
                deck.filter(|&(_, distance)| distance < DECK_FLAT)
                    .map_or(height, |(level, _)| height.min(level.max(here)))
            } else {
                here
            };
            heights.push(height);
            raised.push(height > here + 0.01);
            places.push((away, out));
        }
    }
    let at = |i: usize, j: usize| {
        let (x, z) = (xs[columns.start + i], zs[rows.start + j]);
        Vec3::new(x, heights[j * width + i], z)
    };
    let mut banks = Vec::new();
    for j in 1..depth.saturating_sub(1) {
        for i in 1..width.saturating_sub(1) {
            let (away, out) = places[j * width + i];
            // (Before the mouths, the ground faces the way it did.)
            if raised[j * width + i] || out > 2.0 || !(JOINS..TUNNEL_SHELL + 6.0).contains(&away) {
                continue;
            }
            let along_x = at(i + 1, j) - at(i - 1, j);
            let along_z = at(i, j + 1) - at(i, j - 1);
            let index = (rows.start + j) * xs.len() + columns.start + i;
            banks.push((index, along_z.cross(along_x).normalize()));
        }
    }
    Roofed {
        columns,
        rows,
        heights,
        over: Over { raised, mouths },
        banks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_roof_is_cut_off_at_the_mouths() {
        let over = Over {
            raised: vec![true, false, false, false],
            mouths: [(Vec2::ZERO, Vec2::X), (Vec2::X * -500.0, Vec2::NEG_X)],
        };
        assert!(over.drawn([0, 1, 2]) && !over.drawn([1, 2, 3]));
        let whole = [Vec3::X, Vec3::Y, Vec3::Z];
        let area = |corners: [Vec3; 3]| -> f32 {
            over.within_mouths(corners, whole)
                .chunks(3)
                .map(|w| {
                    let [a, b, c] = [0, 1, 2].map(|k| {
                        (corners[0] * w[k].x + corners[1] * w[k].y + corners[2] * w[k].z).xz()
                    });
                    assert!([a, b, c].iter().all(|p| p.x < 1e-4));
                    (b - a).perp_dot(c - a).abs() / 2.0
                })
                .sum()
        };
        let triangle = |x: f32| {
            [
                Vec3::X * x,
                Vec3::new(x + 2.0, 0.0, 0.0),
                Vec3::new(x, 0.0, 2.0),
            ]
        };
        // Inside, whole; across the mouth, what is inside; outside, none.
        assert!((area(triangle(-5.0)) - 2.0).abs() < 1e-4);
        assert!((area(triangle(-1.0)) - 1.5).abs() < 1e-4);
        assert_eq!(area(triangle(1.0)), 0.0);
    }
}
