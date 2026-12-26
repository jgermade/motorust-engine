//! Tyres for the imported bikes. The Meshy wheels bring their tyres as
//! lumpy, low-poly rings (their outline wanders by a couple of centimetres
//! and some have smudges of the bodywork's colours), so they are cut off the
//! wheel ([`strip`]) and replaced by a true surface of revolution ([`mesh`])
//! with the round profile of a MotoGP tyre. They are slicks, as MotoGP
//! races on in the dry: no tread pattern at all, the rubber a little lighter
//! where it is scrubbed, and the compound ([`Compound`]) marked by a band
//! of colour round the sidewall, painted at startup into a texture that
//! repeats round the tyre. A motocross bike wears knobbly tyres instead
//! ([`Compound::Knobby`]): a squarer carcass on a bigger rim, with blocks of
//! rubber standing out of its tread in a staggered pattern ([`knobs`]).

use std::f32::consts::{PI, TAU};

use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    mesh::{Indices, PrimitiveTopology, VertexAttributeValues},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

use super::Design;
use crate::geometry::{random01, smoothstep, value_noise};
use crate::world::generate_mipmaps;

/// Segments round the tyre and round its cross-section.
const SEGMENTS: usize = 96;
const PROFILE: usize = 32;
/// How many times the texture repeats round the tyre.
const REPEATS: f32 = 18.0;
/// The widest part of the old tyre is measured beyond [`Shape::width_from`]
/// of the radius, and the new one is a little narrower than it.
const WIDTH_SCALE: f32 = 0.95;
/// How a kind of tyre sits on its wheel, as fractions of the wheel's radius.
/// Its cross-section is made of two half superellipses: on the crown, round
/// from one shoulder to the other, and towards the rim.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// Where the new tyre meets the rim.
    pub bead: f32,
    /// Where the old one is cut off: every triangle further out on average.
    pub strip: f32,
    /// Nor does any triangle reaching out beyond this: the spikes where the
    /// Meshy rims meet their tyres.
    pub strip_reach: f32,
    /// Beyond where the old tyre's width is measured.
    pub width_from: f32,
    /// How square the crown of the cross-section is: 2, an ellipse.
    pub crown: f32,
    /// And how square it is towards the rim: the squarer, the wider the rim
    /// it covers.
    pub flanks: f32,
}

/// A slick: the Meshy road tyres are rings from about 0.62 of the radius
/// outwards, their rims end inside that; the crown is an ellipse, round
/// from one shoulder to the other as a MotoGP tyre is (it leans over 60
/// degrees on it).
const SLICK: Shape = Shape {
    bead: 0.6,
    strip: 0.63,
    strip_reach: 0.67,
    width_from: 0.7,
    crown: 2.0,
    flanks: 4.0,
};

/// A knobbly tyre: a motocross bike's rims are big (21 and 19 inches), the
/// Meshy ones ending at 0.74 of the radius and their tyres from 0.75 out;
/// the carcass is squarer, its knobs carrying its edges, and narrows down to
/// a rim half as wide as it.
const KNOBBLY: Shape = Shape {
    bead: 0.745,
    strip: 0.745,
    strip_reach: 0.78,
    width_from: 0.8,
    crown: 2.8,
    flanks: 2.3,
};

/// A knobbly tyre's knobs: how many rows of them round the tyre, how high
/// they stand (of the cross-section's height from the rim to the crown),
/// and how long each is round the tyre (of a row's length).
const KNOB_ROWS: usize = 40;
const KNOB_HEIGHT: f32 = 0.24;
const KNOB_LENGTH: f32 = 0.5;
/// Where the knobs stand across the tread (rad round the cross-section
/// from the crown) and how wide each is (of the tyre's width), row by
/// row: one in the middle and two out on the shoulders, then two either
/// side of the middle and two lower on the shoulders.
const KNOBS_EVEN: [(f32, f32); 3] = [(0.0, 0.3), (-0.95, 0.2), (0.95, 0.2)];
const KNOBS_ODD: [(f32, f32); 4] = [(-0.45, 0.22), (0.45, 0.22), (-1.25, 0.16), (1.25, 0.16)];
/// Half the angle of the cross-section covered by the tread, from the crown
/// (rad): nearly all the way round to the sidewalls, which are short.
const TREAD_ANGLE: f32 = 82.0 * PI / 180.0;
/// Where the tread band lies across the texture (v), centred on 0.5.
const TREAD_V: f32 = 0.3;
/// Size of the tyre's texture (px): one repeat round, the whole width
/// across.
const IMAGE: UVec2 = UVec2::new(128, 256);

/// The tyres a bike wears: the compound of a slick, marked as MotoGP marks
/// it, a band round the sidewall, white on the soft, none on the medium,
/// yellow on the hard; or a motocross bike's knobbly tyres.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub enum Compound {
    Soft,
    #[default]
    Medium,
    Hard,
    /// Off-road tyres: blocks of rubber standing out of the tread, no band.
    Knobby,
}

impl Compound {
    /// The slicks.
    pub const SLICKS: [Compound; 3] = [Compound::Soft, Compound::Medium, Compound::Hard];
    /// Every kind of tyre, each with its material (see [`material`]).
    pub const ALL: [Compound; 4] = [
        Compound::Soft,
        Compound::Medium,
        Compound::Hard,
        Compound::Knobby,
    ];

    /// How it sits on its wheel.
    pub fn shape(self) -> Shape {
        match self {
            Compound::Knobby => KNOBBLY,
            _ => SLICK,
        }
    }

    /// The tyres a bike wears: an imported one's own, the medium on the
    /// others.
    pub fn of(design: Design) -> Self {
        design.model().map_or(Compound::Medium, |model| model.tyres)
    }

    /// The colour of the band round the sidewalls (sRGB), if it has one.
    fn band(self) -> Option<[f32; 3]> {
        match self {
            Compound::Soft => Some([0.9, 0.9, 0.88]),
            Compound::Medium | Compound::Knobby => None,
            Compound::Hard => Some([0.95, 0.78, 0.1]),
        }
    }
}

/// Cuts the tyre off a Meshy wheel `mesh`, in the bike's space, round
/// `axle` with `radius`: every triangle further from the axle than the
/// `shape`'s `strip` of the radius goes. Also returns half the width of the
/// tyre that should take its place (m).
pub fn strip(mut mesh: Mesh, axle: Vec3, radius: f32, shape: Shape) -> (Mesh, f32) {
    let Some(VertexAttributeValues::Float32x3(positions)) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        return (mesh, 0.0);
    };
    let from_axle = |p: &[f32; 3]| Vec2::new(p[1] - axle.y, p[2] - axle.z).length();
    let half_width = positions
        .iter()
        .filter(|p| from_axle(p) > shape.width_from * radius)
        .map(|p| (p[0] - axle.x).abs())
        .fold(0.0, f32::max)
        * WIDTH_SCALE;
    let radii: Vec<f32> = positions.iter().map(from_axle).collect();
    if let Some(Indices::U32(indices)) = mesh.indices() {
        let kept: Vec<u32> = indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|triangle| {
                let reach = triangle.iter().map(|&i| radii[i as usize]);
                let mean = reach.clone().sum::<f32>() / 3.0;
                mean <= shape.strip * radius
                    && reach.fold(0.0, f32::max) <= shape.strip_reach * radius
            })
            .flatten()
            .copied()
            .collect();
        mesh.insert_indices(Indices::U32(kept));
    }
    (mesh, half_width)
}

/// Where a point of the cross-section is, `alpha` radians round it from the
/// crown: across (-1 to 1, of the half width) and up (-1 to 1, of the half
/// height), and the outward normal for a section `half` metres big, as
/// square as the `shape` says.
fn section(alpha: f32, half: Vec2, shape: Shape) -> (Vec2, Vec2) {
    let (sin, cos) = alpha.sin_cos();
    let power = |v: f32, p: f32| v.signum() * v.abs().powf(p);
    let n = if cos >= 0.0 {
        shape.crown
    } else {
        shape.flanks
    };
    let point = Vec2::new(power(sin, 2.0 / n), power(cos, 2.0 / n));
    let normal = Vec2::new(
        power(point.x, n - 1.0) / half.x,
        power(point.y, n - 1.0) / half.y,
    );
    // At the very sides of the crown the gradient vanishes in one axis;
    // fall back to the direction of the point.
    let normal = normal.try_normalize().unwrap_or(point.normalize_or_zero());
    (point, normal)
}

/// The texture's `v` for a point `alpha` radians round the cross-section:
/// the tread in the middle band, the sidewalls on either side of it.
fn v_of(alpha: f32) -> f32 {
    let side = 0.5 - TREAD_V;
    if alpha.abs() <= TREAD_ANGLE {
        0.5 + TREAD_V * alpha / TREAD_ANGLE
    } else {
        let beyond = (alpha.abs() - TREAD_ANGLE) / (PI - TREAD_ANGLE);
        0.5 + alpha.signum() * (TREAD_V + side * beyond)
    }
}

/// The inverse of [`v_of`].
fn alpha_of(v: f32) -> f32 {
    let off = v - 0.5;
    if off.abs() <= TREAD_V {
        off / TREAD_V * TREAD_ANGLE
    } else {
        let beyond = (off.abs() - TREAD_V) / (0.5 - TREAD_V);
        off.signum() * (TREAD_ANGLE + beyond * (PI - TREAD_ANGLE))
    }
}

/// A tyre of `compound` round the X axis at the origin: `radius` to the
/// crown (of its knobs, if it has them), `half_width` at its widest,
/// sitting on the rim at its shape's `bead` of the radius. Its texture
/// coordinates go [`REPEATS`] times round and once across (see [`v_of`]).
pub fn mesh(radius: f32, half_width: f32, compound: Compound) -> Mesh {
    let shape = compound.shape();
    let bead = shape.bead * radius;
    // A knobbly tyre's carcass stands as far inside the radius as its
    // knobs stand out of it.
    let knob = if compound == Compound::Knobby {
        KNOB_HEIGHT * (radius - bead)
    } else {
        0.0
    };
    let carcass = radius - knob;
    // And as far inside its width: the knobs on its shoulders are its
    // widest part.
    let half = Vec2::new(half_width - knob, (carcass - bead) / 2.0);
    let middle = (carcass + bead) / 2.0;
    let mut positions = Vec::with_capacity((SEGMENTS + 1) * (PROFILE + 1));
    let mut normals = Vec::with_capacity(positions.capacity());
    let mut uvs = Vec::with_capacity(positions.capacity());
    for i in 0..=SEGMENTS {
        let angle = i as f32 / SEGMENTS as f32 * TAU;
        let (sin, cos) = angle.sin_cos();
        for j in 0..=PROFILE {
            let alpha = -PI + TAU * j as f32 / PROFILE as f32;
            let (point, normal) = section(alpha, half, shape);
            let across = point.x * half.x;
            let out = middle + point.y * half.y;
            positions.push([across, out * cos, out * sin]);
            normals.push([normal.x, normal.y * cos, normal.y * sin]);
            uvs.push([i as f32 / SEGMENTS as f32 * REPEATS, v_of(alpha)]);
        }
    }
    let row = (PROFILE + 1) as u32;
    let mut indices = Vec::with_capacity(SEGMENTS * PROFILE * 6);
    for i in 0..SEGMENTS as u32 {
        for j in 0..PROFILE as u32 {
            // Counter-clockwise seen from outside, so that the outside is
            // the face that is drawn.
            let (a, b) = (i * row + j, (i + 1) * row + j);
            indices.extend([a, b, a + 1, b, b + 1, a + 1]);
        }
    }
    if knob > 0.0 {
        knobs(
            &mut positions,
            &mut normals,
            &mut uvs,
            &mut indices,
            Knobs {
                middle,
                half,
                shape,
                height: knob,
            },
        );
    }
    let mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    .with_inserted_indices(Indices::U32(indices));
    mesh.with_generated_tangents()
        .expect("the tyre has normals and texture coordinates")
}

/// A knobbly tyre's carcass, for its knobs to stand on: the middle of its
/// cross-section from the axle and its half size (m), its shape, and how
/// high the knobs stand out of it (m).
struct Knobs {
    middle: f32,
    half: Vec2,
    shape: Shape,
    height: f32,
}

/// Adds a knobbly tyre's knobs to its carcass's mesh: [`KNOB_ROWS`] rows
/// round it, staggered ([`KNOBS_EVEN`], [`KNOBS_ODD`]), each knob a block of
/// rubber standing [`Knobs::height`] out of the carcass, its top a little
/// smaller than its foot, drawn flat (each face its own corners), with no
/// face underneath.
fn knobs(
    positions: &mut Vec<[f32; 3]>,
    normals: &mut Vec<[f32; 3]>,
    uvs: &mut Vec<[f32; 2]>,
    indices: &mut Vec<u32>,
    carcass: Knobs,
) {
    let Knobs {
        middle,
        half,
        shape,
        height,
    } = carcass;
    // A point of the carcass, `angle` round the tyre and `alpha` round the
    // cross-section, and its outward normal.
    let surface = |angle: f32, alpha: f32| {
        let (sin, cos) = angle.sin_cos();
        let (point, normal) = section(alpha, half, shape);
        let out = middle + point.y * half.y;
        (
            Vec3::new(point.x * half.x, out * cos, out * sin),
            Vec3::new(normal.x, normal.y * cos, normal.y * sin).normalize(),
        )
    };
    let pitch = TAU / KNOB_ROWS as f32;
    for row in 0..KNOB_ROWS {
        let angle = row as f32 * pitch;
        let knobs: &[(f32, f32)] = if row % 2 == 0 {
            &KNOBS_EVEN
        } else {
            &KNOBS_ODD
        };
        for &(alpha, width) in knobs {
            let (foot, normal) = surface(angle, alpha);
            // Round the tyre, and across it.
            let round = Vec3::new(0.0, -angle.sin(), angle.cos());
            let across = normal.cross(round).normalize();
            let length = KNOB_LENGTH * pitch * (middle + half.y);
            let width = width * 2.0 * half.x;
            // Sunk a little into the carcass, so that no gap shows under
            // it where the carcass curves away.
            let base = foot - normal * height * 0.3;
            // The top is flat and the tyre round: lowered by as much as its
            // ends would stand out of the circle through its middle.
            let reach = middle + half.y + height;
            let sagitta = (0.4 * length).powi(2) / (2.0 * reach);
            let top = foot + normal * (height - sagitta);
            let corner = |centre: Vec3, scale: f32, a: f32, b: f32| {
                centre + round * (a * length * scale / 2.0) + across * (b * width * scale / 2.0)
            };
            let bottom = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                .map(|(a, b)| corner(base, 1.0, a, b));
            let upper = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                .map(|(a, b)| corner(top, 0.8, a, b));
            let v = v_of(alpha);
            let mut face = |quad: [Vec3; 4], outward: Vec3| {
                let normal = (quad[1] - quad[0])
                    .cross(quad[2] - quad[0])
                    .normalize_or_zero();
                // Counter-clockwise seen from outside.
                let quad = if normal.dot(outward) < 0.0 {
                    [quad[0], quad[3], quad[2], quad[1]]
                } else {
                    quad
                };
                let normal = (quad[1] - quad[0])
                    .cross(quad[2] - quad[0])
                    .normalize_or_zero();
                let first = positions.len() as u32;
                for (k, point) in quad.into_iter().enumerate() {
                    positions.push(point.to_array());
                    normals.push(normal.to_array());
                    uvs.push([(angle / TAU + k as f32 * 0.002) * REPEATS, v]);
                }
                indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
            };
            face(upper, normal);
            for side in 0..4 {
                let next = (side + 1) % 4;
                let quad = [bottom[side], bottom[next], upper[next], upper[side]];
                let centre = quad.iter().copied().sum::<Vec3>() / 4.0;
                face(quad, centre - (base + top) / 2.0);
            }
        }
    }
}

/// The rubber's shades (sRGB): the tread, a little lighter where it is
/// scrubbed in the middle, and the sidewalls.
const TREAD_RUBBER: f32 = 0.13;
const SCRUBBED: f32 = 0.03;
const SIDEWALL_RUBBER: f32 = 0.09;
/// Where the band runs round the sidewalls (rad from the crown).
const BAND: (f32, f32) = (2.0, 2.12);

/// The colour texture of a slick of `compound`: smooth rubber with its own
/// grain, scrubbed on the tread, and the compound's band on the sidewalls.
pub fn image_of(compound: Compound) -> Image {
    let (width, height) = (IMAGE.x as usize, IMAGE.y as usize);
    let band = compound.band();
    let mut color = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        let v = (y as f32 + 0.5) / height as f32;
        let alpha = alpha_of(v).abs();
        let t = (v - 0.5) / TREAD_V;
        // A knobbly tyre is never scrubbed smooth.
        let scrubbed = if compound == Compound::Knobby {
            0.0
        } else {
            SCRUBBED
        };
        for x in 0..width {
            // The rubber's own grain, so it does not look painted; the
            // noise repeats round the tyre with the texture.
            let point = Vec2::new(x as f32, y as f32) * 0.35;
            let round = Vec2::new(width as f32 * 0.35, 0.0);
            let along = x as f32 / width as f32;
            let noise = value_noise(point).lerp(value_noise(point - round), along);
            let grain = (noise - 0.5) * 0.02 + (random01((y * width + x) as u32) - 0.5) * 0.012;
            let rubber = if alpha <= TREAD_ANGLE {
                TREAD_RUBBER + scrubbed * (1.0 - smoothstep(0.3, 0.85, t.abs()))
            } else {
                SIDEWALL_RUBBER.lerp(
                    TREAD_RUBBER,
                    1.0 - smoothstep(0.0, 0.2, alpha - TREAD_ANGLE),
                )
            };
            let shade = rubber + grain;
            let rgb = match band {
                Some(band) => {
                    let on = smoothstep(BAND.0 - 0.02, BAND.0 + 0.02, alpha)
                        * (1.0 - smoothstep(BAND.1 - 0.02, BAND.1 + 0.02, alpha));
                    band.map(|c| shade.lerp(c, on))
                }
                None => [shade; 3],
            };
            color.extend(rgb.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8));
            color.push(255);
        }
    }
    image(color, TextureFormat::Rgba8UnormSrgb)
}

/// An image of the texture's size that repeats round the tyre, with mipmaps.
fn image(data: Vec<u8>, format: TextureFormat) -> Image {
    let mut image = Image::new(
        Extent3d {
            width: IMAGE.x,
            height: IMAGE.y,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    generate_mipmaps(&mut image);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 8,
        ..default()
    });
    image
}

/// The material of a tyre of `compound`: rubber with a satin sheen, or,
/// knobbly, matt.
pub fn material(compound: Compound, images: &mut Assets<Image>) -> StandardMaterial {
    let knobbly = compound == Compound::Knobby;
    StandardMaterial {
        base_color_texture: Some(images.add(image_of(compound))),
        perceptual_roughness: if knobbly { 0.85 } else { 0.62 },
        reflectance: if knobbly { 0.2 } else { 0.3 },
        ..default()
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod tests {
    use super::*;

    #[test]
    fn every_face_of_the_tyre_is_drawn_from_outside() {
        for compound in Compound::ALL {
            every_face_drawn_from_outside(&mesh(0.3, 0.07, compound));
        }
    }

    fn every_face_drawn_from_outside(tyre: &Mesh) {
        let Some(VertexAttributeValues::Float32x3(positions)) =
            tyre.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("no positions");
        };
        let Some(VertexAttributeValues::Float32x3(normals)) =
            tyre.attribute(Mesh::ATTRIBUTE_NORMAL)
        else {
            panic!("no normals");
        };
        let Some(Indices::U32(indices)) = tyre.indices() else {
            panic!("no indices");
        };
        // The front of each triangle (counter-clockwise, as drawn) faces the
        // way its corners' normals point: out of the tyre.
        for corners in indices.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|k| Vec3::from(positions[corners[k] as usize]));
            let front = (b - a).cross(c - a);
            if front.length() < 1e-9 {
                continue;
            }
            let normal: Vec3 = corners
                .iter()
                .map(|&k| Vec3::from(normals[k as usize]))
                .sum();
            assert!(front.dot(normal) > 0.0, "a face turned inwards at {a}");
        }
    }

    #[test]
    fn the_tyre_is_round_and_sits_on_its_rim() {
        let (radius, half_width) = (0.3, 0.07);
        let tyre = mesh(radius, half_width, Compound::Medium);
        let Some(VertexAttributeValues::Float32x3(positions)) =
            tyre.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("no positions");
        };
        // The crown of every segment round it is exactly at the radius.
        let per_segment = PROFILE + 1;
        for segment in positions.chunks(per_segment) {
            let outer = segment
                .iter()
                .map(|p| Vec2::new(p[1], p[2]).length())
                .fold(0.0, f32::max);
            assert!((outer - radius).abs() < 1e-4, "{outer}");
            let inner = segment
                .iter()
                .map(|p| Vec2::new(p[1], p[2]).length())
                .fold(f32::MAX, f32::min);
            assert!((inner - SLICK.bead * radius).abs() < 1e-4, "{inner}");
        }
        let widest = positions.iter().map(|p| p[0].abs()).fold(0.0, f32::max);
        assert!((widest - half_width).abs() < 1e-4);
        assert!(tyre.attribute(Mesh::ATTRIBUTE_TANGENT).is_some());
    }

    #[test]
    fn normals_point_out_of_the_cross_section() {
        let half = Vec2::new(0.07, 0.06);
        for j in 0..PROFILE {
            let alpha = -PI + TAU * (j as f32 + 0.5) / PROFILE as f32;
            for shape in [SLICK, KNOBBLY] {
                let (point, normal) = section(alpha, half, shape);
                assert!(point.dot(normal) > 0.0, "{alpha}");
                assert!((normal.length() - 1.0).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn the_texture_maps_the_tread_to_the_middle_band() {
        for alpha in [-3.0, -1.5, -0.5, 0.0, 0.7, 1.4, 2.9] {
            assert!((alpha_of(v_of(alpha)) - alpha).abs() < 1e-4);
        }
        assert_eq!(v_of(0.0), 0.5);
        assert!((v_of(TREAD_ANGLE) - (0.5 + TREAD_V)).abs() < 1e-6);
        assert!((v_of(-PI)).abs() < 1e-6 && (v_of(PI) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn slicks_are_smooth_with_their_compound_on_the_sidewall() {
        for compound in Compound::SLICKS {
            let image = image_of(compound);
            let data = image.data.unwrap();
            let pixel = |x: u32, y: u32| {
                let i = ((y * IMAGE.x + x) * 4) as usize;
                [data[i], data[i + 1], data[i + 2]]
            };
            // No grooves: the tread is all rubber, none darker than it.
            let tread = (IMAGE.y / 2 - 40..IMAGE.y / 2 + 40)
                .flat_map(|y| (0..IMAGE.x).map(move |x| (x, y)))
                .map(|(x, y)| pixel(x, y)[0])
                .collect::<Vec<_>>();
            let (low, high) = (tread.iter().min().unwrap(), tread.iter().max().unwrap());
            assert!(high - low < 25, "{compound:?}: {low}..{high}");
            // The band, where the compound has one: white or yellow.
            let v = v_of((BAND.0 + BAND.1) / 2.0);
            let band = pixel(10, (v * IMAGE.y as f32) as u32);
            match compound {
                Compound::Soft => assert!(band.iter().all(|&c| c > 200), "{band:?}"),
                Compound::Hard => assert!(band[0] > 200 && band[2] < 80, "{band:?}"),
                Compound::Medium | Compound::Knobby => {
                    assert!(band.iter().all(|&c| c < 60), "{band:?}")
                }
            }
        }
    }

    #[test]
    fn the_crown_is_round_from_shoulder_to_shoulder() {
        // Half way out to the shoulder the tread has dropped as much as on
        // an ellipse: round, not flat-topped.
        let half = Vec2::new(0.08, 0.06);
        let (top, _) = section(0.0, half, SLICK);
        let (shoulder, normal) = section(PI / 4.0, half, SLICK);
        assert!((top.y - 1.0).abs() < 1e-5);
        let ellipse = (1.0 - shoulder.x * shoulder.x).sqrt();
        assert!((shoulder.y - ellipse).abs() < 1e-3, "{shoulder:?}");
        // Leaning over 60 degrees, the bike is still on the tread.
        let lean = normal.x.atan2(normal.y);
        assert!(lean < TREAD_ANGLE);
        let (edge, normal) = section(TREAD_ANGLE, half, SLICK);
        assert!(
            normal.x.atan2(normal.y) > 60f32.to_radians(),
            "{edge:?} {normal:?}"
        );
    }

    #[test]
    fn the_texture_repeats_seamlessly_round_the_tyre() {
        let image = image_of(Compound::Medium);
        let data = image.data.unwrap();
        let shade = |x: u32, y: u32| data[((y * IMAGE.x + x) * 4) as usize] as i32;
        for y in [40, 100, 128, 160, 220] {
            let (first, last) = (shade(0, y), shade(IMAGE.x - 1, y));
            assert!((first - last).abs() < 12, "{y}: {first} {last}");
        }
    }

    #[test]
    fn stripping_leaves_the_rim_and_takes_the_tyre() {
        // A flat ring of triangles from the axle out to the radius.
        let (axle, radius) = (Vec3::new(0.0, 0.3, -0.7), 0.3);
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        for k in 0..20 {
            let r0 = radius * k as f32 / 20.0;
            let r1 = radius * (k + 1) as f32 / 20.0;
            let base = positions.len() as u32;
            for (r, x) in [(r0, -0.05), (r1, -0.05), (r1, 0.05)] {
                positions.push([axle.x + x, axle.y + r, axle.z]);
            }
            indices.extend([base, base + 1, base + 2]);
        }
        let ring = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_indices(Indices::U32(indices));
        let (rim, half_width) = strip(ring, axle, radius, SLICK);
        let kept = rim.indices().unwrap().len() / 3;
        assert!(kept > 5 && kept < 20, "{kept}");
        assert!((half_width - 0.05 * WIDTH_SCALE).abs() < 1e-5);
    }

    #[test]
    fn knobbly_tyres_stand_on_their_knobs_round_a_big_rim() {
        let (radius, half_width) = (0.33, 0.06);
        let tyre = mesh(radius, half_width, Compound::Knobby);
        let Some(VertexAttributeValues::Float32x3(positions)) =
            tyre.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("no positions");
        };
        let from_axle = |p: &[f32; 3]| Vec2::new(p[1], p[2]).length();
        let carcass = (SEGMENTS + 1) * (PROFILE + 1);
        let (rubber, blocks) = positions.split_at(carcass);
        // The carcass from the rim out to under the knobs; the knobs out to
        // the radius, no further.
        let inner = rubber.iter().map(from_axle).fold(f32::MAX, f32::min);
        assert!((inner - KNOBBLY.bead * radius).abs() < 1e-4, "{inner}");
        let knob = KNOB_HEIGHT * radius * (1.0 - KNOBBLY.bead);
        let crown = rubber.iter().map(from_axle).fold(0.0, f32::max);
        assert!((crown - (radius - knob)).abs() < 1e-4, "{crown}");
        let outer = blocks.iter().map(from_axle).fold(0.0, f32::max);
        assert!(
            outer <= radius + 1e-4 && outer > radius - knob * 0.2,
            "{outer}"
        );
        // Every knob: a top and four sides, four corners each.
        let per_row = (KNOBS_EVEN.len() + KNOBS_ODD.len()) as f32 / 2.0;
        let count = blocks.len() / 20;
        assert_eq!(count, (KNOB_ROWS as f32 * per_row) as usize);
        assert!(blocks.iter().all(|p| p[0].abs() <= half_width * 1.05));
    }

    #[test]
    fn a_knobbly_tyre_is_cut_off_outside_its_big_rim() {
        // A flat ring of triangles from the axle out to the radius: what is
        // left of it ends at the rim of a motocross wheel.
        let (axle, radius) = (Vec3::new(0.0, 0.33, -0.7), 0.33);
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        for k in 0..40 {
            let r0 = radius * k as f32 / 40.0;
            let r1 = radius * (k + 1) as f32 / 40.0;
            let base = positions.len() as u32;
            for (r, x) in [(r0, -0.05), (r1, -0.05), (r1, 0.05)] {
                positions.push([axle.x + x, axle.y + r, axle.z]);
            }
            indices.extend([base, base + 1, base + 2]);
        }
        let ring = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_indices(Indices::U32(indices));
        let (rim, _) = strip(ring, axle, radius, Compound::Knobby.shape());
        // The triangles out to 0.75 of the radius (their middles under
        // 0.745 of it) stay.
        assert_eq!(rim.indices().unwrap().len() / 3, 30);
    }

    pub fn the_imported_bikes_wear_every_compound_on(roster: &'static crate::bike::Roster) {
        let worn: Vec<Compound> = super::super::designs::every(roster)
            .into_iter()
            .filter(|design| design.model().is_some())
            .map(Compound::of)
            .collect();
        for compound in Compound::SLICKS {
            assert!(worn.contains(&compound), "{compound:?}");
        }
    }
}
