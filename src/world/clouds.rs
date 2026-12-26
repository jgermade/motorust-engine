//! Clouds from close by: the sea of them ([`Water::Clouds`]) under a circuit
//! high in the sky, and the storms its road goes into ([`Storm`]): the body
//! of a thundercloud round the road, dark inside, its rain and its lightning.
//!
//! Both are drawn by their own shader (`clouds.wgsl`), lit by the sun of the
//! circuit's sky. The sea goes with each camera: its mesh is finer near it,
//! and the shader heaps it up where it stands, so that its puffs hide one
//! another and what comes up through them, as real ones do.
//!
//! [`Water::Clouds`]: super::scenery::Water::Clouds

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

use super::petals;
use super::quads::MeshBuilder;
use super::scenery::{PetalArea, PetalKind, Petals, Scenery, SkyStyle, Storm};
use super::sky::Palette;
use super::structures::indices;
use super::terrain::{SEA_LEVEL, Terrain};
use super::{Assets3d, WorldRoot};
use crate::circuits::{Circuits, CurrentCircuit};
use crate::geometry::{fbm, random01, smoothstep};
use crate::track::Track;

/// The sea: how much over [`SEA_LEVEL`] its highest puffs reach, how deep
/// the hollows between them (m), and how fast it drifts (m/s).
const SEA_TOP: f32 = 0.5;
const SEA_DEEP: f32 = 17.0;
const SEA_DRIFT: f32 = 2.2;
/// The banks on its horizon: how far past the lap they begin to rise, and
/// over how many metres.
const BANKS_FROM: f32 = 350.0;
const BANKS_OVER: f32 = 1500.0;
/// Its mesh: squares round the camera, one round another, each of squares
/// twice as wide as the one inside it. How wide the first one's are (m), how
/// many of them there are from the middle to an edge, and how many levels.
const SEA_CELL: f32 = 1.0;
const SEA_HALF: i32 = 48;
const SEA_LEVELS: u32 = 8;

/// How many bikes at once part the sea of clouds, and by how many points of
/// the way each came the shader is told of it (see [`Partings`]).
pub const PARTINGS: usize = 8;
pub const PARTING_POINTS: usize = 16;

/// A storm's body: how far from the road's middle its inside is (m), and how
/// much it comes and goes; every how many metres along the road it is shaped,
/// and with how many sides.
const INSIDE: (f32, f32) = (47.0, 11.0);
const STATION: f32 = 11.0;
const SIDES: usize = 36;
/// The puffs it is heaped up of outside: how big (m, from its middle to its
/// edge, the least and the most), how far its inside is from their edges at
/// least (less round its mouths), how many there are round the road and every
/// how many metres along it; round its mouths, smaller ones.
const PUFF: (f32, f32) = (24.0, 42.0);
const PUFF_CLEAR: f32 = 15.0;
const MOUTH_CLEAR: f32 = 4.0;
const PUFFS_ROUND: usize = 9;
const PUFFS_EVERY: f32 = 30.0;
const MOUTH_PUFF: (f32, f32) = (13.0, 21.0);
/// The tower over its middle, how high it stands over the road (m) and how
/// far it spreads at its top, as an anvil; and how flat what is there is.
const TOWER: f32 = 250.0;
const ANVIL: f32 = 150.0;
const ANVIL_FLAT: f32 = 0.42;
/// How many facets a puff has round it, and from top to bottom; and how
/// lumpy it is, for each metre of its size.
const PUFF_FACETS: (usize, usize) = (15, 9);
const LUMPY: f32 = 0.4;
/// How big what of it hides all behind it is, and how far the mist round that
/// reaches, for each metre of its size.
const CORE: f32 = 0.74;
const MIST: f32 = 1.5;
/// The veils of mist across its mouths: how far in each is (m), and how
/// wide, from its middle to its edge.
const VEILS: [f32; 3] = [6.0, 24.0, 44.0];
const VEIL: f32 = 58.0;
/// Over how many metres from its ends it grows from its mouth.
const MOUTH: f32 = 70.0;

/// Inside a storm: over how many metres from its ends it closes in, where its
/// haze begins and ends (m from the camera), and its colour.
const CLOSING: f32 = 110.0;
const STORM_FOG: (f32, f32) = (10.0, 240.0);
const STORM_HAZE: Color = Color::srgb(0.17, 0.19, 0.25);
const FLASH_HAZE: Color = Color::srgb(0.62, 0.68, 0.86);
/// How far from the road's middle the rain falls (m).
const RAIN_REACH: f32 = 26.0;

/// Lightning: a bolt every so many metres, how long each chance of striking
/// is (s), how likely each bolt is to in one, how far it is seen from (m),
/// and how far from the road's middle it comes down (m).
const BOLT_EVERY: f32 = 55.0;
const BOLT_TURN: f32 = 1.1;
const BOLT_CHANCE: f32 = 0.11;
const BOLT_SEEN: f32 = 420.0;
const BOLT_OUT: (f32, f32) = (22.0, 33.0);

/// Where bikes have gone over the sea and parted its clouds (see
/// `crate::bike::wake`), and they have not closed yet.
#[derive(ShaderType, Clone, Copy, PartialEq, Debug)]
pub struct Partings {
    /// Of each bike's: xy: the middle of it (m); z: how far from there it
    /// reaches (m); w: how many points it has (none: there is none).
    pub round: [Vec4; PARTINGS],
    /// Its points, from the bike back, each bike's after the other's: xy:
    /// where (m); z: how far the clouds are parted to either side (m); w: how
    /// deep (m).
    pub points: [Vec4; PARTINGS * PARTING_POINTS],
}

impl Default for Partings {
    fn default() -> Self {
        Self {
            round: [Vec4::ZERO; PARTINGS],
            points: [Vec4::ZERO; PARTINGS * PARTING_POINTS],
        }
    }
}

/// How clouds look (see `clouds.wgsl`, `Clouds`).
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct CloudMaterial {
    #[uniform(0)]
    pub lit: Vec4,
    #[uniform(0)]
    pub shade: Vec4,
    /// xyz: towards the sun; w: how much lightning lights them.
    #[uniform(0)]
    pub sun: Vec4,
    #[uniform(0)]
    pub sea: Vec4,
    #[uniform(0)]
    pub lap: Vec4,
    /// Of a sea: where bikes have parted it.
    #[uniform(0)]
    pub partings: Partings,
    /// Whether what is behind it shows through.
    pub sheer: bool,
}

/// What of a storm's a material is for: its inside, the puffs outside, the
/// mist round each of them, or the veils across its mouths.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    Inside,
    Puffs,
    Mist,
    Veils,
}

impl CloudMaterial {
    /// The sea's, under `sky`, round `track`.
    pub fn sea(sky: SkyStyle, track: &Track) -> Self {
        let palette = Palette::of(sky);
        let (lit, shade) = palette.close_clouds();
        let (middle, reach) = round(track);
        let from = reach + BANKS_FROM;
        Self {
            lit: lit.extend(1.0),
            shade: shade.extend(1.0),
            sun: palette.sun_direction().extend(0.0),
            sea: Vec4::new(SEA_LEVEL + SEA_TOP, SEA_DEEP, from, from + BANKS_OVER),
            lap: Vec4::new(middle.x, middle.y, 1.0, SEA_DRIFT),
            partings: Partings::default(),
            sheer: false,
        }
    }

    /// A storm's: dark, whatever the sky, but for the sun on the top of it,
    /// `high` (m). Its inside, `long` metres, is a little lighter from
    /// overhead, as in thick fog.
    fn storm(sky: SkyStyle, part: Part, long: f32, high: f32) -> Self {
        let palette = Palette::of(sky);
        let (lit, _) = palette.close_clouds();
        let (lit, shade, sun) = match part {
            Part::Inside => (
                Vec3::new(0.055, 0.064, 0.09),
                Vec3::new(0.018, 0.022, 0.034),
                Vec3::new(0.0, -0.75, 0.0),
            ),
            _ => (
                lit * 0.62,
                Vec3::new(0.07, 0.083, 0.118),
                palette.sun_direction(),
            ),
        };
        let kind = match part {
            Part::Inside => 0.0,
            Part::Puffs => 1.0,
            Part::Veils => 2.0,
            Part::Mist => 3.0,
        };
        Self {
            lit: lit.extend(1.0),
            shade: shade.extend(1.0),
            sun: sun.extend(0.0),
            sea: Vec4::new(long, kind, high - TOWER, high),
            lap: Vec4::new(0.0, 0.0, 0.0, 1.0),
            partings: Partings::default(),
            sheer: matches!(part, Part::Veils | Part::Mist),
        }
    }
}

impl Material for CloudMaterial {
    fn vertex_shader() -> ShaderRef {
        "embedded://motorust_engine/world/clouds.wgsl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "embedded://motorust_engine/world/clouds.wgsl".into()
    }

    fn enable_prepass() -> bool {
        false
    }

    fn alpha_mode(&self) -> AlphaMode {
        match self.sheer {
            true => AlphaMode::Blend,
            false => AlphaMode::Opaque,
        }
    }

    // A storm is seen from within too.
    fn specialize(
        _: &bevy::pbr::MaterialPipeline,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        _: &bevy::mesh::MeshVertexBufferLayoutRef,
        _: bevy::pbr::MaterialPipelineKey<Self>,
    ) -> Result<(), bevy::render::render_resource::SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// The middle of a lap, and how far from it the farthest of it is (m).
fn round(track: &Track) -> (Vec2, f32) {
    let line = track.centerline();
    let (low, high) = line.iter().fold(
        (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN)),
        |(low, high), &p| (low.min(p), high.max(p)),
    );
    let middle = (low + high) / 2.0;
    let reach = line.iter().map(|p| p.distance(middle)).fold(0.0, f32::max);
    (middle, reach)
}

/// The sea's mesh, round the camera, ever coarser. The shader moves each
/// level by whole squares of its own as the camera goes (`uv.x`, how wide they
/// are; `uv.y`, how far out it goes), so that a vertex is always on a point of
/// the world where it was, or on another: were they to go with the camera,
/// each frame would heap the clouds up by other points of them, and they would
/// flicker. A level and the next may be a square of the finer one off each
/// other: a strip between them, two wide, takes it up.
pub fn sea_mesh() -> Mesh {
    let (mut positions, mut uvs) = (Vec::new(), Vec::new());
    let mut levels = Vec::new();
    let hole = SEA_HALF / 2;
    for level in 0..SEA_LEVELS {
        let cell = SEA_CELL * (1 << level) as f32;
        let mut points = std::collections::HashMap::new();
        for z in -SEA_HALF..=SEA_HALF {
            for x in -SEA_HALF..=SEA_HALF {
                if level > 0 && x.abs().max(z.abs()) <= hole {
                    continue;
                }
                points.insert((x, z), positions.len() as u32);
                positions.push([x as f32 * cell, 0.0, z as f32 * cell]);
                uvs.push([cell, SEA_HALF as f32 * cell]);
            }
        }
        levels.push(points);
    }
    let mut indices: Vec<u32> = Vec::new();
    for (level, points) in levels.iter().enumerate() {
        // Every square cut the same way: a finer one's middle is on the cut.
        for z in -SEA_HALF..SEA_HALF {
            for x in -SEA_HALF..SEA_HALF {
                let corners = [(x, z), (x + 1, z), (x + 1, z + 1), (x, z + 1)];
                let [Some(a), Some(b), Some(c), Some(d)] =
                    corners.map(|corner| points.get(&corner).copied())
                else {
                    continue;
                };
                indices.extend([a, c, b, a, d, c]);
            }
        }
        // The strip to the level inside it, side by side.
        let Some(finer) = level.checked_sub(1).map(|inside| &levels[inside]) else {
            continue;
        };
        for quarter in 0..4 {
            let turned = |(x, z): (i32, i32)| match quarter {
                0 => (x, z),
                1 => (-z, x),
                2 => (-x, -z),
                _ => (z, -x),
            };
            let near = |z: i32| finer[&turned((SEA_HALF, z))];
            let far = |z: i32| points[&turned((hole + 1, z))];
            for z in -hole..hole {
                let (a, b, c) = (near(2 * z), near(2 * z + 1), near(2 * z + 2));
                let (d, e) = (far(z), far(z + 1));
                indices.extend([a, b, d, b, e, d, b, c, e]);
            }
            // And round its corner.
            let (inner, corner) = (near(SEA_HALF), far(hole + 1));
            let next = points[&turned((hole, hole + 1))];
            indices.extend([inner, corner, far(hole), inner, next, corner]);
        }
    }
    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    .with_inserted_indices(Indices::U32(indices))
}

/// How far from the nearest mouth of the one of `storms` it is in what stands
/// at `at` is (m), or 0 out of them.
fn from_mouths(storms: &[Storm], track: &Track, at: Vec3) -> f32 {
    if storms.is_empty() {
        return 0.0;
    }
    let nearest = track.nearest_at(Vec2::new(at.x, at.z), at.y);
    if nearest.road != 0 || nearest.distance > INSIDE.0 {
        return 0.0;
    }
    let lap = track.lap_length();
    let along = (nearest.index as f32 + nearest.t) * track.step_length();
    storms
        .iter()
        .filter(|storm| storm.span.contains(along, lap))
        .map(|storm| {
            let into = (along - storm.span.from).rem_euclid(lap);
            let left = (storm.span.to - along).rem_euclid(lap);
            into.min(left)
        })
        .fold(0.0, f32::max)
}

/// How deep in one of `storms` what stands at `at` is (0, outside, to 1).
pub fn storm_depth(storms: &[Storm], track: &Track, at: Vec3) -> f32 {
    smoothstep(0.0, CLOSING, from_mouths(storms, track, at))
}

/// The inside of a storm along its stretch of the lap: a tunnel through a
/// cloud; and how long it is (m).
fn inside(track: &Track, storm: &Storm) -> (Mesh, f32) {
    let points = indices(track, storm.span, track.lap_length());
    let every = (STATION / track.step_length()).round().max(1.0) as usize;
    let mut stations: Vec<usize> = (0..points.len()).step_by(every).collect();
    if stations.last() != Some(&(points.len() - 1)) {
        stations.push(points.len() - 1);
    }
    let step = track.step_length();
    // Across, `side` metres to the left and `up` metres over the road.
    let ring = |station: usize| -> Vec<Vec3> {
        let index = points[station];
        let along = station as f32 * step;
        let middle = track.surface_point(index, 0.0);
        (0..=SIDES)
            .map(|side| {
                // (From the bottom, where the puffs do not meet.)
                let angle = (side % SIDES) as f32 / SIDES as f32 * TAU - FRAC_PI_2;
                let (up, left) = angle.sin_cos();
                let at = Vec2::new(along / 75.0 + 0.9 * left, 0.9 * up);
                let radius = INSIDE.0 + INSIDE.1 * 1.6 * (2.0 * fbm(at, 3) - 1.0);
                let at = track.offset_point(index, left * radius);
                Vec3::new(at.x, middle.y + up * radius, at.y)
            })
            .collect()
    };
    let rings: Vec<(f32, Vec3, Vec<Vec3>)> = stations
        .iter()
        .map(|&station| {
            (
                station as f32 * step,
                track.surface_point(points[station], 0.0),
                ring(station),
            )
        })
        .collect();
    let mut mesh = MeshBuilder::default();
    for pair in rings.windows(2) {
        let ((from, here, a), (to, there, b)) = (&pair[0], &pair[1]);
        for side in 0..SIDES {
            let corner = |p: Vec3, middle: Vec3, along: f32, side: usize| {
                let normal = (middle - p).normalize_or(Vec3::Y);
                let round = side as f32 / SIDES as f32 * TAU * INSIDE.0;
                (p, normal, Vec2::new(along, round))
            };
            mesh.smooth_quad(
                [
                    corner(a[side], *here, *from, side),
                    corner(b[side], *there, *to, side),
                    corner(b[side + 1], *there, *to, side + 1),
                    corner(a[side + 1], *here, *from, side + 1),
                ],
                Color::WHITE,
            );
        }
    }
    (mesh.build(), (points.len() - 1) as f32 * step)
}

/// A puff of a storm's outside: where its middle is, and how big it is (m),
/// across and up.
#[derive(Clone, Copy, Debug)]
struct Heap {
    at: Vec3,
    wide: f32,
    tall: f32,
    /// Whether it is round one of its mouths: those are seen from within.
    mouth: bool,
}

/// What a storm is heaped up of outside: puffs all round the road, smaller
/// ones round its mouths, and a tower of them over its middle, spread out at
/// its top as an anvil.
fn heaps(track: &Track, storm: &Storm) -> Vec<Heap> {
    let length = storm.span.length(track.lap_length());
    let mut heaps = Vec::new();
    let mut round = |along: f32, count: usize, size: (f32, f32), clear: f32, seed: u32| {
        let mouth = clear == MOUTH_CLEAR;
        let index = track.index_at(storm.span.from + along);
        let middle = track.surface_point(index, 0.0);
        for k in 0..count {
            let random = |n: u32| random01(seed * 101 + k as u32 * 7 + n);
            let wide = size.0.lerp(size.1, random(1));
            let angle = TAU * (k as f32 + 0.8 * random(2)) / count as f32;
            let (up, left) = angle.sin_cos();
            let out = INSIDE.0 + clear + wide * (1.0 + 0.25 * random(3));
            let at = track.offset_point(index, left * out);
            heaps.push(Heap {
                at: Vec3::new(at.x, middle.y + up * out, at.y),
                wide,
                tall: 0.9 * wide,
                mouth,
            });
        }
    };
    for (number, along) in [2.0, 16.0].into_iter().enumerate() {
        round(along, 19, MOUTH_PUFF, MOUTH_CLEAR, 3 + number as u32);
        round(
            length - along,
            19,
            MOUTH_PUFF,
            MOUTH_CLEAR,
            7 + number as u32,
        );
    }
    let from = PUFF.1;
    let stations = ((length - 2.0 * from) / PUFFS_EVERY).max(0.0) as usize;
    for station in 0..=stations {
        let along = from + (length - 2.0 * from) * station as f32 / stations.max(1) as f32;
        round(along, PUFFS_ROUND, PUFF, PUFF_CLEAR, 11 + station as u32);
    }
    // The tower, narrower as it goes up, to its anvil.
    let middle = track.index_at(storm.span.from + 0.5 * length);
    let foot = track.surface_point(middle, 0.0);
    let (_, heading) = track.pose_at(middle);
    let ahead = crate::geometry::forward(heading);
    let mut heap = |along: f32, left: f32, up: f32, wide: f32, flat: f32| {
        let at = foot.xz() + ahead * along + ahead.perp() * left;
        heaps.push(Heap {
            at: Vec3::new(at.x, foot.y + up, at.y),
            wide,
            tall: flat * wide,
            mouth: false,
        });
    };
    const FLOORS: u32 = 6;
    let low = INSIDE.0 + PUFF.1;
    for floor in 0..FLOORS {
        let share = floor as f32 / FLOORS as f32;
        let up = low + (TOWER - low) * share;
        let reach = (0.36 * length).lerp(70.0, share.sqrt());
        let count = 9 - floor;
        for k in 0..count {
            let random = |n: u32| random01(900 + floor * 31 + k * 5 + n);
            let angle = TAU * (k as f32 + 0.7 * random(0)) / count as f32;
            let (across, on) = angle.sin_cos();
            let wide = (1.35 * PUFF.1).lerp(PUFF.1, share) * (0.75 + 0.4 * random(1));
            let up = up + 18.0 * (random(2) - 0.5);
            heap(
                on * reach * (0.6 + 0.4 * random(3)),
                across * 48.0,
                up,
                wide,
                0.92,
            );
        }
        heap(0.0, 0.0, up, 62.0, 0.9);
    }
    const SPREAD: u32 = 13;
    for k in 0..SPREAD {
        let random = |n: u32| random01(1700 + k * 5 + n);
        let (across, on) = (TAU * (k as f32 + 0.5 * random(0)) / SPREAD as f32).sin_cos();
        let out = ANVIL * (0.45 + 0.4 * random(1));
        let up = TOWER - 14.0 * random(2);
        heap(on * out * 1.35, across * out, up, 0.38 * ANVIL, ANVIL_FLAT);
    }
    heap(0.0, 0.0, TOWER, 0.6 * ANVIL, ANVIL_FLAT);
    heaps
}

/// The outside of a storm, `heaps` of puffs, lumpy.
fn outside(heaps: &[Heap]) -> Mesh {
    let (round, rings) = PUFF_FACETS;
    let mut mesh = MeshBuilder::default();
    for &heap in heaps {
        let turn = heap.at.x + heap.at.z;
        let point = |ring: usize, k: usize| {
            let (across, up) = (PI * ring as f32 / rings as f32).sin_cos();
            let angle = TAU * (k % round) as f32 / round as f32 + turn;
            let way = Vec3::new(across * angle.cos(), up, across * angle.sin());
            // Lumps, where it is in the world: no seams between puffs.
            let at = heap.at + way * heap.wide;
            let lump = fbm(
                Vec2::new(at.x + 0.7 * at.y, at.z - 0.6 * at.y) / (0.55 * heap.wide),
                3,
            );
            let out = CORE * (1.0 + LUMPY * (lump - 0.5));
            let size = Vec3::new(heap.wide, heap.tall, heap.wide);
            let normal = (way / size).normalize_or(Vec3::Y);
            // (How far from the mouths, for the shader: well in.)
            (heap.at + way * size * out, normal, Vec2::ZERO)
        };
        for ring in 0..rings {
            for k in 0..round {
                mesh.smooth_quad(
                    [
                        point(ring, k),
                        point(ring, k + 1),
                        point(ring + 1, k + 1),
                        point(ring + 1, k),
                    ],
                    Color::WHITE,
                );
            }
        }
    }
    mesh.build()
}

/// The mist round a storm's puffs, for them to be soft: a square for each,
/// all its corners in the middle of its puff, which the vertex shader draws
/// out to face the camera; which corner each is, its uv, and how far out it
/// goes (m), its normal.
fn mist(heaps: &[Heap]) -> Mesh {
    let mut mesh = MeshBuilder::default();
    for heap in heaps {
        let size = MIST * Vec3::new(heap.wide, heap.tall, 0.0);
        mesh.smooth_quad(
            [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                .map(|corner| (heap.at, size, Vec2::from(corner))),
            Color::WHITE,
        );
    }
    mesh.build()
}

/// The veils of mist across a storm's mouths, each a round sheet across the
/// road; where it is on its sheet, from its middle to its edge (1), its uv.
fn veils(track: &Track, storm: &Storm) -> Mesh {
    const ROUND: usize = 24;
    let length = storm.span.length(track.lap_length());
    let mut mesh = MeshBuilder::default();
    for into in VEILS.into_iter().flat_map(|into| [into, length - into]) {
        let index = track.index_at(storm.span.from + into);
        let middle = track.surface_point(index, 0.0);
        let left = (track.offset_point(index, 1.0) - track.offset_point(index, 0.0)).normalize();
        let left = Vec3::new(left.x, 0.0, left.y);
        let corner = |k: usize| {
            let way = Vec2::from_angle(TAU * k as f32 / ROUND as f32);
            (middle + VEIL * (way.x * left + way.y * Vec3::Y), way)
        };
        for k in 0..ROUND {
            mesh.triangle(
                [(middle, Vec2::ZERO), corner(k), corner(k + 1)],
                left.cross(Vec3::Y),
                Color::WHITE,
            );
        }
    }
    mesh.build()
}

/// A bolt of lightning, by its number: seen only as it strikes.
#[derive(Component)]
pub struct Bolt {
    number: u32,
    at: Vec3,
}

/// A bolt from `top` down to `foot`: a jagged line, and two that part from
/// it.
fn bolt_mesh(top: Vec3, foot: Vec3, seed: u32) -> Mesh {
    let mut mesh = MeshBuilder::default();
    let random = |k: u32| random01(seed * 97 + k) - 0.5;
    let mut line = |from: Vec3, to: Vec3, wide: f32, pieces: u32, salt: u32| {
        let length = from.distance(to);
        let mut at = from;
        let mut turn = Vec3::ZERO;
        for piece in 1..=pieces {
            let t = piece as f32 / pieces as f32;
            let jag = Vec3::new(
                random(salt + piece * 3),
                0.4 * random(salt + piece * 3 + 1),
                random(salt + piece * 3 + 2),
            ) * length
                * 0.2;
            let next = from.lerp(to, t) + if piece < pieces { jag } else { Vec3::ZERO };
            let wide = wide * (1.0 - 0.5 * t);
            // Crossed, to be seen from all round.
            mesh.beam(at, next, wide, wide, Color::WHITE);
            if piece == pieces / 2 {
                turn = next;
            }
            at = next;
        }
        turn
    };
    let middle = line(top, foot, 0.5, 9, 1);
    let down = foot - top;
    line(
        middle,
        middle + down * 0.35 + Vec3::new(9.0, 0.0, 6.0) * random(60).signum(),
        0.22,
        5,
        40,
    );
    line(
        top.lerp(middle, 0.5),
        top.lerp(middle, 0.5) + down * 0.3 + Vec3::new(-6.0, 0.0, 9.0) * random(61).signum(),
        0.18,
        4,
        70,
    );
    mesh.build()
}

/// Puts the storms of a circuit in the world.
pub fn spawn_storms(
    world: &mut ChildSpawnerCommands,
    track: &Track,
    terrain: &Terrain,
    scenery: &Scenery,
    assets: &mut Assets3d,
) {
    if scenery.storms.is_empty() {
        return;
    }
    let light = assets.materials.add(StandardMaterial {
        base_color: Color::linear_rgb(6.0, 7.0, 11.0),
        unlit: true,
        fog_enabled: false,
        ..default()
    });
    let lap = track.lap_length();
    let mut number = 0;
    for storm in scenery.storms {
        let (tunnel, long) = inside(track, storm);
        let middle = track.index_at(storm.span.from + 0.5 * long);
        let top = track.surface_point(middle, 0.0).y + TOWER;
        let (mouths, body): (Vec<Heap>, Vec<Heap>) =
            heaps(track, storm).into_iter().partition(|heap| heap.mouth);
        for (mesh, part, shell) in [
            (tunnel, Part::Inside, false),
            (outside(&mouths), Part::Puffs, false),
            (outside(&body), Part::Puffs, true),
            (mist(&mouths), Part::Mist, false),
            (mist(&body), Part::Mist, true),
            (veils(track, storm), Part::Veils, false),
        ] {
            let cloud = CloudMaterial::storm(scenery.sky, part, long, top);
            let mut cloud = world.spawn((
                Mesh3d(assets.meshes.add(mesh)),
                MeshMaterial3d(assets.clouds.add(cloud)),
            ));
            // (The rest casts its shadow: the sun does not come in.)
            if matches!(part, Part::Veils | Part::Mist) {
                cloud.insert(NotShadowCaster);
            }
            if shell {
                cloud.insert(Shell([*storm]));
            }
        }
        let rain = Petals {
            area: PetalArea::Road {
                span: storm.span,
                reach: RAIN_REACH,
            },
            kind: PetalKind::Rain,
        };
        petals::spawn_petals(world, track, terrain, &[rain], assets);
        let length = storm.span.length(lap);
        let bolts = ((length - 2.0 * MOUTH) / BOLT_EVERY).max(0.0) as u32;
        for k in 0..bolts {
            number += 1;
            let random = |n: u32| random01(number * 31 + n);
            let along = storm.span.from + MOUTH + (k as f32 + random(0)) * BOLT_EVERY;
            let index = track.index_at(along);
            let side = if number % 2 == 0 { 1.0 } else { -1.0 };
            let out = side * BOLT_OUT.0.lerp(BOLT_OUT.1, random(1));
            let road = track.surface_point(index, 0.0).y;
            let foot = track.offset_point(index, out);
            let top =
                track.offset_point(track.index_at(along + 18.0 * (random(2) - 0.5)), out * 0.6);
            let foot = Vec3::new(foot.x, road - 6.0, foot.y);
            let top = Vec3::new(top.x, road + INSIDE.0 - INSIDE.1, top.y);
            world.spawn((
                Bolt { number, at: foot },
                Mesh3d(assets.meshes.add(bolt_mesh(top, foot, number))),
                MeshMaterial3d(light.clone()),
                Visibility::Hidden,
                NotShadowCaster,
            ));
        }
    }
}

/// What of a storm is only seen from out of it, along its stretch of the
/// lap.
#[derive(Component)]
pub struct Shell([Storm; 1]);

/// The sea of clouds under a circuit, which goes with the camera.
#[derive(Component)]
pub struct CloudSea;

/// How far in from a storm's nearest mouth a camera has to be for its shell
/// not to be drawn (m): its inside is whole from there on (nearer its mouths
/// it is torn). And how far in no mouth is seen through its haze.
const SHELL_HIDDEN: f32 = 60.0;
const SEALED: f32 = STORM_FOG.1 + 15.0;

/// Inside a storm what is out of it is not drawn: its hundreds of puffs and
/// their mist were, behind its walls, each dearer than the walls, and all
/// the rest of the circuit, past its haze. For each camera deep in it
/// nothing is past its haze; and its shell is hidden while no camera sees
/// it.
#[allow(clippy::type_complexity)]
pub fn shelter(
    (current, circuits, track): (Res<CurrentCircuit>, Res<Circuits>, Res<Track>),
    mut shells: Query<(&Shell, &mut Visibility), Without<CloudSea>>,
    mut seas: Query<&mut Visibility, With<CloudSea>>,
    mut cameras: Query<(Entity, &GlobalTransform, &mut Projection), With<DistanceFog>>,
    mut sheltered: Local<Vec<(Entity, f32)>>,
) {
    let storms = circuits.get(*current).scenery.storms;
    if storms.is_empty() && sheltered.is_empty() {
        return;
    }
    for (shell, mut visibility) in &mut shells {
        let hidden = !cameras.is_empty()
            && cameras
                .iter()
                .all(|(_, at, _)| from_mouths(&shell.0, &track, at.translation()) > SHELL_HIDDEN);
        visibility.set_if_neq(match hidden {
            true => Visibility::Hidden,
            false => Visibility::Inherited,
        });
    }
    let sealed = !cameras.is_empty()
        && cameras
            .iter()
            .all(|(_, at, _)| from_mouths(storms, &track, at.translation()) > SEALED);
    for mut sea in &mut seas {
        sea.set_if_neq(match sealed {
            true => Visibility::Hidden,
            false => Visibility::Inherited,
        });
    }
    for (camera, at, mut projection) in &mut cameras {
        let sealed = from_mouths(storms, &track, at.translation()) > SEALED;
        let was = sheltered.iter().position(|&(other, _)| other == camera);
        if sealed == was.is_some() {
            continue;
        }
        let Projection::Perspective(perspective) = projection.as_mut() else {
            continue;
        };
        match was {
            Some(place) => perspective.far = sheltered.swap_remove(place).1,
            None => {
                sheltered.push((camera, perspective.far));
                perspective.far = SEALED;
            }
        }
    }
    sheltered.retain(|&(camera, _)| cameras.contains(camera));
}

/// How brightly bolt `number` shines `time` seconds in (0 to 1): most of the
/// time not at all; when it strikes, twice, one flash close on the other.
fn struck(number: u32, time: f32) -> f32 {
    let turn = time / BOLT_TURN + random01(number * 13);
    let (turn, into) = (turn.floor() as u32, turn.fract());
    if random01(turn.wrapping_mul(7919).wrapping_add(number * 131)) >= BOLT_CHANCE {
        return 0.0;
    }
    let flash = |at: f32| match into >= at {
        true => (-(into - at) * 11.0).exp(),
        false => 0.0,
    };
    (0.75 * flash(0.0)).max(flash(0.17))
}

/// The lightning strikes, the clouds and the haze light up with it, and the
/// haze closes in on each camera that is in a storm.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn storm(
    time: Res<Time>,
    (current, circuits, track): (Res<CurrentCircuit>, Res<Circuits>, Res<Track>),
    roots: Query<(&WorldRoot, &Children)>,
    mut bolts: Query<(&Bolt, &mut Visibility)>,
    bodies: Query<&MeshMaterial3d<CloudMaterial>>,
    mut materials: ResMut<Assets<CloudMaterial>>,
    mut cameras: Query<(Entity, &GlobalTransform, &mut DistanceFog)>,
    mut within: Local<Vec<Entity>>,
) {
    let scenery = &circuits.get(*current).scenery;
    if scenery.storms.is_empty() && within.is_empty() {
        return;
    }
    let eyes: Vec<Vec3> = cameras.iter().map(|(_, at, _)| at.translation()).collect();
    let now = time.elapsed_secs();
    let mut flash = 0.0_f32;
    for (bolt, mut visibility) in &mut bolts {
        let far = eyes
            .iter()
            .map(|eye| eye.distance(bolt.at))
            .fold(f32::MAX, f32::min);
        let bright = match far < BOLT_SEEN {
            true => struck(bolt.number, now),
            false => 0.0,
        };
        visibility.set_if_neq(match bright > 0.3 {
            true => Visibility::Inherited,
            false => Visibility::Hidden,
        });
        flash = flash.max(bright * (1.0 - 0.7 * far / BOLT_SEEN));
    }
    if !scenery.storms.is_empty() {
        let children = roots
            .iter()
            .filter(|(root, _)| root.0 == current.0)
            .flat_map(|(_, children)| children.iter());
        for material in children.filter_map(|child| bodies.get(child).ok()) {
            let lit = |material: &CloudMaterial| material.lap.z < 0.5 && material.sun.w != flash;
            if materials.get(&material.0).is_some_and(lit)
                && let Some(mut material) = materials.get_mut(&material.0)
            {
                material.sun.w = flash;
            }
        }
    }
    let (color, clear) = Palette::of(scenery.sky).haze();
    for (camera, at, mut fog) in &mut cameras {
        let depth = storm_depth(scenery.storms, &track, at.translation());
        let was = within.contains(&camera);
        if depth <= 0.0 && !was {
            continue;
        }
        within.retain(|&other| other != camera);
        if depth > 0.0 {
            within.push(camera);
        }
        let dark = STORM_HAZE.mix(&FLASH_HAZE, 0.55 * flash);
        fog.color = color.mix(&dark, depth);
        // (Closing in evenly to the eye: by how many times, not how much.)
        let near = |clear: f32, storm: f32| clear * (storm / clear).powf(depth);
        fog.falloff = FogFalloff::Linear {
            start: near(clear.0, STORM_FOG.0),
            end: near(clear.1, STORM_FOG.1),
        };
    }
    within.retain(|&camera| cameras.contains(camera));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::circuits::data::parse;
    use crate::world::scenery::{Coast, Soil, Span, Water};
    use bevy::mesh::VertexAttributeValues;

    fn a_city_in_the_sky() -> (Track, Scenery) {
        let text = "(coast: Inland(rivers: []), hills: 5.0,
              greens: Countryside, grass_shade: 0.5,
              curbs: [(1.0, 0.0, 0.0), (1.0, 1.0, 1.0)], paving: Plates,
              houses: (max: 0, paints: [], style: Cottage),
              storms: [(span: Span(300.0, 900.0))],
              soil: Isles, sky: Dawn, water: Clouds)";
        let scenery = parse::<Scenery>("sky.ron", text).expect("it is a scenery");
        (Track::new(&crate::testing::demo_circuit().layout), scenery)
    }

    fn positions(mesh: &Mesh) -> Vec<Vec3> {
        match mesh.attribute(Mesh::ATTRIBUTE_POSITION) {
            Some(VertexAttributeValues::Float32x3(p)) => p.iter().map(|&p| p.into()).collect(),
            _ => panic!("the mesh has positions"),
        }
    }

    /// The sea's mesh as the shader lays it round a camera at `camera`.
    fn laid(points: &[Vec3], cells: &[f32], camera: Vec2) -> Vec<Vec3> {
        (points.iter().zip(cells))
            .map(|(point, &cell)| {
                let on = (camera / cell + 0.5).floor() * cell;
                point + Vec3::new(on.x, 0.0, on.y)
            })
            .collect()
    }

    #[test]
    fn the_sea_of_clouds_stays_where_it_is_as_the_camera_goes_and_has_no_gap() {
        let mesh = sea_mesh();
        let points = positions(&mesh);
        let Some(VertexAttributeValues::Float32x2(uvs)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0)
        else {
            panic!("it says how wide its squares are");
        };
        let cells: Vec<f32> = uvs.iter().map(|uv| uv[0]).collect();
        let Some(Indices::U32(indices)) = mesh.indices() else {
            panic!("it has indices");
        };
        assert!(indices.len() / 3 < 125_000, "{}", indices.len() / 3);
        for camera in [
            Vec2::ZERO,
            Vec2::new(1.1, -0.9),
            Vec2::new(517.3, -1260.8),
            Vec2::new(-1999.0, 63.0),
            Vec2::new(33.0, 31.0),
        ] {
            let laid = laid(&points, &cells, camera);
            let mut whole = 0.0;
            for triangle in indices.chunks(3) {
                let [a, b, c] = [0, 1, 2].map(|k| laid[triangle[k] as usize]);
                let up = (b - a).cross(c - a).y / 2.0;
                assert!(up > 0.0, "turned over: {a} {b} {c}");
                whole += up as f64;
                // Fine enough for its puffs out to where they are small to see.
                let middle = (a + b + c) / 3.0 - Vec3::new(camera.x, 0.0, camera.y);
                let edge = a.distance(b).max(b.distance(c)).max(c.distance(a));
                let out = middle.x.abs().max(middle.z.abs());
                assert!(edge < 7.0 + 0.11 * out, "{edge} m at {out}");
            }
            // None turned over, and as much as its outline holds: it neither
            // folds nor leaves a gap.
            let side = 2.0 * SEA_CELL as f64 * SEA_HALF as f64 * (1 << (SEA_LEVELS - 1)) as f64;
            assert!((whole / (side * side) - 1.0).abs() < 1e-4, "{whole}");
        }
        // Going on, a vertex stays or goes on by whole squares.
        let (before, after) = (Vec2::new(812.4, 77.7), Vec2::new(814.9, 77.2));
        let [before, after] = [before, after].map(|camera| laid(&points, &cells, camera));
        for ((a, b), cell) in before.iter().zip(&after).zip(&cells) {
            let squares = (*b - *a) / *cell;
            assert!(squares.distance(squares.round()) < 1e-3, "{squares}");
        }
    }

    #[test]
    fn under_the_clouds_there_is_no_bed_to_be_seen() {
        let (track, scenery) = a_city_in_the_sky();
        const ISLAND: [Vec2; 4] = [
            Vec2::new(4000.0, 4000.0),
            Vec2::new(4600.0, 4000.0),
            Vec2::new(4600.0, 4600.0),
            Vec2::new(4000.0, 4600.0),
        ];
        let mut scenery = Scenery {
            coast: Coast::Outline(&ISLAND),
            ..scenery
        };
        let far = Vec2::new(-3000.0, -3000.0);
        let clouds = Terrain::new(&track, &scenery).height(far);
        scenery.water = Water::Sea;
        let sea = Terrain::new(&track, &scenery).height(far);
        assert!(sea > SEA_LEVEL - 10.0 && sea < SEA_LEVEL, "{sea}");
        // Well under the deepest hollow between their puffs.
        assert!(clouds < SEA_LEVEL + SEA_TOP - SEA_DEEP - 20.0, "{clouds}");
    }

    #[test]
    fn a_storm_closes_in_along_its_stretch_of_the_road_only() {
        let (track, scenery) = a_city_in_the_sky();
        assert_eq!((scenery.soil, scenery.water), (Soil::Isles, Water::Clouds));
        let depth = |along: f32, lateral: f32| {
            let at = track.surface_point(track.index_at(along), lateral);
            storm_depth(scenery.storms, &track, at + Vec3::Y * 2.0)
        };
        assert_eq!((depth(250.0, 0.0), depth(950.0, 0.0)), (0.0, 0.0));
        assert_eq!(depth(600.0, 0.0), 1.0);
        assert!(depth(310.0, 0.0) < 0.1 && depth(355.0, 0.0) > 0.3);
        assert_eq!(depth(600.0, 5.0), 1.0);
        assert_eq!(storm_depth(&[], &track, Vec3::ZERO), 0.0);
    }

    #[test]
    fn what_is_out_of_a_storm_is_not_drawn_from_deep_in_it() {
        let (track, _) = a_city_in_the_sky();
        let mut app = App::new();
        app.insert_resource(CurrentCircuit(0));
        // The demo circuit, with a storm.
        let text = crate::testing::demo_file("circuits/bahia.ron").replacen(
            "scenery: (",
            "scenery: (storms: [(span: Span(300.0, 900.0))],",
            1,
        );
        let files = [("circuits/bahia.ron".to_string(), &*String::leak(text))];
        let circuits = Circuits::parse(&files).expect("it is a circuit");
        let camera = |along: f32| {
            let at = track.surface_point(track.index_at(along), 0.0) + 2.0 * Vec3::Y;
            GlobalTransform::from(Transform::from_translation(at))
        };
        let eye = app
            .world_mut()
            .spawn((Projection::default(), DistanceFog::default(), camera(100.0)))
            .id();
        let storm = Shell([circuits.at(0).scenery.storms[0]]);
        let shell = app.world_mut().spawn((storm, Visibility::Inherited)).id();
        let sea = app
            .world_mut()
            .spawn((CloudSea, Visibility::Inherited))
            .id();
        app.insert_resource(circuits)
            .insert_resource(a_city_in_the_sky().0)
            .add_systems(Update, shelter);
        let far = |app: &App| app.world().get::<Projection>(eye).unwrap().far();
        let clear = far(&app);
        // On the way in, near its mouth, deep in it, and out again.
        for (along, whole, open) in [
            (100.0, true, true),
            (330.0, true, true),
            (420.0, false, true),
            (600.0, false, false),
            (870.0, true, true),
            (1000.0, true, true),
        ] {
            *app.world_mut().get_mut::<GlobalTransform>(eye).unwrap() = camera(along);
            app.update();
            let seen = |entity: Entity| {
                *app.world().get::<Visibility>(entity).unwrap() != Visibility::Hidden
            };
            assert_eq!((seen(shell), seen(sea)), (whole, open), "at {along} m");
            assert_eq!(far(&app) == clear, open, "at {along} m");
        }
    }

    #[test]
    fn a_storm_s_cloud_leaves_the_road_clear() {
        let (track, _) = a_city_in_the_sky();
        // On a straight, where nothing of it is over another stretch.
        let storm = Storm {
            span: Span {
                from: 0.0,
                to: 300.0,
            },
        };
        let meshes = [inside(&track, &storm).0, outside(&heaps(&track, &storm))];
        for p in meshes.iter().flat_map(positions) {
            let nearest = track.nearest(Vec2::new(p.x, p.z));
            let up = p.y - track.surface_point(nearest.index, 0.0).y;
            let away = Vec2::new(nearest.distance, up).length();
            assert!(away > 28.0, "{away} m from the road's middle");
        }
    }

    #[test]
    fn a_storm_is_heaped_up_round_its_road_and_towers_over_it() {
        let (track, scenery) = a_city_in_the_sky();
        let storm = &scenery.storms[0];
        let foot = track.surface_point(track.index_at(600.0), 0.0);
        let heaps = heaps(&track, storm);
        let points = positions(&outside(&heaps));
        let top = points.iter().map(|p| p.y - foot.y).fold(0.0, f32::max);
        assert!((TOWER - 20.0..TOWER + 80.0).contains(&top), "{top}");
        // A puff every so often all along it, on both sides of the road.
        for along in (300..=900).step_by(30) {
            let at = track.surface_point(track.index_at(along as f32), 0.0);
            let near = heaps.iter().filter(|heap| heap.at.distance(at) < 120.0);
            assert!(near.count() >= 6, "{along}");
        }
        assert!(points.len() < 200_000, "{}", points.len());
        // Across each mouth, its veils.
        let veils = positions(&veils(&track, storm));
        for along in [300.0, 900.0] {
            let mouth = track.surface_point(track.index_at(along), 0.0);
            assert!(veils.iter().any(|p| p.distance(mouth) < 12.0));
        }
    }

    #[test]
    fn lightning_strikes_now_and_then_and_is_soon_over() {
        let bolts = 1..=20;
        let mut lit = 0;
        let moments = 4000;
        for bolt in bolts.clone() {
            for k in 0..moments {
                let bright = struck(bolt, k as f32 * 0.02);
                assert!((0.0..=1.0).contains(&bright));
                lit += usize::from(bright > 0.3);
            }
        }
        let share = lit as f32 / (moments * bolts.count()) as f32;
        assert!((0.005..0.06).contains(&share), "{share}");
    }
}
