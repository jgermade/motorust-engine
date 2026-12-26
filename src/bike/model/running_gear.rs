//! A motocross bike's running gear, made in code: its wire-spoked wheels,
//! brakes, chain and the inner tubes of its fork; and how its fork and its
//! swingarm move with the suspension.
//!
//! Meshy makes these badly (spokes and knobs loose in the chassis, discs in
//! shards, the chain in bits), so the importer leaves them out of the model
//! and takes the swingarm and the fork's legs apart from the rest (the
//! game's `tools/motocross_gear.py`). What is made here is the same for all
//! of them, to the measures of a real one (a 21-inch front wheel, a 19-inch
//! rear one), and painted by its corners' colours, so that each wheel is a
//! single mesh of a single material.
//!
//! Its suspension travels some 30 cm, twice a road bike's, so it has to be
//! seen to work as one does: the front axle goes up and down along the
//! fork's line, its legs with it, sliding over the outer tubes; the rear one
//! round the swingarm's pivot, the chain with it.

use std::f32::consts::TAU;

use bevy::{
    asset::RenderAssetUsages,
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
};

use super::{Geometry, tyre};

/// Half the width of the tyres (m): about 90 mm in front and 120 behind,
/// their knobs standing out.
pub const TYRES: (f32, f32) = (0.052, 0.064);
/// Half the width of the rims (m), front and rear.
const RIMS: (f32, f32) = (0.026, 0.034);
/// How many segments round a rim has, and how many spokes.
const SEGMENTS: usize = 48;
const SPOKES: usize = 36;
const SPOKE_RADIUS: f32 = 0.0024;
/// How far round the wheel a spoke goes from the hub to the rim (rad): they
/// leave it to one side and the other, crossing.
const CROSSED: f32 = 1.05;
/// The hub: half its width and its flanges' radius (m).
const HUB: (f32, f32) = (0.034, 0.046);
/// The discs: how far from the middle (m, the front's on the left and the
/// rear's on the right, as on every motocross bike), and their inner and
/// outer radii.
const FRONT_DISC: (f32, f32, f32) = (-0.05, 0.1, 0.135);
const REAR_DISC: (f32, f32, f32) = (0.062, 0.088, 0.12);
/// The rear sprocket and the chain round it, on the left (m).
const SPROCKET: (f32, f32, f32) = (-0.066, 0.09, 0.113);
const TEETH: usize = 48;
const CHAIN_RADIUS: f32 = 0.117;
/// The one it is driven by: how far ahead of the swingarm's pivot, and its
/// radius (m).
const DRIVE_AHEAD: f32 = 0.085;
const DRIVE_RADIUS: f32 = 0.034;
/// A link of the chain: how long, half its width and half its height (m).
const LINK: (f32, f32, f32) = (0.028, 0.0065, 0.0058);
/// The fork's inner tubes: their radius (m), and how far under and over
/// where the outer ones begin they go at rest. Compressed, they go up into
/// them; stretched, they show.
const INNER_TUBE: (f32, f32, f32) = (0.021, 0.2, 0.2);

/// Colours (sRGB).
const STEEL: [f32; 3] = [0.62, 0.63, 0.65];
const DISC: [f32; 3] = [0.5, 0.5, 0.51];
const SPOKE: [f32; 3] = [0.72, 0.73, 0.74];
const CALIPER: [f32; 3] = [0.14, 0.14, 0.15];
const LINKS: [[f32; 3]; 2] = [[0.34, 0.31, 0.26], [0.16, 0.15, 0.14]];

/// The measures of a bike's running gear, as the importer finds them, and
/// the colours of what is made for it.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunningGear {
    /// Where the swingarm turns.
    pub pivot: Vec3,
    /// How far back the fork leans (degrees).
    pub rake: f32,
    pub tubes: Tubes,
    /// The rims' colour, and that of the hubs and the sprocket (sRGB).
    pub rim: [f32; 3],
    pub hub: [f32; 3],
}

/// The fork's outer tubes: how far to each side, how far behind the line
/// through the axle, and how far up along it they begin (m).
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tubes {
    pub x: f32,
    pub behind: f32,
    pub from: f32,
}

impl RunningGear {
    /// Up along the fork.
    pub fn fork(&self) -> Vec3 {
        let (sin, cos) = self.rake.to_radians().sin_cos();
        Vec3::new(0.0, cos, sin)
    }

    /// How far up the fork the front axle is from where it rests (m), to be
    /// `height` over the ground with the bike's `body` moved so.
    pub fn stroke(&self, geometry: &Geometry, body: &Transform, height: f32) -> f32 {
        let axle = body.transform_point(geometry.front_axle);
        (height - axle.y) / (body.rotation * self.fork()).y
    }

    /// How far round its pivot the swingarm is from where it rests (rad),
    /// for the rear axle to be `height` over the ground with the bike's
    /// `body` moved so.
    pub fn swing(&self, geometry: &Geometry, body: &Transform, height: f32) -> f32 {
        let arm = body.rotation * (geometry.rear_axle - self.pivot);
        let pivot = body.transform_point(self.pivot);
        let length = arm.yz().length();
        let up = ((height - pivot.y) / length).clamp(-1.0, 1.0);
        arm.y.atan2(arm.z) - up.asin()
    }

    /// Where the rear axle is, the swingarm turned `swing` from its rest.
    pub fn rear_axle(&self, geometry: &Geometry, swing: f32) -> Vec3 {
        self.pivot + Quat::from_rotation_x(swing) * (geometry.rear_axle - self.pivot)
    }

    /// The front wheel but its tyre, round the origin: rim, spokes, hub and
    /// disc.
    pub fn front_wheel(&self, geometry: &Geometry) -> Mesh {
        let mut solid = self.wheel(geometry.front_radius, RIMS.0);
        solid.disc(FRONT_DISC);
        solid.mesh()
    }

    /// And the rear one's, with its sprocket.
    pub fn rear_wheel(&self, geometry: &Geometry) -> Mesh {
        let mut solid = self.wheel(geometry.rear_radius, RIMS.1);
        solid.disc(REAR_DISC);
        let (x, inner, outer) = SPROCKET;
        solid.ring(
            x,
            0.003,
            |_| inner,
            |i| if i % 2 == 0 { outer } else { outer - 0.006 },
            2 * TEETH,
            self.hub,
        );
        solid.arms(x, inner, 6, 0.007, self.hub);
        solid.mesh()
    }

    fn wheel(&self, radius: f32, rim: f32) -> Solid {
        let mut solid = Solid::default();
        let bead = tyre::Compound::Knobby.shape().bead * radius;
        // The rim, but its top, under the tyre: a well between two flanges.
        solid.revolve(
            &[
                (-rim * 0.86, bead + 0.012),
                (-rim, bead + 0.012),
                (-rim, bead - 0.002),
                (-rim * 0.62, bead - 0.016),
                (0.0, bead - 0.023),
                (rim * 0.62, bead - 0.016),
                (rim, bead - 0.002),
                (rim, bead + 0.012),
                (rim * 0.86, bead + 0.012),
            ],
            SEGMENTS,
            self.rim,
        );
        let (half, flange) = HUB;
        solid.revolve(
            &[
                (half, 0.01),
                (half, flange),
                (half - 0.007, flange),
                (half - 0.012, 0.028),
                (0.012 - half, 0.028),
                (0.007 - half, flange),
                (-half, flange),
                (-half, 0.01),
            ],
            20,
            self.hub,
        );
        solid.rod(Vec3::X * -0.1, Vec3::X * 0.1, 0.011, 8, STEEL);
        for i in 0..SPOKES {
            // One to each side of the hub, by turns, and at each side one
            // to each way round.
            let side = if i % 2 == 0 { 1.0 } else { -1.0 };
            let way = if i / 2 % 2 == 0 { 1.0 } else { -1.0 };
            let angle = i as f32 / SPOKES as f32 * TAU;
            let at = |x: f32, r: f32, angle: f32| Vec3::new(x, r * angle.cos(), r * angle.sin());
            solid.rod(
                at(side * (half - 0.004), flange - 0.005, angle + way * CROSSED),
                at(side * 0.006, bead - 0.019, angle),
                SPOKE_RADIUS,
                4,
                SPOKE,
            );
        }
        solid
    }

    /// What goes with the fork's legs, in the bike's space: its inner tubes
    /// and the front caliper, behind the left leg.
    pub fn on_the_legs(&self, geometry: &Geometry) -> Mesh {
        let mut solid = Solid::default();
        let fork = self.fork();
        let behind = Vec3::new(0.0, -fork.z, fork.y);
        let (radius, under, over) = INNER_TUBE;
        for side in [-1.0, 1.0] {
            let line =
                geometry.front_axle + behind * self.tubes.behind + Vec3::X * (side * self.tubes.x);
            solid.rod(
                line + fork * (self.tubes.from - under),
                line + fork * (self.tubes.from + over),
                radius,
                12,
                STEEL,
            );
        }
        solid.block(
            geometry.front_axle + Vec3::X * FRONT_DISC.0 + fork * 0.03 + behind * 0.108,
            Quat::from_rotation_x(self.rake.to_radians()),
            Vec3::new(0.034, 0.085, 0.045),
            CALIPER,
        );
        solid.mesh()
    }

    /// What goes with the swingarm, round its pivot: the chain and the rear
    /// caliper, over the arm.
    pub fn on_the_swingarm(&self, geometry: &Geometry) -> Mesh {
        let mut solid = Solid::default();
        let axle = geometry.rear_axle - self.pivot;
        solid.chain(axle, Vec3::NEG_Z * DRIVE_AHEAD);
        let arm = -axle.normalize();
        let over = Vec3::new(0.0, -arm.z, arm.y);
        solid.block(
            axle + Vec3::X * REAR_DISC.0 + arm * 0.075 + over * 0.082,
            Quat::from_rotation_arc(Vec3::NEG_Z, (arm - over * 0.6).normalize()),
            Vec3::new(0.034, 0.045, 0.08),
            CALIPER,
        );
        solid.mesh()
    }
}

/// The material of all of it, painted by its corners' colours.
pub fn material() -> StandardMaterial {
    StandardMaterial {
        metallic: 0.35,
        perceptual_roughness: 0.42,
        ..default()
    }
}

/// Solids gathered in one mesh, each corner with its colour, every face
/// drawn from outside.
#[derive(Default)]
struct Solid {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl Solid {
    fn mesh(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            // Kept here too, to be made lighter (see [`super::levels`]).
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
        .with_inserted_indices(Indices::U32(self.indices))
    }

    /// A face of four corners in order round it, each with its normal: drawn
    /// from the side they point to.
    fn face(&mut self, corners: [Vec3; 4], normals: [Vec3; 4], color: [f32; 3]) {
        let first = self.positions.len() as u32;
        let across = (corners[2] - corners[0]).cross(corners[3] - corners[1]);
        let order = if across.dot(normals.iter().sum()) >= 0.0 {
            [0, 1, 2, 0, 2, 3]
        } else {
            [0, 2, 1, 0, 3, 2]
        };
        let [r, g, b] = color;
        let color = Color::srgb(r, g, b).to_linear().to_f32_array();
        for (corner, normal) in corners.into_iter().zip(normals) {
            self.positions.push(corner.to_array());
            self.normals.push(normal.normalize_or(Vec3::X).to_array());
            self.colors.push(color);
        }
        self.indices.extend(order.map(|i| first + i));
    }

    /// Turns a `profile` (across the wheel and out from the axle) round the
    /// X axis. Its outside is on its right as it goes.
    fn revolve(&mut self, profile: &[(f32, f32)], segments: usize, color: [f32; 3]) {
        let at = |(x, r): (f32, f32), angle: f32| Vec3::new(x, r * angle.cos(), r * angle.sin());
        for pair in profile.windows(2) {
            let (a, b) = (Vec2::from(pair[0]), Vec2::from(pair[1]));
            let out = (b - a).normalize_or_zero();
            let out = (out.y, -out.x);
            for i in 0..segments {
                let (from, to) = (
                    i as f32 / segments as f32 * TAU,
                    (i + 1) as f32 / segments as f32 * TAU,
                );
                self.face(
                    [
                        at(pair[0], from),
                        at(pair[1], from),
                        at(pair[1], to),
                        at(pair[0], to),
                    ],
                    [at(out, from), at(out, from), at(out, to), at(out, to)],
                    color,
                );
            }
        }
    }

    /// A round bar, open at its ends.
    fn rod(&mut self, from: Vec3, to: Vec3, radius: f32, sides: usize, color: [f32; 3]) {
        let along = (to - from).normalize();
        let (u, v) = along.any_orthonormal_pair();
        let out = |i: usize| {
            let (sin, cos) = (i as f32 / sides as f32 * TAU).sin_cos();
            u * cos + v * sin
        };
        for i in 0..sides {
            let (a, b) = (out(i), out(i + 1));
            self.face(
                [
                    from + a * radius,
                    to + a * radius,
                    to + b * radius,
                    from + b * radius,
                ],
                [a, a, b, b],
                color,
            );
        }
    }

    /// A box of `size`, its middle at `center`, turned.
    fn block(&mut self, center: Vec3, turned: Quat, size: Vec3, color: [f32; 3]) {
        for axis in 0..3 {
            for side in [-1.0, 1.0] {
                let mut normal = Vec3::ZERO;
                normal[axis] = side;
                let (mut u, mut v) = (Vec3::ZERO, Vec3::ZERO);
                u[(axis + 1) % 3] = 1.0;
                v[(axis + 2) % 3] = 1.0;
                let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                    .map(|(a, b)| center + turned * ((normal + u * a + v * b) * size / 2.0));
                self.face(corners, [turned * normal; 4], color);
            }
        }
    }

    /// A flat ring round the X axis at `x`, `half` thick to each side, its
    /// inner and outer edges as far out as they say at each corner round it.
    fn ring(
        &mut self,
        x: f32,
        half: f32,
        inner: impl Fn(usize) -> f32,
        outer: impl Fn(usize) -> f32,
        corners: usize,
        color: [f32; 3],
    ) {
        let at = |x: f32, r: f32, i: usize| {
            let (sin, cos) = (i as f32 / corners as f32 * TAU).sin_cos();
            Vec3::new(x, r * cos, r * sin)
        };
        for i in 0..corners {
            // (The last one's end is the first one's start.)
            let next = (i + 1) % corners;
            for side in [-1.0, 1.0] {
                let x = x + side * half;
                self.face(
                    [
                        at(x, inner(i), i),
                        at(x, outer(i), i),
                        at(x, outer(next), next),
                        at(x, inner(next), next),
                    ],
                    [Vec3::X * side; 4],
                    color,
                );
            }
            let edges: [(&dyn Fn(usize) -> f32, f32); 2] = [(&outer, 1.0), (&inner, -1.0)];
            for (edge, way) in edges {
                let (a, b) = (i, next);
                self.face(
                    [
                        at(x - half, edge(a), a),
                        at(x + half, edge(a), a),
                        at(x + half, edge(b), b),
                        at(x - half, edge(b), b),
                    ],
                    [a, a, b, b].map(|i| at(0.0, way, i)),
                    color,
                );
            }
        }
    }

    /// The arms that hold a ring to the hub, `count` of them, `width` wide.
    fn arms(&mut self, x: f32, inner: f32, count: usize, width: f32, color: [f32; 3]) {
        for i in 0..count {
            let turned = Quat::from_rotation_x(i as f32 / count as f32 * TAU);
            let (from, to) = (0.03, inner + 0.004);
            self.block(
                Vec3::X * x + turned * Vec3::Y * ((from + to) / 2.0),
                turned,
                Vec3::new(0.004, to - from, width * 2.0),
                color,
            );
        }
    }

    /// A brake disc: a thin ring, its edge in waves, on its arms.
    fn disc(&mut self, (x, inner, outer): (f32, f32, f32)) {
        const WAVES: f32 = 10.0;
        const CORNERS: usize = 80;
        let wave = |i: usize| 0.0035 * (i as f32 / CORNERS as f32 * TAU * WAVES).cos();
        self.ring(
            x,
            0.0018,
            |i| inner + wave(i),
            |i| outer - 0.0035 + wave(i),
            CORNERS,
            DISC,
        );
        self.arms(x, inner, 6, 0.008, CALIPER);
    }

    /// The chain, a loop round the rear sprocket (its axle at `axle`) and
    /// the one that drives it, at `drive`, link by link.
    fn chain(&mut self, axle: Vec3, drive: Vec3) {
        let (rear, front) = (axle.zy(), drive.zy());
        let ahead = front - rear;
        let heading = ahead.to_angle();
        // Where the straight runs leave each sprocket, from the line between
        // them.
        let leaves = ((CHAIN_RADIUS - DRIVE_RADIUS) / ahead.length()).acos();
        let on = |centre: Vec2, radius: f32, angle: f32| {
            centre + Vec2::from_angle(heading + angle) * radius
        };
        // The loop, and how far along it each corner is: round the rear one
        // by its back, then along to the front one and round its front.
        let mut path = Vec::new();
        const ROUND: usize = 24;
        for i in 0..=ROUND {
            let angle = leaves + (TAU - 2.0 * leaves) * i as f32 / ROUND as f32;
            path.push(on(rear, CHAIN_RADIUS, angle));
        }
        for i in 0..=ROUND / 3 {
            let angle = -leaves + 2.0 * leaves * i as f32 / (ROUND / 3) as f32;
            path.push(on(front, DRIVE_RADIUS, angle));
        }
        path.push(path[0]);
        let mut lengths = vec![0.0];
        for pair in path.windows(2) {
            lengths.push(lengths[lengths.len() - 1] + pair[0].distance(pair[1]));
        }
        let total = lengths[lengths.len() - 1];
        let point = |along: f32| {
            let i = lengths
                .partition_point(|&l| l <= along)
                .clamp(1, path.len() - 1);
            let t = (along - lengths[i - 1]) / (lengths[i] - lengths[i - 1]).max(1e-6);
            path[i - 1].lerp(path[i], t)
        };
        // An even number of links, of two kinds by turns.
        let links = ((total / LINK.0 / 2.0).round() as usize * 2).max(2);
        let step = total / links as f32;
        for i in 0..links {
            let (a, b) = (
                point(i as f32 * step),
                point(((i + 1) % links) as f32 * step),
            );
            let (a, b) = (
                Vec3::new(SPROCKET.0, a.y, a.x),
                Vec3::new(SPROCKET.0, b.y, b.x),
            );
            let wide = LINK.1 * if i % 2 == 0 { 1.0 } else { 0.7 };
            self.block(
                (a + b) / 2.0,
                Quat::from_rotation_arc(Vec3::Z, (b - a).normalize()),
                Vec3::new(2.0 * wide, 2.0 * LINK.2, a.distance(b) * 1.04),
                LINKS[i % 2],
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::mesh::VertexAttributeValues;

    const GEAR: RunningGear = RunningGear {
        pivot: Vec3::new(0.0, 0.44, 0.21),
        rake: 26.0,
        tubes: Tubes {
            x: 0.1,
            behind: 0.03,
            from: 0.34,
        },
        rim: [0.05; 3],
        hub: [0.8, 0.3, 0.0],
    };

    fn geometry() -> Geometry {
        Geometry {
            front_axle: Vec3::new(0.0, 0.35, -0.7),
            rear_axle: Vec3::new(0.0, 0.34, 0.78),
            front_radius: 0.35,
            rear_radius: 0.34,
            ..super::super::STANDARD
        }
    }

    fn points(mesh: &Mesh, attribute: bevy::mesh::MeshVertexAttribute) -> Vec<Vec3> {
        let Some(VertexAttributeValues::Float32x3(values)) = mesh.attribute(attribute) else {
            panic!("it has them");
        };
        values.iter().map(|&v| Vec3::from(v)).collect()
    }

    /// Sunk to its end, stretched in the air, nose down on the brakes: the
    /// wheels stay at the height they are told, the front one on the fork's
    /// line and the rear one at the end of its arm.
    #[test]
    fn the_axles_follow_the_fork_and_the_swingarm() {
        let geometry = geometry();
        for (heave, pitch, drop) in [
            (0.0, 0.0, 0.0),
            (-0.2, 0.0, 0.0),
            (0.1, 0.0, 0.0),
            (0.0, 0.0, 0.1),
            (-0.1, -0.13, 0.0),
            (-0.13, 0.085, 0.0),
        ] {
            let body =
                Transform::from_xyz(0.0, heave, 0.0).with_rotation(Quat::from_rotation_x(pitch));
            let front = geometry.front_axle.y - drop;
            let stroke = GEAR.stroke(&geometry, &body, front);
            let axle = body.transform_point(geometry.front_axle + GEAR.fork() * stroke);
            assert!((axle.y - front).abs() < 1e-4, "{axle} for {front}");
            let rear = geometry.rear_axle.y - drop;
            let swing = GEAR.swing(&geometry, &body, rear);
            let axle = body.transform_point(GEAR.rear_axle(&geometry, swing));
            assert!((axle.y - rear).abs() < 1e-4, "{axle} for {rear}");
            // As it sinks, the fork closes and the arm comes up.
            if heave < 0.0 && pitch == 0.0 {
                assert!(stroke > 0.2 && swing < -0.3, "{stroke} {swing}");
            }
            if drop > 0.0 {
                assert!(stroke < -0.1 && swing > 0.15, "{stroke} {swing}");
            }
        }
    }

    #[test]
    fn the_wheels_are_round_and_inside_their_tyres() {
        let geometry = geometry();
        for (mesh, radius) in [
            (GEAR.front_wheel(&geometry), geometry.front_radius),
            (GEAR.rear_wheel(&geometry), geometry.rear_radius),
        ] {
            let positions = points(&mesh, Mesh::ATTRIBUTE_POSITION);
            let normals = points(&mesh, Mesh::ATTRIBUTE_NORMAL);
            let bead = tyre::Compound::Knobby.shape().bead * radius;
            let reach = positions
                .iter()
                .map(|p| p.yz().length())
                .fold(0.0, f32::max);
            assert!((reach - bead - 0.012).abs() < 1e-4, "{reach}");
            // It is as heavy one way as the other: nothing off the axle.
            let middle = positions.iter().sum::<Vec3>() / positions.len() as f32;
            assert!(middle.yz().length() < 2e-3, "{middle}");
            assert!(normals.iter().all(|n| (n.length() - 1.0).abs() < 1e-3));
            // Light enough for eight of them on screen, twice.
            assert!(mesh.indices().expect("it has them").len() / 3 < 5000);
        }
    }

    #[test]
    fn every_face_is_drawn_from_the_side_it_looks_to() {
        let geometry = geometry();
        for mesh in [
            GEAR.front_wheel(&geometry),
            GEAR.rear_wheel(&geometry),
            GEAR.on_the_legs(&geometry),
            GEAR.on_the_swingarm(&geometry),
        ] {
            let positions = points(&mesh, Mesh::ATTRIBUTE_POSITION);
            let normals = points(&mesh, Mesh::ATTRIBUTE_NORMAL);
            let indices: Vec<usize> = mesh.indices().expect("it has them").iter().collect();
            for triangle in indices.as_chunks::<3>().0 {
                let [a, b, c] = triangle.map(|i| positions[i]);
                let normal: Vec3 = triangle.map(|i| normals[i]).iter().sum();
                assert!((b - a).cross(c - a).dot(normal) >= 0.0, "{a} {b} {c}");
            }
        }
    }

    /// The chain is a loop round both sprockets: it goes behind the rear
    /// axle and ahead of the pivot, and never into the rear sprocket.
    #[test]
    fn the_chain_goes_round_both_sprockets() {
        let geometry = geometry();
        let mesh = GEAR.on_the_swingarm(&geometry);
        let axle = geometry.rear_axle - GEAR.pivot;
        let chain: Vec<Vec3> = points(&mesh, Mesh::ATTRIBUTE_POSITION)
            .into_iter()
            .filter(|p| p.x < 0.0)
            .collect();
        let far = |way: Vec3| chain.iter().map(|p| p.dot(way)).fold(f32::MIN, f32::max);
        assert!(far(Vec3::Z) > axle.z + CHAIN_RADIUS);
        assert!(far(Vec3::NEG_Z) > DRIVE_AHEAD + DRIVE_RADIUS);
        assert!(
            chain
                .iter()
                .all(|p| (*p - axle).yz().length() > CHAIN_RADIUS - 2.0 * LINK.2)
        );
    }

    /// The fork's inner tubes go into the outer ones and down inside the
    /// legs, at rest and with the fork at either end.
    #[test]
    fn the_inner_tubes_never_leave_the_outer_ones() {
        let (_, under, over) = INNER_TUBE;
        let suspension = super::super::super::chassis::MOTOCROSS;
        assert!(over > suspension.extension / 26f32.to_radians().cos() + 0.05);
        assert!(under > 0.1);
    }

    #[test]
    fn a_far_bike_s_are_lighter_as_big_and_of_the_same_colours() {
        use crate::bike::model::levels::lighter;
        use bevy::camera::primitives::MeshAabb;
        let geometry = geometry();
        let triangles = |mesh: &Mesh| mesh.indices().map_or(0, |indices| indices.len() / 3);
        for mesh in [
            GEAR.front_wheel(&geometry),
            GEAR.rear_wheel(&geometry),
            GEAR.on_the_legs(&geometry),
            GEAR.on_the_swingarm(&geometry),
        ] {
            // Not only on the GPU: it could not be read to be made lighter.
            assert!(mesh.asset_usage.contains(RenderAssetUsages::MAIN_WORLD));
            let whole = triangles(&mesh);
            let size = |mesh: &Mesh| mesh.compute_aabb().unwrap().half_extents;
            // A chain's rods come to no fewer than a sixth of what they were.
            for (made, share) in lighter(&mesh).iter().zip([4, 5]) {
                assert!(triangles(made) <= (whole / share).max(64), "{whole}");
                assert!(made.attribute(Mesh::ATTRIBUTE_COLOR).is_some());
                let shrunk = (size(made) - size(&mesh)).abs().max_element();
                assert!(shrunk < 0.03, "{shrunk}");
            }
        }
    }
}
