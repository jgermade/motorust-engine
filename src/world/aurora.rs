//! The aurora over a polar twilight ([`SkyStyle::Polar`]): a few curtains of
//! light hanging in the sky, winding across it, green at their feet and
//! violet up high, their rays drifting along them.
//!
//! Each curtain is a ribbon of quads far off, its rays a texture, added to
//! the sky; every frame it costs moving that texture along it. The engine's.
//!
//! [`SkyStyle::Polar`]: super::scenery::SkyStyle::Polar

use std::f32::consts::TAU;

use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    light::NotShadowCaster,
    math::Affine2,
    mesh::Indices,
    prelude::*,
    render::render_resource::{Extent3d, PrimitiveTopology, TextureDimension, TextureFormat},
};

use super::sky::direction;
use crate::geometry::{fbm, smoothstep};

/// How far off the curtains hang (m from the camera): before the dome and
/// the stars, behind the clouds' ring.
const DISTANCE: f32 = 4260.0;
/// In how many strips each is laid along itself, and how many times its
/// texture goes along it.
const STRIPS: usize = 96;
const REPEATS: f32 = 3.0;
/// The rays' picture (px).
const IMAGE: UVec2 = UVec2::new(1024, 128);
/// The aurora's colours, from its foot up.
const FOOT: Vec3 = Vec3::new(0.35, 1.0, 0.62);
const TOP: Vec3 = Vec3::new(0.5, 0.28, 0.95);

/// A curtain: from which heading to which it goes (rad, see
/// [`direction`]), how high its foot is over the horizon at its middle
/// (rad), how much it winds up and down (rad), how tall it is (rad), how
/// bright, and how fast its rays drift along it (of its texture a second).
struct Curtain {
    from: f32,
    to: f32,
    foot: f32,
    winds: f32,
    tall: f32,
    bright: f32,
    drift: f32,
}

/// The curtains: a great one low across the north, which most of a lap faces
/// at some time, one over it, fainter, and the same across the south.
const CURTAINS: [Curtain; 4] = [
    Curtain {
        from: -0.34 * TAU,
        to: 0.22 * TAU,
        foot: 0.17,
        winds: 0.07,
        tall: 0.5,
        bright: 1.15,
        drift: 0.006,
    },
    Curtain {
        from: -0.2 * TAU,
        to: 0.3 * TAU,
        foot: 0.46,
        winds: 0.14,
        tall: 0.5,
        bright: 0.6,
        drift: -0.004,
    },
    Curtain {
        from: 0.26 * TAU,
        to: 0.68 * TAU,
        foot: 0.18,
        winds: 0.07,
        tall: 0.46,
        bright: 0.95,
        drift: 0.005,
    },
    Curtain {
        from: 0.4 * TAU,
        to: 0.74 * TAU,
        foot: 0.5,
        winds: 0.12,
        tall: 0.46,
        bright: 0.5,
        drift: -0.007,
    },
];

/// A curtain of the aurora in the sky, by its number.
#[derive(Component)]
pub struct AuroraCurtain(usize);

/// The curtains, under what holds them: to be shown only under a sky with
/// an aurora.
pub fn hang_aurora(
    sky: &mut ChildSpawnerCommands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) -> Entity {
    let rays = images.add(rays_image());
    sky.spawn((Transform::default(), Visibility::Hidden))
        .with_children(|aurora| {
            for (number, curtain) in CURTAINS.iter().enumerate() {
                aurora.spawn((
                    AuroraCurtain(number),
                    Mesh3d(meshes.add(curtain.mesh(number))),
                    MeshMaterial3d(materials.add(StandardMaterial {
                        base_color_texture: Some(rays.clone()),
                        alpha_mode: AlphaMode::Add,
                        unlit: true,
                        fog_enabled: false,
                        cull_mode: None,
                        double_sided: true,
                        ..default()
                    })),
                    Transform::default(),
                    NotShadowCaster,
                ));
            }
        })
        .id()
}

/// The rays drift along the curtains, while they are seen.
pub fn drift_aurora(
    time: Res<Time>,
    curtains: Query<(
        &AuroraCurtain,
        &MeshMaterial3d<StandardMaterial>,
        &InheritedVisibility,
    )>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    for (curtain, material, visible) in &curtains {
        if !visible.get() {
            continue;
        }
        if let Some(mut material) = materials.get_mut(&material.0) {
            let along = (time.elapsed_secs() * CURTAINS[curtain.0].drift).rem_euclid(1.0);
            material.uv_transform = Affine2::from_translation(Vec2::new(along, 0.0));
        }
    }
}

impl Curtain {
    /// How high its foot is over the horizon (rad), `t` of the way along it.
    fn foot_at(&self, number: usize, t: f32) -> f32 {
        let own = 37.0 * number as f32;
        let wind = fbm(Vec2::new(t * 5.0 + own, 0.5), 3) - 0.5;
        self.foot + 2.0 * self.winds * wind
    }

    /// The ribbon: brightest at its middle, fading out to its ends.
    fn mesh(&self, number: usize) -> Mesh {
        const ROWS: [f32; 5] = [0.0, 0.12, 0.35, 0.65, 1.0];
        let mut positions: Vec<[f32; 3]> = Vec::new();
        let mut uvs: Vec<[f32; 2]> = Vec::new();
        let mut colors: Vec<[f32; 4]> = Vec::new();
        for strip in 0..=STRIPS {
            let t = strip as f32 / STRIPS as f32;
            // It folds back and forth a little as it goes.
            let fold = 0.05 * (t * 31.0 + number as f32).sin();
            let azimuth = self.from.lerp(self.to, t) + fold;
            let foot = self.foot_at(number, t);
            let ends = smoothstep(0.0, 0.22, t) * smoothstep(0.0, 0.22, 1.0 - t);
            let tall = self.tall * (0.6 + 0.8 * fbm(Vec2::new(t * 7.0, 9.0 + number as f32), 2));
            for up in ROWS {
                let at = direction(azimuth, foot + up * tall) * DISTANCE;
                let color = FOOT.lerp(TOP, smoothstep(0.15, 0.85, up)) * self.bright * ends;
                positions.push(at.to_array());
                uvs.push([t * REPEATS, 1.0 - up]);
                colors.push([color.x, color.y, color.z, 1.0]);
            }
        }
        let rows = ROWS.len() as u32;
        let mut indices = Vec::new();
        for strip in 0..STRIPS as u32 {
            for row in 0..rows - 1 {
                let a = strip * rows + row;
                let b = a + rows;
                indices.extend([a, b, a + 1, a + 1, b, b + 1]);
            }
        }
        let normals = vec![[0.0, -1.0, 0.0]; positions.len()];
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
        .with_inserted_indices(Indices::U32(indices))
    }
}

/// How bright the rays are at `u` along the picture and `up` it (both 0 to
/// 1), and it joins itself end to end: fine rays standing in broad ones,
/// sharp at their foot and fading upwards, each its own height.
fn ray(u: f32, up: f32) -> f32 {
    // Round a circle, so that its ends meet.
    let round = |times: f32, own: f32| {
        let at = Vec2::from_angle(u * TAU) * times;
        fbm(at + Vec2::splat(own), 3)
    };
    let broad = smoothstep(0.34, 0.68, round(3.0, 11.0));
    let fine = smoothstep(0.3, 0.75, round(26.0, 53.0));
    let height = 0.35 + 0.65 * round(8.0, 29.0);
    let foot = smoothstep(0.0, 0.1, up);
    let fade = (1.0 - (up / height).min(1.0)).powf(1.4);
    foot * fade * (0.25 + 0.75 * broad) * (0.45 + 0.55 * fine)
}

fn rays_image() -> Image {
    let mut data = Vec::with_capacity((IMAGE.x * IMAGE.y * 4) as usize);
    for y in 0..IMAGE.y {
        let up = 1.0 - (y as f32 + 0.5) / IMAGE.y as f32;
        for x in 0..IMAGE.x {
            let value = (ray((x as f32 + 0.5) / IMAGE.x as f32, up) * 255.0) as u8;
            data.extend([value, value, value, 255]);
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: IMAGE.x,
            height: IMAGE.y,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..ImageSamplerDescriptor::default()
    });
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rays_join_end_to_end_and_fade_out_at_the_curtain_s_edges() {
        for k in 0..20 {
            let up = k as f32 / 19.0;
            assert!((ray(0.0, up) - ray(1.0, up)).abs() < 1e-3);
        }
        let most = |up: f32| {
            (0..200)
                .map(|k| ray(k as f32 / 200.0, up))
                .fold(0.0, f32::max)
        };
        assert!(most(0.0) < 1e-3 && most(1.0) < 1e-3);
        assert!(most(0.15) > 0.3, "{}", most(0.15));
    }

    #[test]
    fn the_curtains_hang_over_the_horizon() {
        for (number, curtain) in CURTAINS.iter().enumerate() {
            for k in 0..=50 {
                let foot = curtain.foot_at(number, k as f32 / 50.0);
                assert!(
                    foot > 0.05 && foot + 1.4 * curtain.tall < 1.57,
                    "{number}: {foot}"
                );
            }
        }
    }
}
