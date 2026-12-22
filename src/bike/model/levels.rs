//! The bikes and their riders lighter far from the cameras (levels of
//! detail): each of the heavy meshes of a bike made elsewhere (with Meshy)
//! and of its rider, its round tyres too, has two lighter versions, the
//! same shape with a quarter and a twelfth of its triangles (made with the
//! simplifier the props use, keeping each corner's texture, and a rider's
//! bones), drawn from [`LEVEL_DISTANCES`] away from the nearest camera.
//! A bike's model has some 40,000 triangles, drawn in the main pass and in
//! each of the sun's shadow cascades: seven rivals far off cost as much as
//! a circuit's ground.
//!
//! They are made on another thread the first time a bike that has them is
//! spawned (on the grid, as a race is set up), so the game starts as fast
//! as it did; until they are ready, the bike is drawn whole. Each mesh once,
//! however many bikes share it. Options > Graphics > Advanced > Lighter far
//! bikes (on); off, every bike is drawn whole.

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};

use crate::settings::Settings;
use crate::world::{level_at, simplify_textured};

/// How many meshes each piece has: the full one and two lighter.
pub const LEVELS: usize = 3;
/// The share of a piece's triangles each lighter mesh keeps, and the fewest
/// it keeps (a piece with as few or fewer is drawn whole).
const LIGHTER: [(usize, usize); LEVELS - 1] = [(4, 64), (12, 32)];
/// How far from the nearest camera (m) a bike is drawn with each lighter
/// mesh: a bike (about 2 m long, 1.3 m high with its rider) is about 140
/// pixels high from the first on a full screen of 1080, and 55 from the
/// second. The rider's own, a few metres ahead of their camera, stays whole.
pub const LEVEL_DISTANCES: [f32; LEVELS - 1] = [12.0, 30.0];

/// A piece of a bike drawn lighter far away: its full mesh, and the level
/// it is drawn at (0, the full one, to [`LEVELS`] - 1).
#[derive(Component, Clone, Debug)]
pub struct BikeLevels {
    full: Handle<Mesh>,
    level: usize,
}

impl BikeLevels {
    pub fn new(full: Handle<Mesh>) -> Self {
        Self { full, level: 0 }
    }

    /// Which of its meshes it is drawn with.
    pub fn level(&self) -> usize {
        self.level
    }
}

/// The lighter meshes of the bikes' pieces, by their full one's: those made,
/// and those being made.
#[derive(Resource, Default)]
pub struct LighterBikes {
    made: HashMap<AssetId<Mesh>, [Handle<Mesh>; LEVELS - 1]>,
    making: HashMap<AssetId<Mesh>, Task<[Mesh; LEVELS - 1]>>,
}

impl LighterBikes {
    /// The mesh of `full` to draw at `level`, if it is ready.
    fn mesh(&self, full: &Handle<Mesh>, level: usize) -> Option<Handle<Mesh>> {
        match level {
            0 => Some(full.clone()),
            level => self
                .made
                .get(&full.id())
                .map(|lighter| lighter[level - 1].clone()),
        }
    }
}

/// The lighter meshes of `full` (see [`LIGHTER`]): the full one again where
/// it would not be lighter. A rider's keep their bones, and the box their
/// bones may move them in is worked out again.
pub fn lighter(full: &Mesh) -> [Mesh; LEVELS - 1] {
    let triangles = full
        .indices()
        .map_or_else(|| full.count_vertices(), |indices| indices.len())
        / 3;
    LIGHTER.map(|(share, fewest)| {
        let target = (triangles / share).max(fewest);
        if target >= triangles {
            return full.clone();
        }
        let mut mesh = simplify_textured(full, target);
        mesh.asset_usage = RenderAssetUsages::default();
        if mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX).is_some() {
            mesh = mesh
                .with_generated_skinned_mesh_bounds()
                .unwrap_or_else(|_| full.clone());
        }
        mesh
    })
}

/// The lighter meshes of each new piece's full one begun on another thread
/// (each once), and those finished put in with the rest.
pub fn make_lighter_bikes(
    mut lighter_bikes: ResMut<LighterBikes>,
    mut meshes: ResMut<Assets<Mesh>>,
    new: Query<&BikeLevels, Added<BikeLevels>>,
) {
    let lighter_bikes = &mut *lighter_bikes;
    for levels in &new {
        let id = levels.full.id();
        if lighter_bikes.made.contains_key(&id) || lighter_bikes.making.contains_key(&id) {
            continue;
        }
        let Some(full) = meshes.get(id).cloned() else {
            continue;
        };
        let task = AsyncComputeTaskPool::get().spawn(async move { lighter(&full) });
        lighter_bikes.making.insert(id, task);
    }
    if lighter_bikes.making.is_empty() {
        return;
    }
    let done: Vec<(AssetId<Mesh>, [Mesh; LEVELS - 1])> = lighter_bikes
        .making
        .iter_mut()
        .filter_map(|(id, task)| block_on(poll_once(task)).map(|made| (*id, made)))
        .collect();
    for (id, made) in done {
        lighter_bikes.making.remove(&id);
        lighter_bikes
            .made
            .insert(id, made.map(|mesh| meshes.add(mesh)));
    }
}

/// The bikes' pieces in view with the mesh their distance from the nearest
/// camera calls for (see [`LEVEL_DISTANCES`]): each on its own, so a rider
/// thrown off is drawn as near as they are; all whole with Options >
/// Graphics > Lighter far bikes off.
pub fn dress_bikes(
    settings: Option<Res<Settings>>,
    lighter_bikes: Res<LighterBikes>,
    cameras: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut pieces: Query<(
        &mut BikeLevels,
        &GlobalTransform,
        &InheritedVisibility,
        &mut Mesh3d,
    )>,
) {
    let lighter = settings
        .as_deref()
        .is_none_or(|settings| settings.lighter_far_bikes);
    let eyes: Vec<Vec3> = cameras
        .iter()
        .filter(|(camera, _)| camera.is_active)
        .map(|(_, transform)| transform.translation())
        .collect();
    for (mut levels, transform, visible, mut mesh) in &mut pieces {
        if !visible.get() || (!lighter && levels.level == 0) {
            continue;
        }
        let level = if !lighter {
            0
        } else if eyes.is_empty() {
            levels.level
        } else {
            let at = transform.translation();
            let distance = eyes
                .iter()
                .map(|eye| eye.distance(at))
                .fold(f32::MAX, f32::min);
            level_at(distance, levels.level, &LEVEL_DISTANCES)
        };
        if level == levels.level {
            continue;
        }
        if let Some(drawn) = lighter_bikes.mesh(&levels.full, level) {
            levels.level = level;
            mesh.0 = drawn;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::camera::primitives::MeshAabb;
    use bevy::tasks::TaskPool;

    fn triangles(mesh: &Mesh) -> usize {
        mesh.indices().map_or(0, |indices| indices.len() / 3)
    }

    /// A tyre, as the round ones are made.
    fn tyre() -> Mesh {
        let mut mesh = super::super::tyre::mesh(0.3, 0.09, super::super::tyre::Compound::Medium);
        mesh.asset_usage = RenderAssetUsages::default();
        mesh
    }

    #[test]
    fn a_heavy_piece_has_a_quarter_and_a_twelfth_of_its_triangles() {
        let full = tyre();
        let whole = triangles(&full);
        assert!(whole > 3000, "{whole}");
        let [first, second] = lighter(&full);
        assert!(triangles(&first) <= whole / 4, "{}", triangles(&first));
        assert!(triangles(&second) <= whole / 12, "{}", triangles(&second));
        assert!(triangles(&second) > 0);
        // As big as it was.
        let size = |mesh: &Mesh| mesh.compute_aabb().unwrap().half_extents;
        assert!((size(&first) - size(&full)).abs().max_element() < 0.02);
        // Still drawn with its texture.
        assert!(first.attribute(Mesh::ATTRIBUTE_UV_0).is_some());
    }

    #[test]
    fn a_light_piece_stays_whole() {
        let full = Mesh::from(Cuboid::default());
        for mesh in lighter(&full) {
            assert_eq!(triangles(&mesh), triangles(&full));
        }
    }

    /// An app with a camera at the origin, a bike's piece `distance` m
    /// ahead of it, and the setting `on`.
    fn app(on: bool) -> (App, Entity) {
        AsyncComputeTaskPool::get_or_init(TaskPool::default);
        let mut app = App::new();
        app.insert_resource(Settings {
            lighter_far_bikes: on,
            ..default()
        })
        .init_resource::<Assets<Mesh>>()
        .init_resource::<LighterBikes>()
        .add_systems(Update, (make_lighter_bikes, dress_bikes).chain());
        app.world_mut().spawn((
            Camera::default(),
            Camera3d::default(),
            GlobalTransform::IDENTITY,
        ));
        let full = app.world_mut().resource_mut::<Assets<Mesh>>().add(tyre());
        let piece = app
            .world_mut()
            .spawn((
                BikeLevels::new(full.clone()),
                Mesh3d(full),
                GlobalTransform::from_xyz(0.0, 0.0, -5.0),
                InheritedVisibility::VISIBLE,
            ))
            .id();
        (app, piece)
    }

    /// Updates `app` until its lighter meshes are made (at most a while).
    fn until_made(app: &mut App) {
        for _ in 0..2000 {
            app.update();
            if app.world().resource::<LighterBikes>().making.is_empty() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the lighter meshes were not made");
    }

    fn put(app: &mut App, piece: Entity, distance: f32) -> usize {
        app.world_mut()
            .entity_mut(piece)
            .insert(GlobalTransform::from_xyz(0.0, 0.0, -distance));
        app.update();
        app.world().get::<BikeLevels>(piece).unwrap().level()
    }

    #[test]
    fn a_bike_is_drawn_lighter_the_further_from_the_camera() {
        let (mut app, piece) = app(true);
        until_made(&mut app);
        assert_eq!(app.world().resource::<LighterBikes>().made.len(), 1);
        assert_eq!(put(&mut app, piece, 5.0), 0);
        assert_eq!(put(&mut app, piece, 20.0), 1);
        assert_eq!(put(&mut app, piece, 50.0), 2);
        // Back a little, still the lightest; nearer, whole again.
        assert_eq!(put(&mut app, piece, 28.0), 2);
        assert_eq!(put(&mut app, piece, 3.0), 0);
        let full = app.world().get::<BikeLevels>(piece).unwrap().full.clone();
        assert_eq!(app.world().get::<Mesh3d>(piece).unwrap().0, full);
    }

    #[test]
    fn with_the_setting_off_every_bike_is_drawn_whole() {
        let (mut app, piece) = app(false);
        until_made(&mut app);
        assert_eq!(put(&mut app, piece, 50.0), 0);
        app.world_mut().resource_mut::<Settings>().lighter_far_bikes = true;
        assert_eq!(put(&mut app, piece, 50.0), 2);
        app.world_mut().resource_mut::<Settings>().lighter_far_bikes = false;
        assert_eq!(put(&mut app, piece, 50.0), 0);
    }
}
