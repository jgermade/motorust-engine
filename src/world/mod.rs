//! El mundo alrededor de la carretera: el terreno, la carretera con lo que
//! la bordea y el decorado de la pista elegida ([`crate::circuits`]), bajo
//! un cielo de verano. Al cambiar de pista se vuelve a construir.

pub(crate) mod afloat;
mod aurora;
mod boosters;
pub mod cavern;
pub mod clouds;
pub mod dam;
pub mod deep;
pub mod detail;
pub mod dunes;
pub mod flowers;
mod foliage;
pub mod hours;
mod lamps;
pub mod landmarks;
pub mod lava;
mod lawn;
pub mod lettering;
pub mod loading;
mod lod;
mod lost_suns;
pub mod mirror;
pub mod mountains;
mod peak;
pub mod petals;
pub mod portals;
pub mod prop_pack;
pub mod props;
pub mod quads;
pub mod realm;
pub mod relief;
pub mod road;
mod roofs;
pub mod scenery;
pub mod sculpt;
pub mod sea;
mod shadow_fade;
pub mod shoulders;
pub mod sky;
pub mod sprites;
mod steady_shadows;
pub mod structures;
pub mod terrain;
pub mod textures;
pub mod themes;
pub mod trees;
pub mod tufts;
pub mod waters;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bevy::asset::embedded_asset;
use bevy::camera::primitives::MeshAabb;
use bevy::pbr::PbrPlugin;
use bevy::{
    camera::visibility::{NoFrustumCulling, VisibilitySystems},
    light::NotShadowCaster,
    prelude::*,
    transform::TransformSystems,
};

use crate::circuits::reload::CircuitsReloaded;
use crate::circuits::{Circuit, Circuits, CurrentCircuit};
use crate::settings::Settings;
use crate::track::{Surface, Track};
pub use loading::CircuitLoading;
// For what a game paints with gaps in it (leaves).
pub use foliage::{ALPHA_CUTOFF, keep_coverage};
use loading::Pace;
// For the benchmark, which leaves the ground out of the shadows for a turn.
pub use lod::{level_at, simplify_textured};
#[cfg(not(target_arch = "wasm32"))]
pub use terrain::GroundPiece;
#[cfg(any(test, feature = "testing"))]
pub use terrain::is_earth_realm;
pub use textures::generate_mipmaps;
pub use trees::Dressed;

pub struct WorldPlugin;

impl Plugin for WorldPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "sea.wgsl");
        embedded_asset!(app, "lava.wgsl");
        embedded_asset!(app, "clouds.wgsl");
        embedded_asset!(app, "deep.wgsl");
        embedded_asset!(app, "mirror.wgsl");
        embedded_asset!(app, "grid.wgsl");
        // Without the renderer (in the tests), the sea's and the mirroring
        // water's materials are only assets.
        if app.is_plugin_added::<PbrPlugin>() {
            app.add_plugins((
                MaterialPlugin::<sea::SeaMaterial>::default(),
                MaterialPlugin::<lava::LavaMaterial>::default(),
                MaterialPlugin::<clouds::CloudMaterial>::default(),
                MaterialPlugin::<deep::SurfaceMaterial>::default(),
                MaterialPlugin::<mirror::MirrorMaterial>::default(),
                MaterialPlugin::<sea::GridMaterial>::default(),
            ));
        } else {
            app.init_asset::<sea::SeaMaterial>()
                .init_asset::<lava::LavaMaterial>()
                .init_asset::<clouds::CloudMaterial>()
                .init_asset::<deep::SurfaceMaterial>()
                .init_asset::<mirror::MirrorMaterial>()
                .init_asset::<sea::GridMaterial>();
        }
        // The modelled trees, if the content has them (a game's: the
        // engine's own has none, and plants the classic ones).
        if crate::content::try_file("models/trees/trees.bin").is_ok() {
            app.init_resource::<trees::ModelledTrees>();
        }
        // The circuits, read from their files once, as the game starts (or
        // those the app was given: a test's).
        let circuits = app
            .world()
            .get_resource::<Circuits>()
            .copied()
            .unwrap_or_else(Circuits::load);
        // The records saved under a circuit's former names, under its own.
        if let Some(mut settings) = app.world_mut().get_resource_mut::<Settings>() {
            settings.records.take_former(&circuits);
        }
        let current = CurrentCircuit::default();
        app.add_plugins((
            lamps::LampsPlugin,
            detail::DetailPlugin,
            shadow_fade::ShadowFadePlugin,
            steady_shadows::SteadyShadowsPlugin,
            lost_suns::LostSunsPlugin,
            realm::RealmPlugin,
            hours::HoursPlugin,
            relief::ReliefPlugin,
            lawn::LawnPlugin,
            sprites::SpritesPlugin,
            loading::LoadingPlugin,
        ));
        // In a desktop development build, read again when their files
        // change on the disk.
        #[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
        app.init_resource::<crate::circuits::reload::Watch>()
            .add_systems(
                PreUpdate,
                crate::circuits::reload::watch.before(loading::forget_reloaded_circuits),
            );
        app.insert_resource(circuits)
            .insert_resource(current)
            .insert_resource(Track::new(&circuits.get(current).layout))
            .init_resource::<Roadsides>()
            .init_resource::<BuiltTerrains>()
            .init_resource::<textures::WorldTextures>()
            .init_resource::<prop_pack::PropPacks>()
            .init_resource::<Sea>()
            .add_systems(Startup, (build_world, sky::spawn_sky, spawn_sun))
            .add_message::<CircuitsReloaded>()
            .add_systems(
                Update,
                (
                    landmarks::spin,
                    landmarks::flow,
                    sky::drift_clouds,
                    aurora::drift_aurora,
                    (
                        sky::light_the_sky,
                        clouds::storm,
                        clouds::shelter,
                        deep::sink,
                        deep::drown,
                    )
                        .chain(),
                    portals::spin_portals,
                    prop_pack::turn_wheels,
                    petals::drift_petals,
                ),
            )
            .add_systems(
                PostUpdate,
                (
                    sea::dress_the_sea,
                    sky::follow_camera.before(TransformSystems::Propagate),
                    // With the trees where they are and whether they are
                    // seen, before what each camera sees is worked out.
                    trees::dress_trees
                        .after(TransformSystems::Propagate)
                        .after(VisibilitySystems::VisibilityPropagate)
                        .before(VisibilitySystems::CheckVisibility),
                    // So with the props.
                    prop_pack::dress_props
                        .after(TransformSystems::Propagate)
                        .after(VisibilitySystems::VisibilityPropagate)
                        .before(VisibilitySystems::CheckVisibility),
                ),
            );
    }
}

/// What lies beside the roads of each circuit built so far (see
/// [`Roadside`]), by its index in [`Circuits`]: it comes from the terrain,
/// which is only built once.
#[derive(Resource, Default)]
struct Roadsides(HashMap<usize, Roadside>);

/// What lies beside the roads of a circuit: where their solid edge is (see
/// [`Track::set_edges`]) and what their shoulders are made of (see
/// [`Track::set_shoulders`]).
#[derive(Clone)]
struct Roadside {
    edges: Vec<Vec<[f32; 2]>>,
    shoulders: Vec<Vec<[Surface; 2]>>,
    /// What the road itself is made of (see [`Track::set_road_surface`]).
    road: Surface,
}

impl Roadside {
    /// Gives the circuit's track what lies beside its roads.
    fn apply(&self, track: &mut Track) {
        track.set_edges(self.edges.clone());
        track.set_shoulders(self.shoulders.clone());
        track.set_road_surface(self.road);
    }
}

/// Cada circuito cargado tiene su entidad raíz con su índice en [`Circuits`].
#[derive(Component, Debug, PartialEq, Eq)]
pub struct WorldRoot(pub usize);

/// A circuit's world read again in the map editor, kept in sight while the
/// new one is built, and taken away once the new one is whole (its trees,
/// its grass), so that the editor is never left looking at nothing (see
/// [`forget_reloaded_circuits`] and [`spawn_prepared_circuit`]).
#[derive(Component, Debug)]
pub struct Superseded;

/// The mesh of the sea, the same for every circuit.
#[derive(Resource)]
struct Sea(Handle<Mesh>);

impl FromWorld for Sea {
    fn from_world(world: &mut World) -> Self {
        Self(world.resource_mut::<Assets<Mesh>>().add(sea::sea_mesh()))
    }
}

/// What can be worked out for a circuit away from the main thread, which
/// is most of the work, first: enough to show it (its track, its terrain
/// and the terrain's meshes, where its shore is and what lies beside its
/// roads, the roads, tunnels and bridges, the lakes, and the sea, mirroring
/// only the sky as yet). The rest comes after it ([`Rest`]). The entities
/// and assets are made on the main thread.
struct Prepared {
    basis: Basis,
    ground: Vec<terrain::GroundMesh>,
    shore_image: Image,
    /// The sea mirroring the sky, unless the track's sea is always the
    /// cartoon one: what stands round it is mapped with the rest.
    sea_mirror: Option<mirror::PreparedMirror>,
    /// The meshes of the roads, tunnels and bridges, with their materials.
    pieces: Vec<(Mesh, StandardMaterial)>,
    /// The lakes behind its dams, which mirror what stands round them.
    lakes: Vec<dam::PreparedLake>,
    /// The lamps of its tunnels and mine (see [`lamps`]).
    lamps: Vec<lamps::Lamp>,
    /// The lawn in flower, for each kind of flower the ground is drawn in.
    meadows: Vec<(scenery::FlowerKind, Image)>,
}

/// What the rest of a circuit is worked out from, kept from its first part
/// and shared with the work on the rest: which circuit, its track, its
/// terrain and its shore, and what lies beside its roads.
#[derive(Clone)]
struct Basis {
    index: usize,
    circuit: &'static Circuit,
    track: Arc<Track>,
    terrain: Arc<terrain::Terrain>,
    shore: Arc<sea::ShoreMap>,
    roadside: Roadside,
}

/// The rest of a circuit, worked out from its first part (see
/// [`Prepared`]): the sea's map of what stands round it, the grass beside
/// the roads, and where the trees and the flowers go (the houses and the
/// props are put in the world with them).
struct Rest {
    sea_mirror: Option<mirror::PreparedMirror>,
    /// Its grass beside the roads, drawn only near the camera.
    grass: Vec<tufts::GrassPiece>,
    trees: props::TreePlan,
    flowers: flowers::FlowerPlan,
}

/// A circuit worked out whole: its first part, its rest, and the packs of
/// props its themes place that were not loaded yet, by folder.
struct Whole {
    prepared: Prepared,
    rest: Rest,
    packs: Vec<(&'static str, prop_pack::ReadPack)>,
}

/// The whole of circuit `index`, unless it stops being wanted on the way
/// (see [`Pace`]); of the packs of props its themes place, those not
/// `loaded` yet too.
fn prepare_whole(
    circuits: Circuits,
    index: usize,
    textures: &textures::WorldTextures,
    loaded: &HashSet<&'static str>,
    pace: &Pace,
) -> Option<Whole> {
    // Bevy's clock, not the standard library's, which panics in the browser.
    let since = bevy::platform::time::Instant::now();
    let (prepared, packs) = pace.both(
        || prepare(circuits, index, textures, pace),
        || prop_pack::read_for(&circuits.at(index).scenery.themes, loaded, pace),
    );
    let prepared = prepared?;
    let first = since.elapsed().as_secs_f32();
    let rest = prepare_rest(&prepared.basis, textures, pace);
    pace.wanted()?;
    info!(
        "{} prepared in {:.2} s ({first:.2} its ground and roads) on {} threads",
        circuits.at(index).name,
        since.elapsed().as_secs_f32(),
        pace.threads(),
    );
    Some(Whole {
        prepared,
        rest,
        packs,
    })
}

/// The first part of circuit `index` (see [`Prepared`]).
fn prepare(
    circuits: Circuits,
    index: usize,
    textures: &textures::WorldTextures,
    pace: &Pace,
) -> Option<Prepared> {
    let circuit = circuits.at(index);
    let scenery = &circuit.scenery;
    let track = Track::new(&circuit.layout);
    let mut terrain = terrain::Terrain::on_threads(&track, scenery, pace.threads());
    terrain.paint_blocks(textures);
    pace.wanted()?;
    let (mut ground, (shore, shore_image, roadside, (mut pieces, lamps, tops))) = pace.both(
        || {
            if realm::splits(scenery) {
                realm_ground(&terrain, pace.threads())
            } else {
                terrain.meshes(pace.threads())
            }
        },
        || {
            let shore = sea::ShoreMap::new(&terrain, &track);
            let shore_image = shore.image();
            let roadside = Roadside {
                edges: terrain.track_edges(&track),
                shoulders: shoulders::track_shoulders(&track, &terrain, scenery),
                road: match scenery.paving {
                    scenery::Paving::Dirt(dust) => Surface::Trail(dust),
                    _ => Surface::Asphalt,
                },
            };
            let mut pieces = road::road_pieces(&track, &terrain, scenery, textures);
            let (structures, lamps, tops) =
                structures::structure_pieces(&track, &terrain, scenery, textures);
            pieces.extend(structures);
            (shore, shore_image, roadside, (pieces, lamps, tops))
        },
    );
    pace.wanted()?;
    // None left with nothing in it (a kerb of a colour this circuit never
    // paints, a wall of a style it never builds): Bevy would log an error
    // for each, finding no room made for it as it uploads it.
    pieces.retain(|(mesh, _)| mesh.count_vertices() > 0);
    ground.extend(tops);
    // The tangents of what is drawn with relief, here rather than on the
    // main thread as it is put in the world.
    for piece in &mut ground {
        // The blocks, drawn as voxels, have no texture.
        if piece.plain.is_some() {
            continue;
        }
        // The grass in flower has the lawn's.
        let texture = match piece.flowers {
            Some(_) => Some(&textures.grass),
            None => terrain::ground_look(piece.ground, terrain.soil(), textures).0,
        };
        if texture.is_some_and(|texture| textures.relief.of(texture).is_some()) {
            relief::add_tangents(&mut piece.mesh);
        }
    }
    for (mesh, material) in &mut pieces {
        if material
            .base_color_texture
            .as_ref()
            .is_some_and(|texture| textures.relief.of(texture).is_some())
        {
            relief::add_tangents(mesh);
        }
    }
    let lakes = dam::prepare_lakes(&track, &terrain, scenery, textures, pace.threads());
    let sea_mirror = scenery
        .mirrors()
        .then(|| mirror::sky_mirror(scenery, &sea::mirror_reach(&track)));
    let meadows = foliage::meadows(
        ground.iter().filter_map(|ground| ground.flowers),
        &textures.lawn,
    );
    structures::draw_signs(scenery, &track);
    Some(Prepared {
        basis: Basis {
            index,
            circuit,
            track: Arc::new(track),
            terrain: Arc::new(terrain),
            shore: Arc::new(shore),
            roadside,
        },
        ground,
        shore_image,
        sea_mirror,
        pieces,
        lakes,
        lamps,
        meadows,
    })
}

/// The ground of a circuit split between the Earth and the Moon (see
/// [`realm`]): each realm's own, and the land beyond its border drawn as
/// its own, each on its layers.
fn realm_ground(terrain: &terrain::Terrain, threads: usize) -> Vec<terrain::GroundMesh> {
    use realm::Realm;
    [Realm::Moon, Realm::Earth]
        .into_iter()
        .flat_map(|style| {
            [style, style.other()]
                .into_iter()
                .flat_map(move |side| terrain.meshes_as(threads, Some(style), Some(side)))
        })
        .collect()
}

/// The rest of a circuit whose first part is `basis` (see [`Rest`]).
fn prepare_rest(basis: &Basis, textures: &textures::WorldTextures, pace: &Pace) -> Rest {
    let scenery = &basis.circuit.scenery;
    let (track, terrain, shore) = (&*basis.track, &*basis.terrain, &*basis.shore);
    let (sea_mirror, (grass, trees, flowers)) = pace.both(
        || {
            scenery.mirrors().then(|| {
                mirror::prepare_mirror(
                    track,
                    terrain,
                    scenery,
                    textures,
                    &sea::mirror_reach(track),
                    &|at| shore.distance_at(at) < -sea::MIRROR_INLAND,
                    pace.threads(),
                )
            })
        },
        || {
            let grass = match tufts::grow_beside(scenery) {
                false => Vec::new(),
                true => tufts::tuft_pieces(
                    track,
                    terrain,
                    &basis.roadside.shoulders,
                    &basis.roadside.edges,
                    textures,
                ),
            };
            (
                grass,
                props::plan_trees(track, terrain, scenery),
                flowers::plan_flowers(track, terrain),
            )
        },
    );
    Rest {
        sea_mirror,
        grass,
        trees,
        flowers,
    }
}

/// The first circuit, whole, as the game starts.
fn build_world(
    mut commands: Commands,
    current: Res<CurrentCircuit>,
    mut track: ResMut<Track>,
    mut builder: Builder,
    mut roadsides: ResMut<Roadsides>,
) {
    let shown = put_whole(&mut commands, &mut builder, current.0, None);
    shown.apply(&mut track);
    roadsides.0.insert(current.0, shown);
}

/// Puts the whole of circuit `index` in the world now, in sight, as worked
/// out already in `whole` or here and now: what lies beside its roads.
fn put_whole(
    commands: &mut Commands,
    builder: &mut Builder,
    index: usize,
    whole: Option<Whole>,
) -> Roadside {
    let Whole {
        prepared,
        rest,
        packs,
    } = whole.unwrap_or_else(|| {
        prepare_whole(
            *builder.circuits,
            index,
            &builder.textures,
            &builder.packs.loaded(),
            &Pace::now(),
        )
        .expect("nothing stops it")
    });
    builder.put_packs(packs);
    let shown = build(commands, prepared, builder, Visibility::Inherited);
    let roadside = shown.basis.roadside.clone();
    finish(commands, shown, rest, builder);
    roadside
}

/// Lo que hace falta para construir el mundo.
#[derive(bevy::ecs::system::SystemParam)]
struct Builder<'w> {
    circuits: Res<'w, Circuits>,
    textures: Res<'w, textures::WorldTextures>,
    packs: ResMut<'w, prop_pack::PropPacks>,
    sea: Res<'w, Sea>,
    sea_materials: ResMut<'w, Assets<sea::SeaMaterial>>,
    lava_materials: ResMut<'w, Assets<lava::LavaMaterial>>,
    cloud_materials: ResMut<'w, Assets<clouds::CloudMaterial>>,
    surface_materials: ResMut<'w, Assets<deep::SurfaceMaterial>>,
    mirror_materials: ResMut<'w, Assets<mirror::MirrorMaterial>>,
    grid_materials: ResMut<'w, Assets<sea::GridMaterial>>,
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
    images: ResMut<'w, Assets<Image>>,
    relief: ResMut<'w, relief::SharedRelief>,
    built_terrains: ResMut<'w, BuiltTerrains>,
}

impl Builder<'_> {
    /// Makes the packs of props read on another thread the game's.
    fn put_packs(&mut self, packs: Vec<(&'static str, prop_pack::ReadPack)>) {
        self.packs.put(
            packs,
            &mut self.meshes,
            &mut self.images,
            &mut self.materials,
        );
    }
}

/// The terrain of each circuit put in the world whole, by its index in
/// [`Circuits`], in a development build: for the map editor to see how high
/// the ground is where it shapes it (see [`crate::editor`]).
#[derive(Resource, Default)]
pub struct BuiltTerrains(pub HashMap<usize, Arc<terrain::Terrain>>);

/// A circuit whose first part is in the world: where it is, the sea's
/// mirroring material (to be given what stands round it with the rest),
/// and what its rest is worked out and put in the world from.
struct Shown {
    root: Entity,
    sea_mirror: Option<Handle<mirror::MirrorMaterial>>,
    basis: Basis,
}

/// Puts the first part of a prepared circuit in the world (see
/// [`Prepared`]).
fn build(
    commands: &mut Commands,
    prepared: Prepared,
    builder: &mut Builder,
    visibility: Visibility,
) -> Shown {
    let Prepared {
        basis,
        ground,
        shore_image,
        sea_mirror,
        pieces,
        lakes,
        lamps,
        meadows,
    } = prepared;
    let meadows: Vec<_> = meadows
        .into_iter()
        .map(|(kind, meadow)| (kind, builder.images.add(meadow)))
        .collect();
    // The lawn in flower with the lawn's relief.
    for (_, meadow) in &meadows {
        builder.relief.share(meadow, &builder.textures.grass);
    }
    let shore_image = builder.images.add(shore_image);
    let scenery = &basis.circuit.scenery;
    let neon_grid = (scenery.sky == scenery::SkyStyle::Synthwave
        && scenery.water == scenery::Water::Sea)
        .then(|| {
            (
                builder.meshes.add(sea::grid_mesh(basis.track.centerline())),
                builder.grid_materials.add(sea::GridMaterial::new(
                    basis.track.centerline(),
                    sky::Palette::of(scenery.sky).sun_direction(),
                )),
            )
        });
    let cartoon_sea = basis.shore.material(shore_image, scenery.water);
    // A lake of lava in place of the sea.
    let lava_lake = (scenery.water == scenery::Water::Lava)
        .then(|| (builder.lava_materials).add(lava::LavaMaterial::lake(&cartoon_sea)));
    let cartoon_sea = builder.sea_materials.add(cartoon_sea);
    let cloud_sea = (scenery.water == scenery::Water::Clouds).then(|| {
        (
            builder.meshes.add(clouds::sea_mesh()),
            (builder.cloud_materials).add(clouds::CloudMaterial::sea(scenery.sky, &basis.track)),
        )
    });
    let surface = deep::Surface::over(&basis.track, scenery).map(|surface| {
        let material =
            deep::SurfaceMaterial::new(&surface, &basis.track, scenery.sky, &mut builder.images);
        deep::sheet(
            (builder.meshes).add(deep::surface_mesh(&surface, &basis.track)),
            builder.surface_materials.add(material),
        )
    });
    let lakes: Vec<_> = lakes
        .into_iter()
        .map(|lake| {
            let material = lake.mirror.into_material(&mut builder.images);
            (
                builder.meshes.add(lake.mesh),
                builder.mirror_materials.add(material),
            )
        })
        .collect();
    let sea_mirror = sea_mirror.map(|mirror| {
        let material = mirror.into_material(&mut builder.images);
        builder.mirror_materials.add(material)
    });
    let mut assets = Assets3d {
        textures: &builder.textures,
        packs: &builder.packs,
        flowers: None,
        occupied: Vec::new(),
        meshes: &mut builder.meshes,
        materials: &mut builder.materials,
        lava: &mut builder.lava_materials,
        clouds: &mut builder.cloud_materials,
        images: &mut builder.images,
        mirrored: Vec::new(),
        mirrored_leaves: Vec::new(),
    };
    let (track, terrain) = (&*basis.track, &*basis.terrain);
    let split = realm::splits(scenery);
    if crate::editor::available() {
        builder
            .built_terrains
            .0
            .insert(basis.index, Arc::clone(&basis.terrain));
    }
    let root = commands
        .spawn((
            WorldRoot(basis.index),
            lamps::Lamps {
                always: lamps,
                by_night: hours::street_lamps(&basis.track, &basis.terrain, scenery),
            },
            Transform::default(),
            visibility,
        ))
        .with_children(|world| {
            terrain::spawn_terrain(
                world,
                terrain,
                ground,
                &meadows,
                assets.textures,
                assets.meshes,
                assets.materials,
            );
            for (mesh, material) in lakes {
                world.spawn((Mesh3d(mesh), MeshMaterial3d(material), NotShadowCaster));
            }
            // What the themes put round it all (a room's walls and
            // ceiling, indoors).
            for (_, theme) in scenery.themes.iter() {
                theme.spawn_around(world, &mut assets);
            }
            for (mesh, material) in pieces {
                // What is see-through or glows (light, dust) casts no
                // shadow, nor what lamps do not light (the daylight out of
                // a shop's window, its own sun in its colours).
                let shadowless = matches!(material.alpha_mode, AlphaMode::Add | AlphaMode::Blend)
                    || material.unlit;
                let material = assets.materials.add(material);
                // On a split circuit, the part of each in each realm.
                let parts: Vec<_> = if split {
                    [realm::Realm::Earth, realm::Realm::Moon]
                        .into_iter()
                        .filter_map(|realm| {
                            realm::part_in(&mesh, realm).map(|part| (part, Some(realm.layers())))
                        })
                        .collect()
                } else {
                    vec![(mesh, None)]
                };
                for (mesh, layers) in parts {
                    let mut piece = world.spawn((
                        Mesh3d(assets.meshes.add(mesh)),
                        MeshMaterial3d(material.clone()),
                    ));
                    if shadowless {
                        piece.insert(NotShadowCaster);
                    }
                    if let Some(layers) = layers {
                        piece.insert(layers);
                    }
                }
            }
            let mut put_up = |world: &mut ChildSpawnerCommands| {
                road::spawn_gantries(world, track, scenery, &mut assets);
                structures::spawn_signs(world, track, terrain, scenery, &mut assets);
            };
            if split {
                world
                    .spawn((
                        realm::RealmScenery,
                        Transform::default(),
                        Visibility::default(),
                    ))
                    .with_children(|scenery| put_up(scenery));
            } else {
                put_up(world);
            }
            // The sea a circuit goes under has its surface over it.
            if let Some(surface) = surface {
                world.spawn(surface);
                return;
            }
            // The sea: the cartoon one at first, mirroring, if it should,
            // before it is first drawn (see `sea::dress_the_sea`).
            let sea_water = sea::SeaWater {
                cartoon: cartoon_sea,
                mirror: sea_mirror.clone(),
            };
            let mut sea = world.spawn((
                Mesh3d(builder.sea.0.clone()),
                Transform::from_xyz(0.0, terrain::SEA_LEVEL, 0.0),
            ));
            match (lava_lake, cloud_sea) {
                (Some(lava), _) => sea.insert(MeshMaterial3d(lava)),
                // (It goes with the camera, wherever its mesh is.)
                (_, Some((mesh, clouds))) => sea.insert((
                    Mesh3d(mesh),
                    MeshMaterial3d(clouds),
                    NoFrustumCulling,
                    NotShadowCaster,
                    clouds::CloudSea,
                )),
                _ => sea.insert((MeshMaterial3d(sea_water.cartoon.clone()), sea_water)),
            };
            // The Moon has no seas: on a split circuit, the sea is the
            // Earth's.
            if split {
                sea.insert(realm::Realm::Earth.layers());
            }
            // Under a sunset of the 80s, a light neon grid on the sea.
            if let Some(grid) = &neon_grid {
                world.spawn((
                    Mesh3d(grid.0.clone()),
                    MeshMaterial3d(grid.1.clone()),
                    Transform::from_xyz(0.0, terrain::SEA_LEVEL, 0.0),
                    bevy::light::NotShadowCaster,
                ));
            }
        })
        .id();
    Shown {
        root,
        sea_mirror,
        basis,
    }
}

/// Puts the rest of a circuit in the world, its first part there already
/// (see [`Rest`]): its grass, its houses, trees, props and flowers, and
/// then the sea's map of what stands round it, with them standing.
fn finish(commands: &mut Commands, shown: Shown, rest: Rest, builder: &mut Builder) {
    let Shown {
        root,
        sea_mirror,
        basis,
    } = shown;
    let Ok(mut world_root) = commands.get_entity(root) else {
        return;
    };
    let scenery = &basis.circuit.scenery;
    let split = realm::splits(scenery);
    let mut assets = Assets3d {
        textures: &builder.textures,
        packs: &builder.packs,
        flowers: None,
        occupied: Vec::new(),
        meshes: &mut builder.meshes,
        materials: &mut builder.materials,
        lava: &mut builder.lava_materials,
        clouds: &mut builder.cloud_materials,
        images: &mut builder.images,
        mirrored: Vec::new(),
        mirrored_leaves: Vec::new(),
    };
    world_root.with_children(|world| {
        for piece in rest.grass {
            let range = piece.range();
            // On a split circuit, the grass is drawn in the realm it grows
            // in: the Earth's, as the Moon has none.
            let layers = split.then(|| {
                piece
                    .mesh
                    .compute_aabb()
                    .map_or(realm::Realm::Earth, |aabb| {
                        realm::Realm::at(Vec2::new(aabb.center.x, aabb.center.z))
                    })
                    .layers()
            });
            let mut grass = world.spawn((
                Mesh3d(assets.meshes.add(piece.mesh)),
                MeshMaterial3d(assets.materials.add(piece.material)),
                range,
                NotShadowCaster,
            ));
            if let Some(layers) = layers {
                grass.insert(layers);
            }
        }
        let put_up = |world: &mut ChildSpawnerCommands| {
            props::spawn_props(
                world,
                &basis.track,
                &basis.terrain,
                scenery,
                &rest.trees,
                rest.flowers,
                &mut assets,
            );
        };
        // On a split circuit, each in the realm it stands in.
        if split {
            world
                .spawn((
                    realm::RealmScenery,
                    Transform::default(),
                    Visibility::default(),
                ))
                .with_children(put_up);
        } else {
            put_up(world);
        }
    });
    // The sea mirroring what stands round it too, now that it stands.
    if let (Some(handle), Some(mut mirror)) = (sea_mirror, rest.sea_mirror) {
        mirror.stand_up(&assets.mirrored, &assets.mirrored_leaves);
        let material = mirror.into_material(assets.images);
        if let Some(mut sea) = builder.mirror_materials.get_mut(&handle) {
            *sea = material;
        }
    }
}

/// Dónde guardar las mallas, los materiales y las imágenes del mundo.
pub struct Assets3d<'a> {
    pub textures: &'a textures::WorldTextures,
    /// The packs of props made with Meshy the themes place (see
    /// [`prop_pack`]).
    pub packs: &'a prop_pack::PropPacks,
    pub meshes: &'a mut Assets<Mesh>,
    pub materials: &'a mut Assets<StandardMaterial>,
    pub lava: &'a mut Assets<lava::LavaMaterial>,
    pub clouds: &'a mut Assets<clouds::CloudMaterial>,
    pub images: &'a mut Assets<Image>,
    /// Points over the surfaces of what is built round the water, and over
    /// the crowns of the trees in colour, as they are put in the world, for
    /// the sea to mirror (see [`mirror::PreparedMirror::stand_up`]).
    pub mirrored: Vec<mirror::MirrorPoint>,
    pub mirrored_leaves: Vec<mirror::MirrorPoint>,
    /// The circuit's fields of flowers, as they were prepared, while they
    /// are still to be put in the world: a theme puts them among its own,
    /// clear of what it put (see [`flowers::spawn_flowers`]), or the world
    /// does after the themes.
    pub flowers: Option<flowers::FlowerPlan>,
    /// The ground taken so far by what stands by the road, the themes' before
    /// this one, the houses and the landmarks among it, for a theme to keep
    /// what it puts everywhere (a wood) clear of the rest.
    pub occupied: Vec<props::Footprint>,
}

/// El sol, en el mismo sitio que en la foto del cielo, y la luz ambiente.
fn spawn_sun(mut commands: Commands) {
    commands.insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.75, 0.82, 1.0),
        brightness: 700.0,
        ..default()
    });
    let sun = sky::Palette::of(scenery::SkyStyle::Day).sun_direction();
    // (That of the Earth, where it has a sky of its own, comes with such a
    // circuit: see [`sky::light_the_sky`].)
    commands.spawn(sky::sunlight(sun));
}

#[cfg(any(test, feature = "testing"))]
pub mod tests {
    use super::*;
    use crate::menu::GameState;

    /// No circuit prepared has a mesh of its roads or structures with
    /// nothing in it: Bevy logs an error for each it uploads.
    pub fn no_piece_of_a_circuit_is_left_empty_on(circuits: &'static crate::circuits::Circuits) {
        let mut world = World::new();
        world.init_resource::<Assets<Image>>();
        let textures = textures::WorldTextures::from_world(&mut world);
        for index in 0..circuits.len() {
            let prepared = prepare(*circuits, index, &textures, &Pace::now()).expect("wanted");
            assert!(!prepared.pieces.is_empty());
            for (mesh, _) in &prepared.pieces {
                assert!(
                    mesh.count_vertices() > 0,
                    "an empty piece on circuit {index}"
                );
            }
        }
    }

    /// How long each circuit takes to be there, piece by piece (s): what can
    /// be worked out on other threads, and what the menus stop for.
    pub fn how_long_each_circuit_takes_on(circuits: &'static crate::circuits::Circuits) {
        use bevy::ecs::system::SystemState;
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_plugins(bevy::state::app::StatesPlugin)
            .add_plugins(bevy::asset::AssetPlugin::default())
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .init_asset::<Image>()
            .init_state::<GameState>()
            .insert_resource(*circuits)
            .add_plugins(WorldPlugin);
        app.update();
        let world = app.world_mut();
        let textures = world.resource::<textures::WorldTextures>().clone();
        println!(
            "{:24}{:>8}{:>8}{:>8}{:>8}",
            "", "work", "first", "rest", "MB"
        );
        for index in 0..circuits.len() {
            let mut state = SystemState::<(Commands, Builder)>::new(world);
            let mut times = [0.0; 3];
            let mut took = |k: usize, since: std::time::Instant| {
                times[k] = since.elapsed().as_secs_f32();
            };
            let there: HashSet<_> = world.resource::<Assets<Mesh>>().ids().collect();
            let loaded = world.resource::<prop_pack::PropPacks>().loaded();
            let since = std::time::Instant::now();
            let Whole {
                prepared,
                rest,
                packs,
            } = prepare_whole(*circuits, index, &textures, &loaded, &Pace::now()).expect("wanted");
            took(0, since);
            let since = std::time::Instant::now();
            let (mut commands, mut builder) = state.get_mut(world).expect("a builder");
            builder.put_packs(packs);
            let shown = build(&mut commands, prepared, &mut builder, Visibility::Hidden);
            state.apply(world);
            took(1, since);
            let since = std::time::Instant::now();
            let root = shown.root;
            let (mut commands, mut builder) = state.get_mut(world).expect("a builder");
            finish(&mut commands, shown, rest, &mut builder);
            state.apply(world);
            took(2, since);
            let bytes: usize = (world.resource::<Assets<Mesh>>().iter())
                .filter(|(id, _)| !there.contains(id))
                .map(|(_, mesh)| {
                    mesh.get_vertex_buffer_size()
                        + mesh.get_index_buffer_bytes().map_or(0, <[u8]>::len)
                })
                .sum();
            world.despawn(root);
            println!(
                "{:24}{:8.2}{:8.2}{:8.2}{:8}",
                circuits.at(index).name,
                times[0],
                times[1],
                times[2],
                bytes >> 20
            );
        }
    }

    #[test]
    fn no_piece_of_the_demo_is_left_empty() {
        no_piece_of_a_circuit_is_left_empty_on(&crate::testing::DEMO);
    }
}
