//! A great lone mountain across the sea, drawn finely. The land's grid is
//! too coarse that far off (cells of about 70 m) for more than a smooth cone
//! with its colours in great patches: a mountain said to be `carved` (see
//! [`super::mountains::Mountain::Cone`]) is a mesh of its own instead, in
//! rings round its top, of the side of it the circuit sees: ravines that
//! branch as they run down, sharp ridges between them, crags; and in its
//! colours, dark lava and red scoria in streaks down the slope, the snow
//! thinning out through the rock and reaching down the ravines, shrubs and
//! then forest at its foot, all a little blue with the air between.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use super::terrain::on_cores;
use crate::geometry::{fbm, smoothstep, value_noise};

/// How many rings of points it has from its top to its foot, and how many
/// points each has: about 10 m apart half way down one 1600 m across.
const RINGS: usize = 160;
const ROUND: usize = 420;
/// How far round from the way it faces the mesh goes, each way (radians),
/// and the land's own grid is left out under it, a little less.
const SIDE: f32 = 2.1;
const LEFT_OUT_SIDE: f32 = 2.0;
/// The land's grid is left out within this share of its radius: past it,
/// the two run into each other at its foot.
const LEFT_OUT: f32 = 0.9;
/// How far down the mesh's edge goes under the land there (m).
const SUNK: f32 = 12.0;

/// How deep the widest ravines are cut (m), those between them and the
/// gullies between these; and how many there would be all round.
const RAVINES: [(f32, f32); 4] = [(34.0, 17.0), (21.0, 39.0), (11.0, 83.0), (5.0, 171.0)];
/// Nothing is cut within this share of its radius from its middle.
const TOP: f32 = 0.03;
/// How high its crags stand (m), about how far apart (m).
const CRAGS: (f32, f32) = (17.0, 95.0);

/// The snow lies whole from this share of its height, and none of it but
/// in the ravines under this one.
const SNOW: (f32, f32) = (0.5, 0.8);
/// Forest up to this share of it, and shrubs up to this one.
const FOREST: f32 = 0.3;
const SHRUBS: f32 = 0.47;

/// One, as it stands: the heights of its mesh's points.
pub(super) struct Peak {
    center: Vec2,
    radius: f32,
    /// The way it faces, from its middle: to the circuit.
    facing: Vec2,
    /// Its height over the land (m), for its colours.
    height: f32,
    heights: Vec<f32>,
}

impl Peak {
    /// The mountain `radius` metres across at its foot round `center`,
    /// `height` high, seen from `from`, on land whose height `land` gives.
    pub(super) fn new(
        center: Vec2,
        radius: f32,
        height: f32,
        from: Vec2,
        threads: usize,
        land: impl Fn(Vec2) -> f32 + Sync,
    ) -> Self {
        let mut peak = Self {
            center,
            radius,
            facing: (from - center).normalize_or(Vec2::Y),
            height,
            heights: Vec::new(),
        };
        let points: Vec<(Vec2, f32)> = (0..=RINGS)
            .flat_map(|ring| (0..=ROUND).map(move |k| (ring, k)))
            .map(|(ring, k)| (peak.point(ring, k), ring as f32 / RINGS as f32))
            .collect();
        peak.heights = on_cores(&points, threads, |part: &[(Vec2, f32)]| {
            part.iter()
                .map(|&(point, reach)| {
                    let sunk = SUNK * smoothstep(LEFT_OUT, 1.0, reach);
                    land(point) + peak.carving(point) - sunk
                })
                .collect()
        });
        peak
    }

    /// Where the point `k` of the ring `ring` is.
    fn point(&self, ring: usize, k: usize) -> Vec2 {
        let turn = SIDE * (2.0 * k as f32 / ROUND as f32 - 1.0);
        let out = self.radius * ring as f32 / RINGS as f32;
        self.center + Vec2::from_angle(turn).rotate(self.facing) * out
    }

    /// Whether the land's own grid is left out at `point`.
    pub(super) fn covers(&self, point: Vec2) -> bool {
        let out = point - self.center;
        out.length() < LEFT_OUT * self.radius && self.facing.angle_to(out).abs() < LEFT_OUT_SIDE
    }

    /// What the weather has cut out of it and left standing at `point`
    /// (m): its ravines, more of them the lower, running into each other as
    /// they come down, and its crags.
    fn carving(&self, point: Vec2) -> f32 {
        let out = point - self.center;
        let reach = out.length() / self.radius;
        if reach < TOP {
            // (Its very top lies no way from its middle.)
            return 0.0;
        }
        // (Counted from its back, which is not drawn: no seam shows.)
        let turn = self.facing.angle_to(out) / std::f32::consts::TAU;
        let foot = 1.0 - smoothstep(0.7, 0.98, reach);
        // Each wanders as it runs down.
        let wander = 0.05 * (fbm(point / 260.0, 3) - 0.5) + 0.012 * (fbm(point / 70.0, 2) - 0.5);
        let mut cut = 0.0;
        for (k, (depth, count)) in RAVINES.into_iter().enumerate() {
            // (None where they would be narrower than the mesh draws.)
            let wide = std::f32::consts::TAU * reach * self.radius / count;
            let drawn = smoothstep(22.0, 55.0, wide);
            let across = (turn + wander) * count;
            let noise = value_noise(Vec2::new(across + 31.0 * k as f32, reach * 2.3));
            // Sharp at the bottom, wide open above.
            let ravine = 1.0 - (2.0 * noise - 1.0).abs();
            cut += depth * drawn * ravine * ravine;
        }
        let high = smoothstep(TOP, 0.2, reach);
        let (tall, apart) = CRAGS;
        let crag = 1.0 - (2.0 * fbm(point / apart, 3) - 1.0).abs();
        (tall * (crag - 0.75) - cut) * high * foot
    }

    /// Its mesh, in the colours of its vertices alone.
    pub(super) fn mesh(&self) -> Mesh {
        let across = ROUND + 1;
        let at = |ring: usize, k: usize| {
            let point = self.point(ring, k);
            Vec3::new(point.x, self.heights[ring * across + k], point.y)
        };
        let count = (RINGS + 1) * across;
        let mut positions = Vec::with_capacity(count);
        let mut normals = Vec::with_capacity(count);
        let mut colors = Vec::with_capacity(count);
        let foot = self.heights[RINGS * across..]
            .iter()
            .fold(f32::INFINITY, |low, &height| low.min(height));
        for ring in 0..=RINGS {
            for k in 0..across {
                let p = at(ring, k);
                let (inner, outer) = (ring.max(2) - 1, (ring + 1).min(RINGS));
                let (left, right) = (k.saturating_sub(1), (k + 1).min(ROUND));
                let round = ring.max(1);
                let normal = (at(outer, k) - at(inner, k))
                    .cross(at(round, right) - at(round, left))
                    .normalize_or(Vec3::Y);
                let normal = if normal.y < 0.0 { -normal } else { normal };
                // How far down a ravine it is (m), as wide as they are.
                let (up, down) = (ring.saturating_sub(3), (ring + 3).min(RINGS));
                let (west, east) = (k.saturating_sub(4), (k + 4).min(ROUND));
                let round_it =
                    (at(ring, west).y + at(ring, east).y + at(up, k).y + at(down, k).y) / 4.0;
                let hollow = ((round_it - p.y) / 12.0).clamp(-1.0, 1.0);
                positions.push(p.to_array());
                normals.push(normal.to_array());
                colors.push(self.color(p, normal, hollow, foot));
            }
        }
        let mut indices = Vec::with_capacity(RINGS * ROUND * 6);
        for ring in 0..RINGS {
            for k in 0..ROUND {
                let a = (ring * across + k) as u32;
                let (b, c, d) = (a + 1, a + across as u32, a + across as u32 + 1);
                if ring > 0 {
                    indices.extend([a, b, c]);
                }
                indices.extend([c, b, d]);
            }
        }
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
        .with_inserted_indices(Indices::U32(indices))
    }

    /// Its colour at `p` (linear RGBA), facing `normal`, `hollow` down a
    /// ravine (1) or up on a ridge (-1), its foot at `foot`.
    fn color(&self, p: Vec3, normal: Vec3, hollow: f32, foot: f32) -> [f32; 4] {
        let at = Vec2::new(p.x, p.z);
        let out = at - self.center;
        let turn = self.facing.angle_to(out);
        let up = (p.y - foot) / self.height;
        // Streaks down the slope, of what has run down it.
        let streak = fbm(Vec2::new(turn * 46.0, out.length() / 420.0), 3);
        let fine = fbm(at / 26.0, 2);
        let mix = |a: [f32; 3], b: [f32; 3], t: f32| {
            let t = t.clamp(0.0, 1.0);
            [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
        };
        // Lava, grey-brown; scoria, a dull red; ash, lighter.
        let scoria = smoothstep(0.5, 0.68, fbm(at / 330.0 + Vec2::splat(4.0), 3));
        let mut color = mix([0.045, 0.04, 0.042], [0.08, 0.047, 0.037], scoria * 0.8);
        color = mix(
            color,
            [0.095, 0.087, 0.084],
            0.7 * smoothstep(0.5, 0.75, streak),
        );
        // Shrubs, then forest, their edges ragged, climbing the ravines.
        let green = up - 0.05 * hollow + 0.16 * (fbm(at / 120.0 + Vec2::splat(9.0), 3) - 0.5);
        let shrubs = 1.0 - smoothstep(SHRUBS - 0.12, SHRUBS + 0.02, green);
        color = mix(color, [0.062, 0.066, 0.034], shrubs * (0.55 + 0.5 * fine));
        let forest = 1.0 - smoothstep(FOREST - 0.06, FOREST + 0.03, green);
        let stands = 0.7 + 0.6 * fbm(at / 90.0, 3);
        color = mix(color, [0.02, 0.032, 0.02].map(|c| c * stands), forest);
        // The snow: less of it on steep faces and ridges, more down the
        // ravines, thinning out through the rock.
        let (least, whole) = SNOW;
        let lies = up + 0.09 * hollow + 0.16 * (streak - 0.5) + 0.1 * (fine - 0.5)
            - 0.35 * (0.72 - normal.y).max(0.0);
        let snow = smoothstep(0.35, 0.62, (lies - least) / (whole - least));
        let shade = 0.3 * hollow.max(0.0) + 0.25 * (fine - 0.5);
        let white = mix([0.8, 0.83, 0.88], [0.5, 0.58, 0.74], shade);
        color = mix(color, white, snow);
        // Darker down the ravines, lighter on the ridges; and a little of the
        // air (the most of it is the sky's own haze).
        let relief = 1.0 - 0.22 * hollow * (1.0 - 0.6 * snow);
        let color = mix(
            color.map(|c| c * relief),
            [0.3, 0.36, 0.48],
            0.02 + 0.04 * (1.0 - up),
        );
        [color[0], color[1], color[2], 1.0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peak() -> Peak {
        let center = Vec2::new(100.0, -2000.0);
        Peak::new(center, 1500.0, 900.0, Vec2::ZERO, 4, |point| {
            900.0 * (1.0 - point.distance(center) / 1500.0).max(0.0)
        })
    }

    #[test]
    fn a_peak_is_carved_between_its_top_and_its_foot() {
        let peak = peak();
        let carved: Vec<f32> = (0..200)
            .map(|k| peak.carving(peak.point(RINGS / 2, k * 2)))
            .collect();
        let (low, high) = (carved.iter()).fold((f32::MAX, f32::MIN), |(low, high), &cut| {
            (low.min(cut), high.max(cut))
        });
        assert!(high - low > 25.0, "from {low} to {high}");
        assert!(low > -90.0 && high < 20.0, "from {low} to {high}");
        for k in 0..=ROUND {
            assert_eq!(peak.carving(peak.point(0, k)), 0.0);
            assert_eq!(peak.carving(peak.point(RINGS, k)), 0.0);
        }
    }

    #[test]
    fn a_peak_faces_up_with_snow_on_top_and_forest_at_its_foot() {
        let peak = peak();
        let mesh = peak.mesh();
        let floats = |attribute| mesh.attribute(attribute).unwrap().as_float3().unwrap();
        assert!((floats(Mesh::ATTRIBUTE_NORMAL).iter()).all(|n| n[1] > 0.0));
        // Its triangles face up too.
        let positions = floats(Mesh::ATTRIBUTE_POSITION);
        assert!(positions.iter().flatten().all(|at| at.is_finite()));
        let indices: Vec<usize> = mesh.indices().unwrap().iter().collect();
        for triangle in indices.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|k| Vec3::from(positions[triangle[k]]));
            assert!((b - a).cross(c - a).y >= 0.0);
        }
        let mean = |ring: usize| {
            let (mut sum, foot) = (0.0, -SUNK);
            for k in 0..=ROUND {
                let point = peak.point(ring, k);
                let p = Vec3::new(point.x, peak.heights[ring * (ROUND + 1) + k], point.y);
                sum += peak.color(p, Vec3::Y, 0.0, foot)[1];
            }
            sum / (ROUND + 1) as f32
        };
        assert!(mean(8) > 0.6 && mean(RINGS * 9 / 10) < 0.15);
    }

    #[test]
    fn the_land_is_left_out_only_under_the_side_drawn() {
        let peak = peak();
        assert!(peak.covers(peak.center + peak.facing * 700.0));
        assert!(!peak.covers(peak.center - peak.facing * 700.0));
        assert!(!peak.covers(peak.center + peak.facing * 1450.0));
    }
}
