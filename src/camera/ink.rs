//! Drawn in ink: the picture of a circuit whose scenery says so
//! ([`crate::world::scenery::Scenery::inked`]), as a cartoon is: its light
//! in a few flat bands, and a dark line round what stands before something
//! farther. One pass over the picture (see [`super::picture_pass`]): the
//! lines, from the depth the picture was drawn with. On the web there are no
//! lines, only the bands.

use bevy::asset::embedded_asset;
use bevy::ecs::query::QueryItem;
use bevy::prelude::*;
use bevy::render::extract_component::ExtractComponent;
use bevy::render::render_resource::ShaderType;
use bevy::render::sync_component::SyncComponent;

use super::picture_pass::{PictureEffect, PicturePassPlugin};
use crate::circuits::{Circuits, CurrentCircuit};

pub(super) struct InkPlugin;

impl Plugin for InkPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "ink.wgsl");
        app.add_plugins(PicturePassPlugin::<Ink>::default())
            .add_systems(
                PostUpdate,
                ink_cameras.after(bevy::camera::CameraUpdateSystems),
            );
    }
}

impl PictureEffect for Ink {
    const NAME: &'static str = "ink";
    const SHADER: &'static str = "embedded://motorust_engine/camera/ink.wgsl";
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
