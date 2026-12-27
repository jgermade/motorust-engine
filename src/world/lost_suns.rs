//! A sun no camera sees any more, taken off the graphics side whole.
//!
//! When a light goes out of every camera's layers, as the Moon's sun does on
//! the menu's view of a circuit split between two realms and the Earth's each
//! time the race goes to the Moon, Bevy stops drawing it but leaves the views
//! of its shadow maps where they were; and once it is seen again it makes new
//! ones and forgets the old, which go on under the same names. From then on
//! the shadow maps are drawn with what the old ones saw: no shadow under the
//! bikes, and strips of shade across the road that go along with them.
//!
//! Here those views go when the light does, by the same way Bevy has for a
//! light that is taken out of the world.

use bevy::pbr::{DirectionalLightViewEntities, ExtractedDirectionalLight};
use bevy::prelude::*;
use bevy::render::RenderApp;

pub struct LostSunsPlugin;

impl Plugin for LostSunsPlugin {
    fn build(&self, app: &mut App) {
        // (There is none where nothing is drawn.)
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            render.add_observer(forget_the_shadow_views);
        }
    }
}

/// With a light gone, its shadow maps' views too: Bevy despawns them as
/// their list is removed, and gives the light a new one if it comes back.
fn forget_the_shadow_views(gone: On<Remove, ExtractedDirectionalLight>, mut commands: Commands) {
    if let Ok(mut light) = commands.get_entity(gone.entity) {
        light.try_remove::<DirectionalLightViewEntities>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::light::CascadeShadowConfig;

    fn light() -> ExtractedDirectionalLight {
        ExtractedDirectionalLight {
            color: LinearRgba::WHITE,
            illuminance: 1.0,
            transform: GlobalTransform::IDENTITY,
            shadow_maps_enabled: true,
            contact_shadows_enabled: false,
            volumetric: false,
            affects_lightmapped_mesh_diffuse: false,
            shadow_depth_bias: 0.0,
            shadow_normal_bias: 0.0,
            cascade_shadow_config: CascadeShadowConfig::default(),
            cascades: default(),
            frusta: default(),
            soft_shadow_size: None,
            occlusion_culling: false,
            sun_disk_angular_size: 0.0,
            sun_disk_intensity: 0.0,
        }
    }

    #[test]
    fn a_sun_that_is_not_seen_leaves_no_list_of_views() {
        let mut world = World::new();
        world.add_observer(forget_the_shadow_views);
        let sun = |world: &mut World| {
            world
                .spawn((light(), DirectionalLightViewEntities::default()))
                .id()
        };
        let (hidden, seen) = (sun(&mut world), sun(&mut world));
        // Seen a frame more: its light is put in again over the one it has.
        world.entity_mut(seen).insert(light());
        world
            .entity_mut(hidden)
            .remove::<ExtractedDirectionalLight>();
        world.flush();
        assert!(
            !world
                .entity(hidden)
                .contains::<DirectionalLightViewEntities>()
        );
        assert!(
            world
                .entity(seen)
                .contains::<DirectionalLightViewEntities>()
        );
        // And out of the world altogether, no fault.
        world.despawn(seen);
        world.flush();
    }
}
