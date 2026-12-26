//! La carretera y lo que la bordea: asfalto, líneas, pianos en las curvas,
//! muros (de piedra, de hormigón, barandillas o setos, según el tramo) y los
//! arcos sobre la carretera. Todo sigue la altura y el peralte del trazado.

use bevy::{
    asset::RenderAssetUsages, mesh::Indices, prelude::*, render::render_resource::PrimitiveTopology,
};

pub mod bank;
mod dirt;
pub use dirt::earth_color;
mod flagstones;
pub mod rampart;

use super::Assets3d;
use super::afloat::{is_afloat, is_over_water};
use super::lettering::sign_image;
use super::quads::MeshBuilder;
use super::scenery::{BridgeStyle, Gantry, Paving, Scenery, Side, Soil, WallStyle};
use super::terrain::{Terrain, shaded};
use super::textures::{STONE_WALL, WorldTextures};
use crate::geometry::{fbm, random01, smoothstep};
use crate::track::{CURB_WIDTH, Dust, SURFACE_Y, Track};

/// Tamaño (m) que cubre cada repetición de la textura del asfalto.
const ASPHALT_TILE: f32 = 7.0;
/// On a circuit drawn as voxels (see [`Scenery::look`]), the road is drawn
/// as the arcade racers of the 8 and 16 bits drew theirs: in flat colours,
/// in bands across it this long (m) of two shades, one after the other, its
/// curbs striped and its walls banded in step with them, and the grass beside
/// it too (see [`super::terrain`]). The bands are the road's own: they go by
/// with it.
pub const ARCADE_BAND: f32 = 6.0;
/// The two greys of the arcade road's bands (sRGB).
const ARCADE_ASPHALT: [Color; 2] = [Color::srgb(0.34, 0.34, 0.37), Color::srgb(0.41, 0.41, 0.44)];
/// How far below the road an arcade road's walls reach down (m): to the
/// ground in blocks, which lies up to a block or two under the smooth ground.
const ARCADE_FOOTING: f32 = 6.0;

/// Which of the two shades of the arcade road's bands is at `along` metres
/// along a road: 0 or 1.
pub fn arcade_band(along: f32) -> usize {
    (along / ARCADE_BAND).floor().rem_euclid(2.0) as usize
}

/// The colour of an arcade road's wall of `style` in band `band`, `up`
/// metres from the road: two shades of it, one band after the other, a
/// lighter coping on the stone; the low parapet red and white band by band,
/// as the curbs, so that it stands out against the rock and the sea; `None`
/// for those drawn as they always are.
fn arcade_wall_color(style: WallStyle, band: usize, up: f32) -> Option<Color> {
    let shade = [1.0, 0.86][band];
    let color = match style {
        WallStyle::Stone if up > 0.91 => Color::srgb(0.93, 0.84, 0.68),
        WallStyle::Stone => Color::srgb(0.78, 0.64, 0.47),
        WallStyle::Parapet => {
            return Some([Color::srgb(0.86, 0.12, 0.1), Color::srgb(0.95, 0.94, 0.92)][band]);
        }
        WallStyle::Concrete => Color::srgb(0.93, 0.93, 0.92),
        WallStyle::Hedge => Color::srgb(0.25, 0.55, 0.22),
        WallStyle::Timber => Color::srgb(0.6, 0.42, 0.26),
        _ => return None,
    };
    let c = color.to_srgba();
    Some(Color::srgb(c.red * shade, c.green * shade, c.blue * shade))
}
/// A road of plates (see [`Paving::Plates`]): its two greys, a plate this
/// many points of the lap long;
const PLATES: [Color; 2] = [Color::srgb(0.5, 0.54, 0.6), Color::srgb(0.4, 0.44, 0.5)];
const PLATE_POINTS: usize = 4;
/// its dark panels, from and to these shares of the road's half width
/// either side, over these points of every so many;
const PANEL: Color = Color::srgb(0.13, 0.14, 0.17);
const PANEL_ACROSS: (f32, f32) = (0.2, 0.72);
const PANEL_POINTS: std::ops::Range<usize> = 1..5;
const PANEL_EVERY: usize = 6;
/// its spine down the middle, this wide either side (m);
const SPINE: Color = Color::srgb(0.24, 0.27, 0.32);
const SPINE_HALF: f32 = 0.35;
/// a band of amber across it every so many points;
const AMBER: Color = Color::srgb(0.95, 0.7, 0.08);
const AMBER_EVERY: usize = 30;
/// and how wide the strips of light along its edges are (m).
const EDGE_LIGHT: f32 = 0.3;
/// How a stretch of a road of plates is laid out (see [`plate_design`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlateDesign {
    /// Grey plates in two shades, dark panels let into them either side of
    /// a spine.
    Panels,
    /// A dark road with chevrons of amber pointing the way of the race.
    Hazard,
    /// A black road with three lines of light along it, in the circuit's
    /// first curb colour.
    Neon,
    /// Pale plates, nearly white, with dark chevrons.
    Pale,
    /// A blue-grey road in lanes: a pale line either side of the middle
    /// one, dashes of amber down it.
    Lanes,
    /// A black road with bars of light across it, in the circuit's second
    /// curb colour: where it fills the nitro (see
    /// [`crate::track::Recharge`]), and only there.
    Bars,
}

/// How long a stretch of one design is (m), and the designs in the order
/// they come round the lap: never two alike in a row, dark after light.
const DESIGN_LENGTH: f32 = 220.0;
const DESIGNS: [PlateDesign; 7] = [
    PlateDesign::Panels,
    PlateDesign::Neon,
    PlateDesign::Pale,
    PlateDesign::Hazard,
    PlateDesign::Lanes,
    PlateDesign::Pale,
    PlateDesign::Neon,
];
/// The black of the roads with lights of their own, and the pale plates'
/// two shades.
const CARBON: Color = Color::srgb(0.06, 0.065, 0.08);
const PALE: [Color; 2] = [Color::srgb(0.82, 0.84, 0.88), Color::srgb(0.72, 0.75, 0.8)];
/// The lanes' lines' place across the road (shares of its
/// half width), and the chevrons': in how many strips across each half
/// they are laid, a stripe so many points long of every so many.
const LANE_ACROSS: f32 = 0.34;
const CHEVRON_STRIPS: usize = 6;
const CHEVRON_EVERY: usize = 8;
const CHEVRON_POINTS: usize = 3;

/// The design of a road of plates `along` metres along it: stretch after
/// stretch its own, so that no two parts of a lap look alike for long.
pub fn plate_design(along: f32) -> PlateDesign {
    DESIGNS[(along.max(0.0) / DESIGN_LENGTH) as usize % DESIGNS.len()]
}

/// How bright a strip of light is over its colour.
const STRIP_GLOW: f32 = 5.0;
/// A race track's barrier (see [`WallStyle::Barrier`]): how high it stands
/// and its skirt reaches (m), how long the skirt's bands are (m), and
/// where the strip of light along its top lies: how far out from the
/// wall's face and how wide (m).
const BARRIER_HEIGHT: f32 = 1.1;
const BARRIER_SKIRT: f32 = 0.3;
const BARRIER_BAND: f32 = 3.0;
const BARRIER_LIGHT: (f32, f32) = (0.2, 0.3);

/// A tube of glass (see [`BridgeStyle::Tube`]): its glass, in how many
/// strips round it is laid, a hoop of light every so many points of the
/// lap, and how wide a hoop is (m along the road).
const TUBE_GLASS: Color = Color::srgba(0.55, 0.8, 1.0, 0.16);
const TUBE_STRIPS: usize = 28;
const HOOP_EVERY: usize = 6;
const HOOP_WIDTH: f32 = 0.35;
/// How thick the tube is: its hoops and the rails along it stand this far
/// out of its glass (m); a rail along it every so many strips round.
const TUBE_THICK: f32 = 0.45;
const RAIL_EVERY: usize = 7;
const RAIL_WIDTH: f32 = 0.3;
/// How wide a strip of the road's paint is at most where it curls up into
/// a tube (m).
const TUBE_STRIP: f32 = 0.8;

/// The glass of a tube round the points of `road` where `glazed` says,
/// from the edge of its plates either side (`plates` metres from its middle)
/// up and over to its seam, and the hoops of light round it.
fn tube_meshes(
    road: Road,
    glazed: impl Fn(usize) -> bool,
    plates: impl Fn(usize) -> f32,
) -> (Mesh, Mesh) {
    let line = road.line();
    let (mut glass, mut hoops) = (MeshBuilder::default(), MeshBuilder::default());
    for index in (0..line.segment_count()).filter(|&index| glazed(index)) {
        let half = plates(index);
        let at = |i: usize, share: f32, side: f32| {
            // From the plates' edge to the tube's top at that point (or, where
            // it is still curling up, as far as its walls are).
            let top = match line.roll_at(i) {
                roll if roll > 1e-5 => (std::f32::consts::PI / roll).min(line.wall_at(i)),
                _ => line.wall_at(i),
            };
            let lateral = side * half.lerp(top, share);
            road.surface_point(i, lateral) + Vec3::Y * SURFACE_Y
        };
        for side in [1.0, -1.0] {
            for strip in 0..TUBE_STRIPS {
                let (a, b) = (
                    strip as f32 / TUBE_STRIPS as f32,
                    (strip + 1) as f32 / TUBE_STRIPS as f32,
                );
                let corners = [
                    at(index, a, side),
                    at(index + 1, a, side),
                    at(index + 1, b, side),
                    at(index, b, side),
                ];
                let normal = (corners[1] - corners[0]).cross(corners[3] - corners[0]) * side;
                glass.quad(
                    corners.map(|corner| (corner, Vec2::ZERO)),
                    normal.normalize_or_zero(),
                    Color::WHITE,
                );
                // Its frame, standing out of the glass: a hoop round it
                // every few metres and rails along it, each a beam with
                // its own thickness.
                let out = -normal.normalize_or_zero() * (TUBE_THICK / 2.0);
                if index % HOOP_EVERY == 0 {
                    hoops.beam(
                        corners[0] + out,
                        corners[3] + out,
                        HOOP_WIDTH,
                        TUBE_THICK,
                        Color::WHITE,
                    );
                }
                if strip % RAIL_EVERY == RAIL_EVERY - 1 {
                    hoops.beam(
                        corners[3] + out,
                        corners[2] + out,
                        RAIL_WIDTH,
                        TUBE_THICK,
                        Color::WHITE,
                    );
                }
            }
        }
    }
    roof_tube(&road, &glazed, &mut glass, &mut hoops);
    (glass.build(), hoops.build())
}

/// How many strips across a tube's glass roof is, where the road has yet
/// to close into it.
const ROOF_STRIPS: usize = 18;

/// Where the glass of a tube does not close over the road (along its way in
/// and out, where the road is still curling up, and where it is glazed
/// before it curls at all), a roof of glass over it: an arch from the top
/// edge of the glass on one side to the other's, as high at its top as the
/// tube is, with its hoops: the way into the tube and out of it closed
/// round the riders.
fn roof_tube(
    road: &Road,
    glazed: &impl Fn(usize) -> bool,
    glass: &mut MeshBuilder,
    hoops: &mut MeshBuilder,
) {
    let line = road.line();
    let indices: Vec<usize> = (0..line.segment_count()).filter(|&i| glazed(i)).collect();
    let curl = indices
        .iter()
        .map(|&i| line.roll_at(i))
        .fold(0.0_f32, f32::max);
    if indices.is_empty() || curl < 1e-5 {
        return;
    }
    // As high as the tube: its diameter over the road.
    let apex = 2.0 / curl;
    let edge = |i: usize, side: f32| {
        let top = match line.roll_at(i) {
            roll if roll > 1e-5 => (std::f32::consts::PI / roll).min(line.wall_at(i)),
            _ => line.wall_at(i),
        };
        road.surface_point(i, side * top) + Vec3::Y * SURFACE_Y
    };
    // The arch at point `i`: `ROOF_STRIPS + 1` points from the right edge
    // over to the left, if the glass is open there.
    let arch = |i: usize| -> Option<Vec<Vec3>> {
        if line.roll_at(i) * line.wall_at(i) >= std::f32::consts::PI {
            return None;
        }
        let middle = road.surface_point(i, 0.0) + Vec3::Y * SURFACE_Y;
        let across = (road.surface_point(i, 1.0) - road.surface_point(i, 0.0))
            .with_y(0.0)
            .normalize_or_zero();
        let (right, left) = (edge(i, -1.0), edge(i, 1.0));
        let offset = |p: Vec3| ((p - middle).dot(across).abs(), p.y - middle.y);
        let ((wr, er), (wl, el)) = (offset(right), offset(left));
        let (w, e) = ((wr + wl) / 2.0, (er + el) / 2.0);
        if apex <= e + 0.5 {
            return None;
        }
        // The circle through both edges and the apex over the middle.
        let centre = (apex * apex - w * w - e * e) / (2.0 * (apex - e));
        let radius = apex - centre;
        let from = (e - centre).atan2(w);
        let to = std::f32::consts::PI - from;
        Some(
            (0..=ROOF_STRIPS)
                .map(|k| {
                    let angle = from + (to - from) * k as f32 / ROOF_STRIPS as f32;
                    middle
                        + across * radius * angle.cos()
                        + Vec3::Y * (centre + radius * angle.sin())
                })
                .collect(),
        )
    };
    for &index in &indices {
        let (Some(here), Some(next)) = (arch(index), arch(index + 1)) else {
            continue;
        };
        for k in 0..ROOF_STRIPS {
            let corners = [here[k], next[k], next[k + 1], here[k + 1]];
            let normal = (corners[1] - corners[0]).cross(corners[3] - corners[0]);
            glass.quad(
                corners.map(|corner| (corner, Vec2::ZERO)),
                normal.normalize_or_zero(),
                Color::WHITE,
            );
            let out = normal.normalize_or_zero() * (TUBE_THICK / 2.0);
            if index % HOOP_EVERY == 0 {
                hoops.beam(
                    here[k] + out,
                    here[k + 1] + out,
                    HOOP_WIDTH,
                    TUBE_THICK,
                    Color::WHITE,
                );
            }
            if k % RAIL_EVERY == RAIL_EVERY - 1 {
                hoops.beam(
                    here[k + 1] + out,
                    next[k + 1] + out,
                    RAIL_WIDTH,
                    TUBE_THICK,
                    Color::WHITE,
                );
            }
        }
    }
}

/// A speed pad (see [`crate::track::SpeedPad`]): its dark plate, a little
/// over the road's paint, and the chevrons of light on it pointing the way
/// of the race, how many, how long along the road each arm reaches, and how
/// thick.
const PAD_PLATE: Color = Color::srgb(0.05, 0.06, 0.07);
const PAD_LIGHT: Color = Color::srgb(0.45, 1.0, 0.3);
const PAD_LIFT: f32 = 3.0 * PAINT_LIFT;
const PAD_CHEVRONS: usize = 3;
const PAD_POINT: f32 = 1.6;
const PAD_STROKE: f32 = 0.7;

/// The plates of `track`'s speed pads, and their chevrons of light.
fn pad_meshes(track: &Track) -> (Mesh, Mesh) {
    use crate::track::{PAD_LENGTH, PAD_WIDTH};
    let (mut plates, mut chevrons) = (MeshBuilder::default(), MeshBuilder::default());
    let step = track.step_length();
    // A point of the road's surface `along` metres from the line and
    // `lateral` to the left of its centre line, a little over it.
    let at = |along: f32, lateral: f32, lift: f32| {
        let along = along.rem_euclid(track.lap_length());
        let i = (along / step).floor() as usize;
        let t = along / step - i as f32;
        track
            .surface_point(i, lateral)
            .lerp(track.surface_point(i + 1, lateral), t)
            + Vec3::Y * (SURFACE_Y + lift)
    };
    let half = PAD_WIDTH / 2.0;
    for pad in track.pads() {
        let quad = |mesh: &mut MeshBuilder, corners: [(f32, f32); 4], lift: f32| {
            mesh.quad(
                corners.map(|(along, lateral)| {
                    (
                        at(pad.along + along, pad.lateral + lateral, lift),
                        Vec2::ZERO,
                    )
                }),
                Vec3::Y,
                Color::WHITE,
            );
        };
        // The plate, in pieces as long as the road's, so it follows it.
        let pieces = (PAD_LENGTH / step).ceil() as usize;
        for k in 0..pieces {
            let (a, b) = (
                PAD_LENGTH * k as f32 / pieces as f32,
                PAD_LENGTH * (k + 1) as f32 / pieces as f32,
            );
            quad(
                &mut plates,
                [(a, -half), (b, -half), (b, half), (a, half)],
                PAD_LIFT,
            );
        }
        // The chevrons: each two arms from the plate's edges forward to
        // its middle.
        let room = PAD_LENGTH / PAD_CHEVRONS as f32;
        for c in 0..PAD_CHEVRONS {
            let back = room * c as f32 + (room - PAD_POINT - PAD_STROKE) / 2.0;
            let edge = half - 0.3;
            for side in [-1.0, 1.0] {
                quad(
                    &mut chevrons,
                    [
                        (back, side * edge),
                        (back + PAD_POINT, 0.0),
                        (back + PAD_POINT + PAD_STROKE, 0.0),
                        (back + PAD_STROKE, side * edge),
                    ],
                    PAD_LIFT + PAINT_LIFT,
                );
            }
        }
    }
    (plates.build(), chevrons.build())
}

/// The material of a strip of light of `color`: lit of its own.
fn light_strip(color: Color) -> StandardMaterial {
    StandardMaterial {
        base_color: color,
        emissive: color.to_linear() * STRIP_GLOW,
        perceptual_roughness: 0.4,
        ..default()
    }
}

const LINE_WIDTH: f32 = 0.25;
/// Distancia del borde del asfalto a la línea blanca lateral.
const EDGE_LINE_INSET: f32 = 0.45;
/// La línea central: tramos pintados y huecos, en puntos del trazado.
const DASH: (usize, usize) = (2, 3);
/// Las pinturas van un poco por encima del asfalto para no parpadear.
const PAINT_LIFT: f32 = 0.012;
/// Hay pianos donde la curva es más cerrada que este radio (m).
const CURB_RADIUS: f32 = 130.0;

/// How high a wall stands over the road (m): a plinth by the road lifts a
/// small prop over it (a theme's, see [`super::themes::Theme::opens_wall`]).
pub const WALL_HEIGHT: f32 = 1.1;
/// The leaves of a hedge where the grass is as painted.
const HEDGE: Color = Color::srgb(0.55, 0.85, 0.4);
/// Las barreras de hormigón son algo más bajas, y los setos, más altos.
const CONCRETE_HEIGHT: f32 = 1.0;
/// A dam's low parapet over its lake.
pub const PARAPET_HEIGHT: f32 = 0.45;
const HEDGE_HEIGHT: f32 = 1.3;
/// La barandilla: alto (un poste en cada punto del trazado) y color.
const RAILING_HEIGHT: f32 = 1.05;
const RAILING_GREEN: Color = Color::srgb(0.08, 0.42, 0.28);
/// The lacquered vermilion of a shrine's fence.
const SHRINE_VERMILION: Color = Color::srgb(0.8, 0.17, 0.07);
/// The weathered wood of a fence along country lanes.
const FENCE_WOOD: Color = Color::srgb(0.42, 0.33, 0.24);
/// Indoors, the borders of the toy tracks: a slot-car track's low red and
/// white one, the toy cars' orange edge and a slide's tall side (m over the
/// road).
const SLOT_BORDER_HEIGHT: f32 = 0.7;
const ORANGE_EDGE_HEIGHT: f32 = 1.0;
const CHUTE_SIDE_HEIGHT: f32 = 2.45;
const HOT_WHEELS_ORANGE: Color = Color::srgb(1.0, 0.42, 0.04);
const SLIDE_RED: Color = Color::srgb(0.88, 0.12, 0.08);
/// The plastic of a toy track between its lanes and its borders: a slot-car
/// track's charcoal, the toy cars' orange and a slide's yellow.
const SLOT_MARGIN: Color = Color::srgb(0.1, 0.1, 0.11);
const SLIDE_YELLOW: Color = Color::srgb(1.0, 0.8, 0.08);
const WALL_THICKNESS: f32 = 0.6;
/// Lo que se hunde el muro en el suelo, para que no flote en las cuestas.
const WALL_FOOTING: f32 = 0.5;
const WALL_TILE: f32 = 2.4;
/// Donde el terreno detrás del muro sube más que esto, la roca hace de muro.
const CLIFF_RISE: f32 = 3.0;

/// How high the arches over the road stand (m, to the top of their beam),
/// and how deep their beam is (m).
pub const GANTRY_HEIGHT: f32 = 7.5;
pub const GANTRY_BEAM: f32 = 1.6;
/// Tamaño de cada casilla del tablero del arco y de la línea de meta (m).
const CHECKER_TILE: f32 = 1.0;

/// The meshes of the roads and what lines them (asphalt, paint, kerbs,
/// walls, the finish line, the grid and skid marks), with their materials:
/// worked out away from the main thread, with the rest of the circuit (see
/// [`super::prepare`]).
pub fn road_pieces(
    track: &Track,
    terrain: &Terrain,
    scenery: &Scenery,
    textures: &WorldTextures,
) -> Vec<(Mesh, StandardMaterial)> {
    let mut pieces = Vec::new();
    let mut spawn = |mesh: Mesh, material: StandardMaterial| pieces.push((mesh, material));

    // The lap, and the roads off it.
    for number in 0..=track.side_roads().len() {
        let road = Road { track, number };
        spawn_surface(&mut spawn, road, terrain, scenery, textures);
    }

    // Línea de meta: una franja de tablero de ajedrez de lado a lado.
    let checkered = || StandardMaterial {
        base_color_texture: Some(textures.checker.clone()),
        perceptual_roughness: 0.7,
        ..default()
    };
    spawn(finish_line(track), checkered());

    // Parrilla de salida con cajones pintados para las motos.
    // (None on earth, which takes no paint.)
    if !matches!(scenery.paving, Paving::Dirt(_)) {
        spawn(
            starting_grid(track),
            StandardMaterial {
                base_color: Color::WHITE,
                perceptual_roughness: 0.6,
                ..default()
            },
        );
    }

    // Huellas de derrape y frenada en las curvas para dar dinamismo al asfalto
    // (not on a toy's clean plastic, indoors).
    if scenery.soil != Soil::Floor
        && scenery.paving == Paving::Asphalt
        && let Some(skids) = skid_marks(track, scenery)
    {
        spawn(
            skids,
            StandardMaterial {
                base_color: Color::srgb(0.12, 0.12, 0.14),
                perceptual_roughness: 0.95,
                ..default()
            },
        );
    }
    pieces
}

/// The arches over the road, but those a game's theme draws itself (see
/// [`Gantry::drawn`]).
pub fn spawn_gantries(
    world: &mut ChildSpawnerCommands,
    track: &Track,
    scenery: &Scenery,
    assets: &mut Assets3d,
) {
    for gantry in scenery
        .gantries
        .iter()
        .filter(|gantry| gantry.drawn)
        // None inside a tube, where an arch over the road has nowhere to
        // stand: its checkpoint is there all the same.
        .filter(|gantry| track.roll_at(track.index_at(gantry.along)) < 1e-5)
    {
        spawn_gantry(world, track, gantry, assets);
    }
}

/// A road to build: the lap (number 0), or a road off it (see
/// [`crate::track::Nearest::road`]).
/// What of a road is not drawn where another meets it: what lies on that
/// other road, up to where it ends to a hair, so that the two are one, with
/// no steps along the seam.
#[derive(Clone, Copy)]
enum Cut {
    /// Its asphalt and what is painted across it: nothing of a way off the
    /// lap on the lap's asphalt (nor on that of another one drawn before
    /// it); the lap's own is whole.
    Surface,
    /// What runs along its edges: nothing on the other's, whichever of the
    /// two is the lap, `past` metres past its asphalt.
    Line { past: f32 },
    /// A toy track's plastic beside its lanes, out to its borders: nothing of
    /// a way off the lap between the lap's borders, which is on the lap's.
    Plastic,
    /// What stands `out` metres past the line of its walls: nothing between
    /// the other's.
    Wall { out: f32 },
}

impl Cut {
    fn lower_only(self) -> bool {
        matches!(self, Self::Surface | Self::Plastic)
    }
}

/// How far a way off the lap goes over the lap's asphalt, so that no crack
/// shows between them (m).
const UNDERLAP: f32 = 0.05;
/// How far is as far as any from another road (m).
const WELL_CLEAR: f32 = 20.0;
/// Walls this near each other (m) are one.
const SAME_WALL: f32 = 0.01;
/// In strips how wide a road is drawn where it meets another (m), each cut
/// along that one's edge.
const CUT_STRIP: f32 = 1.5;

/// The share of the way from one point to the next, `from` and `to` metres
/// clear of something, that is clear of it: `None` if none is.
fn part_clear(from: f32, to: f32) -> Option<(f32, f32)> {
    let cross = from / (from - to);
    let part = match (from >= 0.0, to >= 0.0) {
        (true, true) => (0.0, 1.0),
        (true, false) => (0.0, cross),
        (false, true) => (cross, 1.0),
        (false, false) => return None,
    };
    (part.1 - part.0 > 1e-3).then_some(part)
}

#[derive(Clone, Copy)]
struct Road<'a> {
    track: &'a Track,
    number: usize,
}

impl<'a> Road<'a> {
    /// Its own centre line.
    fn line(&self) -> &'a Track {
        self.track.road(self.number)
    }

    /// Point of its surface `lateral` metres to the left of point `index`
    /// of its centre line: where a road off the lap shares the lap's road,
    /// on the lap's surface.
    fn surface_point(&self, index: usize, lateral: f32) -> Vec3 {
        self.track.surface_point_on(self.number, index, lateral)
    }

    /// Where its paint, curbs and asphalt go above the asphalt of the lap:
    /// a road off the lap is drawn over it where they meet.
    fn lift(&self) -> f32 {
        if self.number == 0 {
            0.0
        } else {
            SIDE_ROAD_LIFT
        }
    }

    /// Whether `point`, beside point `index` of this road, is on the
    /// asphalt (or the curbs) of another road at its level: not one a
    /// storey over or under it, where one crosses the other.
    fn on_other_asphalt(&self, point: Vec2, index: usize) -> bool {
        let height = self.surface_point(index, 0.0).y;
        self.track
            .on_other_road_at(self.number, point, height, |road, _| {
                road.half_width() + CURB_WIDTH - 0.1
            })
    }

    /// Whether `point`, beside point `index` of this road, is between the
    /// walls of another road at its level.
    fn between_other_walls(&self, point: Vec2, index: usize) -> bool {
        let height = self.surface_point(index, 0.0).y;
        self.track
            .on_other_road_at(self.number, point, height, |road, nearest| {
                road.wall_at(nearest.index) - 0.3
            })
    }

    /// How far outside the other roads that meet this one at point `index`
    /// is the point `lateral` metres to the left of it, as `cut` measures it
    /// (m, negative within them).
    fn clear_by(&self, index: usize, lateral: f32, cut: Cut) -> f32 {
        let point = self.line().offset_point(index, lateral);
        let height = self.surface_point(index, 0.0).y;
        let clear = self.track.clear_of_other_roads(
            self.number,
            point,
            height,
            |other| !cut.lower_only() || other < self.number,
            |road, nearest| match cut {
                Cut::Surface => road.half_width_at(nearest.index) - UNDERLAP,
                Cut::Line { past } => road.half_width_at(nearest.index) + past,
                Cut::Plastic => road.wall_at(nearest.index) + PLASTIC_OUT,
                Cut::Wall { out } => road.wall_at(nearest.index) + out,
            },
        );
        clear.min(WELL_CLEAR)
    }

    /// Between which shares of the way from point `index` to the next there
    /// is a wall on `side`, `out` metres past the walls' line, where other
    /// roads meet this one: none across them, and to the very point where it
    /// meets theirs.
    fn wall_part(&self, index: usize, side: Side, out: f32) -> Option<(f32, f32)> {
        let line = self.line();
        if !self.track.meets_another(self.number, index)
            && !self.track.meets_another(self.number, index + 1)
        {
            return Some((0.0, 1.0));
        }
        // (Where two walls run in one, only the lap's.)
        let own = if self.number == 0 {
            SAME_WALL
        } else {
            -SAME_WALL
        };
        let clear = |i: usize| {
            let lateral = side.sign() * (line.wall_at(i) + out);
            self.clear_by(i, lateral, Cut::Wall { out }) + own
        };
        part_clear(clear(index), clear(index + 1))
    }

    /// How thick the wall on `side` is at point `index`, as a share of its
    /// whole thickness `thick` (m): where another road's wall runs up behind
    /// it, to its line, half of what there is between them, so that the two
    /// close in a point.
    fn wall_share(&self, index: usize, side: Side, thick: f32) -> f32 {
        if !self.track.meets_another(self.number, index) {
            return 1.0;
        }
        let gap = |out: f32| {
            let lateral = side.sign() * (self.line().wall_at(index) + out);
            self.clear_by(index, lateral, Cut::Wall { out: 0.0 })
        };
        let (face, back) = (gap(0.0), gap(thick));
        match back < face {
            true => (face / (2.0 * thick)).clamp(0.0, 1.0),
            false => 1.0,
        }
    }

    /// Whether it is the road into a loop or out of one.
    fn leads_to_a_loop(&self) -> bool {
        self.track
            .loops()
            .iter()
            .any(|looped| looped.approach == self.number || looped.exit == self.number)
    }

    /// Indoors, which toy track it is at point `index` of its centre line:
    /// the roads into and out of a loop are the toy cars' orange track, as the
    /// loop is; the others are as the lap beside them says (see
    /// [`toy_track`]).
    fn toy_track(&self, scenery: &Scenery, index: usize) -> BridgeStyle {
        if self.leads_to_a_loop() {
            BridgeStyle::OrangeTrack
        } else {
            toy_track(
                scenery,
                self.track.lap_length(),
                self.line().lap_along_at(index),
            )
        }
    }

    /// Whether point `index` of the centre line is in the straight into or
    /// out of a loop.
    fn at_a_loop(&self, index: usize) -> bool {
        let line = self.line();
        self.track.loops().iter().any(|looped| {
            let from_loop = if looped.approach == self.number {
                line.length() - index as f32 * line.step_length()
            } else if looped.exit == self.number {
                index as f32 * line.step_length()
            } else {
                f32::INFINITY
            };
            from_loop < LOOP_STRAIGHT
        })
    }
}

/// Whether point `index` of road number `number` (see
/// [`crate::track::Nearest::road`]) has curbs beside its asphalt: in the
/// corners, and into and out of the loops.
fn has_curbs(road: Road, index: usize) -> bool {
    road.line().smoothed_curvature(index, 4) > 1.0 / CURB_RADIUS || road.at_a_loop(index)
}

/// How far from the centre line of road number `number` the asphalt, or
/// its curbs where it has them, end at point `index` (m): where the ground
/// beside it begins.
pub fn paved_edge(track: &Track, number: usize, index: usize) -> f32 {
    let road = Road { track, number };
    let half = road.line().half_width_at(index);
    if has_curbs(road, index) {
        half + CURB_WIDTH
    } else {
        half
    }
}

/// How far to the left and to the right of the centre line of road number
/// `number` what is drawn as road goes at point `index` (m): its asphalt and
/// its curbs; out to the walls where it is a deck of planks, slabs or
/// plates, beaten earth or water; and over the road that meets it there, if
/// one does, to its far edge.
pub fn road_edges(track: &Track, scenery: &Scenery, number: usize, index: usize) -> [f32; 2] {
    /// How much further each look for the other road goes (m), and how far
    /// in all.
    const STEP: f32 = 0.5;
    const STEPS: usize = 50;
    let line = track.road(number);
    let (along, lap) = (line.lap_along_at(index), track.lap_length());
    let to_the_walls = !matches!(scenery.paving, Paving::Asphalt) && scenery.soil != Soil::Floor
        || number == 0
            && scenery
                .bridges
                .iter()
                .any(|bridge| bridge.style.bare() && bridge.span.contains(along, lap));
    let edge = match to_the_walls {
        true => line.wall_at(index),
        // (On an arcade road, curbs all the way round.)
        false if scenery.look.voxel_size().is_some() && scenery.soil != Soil::Floor => {
            line.half_width_at(index) + CURB_WIDTH
        }
        false => paved_edge(track, number, index),
    };
    if track.side_roads().is_empty() {
        return [edge; 2];
    }
    let height = track.surface_point_on(number, index, 0.0).y;
    [1.0, -1.0].map(|side| {
        let on_another = |out: f32| {
            let point = line.offset_point(index, side * out);
            track.on_other_road_at(number, point, height, |road, nearest| {
                road.half_width_at(nearest.index)
            })
        };
        (1..=STEPS)
            .map(|k| edge + k as f32 * STEP)
            .take_while(|&out| on_another(out))
            .last()
            .unwrap_or(edge)
    })
}

/// How far above the asphalt of the lap a road off it goes where they meet
/// (m).
const SIDE_ROAD_LIFT: f32 = 0.01;
/// The road into a loop and out of it has curbs, like the running surface
/// of the loop, over this much of it (m).
const LOOP_STRAIGHT: f32 = 30.0;

/// The asphalt, the paint, the curbs and the walls of one road.
fn spawn_surface(
    spawn: &mut impl FnMut(Mesh, StandardMaterial),
    road: Road,
    terrain: &Terrain,
    scenery: &Scenery,
    textures: &WorldTextures,
) {
    let line = road.line();
    let half = line.half_width();
    // On a wooden bridge the planks are the road (see `structures`): no
    // asphalt or paint under them, which would show past a fence narrower
    // than the road. Nor over the water, where there is no road.
    let lap = road.track.lap_length();
    let planked = |index: usize| {
        is_afloat(road.track, scenery, road.number, index)
            || road.number == 0
                && scenery.bridges.iter().any(|bridge| {
                    bridge.style.bare()
                        && bridge.span.contains(index as f32 * line.step_length(), lap)
                })
    };
    // The asphalt, except where it lies under the lap's.
    let covered =
        |index: usize, corners: [Vec2; 4]| corners.iter().all(|&p| road.on_other_asphalt(p, index));
    let indoors = scenery.soil == Soil::Floor;
    let arcade = scenery.look.voxel_size().is_some() && !indoors;
    let plated = matches!(scenery.paving, Paving::Plates | Paving::Flagstones) && !indoors;
    let earthen = match scenery.paving {
        Paving::Dirt(dust) if !indoors => Some(dust),
        _ => None,
    };
    if indoors {
        spawn_toy_tracks(spawn, road, scenery, textures);
    } else if let Some(dust) = earthen {
        // Beaten earth from wall to wall, and the flanks of its jumps.
        let sand = textures.ground_colors.sand;
        let ground = || StandardMaterial {
            base_color_texture: Some(textures.sand.clone()),
            perceptual_roughness: 0.95,
            reflectance: 0.15,
            ..default()
        };
        let shown = |index: usize| {
            let corners = [
                line.offset_point(index, -half),
                line.offset_point(index + 1, -half),
                line.offset_point(index + 1, half),
                line.offset_point(index, half),
            ];
            (road.number == 0 || !covered(index, corners)) && !planked(index)
        };
        // Where all of a piece is mud, only the mud is drawn.
        let number = road.number;
        let muddy = |index: usize| {
            let wet = |index: usize| line.mud_at(number, index % line.sample_count());
            wet(index) > 0.0 && wet(index + 1) > 0.0
        };
        spawn(
            dirt::earth(road, dust, sand, |index| shown(index) && !muddy(index)),
            ground(),
        );
        if let Some((mud, film)) = dirt::mud(road, dust, sand) {
            spawn(mud, ground());
            spawn(
                film,
                StandardMaterial {
                    alpha_mode: AlphaMode::Blend,
                    perceptual_roughness: 0.12,
                    reflectance: 0.6,
                    ..default()
                },
            );
        }
        if let Some(flanks) = dirt::flanks(road, dust, sand, |index| !planked(index)) {
            spawn(flanks, ground());
        }
    } else if plated {
        let shown = |index: usize| !planked(index);
        let flagged = scenery.paving == Paving::Flagstones;
        // Where it fills the nitro, its bars, whatever the design there.
        let recharges = |index: usize| {
            let along = line.lap_along_at(index);
            let lap = road.track.lap_length();
            road.track.recharges().iter().any(|recharge| {
                (along - recharge.from).rem_euclid(lap)
                    < (recharge.to - recharge.from).rem_euclid(lap)
            })
        };
        let plates = || StandardMaterial {
            perceptual_roughness: 0.55,
            reflectance: 0.5,
            ..default()
        };
        // Stretch after stretch of the road its own design (see
        // [`plate_design`]). The plates under them all:
        let design = |index: usize| match recharges(index) {
            true => PlateDesign::Bars,
            false => plate_design(index as f32 * line.step_length()),
        };
        // (Of flagstones, only its bars and the strips along its edges are as
        // on a road of plates.)
        let is = |index: usize, wanted: PlateDesign| {
            shown(index) && design(index) == wanted && (!flagged || wanted == PlateDesign::Bars)
        };
        if flagged {
            let sunken = scenery.sunken.map(|_| &textures.flags);
            flagstones::lay(spawn, road, sunken, |index| {
                (shown(index), recharges(index))
            });
        }
        spawn(
            ribbon(road, -half, half, 0.0, ASPHALT_TILE, |index| {
                let band = index / PLATE_POINTS % 2;
                (shown(index) && !flagged).then(|| match design(index) {
                    PlateDesign::Panels => PLATES[band],
                    PlateDesign::Hazard => PANEL,
                    PlateDesign::Neon | PlateDesign::Bars => CARBON,
                    PlateDesign::Pale => PALE[band],
                    PlateDesign::Lanes => SPINE,
                })
            }),
            plates(),
        );
        // Panels: dark panels let into the plates either side of a spine.
        let (near, far) = (PANEL_ACROSS.0 * half, PANEL_ACROSS.1 * half);
        for (from, to) in [(near, far), (-far, -near)] {
            spawn(
                ribbon(road, from, to, PAINT_LIFT, 1.0, |index| {
                    (is(index, PlateDesign::Panels)
                        && PANEL_POINTS.contains(&(index % PANEL_EVERY)))
                    .then_some(PANEL)
                }),
                plates(),
            );
        }
        // Panels' spine; and down the middle of the lanes, dashes of amber.
        spawn(
            ribbon(road, -SPINE_HALF, SPINE_HALF, PAINT_LIFT, 1.0, |index| {
                if !shown(index) || flagged {
                    return None;
                }
                match design(index) {
                    PlateDesign::Panels => Some(SPINE),
                    PlateDesign::Lanes if index % 6 < 2 => Some(AMBER),
                    _ => None,
                }
            }),
            plates(),
        );
        // Lanes: a pale line either side of the middle lane. Neon: a line
        // of light there, and one down the middle.
        let lane = LANE_ACROSS * half;
        for (from, to) in [(lane, lane + LINE_WIDTH), (-lane - LINE_WIDTH, -lane)] {
            spawn(
                ribbon(road, from, to, PAINT_LIFT, 1.0, |index| {
                    is(index, PlateDesign::Lanes).then_some(PALE[0])
                }),
                plates(),
            );
        }
        for (from, to) in [
            (lane, lane + LINE_WIDTH),
            (-lane - LINE_WIDTH, -lane),
            (-LINE_WIDTH / 2.0, LINE_WIDTH / 2.0),
        ] {
            spawn(
                ribbon(road, from, to, PAINT_LIFT, 1.0, |index| {
                    is(index, PlateDesign::Neon).then_some(Color::WHITE)
                }),
                light_strip(scenery.curbs[0]),
            );
        }
        // Bars: bars of light across the middle of a black road, in the
        // circuit's second curb colour.
        let bars = half - EDGE_LINE_INSET;
        spawn(
            ribbon(road, -bars, bars, PAINT_LIFT, 1.0, |index| {
                (is(index, PlateDesign::Bars) && index % 4 == 0).then_some(Color::WHITE)
            }),
            light_strip(scenery.curbs[1]),
        );
        // Chevrons slanting in from each edge to the middle, pointing the
        // way of the race: of amber on the hazard's dark road, dark on the
        // pale one.
        for strip in 0..CHEVRON_STRIPS {
            let across = |k: usize| half * k as f32 / CHEVRON_STRIPS as f32;
            let (inner, outer) = (across(strip), across(strip + 1));
            for (from, to) in [(inner, outer), (-outer, -inner)] {
                spawn(
                    ribbon(road, from, to, PAINT_LIFT, 1.0, |index| {
                        if !shown(index)
                            || flagged
                            || (index + strip) % CHEVRON_EVERY >= CHEVRON_POINTS
                        {
                            return None;
                        }
                        match design(index) {
                            PlateDesign::Hazard => Some(AMBER),
                            PlateDesign::Pale => Some(PANEL),
                            _ => None,
                        }
                    }),
                    plates(),
                );
            }
        }
        // A band of amber across, every so often, whatever the design.
        spawn(
            ribbon(road, -half, half, 2.0 * PAINT_LIFT, 1.0, |index| {
                (shown(index) && !flagged && index % AMBER_EVERY == 0).then_some(AMBER)
            }),
            plates(),
        );
        // The strips of light along its edges.
        let edge = half - EDGE_LINE_INSET;
        let on_line = Cut::Line {
            past: -EDGE_LINE_INSET - EDGE_LIGHT / 2.0,
        };
        for (from, to) in [(edge - EDGE_LIGHT, edge), (-edge, -edge + EDGE_LIGHT)] {
            spawn(
                ribbon_cut(road, from, to, 2.0 * PAINT_LIFT, on_line, |index| {
                    shown(index).then_some(Color::WHITE)
                }),
                light_strip(scenery.curbs[0]),
            );
        }
        // Off the water, where a way off a lap over it climbs onto its deck: a
        // bar of light across its edge.
        let lip = |index: usize| {
            road.number > 0
                && shown(index)
                && (index > 0 && !shown(index - 1)
                    || index + 1 < line.segment_count() && !shown(index + 1))
        };
        if (0..line.segment_count()).any(lip) {
            spawn(
                ribbon(road, -edge, edge, 3.0 * PAINT_LIFT, 1.0, |index| {
                    lip(index).then_some(Color::WHITE)
                }),
                light_strip(scenery.curbs[1]),
            );
        }
    } else if arcade {
        // Flat, in bands of two greys.
        spawn(
            ribbon(road, -half, half, 0.0, ASPHALT_TILE, |index| {
                (!planked(index))
                    .then(|| ARCADE_ASPHALT[arcade_band(index as f32 * line.step_length())])
            }),
            StandardMaterial {
                perceptual_roughness: 0.9,
                reflectance: 0.3,
                ..default()
            },
        );
    } else {
        spawn(
            ribbon(road, -half, half, 0.0, ASPHALT_TILE, |index| {
                (!planked(index)).then_some(Color::WHITE)
            }),
            StandardMaterial {
                base_color_texture: Some(textures.asphalt.clone()),
                perceptual_roughness: 0.88,
                reflectance: 0.5,
                ..default()
            },
        );
    }

    // The speed pads let into the lap.
    if road.number == 0 && !road.track.pads().is_empty() {
        let (plates, chevrons) = pad_meshes(road.track);
        spawn(
            plates,
            StandardMaterial {
                base_color: PAD_PLATE,
                perceptual_roughness: 0.4,
                ..default()
            },
        );
        spawn(chevrons, light_strip(PAD_LIGHT));
    }

    // A tube of glass round the lap where it is curled up into one, and
    // its hoops of light.
    if road.number == 0 {
        let glazed = |index: usize| {
            line.roll_at(index) > 1e-5
                && scenery.bridges.iter().any(|bridge| {
                    bridge.style == BridgeStyle::Tube
                        && bridge.span.contains(index as f32 * line.step_length(), lap)
                })
        };
        let flagged = scenery.paving == Paving::Flagstones && !indoors;
        let plates = |index: usize| match flagged {
            true => flagstones::glazed_from(line, index),
            false => half,
        };
        let (glass, hoops) = tube_meshes(road, glazed, plates);
        if glass.count_vertices() > 0 {
            spawn(
                glass,
                StandardMaterial {
                    base_color: TUBE_GLASS,
                    alpha_mode: AlphaMode::Blend,
                    perceptual_roughness: 0.08,
                    reflectance: 0.6,
                    double_sided: true,
                    cull_mode: None,
                    ..default()
                },
            );
            spawn(hoops, light_strip(scenery.curbs[0]));
        }
    }

    // Pinturas: líneas blancas a los lados, discontinua en el centro y pianos
    // de dos colores solo en las curvas (and into and out of the loops).
    // Where two roads meet, their asphalt is one: the lines and the curbs of
    // each end at the other's, and only the lap's middle line goes on.
    let painted = || StandardMaterial {
        perceptual_roughness: 0.7,
        ..default()
    };
    let white = |index: usize| {
        (!planked(index) && !indoors && !plated && earthen.is_none()).then_some(Color::WHITE)
    };
    let edge = half - EDGE_LINE_INSET;
    // (Up to the middle of the other road's line.)
    let on_line = Cut::Line {
        past: -EDGE_LINE_INSET - LINE_WIDTH / 2.0,
    };
    spawn(
        ribbon_cut(road, edge - LINE_WIDTH, edge, PAINT_LIFT, on_line, white),
        painted(),
    );
    spawn(
        ribbon_cut(road, -edge, -edge + LINE_WIDTH, PAINT_LIFT, on_line, white),
        painted(),
    );
    // No centre line where the walls close in on the road (down to a single
    // lane, as under a bridge's arch or a cliff).
    let wide = |index: usize| line.half_width_at(index) >= half - 0.05;
    let dashes = |index: usize| {
        (index % (DASH.0 + DASH.1) < DASH.0
            && !planked(index)
            && !indoors
            && !plated
            && earthen.is_none()
            && wide(index)
            && wide(index + 1))
        .then_some(Color::WHITE)
    };
    let center = LINE_WIDTH / 2.0;
    spawn(
        ribbon(road, -center, center, PAINT_LIFT, 1.0, dashes),
        painted(),
    );
    // Indoors, kerbs only on a slot-car track, as its red and white ones.
    // On an arcade road, curbs all the way round, striped band by band.
    let curbs = |index: usize| {
        let toy = indoors.then(|| road.toy_track(scenery, index));
        let stripe = match arcade {
            true => arcade_band(index as f32 * line.step_length()),
            false => index % 2,
        };
        ((arcade || has_curbs(road, index))
            && earthen.is_none()
            && !planked(index)
            && toy.is_none_or(|style| style == BridgeStyle::SlotTrack))
        .then_some(scenery.curbs[stripe])
    };
    let on_curb = Cut::Line { past: 0.0 };
    spawn(
        ribbon_cut(road, half, half + CURB_WIDTH, 0.0, on_curb, curbs),
        painted(),
    );
    spawn(
        ribbon_cut(road, -half - CURB_WIDTH, -half, 0.0, on_curb, curbs),
        painted(),
    );

    // Los muros, cada uno con su aspecto.
    let lap = road.track.lap_length();
    // Indoors the roads into and out of a loop have the toy cars' raised
    // edges, as the loop.
    let orange = indoors && road.leads_to_a_loop();
    let style = |index: usize, side: Side| {
        if orange {
            Some(WallStyle::OrangeEdge)
        } else if road.number > 0
            && is_over_water(road.track, scenery, road.number, index)
            && !is_afloat(road.track, scenery, road.number, index)
        {
            // Its own deck, off the water.
            Some(WallStyle::Barrier)
        } else {
            wall_style(scenery, lap, line.lap_along_at(index), side)
        }
    };
    for (wanted, material) in [
        (
            WallStyle::Stone,
            StandardMaterial {
                base_color_texture: Some(textures.wall.clone()),
                perceptual_roughness: 0.95,
                ..default()
            },
        ),
        (
            WallStyle::Concrete,
            StandardMaterial {
                base_color: Color::srgb(0.92, 0.92, 0.9),
                base_color_texture: Some(textures.plaster.clone()),
                perceptual_roughness: 0.9,
                ..default()
            },
        ),
        (
            WallStyle::Parapet,
            StandardMaterial {
                base_color: Color::srgb(0.92, 0.92, 0.9),
                base_color_texture: Some(textures.plaster.clone()),
                perceptual_roughness: 0.9,
                ..default()
            },
        ),
        (
            WallStyle::Hedge,
            StandardMaterial {
                base_color: hedge_color(scenery.grass_shade),
                base_color_texture: Some(textures.grass.clone()),
                perceptual_roughness: 1.0,
                ..default()
            },
        ),
        (
            WallStyle::Checkered,
            StandardMaterial {
                base_color_texture: Some(textures.soil.clone()),
                perceptual_roughness: 0.9,
                ..default()
            },
        ),
        (
            WallStyle::Timber,
            StandardMaterial {
                base_color: Color::srgb(0.8, 0.68, 0.56),
                base_color_texture: Some(textures.planks.clone()),
                perceptual_roughness: 0.9,
                ..default()
            },
        ),
        (
            WallStyle::SlotBorder,
            StandardMaterial {
                base_color_texture: Some(textures.stripes.clone()),
                perceptual_roughness: 0.4,
                ..default()
            },
        ),
        (
            WallStyle::OrangeEdge,
            StandardMaterial {
                base_color: HOT_WHEELS_ORANGE,
                perceptual_roughness: 0.35,
                ..default()
            },
        ),
        (
            WallStyle::ChuteSide,
            StandardMaterial {
                base_color: SLIDE_RED,
                perceptual_roughness: 0.3,
                ..default()
            },
        ),
        (
            WallStyle::Barrier,
            StandardMaterial {
                perceptual_roughness: 0.5,
                ..default()
            },
        ),
        (
            WallStyle::Marble,
            StandardMaterial {
                perceptual_roughness: 0.7,
                ..default()
            },
        ),
    ] {
        let banded = arcade && arcade_wall_color(wanted, 0, 0.0).is_some();
        let mesh = walls(road, terrain, wanted, banded, |index, side| {
            style(index, side) == Some(wanted)
        });
        // Banded on an arcade road, in their colours alone.
        let material = match banded {
            true => StandardMaterial {
                perceptual_roughness: 0.9,
                ..default()
            },
            false => material,
        };
        if let Some(mesh) = mesh {
            spawn(mesh, material);
        }
    }
    // Where the walls of the two roads meet, a cushion round their nose.
    if let Some(mesh) = noses(road, terrain, scenery.curbs, style) {
        spawn(
            mesh,
            StandardMaterial {
                perceptual_roughness: 0.6,
                ..default()
            },
        );
    }
    // The strip of light along the top of a race track's barriers.
    let top = line.wall() + BARRIER_LIGHT.0;
    for (side, from, to) in [
        (Side::Left, top, top + BARRIER_LIGHT.1),
        (Side::Right, -top - BARRIER_LIGHT.1, -top),
    ] {
        let on_top = Cut::Wall {
            out: BARRIER_LIGHT.0,
        };
        let strip = ribbon_cut(road, from, to, BARRIER_HEIGHT + 0.012, on_top, |index| {
            matches!(
                style(index, side),
                Some(WallStyle::Barrier | WallStyle::Marble)
            )
            .then_some(Color::WHITE)
        });
        if strip.count_vertices() > 0 {
            spawn(strip, light_strip(scenery.curbs[0]));
        }
    }
    // Banks of the earth the track is of.
    let dust = match scenery.paving {
        Paving::Dirt(dust) => dust,
        _ => Dust::Earth,
    };
    let sand = textures.ground_colors.sand;
    if let Some(mesh) = bank::banks(road, terrain, dust, sand, |index, side| {
        style(index, side) == Some(WallStyle::Bank)
    }) {
        spawn(
            mesh,
            StandardMaterial {
                base_color_texture: Some(textures.sand.clone()),
                perceptual_roughness: 0.95,
                reflectance: 0.15,
                ..default()
            },
        );
    }
    // Tape on stakes, in the circuit's two curb colours.
    if let Some(mesh) = tape(road, scenery.curbs, |index, side| {
        style(index, side) == Some(WallStyle::Tape)
    }) {
        spawn(
            mesh,
            StandardMaterial {
                perceptual_roughness: 0.6,
                ..default()
            },
        );
    }
    // The see-through ones: the seafront's painted railing, a shrine's
    // lacquered fence, a wooden fence along a lane.
    for (wanted, color, roughness) in [
        (WallStyle::Railing, RAILING_GREEN, 0.5),
        (WallStyle::ShrineFence, SHRINE_VERMILION, 0.7),
        (WallStyle::Fence, FENCE_WOOD, 0.9),
    ] {
        let mesh = railing(road, color, |index, side| {
            style(index, side) == Some(wanted)
        });
        if let Some(mesh) = mesh {
            spawn(
                mesh,
                StandardMaterial {
                    perceptual_roughness: roughness,
                    ..default()
                },
            );
        }
    }
}

/// Which toy track the road is at a point of the lap indoors: the toy cars'
/// orange track or a slide where a bridge of theirs says so, and otherwise
/// a slot-car track, on the floor or on what stands on it.
pub(super) fn toy_track(scenery: &Scenery, lap: f32, along: f32) -> BridgeStyle {
    scenery
        .bridges
        .iter()
        .find(|bridge| bridge.span.contains(along, lap))
        .map(|bridge| bridge.style)
        .filter(|style| matches!(style, BridgeStyle::OrangeTrack | BridgeStyle::Slide))
        .unwrap_or(BridgeStyle::SlotTrack)
}

/// How far past its walls' line a toy track's plastic goes, under its borders
/// (m).
const PLASTIC_OUT: f32 = 0.3;

/// In how many strips across a toy track's lanes are laid (see
/// [`ribbon_in_strips`]): its slots run straight through its banked esses.
const LANE_STRIPS: usize = 6;

/// Indoors, the road as a toy track (see [`toy_track`]): its lanes, and its
/// plastic on out under its borders.
fn spawn_toy_tracks(
    spawn: &mut impl FnMut(Mesh, StandardMaterial),
    road: Road,
    scenery: &Scenery,
    textures: &WorldTextures,
) {
    let line = road.line();
    let half = line.half_width();
    let style = |index: usize| road.toy_track(scenery, index);
    for (wanted, texture, margin, roughness) in [
        (
            BridgeStyle::SlotTrack,
            &textures.slot_track,
            SLOT_MARGIN,
            0.22,
        ),
        (
            BridgeStyle::OrangeTrack,
            &textures.orange_track,
            HOT_WHEELS_ORANGE,
            0.38,
        ),
        (BridgeStyle::Slide, &textures.chute, SLIDE_YELLOW, 0.22),
    ] {
        let mine = |index: usize| (style(index) == wanted).then_some(Color::WHITE);
        let lanes = ribbon_in_strips(
            road,
            -half,
            half,
            0.0,
            ASPHALT_TILE,
            LANE_STRIPS,
            Cut::Surface,
            mine,
        );
        if lanes.count_vertices() == 0 {
            continue;
        }
        spawn(
            lanes,
            StandardMaterial {
                base_color_texture: Some(texture.clone()),
                perceptual_roughness: roughness,
                reflectance: 0.5,
                ..default()
            },
        );
        // Under the kerbs and out to the borders, a little below the lanes.
        let plastic = || StandardMaterial {
            base_color: margin,
            perceptual_roughness: roughness,
            ..default()
        };
        let border = line.wall() + PLASTIC_OUT;
        for (from, to) in [(half, border), (-border, -half)] {
            spawn(
                ribbon_cut(road, from, to, -0.01, Cut::Plastic, mine),
                plastic(),
            );
        }
    }
}

/// Cómo se cierra la carretera a un lado en un punto de la vuelta, o `None`
/// si no hay muro (en los túneles, que tienen sus paredes).
pub fn wall_style(scenery: &Scenery, lap: f32, along: f32, side: Side) -> Option<WallStyle> {
    // Indoors, a tunnel is only a stretch under something else: the road
    // has its borders there as anywhere.
    if scenery.soil != Soil::Floor && scenery.tunnels.iter().any(|span| span.contains(along, lap)) {
        return None;
    }
    if let Some(bridge) = scenery
        .bridges
        .iter()
        .find(|bridge| bridge.span.contains(along, lap))
    {
        // Wooden bridges have their own fence (see `structures`). Along a
        // dam's crest, a low parapet on the lake's side, so the water shows
        // over it, a little way down.
        return match bridge.style {
            BridgeStyle::Dam
                if scenery
                    .dams
                    .iter()
                    .any(|dam| dam.crest == bridge.span && dam.lake_side == side) =>
            {
                Some(WallStyle::Parapet)
            }
            // A deck's may be a railing, for the view.
            BridgeStyle::Deck
                if scenery.walls.iter().any(|run| {
                    run.side == side
                        && run.style == WallStyle::Railing
                        && run.span.contains(along, lap)
                }) =>
            {
                Some(WallStyle::Railing)
            }
            BridgeStyle::RedArches
            | BridgeStyle::Truss
            | BridgeStyle::Dam
            | BridgeStyle::Deck
            | BridgeStyle::Viaduct => Some(WallStyle::Concrete),
            BridgeStyle::Wooden | BridgeStyle::OldWooden => None,
            // A toy track's own borders.
            BridgeStyle::Skyway | BridgeStyle::Basalt | BridgeStyle::Staging => {
                // (Of marble, where the rest of the lap has them of it.)
                let marble = |run: &&super::scenery::WallRun| {
                    run.side == side && run.style == WallStyle::Marble
                };
                Some(match scenery.walls.iter().find(marble) {
                    Some(run) if run.span.contains(along, lap) => WallStyle::Marble,
                    _ => WallStyle::Barrier,
                })
            }
            // Over the water, its buoys (see `super::afloat`).
            BridgeStyle::Tube | BridgeStyle::Water => None,
            // Its battlements (see `rampart`).
            BridgeStyle::Rampart => None,
            // What carries it has edges of its own.
            BridgeStyle::Aloft => None,
            BridgeStyle::SlotTrack => Some(WallStyle::SlotBorder),
            BridgeStyle::OrangeTrack => Some(WallStyle::OrangeEdge),
            BridgeStyle::Slide => Some(WallStyle::ChuteSide),
        };
    }
    // Where a small prop stands by the road, the wall is the shrine's low
    // fence, so that it is seen whole (see `Theme::opens_wall`).
    if scenery
        .themes
        .iter()
        .any(|(_, theme)| theme.opens_wall(lap, along, side))
    {
        return Some(WallStyle::ShrineFence);
    }
    let run = scenery
        .walls
        .iter()
        .find(|run| run.side == side && run.span.contains(along, lap));
    Some(run.map_or(WallStyle::Stone, |run| run.style))
}

/// Cinta que sigue la carretera entre dos desplazamientos laterales (`from <
/// to`, positivo = izquierda), `lift` metros por encima del asfalto. Cada
/// tramo lleva el color que diga `paint` (from its number), o no se pinta si es `None`.
fn ribbon(
    road: Road,
    from: f32,
    to: f32,
    lift: f32,
    tile: f32,
    paint: impl Fn(usize) -> Option<Color>,
) -> Mesh {
    ribbon_in_strips(road, from, to, lift, tile, 1, Cut::Surface, paint)
}

/// A ribbon of plain colour as [`ribbon`], ending as `cut` says where another
/// road meets this one.
fn ribbon_cut(
    road: Road,
    from: f32,
    to: f32,
    lift: f32,
    cut: Cut,
    paint: impl Fn(usize) -> Option<Color>,
) -> Mesh {
    ribbon_in_strips(road, from, to, lift, 1.0, 1, cut, paint)
}

/// What is left of a piece of road, each of its corners so far clear of
/// another road (m, negative on it), cut in a straight line along that road's
/// edge.
fn cut_along<const N: usize>(corners: [((Vec3, Vec2), f32); N]) -> Vec<(Vec3, Vec2)> {
    let mut left = Vec::with_capacity(N + 1);
    for k in 0..N {
        let ((here, clear), (next, next_clear)) = (corners[k], corners[(k + 1) % N]);
        if clear >= 0.0 {
            left.push(here);
        }
        if (clear >= 0.0) != (next_clear >= 0.0) {
            let t = clear / (clear - next_clear);
            left.push((here.0.lerp(next.0, t), here.1.lerp(next.1, t)));
        }
    }
    left
}

/// Where a point `lateral` metres from the centre line of `line`, as the
/// road is laid at its full width, lies at point `index` where its walls
/// close in (see [`crate::track::Narrowing`]): the asphalt drawn in with
/// them to [`Track::half_width_at`], what lies on it (its paint) brought in
/// with it, the middle of it squeezed and the metre along its edges moved in
/// as it is, so that its edge lines keep their width; what lies past it
/// (the curbs) moved in as far, but never past the walls.
fn narrowed(line: &Track, index: usize, lateral: f32) -> f32 {
    let half = line.half_width();
    let narrow = line.half_width_at(index);
    if narrow >= half {
        return lateral;
    }
    let edge = 1.0f32.min(narrow / 2.0);
    let across = lateral.abs();
    let moved = if across <= half - edge {
        across * (narrow - edge) / (half - edge)
    } else {
        (across - (half - narrow)).min(line.wall_at(index) - NARROW_CLEAR)
    };
    moved.copysign(lateral)
}

/// How far inside the walls a curb ends where they close in on the road (m).
const NARROW_CLEAR: f32 = 0.05;

/// A ribbon as [`ribbon`], in `strips` strips side by side across it:
/// where the road's banking changes quickly, each of its pieces is twisted
/// (one side rising more than the other), and two triangles across it all
/// fold along their diagonal, bending what is painted along it this way and
/// that, piece after piece; narrower, each is twisted the less.
#[allow(clippy::too_many_arguments)]
fn ribbon_in_strips(
    road: Road,
    from: f32,
    to: f32,
    lift: f32,
    tile: f32,
    strips: usize,
    cut: Cut,
    paint: impl Fn(usize) -> Option<Color>,
) -> Mesh {
    debug_assert!(from < to, "la cinta va de derecha a izquierda");
    let line = road.line();
    let step = line.step_length();
    let mut mesh = MeshBuilder::default();
    // Where another road meets it, what of it that one leaves.
    let whole = road.number == 0 && cut.lower_only() || road.track.side_roads().is_empty();
    for index in 0..line.segment_count() {
        let Some(color) = paint(index) else {
            continue;
        };
        let at = |i: usize, lateral: f32| {
            let lateral = narrowed(line, i, lateral);
            road.surface_point(i, lateral) + Vec3::Y * (SURFACE_Y + lift + road.lift())
        };
        let (v0, v1) = (index as f32 * step / tile, (index + 1) as f32 * step / tile);
        // Round a tube, in strips narrow enough to follow its curl: one
        // piece across would be a flat chord over the bikes' heads.
        let strips = if line.roll_at(index) > 1e-5 || line.roll_at(index + 1) > 1e-5 {
            strips.max(((to - from) / TUBE_STRIP).ceil() as usize)
        } else {
            strips
        };
        let met = !whole
            && (road.track.meets_another(road.number, index)
                || road.track.meets_another(road.number, index + 1));
        let strips = match met {
            true => strips.max(((to - from) / CUT_STRIP).ceil() as usize),
            false => strips,
        };
        let clear = |i: usize, lateral: f32| match met {
            true => road.clear_by(i, narrowed(line, i, lateral), cut),
            false => WELL_CLEAR,
        };
        let clears: Vec<[f32; 2]> = (0..=strips)
            .map(|k| from + (to - from) * k as f32 / strips as f32)
            .map(|lateral| [clear(index, lateral), clear(index + 1, lateral)])
            .collect();
        for strip in 0..strips {
            let across = |k: usize| from + (to - from) * k as f32 / strips as f32;
            let (a, b) = (across(strip), across(strip + 1));
            let (u0, u1) = ((a - from) / tile, (b - from) / tile);
            let corners = [
                (at(index, a), Vec2::new(u0, v0)),
                (at(index + 1, a), Vec2::new(u0, v1)),
                (at(index + 1, b), Vec2::new(u1, v1)),
                (at(index, b), Vec2::new(u1, v0)),
            ];
            let ([a0, a1], [b0, b1]) = (clears[strip], clears[strip + 1]);
            let clears = [a0, a1, b1, b0];
            if clears.iter().all(|&clear| clear >= 0.0) {
                mesh.quad(corners, Vec3::Y, color);
                continue;
            }
            let left = cut_along([0, 1, 2, 3].map(|k| (corners[k], clears[k])));
            for k in 2..left.len() {
                mesh.triangle([left[0], left[k - 1], left[k]], Vec3::Y, color);
            }
        }
    }
    mesh.build()
}

/// The cross-section of a wall: points (m out from the line of its face on
/// the road's side, m up from the road) from its foot on the road's side,
/// up and over its top, down to its foot on the far side. Its corners are
/// rounded off and it is shaded smoothly round them: no wall has sharp
/// edges.
struct Profile {
    points: Vec<Vec2>,
    /// Whether it is lumpy all over (a hedge).
    lumpy: bool,
    /// The point at the top of the face on the road's side: the texture is
    /// measured down and over from there.
    top: usize,
    /// What each repetition of the texture covers (m along the wall, m
    /// across its profile).
    tile: Vec2,
}

/// How each kind of wall is shaped:
/// - stone: its face leaning back a little as it rises, under a coping of
///   flat stones that juts out on both sides;
/// - concrete: a New Jersey barrier, its foot sloping out to the road;
/// - hedge: rounded, wider at the top than at the root;
/// - a dam's parapet: a low, thick block of concrete;
/// - checkerboard earth and timber: blocks, straight up.
fn profile(style: WallStyle) -> Profile {
    let foot = -WALL_FOOTING;
    // The corners, how much each is rounded off (m), and which is the top
    // of the face on the road's side.
    let (corners, rounding, top, tile): (&[(f32, f32)], f32, usize, Vec2) = match style {
        WallStyle::Stone => (
            &[
                (0.0, foot),
                (0.05, 0.92),
                (-0.04, 0.92),
                (-0.04, 1.03),
                (0.0, WALL_HEIGHT),
                (WALL_THICKNESS, WALL_HEIGHT),
                (WALL_THICKNESS + 0.04, 1.03),
                (WALL_THICKNESS + 0.04, 0.92),
                (WALL_THICKNESS - 0.05, 0.92),
                (WALL_THICKNESS, foot),
            ],
            0.04,
            4,
            STONE_WALL,
        ),
        WallStyle::Concrete => (
            &[
                (0.0, foot),
                (0.0, 0.08),
                (0.17, 0.32),
                (0.225, CONCRETE_HEIGHT - 0.03),
                (0.255, CONCRETE_HEIGHT),
                (0.345, CONCRETE_HEIGHT),
                (0.375, CONCRETE_HEIGHT - 0.03),
                (0.43, 0.32),
                (WALL_THICKNESS, 0.08),
                (WALL_THICKNESS, foot),
            ],
            0.06,
            4,
            Vec2::splat(WALL_TILE),
        ),
        WallStyle::Barrier | WallStyle::Marble => (
            &[
                (0.0, foot),
                (0.0, 0.12),
                (0.1, BARRIER_SKIRT),
                (0.1, BARRIER_HEIGHT - 0.08),
                (0.18, BARRIER_HEIGHT),
                (WALL_THICKNESS - 0.08, BARRIER_HEIGHT),
                (WALL_THICKNESS, BARRIER_HEIGHT - 0.08),
                (WALL_THICKNESS, foot),
            ],
            0.03,
            4,
            Vec2::splat(WALL_TILE),
        ),
        WallStyle::Hedge => (
            &[
                (0.04, foot),
                (0.0, 0.25),
                (-0.06, 0.7),
                (-0.06, 1.0),
                (0.04, 1.2),
                (0.3, HEDGE_HEIGHT),
                (0.56, 1.2),
                (0.66, 1.0),
                (0.66, 0.7),
                (0.6, 0.25),
                (0.56, foot),
            ],
            0.12,
            3,
            Vec2::splat(WALL_TILE),
        ),
        WallStyle::Parapet => (
            &[
                (0.0, foot),
                (0.0, PARAPET_HEIGHT - 0.05),
                (0.05, PARAPET_HEIGHT),
                (WALL_THICKNESS - 0.05, PARAPET_HEIGHT),
                (WALL_THICKNESS, PARAPET_HEIGHT - 0.05),
                (WALL_THICKNESS, foot),
            ],
            0.04,
            2,
            Vec2::splat(WALL_TILE),
        ),
        // A slot-car track's low border, rounded over its top.
        WallStyle::SlotBorder => (
            &[
                (0.0, foot),
                (0.0, SLOT_BORDER_HEIGHT - 0.2),
                (0.15, SLOT_BORDER_HEIGHT),
                (0.5, SLOT_BORDER_HEIGHT),
                (0.6, SLOT_BORDER_HEIGHT - 0.2),
                (0.6, foot),
            ],
            0.08,
            1,
            Vec2::splat(4.0),
        ),
        // The toy cars' edge: thin, straight up, its top lip turned out.
        WallStyle::OrangeEdge => (
            &[
                (0.0, foot),
                (0.0, ORANGE_EDGE_HEIGHT - 0.1),
                (0.06, ORANGE_EDGE_HEIGHT),
                (0.32, ORANGE_EDGE_HEIGHT),
                (0.32, ORANGE_EDGE_HEIGHT - 0.12),
                (0.2, ORANGE_EDGE_HEIGHT - 0.2),
                (0.2, foot),
            ],
            0.04,
            1,
            Vec2::splat(WALL_TILE),
        ),
        // A slide's side: tall, curving up from the chute, rolled over at
        // its top.
        WallStyle::ChuteSide => (
            &[
                (-0.5, 0.0),
                (0.0, 0.5),
                (0.0, CHUTE_SIDE_HEIGHT - 0.25),
                (0.15, CHUTE_SIDE_HEIGHT),
                (0.45, CHUTE_SIDE_HEIGHT),
                (0.5, CHUTE_SIDE_HEIGHT - 0.25),
                (0.5, foot),
            ],
            0.25,
            1,
            Vec2::splat(WALL_TILE),
        ),
        WallStyle::Checkered
        | WallStyle::Timber
        | WallStyle::Railing
        | WallStyle::ShrineFence
        | WallStyle::Fence
        | WallStyle::Tape
        | WallStyle::Bank
        | WallStyle::Bare
        | WallStyle::Blocks
        | WallStyle::Bricks => (
            &[
                (0.0, foot),
                (0.0, WALL_HEIGHT),
                (WALL_THICKNESS, WALL_HEIGHT),
                (WALL_THICKNESS, foot),
            ],
            0.06,
            1,
            Vec2::splat(WALL_TILE),
        ),
    };
    let corners: Vec<Vec2> = corners.iter().map(|&p| Vec2::from(p)).collect();
    let points = round_corners(&corners, rounding);
    let top = (0..points.len())
        .min_by(|&a, &b| {
            let distance = |k: usize| points[k].distance(corners[top]);
            distance(a).total_cmp(&distance(b))
        })
        .expect("a profile has points");
    Profile {
        points,
        lumpy: style == WallStyle::Hedge,
        top,
        tile,
    }
}

/// The leaves of a hedge on a track whose grass is `grass_shade` as light
/// (`Scenery::grass_shade`): as dark and as dull as the grass round it, not
/// a bright green strip over a dark verge.
fn hedge_color(grass_shade: f32) -> Color {
    let [red, green, blue, alpha] = shaded(HEDGE, grass_shade);
    Color::linear_rgba(red, green, blue, alpha)
}

/// The points of a profile with its corners (all but its two ends) rounded
/// off: each replaced by three points along a curve, `radius` (m) back
/// along each side, or a little under half the side if it is shorter.
fn round_corners(corners: &[Vec2], radius: f32) -> Vec<Vec2> {
    let last = corners.len() - 1;
    let mut points = vec![corners[0]];
    for k in 1..last {
        let (before, corner, after) = (corners[k - 1], corners[k], corners[k + 1]);
        let back = |to: Vec2| {
            let side = to - corner;
            corner + side.normalize_or_zero() * radius.min(side.length() * 0.45)
        };
        let (a, b) = (back(before), back(after));
        // The middle of a quadratic curve from a to b about the corner.
        points.extend([a, a * 0.25 + corner * 0.5 + b * 0.25, b]);
    }
    points.push(corners[last]);
    points
}

/// The concrete barriers come in sections this many points of the centre
/// line long, with a dark joint this wide (m) between them.
const BARRIER_SECTION: usize = 2;
const BARRIER_JOINT: f32 = 0.025;

/// How light or dark a wall of `style` is at `p`, `up` from the road: the
/// grime at its foot, slow changes of tone along it, and, on stone, its
/// lighter coping and moss low down; on a hedge, the shade inside it.
fn wall_tint(style: WallStyle, p: Vec3, up: f32) -> Color {
    if matches!(
        style,
        WallStyle::Checkered | WallStyle::SlotBorder | WallStyle::OrangeEdge | WallStyle::ChuteSide
    ) {
        return Color::WHITE;
    }
    let ground = Vec2::new(p.x, p.z);
    let grime = 0.68 + 0.32 * smoothstep(-0.1, 0.4, up);
    let along = 1.0 + 0.2 * (fbm(ground * 0.035, 2) - 0.5);
    let shade = grime * along;
    match style {
        WallStyle::Stone => {
            let coping = if up > 0.91 { 1.1 } else { 1.0 };
            let moss = smoothstep(0.55, 0.75, fbm(ground * 0.12 + Vec2::splat(up * 1.5), 3))
                * (1.0 - smoothstep(0.1, 0.8, up));
            let stone = Color::srgb(shade * coping, shade * coping, shade * coping);
            stone.mix(
                &Color::srgb(0.5 * shade, 0.62 * shade, 0.36 * shade),
                0.55 * moss,
            )
        }
        // Dark panels, lighter at the cap, the skirt banded in amber.
        WallStyle::Barrier => {
            if up > BARRIER_HEIGHT - 0.1 {
                Color::srgb(0.34, 0.36, 0.4)
            } else if up < BARRIER_SKIRT
                && ((p.x + p.z) / BARRIER_BAND).floor().rem_euclid(2.0) < 1.0
            {
                AMBER
            } else {
                Color::srgb(0.11, 0.12, 0.15)
            }
        }
        // Cream stone, its coping paler, a course of sea-green along its
        // foot, broken by a block of stone every so often.
        WallStyle::Marble => {
            let along = p.x + p.z;
            let block = random01(((along / 2.0).floor() as i32 + 40_000) as u32);
            let v = 0.94 + 0.09 * block;
            if up > BARRIER_HEIGHT - 0.1 {
                Color::srgb(0.88, 0.85, 0.78)
            } else if up < BARRIER_SKIRT && (along / BARRIER_BAND).floor().rem_euclid(4.0) > 0.0 {
                Color::srgb(0.24, 0.42, 0.4)
            } else {
                Color::srgb(0.77 * v, 0.73 * v, 0.65 * v)
            }
        }
        WallStyle::Hedge => {
            let inside = 0.6 + 0.4 * smoothstep(0.0, 1.1, up);
            let leafy = 0.85 + 0.3 * fbm(ground * 0.4 + Vec2::splat(up * 3.0), 3);
            let v = along * inside * leafy;
            Color::srgb(v, v, v)
        }
        _ => Color::srgb(shade, shade, shade),
    }
}

/// Muros de `style` a los dos lados, donde diga `wanted`, swept along the
/// road with their cross-section (see [`profile`]). Donde detrás sube la
/// roca, no hace falta muro: la pared del peñasco cierra la carretera. Nor
/// where they would stand on another road, where two roads meet. `None` si
/// no hay ninguno.
fn walls(
    road: Road,
    terrain: &Terrain,
    style: WallStyle,
    banded: bool,
    wanted: impl Fn(usize, Side) -> bool,
) -> Option<Mesh> {
    let line = road.line();
    let step = line.step_length();
    let segments = line.segment_count();
    let profile = profile(style);
    // How far round the profile each point is (m), from the top of the
    // face on the road's side: the texture's v.
    let mut around = vec![0.0; profile.points.len()];
    for k in 1..profile.points.len() {
        around[k] = around[k - 1] + profile.points[k].distance(profile.points[k - 1]);
    }
    let around: Vec<f32> = around.iter().map(|a| a - around[profile.top]).collect();
    // The normal of each edge of the profile (out, up), and at each point
    // the average of the two edges that meet there, for a rounded profile.
    let edge_normal = |k: usize| {
        let e = profile.points[k + 1] - profile.points[k];
        Vec2::new(-e.y, e.x).normalize_or_zero()
    };
    let point_normal = |k: usize| {
        let before = if k > 0 {
            edge_normal(k - 1)
        } else {
            edge_normal(0)
        };
        let after = if k + 1 < profile.points.len() {
            edge_normal(k)
        } else {
            before
        };
        (before + after).normalize_or_zero()
    };
    let mut mesh = WallMesh::default();
    for (side, wall_side) in [(1.0, Side::Left), (-1.0, Side::Right)] {
        let inner = |i: usize| side * line.wall_at(i);
        // Which part of each segment has a wall: up to where it meets the
        // wall of another road, exactly.
        let parts: Vec<Option<(f32, f32)>> = (0..segments)
            .map(|i| {
                let stands = wanted(i, wall_side)
                    && !under_a_cliff(road, terrain, i, wall_side)
                    && !under_a_cliff(road, terrain, i + 1, wall_side);
                stands.then(|| road.wall_part(i, wall_side, 0.0)).flatten()
            })
            .collect();
        let visible: Vec<bool> = parts.iter().map(Option::is_some).collect();
        let thick = profile.points.iter().map(|p| p.x).fold(0.0, f32::max);
        let shares: Vec<f32> = (0..=segments)
            .map(
                |i| match parts[i.min(segments - 1)].or(parts[i.saturating_sub(1)]) {
                    Some(_) => road.wall_share(i, wall_side, thick),
                    None => 1.0,
                },
            )
            .collect();
        // Whether the wall goes on before or after a stretch.
        let before = |i: usize| match i {
            0 if line.is_closed() => visible[segments - 1],
            0 => false,
            _ => visible[i - 1],
        };
        let after = |i: usize| match i + 1 {
            next if next == segments && line.is_closed() => visible[0],
            next if next == segments => false,
            next => visible[next],
        };
        // A point of the profile at point `i` of the centre line: where it
        // is, and its outward and upward directions there.
        let frame = |i: usize| {
            let base = road.surface_point(i, inner(i)).y + SURFACE_Y;
            let toward = line.offset_point(i, side) - line.offset_point(i, 0.0);
            let out = Vec3::new(toward.x, 0.0, toward.y).normalize_or_zero();
            (base, out)
        };
        let at = |i: usize, p: Vec2| {
            // On an arcade road, its foot reaches down to the blocks.
            let p = match banded && p.y <= -WALL_FOOTING {
                true => Vec2::new(p.x, -ARCADE_FOOTING),
                false => p,
            };
            let p = Vec2::new(p.x * shares[i], p.y);
            let (base, _) = frame(i);
            let ground = line.offset_point(i, inner(i) + side * p.x);
            let mut position = Vec3::new(ground.x, base + p.y, ground.y);
            if profile.lumpy {
                // A hedge is lumpy: pushed in and out along its profile.
                let (_, out) = frame(i);
                let lump = fbm(
                    Vec2::new(position.x, position.z) * 0.9 + Vec2::splat(p.y * 2.0),
                    2,
                ) - 0.5;
                position += out * lump * 0.12;
            }
            position
        };
        // The same, some way on from a point to the next.
        let at_station = |s: f32, p: Vec2| {
            let i = (s as usize).min(segments - 1);
            let t = s - i as f32;
            match t {
                0.0 => at(i, p),
                1.0 => at(i + 1, p),
                _ => at(i, p).lerp(at(i + 1, p), t),
            }
        };
        let direction = |i: usize, n: Vec2| {
            let (_, out) = frame(i);
            (out * n.x + Vec3::Y * n.y).normalize_or_zero()
        };
        let points = profile.points.len();
        let middle = profile.points.iter().sum::<Vec2>() / points as f32;
        // Each run of wall without a break is one sheet, its corners shared
        // round the profile and along the road.
        let mut index = 0;
        while index < segments {
            if !visible[index] {
                index += 1;
                continue;
            }
            let start = index;
            while index < segments && visible[index] {
                index += 1;
            }
            let end = index;
            let first = mesh.positions.len() as u32;
            let mut stations: Vec<f32> = (start..=end).map(|i| i as f32).collect();
            if let (Some((from, _)), Some((_, to))) = (parts[start], parts[end - 1]) {
                stations[0] += from;
                stations[end - start] += to - 1.0;
            }
            for &s in &stations {
                let i = s as usize;
                let u = s * step / profile.tile.x;
                for (k, &p) in profile.points.iter().enumerate() {
                    let position = at_station(s, p);
                    // Shaded smoothly round the profile.
                    let normal = direction(i, point_normal(k));
                    let uv = Vec2::new(u, around[k] / profile.tile.y);
                    let tint = match banded {
                        // The band of the stretch it starts, so each stretch
                        // is of one colour (its corners at the band's start
                        // shared with the stretch before).
                        true => arcade_wall_color(style, arcade_band(i as f32 * step), p.y)
                            .unwrap_or(Color::WHITE),
                        false => wall_tint(style, position, p.y),
                    };
                    mesh.push(position, normal, uv, tint);
                }
            }
            let corner = |i: usize, k: usize| first + ((i - start) * points + k) as u32;
            for i in start..end {
                for k in 0..points - 1 {
                    mesh.sheet_quad([
                        corner(i, k),
                        corner(i + 1, k),
                        corner(i + 1, k + 1),
                        corner(i, k + 1),
                    ]);
                }
            }
            // Concrete barriers come in sections with dark joints between
            // them, just in front of the barrier.
            if style == WallStyle::Concrete {
                let dark = Color::srgb(0.2, 0.2, 0.2);
                let t = BARRIER_JOINT / step;
                for i in (start..end)
                    .filter(|&i| i % BARRIER_SECTION == 0 && parts[i] == Some((0.0, 1.0)))
                {
                    for k in 0..points - 1 {
                        let corners = [(0.0, k), (t, k), (t, k + 1), (0.0, k + 1)].map(|(t, k)| {
                            let p = profile.points[k];
                            let normal = direction(i, point_normal(k));
                            let position = at(i, p).lerp(at(i + 1, p), t) + normal * 0.004;
                            (position, normal, Vec2::ZERO, dark)
                        });
                        mesh.quad(corners);
                    }
                }
            }
            // Ends where the wall starts or stops beside the rock: the
            // profile, filled in from its middle.
            for (at_end, open, facing) in
                [(start, !before(start), -1.0), (end, !after(end - 1), 1.0)]
            {
                if !open {
                    continue;
                }
                let ahead = {
                    let segment = at_end.min(end - 1);
                    let (a, b) = (
                        line.offset_point(segment, 0.0),
                        line.offset_point(segment + 1, 0.0),
                    );
                    Vec3::new(b.x - a.x, 0.0, b.y - a.y).normalize_or_zero() * facing
                };
                let station = stations[at_end - start];
                let center = at_station(station, middle);
                let tint = wall_tint(style, center, middle.y);
                let uv = |p: Vec2| (p - middle) / profile.tile.y;
                for k in 0..points {
                    let (a, b) = (profile.points[k], profile.points[(k + 1) % points]);
                    mesh.triangle(
                        [
                            (center, uv(middle)),
                            (at_station(station, a), uv(a)),
                            (at_station(station, b), uv(b)),
                        ],
                        ahead,
                        tint,
                    );
                }
            }
        }
    }
    (!mesh.is_empty()).then(|| mesh.build())
}

/// A mesh of quads, each corner with its own normal, UV and colour.
#[derive(Default)]
struct WallMesh {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl WallMesh {
    fn push(&mut self, position: Vec3, normal: Vec3, uv: Vec2, color: Color) -> u32 {
        self.positions.push(position.to_array());
        self.normals.push(normal.to_array());
        self.uvs.push(uv.to_array());
        self.colors.push(color.to_linear().to_f32_array());
        (self.positions.len() - 1) as u32
    }

    /// A quad between four vertices already pushed, facing the way their
    /// normals point on average.
    fn sheet_quad(&mut self, [a, b, c, d]: [u32; 4]) {
        let position = |i: u32| Vec3::from(self.positions[i as usize]);
        let facing: Vec3 = [a, b, c, d]
            .iter()
            .map(|&i| Vec3::from(self.normals[i as usize]))
            .sum();
        let (pa, pb, pc) = (position(a), position(b), position(c));
        let face = (pb - pa).cross(pc - pa);
        let face = if face.length_squared() > 1e-12 {
            face
        } else {
            (position(c) - pa).cross(position(d) - pa)
        };
        if face.dot(facing) >= 0.0 {
            self.indices.extend([a, b, c, a, c, d]);
        } else {
            self.indices.extend([a, c, b, a, d, c]);
        }
    }

    /// A quad, facing the way its corners' normals point on average.
    fn quad(&mut self, corners: [(Vec3, Vec3, Vec2, Color); 4]) {
        let [a, b, c, d] = corners.map(|(p, n, uv, color)| self.push(p, n, uv, color));
        let facing: Vec3 = corners.iter().map(|c| c.1).sum();
        let [pa, pb, pc] = [corners[0].0, corners[1].0, corners[2].0];
        if (pb - pa).cross(pc - pa).dot(facing) >= 0.0 {
            self.indices.extend([a, b, c, a, c, d]);
        } else {
            self.indices.extend([a, c, b, a, d, c]);
        }
    }

    /// A flat triangle facing `facing`.
    fn triangle(&mut self, corners: [(Vec3, Vec2); 3], facing: Vec3, color: Color) {
        let [pa, pb, pc] = corners.map(|(p, _)| p);
        let [a, b, c] = corners.map(|(p, uv)| self.push(p, facing, uv, color));
        if (pb - pa).cross(pc - pa).dot(facing) >= 0.0 {
            self.indices.extend([a, b, c]);
        } else {
            self.indices.extend([a, c, b]);
        }
    }

    fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    fn build(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
        .with_inserted_indices(Indices::U32(self.indices))
    }
}

/// Whether the rock rises behind the wall's line at point `index` on `side`:
/// no wall there.
fn under_a_cliff(road: Road, terrain: &Terrain, index: usize, side: Side) -> bool {
    let line = road.line();
    let inner = side.sign() * line.wall_at(index);
    let behind = line.offset_point(index, inner + side.sign() * 5.0);
    terrain.height(behind) - road.surface_point(index, inner).y > CLIFF_RISE
}

/// The cushion at the nose where the walls of two roads meet: how thick it
/// is, how far into the corner its middle stands and how far it goes over
/// the walls (m), in how many bands, and its faces.
const NOSE_RADIUS: f32 = 0.55;
const NOSE_BACK: f32 = 0.45;
const NOSE_OVER: f32 = 0.05;
const NOSE_BANDS: usize = 4;
const NOSE_SIDES: usize = 12;

/// A cushion banded in `colors` round each nose where the walls of `road`,
/// a way off the lap, as `style` says they are, close with those of the road
/// it leaves or joins: `None` if there are none.
fn noses(
    road: Road,
    terrain: &Terrain,
    colors: [Color; 2],
    style: impl Fn(usize, Side) -> Option<WallStyle>,
) -> Option<Mesh> {
    if road.number == 0 {
        return None;
    }
    let line = road.line();
    let mut mesh = MeshBuilder::default();
    for side in [Side::Left, Side::Right] {
        for index in 0..line.segment_count() {
            let Some((from, to)) = road.wall_part(index, side, 0.0) else {
                continue;
            };
            // Only where it closes with another, not where the two of them
            // are one and part.
            let (end, share, on) = match (from > 0.0, to < 1.0) {
                (true, _) => (index, from, 1.0),
                (_, true) => (index + 1, to, -1.0),
                _ => continue,
            };
            if road.wall_share(end, side, WALL_THICKNESS) >= 1.0
                || under_a_cliff(road, terrain, index, side)
            {
                continue;
            }
            let Some(style) = style(index, side).filter(|&style| is_solid(style)) else {
                continue;
            };
            let at = |i: usize| road.surface_point(i, side.sign() * line.wall_at(i));
            let (here, next) = (at(index), at(index + 1));
            let ahead = (next - here).with_y(0.0).normalize_or_zero() * on;
            let foot = here.lerp(next, share) + ahead * NOSE_BACK + Vec3::Y * SURFACE_Y;
            let points = profile(style).points;
            let height = points.iter().map(|p| p.y).fold(0.0, f32::max) + NOSE_OVER;
            let rim = |k: usize, up: f32| {
                let angle = k as f32 / NOSE_SIDES as f32 * std::f32::consts::TAU;
                foot + Vec3::new(angle.cos(), 0.0, angle.sin()) * NOSE_RADIUS + Vec3::Y * up
            };
            let corner = |p: Vec3| (p, Vec2::ZERO);
            for k in 0..NOSE_SIDES {
                let out = (rim(k, 0.0) + rim(k + 1, 0.0)) / 2.0 - foot;
                for band in 0..NOSE_BANDS {
                    let up = |b: usize| match b {
                        0 => -WALL_FOOTING,
                        _ => height * b as f32 / NOSE_BANDS as f32,
                    };
                    let (low, high) = (up(band), up(band + 1));
                    mesh.quad(
                        [
                            corner(rim(k, low)),
                            corner(rim(k + 1, low)),
                            corner(rim(k + 1, high)),
                            corner(rim(k, high)),
                        ],
                        out,
                        colors[band % 2],
                    );
                }
                mesh.triangle(
                    [
                        corner(foot + Vec3::Y * height),
                        corner(rim(k, height)),
                        corner(rim(k + 1, height)),
                    ],
                    Vec3::Y,
                    colors[(NOSE_BANDS - 1) % 2],
                );
            }
        }
    }
    (!mesh.is_empty()).then(|| mesh.build())
}

/// Whether a wall of `style` is one, and not a railing, a tape or a bank.
fn is_solid(style: WallStyle) -> bool {
    !matches!(
        style,
        WallStyle::Railing
            | WallStyle::ShrineFence
            | WallStyle::Fence
            | WallStyle::Tape
            | WallStyle::Bank
            | WallStyle::Bare
    )
}

/// How far past the walls' line a railing and a tape stand (m).
const RAIL_OUT: f32 = 0.2;

/// A railing where `wanted` says, where the walls would stand: a post at
/// every point of the road and two rails, all of `color` (the seafront's
/// green, a shrine's vermilion). Where another road meets this one, up to a
/// post where it meets its railing.
fn railing(road: Road, color: Color, wanted: impl Fn(usize, Side) -> bool) -> Option<Mesh> {
    let line = road.line();
    let mut mesh = MeshBuilder::default();
    for side in [Side::Left, Side::Right] {
        for index in 0..line.segment_count() {
            if !wanted(index, side) {
                continue;
            }
            let Some((from, to)) = road.wall_part(index, side, RAIL_OUT) else {
                continue;
            };
            let at = |share: f32, height: f32| {
                let on =
                    |i: usize| road.surface_point(i, side.sign() * (line.wall_at(i) + RAIL_OUT));
                on(index).lerp(on(index + 1), share) + Vec3::Y * (SURFACE_Y + height)
            };
            let mut post = |share: f32| {
                let (foot, top) = (at(share, -0.3), at(share, RAILING_HEIGHT));
                mesh.beam(foot, top, 0.12, 0.12, color);
            };
            post(from);
            if to < 1.0 {
                post(to);
            }
            if to < 1.0 || wanted((index + 1) % line.sample_count(), side) {
                for height in [RAILING_HEIGHT, RAILING_HEIGHT * 0.55] {
                    mesh.beam(at(from, height), at(to, height), 0.08, 0.08, color);
                }
            }
        }
    }
    (!mesh.is_empty()).then(|| mesh.build())
}

/// The tape along a motocross track (see [`WallStyle::Tape`]): how high its
/// stakes stand and its two bands run, how wide a band and thick a stake
/// is (m), and a stake every so many points of the lap.
const STAKE_HEIGHT: f32 = 1.05;
const TAPE_HEIGHTS: [f32; 2] = [0.98, 0.55];
const TAPE_WIDTH: f32 = 0.09;
const STAKE: f32 = 0.05;
const STAKE_EVERY: usize = 2;

/// Two bands of tape on wooden stakes along each side of `road` where
/// `wanted`, piece after piece in one of `colors` and the other.
fn tape(road: Road, colors: [Color; 2], wanted: impl Fn(usize, Side) -> bool) -> Option<Mesh> {
    let line = road.line();
    let mut mesh = MeshBuilder::default();
    for side in [Side::Left, Side::Right] {
        for index in 0..line.segment_count() {
            if !wanted(index, side) {
                continue;
            }
            let Some((from, to)) = road.wall_part(index, side, RAIL_OUT) else {
                continue;
            };
            let at = |share: f32, height: f32| {
                let on =
                    |i: usize| road.surface_point(i, side.sign() * (line.wall_at(i) + RAIL_OUT));
                on(index).lerp(on(index + 1), share) + Vec3::Y * (SURFACE_Y + height)
            };
            let mut stake = |share: f32| {
                let (foot, top) = (at(share, -0.4), at(share, STAKE_HEIGHT));
                mesh.beam(foot, top, STAKE, STAKE, FENCE_WOOD);
            };
            if from > 0.0 || index % STAKE_EVERY == 0 {
                stake(from);
            }
            if to < 1.0 {
                stake(to);
            }
            if to < 1.0 || wanted((index + 1) % line.sample_count(), side) {
                for height in TAPE_HEIGHTS {
                    let (a, b) = (at(from, height), at(to, height));
                    mesh.beam(a, b, 0.012, TAPE_WIDTH, colors[index % 2]);
                }
            }
        }
    }
    (!mesh.is_empty()).then(|| mesh.build())
}

fn finish_line(track: &Track) -> Mesh {
    let half = track.half_width();
    let (_, heading) = track.pose_at(0);
    let ahead = crate::geometry::forward(heading);
    // Por encima de la línea central discontinua, que pasa por debajo.
    let lift = SURFACE_Y + 2.0 * PAINT_LIFT;
    let at = |lateral: f32, along: f32| {
        track.surface_point(0, lateral) + Vec3::new(ahead.x, 0.0, ahead.y) * along + Vec3::Y * lift
    };
    let squares = 2.0 * half / CHECKER_TILE / 2.0;
    let mut mesh = MeshBuilder::default();
    mesh.quad(
        [
            (at(-half, -CHECKER_TILE), Vec2::new(0.0, 0.0)),
            (at(-half, CHECKER_TILE), Vec2::new(0.0, 1.0)),
            (at(half, CHECKER_TILE), Vec2::new(squares, 1.0)),
            (at(half, -CHECKER_TILE), Vec2::new(squares, 0.0)),
        ],
        Vec3::Y,
        Color::WHITE,
    );
    mesh.build()
}

/// How far either side of the centre line the posts of `gantry` stand (m):
/// just past the walls where it is.
pub fn gantry_span(track: &Track, gantry: &Gantry) -> f32 {
    track.wall_at(track.index_at(gantry.along)) + 1.2
}

/// Arco sobre la carretera, con un tablero de ajedrez o un rótulo por
/// delante y por detrás.
/// The sign on a gantry with text, `span` metres either side of the centre
/// line (see [`gantry_span`]): white letters on its colour.
pub fn gantry_image(gantry: &Gantry, span: f32) -> Option<Image> {
    gantry.text.map(|text| {
        sign_image(
            text,
            Color::WHITE,
            None,
            gantry.color,
            None,
            2.0 * span / GANTRY_BEAM,
        )
    })
}

fn spawn_gantry(
    world: &mut ChildSpawnerCommands,
    track: &Track,
    gantry: &Gantry,
    assets: &mut Assets3d,
) {
    let index = track.index_at(gantry.along);
    let (point, heading) = track.pose_at(index);
    let ground = track.surface_point(index, 0.0).y;
    let span = gantry_span(track, gantry);
    let paint = assets.materials.add(StandardMaterial {
        base_color: gantry.color,
        perceptual_roughness: 0.5,
        ..default()
    });
    let pillar = assets
        .meshes
        .add(Cuboid::new(0.8, GANTRY_HEIGHT + 2.0, 0.8));
    let beam = assets
        .meshes
        .add(Cuboid::new(2.0 * span + 0.8, GANTRY_BEAM, 0.7));

    // El tablero o el rótulo, en las dos caras del travesaño: el de delante se
    // lee al llegar, y el de detrás, al mirar atrás.
    let (banner_material, repeat) = match gantry.text {
        None => (
            StandardMaterial {
                base_color_texture: Some(assets.textures.checker.clone()),
                perceptual_roughness: 0.7,
                ..default()
            },
            Vec2::new(
                2.0 * span / CHECKER_TILE / 2.0,
                GANTRY_BEAM / CHECKER_TILE / 2.0,
            ),
        ),
        Some(_) => {
            let image = gantry_image(gantry, span).expect("a gantry with text has a sign");
            (
                StandardMaterial {
                    base_color_texture: Some(assets.images.add(image)),
                    perceptual_roughness: 0.6,
                    ..default()
                },
                Vec2::ONE,
            )
        }
    };
    let mut banner = MeshBuilder::default();
    for (z, facing) in [(-0.36, Vec3::NEG_Z), (0.36, Vec3::Z)] {
        let y = GANTRY_HEIGHT - GANTRY_BEAM / 2.0;
        // Visto desde detrás, la derecha es -X: el rótulo va al revés.
        let (left, right) = if z > 0.0 {
            (-span, span)
        } else {
            (span, -span)
        };
        banner.quad(
            [
                (
                    Vec3::new(left, y - GANTRY_BEAM / 2.0, z),
                    Vec2::new(0.0, repeat.y),
                ),
                (
                    Vec3::new(right, y - GANTRY_BEAM / 2.0, z),
                    Vec2::new(repeat.x, repeat.y),
                ),
                (
                    Vec3::new(right, y + GANTRY_BEAM / 2.0, z),
                    Vec2::new(repeat.x, 0.0),
                ),
                (Vec3::new(left, y + GANTRY_BEAM / 2.0, z), Vec2::ZERO),
            ],
            facing,
            Color::WHITE,
        );
    }

    let flag_pole = assets.meshes.add(Cylinder::new(0.04, 2.2));
    let pole_mat = assets.materials.add(StandardMaterial {
        base_color: Color::srgb(0.8, 0.8, 0.82),
        perceptual_roughness: 0.3,
        ..default()
    });
    let mut flag_mesh = MeshBuilder::default();
    flag_mesh.triangle(
        [
            (Vec3::new(0.0, 1.9, 0.0), Vec2::ZERO),
            (Vec3::new(0.0, 0.9, 0.0), Vec2::Y),
            (Vec3::new(1.3, 1.4, 0.15), Vec2::ONE),
        ],
        Vec3::Z,
        gantry.color,
    );
    let flag_cloth = assets.meshes.add(flag_mesh.build());
    let flag_mat = assets.materials.add(StandardMaterial {
        base_color: gantry.color,
        cull_mode: None,
        double_sided: true,
        perceptual_roughness: 0.6,
        ..default()
    });

    world.spawn((
        Transform::from_xyz(point.x, ground, point.y).with_rotation(Quat::from_rotation_y(heading)),
        Visibility::default(),
        children![
            (
                Mesh3d(pillar.clone()),
                MeshMaterial3d(paint.clone()),
                Transform::from_xyz(-span, GANTRY_HEIGHT / 2.0 - 1.0, 0.0),
            ),
            (
                Mesh3d(pillar),
                MeshMaterial3d(paint.clone()),
                Transform::from_xyz(span, GANTRY_HEIGHT / 2.0 - 1.0, 0.0),
            ),
            (
                Mesh3d(beam),
                MeshMaterial3d(paint),
                Transform::from_xyz(0.0, GANTRY_HEIGHT - GANTRY_BEAM / 2.0, 0.0),
            ),
            (
                Mesh3d(assets.meshes.add(banner.build())),
                MeshMaterial3d(assets.materials.add(banner_material)),
            ),
            (
                Mesh3d(flag_pole.clone()),
                MeshMaterial3d(pole_mat.clone()),
                Transform::from_xyz(-span, GANTRY_HEIGHT + 1.1, 0.0),
            ),
            (
                Mesh3d(flag_cloth.clone()),
                MeshMaterial3d(flag_mat.clone()),
                Transform::from_xyz(-span, GANTRY_HEIGHT, 0.0),
            ),
            (
                Mesh3d(flag_pole),
                MeshMaterial3d(pole_mat),
                Transform::from_xyz(span, GANTRY_HEIGHT + 1.1, 0.0),
            ),
            (
                Mesh3d(flag_cloth),
                MeshMaterial3d(flag_mat),
                Transform::from_xyz(span, GANTRY_HEIGHT, 0.0),
            ),
        ],
    ));
}

/// A grid box's front line, along the road: from just ahead of the front
/// tyre of the bike standing in it (m ahead of where the bike stands)...
const GRID_LINE_BACK: f32 = crate::bike::model::NOSE + 0.06;
/// ...to this far ahead.
const GRID_LINE_FRONT: f32 = GRID_LINE_BACK + 0.18;
/// How far behind where the bike stands the box's sides end: a little past
/// its rear tyre (m).
const GRID_BOX_BACK: f32 = crate::bike::model::TAIL + 0.1;
/// Half the width of a grid box, to the middle of its sides (m).
const GRID_BOX_HALF_WIDTH: f32 = 0.85;

/// The starting grid's marks: a box for each bike lined up before the
/// finish line, drawn round the bike standing in it, its front line just
/// ahead of the front tyre and its sides back to just behind the rear one.
fn starting_grid(track: &Track) -> Mesh {
    let mut mesh = MeshBuilder::default();
    let lift = SURFACE_Y + 1.5 * PAINT_LIFT;
    for slot in 0..8 {
        let (point, heading) = track.grid_slot(slot);
        let fwd = crate::geometry::forward(heading);
        let left = Vec2::new(-fwd.y, fwd.x);
        let at = |x_off: f32, z_off: f32| {
            let p = point + left * x_off + fwd * z_off;
            Vec3::new(p.x, track.road_height(p) + lift, p.y)
        };
        // Línea frontal transversal de salida
        let w = GRID_BOX_HALF_WIDTH;
        let (back, front) = (GRID_LINE_BACK, GRID_LINE_FRONT);
        mesh.quad(
            [
                (at(-w, back), Vec2::ZERO),
                (at(w, back), Vec2::X),
                (at(w, front), Vec2::ONE),
                (at(-w, front), Vec2::Y),
            ],
            Vec3::Y,
            Color::WHITE,
        );
        // Marcas laterales del cajón
        for side in [-w, w] {
            let sw = 0.06;
            mesh.quad(
                [
                    (at(side - sw, -GRID_BOX_BACK), Vec2::ZERO),
                    (at(side + sw, -GRID_BOX_BACK), Vec2::X),
                    (at(side + sw, back), Vec2::ONE),
                    (at(side - sw, back), Vec2::Y),
                ],
                Vec3::Y,
                Color::WHITE,
            );
        }
    }
    mesh.build()
}

/// Huellas de neumático en las curvas para dar sensación de carrera.
/// (Not where something else carries the lap: that is not asphalt.)
fn skid_marks(track: &Track, scenery: &Scenery) -> Option<Mesh> {
    let mut mesh = MeshBuilder::default();
    let n = track.sample_count();
    let step = track.step_length();
    let lift = SURFACE_Y + 0.5 * PAINT_LIFT;
    for i in 0..n {
        let curv = track.smoothed_curvature(i, 4);
        let along = i as f32 * step;
        let carried = scenery.bridges.iter().any(|bridge| {
            bridge.style == BridgeStyle::Aloft && bridge.span.contains(along, track.lap_length())
        });
        if curv <= 1.0 / CURB_RADIUS || carried {
            continue;
        }
        let next = (i + 1) % n;
        let at = |idx: usize, lat: f32| track.surface_point(idx, lat) + Vec3::Y * lift;
        for base_lat in [-2.4, 2.4] {
            let (lat0, lat1) = (base_lat - 0.16, base_lat + 0.16);
            let u0 = i as f32 * step / 3.0;
            let u1 = (i + 1) as f32 * step / 3.0;
            mesh.quad(
                [
                    (at(i, lat0), Vec2::new(u0, 0.0)),
                    (at(next, lat0), Vec2::new(u1, 0.0)),
                    (at(next, lat1), Vec2::new(u1, 1.0)),
                    (at(i, lat1), Vec2::new(u0, 1.0)),
                ],
                Vec3::Y,
                Color::srgb(0.12, 0.12, 0.14),
            );
        }
    }
    (!mesh.is_empty()).then(|| mesh.build())
}

#[cfg(any(test, feature = "testing"))]
pub mod tests {
    use super::*;
    use crate::track::WALL_DISTANCE;

    #[test]
    fn a_deck_s_walls_are_of_concrete_but_where_a_railing_is_asked_for() {
        let text = "(coast: Inland(), hills: 0.0, greens: Lawn, grass_shade: 0.5,
              curbs: [(1.0, 0.0, 0.0), (1.0, 1.0, 1.0)],
              walls: [(span: Span(150.0, 250.0), side: Left, style: Railing),
                      (span: Span(150.0, 250.0), side: Right, style: Stone)],
              bridges: [(span: Span(100.0, 300.0), style: Deck)],
              houses: (max: 0, paints: [], style: Cottage),
              soil: Rock, sky: Day, water: Sea)";
        let scenery =
            crate::circuits::data::parse::<Scenery>("deck.ron", text).expect("it is a scenery");
        let at = |along, side| wall_style(&scenery, 800.0, along, side);
        assert_eq!(at(200.0, Side::Left), Some(WallStyle::Railing));
        assert_eq!(at(200.0, Side::Right), Some(WallStyle::Concrete));
        assert_eq!(at(120.0, Side::Left), Some(WallStyle::Concrete));
    }

    #[test]
    fn a_hedge_is_as_dull_as_the_grass_round_it() {
        let painted = hedge_color(1.0).to_srgba();
        let hedge = HEDGE.to_srgba();
        for (a, b) in [
            (painted.red, hedge.red),
            (painted.green, hedge.green),
            (painted.blue, hedge.blue),
        ] {
            assert!((a - b).abs() < 1e-4, "{painted:?} is not {hedge:?}");
        }
        // A duller grass: darker and less vivid.
        let dull = hedge_color(0.36);
        let (dull_srgb, painted_hsl) = (dull.to_srgba(), Hsla::from(hedge_color(1.0)));
        assert!(dull_srgb.red < painted.red && dull_srgb.green < painted.green);
        assert!(Hsla::from(dull).saturation < painted_hsl.saturation - 0.1);
        assert!(Hsla::from(dull).lightness < painted_hsl.lightness - 0.15);
    }

    #[test]
    fn a_bike_on_the_grid_stands_inside_its_box() {
        use crate::bike::model::{NOSE, TAIL};
        let track = Track::default();
        let mesh = starting_grid(&track);
        let positions = mesh
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .and_then(|p| p.as_float3())
            .unwrap();
        for slot in 0..8 {
            let (point, heading) = track.grid_slot(slot);
            let fwd = crate::geometry::forward(heading);
            let left = Vec2::new(-fwd.y, fwd.x);
            // The box's corners round this slot, along the road and across.
            let corners: Vec<_> = positions
                .iter()
                .map(|p| Vec2::new(p[0], p[2]) - point)
                .map(|d| (d.dot(fwd), d.dot(left)))
                .filter(|&(along, across)| along.abs() < 3.0 && across.abs() < 1.5)
                .collect();
            assert!(!corners.is_empty(), "slot {slot} has its box");
            // Only the front line crosses the middle: all of it ahead of the
            // front tyre, though not far ahead.
            let middle = corners.iter().filter(|(_, across)| across.abs() < 0.5);
            for &(along, _) in middle {
                assert!(along > NOSE && along < NOSE + 0.4, "slot {slot}: {along} m");
            }
            // The sides reach back past the rear tyre.
            let back = corners.iter().map(|&(along, _)| along).fold(0.0, f32::min);
            assert!(back < -TAIL && back > -TAIL - 0.4, "slot {slot}: {back} m");
        }
    }

    #[test]
    fn curbs_only_in_the_corners() {
        let track = Track::default();
        let curved = (0..track.sample_count())
            .filter(|&i| track.smoothed_curvature(i, 4) > 1.0 / CURB_RADIUS)
            .count();
        assert!(curved > 0 && curved < track.sample_count() / 2);
    }

    #[test]
    fn walls_are_shaped_by_their_kind() {
        for style in [
            WallStyle::Stone,
            WallStyle::Concrete,
            WallStyle::Hedge,
            WallStyle::Checkered,
            WallStyle::Timber,
        ] {
            let profile = profile(style);
            let points = &profile.points;
            // From the foot on the road's side over the top to the far foot,
            // standing on the line of the wall, as thick as a wall.
            assert_eq!(points[0].y, -WALL_FOOTING, "{style:?}");
            assert_eq!(points[points.len() - 1].y, -WALL_FOOTING, "{style:?}");
            assert!(points[0].x.abs() < 0.05, "{style:?}");
            let top = points.iter().map(|p| p.y).fold(f32::MIN, f32::max);
            assert!((0.9..1.4).contains(&top), "{style:?}: {top}");
            let far = points.iter().map(|p| p.x).fold(f32::MIN, f32::max);
            assert!((0.5..0.75).contains(&far), "{style:?}: {far}");
            assert!(points[profile.top].y > 0.9, "{style:?}");
            // No sharp corners: no two edges in a row turn by more than 60°.
            for k in 1..points.len() - 1 {
                let (a, b) = (points[k] - points[k - 1], points[k + 1] - points[k]);
                assert!(a.angle_to(b).abs() < 60f32.to_radians(), "{style:?} at {k}");
            }
        }
        // A concrete barrier slopes out at its foot: narrower at the top.
        let barrier = profile(WallStyle::Concrete);
        let inner = |from: f32, to: f32| {
            barrier
                .points
                .iter()
                .filter(|p| (from..to).contains(&p.y) && p.x < WALL_THICKNESS / 2.0)
                .map(|p| p.x)
                .fold(f32::MAX, f32::min)
        };
        assert!(inner(0.8, 1.1) > inner(-0.1, 0.1) + 0.15);
        // A stone wall's coping juts out over its face.
        let stone = profile(WallStyle::Stone);
        assert!(stone.points.iter().any(|p| p.x < 0.0));
        // A dam's parapet is low, so the lake shows over it, and as thick
        // as a wall.
        let parapet = profile(WallStyle::Parapet);
        let top = parapet.points.iter().map(|p| p.y).fold(f32::MIN, f32::max);
        assert!((0.3..0.6).contains(&top), "{top}");
        let far = parapet.points.iter().map(|p| p.x).fold(f32::MIN, f32::max);
        assert_eq!(far, WALL_THICKNESS);
    }

    pub fn walls_face_out_and_follow_the_road_on(circuits: &'static crate::circuits::Circuits) {
        let circuit = &circuits[0];
        let track = Track::new(&circuit.layout);
        let terrain = Terrain::new(&track, &circuit.scenery);
        let road = Road {
            track: &track,
            number: 0,
        };
        for style in [WallStyle::Stone, WallStyle::Concrete, WallStyle::Hedge] {
            let mesh = walls(road, &terrain, style, false, |index, _| index < 40)
                .expect("there are walls at the start");
            let positions = mesh
                .attribute(Mesh::ATTRIBUTE_POSITION)
                .and_then(|p| p.as_float3())
                .unwrap();
            let normals = mesh
                .attribute(Mesh::ATTRIBUTE_NORMAL)
                .and_then(|p| p.as_float3())
                .unwrap();
            let Some(Indices::U32(indices)) = mesh.indices() else {
                panic!("indexed");
            };
            // Every triangle winds the way its normals point.
            for triangle in indices.chunks(3) {
                let [a, b, c] = [0, 1, 2].map(|k| Vec3::from(positions[triangle[k] as usize]));
                let n: Vec3 = (0..3)
                    .map(|k| Vec3::from(normals[triangle[k] as usize]))
                    .sum();
                let face = (b - a).cross(c - a);
                if face.length() > 1e-6 && n.length() > 1e-3 {
                    assert!(face.dot(n) > 0.0, "{style:?}");
                }
            }
            // Beside the road, near its walls.
            for &[x, _, z] in positions {
                let distance = track.nearest(Vec2::new(x, z)).distance;
                assert!(
                    (WALL_DISTANCE - 0.2..WALL_DISTANCE + WALL_THICKNESS + 0.4).contains(&distance),
                    "{style:?}: {distance}"
                );
            }
        }
    }

    #[test]
    fn walls_face_out_and_follow_the_road() {
        walls_face_out_and_follow_the_road_on(&crate::testing::DEMO);
    }

    #[test]
    fn a_road_is_cut_where_it_meets_another_to_a_hair() {
        // Wholly clear, half of the way in and out, and wholly on it.
        assert_eq!(part_clear(2.0, 1.0), Some((0.0, 1.0)));
        assert_eq!(part_clear(1.0, -1.0), Some((0.0, 0.5)));
        assert_eq!(part_clear(-1.0, 3.0), Some((0.25, 1.0)));
        assert_eq!(part_clear(-1.0, -2.0), None);
        assert_eq!(part_clear(0.0, -2.0), None);
        // A piece two metres square, its left half on another road.
        let corner = |x: f32, z: f32| ((Vec3::new(x, 0.0, z), Vec2::ZERO), x - 1.0);
        let square = [
            corner(0.0, 0.0),
            corner(2.0, 0.0),
            corner(2.0, 2.0),
            corner(0.0, 2.0),
        ];
        let left = cut_along(square);
        assert_eq!(left.len(), 4);
        assert!(left.iter().all(|(p, _)| p.x >= 1.0));
    }

    /// At both ends of every way off the lap (but those into a loop) the
    /// walls between it and the road it leaves run up to the same point and
    /// close there, no thicker than nothing; and none of its asphalt lies on
    /// the lap's, but the little under the seam.
    pub fn where_two_roads_meet_their_walls_close_and_their_asphalt_is_one_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        for circuit in circuits.iter() {
            let track = Track::new(&circuit.layout);
            // Where a road's walls end, closing with another's.
            let closing = |number: usize| -> Vec<Vec2> {
                let road = Road {
                    track: &track,
                    number,
                };
                let line = road.line();
                let mut found = Vec::new();
                for side in [Side::Left, Side::Right] {
                    let at = |i: usize| line.offset_point(i, side.sign() * line.wall_at(i));
                    for index in 0..line.segment_count() {
                        let Some((from, to)) = road.wall_part(index, side, 0.0) else {
                            continue;
                        };
                        let (end, share) = match (from > 0.0, to < 1.0) {
                            (true, _) => (index, from),
                            (_, true) => (index + 1, to),
                            _ => continue,
                        };
                        let thick = road.wall_share(end, side, WALL_THICKNESS);
                        if thick < 1.0 {
                            assert_eq!(thick, 0.0, "{} road {number} at {end}", circuit.name);
                            found.push(at(index).lerp(at(index + 1), share));
                        }
                    }
                }
                found
            };
            let laps = closing(0);
            for fork in track.forks() {
                let place = format!("{} road {}", circuit.name, fork.road);
                let noses = closing(fork.road);
                assert_eq!(noses.len(), 2, "{place}: {noses:?}");
                for nose in noses {
                    let gap = laps
                        .iter()
                        .map(|at| at.distance(nose))
                        .fold(f32::MAX, f32::min);
                    assert!(gap < 0.4, "{place}: its walls end {gap} m from the lap's");
                }
                let road = Road {
                    track: &track,
                    number: fork.road,
                };
                let half = road.line().half_width();
                let asphalt = ribbon(road, -half, half, 0.0, 1.0, |_| Some(Color::WHITE));
                let points = asphalt
                    .attribute(Mesh::ATTRIBUTE_POSITION)
                    .and_then(|p| p.as_float3())
                    .unwrap();
                let mut seam = false;
                for &[x, y, z] in points {
                    let clear = track.clear_of_other_roads(
                        fork.road,
                        Vec2::new(x, z),
                        y,
                        |other| other == 0,
                        |lap, near| lap.half_width_at(near.index),
                    );
                    assert!(clear > -0.2, "{place}: {clear} m on the lap at {x}, {z}");
                    seam |= clear < 0.0;
                }
                assert!(seam, "{place} touches the lap");
            }
        }
    }

    #[test]
    fn where_two_roads_meet_their_walls_close_and_their_asphalt_is_one() {
        where_two_roads_meet_their_walls_close_and_their_asphalt_is_one_on(&crate::testing::DEMO);
    }

    pub fn no_railing_stands_across_another_road_on(
        circuits: &'static crate::circuits::Circuits,
        name: &str,
    ) {
        // The named circuit, where the lap splits and crosses itself and
        // the wall opens into a fence for the props by the road.
        let circuit = circuits
            .iter()
            .find(|circuit| circuit.name == name)
            .unwrap_or_else(|| panic!("{name} is a circuit"));
        let track = Track::new(&circuit.layout);
        let lap = track.lap_length();
        let road = Road {
            track: &track,
            number: 0,
        };
        let line = road.line();
        let style = |index: usize, side: Side| {
            wall_style(&circuit.scenery, lap, line.lap_along_at(index), side)
        };
        let mesh = railing(road, SHRINE_VERMILION, |index, side| {
            style(index, side) == Some(WallStyle::ShrineFence)
        })
        .expect("the fence is somewhere");
        let positions = mesh
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .and_then(|p| p.as_float3())
            .unwrap();
        for &[x, _, z] in positions {
            let point = Vec2::new(x, z);
            assert!(
                !road.between_other_walls(point, road.line().nearest_index(point)),
                "a railing at {point:?} stands on another road"
            );
        }
    }

    pub fn wooden_bridges_have_their_fence_instead_of_walls_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        for circuit in circuits.iter() {
            let scenery = &circuit.scenery;
            let lap = Track::new(&circuit.layout).lap_length();
            for bridge in scenery.bridges {
                let span = bridge.span;
                let middle = span.from + span.length(lap) / 2.0;
                let wall = wall_style(scenery, lap, middle, Side::Left);
                match bridge.style {
                    BridgeStyle::RedArches | BridgeStyle::Truss | BridgeStyle::Viaduct => {
                        assert_eq!(wall, Some(WallStyle::Concrete))
                    }
                    // Of concrete, or a railing where one is asked for.
                    BridgeStyle::Deck => {
                        let railing = scenery.walls.iter().any(|run| {
                            run.side == Side::Left
                                && run.style == WallStyle::Railing
                                && run.span.contains(middle, lap)
                        });
                        let style = match railing {
                            true => WallStyle::Railing,
                            false => WallStyle::Concrete,
                        };
                        assert_eq!(wall, Some(style), "{}", circuit.name);
                    }
                    BridgeStyle::Skyway | BridgeStyle::Basalt | BridgeStyle::Staging => {
                        // Of marble, where the lap's walls are of it.
                        let marble = (scenery.walls.iter())
                            .any(|run| run.side == Side::Left && run.style == WallStyle::Marble);
                        let style = match marble {
                            true => WallStyle::Marble,
                            false => WallStyle::Barrier,
                        };
                        assert_eq!(wall, Some(style), "{}", circuit.name);
                    }
                    // Laid over part of another bridge, which goes on with
                    // its walls: only the ground under it is left alone.
                    BridgeStyle::Aloft
                        if scenery.bridges.iter().any(|other| {
                            other.style != BridgeStyle::Aloft && other.span.contains(middle, lap)
                        }) =>
                    {
                        assert!(wall.is_some(), "{}", circuit.name)
                    }
                    BridgeStyle::Tube
                    | BridgeStyle::Water
                    | BridgeStyle::Rampart
                    | BridgeStyle::Aloft => {
                        assert_eq!(wall, None)
                    }
                    // A dam's crest: a low parapet over the lake, a barrier
                    // over the drop on the other side.
                    BridgeStyle::Dam => {
                        let dam = scenery
                            .dams
                            .iter()
                            .find(|dam| dam.crest == span)
                            .expect("a dam's crest is a dam's");
                        for side in [Side::Left, Side::Right] {
                            assert_eq!(
                                wall_style(scenery, lap, middle, side),
                                Some(if side == dam.lake_side {
                                    WallStyle::Parapet
                                } else {
                                    WallStyle::Concrete
                                }),
                                "{}",
                                circuit.name
                            );
                        }
                    }
                    BridgeStyle::Wooden | BridgeStyle::OldWooden => {
                        assert_eq!(wall, None, "{}", circuit.name)
                    }
                    // A toy track's own borders.
                    BridgeStyle::SlotTrack => assert_eq!(wall, Some(WallStyle::SlotBorder)),
                    BridgeStyle::OrangeTrack => assert_eq!(wall, Some(WallStyle::OrangeEdge)),
                    BridgeStyle::Slide => assert_eq!(wall, Some(WallStyle::ChuteSide)),
                }
                // Off the bridge, the walls are back (unless another bridge
                // follows it, with what that one has).
                let past = span.to + 20.0;
                let off = wall_style(scenery, lap, past, Side::Left);
                let another = scenery
                    .bridges
                    .iter()
                    .any(|next| next.span.contains(past, lap));
                assert!(off.is_some() || another, "{}", circuit.name);
            }
        }
    }

    #[test]
    fn wooden_bridges_have_their_fence_instead_of_walls() {
        wooden_bridges_have_their_fence_instead_of_walls_on(&crate::testing::DEMO);
    }

    #[test]
    fn a_road_of_plates_changes_its_design_stretch_after_stretch() {
        // The same all along a stretch, another on the next, and every
        // design somewhere in a lap of a few kilometres.
        assert_eq!(plate_design(0.0), plate_design(DESIGN_LENGTH - 1.0));
        assert_ne!(plate_design(0.0), plate_design(DESIGN_LENGTH + 1.0));
        for k in 1..40 {
            let (before, after) = (
                plate_design(k as f32 * DESIGN_LENGTH - 1.0),
                plate_design(k as f32 * DESIGN_LENGTH + 1.0),
            );
            assert_ne!(before, after, "at {k}");
        }
        for design in [
            PlateDesign::Panels,
            PlateDesign::Hazard,
            PlateDesign::Neon,
            PlateDesign::Pale,
            PlateDesign::Lanes,
        ] {
            assert!((0..16).any(|k| plate_design(k as f32 * DESIGN_LENGTH) == design));
        }
        // The bars of light are where the nitro fills, never a design.
        assert!((0..64).all(|k| plate_design(k as f32 * 37.0) != PlateDesign::Bars));
    }

    #[test]
    fn a_tube_s_glass_goes_all_round_it_from_the_plates_to_the_seam() {
        use crate::track::Tube;
        let (rolled_across, up, round) = Track::rolled(1.0 / 7.5, 7.5 * std::f32::consts::PI);
        // Half way round a tube 7.5 m round inside: at its top, over its
        // middle, upside down.
        assert!(rolled_across.abs() < 1e-3 && (up - 15.0).abs() < 1e-3);
        assert!((round - std::f32::consts::PI).abs() < 1e-5);
        // Where the road is not curled, as it lies.
        assert_eq!(Track::rolled(0.0, 4.0), (4.0, 0.0, 0.0));
        let _ = Tube {
            from: 0.0,
            to: 1.0,
            radius: 7.5,
        };
    }

    #[test]
    fn a_speed_pad_lies_on_the_road_where_it_is_with_its_chevrons_on_it() {
        use crate::track::{Layout, PAD_LENGTH, PAD_WIDTH, SpeedPad};
        let demo = &crate::testing::DEMO[0].layout;
        let pad = SpeedPad {
            along: 100.0,
            lateral: 3.0,
        };
        let layout = Layout {
            control_points: demo.control_points,
            elevation: demo.elevation,
            banking: demo.banking,
            branches: &[],
            narrows: &[],
            recharges: &[],
            jumps: &[],
            mud: &[],
            pads: Vec::leak(vec![pad]),
            tubes: &[],
            wall: demo.wall,
        };
        let track = Track::new(&layout);
        let (plates, chevrons) = pad_meshes(&track);
        for (mesh, least) in [(&plates, 4), (&chevrons, 4 * 2 * PAD_CHEVRONS)] {
            let positions = mesh
                .attribute(Mesh::ATTRIBUTE_POSITION)
                .and_then(|positions| positions.as_float3())
                .expect("it has points");
            assert!(positions.len() >= least, "{}", positions.len());
            for &p in positions {
                let point = Vec2::new(p[0], p[2]);
                let nearest = track.nearest_at(point, p[1]);
                let along = track.along(&nearest);
                // On the pad's stretch and lane, just over the road.
                assert!(
                    (pad.along - 0.1..=pad.along + PAD_LENGTH + 0.1).contains(&along),
                    "{along}"
                );
                assert!((nearest.lateral - pad.lateral).abs() <= PAD_WIDTH / 2.0 + 0.05);
                let over = p[1] - (track.height_beside(&nearest) + SURFACE_Y);
                assert!((0.0..0.1).contains(&over), "{over}");
            }
        }
    }
}
