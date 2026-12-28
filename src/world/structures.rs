//! The works along the road: tunnels cut through the rock, bridges over the
//! water (with red arches, or of wood) and billboards.

use bevy::mesh::VertexAttributeValues;
use bevy::prelude::*;

use super::Assets3d;
use super::cavern::cavern_pieces;
use super::lamps::Lamp;
use super::lettering::sign_image;
use super::quads::MeshBuilder;
use super::road::rampart;
use super::scenery::{
    Billboard, BrakeMarker, BridgeStyle, ChevronDirection, ChevronSign, FlowerKind, Paving,
    Scenery, Soil, Span, Water,
};
use super::terrain::{CLIFF_NORMAL_Y, GRASS_TILE, Ground, GroundMesh, Terrain};
use super::textures::WorldTextures;
use crate::geometry::{fbm, random01, smoothstep};
use crate::track::{Nearest, SURFACE_Y, Track, WALL_DISTANCE};

/// Alto de las paredes del túnel hasta el techo (m), y lo que se abomba la
/// roca de encima.
pub const TUNNEL_HEIGHT: f32 = 6.5;
const TUNNEL_ROCK: f32 = 15.0;
/// Hasta dónde llega la roca del túnel a cada lado de la línea central (m).
pub const TUNNEL_SHELL: f32 = WALL_DISTANCE + 12.0;
/// Points of the centre line at least this many apart along the lap are on
/// different stretches of the track: one can pass over a tunnel of the
/// other.
const OTHER_STRETCH: usize = 60;
/// Where another stretch passes over a tunnel, the rock carries it: just
/// below its asphalt as far as this from its centre line (m), and down to
/// the rest of the rock over this much further.
pub(super) const DECK_FLAT: f32 = WALL_DISTANCE + 1.5;
pub(super) const DECK_SLOPE: f32 = 12.0;
pub(super) const DECK_DROP: f32 = 0.3;
/// The wisps that lie the way the road goes on a sea of clouds, where water
/// glints: from the blue of their shade to white.
const WISP: Color = Color::linear_rgb(1.5, 1.7, 2.1);
/// Franja de tablero de ajedrez al pie de las paredes del túnel (m).
const TUNNEL_CHECKER: f32 = 0.7;
/// Una luz del techo y una costilla cada tantos puntos del trazado.
const TUNNEL_LIGHT_EVERY: usize = 3;
/// The light of the lamps on what is round them: how far it spreads across
/// the road either side of a lamp of the ceiling (m), and up and down the
/// wall from one on the wall (m); its colour, and how bright each pair of
/// lamps of the ceiling is (lm, see [`super::lamps`]).
const POOL_ACROSS: f32 = 3.2;
const POOL_ON_WALL: f32 = 2.6;
const LAMP_COLOR: Color = Color::srgb(1.0, 0.82, 0.58);
const LAMP_LUMENS: f32 = 900_000.0;
/// How high over the road the light of a pair of lamps of the ceiling
/// shines from (m): well under the ceiling, which would otherwise burn
/// white round it.
const LAMP_HEIGHT: f32 = TUNNEL_HEIGHT - 1.8;
/// How bright the lamps' light on the road and walls is drawn.
const POOL_COLOR: Color = Color::srgb(0.42, 0.3, 0.16);
/// A mine's oil lanterns: orange, and dimmer (lm); their light on the rock
/// is already in its colours (see [`super::cavern`]).
const LANTERN_COLOR: Color = Color::srgb(1.0, 0.62, 0.28);
const LANTERN_LUMENS: f32 = 500_000.0;
const TUNNEL_RIB_EVERY: usize = 4;
/// Alto de los arcos del puente sobre el tablero (m), su grosor y la
/// separación entre tirantes (en puntos del trazado).
const ARCH_RISE: f32 = 15.0;
const ARCH_THICKNESS: f32 = 0.9;
const HANGER_EVERY: usize = 2;
const BRIDGE_RED: Color = Color::srgb(0.72, 0.1, 0.07);
/// Steel truss bridges: how high the trusses stand over the deck (m), every
/// how many points of the lap a panel point is, and a pier, and the colour
/// of the steel, a weathered blue grey.
const TRUSS_HEIGHT: f32 = 7.5;
const TRUSS_PANEL: usize = 3;
const TRUSS_PIER_EVERY: usize = 24;
const TRUSS_STEEL: Color = Color::srgb(0.36, 0.48, 0.55);
/// Grosor del tablero del puente (m).
const DECK_DEPTH: f32 = 1.6;
/// What each repetition of the concrete texture covers on the deck (m).
const DECK_TILE: f32 = 4.0;
/// Wooden bridges: what each repetition of the planks covers (m), how far
/// above the asphalt they lie (over its paint), how tall the fence is (m)
/// and the colours of the wood.
const PLANK_TILE: f32 = 4.0;
const PLANK_LIFT: f32 = 0.02;
const POST_WOOD: Color = Color::srgb(0.34, 0.2, 0.09);
const RAIL_WOOD: Color = Color::srgb(0.52, 0.33, 0.15);
/// An old bridge's wood, weathered grey.
const OLD_POST_WOOD: Color = Color::srgb(0.3, 0.27, 0.23);
const OLD_RAIL_WOOD: Color = Color::srgb(0.42, 0.39, 0.34);

/// The meshes of the tunnels and the bridges, with their materials, and
/// the lamps of the tunnels: worked out away from the main thread, with the
/// rest of the circuit (see [`super::prepare`]).
pub fn structure_pieces(
    track: &Track,
    terrain: &Terrain,
    scenery: &Scenery,
    textures: &WorldTextures,
) -> (Vec<(Mesh, StandardMaterial)>, Vec<Lamp>, Vec<GroundMesh>) {
    let mut pieces = Vec::new();
    let mut lamps = Vec::new();
    let mut ground = Vec::new();
    let lap = track.lap_length();
    lamps.extend(super::lava::lights(track, terrain, scenery));
    for (number, tunnel) in scenery.tunnels.iter().enumerate() {
        // Indoors, a tunnel is only a stretch under something else (a table,
        // another stretch of the road), which draws itself.
        if scenery.soil == Soil::Floor {
            continue;
        }
        // A mine's tunnels are its excavation, and great halls' theirs.
        if let Some(halls) = scenery.excavation() {
            let (cavern, lanterns) =
                cavern_pieces(track, terrain, *tunnel, halls, scenery.soil, textures);
            pieces.extend(cavern);
            lamps.extend(lanterns.into_iter().map(|at| Lamp {
                at,
                color: LANTERN_COLOR,
                lumens: LANTERN_LUMENS,
            }));
            continue;
        }
        let indices = indices(track, *tunnel, lap);
        let roof = terrain.roof_over(number);
        let mut parts = tunnel_meshes(track, terrain, roof, scenery.soil, &indices);
        ground.extend(roof.map(|roof| mouths(track, roof, &indices)));
        // Under a road of plates, a race track's tunnel: dark panels, its
        // lamps and their light in the circuit's first curb colour, and a
        // ring of that light round it every few metres.
        let raceway = (scenery.paving == Paving::Plates).then_some(scenery.curbs[0]);
        if let Some(light) = raceway {
            for lamp in &mut parts.lamps {
                lamp.color = light.mix(&Color::WHITE, 0.35);
            }
            pieces.push((
                tunnel_rings(track, &indices),
                StandardMaterial {
                    base_color: light,
                    emissive: light.to_linear() * RING_GLOW,
                    ..default()
                },
            ));
        }
        // Drawn as voxels, the rock over the tunnel is painted as the
        // ground's blocks are, and nothing is textured (see `voxel_tunnel`).
        let voxel = scenery.look.voxel_size();
        if let Some(size) = voxel {
            voxel_tunnel(&mut parts, size);
        }
        lamps.append(&mut parts.lamps);
        // The top in flower, drawn as the ground round it is.
        ground.extend(parts.meadows.drain(..).map(|(kind, meadow)| GroundMesh {
            ground: Ground::Grass,
            flowers: Some(kind),
            mesh: meadow,
            layers: None,
            plain: None,
        }));
        let rock = match scenery.soil {
            Soil::Rock | Soil::Mine | Soil::Dunes | Soil::Floor | Soil::Arena => StandardMaterial {
                base_color: Color::srgb(0.85, 0.75, 0.6),
                base_color_texture: Some(textures.rock.clone()),
                perceptual_roughness: 0.9,
                ..default()
            },
            Soil::Granite | Soil::Karst | Soil::Isles | Soil::Seabed | Soil::City => {
                StandardMaterial {
                    base_color: Color::srgb(0.78, 0.78, 0.8),
                    base_color_texture: Some(textures.granite.clone()),
                    perceptual_roughness: 0.9,
                    ..default()
                }
            }
            Soil::Ice => StandardMaterial {
                base_color: Color::srgb(0.78, 0.88, 0.97),
                base_color_texture: Some(textures.granite.clone()),
                perceptual_roughness: 0.6,
                ..default()
            },
            Soil::Basalt => StandardMaterial {
                base_color: Color::srgb(0.36, 0.34, 0.35),
                base_color_texture: Some(textures.granite.clone()),
                perceptual_roughness: 0.85,
                ..default()
            },
            Soil::Lunar => StandardMaterial {
                base_color: Color::srgb(0.58, 0.62, 0.70),
                base_color_texture: Some(textures.rock.clone()),
                perceptual_roughness: 0.88,
                ..default()
            },
            Soil::Checkered => StandardMaterial {
                base_color_texture: Some(textures.soil.clone()),
                perceptual_roughness: 0.9,
                ..default()
            },
        };
        // Warm and lit by the lamps, as in the arcade racers of the 90s;
        // through checkerboard
        // earth, a cave of it; in a lunar station, pressurized metallic hull
        // panels lit by cool cyan-white strips.
        let lining = match scenery.soil {
            _ if raceway.is_some() => StandardMaterial {
                base_color: Color::srgb(0.2, 0.22, 0.27),
                base_color_texture: Some(textures.panels.clone()),
                emissive: LinearRgba::rgb(0.01, 0.015, 0.03),
                perceptual_roughness: 0.45,
                metallic: 0.3,
                ..default()
            },
            Soil::Rock
            | Soil::Mine
            | Soil::Dunes
            | Soil::Granite
            | Soil::Karst
            | Soil::Isles
            | Soil::Seabed
            | Soil::City
            | Soil::Ice
            | Soil::Basalt
            | Soil::Floor
            | Soil::Arena => StandardMaterial {
                base_color: Color::srgb(0.95, 0.78, 0.52),
                base_color_texture: Some(textures.panels.clone()),
                emissive: LinearRgba::rgb(0.12, 0.08, 0.035),
                perceptual_roughness: 0.85,
                ..default()
            },
            Soil::Lunar => StandardMaterial {
                base_color: Color::srgb(0.72, 0.82, 0.96),
                base_color_texture: Some(textures.panels.clone()),
                emissive: LinearRgba::rgb(0.06, 0.12, 0.22),
                perceptual_roughness: 0.55,
                metallic: 0.35,
                ..default()
            },
            Soil::Checkered => StandardMaterial {
                base_color_texture: Some(textures.soil.clone()),
                emissive: LinearRgba::rgb(0.1, 0.06, 0.02),
                perceptual_roughness: 0.9,
                ..default()
            },
        };
        let concrete = StandardMaterial {
            base_color: if raceway.is_some() {
                Color::srgb(0.24, 0.26, 0.3)
            } else if scenery.soil == Soil::Lunar {
                Color::srgb(0.66, 0.70, 0.78)
            } else {
                Color::srgb(0.75, 0.73, 0.7)
            },
            base_color_texture: Some(textures.plaster.clone()),
            perceptual_roughness: 0.9,
            ..default()
        };
        let lights = if let Some(light) = raceway {
            StandardMaterial {
                base_color: light,
                emissive: light.to_linear() * RING_GLOW,
                ..default()
            }
        } else if scenery.soil == Soil::Lunar {
            StandardMaterial {
                base_color: Color::srgb(0.78, 0.94, 1.0),
                emissive: LinearRgba::rgb(3.2, 5.4, 7.5),
                ..default()
            }
        } else {
            StandardMaterial {
                base_color: Color::srgb(1.0, 0.9, 0.6),
                emissive: LinearRgba::rgb(6.0, 4.6, 2.2),
                ..default()
            }
        };
        let checker = StandardMaterial {
            base_color_texture: Some(textures.checker.clone()),
            perceptual_roughness: 0.7,
            ..default()
        };
        let grass = StandardMaterial {
            base_color_texture: Some(textures.grass.clone()),
            perceptual_roughness: 0.9,
            reflectance: 0.18,
            ..default()
        };
        // The lamps' light, added over what it falls on.
        let pools = StandardMaterial {
            base_color: if let Some(light) = raceway {
                let light = light.to_srgba();
                Color::srgb(0.4 * light.red, 0.4 * light.green, 0.4 * light.blue)
            } else if scenery.soil == Soil::Lunar {
                Color::srgb(0.18, 0.32, 0.46)
            } else {
                POOL_COLOR
            },
            base_color_texture: Some(textures.light_pool.clone()),
            alpha_mode: AlphaMode::Add,
            unlit: true,
            fog_enabled: false,
            ..default()
        };
        // Through granite, the frame is cut from it, as a gate in a mountain.
        let frame = match scenery.soil {
            Soil::Granite | Soil::Karst | Soil::Isles | Soil::Seabed | Soil::Ice | Soil::Basalt => {
                rock.clone()
            }
            _ => concrete.clone(),
        };
        let (rock, grass, lining, frame, concrete) = match voxel {
            Some(_) => voxel_tunnel_materials(lining, frame, concrete),
            None => (rock, grass, lining, frame, concrete),
        };
        for (mesh, material) in [
            (parts.rock, rock),
            (parts.grass, grass),
            (parts.lining, lining),
            (parts.portals, frame),
            (parts.sidewalks, concrete),
            (parts.lights, lights),
            (parts.checker, checker),
            (parts.pools, pools),
        ] {
            // Through checkerboard earth, no grass grows on the top.
            if mesh.count_vertices() == 0 {
                continue;
            }
            pieces.push((mesh, material));
        }
    }
    for street in scenery.paved {
        pieces.push((
            pavement(track, &indices(track, *street, lap)).build(),
            StandardMaterial {
                base_color: Color::srgb(0.62, 0.61, 0.59),
                base_color_texture: Some(textures.plaster.clone()),
                perceptual_roughness: 0.92,
                ..default()
            },
        ));
    }
    if !scenery.dams.is_empty() {
        pieces.extend(super::dam::dam_pieces(track, terrain, scenery, textures));
    }
    for bridge in scenery.bridges {
        // A dam's crest is the dam (see `dam`), and a toy track's deck and
        // supports are a theme's (`Theme::pieces`).
        if matches!(
            bridge.style,
            BridgeStyle::Dam
                | BridgeStyle::SlotTrack
                | BridgeStyle::OrangeTrack
                | BridgeStyle::Slide
                | BridgeStyle::Tube
        ) {
            continue;
        }
        let indices = indices(track, bridge.span, lap);
        if bridge.style == BridgeStyle::Water {
            let light = scenery.curbs[0];
            let afloat = super::afloat::afloat(track, 0, &indices, light);
            lamps.extend(afloat.lamps);
            pieces.push((
                afloat.bodies,
                StandardMaterial {
                    perceptual_roughness: 0.5,
                    ..default()
                },
            ));
            pieces.push((
                afloat.lights,
                StandardMaterial {
                    base_color: light,
                    emissive: light.to_linear() * RING_GLOW,
                    ..default()
                },
            ));
            pieces.push((
                afloat.glints,
                StandardMaterial {
                    // (On a sea of clouds, wisps of them.)
                    base_color: match scenery.water {
                        Water::Clouds => WISP,
                        _ => light.mix(&Color::WHITE, 0.35),
                    },
                    unlit: true,
                    ..default()
                },
            ));
            continue;
        }
        if bridge.style == BridgeStyle::Aloft {
            continue;
        }
        if bridge.style == BridgeStyle::Rampart {
            for (mesh, texture) in [
                (rampart::deck(track, &indices), &textures.slabs),
                (
                    rampart::masonry(track, terrain, &indices),
                    &textures.masonry,
                ),
            ] {
                pieces.push((
                    mesh,
                    StandardMaterial {
                        base_color_texture: Some(texture.clone()),
                        perceptual_roughness: 0.92,
                        reflectance: 0.25,
                        ..default()
                    },
                ));
            }
            continue;
        }
        if bridge.style.wooden() {
            let old = bridge.style == BridgeStyle::OldWooden;
            let decked = decked(track, &indices);
            let (planks, logs) = wooden_bridge_meshes(track, terrain, &decked, bridge.fence, old);
            pieces.push((
                planks,
                StandardMaterial {
                    base_color_texture: Some(textures.planks.clone()),
                    perceptual_roughness: if old { 0.95 } else { 0.85 },
                    ..default()
                },
            ));
            pieces.push((
                logs,
                StandardMaterial {
                    perceptual_roughness: 0.9,
                    ..default()
                },
            ));
            continue;
        }
        if bridge.style == BridgeStyle::Skyway {
            let light = scenery.curbs[0];
            let (strips, hung) = skyway_lamps(track, &indices, light);
            lamps.extend(hung);
            pieces.push((
                strips,
                StandardMaterial {
                    base_color: light,
                    emissive: light.to_linear() * RING_GLOW,
                    ..default()
                },
            ));
        }
        let (deck, steel) = match bridge.style {
            BridgeStyle::Truss => truss_bridge_meshes(track, terrain, &indices),
            BridgeStyle::Skyway => skyway_meshes(track, terrain, &indices),
            BridgeStyle::Basalt => basalt_meshes(track, terrain, &indices),
            BridgeStyle::Staging => (
                concrete_deck(track, terrain, &indices, &[]).build(),
                MeshBuilder::default().build(),
            ),
            BridgeStyle::Deck => (
                concrete_deck(track, terrain, &indices, &[]).build(),
                MeshBuilder::default().build(),
            ),
            BridgeStyle::Viaduct => viaduct_meshes(track, terrain, &indices),
            _ => bridge_meshes(track, terrain, &indices),
        };
        pieces.push((
            deck,
            StandardMaterial {
                base_color: match bridge.style {
                    BridgeStyle::Skyway | BridgeStyle::Staging => SKYWAY_DECK,
                    BridgeStyle::Basalt => BASALT,
                    _ => Color::srgb(0.7, 0.7, 0.68),
                },
                base_color_texture: Some(match bridge.style {
                    BridgeStyle::Basalt => textures.granite.clone(),
                    _ => textures.plaster.clone(),
                }),
                perceptual_roughness: 0.9,
                ..default()
            },
        ));
        if steel.count_vertices() > 0 {
            pieces.push((
                steel,
                StandardMaterial {
                    perceptual_roughness: 0.45,
                    metallic: 0.2,
                    ..default()
                },
            ));
        }
    }
    // The ways off the lap where it is a skyway, or over the water: skyways
    // too from where their walls part from its own, with masts and lamps once
    // they are well apart from it. On the water, before that, they are as the
    // lap: buoys along them.
    let skyway = |along: f32| {
        scenery.bridges.iter().any(|bridge| {
            matches!(bridge.style, BridgeStyle::Skyway | BridgeStyle::Water)
                && bridge.span.contains(along, lap)
        })
    };
    for fork in track.forks() {
        let road = track.road(fork.road);
        let runs = |on: &dyn Fn(usize) -> bool| {
            let mut runs: Vec<Vec<usize>> = Vec::new();
            for i in 0..road.sample_count() {
                match runs.last_mut() {
                    Some(run) if on(i) && run.last() == Some(&(i - 1)) => run.push(i),
                    _ if on(i) => runs.push(vec![i]),
                    _ => {}
                }
            }
            runs.into_iter().filter(|run| run.len() > 2)
        };
        let light = scenery.curbs[0];
        let lit = || StandardMaterial {
            base_color: light,
            emissive: light.to_linear() * RING_GLOW,
            ..default()
        };
        // (To the very point where its deck begins.)
        let is_afloat = |i: usize| super::afloat::is_afloat(track, scenery, fork.road, i);
        let last = road.sample_count() - 1;
        for run in runs(&|i| {
            is_afloat(i) || is_afloat(i.saturating_sub(1)) || is_afloat((i + 1).min(last))
        }) {
            let afloat = super::afloat::afloat(track, fork.road, &run, light);
            pieces.push((
                afloat.bodies,
                StandardMaterial {
                    perceptual_roughness: 0.5,
                    ..default()
                },
            ));
            pieces.push((afloat.lights, lit()));
        }
        for run in runs(&|i| road.apart_at(i) > 0.0 && skyway(road.lap_along_at(i))) {
            let mut deck = fork_deck(track, fork.road, &run);
            let clear: Vec<usize> =
                (run.into_iter().filter(|&i| road.apart_at(i) >= 1.0)).collect();
            if clear.len() > 2 {
                let (strips, hung) = skyway_lamps(road, &clear, light);
                lamps.extend(hung);
                pieces.push((strips, lit()));
                skyway_masts(&mut deck, track, road, terrain, &clear);
            }
            pieces.push((
                deck.build(),
                StandardMaterial {
                    base_color: SKYWAY_DECK,
                    base_color_texture: Some(textures.plaster.clone()),
                    perceptual_roughness: 0.9,
                    ..default()
                },
            ));
        }
    }
    // What the circuit's themes build (see `super::themes`).
    for (_, theme) in scenery.themes.iter() {
        pieces.extend(theme.pieces(track, scenery, textures));
    }
    (pieces, lamps, ground)
}

/// The signs along the road: billboards, curve chevrons and brake markers.
pub fn spawn_signs(
    world: &mut ChildSpawnerCommands,
    track: &Track,
    terrain: &Terrain,
    scenery: &Scenery,
    assets: &mut Assets3d,
) {
    for billboard in scenery.billboards {
        spawn_billboard(world, track, terrain, billboard, assets);
    }
    for chevron in scenery.chevrons {
        spawn_chevron(world, track, terrain, chevron, assets);
    }
    for marker in scenery.brake_markers {
        spawn_brake_marker(world, track, terrain, marker, assets);
    }
}

/// The tunnels of a track, as runs of segments of its centre line: the
/// first point and how many segments, and the boxes round every few of them,
/// for most places to be told at once to be far from all.
pub struct Tunnels(Vec<(usize, usize, Vec<Boxed>)>);

/// The corners of a box.
type Boxed = (Vec2, Vec2);

/// How many segments of a tunnel each box is round (see [`Tunnels`]).
const BOXED: usize = 24;

impl Tunnels {
    pub fn new(track: &Track, scenery: &Scenery) -> Self {
        let lap = track.lap_length();
        Self(
            scenery
                .tunnels
                .iter()
                .map(|&span| {
                    let indices = indices(track, span, lap);
                    let line = track.centerline();
                    // (Each to the first point of the next.)
                    let boxes = (0..indices.len().max(2) - 1)
                        .step_by(BOXED)
                        .map(|first| {
                            (indices.iter().skip(first).take(BOXED + 1))
                                .map(|&index| line[index])
                                .fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(min, max), at| {
                                    (min.min(at), max.max(at))
                                })
                        })
                        .collect();
                    (indices[0], indices.len() - 1, boxes)
                })
                .collect(),
        )
    }

    /// Where another stretch of the track passes over a tunnel and `point`
    /// is within `reach` of the road through it, under its rock (at most
    /// [`TUNNEL_SHELL`]), near that stretch: the point of the road through
    /// the tunnel nearest to it. The ground stays down there, at the level of
    /// the tunnel, and the rock carries the road above (see
    /// [`tunnel_meshes`]).
    pub fn beneath(&self, track: &Track, point: Vec2, reach: f32) -> Option<Nearest> {
        self.0.iter().find_map(|&(from, count, ref boxes)| {
            let near = boxes
                .iter()
                .any(|&(min, max)| point.distance_squared(point.clamp(min, max)) < reach * reach);
            if !near {
                return None;
            }
            let road = track.nearest_among(point, from, count);
            if road.distance >= reach {
                return None;
            }
            let over = passing_over(track, from, count, point, track.height_beside(&road))?;
            (over.distance < TUNNEL_SHELL).then_some(road)
        })
    }
}

/// The point nearest to `point` of the stretch of the track that passes
/// over the tunnel through the `count` segments from `from` on, whose road
/// is at `height` there: the nearest away from the tunnel and its
/// approaches, if it is above the tunnel's rock.
pub(super) fn passing_over(
    track: &Track,
    from: usize,
    count: usize,
    point: Vec2,
    height: f32,
) -> Option<Nearest> {
    let n = track.sample_count();
    let skipped = (count + 2 * OTHER_STRETCH).min(n - 1);
    let over = track.nearest_among(point, (from + count + OTHER_STRETCH) % n, n - skipped);
    (track.height_beside(&over) > height + TUNNEL_HEIGHT + 2.0).then_some(over)
}

/// Los puntos del trazado de un tramo, en orden de carrera.
pub fn indices(track: &Track, span: Span, lap: f32) -> Vec<usize> {
    let first = track.index_at(span.from);
    let count = (span.length(lap) / track.step_length()).round() as usize;
    (0..=count)
        .map(|i| (first + i) % track.sample_count())
        .collect()
}

/// The paving either side of a city's street (see [`Scenery::paved`]), from
/// the edge of the asphalt, or of its curbs, to the walls' feet, over what
/// ground there is.
pub(super) fn pavement(track: &Track, indices: &[usize]) -> MeshBuilder {
    let mut mesh = MeshBuilder::default();
    for pair in indices.windows(2) {
        let (i, j) = (pair[0], pair[1]);
        for side in [1.0, -1.0] {
            let at = |k: usize, across: f32| {
                let from = super::road::paved_edge(track, 0, k);
                let lateral = side * from.lerp(track.wall_at(k) + 0.1, across);
                let point = track.surface_point(k, lateral) + Vec3::Y * (SURFACE_Y + 0.02);
                (point, Vec2::new(point.x, point.z) / 6.0)
            };
            mesh.quad(
                [at(i, 0.0), at(j, 0.0), at(j, 1.0), at(i, 1.0)],
                Vec3::Y,
                Color::WHITE,
            );
        }
    }
    mesh
}

/// Las partes de un túnel, cada una con su material.
struct TunnelParts {
    /// La roca por encima y a los lados.
    rock: Mesh,
    /// Grass on the gentle parts of the top, and where the fields round it
    /// are in flower, the same flowers, by kind.
    grass: Mesh,
    meadows: Vec<(FlowerKind, Mesh)>,
    /// Paredes y techo por dentro.
    lining: Mesh,
    /// El marco de hormigón de las bocas.
    portals: Mesh,
    /// Aceras entre los pianos y las paredes.
    sidewalks: Mesh,
    lights: Mesh,
    /// Tablero de ajedrez al pie de las paredes.
    checker: Mesh,
    /// The lamps' light on the road, the walkways and the walls.
    pools: Mesh,
    /// The lamps, for their light on what passes under them (see
    /// [`super::lamps`]).
    lamps: Vec<Lamp>,
}

/// The rock of a tunnel's hill painted as the ground drawn as voxels is, in
/// blocks `size` metres on a side: each vertex the colour of the block it
/// is in, a little lighter or darker than the next, in the hue of the
/// rock's layer there (see [`super::terrain::rock_stratum`]), so that the
/// face over its mouth reads as the cliffs round it do.
fn voxel_tunnel(parts: &mut TunnelParts, size: f32) {
    let Some(VertexAttributeValues::Float32x3(positions)) =
        parts.rock.attribute(Mesh::ATTRIBUTE_POSITION).cloned()
    else {
        return;
    };
    let normals = match parts.rock.attribute(Mesh::ATTRIBUTE_NORMAL) {
        Some(VertexAttributeValues::Float32x3(normals)) => normals.clone(),
        _ => vec![[0.0, 1.0, 0.0]; positions.len()],
    };
    let colors: Vec<[f32; 4]> = positions
        .iter()
        .zip(&normals)
        .map(|(&p, &n)| {
            let p = Vec3::from_array(p);
            let cube = (p / size).floor().as_ivec3();
            let light = 0.9 + 0.2 * super::terrain::hash01(cube);
            let base = VOXEL_TUNNEL_ROCK.map(|c| c * light);
            super::terrain::rock_stratum(
                [base[0], base[1], base[2], 1.0],
                (cube.as_vec3() + 0.5) * size,
                Vec3::from_array(n),
            )
        })
        .collect();
    parts.rock.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
}

/// The colour of a tunnel's rock drawn as voxels, before the hue of its
/// layer: about as light as the ground's rock.
const VOXEL_TUNNEL_ROCK: [f32; 3] = [0.2, 0.16, 0.13];

/// A tunnel's materials drawn as voxels: of flat colours, as everything round
/// it, no texture on them: the rock in its vertices' colours, the grass on
/// top green, the lining in warm cream lit by the lamps, the frame and the
/// sidewalks white.
fn voxel_tunnel_materials(
    lining: StandardMaterial,
    frame: StandardMaterial,
    concrete: StandardMaterial,
) -> (
    StandardMaterial,
    StandardMaterial,
    StandardMaterial,
    StandardMaterial,
    StandardMaterial,
) {
    let plain = |material: StandardMaterial, color: Color| StandardMaterial {
        base_color: color,
        base_color_texture: None,
        ..material
    };
    (
        StandardMaterial {
            perceptual_roughness: 0.95,
            ..default()
        },
        StandardMaterial {
            base_color: Color::srgb(0.3, 0.55, 0.2),
            perceptual_roughness: 0.95,
            ..default()
        },
        plain(lining, Color::srgb(0.86, 0.72, 0.52)),
        plain(frame, Color::srgb(0.9, 0.89, 0.86)),
        plain(concrete, Color::srgb(0.78, 0.76, 0.72)),
    )
}

/// A tunnel, straight inside, with a flat roof, warm lights and its walls
/// chequered below, as in the arcade racers of the 90s. Outside it is a
/// block of rock set into the rock walls round it.
/// Where the land goes on over it (`roof`), none of that rock is drawn: the
/// land's own is (see [`mouths`]).
fn tunnel_meshes(
    track: &Track,
    terrain: &Terrain,
    roof: Option<&Terrain>,
    soil: Soil,
    indices: &[usize],
) -> TunnelParts {
    let mut rock = MeshBuilder::default();
    let mut grass = MeshBuilder::default();
    let mut meadows: Vec<(FlowerKind, MeshBuilder)> = Vec::new();
    let mut lining = MeshBuilder::default();
    let mut portals = MeshBuilder::default();
    let mut sidewalks = MeshBuilder::default();
    let mut lights = MeshBuilder::default();
    let mut checker = MeshBuilder::default();
    let mut pools = MeshBuilder::default();
    let mut lamps = Vec::new();
    let step = track.step_length();
    let n = track.sample_count();
    // The points of the centre line `back` before and `ahead` after `i`.
    let around = |i: usize, back: usize, ahead: usize| ((i + n - back) % n, (i + ahead) % n);
    let road = |i: usize| track.surface_point(i, 0.0).y + SURFACE_Y;
    // Un punto a `lateral` de la línea central y `height` sobre la carretera.
    let at = |i: usize, lateral: f32, height: f32| {
        let ground = track.surface_point(i, lateral);
        Vec3::new(ground.x, road(i) + height, ground.z)
    };
    // La roca de encima (altura sobre la carretera): en los bordes, a la
    // altura del terreno de al lado, para que no se note dónde empieza, y
    // por el medio, algo abombada e irregular.
    let edge = |i: usize, side: f32| {
        let beyond = track.offset_point(i, side * (TUNNEL_SHELL + 1.0));
        (terrain.height(beyond) - road(i)).max(TUNNEL_HEIGHT + 3.0)
    };
    // Where another stretch of the road passes over the tunnel, the rock
    // carries it: just below its asphalt, and sloping down to the rest of
    // the rock on either side.
    let (first, count) = (indices[0], indices.len() - 1);
    let deck = |i: usize, lateral: f32| {
        let ground = track.offset_point(i, lateral);
        let over = passing_over(track, first, count, ground, road(i))?;
        let reach = 1.0 - smoothstep(DECK_FLAT, DECK_FLAT + DECK_SLOPE, over.distance);
        (reach > 0.0).then(|| (track.height_beside(&over) - DECK_DROP - road(i), reach))
    };
    let rock_top = |i: usize, lateral: f32| {
        let t = (lateral / TUNNEL_SHELL + 1.0) / 2.0;
        let ground = track.surface_point(i, lateral);
        let rugged = fbm(Vec2::new(ground.x, ground.z) / 19.0, 3);
        let hump = TUNNEL_ROCK * 0.2 * (1.0 - (2.0 * t - 1.0).powi(2)) * (0.5 + rugged);
        let top = edge(i, -1.0).lerp(edge(i, 1.0), t) + hump;
        deck(i, lateral).map_or(top, |(deck, reach)| {
            // Over the ground that rises towards the road above, too, but
            // never over that road.
            let earth = terrain.height(Vec2::new(ground.x, ground.z)) - road(i);
            top.lerp(deck, reach).max((earth + 0.05).min(deck))
        })
    };
    // The walls where they stand, closer in where the road narrows (as at
    // a gate the road goes through into the tunnel), and the walkways
    // between them and the asphalt.
    let inner = |k: usize| track.wall_at(k);
    let sidewalk_from = |k: usize| track.half_width_at(k);
    for pair in indices.windows(2) {
        let (i, j) = (pair[0], pair[1]);
        let (vi, vj) = ((i as f32 * step) / 4.0, (i as f32 * step + step) / 4.0);
        let inward = |lateral: f32| {
            let toward = track.offset_point(i, -lateral.signum()) - track.offset_point(i, 0.0);
            Vec3::new(toward.x, 0.0, toward.y)
        };
        for side in [1.0, -1.0] {
            let wall = |k: usize| side * inner(k);
            // Pared: el tablero abajo y el revestimiento hasta el techo.
            checker.quad(
                [
                    (at(i, wall(i), -1.5), Vec2::new(vi * 4.0, 2.0)),
                    (at(j, wall(j), -1.5), Vec2::new(vj * 4.0, 2.0)),
                    (at(j, wall(j), TUNNEL_CHECKER), Vec2::new(vj * 4.0, 0.0)),
                    (at(i, wall(i), TUNNEL_CHECKER), Vec2::new(vi * 4.0, 0.0)),
                ],
                inward(side),
                Color::WHITE,
            );
            lining.quad(
                [
                    (at(i, wall(i), TUNNEL_CHECKER), Vec2::new(vi, 1.5)),
                    (at(j, wall(j), TUNNEL_CHECKER), Vec2::new(vj, 1.5)),
                    (at(j, wall(j), TUNNEL_HEIGHT), Vec2::new(vj, 0.0)),
                    (at(i, wall(i), TUNNEL_HEIGHT), Vec2::new(vi, 0.0)),
                ],
                inward(side),
                Color::WHITE,
            );
            // Aceras.
            let walk = |k: usize| side * sidewalk_from(k);
            // Siguen el peralte, como el arcén que tapan.
            let ground = |k: usize, lateral: f32| {
                track.surface_point(k, lateral) + Vec3::Y * (SURFACE_Y + 0.03)
            };
            sidewalks.quad(
                [
                    (ground(i, walk(i)), Vec2::new(vi, 0.0)),
                    (ground(j, walk(j)), Vec2::new(vj, 0.0)),
                    (ground(j, wall(j)), Vec2::new(vj, 1.0)),
                    (ground(i, wall(i)), Vec2::new(vi, 1.0)),
                ],
                Vec3::Y,
                Color::WHITE,
            );
            // Their kerb, down to under the asphalt: nothing shows through
            // the step between them.
            let kerb = |k: usize| ground(k, walk(k)) - Vec3::Y * 0.12;
            sidewalks.quad(
                [
                    (kerb(i), Vec2::new(vi, 0.05)),
                    (kerb(j), Vec2::new(vj, 0.05)),
                    (ground(j, walk(j)), Vec2::new(vj, 0.0)),
                    (ground(i, walk(i)), Vec2::new(vi, 0.0)),
                ],
                inward(side),
                Color::srgb(0.85, 0.85, 0.85),
            );
            // Lámparas en las paredes, a media altura.
            if i % TUNNEL_LIGHT_EVERY == 0 {
                let lamp = |k: usize| wall(k) - side * 0.05;
                lights.quad(
                    [
                        (at(i, lamp(i), 3.6), Vec2::ZERO),
                        (at(j, lamp(j), 3.6), Vec2::X),
                        (at(j, lamp(j), 4.4), Vec2::ONE),
                        (at(i, lamp(i), 4.4), Vec2::Y),
                    ],
                    inward(side),
                    Color::WHITE,
                );
                // Its light on the wall round it, brightest at the lamp,
                // and on the walkway under it.
                let (before, after) = around(i, 1, 2);
                let glow = |k: usize| wall(k) - side * 0.02;
                let (low, high) = (4.0 - POOL_ON_WALL, (4.0 + POOL_ON_WALL).min(TUNNEL_HEIGHT));
                let v = |height: f32| 0.5 - (height - 4.0) / (2.0 * POOL_ON_WALL);
                pools.quad(
                    [
                        (at(before, glow(before), low), Vec2::new(0.0, v(low))),
                        (at(after, glow(after), low), Vec2::new(1.0, v(low))),
                        (at(after, glow(after), high), Vec2::new(1.0, v(high))),
                        (at(before, glow(before), high), Vec2::new(0.0, v(high))),
                    ],
                    inward(side),
                    Color::WHITE,
                );
                let floor = |k: usize, lateral: f32| {
                    track.surface_point(k, lateral) + Vec3::Y * (SURFACE_Y + 0.045)
                };
                pools.quad(
                    [
                        (floor(before, walk(before)), Vec2::new(0.0, 0.0)),
                        (floor(after, walk(after)), Vec2::new(1.0, 0.0)),
                        (floor(after, glow(after)), Vec2::new(1.0, 0.5)),
                        (floor(before, glow(before)), Vec2::new(0.0, 0.5)),
                    ],
                    Vec3::Y,
                    Color::srgb(0.6, 0.6, 0.6),
                );
            }
            if roof.is_some() {
                continue;
            }
            // Los lados de la roca, por fuera.
            let shell = side * TUNNEL_SHELL;
            rock.quad(
                [
                    (at(i, shell, -6.0), Vec2::new(vi, 2.0)),
                    (at(j, shell, -6.0), Vec2::new(vj, 2.0)),
                    (at(j, shell, rock_top(j, shell)), Vec2::new(vj, 0.0)),
                    (at(i, shell, rock_top(i, shell)), Vec2::new(vi, 0.0)),
                ],
                -inward(side),
                Color::WHITE,
            );
        }
        // El techo, por dentro, con dos filas de luces.
        lining.quad(
            [
                (at(i, -inner(i), TUNNEL_HEIGHT), Vec2::new(vi, 0.0)),
                (at(j, -inner(j), TUNNEL_HEIGHT), Vec2::new(vj, 0.0)),
                (
                    at(j, inner(j), TUNNEL_HEIGHT),
                    Vec2::new(vj, inner(j) / 2.0),
                ),
                (
                    at(i, inner(i), TUNNEL_HEIGHT),
                    Vec2::new(vi, inner(i) / 2.0),
                ),
            ],
            Vec3::NEG_Y,
            Color::WHITE,
        );
        // Costillas de lado a lado bajo el techo, que le dan relieve.
        if i % TUNNEL_RIB_EVERY == 0 {
            let rib = TUNNEL_HEIGHT - 0.3;
            lining.beam(
                at(i, -inner(i), rib),
                at(i, inner(i), rib),
                0.6,
                0.6,
                Color::srgb(0.8, 0.8, 0.8),
            );
        }
        if i % TUNNEL_LIGHT_EVERY == 0 {
            for lateral in [-3.5, 3.5] {
                lights.quad(
                    [
                        (at(i, lateral - 0.3, TUNNEL_HEIGHT - 0.05), Vec2::ZERO),
                        (at(j, lateral - 0.3, TUNNEL_HEIGHT - 0.05), Vec2::X),
                        (at(j, lateral + 0.3, TUNNEL_HEIGHT - 0.05), Vec2::ONE),
                        (at(i, lateral + 0.3, TUNNEL_HEIGHT - 0.05), Vec2::Y),
                    ],
                    Vec3::NEG_Y,
                    Color::WHITE,
                );
                // Its light on the road under it, following its banking.
                let (before, after) = around(i, 1, 2);
                let floor = |k: usize, lateral: f32| {
                    track.surface_point(k, lateral) + Vec3::Y * (SURFACE_Y + 0.02)
                };
                let (a, b) = (lateral - POOL_ACROSS, lateral + POOL_ACROSS);
                pools.quad(
                    [
                        (floor(before, a), Vec2::new(0.0, 0.0)),
                        (floor(after, a), Vec2::new(1.0, 0.0)),
                        (floor(after, b), Vec2::new(1.0, 1.0)),
                        (floor(before, b), Vec2::new(0.0, 1.0)),
                    ],
                    Vec3::Y,
                    Color::WHITE,
                );
            }
            // Both lamps, as one light over the middle of the road.
            lamps.push(Lamp {
                at: (at(i, 0.0, LAMP_HEIGHT) + at(j, 0.0, LAMP_HEIGHT)) / 2.0,
                color: LAMP_COLOR,
                lumens: LAMP_LUMENS,
            });
        }
        if roof.is_some() {
            continue;
        }
        // La roca de encima, en franjas de lado a lado.
        const STRIPS: usize = 12;
        // Whether its top is gentle enough for grass, judged the whole way
        // across at once, its rugged hump left out: grass and rock lie in
        // bands across it, as on the slopes round it, not in a chequer.
        let level = |k: usize| (edge(k, -1.0) + edge(k, 1.0)) / 2.0;
        let along = (level(j) - level(i)) / step;
        let across = (edge(i, 1.0) - edge(i, -1.0)) / (2.0 * TUNNEL_SHELL);
        let gentle = 1.0 / (1.0 + along * along + across * across).sqrt() > CLIFF_NORMAL_Y;
        for k in 0..STRIPS {
            let (a, b) = (
                -TUNNEL_SHELL + 2.0 * TUNNEL_SHELL * k as f32 / STRIPS as f32,
                -TUNNEL_SHELL + 2.0 * TUNNEL_SHELL * (k + 1) as f32 / STRIPS as f32,
            );
            let corners = [
                (at(i, a, rock_top(i, a)), Vec2::new(vi, a / 4.0)),
                (at(j, a, rock_top(j, a)), Vec2::new(vj, a / 4.0)),
                (at(j, b, rock_top(j, b)), Vec2::new(vj, b / 4.0)),
                (at(i, b, rock_top(i, b)), Vec2::new(vi, b / 4.0)),
            ];
            // Through natural rock, grass grows where the top is gentle, as
            // on the hills around (where a road passes over, by the slope
            // down to it).
            let [p, q, r, _] = corners.map(|(p, _)| p);
            let face = (q - p).cross(r - p).normalize_or_zero();
            let face = if face.y < 0.0 { -face } else { face };
            let grassy = match deck(i, (a + b) / 2.0) {
                Some(_) => face.y > CLIFF_NORMAL_Y,
                None => gentle,
            };
            if matches!(soil, Soil::Rock | Soil::Granite | Soil::Karst | Soil::Isles) && grassy {
                let center = corners.iter().map(|(p, _)| *p).sum::<Vec3>() / 4.0;
                let corners = corners.map(|(p, _)| (p, Vec2::new(p.x, p.z) / GRASS_TILE));
                // In a field of flowers, its flowers: the top is the hill
                // the tunnel goes through, not a strip of lawn over it.
                match terrain.field_flowers(Vec2::new(center.x, center.z)) {
                    Some(kind) => {
                        let meadow = match meadows.iter().position(|(k, _)| *k == kind) {
                            Some(meadow) => meadow,
                            None => {
                                meadows.push((kind, MeshBuilder::default()));
                                meadows.len() - 1
                            }
                        };
                        // Coloured corner by corner, as the ground is: no
                        // squares of colour.
                        let [a, b, c, d] = corners.map(|(p, uv)| {
                            let tint = terrain.meadow_color(p, face, kind);
                            (p, uv, Color::LinearRgba(LinearRgba::from_f32_array(tint)))
                        });
                        meadows[meadow].1.shaded_triangle([a, b, c], Vec3::Y);
                        meadows[meadow].1.shaded_triangle([a, c, d], Vec3::Y);
                    }
                    None => {
                        let tint = terrain.grass_color(center, face);
                        grass.quad(
                            corners,
                            Vec3::Y,
                            Color::LinearRgba(LinearRgba::from_f32_array(tint)),
                        );
                    }
                }
            } else {
                rock.quad(corners, Vec3::Y, Color::WHITE);
            }
        }
    }
    // Las bocas: la roca, de lado a lado, con la abertura del túnel en un
    // marco de hormigón que sobresale un poco.
    for (end, outward) in [(indices[0], -1.0), (indices[indices.len() - 1], 1.0)] {
        let (_, heading) = track.pose_at(end);
        let ahead = crate::geometry::forward(heading);
        let facing = Vec3::new(ahead.x, 0.0, ahead.y) * outward;
        let top = |lateral: f32| rock_top(end, lateral);
        let inner = inner(end);
        let framed = inner + FRAME;
        let lintel = TUNNEL_HEIGHT + FRAME;
        // La roca: a los lados del marco y por encima.
        for (from, to, bottom) in [
            (-TUNNEL_SHELL, -framed, -6.0),
            (framed, TUNNEL_SHELL, -6.0),
            (-framed, framed, lintel),
        ] {
            if roof.is_some() {
                break;
            }
            rock.quad(
                [
                    (at(end, from, bottom), Vec2::new(from / 4.0, 2.0)),
                    (at(end, to, bottom), Vec2::new(to / 4.0, 2.0)),
                    (at(end, to, top(to)), Vec2::new(to / 4.0, 0.0)),
                    (at(end, from, top(from)), Vec2::new(from / 4.0, 0.0)),
                ],
                facing,
                Color::WHITE,
            );
        }
        // El marco: dos pilares y el dintel, por delante de la roca.
        let push = facing * 0.4;
        for (from, to, bottom, height) in [
            (-framed, -inner, -1.5, lintel),
            (inner, framed, -1.5, lintel),
            (-framed, framed, TUNNEL_HEIGHT, lintel),
        ] {
            portals.quad(
                [
                    (at(end, from, bottom) + push, Vec2::new(from / 4.0, 2.0)),
                    (at(end, to, bottom) + push, Vec2::new(to / 4.0, 2.0)),
                    (at(end, to, height) + push, Vec2::new(to / 4.0, 0.0)),
                    (at(end, from, height) + push, Vec2::new(from / 4.0, 0.0)),
                ],
                facing,
                Color::WHITE,
            );
        }
    }
    TunnelParts {
        rock: rock.build(),
        grass: grass.build(),
        meadows: meadows
            .into_iter()
            .map(|(kind, meadow)| (kind, meadow.build()))
            .collect(),
        lining: lining.build(),
        portals: portals.build(),
        sidewalks: sidewalks.build(),
        lights: lights.build(),
        checker: checker.build(),
        pools: pools.build(),
        lamps,
    }
}

/// How wide the frame of a tunnel's mouth is (m).
const FRAME: f32 = 1.2;
/// How far the rock round a tunnel's mouth stands out and in (m), about how
/// far apart (m).
const HEWN: (f32, f32) = (1.5, 4.5);

/// The rock round a tunnel's mouths, up to the ground over it (`roof`): not
/// flat, but as if hewn, of the land's rock.
fn mouths(track: &Track, roof: &Terrain, indices: &[usize]) -> GroundMesh {
    let mut triangles = Vec::new();
    for (end, outward) in [(indices[0], -1.0), (indices[indices.len() - 1], 1.0)] {
        let (_, heading) = track.pose_at(end);
        let ahead = crate::geometry::forward(heading);
        let facing = Vec3::new(ahead.x, 0.0, ahead.y) * outward;
        let road = track.surface_point(end, 0.0).y + SURFACE_Y;
        let framed = track.wall_at(end) + FRAME;
        let lintel = road + TUNNEL_HEIGHT + FRAME;
        let left = track.offset_point(end, 1.0) - track.offset_point(end, 0.0);
        let left = Vec3::new(left.x, 0.0, left.y);
        // How far out it stands: not at the frame nor at the top.
        let stands = |lateral: f32, height: f32, top: f32| {
            let (out, apart) = HEWN;
            let clear = (lateral.abs() - framed).max(height - lintel);
            let free = smoothstep(0.0, 2.5, clear) * smoothstep(0.0, 2.5, top - height);
            let noise = fbm(Vec2::new(lateral + 60.0 * outward, height) / apart, 3);
            out * free * (noise - 0.25)
        };
        let corner = |lateral: f32, share: f32, bottom: f32| {
            let at = track.offset_point(end, lateral);
            let top = roof.height_drawn(at);
            let height = bottom.lerp(top, share);
            let out = |lateral: f32, height: f32| stands(lateral, height, top);
            let here = out(lateral, height);
            const NEAR: f32 = 0.3;
            let across = (out(lateral + NEAR, height) - here) / NEAR;
            let up = (out(lateral, height + NEAR) - here) / NEAR;
            let normal = (facing - left * across - Vec3::Y * up).normalize();
            (Vec3::new(at.x, height, at.y) + facing * here, normal)
        };
        for (from, to, bottom) in [
            (-TUNNEL_SHELL, -framed, road - 6.0),
            (-framed, framed, lintel),
            (framed, TUNNEL_SHELL, road - 6.0),
        ] {
            let columns = ((to - from) / 1.2).ceil() as usize;
            let highest = (0..=columns)
                .map(|c| from.lerp(to, c as f32 / columns as f32))
                .map(|lateral| roof.height_drawn(track.offset_point(end, lateral)))
                .fold(lintel, f32::max);
            let rows = (((highest - bottom) / 1.4).ceil() as usize).max(1);
            let at = |c: usize, r: usize| {
                let lateral = from.lerp(to, c as f32 / columns as f32);
                corner(lateral, r as f32 / rows as f32, bottom)
            };
            for c in 0..columns {
                for r in 0..rows {
                    let quad = [at(c, r), at(c + 1, r), at(c + 1, r + 1), at(c, r + 1)];
                    let (a, b) = (quad[1].0 - quad[0].0, quad[2].0 - quad[0].0);
                    let [p, q, s, t] = quad;
                    triangles.extend(match a.cross(b).dot(facing) > 0.0 {
                        true => [[p, q, s], [p, s, t]],
                        false => [[p, s, q], [p, t, s]],
                    });
                }
            }
        }
    }
    roof.rock_face(&triangles)
}

/// El tablero de un puente (de hormigón, por debajo de la carretera) y sus
/// dos arcos rojos, uno a cada lado, con los tirantes que cuelgan de ellos.
/// The deck's top runs out from under the asphalt to past the walls: off
/// the bridge the ground does that, but under a bridge it drops away.
fn bridge_meshes(track: &Track, terrain: &Terrain, indices: &[usize]) -> (Mesh, Mesh) {
    let deck = concrete_deck(
        track,
        terrain,
        indices,
        &[0, indices.len() / 2, indices.len() - 1],
    );
    let mut arches = MeshBuilder::default();
    let edge = deck_half(track) + 0.8;
    let road = |i: usize, lateral: f32| track.surface_point(i, lateral);
    for (k, pair) in indices.windows(2).enumerate() {
        let i = pair[0];
        for side in [-1.0, 1.0] {
            // El arco, a lo largo de todo el puente.
            let arch = |k: usize| {
                let t = k as f32 / (indices.len() - 1) as f32;
                road(indices[k], side * (edge + 0.4))
                    + Vec3::Y * ARCH_RISE * (std::f32::consts::PI * t).sin()
            };
            arches.beam(
                arch(k),
                arch(k + 1),
                ARCH_THICKNESS,
                ARCH_THICKNESS * 1.4,
                BRIDGE_RED,
            );
            if k % HANGER_EVERY == 0 && k > 0 {
                arches.beam(
                    road(i, side * (edge + 0.4)),
                    arch(k),
                    0.18,
                    0.18,
                    BRIDGE_RED,
                );
            }
        }
    }
    (deck.build(), arches.build())
}

/// How far from the middle of a bridge the walls on its deck stand (m), as
/// on most tracks at least.
fn deck_half(track: &Track) -> f32 {
    track.wall().max(WALL_DISTANCE)
}

/// A concrete deck along the points `indices` of the lap, out to its walls,
/// on pairs of pillars at the points `piers` (of `indices`) down to the
/// ground below.
fn concrete_deck(
    track: &Track,
    terrain: &Terrain,
    indices: &[usize],
    piers: &[usize],
) -> MeshBuilder {
    let mut deck = MeshBuilder::default();
    let edge = deck_half(track) + 0.8;
    // Tucked a little under the asphalt, so no crack shows between them.
    let inner = track.half_width() - 0.3;
    let road = |i: usize, lateral: f32| track.surface_point(i, lateral);
    for pair in indices.windows(2) {
        let (i, j) = (pair[0], pair[1]);
        let down = Vec3::Y * DECK_DEPTH;
        // The top, beside the asphalt, on each side.
        let (across, along) = (
            (edge - inner) / DECK_TILE,
            road(i, 0.0).distance(road(j, 0.0)) / DECK_TILE,
        );
        for side in [-1.0, 1.0] {
            deck.quad(
                [
                    (road(i, side * inner), Vec2::ZERO),
                    (road(j, side * inner), Vec2::new(0.0, along)),
                    (road(j, side * edge), Vec2::new(across, along)),
                    (road(i, side * edge), Vec2::new(across, 0.0)),
                ],
                Vec3::Y,
                Color::WHITE,
            );
        }
        // Por debajo y a los lados del tablero.
        deck.quad(
            [
                (road(i, -edge) - down, Vec2::ZERO),
                (road(j, -edge) - down, Vec2::X),
                (road(j, edge) - down, Vec2::ONE),
                (road(i, edge) - down, Vec2::Y),
            ],
            Vec3::NEG_Y,
            Color::WHITE,
        );
        for side in [-1.0, 1.0] {
            let out = road(i, side * (edge + 1.0)) - road(i, side * edge);
            deck.quad(
                [
                    (road(i, side * edge) - down, Vec2::ZERO),
                    (road(j, side * edge) - down, Vec2::X),
                    (road(j, side * edge), Vec2::ONE),
                    (road(i, side * edge), Vec2::Y),
                ],
                out,
                Color::WHITE,
            );
        }
    }
    deck_pillars(&mut deck, track, terrain, indices, piers);
    deck
}

/// Pilares hasta el suelo under a deck along the points `indices` of `track`,
/// a pair at each of the points `piers` (of `indices`).
fn deck_pillars(
    deck: &mut MeshBuilder,
    track: &Track,
    terrain: &Terrain,
    indices: &[usize],
    piers: &[usize],
) {
    let edge = deck_half(track) + 0.8;
    for &k in piers {
        let i = indices[k];
        for side in [-1.0, 1.0] {
            let top = track.surface_point(i, side * (edge - 1.5)) - Vec3::Y * DECK_DEPTH;
            let ground = terrain.height(Vec2::new(top.x, top.z)).min(top.y) - 2.0;
            deck.beam(Vec3::new(top.x, ground, top.z), top, 2.2, 2.2, Color::WHITE);
        }
    }
}

/// A race track's tunnel's rings of light (see [`tunnel_rings`]): one every
/// so many points of the lap, how thick they are (m), how far in from the
/// tunnel's walls and under its roof, and how bright over their colour.
const RING_EVERY: usize = 8;
const RING_THICK: f32 = 0.22;
const RING_INSET: f32 = 0.2;
const RING_GLOW: f32 = 6.0;

/// The rings of light of a race track's tunnel along the points `indices`
/// of the lap: at every few, a strip up each wall and across under the
/// roof, round the road.
fn tunnel_rings(track: &Track, indices: &[usize]) -> Mesh {
    let mut rings = MeshBuilder::default();
    let side = WALL_DISTANCE - RING_INSET;
    let top = TUNNEL_HEIGHT - RING_INSET;
    for &i in indices.iter().step_by(RING_EVERY).skip(1) {
        let at = |lateral: f32, up: f32| track.surface_point(i, lateral) + Vec3::Y * up;
        // Level across under the roof, from the higher of its two feet.
        let roof = at(side, top).y.max(at(-side, top).y);
        let corner = |lateral: f32| {
            let foot = at(lateral, 0.0);
            Vec3::new(foot.x, roof, foot.z)
        };
        for lateral in [side, -side] {
            rings.beam(
                at(lateral, 0.0),
                corner(lateral),
                RING_THICK,
                RING_THICK,
                Color::WHITE,
            );
        }
        rings.beam(
            corner(side),
            corner(-side),
            RING_THICK,
            RING_THICK,
            Color::WHITE,
        );
    }
    rings.build()
}

/// A skyway's deck, pale concrete, standing out against the dark city it
/// runs through, and how many points of the lap apart its pylons stand.
const SKYWAY_DECK: Color = Color::srgb(0.82, 0.84, 0.87);
const SKYWAY_PIER_EVERY: usize = 24;
/// Every how many points of the lap a viaduct has a pair of pillars.
const VIADUCT_PIER_EVERY: usize = 18;
/// How high its masts rise over the deck (m), how many points of the lap
/// ahead and behind their stays reach, and how bright the lamp under each
/// beam is.
const SKYWAY_MAST: f32 = 13.0;
const SKYWAY_STAY: usize = 9;
const SKYWAY_LUMENS: f32 = 1_400_000.0;

/// Those of `piers` (of the points `indices`) with no road passing under the
/// deck there (the lap, or a way off it, or the lap under a way off it): the
/// deck spans it, with no pillar down onto it.
fn clear_of_roads(whole: &Track, track: &Track, indices: &[usize], piers: &[usize]) -> Vec<usize> {
    (piers.iter().copied())
        .filter(|&k| {
            [-1.0, 0.0, 1.0].iter().all(|side| {
                let top = track.surface_point(indices[k], side * deck_half(track));
                !whole.road_under(Vec2::new(top.x, top.z), top.y)
            })
        })
        .collect()
}

/// A causeway of basalt's rock, over the granite's grey; how many points of
/// the lap there are from a clump of its columns to the next, how thick a
/// column is, from its middle to a corner, and how many rings of them there
/// are round the one in the middle.
const BASALT: Color = Color::srgb(0.4, 0.39, 0.42);
const BASALT_PIER_EVERY: usize = 18;
const BASALT_COLUMN: f32 = 2.1;
const BASALT_RINGS: i32 = 2;

/// A causeway of basalt (see [`BridgeStyle::Basalt`]): its deck, on clumps
/// of six-sided columns side by side, those outside broken off lower down
/// (the second mesh is empty).
fn basalt_meshes(track: &Track, terrain: &Terrain, indices: &[usize]) -> (Mesh, Mesh) {
    let mut rock = concrete_deck(track, terrain, indices, &[]);
    // How many points of the lap a clump reaches ahead and behind.
    let reach = (3.2 * BASALT_COLUMN * BASALT_RINGS as f32 / track.step_length()).ceil() as usize;
    for k in (reach..indices.len().saturating_sub(reach)).step_by(BASALT_PIER_EVERY) {
        let along = [k - reach, k - reach / 2, k, k + reach / 2, k + reach];
        if clear_of_roads(track, track, indices, &along).len() < along.len() {
            continue;
        }
        let i = indices[k];
        let right = (track.surface_point(i, -1.0) - track.surface_point(i, 0.0)).xz();
        let right = right.normalize_or(Vec2::X);
        for (clump, share) in [-0.62, 0.0, 0.62].into_iter().enumerate() {
            let lateral = share * deck_half(track);
            // Side by side as the cells of a honeycomb.
            for q in -BASALT_RINGS..=BASALT_RINGS {
                for r in -BASALT_RINGS..=BASALT_RINGS {
                    let ring = q.abs().max(r.abs()).max((q + r).abs());
                    if ring > BASALT_RINGS {
                        continue;
                    }
                    let across = 3.0_f32.sqrt() * BASALT_COLUMN * (q as f32 + 0.5 * r as f32);
                    let over = track.surface_point(i, lateral - across);
                    let at = over.xz() + right.perp() * 1.5 * BASALT_COLUMN * r as f32;
                    let foot = terrain.height(at) - 3.0;
                    let random = random01((i * 3 + clump) as u32 * 64 + (q * 8 + r + 27) as u32);
                    let whole = over.y - DECK_DEPTH;
                    let top = match ring < BASALT_RINGS {
                        true => whole,
                        false => foot.lerp(whole, 0.25 + 0.6 * random),
                    };
                    if top > foot {
                        column(&mut rock, at, foot, top);
                    }
                }
            }
        }
    }
    (rock.build(), MeshBuilder::default().build())
}

/// Adds a six-sided column at `at` (x, z) to `mesh`, from one height to
/// another.
fn column(mesh: &mut MeshBuilder, at: Vec2, foot: f32, top: f32) {
    let corner = |k: usize| {
        at + BASALT_COLUMN * Vec2::from_angle((k as f32 + 0.5) * std::f32::consts::FRAC_PI_3)
    };
    let up = (top - foot) / DECK_TILE;
    for k in 0..6 {
        let (a, b) = (corner(k), corner(k + 1));
        let point = |p: Vec2, y: f32, u: f32, v: f32| (Vec3::new(p.x, y, p.y), Vec2::new(u, v));
        let out = (a + b) / 2.0 - at;
        let u = BASALT_COLUMN / DECK_TILE;
        mesh.quad(
            [
                point(a, foot, 0.0, 0.0),
                point(b, foot, u, 0.0),
                point(b, top, u, up),
                point(a, top, 0.0, up),
            ],
            Vec3::new(out.x, 0.0, out.y),
            Color::WHITE,
        );
        mesh.triangle(
            [
                point(at, top, 0.0, 0.0),
                point(a, top, u, 0.0),
                point(b, top, 0.0, u),
            ],
            Vec3::Y,
            Color::WHITE,
        );
    }
}

/// An elevated motorway: its deck on pairs of pillars every so often, and
/// nothing more (the second mesh is empty).
fn viaduct_meshes(track: &Track, terrain: &Terrain, indices: &[usize]) -> (Mesh, Mesh) {
    let piers: Vec<usize> = (0..indices.len()).step_by(VIADUCT_PIER_EVERY).collect();
    let pillars = clear_of_roads(track, track, indices, &piers);
    (
        concrete_deck(track, terrain, indices, &pillars).build(),
        MeshBuilder::default().build(),
    )
}

/// A skyway: its deck on pairs of pylons every so often, and nothing more
/// (the second mesh is empty).
fn skyway_meshes(track: &Track, terrain: &Terrain, indices: &[usize]) -> (Mesh, Mesh) {
    let mut deck = concrete_deck(track, terrain, indices, &[]);
    skyway_masts(&mut deck, track, track, terrain, indices);
    (deck.build(), MeshBuilder::default().build())
}

/// The deck of road number `number` of `whole`, a way off a skyway or off
/// the water, along its points `indices`: out to its own walls, growing out
/// of the lap's surface where they part from the lap's, closed at its ends.
fn fork_deck(whole: &Track, number: usize, indices: &[usize]) -> MeshBuilder {
    let line = whole.road(number);
    let mut deck = MeshBuilder::default();
    let at = |i: usize, lateral: f32| whole.surface_point_on(number, i, lateral);
    // Past the walls as on any deck, but none of it on the lap's side of
    // them where the two have only just parted.
    let edge = |i: usize| line.wall_at(i) + 0.8 * line.apart_at(i);
    let inner = line.half_width() - 0.3;
    let down = Vec3::Y * DECK_DEPTH;
    let corner = |p: Vec3| (p, Vec2::new(p.x, p.z) / DECK_TILE);
    for pair in indices.windows(2) {
        let (i, j) = (pair[0], pair[1]);
        for side in [-1.0, 1.0] {
            let (a, b) = (at(i, side * edge(i)), at(j, side * edge(j)));
            deck.quad(
                [
                    corner(at(i, side * inner)),
                    corner(at(j, side * inner)),
                    corner(b),
                    corner(a),
                ],
                Vec3::Y,
                Color::WHITE,
            );
            let out = a - at(i, 0.0);
            deck.quad(
                [
                    (a - down, Vec2::ZERO),
                    (b - down, Vec2::X),
                    (b, Vec2::ONE),
                    (a, Vec2::Y),
                ],
                out,
                Color::WHITE,
            );
        }
        deck.quad(
            [
                (at(i, -edge(i)) - down, Vec2::ZERO),
                (at(j, -edge(j)) - down, Vec2::X),
                (at(j, edge(j)) - down, Vec2::ONE),
                (at(i, edge(i)) - down, Vec2::Y),
            ],
            Vec3::NEG_Y,
            Color::WHITE,
        );
    }
    let last = indices.len() - 1;
    for (end, next) in [(indices[0], indices[1]), (indices[last], indices[last - 1])] {
        let (left, right) = (at(end, edge(end)), at(end, -edge(end)));
        deck.quad(
            [
                (left - down, Vec2::ZERO),
                (right - down, Vec2::X),
                (right, Vec2::ONE),
                (left, Vec2::Y),
            ],
            at(end, 0.0) - at(next, 0.0),
            Color::WHITE,
        );
    }
    deck
}

/// What a skyway is built on along the points `indices` of `track`, one of
/// the roads of `whole`: its pillars, and over the deck its masts.
fn skyway_masts(
    deck: &mut MeshBuilder,
    whole: &Track,
    track: &Track,
    terrain: &Terrain,
    indices: &[usize],
) {
    let last = indices.len() - 1;
    let piers: Vec<usize> = (0..=last)
        .step_by(SKYWAY_PIER_EVERY)
        .chain(std::iter::once(last))
        .collect();
    let pillars = clear_of_roads(whole, track, indices, &piers);
    deck_pillars(deck, track, terrain, indices, &pillars);
    // What it is built on, in sight from the road: at each pair of pylons
    // a mast either side, rising over the deck, a beam across between
    // their tops, and stays from the tops down to the deck's edges ahead
    // and behind.
    let lateral = deck_half(track) + 2.2;
    for (number, &k) in piers.iter().enumerate() {
        let i = indices[k];
        let foot = |side: f32| track.surface_point(i, side * lateral);
        let top = |side: f32| foot(side) + Vec3::Y * SKYWAY_MAST;
        for side in [-1.0, 1.0] {
            deck.beam(
                foot(side) - Vec3::Y * DECK_DEPTH,
                top(side),
                1.4,
                1.4,
                Color::WHITE,
            );
            // Stays, at every other mast: to the deck's edge well ahead and
            // behind.
            if number % 2 == 0 {
                for reach in [-(SKYWAY_STAY as isize), SKYWAY_STAY as isize] {
                    let at = (k as isize + reach).clamp(0, last as isize) as usize;
                    deck.beam(
                        top(side) - Vec3::Y * 0.5,
                        track.surface_point(indices[at], side * lateral),
                        0.22,
                        0.22,
                        Color::WHITE,
                    );
                }
            }
        }
        deck.beam(
            top(-1.0) - Vec3::Y * 0.6,
            top(1.0) - Vec3::Y * 0.6,
            1.0,
            1.2,
            Color::WHITE,
        );
    }
}

/// The lamps of a skyway along the points `indices` of the lap: one under
/// the beam of each pair of masts, over the middle of the road, and the
/// strip of light they hang as (the mesh).
fn skyway_lamps(track: &Track, indices: &[usize], color: Color) -> (Mesh, Vec<Lamp>) {
    let last = indices.len() - 1;
    let mut strips = MeshBuilder::default();
    let mut lamps = Vec::new();
    let lateral = deck_half(track) + 1.2;
    for k in (0..=last).step_by(SKYWAY_PIER_EVERY) {
        let i = indices[k];
        let under = Vec3::Y * (SKYWAY_MAST - 1.35);
        let at = |side: f32| track.surface_point(i, side * lateral) + under;
        strips.beam(at(-1.0), at(1.0), 0.5, 0.25, Color::WHITE);
        lamps.push(Lamp {
            at: track.surface_point(i, 0.0) + under,
            color: color.mix(&Color::WHITE, 0.5),
            lumens: SKYWAY_LUMENS,
        });
    }
    (strips.build(), lamps)
}

/// A steel truss bridge: a concrete deck (the first mesh) on piers, and two
/// through trusses (the second), one along each edge of the deck, with a top
/// chord over sloping end posts, a post at every panel point and diagonals
/// sloping down towards the middle, braced to each other overhead.
fn truss_bridge_meshes(track: &Track, terrain: &Terrain, indices: &[usize]) -> (Mesh, Mesh) {
    let last = indices.len() - 1;
    let piers: Vec<usize> = (0..=last)
        .step_by(TRUSS_PIER_EVERY)
        .chain(std::iter::once(last))
        .collect();
    let deck = concrete_deck(track, terrain, indices, &piers);
    let mut steel = MeshBuilder::default();
    let edge = deck_half(track) + 0.8;
    let lateral = edge + 0.3;
    // The panel points, every few points of the lap, the first and the last
    // where the bridge begins and ends.
    let panels = (last / TRUSS_PANEL).max(2);
    let point = |k: usize| indices[(k * last / panels).min(last)];
    let bottom =
        |k: usize, side: f32| track.surface_point(point(k), side * lateral) + Vec3::Y * 0.2;
    let top = |k: usize, side: f32| bottom(k, side) + Vec3::Y * TRUSS_HEIGHT;
    for side in [-1.0, 1.0] {
        for k in 0..panels {
            steel.beam(bottom(k, side), bottom(k + 1, side), 0.5, 0.7, TRUSS_STEEL);
            // The top chord, between the ends, which slope down to the deck.
            if k == 0 {
                steel.beam(bottom(0, side), top(1, side), 0.5, 0.6, TRUSS_STEEL);
            } else if k == panels - 1 {
                steel.beam(top(k, side), bottom(panels, side), 0.5, 0.6, TRUSS_STEEL);
            } else {
                steel.beam(top(k, side), top(k + 1, side), 0.5, 0.6, TRUSS_STEEL);
            }
            if k > 0 {
                steel.beam(bottom(k, side), top(k, side), 0.32, 0.32, TRUSS_STEEL);
            }
            // Diagonals sloping down towards the middle of the span.
            if k > 0 && k < panels - 1 {
                let (from, to) = if 2 * k < panels {
                    (top(k, side), bottom(k + 1, side))
                } else {
                    (bottom(k, side), top(k + 1, side))
                };
                steel.beam(from, to, 0.28, 0.28, TRUSS_STEEL);
            }
        }
    }
    // Braced to each other overhead: a strut across at each panel point and
    // a cross between them.
    for k in 1..panels {
        steel.beam(top(k, -1.0), top(k, 1.0), 0.35, 0.45, TRUSS_STEEL);
        if k + 1 < panels {
            steel.beam(top(k, -1.0), top(k + 1, 1.0), 0.18, 0.18, TRUSS_STEEL);
            steel.beam(top(k, 1.0), top(k + 1, -1.0), 0.18, 0.18, TRUSS_STEEL);
        }
    }
    (deck.build(), steel.build())
}

/// The points a wooden bridge's planks go between: those of its span and the
/// one after them, where the asphalt begins again (the road has none from
/// the last of them on to it: see `road`).
fn decked(track: &Track, indices: &[usize]) -> Vec<usize> {
    let after = indices.last().map(|last| (last + 1) % track.sample_count());
    indices.iter().copied().chain(after).collect()
}

/// A wooden bridge: planks laid across from fence to fence over the road and
/// on the sides and underside of the deck (the first mesh), and the logs
/// (the second): a fence of posts and two rails on each side, and piers of
/// two logs and a crossbeam down to the water. An `old` one is weathered
/// (see [`BridgeStyle::OldWooden`]): its boards in strips of silver-grey,
/// darker and mossy, its wood grey, its posts leaning and its rails sagging,
/// here and there a lower rail gone.
fn wooden_bridge_meshes(
    track: &Track,
    terrain: &Terrain,
    indices: &[usize],
    fence_height: f32,
    old: bool,
) -> (Mesh, Mesh) {
    let mut planks = MeshBuilder::default();
    let mut logs = MeshBuilder::default();
    // Out to its fence, which stands where the walls are: closer than the
    // edge of the asphalt where the bridge is narrower than the road.
    let edge = |i: usize| track.wall_at(i) + 0.8;
    let step = track.step_length();
    let road = |i: usize, lateral: f32| track.surface_point(i, lateral);
    let deck = |i: usize, lateral: f32| road(i, lateral) + Vec3::Y * (SURFACE_Y + PLANK_LIFT);
    let down = Vec3::Y * (DECK_DEPTH + SURFACE_Y + PLANK_LIFT);
    for (k, pair) in indices.windows(2).enumerate() {
        let (i, j) = (pair[0], pair[1]);
        let across = 2.0 * edge(i) / PLANK_TILE;
        let (v0, v1) = (
            k as f32 * step / PLANK_TILE,
            (k + 1) as f32 * step / PLANK_TILE,
        );
        // Old boards, strip by strip: weathered silver-grey, some darker
        // and damp, some green with moss.
        let board = if old {
            weathered(i as u32)
        } else {
            Color::WHITE
        };
        // The boards run across the road: along them is U.
        for (lift, facing) in [(Vec3::ZERO, Vec3::Y), (down, Vec3::NEG_Y)] {
            planks.quad(
                [
                    (deck(i, -edge(i)) - lift, Vec2::new(0.0, v0)),
                    (deck(j, -edge(j)) - lift, Vec2::new(0.0, v1)),
                    (deck(j, edge(j)) - lift, Vec2::new(across, v1)),
                    (deck(i, edge(i)) - lift, Vec2::new(across, v0)),
                ],
                facing,
                board,
            );
        }
        for side in [-1.0, 1.0] {
            let out = road(i, side * (edge(i) + 1.0)) - road(i, side * edge(i));
            let thick = DECK_DEPTH / PLANK_TILE;
            planks.quad(
                [
                    (deck(i, side * edge(i)), Vec2::new(0.0, v0)),
                    (deck(j, side * edge(j)), Vec2::new(0.0, v1)),
                    (deck(j, side * edge(j)) - down, Vec2::new(thick, v1)),
                    (deck(i, side * edge(i)) - down, Vec2::new(thick, v0)),
                ],
                out,
                board,
            );
            // The fence: a post every other point, rails between them; old,
            // the posts lean, the rails sag and here and there the lower one
            // is gone.
            let (post_wood, rail_wood) = if old {
                (OLD_POST_WOOD, OLD_RAIL_WOOD)
            } else {
                (POST_WOOD, RAIL_WOOD)
            };
            let seed =
                |at: usize, n: u32| random01(at as u32 * 13 + n + if side > 0.0 { 7 } else { 0 });
            let sag = |at: usize| if old { 0.12 * (seed(at, 1) - 0.5) } else { 0.0 };
            let fence = |i: usize, height: f32| {
                deck(i, side * (track.wall_at(i) + 0.2)) + Vec3::Y * (height + sag(i))
            };
            for (at, wanted) in [(i, k % 2 == 0), (j, k + 2 == indices.len())] {
                if !wanted {
                    continue;
                }
                let lean = if old {
                    Vec3::new(seed(at, 2) - 0.5, 0.0, seed(at, 3) - 0.5) * 0.3
                } else {
                    Vec3::ZERO
                };
                logs.beam(
                    fence(at, -0.3),
                    fence(at, fence_height) + lean,
                    0.3,
                    0.3,
                    post_wood,
                );
            }
            for (rail, height) in [fence_height - 0.12, fence_height * 0.5]
                .into_iter()
                .enumerate()
            {
                if old && rail == 1 && seed(i, 4) < 0.12 {
                    continue;
                }
                logs.beam(fence(i, height), fence(j, height), 0.17, 0.17, rail_wood);
            }
        }
    }
    // Piers at the ends, at the quarters and in the middle.
    let last = indices.len() - 1;
    for k in [0, last / 4, last / 2, 3 * last / 4, last] {
        let i = indices[k];
        let mut tops = [Vec3::ZERO; 2];
        for (top, side) in tops.iter_mut().zip([-1.0, 1.0]) {
            *top = road(i, side * (edge(i) - 1.2)) - Vec3::Y * DECK_DEPTH;
            let ground = terrain.height(Vec2::new(top.x, top.z)).min(top.y) - 2.0;
            logs.beam(Vec3::new(top.x, ground, top.z), *top, 1.1, 1.1, POST_WOOD);
        }
        logs.beam(
            tops[0] - Vec3::Y * 0.6,
            tops[1] - Vec3::Y * 0.6,
            0.7,
            0.7,
            RAIL_WOOD,
        );
    }
    (planks.build(), logs.build())
}

/// The tint of an old bridge's boards at strip `k` (over the planks'
/// texture, which is a warm brown: the tints take the red out of it, to a
/// grey): mostly weathered silver-grey, some strips darker and damp, some
/// green with moss.
fn weathered(k: u32) -> Color {
    let pick = random01(k * 31 + 5);
    let shade = 0.88 + 0.24 * random01(k * 17 + 3);
    let [r, g, b] = if pick < 0.2 {
        [0.4, 0.47, 0.6]
    } else if pick < 0.32 {
        [0.48, 0.66, 0.55]
    } else {
        [0.62, 0.74, 0.96]
    };
    Color::srgb(r * shade, g * shade, b * shade)
}

/// Un cartel con un rótulo, sobre dos postes detrás del muro, mirando a los
/// que llegan.
/// The size of the billboards, chevron signs and brake markers (m).
const BILLBOARD: Vec2 = Vec2::new(12.0, 3.0);
const CHEVRON: Vec2 = Vec2::new(4.8, 1.6);
const BRAKE_MARKER: Vec2 = Vec2::new(2.2, 1.8);

/// What a billboard says, on white with a border of its colour.
fn billboard_image(billboard: &Billboard) -> Image {
    sign_image(
        billboard.text,
        billboard.color,
        billboard.accent,
        Color::WHITE,
        Some(billboard.color),
        BILLBOARD.x / BILLBOARD.y,
    )
}

/// The arrows of a curve sign: black on yellow.
fn chevron_image(chevron: &ChevronSign) -> Image {
    let text = match chevron.direction {
        ChevronDirection::Left => "<<<",
        ChevronDirection::Right => ">>>",
    };
    let yellow = Color::srgb(0.98, 0.84, 0.05);
    let black = Color::srgb(0.08, 0.08, 0.1);
    sign_image(
        text,
        black,
        None,
        yellow,
        Some(black),
        CHEVRON.x / CHEVRON.y,
    )
}

/// The distance on a brake marker: black on white.
fn brake_marker_image(marker: &BrakeMarker) -> Image {
    let text = if marker.distance >= 100 { "100" } else { "50" };
    let white = Color::srgb(0.96, 0.96, 0.96);
    let black = Color::srgb(0.08, 0.08, 0.1);
    sign_image(
        text,
        black,
        None,
        white,
        Some(black),
        BRAKE_MARKER.x / BRAKE_MARKER.y,
    )
}

/// Draws the signs of `scenery` ahead (see [`sign_image`]), its arches'
/// over a road whose walls stand `wall` metres from its centre line: on the
/// threads that prepare the circuits, so the main thread only copies them.
pub fn draw_signs(scenery: &Scenery, track: &Track) {
    for gantry in scenery.gantries.iter().filter(|gantry| gantry.drawn) {
        super::road::gantry_image(gantry, super::road::gantry_span(track, gantry));
    }
    for billboard in scenery.billboards {
        billboard_image(billboard);
    }
    for chevron in scenery.chevrons {
        chevron_image(chevron);
    }
    for marker in scenery.brake_markers {
        brake_marker_image(marker);
    }
}

fn spawn_billboard(
    world: &mut ChildSpawnerCommands,
    track: &Track,
    terrain: &Terrain,
    billboard: &Billboard,
    assets: &mut Assets3d,
) {
    const WIDTH: f32 = BILLBOARD.x;
    const HEIGHT: f32 = BILLBOARD.y;
    const LIFT: f32 = 1.4;
    let index = track.index_at(billboard.along);
    let lateral = billboard.side.sign() * (WALL_DISTANCE + 3.0);
    let point = track.offset_point(index, lateral);
    let base = terrain.height(point);
    let (_, heading) = track.pose_at(index);
    // Girado hacia la carretera para que se lea al llegar.
    let turn = billboard.side.sign() * 0.5;
    let image = billboard_image(billboard);
    let mut panel = MeshBuilder::default();
    panel.quad(
        [
            (Vec3::new(-WIDTH / 2.0, LIFT, 0.0), Vec2::new(0.0, 1.0)),
            (Vec3::new(WIDTH / 2.0, LIFT, 0.0), Vec2::new(1.0, 1.0)),
            (
                Vec3::new(WIDTH / 2.0, LIFT + HEIGHT, 0.0),
                Vec2::new(1.0, 0.0),
            ),
            (Vec3::new(-WIDTH / 2.0, LIFT + HEIGHT, 0.0), Vec2::ZERO),
        ],
        Vec3::Z,
        Color::WHITE,
    );
    let mut back = MeshBuilder::default();
    back.beam(
        Vec3::new(-WIDTH / 2.0, LIFT + HEIGHT / 2.0, -0.08),
        Vec3::new(WIDTH / 2.0, LIFT + HEIGHT / 2.0, -0.08),
        0.12,
        HEIGHT,
        Color::srgb(0.85, 0.85, 0.85),
    );
    for x in [-WIDTH / 3.0, WIDTH / 3.0] {
        back.beam(
            Vec3::new(x, -1.0, -0.2),
            Vec3::new(x, LIFT + HEIGHT * 0.9, -0.2),
            0.2,
            0.2,
            Color::srgb(0.4, 0.4, 0.42),
        );
    }
    world.spawn((
        Transform::from_xyz(point.x, base, point.y)
            .with_rotation(Quat::from_rotation_y(heading + turn)),
        Visibility::default(),
        children![
            (
                Mesh3d(assets.meshes.add(panel.build())),
                MeshMaterial3d(assets.materials.add(StandardMaterial {
                    base_color_texture: Some(assets.images.add(image)),
                    perceptual_roughness: 0.6,
                    ..default()
                })),
            ),
            (
                Mesh3d(assets.meshes.add(back.build())),
                MeshMaterial3d(assets.materials.add(StandardMaterial {
                    perceptual_roughness: 0.7,
                    ..default()
                })),
            ),
        ],
    ));
}

/// Cartel de curva con flechas reflectantes (<<< o >>>) de advertencia en curvas cerradas.
fn spawn_chevron(
    world: &mut ChildSpawnerCommands,
    track: &Track,
    terrain: &Terrain,
    chevron: &ChevronSign,
    assets: &mut Assets3d,
) {
    const WIDTH: f32 = CHEVRON.x;
    const HEIGHT: f32 = CHEVRON.y;
    const LIFT: f32 = 1.0;
    let index = track.index_at(chevron.along);
    let lateral = chevron.side.sign() * (WALL_DISTANCE + 2.4);
    let point = track.offset_point(index, lateral);
    let base = terrain.height(point);
    let (_, heading) = track.pose_at(index);
    let turn = chevron.side.sign() * 0.4;
    let image = chevron_image(chevron);
    let mut panel = MeshBuilder::default();
    panel.quad(
        [
            (Vec3::new(-WIDTH / 2.0, LIFT, 0.0), Vec2::new(0.0, 1.0)),
            (Vec3::new(WIDTH / 2.0, LIFT, 0.0), Vec2::new(1.0, 1.0)),
            (
                Vec3::new(WIDTH / 2.0, LIFT + HEIGHT, 0.0),
                Vec2::new(1.0, 0.0),
            ),
            (Vec3::new(-WIDTH / 2.0, LIFT + HEIGHT, 0.0), Vec2::ZERO),
        ],
        Vec3::Z,
        Color::WHITE,
    );
    let mut back = MeshBuilder::default();
    for x in [-WIDTH / 3.0, WIDTH / 3.0] {
        back.beam(
            Vec3::new(x, -0.6, -0.15),
            Vec3::new(x, LIFT + HEIGHT * 0.8, -0.15),
            0.15,
            0.15,
            Color::srgb(0.5, 0.52, 0.55),
        );
    }
    world.spawn((
        Transform::from_xyz(point.x, base, point.y)
            .with_rotation(Quat::from_rotation_y(heading + turn)),
        Visibility::default(),
        children![
            (
                Mesh3d(assets.meshes.add(panel.build())),
                MeshMaterial3d(assets.materials.add(StandardMaterial {
                    base_color_texture: Some(assets.images.add(image)),
                    perceptual_roughness: 0.5,
                    ..default()
                })),
            ),
            (
                Mesh3d(assets.meshes.add(back.build())),
                MeshMaterial3d(assets.materials.add(StandardMaterial {
                    perceptual_roughness: 0.6,
                    ..default()
                })),
            ),
        ],
    ));
}

/// Cartel indicador de distancia a curva (100 m, 50 m) antes de frenadas fuertes.
fn spawn_brake_marker(
    world: &mut ChildSpawnerCommands,
    track: &Track,
    terrain: &Terrain,
    marker: &BrakeMarker,
    assets: &mut Assets3d,
) {
    const WIDTH: f32 = BRAKE_MARKER.x;
    const HEIGHT: f32 = BRAKE_MARKER.y;
    const LIFT: f32 = 0.9;
    let index = track.index_at(marker.along);
    let lateral = marker.side.sign() * (WALL_DISTANCE + 2.0);
    let point = track.offset_point(index, lateral);
    let base = terrain.height(point);
    let (_, heading) = track.pose_at(index);
    let turn = marker.side.sign() * 0.35;
    let image = brake_marker_image(marker);
    let mut panel = MeshBuilder::default();
    panel.quad(
        [
            (Vec3::new(-WIDTH / 2.0, LIFT, 0.0), Vec2::new(0.0, 1.0)),
            (Vec3::new(WIDTH / 2.0, LIFT, 0.0), Vec2::new(1.0, 1.0)),
            (
                Vec3::new(WIDTH / 2.0, LIFT + HEIGHT, 0.0),
                Vec2::new(1.0, 0.0),
            ),
            (Vec3::new(-WIDTH / 2.0, LIFT + HEIGHT, 0.0), Vec2::ZERO),
        ],
        Vec3::Z,
        Color::WHITE,
    );
    let mut back = MeshBuilder::default();
    for x in [-WIDTH / 4.0, WIDTH / 4.0] {
        back.beam(
            Vec3::new(x, -0.6, -0.12),
            Vec3::new(x, LIFT + HEIGHT * 0.8, -0.12),
            0.12,
            0.12,
            Color::srgb(0.45, 0.48, 0.5),
        );
    }
    world.spawn((
        Transform::from_xyz(point.x, base, point.y)
            .with_rotation(Quat::from_rotation_y(heading + turn)),
        Visibility::default(),
        children![
            (
                Mesh3d(assets.meshes.add(panel.build())),
                MeshMaterial3d(assets.materials.add(StandardMaterial {
                    base_color_texture: Some(assets.images.add(image)),
                    perceptual_roughness: 0.5,
                    ..default()
                })),
            ),
            (
                Mesh3d(assets.meshes.add(back.build())),
                MeshMaterial3d(assets.materials.add(StandardMaterial {
                    perceptual_roughness: 0.6,
                    ..default()
                })),
            ),
        ],
    ));
}

#[cfg(any(test, feature = "testing"))]
pub mod tests {
    use super::*;
    use bevy::mesh::VertexAttributeValues;

    /// The height of the highest upward-facing triangle of `mesh` over
    /// `point` (x and z), if any.
    fn top_at(mesh: &Mesh, point: Vec2) -> Option<f32> {
        top_under(mesh, Vec3::new(point.x, f32::MAX, point.y))
    }

    /// The same, of what of it is lower than `under`.
    fn top_under(mesh: &Mesh, under: Vec3) -> Option<f32> {
        let point = under.xz();
        let Some(VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            return None;
        };
        let indices: Vec<usize> = mesh.indices()?.iter().collect();
        indices
            .chunks(3)
            .filter_map(|triangle| {
                let [a, b, c] = [0, 1, 2].map(|n| Vec3::from(positions[triangle[n]]));
                let normal = (b - a).cross(c - a).normalize_or_zero();
                if normal.y < 0.5 {
                    return None;
                }
                // Barycentric coordinates of the point in the triangle, seen
                // from above.
                let flat = |v: Vec3| Vec2::new(v.x, v.z);
                let (a2, b2, c2) = (flat(a), flat(b), flat(c));
                let area = (b2 - a2).perp_dot(c2 - a2);
                let u = (b2 - point).perp_dot(c2 - point) / area;
                let v = (c2 - point).perp_dot(a2 - point) / area;
                let w = 1.0 - u - v;
                (u >= 0.0 && v >= 0.0 && w >= 0.0).then_some(a.y * u + b.y * v + c.y * w)
            })
            .filter(|&top| top < under.y)
            .reduce(f32::max)
    }

    pub fn a_tunnels_top_is_in_flower_where_the_fields_round_it_are_on(
        circuits: &'static crate::circuits::Circuits,
        name: &str,
    ) {
        let circuit = circuits.named(name);
        let track = Track::new(&circuit.layout);
        let terrain = Terrain::new(&track, &circuit.scenery);
        for (number, tunnel) in circuit.scenery.tunnels.iter().enumerate() {
            let roof = terrain.roof_over(number).expect("the land goes on over it");
            // Its gentle top is grass in flower, as the hill round it,
            // not a strip of lawn over it.
            let mut flowered = 0;
            for index in indices(&track, *tunnel, track.lap_length()) {
                for lateral in [-12.0, -6.0, 0.0, 6.0, 12.0] {
                    let at = track.offset_point(index, lateral);
                    if let Some(kind) = roof.flowers_drawn(at) {
                        flowered += usize::from(terrain.field_flowers(at) == Some(kind));
                    }
                }
            }
            assert!(flowered > 50, "{flowered} places in flower");
        }
    }

    /// The land goes on over a tunnel (see [`super::super::roofs`]) clear of
    /// its ceiling, and from the ground on either side of it with no step.
    pub fn the_land_goes_on_over_a_tunnel_with_no_step_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        let (mut checked, mut crossed) = (0, 0);
        for circuit in circuits.iter() {
            let track = Track::new(&circuit.layout);
            if circuit.scenery.tunnels.is_empty() {
                continue;
            }
            let terrain = Terrain::new(&track, &circuit.scenery);
            for (number, tunnel) in circuit.scenery.tunnels.iter().enumerate() {
                let Some(roof) = terrain.roof_over(number) else {
                    continue;
                };
                checked += 1;
                for index in indices(&track, *tunnel, track.lap_length()) {
                    let road = track.surface_point(index, 0.0).y;
                    for lateral in -12..=12 {
                        let at = track.offset_point(index, lateral as f32);
                        let over = roof.height_drawn(at) - road;
                        assert!(
                            over > TUNNEL_HEIGHT + 1.0,
                            "{}: {over:.1} m over the road at {index}, {lateral}",
                            circuit.name
                        );
                        // Where another road passes over it, never through
                        // that road, and close under it.
                        let first = track.index_at(tunnel.from);
                        let count = indices(&track, *tunnel, track.lap_length()).len() - 1;
                        let above = passing_over(&track, first, count, at, road);
                        if let Some(above) = above.filter(|over| over.distance < WALL_DISTANCE) {
                            let under = track.height_beside(&above) - roof.height_drawn(at);
                            assert!(
                                (0.02..1.2).contains(&under),
                                "{}: {under:.2} m under the road over it, at {index}, {lateral}",
                                circuit.name
                            );
                            crossed += 1;
                        }
                    }
                    for side in [-1.0, 1.0] {
                        let at = track.offset_point(index, side * (TUNNEL_SHELL + 5.5));
                        let step = roof.height_drawn(at) - terrain.height_drawn(at);
                        assert!(
                            step.abs() < 0.02,
                            "{}: a step of {step:.2} m at {index}",
                            circuit.name
                        );
                    }
                }
            }
        }
        assert!(
            checked > 0 && crossed > 0,
            "{checked} tunnels, {crossed} points"
        );
    }

    pub fn concrete_bridges_have_a_deck_out_to_the_walls_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        let mut checked = 0;
        for circuit in circuits.iter() {
            let scenery = &circuit.scenery;
            if !scenery.bridges.iter().any(|bridge| !bridge.style.wooden()) {
                continue;
            }
            let track = Track::new(&circuit.layout);
            let terrain = Terrain::new(&track, scenery);
            let lap = track.lap_length();
            for bridge in scenery.bridges {
                let indices = indices(&track, bridge.span, lap);
                let (deck, _) = match bridge.style {
                    BridgeStyle::Wooden
                    | BridgeStyle::OldWooden
                    | BridgeStyle::SlotTrack
                    | BridgeStyle::OrangeTrack
                    | BridgeStyle::Tube
                    | BridgeStyle::Water
                    | BridgeStyle::Aloft
                    | BridgeStyle::Slide => continue,
                    BridgeStyle::RedArches => bridge_meshes(&track, &terrain, &indices),
                    BridgeStyle::Truss => truss_bridge_meshes(&track, &terrain, &indices),
                    BridgeStyle::Skyway => skyway_meshes(&track, &terrain, &indices),
                    BridgeStyle::Basalt => basalt_meshes(&track, &terrain, &indices),
                    BridgeStyle::Staging | BridgeStyle::Deck => (
                        concrete_deck(&track, &terrain, &indices, &[]).build(),
                        MeshBuilder::default().build(),
                    ),
                    BridgeStyle::Viaduct => viaduct_meshes(&track, &terrain, &indices),
                    BridgeStyle::Rampart => (
                        rampart::deck(&track, &indices),
                        Mesh::from(Cuboid::default()),
                    ),
                    // A dam's crest is the dam's own concrete.
                    BridgeStyle::Dam => {
                        let dam = scenery
                            .dams
                            .iter()
                            .find(|dam| dam.crest == bridge.span)
                            .expect("a dam's crest is a dam's");
                        (
                            super::super::dam::dam_mesh(&track, &terrain, dam),
                            Mesh::from(Cuboid::default()),
                        )
                    }
                };
                let middle = indices[indices.len() / 2];
                // From the asphalt's edge out to the walls, which close in
                // where the road over it is narrow.
                let beside = track.half_width_at(middle);
                let by_the_wall = track.wall_at(middle) - 0.3;
                for lateral in [-by_the_wall, -beside, beside, by_the_wall] {
                    let road = track.surface_point(middle, lateral);
                    // (Not the beam over it between a skyway's masts.)
                    let top = top_under(&deck, road + 5.0 * Vec3::Y).unwrap_or_else(|| {
                        panic!("{}: a hole {lateral} m from the centre", circuit.name)
                    });
                    assert!((top - road.y).abs() < 0.1, "{top} {}", road.y);
                    checked += 1;
                }
                // A causeway of basalt: nothing over it, and no column on a
                // road that passes under it.
                if bridge.style == BridgeStyle::Basalt {
                    let first = track.surface_point(indices[0], 0.0).y;
                    let highest =
                        top_under(&deck, track.surface_point(middle, 0.0) + 60.0 * Vec3::Y);
                    assert!(highest.is_none_or(|y| y < first + 1.0), "{highest:?}");
                    let near = |i: usize| {
                        let at = track.surface_point(i, 0.0).xz();
                        (indices.iter().step_by(8))
                            .any(|&k| track.surface_point(k, 0.0).xz().distance(at) < 40.0)
                    };
                    let others = (0..track.sample_count()).filter(|i| !indices.contains(i));
                    for i in others.filter(|&i| near(i)) {
                        // (Not where the causeway itself begins or ends.)
                        if track.surface_point(i, 0.0).y > first - 15.0 {
                            continue;
                        }
                        for lateral in [-by_the_wall, 0.0, by_the_wall] {
                            let under = track.surface_point(i, lateral);
                            let over = top_under(&deck, under + 5.0 * Vec3::Y);
                            assert!(over.is_none(), "a column at {under}");
                        }
                    }
                }
            }
        }
        assert!(checked > 0, "some circuit has a concrete bridge");
    }

    #[test]
    fn a_wooden_bridge_s_planks_go_on_to_where_the_asphalt_begins_again() {
        for circuit in crate::testing::DEMO.iter() {
            let track = Track::new(&circuit.layout);
            let lap = track.lap_length();
            let span = crate::world::scenery::span(100.0, 160.0);
            let bare = indices(&track, span, lap);
            let planks = decked(&track, &bare);
            assert_eq!(planks.len(), bare.len() + 1);
            let after = *planks.last().unwrap();
            assert!(!span.contains(after as f32 * track.step_length(), lap));
            // And across the finish line.
            let last = track.sample_count() - 1;
            assert_eq!(decked(&track, &[last]), [last, 0]);
        }
    }
}
