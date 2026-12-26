//! A pass over the picture of a rider's camera that reads the depth it was
//! drawn with: what the ink of a cartoon ([`super::ink`]) and the light under
//! water ([`super::dapple`]) are drawn with. Each is a component of the
//! camera, its uniform, and a shader of its own; it is drawn once the edges
//! are smoothed and before the road blurs (see [`super::speed_blur`]), and
//! only where the component asks for it. On the web (WebGL 2, which cannot
//! read a multisampled depth) its shader is without `DEPTH`.

use std::marker::PhantomData;

use bevy::anti_alias::{fxaa::fxaa, smaa::smaa};
use bevy::core_pipeline::FullscreenShader;
use bevy::core_pipeline::schedule::{Core3d, Core3dSystems};
use bevy::prelude::*;
use bevy::render::extract_component::{
    ComponentUniforms, DynamicUniformIndex, ExtractComponent, ExtractComponentPlugin,
    UniformComponentPlugin,
};
use bevy::render::render_resource::binding_types::{
    sampler, texture_2d, texture_depth_2d, texture_depth_2d_multisampled, uniform_buffer,
};
use bevy::render::render_resource::encase::internal::WriteInto;
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, CachedRenderPipelineId,
    ColorTargetState, ColorWrites, FilterMode, FragmentState, Operations, PipelineCache,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipelineDescriptor, Sampler,
    SamplerBindingType, SamplerDescriptor, ShaderStages, ShaderType, SpecializedRenderPipeline,
    SpecializedRenderPipelines, TextureFormat, TextureSampleType,
};
use bevy::render::renderer::{RenderContext, RenderDevice, ViewQuery};
use bevy::render::view::{ExtractedView, Msaa, ViewDepthTexture, ViewTarget};
use bevy::render::{GpuResourceAppExt, Render, RenderApp, RenderStartup, RenderSystems};
use bevy::shader::Shader;

use super::speed_blur::{Depth, speed_blur};

/// What a pass over the picture is drawn with: extracted only while there is
/// any of it.
pub(super) trait PictureEffect:
    Component + ExtractComponent<Out = Self> + ShaderType + WriteInto + Clone
{
    const NAME: &'static str;
    /// Where its shader is, embedded.
    const SHADER: &'static str;
}

/// Draws `E` over the picture of each camera that has it; nothing where the
/// world is not drawn (in the tests' apps).
pub(super) struct PicturePassPlugin<E>(PhantomData<E>);

impl<E> Default for PicturePassPlugin<E> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<E: PictureEffect> Plugin for PicturePassPlugin<E> {
    fn build(&self, app: &mut App) {
        if app.get_sub_app(RenderApp).is_none() {
            return;
        }
        app.add_plugins((
            ExtractComponentPlugin::<E>::default(),
            UniformComponentPlugin::<E>::default(),
        ));
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_gpu_resource::<SpecializedRenderPipelines<PassPipeline<E>>>()
            .add_systems(RenderStartup, make_pipeline::<E>)
            .add_systems(Render, specialize::<E>.in_set(RenderSystems::Prepare))
            // After the edges are smoothed, and before the road blurs: what
            // it draws blurs with it.
            .add_systems(
                Core3d,
                draw::<E>
                    .after(fxaa)
                    .after(smaa)
                    .before(speed_blur)
                    .in_set(Core3dSystems::PostProcess),
            );
    }
}

/// The pass' pipeline, as the speed blur's is.
#[derive(Resource)]
struct PassPipeline<E: PictureEffect> {
    layouts: [BindGroupLayoutDescriptor; 3],
    sampler: Sampler,
    fullscreen_shader: FullscreenShader,
    shader: Handle<Shader>,
    effect: PhantomData<E>,
}

fn make_pipeline<E: PictureEffect>(
    mut commands: Commands,
    render_device: Res<RenderDevice>,
    fullscreen_shader: Res<FullscreenShader>,
    asset_server: Res<AssetServer>,
) {
    let picture = || {
        (
            texture_2d(TextureSampleType::Float { filterable: true }),
            sampler(SamplerBindingType::Filtering),
            uniform_buffer::<E>(true),
        )
    };
    let stages = ShaderStages::FRAGMENT;
    let layouts = [
        BindGroupLayoutDescriptor::new(
            "picture_pass_layout",
            &BindGroupLayoutEntries::sequential(stages, picture()),
        ),
        BindGroupLayoutDescriptor::new(
            "picture_pass_depth_layout",
            &BindGroupLayoutEntries::sequential(stages, {
                let (a, b, c) = picture();
                (a, b, c, texture_depth_2d())
            }),
        ),
        BindGroupLayoutDescriptor::new(
            "picture_pass_multisampled_depth_layout",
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
    commands.insert_resource(PassPipeline::<E> {
        layouts,
        sampler,
        fullscreen_shader: fullscreen_shader.clone(),
        shader: asset_server.load(E::SHADER),
        effect: PhantomData,
    });
}

impl<E: PictureEffect> PassPipeline<E> {
    fn layout(&self, depth: Depth) -> &BindGroupLayoutDescriptor {
        &self.layouts[depth as usize]
    }
}

impl<E: PictureEffect> SpecializedRenderPipeline for PassPipeline<E> {
    /// The format of the picture it draws into, and how it reads the depth.
    type Key = (TextureFormat, Depth);

    fn specialize(&self, (format, depth): Self::Key) -> RenderPipelineDescriptor {
        let shader_defs = match depth {
            Depth::Off => vec![],
            Depth::Single => vec!["DEPTH".into()],
            Depth::Multisampled => vec!["DEPTH".into(), "DEPTH_MULTISAMPLED".into()],
        };
        RenderPipelineDescriptor {
            label: Some(E::NAME.into()),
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

/// The pipeline a camera's `E` is drawn with, and how it reads the depth.
#[derive(Component)]
struct PassPipelineId<E: PictureEffect>(CachedRenderPipelineId, Depth, PhantomData<E>);

/// The pipeline for each camera with it, for the picture it draws into.
fn specialize<E: PictureEffect>(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    mut pipelines: ResMut<SpecializedRenderPipelines<PassPipeline<E>>>,
    pipeline: Res<PassPipeline<E>>,
    views: Query<(Entity, &ExtractedView, &Msaa), With<E>>,
) {
    for (entity, view, msaa) in &views {
        let depth = Depth::of(msaa);
        let id = pipelines.specialize(&cache, &pipeline, (view.target_format, depth));
        commands
            .entity(entity)
            .insert(PassPipelineId::<E>(id, depth, PhantomData));
    }
}

/// What a camera's `E` is drawn with.
type Drawn<E> = (
    &'static ViewTarget,
    &'static PassPipelineId<E>,
    &'static E,
    &'static DynamicUniformIndex<E>,
    &'static ViewDepthTexture,
);

/// A camera's `E`, drawn from its picture into the other one, as its speed
/// blur is.
fn draw<E: PictureEffect>(
    view: ViewQuery<Drawn<E>>,
    pipeline: Res<PassPipeline<E>>,
    cache: Res<PipelineCache>,
    uniforms: Res<ComponentUniforms<E>>,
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
            E::NAME,
            &layout,
            &BindGroupEntries::sequential((post_process.source, &pipeline.sampler, settings)),
        )
    } else {
        ctx.render_device().create_bind_group(
            E::NAME,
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
            label: Some(E::NAME),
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
