//! Terreno alrededor del circuito: junto a la
//! carretera sigue su altura y su peralte; más allá hay colinas de hierba,
//! peñascos que caen a pico sobre los muros, playas y el mar al oeste y al
//! sur, y montañas tierra adentro, al noreste.
//!
//! Se calcula una vez al arrancar sobre una rejilla: fina cerca del circuito
//! y cada vez más gruesa hacia el horizonte.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use bevy::{
    asset::RenderAssetUsages, camera::visibility::RenderLayers, mesh::Indices, prelude::*,
    render::render_resource::PrimitiveTopology,
};

use super::cavern::excavation_width;
use super::dam::{DamGround, LakeGround};
use super::dunes::{barren, sand_color};
use super::flowers::{FlowerMap, phlox_color};
use super::peak::Peak;
use super::realm::Realm;
use super::road::rampart;
use super::roofs::{Over, Roofed, roofed};
use super::scenery::{
    Bridge, BridgeStyle, Coast, Desert, FlowerKind, Greens, Pit, RockTint, Scenery, Side, SnowLine,
    Snowfield, Soil, Turf, Water, over_some, span,
};
use super::sky::MEDITERRANEAN_SUN;
use super::structures::{TUNNEL_SHELL, Tunnels};
use super::textures::WorldTextures;
use super::waters::{NO_WATER, Waters};
use crate::geometry::{fbm, smoothstep, value_noise};
use crate::track::{
    BASE_ELEVATION, CURB_WIDTH, Nearest, SURFACE_Y, Track, WALL_DISTANCE, closed_curve,
};

pub const SEA_LEVEL: f32 = -1.0;
/// Hasta esta distancia de la línea central, el terreno es la prolongación de
/// la carretera (incluido el arcén hasta los muros).
const FLAT: f32 = WALL_DISTANCE + 1.5;
/// How much further the ground lies level with a city's street (m, see
/// [`Scenery::paved`]) than with another road, cut into a hill: under the
/// buildings beside it.
const STREET_SHELF: f32 = 19.0;
/// How far from a road's middle the ground shaped by hand (see
/// [`super::sculpt`]) is shaped all the way (m): from just past its walls,
/// eased in, so that the road keeps its own ground beside it.
pub const SCULPT_REACH: (f32, f32) = (FLAT, FLAT + 8.0);

/// How much of the ground's shaping by hand there is `distance` m from the
/// nearest road's middle.
pub fn sculpt_reach(distance: f32) -> f32 {
    smoothstep(SCULPT_REACH.0, SCULPT_REACH.1, distance)
}

/// How far from a bridge the ground keeps under its deck (m), and from
/// where it is the ground as anywhere else.
const BRIDGE_REACH: (f32, f32) = (FLAT + 12.0, FLAT + 22.0);
/// Lo que queda el terreno por debajo de la carretera, para que no asome.
const UNDER_ROAD: f32 = 0.03;
/// How far under the lap the ground lies at least where something else
/// carries it (m).
const UNDER_ALOFT: f32 = 0.3;
const FINE_SPACING: f32 = 3.5;
/// Margen alrededor del circuito con rejilla fina.
pub const FINE_MARGIN: f32 = 260.0;
/// Hasta dónde llega el terreno desde el centro del circuito.
const EXTENT: f32 = 3500.0;
/// Cuánto crece cada celda respecto a la anterior fuera de la zona fina,
/// and how big it grows at most (m): the mountains over the sea keep their
/// shape, a peak its point.
const COARSE_GROWTH: f32 = 1.15;
const COARSEST: f32 = 70.0;
/// Tamaño (m) que cubre cada repetición de las texturas.
pub const GRASS_TILE: f32 = 11.0;
const SAND_TILE: f32 = 8.5;
const ROCK_TILE: f32 = 20.0;
/// Size (m) of each repetition of the checkerboard earth: two by two squares.
const SOIL_TILE: f32 = 7.0;
/// Size (m) of each repetition of a room's floorboards indoors (see
/// [`Soil::Floor`]).
const FLOOR_TILE: f32 = 12.8;
/// Las caras más inclinadas que esto son roca.
pub const CLIFF_NORMAL_Y: f32 = 0.8;
/// Por debajo de esta altura, cerca del mar, hay arena.
const BEACH_HEIGHT: f32 = SEA_LEVEL + 1.6;
/// How far under the water the grass of a bank goes (m, see [`Turf::banks`]).
const BANK_UNDER: f32 = 0.4;
/// How high the green of a desert's river begins, lower than elsewhere (m).
const GREEN_BANK: f32 = SEA_LEVEL + 0.6;
/// Above this height (m), on the tallest mountains, there is snow, its line
/// reaching up and down this much along the ravines; but not on faces
/// steeper than this (the normal's height), which stay bare.
const SNOW_LINE: f32 = 560.0;
const SNOW_REACH: f32 = 110.0;
const SNOW_NORMAL_Y: f32 = 0.55;
/// Above this height (m), below the snow, no tree grows: the tallest
/// mountains are bare rock, volcanic scree, reaching up and down this much.
const TREE_LINE: f32 = 400.0;
const TREE_LINE_REACH: f32 = 50.0;
/// Up the hills, the grass gives way to forest from this height (m), and is
/// all forest from this one (see [`grass_tint`]); far from the roads, over
/// this many metres past the fine part of the grid, the land is all forest.
const FOREST_FROM: f32 = 70.0;
const FOREST_FULL: f32 = 170.0;
const WILD_REACH: f32 = 220.0;
/// Where a road passes over a tunnel, the ground stays down at the tunnel
/// this far from its centre line (m): short of the edge of its rock, so the
/// slope up to the road above is under it too.
const BURIED: f32 = TUNNEL_SHELL - 2.0 * FINE_SPACING;
/// How far past the flat ground beside a road on a mountain it climbs the
/// ground reaches the mountainside (m).
const SLOPE_REACH: f32 = 30.0;
/// Between how far from a rampart's battlements (m) the ridge it stands on
/// falls away to the country round it.
const RIDGE: (f32, f32) = (3.0, 120.0);
/// Along this much of each end of a dam's crest, the ground under the road
/// goes from the road's own to the gorge's and the lake's, which the dam
/// covers.
const CREST_FADE: f32 = 10.0;
/// How far across each face of an open pit runs per metre up (m): steep.
const PIT_FACE: f32 = 0.6;
/// How far above the water the foot of an open pit is (m).
const PIT_FOOT: f32 = 0.4;
/// How far apart the points of a shore drawn as an outline are (m).
const SHORE_SPACING: f32 = 4.0;
/// How far above the road the earth must stand to stop a bike (m), and the
/// steps in which [`Terrain::track_edges`] looks for it (m).
const EARTH_RISE: f32 = 0.3;
const EDGE_STEP: f32 = 0.1;

/// Tipo de suelo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    Grass,
    Rock,
    Sand,
    /// On the tallest mountains, over the snow line.
    Snow,
}

/// La altura del terreno muestreada en una rejilla rectangular (no uniforme).
#[derive(Resource)]
pub struct Terrain {
    xs: Vec<f32>,
    zs: Vec<f32>,
    /// Alturas por filas: `heights[z * xs.len() + x]`.
    heights: Vec<f32>,
    /// What the ground's look turns on at each point, by rows as `heights`
    /// (see [`look`]).
    sites: Vec<Site>,
    /// What the steep faces are made of.
    soil: Soil,
    /// Its lakes and rivers, and its sea's shores, if they are shapes.
    waters: Option<Waters>,
    /// Where the grass is in flower, if anywhere.
    flowers: Option<Arc<FlowerMap>>,
    /// Where the ground stays grass however steep it is.
    turf: &'static [Turf],
    /// Where the land is dry (see [`dry`]).
    deserts: &'static [Desert],
    /// Where snow lies in patches (see [`snowed`]).
    snowfields: &'static [Snowfield],
    /// And the height it lies from everywhere, if the circuit has its own.
    snow: Option<SnowLine>,
    /// How high the sea's surface is over a circuit under it (m).
    surface: Option<f32>,
    /// Where the granite is of another colour.
    rock_tints: &'static [RockTint],
    /// The corners of the fine part of the grid, round the roads: past it
    /// the land is wild (see [`grass_tint`]).
    fine: (Vec2, Vec2),
    /// How much of each point of the grid is mountain across the sea (0 to
    /// 1, by rows as `heights`): wild land, under forest.
    mountain: Vec<f32>,
    /// On the mountains across the sea, how far each point of the grid lies
    /// down a gully (up to 1) or up on a ridge (down to -1), by rows as
    /// `heights` (0 elsewhere): the snow lies on down the gullies, the
    /// forest climbs them, and they are in shade where the ridges catch the
    /// light (see [`weathered`]).
    hollow: Vec<f32>,
    /// How much the ground faces up at each point of the grid (the upward
    /// part of its normal, from the points round it), by rows as `heights`.
    up: Vec<f32>,
    /// How the grass is coloured, and how light (see `Scenery::greens` and
    /// `Scenery::grass_shade`).
    greens: Greens,
    grass_shade: f32,
    /// The dams' lakes and the tarns, whose water stands over the sea's (see
    /// [`Terrain::water_level`]).
    lakes: Vec<LakeGround>,
    /// The ground as shaped and painted by hand (see [`super::sculpt`]).
    sculpt: Option<&'static super::sculpt::Sculpt>,
    /// The ground's blocks, where it is drawn as voxels (see
    /// [`super::scenery::Look::Voxel`] and [`VoxelGrid`]).
    voxel: Option<VoxelGrid>,
    /// The ground over each of the circuit's tunnels, in order, where the
    /// land goes on over it (see [`super::roofs`]): a piece of the grid of
    /// its own.
    roofs: Vec<Option<Terrain>>,
    /// If it is one of those, which part of it is drawn.
    over: Option<Over>,
    /// The normals of the points of the grid beside those, as the land goes
    /// on over them, not down to the road.
    banks: Vec<(usize, Vec3)>,
    /// The mountains drawn with meshes of their own (see [`super::peak`]).
    peaks: Vec<Peak>,
}

/// How many of a tile's blocks there are along each of its sides, at its
/// smallest blocks (see [`VoxelGrid`]).
const TILE_BLOCKS: f32 = 8.0;
/// How far from the nearest road's middle (m) the blocks are the smallest,
/// twice, and four times as big; past the last, eight times.
const VOXEL_RINGS: [f32; 3] = [35.0, 90.0, 250.0];

/// The ground drawn as voxels (see [`super::scenery::Look::Voxel`]): over
/// the fine part of the grid, in square tiles [`TILE_BLOCKS`] of the
/// smallest blocks on a side, each tile of blocks of one size, the smallest
/// near the roads and twice, four and eight times as big further off (see
/// [`VOXEL_RINGS`]); past it, the ground smooth.
#[derive(Clone, Debug)]
pub struct VoxelGrid {
    /// The corner of its first tile (x, z), and how many tiles across and
    /// down.
    origin: Vec2,
    across: usize,
    down: usize,
    /// A tile's side (m).
    tile: f32,
    /// The smallest blocks' side (m).
    size: f32,
    /// How big each tile's blocks are (m), by rows.
    blocks: Vec<f32>,
    /// How many shades each of red, green and blue the colours are cut to.
    shades: Option<u32>,
    /// The average colours of the textures of each kind of ground (linear):
    /// the blocks, drawn in their colours alone, are painted them, under the
    /// ground's tints, as the textures would be (see
    /// [`Terrain::paint_blocks`]); white until they are given.
    paints: [Vec3; 4],
    /// Near the roads, which band of the arcade road's (see
    /// [`super::road::ARCADE_BAND`]) each cell `size` metres on a side of the
    /// grid is beside, by rows: the grass there is banded in step with the
    /// road's (0 or 1; [`NO_BAND`] further off).
    bands: Vec<u8>,
    /// The flat verges beside the roads, out from their curbs.
    verges: Vec<Verge>,
}

/// A piece of the verge beside a road drawn as voxels: the road's surface
/// carried on flat past its curbs as far as the ground is the road's own
/// ([`FLAT`]), in the bands of two greens of the grass beside it, in step
/// with the road's and its curbs', with no step in it where the road climbs
/// (blocks there would rise beside it in stairs); a strip a road's segment
/// long and [`VERGE_STRIP`] across.
#[derive(Clone, Debug)]
struct Verge {
    /// Its corners: two on its side towards the road, along it, then the
    /// two across from them.
    corners: [Vec3; 4],
    /// The point of the road's middle it is beside, whose grass it is the
    /// colour of: all across the verge, one colour in each band.
    beside: Vec3,
    /// Which band of the road's it is in (see [`super::road::arcade_band`]).
    band: u8,
    /// On the strip furthest out, which way its outer edge faces, where the
    /// verge drops sheer down to the blocks.
    edge: Option<Vec3>,
}

/// How wide each strip of a verge is, at most (m).
const VERGE_STRIP: f32 = 1.0;
/// How far below the road's surface (over the ground) a verge lies, under
/// its curbs (m).
const VERGE_UNDER: f32 = 0.01;
/// How far down a verge's outer edge drops (m): to the blocks beside it,
/// which lie at most a block or two lower where the ground falls away.
const VERGE_DROP: f32 = 3.0;

/// How far from a road's middle (m) the grass beside it is banded in step
/// with the arcade road's (see [`VoxelGrid::bands`]).
const BANDED_REACH: f32 = 30.0;
/// A cell of the grid no road's bands reach.
const NO_BAND: u8 = u8::MAX;

impl VoxelGrid {
    /// The blocks over `fine` (its corners) round `track`'s roads.
    pub fn new(
        track: &Track,
        scenery: &Scenery,
        fine: (Vec2, Vec2),
        size: f32,
        shades: Option<u32>,
    ) -> Self {
        let tile = TILE_BLOCKS * size;
        let origin = (fine.0 / tile).floor() * tile;
        let end = (fine.1 / tile).ceil() * tile;
        let across = ((end.x - origin.x) / tile).round() as usize;
        let down = ((end.y - origin.y) / tile).round() as usize;
        // The roads' middles, a point every few metres, in cells of a coarse
        // grid to find the nearest quickly.
        let cell = VOXEL_RINGS[2];
        let mut cells: std::collections::HashMap<(i32, i32), Vec<Vec2>> = Default::default();
        let roads = std::iter::once(track).chain(track.side_roads());
        for road in roads {
            for &point in road.centerline().iter().step_by(3) {
                let key = (
                    (point.x / cell).floor() as i32,
                    (point.y / cell).floor() as i32,
                );
                cells.entry(key).or_default().push(point);
            }
        }
        let nearest = |at: Vec2| {
            let key = ((at.x / cell).floor() as i32, (at.y / cell).floor() as i32);
            let mut best = f32::INFINITY;
            for dx in -1..=1 {
                for dz in -1..=1 {
                    if let Some(points) = cells.get(&(key.0 + dx, key.1 + dz)) {
                        for point in points {
                            best = best.min(point.distance(at));
                        }
                    }
                }
            }
            best
        };
        let blocks = (0..down)
            .flat_map(|j| (0..across).map(move |i| (i, j)))
            .map(|(i, j)| {
                let middle = origin + (Vec2::new(i as f32, j as f32) + 0.5) * tile;
                // The tile's nearest corner to the road, or its middle.
                let distance = (nearest(middle) - tile * std::f32::consts::FRAC_1_SQRT_2).max(0.0);
                let ring = VOXEL_RINGS.iter().filter(|&&ring| distance >= ring).count();
                size * (1 << ring) as f32
            })
            .collect();
        // The bands beside each road: across it, every half a cell, from
        // each point of its middle, the nearest road's band winning.
        let (cells_across, cells_down) =
            (across * TILE_BLOCKS as usize, down * TILE_BLOCKS as usize);
        let mut bands = vec![NO_BAND; cells_across * cells_down];
        let mut nearest = vec![f32::INFINITY; cells_across * cells_down];
        for road in std::iter::once(track).chain(track.side_roads()) {
            let step = road.step_length();
            for index in 0..road.sample_count() {
                let band = super::road::arcade_band(index as f32 * step) as u8;
                let mut lateral = -BANDED_REACH;
                while lateral <= BANDED_REACH {
                    let cell = ((road.offset_point(index, lateral) - origin) / size).floor();
                    if cell.x >= 0.0
                        && cell.y >= 0.0
                        && (cell.x as usize) < cells_across
                        && (cell.y as usize) < cells_down
                    {
                        let at = cell.y as usize * cells_across + cell.x as usize;
                        if lateral.abs() < nearest[at] {
                            nearest[at] = lateral.abs();
                            bands[at] = band;
                        }
                    }
                    lateral += size / 2.0;
                }
            }
        }
        Self {
            origin,
            across,
            down,
            tile,
            size,
            blocks,
            shades,
            paints: [Vec3::ONE; 4],
            bands,
            verges: verges(track, scenery),
        }
    }

    /// `color` times `light`, its red, green and blue cut to the grid's
    /// shades (in sRGB).
    fn cut(&self, color: [f32; 4], light: f32) -> [f32; 4] {
        let [r, g, b, a] = color;
        let rgb = Vec3::new(r, g, b) * light;
        let rgb = match self.shades {
            Some(shades) => {
                let steps = (shades - 1) as f32;
                let srgb = rgb.clamp(Vec3::ZERO, Vec3::ONE).powf(1.0 / 2.2);
                ((srgb * steps).round() / steps).powf(2.2)
            }
            None => rgb,
        };
        [rgb.x, rgb.y, rgb.z, a]
    }

    /// Which band of the arcade road's the ground at `point` is beside, if
    /// it is near a road (see [`Self::bands`]).
    pub fn band_at(&self, point: Vec2) -> Option<u8> {
        if !self.contains(point) {
            return None;
        }
        let cells_across = self.across * TILE_BLOCKS as usize;
        let cell = ((point - self.origin) / self.size).floor();
        let band = self.bands[cell.y as usize * cells_across + cell.x as usize];
        (band != NO_BAND).then_some(band)
    }

    /// Whether `point` is over the blocks.
    pub fn contains(&self, point: Vec2) -> bool {
        let local = (point - self.origin) / self.tile;
        local.x >= 0.0
            && local.y >= 0.0
            && local.x < self.across as f32
            && local.y < self.down as f32
    }

    /// How big the blocks are at `point` (m): past the grid, the biggest.
    pub fn block_at(&self, point: Vec2) -> f32 {
        if !self.contains(point) {
            return self.size * 8.0;
        }
        let local = ((point - self.origin) / self.tile).floor();
        self.blocks[local.y as usize * self.across + local.x as usize]
    }

    /// How many tiles along each side a square of the blocks has (see
    /// [`Plain`]).
    fn chunk_tiles(&self) -> usize {
        ((CHUNK / self.tile).round() as usize).max(1)
    }

    /// The squares of the blocks (see [`Plain`]), by rows: the columns and
    /// the rows of tiles of each.
    fn chunks(&self) -> Vec<(std::ops::Range<usize>, std::ops::Range<usize>)> {
        let side = self.chunk_tiles();
        let span = |count: usize, first: usize| first..(first + side).min(count);
        (0..self.down)
            .step_by(side)
            .flat_map(|row| {
                (0..self.across)
                    .step_by(side)
                    .map(move |column| (span(self.across, column), span(self.down, row)))
            })
            .collect()
    }

    /// Which square of the blocks `point` is in (see [`Self::chunks`]),
    /// the nearest if it is off the grid.
    fn chunk_at(&self, point: Vec2) -> usize {
        let side = self.chunk_tiles();
        let (across, down) = (self.across.div_ceil(side), self.down.div_ceil(side));
        let local = ((point - self.origin) / (self.tile * side as f32)).floor();
        let column = (local.x.max(0.0) as usize).min(across.saturating_sub(1));
        let row = (local.y.max(0.0) as usize).min(down.saturating_sub(1));
        row * across + column
    }
}

/// A piece of the ground in the world: one of its meshes (see
/// [`Terrain::meshes`]), over the whole circuit, or, for the blocks drawn
/// as voxels, over a square of it. The benchmark takes it out of the sun's
/// shadows for a turn, to see what drawing it into every cascade costs (see
/// [`crate::bench`]).
#[derive(Component)]
pub struct GroundPiece;

/// A mesh of the ground and what it is drawn as: a kind of ground and, on
/// grass in a field of flowers, the flowers (see [`Terrain::meshes`]).
pub struct GroundMesh {
    pub ground: Ground,
    pub flowers: Option<FlowerKind>,
    pub mesh: Mesh,
    /// The layers it is drawn on, on a circuit split between the Earth and
    /// the Moon (see [`super::realm`]); otherwise the default one.
    pub layers: Option<RenderLayers>,
    /// What of the ground drawn as voxels it is, drawn in its colours
    /// alone, with no texture (and with no texture coordinates); `None` for
    /// the ground drawn with its textures.
    pub plain: Option<Plain>,
}

/// What of the ground drawn as voxels a plain [`GroundMesh`] is: each a
/// square [`CHUNK`] metres or so on a side, so that the cameras and the
/// sun's shadow cascades draw only the squares they reach, not the whole
/// circuit's blocks (millions of corners) in every pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plain {
    /// The blocks.
    Blocks,
    /// The flat verges beside the roads (see [`Verge`]).
    Verges,
    /// A mountain drawn with a mesh of its own (see [`super::peak`]).
    Peak,
}

/// About how long a side of each square of the blocks is (m): see
/// [`Plain`]; a whole number of the grid's tiles.
const CHUNK: f32 = 128.0;

impl Terrain {
    /// The terrain of a circuit, worked out on every core.
    #[cfg(any(test, feature = "testing"))]
    pub fn new(track: &Track, scenery: &Scenery) -> Self {
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        Self::on_threads(track, scenery, cores)
    }

    /// The terrain of a circuit, worked out on at most `threads` threads:
    /// fine and shaped by its roads round the whole of it ([`FINE_MARGIN`]
    /// round its box), in cells growing coarser away from it.
    pub fn on_threads(track: &Track, scenery: &Scenery, threads: usize) -> Self {
        let (min, max) = track.bounds();
        let center = (min + max) / 2.0;
        let fine = (min - FINE_MARGIN, max + FINE_MARGIN);
        let xs = axis(fine.0.x, fine.1.x, center.x);
        let zs = axis(fine.0.y, fine.1.y, center.y);
        let shaper = Shaper::new(track, scenery);
        let tunnels = Tunnels::new(track, scenery);

        let points: Vec<Vec2> = zs
            .iter()
            .flat_map(|&z| xs.iter().map(move |&x| Vec2::new(x, z)))
            .collect();
        let heights_of = |part: &[Vec2]| {
            part.iter()
                .map(|&point| {
                    let inside = point.cmpge(fine.0).all() && point.cmple(fine.1).all();
                    if !inside {
                        return shaper.height_at(point, None);
                    }
                    // Under the road that passes over a tunnel, the ground
                    // stays down at the tunnel, under its rock (indoors, what
                    // passes over stands on its own, and the floor is flat).
                    if scenery.soil != Soil::Floor
                        && let Some(tunnel) = tunnels.beneath(track, point, BURIED)
                    {
                        return track.height_beside(&tunnel) - UNDER_ROAD;
                    }
                    let height = shaper.height_at(point, Some(&shaper.nearest(point)));
                    height.min(shaper.highest_under_what_carries_the_lap(point))
                })
                .collect::<Vec<_>>()
        };
        // Lo más caro es buscar la carretera más cercana a cada punto: se
        // reparte entre los núcleos del procesador.
        let heights = on_cores(&points, threads, heights_of);
        let fields = scenery.flowers;
        let flowers = (!fields.is_empty()).then(|| Arc::new(FlowerMap::new(track, fields)));
        let roofs = roofed(track, scenery, (&xs, &zs, &heights));
        // And what the ground looks like at each point, but for the way it
        // faces: the flowers in it are worked out with the roads near too.
        let grid: Vec<Vec3> = points
            .iter()
            .zip(&heights)
            .map(|(point, &height)| Vec3::new(point.x, height, point.y))
            .collect();
        let mountain: Vec<f32> = points
            .iter()
            .map(|&point| smoothstep(2.0, 40.0, scenery.mountains.height(point)))
            .collect();
        let hollow = hollows(&xs, &zs, &heights, &mountain);
        let mut up = ups(&xs, &zs, &heights);
        // Beside the ground over a tunnel, as that goes on from it.
        let banks: Vec<(usize, Vec3)> = (roofs.iter().flatten())
            .flat_map(|roof| roof.banks.iter().copied())
            .collect();
        for &(index, normal) in &banks {
            up[index] = normal.y;
        }
        let grid: Vec<(Vec3, f32, f32, f32)> = grid
            .into_iter()
            .zip(hollow.iter().zip(&mountain).zip(&up))
            .map(|(p, ((&hollow, &mountain), &up))| (p, hollow, mountain, up))
            .collect();
        let soil = scenery.soil;
        let waters = match &scenery.coast {
            Coast::Sea(waters) | Coast::Inland(waters) | Coast::OutlineWithLakes(_, waters) => {
                Some(*waters)
            }
            _ => None,
        };
        let turf = scenery.turf;
        let deserts = scenery.deserts;
        let (snow, snowfields) = (scenery.snow, scenery.snowfields);
        let surface = scenery.sunken.map(|sunken| sunken.surface);
        let sculpt = scenery.sculpt;
        let painted =
            |p: Vec3| sculpt.and_then(|sculpt| sculpt.paint_at(Vec2::new(p.x, p.z)).ground());
        let sites = on_cores(&grid, threads, |part: &[(Vec3, f32, f32, f32)]| {
            part.iter()
                .map(|&(p, hollow, mountain, up)| {
                    site(
                        p,
                        soil,
                        flowers.as_ref().and_then(|map| map.at(Vec2::new(p.x, p.z))),
                        turf,
                        hollow,
                        mountain,
                        up,
                        painted(p)
                            .or_else(|| laid(soil, waters, p, mountain, up))
                            .or_else(|| dry(deserts, p, up))
                            .or_else(|| snowed(snowfields, p, up))
                            .or_else(|| snowed_over(snow, p, mountain, up)),
                    )
                })
                .collect::<Vec<_>>()
        });
        let peaks = (scenery.mountains.0.iter())
            .filter_map(|mountain| mountain.carved())
            .map(|(middle, radius, height)| {
                Peak::new(middle, radius, height, center, threads, |point| {
                    shaper.height_at(point, None)
                })
            })
            .collect();
        let mut terrain = Self {
            xs,
            zs,
            heights,
            sites,
            soil,
            waters,
            flowers,
            turf,
            deserts,
            snowfields,
            snow,
            surface,
            rock_tints: scenery.rock_tints,
            fine,
            mountain,
            hollow,
            up,
            greens: scenery.greens,
            grass_shade: scenery.grass_shade,
            lakes: (shaper.dams.into_iter().map(|dam| dam.lake))
                .chain(shaper.tarns)
                .collect(),
            sculpt: scenery.sculpt,
            voxel: scenery.look.voxel_size().map(|size| {
                VoxelGrid::new(track, scenery, fine, size, scenery.look.voxel_shades())
            }),
            roofs: Vec::new(),
            over: None,
            banks,
            peaks,
        };
        terrain.roofs = (roofs.into_iter())
            .map(|roof| roof.map(|roof| terrain.roof(roof)))
            .collect();
        terrain
    }

    /// The ground over a tunnel, `roof`, as a piece of this one's grid.
    fn roof(&self, roof: Roofed) -> Terrain {
        let width = self.xs.len();
        let (columns, rows) = (roof.columns, roof.rows);
        let part = |values: &[f32]| -> Vec<f32> {
            (rows.clone())
                .flat_map(|j| columns.clone().map(move |i| values[j * width + i]))
                .collect()
        };
        let (xs, zs) = (
            self.xs[columns.clone()].to_vec(),
            self.zs[rows.clone()].to_vec(),
        );
        let points: Vec<Vec3> = zs
            .iter()
            .flat_map(|&z| xs.iter().map(move |&x| Vec2::new(x, z)))
            .zip(&roof.heights)
            .map(|(point, &height)| Vec3::new(point.x, height, point.y))
            .collect();
        let mut ground = Terrain {
            up: ups(&xs, &zs, &roof.heights),
            mountain: part(&self.mountain),
            hollow: part(&self.hollow),
            xs,
            zs,
            heights: roof.heights,
            sites: Vec::new(),
            flowers: self.flowers.clone(),
            lakes: Vec::new(),
            voxel: None,
            roofs: Vec::new(),
            over: Some(roof.over),
            banks: Vec::new(),
            peaks: Vec::new(),
            ..*self
        };
        ground.sites = points.into_iter().map(|p| ground.site(p)).collect();
        ground
    }

    /// The ground over the circuit's tunnel `tunnel` (counted from 0), if the
    /// land goes on over it.
    pub fn roof_over(&self, tunnel: usize) -> Option<&Terrain> {
        self.roofs.get(tunnel)?.as_ref()
    }

    /// The height of the ground as drawn at a point: of the triangle of its
    /// meshes it is in.
    pub fn height_drawn(&self, point: Vec2) -> f32 {
        let ([a, b, c], _) = self.triangle_at(point);
        let normal = (b - a).cross(c - a);
        a.y - ((point.x - a.x) * normal.x + (point.y - a.z) * normal.z) / normal.y
    }

    /// How many points its grid has.
    #[cfg(any(test, feature = "testing"))]
    pub fn grid_points(&self) -> usize {
        self.xs.len() * self.zs.len()
    }

    /// The height of the water at `point` or by it: a dam's lake's level in
    /// it and on the rim round it, the sea's elsewhere. What is planted
    /// stands clear over it, not in a lake's water.
    pub fn water_level(&self, point: Vec2) -> f32 {
        self.lakes
            .iter()
            .filter_map(|lake| lake.level_by(point))
            .fold(SEA_LEVEL, f32::max)
    }

    /// Altura del terreno en un punto (interpolada en la rejilla).
    pub fn height(&self, point: Vec2) -> f32 {
        self.on_grid(&self.heights, point)
    }

    /// One of the values kept for each point of the grid, at a point
    /// between them (interpolated).
    fn on_grid(&self, values: &[f32], point: Vec2) -> f32 {
        between(&self.xs, &self.zs, values, point)
    }

    /// Where the earth rises beside the road, at each point of the centre
    /// line, to the left and to the right (m from it): the first spot, going
    /// out from the edge of the asphalt, where the terrain as drawn (the
    /// triangles of its grid, which can poke inside the walls next to a rock
    /// face) stands [`EARTH_RISE`] above the road, or the walls if it
    /// does not before them. Looks half way to the next points too, so
    /// a bump between two of them is not missed. The lap first, then each
    /// road off it, short of its own walls. See [`Track::set_edges`].
    pub fn track_edges(&self, track: &Track) -> Vec<Vec<[f32; 2]>> {
        std::iter::once(track)
            .chain(track.side_roads())
            .map(|road| self.road_edges(road))
            .collect()
    }

    /// Like [`Self::track_edges`], for one road.
    fn road_edges(&self, track: &Track) -> Vec<[f32; 2]> {
        let n = track.sample_count();
        (0..n)
            .map(|index| {
                let wall = track.wall_at(index);
                let steps = ((wall - track.half_width()) / EDGE_STEP).ceil().max(0.0) as usize;
                [1.0, -1.0].map(|side| {
                    (0..=steps)
                        .map(|k| (track.half_width() + k as f32 * EDGE_STEP).min(wall))
                        .find(|&lateral| {
                            [-1, 0, 1].iter().any(|&offset| {
                                let other = index as isize + offset;
                                let other = if track.is_closed() {
                                    other.rem_euclid(n as isize) as usize
                                } else {
                                    other.clamp(0, n as isize - 1) as usize
                                };
                                let here = track.surface_point(index, side * lateral);
                                let there = track.surface_point(other, side * lateral);
                                // Here and half way to the neighbour.
                                [here, (here + there) / 2.0].iter().any(|road| {
                                    self.height(Vec2::new(road.x, road.z)) - road.y > EARTH_RISE
                                })
                            })
                        })
                        .unwrap_or(wall)
                })
            })
            .collect()
    }

    /// Normal del terreno en un punto.
    pub fn normal(&self, point: Vec2) -> Vec3 {
        const D: f32 = 1.5;
        let dx = self.height(point + Vec2::X * D) - self.height(point - Vec2::X * D);
        let dz = self.height(point + Vec2::Y * D) - self.height(point - Vec2::Y * D);
        Vec3::new(-dx, 2.0 * D, -dz).normalize()
    }

    pub fn ground(&self, point: Vec2) -> Ground {
        if let Some(painted) = self
            .sculpt
            .and_then(|sculpt| sculpt.paint_at(point).ground())
        {
            return painted;
        }
        let ground = classify(
            Vec3::new(point.x, self.height(point), point.y),
            self.normal(point),
        );
        let p = Vec3::new(point.x, self.height(point), point.y);
        let (mountain, up) = (
            self.on_grid(&self.mountain, point),
            self.on_grid(&self.up, point),
        );
        let made = laid(self.soil, self.waters, p, mountain, up);
        if let Some(ground) = made
            .or_else(|| dry(self.deserts, p, up))
            .or_else(|| snowed(self.snowfields, p, up))
            .or_else(|| snowed_over(self.snow, p, mountain, up))
        {
            return ground;
        }
        if self.soil == Soil::Lunar && !is_earth_realm(point) && ground != Ground::Rock {
            Ground::Sand
        } else {
            ground
        }
    }

    /// The triangle of the terrain's meshes (see [`Self::meshes`]) a point
    /// is in, and the indices of its corners in the grid.
    fn triangle_at(&self, point: Vec2) -> ([Vec3; 3], [usize; 3]) {
        let (i, tx) = locate(&self.xs, point.x);
        let (j, tz) = locate(&self.zs, point.y);
        let width = self.xs.len();
        let corners = [(i, j), (i, j + 1), (i + 1, j), (i + 1, j + 1)];
        // The same two triangles per cell as the meshes, split along the
        // diagonal from (i + 1, j) to (i, j + 1).
        let triangle = if tx + tz <= 1.0 { [0, 1, 2] } else { [2, 1, 3] };
        let indices = triangle.map(|k| corners[k].1 * width + corners[k].0);
        let points = triangle.map(|k| {
            let (i, j) = corners[k];
            Vec3::new(self.xs[i], self.heights[j * width + i], self.zs[j])
        });
        (points, indices)
    }

    /// The kind of ground drawn at a point (see [`Self::look_drawn`]).
    pub fn ground_drawn(&self, point: Vec2) -> Ground {
        self.look_drawn(point).0
    }

    /// What the ground is drawn as at a point: the look of the piece of the
    /// terrain's meshes it is in (see [`Self::meshes`]), which is what the
    /// player sees there.
    fn look_drawn(&self, point: Vec2) -> Look {
        let (corners, indices) = self.triangle_at(point);
        let looks = indices.map(|index| look(&self.sites[index], None));
        let flat = corners.map(|corner| Vec2::new(corner.x, corner.z));
        // The piece it is furthest inside of: on a border, either.
        let mut drawn = (f32::MIN, looks[0]);
        for (piece, weights) in self.cut(corners, looks, None).into_iter().flatten() {
            let piece_corners = weights.map(|w| flat[0] * w.x + flat[1] * w.y + flat[2] * w.z);
            let depth = inside(point, piece_corners);
            if depth > drawn.0 {
                drawn = (depth, piece);
            }
        }
        drawn.1
    }

    /// What the look of the ground at `p` (x, height, z) turns on but the
    /// way it faces (see [`look`]).
    fn site(&self, p: Vec3) -> Site {
        let point = Vec2::new(p.x, p.z);
        site(
            p,
            self.soil,
            // (Over a tunnel, the field's: the road there is under it.)
            (self.flowers.as_ref()).and_then(|map| match self.over {
                Some(_) => map.field_at(point),
                None => map.at(point),
            }),
            self.turf,
            self.on_grid(&self.hollow, point),
            self.on_grid(&self.mountain, point),
            self.on_grid(&self.up, point),
            self.sculpt
                .and_then(|sculpt| sculpt.paint_at(point).ground())
                .or_else(|| {
                    let mountain = self.on_grid(&self.mountain, point);
                    let up = self.on_grid(&self.up, point);
                    laid(self.soil, self.waters, p, mountain, up)
                        .or_else(|| dry(self.deserts, p, up))
                        .or_else(|| snowed(self.snowfields, p, up))
                        .or_else(|| snowed_over(self.snow, p, mountain, up))
                }),
        )
    }

    /// The pieces a triangle of the grid is drawn in (`corners`, facing
    /// `face`, its corners looking `looks`): whole, if its corners look the
    /// same; otherwise cut along the borders between the looks, found along
    /// its edges, so that they run smoothly across the land instead of
    /// round whole triangles, in steps. Each piece has its look and its
    /// corners, as weights of the triangle's, turning the same way. The
    /// looks are those of the ground drawn as `style` says (see [`look`]).
    fn cut(&self, corners: [Vec3; 3], looks: [Look; 3], style: Option<Realm>) -> Pieces {
        const ONE: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];
        let mut pieces = Pieces::default();
        // Where the road is cut into the rock under a circuit's own snow line,
        // the foot of the wall is a triangle's: the snow of its verge does
        // not run up it in teeth, as it would, white on grey, to wherever
        // the ground's smoothed slope says.
        let [a, b, c] = corners;
        let steep = (b - a).cross(c - a).normalize_or_zero().y.abs() < SNOW_NORMAL_Y;
        if self.snow.is_some() && steep {
            let rock = (looks.iter()).find(|(ground, _)| *ground == Ground::Rock);
            if let Some(&rock) = rock
                && looks
                    .iter()
                    .all(|(g, _)| matches!(g, Ground::Rock | Ground::Snow))
            {
                pieces[0] = Some((rock, ONE));
                return pieces;
            }
        }
        if looks[0] == looks[1] && looks[1] == looks[2] {
            pieces[0] = Some((looks[0], ONE));
            return pieces;
        }
        // Where the look changes along the edge from corner k to corner l.
        let edge = |k: usize, l: usize| {
            let t = self.border([corners[k], corners[l]], [looks[k], looks[l]], style);
            ONE[k].lerp(ONE[l], t)
        };
        match (0..3).find(|&k| looks[(k + 1) % 3] == looks[(k + 2) % 3]) {
            // One corner looks unlike the other two: a triangle cut off it.
            Some(k) => {
                let (l, m) = ((k + 1) % 3, (k + 2) % 3);
                let (kl, km) = (edge(k, l), edge(k, m));
                pieces[0] = Some((looks[k], [ONE[k], kl, km]));
                pieces[1] = Some((looks[l], [kl, ONE[l], ONE[m]]));
                pieces[2] = Some((looks[l], [kl, ONE[m], km]));
            }
            // All three unlike: each corner's up to the middle.
            None => {
                let middle = Vec3::splat(1.0 / 3.0);
                let sides = [edge(0, 1), edge(1, 2), edge(2, 0)];
                for (k, piece) in pieces.chunks_mut(2).enumerate() {
                    let (after, before) = (sides[k], sides[(k + 2) % 3]);
                    piece[0] = Some((looks[k], [ONE[k], after, middle]));
                    piece[1] = Some((looks[k], [ONE[k], middle, before]));
                }
            }
        }
        pieces
    }

    /// How far along the edge from `a` to `b` (0 to 1) its look changes
    /// from `from`, at `a`, to `to`, at `b`: found by halving it, the same
    /// whichever way the edge is walked, so that the triangles either side
    /// of it agree.
    fn border(&self, [a, b]: [Vec3; 2], [from, to]: [Look; 2], style: Option<Realm>) -> f32 {
        if (b.x, b.z) < (a.x, a.z) {
            return 1.0 - self.border([b, a], [to, from], style);
        }
        let (mut near, mut far) = (0.0, 1.0);
        for _ in 0..BORDER_STEPS {
            let t = (near + far) / 2.0;
            if look(&self.site(a.lerp(b, t)), style) == from {
                near = t;
            } else {
                far = t;
            }
        }
        (near + far) / 2.0
    }

    /// The flowers the fields have at a point, if any, whatever road runs
    /// there (see [`FlowerMap::field_at`]).
    pub fn field_flowers(&self, point: Vec2) -> Option<FlowerKind> {
        self.flowers.as_ref()?.field_at(point)
    }

    /// The colour of grass in flower with `kind` at `p` (x, height, z),
    /// facing `normal`, as a tint over the meadow's texture (linear RGBA):
    /// moss phlox in its drifts; bare earth and fallen leaves in their own
    /// colours, a little lighter or darker here and there, as light as the
    /// grass is; or the grass's greens, gentler, so the flowers stay bright.
    pub fn meadow_color(&self, p: Vec3, normal: Vec3, kind: FlowerKind) -> [f32; 4] {
        if kind == FlowerKind::Phlox {
            return phlox_color(Vec2::new(p.x, p.z));
        }
        if matches!(
            kind,
            FlowerKind::BareEarth | FlowerKind::FallenLeaves | FlowerKind::WoodFloor
        ) {
            let mottle = 0.85 + 0.3 * fbm(Vec2::new(p.x, p.z) / 23.0 + Vec2::splat(13.0), 2);
            let light = mottle * (1.0 + self.grass_shade) / 2.0;
            return [light, light, light, 1.0];
        }
        shaded(
            self.grass_tint(p, normal, 0.0).mix(&Color::WHITE, 0.6),
            (1.0 + self.grass_shade) / 2.0,
        )
    }

    /// The colour of the grass at `p` (x, height, z), facing `normal`, as a
    /// tint over its texture (linear RGBA): its greens (see [`grass_tint`]),
    /// as light as the circuit's grass is.
    pub fn grass_color(&self, p: Vec3, normal: Vec3) -> [f32; 4] {
        shaded(self.grass_tint(p, normal, 0.0), self.grass_shade)
    }

    /// How far the shore of a lake of lava is from `p` (m): nought where the
    /// lava is a sea's, round the land.
    fn lava_shore(&self, p: Vec3) -> f32 {
        let point = Vec2::new(p.x, p.z);
        (self.waters).map_or(0.0, |waters| waters.distance(point).max(0.0))
    }

    /// The colour of `ground` at `p`, facing `normal`, as a tint over its
    /// texture (linear RGBA), as the circuit's soil draws it: a desert
    /// canyon's earth and rock, the Moon's regolith (outside the Earth portal
    /// realm), the checkerboard earth's, or the grass's greens (the flowers
    /// and the weathering of the mountains aside).
    pub fn ground_color(&self, ground: Ground, p: Vec3, normal: Vec3) -> [f32; 4] {
        let earth = self.soil == Soil::Lunar && is_earth_realm(Vec2::new(p.x, p.z));
        match (self.soil, ground) {
            (Soil::Floor, _) => floor_vertex_color(p),
            (Soil::Arena, _) => arena_vertex_color(p, normal),
            (Soil::City, _) => city_vertex_color(ground, p),
            (Soil::Mine, _) => canyon_vertex_color(ground, p, normal),
            (Soil::Ice, _) => ice_vertex_color(ground, p, normal),
            (Soil::Basalt, _) => basalt_vertex_color(ground, p, normal, self.lava_shore(p)),
            (Soil::Seabed, _) => seabed_vertex_color(ground, p, normal, self.surface),
            (Soil::Isles, _) => misted(
                ground,
                p,
                match ground {
                    Ground::Rock => isle_rock_color(p, normal),
                    _ => isle_grass_color(self.grass_color(p, normal)),
                },
            ),
            (Soil::Dunes, Ground::Sand | Ground::Rock) => sand_color(p, normal, dampness(p)),
            (Soil::Lunar, _) if !earth => lunar_vertex_color(ground, p, normal),
            (Soil::Checkered, Ground::Rock) => soil_vertex_color(p, normal),
            (Soil::Karst, Ground::Rock | Ground::Sand) => karst_vertex_color(ground, p, normal),
            (_, Ground::Grass) => self.grass_color(p, normal),
            _ => dried(
                ground_vertex_color(ground, p, normal),
                ground,
                p,
                self.deserts,
            ),
        }
    }

    /// The tint of the grass at `p`, `wild` as it is far from the roads
    /// (see [`grass_tint`]), by the circuit's greens.
    fn grass_tint(&self, p: Vec3, normal: Vec3, wild: f32) -> Color {
        // (On karst the rain is gone down into the rock: its grass is no
        // fresher by the sea.)
        let p = match self.soil {
            Soil::Karst => p.with_y(p.y.max(BEACH_HEIGHT + 6.0)),
            _ => p,
        };
        greens_tint(self.greens, p, normal, wild)
    }

    /// Whether any of the ground is in flower.
    pub fn in_flower(&self) -> bool {
        self.flowers.is_some()
    }

    /// The flowers the ground is drawn in at a point, if it is in flower
    /// (see [`Self::look_drawn`]).
    pub fn flowers_drawn(&self, point: Vec2) -> Option<FlowerKind> {
        self.look_drawn(point).1
    }

    /// The ground's meshes over the cells of the grid in rows `rows` and
    /// columns `columns`, a square of it (see [`Self::meshes`]), its points'
    /// normals given: their vertices shared within it. Drawn as `style` says
    /// (see [`Self::meshes_as`]), and only the triangles of the grid on
    /// `side`, if given.
    fn band(
        &self,
        rows: std::ops::Range<usize>,
        columns: std::ops::Range<usize>,
        normals: &[Vec3],
        style: Option<Realm>,
        side: Option<Realm>,
        blocks: Option<&VoxelGrid>,
    ) -> Band {
        let width = self.xs.len();
        let position =
            |i: usize, j: usize| Vec3::new(self.xs[i], self.heights[j * width + i], self.zs[j]);
        // Its points, from its first row and column to the ones after its
        // last, numbered within it.
        let across = columns.len() + 1;
        let band_points = (rows.len() + 1) * across;
        let local = |(i, j): (usize, usize)| (j - rows.start) * across + i - columns.start;
        let mut grass = Builder::shared(band_points);
        let mut sand = Builder::shared(band_points);
        let mut rock = Builder::default();
        let mut snow = Builder::shared(band_points);
        let mut meadows: Vec<(FlowerKind, Builder)> = Vec::new();
        for j in rows.clone() {
            for i in columns.clone() {
                // Under the blocks, the ground is theirs.
                let middle = Vec2::new(
                    (self.xs[i] + self.xs[i + 1]) / 2.0,
                    (self.zs[j] + self.zs[j + 1]) / 2.0,
                );
                if blocks.is_some_and(|grid| grid.contains(middle)) {
                    continue;
                }
                // Nor where a mountain has a mesh of its own.
                if self.peaks.iter().any(|peak| peak.covers(middle)) {
                    continue;
                }
                let corners = [(i, j), (i, j + 1), (i + 1, j), (i + 1, j + 1)];
                // Dos triángulos por celda, en sentido antihorario visto desde arriba.
                for triangle in [[0, 1, 2], [2, 1, 3]] {
                    let indices = triangle.map(|k| corners[k].1 * width + corners[k].0);
                    let points = triangle.map(|k| position(corners[k].0, corners[k].1));
                    let [a, b, c] = points;
                    if (self.over.as_ref()).is_some_and(|over| !over.drawn(indices)) {
                        continue;
                    }
                    if side.is_some_and(|side| Realm::of_triangle(points) != side) {
                        continue;
                    }
                    let face = (b - a).cross(c - a).normalize();
                    let looks = indices.map(|index| look(&self.sites[index], style));
                    for (look, weights) in self.cut(points, looks, style).into_iter().flatten() {
                        let (ground_type, flowers) = look;
                        let builder = match look {
                            (Ground::Grass, Some(kind)) => {
                                let meadow = match meadows.iter().position(|(k, _)| *k == kind) {
                                    Some(meadow) => meadow,
                                    None => {
                                        meadows.push((kind, Builder::shared(band_points)));
                                        meadows.len() - 1
                                    }
                                };
                                &mut meadows[meadow].1
                            }
                            (Ground::Grass, None) => &mut grass,
                            (Ground::Sand, _) => &mut sand,
                            (Ground::Rock, _) => &mut rock,
                            (Ground::Snow, _) => &mut snow,
                        };
                        let shared = builder.shared_vertices.is_some();
                        // Over a tunnel, up to its mouths.
                        let cut_off;
                        let weights = match &self.over {
                            Some(over) => {
                                cut_off = over.within_mouths(points, weights);
                                cut_off.as_slice()
                            }
                            None => &weights,
                        };
                        for &w in weights {
                            // A point of the grid, or one on a border.
                            let grid = (0..3)
                                .find(|&k| w[k] == 1.0)
                                .map(|k| local(corners[triangle[k]]));
                            builder.push(grid, || {
                                let blend = |values: [Vec3; 3]| {
                                    values[0] * w.x + values[1] * w.y + values[2] * w.z
                                };
                                let p = blend(points);
                                let normal = blend(indices.map(|index| normals[index])).normalize();
                                let mountain =
                                    blend(indices.map(|index| Vec3::splat(self.mountain[index]))).x;
                                let hollow =
                                    blend(indices.map(|index| Vec3::splat(self.hollow[index]))).x;
                                let uv = match shared {
                                    // Floorboards lie straight.
                                    true if self.soil == Soil::Floor => Vec2::new(p.x, p.z),
                                    true => {
                                        let warp = Vec2::new(
                                            fbm(Vec2::new(p.x, p.z) * 0.035, 2) - 0.5,
                                            fbm(Vec2::new(p.z + 41.0, p.x - 29.0) * 0.035, 2) - 0.5,
                                        ) * 2.2;
                                        Vec2::new(p.x + warp.x, p.z + warp.y)
                                    }
                                    // Checkerboard earth: straight rows at the same
                                    // heights on every cliff, as on an arcade island.
                                    false if self.soil == Soil::Checkered => {
                                        rock_projection(p, face)
                                    }
                                    false => warped_rock(p, face),
                                };
                                let earth = self.soil == Soil::Lunar
                                    && style.map_or(is_earth_realm(Vec2::new(p.x, p.z)), |style| {
                                        style == Realm::Earth
                                    });
                                let color = match (self.soil, ground_type, flowers) {
                                    (Soil::Floor, ..) => floor_vertex_color(p),
                                    (Soil::Arena, ..) => arena_vertex_color(p, normal),
                                    (Soil::City, ..) => city_vertex_color(ground_type, p),
                                    (_, _, Some(kind)) => self.meadow_color(p, normal, kind),
                                    (Soil::Checkered, Ground::Rock, _) => {
                                        soil_vertex_color(p, normal)
                                    }
                                    (Soil::Mine, ..) => canyon_vertex_color(ground_type, p, normal),
                                    (Soil::Ice, ..) => ice_vertex_color(ground_type, p, normal),
                                    (Soil::Basalt, ..) => basalt_vertex_color(
                                        ground_type,
                                        p,
                                        normal,
                                        self.lava_shore(p),
                                    ),
                                    (Soil::Dunes, Ground::Sand | Ground::Rock, _) => {
                                        sand_color(p, normal, dampness(p))
                                    }
                                    (Soil::Seabed, ..) => {
                                        seabed_vertex_color(ground_type, p, normal, self.surface)
                                    }
                                    (Soil::Isles, Ground::Rock, _) => {
                                        misted(ground_type, p, isle_rock_color(p, normal))
                                    }
                                    (Soil::Isles, ..) => {
                                        let grass = isle_grass_color(self.grass_color(p, normal));
                                        misted(ground_type, p, grass)
                                    }
                                    (Soil::Granite, Ground::Rock, _) => {
                                        let turf = blend(indices.map(|index| {
                                            Vec3::splat(self.sites[index].turf.map_or(0.0, |_| 1.0))
                                        }))
                                        .x;
                                        let color = granite_vertex_color(p, normal, turf);
                                        tinted(color, p, self.rock_tints)
                                    }
                                    (Soil::Karst, Ground::Rock | Ground::Sand, _) => {
                                        karst_vertex_color(ground_type, p, normal)
                                    }
                                    (Soil::Lunar, ..) if !earth => {
                                        lunar_vertex_color(ground_type, p, normal)
                                    }
                                    (_, Ground::Grass, _) => {
                                        let outside = (self.fine.0 - Vec2::new(p.x, p.z))
                                            .max(Vec2::new(p.x, p.z) - self.fine.1)
                                            .max_element();
                                        let wild =
                                            smoothstep(0.0, WILD_REACH, outside).max(mountain);
                                        shaded(self.grass_tint(p, normal, wild), self.grass_shade)
                                    }
                                    _ => {
                                        let color = ground_vertex_color(ground_type, p, normal);
                                        dried(color, ground_type, p, self.deserts)
                                    }
                                };
                                let color = if mountain > 0.0 {
                                    weathered(color, ground_type, p, hollow, mountain)
                                } else {
                                    color
                                };
                                (p, normal, uv, color)
                            });
                        }
                    }
                }
            }
        }
        Band {
            grass,
            sand,
            rock,
            snow,
            meadows,
        }
    }

    /// What the steep faces are made of.
    pub fn soil(&self) -> Soil {
        self.soil
    }

    /// The ground's meshes, by kind of ground, and the grass in flower by
    /// the flowers it is in, worked out on `threads` threads, in bands of
    /// the grid's rows (see [`Self::band`]) joined in order, the same
    /// however many. Pure data: they can be worked out away from the main
    /// thread.
    pub fn meshes(&self, threads: usize) -> Vec<GroundMesh> {
        self.meshes_as(threads, None, None)
    }

    /// The normals of the points of its grid, by rows, from the points either
    /// side of each; worked out on `threads` threads.
    fn normals(&self, threads: usize) -> Vec<Vec3> {
        let (width, depth) = (self.xs.len(), self.zs.len());
        let position =
            |i: usize, j: usize| Vec3::new(self.xs[i], self.heights[j * width + i], self.zs[j]);
        let rows: Vec<usize> = (0..depth).collect();
        let mut normals: Vec<Vec3> = on_cores(&rows, threads, |rows| {
            rows.iter()
                .flat_map(|&j| (0..width).map(move |i| (i, j)))
                .map(|(i, j)| {
                    let (left, right) = (i.saturating_sub(1), (i + 1).min(width - 1));
                    let (back, front) = (j.saturating_sub(1), (j + 1).min(depth - 1));
                    let along_x = position(right, j) - position(left, j);
                    let along_z = position(i, front) - position(i, back);
                    along_z.cross(along_x).normalize()
                })
                .collect()
        });
        for &(index, normal) in &self.banks {
            normals[index] = normal;
        }
        normals
    }

    /// The ground's meshes as [`Self::meshes`] makes them, but, on a circuit
    /// split between the Earth and the Moon (see [`super::realm`]), all of
    /// it drawn as the ground of `style` (Earth's grass or the Moon's
    /// regolith) wherever it lies, and only the part of it on `side`: what
    /// one realm sees of its own ground, or of the land beyond its border
    /// that only the other realm's riders are on. Each is drawn on the
    /// layers that realm's cameras see.
    pub fn meshes_as(
        &self,
        threads: usize,
        style: Option<Realm>,
        side: Option<Realm>,
    ) -> Vec<GroundMesh> {
        let normals = self.normals(threads);
        // The ground in squares of about `CHUNK` metres (the grid's cells
        // grow far off, so the squares there are bigger), so that the
        // cameras and the sun's shadow cascades draw only those they reach.
        // Dealt out to the threads in turn, so that each gets some of the
        // dense middle of the grid and some of its sparse edges.
        let squares: Vec<(std::ops::Range<usize>, std::ops::Range<usize>)> = spans(&self.zs)
            .into_iter()
            .flat_map(|rows| {
                spans(&self.xs)
                    .into_iter()
                    .map(move |columns| (rows.clone(), columns))
            })
            .collect();
        let threads = threads.clamp(1, squares.len().max(1));
        let order: Vec<usize> = (0..threads)
            .flat_map(|first| (first..squares.len()).step_by(threads))
            .collect();
        // A circuit split between realms keeps its ground smooth: its
        // triangles are told apart by realm.
        let blocks = self.voxel.as_ref().filter(|_| side.is_none());
        let mut bands = on_cores(&order, threads, |part| {
            part.iter()
                .map(|&square| {
                    let (rows, columns) = squares[square].clone();
                    (
                        square,
                        self.band(rows, columns, &normals, style, side, blocks),
                    )
                })
                .collect()
        });
        bands.sort_by_key(|(square, _)| *square);
        // And over the tunnels.
        for (k, roof) in (self.roofs.iter().flatten()).enumerate() {
            let (columns, rows) = (0..roof.xs.len() - 1, 0..roof.zs.len() - 1);
            let normals = roof.normals(1);
            let band = roof.band(rows, columns, &normals, style, side, None);
            bands.push((squares.len() + k, band));
        }
        let tile = |ground: Ground| tile_of(ground, self.soil);
        let layers = style.map(|style| match side {
            Some(side) if side != style => style.beyond_layers(),
            _ => style.layers(),
        });
        let ground = |ground: Ground, flowers: Option<FlowerKind>, mesh: Mesh| GroundMesh {
            ground,
            flowers,
            mesh,
            layers: layers.clone(),
            plain: None,
        };
        let mut meshes = Vec::new();
        for (_, band) in bands {
            let Band {
                grass,
                sand,
                rock,
                snow,
                meadows,
            } = band;
            let kinds = [
                (Ground::Grass, grass),
                (Ground::Sand, sand),
                (Ground::Rock, rock),
                (Ground::Snow, snow),
            ];
            meshes.extend(
                kinds
                    .into_iter()
                    .filter(|(_, builder)| !builder.indices.is_empty())
                    .map(|(kind, builder)| ground(kind, None, builder.build(tile(kind)))),
            );
            meshes.extend(
                meadows
                    .into_iter()
                    .filter(|(_, meadow)| !meadow.indices.is_empty())
                    .map(|(kind, meadow)| {
                        ground(Ground::Grass, Some(kind), meadow.build(GRASS_TILE))
                    }),
            );
        }
        meshes.extend(self.peaks.iter().map(|peak| GroundMesh {
            plain: Some(Plain::Peak),
            ..ground(Ground::Rock, None, peak.mesh())
        }));
        if let Some(grid) = self.voxel.as_ref().filter(|_| side.is_none()) {
            // Dealt out to the threads in turn, as the bands are, so that
            // each gets some of the squares dense with the smallest blocks.
            let chunks = grid.chunks();
            let threads = threads.clamp(1, chunks.len().max(1));
            let order: Vec<usize> = (0..threads)
                .flat_map(|first| (first..chunks.len()).step_by(threads))
                .collect();
            let mut pieces = on_cores(&order, threads, |part| {
                part.iter()
                    .map(|&chunk| {
                        let (columns, rows) = &chunks[chunk];
                        let builder =
                            self.voxel_chunk(grid, columns.clone(), rows.clone(), &normals, style);
                        (chunk, builder)
                    })
                    .collect()
            });
            pieces.sort_by_key(|(chunk, _)| *chunk);
            let plain = |kind: Plain, builder: Builder| GroundMesh {
                plain: Some(kind),
                ..ground(Ground::Grass, None, builder.build_plain())
            };
            meshes.extend(
                pieces
                    .into_iter()
                    .filter(|(_, builder)| !builder.indices.is_empty())
                    .map(|(_, builder)| plain(Plain::Blocks, builder)),
            );
            meshes.extend(
                self.verge_meshes(grid)
                    .into_iter()
                    .map(|builder| plain(Plain::Verges, builder)),
            );
        }
        meshes
    }

    /// Paints the ground's blocks, where it is drawn as voxels, with the
    /// average colours of its textures, as the textures would paint it.
    pub fn paint_blocks(&mut self, textures: &super::textures::WorldTextures) {
        let soil = self.soil;
        let Some(grid) = self.voxel.as_mut() else {
            return;
        };
        let colors = textures.ground_colors;
        let linear = |color: Color| {
            let color = color.to_linear();
            Vec3::new(color.red, color.green, color.blue)
        };
        let rock = match soil {
            Soil::Granite | Soil::Karst | Soil::Isles | Soil::Seabed => colors.granite,
            Soil::Checkered => colors.soil,
            _ => colors.rock,
        };
        let grass = match soil {
            Soil::Floor => colors.floor,
            Soil::Mine => colors.sand,
            _ => colors.grass,
        };
        grid.paints = [linear(grass), linear(colors.sand), linear(rock), Vec3::ONE];
    }

    /// A face of rock of the circuit's, such as a tunnel's mouth is cut in:
    /// `triangles` of it, each corner with its normal, textured and coloured
    /// as the land's rock is.
    pub fn rock_face(&self, triangles: &[[(Vec3, Vec3); 3]]) -> GroundMesh {
        let mut rock = Builder::default();
        for triangle in triangles {
            let [a, b, c] = triangle.map(|(p, _)| p);
            let face = (b - a).cross(c - a).normalize_or_zero();
            for (p, normal) in *triangle {
                let uv = match self.soil {
                    Soil::Checkered => rock_projection(p, face),
                    _ => warped_rock(p, face),
                };
                let color = match self.soil {
                    Soil::Granite => {
                        tinted(granite_vertex_color(p, normal, 0.0), p, self.rock_tints)
                    }
                    _ => self.ground_color(Ground::Rock, p, normal),
                };
                rock.push(None, || (p, normal, uv, color));
            }
        }
        GroundMesh {
            ground: Ground::Rock,
            flowers: None,
            mesh: rock.build(tile_of(Ground::Rock, self.soil)),
            layers: None,
            plain: None,
        }
    }

    /// The top of the column of blocks `block` metres on a side whose corner
    /// is `corner` (x, z): its corners' and middle's lowest height, down to a
    /// whole number of blocks, so that no block stands over the smooth
    /// ground, nor over the road on it.
    fn voxel_top(&self, corner: Vec2, block: f32) -> f32 {
        let lowest = [Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::ONE, Vec2::splat(0.5)]
            .map(|at| self.height(corner + at * block))
            .into_iter()
            .fold(f32::INFINITY, f32::min);
        (lowest / block).floor() * block
    }

    /// The column of blocks that `point` is over: its corner (x, z), how big
    /// its blocks are and its top.
    fn voxel_column(&self, grid: &VoxelGrid, point: Vec2) -> (Vec2, f32, f32) {
        let block = grid.block_at(point);
        let corner = (point / block).floor() * block;
        (corner, block, self.voxel_top(corner, block))
    }

    /// The colour of a block whose top is at `p` (x, height, z), of the
    /// ground there as the smooth ground is, all of one colour, a little
    /// lighter or darker than the next, cut to the grid's shades; and of its
    /// sides, earth under grass, darker rock or sand under the rest.
    fn voxel_colors(
        &self,
        grid: &VoxelGrid,
        p: Vec3,
        normals: &[Vec3],
        style: Option<Realm>,
    ) -> ([f32; 4], [f32; 4]) {
        let (i, tx) = locate(&self.xs, p.x);
        let (j, tz) = locate(&self.zs, p.z);
        let index = (j + tz.round() as usize) * self.xs.len() + i + tx.round() as usize;
        let (ground, flowers) = look(&self.sites[index], style);
        let slope = normals[index];
        let mountain = self.mountain[index];
        let color = match (self.soil, ground, flowers) {
            (Soil::Floor, ..) => floor_vertex_color(p),
            (Soil::Arena, ..) => arena_vertex_color(p, slope),
            (Soil::City, ..) => city_vertex_color(ground, p),
            (_, _, Some(kind)) => self.meadow_color(p, slope, kind),
            (_, Ground::Grass, _) => {
                let at = Vec2::new(p.x, p.z);
                let outside = (self.fine.0 - at).max(at - self.fine.1).max_element();
                let wild = smoothstep(0.0, WILD_REACH, outside).max(mountain);
                shaded(self.grass_tint(p, slope, wild), self.grass_shade)
            }
            _ => ground_vertex_color(ground, p, slope),
        };
        let color = if mountain > 0.0 {
            weathered(color, ground, p, self.hollow[index], mountain)
        } else {
            color
        };
        // A little lighter or darker than the next block; the grass by the
        // road, in bands of two greens in step with the road's, as an arcade
        // racer's, each block of them hardly lighter or darker than the next.
        let cube = (p / grid.size).floor().as_ivec3();
        let banded = match ground {
            Ground::Grass => grid.band_at(Vec2::new(p.x, p.z)),
            _ => None,
        };
        let jitter = match banded {
            Some(band) => ARCADE_GREENS[band as usize] * (0.97 + 0.06 * hash01(cube)),
            None => 0.9 + 0.2 * hash01(cube),
        };
        // Painted as its texture would paint it: its average colour under
        // the ground's tint.
        let paint = grid.paints[match ground {
            Ground::Grass => 0,
            Ground::Sand => 1,
            Ground::Rock => 2,
            Ground::Snow => 3,
        }];
        let [r, g, b, a] = color;
        let color = [r * paint.x, g * paint.y, b * paint.z, a];
        let color = match ground {
            Ground::Rock => rock_stratum(color, p, slope),
            _ => color,
        };
        let side = match ground {
            // Earth under the grass.
            Ground::Grass => VOXEL_EARTH,
            _ => color.map(|c| c * 0.78),
        };
        let cut = |color| grid.cut(color, jitter);
        (cut(color), cut(side))
    }

    /// The colours of a verge's piece (see [`Verge`]) beside `p` on the
    /// road: on top, the grass of the blocks beside the road in its band, but
    /// level, never weathered and of one shade, so that the bands go by
    /// unbroken; and the earth of their sides, on its edge. Sand, top and
    /// edge, where the road is as low as a beach ([`BEACH_HEIGHT`]).
    fn verge_colors(&self, grid: &VoxelGrid, p: Vec3, band: u8) -> ([f32; 4], [f32; 4]) {
        // By a beach, where the road runs as low as the sand does, the
        // verge is sand as the ground beside it is, banded as the grass is.
        if p.y < BEACH_HEIGHT && self.soil != Soil::Floor {
            let [r, g, b, a] = self.ground_color(Ground::Sand, p, Vec3::Y);
            let paint = grid.paints[1];
            let color = [r * paint.x, g * paint.y, b * paint.z, a];
            let light = ARCADE_GREENS[band as usize];
            return (grid.cut(color, light), grid.cut(color, light));
        }
        let [r, g, b, a] = shaded(self.grass_tint(p, Vec3::Y, 0.0), self.grass_shade);
        let paint = grid.paints[0];
        let color = [r * paint.x, g * paint.y, b * paint.z, a];
        let light = ARCADE_GREENS[band as usize];
        (grid.cut(color, light), grid.cut(VOXEL_EARTH, light))
    }

    /// The verges beside the roads (see [`Verge`]), with the sheer drop of
    /// their outer edges, by the squares of the blocks they lie in (see
    /// [`Plain`]), those with none left out.
    fn verge_meshes(&self, grid: &VoxelGrid) -> Vec<Builder> {
        let mut builders: Vec<Builder> = Vec::new();
        builders.resize_with(grid.chunks().len().max(1), Builder::default);
        for verge in &grid.verges {
            let at = (verge.corners[0] + verge.corners[3]) / 2.0;
            let builder = &mut builders[grid.chunk_at(Vec2::new(at.x, at.z))];
            let (top, side) = self.verge_colors(grid, verge.beside, verge.band);
            voxel_quad(builder, verge.corners, Vec3::Y, [top; 4]);
            if let Some(facing) = verge.edge {
                let (a, b) = (verge.corners[2], verge.corners[3]);
                let drop = Vec3::Y * VERGE_DROP;
                // Lit as the blocks' sides facing most nearly its way.
                let axis = match facing.x.abs() > facing.z.abs() {
                    true => Vec3::X * facing.x.signum(),
                    false => Vec3::Z * facing.z.signum(),
                };
                let face = side_light(axis);
                let [red, green, blue, alpha] = side;
                let times = |light: f32| [red * light, green * light, blue * light, alpha];
                let (lit, foot) = (times(face), times(face * VOXEL_FOOT));
                voxel_quad(
                    builder,
                    [a - drop, a, b - drop, b],
                    facing,
                    [foot, lit, foot, lit],
                );
            }
        }
        builders.retain(|builder| !builder.indices.is_empty());
        builders
    }

    /// The blocks of a square of the grid's tiles (see [`Plain`]), those in
    /// `columns` of the rows `rows`: each column's top, merged with its
    /// neighbours' alike (see [`merge_tops`]), and its sides where the ground
    /// next to it stands lower, a face for each stretch of its side as long
    /// as the smaller of its blocks and its neighbour's, down to the
    /// neighbour's top, so that no gap opens where blocks of two sizes meet.
    fn voxel_chunk(
        &self,
        grid: &VoxelGrid,
        columns: std::ops::Range<usize>,
        rows: std::ops::Range<usize>,
        normals: &[Vec3],
        style: Option<Realm>,
    ) -> Builder {
        let (mut builder, mut tops) = (Builder::default(), Vec::new());
        let mut quad = |corners: [Vec3; 4], normal: Vec3, colors: [[f32; 4]; 4]| {
            voxel_quad(&mut builder, corners, normal, colors);
        };
        let times = |color: [f32; 4], light: f32| {
            let [r, g, b, a] = color;
            [r * light, g * light, b * light, a]
        };
        for (row, i) in rows.flat_map(|row| columns.clone().map(move |i| (row, i))) {
            let tile = grid.origin + Vec2::new(i as f32, row as f32) * grid.tile;
            let block = grid.blocks[row * grid.across + i];
            let count = (grid.tile / block).round() as usize;
            for cz in 0..count {
                for cx in 0..count {
                    let corner = tile + Vec2::new(cx as f32, cz as f32) * block;
                    let top = self.voxel_top(corner, block);
                    let middle = Vec3::new(corner.x + block / 2.0, top, corner.y + block / 2.0);
                    let (color, side) = self.voxel_colors(grid, middle, normals, style);
                    let at = |x: f32, z: f32, y: f32| Vec3::new(x, y, z);
                    let (x0, z0, x1, z1) = (corner.x, corner.y, corner.x + block, corner.y + block);
                    // Its top, merged with its neighbours' afterwards.
                    tops.push(Top {
                        block,
                        cell: (corner / block).round().as_ivec2(),
                        top,
                        color,
                    });
                    // Its four sides: from where to where along each, and which
                    // way it faces.
                    let sides = [
                        (Vec2::new(x1, z0), Vec2::new(x1, z1), Vec3::X),
                        (Vec2::new(x0, z0), Vec2::new(x0, z1), -Vec3::X),
                        (Vec2::new(x0, z1), Vec2::new(x1, z1), Vec3::Z),
                        (Vec2::new(x0, z0), Vec2::new(x1, z0), -Vec3::Z),
                    ];
                    for (from, to, facing) in sides {
                        let out = Vec2::new(facing.x, facing.z) * (grid.size * 0.01);
                        let beyond = grid.block_at((from + to) / 2.0 + out);
                        let stretch = block.min(beyond);
                        let pieces = (block / stretch).round() as usize;
                        for k in 0..pieces {
                            let a = from.lerp(to, k as f32 / pieces as f32);
                            let b = from.lerp(to, (k + 1) as f32 / pieces as f32);
                            let (_, _, other) = self.voxel_column(grid, (a + b) / 2.0 + out);
                            if other >= top {
                                continue;
                            }
                            // Lit as a voxel world's sides are, whatever the
                            // sun: each way darker than the tops, and darker
                            // still towards its foot, where it meets the block
                            // below (its ambient occlusion), so that every
                            // step stands out.
                            let face = side_light(facing);
                            let (lit, foot) = (times(side, face), times(side, face * VOXEL_FOOT));
                            quad(
                                [
                                    at(a.x, a.y, other),
                                    at(a.x, a.y, top),
                                    at(b.x, b.y, other),
                                    at(b.x, b.y, top),
                                ],
                                facing,
                                [foot, lit, foot, lit],
                            );
                        }
                    }
                }
            }
        }
        merge_tops(tops, &mut builder);
        builder
    }
}

/// The ground, from its meshes ([`Terrain::meshes`]). The sea is apart
/// ([`super::sea`]).
pub fn spawn_terrain(
    world: &mut ChildSpawnerCommands,
    terrain: &Terrain,
    ground_meshes: Vec<GroundMesh>,
    meadows: &[(FlowerKind, Handle<Image>)],
    textures: &WorldTextures,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    // The blocks, in their colours alone: one material for all their
    // squares; and one for each kind of ground, or of flowers, for all of
    // its squares.
    let mut blocks: Option<Handle<StandardMaterial>> = None;
    type Kind = (Ground, Option<FlowerKind>);
    let mut kinds: Vec<(Kind, Handle<StandardMaterial>)> = Vec::new();
    for GroundMesh {
        ground,
        flowers,
        mesh,
        layers,
        plain,
    } in ground_meshes
    {
        if mesh.count_vertices() == 0 {
            continue;
        }
        if plain.is_some() {
            let material = blocks
                .get_or_insert_with(|| {
                    materials.add(StandardMaterial {
                        perceptual_roughness: 0.92,
                        reflectance: 0.12,
                        ..default()
                    })
                })
                .clone();
            let mut piece = world.spawn((
                GroundPiece,
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(material),
            ));
            if let Some(layers) = layers {
                piece.insert(layers);
            }
            continue;
        }
        let material = match kinds.iter().find(|(kind, _)| *kind == (ground, flowers)) {
            Some((_, material)) => material.clone(),
            None => {
                let (texture, roughness, reflectance) = match flowers {
                    // Grass in flower: the lawn covered in blossoms.
                    Some(_) if ground == Ground::Grass => {
                        let meadow = meadows
                            .iter()
                            .find(|(kind, _)| Some(*kind) == flowers)
                            .map(|(_, meadow)| meadow)
                            .expect("a meadow for each kind of flower drawn");
                        (Some(meadow), 0.9, 0.18)
                    }
                    _ => ground_look(ground, terrain.soil, textures),
                };
                let material = materials.add(StandardMaterial {
                    base_color_texture: texture.cloned(),
                    perceptual_roughness: roughness,
                    reflectance,
                    ..default()
                });
                kinds.push(((ground, flowers), material.clone()));
                material
            }
        };
        let mut piece = world.spawn((
            GroundPiece,
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(material),
        ));
        if let Some(layers) = layers {
            piece.insert(layers);
        }
    }
}

/// How many metres each repetition of the texture of `ground` (not in
/// flower) on soil `soil` covers.
fn tile_of(ground: Ground, soil: Soil) -> f32 {
    match (ground, soil) {
        (Ground::Grass, Soil::Floor) => FLOOR_TILE,
        (_, Soil::City) => PAVED_TILE,
        (Ground::Grass | Ground::Snow, _) => GRASS_TILE,
        (Ground::Sand, _) => SAND_TILE,
        (Ground::Rock, Soil::Checkered) => SOIL_TILE,
        (Ground::Rock, _) => ROCK_TILE,
    }
}

/// What `ground` (not in flower) on soil `soil` is drawn with: its texture,
/// how rough it is and how much it reflects.
pub fn ground_look(
    ground: Ground,
    soil: Soil,
    textures: &WorldTextures,
) -> (Option<&Handle<Image>>, f32, f32) {
    match (ground, soil) {
        // In a city, slabs of concrete, up its quays' walls too.
        (_, Soil::City) => (Some(&textures.panels), 0.8, 0.3),
        // In a desert canyon the flat ground is dry dust.
        (Ground::Grass, Soil::Mine) => (Some(&textures.sand), 0.95, 0.15),
        // Indoors, varnished floorboards.
        (Ground::Grass, Soil::Floor) => (Some(&textures.floor), 0.6, 0.35),
        (Ground::Grass, _) => (Some(&textures.grass), 0.90, 0.18),
        (Ground::Sand, _) => (Some(&textures.sand), 0.88, 0.28),
        (
            Ground::Rock,
            Soil::Rock | Soil::Mine | Soil::Dunes | Soil::Lunar | Soil::Floor | Soil::Arena,
        ) => (Some(&textures.rock), 0.78, 0.42),
        (Ground::Rock, Soil::Checkered) => (Some(&textures.soil), 0.92, 0.2),
        (Ground::Rock, Soil::Granite | Soil::Karst | Soil::Isles | Soil::Seabed) => {
            (Some(&textures.granite), 0.82, 0.4)
        }
        // A glacier's ice, over a grey rock's grain, and shining.
        (Ground::Rock, Soil::Ice) => (Some(&textures.granite), 0.42, 0.55),
        (Ground::Rock, Soil::Basalt) => (Some(&textures.granite), 0.8, 0.3),
        // Snow, white but for its shading (see `ground_vertex_color`).
        (Ground::Snow, _) => (None, 0.55, 0.35),
    }
}

/// The ground at `point` (x, height, z), where it faces `normal`.
fn classify(point: Vec3, normal: Vec3) -> Ground {
    let (snow_line, tree_line) = lines(point, 0.0);
    ground_of(
        point.y,
        snow_line,
        tree_line,
        normal,
        0.0,
        None,
        BEACH_HEIGHT,
    )
}

/// The snow line and the tree line over `point` (m), reaching up and down
/// along the ravines (see [`SNOW_LINE`] and [`TREE_LINE`]); `hollow` down
/// a gully (or, below 0, up a ridge) of a mountain across the sea, where
/// the snow lies on lower and the forest climbs higher.
fn lines(point: Vec3, hollow: f32) -> (f32, f32) {
    let ground = Vec2::new(point.x, point.z);
    (
        SNOW_LINE + (fbm(ground / 90.0, 2) - 0.5) * 2.0 * SNOW_REACH - SNOW_IN_GULLIES * hollow,
        TREE_LINE
            + (fbm(ground / 70.0 + 9.0, 2) - 0.5) * 2.0 * TREE_LINE_REACH
            + TREES_IN_GULLIES * hollow,
    )
}

/// How much lower the snow lies down a gully (m), and how much higher the
/// forest climbs it (and on a ridge, the other way).
const SNOW_IN_GULLIES: f32 = 120.0;
const TREES_IN_GULLIES: f32 = 70.0;
/// On the mountains across the sea, faces steeper than this (the normal's
/// height) are rock even under the lines: only sheer ones, the grid there
/// being too coarse for the steepness of each triangle to tell.
const MOUNTAIN_CLIFF_NORMAL_Y: f32 = 0.45;
/// How a gully or a ridge shows in the grid of a mountain: how far a point
/// lies under (or over) the middle of its neighbours, for the spacing.
const HOLLOW_SCALE: f32 = 0.8;

/// For each point of the grid (by rows), on the mountains across the sea
/// (`mountain`), how far it lies down a gully, up to 1, or up on a ridge,
/// down to -1: how far under the middle of its neighbours (see
/// [`Terrain::hollow`]).
fn hollows(xs: &[f32], zs: &[f32], heights: &[f32], mountain: &[f32]) -> Vec<f32> {
    let (width, depth) = (xs.len(), zs.len());
    (0..depth)
        .flat_map(|j| (0..width).map(move |i| (i, j)))
        .map(|(i, j)| {
            let index = j * width + i;
            if mountain[index] <= 0.0 || i == 0 || j == 0 || i + 1 == width || j + 1 == depth {
                return 0.0;
            }
            let at = |i: usize, j: usize| heights[j * width + i];
            let under =
                (at(i - 1, j) + at(i + 1, j) + at(i, j - 1) + at(i, j + 1)) / 4.0 - at(i, j);
            let spacing = (xs[i + 1] - xs[i - 1] + zs[j + 1] - zs[j - 1]) / 4.0;
            (under / spacing * HOLLOW_SCALE * 4.0).clamp(-1.0, 1.0) * mountain[index]
        })
        .collect()
}

/// What a piece of ground is drawn as: its kind and, on grass in a field
/// of flowers, the flowers.
type Look = (Ground, Option<FlowerKind>);

/// The pieces of a triangle of the grid (see [`Terrain::cut`]): at most
/// six, each with its look and its corners as weights of the triangle's.
type Pieces = [Option<(Look, [Vec3; 3])>; 6];

/// How many times [`Terrain::border`] halves an edge looking for a border
/// along it: to within a 32nd of it.
const BORDER_STEPS: u32 = 5;
/// How much more or less steep than it is the ground is taken to be here
/// and there (of the upward part of its normal), so the rock of the steep
/// faces ends raggedly, not along a contour.
const CLIFF_RAGGED: f32 = 0.05;

/// How much the ground faces up at each point of the grid (`xs` by `zs`,
/// `heights` by rows): the upward part of its normal, from the points
/// either side of it, as the meshes' normals are.
fn ups(xs: &[f32], zs: &[f32], heights: &[f32]) -> Vec<f32> {
    let (width, depth) = (xs.len(), zs.len());
    let position = |i: usize, j: usize| Vec3::new(xs[i], heights[j * width + i], zs[j]);
    (0..depth)
        .flat_map(|j| (0..width).map(move |i| (i, j)))
        .map(|(i, j)| {
            let (left, right) = (i.saturating_sub(1), (i + 1).min(width - 1));
            let (back, front) = (j.saturating_sub(1), (j + 1).min(depth - 1));
            let along_x = position(right, j) - position(left, j);
            let along_z = position(i, front) - position(i, back);
            along_z.cross(along_x).normalize().y
        })
        .collect()
}

/// Whether a world-space point `(x, z)` on a `Soil::Lunar` circuit lies inside
/// the Earth realm (the main western and central sector containing the start
/// line and space center, west of the two interdimensional portals at
/// `(764, -430)` and `(658, -300)`).
pub fn is_earth_realm(point: Vec2) -> bool {
    let t = ((point.y + 430.0) / 130.0).clamp(0.0, 1.45);
    let boundary_x = 764.0 - 106.0 * t;
    point.x < boundary_x
}

/// What the look of the ground at a point turns on but the way it faces:
/// how high it is, the snow line and the tree line over it, and the flowers
/// it is in, if grass.
#[derive(Clone, Copy)]
struct Site {
    height: f32,
    snow_line: f32,
    tree_line: f32,
    flowers: Option<FlowerKind>,
    /// How much of it is mountain across the sea.
    mountain: f32,
    /// Whether it is turf, grass steeper than elsewhere: how steep (see
    /// [`Turf::steepest`]).
    turf: Option<f32>,
    /// Under how high the ground is sand: a beach's height, or, on turf that
    /// goes down to the water (see [`Turf::banks`]), just under it.
    beach: f32,
    /// How much its ground faces up (the upward part of its normal,
    /// smoothed over the grid), a little more or less here and there, so
    /// the rock of the steep faces does not end along a contour.
    up: f32,
    /// Whether this point lies on the Moon's airless regolith (no grass or snow).
    lunar: bool,
    /// What its ground was painted as by hand, if anything (see
    /// [`super::sculpt::Paint`]).
    painted: Option<Ground>,
}

/// What the look of the ground at `p` (x, height, z) turns on but the way
/// it faces, where the grass is in `flowers` and is `turf`, `hollow` down a
/// gully of a mountain across the sea and `mountain` its share of it.
#[allow(clippy::too_many_arguments)]
fn site(
    p: Vec3,
    soil: Soil,
    flowers: Option<FlowerKind>,
    turf: &[Turf],
    hollow: f32,
    mountain: f32,
    up: f32,
    painted: Option<Ground>,
) -> Site {
    let (snow_line, tree_line) = lines(p, hollow);
    let ground = Vec2::new(p.x, p.z);
    let turf = turf
        .iter()
        .find(|turf| ground.distance(turf.center) < turf.radius);
    Site {
        height: p.y,
        snow_line,
        tree_line,
        flowers,
        mountain,
        turf: turf.map(|turf| turf.steepest),
        beach: if turf.is_some_and(|turf| turf.banks) {
            SEA_LEVEL - BANK_UNDER
        } else {
            BEACH_HEIGHT
        },
        up: up + CLIFF_RAGGED * 2.0 * (fbm(ground / 13.0 + Vec2::splat(5.0), 2) - 0.5),
        lunar: soil == Soil::Lunar && !is_earth_realm(ground),
        painted,
    }
}

/// How many shares of the work each thread has, on the average (see
/// [`on_cores`]).
const SHARES: usize = 8;

/// `work` done over `items` on at most `threads` threads, some shares of them
/// each, its results in order. On the web there are no threads: all on
/// one.
pub(super) fn on_cores<T: Sync, R: Send>(
    items: &[T],
    threads: usize,
    work: impl Fn(&[T]) -> Vec<R> + Sync,
) -> Vec<R> {
    if cfg!(target_arch = "wasm32") || threads <= 1 {
        return work(items);
    }
    // In many more shares than threads, each thread taking the next as it is
    // done with one: some cost far more than others (the ground by the road
    // than that far off), and all would wait for whoever had the worst.
    let parts: Vec<&[T]> = items
        .chunks(items.len().div_ceil(threads * SHARES).max(1))
        .collect();
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.min(parts.len()))
            .map(|_| {
                scope.spawn(|| {
                    std::iter::from_fn(|| {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        parts.get(index).map(|part| (index, work(part)))
                    })
                    .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut done: Vec<_> = workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("el cálculo del terreno no falla"))
            .collect();
        done.sort_unstable_by_key(|&(index, _)| index);
        done.into_iter().flat_map(|(_, part)| part).collect()
    })
}

/// What the ground at `site` is drawn as: by its smoothed slope, so the
/// borders of the cliffs run smoothly too, as the others do.
/// Drawn as `style` says on a circuit split between the Earth and the Moon
/// (see [`Terrain::meshes_as`]): its ground all of one realm.
fn look(site: &Site, style: Option<Realm>) -> Look {
    let mut ground = ground_of(
        site.height,
        site.snow_line,
        site.tree_line,
        Vec3::Y * site.up,
        site.mountain,
        site.turf,
        site.beach,
    );
    let lunar = style.map_or(site.lunar, |style| style == Realm::Moon);
    if lunar && ground != Ground::Rock {
        ground = Ground::Sand;
    }
    if let Some(painted) = site.painted {
        ground = painted;
    }
    let flowers = if ground == Ground::Grass {
        site.flowers
    } else {
        None
    };
    (ground, flowers)
}

/// How far `point` is inside the triangle `corners` (x, z): the least of
/// its barycentric weights, below 0 outside.
fn inside(point: Vec2, [p, q, r]: [Vec2; 3]) -> f32 {
    let area = (q - p).perp_dot(r - p);
    if area.abs() < 1e-6 {
        return f32::MIN;
    }
    let u = (q - point).perp_dot(r - point) / area;
    let v = (r - point).perp_dot(p - point) / area;
    u.min(v).min(1.0 - u - v)
}

/// The ground `height` m up, under the snow line and the tree line there,
/// where it faces `normal`; on a mountain across the sea (`mountain` over
/// a half), by the lines alone, but for sheer faces: snow however steep,
/// and forest up to the tree line; on `turf`, grass up to as steep as it
/// says (see [`Turf::steepest`]); sand under `beach`.
fn ground_of(
    height: f32,
    snow_line: f32,
    tree_line: f32,
    normal: Vec3,
    mountain: f32,
    turf: Option<f32>,
    beach: f32,
) -> Ground {
    let (snow_normal, cliff_normal) = if mountain > 0.5 {
        (0.0, MOUNTAIN_CLIFF_NORMAL_Y)
    } else if let Some(steepest) = turf {
        (SNOW_NORMAL_Y, steepest)
    } else {
        (SNOW_NORMAL_Y, CLIFF_NORMAL_Y)
    };
    if height > snow_line && normal.y > snow_normal {
        Ground::Snow
    } else if normal.y < cliff_normal || height > tree_line {
        Ground::Rock
    } else if height < beach {
        Ground::Sand
    } else {
        Ground::Grass
    }
}

/// Lo que da forma al terreno de una pista.
struct Shaper<'a> {
    track: &'a Track,
    scenery: &'a Scenery,
    lap: f32,
    /// Alturas de la carretera repartidas por el circuito, para un campo
    /// suave que no tenga escalones entre tramos a distinta altura.
    road_field: Vec<(Vec2, f32)>,
    /// En una isla, la costa: un polígono alrededor del circuito, y la caja
    /// que lo contiene.
    shore: Option<(Vec<Vec2>, Vec2, Vec2)>,
    /// What the dams do to the ground round them.
    dams: Vec<DamGround>,
    /// And its tarns.
    tarns: Vec<LakeGround>,
}

impl<'a> Shaper<'a> {
    fn new(track: &'a Track, scenery: &'a Scenery) -> Self {
        let lap = track.lap_length();
        // (A city stands on its own ground, whatever goes over it: its
        // motorways are up on their bridges, not on hills.)
        let over_a_city = |along: f32| {
            scenery.soil == Soil::City
                && (scenery.bridges.iter()).any(|bridge| bridge.span.contains(along, lap))
        };
        let road_field = std::iter::once(track)
            .chain(track.side_roads())
            .flat_map(|road| {
                road.centerline()
                    .iter()
                    .zip(road.ground_elevations())
                    .enumerate()
                    .step_by(4)
                    .filter(|(index, _)| {
                        let along = road.lap_along_at(*index);
                        !aloft(scenery.bridges, along, lap) && !over_a_city(along)
                    })
                    .map(|(index, (&point, height))| {
                        let under = under_rampart(scenery, lap, road.lap_along_at(index));
                        (point, height - under)
                    })
            })
            .collect();
        let polygon: Option<Vec<Vec2>> = match scenery.coast {
            Coast::Sea(_) | Coast::Inland(_) => None,
            Coast::AroundTrack(margins) => Some(
                (0..track.sample_count())
                    .step_by(2)
                    .map(|index| {
                        let along = index as f32 * track.step_length();
                        track.offset_point(index, interpolate(margins, lap, along))
                    })
                    .collect(),
            ),
            Coast::Outline(points) | Coast::OutlineWithLakes(points, _) => {
                Some(closed_curve(points, SHORE_SPACING))
            }
        };
        let shore = polygon.map(|polygon| {
            let (min, max) = polygon.iter().fold(
                (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY)),
                |(min, max), &p| (min.min(p), max.max(p)),
            );
            (polygon, min, max)
        });
        Self {
            track,
            scenery,
            lap,
            road_field,
            shore,
            dams: scenery.dams.iter().map(DamGround::new).collect(),
            tarns: (scenery.tarns.iter())
                .map(|tarn| LakeGround::new(tarn.shore, tarn.level))
                .collect(),
        }
    }

    /// Distancia (con signo) a la costa: positiva tierra adentro.
    fn coast(&self, point: Vec2) -> f32 {
        match (&self.scenery.coast, &self.shore) {
            (Coast::Sea(waters) | Coast::Inland(waters), _) => waters.distance(point),
            (coast, Some((polygon, min, max))) => {
                // Lejos de la isla, basta con la distancia a la caja.
                let outside = (*min - point).max(point - *max).max(Vec2::ZERO);
                if outside.length() > 150.0 {
                    return -outside.length();
                }
                let sea = signed_distance(polygon, point);
                match coast {
                    Coast::OutlineWithLakes(_, lakes) => sea.min(lakes.distance(point)),
                    _ => sea,
                }
            }
            _ => unreachable!("una isla siempre tiene costa"),
        }
    }

    /// El terreno sin la carretera: playa, fondo del mar y colinas.
    /// (`land` is how far from the water it is, see [`Self::coast`]: it takes
    /// long to work out, and is needed more than once.)
    fn natural(&self, point: Vec2, land: f32) -> f32 {
        let shore = SEA_LEVEL - 4.0 + 5.6 * smoothstep(-30.0, 25.0, land);
        let hills = self.scenery.hills
            * (fbm(point / 160.0, 4) - 0.4).max(0.0)
            * smoothstep(10.0, 80.0, land);
        let dunes = self.scenery.dunes.map_or(0.0, |dunes| {
            dunes.height(point) * smoothstep(20.0, 90.0, land)
        });
        shore + hills + dunes
    }

    fn rocks(&self, point: Vec2) -> f32 {
        self.scenery
            .massifs
            .iter()
            .filter(|massif| !massif.climbed)
            .map(|massif| {
                let reach = point.distance(massif.center) / massif.radius;
                let shape = 1.0 - smoothstep(0.45, 1.0, reach);
                let rugged = 0.65 + 0.7 * fbm(point / 23.0 + massif.center / 100.0, 3);
                massif.height * shape * rugged
            })
            .fold(0.0, f32::max)
    }

    /// The slopes of the mountains the road climbs (see
    /// [`Massif::climbed`]): smooth, with broad tops, a little rough.
    fn slopes(&self, point: Vec2) -> f32 {
        self.scenery
            .massifs
            .iter()
            .filter(|massif| massif.climbed)
            .map(|massif| {
                let reach = point.distance(massif.center) / massif.radius;
                let shape = 1.0 - smoothstep(0.45, 1.0, reach);
                let rugged = 0.88 + 0.24 * fbm(point / 47.0 + massif.center / 100.0, 3);
                massif.height * shape * rugged
            })
            .fold(0.0, f32::max)
    }

    /// Those slopes, `slopes` metres high at `point`, carved (see
    /// [`super::scenery::Ravines`]): the more the higher, and as far as they
    /// are `free` of the road (0 to 1).
    fn carved(&self, point: Vec2, slopes: f32, free: f32) -> f32 {
        match self.scenery.ravines {
            Some(ravines) if slopes > 0.0 => {
                let much = free * smoothstep(2.0, 34.0, slopes);
                (slopes + much * ravines.height(point)).max(0.0)
            }
            _ => slopes,
        }
    }

    /// The ground at `point`, otherwise at `height`, levelled by the terraces
    /// there, as far as it is `free` of the road (0 to 1).
    fn terraced(&self, point: Vec2, height: f32, free: f32) -> f32 {
        self.scenery
            .terraces
            .iter()
            .fold(height, |height, terrace| {
                let away = point.distance(terrace.center);
                let reach = 1.0 - smoothstep(terrace.radius, terrace.radius + terrace.skirt, away);
                let level = terrace.height + terrace.tilt.dot(point - terrace.center);
                height.lerp(level, reach * free)
            })
    }

    /// The ground at `point` of the open pit round the water, if there is
    /// one, where it would otherwise be at `ground` (see [`pit_ground`]).
    /// (`land`, as in [`Self::natural`].)
    fn pit(&self, land: f32, ground: f32) -> f32 {
        match &self.scenery.pit {
            Some(pit) => pit_ground(pit, land, ground),
            None => ground,
        }
    }

    /// Altura de las paredes de roca junto a la carretera en un punto que
    /// está a `along` metros de la vuelta.
    fn cutting(&self, nearest: &Nearest, along: f32, point: Vec2) -> f32 {
        self.scenery
            .cuttings
            .iter()
            .filter(|cutting| (nearest.lateral > 0.0) == (cutting.side == Side::Left))
            .map(|cutting| {
                let inside = cutting.span.weight(along, self.lap, 30.0);
                // Una franja de roca de unos 40 m detrás del muro, con la cima llana.
                let distance = self.past_walls(nearest);
                let band = 1.0 - smoothstep(FLAT + 30.0, FLAT + 75.0, distance);
                // From the walls' foot, or a ledge past them.
                let ledge = smoothstep(FLAT - 0.5, FLAT + 4.0, distance - cutting.ledge);
                let foot = if cutting.ledge > 0.0 { ledge } else { 1.0 };
                let rugged = 0.75 + 0.5 * fbm(point / 17.0, 3);
                cutting.height * inside * band * foot * rugged
            })
            .fold(0.0, f32::max)
    }

    /// How far a point is from the road `nearest` it (m), as if its walls
    /// stood no farther from its middle than most tracks' do, where the
    /// ground is let go of the road ([`FLAT`]).
    fn past_walls(&self, nearest: &Nearest) -> f32 {
        nearest.distance - (self.track.wall() - WALL_DISTANCE).max(0.0)
    }

    /// The road nearest to `point` that the ground follows: not where the lap
    /// is up in the air ([`BridgeStyle::Aloft`]).
    fn nearest(&self, point: Vec2) -> Nearest {
        let nearest = self.track.nearest(point);
        let aloft = |here: &Nearest| aloft(self.scenery.bridges, self.track.along(here), self.lap);
        if !aloft(&nearest) {
            return nearest;
        }
        self.track
            .nearest_of(point, |here| !aloft(here))
            .unwrap_or(nearest)
    }

    /// As high as the ground may be at `point` for it not to come out through
    /// what carries the lap where the ground does not follow it
    /// ([`BridgeStyle::Aloft`]): just past where it leaves the ground, that is
    /// as high as there still, and the lap may be on its way down.
    fn highest_under_what_carries_the_lap(&self, point: Vec2) -> f32 {
        let carried = |bridge: &Bridge| bridge.style == BridgeStyle::Aloft;
        if !self.scenery.bridges.iter().any(carried) {
            return f32::MAX;
        }
        let nearest = self.track.nearest(point);
        if !aloft(self.scenery.bridges, self.track.along(&nearest), self.lap) {
            return f32::MAX;
        }
        let past = (nearest.distance - self.track.wall_at(nearest.index) - 3.0).max(0.0);
        self.track.height_beside(&nearest) - UNDER_ALOFT + past
    }

    /// Altura del terreno en un punto. `nearest` es la carretera más cercana,
    /// o `None` si está tan lejos que no importa.
    fn height_at(&self, point: Vec2, nearest: Option<&Nearest>) -> f32 {
        if self.scenery.soil == Soil::Floor {
            return self.floor(nearest);
        }
        if self.scenery.soil == Soil::Arena {
            return self.arena(nearest);
        }
        let mountains = self.scenery.mountains.height(point);
        let shore = self.coast(point);
        let natural = self.natural(point, shore);
        let Some(nearest) = nearest else {
            let slopes = self.carved(point, self.slopes(point), 1.0);
            let wild = natural + slopes + self.rocks(point) + mountains;
            let wild = self.terraced(point, wild, 1.0);
            let wild = self.pit(shore, wild);
            let height = self
                .dams
                .iter()
                .fold(wild, |height, dam| dam.shape(point, height, 1.0));
            let height =
                (self.tarns.iter()).fold(height, |height, tarn| tarn.shape(point, height, 1.0));
            return self.plunged(height + self.shaped(point));
        };
        let track = self.track;
        let along = track.along(nearest);
        let rock = self.rocks(point).max(self.cutting(nearest, along, point));
        let distance = self.past_walls(nearest);
        // (Under a jump, the ground it was built on.)
        // Under a rampart, well under its deck: the crest of its ridge.
        let under = under_rampart(self.scenery, self.lap, along);
        let road = track.height_beside(nearest) - track.jump_beside(nearest) - UNDER_ROAD - under;
        let mut blend = smoothstep(FLAT + 10.0, FLAT + 170.0, distance);
        if under > 0.0 {
            // Its ridge falls away steeply, from just past its foot.
            let (from, to) = RIDGE;
            let falls = smoothstep(track.wall() + from, track.wall() + to, nearest.distance);
            blend = blend.lerp(falls, (under / rampart::DEPTH).min(1.0));
        }
        if self.shore.is_some() || matches!(self.scenery.coast, Coast::Inland(_)) {
            // En una isla la costa está cerca: el terreno baja hasta el mar
            // en cuanto se pasan los muros. Inland, so it does to the rivers
            // and lakes.
            let to_sea = smoothstep(35.0, 0.0, shore);
            blend = blend.max(to_sea * smoothstep(FLAT, FLAT + 6.0, distance));
        }
        // (Where it is not all of it natural: that field takes long.)
        let mut land = if blend < 1.0 {
            let away = smoothstep(FLAT, FLAT + 25.0, distance);
            let around_road = match away {
                0.0 => road,
                _ => road.lerp(road_height_field(&self.road_field, point), away),
            };
            around_road.lerp(natural, blend)
        } else {
            natural
        };
        // La roca sube a pico justo detrás de los muros. En los túneles,
        // algo más lejos: la rejilla del terreno es más gruesa que el hueco
        // entre la pared y la roca, y sus triángulos asomarían dentro.
        // A mine's excavation has no walls of its own past the bikes' (see
        // `cavern`): the rock keeps clear of them all the way to its mouths.
        let excavation = self.scenery.excavation();
        let past = if excavation.is_some() { 20.0 } else { 0.0 };
        let tunnel = self
            .scenery
            .tunnels
            .iter()
            .map(|tunnel| span(tunnel.from - past, tunnel.to + past).weight(along, self.lap, 20.0))
            .fold(0.0, f32::max);
        // A hall wider than the road keeps the rock that much further off.
        let wide =
            excavation.map_or(0.0, |halls| excavation_width(halls, self.lap, along)) * tunnel;
        let rise = smoothstep(FLAT, FLAT + 4.0, distance).lerp(
            smoothstep(FLAT + 4.0 + wide, FLAT + 8.0 + wide, distance),
            tunnel,
        );
        // On a mountain the road climbs, the ground beside it is cut into
        // the mountainside or built up to the road a little way past the
        // walls; round a tunnel through it, as steeply as the rock.
        // (Its ravines begin well away from it: a crest between two ways of
        // a split would be a spike.)
        let free = smoothstep(FLAT + 12.0, FLAT + 70.0, distance);
        let slopes = self.carved(point, self.slopes(point), free);
        if slopes > 0.0 {
            // Along a city's street, only past the buildings beside it.
            let street = STREET_SHELF
                * (self.scenery.paved.iter())
                    .map(|street| span(street.from, street.to).weight(along, self.lap, 25.0))
                    .fold(0.0, f32::max);
            let from = FLAT + street + (4.0 + wide) * tunnel;
            let to = (FLAT + street + SLOPE_REACH).lerp(FLAT + 8.0 + wide, tunnel);
            let side = road.lerp(natural + slopes, smoothstep(from, to, distance));
            land = land.lerp(side, smoothstep(0.0, 10.0, slopes));
        }
        let mut height = land + rock * rise + mountains;
        // Explanadas para los edificios grandes, más allá de los muros.
        height = self.terraced(point, height, smoothstep(FLAT, FLAT + 8.0, distance));
        // An open pit round the water: its benches and the spoil round its
        // rim, cut away just past the road's verges.
        let pitted = self.pit(shore, height);
        height = height.lerp(pitted, smoothstep(FLAT, FLAT + 12.0, distance));
        // Bajo los puentes, el terreno sigue su forma natural (el mar de la
        // ría), siempre por debajo del tablero.
        let bridge = over_some(self.scenery.bridges, along, self.lap, 15.0, |style| {
            !matches!(style, BridgeStyle::Rampart | BridgeStyle::Aloft)
        });
        if bridge > 0.0 {
            let wild = natural + self.slopes(point) + self.rocks(point) + mountains;
            let wild = self.pit(shore, wild);
            // Near the bridge, that is: further off, the ground as anywhere
            // else, so that cliffs may rise beside a long bridge over a
            // river (as statues either side of a causeway).
            let near = 1.0 - smoothstep(BRIDGE_REACH.0, BRIDGE_REACH.1, distance);
            // Nor does a mountain made for the road have any beside the
            // viaduct over its gorge.
            let gorge = self.scenery.massifs.iter().any(|massif| massif.climbed)
                && over_some(self.scenery.bridges, along, self.lap, 15.0, |style| {
                    style == BridgeStyle::Viaduct
                }) > 0.0;
            height = match self.scenery.sunken {
                // Under the sea, its floor all the way: a road that climbs
                // through the water has no hill beside it.
                sunken if sunken.is_some() || gorge => {
                    let free = smoothstep(FLAT, FLAT + 8.0, distance);
                    let floor = self.terraced(point, wild, free);
                    height.lerp(floor.lerp(floor.min(road - 2.5), near), bridge)
                }
                _ => height.lerp(wild.min(road - 2.5), bridge * near),
            };
        }
        // A dam's river, the gorge round it and its lake: past the walls,
        // and under its crest, which the dam covers.
        for dam in &self.dams {
            let free = smoothstep(FLAT, FLAT + 5.0, distance)
                .max(dam.crest.weight(along, self.lap, CREST_FADE));
            height = dam.shape(point, height, free);
        }
        for tarn in &self.tarns {
            height = tarn.shape(point, height, smoothstep(FLAT, FLAT + 5.0, distance));
        }
        // As shaped by hand, past the walls (see `super::sculpt`).
        self.plunged(height + self.shaped(point) * sculpt_reach(distance))
    }

    /// The ground's height, or how far down it goes under a sea of clouds:
    /// that has no bed.
    fn plunged(&self, height: f32) -> f32 {
        match self.scenery.water {
            Water::Clouds if height < SEA_LEVEL => SEA_LEVEL + (height - SEA_LEVEL) * PLUNGE,
            _ => height,
        }
    }

    /// How much higher the ground was shaped by hand at `point`.
    fn shaped(&self, point: Vec2) -> f32 {
        self.scenery.sculpt.map_or(0.0, |sculpt| sculpt.at(point))
    }
}

impl Shaper<'_> {
    /// Indoors (see [`Soil::Floor`]), the floor: flat all over the room, but
    /// for following a road that lies on it a little way past its walls,
    /// just under its asphalt, so that a bump of the road (where it eases
    /// into a ramp) does not sink into it; where the road banks raised, as
    /// it would lie level (its inside stays down, and its outside stands on
    /// supports: see [`crate::track::Banking::raised`]). What runs over it,
    /// on furniture or on pillars, is a bridge, under which it stays flat.
    fn floor(&self, nearest: Option<&Nearest>) -> f32 {
        let floor = BASE_ELEVATION - UNDER_ROAD;
        let Some(nearest) = nearest else {
            return floor;
        };
        let along = self.track.along(nearest);
        let on_a_bridge = self
            .scenery
            .bridges
            .iter()
            .any(|bridge| bridge.span.contains(along, self.lap));
        if on_a_bridge || nearest.road != 0 {
            return floor;
        }
        let road = self.track.level_beside(nearest) - UNDER_ROAD;
        floor.lerp(road, 1.0 - smoothstep(FLAT, FLAT + 6.0, nearest.distance))
    }

    /// In a stadium (see [`Soil::Arena`]), its floor: flat, but heaped up
    /// under the track where it climbs, and where a bend banks, as wide as
    /// the track and as steep down its sides as earth stands. Under a
    /// bridge it stays flat. (The mounds its jumps are, the road draws
    /// itself, with their flanks.)
    fn arena(&self, nearest: Option<&Nearest>) -> f32 {
        let floor = BASE_ELEVATION - UNDER_ROAD;
        let Some(nearest) = nearest else {
            return floor;
        };
        let along = self.track.along(nearest);
        let on_a_bridge =
            (self.scenery.bridges.iter()).any(|bridge| bridge.span.contains(along, self.lap));
        if on_a_bridge {
            return floor;
        }
        let road = self.track.height_beside(nearest)
            - self.track.jump_beside(nearest)
            - UNDER_ROAD
            - ARENA_UNDER;
        let top = self.track.road(nearest.road).wall_at(nearest.index) + ARENA_VERGE;
        let foot = top + ((road - floor).abs() * ARENA_SLOPE).max(1.0);
        floor.lerp(road, 1.0 - smoothstep(top, foot, nearest.distance))
    }
}

/// How far past a track's walls the top of the earth heaped under it goes in
/// a stadium (m): a grid's cell or so, for it to be up everywhere under the
/// track; and how far out its side goes for each metre it stands.
const ARENA_VERGE: f32 = 2.0;
const ARENA_SLOPE: f32 = 1.1;
/// How much further under the track than elsewhere the ground is (m): its
/// grid cuts straight across where a bend eases into its bank.
const ARENA_UNDER: f32 = 0.11;

/// Whether the lap is up in the air `along` it, on what a theme makes (see
/// [`super::scenery::BridgeStyle::Aloft`]).
fn aloft(bridges: &[Bridge], along: f32, lap: f32) -> bool {
    (bridges.iter())
        .any(|bridge| bridge.style == BridgeStyle::Aloft && bridge.span.contains(along, lap))
}

/// How far under the road the ground lies `along` the lap where the road
/// runs along the top of a rampart (m; see
/// [`super::scenery::BridgeStyle::Rampart`]): the crest of a ridge, uneven;
/// 0 elsewhere, and at the rampart's ends, where the ground comes up to it.
fn under_rampart(scenery: &Scenery, lap: f32, along: f32) -> f32 {
    let on = over_some(scenery.bridges, along, lap, rampart::RISES_OVER, |style| {
        style == BridgeStyle::Rampart
    });
    if on == 0.0 {
        return 0.0;
    }
    let uneven = 2.0 * fbm(Vec2::new(along / 45.0, 7.5), 2) - 1.0;
    on * (rampart::DEPTH + rampart::DEPTH_VARIES * uneven)
}

/// The colour of a room's floorboards at `p` (linear RGBA), over their
/// texture: a little lighter or darker here and there, as a floor worn and
/// lit unevenly.
fn floor_vertex_color(p: Vec3) -> [f32; 4] {
    let v = 0.9 + 0.12 * (fbm(Vec2::new(p.x, p.z) / 60.0, 2) - 0.5);
    [v, v, v, 1.0]
}

/// The colour of the earth on a stadium's floor at `p` (linear RGBA), over
/// the sand's texture: a little drier and paler than what is ridden on, in
/// patches, marked by the rollers that laid it, up and down the floor; damper
/// down the sides of its mounds.
fn arena_vertex_color(p: Vec3, normal: Vec3) -> [f32; 4] {
    let at = Vec2::new(p.x, p.z);
    let patches = smoothstep(0.35, 0.7, fbm(at / 14.0, 3));
    let rolled = 0.05 * (at.x * std::f32::consts::TAU / ROLLER).sin();
    let steep = smoothstep(0.02, 0.3, 1.0 - normal.y);
    let shade = (0.92 + 0.3 * patches + rolled) * (1.0 - 0.28 * steep);
    let [r, g, b, a] = ARENA_EARTH.to_linear().to_f32_array();
    // (Over the mean colour of the texture.)
    [shade * r / 0.55, shade * g / 0.48, shade * b / 0.36, a]
}

/// The earth of a stadium's floor, and how wide the machine that rolls it is
/// (m).
const ARENA_EARTH: Color = Color::srgb(0.43, 0.315, 0.215);
const ROLLER: f32 = 9.0;

/// The ground of an open pit `land` metres from the water (see [`Pit`]),
/// where it would otherwise be at `ground`: under the water as it was; then,
/// from just above the water, bench above bench, each face steep, up to the
/// rim; past it, the spoil heaped round the rim slopes down to the ground
/// round about, or, cut into higher ground, the benches go on up into it.
fn pit_ground(pit: &Pit, land: f32, ground: f32) -> f32 {
    if land < 0.0 {
        return ground;
    }
    let pitch = pit.tread + pit.step * PIT_FACE;
    let width = pit.benches as f32 * pitch;
    let foot = SEA_LEVEL + PIT_FOOT;
    if land < width {
        let bench = (land / pitch).floor();
        let up = smoothstep(0.0, pit.step * PIT_FACE, land - bench * pitch);
        return foot + (bench + up) * pit.step;
    }
    let rim = foot + pit.benches as f32 * pit.step;
    if ground > rim {
        // Cut into higher ground, the benches go on up into it.
        let bench = (land / pitch).floor();
        let up = smoothstep(0.0, pit.step * PIT_FACE, land - bench * pitch);
        return (foot + (bench + up) * pit.step).min(ground);
    }
    rim.lerp(ground, smoothstep(width, width + pit.spoil, land))
}

/// El valor en `along` de una función a trozos dada por pares (metros desde
/// la meta, valor) a lo largo de una vuelta de `lap` metros.
pub fn interpolate(points: &[(f32, f32)], lap: f32, along: f32) -> f32 {
    let along = along.rem_euclid(lap);
    let n = points.len();
    let after = points.iter().position(|&(at, _)| at > along).unwrap_or(n);
    // Antes del primer punto y después del último se enlaza con la vuelta
    // anterior o la siguiente.
    let (a, b) = match after {
        0 => ((points[n - 1].0 - lap, points[n - 1].1), points[0]),
        _ if after == n => (points[n - 1], (points[0].0 + lap, points[0].1)),
        _ => (points[after - 1], points[after]),
    };
    let t = ((along - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
    a.1.lerp(b.1, t)
}

/// Distancia con signo de un punto a un polígono cerrado: positiva dentro.
pub fn signed_distance(polygon: &[Vec2], point: Vec2) -> f32 {
    let mut distance = f32::INFINITY;
    let mut inside = false;
    let n = polygon.len();
    for i in 0..n {
        let (a, b) = (polygon[i], polygon[(i + 1) % n]);
        let ab = b - a;
        let t = ((point - a).dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
        distance = distance.min(point.distance(a + ab * t));
        if (a.y > point.y) != (b.y > point.y)
            && point.x < a.x + (point.y - a.y) / (b.y - a.y) * (b.x - a.x)
        {
            inside = !inside;
        }
    }
    if inside { distance } else { -distance }
}

/// Media de las alturas de la carretera ponderada por cercanía: suave en
/// todas partes y casi igual a la carretera cerca de ella.
fn road_height_field(road_field: &[(Vec2, f32)], point: Vec2) -> f32 {
    let (mut sum, mut weights) = (0.0, 0.0);
    for &(at, height) in road_field {
        let weight = 1.0 / (at.distance_squared(point) + 100.0).powi(2);
        sum += weight * height;
        weights += weight;
    }
    sum / weights
}

/// Where the rock's texture lies on a face of it at `p`, facing `face` (m).
fn warped_rock(p: Vec3, face: Vec3) -> Vec2 {
    // Continuous 3D domain warp based on world coordinates before projection.
    // Warping in 3D breaks world-elevation synchronicity and introduces
    // natural undulating strata following the mountain curvature.
    let warp_x = fbm(Vec2::new(p.z * 0.022 + 13.0, p.y * 0.032 - 7.0), 3) - 0.5;
    let warp_y = fbm(Vec2::new(p.x * 0.025 - 29.0, p.z * 0.025 + 41.0), 3) - 0.5;
    let warp_z = fbm(Vec2::new(p.x * 0.022 + 37.0, p.y * 0.032 + 19.0), 3) - 0.5;
    let warped_p = p + Vec3::new(warp_x * 9.0, warp_y * 7.5, warp_z * 9.0);

    let proj = rock_projection(warped_p, face);

    // Apply 14-degree geological dip angle so rock layers follow a realistic tilt
    let dip_angle = 0.244f32;
    let cos_dip = dip_angle.cos();
    let sin_dip = dip_angle.sin();
    let tilted_u = proj.x * cos_dip - proj.y * sin_dip;
    let tilted_v = proj.x * sin_dip + proj.y * cos_dip;

    let micro_warp = Vec2::new(
        fbm(Vec2::new(tilted_u, tilted_v) * 0.05, 2) - 0.5,
        fbm(Vec2::new(tilted_v + 50.0, tilted_u - 30.0) * 0.05, 2) - 0.5,
    ) * 2.5;

    Vec2::new(tilted_u + micro_warp.x, tilted_v + micro_warp.y)
}

/// Coordenadas de una rejilla en un eje: cada `FINE_SPACING` m entre `from` y
/// `to`, y por fuera celdas cada vez mayores hasta `EXTENT` m de `center`.
fn axis(from: f32, to: f32, center: f32) -> Vec<f32> {
    let mut before = Vec::new();
    let (mut at, mut step) = (from, FINE_SPACING);
    while at > center - EXTENT {
        step = (step * COARSE_GROWTH).min(COARSEST);
        at -= step;
        before.push(at);
    }
    before.reverse();
    let fine = ((to - from) / FINE_SPACING).ceil() as usize;
    let mut coordinates = before;
    coordinates.extend((0..=fine).map(|i| from + i as f32 * FINE_SPACING));
    let (mut at, mut step) = (*coordinates.last().expect("hay coordenadas"), FINE_SPACING);
    while at < center + EXTENT {
        step = (step * COARSE_GROWTH).min(COARSEST);
        at += step;
        coordinates.push(at);
    }
    coordinates
}

/// One of the `values` kept for each point of the grid of `xs` by `zs`, by
/// rows, at a point between them (interpolated).
pub(super) fn between(xs: &[f32], zs: &[f32], values: &[f32], point: Vec2) -> f32 {
    let (i, tx) = locate(xs, point.x);
    let (j, tz) = locate(zs, point.y);
    let at = |i: usize, j: usize| values[j * xs.len() + i];
    let bottom = at(i, j).lerp(at(i + 1, j), tx);
    let top = at(i, j + 1).lerp(at(i + 1, j + 1), tx);
    bottom.lerp(top, tz)
}

/// Celda de la rejilla que contiene `value` y la posición dentro de ella (0..1).
fn locate(axis: &[f32], value: f32) -> (usize, f32) {
    let value = value.clamp(axis[0], axis[axis.len() - 1]);
    let i = axis
        .partition_point(|&a| a <= value)
        .clamp(1, axis.len() - 1)
        - 1;
    (i, (value - axis[i]) / (axis[i + 1] - axis[i]))
}

/// The verges beside every road of `track` (see [`Verge`]): on both sides of
/// each, out from its curbs to [`FLAT`], but not on the lap's bridges and in
/// its tunnels, which have decks and walkways there, nor where another road
/// (or another stretch of the same one) is nearer.
fn verges(track: &Track, scenery: &Scenery) -> Vec<Verge> {
    let lap = track.lap_length();
    let mut verges = Vec::new();
    for number in 0..=track.side_roads().len() {
        let road = track.road(number);
        let (count, step) = (road.sample_count(), road.step_length());
        let inner = road.half_width() + CURB_WIDTH;
        if inner >= FLAT {
            continue;
        }
        let strips = ((FLAT - inner) / VERGE_STRIP).ceil() as usize;
        let lateral = |k: usize| inner + (FLAT - inner) * k as f32 / strips as f32;
        let at = |index: usize, lateral: f32| {
            track.surface_point_on(number, index, lateral) + Vec3::Y * (SURFACE_Y - VERGE_UNDER)
        };
        // Whether the road nearest `point` (at its level) is this stretch of
        // this one, `index` of it, and is so at least `within` m off.
        let own = |point: Vec3, index: usize, within: f32| {
            let nearest = track.nearest_at(Vec2::new(point.x, point.z), point.y);
            let apart = nearest.index.abs_diff(index);
            let apart = match road.is_closed() {
                true => apart.min(count - apart),
                false => apart,
            };
            (nearest.road == number && apart as f32 * step <= 2.0 * FLAT)
                || nearest.distance >= within
        };
        for index in 0..road.segment_count() {
            let along = road.lap_along_at(index);
            let covered = number == 0
                && scenery
                    .tunnels
                    .iter()
                    .chain(scenery.bridges.iter().map(|bridge| &bridge.span))
                    .any(|span| span.contains(along, lap));
            if covered {
                continue;
            }
            let band = super::road::arcade_band(index as f32 * step) as u8;
            let next = (index + 1) % count;
            for side in [1.0, -1.0] {
                for k in 0..strips {
                    let (a, b) = (side * lateral(k), side * lateral(k + 1));
                    let corners = [at(index, a), at(next, a), at(index, b), at(next, b)];
                    let middle = corners.iter().sum::<Vec3>() / 4.0;
                    // The nearest road at its middle this one, and none's
                    // asphalt under its corners.
                    let clear = own(middle, index, f32::INFINITY)
                        && corners.iter().all(|&corner| own(corner, index, inner));
                    if !clear {
                        continue;
                    }
                    let edge = (k + 1 == strips).then(|| {
                        let out = (corners[2] - corners[0]) * Vec3::new(1.0, 0.0, 1.0);
                        out.normalize_or_zero()
                    });
                    verges.push(Verge {
                        corners,
                        beside: at(index, 0.0),
                        band,
                        edge,
                    });
                }
            }
        }
    }
    verges
}

/// The top of a column of the ground's blocks, before it is merged with
/// its neighbours' (see [`merge_tops`]).
struct Top {
    /// How big its blocks are (m).
    block: f32,
    /// Its corner (x, z), in blocks of its size from the world's origin.
    cell: IVec2,
    /// Its height, and its colour.
    top: f32,
    color: [f32; 4],
}

/// The tops of the columns of blocks `tops` added to `builder`, those side
/// by side of the same size, at the same height and of the same colour
/// merged into as few rectangles as a greedy sweep finds: row by row, each
/// top not yet taken grown along its row as far as the same go on, then
/// down as far as the whole run of the next row is the same. With the
/// colours cut to a few shades, most of the tops far from the roads go into
/// a few big quads.
fn merge_tops(mut tops: Vec<Top>, builder: &mut Builder) {
    tops.sort_by(|a, b| {
        a.block
            .total_cmp(&b.block)
            .then(a.cell.y.cmp(&b.cell.y))
            .then(a.cell.x.cmp(&b.cell.x))
    });
    let same = |a: &Top, b: &Top| a.top == b.top && a.color == b.color;
    let mut taken = vec![false; tops.len()];
    let mut start = 0;
    while start < tops.len() {
        // The tops of one size of blocks.
        let block = tops[start].block;
        let end = start + tops[start..].partition_point(|top| top.block == block);
        let index_at: std::collections::HashMap<IVec2, usize> = (start..end)
            .map(|index| (tops[index].cell, index))
            .collect();
        let free = |cell: IVec2, first: &Top, taken: &[bool]| match index_at.get(&cell) {
            Some(&index) => !taken[index] && same(&tops[index], first),
            None => false,
        };
        for index in start..end {
            if taken[index] {
                continue;
            }
            let first = &tops[index];
            let mut wide = 1;
            while free(first.cell + IVec2::new(wide, 0), first, &taken) {
                wide += 1;
            }
            let mut long = 1;
            while (0..wide).all(|dx| free(first.cell + IVec2::new(dx, long), first, &taken)) {
                long += 1;
            }
            for dz in 0..long {
                for dx in 0..wide {
                    taken[index_at[&(first.cell + IVec2::new(dx, dz))]] = true;
                }
            }
            let low = first.cell.as_vec2() * block;
            let high = (first.cell + IVec2::new(wide, long)).as_vec2() * block;
            let at = |x: f32, z: f32| Vec3::new(x, first.top, z);
            voxel_quad(
                builder,
                [
                    at(low.x, low.y),
                    at(low.x, high.y),
                    at(high.x, low.y),
                    at(high.x, high.y),
                ],
                Vec3::Y,
                [first.color; 4],
            );
        }
        start = end;
    }
}

/// How light the sides of the ground's blocks are, by the way they face,
/// against their tops, as a voxel world shades them whatever the sun: the
/// east and the south a little darker, the west and the north more.
fn side_light(facing: Vec3) -> f32 {
    if facing.x > 0.5 {
        0.82
    } else if facing.x < -0.5 {
        0.62
    } else if facing.z > 0.5 {
        0.74
    } else {
        0.56
    }
}

/// How much lighter and darker the grass beside an arcade road is in its two
/// bands (see [`VoxelGrid::bands`]): far enough apart to tell them apart as
/// the curbs' stripes go by, cut to a few shades.
const ARCADE_GREENS: [f32; 2] = [1.22, 0.8];

/// The earth of the sides of the blocks of grass (linear).
const VOXEL_EARTH: [f32; 4] = [0.16, 0.09, 0.05, 1.0];

/// A quad of the blocks: `corners` two along one edge, then the two across
/// from them, facing `normal`, each corner its colour.
fn voxel_quad(builder: &mut Builder, corners: [Vec3; 4], normal: Vec3, colors: [[f32; 4]; 4]) {
    let [a, b, c, _] = corners;
    let order: [usize; 6] = if (b - a).cross(c - a).dot(normal) >= 0.0 {
        [0, 1, 2, 2, 1, 3]
    } else {
        [0, 2, 1, 2, 3, 1]
    };
    builder.quad(corners, normal, colors, order);
}

/// How light the foot of a block's side is against its top edge (see
/// [`side_light`]): its ambient occlusion.
const VOXEL_FOOT: f32 = 0.5;

/// A number from 0 to 1 for a block, the same for it every time.
/// The hues of the rock drawn as voxels (see [`rock_stratum`]), each as
/// light as the rest: greys warm and cool, ochre, orange, a red sandstone, a
/// pale limestone, and the green of moss and scrub on its ledges.
const ROCK_HUES: [[f32; 3]; 6] = [
    [0.94, 0.98, 1.1],
    [1.04, 1.0, 0.94],
    [1.3, 1.0, 0.58],
    [1.42, 0.88, 0.52],
    [1.3, 0.82, 0.68],
    [1.08, 1.04, 0.86],
];
const ROCK_MOSS: [f32; 3] = [0.82, 1.14, 0.66];
/// How thick the rock's layers are (m), how far they wander up and down
/// (m), and over how wide a patch one hue holds (m).
const ROCK_LAYER: f32 = 2.5;
const ROCK_WANDER: f32 = 3.0;
const ROCK_PATCH: f32 = 90.0;
/// How nearly level a ledge of rock is for moss to grow on it (the up part
/// of its normal), and over how much of them.
const MOSS_LEVEL: f32 = 0.8;
const MOSS_SHARE: f32 = 0.45;

/// `color`, the rock at `p` as painted (brown, as the rock's texture is),
/// in the hue of the layer it is in: the rock in layers, each a few metres
/// thick and wandering up and down, one hue each, and the hues changing from
/// one stretch of a cliff to the next, as layered rock shows its strata; as
/// light as it was, so it is shaded as before. Its level ledges green in
/// places, moss and scrub on them.
pub(super) fn rock_stratum(color: [f32; 4], p: Vec3, slope: Vec3) -> [f32; 4] {
    let [r, g, b, a] = color;
    let light = 0.3 * r + 0.59 * g + 0.11 * b;
    let at = Vec2::new(p.x, p.z);
    let patch = fbm(at / ROCK_PATCH, 2);
    let hue = if slope.y > MOSS_LEVEL && fbm(at / 25.0 + 17.0, 2) < MOSS_SHARE {
        ROCK_MOSS
    } else {
        let layer = ((p.y + ROCK_WANDER * fbm(at / 40.0 + 5.0, 2)) / ROCK_LAYER).floor() as i32;
        let shift = (patch * 4.0).floor() as i32;
        ROCK_HUES[(layer * 5 + shift * 3).rem_euclid(ROCK_HUES.len() as i32) as usize]
    };
    [light * hue[0], light * hue[1], light * hue[2], a]
}

pub(super) fn hash01(cube: IVec3) -> f32 {
    let mut h = (cube.x as u32).wrapping_mul(1_664_525)
        ^ (cube.y as u32).wrapping_mul(22_695_477)
        ^ (cube.z as u32).wrapping_mul(2_891_336_453);
    h = h.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    h = ((h >> ((h >> 28) + 4)) ^ h).wrapping_mul(277_803_737);
    ((h >> 22) ^ h) as f32 / u32::MAX as f32
}

/// Rock texture coordinates: planar projection from dominant face normal
/// with continuous coordinate orientation.
fn rock_projection(point: Vec3, face: Vec3) -> Vec2 {
    let abs = face.abs();
    if abs.y > 0.75 {
        Vec2::new(point.x, point.z)
    } else if abs.x > abs.z {
        let u = if face.x > 0.0 { point.z } else { -point.z };
        Vec2::new(u, -point.y)
    } else {
        let u = if face.z > 0.0 { -point.x } else { point.x };
        Vec2::new(u, -point.y)
    }
}

/// Grey granite's colour at `p`: the rock's strata and patches, without
/// their ochre and gold; on turf (`turf`, from 0 to 1, see [`Turf`]), green
/// with moss over much of it (see [`mossy`]).
fn granite_vertex_color(p: Vec3, normal: Vec3, turf: f32) -> [f32; 4] {
    // Moss over the grey, as a tint: a deep olive green.
    const MOSS: Vec3 = Vec3::new(0.4, 0.62, 0.18);
    let [r, g, b, a] = ground_vertex_color(Ground::Rock, p, normal);
    let lum = 0.299 * r + 0.587 * g + 0.114 * b;
    let grey = Vec3::new(lum * 0.98, lum, lum * 1.03);
    let [r, g, b] = grey.lerp(lum * MOSS, turf * mossy(p, normal)).to_array();
    [r, g, b, a]
}

/// How level karst (`Soil::Karst`) may be round `point` and still be bare
/// rock (the up part of its normal): here only its faces, there its gentle
/// slopes too, in patches some tens of metres across.
fn outcrop(point: Vec2) -> f32 {
    let bare = smoothstep(0.44, 0.62, fbm(point / 24.0 + Vec2::splat(61.0), 3));
    CLIFF_NORMAL_Y + (0.965 - CLIFF_NORMAL_Y) * bare
}

/// The colours of karst at `p`: pale grey limestone, bleached, in beds,
/// darker and grey where water runs down it, rusty here and there, scrub on
/// its ledges; and its shingle, wet by the sea.
fn karst_vertex_color(ground: Ground, p: Vec3, normal: Vec3) -> [f32; 4] {
    let at = Vec2::new(p.x, p.z);
    if ground == Ground::Sand {
        let pebbles = value_noise(at * 0.21);
        // (Over a yellow sand's texture.)
        return Color::srgb(0.99, 1.04, 1.13)
            .mix(&Color::srgb(0.84, 0.88, 0.95), pebbles)
            .mix(&Color::srgb(0.72, 0.77, 0.86), dampness(p))
            .to_linear()
            .to_f32_array();
    }
    // (Over the grey of the granite's texture.)
    const BLEACHED: Vec3 = Vec3::new(1.62, 1.55, 1.4);
    const STAINED: Vec3 = Vec3::new(0.82, 0.82, 0.8);
    const RUSTY: Vec3 = Vec3::new(1.32, 0.98, 0.68);
    const SCRUB: Vec3 = Vec3::new(0.36, 0.42, 0.2);
    let beds = value_noise(Vec2::new(p.y * 0.55 + 3.0 * fbm(at / 30.0, 2), 7.0));
    let runs = fbm(Vec2::new((p.x + p.z) / 5.0, p.y / 26.0), 3);
    let rust = fbm(Vec2::new((p.x - p.z) / 17.0 + 9.0, p.y / 9.0), 3);
    let grown = fbm(at / 11.0 + Vec2::splat(19.0), 3) + 0.22 * normal.y.max(0.0);
    let shade = 0.72 + 0.28 * normal.y.max(0.0) + 0.16 * (beds - 0.5);
    let [r, g, b] = BLEACHED
        .lerp(STAINED, 0.8 * smoothstep(0.48, 0.7, runs))
        .lerp(RUSTY, 0.55 * smoothstep(0.58, 0.72, rust))
        .lerp(SCRUB, 0.85 * smoothstep(0.62, 0.74, grown))
        .map(|c| c * shade)
        .to_array();
    [r, g, b, 1.0]
}

/// Granite's `color` at `p`, of the colour of the tints it is in (see
/// [`RockTint`]): as light, of their colour, fading back into it over their
/// outer quarter.
fn tinted(color: [f32; 4], p: Vec3, tints: &[RockTint]) -> [f32; 4] {
    let lightness = |[r, g, b]: [f32; 3]| 0.299 * r + 0.587 * g + 0.114 * b;
    let [r, g, b, a] = color;
    let mut tinted = Vec3::new(r, g, b);
    let here = Vec2::new(p.x, p.z);
    for tint in tints {
        let inside = 1.0 - smoothstep(0.75, 1.0, here.distance(tint.center) / tint.radius);
        if inside > 0.0 {
            let hue = tint.color.to_linear().to_f32_array_no_alpha();
            let colored = Vec3::from(hue) * (lightness(tinted.to_array()) / lightness(hue));
            tinted = tinted.lerp(colored, inside);
        }
    }
    let [r, g, b] = tinted.to_array();
    [r, g, b, a]
}

/// How much moss there is on rock at `p`, facing `normal`, where it grows
/// (see [`granite_vertex_color`]): in patches some metres across, the same
/// all the way down a face, so in streaks down it as where water runs down
/// wet rock, and more over its ledges.
fn mossy(p: Vec3, normal: Vec3) -> f32 {
    let patches = fbm(Vec2::new(p.x, p.z) / MOSS_PATCH + Vec2::splat(31.0), 3);
    smoothstep(0.38, 0.6, patches + MOSS_ON_LEDGES * normal.y.max(0.0))
}

/// How wide the patches of moss on the rock are (m, see [`mossy`]), and
/// how much more there is of it on ledges, facing up, than on sheer faces.
const MOSS_PATCH: f32 = 9.0;
const MOSS_ON_LEDGES: f32 = 0.25;

pub fn ground_vertex_color(ground: Ground, p: Vec3, normal: Vec3) -> [f32; 4] {
    let color = match ground {
        Ground::Grass => lawn_tint(p, normal),
        Ground::Rock => {
            // 1. Macro massif geological formation (scale ~120m):
            // Regional variations across mountain ranges:
            // - Warm Mediterranean ochre/terracotta sandstone
            // - Sun-baked golden coastal limestone
            // - Dark volcanic slate/basalt
            let massif = fbm(Vec2::new(p.x * 0.007 + 100.0, p.z * 0.007 - 100.0), 3);
            let mineral_patch = fbm(Vec2::new(p.x * 0.018 - 45.0, p.z * 0.018 + 75.0), 2);

            let golden_limestone = Color::srgb(1.14, 1.06, 0.92);
            let ochre_sandstone = Color::srgb(1.18, 0.94, 0.80);
            let slate_basalt = Color::srgb(0.76, 0.80, 0.88);
            let pale_granite = Color::srgb(0.96, 0.96, 0.94);

            let base_rock = if massif > 0.55 {
                let t = (massif - 0.55) / 0.45;
                golden_limestone.mix(&ochre_sandstone, t)
            } else if massif < 0.45 {
                let t = (0.45 - massif) / 0.45;
                pale_granite.mix(&slate_basalt, t)
            } else {
                let t = (massif - 0.45) * 10.0;
                pale_granite.mix(&golden_limestone, t)
            };

            // 2. Tilted sedimentary strata layers (scale ~6m - 14m):
            let dip_plane = p.y * 0.28 + (p.x * 0.08 - p.z * 0.06);
            let strata_noise = fbm(Vec2::new(p.x * 0.02, p.z * 0.02), 2) * 1.8;
            let strata_phase = (dip_plane + strata_noise).sin();
            let strata_factor = (strata_phase * 0.5 + 0.5).powf(1.4);

            let strata_dark = Color::srgb(0.70, 0.68, 0.72);
            let strata_light = Color::srgb(1.18, 1.12, 1.04);
            let layered = if strata_factor > 0.5 {
                base_rock.mix(&strata_light, (strata_factor - 0.5) * 0.75)
            } else {
                base_rock.mix(&strata_dark, (0.5 - strata_factor) * 0.65)
            };

            // 3. Directional sun exposure & ambient occlusion in crevices:
            let sun_dir = Vec3::new(0.55, 0.82, -0.35).normalize();
            let sun_dot = normal.dot(sun_dir).clamp(-1.0, 1.0);
            let sun_highlight = (sun_dot * 0.5 + 0.5).powf(1.3);
            let ao = (0.52 + 0.48 * normal.y.max(0.0)).clamp(0.52, 1.0);

            // 4. Subtle moss and lichen on sheltered rock ledges:
            let moss_noise = fbm(Vec2::new(p.x * 0.035 - 15.0, p.z * 0.035 + 30.0), 2);
            let mossy = Color::srgb(0.76, 0.88, 0.68);
            let sheltered = (normal.y > 0.25 && normal.y < 0.82 && moss_noise > 0.56) as i32 as f32;
            let moss_tint = (moss_noise - 0.56).max(0.0) * 1.5 * sheltered;

            // 5. Mineral patch accents:
            let mineral_dark = Color::srgb(0.85, 0.82, 0.80);
            let with_minerals = layered.mix(&mineral_dark, (mineral_patch * 0.5).clamp(0.0, 0.4));

            let lit = with_minerals.mix(&Color::srgb(1.22, 1.16, 1.04), sun_highlight * 0.35);
            let shaded = lit.mix(&Color::srgb(0.56, 0.56, 0.62), (1.0 - ao) * 0.65);
            let mossed = shaded.mix(&mossy, moss_tint.clamp(0.0, 0.45));
            // Past the tree line of the tallest mountains, the bare scree of
            // a volcano: dark grey-brown, a little lighter where the sun is.
            let scree =
                Color::srgb(0.5, 0.44, 0.44).mix(&Color::srgb(0.66, 0.58, 0.55), sun_highlight);
            mossed.mix(&scree, smoothstep(TREE_LINE - 60.0, TREE_LINE, p.y))
        }
        Ground::Sand => {
            // Moisture gradient near sea level and windblown dune variations
            let moisture = dampness(p);
            let dune = value_noise(Vec2::new(p.x * 0.05, p.z * 0.05));

            let dry_sand = Color::srgb(1.03, 1.01, 0.95);
            let wet_sand = Color::srgb(0.78, 0.74, 0.68);
            let dune_tint = Color::srgb(1.05, 0.98, 0.90);

            let beach = dry_sand.mix(&dune_tint, (dune - 0.5) * 0.3);
            beach.mix(&wet_sand, (moisture * 1.1).clamp(0.0, 1.0))
        }
        Ground::Snow => snow_color(p, normal),
    };
    color.to_linear().to_f32_array()
}

/// The tint of grass of `greens` at `p`, `wild` as it is far from the roads:
/// the lawn's knows nothing of wild land.
fn greens_tint(greens: Greens, p: Vec3, normal: Vec3, wild: f32) -> Color {
    match greens {
        Greens::Lawn => lawn_tint(p, normal),
        Greens::Countryside => grass_tint(p, normal, wild),
        Greens::Mediterranean => mediterranean_tint(p, normal, wild),
        Greens::Lush => lush_tint(p, normal, wild),
    }
}

/// A lush green land's greens (`Greens::Lush`), as tints over the grass's
/// texture: the countryside's (see [`grass_tint`]), its forests as they
/// are, but its grass deep, rich and green, little red and less blue in
/// it, as the grass of a wet land is in the sun (a green land's at
/// Matamata: about sRGB 80, 125, 35 in the sun), not yellowed nor
/// paled by it; and darker where it grows thick, in drifts some tens of
/// metres across, so that a green hill is not one flat green.
fn lush_tint(p: Vec3, normal: Vec3, wild: f32) -> Color {
    const LUSH: Color = Color::srgb(0.39, 0.68, 0.17);
    const THICK: Color = Color::srgb(0.3, 0.52, 0.12);
    let at = Vec2::new(p.x, p.z);
    let grass = 1.0 - smoothstep(FOREST_FROM, FOREST_FULL, p.y).max(wild);
    let thick = smoothstep(0.42, 0.68, fbm(at / 28.0 + Vec2::splat(53.0), 3));
    grass_tint(p, normal, wild)
        .mix(&LUSH, 0.75 * grass)
        .mix(&THICK, 0.5 * thick * grass)
}

/// A Mediterranean island's greens in summer (`Greens::Mediterranean`), as
/// tints over the grass's texture: broad swathes of dry, straw-coloured
/// grass, olive and grey-green sage, with patches within them and a fine
/// mottling, all on a warped field so no edge runs straight; fresher green
/// down the hollows and by the water, drier up high and on the slopes
/// turned to the sun, dark scrub up the steep slopes before the rock, and
/// the scrub over the wild land far from the roads. The texture is a lush
/// green photo, so each tint is the colour wanted over the texture's own
/// (linear): it already is as dark as it should be, with no `grass_shade`.
pub fn mediterranean_tint(p: Vec3, normal: Vec3, wild: f32) -> Color {
    // Over the grass photo's average (linear 0.153, 0.359, 0.039): dry
    // straw, olive, sage, fresh green, dark scrub and bare earth.
    const STRAW: Color = Color::linear_rgb(2.2, 0.76, 2.2);
    const OLIVE: Color = Color::linear_rgb(1.1, 0.53, 1.3);
    const SAGE: Color = Color::linear_rgb(0.98, 0.56, 2.1);
    const FRESH: Color = Color::linear_rgb(0.8, 0.68, 0.8);
    const SCRUB: Color = Color::linear_rgb(0.3, 0.2, 0.4);
    const EARTH: Color = Color::linear_rgb(1.7, 0.48, 2.0);
    const SWATHES: [Color; 5] = [SAGE, OLIVE, STRAW, OLIVE, FRESH];
    let at = Vec2::new(p.x, p.z);
    // Warped, so the swathes and patches have ragged edges, not round ones.
    let warp = Vec2::new(
        fbm(at / 70.0 + 3.0, 2) - 0.5,
        fbm(at / 70.0 - 11.0, 2) - 0.5,
    ) * 60.0;
    let warped = at + warp;
    let swathe =
        ((fbm(warped / 110.0, 3) - 0.3) / 0.4).clamp(0.0, 1.0) * (SWATHES.len() - 1) as f32;
    let k = (swathe as usize).min(SWATHES.len() - 2);
    let mut tint = SWATHES[k].mix(&SWATHES[k + 1], smoothstep(0.0, 1.0, swathe - k as f32));
    // Patches within them: drier straw, or darker scrub.
    let patch = fbm(warped / 28.0 + 17.0, 3) - 0.5;
    tint = if patch > 0.0 {
        tint.mix(&STRAW, (patch * 2.4).min(0.75))
    } else {
        tint.mix(&SCRUB, (-patch * 2.4).min(0.75))
    };
    // Down the hollows and by the water, fresher; up high and towards the
    // sun, drier.
    let wet = 1.0 - smoothstep(BEACH_HEIGHT, BEACH_HEIGHT + 6.0, p.y);
    let hollow = smoothstep(0.55, 0.8, fbm(at / 55.0 - 23.0, 2)) * 0.5;
    tint = tint.mix(&FRESH, (wet * 0.7).max(hollow));
    let sun = super::sky::direction(MEDITERRANEAN_SUN.0, MEDITERRANEAN_SUN.1);
    let exposed = smoothstep(25.0, 60.0, p.y) * 0.3 + smoothstep(0.85, 1.0, normal.dot(sun)) * 0.25;
    tint = tint.mix(&STRAW, exposed);
    // Up the steep slopes, scrub, and on the steepest banks bare earth.
    let steepness = (1.0 - normal.y).clamp(0.0, 1.0);
    tint = tint.mix(&SCRUB, smoothstep(0.05, 0.16, steepness) * 0.6);
    let detail = value_noise(at * 0.045 + Vec2::new(17.0, -23.0));
    tint = tint.mix(
        &EARTH,
        (smoothstep(0.12, 0.2, steepness) * 0.4 + (detail - 0.5) * 0.15).clamp(0.0, 0.4),
    );
    // A fine mottling of lighter and darker tufts.
    let mottle = 0.86 + 0.28 * value_noise(warped / 6.0);
    let linear = tint.mix(&SCRUB, wild * 0.7).to_linear();
    Color::linear_rgb(
        linear.red * mottle,
        linear.green * mottle,
        linear.blue * mottle,
    )
}

/// The arcade lawn's greens (`Greens::Lawn`), as tints over its texture:
/// natural variation across tens of metres (bright meadows, shaded hollows,
/// golden knolls) and drier embankments on the steeper slopes.
fn lawn_tint(p: Vec3, normal: Vec3) -> Color {
    let macro_n = fbm(Vec2::new(p.x * 0.012, p.z * 0.012), 3);
    let detail_n = value_noise(Vec2::new(p.x * 0.045 + 17.0, p.z * 0.045 - 23.0));
    let steepness = (1.0 - normal.y).clamp(0.0, 1.0);

    // Three harmonious arcade tones:
    // 1. Vibrant lush meadow green
    let lush = Color::srgb(0.92, 1.05, 0.88);
    // 2. Warm golden sunny slope green
    let sunny = Color::srgb(1.05, 1.01, 0.85);
    // 3. Deep green natural shade
    let deep = Color::srgb(0.84, 0.93, 0.82);

    let base_tint = if macro_n > 0.5 {
        lush.mix(&sunny, (macro_n - 0.5) * 2.0)
    } else {
        deep.mix(&lush, macro_n * 2.0)
    };

    // Subtle micro-relief accent and drier embankments on steeper inclines
    let earthy = Color::srgb(1.02, 0.95, 0.82);
    base_tint.mix(
        &earthy,
        (steepness * 1.8 + (detail_n - 0.5) * 0.3).clamp(0.0, 0.55),
    )
}

/// A countryside's greens (`Greens::Countryside`), as tints over the grass's
/// texture: not one green, as a lawn's, but many. Broad swathes, a hundred metres and
/// more across, of fresh, yellow, olive, deep and bluish greens, with
/// patches within them; lusher and deeper by the water, drier and yellower
/// up on the heights and on the slopes turned to the sun, earthier on
/// steep banks; and, up the hills and over the `wild` land far from the
/// roads (0 to 1), the dark, cool green of forests of conifers, as on the
/// lower slopes of a volcano.
pub fn grass_tint(p: Vec3, normal: Vec3, wild: f32) -> Color {
    const DEEP: Color = Color::srgb(0.7, 0.84, 0.7);
    const BLUISH: Color = Color::srgb(0.74, 0.88, 0.86);
    const FRESH: Color = Color::srgb(0.94, 1.0, 0.88);
    const YELLOW: Color = Color::srgb(1.1, 1.02, 0.64);
    const OLIVE: Color = Color::srgb(0.86, 0.84, 0.58);
    const SWATHES: [Color; 5] = [BLUISH, DEEP, FRESH, YELLOW, OLIVE];
    const FOREST: Color = Color::srgb(0.2, 0.31, 0.29);
    const DARK_FOREST: Color = Color::srgb(0.13, 0.21, 0.2);
    const EARTHY: Color = Color::srgb(1.0, 0.9, 0.74);
    let at = Vec2::new(p.x, p.z);
    // The swathes, from one green to the next along the noise.
    let swathe = ((fbm(at / 170.0, 3) - 0.3) / 0.4).clamp(0.0, 1.0) * (SWATHES.len() - 1) as f32;
    let k = (swathe as usize).min(SWATHES.len() - 2);
    let mut tint = SWATHES[k].mix(&SWATHES[k + 1], swathe - k as f32);
    // Patches within them, drier or deeper.
    let patch = fbm(at / 45.0 + 31.0, 2) - 0.5;
    tint = if patch > 0.0 {
        tint.mix(&YELLOW, patch * 0.8)
    } else {
        tint.mix(&DEEP, -patch * 0.8)
    };
    // By the water, lush; up on the heights and towards the sun, dry.
    let wet = 1.0 - smoothstep(BEACH_HEIGHT, BEACH_HEIGHT + 5.0, p.y);
    tint = tint.mix(&DEEP, wet * 0.6);
    let sun = Vec3::new(0.55, 0.82, -0.35).normalize();
    let exposed = smoothstep(20.0, 60.0, p.y) * 0.35 + smoothstep(0.85, 1.0, normal.dot(sun)) * 0.2;
    tint = tint.mix(&YELLOW, exposed);
    // Steep banks, earthier.
    let steepness = (1.0 - normal.y).clamp(0.0, 1.0);
    let detail = value_noise(at * 0.045 + Vec2::new(17.0, -23.0));
    tint = tint.mix(
        &EARTHY,
        (steepness * 1.8 + (detail - 0.5) * 0.3).clamp(0.0, 0.5),
    );
    // Forests up the hills and over the wild land, darkest there: the
    // shadowy conifers at the foot of the volcano.
    let forest = smoothstep(FOREST_FROM, FOREST_FULL, p.y).max(wild);
    tint.mix(&FOREST, forest * 0.9)
        .mix(&DARK_FOREST, wild * 0.8)
}

/// The colour `color` (linear RGBA) of `ground` at `p` on a mountain across
/// the sea (`mountain` how much of it), weathered as a real mountain's:
/// lighter on its ridges and darker down its gullies (`hollow`), which its
/// grid is too coarse to light; under forest, mottled by the trees' crowns,
/// with stands of darker conifers and a few in muted autumn colours; scree
/// in streaks down the slope; snow bluer in the gullies' shade.
fn weathered(color: [f32; 4], ground: Ground, p: Vec3, hollow: f32, mountain: f32) -> [f32; 4] {
    let at = Vec2::new(p.x, p.z);
    let relief = 1.0 - 0.32 * hollow.max(0.0) + 0.2 * (-hollow).max(0.0);
    let [red, green, blue, alpha] = color;
    let [r, g, b] = match ground {
        Ground::Grass => {
            let crowns = 0.8 + 0.4 * fbm(at / 31.0, 2);
            let stands = 0.75 + 0.5 * fbm(at / 210.0 + Vec2::splat(40.0), 3);
            let autumn = 0.45 * smoothstep(0.6, 0.72, fbm(at / 160.0 - Vec2::splat(12.0), 3));
            let k = crowns * stands * relief;
            // Rust and amber, muted, as the maples and larches on a far
            // slope in autumn.
            let rust = [0.09, 0.04, 0.015];
            [
                (red * k).lerp(rust[0] * k, autumn),
                (green * k).lerp(rust[1] * k, autumn),
                (blue * k).lerp(rust[2] * k, autumn),
            ]
        }
        Ground::Rock => {
            let k = (0.78 + 0.44 * fbm(at / 45.0 + Vec2::splat(7.0), 3)) * relief;
            [red * k, green * k, blue * k]
        }
        Ground::Snow => {
            let shade = 0.28 * hollow.max(0.0);
            [
                red * (1.0 - shade),
                green * (1.0 - 0.8 * shade),
                blue * (1.0 - 0.45 * shade),
            ]
        }
        Ground::Sand => [red, green, blue],
    };
    [
        red.lerp(r, mountain),
        green.lerp(g, mountain),
        blue.lerp(b, mountain),
        alpha,
    ]
}

/// A tint `shade` times as light (linear RGBA), its green less vivid the
/// darker it is: a dark grass is a dull one, not a lawn's vivid green.
pub fn shaded(tint: Color, shade: f32) -> [f32; 4] {
    let linear = tint.to_linear();
    let green = shade * (0.45 + 0.55 * shade);
    [
        linear.red * shade,
        linear.green * green,
        linear.blue * shade,
        linear.alpha,
    ]
}

/// Snow: white, a little blue in the shade of the slopes turned away from
/// the sun and in streaks down the ravines.
fn snow_color(p: Vec3, normal: Vec3) -> Color {
    let streaks = fbm(Vec2::new(p.x, p.z) / 40.0, 3);
    let shade = (1.0 - normal.y) * 1.6 + (streaks - 0.5) * 0.5;
    Color::srgb(0.97, 0.98, 1.0).mix(&Color::srgb(0.72, 0.78, 0.92), shade.clamp(0.0, 0.6))
}

/// How damp the sand is at `p` (0 to 1): by how little it stands over the
/// water.
fn dampness(p: Vec3) -> f32 {
    ((BEACH_HEIGHT - p.y) / (BEACH_HEIGHT - SEA_LEVEL)).clamp(0.0, 1.0)
}

/// What the ground is at `p`, facing `up` this much, where the land is dry
/// (`deserts`, their edges ragged): sand, but for its steep faces, which are
/// as anywhere.
fn dry(deserts: &[Desert], p: Vec3, up: f32) -> Option<Ground> {
    let point = Vec2::new(p.x, p.z);
    let ragged = || 0.35 * (fbm(point / 38.0 + Vec2::splat(17.0), 3) - 0.5);
    let inside = deserts.iter().any(|desert| {
        let out = point.distance(desert.center) / desert.radius;
        out < 1.2 && out + ragged() < 1.0
    });
    (inside && up > CLIFF_NORMAL_Y).then_some(Ground::Sand)
}

/// What the ground is at `p`, facing `up` this much, where snow still lies in
/// patches (`fields`): snow, but for on its steep faces.
fn snowed(fields: &[Snowfield], p: Vec3, up: f32) -> Option<Ground> {
    let point = Vec2::new(p.x, p.z);
    let inside = fields.iter().any(|field| {
        let out = point.distance(field.center) / field.radius;
        // (More of it where the noise is high, less and less further out.)
        out < 1.0
            && fbm(point / 34.0 + Vec2::splat(41.0), 3) > 1.0 - field.cover + 0.6 * out * out * out
    });
    (inside && up > CLIFF_NORMAL_Y).then_some(Ground::Snow)
}

/// What the ground is at `p`, facing `up` this much, over the circuit's own
/// snow line, if it has one: snow, but for on its steep faces. On the
/// mountains across the sea (`mountain` over a half), only sheer ones, as
/// under any snow line (see [`MOUNTAIN_CLIFF_NORMAL_Y`]).
fn snowed_over(line: Option<SnowLine>, p: Vec3, mountain: f32, up: f32) -> Option<Ground> {
    let line = line?;
    let steepest = if mountain > 0.5 {
        MOUNTAIN_CLIFF_NORMAL_Y
    } else {
        // (Not along a contour: a little more or less here and there.)
        let point = Vec2::new(p.x, p.z);
        line.steepest + 0.12 * (fbm(point / 13.0 + Vec2::splat(5.0), 2) - 0.5)
    };
    (up > steepest && line.over(p) > 0.0).then_some(Ground::Snow)
}

/// The colour of dry land's sand, over a beach's: ochre.
const DRY: Vec3 = Vec3::new(1.0, 0.74, 0.46);

/// The colour of `ground` at `p` as `color` is anywhere: ochre, if it is the
/// sand of `deserts` and not a beach's.
fn dried(color: [f32; 4], ground: Ground, p: Vec3, deserts: &[Desert]) -> [f32; 4] {
    if ground != Ground::Sand || p.y < BEACH_HEIGHT || dry(deserts, p, 1.0).is_none() {
        return color;
    }
    let [r, g, b, a] = color;
    let [r, g, b] = (Vec3::new(r, g, b) * DRY).to_array();
    [r, g, b, a]
}

/// What the ground at `p` is whatever its height, where the soil says so: a
/// desert's sand (see [`desert`]), a glacier's snow, ice on its steep faces
/// (`up`: see [`Site::up`]), a volcano's ash, rock on its, the grass of an
/// island in the sky, rock on its, or a stadium's earth, as steep as it is.
fn laid(soil: Soil, waters: Option<Waters>, p: Vec3, mountain: f32, up: f32) -> Option<Ground> {
    if soil == Soil::Ice {
        return Some(match up < ICE_FACE {
            true => Ground::Rock,
            false => Ground::Snow,
        });
    }
    if soil == Soil::Basalt {
        return Some(match up < ICE_FACE {
            true => Ground::Rock,
            false => Ground::Sand,
        });
    }
    if soil == Soil::Arena {
        return Some(Ground::Sand);
    }
    if soil == Soil::Seabed {
        return Some(match up < ICE_FACE {
            true => Ground::Rock,
            false => Ground::Sand,
        });
    }
    if soil == Soil::City {
        // (Sand, on which nothing grows, but drawn as what it is paved of.)
        return Some(match up < ICE_FACE {
            true => Ground::Rock,
            false => Ground::Sand,
        });
    }
    if soil == Soil::Karst && p.y > BEACH_HEIGHT && up < outcrop(Vec2::new(p.x, p.z)) {
        return Some(Ground::Rock);
    }
    if soil == Soil::Isles {
        return Some(match up < ICE_FACE {
            true => Ground::Rock,
            false => Ground::Grass,
        });
    }
    desert(soil, waters, p, mountain, up)
}

/// How many metres of a city's ground its slabs' texture covers, and how wide
/// a block of one grey is.
const PAVED_TILE: f32 = 8.0;
const BLOCK: f32 = 46.0;

/// The greys of a city's ground: a block's of concrete, another's of asphalt,
/// stained; and its quays' walls, darker down by the water.
fn city_vertex_color(ground: Ground, p: Vec3) -> [f32; 4] {
    let at = Vec2::new(p.x, p.z);
    let block = (at / BLOCK).floor();
    let grey = 0.42 + 0.34 * value_noise(block * 0.73 + Vec2::splat(11.3));
    let stained = 0.86 + 0.22 * fbm(at / 17.0, 3);
    let shade = match ground {
        Ground::Rock => 0.5 + 0.25 * smoothstep(SEA_LEVEL, SEA_LEVEL + 3.0, p.y),
        _ => grey * stained,
    };
    [shade, shade, 1.04 * shade, 1.0]
}

/// How little a glacier's ground faces up where the snow does not lie on it,
/// and the ice shows (the upward part of its normal); and a volcano's, the
/// ash and the rock.
const ICE_FACE: f32 = 0.74;

/// The colours of the sea's floor under its `surface`: pale sand, darker in
/// the hollows of its ripples and in broad patches; its rock grown over with
/// cushions of coral, rose, ochre and green, thicker on what faces up; and
/// out of the water, both dry.
fn seabed_vertex_color(ground: Ground, p: Vec3, normal: Vec3, surface: Option<f32>) -> [f32; 4] {
    let at = Vec2::new(p.x, p.z);
    let dry = surface.map_or(0.0, |surface| smoothstep(surface - 1.0, surface + 2.5, p.y));
    let (wet, sunned) = match ground {
        Ground::Rock => {
            let rock = Color::srgb(0.4, 0.44, 0.47).mix(
                &Color::srgb(0.24, 0.28, 0.33),
                smoothstep(0.35, 0.7, fbm(at / 9.0 + p.y * 0.13, 3)),
            );
            let grown = smoothstep(0.42, 0.62, fbm(at / 13.0 - p.y * 0.09 + 7.0, 3))
                * (0.45 + 0.55 * normal.y.max(0.0));
            let kind = fbm(at / 31.0 + 40.0, 2);
            let growth = Color::srgb(0.62, 0.36, 0.4)
                .mix(&Color::srgb(0.66, 0.5, 0.27), smoothstep(0.42, 0.5, kind))
                .mix(&Color::srgb(0.25, 0.42, 0.32), smoothstep(0.55, 0.62, kind));
            (rock.mix(&growth, 0.8 * grown), Color::srgb(0.8, 0.74, 0.62))
        }
        _ => {
            let ripples = (0.5 + 0.5 * (p.x * 0.33 + 3.0 * fbm(at / 24.0, 2) * 6.0).sin()) * 0.22;
            let patches = smoothstep(0.45, 0.65, fbm(at / 70.0 + 3.0, 3)) * 0.5;
            let sand = Color::srgb(0.78, 0.79, 0.72);
            (
                sand.mix(&Color::srgb(0.42, 0.52, 0.53), (ripples + patches).min(0.8)),
                Color::srgb(0.83, 0.74, 0.55),
            )
        }
    };
    wet.mix(&sunned, dry).to_linear().to_f32_array()
}

/// The colours of a glacier: its ice, over the grey of the granite's
/// texture, in wavy bands of pale and deep blue, as the snow of each year
/// was pressed, deeper down its foot and in its cracks; and its snow,
/// blown into long low waves, blue in their hollows.
fn ice_vertex_color(ground: Ground, p: Vec3, normal: Vec3) -> [f32; 4] {
    let at = Vec2::new(p.x, p.z);
    if ground != Ground::Rock {
        let waves = fbm(Vec2::new(p.x * 0.05 + p.z * 0.02, p.z * 0.012), 3);
        let shade = (1.0 - normal.y) * 1.4 + smoothstep(0.42, 0.7, waves) * 0.3;
        return Color::srgb(0.93, 0.96, 1.0)
            .mix(&Color::srgb(0.66, 0.76, 0.9), shade.clamp(0.0, 0.7))
            .to_linear()
            .to_f32_array();
    }
    let wave = fbm(at * 0.012, 2) * 14.0;
    let band = ((p.y + wave) * 0.55).sin() * 0.5 + 0.5;
    let thin = ((p.y + wave) * 2.1).sin() * 0.5 + 0.5;
    // Cracks down the face, dark and blue.
    let across = Vec2::new(-normal.z, normal.x).normalize_or_zero().dot(at);
    let cracks = fbm(Vec2::new(across * 0.11, p.y * 0.012), 3);
    let crack = smoothstep(0.6, 0.7, cracks);
    let pale = Color::srgb(1.12, 1.28, 1.4);
    let blue = Color::srgb(0.68, 1.0, 1.3);
    let deep = Color::srgb(0.32, 0.66, 1.0);
    blue.mix(&pale, band * 0.75)
        .mix(&deep, 0.3 * thin.powi(4))
        .mix(&deep, 0.75 * crack)
        .to_linear()
        .to_f32_array()
}

/// The colours of the inside of a volcano: its rock, over the grey of the
/// granite's texture, near black, streaked down its faces and rusty in
/// patches; its ash, over the sand's, dark grey, paler where it has drifted;
/// and low over the lava and near it (`shore`: how far off it is, m), both
/// red in its glow, the most what faces it.
fn basalt_vertex_color(ground: Ground, p: Vec3, normal: Vec3, shore: f32) -> [f32; 4] {
    let at = Vec2::new(p.x, p.z);
    let patch = fbm(at * 0.016, 3);
    let color = match ground {
        Ground::Rock => {
            let across = Vec2::new(-normal.z, normal.x).normalize_or_zero().dot(at);
            let streak = fbm(Vec2::new(across * 0.3, p.y * 0.02), 3);
            Color::srgb(0.33, 0.33, 0.36)
                .mix(
                    &Color::srgb(0.52, 0.51, 0.54),
                    smoothstep(0.5, 0.75, streak),
                )
                .mix(
                    &Color::srgb(0.46, 0.33, 0.28),
                    0.6 * smoothstep(0.55, 0.75, patch),
                )
        }
        _ => Color::srgb(0.26, 0.29, 0.37).mix(
            &Color::srgb(0.4, 0.45, 0.57),
            smoothstep(0.4, 0.7, fbm(at * 0.05 + patch, 3)),
        ),
    };
    let low = 1.0 - smoothstep(0.0, GLOW_REACH, p.y - SEA_LEVEL);
    let near = 1.0 - smoothstep(0.0, GLOW_SPREAD, shore);
    let glow = low * low * near * (1.0 - 0.45 * normal.y);
    let [r, g, b, a] = color.to_linear().to_f32_array();
    [r + 1.9 * glow, g + 0.4 * glow, b + 0.07 * glow, a]
}

/// The rock of an island in the sky, over the granite's grey: pale, in level
/// beds, darker down its cracks and where it hangs over.
fn isle_rock_color(p: Vec3, normal: Vec3) -> [f32; 4] {
    let at = Vec2::new(p.x, p.z);
    let bed = fbm(Vec2::new(p.y * 0.22, 0.01 * (p.x + p.z)), 3);
    let across = Vec2::new(-normal.z, normal.x).normalize_or_zero().dot(at);
    let crack = smoothstep(0.58, 0.72, fbm(Vec2::new(across * 0.12, p.y * 0.015), 3));
    Color::srgb(1.25, 1.2, 1.12)
        .mix(&Color::srgb(0.95, 0.92, 0.92), smoothstep(0.42, 0.62, bed))
        .mix(&Color::srgb(0.66, 0.66, 0.72), 0.7 * crack)
        .to_linear()
        .to_f32_array()
}

/// The grass of an island in the sky, `greens` as the circuit has them: thin,
/// silvery, as high up a mountain.
fn isle_grass_color(greens: [f32; 4]) -> [f32; 4] {
    // (What makes its texture, on the average, the grey of dry grass.)
    const DRY: [f32; 4] = [0.95, 0.37, 1.87, 1.0];
    [0, 1, 2, 3].map(|k| 0.28 * greens[k] + 0.72 * DRY[k])
}

/// `color`, a tint over the texture of `ground`, at `p` over a sea of clouds:
/// lost in white mist low down.
fn misted(ground: Ground, p: Vec3, color: [f32; 4]) -> [f32; 4] {
    let mist = 1.0 - smoothstep(-2.0, MIST_REACH, p.y - SEA_LEVEL);
    // What makes its texture, on the average, the mist's colour.
    let white = match ground {
        Ground::Rock => [1.5, 1.55, 1.7, 1.0],
        _ => [5.6, 2.3, 17.0, 1.0],
    };
    [0, 1, 2, 3].map(|k| color[k] + (white[k] - color[k]) * mist)
}

/// How many times as deep as a sea is the ground goes down under one of
/// clouds.
const PLUNGE: f32 = 16.0;

/// How high over a sea of clouds its mist reaches up the rock (m).
const MIST_REACH: f32 = 11.0;

/// How high over a lake of lava its glow reddens the rock (m).
const GLOW_REACH: f32 = 16.0;
/// How far from its shore (m), where it is a lake in the land.
const GLOW_SPREAD: f32 = 42.0;

/// What the ground of a desert of dunes is at `p`: sand whatever its slope,
/// and bare rock on the steep faces (`up`: see [`Site::up`]) of the
/// mountains round it (`mountain`); green by its water (`waters`), down to a
/// narrow beach, which is what it would be anywhere (`None`).
fn desert(soil: Soil, waters: Option<Waters>, p: Vec3, mountain: f32, up: f32) -> Option<Ground> {
    if soil != Soil::Dunes {
        return None;
    }
    let point = Vec2::new(p.x, p.z);
    let water = waters.map_or(NO_WATER, |waters| waters.distance(point));
    if barren(point, water) {
        let rock = mountain > 0.5 && up < 0.84;
        return Some(if rock { Ground::Rock } else { Ground::Sand });
    }
    (p.y > GREEN_BANK).then_some(Ground::Grass)
}

/// The colours of a desert canyon, over the textures: dry red-brown earth on
/// the flat, and on the faces bands of red, rust and ochre rock, like the
/// mesas of the American south-west, darker in the crevices.
fn canyon_vertex_color(ground: Ground, p: Vec3, normal: Vec3) -> [f32; 4] {
    let color = match ground {
        Ground::Grass => {
            let patch = fbm(Vec2::new(p.x * 0.015, p.z * 0.015), 3);
            let grit = value_noise(Vec2::new(p.x * 0.06 + 11.0, p.z * 0.06 - 5.0));
            let dust = Color::srgb(1.12, 0.78, 0.58);
            let red_earth = Color::srgb(1.0, 0.62, 0.45);
            let pale = Color::srgb(1.15, 0.9, 0.7);
            let earth = red_earth.mix(&dust, patch);
            earth.mix(
                &pale,
                ((grit - 0.5) * 0.6 + (1.0 - normal.y) * 1.5).clamp(0.0, 0.5),
            )
        }
        Ground::Rock => {
            // Horizontal strata, as in a canyon cut by a river, a little
            // wavy.
            let wave = fbm(Vec2::new(p.x * 0.01, p.z * 0.01), 2) * 6.0;
            let band = ((p.y + wave) * 0.45).sin() * 0.5 + 0.5;
            let thin = ((p.y + wave) * 1.7).sin() * 0.5 + 0.5;
            let red = Color::srgb(1.05, 0.58, 0.42);
            let rust = Color::srgb(0.88, 0.5, 0.36);
            let ochre = Color::srgb(1.2, 0.86, 0.58);
            let layered = if band > 0.5 {
                red.mix(&ochre, (band - 0.5) * 1.6)
            } else {
                red.mix(&rust, (0.5 - band) * 1.6)
            };
            let streaked = layered.mix(&Color::srgb(1.1, 0.95, 0.8), thin.powi(6) * 0.35);
            let ao = (0.55 + 0.45 * normal.y.max(0.0)).clamp(0.55, 1.0);
            streaked.mix(&Color::srgb(0.5, 0.36, 0.34), (1.0 - ao) * 0.6)
        }
        // By the river: damp, darker sand.
        Ground::Sand => {
            let dune = value_noise(Vec2::new(p.x * 0.05, p.z * 0.05));
            Color::srgb(0.95, 0.78, 0.62).mix(&Color::srgb(0.8, 0.66, 0.55), dune * 0.5)
        }
        Ground::Snow => snow_color(p, normal),
    };
    color.to_linear().to_f32_array()
}

/// The colours of the Moon's surface (`Soil::Lunar`), over the sand and rock
/// textures, whose own warm colour it takes away: pale ash-grey regolith, dark slate-blue basalt maria, bright
/// impact ejecta rays, and dark anorthosite crater walls.
fn lunar_vertex_color(ground: Ground, p: Vec3, normal: Vec3) -> [f32; 4] {
    let color = match ground {
        Ground::Grass | Ground::Sand => {
            let mare = fbm(Vec2::new(p.x * 0.012, p.z * 0.012), 3);
            let ejecta = value_noise(Vec2::new(p.x * 0.055 + 19.0, p.z * 0.055 - 13.0));
            let regolith = Color::srgb(0.68, 0.72, 0.78);
            let basalt = Color::srgb(0.46, 0.50, 0.58);
            let highland = Color::srgb(0.84, 0.88, 0.94);
            let base = basalt.mix(&regolith, mare);
            base.mix(
                &highland,
                ((ejecta - 0.5) * 0.55 + (1.0 - normal.y) * 1.4).clamp(0.0, 0.55),
            )
        }
        Ground::Rock => {
            let wave = fbm(Vec2::new(p.x * 0.012, p.z * 0.012), 2) * 5.0;
            let band = ((p.y + wave) * 0.42).sin() * 0.5 + 0.5;
            let anorthosite = Color::srgb(0.76, 0.80, 0.88);
            let dark_basalt = Color::srgb(0.42, 0.46, 0.54);
            let layered = dark_basalt.mix(&anorthosite, band);
            let ao = (0.5 + 0.5 * normal.y.max(0.0)).clamp(0.5, 1.0);
            layered.mix(&Color::srgb(0.24, 0.27, 0.34), (1.0 - ao) * 0.65)
        }
        Ground::Snow => snow_color(p, normal),
    };
    let [red, green, blue, alpha] = color.to_linear().to_f32_array();
    let [r, g, b] = match ground {
        Ground::Grass | Ground::Sand => [0.77, 0.97, 1.38],
        Ground::Rock => [0.86, 1.0, 1.2],
        Ground::Snow => [1.0; 3],
    };
    [red * r, green * g, blue * b, alpha]
}

/// Checkerboard earth only needs light and shade: its colours are in the
/// texture. Faces towards the sun are lighter and a little warmer, faces
/// away from it darker, with broad, faint patches.
fn soil_vertex_color(p: Vec3, normal: Vec3) -> [f32; 4] {
    let sun = Vec3::new(0.55, 0.82, -0.35).normalize();
    let lit = (normal.dot(sun) * 0.5 + 0.5).clamp(0.0, 1.0);
    let patch = fbm(Vec2::new(p.x, p.z) * 0.02, 2);
    let shade = 0.78 + 0.32 * lit + 0.1 * (patch - 0.5);
    Color::srgb(shade * 1.04, shade, shade * 0.96)
        .to_linear()
        .to_f32_array()
}

/// The cells of a grid's `axis` in spans about [`CHUNK`] metres long, or
/// one cell where a cell is longer (far off): the squares the ground's
/// meshes are cut into (see [`Terrain::meshes`]).
fn spans(axis: &[f32]) -> Vec<std::ops::Range<usize>> {
    let cells = axis.len().saturating_sub(1);
    let mut spans = Vec::new();
    let mut start = 0;
    for cell in 0..cells {
        if axis[cell + 1] - axis[start] >= CHUNK - 1e-3 || cell + 1 == cells {
            spans.push(start..cell + 1);
            start = cell + 1;
        }
    }
    spans
}

/// The ground's meshes over a square of the grid, by kind of ground (see
/// [`Terrain::band`]).
#[derive(Default)]
struct Band {
    grass: Builder,
    sand: Builder,
    rock: Builder,
    snow: Builder,
    meadows: Vec<(FlowerKind, Builder)>,
}

/// Acumula los triángulos de un tipo de suelo.
#[derive(Default)]
struct Builder {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
    /// Para compartir vértices entre triángulos: índice nuevo de cada vértice
    /// de la rejilla. La roca no los comparte, porque cada cara proyecta su
    /// textura desde un lado distinto.
    shared_vertices: Option<Vec<u32>>,
}

impl Builder {
    fn shared(grid_vertices: usize) -> Self {
        Self {
            shared_vertices: Some(vec![u32::MAX; grid_vertices]),
            ..default()
        }
    }

    /// Adds a corner of a triangle: a point of the grid (`grid`), shared
    /// with the triangles before it where this builder shares them, or a
    /// point of its own on a border. `vertex` works out its position,
    /// normal, texture coordinates and colour, if it is new.
    fn push(&mut self, grid: Option<usize>, vertex: impl FnOnce() -> (Vec3, Vec3, Vec2, [f32; 4])) {
        if let (Some(grid), Some(shared)) = (grid, &self.shared_vertices)
            && shared[grid] != u32::MAX
        {
            self.indices.push(shared[grid]);
            return;
        }
        let (position, normal, uv, color) = vertex();
        let index = self.positions.len() as u32;
        self.positions.push(position.to_array());
        self.normals.push(normal.to_array());
        self.uvs.push(uv.to_array());
        self.colors.push(color);
        self.indices.push(index);
        if let (Some(grid), Some(shared)) = (grid, &mut self.shared_vertices) {
            shared[grid] = index;
        }
    }

    /// A quad of four corners of its own, each with its colour and no
    /// texture coordinates (see [`Self::build_plain`]), as two triangles of
    /// them in `order`: four corners shared by its two triangles rather than
    /// six.
    fn quad(&mut self, corners: [Vec3; 4], normal: Vec3, colors: [[f32; 4]; 4], order: [usize; 6]) {
        let first = self.positions.len() as u32;
        for (corner, color) in corners.into_iter().zip(colors) {
            self.positions.push(corner.to_array());
            self.normals.push(normal.to_array());
            self.colors.push(color);
        }
        self.indices.extend(order.map(|k| first + k as u32));
    }

    fn build(self, tile: f32) -> Mesh {
        let uvs: Vec<[f32; 2]> = self.uvs.iter().map(|[u, v]| [u / tile, v / tile]).collect();
        Self::empty_mesh()
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
            .with_inserted_indices(Indices::U32(self.indices))
    }

    /// The mesh of what is drawn in its colours alone, with no texture
    /// coordinates: the ground's blocks (see [`Self::quad`]).
    fn build_plain(self) -> Mesh {
        debug_assert!(
            self.uvs.is_empty(),
            "plain meshes take no texture coordinates"
        );
        Self::empty_mesh()
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
            .with_inserted_indices(Indices::U32(self.indices))
    }

    /// A mesh of triangles with nothing in it yet, kept in the main world
    /// too where the map editor may shape it in place (see `crate::editor`).
    fn empty_mesh() -> Mesh {
        let usage = if crate::editor::available() {
            RenderAssetUsages::default()
        } else {
            RenderAssetUsages::RENDER_WORLD
        };
        Mesh::new(PrimitiveTopology::TriangleList, usage)
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod tests {
    use super::*;

    /// The engine's demo circuit, the bay.
    fn bay() -> (Track, Terrain) {
        let circuit = crate::testing::demo_circuit();
        let track = Track::new(&circuit.layout);
        let terrain = Terrain::new(&track, &circuit.scenery);
        (track, terrain)
    }

    pub fn terrain_hugs_the_road_and_the_track_stays_dry_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        for circuit in circuits.iter() {
            let track = Track::new(&circuit.layout);
            let terrain = Terrain::new(&track, &circuit.scenery);
            let tunnels = Tunnels::new(&track, &circuit.scenery);
            let lap = track.lap_length();
            for index in (0..track.sample_count()).step_by(7) {
                let along = index as f32 * track.step_length();
                // En los puentes, debajo está la ría.
                if circuit
                    .scenery
                    .bridges
                    .iter()
                    .any(|b| b.span.contains(along, lap))
                {
                    continue;
                }
                for lateral in [-9.0, 0.0, 9.0] {
                    // There is no road past its walls: where it banks
                    // raised, on supports, its inside wall stands on the
                    // floor, and by a motocross track the ground past the
                    // tape goes its own way.
                    let wall = track.wall_at(index);
                    let lateral = f32::clamp(lateral, -wall, wall);
                    let road = track.surface_point(index, lateral);
                    let ground = terrain.height(Vec2::new(road.x, road.z));
                    // Over a tunnel, the road rests on its rock.
                    if tunnels
                        .beneath(&track, Vec2::new(road.x, road.z), TUNNEL_SHELL)
                        .is_some_and(|tunnel| track.height_beside(&tunnel) < road.y - 5.0)
                    {
                        continue;
                    }
                    let name = circuit.name;
                    // Por debajo del asfalto (si no, asomaría), pero muy cerca.
                    assert!(
                        ground < road.y + 0.02,
                        "el terreno tapa la carretera en {index} de {name}, a {lateral} m: \
                         {ground} sobre {}",
                        road.y
                    );
                    // Where it banks raised, its outside stands on risers:
                    // the ground is under its inside, as it would lie level.
                    let level = track.surface_point(index, 0.0).y - track.lift(index);
                    // (Under a jump, that of the ground it was built on.)
                    let under = road.y.min(level) - track.jump_at(index);
                    assert!(
                        ground > under - 0.4,
                        "hay un hueco bajo la carretera en {index} de {name}"
                    );
                    assert!(
                        road.y > SEA_LEVEL + 0.5,
                        "la carretera se moja en {index} de {name}"
                    );
                }
            }
        }
    }

    #[test]
    fn terrain_hugs_the_road_and_the_track_stays_dry() {
        terrain_hugs_the_road_and_the_track_stays_dry_on(&crate::testing::DEMO);
    }

    pub fn the_track_edge_is_where_the_earth_rises_inside_the_walls_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        for circuit in circuits.iter() {
            let track = Track::new(&circuit.layout);
            let terrain = Terrain::new(&track, &circuit.scenery);
            let edges = terrain.track_edges(&track);
            assert_eq!(edges.len(), 1 + track.side_roads().len());
            let edges = &edges[0];
            assert_eq!(edges.len(), track.sample_count());
            let mut inside = 0;
            for (index, sides) in edges.iter().enumerate() {
                let wall = track.wall_at(index);
                for (edge, side) in sides.iter().zip([1.0, -1.0]) {
                    assert!((track.half_width().min(wall)..=wall).contains(edge));
                    inside += usize::from(*edge < wall);
                    // Short of the edge, the earth is not above the road.
                    let road = track.surface_point(index, side * (edge - 0.15));
                    let earth = terrain.height(Vec2::new(road.x, road.z));
                    assert!(earth - road.y <= EARTH_RISE, "{} {index}", circuit.name);
                }
            }
            // Next to the rock faces, the earth comes in before the walls;
            // indoors, on a flat floor, there is none.
            // Nor on a circuit with no rock by its roads (one all on
            // bridges, or among smooth hills), or with its walls well short
            // of it (a narrow one).
            let by_the_road = |massif: &crate::world::scenery::Massif| {
                !massif.climbed
                    && track.distance_to_centerline(massif.center) < massif.radius + WALL_DISTANCE
            };
            let no_rock = circuit.scenery.cuttings.is_empty()
                && !circuit.scenery.massifs.iter().any(by_the_road)
                || track.wall() < WALL_DISTANCE - 2.0
                // (Nor where they stand farther off than most, the rock is
                // past them: see `Shaper::past_walls`.)
                || track.wall() > WALL_DISTANCE;
            assert!(
                inside > 0 || circuit.scenery.soil == Soil::Floor || no_rock,
                "{}",
                circuit.name
            );
        }
    }

    #[test]
    fn the_track_edge_is_where_the_earth_rises_inside_the_walls() {
        the_track_edge_is_where_the_earth_rises_inside_the_walls_on(&crate::testing::DEMO);
    }

    #[test]
    fn there_is_sea_to_the_west_and_mountains_to_the_north_east() {
        let (_, terrain) = bay();
        assert!(terrain.height(Vec2::new(-400.0, -200.0)) < SEA_LEVEL);
        assert!(terrain.height(Vec2::new(1000.0, -1000.0)) > 50.0);
    }

    pub fn an_island_has_a_river_under_its_bridge_on(circuits: &'static crate::circuits::Circuits) {
        let circuit = circuits.named("Turbo Bay");
        let track = Track::new(&circuit.layout);
        let terrain = Terrain::new(&track, &circuit.scenery);
        // Sea beyond the beach of the seafront, and land inside both loops
        // of the figure of eight.
        assert!(terrain.height(Vec2::new(-90.0, -100.0)) < SEA_LEVEL);
        assert!(terrain.height(Vec2::new(-22.0, -100.0)) > SEA_LEVEL + 1.0);
        assert!(terrain.height(Vec2::new(90.0, -150.0)) > SEA_LEVEL + 1.0);
        assert!(terrain.height(Vec2::new(420.0, -500.0)) > SEA_LEVEL + 1.0);
        // The bays between the loops, north and south of the waist.
        assert!(terrain.height(Vec2::new(120.0, -520.0)) < SEA_LEVEL);
        assert!(terrain.height(Vec2::new(330.0, -60.0)) < SEA_LEVEL);
        // The river runs in under the middle of the bridge.
        let bridge = circuit.scenery.bridges[0].span;
        let middle = track.index_at((bridge.from + bridge.to) / 2.0);
        let below = track.offset_point(middle, 0.0);
        assert!(
            terrain.height(below) < SEA_LEVEL,
            "{}",
            terrain.height(below)
        );
    }

    /// `lighthouse`: where the lighthouse stands, the scenery's own or one
    /// a theme of the game's puts there instead.
    pub fn the_road_dives_to_the_foot_of_a_lighthouse_in_full_view_on(
        circuits: &'static crate::circuits::Circuits,
        lighthouse: Vec2,
    ) {
        let circuit = circuits.named("Turbo Bay");
        let track = Track::new(&circuit.layout);
        let terrain = Terrain::new(&track, &circuit.scenery);
        let elevation = |along: f32| track.elevations()[track.index_at(along)];
        let point = |along: f32| track.centerline()[track.index_at(along)];
        // The road drops some 17 m from the top of the mountain road to the
        // foot of the lighthouse, in under 250 m, at over 11 % at its
        // steepest (and never over 13 %: see `slopes_and_banking_stay_rideable`).
        let top = (1380..1480).step_by(10).map(|a| elevation(a as f32));
        let top = top.fold(f32::MIN, f32::max);
        let near: Vec<f32> = (1300..1800)
            .step_by(5)
            .map(|a| a as f32)
            .filter(|&a| point(a).distance(lighthouse) < 70.0)
            .collect();
        let foot = near.iter().map(|&a| elevation(a)).fold(f32::MAX, f32::min);
        assert!(top - foot > 16.0, "{top} m down to {foot} m");
        let steepest = (1440..1640)
            .step_by(10)
            .map(|a| (elevation(a as f32) - elevation(a as f32 + 10.0)) / 10.0)
            .fold(0.0, f32::max);
        assert!(steepest > 0.11, "{steepest}");
        // It stands on a low cape, a little above the road.
        let base = terrain.height(lighthouse);
        assert!(base > foot && base < foot + 8.0, "{base} m over {foot} m");
        // All the way down the dive and round its foot, the whole tower is
        // in sight from the rider's eyes, over the ground.
        for along in (1480..1660).step_by(10).map(|a| a as f32) {
            let eye = point(along).extend(elevation(along) + 1.5);
            let foot_of_tower = lighthouse.extend(base + 1.0);
            for k in 1..60 {
                let t = k as f32 / 60.0;
                let at = eye.lerp(foot_of_tower, t);
                assert!(
                    terrain.height(at.truncate()) < at.z,
                    "at {along} m, the ground hides the lighthouse"
                );
            }
        }
    }

    pub fn a_road_passes_over_its_own_tunnel_on(circuits: &'static crate::circuits::Circuits) {
        let circuit = circuits.named("Turbo Bay");
        let track = Track::new(&circuit.layout);
        let terrain = Terrain::new(&track, &circuit.scenery);
        let tunnels = Tunnels::new(&track, &circuit.scenery);
        // Where the stretch coming down from the forest crosses the tunnel.
        let lap = track.lap_length();
        let tunnel = circuit.scenery.tunnels[0];
        let (below, above) = (0..track.sample_count())
            .filter(|&i| tunnel.contains(i as f32 * track.step_length(), lap))
            .flat_map(|i| (0..track.sample_count()).map(move |j| (i, j)))
            .filter(|&(i, j)| {
                !tunnel.contains(j as f32 * track.step_length(), lap)
                    && (i as f32 - j as f32).abs() > 200.0
            })
            .min_by(|&(a, b), &(c, d)| {
                let gap =
                    |i: usize, j: usize| track.centerline()[i].distance(track.centerline()[j]);
                gap(a, b).total_cmp(&gap(c, d))
            })
            .expect("the track crosses the tunnel");
        let point = track.centerline()[below];
        assert!(point.distance(track.centerline()[above]) < 2.0);
        let (low, high) = (track.elevations()[below], track.elevations()[above]);
        assert!(high - low > 14.0, "{low} m under {high} m");
        // On each level, the track is the road at that level.
        assert_eq!(track.nearest_index_at(point, low), below);
        assert_eq!(track.nearest_index_at(point, high), above);
        assert!((track.road_height_at(point, low) - low).abs() < 0.5);
        assert!((track.road_height_at(point, high) - high).abs() < 0.5);
        // The ground stays down at the tunnel, under the rock that carries
        // the road above.
        assert!(tunnels.beneath(&track, point, BURIED).is_some());
        assert!((terrain.height(point) - low).abs() < 0.1);
    }

    pub fn a_road_over_a_mine_climbs_its_mountain_and_passes_over_its_galleries_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        let circuit = circuits.named("Mina Dorada");
        let track = Track::new(&circuit.layout);
        let terrain = Terrain::new(&track, &circuit.scenery);
        let tunnels = Tunnels::new(&track, &circuit.scenery);
        let lap = track.lap_length();
        let step = track.step_length();
        let tunnel = circuit.scenery.tunnels[0];
        // Up and down the mountain the road is cut into its side, not sunk
        // in a canyon: past the flat ground beside it, the mountainside never
        // towers over it on both sides, and often falls away on one. (Where
        // it passes over the excavation, the rock of the excavation carries
        // it, and over the gully, its bridge.)
        let on_bridge = |along: f32| {
            circuit.scenery.bridges.iter().any(|bridge| {
                span(bridge.span.from - 20.0, bridge.span.to + 20.0).contains(along, lap)
            })
        };
        let on_mountain: Vec<usize> = (0..track.sample_count())
            .step_by(25)
            .filter(|&i| {
                let (point, road) = (track.centerline()[i], track.elevations()[i]);
                road > 30.0
                    && !tunnel.contains(i as f32 * step, lap)
                    && !on_bridge(i as f32 * step)
                    && tunnels.beneath(&track, point, BURIED + FLAT).is_none()
            })
            .collect();
        assert!(on_mountain.len() > 20, "{} points", on_mountain.len());
        let mut falls = 0;
        for &index in &on_mountain {
            let road = |lateral: f32| {
                let wall = lateral.clamp(-WALL_DISTANCE, WALL_DISTANCE);
                track.surface_point(index, wall).y
            };
            let beside =
                |lateral: f32| terrain.height(track.offset_point(index, lateral)) - road(lateral);
            for lateral in [FLAT - 1.0, 1.0 - FLAT] {
                assert!(beside(lateral).abs() < 0.3, "{index}: {}", beside(lateral));
            }
            let (left, right) = (beside(FLAT + 45.0), beside(-FLAT - 45.0));
            assert!(
                left.min(right) < 15.0,
                "a canyon at {index}: {left} {right}"
            );
            if left.min(right) < -4.0 {
                falls += 1;
            }
        }
        assert!(falls * 3 > on_mountain.len(), "falls away at {falls}");
        // Over the top it crosses the road through the mountain, high above
        // it.
        let (below, above) = (0..track.sample_count())
            .filter(|&i| tunnel.contains(i as f32 * step, lap))
            .flat_map(|i| (0..track.sample_count()).map(move |j| (i, j)))
            .filter(|&(_, j)| !tunnel.contains(j as f32 * step, lap))
            .min_by(|&(a, b), &(c, d)| {
                let gap =
                    |i: usize, j: usize| track.centerline()[i].distance(track.centerline()[j]);
                gap(a, b).total_cmp(&gap(c, d))
            })
            .expect("the track crosses the excavation");
        let point = track.centerline()[below];
        assert!(point.distance(track.centerline()[above]) < 2.0);
        let (low, high) = (track.elevations()[below], track.elevations()[above]);
        assert!(high - low > 50.0, "{low} m under {high} m");
        assert_eq!(track.nearest_index_at(point, low), below);
        assert_eq!(track.nearest_index_at(point, high), above);
        // The ground stays down in the excavation, under the rock that
        // carries the road above.
        assert!(tunnels.beneath(&track, point, BURIED).is_some());
        assert!((terrain.height(point) - low).abs() < 0.1);
    }

    #[test]
    fn an_open_pit_steps_down_to_the_water_bench_by_bench() {
        let pit = Pit {
            benches: 4,
            step: 3.0,
            tread: 8.0,
            spoil: 40.0,
        };
        let pitch = pit.tread + pit.step * PIT_FACE;
        let foot = SEA_LEVEL + PIT_FOOT;
        // Under the water, the ground is as it was.
        assert_eq!(pit_ground(&pit, -5.0, -9.0), -9.0);
        // Each bench is level, a step above the one below it, and the faces
        // between them are steep.
        for bench in 0..4 {
            let middle = (bench as f32 + 0.5) * pitch + pit.step * PIT_FACE / 2.0;
            let level = foot + (bench + 1) as f32 * pit.step;
            for along in [middle - 2.0, middle, middle + 2.0] {
                assert!((pit_ground(&pit, along, 0.0) - level).abs() < 1e-4);
            }
            let face = bench as f32 * pitch;
            let rise =
                pit_ground(&pit, face + pit.step * PIT_FACE, 0.0) - pit_ground(&pit, face, 0.0);
            assert!((rise - pit.step).abs() < 1e-4);
        }
        // Past the rim, the spoil slopes down to the ground round about, or,
        // cut into higher ground, the benches go on up into it, a step at a
        // time, until they reach it.
        let width = 4.0 * pitch;
        let rim = foot + 4.0 * pit.step;
        assert!((pit_ground(&pit, width + 1.0, 2.0) - rim).abs() < 0.1);
        assert_eq!(pit_ground(&pit, width + pit.spoil + 1.0, 2.0), 2.0);
        let above = width + 0.5 * pitch + pit.step * PIT_FACE / 2.0;
        assert!((pit_ground(&pit, above, 30.0) - (rim + pit.step)).abs() < 1e-4);
        assert!((pit_ground(&pit, above + pitch, 30.0) - (rim + 2.0 * pit.step)).abs() < 1e-4);
        assert_eq!(pit_ground(&pit, width + 10.0 * pitch, 30.0), 30.0);
    }

    pub fn a_mine_s_lake_is_the_bottom_of_an_open_pit_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        let circuit = circuits.named("Mina Dorada");
        let (Some(pit), Coast::Sea(waters)) = (&circuit.scenery.pit, &circuit.scenery.coast) else {
            panic!("{} has an open pit round its lake", circuit.name);
        };
        let track = Track::new(&circuit.layout);
        let terrain = Terrain::new(&track, &circuit.scenery);
        let lake = Vec2::new(-1225.0, -626.0);
        assert!(waters.distance(lake) < 0.0 && terrain.height(lake) < SEA_LEVEL);
        // Out from the middle of the lake, away from the roads, past the
        // water the ground steps up bench by bench to the rim.
        let pitch = pit.tread + pit.step * PIT_FACE;
        let foot = SEA_LEVEL + PIT_FOOT;
        let mut seen = 0;
        for k in 0..24 {
            let angle = k as f32 / 24.0 * std::f32::consts::TAU;
            let out = Vec2::new(angle.cos(), angle.sin());
            let Some(shore) = (0..600)
                .map(|m| m as f32)
                .find(|&m| waters.distance(lake + out * m) >= 0.0)
            else {
                continue;
            };
            let benches = shore..shore + pit.benches as f32 * pitch;
            let clear = (0..=10).all(|i| {
                let point =
                    lake + out * (benches.start + (benches.end - benches.start) * i as f32 / 10.0);
                track.nearest(point).distance > FLAT + 40.0
            });
            if !clear {
                continue;
            }
            seen += 1;
            for bench in 0..pit.benches {
                // Where the ray crosses the middle of each bench: the shore
                // wanders, and the benches with it.
                let middle = (bench as f32 + 0.5) * pitch + pit.step * PIT_FACE / 2.0;
                let along = (0..2400)
                    .map(|q| shore + q as f32 * 0.25)
                    .find(|&m| waters.distance(lake + out * m) >= middle)
                    .expect("the ray crosses every bench");
                let level = foot + (bench + 1) as f32 * pit.step;
                let ground = terrain.height(lake + out * along);
                assert!(
                    (ground - level).abs() < 0.5 * pit.step,
                    "{k} {bench}: {ground} {level}"
                );
            }
        }
        assert!(seen >= 8, "{seen} rays clear of the roads");
    }

    pub fn a_checkered_island_has_checkerboard_cliffs_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        let circuit = circuits.named("Loop Island");
        let track = Track::new(&circuit.layout);
        let terrain = Terrain::new(&track, &circuit.scenery);
        assert_eq!(terrain.soil, Soil::Checkered);
        // Sea all round, beyond the beach of the south shore and offshore
        // to the west, and the sea comes in under the middle of the bridge.
        assert!(terrain.height(Vec2::new(200.0, 260.0)) < SEA_LEVEL);
        assert!(terrain.height(Vec2::new(-300.0, -200.0)) < SEA_LEVEL);
        let bridge = circuit.scenery.bridges[0].span;
        let middle = track.index_at((bridge.from + bridge.to) / 2.0);
        assert!(terrain.height(track.offset_point(middle, 0.0)) < SEA_LEVEL);
        // The walls of the tunnel stand well above the road.
        let tunnel = circuit.scenery.tunnels[0];
        let index = track.index_at((tunnel.from + tunnel.to) / 2.0);
        let road = track.surface_point(index, 0.0).y;
        for side in [-1.0, 1.0] {
            let wall = terrain.height(track.offset_point(index, side * (FLAT + 15.0)));
            assert!(wall - road > 10.0, "{} m", wall - road);
        }
    }

    #[test]
    fn rock_walls_rise_beside_the_main_straight() {
        let (track, terrain) = bay();
        // A 200 m de la meta, la roca está a la derecha (-) y no a la izquierda.
        let index = (200.0 / track.step_length()) as usize;
        let road = track.surface_point(index, 0.0).y;
        let right = terrain.height(track.offset_point(index, -(FLAT + 15.0)));
        let left = terrain.height(track.offset_point(index, FLAT + 15.0));
        assert!(right - road > 8.0, "pared de {} m", right - road);
        assert!(left - road < 3.0);
    }

    #[test]
    fn piecewise_values_wrap_around_the_lap() {
        let points = [(100.0, 10.0), (500.0, 20.0)];
        assert_eq!(interpolate(&points, 1000.0, 300.0), 15.0);
        // Después del último, hacia el primero de la vuelta siguiente.
        assert_eq!(interpolate(&points, 1000.0, 800.0), 15.0);
        assert!((interpolate(&points, 1000.0, 50.0) - 10.833).abs() < 0.01);
    }

    #[test]
    fn signed_distance_is_positive_inside() {
        let square = [
            Vec2::ZERO,
            Vec2::new(10.0, 0.0),
            Vec2::new(10.0, 10.0),
            Vec2::new(0.0, 10.0),
        ];
        assert_eq!(signed_distance(&square, Vec2::new(5.0, 3.0)), 3.0);
        assert_eq!(signed_distance(&square, Vec2::new(5.0, -2.0)), -2.0);
    }

    #[test]
    fn the_grass_is_many_greens_darker_in_forests_and_as_dark_as_its_circuit() {
        let up = Vec3::Y;
        let luma = |tint: Color| {
            let l = tint.to_linear();
            0.2126 * l.red + 0.7152 * l.green + 0.0722 * l.blue
        };
        // Not one green: their hues spread across the land.
        let warmth: Vec<f32> = (0..60)
            .map(|k| {
                let p = Vec3::new(k as f32 * 97.0, 10.0, k as f32 * 61.0);
                let l = grass_tint(p, up, 0.0).to_linear();
                l.red / l.green
            })
            .collect();
        let spread = warmth.iter().fold(f32::MIN, |a, &b| a.max(b))
            - warmth.iter().fold(f32::MAX, |a, &b| a.min(b));
        assert!(spread > 0.15, "{spread}");
        // Forests up the hills and over the wild land, much darker than the
        // meadows below; lush by the water.
        for k in 0..20 {
            let at = |height: f32| Vec3::new(k as f32 * 131.0, height, k as f32 * -77.0);
            let meadow = luma(grass_tint(at(20.0), up, 0.0));
            assert!(luma(grass_tint(at(220.0), up, 0.0)) < 0.6 * meadow);
            assert!(luma(grass_tint(at(20.0), up, 1.0)) < 0.6 * meadow);
            // Darkest in the wild, at the foot of the mountains.
            let hill = luma(grass_tint(at(220.0), up, 0.0));
            assert!(luma(grass_tint(at(220.0), up, 1.0)) < 0.75 * hill);
        }
        // A circuit's shade darkens it, its green the most.
        let tint = Color::srgb(0.9, 1.0, 0.8);
        let [r, g, b, _] = shaded(tint, 0.4);
        let linear = tint.to_linear();
        assert!((r - linear.red * 0.4).abs() < 1e-5 && (b - linear.blue * 0.4).abs() < 1e-5);
        assert!(g < linear.green * 0.4);
        assert_eq!(shaded(tint, 1.0), linear.to_f32_array());
    }

    #[test]
    fn mediterranean_greens_are_many_tones_shading_into_each_other() {
        // Over an island, on level ground: dry straw (redder than
        // the photo's green) in places and dark scrub in others...
        let up = Vec3::Y;
        let tint = |x: f32, z: f32| mediterranean_tint(Vec3::new(x, 15.0, z), up, 0.0).to_linear();
        let (mut straw, mut scrub, mut count) = (0, 0, 0);
        for i in 0..60 {
            for j in 0..60 {
                let t = tint(i as f32 * 17.0, j as f32 * -23.0);
                straw += usize::from(t.red > 1.6);
                scrub += usize::from(t.green < 0.4);
                count += 1;
            }
        }
        assert!(straw * 20 > count, "straw {straw} of {count}");
        assert!(scrub * 20 > count, "scrub {scrub} of {count}");
        // ...shading into each other, never in a step from one metre to the
        // next.
        for i in 0..2000 {
            let (x, z) = (i as f32 * 1.0, (i as f32 * 0.37).sin() * 300.0);
            let (a, b) = (tint(x, z), tint(x + 1.0, z));
            let step = (a.red - b.red).abs() + (a.green - b.green).abs() + (a.blue - b.blue).abs();
            assert!(step < 0.6, "a step of {step} at {x}, {z}");
        }
    }

    #[test]
    fn each_track_s_greens_are_its_own() {
        for k in 0..20 {
            let p = Vec3::new(k as f32 * 83.0, 15.0 + k as f32 * 9.0, k as f32 * -47.0);
            let up = Vec3::Y;
            // The lawn stays the arcade lawn, wild land or not.
            assert_eq!(greens_tint(Greens::Lawn, p, up, 1.0), lawn_tint(p, up));
            assert_eq!(greens_tint(Greens::Lawn, p, up, 0.0), lawn_tint(p, up));
            // The countryside's are its own, forest in the wild.
            assert_eq!(
                greens_tint(Greens::Countryside, p, up, 1.0),
                grass_tint(p, up, 1.0)
            );
            // A lush land's, greener than the countryside's but its
            // forests the same.
            let (lush, plain) = (
                greens_tint(Greens::Lush, p, up, 0.0).to_srgba(),
                grass_tint(p, up, 0.0).to_srgba(),
            );
            if p.y < FOREST_FROM {
                assert!(
                    lush.green / lush.red > plain.green / plain.red,
                    "{lush:?} {plain:?}"
                );
            }
            assert_eq!(
                greens_tint(Greens::Lush, p, up, 1.0),
                grass_tint(p, up, 1.0)
            );
        }
    }

    #[test]
    fn the_tallest_mountains_are_bare_over_the_tree_line_and_snowy_over_the_snow_line() {
        let up = Vec3::Y;
        let steep = Vec3::new(0.9, 0.4, 0.0).normalize();
        for k in 0..30 {
            let at = |height: f32| Vec3::new(k as f32 * 53.0, height, k as f32 * 29.0);
            assert_eq!(classify(at(200.0), up), Ground::Grass);
            // Bare above the tree line (or already under snow, where the
            // snow line dips down a ravine).
            assert_ne!(
                classify(at(TREE_LINE + TREE_LINE_REACH + 1.0), up),
                Ground::Grass
            );
            assert_eq!(classify(at(SNOW_LINE + SNOW_REACH + 1.0), up), Ground::Snow);
            assert_eq!(
                classify(at(SNOW_LINE + SNOW_REACH + 1.0), steep),
                Ground::Rock
            );
        }
    }

    #[test]
    fn turf_is_grass_up_to_as_steep_as_it_says() {
        let facing = |up: f32| Vec3::new((1.0 - up * up).sqrt(), up, 0.0);
        let ground = |up: f32, turf: Option<f32>| {
            ground_of(
                20.0,
                SNOW_LINE,
                TREE_LINE,
                facing(up),
                0.0,
                turf,
                BEACH_HEIGHT,
            )
        };
        // Elsewhere, rock wherever it is steeper than a cliff.
        assert_eq!(ground(0.9, None), Ground::Grass);
        assert_eq!(ground(0.7, None), Ground::Rock);
        // On turf, grass steeper than that, up to its own steepest.
        assert_eq!(ground(0.7, Some(0.6)), Ground::Grass);
        assert_eq!(ground(0.5, Some(0.6)), Ground::Rock);
        assert_eq!(ground(0.5, Some(0.45)), Ground::Grass);
        assert_eq!(ground(0.3, Some(0.45)), Ground::Rock);
    }

    #[test]
    fn the_grass_of_a_bank_goes_down_to_the_water_where_a_beach_would_be() {
        let turf = |banks| {
            [Turf {
                center: Vec2::ZERO,
                radius: 50.0,
                steepest: 0.45,
                banks,
            }]
        };
        let ground = |x: f32, up: f32, banks: bool| {
            let p = Vec3::new(x, SEA_LEVEL + up, 0.0);
            let turf = turf(banks);
            look(&site(p, Soil::Rock, None, &turf, 0.0, 0.0, 1.0, None), None).0
        };
        assert_eq!(ground(10.0, 0.5, false), Ground::Sand);
        assert_eq!(ground(10.0, 0.5, true), Ground::Grass);
        // Under the water, and off it, as anywhere.
        assert_eq!(ground(10.0, -2.0, true), Ground::Sand);
        assert_eq!(ground(60.0, 0.5, true), Ground::Sand);
    }

    #[test]
    fn granite_on_turf_is_green_with_moss_in_patches_and_more_on_ledges() {
        let sheer = Vec3::X;
        let ledge = Vec3::new(0.6, 0.8, 0.0);
        let greener = |[r, g, b, _]: [f32; 4]| g / (0.5 * (r + b));
        let mut mossy_faces = 0;
        let mut bare_faces = 0;
        for k in 0..400 {
            let p = Vec3::new(k as f32 * 3.7, 30.0, k as f32 * -2.3);
            assert!(mossy(p, ledge) >= mossy(p, sheer));
            // Grey off turf.
            let grey = granite_vertex_color(p, sheer, 0.0);
            assert!(greener(grey) < 1.05, "{grey:?}");
            let moss = mossy(p, sheer);
            if moss > 0.8 {
                mossy_faces += 1;
                assert!(greener(granite_vertex_color(p, sheer, 1.0)) > 1.4);
            } else if moss < 0.2 {
                bare_faces += 1;
            }
        }
        // In patches: much of it, not all.
        assert!(
            mossy_faces > 100 && bare_faces > 40,
            "{mossy_faces} {bare_faces}"
        );
    }

    #[test]
    fn karst_is_pale_rock_on_its_faces_and_in_patches_on_its_slopes() {
        let at = |k: usize| Vec3::new(k as f32 * 7.3, 30.0, k as f32 * -4.9);
        let ground = |p: Vec3, up: f32| laid(Soil::Karst, None, p, 0.0, up);
        let bare = (0..400).filter(|&k| ground(at(k), 0.9).is_some()).count();
        assert!((40..360).contains(&bare), "{bare} of 400");
        for k in 0..400 {
            // Its faces are rock everywhere; its level ground, nowhere.
            assert_eq!(ground(at(k), 0.5), Some(Ground::Rock));
            assert_eq!(ground(at(k), 1.0), None);
            // Neither ochre nor blue, but where scrub grows on it.
            let [r, _, b, _] = karst_vertex_color(Ground::Rock, at(k), Vec3::X);
            assert!((0.95..2.2).contains(&(r / b)), "{r} {b}");
        }
    }

    #[test]
    fn a_glacier_is_snow_whatever_its_height_and_ice_on_its_steep_faces() {
        let at =
            |height: f32, up: f32| laid(Soil::Ice, None, Vec3::new(10.0, height, 5.0), 0.0, up);
        assert_eq!(
            (at(0.2, 1.0), at(90.0, 0.95)),
            (Some(Ground::Snow), Some(Ground::Snow))
        );
        assert_eq!(at(20.0, 0.3), Some(Ground::Rock));
        assert_eq!(laid(Soil::Rock, None, Vec3::ZERO, 0.0, 1.0), None);
        // Its snow is near white and its ice blue.
        let snow = ice_vertex_color(Ground::Snow, Vec3::new(3.0, 5.0, 8.0), Vec3::Y);
        let ice = ice_vertex_color(Ground::Rock, Vec3::new(3.0, 5.0, 8.0), Vec3::X);
        assert!(snow[0] > 0.6 && ice[2] > 1.3 * ice[0], "{snow:?} {ice:?}");
    }

    #[test]
    fn dry_land_is_sand_but_on_its_faces_and_not_past_its_edge() {
        let deserts = [Desert {
            center: Vec2::new(100.0, -40.0),
            radius: 80.0,
        }];
        let at = |x: f32, up: f32| dry(&deserts, Vec3::new(x, 12.0, -40.0), up);
        assert_eq!(at(100.0, 1.0), Some(Ground::Sand));
        assert_eq!(at(130.0, 0.95), Some(Ground::Sand));
        assert_eq!(at(100.0, 0.3), None);
        assert_eq!(at(200.0, 1.0), None);
        assert_eq!(dry(&[], Vec3::ZERO, 1.0), None);
        // Its sand ochre, a beach's as it was.
        let white = [1.0; 4];
        let inland = dried(white, Ground::Sand, Vec3::new(100.0, 12.0, -40.0), &deserts);
        assert!(inland[0] > inland[1] && inland[1] > inland[2]);
        let beach = dried(white, Ground::Sand, Vec3::new(100.0, 0.5, -40.0), &deserts);
        assert_eq!(beach, white);
    }

    #[test]
    fn over_a_circuit_s_snow_line_all_is_snow_but_its_steep_faces() {
        use crate::world::scenery::Species;
        let line = SnowLine {
            from: 190.0,
            reach: 25.0,
            steepest: 0.62,
        };
        let ground = |y: f32, mountain: f32, up: f32| {
            let at = |k: usize| Vec3::new(k as f32 * 9.0, y, k as f32 * -4.0);
            let under =
                (0..200).filter(|&k| snowed_over(Some(line), at(k), mountain, up).is_some());
            under.count()
        };
        assert_eq!((ground(216.0, 0.0, 1.0), ground(164.0, 0.0, 1.0)), (200, 0));
        // It wanders up and down between.
        assert!((20..180).contains(&ground(190.0, 0.0, 1.0)));
        // Steep faces are bare, but for on the mountains round it.
        assert_eq!((ground(260.0, 0.0, 0.5), ground(260.0, 1.0, 0.5)), (0, 200));
        assert!(snowed_over(None, Vec3::Y * 500.0, 0.0, 1.0).is_none());
        // Firs up to it and a way over it, laden with snow; nothing else.
        let tree = |kind, y| line.tree(kind, Vec3::Y * y, 0.5);
        assert_eq!(tree(Species::Fir, 100.0), Some(Species::Fir));
        assert_eq!(tree(Species::Fir, 200.0), Some(Species::SnowyFir));
        assert_eq!(tree(Species::Fir, 320.0), None);
        assert_eq!(tree(Species::Poplar, 100.0), Some(Species::Poplar));
        assert_eq!(tree(Species::Poplar, 230.0), None);
    }

    #[test]
    fn snow_lies_in_patches_in_the_middle_of_its_field_and_not_past_its_edge() {
        let fields = [Snowfield {
            center: Vec2::new(300.0, 60.0),
            radius: 200.0,
            cover: 0.6,
        }];
        // How much of a ring of land so far from its middle is under snow.
        let share = |out: f32| {
            let under = (0..400)
                .map(|k| Vec2::from_angle(k as f32 * 0.7) * (out + (k % 20) as f32))
                .filter(|&at| {
                    let p = Vec3::new(300.0 + at.x, 90.0, 60.0 + at.y);
                    snowed(&fields, p, 1.0) == Some(Ground::Snow)
                });
            under.count() as f32 / 400.0
        };
        let (middle, edge) = (share(20.0), share(170.0));
        assert!((0.3..0.95).contains(&middle), "{middle}");
        assert!(edge < 0.6 * middle, "{edge} of {middle}");
        assert_eq!(share(201.0), 0.0);
        // Nor on a steep face.
        let bare = (0..50).all(|k| {
            let p = Vec3::new(290.0 + k as f32, 90.0, 60.0);
            snowed(&fields, p, 0.4).is_none()
        });
        assert!(bare);
    }

    #[test]
    fn a_city_s_ground_is_paved_down_to_its_quays() {
        let laid_as = |up: f32| laid(Soil::City, None, Vec3::new(10.0, 3.0, 5.0), 0.0, up);
        assert_eq!(laid_as(1.0), Some(Ground::Sand));
        assert_eq!(laid_as(0.3), Some(Ground::Rock));
        let block = |x: f32| city_vertex_color(Ground::Sand, Vec3::new(x, 5.0, 9.0));
        // A grey, not much bluer than red, and not one for every block.
        for color in (0..9).map(|k| block(BLOCK * (k as f32 + 0.5))) {
            assert!(color[2] < 1.1 * color[0] && (0.3..0.95).contains(&color[0]));
        }
        assert_ne!(block(5.0), block(5.0 + 3.0 * BLOCK));
    }

    #[test]
    fn the_ground_stays_low_beside_a_city_s_motorway_and_a_gorge_s_viaduct() {
        let beside = |soil: &str, massifs: &str| {
            let text = format!(
                "(coast: Inland(), hills: 0.0, greens: Lawn, grass_shade: 0.5,
                  curbs: [(1.0, 0.0, 0.0), (1.0, 1.0, 1.0)],
                  bridges: [(span: Span(120.0, 700.0), style: Viaduct)],
                  houses: (max: 0, paints: [], style: Cottage), massifs: [{massifs}],
                  soil: {soil}, sky: Day, water: Sea)"
            );
            let scenery = crate::circuits::data::parse::<Scenery>("city.ron", String::leak(text))
                .expect("it is a scenery");
            let mut layout = crate::testing::motocross_oval(&[]);
            layout.elevation = &[
                (0.0, 2.0),
                (120.0, 2.0),
                (260.0, 22.0),
                (560.0, 22.0),
                (700.0, 2.0),
            ];
            let track = Track::new(&layout);
            let terrain = Terrain::new(&track, Box::leak(Box::new(scenery)));
            let at = track.offset_point(track.index_at(400.0), 60.0);
            let away = track.offset_point(track.index_at(400.0), -90.0);
            terrain.height(at).max(terrain.height(away))
        };
        let (city, hills) = (beside("City", ""), beside("Rock", ""));
        assert!(city < 6.0 && hills > city + 4.0, "{city} and {hills}");
        // On a mountain made for the road, wherever that is.
        let mountain = "(center: (4000.0, 0.0), radius: 200.0, height: 90.0, climbed: true)";
        let gorge = beside("Rock", mountain);
        assert!(gorge < 6.0, "{gorge}");
    }

    #[test]
    fn a_stadium_s_floor_is_earth_even_down_the_sides_of_its_mounds() {
        let laid_as = |up: f32| laid(Soil::Arena, None, Vec3::new(10.0, 3.0, 5.0), 0.0, up);
        assert_eq!(
            (laid_as(1.0), laid_as(0.3)),
            (Some(Ground::Sand), Some(Ground::Sand))
        );
        assert!(Soil::Arena.laid_flat() && Soil::Floor.laid_flat() && !Soil::Rock.laid_flat());
        for k in 0..40 {
            let p = Vec3::new(k as f32 * 7.3, 2.0, k as f32 * -4.1);
            // Brown, and darker down a side.
            let [r, g, b, _] = arena_vertex_color(p, Vec3::Y);
            assert!(r * 0.55 > g * 0.48 && g * 0.48 > b * 0.36, "{r} {g} {b}");
            let side = arena_vertex_color(p, Vec3::new(0.7, 0.7, 0.0));
            assert!(side[0] < r, "{side:?}");
        }
    }

    #[test]
    fn a_volcano_is_dark_ash_and_rock_reddened_low_over_its_lava() {
        let at = |up: f32| laid(Soil::Basalt, None, Vec3::new(10.0, 70.0, 5.0), 0.0, up);
        assert_eq!((at(1.0), at(0.3)), (Some(Ground::Sand), Some(Ground::Rock)));
        let high = Vec3::new(3.0, SEA_LEVEL + 40.0, 8.0);
        let low = Vec3::new(3.0, SEA_LEVEL + 1.0, 8.0);
        let ash = basalt_vertex_color(Ground::Sand, high, Vec3::Y, 0.0);
        let rock = basalt_vertex_color(Ground::Rock, high, Vec3::X, 0.0);
        assert!(
            ash[..3].iter().chain(&rock[..3]).all(|&c| c < 0.5),
            "{ash:?} {rock:?}"
        );
        // Neither has a colour of its own to speak of, away from the lava.
        assert!(
            ash[0] < 1.3 * ash[2] && rock[0] < 2.5 * rock[2],
            "{ash:?} {rock:?}"
        );
        let lit = basalt_vertex_color(Ground::Rock, low, Vec3::X, 0.0);
        assert!(lit[0] > rock[0] + 0.5 && lit[0] > 2.5 * lit[1], "{lit:?}");
        // Nor low down, far from its shore.
        let far = basalt_vertex_color(Ground::Rock, low, Vec3::X, 80.0);
        assert!(far[0] < 0.5, "{far:?}");
    }

    /// A desert of dunes round a circuit, a river 400 m to its east, with a
    /// terrace past the fine ground to its west.
    fn a_desert() -> (Track, Terrain) {
        let text = "(coast: Inland(rivers: [
                (points: [((600.0, -2000.0), 30.0), ((600.0, 2000.0), 30.0)])]),
              hills: 5.0, dunes: Some((height: 14.0, length: 120.0, toward: (1.0, 0.3))),
              terraces: [
                (center: (-560.0, 0.0), radius: 150.0, height: 17.0, skirt: 60.0)],
              greens: Countryside, grass_shade: 0.5,
              curbs: [(1.0, 0.0, 0.0), (1.0, 1.0, 1.0)], paving: Dirt(Sand),
              houses: (max: 0, paints: [], style: Cottage),
              soil: Dunes, sky: Day, water: River)";
        let scenery =
            crate::circuits::data::parse::<Scenery>("desert.ron", text).expect("it is a scenery");
        let track = Track::new(&crate::testing::motocross_oval(&[]));
        let terrain = Terrain::new(&track, Box::leak(Box::new(scenery)));
        (track, terrain)
    }

    #[test]
    fn a_desert_is_sand_whatever_its_slope_and_green_by_its_river() {
        let (track, terrain) = a_desert();
        let mut steepest = 0.0f32;
        for k in 0..2500 {
            let point = Vec2::new(
                (k % 50) as f32 * 18.0 - 250.0,
                (k / 50) as f32 * 18.0 - 450.0,
            );
            if track.nearest(point).distance < 30.0 {
                continue;
            }
            let water = (point.x - 600.0).abs() - 30.0;
            let normal = terrain.normal(point);
            if water > 70.0 {
                assert_eq!(terrain.ground(point), Ground::Sand, "{point}");
                steepest = steepest.max(1.0 - normal.y);
            }
        }
        assert!(steepest > 0.05, "there are dunes: {steepest}");
        // The strip beside its river, past the beach.
        let bank = (0..1200).map(|k| Vec2::new(566.0 - (k % 6) as f32 * 4.0, k as f32 - 600.0));
        let green = bank
            .filter(|&point| terrain.ground(point) == Ground::Grass)
            .count();
        assert!(green > 200, "and green by the river: {green} of 1200");
    }

    #[test]
    fn a_terrace_is_level_past_the_fine_ground_too() {
        let (_, terrain) = a_desert();
        for k in 0..100 {
            let (turn, out) = (k as f32 * 2.4, 6.0 * (k as f32).sqrt());
            let point = Vec2::new(-560.0, 0.0) + out * Vec2::from_angle(turn);
            let height = terrain.height(point);
            assert!((height - 17.0).abs() < 0.05, "{height} at {point}");
        }
    }

    #[test]
    fn axis_is_fine_inside_and_coarse_outside() {
        let axis = axis(-100.0, 100.0, 0.0);
        assert!(axis.windows(2).all(|w| w[1] > w[0]));
        assert!(axis.windows(2).all(|w| w[1] - w[0] < COARSEST + 1e-3));
        assert!(axis[0] <= -EXTENT && *axis.last().unwrap() >= EXTENT);
        let (i, _) = locate(&axis, 0.0);
        assert!((axis[i + 1] - axis[i] - FINE_SPACING).abs() < 1e-3);
    }

    pub fn snow_lies_on_down_the_gullies_of_the_mountains_and_forest_climbs_them_on(
        circuits: &'static crate::circuits::Circuits,
        name: &str,
    ) {
        let circuit = circuits
            .iter()
            .find(|circuit| circuit.name == name)
            .unwrap();
        let track = Track::new(&circuit.layout);
        let terrain = Terrain::new(&track, &circuit.scenery);
        // About the snow line and the tree line on the volcano, by points of
        // the grid down its gullies and up its ridges.
        let share = |hollow: f32, ground: Ground, from: f32, to: f32| {
            let (mut of, mut count) = (0, 0);
            for (index, site) in terrain.sites.iter().enumerate() {
                let here = terrain.hollow[index];
                let fits = if hollow > 0.0 {
                    here > hollow
                } else {
                    here < hollow
                };
                if terrain.mountain[index] < 0.9 || !fits || !(from..to).contains(&site.height) {
                    continue;
                }
                of += 1;
                count += usize::from(look(site, None).0 == ground);
            }
            assert!(of > 20, "{of} points");
            count as f32 / of as f32
        };
        let (snow, bare) = (
            share(0.3, Ground::Snow, 480.0, 640.0),
            share(-0.3, Ground::Snow, 480.0, 640.0),
        );
        assert!(
            snow > bare + 0.2,
            "snow down the gullies {snow}, on the ridges {bare}"
        );
        let (forest, scree) = (
            share(0.3, Ground::Grass, 360.0, 460.0),
            share(-0.3, Ground::Grass, 360.0, 460.0),
        );
        assert!(
            forest > scree + 0.2,
            "forest up the gullies {forest}, the ridges {scree}"
        );
    }

    pub fn the_borders_between_grounds_run_smoothly_not_in_steps_on(
        circuits: &'static crate::circuits::Circuits,
        name: &str,
    ) {
        // The named circuit: fields of flowers, beaches, and a volcano with
        // a tree line and snow on its top.
        let circuit = circuits
            .iter()
            .find(|circuit| circuit.name == name)
            .unwrap();
        let track = Track::new(&circuit.layout);
        let terrain = Terrain::new(&track, &circuit.scenery);
        // What is drawn at a point, against what the ground there is: drawn
        // by whole triangles, it is wrong up to half a cell either side of
        // every border, in steps; cut along the borders, hardly ever.
        let (mut cut, mut whole, mut borders) = (0, 0, 0);
        let (low, high) = (
            Vec2::new(terrain.xs[0], terrain.zs[0]),
            Vec2::new(*terrain.xs.last().unwrap(), *terrain.zs.last().unwrap()),
        );
        let step = 9.7;
        for z in 0..((high.y - low.y) / step) as usize {
            for x in 0..((high.x - low.x) / step) as usize {
                let point = low + Vec2::new(x as f32, z as f32) * step;
                let (corners, indices) = terrain.triangle_at(point);
                let [a, b, c] = corners;
                let face = (b - a).cross(c - a).normalize();
                // On the triangle, as drawn.
                let height = a.y - (face.x * (point.x - a.x) + face.z * (point.y - a.z)) / face.y;
                let truth = look(&terrain.site(Vec3::new(point.x, height, point.y)), None);
                if terrain.look_drawn(point) != truth {
                    cut += 1;
                }
                if look(&terrain.site((a + b + c) / 3.0), None) != truth {
                    whole += 1;
                }
                // Cut, a triangle's pieces cover it, turning its way.
                let looks = indices.map(|index| look(&terrain.sites[index], None));
                if looks[0] != looks[1] || looks[1] != looks[2] {
                    borders += 1;
                    let flat = corners.map(|corner| Vec2::new(corner.x, corner.z));
                    let area = |[p, q, r]: [Vec2; 3]| (q - p).perp_dot(r - p);
                    let pieces: Vec<f32> = terrain
                        .cut(corners, looks, None)
                        .into_iter()
                        .flatten()
                        .map(|(_, weights)| {
                            area(weights.map(|w| flat[0] * w.x + flat[1] * w.y + flat[2] * w.z))
                        })
                        .collect();
                    assert!(pieces.len() == 3 || pieces.len() == 6, "{pieces:?}");
                    let whole_area = area(flat);
                    assert!(pieces.iter().all(|piece| piece * whole_area > 0.0));
                    let sum: f32 = pieces.iter().sum();
                    assert!((sum - whole_area).abs() < 1e-3 * whole_area.abs());
                }
            }
        }
        assert!(
            borders > 1000 && whole > 300,
            "{borders} {whole}: borders to look at"
        );
        assert!(
            cut * 5 < whole,
            "{cut} wrong where whole triangles get {whole}"
        );
    }
    #[test]
    fn a_circuit_s_look_reads_from_its_file() {
        use crate::world::scenery::Look;
        assert_eq!(Look::default(), Look::Smooth);
        assert_eq!(Look::Smooth.voxel_size(), None);
        let look: Look = ron::from_str("Voxel(size: 1.0, shades: Some(12))").unwrap();
        assert_eq!(
            (look.voxel_size(), look.voxel_shades()),
            (Some(1.0), Some(12))
        );
        let look: Look = ron::from_str("Voxel(size: 0.0)").unwrap();
        assert_eq!((look.voxel_size(), look.voxel_shades()), (Some(0.25), None));
        assert!(ron::from_str::<Look>("Voxel(size: 1.0, steps: 3.0)").is_err());
    }

    /// The demo circuit's ground as voxels, `size` metres at their smallest.
    fn bay_in_blocks(size: f32) -> (Track, Terrain) {
        let (track, mut terrain) = bay();
        let scenery = &crate::testing::demo_circuit().scenery;
        terrain.voxel = Some(VoxelGrid::new(
            &track,
            scenery,
            terrain.fine,
            size,
            Some(12),
        ));
        (track, terrain)
    }

    #[test]
    fn the_blocks_are_smallest_by_the_road_and_grow_away_from_it() {
        let (track, terrain) = bay_in_blocks(1.0);
        let grid = terrain.voxel.as_ref().unwrap();
        let on_road = track.centerline()[0];
        assert_eq!(grid.block_at(on_road), 1.0);
        assert_eq!(grid.block_at(on_road + Vec2::new(18.0, 0.0)), 1.0);
        // Far off, inside the grid, and past it, the biggest.
        let corner = grid.origin + Vec2::splat(1.0);
        assert!(grid.contains(corner));
        assert_eq!(grid.block_at(corner), 8.0);
        assert!(!grid.contains(grid.origin - Vec2::ONE));
        assert_eq!(grid.block_at(grid.origin - Vec2::ONE), 8.0);
        // Never smaller further off.
        let mut last = 0.0;
        for metres in (0..400).step_by(8) {
            let block = grid.block_at(on_road + Vec2::new(-(metres as f32), 0.0));
            assert!(block >= last, "{block} m at {metres} m, after {last} m");
            last = block;
        }
        assert!(last >= 4.0, "{last}");
    }

    #[test]
    fn as_voxels_the_ground_is_level_tops_and_sheer_sides_never_over_it() {
        let (_, terrain) = bay_in_blocks(1.0);
        let grid = terrain.voxel.as_ref().unwrap();
        let meshes = terrain.meshes(4);
        let attribute = |mesh: &Mesh, id| match mesh.attribute(id) {
            Some(bevy::mesh::VertexAttributeValues::Float32x3(values)) => values.clone(),
            other => panic!("{other:?}"),
        };
        // The blocks in squares, each drawn apart, then the verges.
        let blocks: Vec<&Mesh> = meshes
            .iter()
            .filter(|mesh| mesh.plain == Some(Plain::Blocks))
            .map(|mesh| &mesh.mesh)
            .collect();
        let verges = meshes
            .iter()
            .filter(|mesh| mesh.plain == Some(Plain::Verges))
            .count();
        assert!(blocks.len() > 1 && verges > 0, "{} squares", blocks.len());
        let side = grid.tile * grid.chunk_tiles() as f32;
        let (mut tops, mut sides) = (0, 0);
        for mesh in &blocks {
            // Of a square's tiles, sides and all.
            let positions = attribute(mesh, Mesh::ATTRIBUTE_POSITION);
            let (low, high) =
                positions
                    .iter()
                    .fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(low, high), p| {
                        (
                            low.min(Vec2::new(p[0], p[2])),
                            high.max(Vec2::new(p[0], p[2])),
                        )
                    });
            assert!((high - low).max_element() <= side + 1e-3, "{low} to {high}");
            // Drawn in colours alone, four corners a quad.
            assert!(mesh.attribute(Mesh::ATTRIBUTE_UV_0).is_none());
            assert_eq!(mesh.count_vertices() * 3, mesh.indices().unwrap().len() * 2);
        }
        let positions: Vec<[f32; 3]> = blocks
            .iter()
            .flat_map(|mesh| attribute(mesh, Mesh::ATTRIBUTE_POSITION))
            .collect();
        let normals: Vec<[f32; 3]> = blocks
            .iter()
            .flat_map(|mesh| attribute(mesh, Mesh::ATTRIBUTE_NORMAL))
            .collect();
        for (p, n) in positions.iter().zip(&normals) {
            let (p, n) = (Vec3::from_array(*p), Vec3::from_array(*n));
            // At a whole number of the smallest blocks, up and across.
            for value in [p.x, p.y, p.z] {
                assert!((value - value.round()).abs() < 1e-3, "{p}");
            }
            if n == Vec3::Y {
                tops += 1;
                assert!(p.y <= terrain.height(Vec2::new(p.x, p.z)) + 1e-3, "{p}");
            } else {
                assert_eq!(n.y, 0.0, "{n}");
                assert!(n.x.abs() == 1.0 || n.z.abs() == 1.0, "{n}");
                sides += 1;
            }
        }
        assert!(tops > 0 && sides > 0, "{tops} tops, {sides} sides");
        // The smooth ground is left out under the blocks, but past them.
        let smooth: Vec<Vec3> = meshes
            .iter()
            .filter(|mesh| mesh.plain.is_none())
            .flat_map(|mesh| attribute(&mesh.mesh, Mesh::ATTRIBUTE_POSITION))
            .map(Vec3::from_array)
            .collect();
        assert!(!smooth.is_empty());
        let middle =
            grid.origin + Vec2::new(grid.across as f32, grid.down as f32) * grid.tile / 2.0;
        assert!(
            smooth
                .iter()
                .all(|p| Vec2::new(p.x, p.z).distance(middle) > 2.0 * grid.tile),
            "smooth ground under the blocks"
        );
    }

    #[test]
    fn the_grid_is_cut_in_spans_of_about_a_square_or_of_one_long_cell() {
        let (_, terrain) = bay();
        for axis in [&terrain.xs, &terrain.zs] {
            let spans = spans(axis);
            // Every cell in one span, in order.
            assert_eq!(spans.first().unwrap().start, 0);
            assert_eq!(spans.last().unwrap().end, axis.len() - 1);
            for pair in spans.windows(2) {
                assert_eq!(pair[0].end, pair[1].start);
            }
            for span in &spans[..spans.len() - 1] {
                let long = axis[span.end] - axis[span.start];
                // As long as a square, or longer by less than its last cell;
                // or of one cell longer than that, far off.
                let last = axis[span.end] - axis[span.end - 1];
                assert!(long >= CHUNK - 1e-3, "{long} m");
                assert!(long < CHUNK + last || span.len() == 1, "{long} m");
            }
        }
        let one = spans(&[0.0, 1.0]);
        assert_eq!((one.len(), one[0].clone()), (1, 0..1));
        assert!(spans(&[0.0]).is_empty());
    }

    #[test]
    fn the_smooth_ground_comes_in_squares_each_of_one_kind() {
        let (_, terrain) = bay();
        let meshes = terrain.meshes(4);
        assert!(meshes.iter().all(|mesh| mesh.plain.is_none()));
        let grass = meshes
            .iter()
            .filter(|mesh| mesh.ground == Ground::Grass && mesh.flowers.is_none())
            .count();
        assert!(grass > 4, "{grass} squares of grass");
        // None empty; those in the fine part of the grid no wider than a
        // square and a cell.
        let (fine_low, fine_high) = terrain.fine;
        for mesh in &meshes {
            assert!(mesh.mesh.count_vertices() > 0);
            let Some(bevy::mesh::VertexAttributeValues::Float32x3(positions)) =
                mesh.mesh.attribute(Mesh::ATTRIBUTE_POSITION)
            else {
                panic!("no positions");
            };
            let (low, high) =
                positions
                    .iter()
                    .fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(low, high), p| {
                        (
                            low.min(Vec2::new(p[0], p[2])),
                            high.max(Vec2::new(p[0], p[2])),
                        )
                    });
            if low.cmpge(fine_low).all() && high.cmple(fine_high).all() {
                assert!(
                    (high - low).max_element() <= CHUNK + FINE_SPACING + 1e-3,
                    "{low} to {high}"
                );
            }
        }
    }

    #[test]
    fn the_blocks_tops_merge_where_side_by_side_at_one_height_and_colour() {
        let green = [0.1, 0.5, 0.1, 1.0];
        let quads = |tops: Vec<Top>| {
            let mut builder = Builder::default();
            merge_tops(tops, &mut builder);
            builder.indices.len() / 6
        };
        let top = |block: f32, x: i32, z: i32, top: f32, color: [f32; 4]| Top {
            block,
            cell: IVec2::new(x, z),
            top,
            color,
        };
        let square = |height: &dyn Fn(i32, i32) -> f32, color: &dyn Fn(i32, i32) -> [f32; 4]| {
            (0..4)
                .flat_map(|z| (0..4).map(move |x| (x, z)))
                .map(|(x, z)| top(1.0, x, z, height(x, z), color(x, z)))
                .collect::<Vec<_>>()
        };
        // All alike: one quad over the four by four, its corners theirs.
        let mut builder = Builder::default();
        merge_tops(square(&|_, _| 2.0, &|_, _| green), &mut builder);
        assert_eq!(builder.indices.len(), 6);
        let (low, high) = builder.positions.iter().fold(
            (Vec3::INFINITY, Vec3::NEG_INFINITY),
            |(low, high), p| {
                (
                    low.min(Vec3::from_array(*p)),
                    high.max(Vec3::from_array(*p)),
                )
            },
        );
        assert_eq!(
            (low, high),
            (Vec3::new(0.0, 2.0, 0.0), Vec3::new(4.0, 2.0, 4.0))
        );
        // Two heights, a half each: two quads.
        assert_eq!(
            quads(square(&|x, _| if x < 2 { 1.0 } else { 2.0 }, &|_, _| green)),
            2
        );
        // A checkerboard of two colours: none merged.
        let red = [0.5, 0.1, 0.1, 1.0];
        let checkered = |x: i32, z: i32| if (x + z) % 2 == 0 { green } else { red };
        assert_eq!(quads(square(&|_, _| 2.0, &checkered)), 16);
        // Blocks of two sizes never merged together, even side by side.
        let mixed = vec![top(1.0, 0, 0, 2.0, green), top(2.0, 1, 0, 2.0, green)];
        assert_eq!(quads(mixed), 2);
    }

    #[test]
    fn as_voxels_the_verges_carry_the_road_on_flat_in_its_bands_with_no_steps() {
        let (track, terrain) = bay_in_blocks(1.0);
        let grid = terrain.voxel.as_ref().unwrap();
        assert!(!grid.verges.is_empty());
        let inner = track.half_width() + CURB_WIDTH;
        let mut bands = [0, 0];
        for verge in &grid.verges {
            bands[verge.band as usize] += 1;
            for corner in verge.corners {
                let at = Vec2::new(corner.x, corner.z);
                let nearest = track.nearest_at(at, corner.y);
                // Past the curbs and no further than the road's own ground.
                assert!(
                    (inner - 0.05..=FLAT + 0.05).contains(&nearest.distance),
                    "{corner} at {} m",
                    nearest.distance
                );
                // On the road's surface carried on, just under its curbs.
                let surface = track.surface_point_on(nearest.road, nearest.index, nearest.lateral);
                assert!((corner.y - surface.y).abs() < 0.6, "{corner} by {surface}");
            }
            // Along the road, each piece rises with it, never in a step.
            let [a, b, ..] = verge.corners;
            let slope = (b.y - a.y).abs() / Vec2::new(b.x - a.x, b.z - a.z).length();
            assert!(slope < 0.3, "{slope}");
        }
        // Both bands, as many of one as of the other, or nearly.
        let (fewer, more) = (bands[0].min(bands[1]), bands[0].max(bands[1]));
        assert!(fewer * 10 > more * 9, "{bands:?}");
        // Meshed, its top flat-lit as the blocks' tops, its edges dropping.
        let meshes = terrain.meshes(4);
        let normals: Vec<[f32; 3]> = meshes
            .iter()
            .filter(|mesh| mesh.plain == Some(Plain::Verges))
            .flat_map(|mesh| match mesh.mesh.attribute(Mesh::ATTRIBUTE_NORMAL) {
                Some(bevy::mesh::VertexAttributeValues::Float32x3(normals)) => normals.clone(),
                _ => panic!("no normals"),
            })
            .collect();
        let tops = normals.iter().filter(|n| **n == [0.0, 1.0, 0.0]).count();
        let edges = normals.iter().filter(|n| n[1] == 0.0).count();
        assert!(tops > 0 && edges > 0 && tops + edges == normals.len());
    }
}
