//! The speed blur (Options > Graphics > Road blur): as a bike goes fast,
//! the road it has just ridden over, under it in its rider's camera's
//! picture, blurs in streaks towards where the road ahead vanishes, more
//! the lower; over the bike and on the bike itself it
//! stays sharp. One pass over the picture, after the edges are smoothed,
//! as Bevy's FXAA is drawn: a few samples of each pixel taken towards the
//! vanishing point, more and further apart the faster and the lower.
//! Only the road blurs, between its edges: the ground beside it, what is
//! far under it (a valley, from a bridge or the top of a wall) and what
//! stands on it (the bikes riding beside and a little behind, which go as
//! fast) stay sharp, and none of it is smeared over the road round it. The
//! pass reads how far each pixel is from the camera (the depth the picture
//! was drawn with, made readable for it: no scene drawn twice), so it knows
//! where in the world it is: whether on the road, told by its edges every
//! few metres round the bike as it bends, climbs and banks ([`Footing`]),
//! and whether on one of the bikes nearest the camera, each by its own shape
//! as it leans ([`BikeShape`]), down to where its tyres touch the road. It
//! costs the same whatever the circuit: a fraction of a millisecond at
//! 1080p. On the web (WebGL 2, which cannot read a multisampled depth) it
//! takes the road to be where it would be seen with nothing before it.
//!
//! With the screen split, both cameras draw into one picture: each one's
//! pass blurs only its own part of it (its viewport, see [`SpeedBlur`]),
//! and copies the rest as it is. Its settings for each camera are in one
//! buffer, at an offset each; the bind group is made each frame, so it
//! always binds the buffer as it is (Bevy's own `FullscreenMaterial` keeps
//! its bind groups while the textures last, and when a second camera makes
//! the buffer grow it binds the old one, and the GPU stops the game).

use bevy::anti_alias::{fxaa::fxaa, smaa::smaa};
use bevy::asset::{embedded_asset, load_embedded_asset};
use bevy::core_pipeline::FullscreenShader;
use bevy::core_pipeline::schedule::{Core3d, Core3dSystems};
use bevy::ecs::query::QueryItem;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::render::extract_component::{
    ComponentUniforms, DynamicUniformIndex, ExtractComponent, ExtractComponentPlugin,
    UniformComponentPlugin,
};
use bevy::render::render_resource::binding_types::{
    sampler, texture_2d, texture_depth_2d, texture_depth_2d_multisampled, uniform_buffer,
};
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, CachedRenderPipelineId,
    ColorTargetState, ColorWrites, FilterMode, FragmentState, Operations, PipelineCache,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipelineDescriptor, Sampler,
    SamplerBindingType, SamplerDescriptor, ShaderStages, ShaderType, SpecializedRenderPipeline,
    SpecializedRenderPipelines, TextureFormat, TextureSampleType, TextureUsages,
};
use bevy::render::renderer::{RenderContext, RenderDevice, ViewQuery};
use bevy::render::sync_component::SyncComponent;
use bevy::render::view::{ExtractedView, Msaa, ViewDepthTexture, ViewTarget};
use bevy::render::{GpuResourceAppExt, Render, RenderApp, RenderStartup, RenderSystems};
use bevy::shader::Shader;
use bevy::transform::TransformSystems;

use super::ChaseCamera;
use crate::bike::BikeState;
use crate::bike::model::{BikeFrame, Geometry};
use crate::circuits::{Circuits, CurrentCircuit};
use crate::geometry::smoothstep;
use crate::menu::GameState;
use crate::settings::Settings;
use crate::track::{SAMPLE_SPACING, SURFACE_Y, Track};
use crate::world::road::road_edges;
use crate::world::scenery::Scenery;

pub(super) struct SpeedBlurPlugin;

impl Plugin for SpeedBlurPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (
                aim_speed_blur
                    .after(TransformSystems::Propagate)
                    .after(bevy::camera::CameraUpdateSystems),
                read_depth,
            ),
        );
        // Its pass only where the world is drawn (not in the tests' apps).
        if app.get_sub_app(RenderApp).is_none() {
            return;
        }
        embedded_asset!(app, "speed_blur.wgsl");
        app.add_plugins((
            ExtractComponentPlugin::<SpeedBlur>::default(),
            UniformComponentPlugin::<SpeedBlur>::default(),
        ));
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_gpu_resource::<SpecializedRenderPipelines<BlurPipeline>>()
            .add_systems(RenderStartup, make_pipeline)
            .add_systems(Render, specialize.in_set(RenderSystems::Prepare))
            // After the edges are smoothed (blurring first would leave them
            // to sharpen again).
            .add_systems(
                Core3d,
                speed_blur
                    .after(fxaa)
                    .after(smaa)
                    .in_set(Core3dSystems::PostProcess),
            );
    }
}

/// The share of the bike's top speed the picture starts to blur at; it
/// blurs most at the top speed.
const FROM_SPEED: f32 = 0.45;
/// How far ahead the point the road vanishes at is taken (m): far enough
/// to be where the camera's view of it ends.
const VANISHING: f32 = 2000.0;
/// How high over the bike's origin the middle of the bike and rider is
/// (m), kept sharp.
const RIDER: f32 = 0.8;
/// How many bikes the shader keeps sharp by their shape, the nearest the
/// camera (as many as the grid has places), and how far from it (m): past
/// that they are drawn over the rider's own, not under it, where nothing
/// blurs.
pub const SHAPES: usize = 8;
const SHAPES_REACH: f32 = 40.0;
/// Whether the pass reads the depth: not on the web (see the module's
/// notes).
const READS_DEPTH: bool = !cfg!(target_arch = "wasm32");

/// The speed blur of a rider's camera, as the shader takes it
/// (`speed_blur.wgsl`): where it draws, where the road ahead vanishes and
/// the bike is, and how much it blurs. Each camera that follows a bike has
/// one (required by [`ChaseCamera`]), aimed every frame
/// ([`aim_speed_blur`]); while it does not blur, no pass is drawn for it.
#[derive(Component, Clone, Copy, Default, Debug, ShaderType)]
pub struct SpeedBlur {
    /// The part of the picture its camera draws: its corner and its size,
    /// in pixels.
    pub viewport: Vec4,
    /// Where the road ahead vanishes, and where the bike is, across and
    /// down the viewport (0 to 1).
    pub center: Vec2,
    pub keep: Vec2,
    /// How much it blurs: none at 0, most at 1.
    pub strength: f32,
    /// The viewport's width over its height.
    pub aspect: f32,
    /// How many of [`Self::bikes`] there are.
    pub count: u32,
    /// To a whole number of 16 bytes, as WebGL wants its uniforms.
    padding: f32,
    /// From the camera's clip space (across and up its viewport, -1 to 1,
    /// and the depth) to the world.
    pub world_from_clip: Mat4,
    /// The road under the bike, as far as it blurs (see [`Footing`]).
    pub road_from_world: Mat4,
    pub sections: [Vec4; SECTIONS],
    /// The bikes nearest the camera, the rider's own among them, nearest
    /// first: all of each stays sharp, down to its tyres on the road.
    pub bikes: [BikeShape; SHAPES],
}

/// In how many places round the bike the shader is told where the road's
/// edges are, and how far apart (m; `SPACING` in `speed_blur.wgsl`): as far
/// ahead of it as behind it, past where the camera sees the road under it.
pub const SECTIONS: usize = 16;
const SPACING: f32 = 2.0;
/// How far behind the bike section `k` is (m), ahead of it if negative.
fn section_back(k: usize) -> f32 {
    (k as f32 - (SECTIONS - 1) as f32 / 2.0) * SPACING
}
/// Up in a tube, how far to either side of the bike the road blurs (m), if
/// it is not off the plane under it before.
const TUBE_HALF: f32 = 5.0;

/// The road round a bike as the shader takes it (`on_road` in
/// `speed_blur.wgsl`): from the world to a frame on it under the bike
/// (across it to the right, up, and back along it), and in that frame, at
/// each of the [`SECTIONS`], how far across and how high its left edge is,
/// and its right one.
#[derive(Clone, Copy, Debug)]
pub struct Footing {
    pub road_from_world: Mat4,
    pub sections: [Vec4; SECTIONS],
}

impl Footing {
    /// A road that goes on straight, or curls up with a `radius`, under a
    /// bike at `bike`: `ahead` and `up` are its way on and up off it (unit
    /// vectors), and `edges` how far it goes to the left and to the right of
    /// the bike (m).
    fn straight(bike: Vec3, ahead: Vec3, up: Vec3, edges: [f32; 2], radius: f32) -> Self {
        let frame = Transform::from_translation(bike).looking_to(ahead, up);
        let sections = std::array::from_fn(|k| {
            let height = section_back(k).powi(2) / (2.0 * radius);
            Vec4::new(-edges[0], height, edges[1], height)
        });
        Self {
            road_from_world: frame.to_matrix().inverse(),
            sections,
        }
    }

    /// The road of `track` under a bike at `bike`, as it is drawn on a
    /// circuit of this `scenery`: `None` where it is curled up into a tube.
    pub fn on(track: &Track, scenery: &Scenery, bike: Vec3) -> Option<Self> {
        let edges = |road, index| road_edges(track, scenery, road, index);
        Self::between(track, bike, edges)
    }

    /// The same, with the edges of each road at each point as `edges` tells
    /// them ([`road_edges`]).
    fn between(
        track: &Track,
        bike: Vec3,
        mut edges: impl FnMut(usize, usize) -> [f32; 2],
    ) -> Option<Self> {
        let mut nearest = track.nearest_at(bike.xz(), bike.y);
        // A road off the lap begins on it: while still on the lap's asphalt,
        // the lap, whose road goes on behind the bike too.
        if nearest.road != 0
            && let Some(lap) = track.on_the_lap_at(bike.xz(), bike.y)
        {
            nearest = lap;
        }
        let line = track.road(nearest.road);
        if nearest.road == 0 && line.roll_at(nearest.index) > 1e-5 {
            return None;
        }
        let (_, heading) = line.pose_at(nearest.index);
        let level = track.height_beside(&nearest) + SURFACE_Y;
        let frame = Transform::from_xyz(bike.x, level, bike.z)
            .with_rotation(Quat::from_rotation_y(heading));
        let road_from_world = frame.to_matrix().inverse();
        // Its edges at each point of its centre line near the bike, those
        // ahead first.
        let reach = (section_back(SECTIONS - 1) / SAMPLE_SPACING * 1.5).ceil() as isize;
        let count = line.sample_count() as isize;
        let points: Vec<[Vec3; 2]> = (-reach..=reach)
            .rev()
            .filter_map(|k| {
                let index = nearest.index as isize + k;
                let index = match line.is_closed() {
                    true => index.rem_euclid(count),
                    false => Some(index).filter(|index| (0..count).contains(index))?,
                } as usize;
                let [left, right] = edges(nearest.road, index);
                Some([left, -right].map(|lateral| {
                    let point = track.surface_point_on(nearest.road, index, lateral);
                    road_from_world.transform_point3(point + Vec3::Y * SURFACE_Y)
                }))
            })
            .collect();
        // Where each goes past each section, the nearest the bike if it
        // turns back on itself; its last point, past its ends.
        let edge_at = |side: usize, back: f32| {
            let crossing = points
                .windows(2)
                .filter_map(|pair| {
                    let (a, b) = (pair[0][side], pair[1][side]);
                    (a.z <= back && back <= b.z).then(|| {
                        let share = (back - a.z) / (b.z - a.z).max(1e-4);
                        a.lerp(b, share)
                    })
                })
                .min_by(|a, b| a.x.abs().total_cmp(&b.x.abs()));
            let ends = [points[0][side], points[points.len() - 1][side]];
            crossing.unwrap_or(ends[usize::from(back > 0.0)])
        };
        let sections = std::array::from_fn(|k| {
            let [left, right] = [0, 1].map(|side| edge_at(side, section_back(k)));
            Vec4::new(left.x, left.y, right.x, right.y)
        });
        Some(Self {
            road_from_world,
            sections,
        })
    }
}

/// The circuit being raced on.
#[derive(SystemParam)]
struct Raced<'w> {
    track: Option<Res<'w, Track>>,
    circuits: Option<Res<'w, Circuits>>,
    current: Option<Res<'w, CurrentCircuit>>,
}

impl Raced<'_> {
    fn scenery(&self) -> Option<&Scenery> {
        let circuits = self.circuits.as_ref()?;
        Some(&circuits.get(**self.current.as_ref()?).scenery)
    }

    /// Whether it, or how it looks, has changed since the last frame.
    fn is_new(&self) -> bool {
        self.track.as_ref().is_some_and(|track| track.is_changed())
            || (self.circuits.as_ref()).is_some_and(|circuits| circuits.is_changed())
            || (self.current.as_ref()).is_some_and(|current| current.is_changed())
    }
}

/// The edges of the roads already looked for ([`road_edges`]: where a
/// circuit forks, too much to look for all those round the bike every
/// frame), by road and point.
#[derive(Default)]
struct EdgesFound(Vec<Vec<Option<[f32; 2]>>>);

impl EdgesFound {
    fn at(&mut self, track: &Track, scenery: &Scenery, road: usize, index: usize) -> [f32; 2] {
        if self.0.is_empty() {
            self.0 = (0..=track.side_roads().len())
                .map(|road| vec![None; track.road(road).sample_count()])
                .collect();
        }
        *self.0[road][index].get_or_insert_with(|| road_edges(track, scenery, road, index))
    }
}

/// A bike as the shader keeps it sharp (`in_bike` in `speed_blur.wgsl`):
/// where it is drawn, as it leans and lifts a wheel, and how long it is.
#[derive(Clone, Copy, Default, Debug, PartialEq, ShaderType)]
pub struct BikeShape {
    /// From the world to the bike's frame (see [`BikeFrame`]).
    pub local_from_world: Mat4,
    /// How far the bike reaches ahead of its frame's origin, to the front
    /// of its front tyre, and behind it, to the back of its rear one, and
    /// how far under it its wheels hang, flying (m); the last unused.
    pub reach: Vec4,
}

impl BikeShape {
    /// The bike drawn in `frame` (its [`BikeFrame`]'s), with `geometry`,
    /// its wheels `hanging` so far under it (m).
    pub fn of(frame: &GlobalTransform, geometry: &Geometry, hanging: f32) -> Self {
        Self {
            local_from_world: frame.to_matrix().inverse(),
            reach: Vec4::new(
                -geometry.front_axle.z + geometry.front_radius,
                geometry.rear_axle.z + geometry.rear_radius,
                hanging.max(0.0),
                0.0,
            ),
        }
    }
}

impl SyncComponent for SpeedBlur {
    type Target = SpeedBlur;
}

impl ExtractComponent for SpeedBlur {
    type QueryData = &'static SpeedBlur;
    type QueryFilter = With<Camera>;
    type Out = SpeedBlur;

    /// Only while it blurs: otherwise its pass is not drawn.
    fn extract_component(blur: QueryItem<'_, '_, Self::QueryData>) -> Option<Self::Out> {
        (blur.strength > 0.0).then_some(*blur)
    }
}

/// How the pass reads the depth of a camera's picture: not at all (on the
/// web), or one sample a pixel, or one of the several a pixel has.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Depth {
    Off,
    Single,
    Multisampled,
}

impl Depth {
    pub(super) fn of(msaa: &Msaa) -> Self {
        if !READS_DEPTH {
            Depth::Off
        } else if msaa.samples() > 1 {
            Depth::Multisampled
        } else {
            Depth::Single
        }
    }
}

/// The speed blur's pipeline: the picture, its sampler and the settings of
/// each camera, at an offset each, and the depth (a layout for each way of
/// reading it, see [`Depth`]).
#[derive(Resource)]
pub(super) struct BlurPipeline {
    layouts: [BindGroupLayoutDescriptor; 3],
    sampler: Sampler,
    fullscreen_shader: FullscreenShader,
    shader: Handle<Shader>,
}

fn make_pipeline(
    mut commands: Commands,
    render_device: Res<RenderDevice>,
    fullscreen_shader: Res<FullscreenShader>,
    asset_server: Res<AssetServer>,
) {
    let picture = || {
        (
            texture_2d(TextureSampleType::Float { filterable: true }),
            sampler(SamplerBindingType::Filtering),
            uniform_buffer::<SpeedBlur>(true),
        )
    };
    let stages = ShaderStages::FRAGMENT;
    let layouts = [
        BindGroupLayoutDescriptor::new(
            "speed_blur_layout",
            &BindGroupLayoutEntries::sequential(stages, picture()),
        ),
        BindGroupLayoutDescriptor::new(
            "speed_blur_depth_layout",
            &BindGroupLayoutEntries::sequential(stages, {
                let (a, b, c) = picture();
                (a, b, c, texture_depth_2d())
            }),
        ),
        BindGroupLayoutDescriptor::new(
            "speed_blur_multisampled_depth_layout",
            &BindGroupLayoutEntries::sequential(stages, {
                let (a, b, c) = picture();
                (a, b, c, texture_depth_2d_multisampled())
            }),
        ),
    ];
    let sampler = render_device.create_sampler(&SamplerDescriptor {
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..default()
    });
    commands.insert_resource(BlurPipeline {
        layouts,
        sampler,
        fullscreen_shader: fullscreen_shader.clone(),
        shader: load_embedded_asset!(asset_server.as_ref(), "speed_blur.wgsl"),
    });
}

impl BlurPipeline {
    fn layout(&self, depth: Depth) -> &BindGroupLayoutDescriptor {
        &self.layouts[depth as usize]
    }
}

impl SpecializedRenderPipeline for BlurPipeline {
    /// The format of the picture it draws into, and how it reads the depth.
    type Key = (TextureFormat, Depth);

    fn specialize(&self, (format, depth): Self::Key) -> RenderPipelineDescriptor {
        let shader_defs = match depth {
            Depth::Off => vec![],
            Depth::Single => vec!["DEPTH".into()],
            Depth::Multisampled => vec!["DEPTH".into(), "DEPTH_MULTISAMPLED".into()],
        };
        RenderPipelineDescriptor {
            label: Some("speed_blur".into()),
            layout: vec![self.layout(depth).clone()],
            vertex: self.fullscreen_shader.to_vertex_state(),
            fragment: Some(FragmentState {
                shader: self.shader.clone(),
                shader_defs,
                targets: vec![Some(ColorTargetState {
                    format,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
                ..default()
            }),
            ..default()
        }
    }
}

/// The pipeline a camera's speed blur is drawn with, and how it reads the
/// depth.
#[derive(Component)]
pub(super) struct BlurPipelineId(CachedRenderPipelineId, Depth);

/// The pipeline for each camera that blurs, for the picture it draws into.
fn specialize(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    mut pipelines: ResMut<SpecializedRenderPipelines<BlurPipeline>>,
    pipeline: Res<BlurPipeline>,
    views: Query<(Entity, &ExtractedView, &Msaa), With<SpeedBlur>>,
) {
    for (entity, view, msaa) in &views {
        let depth = Depth::of(msaa);
        let id = pipelines.specialize(&cache, &pipeline, (view.target_format, depth));
        commands.entity(entity).insert(BlurPipelineId(id, depth));
    }
}

/// A camera's speed blur, drawn from its picture into the other one (see
/// the module's notes for why its bind group is made every time). Only
/// while it blurs: then it has its [`SpeedBlur`] (and its offset among the
/// cameras' settings this frame).
pub(super) fn speed_blur(
    view: ViewQuery<(
        &ViewTarget,
        &BlurPipelineId,
        &SpeedBlur,
        &DynamicUniformIndex<SpeedBlur>,
        &ViewDepthTexture,
    )>,
    pipeline: Res<BlurPipeline>,
    cache: Res<PipelineCache>,
    uniforms: Res<ComponentUniforms<SpeedBlur>>,
    mut ctx: RenderContext,
) {
    let (target, id, _, index, depth) = view.into_inner();
    let Some(render_pipeline) = cache.get_render_pipeline(id.0) else {
        return;
    };
    let Some(settings) = uniforms.uniforms().binding() else {
        return;
    };
    let post_process = target.post_process_write();
    let layout = cache.get_bind_group_layout(pipeline.layout(id.1));
    let bind_group = if id.1 == Depth::Off {
        ctx.render_device().create_bind_group(
            "speed_blur_bind_group",
            &layout,
            &BindGroupEntries::sequential((post_process.source, &pipeline.sampler, settings)),
        )
    } else {
        ctx.render_device().create_bind_group(
            "speed_blur_bind_group",
            &layout,
            &BindGroupEntries::sequential((
                post_process.source,
                &pipeline.sampler,
                settings,
                depth.view(),
            )),
        )
    };
    let mut pass = ctx
        .command_encoder()
        .begin_render_pass(&RenderPassDescriptor {
            label: Some("speed_blur"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: post_process.destination,
                depth_slice: None,
                resolve_target: None,
                ops: Operations::default(),
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    pass.set_pipeline(render_pipeline);
    pass.set_bind_group(0, &bind_group, &[index.index()]);
    pass.draw(0..3, 0..1);
}

/// How much the picture blurs at `speed`, a share of the bike's top speed:
/// none up to [`FROM_SPEED`], then more and more, smoothly, up to all of it
/// at the top speed.
pub fn blur_at(speed: f32) -> f32 {
    smoothstep(FROM_SPEED, 1.0, speed)
}

/// Where a point at `ndc` (Bevy's normalized device coordinates: -1 to 1,
/// up) is across and down the viewport (0 to 1).
pub fn viewport_point(ndc: Vec3) -> Vec2 {
    Vec2::new(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5)
}

/// Each rider's camera draws a depth its speed blur can read (see
/// [`READS_DEPTH`]).
fn read_depth(mut cameras: Query<&mut Camera3d, Added<SpeedBlur>>) {
    if !READS_DEPTH {
        return;
    }
    for mut camera in &mut cameras {
        let usages = TextureUsages::from(camera.depth_texture_usages);
        camera.depth_texture_usages = (usages | TextureUsages::TEXTURE_BINDING).into();
    }
}

/// Each rider's camera's speed blur, from its bike as its camera follows
/// it ([`ChaseCamera`]): how fast it goes, where it is and which way the
/// road ahead goes. None but in a race, with the setting on.
fn aim_speed_blur(
    state: Option<Res<State<GameState>>>,
    settings: Res<Settings>,
    circuit: Raced,
    mut cameras: Query<(&ChaseCamera, &Camera, &GlobalTransform, &mut SpeedBlur)>,
    frames: Query<(&BikeFrame, &GlobalTransform)>,
    drawn: Query<(&Geometry, &BikeState)>,
    mut found: Local<EdgesFound>,
) {
    if circuit.is_new() {
        found.0.clear();
    }
    let raced = circuit.track.as_deref().zip(circuit.scenery());
    let racing = state.is_some_and(|state| *state.get() == GameState::Race);
    for (chase, camera, transform, mut blur) in &mut cameras {
        let strength = if racing && settings.speed_blur && chase.ahead != Vec3::ZERO {
            blur_at(chase.speed)
        } else {
            0.0
        };
        let Some(rect) = camera.physical_viewport_rect().filter(|_| strength > 0.0) else {
            if blur.strength != 0.0 {
                blur.strength = 0.0;
            }
            continue;
        };
        let at = |point: Vec3| {
            camera
                .world_to_ndc(transform, point)
                .filter(|ndc| ndc.z > 0.0)
                .map(viewport_point)
        };
        let from = transform.translation();
        let size = rect.size().as_vec2().max(Vec2::ONE);
        let world_from_clip = transform.to_matrix() * camera.clip_from_view().inverse();
        let road_up = chase.road_up.normalize_or(Vec3::Y);
        let footing = match chase.looped {
            Some((edges, radius)) => {
                Footing::straight(chase.bike, chase.ahead, road_up, edges, radius)
            }
            None => raced
                .and_then(|(track, scenery)| {
                    Footing::between(track, chase.bike, |road, index| {
                        found.at(track, scenery, road, index)
                    })
                })
                .unwrap_or_else(|| {
                    let sides = [TUBE_HALF; 2];
                    Footing::straight(chase.bike, chase.ahead, road_up, sides, f32::INFINITY)
                }),
        };
        let (bikes, count) = nearest_bikes(
            from,
            frames.iter().filter_map(|(frame, transform)| {
                let (geometry, state) = drawn.get(frame.bike).ok()?;
                Some((transform, geometry, state.hanging()))
            }),
        );
        *blur = SpeedBlur {
            viewport: Vec4::new(rect.min.x as f32, rect.min.y as f32, size.x, size.y),
            center: at(from + chase.ahead * VANISHING).unwrap_or(Vec2::new(0.5, 0.4)),
            keep: at(chase.bike + Vec3::Y * RIDER).unwrap_or(Vec2::new(0.5, 0.7)),
            strength,
            aspect: size.x / size.y,
            count,
            padding: 0.0,
            world_from_clip,
            road_from_world: footing.road_from_world,
            sections: footing.sections,
            bikes,
        };
    }
}

/// The shapes of the bikes nearest `eye` (at most [`SHAPES`], within
/// [`SHAPES_REACH`]), nearest first, from each bike's frame and its
/// geometry; and how many there are.
pub fn nearest_bikes<'a>(
    eye: Vec3,
    bikes: impl Iterator<Item = (&'a GlobalTransform, &'a Geometry, f32)>,
) -> ([BikeShape; SHAPES], u32) {
    let mut near: Vec<(f32, BikeShape)> = bikes
        .map(|(frame, geometry, hanging)| {
            let shape = BikeShape::of(frame, geometry, hanging);
            (frame.translation().distance(eye), shape)
        })
        .filter(|(distance, _)| *distance < SHAPES_REACH)
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut shapes = [BikeShape::default(); SHAPES];
    for (shape, (_, near)) in shapes.iter_mut().zip(&near) {
        *shape = *near;
    }
    (shapes, near.len().min(SHAPES) as u32)
}

#[cfg(any(test, feature = "testing"))]
pub mod tests {
    use super::*;

    #[test]
    fn the_blur_grows_smoothly_from_well_over_half_speed_to_the_top() {
        assert_eq!(blur_at(0.0), 0.0);
        assert_eq!(blur_at(FROM_SPEED), 0.0);
        assert_eq!(blur_at(1.0), 1.0);
        assert_eq!(blur_at(1.3), 1.0);
        let mut last = 0.0;
        for step in 0..=20 {
            let blur = blur_at(FROM_SPEED + (1.0 - FROM_SPEED) * step as f32 / 20.0);
            assert!(blur >= last, "{blur} after {last}");
            last = blur;
        }
        // Gently from where it starts.
        assert!(blur_at(FROM_SPEED + 0.05) < 0.05);
    }

    #[test]
    fn points_go_across_and_down_the_viewport() {
        assert_eq!(viewport_point(Vec3::ZERO), Vec2::splat(0.5));
        assert_eq!(viewport_point(Vec3::new(-1.0, 1.0, 0.5)), Vec2::ZERO);
        assert_eq!(viewport_point(Vec3::new(1.0, -1.0, 0.5)), Vec2::ONE);
    }

    #[test]
    fn the_shader_takes_whole_lines_of_sixteen_bytes() {
        assert_eq!(BikeShape::min_size().get(), 80);
        let sections = 16 * SECTIONS as u64;
        assert_eq!(
            SpeedBlur::min_size().get(),
            176 + sections + 80 * SHAPES as u64
        );
    }

    /// A rider's camera behind a bike going `speed` (a share of the top
    /// speed), in `state`, with the setting `on`: its speed blur once aimed.
    fn aimed(state: GameState, on: bool, speed: f32) -> SpeedBlur {
        let mut app = App::new();
        app.insert_resource(Settings {
            speed_blur: on,
            ..default()
        })
        .insert_resource(State::new(state))
        .add_systems(Update, aim_speed_blur);
        use bevy::camera::CameraProjection;
        let mut projection = PerspectiveProjection::default();
        projection.update(1920.0, 1080.0);
        let camera = Camera {
            computed: bevy::camera::ComputedCameraValues {
                target_info: Some(bevy::camera::RenderTargetInfo {
                    physical_size: UVec2::new(1920, 1080),
                    scale_factor: 1.0,
                }),
                clip_from_view: projection.get_clip_from_view(),
                ..default()
            },
            ..default()
        };
        let projection = Projection::Perspective(projection);
        // Behind and over the bike, looking a little down at it, the road
        // going on ahead (-z).
        let transform =
            Transform::from_xyz(0.0, 2.5, 6.0).looking_at(Vec3::new(0.0, 0.8, -4.0), Vec3::Y);
        let entity = app
            .world_mut()
            .spawn((
                camera,
                projection,
                GlobalTransform::from(transform),
                ChaseCamera {
                    speed,
                    bike: Vec3::ZERO,
                    ahead: Vec3::NEG_Z,
                    ..default()
                },
                SpeedBlur::default(),
            ))
            .id();
        app.update();
        *app.world().get::<SpeedBlur>(entity).unwrap()
    }

    /// How much of `point` (in the world) is the road, as the shader works
    /// it out (`on_road` in `speed_blur.wgsl`, its constants mirrored).
    fn on_road(footing: &Footing, point: Vec3) -> f32 {
        let local = footing.road_from_world.transform_point3(point);
        let at = (local.z / SPACING + 7.5).clamp(0.0, 15.0);
        let first = (at as usize).min(14);
        let sides = footing.sections[first].lerp(footing.sections[first + 1], at - first as f32);
        let inside = (local.x - sides.x).min(sides.z - local.x);
        let share = (local.x - sides.x) / (sides.z - sides.x).max(0.01);
        let height = local.y - sides.y.lerp(sides.w, share.clamp(0.0, 1.0));
        smoothstep(0.0, 0.2, inside)
            * (1.0 - smoothstep(0.15, 0.35, height))
            * (1.0 - smoothstep(1.0, 1.5, -height))
            * smoothstep(0.0, 3.0, 7.5 * SPACING - local.z.abs())
    }

    /// How much of what is drawn at `at` (across and down the viewport) at
    /// the depth `z` is the road.
    fn road_drawn_at(blur: &SpeedBlur, at: Vec2, z: f32) -> f32 {
        let clip = Vec4::new(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, z, 1.0);
        let world = blur.world_from_clip * clip;
        let footing = Footing {
            road_from_world: blur.road_from_world,
            sections: blur.sections,
        };
        on_road(&footing, world.truncate() / world.w)
    }

    #[test]
    fn the_shader_has_the_same_sections() {
        let shader = include_str!("speed_blur.wgsl");
        for line in [
            format!("sections: array<vec4<f32>, {SECTIONS}>,"),
            format!("const SPACING: f32 = {SPACING:?};"),
        ] {
            assert!(shader.contains(&line), "{line}");
        }
        assert_eq!(section_back(0), -7.5 * SPACING);
        assert_eq!(section_back(SECTIONS - 1), 7.5 * SPACING);
    }

    pub fn only_the_road_blurs_from_edge_to_edge_on(circuits: &'static Circuits) {
        let mut wrong = Vec::new();
        for circuit in circuits.iter() {
            let track = Track::new(&circuit.layout);
            let scenery = &circuit.scenery;
            for number in 0..=track.side_roads().len() {
                let line = track.road(number);
                for index in (12..line.sample_count() - 12).step_by(7) {
                    // Only where it is a road of its own.
                    if number > 0 && line.apart_at(index) < 1.0 {
                        continue;
                    }
                    let at = |index, lateral, up| {
                        track.surface_point_on(number, index, lateral) + Vec3::Y * (SURFACE_Y + up)
                    };
                    let bike = at(index, 2.0, 0.0);
                    let Some(footing) = Footing::on(&track, scenery, bike) else {
                        continue;
                    };
                    // Behind the bike, where its camera sees the road.
                    for behind in 0..=4 {
                        let index = index - behind;
                        let place = format!("{} road {number} at {index}", circuit.name);
                        // (Where it widens, at a fork or a curb's end, over the
                        // points either side.)
                        let near = index - 2..=index + 2;
                        // (Nor across a ledge, where the road ends in the air.)
                        let jumps = near.clone().map(|index| line.jump_at(index));
                        let (low, high) = jumps.fold((f32::MAX, 0.0), |(low, high), jump| {
                            (jump.min(low), jump.max(high))
                        });
                        let ledges = circuit.layout.jumps.iter().map(|jump| jump.ledge);
                        let ledge = ledges.fold(0.0, f32::max);
                        if ledge > 0.0 && high - low >= ledge {
                            continue;
                        }
                        let edges = (near.clone())
                            .map(|index| road_edges(&track, scenery, number, index))
                            .reduce(|a, b| [a[0].max(b[0]), a[1].max(b[1])])
                            .expect("five points");
                        for (side, edge) in [(1.0, edges[0]), (-1.0, edges[1])] {
                            let own = (near.clone())
                                .map(|index| line.half_width_at(index))
                                .fold(f32::MAX, f32::min);
                            for lateral in [0.0, 0.5 * own, own - 0.4] {
                                let road = on_road(&footing, at(index, side * lateral, 0.0));
                                if road <= 0.7 {
                                    let local = footing.road_from_world.transform_point3(at(
                                        index,
                                        side * lateral,
                                        0.0,
                                    ));
                                    wrong.push(format!(
                                        "{place}, {lateral} of {own}: {road}, at {local:.2}"
                                    ));
                                }
                            }
                            for (lateral, up) in
                                [(edge + 0.6, 0.0), (0.5 * own, 1.0), (0.5 * own, -3.0)]
                            {
                                let road = on_road(&footing, at(index, side * lateral, up));
                                if road > 0.0 {
                                    wrong.push(format!("{place}, {lateral} up {up}: {road}"));
                                }
                            }
                        }
                    }
                }
            }
        }
        let some = &wrong[..wrong.len().min(40)];
        assert!(wrong.is_empty(), "{} places: {some:#?}", wrong.len());
    }

    #[test]
    fn only_the_road_blurs_from_edge_to_edge() {
        only_the_road_blurs_from_edge_to_edge_on(&crate::testing::DEMO);
    }

    #[test]
    fn from_the_top_of_a_wall_the_valley_beside_it_stays_sharp() {
        let table = crate::track::Jump {
            along: 100.0,
            height: 2.0,
            up: 13.0,
            top: 20.0,
            down: 30.0,
            count: 1,
            every: 0.0,
            ledge: 0.0,
        };
        let track = Track::new(&crate::testing::motocross_oval(&[table]));
        let scenery: &'static Scenery =
            Box::leak(Box::new(crate::testing::ramparts(&[(0.0, 300.0)])));
        // Up its ramp and over its lip too.
        for along in (60..180).step_by(3) {
            let index = track.index_at(along as f32);
            let bike = track.surface_point(index, 1.0) + Vec3::Y * SURFACE_Y;
            let footing = Footing::on(&track, scenery, bike).expect("no tube");
            for behind in 0..4 {
                let here = |lateral, up| {
                    let point = track.surface_point(index - behind, lateral);
                    on_road(&footing, point + Vec3::Y * (SURFACE_Y + up))
                };
                for lateral in [-5.5, 0.0, 5.5] {
                    assert!(here(lateral, 0.0) > 0.9, "{along} {behind} {lateral}");
                }
                // Its slabs up to its parapets; not those, nor the trees
                // lower down.
                assert_eq!(here(6.4, 0.0), 0.0);
                assert_eq!(here(9.0, -6.0), 0.0);
                assert_eq!(here(-20.0, -3.0), 0.0);
            }
        }
    }

    /// Where `point` is drawn by the camera `blur` is aimed for: across and
    /// down its viewport, and at what depth.
    fn drawn_at(blur: &SpeedBlur, point: Vec3) -> (Vec2, f32) {
        let clip = blur.world_from_clip.inverse() * point.extend(1.0);
        let ndc = clip.truncate() / clip.w;
        (viewport_point(ndc), ndc.z)
    }

    #[test]
    fn it_tells_the_road_from_what_stands_on_it_by_the_depth() {
        let blur = aimed(GameState::Race, true, 1.0);
        // The rider, drawn where it is kept sharp, 0.8 m over the road.
        let (at, z) = drawn_at(&blur, Vec3::Y * RIDER);
        assert!(at.abs_diff_eq(blur.keep, 1e-4), "{at} {}", blur.keep);
        assert_eq!(road_drawn_at(&blur, at, z), 0.0);
        // The road beside and a little behind the bike, under it in the
        // picture, is the road; a bike riding there stands over it.
        for road in [Vec3::new(1.5, 0.0, 1.0), Vec3::new(-2.0, 0.0, 2.5)] {
            let (at, z) = drawn_at(&blur, road);
            assert!(at.y > blur.keep.y && z > 0.0 && z < 1.0, "{at} {z}");
            assert_eq!(road_drawn_at(&blur, at, z), 1.0);
            let (at, z) = drawn_at(&blur, road + Vec3::Y * 0.6);
            assert_eq!(road_drawn_at(&blur, at, z), 0.0);
        }
    }

    /// How much of `point` (in the world) is the bike `shape`, as the
    /// shader works it out (`in_bike` in `speed_blur.wgsl`, its constants
    /// mirrored).
    fn in_bike(shape: &BikeShape, point: Vec3) -> f32 {
        let local = shape.local_from_world.transform_point3(point);
        let wide = 0.12 + (0.55 - 0.12) * smoothstep(0.25, 0.45, local.y);
        let along = (-shape.reach.x - 0.1 - local.z).max(local.z - shape.reach.y - 0.3);
        let past = along
            .max(local.x.abs() - wide)
            .max(-0.06 - shape.reach.z - local.y)
            .max(local.y - 1.9);
        1.0 - smoothstep(0.0, 0.03, past)
    }

    /// A sports bike's measures.
    fn geometry() -> Geometry {
        Geometry {
            front_axle: Vec3::new(0.0, 0.3, -0.7),
            rear_axle: Vec3::new(0.0, 0.31, 0.68),
            front_radius: 0.3,
            rear_radius: 0.31,
            steering_head: Vec3::new(0.0, 0.88, -0.45),
            grip: Vec3::new(0.33, 0.79, -0.36),
            peg: Vec3::new(0.16, 0.36, 0.27),
            seat: Vec3::new(0.0, 0.91, 0.2),
        }
    }

    #[test]
    fn a_bike_is_kept_whole_down_to_its_tyres_and_the_road_beside_them_blurs() {
        let geometry = geometry();
        // Leaning 45° to the left on a road banked 8°, sloping up 5°,
        // a few metres off the origin.
        let road = Quat::from_rotation_z(0.14) * Quat::from_rotation_x(0.087);
        let bike = Transform::from_xyz(3.0, 0.7, -5.0).with_rotation(road);
        let lean = Quat::from_rotation_z(std::f32::consts::FRAC_PI_4);
        let frame = GlobalTransform::from(bike.with_rotation(road * lean));
        let shape = BikeShape::of(&frame, &geometry, 0.0);
        let world = |point: Vec3| frame.transform_point(point);
        // The bottoms of its tyres, where they touch the road, their
        // shoulders and its rider's helmet.
        for at in [
            geometry.front_axle - Vec3::Y * geometry.front_radius,
            geometry.rear_axle - Vec3::Y * geometry.rear_radius,
            geometry.rear_axle - Vec3::Y * geometry.rear_radius * 0.8 + Vec3::X * 0.09,
            geometry.rear_axle + Vec3::Z * geometry.rear_radius,
            geometry.front_axle - Vec3::Z * geometry.front_radius,
            Vec3::new(0.0, 1.5, 0.1),
            Vec3::new(0.45, 0.6, 0.0),
        ] {
            assert_eq!(in_bike(&shape, world(at)), 1.0, "{at}");
        }
        // The road beside its tyres, behind and ahead of it, and the
        // road a few metres off: none of it.
        let road_at = |x: f32, z: f32| bike.transform_point(Vec3::new(x, 0.0, z));
        for (x, z) in [(0.3, 0.0), (-0.3, 0.6), (0.0, 1.6), (0.0, -1.4), (2.0, 0.0)] {
            assert_eq!(in_bike(&shape, road_at(x, z)), 0.0, "{x} {z}");
        }
        // Flying, its wheels hang under where the road was: all of them.
        let hanging = 0.1;
        let shape = BikeShape::of(&frame, &geometry, hanging);
        let bottom = Vec3::Y * (geometry.rear_radius + hanging);
        assert_eq!(in_bike(&shape, world(geometry.rear_axle - bottom)), 1.0);
        let under = bottom + Vec3::Y * 0.1;
        assert_eq!(in_bike(&shape, world(geometry.rear_axle - under)), 0.0);
    }

    #[test]
    fn the_nearest_bikes_are_kept_first_and_the_far_ones_left_out() {
        let geometry = geometry();
        let frames: Vec<GlobalTransform> = [30.0, 2.0, 90.0, 8.0]
            .map(|z| GlobalTransform::from_xyz(0.0, 0.0, z))
            .to_vec();
        let (shapes, count) = nearest_bikes(Vec3::ZERO, frames.iter().map(|f| (f, &geometry, 0.0)));
        assert_eq!(count, 3);
        let at = |shape: &BikeShape| shape.local_from_world.inverse().w_axis.z;
        assert_eq!(
            shapes[..3].iter().map(at).collect::<Vec<_>>(),
            [2.0, 8.0, 30.0]
        );
        assert_eq!(shapes[3], BikeShape::default());
        let many: Vec<GlobalTransform> = (0..12)
            .map(|z| GlobalTransform::from_xyz(0.0, 0.0, z as f32))
            .collect();
        let (_, count) = nearest_bikes(Vec3::ZERO, many.iter().map(|f| (f, &geometry, 0.0)));
        assert_eq!(count as usize, SHAPES);
    }

    #[test]
    fn it_blurs_only_racing_fast_with_the_setting_on() {
        let fast = aimed(GameState::Race, true, 1.0);
        assert_eq!(fast.strength, 1.0);
        assert_eq!(fast.viewport, Vec4::new(0.0, 0.0, 1920.0, 1080.0));
        assert!((fast.aspect - 16.0 / 9.0).abs() < 1e-4);
        // The road vanishes in the middle across, over the bike, which is
        // under the middle.
        assert!((fast.center.x - 0.5).abs() < 1e-3, "{}", fast.center);
        assert!((fast.keep.x - 0.5).abs() < 1e-3, "{}", fast.keep);
        assert!(
            fast.center.y < 0.5 && fast.keep.y > fast.center.y,
            "{fast:?}"
        );
        // The road under the bike, level and straight, through it; no bikes
        // drawn.
        assert!(fast.road_from_world.abs_diff_eq(Mat4::IDENTITY, 1e-5));
        assert_eq!(fast.sections, [Vec4::new(-5.0, 0.0, 5.0, 0.0); SECTIONS]);
        assert_eq!(fast.count, 0);
        assert_eq!(aimed(GameState::Race, true, 0.3).strength, 0.0);
        assert_eq!(aimed(GameState::Race, false, 1.0).strength, 0.0);
        assert_eq!(aimed(GameState::Select, true, 1.0).strength, 0.0);
    }
}
