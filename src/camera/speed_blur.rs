//! The speed blur (Options > Graphics > Road blur): as a bike goes fast,
//! the road it has just ridden over, under it in its rider's camera's
//! picture, blurs in streaks towards where the road ahead vanishes, more
//! the lower; over the bike, out to the sides and on the bike itself it
//! stays sharp. One pass over the picture, after the edges are smoothed,
//! as Bevy's FXAA is drawn: a few samples of each pixel taken towards the
//! vanishing point, more and further apart the faster and the lower.
//! Only the road blurs: what stands on it (the bikes riding beside and a
//! little behind, which go as fast) stays sharp, and none of it is smeared
//! over the road round it. The pass reads how far each pixel is from the
//! camera (the depth the picture was drawn with, made readable for it: no
//! scene drawn twice), so it knows where in the world it is: how high over
//! the road under the bike, and whether on one of the bikes nearest the
//! camera, each by its own shape as it leans ([`BikeShape`]), down to where
//! its tyres touch the road, wherever that road is (on a slope or a banked
//! bend the plane of the road under the rider's own bike passes over the
//! wheels of one a few metres off). It costs the same whatever the circuit: a fraction of a
//! millisecond at 1080p. On the web (WebGL 2, which cannot read a
//! multisampled depth) it blurs as if all of it were road.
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
use crate::geometry::smoothstep;
use crate::menu::GameState;
use crate::settings::Settings;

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
    /// The road under the bike, as a plane: the way up off it, and how far
    /// along that the road is from the world's origin (m).
    pub road: Vec4,
    /// The bikes nearest the camera, the rider's own among them, nearest
    /// first: all of each stays sharp, down to its tyres on the road.
    pub bikes: [BikeShape; SHAPES],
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
enum Depth {
    Off,
    Single,
    Multisampled,
}

impl Depth {
    fn of(msaa: &Msaa) -> Self {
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
struct BlurPipeline {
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
struct BlurPipelineId(CachedRenderPipelineId, Depth);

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
fn speed_blur(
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

/// The road under a bike at `bike` with `up` the way up off it (a unit
/// vector), as [`SpeedBlur::road`] takes it.
pub fn road_plane(bike: Vec3, up: Vec3) -> Vec4 {
    up.extend(up.dot(bike))
}

/// Each rider's camera's speed blur, from its bike as its camera follows
/// it ([`ChaseCamera`]): how fast it goes, where it is and which way the
/// road ahead goes. None but in a race, with the setting on.
fn aim_speed_blur(
    state: Option<Res<State<GameState>>>,
    settings: Res<Settings>,
    mut cameras: Query<(&ChaseCamera, &Camera, &GlobalTransform, &mut SpeedBlur)>,
    frames: Query<(&BikeFrame, &GlobalTransform)>,
    drawn: Query<(&Geometry, &BikeState)>,
) {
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
            road: road_plane(chase.bike, road_up),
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

#[cfg(test)]
mod tests {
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
        assert_eq!(SpeedBlur::min_size().get(), 128 + 80 * SHAPES as u64);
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

    /// How high over the road (m) what is drawn at `at` (across and down
    /// the viewport) at the depth `z` is, as the shader works it out.
    fn height_over_road(blur: &SpeedBlur, at: Vec2, z: f32) -> f32 {
        let clip = Vec4::new(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, z, 1.0);
        let world = blur.world_from_clip * clip;
        (world.truncate() / world.w).dot(blur.road.truncate()) - blur.road.w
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
        assert!((height_over_road(&blur, at, z) - RIDER).abs() < 1e-3);
        // The road beside and a little behind the bike, under it in the
        // picture, is the road; a bike riding there stands over it.
        for road in [Vec3::new(1.5, 0.0, 1.0), Vec3::new(-2.0, 0.0, 2.5)] {
            let (at, z) = drawn_at(&blur, road);
            assert!(at.y > blur.keep.y && z > 0.0 && z < 1.0, "{at} {z}");
            assert!(height_over_road(&blur, at, z).abs() < 1e-3);
            let (at, z) = drawn_at(&blur, road + Vec3::Y * 0.6);
            assert!((height_over_road(&blur, at, z) - 0.6).abs() < 1e-3);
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
        // The road under the bike, level, through it; no bikes drawn.
        assert_eq!(fast.road, Vec4::new(0.0, 1.0, 0.0, 0.0));
        assert_eq!(fast.count, 0);
        assert_eq!(aimed(GameState::Race, true, 0.3).strength, 0.0);
        assert_eq!(aimed(GameState::Race, false, 1.0).strength, 0.0);
        assert_eq!(aimed(GameState::Select, true, 1.0).strength, 0.0);
    }
}
