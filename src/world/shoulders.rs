//! What the ground between the asphalt and the walls of each road is made
//! of (see [`Track::set_shoulders`]): the concrete walkways of the tunnels,
//! the decks of the bridges, a city's paved streets, the planks and gravel of
//! a mine's excavation, and elsewhere the terrain drawn there: grass, sand or bare earth, or, on
//! grass, the earth worn bare or the leaves fallen on it (see
//! [`super::scenery::FlowerArea::Shoulders`]).

use bevy::prelude::*;

use super::afloat::is_afloat;
use super::cavern::stone_at;
use super::scenery::{BridgeStyle, FlowerKind, Paving, Scenery, Soil, Stone};
use super::terrain::{Ground, Terrain};
use crate::track::{CURB_WIDTH, Dust, Surface, Track};

/// How far past the curbs the shoulder is looked at (m): a little way into
/// it, where a bike that runs wide goes, and further out. The most common
/// of the three wins; if they all differ, the nearest.
const LOOKS: [f32; 3] = [0.6, 1.6, 2.6];
/// The shoulder is looked at no closer to the walls than this (m).
const WALL_MARGIN: f32 = 0.2;

/// What the shoulders of every road of a circuit are, at each point of its
/// centre line, to the left and to the right: the lap first, then the
/// roads off it (see [`Track::set_shoulders`]).
pub fn track_shoulders(
    track: &Track,
    terrain: &Terrain,
    scenery: &Scenery,
) -> Vec<Vec<[Surface; 2]>> {
    (0..=track.side_roads().len())
        .map(|road| road_shoulders(track, road, terrain, scenery))
        .collect()
}

/// Like [`track_shoulders`], for road number `road`.
fn road_shoulders(
    track: &Track,
    road: usize,
    terrain: &Terrain,
    scenery: &Scenery,
) -> Vec<[Surface; 2]> {
    let line = track.road(road);
    let lap = track.lap_length();
    let halls = scenery.excavation().unwrap_or(&[]);
    (0..line.sample_count())
        .map(|index| {
            let along = line.lap_along_at(index);
            let in_span = |span: &super::scenery::Span| span.contains(along, lap);
            // The lap's tunnels have concrete walkways beside the road and its
            // bridges a deck of concrete or planks out to the walls. A mine's
            // tunnels are its excavation, which the branches through it share.
            let tunnel = scenery.tunnels.iter().any(in_span);
            let excavation = tunnel && scenery.excavation().is_some();
            let on = |wanted: BridgeStyle| {
                scenery
                    .bridges
                    .iter()
                    .any(|bridge| bridge.style == wanted && in_span(&bridge.span))
            };
            // Over the water there is nothing else, from wall to wall.
            if is_afloat(track, scenery, road, index) {
                return [Surface::Water; 2];
            }
            // A way off a skyway, or off the water, where it is apart from
            // it, is a skyway too.
            let skyway = road > 0
                && line.apart_at(index) > 0.0
                && (on(BridgeStyle::Skyway) || on(BridgeStyle::Water));
            // Flagstones are laid from wall to wall, over whatever ground.
            let paved = skyway
                || scenery.paving == Paving::Flagstones
                || road == 0
                    && ((tunnel && !excavation)
                        || scenery.bridges.iter().any(|bridge| in_span(&bridge.span))
                        || scenery.paved.iter().any(in_span));
            if paved {
                return [Surface::Paved; 2];
            }
            // Beaten earth too: past where the road is said to end it looks no
            // different, and it is as firm.
            if let Paving::Dirt(dust) = scenery.paving {
                return [Surface::Trail(dust); 2];
            }
            [1.0, -1.0].map(|side| {
                let from = line.half_width_at(index) + CURB_WIDTH;
                let to = line.wall_at(index) - WALL_MARGIN;
                let seen = LOOKS.map(|look| {
                    let point = line.offset_point(index, side * (from + look).min(to));
                    if excavation {
                        stone_surface(stone_at(halls, lap, point, along))
                    } else {
                        match terrain.flowers_drawn(point) {
                            Some(
                                FlowerKind::BareEarth
                                | FlowerKind::FallenLeaves
                                | FlowerKind::WoodFloor,
                            ) => Surface::Dirt(Dust::Earth),
                            _ => terrain_surface(terrain.ground_drawn(point), terrain.soil()),
                        }
                    }
                });
                if seen[1] == seen[2] { seen[1] } else { seen[0] }
            })
        })
        .collect()
}

/// The surface of the terrain drawn as `ground` where its steep faces are of
/// `soil` (see [`super::terrain::spawn_terrain`]).
fn terrain_surface(ground: Ground, soil: Soil) -> Surface {
    match (soil, ground) {
        // Indoors, the floor: as firm as the road.
        (Soil::Floor, _) => Surface::Paved,
        // And in a city, its pavements.
        (Soil::City, _) => Surface::Paved,
        // In a desert canyon the flat ground is dry, red-brown earth, and
        // by the river damp sand.
        (Soil::Mine, Ground::Grass | Ground::Rock) => Surface::Dirt(Dust::Desert),
        // On the Moon all unpaved ground (classified as Sand or Rock) is grey
        // lunar regolith dust; the Earth portal sector has Ground::Grass.
        (Soil::Lunar, Ground::Sand | Ground::Rock) => Surface::Dirt(Dust::Slate),
        // On a glacier, all of it is snow.
        (Soil::Ice, _) => Surface::Dirt(Dust::Snow),
        // In a volcano, ash and cinders.
        (Soil::Basalt, _) => Surface::Dirt(Dust::Slate),
        (Soil::Arena, _) => Surface::Dirt(Dust::Earth),
        (_, Ground::Sand) => Surface::Dirt(Dust::Sand),
        (_, Ground::Grass) => Surface::Grass,
        (
            Soil::Rock | Soil::Granite | Soil::Karst | Soil::Isles | Soil::Seabed | Soil::Dunes,
            Ground::Rock,
        ) => Surface::Dirt(Dust::Sand),
        (Soil::Checkered, Ground::Rock) => Surface::Dirt(Dust::Earth),
        // On the tallest mountains, and at the top of a pass.
        (_, Ground::Snow) => Surface::Dirt(Dust::Snow),
    }
}

/// The floor beside the roads of a mine's excavation, or great halls', of each
/// stone (see [`super::cavern`]): planks in the galleries, gravel and earth
/// in the halls, flagstones in great halls and grey grit in natural caves.
fn stone_surface(stone: Stone) -> Surface {
    match stone {
        Stone::Timbered => Surface::Paved,
        Stone::Sandstone => Surface::Dirt(Dust::Desert),
        Stone::Slate => Surface::Dirt(Dust::Slate),
        Stone::Clay => Surface::Dirt(Dust::Earth),
        Stone::Masonry => Surface::Paved,
        Stone::Cave | Stone::Basalt => Surface::Dirt(Dust::Slate),
        Stone::Ice => Surface::Dirt(Dust::Snow),
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod tests {
    use super::*;

    /// The shoulders of a circuit, by its name, with its track and scenery.
    pub fn shoulders_of(
        circuits: &'static crate::circuits::Circuits,
        name: &str,
    ) -> (Track, &'static Scenery, Vec<Vec<[Surface; 2]>>) {
        let circuit = circuits
            .iter()
            .find(|circuit| circuit.name == name)
            .expect("the circuit exists");
        let track = Track::new(&circuit.layout);
        let terrain = Terrain::new(&track, &circuit.scenery);
        let shoulders = track_shoulders(&track, &terrain, &circuit.scenery);
        (track, &circuit.scenery, shoulders)
    }

    /// The scenery of a street in the green.
    fn street() -> Scenery {
        const TEXT: &str = "(coast: Inland(rivers: []), hills: 5.0,
              greens: Countryside, grass_shade: 0.5,
              curbs: [(1.0, 0.0, 0.0), (1.0, 1.0, 1.0)],
              houses: (max: 0, paints: [], style: Cottage),
              soil: Rock, sky: Mediterranean, water: Sea)";
        crate::circuits::data::parse::<Scenery>("street.ron", TEXT).expect("it is a scenery")
    }

    #[test]
    fn a_street_of_flagstones_is_paved_from_wall_to_wall() {
        let track = Track::new(&crate::testing::demo_circuit().layout);
        let grassy = |scenery: &Scenery| {
            let shoulders = track_shoulders(&track, &Terrain::new(&track, scenery), scenery);
            (shoulders.iter().flatten().flatten())
                .filter(|surface| surface.is_rough())
                .count()
        };
        let mut scenery = street();
        assert!(grassy(&scenery) > 0);
        scenery.paving = Paving::Flagstones;
        assert_eq!(grassy(&scenery), 0);
        scenery.paving = Paving::Dirt(Dust::Earth);
        assert_eq!(grassy(&scenery), 0);
    }

    /// Where the road goes on to the walls, looking the same all the way, it
    /// is as firm all the way: no strip of it slows a bike down unseen.
    pub fn a_road_laid_to_its_walls_never_slows_a_bike_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        for circuit in circuits.iter() {
            let (_, scenery, shoulders) = shoulders_of(circuits, circuit.name);
            let sides = || shoulders.iter().flatten().flatten();
            let rough = sides().filter(|surface| surface.is_rough()).count();
            println!(
                "{}: {:?}, {} % of its sides slow a bike",
                circuit.name,
                scenery.paving,
                100 * rough / sides().count()
            );
            if matches!(scenery.paving, Paving::Dirt(_) | Paving::Flagstones) {
                assert_eq!(rough, 0, "{}", circuit.name);
            }
        }
    }

    #[test]
    fn a_road_laid_to_its_walls_never_slows_a_bike() {
        a_road_laid_to_its_walls_never_slows_a_bike_on(&crate::testing::DEMO);
    }

    #[test]
    fn a_paved_street_is_paved_to_its_walls_and_nowhere_else() {
        use super::super::scenery::span;
        let mut scenery = street();
        let track = Track::new(&crate::testing::demo_circuit().layout);
        let shoulders =
            |scenery: &Scenery| track_shoulders(&track, &Terrain::new(&track, scenery), scenery);
        let before = shoulders(&scenery);
        // A stretch of it that is grass on both sides.
        let green = (0..track.sample_count() - 12)
            .find(|&k| (k..k + 12).all(|k| before[0][k] == [Surface::Grass; 2]))
            .expect("some grass");
        let step = track.step_length();
        let street = span((green as f32 + 1.5) * step, (green as f32 + 9.5) * step);
        scenery.paved = Box::leak(Box::new([street]));
        let after = shoulders(&scenery);
        for (k, sides) in after[0].iter().enumerate().skip(green).take(12) {
            let paved = (green + 2..=green + 9).contains(&k);
            let wanted = if paved {
                Surface::Paved
            } else {
                Surface::Grass
            };
            assert_eq!(*sides, [wanted; 2], "{}", k - green);
        }
        // What is drawn of it: a strip on either side, from the asphalt's edge
        // to the wall, over the ground.
        let strips = super::super::structures::pavement(&track, &[green + 2, green + 3]);
        let count = |mesh: &Mesh| mesh.count_vertices();
        assert_eq!(count(&strips.build()), 8);
    }

    /// The surfaces beside the lap over a span, both sides.
    fn along_span(
        track: &Track,
        shoulders: &[Vec<[Surface; 2]>],
        span: super::super::scenery::Span,
    ) -> Vec<Surface> {
        let lap = track.lap_length();
        (0..track.sample_count())
            .filter(|&index| span.contains(track.lap_along_at(index), lap))
            .flat_map(|index| shoulders[0][index])
            .collect()
    }

    pub fn every_road_of_every_circuit_has_its_shoulders_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        for circuit in circuits.iter() {
            let (track, _, shoulders) = shoulders_of(circuits, circuit.name);
            assert_eq!(
                shoulders.len(),
                1 + track.side_roads().len(),
                "{}",
                circuit.name
            );
            for (road, sides) in shoulders.iter().enumerate() {
                assert_eq!(sides.len(), track.road(road).sample_count());
            }
        }
    }

    #[test]
    fn every_road_of_every_circuit_has_its_shoulders() {
        every_road_of_every_circuit_has_its_shoulders_on(&crate::testing::DEMO);
    }

    pub fn tunnels_and_bridges_are_paved_beside_the_road_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        for circuit in circuits.iter() {
            let (track, scenery, shoulders) = shoulders_of(circuits, circuit.name);
            let decks = scenery
                .bridges
                .iter()
                .filter(|bridge| bridge.style != BridgeStyle::Water);
            let spans = decks.map(|bridge| bridge.span).chain(
                scenery
                    .tunnels
                    .iter()
                    .copied()
                    .filter(|_| scenery.excavation().is_none()),
            );
            for span in spans {
                let surfaces = along_span(&track, &shoulders, span);
                assert!(!surfaces.is_empty());
                assert!(
                    surfaces.iter().all(|&surface| surface == Surface::Paved),
                    "{}: {surfaces:?}",
                    circuit.name
                );
            }
        }
    }

    #[test]
    fn tunnels_and_bridges_are_paved_beside_the_road() {
        tunnels_and_bridges_are_paved_beside_the_road_on(&crate::testing::DEMO);
    }

    pub fn the_bay_is_mostly_grass_and_a_mine_has_none_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        let (_, _, bay) = shoulders_of(circuits, circuits[0].name);
        let grass = bay[0]
            .iter()
            .flatten()
            .filter(|&&surface| surface == Surface::Grass)
            .count();
        assert!(grass > bay[0].len(), "{grass} of {}", 2 * bay[0].len());

        let with_a_mine = circuits
            .iter()
            .find(|circuit| circuit.scenery.soil == Soil::Mine)
            .expect("there is a mine");
        let (track, scenery, shoulders) = shoulders_of(circuits, with_a_mine.name);
        let all: Vec<Surface> = shoulders.iter().flatten().flatten().copied().collect();
        assert!(!all.contains(&Surface::Grass), "no grass in the desert");
        assert!(all.contains(&Surface::Dirt(Dust::Desert)));
        // Its excavation: planks in the galleries, gravel in the halls.
        let excavation = along_span(&track, &shoulders, scenery.tunnels[0]);
        assert!(excavation.contains(&Surface::Paved));
        assert!(
            excavation
                .iter()
                .any(|surface| matches!(surface, Surface::Dirt(_)))
        );
    }

    pub fn shoulders_in_patches_are_grass_and_bare_earth_on(
        circuits: &'static crate::circuits::Circuits,
        name: &str,
    ) {
        let (_, _, shoulders) = shoulders_of(circuits, name);
        let lap = &shoulders[0];
        let count = |wanted: Surface| lap.iter().flatten().filter(|&&s| s == wanted).count();
        let (grass, earth) = (count(Surface::Grass), count(Surface::Dirt(Dust::Earth)));
        let all = 2 * lap.len();
        // Neither all grass nor all earth: each a good share of the lap.
        assert!(
            grass > all / 5 && earth > all / 5,
            "{grass} grass, {earth} earth of {all}"
        );
        // In patches, not in specks: each side changes from one to the
        // other only now and then.
        for side in 0..2 {
            let changes = lap.windows(2).filter(|w| w[0][side] != w[1][side]).count();
            assert!(
                changes < lap.len() / 10,
                "{changes} changes of {}",
                lap.len()
            );
        }
    }

    #[test]
    fn rock_and_sand_beside_the_road_are_dirt() {
        assert_eq!(
            terrain_surface(Ground::Sand, Soil::Rock),
            Surface::Dirt(Dust::Sand)
        );
        assert_eq!(
            terrain_surface(Ground::Rock, Soil::Checkered),
            Surface::Dirt(Dust::Earth)
        );
        assert_eq!(
            terrain_surface(Ground::Grass, Soil::Checkered),
            Surface::Grass
        );
        assert_eq!(
            terrain_surface(Ground::Grass, Soil::Mine),
            Surface::Dirt(Dust::Desert)
        );
    }
}
