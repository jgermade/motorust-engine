//! The light under water: the net of bright threads a rippled surface throws
//! on all there is under it, the road, the bikes, the floor and what stands
//! on it, moving with the ripples. One pass over the picture (see
//! [`super::picture_pass`]) of a camera under the surface of a circuit that
//! goes under the sea ([`crate::world::deep`]): where each pixel is, and which
//! way it faces, from the depth it was drawn with. None on the web.

use bevy::asset::embedded_asset;
use bevy::ecs::query::QueryItem;
use bevy::prelude::*;
use bevy::render::extract_component::ExtractComponent;
use bevy::render::render_resource::ShaderType;
use bevy::render::sync_component::SyncComponent;

use super::picture_pass::{PictureEffect, PicturePassPlugin};
use crate::circuits::{Circuits, CurrentCircuit};
use crate::track::Track;
use crate::world::deep::{Surface, depth};
use crate::world::sky::Palette;

pub(super) struct DapplePlugin;

impl Plugin for DapplePlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "dapple.wgsl");
        app.add_plugins(PicturePassPlugin::<Dapple>::default())
            .add_systems(
                PostUpdate,
                dapple_cameras.after(TransformSystems::Propagate),
            );
    }
}

/// How bright its threads are, as a share of the light there, and how long
/// before their pattern begins again (s), as nobody notices.
const BRIGHT: f32 = 0.85;
const LASTS: f32 = 3600.0;

/// The light under water on a rider's camera's picture, as the shader takes
/// it (`dapple.wgsl`). Each camera that follows a bike has one (required by
/// [`super::ChaseCamera`]); with none of its light, no pass is drawn for it.
#[derive(Component, Clone, Copy, Default, Debug, PartialEq, ShaderType)]
pub struct Dapple {
    pub world_from_clip: Mat4,
    /// The part of the picture its camera draws: its corner and its size,
    /// in pixels.
    pub viewport: Vec4,
    /// xyz: towards the sun; w: how high the surface is (m).
    pub sun: Vec4,
    /// How bright it is, the time (s), and to a whole number of 16 bytes.
    pub bright: f32,
    pub now: f32,
    padding: Vec2,
}

impl PictureEffect for Dapple {
    const NAME: &'static str = "dapple";
    const SHADER: &'static str = "embedded://motorust_engine/camera/dapple.wgsl";
}

impl SyncComponent for Dapple {
    type Target = Dapple;
}

impl ExtractComponent for Dapple {
    type QueryData = &'static Dapple;
    type QueryFilter = ();
    type Out = Dapple;

    /// Only while there is any.
    fn extract_component(dapple: QueryItem<'_, '_, Self::QueryData>) -> Option<Self::Out> {
        (dapple.bright > 0.0).then_some(*dapple)
    }
}

/// Gives each rider's camera under the water its light, and takes it off out
/// of it.
fn dapple_cameras(
    time: Res<Time>,
    (circuits, current, track): (
        Option<Res<Circuits>>,
        Option<Res<CurrentCircuit>>,
        Option<Res<Track>>,
    ),
    mut surface: Local<Option<Surface>>,
    mut cameras: Query<(&Camera, &GlobalTransform, &mut Dapple)>,
) {
    let (Some(circuits), Some(current), Some(track)) = (circuits, current, track) else {
        return;
    };
    let scenery = &circuits.get(*current).scenery;
    if track.is_changed() || current.is_changed() {
        *surface = Surface::over(&track, scenery);
    }
    for (camera, at, mut dapple) in &mut cameras {
        let under = depth(surface.as_ref(), &track, at.translation()) > 0.0;
        let seen = surface.as_ref().filter(|_| under);
        let light = (seen.zip(camera.physical_viewport_rect())).map(|(surface, rect)| Dapple {
            world_from_clip: at.to_matrix() * camera.clip_from_view().inverse(),
            viewport: (rect.min.as_vec2())
                .extend(rect.width() as f32)
                .extend(rect.height() as f32),
            sun: (Palette::of(scenery.sky).sun_direction()).extend(surface.level()),
            bright: BRIGHT,
            now: time.elapsed_secs() % LASTS,
            padding: Vec2::ZERO,
        });
        dapple.set_if_neq(light.unwrap_or_default());
    }
}
