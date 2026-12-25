//! A circuit under the sea (see [`Sunken`]): the sea's surface over it, seen
//! from the air and from under the water, with the whirlpool its road may go
//! down round, and the water's own haze and light for each camera under it.
//!
//! The whirlpool is as deep as the road down it is at each distance from its
//! eye, so that the bikes ride on its wall.

use std::f32::consts::TAU;

use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::render::view::ColorGrading;
use bevy::shader::ShaderRef;

use super::scenery::{BridgeStyle, Scenery, SkyStyle, Span};
use super::sky::Palette;
use crate::circuits::{Circuits, CurrentCircuit};
use crate::geometry::smoothstep;
use crate::track::Track;

/// The sheet of its surface: how many slices it is cut in round its middle,
/// how far apart its rings are (m) out to past the whirlpool, how many times
/// as far each is from the next beyond, and how far out it goes (m).
const SLICES: usize = 288;
const RINGS: f32 = 5.0;
const WIDENING: f32 = 1.22;
const REACH: f32 = 7000.0;
/// How far past the first of the road down a whirlpool the sea begins to go
/// down (m), and how deep its throat is under the last of it (m), as far in
/// as that is from its eye.
const BRIM: f32 = 70.0;
const GULLET: f32 = 17.0;
/// How far under the road the water is (m), and from how far past its walls
/// to how far it goes back to its own shape.
const UNDER: f32 = 0.35;
const BESIDE: (f32, f32) = (2.0, 26.0);
/// The water's haze, just under its surface and in the deep, how deep that
/// is (m), and how far it is seen through in each (from, to).
const SHALLOW: Color = Color::srgb(0.16, 0.5, 0.58);
const DEEP: Color = Color::srgb(0.03, 0.15, 0.27);
const DEPTH: f32 = 64.0;
const CLEAR: [(f32, f32); 2] = [(20.0, 780.0), (8.0, 520.0)];
/// The light all round in the water: its colour, and how many times as bright
/// as the sky's in the air: the sun comes scattered through it, and what it
/// does not reach is not dark.
const SCATTERED: (Color, f32) = (Color::srgb(0.5, 0.86, 0.95), 2.4);
/// How far under it a camera is wholly in the water (m).
const SUNK: f32 = 0.6;

/// The shape of a sea's surface over a circuit.
#[derive(Clone, Debug)]
pub struct Surface {
    level: f32,
    whirlpool: Option<Whirlpool>,
}

#[derive(Clone, Debug)]
struct Whirlpool {
    span: Span,
    eye: Vec2,
    /// How far from the eye, and how high the road is there: from the
    /// nearest on.
    wall: Vec<(f32, f32)>,
}

impl Surface {
    /// How high it is where nothing draws it down (m).
    pub fn level(&self) -> f32 {
        self.level
    }

    pub fn over(track: &Track, scenery: &Scenery) -> Option<Self> {
        let sunken = scenery.sunken?;
        Some(Self {
            level: sunken.surface,
            whirlpool: sunken.whirlpool.map(|span| Whirlpool::down(track, span)),
        })
    }

    /// The point it is drawn round.
    fn middle(&self, track: &Track) -> Vec2 {
        match &self.whirlpool {
            Some(whirlpool) => whirlpool.eye,
            None => track.centerline().iter().sum::<Vec2>() / track.sample_count() as f32,
        }
    }

    /// How far from its middle the whirlpool goes (m).
    fn rim(&self) -> f32 {
        (self.whirlpool.as_ref())
            .and_then(|whirlpool| whirlpool.wall.last())
            .map_or(0.0, |&(far, _)| far + BRIM)
    }

    /// How high it is at `point`.
    pub fn height(&self, track: &Track, point: Vec2) -> f32 {
        let Some(whirlpool) = &self.whirlpool else {
            return self.level;
        };
        let far = point.distance(whirlpool.eye);
        if far >= self.rim() {
            return self.level;
        }
        let own = whirlpool.height(far, self.level);
        // Along the road down it, just under the road, banked as it is.
        let lap = track.lap_length();
        let on = track.nearest_of(point, |here| {
            whirlpool.span.contains(track.along(here), lap)
        });
        let Some(on) = on else {
            return own;
        };
        let past = on.distance - track.wall();
        let near = 1.0 - smoothstep(BESIDE.0, BESIDE.1, past);
        own.lerp(track.height_beside(&on) - UNDER, near)
    }
}

impl Whirlpool {
    /// The one the road goes down round along `span`: its eye is the middle
    /// of the last bend of it, its nearest.
    fn down(track: &Track, span: Span) -> Self {
        let lap = track.lap_length();
        let long = span.length(lap);
        let at = |share: f32| {
            let index = track.index_at(span.from + share * long);
            let point = track.centerline()[index];
            (point, track.elevations()[index])
        };
        let eye = middle_of(at(0.8).0, at(0.88).0, at(0.96).0);
        let steps = (long / 8.0) as usize;
        let mut wall: Vec<(f32, f32)> = (0..=steps)
            .map(|k| at(k as f32 / steps as f32))
            .map(|(point, height)| (point.distance(eye), height))
            .collect();
        wall.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Never lower farther out.
        let mut high = f32::MIN;
        for (_, height) in &mut wall {
            high = high.max(*height);
            *height = high;
        }
        Self { span, eye, wall }
    }

    /// How high its wall is `far` from its eye, in a sea at `level`.
    fn height(&self, far: f32, level: f32) -> f32 {
        let (first, last) = (self.wall[0], self.wall[self.wall.len() - 1]);
        if far <= first.0 {
            // Ever steeper to its throat.
            let into = 1.0 - far / first.0.max(1.0);
            return first.1 - GULLET * (0.35 * into + 0.65 * into.powi(3));
        }
        if far >= last.0 {
            return last.1.lerp(level, smoothstep(0.0, BRIM, far - last.0));
        }
        let next = self.wall.partition_point(|&(at, _)| at < far).max(1);
        let ((a, low), (b, high)) = (self.wall[next - 1], self.wall[next]);
        low.lerp(high, (far - a) / (b - a).max(1e-3)).min(level)
    }
}

/// The middle of the circle through three points.
fn middle_of(a: Vec2, b: Vec2, c: Vec2) -> Vec2 {
    let (u, v) = (b - a, c - a);
    let twice = 2.0 * u.perp_dot(v);
    if twice.abs() < 1e-3 {
        return b;
    }
    let (uu, vv) = (u.length_squared(), v.length_squared());
    a + Vec2::new(v.y * uu - u.y * vv, u.x * vv - v.x * uu) / twice
}

/// How the surface looks (see `deep.wgsl`).
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct SurfaceMaterial {
    /// xy: the whirlpool's eye; z: how far its rim is from it (none: no
    /// whirlpool); w: how high the sea is.
    #[uniform(0)]
    pub eye: Vec4,
    /// xyz: towards the sun; w: how strong its light is.
    #[uniform(0)]
    pub sun: Vec4,
    /// The sky overhead, at the horizon, and the sunlight (linear).
    #[uniform(0)]
    pub zenith: Vec4,
    #[uniform(0)]
    pub horizon: Vec4,
    #[uniform(0)]
    pub sunlight: Vec4,
    /// The water, seen into from the air.
    #[uniform(0)]
    pub water: Vec4,
}

impl SurfaceMaterial {
    pub fn new(surface: &Surface, track: &Track, sky: SkyStyle) -> Self {
        let palette = Palette::of(sky);
        let (zenith, horizon, sunlight) = palette.over_water();
        Self {
            eye: (surface.middle(track))
                .extend(surface.rim())
                .extend(surface.level),
            sun: palette.sun_direction().extend(1.0),
            zenith: zenith.extend(1.0),
            horizon: horizon.extend(1.0),
            sunlight: sunlight.extend(1.0),
            water: Color::srgb(0.03, 0.27, 0.36).to_linear().to_vec4(),
        }
    }
}

impl Material for SurfaceMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://motorust_engine/world/deep.wgsl".into()
    }

    fn enable_prepass() -> bool {
        false
    }

    // Seen from either side.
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

/// The surface's sheet, facing up: rings round its middle, close together
/// over the whirlpool and ever wider out to the horizon.
pub fn surface_mesh(surface: &Surface, track: &Track) -> Mesh {
    let middle = surface.middle(track);
    let mut rings = vec![0.0];
    let mut step = RINGS;
    while let Some(&far) = rings.last()
        && far < REACH
    {
        if far > surface.rim() {
            step *= WIDENING;
        }
        rings.push(far + step);
    }
    let mut positions = Vec::with_capacity(rings.len() * SLICES);
    for &far in &rings {
        for slice in 0..SLICES {
            let point = middle + Vec2::from_angle(TAU * slice as f32 / SLICES as f32) * far;
            positions.push([point.x, surface.height(track, point), point.y]);
        }
    }
    let mut indices = Vec::with_capacity(rings.len() * SLICES * 6);
    for ring in 1..rings.len() {
        for slice in 0..SLICES {
            let next = (slice + 1) % SLICES;
            let [a, b, c, d] = [
                (ring - 1, slice),
                (ring, slice),
                (ring, next),
                (ring - 1, next),
            ]
            .map(|(ring, slice)| (ring * SLICES + slice) as u32);
            indices.extend([a, c, b, a, d, c]);
        }
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_indices(Indices::U32(indices));
    mesh.compute_smooth_normals();
    mesh
}

/// The surface over a circuit under the sea, to be put in the world.
pub fn sheet(
    mesh: Handle<Mesh>,
    material: Handle<SurfaceMaterial>,
) -> (Mesh3d, MeshMaterial3d<SurfaceMaterial>, NotShadowCaster) {
    (Mesh3d(mesh), MeshMaterial3d(material), NotShadowCaster)
}

/// How deep under the surface something at `at` is (m); out of the water, or
/// where there is none over the circuit, nought or less.
pub fn depth(surface: Option<&Surface>, track: &Track, at: Vec3) -> f32 {
    surface.map_or(-1.0, |surface| surface.height(track, at.xz()) - at.y)
}

/// What a camera was before it went under: how far it saw and its grade.
pub struct Dry {
    camera: Entity,
    far: f32,
    grading: ColorGrading,
}

/// Under the water its haze closes in on each camera, bluer and darker the
/// deeper, the light loses its red, and nothing past the haze is drawn.
#[allow(clippy::type_complexity)]
pub fn sink(
    mut commands: Commands,
    (current, circuits, track): (Res<CurrentCircuit>, Res<Circuits>, Res<Track>),
    sky: Option<Res<GlobalAmbientLight>>,
    mut surface: Local<Option<Surface>>,
    mut under: Local<Vec<Dry>>,
    mut cameras: Query<(
        Entity,
        &GlobalTransform,
        &mut Camera,
        &mut DistanceFog,
        &mut Projection,
        Option<&mut ColorGrading>,
    )>,
) {
    let scenery = &circuits.get(*current).scenery;
    if track.is_changed() || current.is_changed() {
        *surface = Surface::over(&track, scenery);
        // (The sky has just been lit for all of them.)
        for (camera, _, mut seen, _, mut projection, _) in &mut cameras {
            seen.clear_color = ClearColorConfig::Default;
            commands.entity(camera).remove::<AmbientLight>();
            if let Some(place) = under.iter().position(|dry| dry.camera == camera)
                && let Projection::Perspective(perspective) = projection.as_mut()
            {
                perspective.far = under.swap_remove(place).far;
            }
        }
        under.clear();
    }
    if surface.is_none() && under.is_empty() {
        return;
    }
    let (air, clear) = Palette::of(scenery.sky).haze();
    for (camera, at, mut seen, mut fog, mut projection, grading) in &mut cameras {
        let deep = depth(surface.as_ref(), &track, at.translation());
        let was = under.iter().position(|dry| dry.camera == camera);
        if deep <= 0.0 {
            let Some(place) = was else {
                continue;
            };
            let dry = under.swap_remove(place);
            if let Projection::Perspective(perspective) = projection.as_mut() {
                perspective.far = dry.far;
            }
            if let Some(mut grading) = grading {
                *grading = dry.grading;
            }
            seen.clear_color = ClearColorConfig::Default;
            commands.entity(camera).remove::<AmbientLight>();
            fog.color = air;
            fog.falloff = FogFalloff::Linear {
                start: clear.0,
                end: clear.1,
            };
            continue;
        }
        if was.is_none()
            && let Projection::Perspective(perspective) = projection.as_ref()
        {
            under.push(Dry {
                camera,
                far: perspective.far,
                grading: grading.as_deref().cloned().unwrap_or_default(),
            });
            if let Some(sky) = &sky {
                commands.entity(camera).insert(AmbientLight {
                    color: SCATTERED.0,
                    brightness: SCATTERED.1 * sky.brightness,
                    ..default()
                });
            }
        }
        let down = (deep / DEPTH).clamp(0.0, 1.0);
        let end = CLEAR[0].1.lerp(CLEAR[1].1, down);
        if let Projection::Perspective(perspective) = projection.as_mut() {
            perspective.far = end + 20.0;
        }
        if let Some(mut grading) = grading
            && let Some(dry) = under.iter().find(|dry| dry.camera == camera)
        {
            *grading = drowned(&dry.grading, (deep / SUNK).min(1.0));
        }
        fog.color = SHALLOW.mix(&DEEP, down.sqrt());
        // (Past what is drawn, the same haze, not the sky.)
        seen.clear_color = ClearColorConfig::Custom(fog.color);
        fog.falloff = FogFalloff::Linear {
            start: CLEAR[0].0.lerp(CLEAR[1].0, down),
            end,
        };
    }
    under.retain(|dry| cameras.contains(dry.camera));
}

/// The grade under water, `share` of it over a dry one.
fn drowned(dry: &ColorGrading, share: f32) -> ColorGrading {
    let mut grading = dry.clone();
    grading.global.temperature = dry.global.temperature.lerp(-0.045, share);
    grading.global.tint = dry.global.tint.lerp(-0.012, share);
    grading
}

/// Whether the lap is on the water itself `along` it, up on the surface.
pub fn on_the_surface(scenery: &Scenery, along: f32, lap: f32) -> bool {
    (scenery.bridges.iter())
        .any(|bridge| bridge.style == BridgeStyle::Water && bridge.span.contains(along, lap))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::circuits::data::parse;

    /// A lap down round a whirlpool: a spiral of one turn and a way back.
    fn down_a_whirlpool() -> (Track, Scenery) {
        let mut layout = crate::testing::motocross_oval(&[]);
        let spiral = (0..14).map(|k| {
            let turn = TAU * k as f32 / 13.0;
            Vec2::from_angle(turn) * (300.0 - 110.0 * k as f32 / 13.0)
        });
        let back = [
            Vec2::new(230.0, 160.0),
            Vec2::new(330.0, 330.0),
            Vec2::new(520.0, 260.0),
            Vec2::new(460.0, 40.0),
            Vec2::new(380.0, -60.0),
        ];
        let points: Vec<Vec2> = spiral.chain(back).collect();
        layout.control_points = Box::leak(points.into_boxed_slice());
        let lap = Track::new(&layout).lap_length();
        layout.elevation = Box::leak(Box::new([(0.0, 60.0), (0.55 * lap, 20.0), (lap, 60.0)]));
        let track = Track::new(&layout);
        let to = 0.5 * lap;
        let text = format!(
            "(coast: Inland(rivers: []), hills: 5.0,
              sunken: Some((surface: 60.0, whirlpool: Some(Span(20.0, {to:.1})))),
              bridges: [(span: Span(20.0, {to:.1}), style: Water)],
              greens: Countryside, curbs: [(1.0, 1.0, 1.0), (0.5, 0.5, 0.5)], grass_shade: 1.0, houses: (max: 0, paints: [], style: Cottage), soil: Seabed, sky: GoldenHour, water: Sea)"
        );
        (
            track,
            parse("deep.ron", String::leak(text)).expect("its scenery"),
        )
    }

    #[test]
    fn the_middle_of_a_circle_through_three_points() {
        let at = |turn: f32| Vec2::new(3.0, -4.0) + 7.0 * Vec2::from_angle(turn);
        assert!(middle_of(at(0.1), at(1.0), at(2.4)).distance(Vec2::new(3.0, -4.0)) < 1e-3);
    }

    #[test]
    fn a_whirlpool_is_as_deep_as_the_road_down_it() {
        let (track, scenery) = down_a_whirlpool();
        let surface = Surface::over(&track, &scenery).expect("a sea over it");
        let span = scenery.sunken.unwrap().whirlpool.unwrap();
        let mut along = span.from;
        while along < span.to {
            let index = track.index_at(along);
            for lateral in [-0.9, 0.0, 0.9] {
                let road = track.surface_point(index, lateral * track.wall());
                let water = surface.height(&track, road.xz());
                assert!(
                    (road.y - water - UNDER).abs() < 0.4,
                    "{along}: {road}, {water}"
                );
            }
            along += 25.0;
        }
        // Level far out, and its throat under all of the road.
        assert_eq!(surface.height(&track, Vec2::new(-900.0, 40.0)), 60.0);
        let eye = surface.middle(&track);
        assert!(surface.height(&track, eye) < 20.0);
    }

    #[test]
    fn its_sheet_faces_up_and_goes_out_to_the_horizon() {
        let (track, scenery) = down_a_whirlpool();
        let surface = Surface::over(&track, &scenery).expect("a sea over it");
        let mesh = surface_mesh(&surface, &track);
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(normals)) =
            mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
        else {
            panic!("it has normals");
        };
        assert!(normals.iter().skip(SLICES).all(|normal| normal[1] > 0.2));
        assert!(mesh.count_vertices() < 60_000);
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(points)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("it has points");
        };
        let far = points.iter().map(|p| p[0].hypot(p[2])).fold(0.0, f32::max);
        assert!(far > REACH - 500.0, "{far}");
    }

    #[test]
    fn what_is_under_the_surface_is_deep_in_the_water() {
        let (track, scenery) = down_a_whirlpool();
        let surface = Surface::over(&track, &scenery);
        let at = |y: f32| depth(surface.as_ref(), &track, Vec3::new(-900.0, y, 40.0));
        assert_eq!((at(50.0), at(65.0)), (10.0, -5.0));
        assert!(depth(None, &track, Vec3::ZERO) < 0.0);
    }

    #[test]
    fn no_hill_stands_beside_a_road_up_through_the_water() {
        let (track, scenery) = down_a_whirlpool();
        let terrain = crate::world::terrain::Terrain::new(&track, &scenery);
        let span = scenery.sunken.unwrap().whirlpool.unwrap();
        for share in [0.4, 0.5, 0.6] {
            let index = track.index_at(span.from.lerp(span.to, share));
            // (Out from the eye, where no other road is near.)
            for out in [30.0, 60.0, 90.0, 120.0] {
                let point = track.offset_point(index, -out);
                let ground = terrain.height(point);
                assert!(ground < 14.0, "{share}, {out} m out: {ground}");
            }
        }
    }
}
