//! The world drawn smaller, scaled up to the window by MetalFX, Apple's own
//! scaler, instead of stretched and sharpened: off at first, on if chosen
//! or with the performance forced (see [`super::by_metal_fx`]).
//!
//! Its spatial one: from the finished picture alone, on the GPU, before the
//! interface's camera draws the world's picture over the window. wgpu knows
//! nothing of it, so it is called by hand on a command buffer of
//! wgpu's, with the textures wgpu made.
//!
//! It came with macOS 13, and the game runs on older ones: so it is looked
//! for as the game runs, and spoken to by name. Linked to it, as its own
//! crate (objc2-metal-fx) does, the game would not open there at all.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy::core_pipeline::{Core2d, Core2dSystems};
use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    CommandEncoderDescriptor, LoadOp, Operations, RenderPassColorAttachment, RenderPassDescriptor,
    StoreOp, TextureId,
};
use bevy::render::renderer::{RenderContext, RenderDevice, ViewQuery};
use bevy::render::texture::GpuImage;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, ProtocolObject};
use objc2_metal::{MTLCommandBuffer, MTLDevice, MTLPixelFormat, MTLTexture};
use wgpu::hal::api::Metal;

/// On the interface's camera: the world's picture, as drawn, and the one as
/// big as the window it is scaled up into.
#[derive(Component, Clone, PartialEq, ExtractComponent)]
pub struct ScaledUp {
    pub from: Handle<Image>,
    pub to: Handle<Image>,
}

/// Set once this GPU is found not to do it: the world is stretched and
/// sharpened again from the next frame on.
static FAILED: AtomicBool = AtomicBool::new(false);

pub fn failed() -> bool {
    FAILED.load(Ordering::Relaxed)
}

/// What a spatial scaler is made from (`MTLFXSpatialScalerDescriptor`), if
/// this macOS has MetalFX.
fn descriptor() -> Option<&'static AnyClass> {
    static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    *CLASS.get_or_init(|| {
        let path = c"/System/Library/Frameworks/MetalFX.framework/MetalFX";
        // SAFETY: a framework of the system's, never let go.
        let framework = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY) };
        if framework.is_null() {
            return None;
        }
        AnyClass::get(c"MTLFXSpatialScalerDescriptor")
    })
}

/// Whether this macOS has MetalFX (its GPU may still not do it, see
/// [`failed`]).
pub fn there() -> bool {
    descriptor().is_some()
}

/// `MTLFXSpatialScalerColorProcessingModePerceptual`: the picture's colours
/// are sRGB, 0 to 1.
const PERCEPTUAL: isize = 0;

pub struct MetalFxPlugin;

impl Plugin for MetalFxPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ExtractComponentPlugin::<ScaledUp>::default());
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.add_systems(Core2d, scale_up.in_set(Core2dSystems::Prepass));
        }
    }
}

/// A scaler, for the two textures it goes between.
struct Scaler {
    scaler: Retained<AnyObject>,
    between: (TextureId, TextureId),
}

// SAFETY: used from one thread at a time, as Metal asks of it.
unsafe impl Send for Scaler {}

/// How many frames one no longer used is kept: the GPU may still be at it,
/// and wgpu's command buffers do not keep what they use.
const KEPT: u32 = 10;

#[derive(Default)]
struct Scalers {
    now: Option<Scaler>,
    old: Vec<(Scaler, u32)>,
}

fn scale_up(
    view: ViewQuery<&ScaledUp>,
    images: Res<RenderAssets<GpuImage>>,
    device: Res<RenderDevice>,
    mut ctx: RenderContext,
    mut scalers: Local<Scalers>,
) {
    let scalers = &mut *scalers;
    scalers.old.retain_mut(|(_, frames)| {
        *frames += 1;
        *frames < KEPT
    });
    let scaled = view.into_inner();
    let (Some(from), Some(to)) = (images.get(&scaled.from), images.get(&scaled.to)) else {
        return;
    };
    let between = (from.texture.id(), to.texture.id());
    if scalers
        .now
        .as_ref()
        .is_none_or(|now| now.between != between)
    {
        if failed() {
            return;
        }
        if let Some(old) = scalers.now.take() {
            scalers.old.push((old, 0));
        }
        let since = std::time::Instant::now();
        let Some(scaler) = scaler(&device, from, to) else {
            FAILED.store(true, Ordering::Relaxed);
            error!("MetalFX cannot scale the world up here");
            return;
        };
        let (small, big) = (from.texture.size(), to.texture.size());
        info!(
            "MetalFX: {} × {} up to {} × {}, ready in {:.1} ms",
            small.width,
            small.height,
            big.width,
            big.height,
            since.elapsed().as_secs_f32() * 1000.0
        );
        scalers.now = Some(Scaler { scaler, between });
        // Cleared once by wgpu, that would otherwise take it for never drawn
        // into, and clear it itself as it is read.
        ctx.command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("metalfx_first_clear"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &to.texture_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Default::default()),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
    }
    let Some(now) = &scalers.now else {
        return;
    };
    // (In a command encoder of its own: wgpu lets none be filled both by hand
    // and by itself.)
    let mut own = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("metalfx"),
    });
    // SAFETY: the command buffer is wgpu's, being filled, with no pass open;
    // the scaler and its textures live on until the GPU is done with them.
    unsafe {
        own.as_hal_mut::<Metal, _, _>(|encoder| {
            if let Some(buffer) = encoder.and_then(|encoder| encoder.raw_command_buffer()) {
                let buffer: &ProtocolObject<dyn MTLCommandBuffer> = buffer;
                let _: () = msg_send![&*now.scaler, encodeToCommandBuffer: buffer];
            }
        });
    }
    ctx.add_command_buffer(own.finish());
}

/// A scaler between the two, its textures given.
fn scaler(device: &RenderDevice, from: &GpuImage, to: &GpuImage) -> Option<Retained<AnyObject>> {
    let class = descriptor()?;
    let (small, big) = (from.texture.size(), to.texture.size());
    // SAFETY: wgpu's own device and textures, alive for as long as these are;
    // the messages, with the types MetalFX's headers give them.
    unsafe {
        let device = device.wgpu_device().as_hal::<Metal>()?;
        let device: &ProtocolObject<dyn MTLDevice> = device.raw_device();
        let supported: bool = msg_send![class, supportsDevice: device];
        if !supported {
            return None;
        }
        let wanted: Retained<AnyObject> = msg_send![class, new];
        let format = MTLPixelFormat::RGBA8Unorm_sRGB;
        let _: () = msg_send![&*wanted, setColorTextureFormat: format];
        let _: () = msg_send![&*wanted, setOutputTextureFormat: format];
        let _: () = msg_send![&*wanted, setInputWidth: small.width as usize];
        let _: () = msg_send![&*wanted, setInputHeight: small.height as usize];
        let _: () = msg_send![&*wanted, setOutputWidth: big.width as usize];
        let _: () = msg_send![&*wanted, setOutputHeight: big.height as usize];
        let _: () = msg_send![&*wanted, setColorProcessingMode: PERCEPTUAL];
        let scaler: Option<Retained<AnyObject>> =
            msg_send![&*wanted, newSpatialScalerWithDevice: device];
        let scaler = scaler?;
        // (One after the other: wgpu holds a lock while either is in hand.)
        {
            let from = from.texture.as_hal::<Metal>()?;
            let from: &ProtocolObject<dyn MTLTexture> = from.raw_handle();
            let _: () = msg_send![&*scaler, setColorTexture: from];
        }
        {
            let to = to.texture.as_hal::<Metal>()?;
            let to: &ProtocolObject<dyn MTLTexture> = to.raw_handle();
            let _: () = msg_send![&*scaler, setOutputTexture: to];
        }
        Some(scaler)
    }
}
