//! A motocross track's road (see [`Paving::Dirt`]): beaten earth from wall
//! to wall, rutted along where the bikes ride, and the flanks of the mounds
//! its jumps are (see [`crate::track::Jump`]) down to the ground beside it.
//!
//! [`Paving::Dirt`]: super::Paving::Dirt

use bevy::{
    asset::RenderAssetUsages, mesh::Indices, prelude::*, render::render_resource::PrimitiveTopology,
};

use super::Road;
use crate::geometry::{fbm, smoothstep};
use crate::track::{Dust, SURFACE_Y, Track};

/// In how many strips across the earth is laid: narrow enough for the ruts
/// to show.
const STRIPS: usize = 26;
/// How far past its walls the earth goes, and how far down its edge goes
/// into the ground there (m).
const PAST_WALLS: f32 = 0.6;
const EDGE_SINK: f32 = 0.16;
/// How much of the ground each repetition of the texture covers (m).
const TILE: f32 = 4.0;
/// The ruts: where they run across the road, as shares of its half width,
/// how far they wander either side (m) and over how long (m), how wide and
/// how deep they are (m), and how much darker the earth is in them.
const RUTS: [f32; 5] = [-0.62, -0.28, 0.02, 0.33, 0.66];
const WANDER: f32 = 0.9;
const WANDER_LENGTH: f32 = 34.0;
const RUT_WIDTH: f32 = 0.42;
const RUT_DEPTH: f32 = 0.05;
const RUT_SHADE: f32 = 0.34;
/// How far out the flank of a mound goes for each metre it stands (m), and
/// under this height (m) it has none.
const FLANK_SLOPE: f32 = 1.15;
const FLANK_FROM: f32 = 0.04;

/// A jump is to be seen coming, flat out, on a road all of one earth: the
/// way up is damp, packed earth, as much darker as this; the way down, dry
/// and loose, as much paler; and chalk is drawn across its lip, this much
/// of the earth under it covered. From the first of these slopes a way up
/// or down begins to look it, and it does altogether at the second.
const UP_SHADE: f32 = 0.45;
const DOWN_SHADE: f32 = 0.16;
const LIP_CHALK: f32 = 0.75;
const RAMP_SLOPES: (f32, f32) = (0.04, 0.2);
const CHALK: Color = Color::srgb(0.93, 0.92, 0.88);

/// How a point of a jump looks: how much brighter than flat earth, and how
/// much chalk there is on it.
pub(super) fn ramp_look(line: &Track, index: usize) -> (f32, f32) {
    let count = line.sample_count();
    let height = |offset: usize| line.jump_at((index + count + offset - 1) % count);
    let step = line.step_length();
    let (before, after) = (
        (height(1) - height(0)) / step,
        (height(2) - height(1)) / step,
    );
    let ramp = |slope: f32| smoothstep(RAMP_SLOPES.0, RAMP_SLOPES.1, slope);
    // The lip: where it goes up no more.
    let lip = ramp(before) * (1.0 - ramp(after));
    let slope = (before + after) / 2.0;
    (
        DOWN_SHADE * ramp(-slope) - UP_SHADE * ramp(slope),
        lip * LIP_CHALK,
    )
}

/// What is drawn across a jump's lip: chalk, or on snow, where it would not
/// show, orange dye, as on a ski slope.
fn lip_color(dust: Dust) -> Color {
    match dust {
        Dust::Snow => Color::srgb(0.95, 0.36, 0.06),
        _ => CHALK,
    }
}

/// The colour of beaten earth of each kind (sRGB): that of its dust, but
/// damper and darker, as the ground it comes off.
pub fn earth_color(dust: Dust) -> Color {
    match dust {
        Dust::Sand => Color::srgb(0.6, 0.46, 0.3),
        Dust::Earth => Color::srgb(0.385, 0.275, 0.185),
        Dust::Desert => Color::srgb(0.7, 0.43, 0.28),
        Dust::Slate => Color::srgb(0.32, 0.31, 0.32),
        Dust::Snow => Color::srgb(0.66, 0.75, 0.84),
    }
}

/// How much of a rut there is `lateral` metres to the left of the middle of
/// a road `half` metres wide either side, `along` metres along it (0 to 1).
/// Each fades out and in again on its own.
fn rut(along: f32, lateral: f32, half: f32) -> f32 {
    RUTS.iter()
        .enumerate()
        .map(|(k, share)| {
            let own = 17.0 * k as f32 + 3.0;
            let wander = 2.0 * fbm(Vec2::new(along / WANDER_LENGTH, own), 2) - 1.0;
            let depth = smoothstep(0.3, 0.6, fbm(Vec2::new(along / 48.0, own + 100.0), 2));
            let off = (lateral - share * half - WANDER * wander) / RUT_WIDTH;
            depth * (-off * off).exp()
        })
        .fold(0.0, f32::max)
}

/// How far to the side of the middle the earth of `line` goes at point
/// `index` of its centre line (m).
fn edge(line: &Track, index: usize) -> f32 {
    line.wall_at(index) + PAST_WALLS
}

/// A colour `shade` times as bright as `earth` seen over a texture whose
/// mean colour is `texture`.
pub(super) fn tint(earth: Color, texture: Color, shade: f32) -> [f32; 4] {
    let (e, t) = (earth.to_linear(), texture.to_linear());
    let over = |e: f32, t: f32| shade * e / t.max(0.05);
    [
        over(e.red, t.red),
        over(e.green, t.green),
        over(e.blue, t.blue),
        1.0,
    ]
}

/// Rows of points joined into a surface with its normals smooth: each row
/// has `across` points, from right to left; the rows run ahead.
pub(super) struct Sheet {
    across: usize,
    pub positions: Vec<Vec3>,
    pub colors: Vec<[f32; 4]>,
    /// Where each point is on the texture: if none is said, the texture lies
    /// over the ground as seen from above.
    pub uvs: Vec<[f32; 2]>,
    /// The first point of each pair of rows that are joined.
    pub joined: Vec<usize>,
}

impl Sheet {
    pub fn new(across: usize) -> Self {
        Self {
            across,
            positions: Vec::new(),
            colors: Vec::new(),
            uvs: Vec::new(),
            joined: Vec::new(),
        }
    }

    fn rows(&self) -> usize {
        self.positions.len() / self.across
    }

    pub fn build(self) -> Mesh {
        let (across, rows) = (self.across, self.rows());
        let at = |row: usize, k: usize| self.positions[row * across + k];
        // Which rows are joined to the next one.
        let mut next = vec![false; rows];
        for &row in &self.joined {
            next[row] = true;
        }
        let mut normals = Vec::with_capacity(self.positions.len());
        for row in 0..rows {
            let before = if row > 0 && next[row - 1] {
                row - 1
            } else {
                row
            };
            let after = if next[row] { row + 1 } else { row };
            for k in 0..across {
                let ahead = at(after, k) - at(before, k);
                let left = at(row, (k + 1).min(across - 1)) - at(row, k.saturating_sub(1));
                let normal = ahead.cross(left).normalize_or(Vec3::Y);
                normals.push(if normal.y < 0.0 { -normal } else { normal }.to_array());
            }
        }
        let mut indices = Vec::with_capacity(self.joined.len() * (across - 1) * 6);
        for &row in &self.joined {
            for k in 0..across - 1 {
                let a = (row * across + k) as u32;
                let (b, c, d) = (a + across as u32, a + across as u32 + 1, a + 1);
                // Facing up, whichever way the road runs.
                let (pa, pb, pd) = (at(row, k), at(row + 1, k), at(row, k + 1));
                if (pb - pa).cross(pd - pa).y >= 0.0 {
                    indices.extend([a, b, c, a, c, d]);
                } else {
                    indices.extend([a, c, b, a, d, c]);
                }
            }
        }
        let uvs: Vec<[f32; 2]> = match self.uvs.is_empty() {
            true => (self.positions.iter())
                .map(|p| [p.x / TILE, p.z / TILE])
                .collect(),
            false => self.uvs,
        };
        let positions: Vec<[f32; 3]> = self.positions.iter().map(Vec3::to_array).collect();
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
        .with_inserted_indices(Indices::U32(indices))
    }
}

/// The beaten earth of `road` where it is `shown` (by the points of its
/// centre line), in the colour of `dust`, over a texture whose mean colour
/// is `texture`.
pub fn earth(road: Road, dust: Dust, texture: Color, shown: impl Fn(usize) -> bool) -> Mesh {
    let line = road.line();
    let (earth, step) = (earth_color(dust), line.step_length());
    let mut sheet = Sheet::new(STRIPS + 1);
    // One row more than there are pieces: the last is where the first is,
    // on a lap.
    for index in 0..=line.segment_count() {
        let here = index % line.sample_count();
        // (As far along at the end as at the start, so that they meet.)
        let along = here as f32 * step;
        let (half, edge) = (line.half_width_at(here), edge(line, here));
        let (ramp, chalk) = ramp_look(line, here);
        for k in 0..=STRIPS {
            let lateral = edge * (2.0 * k as f32 / STRIPS as f32 - 1.0);
            let rut = rut(along, lateral, half);
            let sunk = smoothstep(edge - 0.9, edge, lateral.abs());
            let point = road.surface_point(here, lateral);
            let up = SURFACE_Y + road.lift() - RUT_DEPTH * rut * (1.0 - sunk) - EDGE_SINK * sunk;
            sheet.positions.push(point + Vec3::Y * up);
            let mottled = 0.8 + 0.4 * fbm(Vec2::new(point.x, point.z) / 5.0, 3);
            // Loose, paler earth thrown to the sides.
            let loose = 0.12 * smoothstep(0.6, 1.0, lateral.abs() / half);
            let shade = mottled + loose + ramp - RUT_SHADE * rut;
            let bare = Vec4::from_array(tint(earth, texture, shade.max(0.15)));
            // Worn off in patches, and none on the edges.
            let worn = chalk * smoothstep(0.75, 1.05, mottled) * (1.0 - sunk);
            let white = Vec4::from_array(tint(lip_color(dust), texture, 1.0));
            sheet.colors.push(bare.lerp(white, worn).to_array());
        }
        if index < line.segment_count() && shown(index) {
            sheet.joined.push(index);
        }
    }
    sheet.build()
}

/// The flanks of the mounds of earth its jumps are, either side of `road`,
/// from the edge of the earth on top down to the ground, where they are
/// `shown` (by the points of its centre line): `None` if it has no jumps
/// there.
pub fn flanks(
    road: Road,
    dust: Dust,
    texture: Color,
    shown: impl Fn(usize) -> bool,
) -> Option<Mesh> {
    const ACROSS: usize = 4;
    let line = road.line();
    let count = line.sample_count();
    let mound = |index: usize| line.jump_at(index % count);
    let stands = |index: usize| mound(index) > FLANK_FROM || mound(index + 1) > FLANK_FROM;
    let mut sheet = Sheet::new(ACROSS + 1);
    for side in [1.0, -1.0] {
        for index in 0..=line.segment_count() {
            let here = index % count;
            let (jump, edge) = (mound(here), edge(line, here) - 0.05);
            for k in 0..=ACROSS {
                let out = k as f32 / ACROSS as f32;
                let lateral = side * (edge + FLANK_SLOPE * jump * out);
                let point = road.surface_point(here, lateral);
                // Rounded: it falls away slowly from the top, then steeper.
                let fall = jump * out.powf(1.2) + EDGE_SINK + 0.1 * out;
                let lumps = 0.12 * jump.min(1.0) * (fbm(Vec2::new(point.x, point.z), 2) - 0.5);
                sheet
                    .positions
                    .push(point + Vec3::Y * (SURFACE_Y + lumps - fall));
                let mottled = 0.7 + 0.45 * fbm(Vec2::new(point.x, point.z) / 2.0, 3);
                sheet.colors.push(tint(earth_color(dust), texture, mottled));
            }
            if index < line.segment_count() && stands(index) && shown(index) {
                sheet.joined.push(sheet.rows() - 1);
            }
        }
    }
    (!sheet.joined.is_empty()).then(|| sheet.build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::Jump;
    use bevy::mesh::VertexAttributeValues;

    fn jumping() -> Track {
        Track::new(&crate::testing::motocross_oval(&[Jump {
            along: 60.0,
            height: 2.0,
            up: 10.0,
            top: 12.0,
            down: 12.0,
            count: 1,
            every: 0.0,
            ledge: 0.0,
        }]))
    }

    fn points(mesh: &Mesh, attribute: bevy::mesh::MeshVertexAttribute) -> Vec<Vec3> {
        match mesh.attribute(attribute) {
            Some(VertexAttributeValues::Float32x3(all)) => {
                all.iter().copied().map(Vec3::from).collect()
            }
            _ => panic!("it has them"),
        }
    }

    #[test]
    fn the_earth_lies_on_the_road_facing_up_and_goes_into_the_ground_at_its_edges() {
        let track = jumping();
        let road = Road {
            track: &track,
            number: 0,
        };
        let mesh = earth(road, Dust::Earth, Color::srgb(0.8, 0.7, 0.5), |_| true);
        let positions = points(&mesh, Mesh::ATTRIBUTE_POSITION);
        let normals = points(&mesh, Mesh::ATTRIBUTE_NORMAL);
        assert_eq!(
            positions.len(),
            (track.segment_count() + 1) * (STRIPS + 1),
            "a row for each point, the last on the first"
        );
        for (row, (laid, facing)) in positions
            .chunks(STRIPS + 1)
            .zip(normals.chunks(STRIPS + 1))
            .enumerate()
            .step_by(5)
        {
            assert!(facing.iter().all(|normal| normal.y > 0.7), "row {row}");
            let middle = laid[STRIPS / 2];
            let road = track.surface_point(row, 0.0);
            assert!((middle.y - road.y - SURFACE_Y).abs() < RUT_DEPTH + 1e-3);
        }
        // No higher than the ground beside it (0.03 m under the road).
        let last = positions[STRIPS];
        let beside = track.surface_point(0, edge(&track, 0));
        assert!(last.y < beside.y - 0.03);
    }

    #[test]
    fn a_jump_is_seen_coming_its_way_up_dark_and_chalk_on_its_lip() {
        let track = jumping();
        let look = |along: f32| ramp_look(&track, track.index_at(along));
        // Flat earth is as it is, on the ground and on the table's top.
        assert_eq!(look(30.0), (0.0, 0.0));
        assert_eq!(look(76.0), (0.0, 0.0));
        let up = look(66.0);
        assert!(up.0 < -0.3 && up.1 < 0.1, "{up:?}");
        let lip = (64..76)
            .map(|along| look(along as f32).1)
            .fold(0.0, f32::max);
        assert!(lip > 0.5, "{lip}");
        assert!(look(88.0).0 > 0.1, "{:?}", look(88.0));
    }

    #[test]
    fn a_jump_has_flanks_from_its_top_down_to_the_ground() {
        let track = jumping();
        let road = Road {
            track: &track,
            number: 0,
        };
        let mesh = flanks(road, Dust::Earth, Color::WHITE, |_| true).expect("it has a jump");
        let positions = points(&mesh, Mesh::ATTRIBUTE_POSITION);
        let top = track.index_at(76.0);
        let row = &positions[top * 5..top * 5 + 5];
        let ground = track.elevations()[top] - track.jump_at(top);
        assert!(row[0].y > ground + 1.7, "{} {ground}", row[0].y);
        assert!(row[4].y < ground, "{} {ground}", row[4].y);
        assert!(row.windows(2).all(|pair| pair[1].y < pair[0].y));
        // None on a road with no jumps.
        let flat = Track::default();
        let road = Road {
            track: &flat,
            number: 0,
        };
        assert!(flanks(road, Dust::Earth, Color::WHITE, |_| true).is_none());
    }
}
