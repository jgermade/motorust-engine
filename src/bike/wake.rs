//! The water a bike that hovers rides over rises as it goes by: a crest
//! either side of it, opening from its nose as a boat's bow wave and foaming
//! along the top, and churned water between the two. The faster it goes, the
//! higher the crests and the longer the wake behind it, which spreads and
//! sinks back into the sea in a moment. Over lava the melt rises so, and
//! over a sea of clouds the clouds.
//!
//! Each bike has one mesh, made anew every frame from where it has been: so
//! the wake lies along the way it came, bends and all.

use std::collections::VecDeque;

use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::NoFrustumCulling,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    light::NotShadowCaster,
    mesh::Indices,
    prelude::*,
    render::render_resource::{Extent3d, PrimitiveTopology, TextureDimension, TextureFormat},
};

use super::{BikeState, DespawnOnExit, GameState};
use crate::circuits::{Circuits, CurrentCircuit};
use crate::geometry::{fbm, forward, random01, smoothstep};
use crate::track::{Surface, Track};
use crate::world::generate_mipmaps;
use crate::world::scenery::Water;

/// How fast a bike must go for the water to rise at all, and from what speed
/// on it rises no more (m/s); and how high it does then (m).
const SPEEDS: (f32, f32) = (6.0, 150.0);
const HIGHEST: f32 = 1.25;
/// How long the wake takes to sink back (s), slow and fast.
const LIFE: (f32, f32) = (0.7, 1.4);
/// How far ahead of the middle of the bike the water begins to rise, and
/// over how much of the way it has risen (m): by where its rider sees it,
/// between the bike and the camera behind it.
const NOSE: f32 = 1.1;
const RISE: f32 = 4.2;
/// How far out from the bike's line the foot of a crest is at its nose (m),
/// how much further out for each metre behind it until it has risen, and how
/// fast it spreads from there on (m/s).
const OUT: f32 = 0.55;
const OPENS: f32 = 0.2;
const SPREADS: f32 = 2.6;
/// How wide a crest is (m), and how much wider it gets (m/s).
const WIDE: f32 = 0.95;
const WIDENS: f32 = 1.6;
/// How much higher or lower a crest is here and there, as a share of its
/// height.
const RAGGED: f32 = 0.3;
/// How far under the road's level the sea is (m): the crests come up from
/// there.
const FOOT: f32 = 0.25;
/// A mark of the way it came every so many metres, or at speed so many
/// seconds.
const SPACING: (f32, f32) = (1.2, 0.012);
/// Further than this from one mark to the next (m), it did not ride there.
const JUMP: f32 = 25.0;

/// How much of the way across and along the wake one repeat of its foam's
/// texture covers (m), and how wide the image is (px).
const FOAM_COVERS: Vec2 = Vec2::new(3.0, 9.0);
const FOAM_SIZE: u32 = 128;

/// Across a crest, from the bike's side out: how far out (as a share of its
/// width), how high (of its height), how thick (alpha) and how white.
const CREST: [(f32, f32, f32, f32); 6] = [
    (-0.45, 0.0, 0.1, 0.4),
    (-0.1, 0.5, 0.6, 0.35),
    (0.15, 1.0, 1.0, 1.0),
    (0.35, 0.86, 1.0, 0.6),
    (0.8, 0.36, 0.7, 0.15),
    (1.4, 0.0, 0.0, 0.1),
];
/// Between the two, in the middle: how high, how thick, how white.
const CHURNED: (f32, f32, f32) = (0.05, 0.3, 0.75);
/// The points across the whole of it.
const ACROSS: usize = 2 * CREST.len() + 1;

/// Where a bike has been on the water a moment ago.
#[derive(Clone, Copy, Debug)]
struct Mark {
    /// The middle of the bike, at the level of the road.
    at: Vec3,
    /// The way to its right.
    right: Vec3,
    speed: f32,
    /// How long ago it was there (s).
    age: f32,
    /// Whether it rode here from the mark before.
    joined: bool,
    /// How far it has come over the water so far (m).
    along: f32,
    /// Its own chance: how ragged the crests are here.
    seed: u32,
}

/// The way a bike came over the water, its newest mark first.
#[derive(Component, Default, Debug, Clone)]
pub struct Wake {
    marks: VecDeque<Mark>,
    count: u32,
    /// Whether it was on the water in the last frame.
    on: bool,
}

/// A point of a wake: where it is, its colour, and its place on the foam's
/// texture.
type Foam = (Vec3, LinearRgba, Vec2);

/// The mesh of the wake of the bike it names.
#[derive(Component)]
pub struct WakeMesh {
    bike: Entity,
}

pub struct WakePlugin;

impl Plugin for WakePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(GameState::Race), prepare_foam)
            .add_systems(
                Update,
                (follow_bikes, draw_wakes)
                    .chain()
                    .run_if(in_state(GameState::Race)),
            );
    }
}

/// How high the water rises beside a bike going at `speed` (m): not at all
/// at a standstill, and more and more the faster it goes.
fn height(speed: f32) -> f32 {
    let share = ((speed - SPEEDS.0) / (SPEEDS.1 - SPEEDS.0)).clamp(0.0, 1.0);
    HIGHEST * share.powf(0.8)
}

/// How long the wake of a bike going at `speed` lasts (s).
fn life(speed: f32) -> f32 {
    LIFE.0.lerp(LIFE.1, (speed / SPEEDS.1).clamp(0.0, 1.0))
}

/// How much of its height the wake has `behind` metres from the bike's nose,
/// `age` of its life ago (0 to 1): up at once, and sinking back.
fn standing(behind: f32, age: f32) -> f32 {
    smoothstep(0.0, RISE, behind) * (1.0 - age.clamp(0.0, 1.0)).powf(1.7)
}

/// The foam as it lies torn on the water: white and thick in streaks along
/// the way, blue and thin between them.
fn foam_image() -> Image {
    let mut data = Vec::with_capacity((FOAM_SIZE * FOAM_SIZE * 4) as usize);
    for y in 0..FOAM_SIZE {
        for x in 0..FOAM_SIZE {
            let p = (Vec2::new(x as f32, y as f32) + 0.5) / FOAM_SIZE as f32;
            let torn = smoothstep(0.38, 0.62, fbm(p * Vec2::new(10.0, 9.0) + 3.0, 4));
            let shade = |least: f32| (255.0 * least.lerp(1.0, torn)).round() as u8;
            data.extend([shade(0.5), shade(0.72), shade(0.92), shade(0.3)]);
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: FOAM_SIZE,
            height: FOAM_SIZE,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    generate_mipmaps(&mut image);
    // (Mirrored, one repeat runs into the next.)
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::MirrorRepeat,
        address_mode_v: ImageAddressMode::MirrorRepeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

/// The colours of what rises (linear): its body and its foam.
fn colors(water: Water) -> (LinearRgba, LinearRgba) {
    let of = |r, g, b| Color::srgb(r, g, b).to_linear();
    match water {
        Water::Lava => (of(0.95, 0.24, 0.03), of(1.0, 0.72, 0.2)),
        Water::Clouds => (of(0.86, 0.83, 0.88), of(0.99, 0.97, 0.97)),
        _ => (of(0.28, 0.55, 0.85), of(0.88, 0.95, 1.0)),
    }
}

impl Wake {
    /// Another `dt` seconds with the bike in `state`, over the water or not.
    fn go_on(&mut self, state: &BikeState, over_water: bool, dt: f32) {
        for mark in &mut self.marks {
            mark.age += dt;
        }
        while (self.marks.back()).is_some_and(|mark| mark.age > life(mark.speed)) {
            self.marks.pop_back();
        }
        if !over_water {
            self.on = false;
            return;
        }
        let ahead = forward(state.heading);
        let at = Vec3::new(state.position.x, state.elevation, state.position.y);
        // The newest goes with the bike; it is left where it was once the
        // next one is far enough.
        let spacing = SPACING.0.max(SPACING.1 * state.speed);
        let gone = match self.marks.get(1) {
            Some(before) if self.on => before.at.distance(at),
            _ => f32::INFINITY,
        };
        let along = match self.marks.get(usize::from(self.on && gone < spacing)) {
            Some(before) if self.on => before.along + before.at.distance(at),
            _ => 0.0,
        };
        let mark = Mark {
            at,
            along,
            right: Vec3::new(-ahead.y, 0.0, ahead.x),
            speed: state.speed,
            age: 0.0,
            joined: self.on
                && self
                    .marks
                    .front()
                    .is_some_and(|before| before.at.distance(at) < JUMP),
            seed: self.count,
        };
        match self.marks.front_mut() {
            Some(newest) if self.on && gone < spacing => {
                *newest = Mark {
                    joined: newest.joined,
                    seed: newest.seed,
                    ..mark
                };
            }
            _ => {
                self.count = self.count.wrapping_add(1);
                self.marks.push_front(mark);
            }
        }
        self.on = true;
    }

    /// The points across the wake, row after row from the bike back: where
    /// each is and its colour; and which rows go on from the one before.
    fn rows(&self, body: LinearRgba, foam: LinearRgba) -> (Vec<Foam>, Vec<bool>) {
        let mut points = Vec::with_capacity(ACROSS * (self.marks.len() + 1));
        let mut goes_on = Vec::with_capacity(self.marks.len() + 1);
        let mut row = |mark: &Mark, ahead: f32, behind: f32| {
            let at = mark.at + Vec3::Y.cross(mark.right) * ahead;
            let age = mark.age / life(mark.speed);
            let stands = standing(behind, age);
            let tall = height(mark.speed) * stands;
            let thick = stands.sqrt() * (height(mark.speed) / HIGHEST).sqrt();
            let out = OUT + OPENS * behind.min(RISE) + SPREADS * mark.age;
            let wide = WIDE + WIDENS * mark.age;
            let point = |lateral: f32, up: f32, alpha: f32, white: f32| {
                let place = at + mark.right * lateral + Vec3::Y * (up - FOOT);
                let color = body.mix(&foam, white).with_alpha(alpha * thick);
                let on_foam = Vec2::new(lateral, mark.along + ahead) / FOAM_COVERS;
                (place, color, on_foam)
            };
            let crest = |side: f32, k: usize| {
                let (across, up, alpha, white) = CREST[k];
                let chance = |what: u32| {
                    let number = mark.seed.wrapping_mul(4).wrapping_add(what);
                    2.0 * random01(number + u32::from(side > 0.0)) - 1.0
                };
                let ragged = 1.0 + RAGGED * chance(0);
                // (Its outside is torn; what faces the bike is not.)
                let torn = if across > 0.3 { 0.16 * chance(2) } else { 0.0 };
                // (Its own foot is under the water, its top over the road.)
                point(
                    side * (out + (across + torn) * wide),
                    up * (tall * ragged + FOOT * stands),
                    alpha,
                    white,
                )
            };
            points.extend((0..CREST.len()).rev().map(|k| crest(-1.0, k)));
            let (up, alpha, white) = CHURNED;
            points.push(point(0.0, FOOT + up, alpha, white));
            points.extend((0..CREST.len()).map(|k| crest(1.0, k)));
        };
        let mut behind = 0.0;
        for (k, mark) in self.marks.iter().enumerate() {
            if k == 0 && self.on {
                // The nose, ahead of the bike.
                row(mark, NOSE, 0.0);
                goes_on.push(false);
                behind = NOSE;
            } else if k > 0 {
                behind += mark.at.distance(self.marks[k - 1].at).min(JUMP);
            } else {
                // It has left the water: what it raised stands behind it.
                behind = RISE;
            }
            row(mark, 0.0, behind);
            goes_on.push(match k {
                0 => self.on,
                _ => self.marks[k - 1].joined,
            });
        }
        (points, goes_on)
    }
}

/// The material every wake is of.
#[derive(Resource)]
struct WakeFoam(Handle<StandardMaterial>);

fn prepare_foam(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.insert_resource(WakeFoam(materials.add(StandardMaterial {
        base_color_texture: Some(images.add(foam_image())),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        cull_mode: None,
        double_sided: true,
        ..default()
    })));
}

/// Takes note of where each bike is over the water, and gives it the mesh of
/// its wake the first time.
fn follow_bikes(
    mut commands: Commands,
    time: Res<Time>,
    track: Res<Track>,
    foam: Res<WakeFoam>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bikes: Query<(Entity, &BikeState, Option<&mut Wake>)>,
) {
    let dt = time.delta_secs();
    if dt <= 0.0 {
        return;
    }
    for (bike, state, wake) in &mut bikes {
        let over_water = state.grounded
            && state.ride.is_none()
            && track.surface_beside(&track.nearest_at(state.position, state.elevation))
                == Surface::Water;
        let Some(mut wake) = wake else {
            if over_water {
                commands.entity(bike).insert(Wake::default());
                commands.spawn((
                    WakeMesh { bike },
                    Mesh3d(meshes.add(empty_mesh())),
                    MeshMaterial3d(foam.0.clone()),
                    Transform::IDENTITY,
                    Visibility::Hidden,
                    NoFrustumCulling,
                    NotShadowCaster,
                    DespawnOnExit(GameState::Race),
                ));
            }
            continue;
        };
        if over_water || !wake.marks.is_empty() {
            wake.go_on(state, over_water, dt);
        }
    }
}

fn empty_mesh() -> Mesh {
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32; 3]; 3])
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0f32, 1.0, 0.0]; 3])
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32; 2]; 3])
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, vec![[0.0f32; 4]; 3])
    .with_inserted_indices(Indices::U32(vec![0, 1, 2]))
}

/// Makes the mesh of each wake anew.
fn draw_wakes(
    mut commands: Commands,
    circuit: (Option<Res<Circuits>>, Option<Res<CurrentCircuit>>),
    mut meshes: ResMut<Assets<Mesh>>,
    wakes: Query<&Wake>,
    mut drawn: Query<(Entity, &WakeMesh, &Mesh3d, &mut Visibility)>,
) {
    let water = match circuit {
        (Some(circuits), Some(current)) => circuits.get(*current).scenery.water,
        _ => Water::Sea,
    };
    let (body, foam) = colors(water);
    for (entity, of, mesh, mut visibility) in &mut drawn {
        let Ok(wake) = wakes.get(of.bike) else {
            // Its bike is gone.
            commands.entity(entity).despawn();
            continue;
        };
        let (points, goes_on) = wake.rows(body, foam);
        let indices = sheet(&goes_on);
        let shown = match indices.is_empty() {
            true => Visibility::Hidden,
            false => Visibility::Inherited,
        };
        visibility.set_if_neq(shown);
        if indices.is_empty() {
            continue;
        }
        if let Some(mut mesh) = meshes.get_mut(&mesh.0) {
            let positions: Vec<[f32; 3]> = points.iter().map(|(p, ..)| p.to_array()).collect();
            let colors: Vec<[f32; 4]> = points.iter().map(|(_, c, _)| c.to_f32_array()).collect();
            let uvs: Vec<[f32; 2]> = points.iter().map(|(.., uv)| uv.to_array()).collect();
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; points.len()]);
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
            mesh.insert_indices(Indices::U32(indices));
        }
    }
}

/// The triangles between each row of points and the one before it, where it
/// goes on from it.
fn sheet(goes_on: &[bool]) -> Vec<u32> {
    let mut indices = Vec::with_capacity(goes_on.len() * (ACROSS - 1) * 6);
    for row in (1..goes_on.len()).filter(|&row| goes_on[row]) {
        for k in 0..ACROSS - 1 {
            let here = (row * ACROSS + k) as u32;
            let before = here - ACROSS as u32;
            indices.extend([before, here, here + 1, before, here + 1, before + 1]);
        }
    }
    indices
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bike's wake after riding `seconds` straight on at `speed`.
    fn ridden(speed: f32, seconds: f32) -> (Wake, BikeState) {
        let dt = 1.0 / 60.0;
        let mut state = BikeState {
            speed,
            grounded: true,
            ..BikeState::parked_at((Vec2::ZERO, 0.0))
        };
        let mut wake = Wake::default();
        for _ in 0..(seconds / dt) as usize {
            state.position += forward(state.heading) * speed * dt;
            wake.go_on(&state, true, dt);
        }
        (wake, state)
    }

    /// How high the highest of a wake stands over the road.
    fn top(wake: &Wake) -> f32 {
        let (points, _) = wake.rows(LinearRgba::BLACK, LinearRgba::WHITE);
        points.iter().map(|(p, ..)| p.y).fold(f32::MIN, f32::max)
    }

    #[test]
    fn the_water_rises_the_more_the_faster_a_bike_goes_by() {
        assert_eq!(height(0.0), 0.0);
        let tops: Vec<f32> = [20.0, 60.0, 100.0, 150.0]
            .into_iter()
            .map(|speed| top(&ridden(speed, 2.0).0))
            .collect();
        assert!(tops.is_sorted(), "{tops:?}");
        // A little, slow; at full speed to the rider's waist, no more.
        assert!(tops[0] < 0.4, "{tops:?}");
        assert!((0.7..1.8).contains(&tops[3]), "{tops:?}");
    }

    #[test]
    fn a_wake_lies_behind_its_bike_clear_of_its_middle_and_sinks_back() {
        let (mut wake, state) = ridden(120.0, 2.0);
        let ahead = forward(state.heading);
        let (points, goes_on) = wake.rows(LinearRgba::BLACK, LinearRgba::WHITE);
        assert_eq!(points.len(), ACROSS * goes_on.len());
        assert!(sheet(&goes_on).iter().all(|&i| (i as usize) < points.len()));
        for (p, color, _) in &points {
            let from = Vec2::new(p.x, p.z) - state.position;
            assert!(from.dot(ahead) < NOSE + 1e-3, "{p} ahead of it");
            // Nothing stands where the bike and its rider are, nor between
            // them and the camera.
            assert!(from.perp_dot(ahead).abs() > 0.1 || p.y < 0.2, "{p}");
            assert!((0.0..=1.0).contains(&color.alpha), "{color:?}");
        }
        // Off the water it goes on sinking where it was, and is gone.
        for _ in 0..120 {
            wake.go_on(&state, false, 1.0 / 60.0);
        }
        assert!(wake.marks.is_empty());
    }

    #[test]
    fn a_wake_is_broken_where_the_bike_flew() {
        let (mut wake, mut state) = ridden(100.0, 0.5);
        for _ in 0..12 {
            state.position += forward(state.heading) * 100.0 / 60.0;
            wake.go_on(&state, false, 1.0 / 60.0);
        }
        for _ in 0..12 {
            state.position += forward(state.heading) * 100.0 / 60.0;
            wake.go_on(&state, true, 1.0 / 60.0);
        }
        let (_, goes_on) = wake.rows(LinearRgba::BLACK, LinearRgba::WHITE);
        // The nose, and where it came down.
        assert_eq!(goes_on.iter().filter(|&&on| !on).count(), 2);
    }
}
