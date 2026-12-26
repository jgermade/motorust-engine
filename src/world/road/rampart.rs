//! The top of an ancient fortified wall (see [`BridgeStyle::Rampart`]): its
//! deck of stone slabs, the battlements along both sides of it, and its body
//! of masonry down to the ground, the crest of a ridge (which the terrain
//! brings up under it: see [`DEPTH`]).
//!
//! [`BridgeStyle::Rampart`]: crate::world::scenery::BridgeStyle::Rampart

use bevy::prelude::*;

use super::dirt::{Sheet, ramp_look};
use crate::geometry::{fbm, random01, smoothstep};
use crate::track::{SURFACE_Y, Track};
use crate::world::quads::MeshBuilder;
use crate::world::terrain::Terrain;
use crate::world::textures::{MASONRY, SLABS};

/// How far under the deck the ground of its ridge lies (m), how much more or
/// less from place to place (m), and over how long the wall comes up out of
/// the ground at its ends (m).
pub const DEPTH: f32 = 6.5;
pub const DEPTH_VARIES: f32 = 2.0;
pub const RISES_OVER: f32 = 45.0;

/// In how many strips across the slabs are laid, to follow the deck where
/// it banks.
const STRIPS: usize = 12;
/// The parapet (m): how thick, and how high over the deck, over the bikes'
/// handlebars.
pub const THICK: f32 = 0.55;
pub const PARAPET: f32 = 1.25;
/// The merlons on it: how high over the deck they stand (m), the share of
/// each piece of the centre line one takes (a gap in the rest), and how many
/// of them are gone.
const MERLON: f32 = 2.7;
const MERLON_SHARE: f32 = 0.68;
const GONE: f32 = 0.05;
/// Their capstones: how far they jut out, how thick they are and how high
/// their ridge is over that (m).
const CAP_OUT: f32 = 0.07;
const CAP_THICK: f32 = 0.09;
const CAP_RIDGE: f32 = 0.14;
/// The loophole in each: its width, its height and how high over the deck
/// its middle is (m).
const LOOPHOLE: Vec2 = Vec2::new(0.17, 0.42);
const LOOPHOLE_UP: f32 = 1.85;
/// The course of stone that juts out at the deck's level: how far it does,
/// and from where to where under the deck it goes (m).
const LEDGE_OUT: f32 = 0.13;
const LEDGE: (f32, f32) = (0.1, 0.38);
/// How much further out the body stands for each metre down, and how far
/// into the ground it goes (m).
const BATTER: f32 = 0.09;
const FOOTING: f32 = 1.6;
/// The pillar at each end of the parapet (m): how long, how high, and how
/// much wider than it either side.
const PILLAR: (f32, f32, f32) = (1.3, 3.1, 0.14);

/// The colours laid over the slabs: the lip of a ramp, and the moss by the
/// parapets.
const LIP: Vec3 = Vec3::new(2.5, 2.6, 2.7);
const MOSS: Vec3 = Vec3::new(0.62, 0.78, 0.42);

/// The deck of the wall along the points `indices` of the lap, from parapet
/// to parapet: its slabs worn paler along the middle, mossy at the sides,
/// darker up a ramp and paler down it, with a course of pale stone along its
/// lip, so that a jump is seen coming.
pub fn deck(track: &Track, indices: &[usize]) -> Mesh {
    let mut sheet = Sheet::new(STRIPS + 1);
    let wall = track.wall();
    for (row, &index) in indices.iter().enumerate() {
        let (ramp, lip) = ramp_look(track, index);
        for k in 0..=STRIPS {
            let lateral = wall * (2.0 * k as f32 / STRIPS as f32 - 1.0);
            let point = track.surface_point(index, lateral);
            let ground = Vec2::new(point.x, point.z);
            sheet.positions.push(point + Vec3::Y * SURFACE_Y);
            sheet.uvs.push([
                lateral / SLABS.x + 0.5,
                row as f32 * track.step_length() / SLABS.y,
            ]);
            let out = lateral.abs() / wall;
            let mottled = 0.84 + 0.32 * fbm(ground / 6.0, 3);
            let trodden = 0.1 * (1.0 - smoothstep(0.2, 0.75, out));
            let shade =
                (mottled + trodden + 1.15 * ramp - 0.16 * smoothstep(0.8, 1.0, out)).max(0.2);
            let moss = 0.7
                * smoothstep(0.6, 1.0, out)
                * smoothstep(0.45, 0.7, fbm(ground / 3.5 + 40.0, 3));
            let stone = Vec3::splat(shade).lerp(MOSS * shade, moss).lerp(LIP, lip);
            sheet.colors.push([stone.x, stone.y, stone.z, 1.0]);
        }
        if row + 1 < indices.len() {
            sheet.joined.push(row);
        }
    }
    sheet.build()
}

/// The masonry of the wall along the points `indices` of the lap: its
/// parapets with their merlons, and its body down into the ground.
pub fn masonry(track: &Track, terrain: &Terrain, indices: &[usize]) -> Mesh {
    let mut mesh = MeshBuilder::default();
    for side in [1.0, -1.0] {
        let faces = Faces {
            track,
            terrain,
            side,
        };
        for (row, pair) in indices.windows(2).enumerate() {
            let along = [row, row + 1].map(|row| row as f32 * track.step_length());
            faces.stretch(&mut mesh, [pair[0], pair[1]], along);
        }
        if let [first, second, .., before, last] = *indices {
            faces.end(&mut mesh, first, second);
            faces.end(&mut mesh, last, before);
        }
    }
    mesh.build()
}

/// One side of the wall, as it is built.
struct Faces<'a> {
    track: &'a Track,
    terrain: &'a Terrain,
    side: f32,
}

/// The two ends of a stretch of the wall: a point of it `out` metres from
/// the middle of the road and `up` metres over the deck at the parapet.
type Ends = [(Vec3, f32); 2];

impl Faces<'_> {
    /// How high the deck is by the parapet at point `index`.
    fn deck(&self, index: usize) -> f32 {
        let wall = self.track.wall();
        self.track.surface_point(index, self.side * wall).y + SURFACE_Y
    }

    fn at(&self, index: usize, out: f32, up: f32) -> Vec3 {
        let ground = self.track.offset_point(index, self.side * out);
        Vec3::new(ground.x, self.deck(index) + up, ground.y)
    }

    /// Away from the road at point `index`.
    fn out(&self, index: usize) -> Vec3 {
        let way = self.at(index, 1.0, 0.0) - self.at(index, 0.0, 0.0);
        way.normalize_or_zero()
    }

    /// The stone at a point, `up` metres over the deck, in tones that change
    /// slowly along the wall, its foot grimy and, `mossy` (0 to 1), green.
    fn tint(&self, p: Vec3, grime: f32, mossy: f32) -> Color {
        let ground = Vec2::new(p.x, p.z);
        let shade = (0.88 + 0.26 * fbm(ground * 0.05 + p.y * 0.11, 3)) * (1.0 - 0.38 * grime);
        let moss = mossy * smoothstep(0.35, 0.7, fbm(ground * 0.16 + p.y * 0.3, 3));
        let stone = Vec3::splat(shade).lerp(MOSS * shade, moss);
        Color::linear_rgb(stone.x, stone.y, stone.z)
    }

    /// A face of the wall between two of its lines, `low` and `high`, each a
    /// point at either end with how far down (m) it is on the texture;
    /// `along` the wall, and how grimy each line is.
    fn face(
        &self,
        mesh: &mut MeshBuilder,
        [low, high]: [Ends; 2],
        along: [f32; 2],
        facing: Vec3,
        [foot, top]: [(f32, f32); 2],
    ) {
        let corner = |(p, v): (Vec3, f32), u: f32, (grime, mossy): (f32, f32)| {
            let uv = Vec2::new(u / MASONRY.x, v / MASONRY.y);
            (p, uv, self.tint(p, grime, mossy))
        };
        mesh.shaded_quad(
            [
                corner(low[0], along[0], foot),
                corner(low[1], along[1], foot),
                corner(high[1], along[1], top),
                corner(high[0], along[0], top),
            ],
            facing,
        );
    }

    /// The wall between two points of the centre line, `along` it.
    fn stretch(&self, mesh: &mut MeshBuilder, ends: [usize; 2], along: [f32; 2]) {
        let (wall, outer) = (self.track.wall(), self.track.wall() + THICK);
        let out = self.out(ends[0]);
        let line = |at: [f32; 2], up: f32, v: f32| -> Ends {
            [
                (self.at(ends[0], at[0], up), v),
                (self.at(ends[1], at[1], up), v),
            ]
        };
        const CLEAN: (f32, f32) = (0.0, 0.0);
        const GRIMY: (f32, f32) = (1.0, 0.6);
        // The face on the road's side, where the bikes' wall is: the
        // parapet's or, where that closes in, that of the masonry before it.
        let inner = ends.map(|index| self.track.wall_at(index).min(wall));
        let foot = [0, 1].map(|k| {
            let deck = self.track.surface_point(ends[k], self.side * inner[k]);
            (deck + Vec3::Y * (SURFACE_Y - 0.1), PARAPET)
        });
        self.face(
            mesh,
            [foot, line(inner, 0.35, PARAPET - 0.35)],
            along,
            -out,
            [GRIMY, CLEAN],
        );
        self.face(
            mesh,
            [line(inner, 0.35, PARAPET - 0.35), line(inner, PARAPET, 0.0)],
            along,
            -out,
            [CLEAN, CLEAN],
        );
        // Its top.
        let depth = [0, 1].map(|k| outer - inner[k]);
        let top = [0, 1].map(|k| (self.at(ends[k], outer, PARAPET), -depth[k]));
        self.face(
            mesh,
            [line(inner, PARAPET, 0.0), top],
            along,
            Vec3::Y,
            [CLEAN, (0.15, 0.5)],
        );
        // The face over the slope, the ledge at the deck's level and the
        // body, leaning out down to the ground.
        let (over, under) = LEDGE;
        let ledge = [outer + LEDGE_OUT; 2];
        let outer = [outer; 2];
        self.face(
            mesh,
            [
                line(outer, -over, PARAPET + over),
                line(outer, PARAPET, 0.0),
            ],
            along,
            out,
            [(0.3, 0.3), CLEAN],
        );
        self.face(
            mesh,
            [line(ledge, -over, 0.0), line(outer, -over, LEDGE_OUT)],
            along,
            Vec3::Y,
            [CLEAN, (0.5, 0.8)],
        );
        self.face(
            mesh,
            [line(ledge, -under, under - over), line(ledge, -over, 0.0)],
            along,
            out,
            [CLEAN, CLEAN],
        );
        let ground = ends.map(|index| {
            let foot = self.at(index, outer[0] + 1.0, 0.0);
            let ground = self.terrain.height(Vec2::new(foot.x, foot.z)) - self.deck(index);
            ground.min(-under - 0.2)
        });
        let body = |up: [f32; 2]| -> Ends {
            [0, 1].map(|k| {
                let out = outer[k] + BATTER * (-under - up[k]).max(0.0);
                (self.at(ends[k], out, up[k]), PARAPET - up[k])
            })
        };
        let damp = ground.map(|up| (up + 1.8).min(-under));
        self.face(
            mesh,
            [body(damp), body([-under; 2])],
            along,
            out,
            [(0.1, 0.2), (0.55, 0.3)],
        );
        self.face(
            mesh,
            [body(ground.map(|up| up - FOOTING)), body(damp)],
            along,
            out,
            [(1.0, 1.0), (0.1, 0.2)],
        );
        // A merlon on it, unless it is gone.
        let seed = (ends[0] as u32) * 2 + u32::from(self.side > 0.0);
        if random01(seed * 7 + 3) >= GONE {
            self.merlon(mesh, ends, along, seed);
        }
    }

    /// The merlon of a stretch: a block with its capstone and its loophole.
    fn merlon(&self, mesh: &mut MeshBuilder, ends: [usize; 2], along: [f32; 2], seed: u32) {
        let wall = self.track.wall();
        let high = MERLON + 0.08 * (random01(seed * 7) - 0.5);
        // A point of it: how far along the stretch, out from its face on the
        // road's side, and up.
        let at = |t: f32, out: f32, up: f32| {
            self.at(ends[0], wall + out, up)
                .lerp(self.at(ends[1], wall + out, up), t)
        };
        let out = self.out(ends[0]);
        let ahead = (at(1.0, 0.0, 0.0) - at(0.0, 0.0, 0.0)).normalize_or_zero();
        let length = along[1] - along[0];
        let (t0, t1) = (0.0, MERLON_SHARE);
        self.block(mesh, at, [t0, t1], [0.0, THICK], [PARAPET, high], along);
        // Its capstone, with a ridge along it.
        let over = CAP_OUT / length;
        let (c0, c1) = (t0 - over, t1 + over);
        let (o0, o1) = (-CAP_OUT, THICK + CAP_OUT);
        let eaves = high + CAP_THICK;
        self.block(mesh, at, [c0, c1], [o0, o1], [high, eaves], along);
        let middle = THICK / 2.0;
        let ridge = eaves + CAP_RIDGE;
        let color = |p: Vec3| self.tint(p, 0.05, 0.5);
        for (edge, facing) in [(o0, -out), (o1, out)] {
            let corners = [
                (at(c0, edge, eaves), 0.0, 0.0),
                (at(c1, edge, eaves), 1.4, 0.0),
                (at(c1, middle, ridge), 1.4, 0.3),
                (at(c0, middle, ridge), 0.0, 0.3),
            ];
            mesh.shaded_quad(
                corners.map(|(p, u, v)| (p, Vec2::new(u, v) / MASONRY, color(p))),
                facing + Vec3::Y,
            );
        }
        for (t, facing) in [(c0, -ahead), (c1, ahead)] {
            let corners = [
                (at(t, o0, eaves), 0.0),
                (at(t, o1, eaves), 0.6),
                (at(t, middle, ridge), 0.3),
            ];
            mesh.shaded_triangle(
                corners.map(|(p, u)| (p, Vec2::new(u, 0.1) / MASONRY, color(p))),
                facing,
            );
        }
        // The dark of its loophole, on both faces.
        let half = LOOPHOLE.x / 2.0 / length;
        let (l0, l1) = (t1 / 2.0 - half, t1 / 2.0 + half);
        let (down, up) = (
            LOOPHOLE_UP - LOOPHOLE.y / 2.0,
            LOOPHOLE_UP + LOOPHOLE.y / 2.0,
        );
        for (face, facing) in [(-0.004, -out), (THICK + 0.004, out)] {
            mesh.quad(
                [(l0, down), (l1, down), (l1, up), (l0, up)]
                    .map(|(t, up)| (at(t, face, up), Vec2::splat(0.03))),
                facing,
                Color::linear_rgb(0.05, 0.045, 0.04),
            );
        }
    }

    /// A block with no bottom, of the points `at` gives: from and to `t`
    /// along, `o` out and `up`.
    fn block(
        &self,
        mesh: &mut MeshBuilder,
        at: impl Fn(f32, f32, f32) -> Vec3,
        [t0, t1]: [f32; 2],
        [o0, o1]: [f32; 2],
        [low, high]: [f32; 2],
        along: [f32; 2],
    ) {
        let middle = at((t0 + t1) / 2.0, (o0 + o1) / 2.0, (low + high) / 2.0);
        let u = |t: f32| along[0] + t * (along[1] - along[0]);
        for (from, to) in [
            ((t0, o0), (t1, o0)),
            ((t1, o0), (t1, o1)),
            ((t1, o1), (t0, o1)),
            ((t0, o1), (t0, o0)),
        ] {
            let end = |(t, o): (f32, f32)| {
                [
                    (at(t, o, low), PARAPET - low),
                    (at(t, o, high), PARAPET - high),
                ]
            };
            let (a, b) = (end(from), end(to));
            let facing = (a[0].0 + b[1].0) / 2.0 - middle;
            // Round the corner, the courses carry on.
            let turn = (to.1 - from.1).abs();
            self.face(
                mesh,
                [[a[0], b[0]], [a[1], b[1]]],
                [u(from.0), u(to.0) + turn],
                facing,
                [(0.1, 0.2), (0.0, 0.1)],
            );
        }
        let top = |t: f32| [(at(t, o0, high), 0.0), (at(t, o1, high), o1 - o0)];
        let (a, b) = (top(t0), top(t1));
        self.face(
            mesh,
            [[a[0], b[0]], [a[1], b[1]]],
            [u(t0), u(t1)],
            Vec3::Y,
            [(0.0, 0.3), (0.0, 0.3)],
        );
    }

    /// The end of the wall at point `index`, the next one being `inside` it:
    /// a pillar on each parapet, and the face of the body across the road.
    fn end(&self, mesh: &mut MeshBuilder, index: usize, inside: usize) {
        let (long, high, wider) = PILLAR;
        let wall = self.track.wall();
        let length = self
            .at(index, wall, 0.0)
            .distance(self.at(inside, wall, 0.0));
        let at = |t: f32, out: f32, up: f32| {
            self.at(index, wall + out, up)
                .lerp(self.at(inside, wall + out, up), t)
        };
        let along = [0.0, length];
        let (t0, t1) = (-0.3 / length, (long - 0.3) / length);
        // (Its foot in the ground.)
        self.block(
            mesh,
            at,
            [t0, t1],
            [-wider, THICK + wider],
            [-1.0, high],
            along,
        );
        let over = CAP_OUT / length;
        self.block(
            mesh,
            at,
            [t0 - over, t1 + over],
            [-wider - CAP_OUT, THICK + wider + CAP_OUT],
            [high, high + 2.0 * CAP_THICK],
            along,
        );
        // Half of the body's face, from the middle of the road.
        let back = (at(0.0, 0.0, 0.0) - at(1.0, 0.0, 0.0)).normalize_or_zero();
        let outer = wall + THICK;
        let down = |out: f32, under: f32| {
            let ground = self.track.offset_point(index, self.side * out);
            let deck = self.track.surface_point(index, self.side * out.min(wall)).y;
            (Vec3::new(ground.x, deck - under, ground.y), under)
        };
        self.face(
            mesh,
            [
                [down(0.0, 2.0), down(outer, 2.0)],
                [down(0.0, 0.03), down(outer, 0.03)],
            ],
            [0.0, outer],
            back,
            [(1.0, 0.8), (0.3, 0.3)],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::{Jump, Surface};
    use crate::world::structures::indices;
    use bevy::mesh::VertexAttributeValues;

    fn points(mesh: &Mesh, attribute: bevy::mesh::MeshVertexAttribute) -> Vec<Vec3> {
        match mesh.attribute(attribute) {
            Some(VertexAttributeValues::Float32x3(all)) => {
                all.iter().copied().map(Vec3::from).collect()
            }
            _ => panic!("it has them"),
        }
    }

    /// An oval with a hump on its start straight, and a rampart along the
    /// first 250 m of it.
    fn walled() -> (Track, Terrain, Vec<usize>) {
        let track = Track::new(&crate::testing::motocross_oval(&[Jump {
            along: 100.0,
            height: 1.6,
            up: 13.0,
            top: 20.0,
            down: 24.0,
            count: 1,
            every: 0.0,
            ledge: 0.0,
        }]));
        let scenery = crate::testing::ramparts(&[(10.0, 250.0)]);
        let terrain = Terrain::new(&track, &scenery);
        let indices = indices(&track, scenery.bridges[0].span, track.lap_length());
        (track, terrain, indices)
    }

    #[test]
    fn the_deck_is_the_road_from_parapet_to_parapet() {
        let (track, _, indices) = walled();
        let mesh = deck(&track, &indices);
        let laid = points(&mesh, Mesh::ATTRIBUTE_POSITION);
        assert_eq!(laid.len(), indices.len() * (STRIPS + 1));
        for (row, &index) in laid.chunks(STRIPS + 1).zip(&indices) {
            let (right, left) = (row[0], row[STRIPS]);
            let across = Vec2::new(right.x - left.x, right.z - left.z).length();
            assert!((across - 2.0 * track.wall()).abs() < 0.01, "{across}");
            // Up over the hump too: there is no mound on it.
            let road = track.surface_point(index, 0.0).y;
            assert!((row[STRIPS / 2].y - road - SURFACE_Y).abs() < 1e-3);
        }
        let normals = points(&mesh, Mesh::ATTRIBUTE_NORMAL);
        assert!(normals.iter().all(|normal| normal.y > 0.8));
    }

    #[test]
    fn it_stands_on_a_ridge_the_ground_coming_up_to_it_at_its_ends() {
        let (track, terrain, _) = walled();
        let under = |along: f32, lateral: f32| {
            let index = track.index_at(along);
            let ground = terrain.height(track.offset_point(index, lateral));
            track.surface_point(index, 0.0).y - track.jump_at(index) - ground
        };
        for side in [1.0, -1.0] {
            for along in [90.0, 130.0, 180.0] {
                let foot = under(along, side * (track.wall() + 2.0));
                let least = DEPTH - DEPTH_VARIES - 0.5;
                assert!(
                    (least..DEPTH + DEPTH_VARIES + 0.5).contains(&foot),
                    "{foot}"
                );
            }
            // On the earth, before it.
            assert!(under(4.0, side * 7.0) < 0.3, "{}", under(4.0, side * 7.0));
        }
    }

    #[test]
    fn its_battlements_stand_past_the_bikes_walls_and_go_into_the_ground() {
        let (track, terrain, indices) = walled();
        let mesh = masonry(&track, &terrain, &indices);
        let built = points(&mesh, Mesh::ATTRIBUTE_POSITION);
        let (mut tallest, mut lowest) = (0.0f32, f32::MAX);
        for &p in &built {
            let ground = Vec2::new(p.x, p.z);
            let nearest = track.nearest(ground);
            let up = p.y - track.height_beside(&nearest);
            // Nothing in the bikes' way, but for the pillars' edges and the
            // ends' faces, under the road.
            if up > 0.1 {
                let clear = track.wall() - PILLAR.2 - CAP_OUT - 0.02;
                assert!(nearest.distance > clear, "{} m out, {up}", nearest.distance);
            }
            tallest = tallest.max(up);
            lowest = lowest.min(p.y - terrain.height(ground));
        }
        // The pillars at its ends, with their capstones, over the merlons.
        let pillar = PILLAR.1 + 2.0 * CAP_THICK + SURFACE_Y;
        assert!(
            pillar > MERLON && (tallest - pillar).abs() < 0.1,
            "{tallest}"
        );
        assert!(lowest < -1.0, "{lowest}");
        // The body goes into the ground all along it.
        let terrain_under = |index: usize, side: f32| {
            let foot = track.offset_point(index, side * (track.wall() + THICK + 1.0));
            let reach = built
                .iter()
                .filter(|p| Vec2::new(p.x, p.z).distance(foot) < 2.0)
                .map(|p| p.y)
                .fold(f32::MAX, f32::min);
            reach - terrain.height(foot)
        };
        for &index in indices.iter().step_by(9) {
            for side in [1.0, -1.0] {
                let gap = terrain_under(index, side);
                assert!(gap < -0.5, "a gap of {gap} m under it at {index}");
            }
        }
    }

    #[test]
    fn a_dirt_track_raises_no_dust_on_its_slabs() {
        let (mut track, terrain, _) = walled();
        let scenery = crate::testing::ramparts(&[(10.0, 250.0)]);
        track.set_road_surface(Surface::Trail(crate::track::Dust::Earth));
        track.set_shoulders(crate::world::shoulders::track_shoulders(
            &track, &terrain, &scenery,
        ));
        let under = |along: f32| {
            let middle = track.centerline()[track.index_at(along)];
            track.surface_beside(&track.nearest(middle))
        };
        assert_eq!(under(120.0), Surface::Paved);
        assert_eq!(under(320.0), Surface::Trail(crate::track::Dust::Earth));
    }
}
