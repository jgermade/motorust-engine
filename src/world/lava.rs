//! Lava ([`Water::Lava`](super::scenery::Water::Lava)): the lake of it in
//! place of the sea, streams beside the road between banks of their own
//! ([`LavaStream`]), falls out of the rock ([`LavaFall`]) and down a cutting's
//! face (a [`Waterfall`](super::scenery::Waterfall) of a circuit of lava).
//!
//! It is drawn by its own shader (`lava.wgsl`), which lights itself. What it
//! lights round it is, near it, a few of the point lights of
//! [`super::lamps`], and the warm colour of the rock low over it
//! ([`Soil::Basalt`](super::scenery::Soil::Basalt)).

use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;

use super::Assets3d;
use super::lamps::Lamp;
use super::quads::MeshBuilder;
use super::scenery::{LavaFall, LavaStream, Scenery, Span};
use super::sea::SeaMaterial;
use super::structures::indices;
use super::terrain::Terrain;
use crate::geometry::{fbm, forward, random01, smoothstep};
use crate::track::Track;

/// How fast the lake drifts, a stream runs and a fall comes down (m/s), and
/// how open each is, without crust.
const LAKE: (f32, f32) = (0.35, 0.0);
const STREAM: (f32, f32) = (1.6, 0.25);
const FALL: (f32, f32) = (4.5, 1.0);

/// How high over the ground a stream runs, and its banks stand over it (m);
/// how wide they are, and how far down into the ground their feet go.
const STREAM_LIFT: f32 = 0.3;
const BANK_RISE: f32 = 0.32;
const BANK_WIDTH: f32 = 1.7;
const BANK_FOOT: f32 = 2.4;
/// Over how many metres a stream comes out of the ground at its ends, and
/// how far down it goes there (m).
const STREAM_ENDS: f32 = 12.0;

/// A fall: in how many rows and columns, how far it runs level before it
/// turns down (m), how thick it is (m) and how far its middle bulges (m).
const FALL_ROWS: usize = 18;
const FALL_COLUMNS: usize = 6;
const FALL_LIP: f32 = 5.0;
const FALL_THICK: f32 = 2.4;

/// The light of lava on what passes by it: its colour, how bright (lm), how
/// high over it and how far apart along a stream (m).
const LIGHT: Color = Color::srgb(1.0, 0.42, 0.13);
const LUMENS: f32 = 1_300_000.0;
const LIGHT_OVER: f32 = 2.2;
const LIGHT_EVERY: f32 = 13.0;

/// How lava looks (see `lava.wgsl`).
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct LavaMaterial {
    /// The shore map's corner and size (m), and the map (see
    /// [`super::sea::ShoreMap`]): none away from the lake.
    #[uniform(0)]
    pub shore_area: Vec4,
    #[texture(1)]
    #[sampler(2)]
    pub shore: Option<Handle<Image>>,
    /// x: how fast it runs (m/s); y: 1 along the mesh's coordinates, 0 lying
    /// on the world's; z: how open it is; w: metres to each unit of the
    /// mesh's coordinates.
    #[uniform(3)]
    pub flow: Vec4,
}

impl LavaMaterial {
    /// A lake's, its shores those of the sea it is in place of.
    pub fn lake(sea: &SeaMaterial) -> Self {
        Self {
            shore_area: sea.shore_area,
            shore: Some(sea.shore.clone()),
            flow: Vec4::new(LAKE.0, 0.0, LAKE.1, 1.0),
        }
    }

    fn running((speed, open): (f32, f32), tile: f32) -> Self {
        Self {
            shore_area: Vec4::ZERO,
            shore: None,
            flow: Vec4::new(speed, 1.0, open, tile),
        }
    }

    /// A fall's, over a mesh whose texture coordinates come `tile` metres to
    /// a unit, down it.
    pub fn fall(tile: f32) -> Self {
        Self::running(FALL, tile)
    }
}

impl Material for LavaMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://motorust_engine/world/lava.wgsl".into()
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    // A fall is seen from behind too.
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

/// Puts the streams and the falls of a circuit of lava in the world.
pub fn spawn_lava(
    world: &mut ChildSpawnerCommands,
    track: &Track,
    terrain: &Terrain,
    scenery: &Scenery,
    assets: &mut Assets3d,
) {
    spawn_falls(world, scenery.lava_falls, assets);
    if scenery.lava_streams.is_empty() {
        return;
    }
    let mut runs = MeshBuilder::default();
    let mut banks = MeshBuilder::default();
    for stream in scenery.lava_streams {
        lay_stream(&mut runs, &mut banks, track, terrain, scenery, stream);
    }
    if !runs.is_empty() {
        world.spawn((
            Mesh3d(assets.meshes.add(runs.build())),
            MeshMaterial3d(assets.lava.add(LavaMaterial::running(STREAM, 1.0))),
        ));
    }
    if !banks.is_empty() {
        let rock = assets.materials.add(StandardMaterial {
            base_color: Color::srgb(0.3, 0.28, 0.28),
            base_color_texture: Some(assets.textures.granite.clone()),
            perceptual_roughness: 0.9,
            reflectance: 0.2,
            ..default()
        });
        world.spawn((
            Mesh3d(assets.meshes.add(banks.build())),
            MeshMaterial3d(rock),
        ));
    }
}

/// Puts falls of lava in the world: a circuit's own, or those a theme pours
/// out of its models. (These light nothing: see [`lights`].)
pub fn spawn_falls(world: &mut ChildSpawnerCommands, falls: &[LavaFall], assets: &mut Assets3d) {
    if falls.is_empty() {
        return;
    }
    let mut mesh = MeshBuilder::default();
    for fall in falls {
        pour(&mut mesh, fall);
    }
    world.spawn((
        Mesh3d(assets.meshes.add(mesh.build())),
        MeshMaterial3d(assets.lava.add(LavaMaterial::fall(1.0))),
    ));
}

/// Where a stream runs: at each point of the lap along it, how far along it
/// that is (m) and how high its surface.
fn course(
    track: &Track,
    terrain: &Terrain,
    scenery: &Scenery,
    stream: &LavaStream,
) -> Vec<(usize, f32, f32)> {
    let lap = track.lap_length();
    let step = track.step_length();
    let points = indices(track, stream.span, lap);
    let side = stream.side.sign();
    let ground: Vec<f32> = points
        .iter()
        .map(|&index| {
            let along = index as f32 * step;
            let under = (scenery.tunnels.iter()).any(|tunnel| tunnel.contains(along, lap));
            [-0.5, 0.0, 0.5]
                .into_iter()
                .map(|across| {
                    let at =
                        track.offset_point(index, side * (stream.lateral + across * stream.width));
                    // Under the rock, on the floor of the cave, as the road.
                    match under {
                        true => track.road_height_at(at, track.surface_point(index, 0.0).y),
                        false => terrain.height(at),
                    }
                })
                .fold(f32::MIN, f32::max)
        })
        .collect();
    let length = (points.len().max(1) - 1) as f32 * step;
    // Level across, and even along: over the highest ground a few metres
    // either way.
    let reach = (5.0 / step).ceil() as usize;
    let about = |values: &[f32], k: usize| {
        values[k.saturating_sub(reach)..(k + reach + 1).min(values.len())].to_vec()
    };
    let highest: Vec<f32> = (0..ground.len())
        .map(|k| about(&ground, k).into_iter().fold(f32::MIN, f32::max))
        .collect();
    (points.iter().enumerate())
        .map(|(k, &index)| {
            let near = about(&highest, k);
            let level = near.iter().sum::<f32>() / near.len() as f32;
            let along = k as f32 * step;
            let ends = smoothstep(0.0, STREAM_ENDS, along.min(length - along));
            let sunk = (1.0 - ends) * (stream.lift + STREAM_LIFT + BANK_RISE + 1.2);
            (index, along, level + stream.lift + STREAM_LIFT - sunk)
        })
        .collect()
}

/// Lays `stream` in `run`, its texture in metres, across and along, and the
/// banks it has built up for itself in `banks`.
fn lay_stream(
    run: &mut MeshBuilder,
    banks: &mut MeshBuilder,
    track: &Track,
    terrain: &Terrain,
    scenery: &Scenery,
    stream: &LavaStream,
) {
    let side = stream.side.sign();
    let half = stream.width / 2.0;
    let course = course(track, terrain, scenery, stream);
    // Across the bank, from the lava out: how far from the stream's edge and
    // how high over its surface (m).
    let bank = |index: usize, edge: f32| -> [(f32, f32); 4] {
        let rough = fbm(Vec2::new(index as f32 * 0.31, 40.0 * edge), 3);
        let rise = BANK_RISE * (0.55 + 0.9 * rough);
        let wide = BANK_WIDTH * (0.75 + 0.5 * rough);
        [
            (-0.25 - 0.5 * rough, -0.2),
            (0.25 * wide, rise),
            (0.55 * wide, 0.8 * rise),
            (wide + 0.8 + 0.25 * stream.lift, -BANK_FOOT - stream.lift),
        ]
    };
    for pair in course.windows(2) {
        let [(i, from, low), (j, to, high)] = [pair[0], pair[1]];
        let point = |index: usize, lateral: f32, height: f32| {
            let at = track.offset_point(index, side * lateral);
            Vec3::new(at.x, height, at.y)
        };
        let across = |lateral: f32| lateral - stream.lateral;
        let corner = |index: usize, lateral: f32, height: f32, along: f32| {
            (
                point(index, lateral, height),
                Vec2::new(across(lateral), along),
            )
        };
        let (near, far) = (stream.lateral - half, stream.lateral + half);
        run.quad(
            [
                corner(i, near, low, from),
                corner(j, near, high, to),
                corner(j, far, high, to),
                corner(i, far, low, from),
            ],
            Vec3::Y,
            Color::WHITE,
        );
        for edge in [-1.0, 1.0] {
            let (a, b) = (bank(i, edge), bank(j, edge));
            let out = |lateral: f32| stream.lateral + edge * (half + lateral);
            for k in 0..3 {
                let corners = [
                    (
                        point(i, out(a[k].0), low + a[k].1),
                        Vec2::new(a[k].0, from) / 4.0,
                    ),
                    (
                        point(j, out(b[k].0), high + b[k].1),
                        Vec2::new(b[k].0, to) / 4.0,
                    ),
                    (
                        point(j, out(b[k + 1].0), high + b[k + 1].1),
                        Vec2::new(b[k + 1].0, to) / 4.0,
                    ),
                    (
                        point(i, out(a[k + 1].0), low + a[k + 1].1),
                        Vec2::new(a[k + 1].0, from) / 4.0,
                    ),
                ];
                // Red hot on the side of the lava.
                let color = match k {
                    0 => Color::linear_rgb(3.4, 0.9, 0.25),
                    _ => Color::WHITE,
                };
                banks.quad(corners, Vec3::Y, color);
            }
        }
    }
}

/// Where `fall` is at `t` of the way down it (0 to 1) and `across` its width
/// (-0.5 to 0.5): out level from the rock and over in a curve, a little
/// narrower as it falls.
fn fall_point(fall: &LavaFall, t: f32, across: f32) -> Vec3 {
    let ahead = forward(fall.heading);
    // Level at first, then down, as anything thrown does.
    let lip = 0.16;
    let (out, down) = if t < lip {
        (FALL_LIP * (t / lip - 1.0), 0.0)
    } else {
        let u = (t - lip) / (1.0 - lip);
        (fall.reach * u.sqrt(), u)
    };
    let uneven = 0.35 * (fbm(Vec2::new(across * 9.0, t * 5.0 + fall.at.x), 2) - 0.5);
    let bulge = FALL_THICK * (1.0 - 4.0 * across * across);
    let wide = fall.width * (1.0 - 0.22 * down);
    let at = fall.at + ahead * (out + bulge * down.min(0.3) / 0.3) + ahead.perp() * across * wide;
    let height = fall.from.lerp(fall.to, down) + bulge * (1.0 - down) + uneven;
    Vec3::new(at.x, height, at.y)
}

/// Adds `fall` to `mesh`, its texture in metres, across and down it.
fn pour(mesh: &mut MeshBuilder, fall: &LavaFall) {
    let rows: Vec<Vec<(Vec3, Vec2)>> = (0..=FALL_ROWS)
        .scan(0.0, |run, row| {
            let t = |row: usize| row as f32 / FALL_ROWS as f32;
            if row > 0 {
                *run += fall_point(fall, t(row), 0.0).distance(fall_point(fall, t(row - 1), 0.0));
            }
            let along = *run;
            Some(
                (0..=FALL_COLUMNS)
                    .map(|column| {
                        let across = column as f32 / FALL_COLUMNS as f32 - 0.5;
                        (
                            fall_point(fall, t(row), across),
                            Vec2::new(across * fall.width, along),
                        )
                    })
                    .collect(),
            )
        })
        .collect();
    let ahead = forward(fall.heading);
    for pair in rows.windows(2) {
        for (a, b) in pair[0].windows(2).zip(pair[1].windows(2)) {
            mesh.quad(
                [a[0], b[0], b[1], a[1]],
                Vec3::new(ahead.x, 0.6, ahead.y),
                Color::WHITE,
            );
        }
    }
}

/// The lights of a circuit's lava on what passes by it: along its streams,
/// and at the foot of its falls.
pub fn lights(
    track: &Track,
    terrain: &Terrain,
    scenery: &Scenery,
    within: Option<Span>,
) -> Vec<Lamp> {
    let lap = track.lap_length();
    let wanted = |along: f32| within.is_none_or(|stretch| stretch.contains(along, lap));
    let every = (LIGHT_EVERY / track.step_length()).round().max(1.0) as usize;
    let lamp = |at: Vec3| Lamp {
        at,
        color: LIGHT,
        lumens: LUMENS * (0.8 + 0.4 * random01((at.x.abs() * 7.0 + at.z.abs() * 3.0) as u32)),
    };
    let streams = scenery.lava_streams.iter().flat_map(|stream| {
        course(track, terrain, scenery, stream)
            .into_iter()
            .step_by(every)
            .filter(|(index, ..)| wanted(*index as f32 * track.step_length()))
            .map(|(index, _, height)| {
                let at = track.offset_point(index, stream.side.sign() * stream.lateral);
                lamp(Vec3::new(at.x, height + LIGHT_OVER, at.y))
            })
            .collect::<Vec<_>>()
    });
    let falls = (scenery.lava_falls.iter())
        .map(|fall| lamp(fall_point(fall, 1.0, 0.0) + Vec3::Y * 2.0 * LIGHT_OVER));
    streams.chain(falls).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::circuits::data::parse;
    use crate::world::scenery::{Side, Soil, Water};
    use bevy::mesh::VertexAttributeValues;

    /// A volcano's land round the demo circuit, with a stream and a fall.
    fn a_volcano() -> (Track, Scenery) {
        let text = "(coast: Inland(rivers: []), hills: 5.0,
              greens: Countryside, grass_shade: 0.5,
              curbs: [(1.0, 0.0, 0.0), (1.0, 1.0, 1.0)], paving: Dirt(Slate),
              houses: (max: 0, paints: [], style: Cottage),
              lava_streams: [
                (span: Span(100.0, 260.0), side: Left, lateral: 24.0, width: 6.0)],
              lava_falls: [
                (at: (900.0, 0.0), heading: 0.0, width: 12.0, from: 40.0, to: 2.0, reach: 6.0)],
              soil: Basalt, sky: Volcano, water: Lava)";
        let scenery = parse::<Scenery>("volcano.ron", text).expect("it is a scenery");
        (Track::new(&crate::testing::demo_circuit().layout), scenery)
    }

    fn positions(mesh: MeshBuilder) -> Vec<Vec3> {
        match mesh.build().attribute(Mesh::ATTRIBUTE_POSITION) {
            Some(VertexAttributeValues::Float32x3(p)) => p.iter().map(|&p| p.into()).collect(),
            _ => panic!("the mesh has positions"),
        }
    }

    #[test]
    fn a_stream_runs_over_the_ground_beside_the_road_between_higher_banks() {
        let (track, scenery) = a_volcano();
        assert_eq!((scenery.soil, scenery.water), (Soil::Basalt, Water::Lava));
        let terrain = Terrain::new(&track, &scenery);
        let stream = scenery.lava_streams[0];
        assert_eq!(stream.side, Side::Left);
        let (mut run, mut banks) = (MeshBuilder::default(), MeshBuilder::default());
        lay_stream(&mut run, &mut banks, &track, &terrain, &scenery, &stream);
        let ends = 2.0 * STREAM_ENDS;
        for p in positions(run) {
            let at = Vec2::new(p.x, p.z);
            let nearest = track.nearest(at);
            let along = nearest.index as f32 * track.step_length();
            assert!(
                (20.0..28.0).contains(&nearest.distance),
                "{}",
                nearest.distance
            );
            if (100.0 + ends..260.0 - ends).contains(&along) {
                let over = p.y - terrain.height(at);
                assert!(
                    (0.05..3.0).contains(&over),
                    "{over} m over the ground at {along}"
                );
            }
        }
        // Its banks keep off the road's wall, and reach over the lava.
        let banks = positions(banks);
        for p in &banks {
            let distance = track.nearest(Vec2::new(p.x, p.z)).distance;
            assert!(distance > 17.0, "{distance}");
        }
        let course = course(&track, &terrain, &scenery, &stream);
        let (index, _, height) = course[course.len() / 2];
        let middle = track.offset_point(index, stream.lateral);
        let over = (banks.iter())
            .filter(|p| Vec2::new(p.x, p.z).distance(middle) < 6.0)
            .map(|p| p.y - height)
            .fold(f32::MIN, f32::max);
        assert!((0.2..1.0).contains(&over), "{over}");
        // At its ends it is under the ground: no edge of it is seen.
        for (index, _, height) in [course[0], course[course.len() - 1]] {
            let ground = terrain.height(track.offset_point(index, stream.lateral));
            assert!(height < ground - 0.3, "{height} {ground}");
        }
    }

    #[test]
    fn a_fall_comes_down_from_its_edge_to_its_foot_and_never_back_up() {
        let (_, scenery) = a_volcano();
        let fall = scenery.lava_falls[0];
        let ahead = forward(fall.heading);
        let mut before = f32::MAX;
        for k in 0..=20 {
            let p = fall_point(&fall, k as f32 / 20.0, 0.0);
            assert!(p.y < before + 0.8, "{k}: {} after {before}", p.y);
            before = p.y;
        }
        let foot = fall_point(&fall, 1.0, 0.0);
        let out = (Vec2::new(foot.x, foot.z) - fall.at).dot(ahead);
        assert!((out - fall.reach - FALL_THICK).abs() < 0.5, "{out}");
        assert!((foot.y - fall.to).abs() < 1.0, "{}", foot.y);
        let mut mesh = MeshBuilder::default();
        pour(&mut mesh, &fall);
        assert_eq!(positions(mesh).len() % 4, 0);
    }

    #[test]
    fn lava_lights_what_passes_by_it_and_mirrors_nothing() {
        let (track, scenery) = a_volcano();
        let terrain = Terrain::new(&track, &scenery);
        let all = lights(&track, &terrain, &scenery, None);
        // Every few metres along the stream, and one for the fall.
        let streamed = (160.0 / LIGHT_EVERY) as usize;
        assert!(
            (streamed..streamed + 4).contains(&all.len()),
            "{}",
            all.len()
        );
        let far = Span {
            from: 400.0,
            to: 500.0,
        };
        assert_eq!(lights(&track, &terrain, &scenery, Some(far)).len(), 1);
        assert!(!scenery.mirrors());
        assert!(crate::testing::demo_circuit().scenery.mirrors());
    }
}
