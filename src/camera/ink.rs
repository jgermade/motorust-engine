//! Drawn in ink: the picture of a circuit whose scenery says so
//! ([`crate::world::scenery::Scenery::inked`]), as a cartoon is: its light
//! in a few flat bands, and a dark line round what stands before something
//! farther. One pass over the picture, before the speed blur and as it is
//! drawn (see [`super::speed_blur`]): the lines, from the depth the picture
//! was drawn with. On the web (WebGL 2, which cannot read a multisampled
//! depth) there are no lines, only the bands.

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
    SpecializedRenderPipelines, TextureFormat, TextureSampleType,
};
use bevy::render::renderer::{RenderContext, RenderDevice, ViewQuery};
use bevy::render::sync_component::SyncComponent;
use bevy::render::view::{ExtractedView, Msaa, ViewDepthTexture, ViewTarget};
use bevy::render::{GpuResourceAppExt, Render, RenderApp, RenderStartup, RenderSystems};
use bevy::shader::Shader;

use super::speed_blur::{Depth, speed_blur};
use crate::circuits::{Circuits, CurrentCircuit};

pub(super) struct InkPlugin;

impl Plugin for InkPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            ink_cameras.after(bevy::camera::CameraUpdateSystems),
        );
        // Its pass only where the world is drawn (not in the tests' apps).
        if app.get_sub_app(RenderApp).is_none() {
            return;
        }
        embedded_asset!(app, "ink.wgsl");
        app.add_plugins((
            ExtractComponentPlugin::<Ink>::default(),
            UniformComponentPlugin::<Ink>::default(),
        ));
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_gpu_resource::<SpecializedRenderPipelines<InkPipeline>>()
            .add_systems(RenderStartup, make_pipeline)
            .add_systems(Render, specialize.in_set(RenderSystems::Prepare))
            // After the edges are smoothed, and before the road blurs: its
            // lines blur with it.
            .add_systems(
                Core3d,
                draw_ink
                    .after(fxaa)
                    .after(smaa)
                    .before(speed_blur)
                    .in_set(Core3dSystems::PostProcess),
            );
    }
}

/// How wide a line is on a picture 1080 pixels high (pixels).
const LINE: f32 = 1.6;

/// The ink of a rider's camera, as the shader takes it (`ink.wgsl`). Each
/// camera that follows a bike has one (required by [`super::ChaseCamera`]);
/// with a line of no width, no pass is drawn for it.
#[derive(Component, Clone, Copy, Default, Debug, PartialEq, ShaderType)]
pub struct Ink {
    /// The part of the picture its camera draws: its corner and its size,
    /// in pixels.
    pub viewport: Vec4,
    /// How near the camera begins to see (m).
    pub near: f32,
    /// How wide a line is (pixels).
    pub line: f32,
    /// To a whole number of 16 bytes, as WebGL wants its uniforms.
    padding: Vec2,
}

impl SyncComponent for Ink {
    type Target = Ink;
}

impl ExtractComponent for Ink {
    type QueryData = &'static Ink;
    type QueryFilter = ();
    type Out = Ink;

    /// Only while there is any.
    fn extract_component(ink: QueryItem<'_, '_, Self::QueryData>) -> Option<Self::Out> {
        (ink.line > 0.0).then_some(*ink)
    }
}

/// Gives each rider's camera its ink, on a circuit drawn so, and takes it off
/// anywhere else.
fn ink_cameras(
    circuits: Option<Res<Circuits>>,
    current: Option<Res<CurrentCircuit>>,
    mut cameras: Query<(&Camera, &mut Ink)>,
) {
    let inked = (circuits.zip(current))
        .is_some_and(|(circuits, current)| circuits.get(*current).scenery.inked);
    for (camera, mut ink) in &mut cameras {
        let aimed =
            camera
                .physical_viewport_rect()
                .filter(|_| inked)
                .map_or(Ink::default(), |rect| {
                    let size = rect.size().as_vec2();
                    Ink {
                        viewport: rect.min.as_vec2().extend(size.x).extend(size.y),
                        near: camera.clip_from_view().w_axis.z,
                        line: (LINE * size.y / 1080.0).max(1.0),
                        padding: Vec2::ZERO,
                    }
                });
        ink.set_if_neq(aimed);
    }
}

/// The ink's pipeline, as the speed blur's is.
#[derive(Resource)]
struct InkPipeline {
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
            uniform_buffer::<Ink>(true),
        )
    };
    let stages = ShaderStages::FRAGMENT;
    let layouts = [
        BindGroupLayoutDescriptor::new(
            "ink_layout",
            &BindGroupLayoutEntries::sequential(stages, picture()),
        ),
        BindGroupLayoutDescriptor::new(
            "ink_depth_layout",
            &BindGroupLayoutEntries::sequential(stages, {
                let (a, b, c) = picture();
                (a, b, c, texture_depth_2d())
            }),
        ),
        BindGroupLayoutDescriptor::new(
            "ink_multisampled_depth_layout",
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
    commands.insert_resource(InkPipeline {
        layouts,
        sampler,
        fullscreen_shader: fullscreen_shader.clone(),
        shader: load_embedded_asset!(asset_server.as_ref(), "ink.wgsl"),
    });
}

impl InkPipeline {
    fn layout(&self, depth: Depth) -> &BindGroupLayoutDescriptor {
        &self.layouts[depth as usize]
    }
}

impl SpecializedRenderPipeline for InkPipeline {
    /// The format of the picture it draws into, and how it reads the depth.
    type Key = (TextureFormat, Depth);

    fn specialize(&self, (format, depth): Self::Key) -> RenderPipelineDescriptor {
        let shader_defs = match depth {
            Depth::Off => vec![],
            Depth::Single => vec!["DEPTH".into()],
            Depth::Multisampled => vec!["DEPTH".into(), "DEPTH_MULTISAMPLED".into()],
        };
        RenderPipelineDescriptor {
            label: Some("ink".into()),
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

/// The pipeline a camera's ink is drawn with, and how it reads the
/// depth.
#[derive(Component)]
struct InkPipelineId(CachedRenderPipelineId, Depth);

/// The pipeline for each camera with ink, for the picture it draws into.
fn specialize(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    mut pipelines: ResMut<SpecializedRenderPipelines<InkPipeline>>,
    pipeline: Res<InkPipeline>,
    views: Query<(Entity, &ExtractedView, &Msaa), With<Ink>>,
) {
    for (entity, view, msaa) in &views {
        let depth = Depth::of(msaa);
        let id = pipelines.specialize(&cache, &pipeline, (view.target_format, depth));
        commands.entity(entity).insert(InkPipelineId(id, depth));
    }
}

/// A camera's ink, drawn from its picture into the other one, as its speed
/// blur is.
fn draw_ink(
    view: ViewQuery<(
        &ViewTarget,
        &InkPipelineId,
        &Ink,
        &DynamicUniformIndex<Ink>,
        &ViewDepthTexture,
    )>,
    pipeline: Res<InkPipeline>,
    cache: Res<PipelineCache>,
    uniforms: Res<ComponentUniforms<Ink>>,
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
            "ink_bind_group",
            &layout,
            &BindGroupEntries::sequential((post_process.source, &pipeline.sampler, settings)),
        )
    } else {
        ctx.render_device().create_bind_group(
            "ink_bind_group",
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
            label: Some("ink"),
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
