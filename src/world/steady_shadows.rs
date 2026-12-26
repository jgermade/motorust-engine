//! Shadows whose edges lie still as the camera sees wider and narrower.
//!
//! Bevy keeps the texels of the sun's shadow maps where they are in the world
//! as the camera moves and turns, so that no edge crawls, but it makes each
//! map only as wide as what the camera sees of its cascade. Behind a bike the
//! camera sees wider the faster it goes (see [`crate::camera`]), a little
//! more or less every frame: every map was a metre wider or narrower time and
//! again, its texels (a third of a metre each in the last) all somewhere else, and
//! the edges of every shadow with them. The bigger the shadow and the
//! further, the more it flickered.
//!
//! Here each map keeps its width while what is seen fits in it and is not far
//! less: a bike speeding up, they grow a few times, a good step each; after
//! that they stay.

use bevy::light::cascade::{Cascade, Cascades};
use bevy::light::{
    CascadeShadowConfig, DirectionalLight, DirectionalLightShadowMap, SimulationLightSystems,
};
use bevy::math::Vec3A;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;

/// How much wider than needed a map is made when it has to grow, and under
/// what share of its width what is seen has to be for it to be made again.
/// (What the camera sees behind a bike at its slowest is 0.64 of what it sees
/// at its fastest.)
const ROOM: f32 = 1.08;
const TOO_WIDE: f32 = 0.55;

pub struct SteadyShadowsPlugin;

impl Plugin for SteadyShadowsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            hold_cascades
                .after(SimulationLightSystems::UpdateDirectionalLightCascades)
                .before(SimulationLightSystems::UpdateLightFrusta),
        );
    }
}

/// How wide a map is (m) for a cascade that needs `needed`, one that was
/// `held` wide: a whole number, for its texels to be told exactly.
fn width(held: Option<f32>, needed: f32) -> f32 {
    match held {
        Some(held) if needed <= held && needed > TOO_WIDE * held => held,
        _ => (ROOM * needed).ceil(),
    }
}

/// Lays the cascades Bevy has just laid again, each as wide as it was.
fn hold_cascades(
    shadow_map: Option<Res<DirectionalLightShadowMap>>,
    views: Query<(&GlobalTransform, &Projection)>,
    mut suns: Query<(
        Entity,
        &GlobalTransform,
        &DirectionalLight,
        &CascadeShadowConfig,
        &mut Cascades,
    )>,
    mut held: Local<HashMap<(Entity, Entity), Vec<f32>>>,
) {
    // (None where nothing is drawn.)
    let Some(shadow_map) = shadow_map else {
        return;
    };
    let mut now = HashMap::default();
    for (sun, light_at, light, config, mut cascades) in &mut suns {
        if !light.shadow_maps_enabled {
            continue;
        }
        let toward = Mat4::from_quat(light_at.rotation());
        for (&view, cascades) in cascades.cascades.iter_mut() {
            let Ok((view_at, projection)) = views.get(view) else {
                continue;
            };
            let light_from_view = toward.transpose() * view_at.to_matrix();
            let was = held.get(&(sun, view)).filter(|w| w.len() == cascades.len());
            // Where each begins and ends, as Bevy has them.
            let near = |k: usize| match k {
                0 => config.minimum_distance,
                k => (1.0 - config.overlap_proportion) * config.bounds[k - 1],
            };
            let widths = (cascades.iter_mut().zip(&config.bounds).enumerate())
                .map(|(k, (cascade, &far))| {
                    let corners = projection.get_frustum_corners(-near(k), -far);
                    let across = (corners[0] - corners[6]).length();
                    let needed = across.max((corners[4] - corners[6]).length());
                    let wide = width(was.map(|was| was[k]), needed);
                    let corners = corners.map(|at| light_from_view.transform_point3a(at));
                    *cascade = laid(corners, wide, shadow_map.size as f32, toward);
                    wide
                })
                .collect();
            now.insert((sun, view), widths);
        }
    }
    *held = now;
}

/// The cascade round `corners` (seen from the light), `wide` m each way, its
/// map of `size` texels: its middle on a whole texel, so that they stay where
/// they are in the world. (`toward` is the light's rotation.) As Bevy's own.
fn laid(corners: [Vec3A; 8], wide: f32, size: f32, toward: Mat4) -> Cascade {
    let low = corners.into_iter().fold(Vec3A::MAX, Vec3A::min);
    let high = corners.into_iter().fold(Vec3A::MIN, Vec3A::max);
    let texel_size = wide / size;
    let whole = |at: f32| (at / texel_size).floor() * texel_size;
    let middle = Vec3A::new(
        whole(0.5 * (low.x + high.x)),
        whole(0.5 * (low.y + high.y)),
        // (The nearest to the light.)
        high.z,
    );
    let back = toward.transpose();
    let cascade_from_world =
        Mat4::from_cols(back.x_axis, back.y_axis, back.z_axis, (-middle).extend(1.0));
    let world_from_cascade = Mat4::from_cols(
        toward.x_axis,
        toward.y_axis,
        toward.z_axis,
        toward * middle.extend(1.0),
    );
    let clip_from_cascade = Mat4::from_cols(
        Vec4::new(2.0 / wide, 0.0, 0.0, 0.0),
        Vec4::new(0.0, 2.0 / wide, 0.0, 0.0),
        Vec4::new(0.0, 0.0, (high.z - low.z).recip(), 0.0),
        Vec4::new(0.0, 0.0, 1.0, 1.0),
    );
    Cascade {
        world_from_cascade,
        clip_from_cascade,
        clip_from_world: clip_from_cascade * cascade_from_world,
        texel_size,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::camera::CameraProjection;

    fn seen(fov: f32, near: f32, far: f32) -> [Vec3A; 8] {
        PerspectiveProjection {
            fov,
            aspect_ratio: 16.0 / 9.0,
            ..default()
        }
        .get_frustum_corners(-near, -far)
    }

    #[test]
    fn a_map_grows_a_few_times_and_then_stays() {
        // Speeding up, braking and speeding up again, seeing wider and
        // narrower: it grows on the way to the widest, the first time.
        let mut held = None;
        let mut widths = Vec::new();
        for frame in 0..1200 {
            let share = 0.5 - 0.5 * (frame as f32 / 1200.0 * 6.0 * std::f32::consts::PI).cos();
            let corners = seen(1.05 + 0.42 * share, 0.1, 250.0);
            let needed = (corners[0] - corners[6])
                .length()
                .max((corners[4] - corners[6]).length());
            let wide = width(held, needed);
            assert!(wide >= needed, "{wide} m, {needed} m seen");
            if held != Some(wide) {
                widths.push(wide);
            }
            held = Some(wide);
        }
        assert!(widths.len() < 9, "{widths:?}");
        assert_eq!(width(Some(100.0), 30.0), 33.0, "far too wide, made again");
    }

    #[test]
    fn its_texels_lie_still_as_the_camera_moves() {
        let toward = Mat4::from_quat(
            Transform::default()
                .looking_to(Vec3::new(-0.6, -0.4, 0.7), Vec3::Y)
                .rotation,
        );
        // What texel (and where in it) a place in the world is seen at.
        let texel = |at: Vec3, turned: f32, fov: f32| {
            let view = Transform::from_translation(at).with_rotation(Quat::from_rotation_y(turned));
            let from_view = toward.transpose() * view.to_matrix();
            let corners = seen(fov, 0.1, 250.0).map(|at| from_view.transform_point3a(at));
            let cascade = laid(corners, 900.0, 2048.0, toward);
            let place = Vec3::new(40.0, 3.0, -60.0);
            0.5 * 2048.0 * cascade.clip_from_world.transform_point3(place).xy()
        };
        let first = texel(Vec3::ZERO, 0.0, 1.2);
        for k in 1..40 {
            let t = k as f32;
            let here = texel(
                Vec3::new(1.3 * t, 0.1 * t, -2.1 * t),
                0.03 * t,
                1.2 + 0.004 * t,
            );
            let moved = here - first;
            let off = (moved - moved.round()).abs().max_element();
            assert!(off < 0.02, "{off} of a texel off at {k}");
        }
    }
}
