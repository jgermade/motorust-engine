//! The water a bike that hovers rides over rises as it goes by: a crest
//! either side of it, opening from its nose as a boat's bow wave and foaming
//! along the top, and churned water between the two. The faster it goes, the
//! higher the crests and the longer the wake behind it, which spreads and
//! sinks back into the sea in a moment. Over lava the melt rises so.
//!
//! Over a sea of clouds nothing rises: it parts them, and leaves a gap along
//! the way it came, its edges torn and heaped up a little, which closes
//! slowly. The clouds themselves are drawn so (see
//! [`crate::world::clouds::Partings`]).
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
use crate::geometry::{fbm, forward, smoothstep};
use crate::track::{SURFACE_Y, Surface, Track};
use crate::world::clouds::{CloudMaterial, CloudSea, PARTING_POINTS, PARTINGS, Partings};
use crate::world::generate_mipmaps;
use crate::world::scenery::Water;

/// How fast a bike must go for the water to rise at all, and from what speed
/// on it rises no more (m/s); and how high it does then (m).
const SPEEDS: (f32, f32) = (6.0, 150.0);
const HIGHEST: f32 = 0.62;
/// How much more of it there is while the nitro, a boost or a drift's kick
/// drives the bike on, and how soon it comes and goes (1/s).
const DRIVEN: f32 = 0.7;
const DRIVEN_RATE: f32 = 5.0;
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
/// height, and over how many metres it changes.
const RAGGED: f32 = 0.22;
const SWELLS: f32 = 13.0;
/// How far under the road's level the sea is (m): the crests come up from
/// there.
const FOOT: f32 = 0.25;
/// A mark of the way it came every so many metres, or at speed so many
/// seconds.
const SPACING: (f32, f32) = (1.2, 0.012);
/// Further than this from one mark to the next (m), it did not ride there.
const JUMP: f32 = 25.0;
/// The rows of it that go with the bike, behind it: how many, and every how
/// many metres.
const NEAR_ROWS: usize = 14;
const NEAR_STEP: f32 = 0.6;

/// The gap a bike leaves over a sea of clouds: how much longer than a wake it
/// lasts; how far ahead of the bike it opens, and over how many metres it has
/// opened; how far to either side of its way it does at first and how fast
/// it goes on opening (m, m/s); and how deep at full speed (m).
const GAP_LASTS: f32 = 2.0;
const GAP_NOSE: f32 = 6.5;
const GAP_OPENS: f32 = 6.0;
const GAP_WIDE: (f32, f32) = (3.0, 2.2);
const GAP_DEEP: f32 = 5.5;
/// Of the marks of its way, one out of how many it is told by.
const GAP_EVERY: u32 = 18;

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
    /// How much the bike was driven on by its nitro or a boost (0 to 1).
    driven: f32,
    /// Its number, from the first one on.
    number: u32,
}

/// Where a bike is and how it goes, as it is drawn.
#[derive(Clone, Copy, Debug)]
struct Ride {
    at: Vec3,
    /// The way it goes, on the map.
    ahead: Vec2,
    speed: f32,
    /// Whether its nitro or a boost drives it on.
    driven: bool,
}

/// The way a bike came over the water, its newest mark first.
#[derive(Component, Default, Debug, Clone)]
pub struct Wake {
    marks: VecDeque<Mark>,
    count: u32,
    /// Whether it was on the water in the last frame.
    on: bool,
    /// Whether it is over clouds, which it parts.
    clouds: bool,
    /// How much it is driven on now (0 to 1).
    driven: f32,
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
                (follow_bikes, (draw_wakes, part_clouds))
                    .chain()
                    .run_if(in_state(GameState::Race)),
            );
    }
}

/// How high the water rises beside a bike at `mark` (m): not at all at a
/// standstill, and more and more the faster it goes.
fn height(mark: &Mark) -> f32 {
    HIGHEST * strength(mark)
}

/// How hard the bike cleaves the water there: from 0 to 1 by its speed, and
/// more while something drives it on.
fn strength(mark: &Mark) -> f32 {
    let share = ((mark.speed - SPEEDS.0) / (SPEEDS.1 - SPEEDS.0)).clamp(0.0, 1.0);
    share.powf(1.5) * (1.0 + DRIVEN * mark.driven)
}

/// How long the wake of a bike lasts there (s).
fn life(mark: &Mark) -> f32 {
    LIFE.0.lerp(LIFE.1, (mark.speed / SPEEDS.1).clamp(0.0, 1.0))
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
        _ => (of(0.28, 0.55, 0.85), of(0.88, 0.95, 1.0)),
    }
}

impl Wake {
    /// Another `dt` seconds with the bike where `ride` says, over the water
    /// or not.
    fn go_on(&mut self, ride: Ride, over_water: bool, dt: f32) {
        for mark in &mut self.marks {
            mark.age += dt;
        }
        let lasts = if self.clouds { GAP_LASTS } else { 1.0 };
        while (self.marks.back()).is_some_and(|mark| mark.age > lasts * life(mark)) {
            self.marks.pop_back();
        }
        // What drives the bike on lifts the water, not all at once.
        let driven = if ride.driven { 1.0 } else { 0.0 };
        self.driven += (driven - self.driven) * (1.0 - (-DRIVEN_RATE * dt).exp());
        if !over_water {
            self.on = false;
            return;
        }
        let at = ride.at;
        // The newest goes with the bike; it is left where it was once the
        // next one is far enough.
        let spacing = SPACING.0.max(SPACING.1 * ride.speed);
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
            right: Vec3::new(-ride.ahead.y, 0.0, ride.ahead.x),
            speed: ride.speed,
            driven: self.driven,
            age: 0.0,
            joined: self.on
                && self
                    .marks
                    .front()
                    .is_some_and(|before| before.at.distance(at) < JUMP),
            number: self.count,
        };
        match self.marks.front_mut() {
            Some(newest) if self.on && gone < spacing => {
                *newest = Mark {
                    joined: newest.joined,
                    number: newest.number,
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

    /// Where the bike was `behind` metres back along the way it came, if it
    /// has been on the water so far.
    fn back(&self, behind: f32) -> Option<Mark> {
        let mut far = 0.0;
        for (newer, older) in self.marks.iter().zip(self.marks.iter().skip(1)) {
            let long = newer.at.distance(older.at);
            if far + long >= behind {
                let share = (behind - far) / long.max(1e-4);
                let mix = |a: f32, b: f32| a + (b - a) * share;
                return newer.joined.then(|| Mark {
                    at: newer.at.lerp(older.at, share),
                    right: newer
                        .right
                        .lerp(older.right, share)
                        .normalize_or(newer.right),
                    speed: mix(newer.speed, older.speed),
                    driven: mix(newer.driven, older.driven),
                    age: mix(newer.age, older.age),
                    along: mix(newer.along, older.along),
                    ..*newer
                });
            }
            if !newer.joined {
                return None;
            }
            far += long;
        }
        None
    }

    /// The gap it leaves in a sea of clouds, by up to [`PARTING_POINTS`] points
    /// from the bike back: where, how far to either side and how deep (m).
    /// Those next to the bike go with it; the rest stay where they are, for
    /// the gap not to waver round a bend.
    fn gap(&self) -> Vec<Vec4> {
        let mut points: Vec<Vec4> = Vec::with_capacity(PARTING_POINTS);
        let point = |mark: &Mark, ahead: f32, behind: f32| {
            let at = mark.at + Vec3::Y.cross(mark.right) * ahead;
            let age = (mark.age / (GAP_LASTS * life(mark))).min(1.0);
            let open = smoothstep(0.0, GAP_OPENS, behind + GAP_NOSE - ahead);
            let closes = 1.0 - age * age;
            let wide = (0.45 + 0.55 * open) * GAP_WIDE.0 * (1.0 + 0.3 * mark.driven)
                + GAP_WIDE.1 * mark.age;
            // (It is there as the bike's nose comes.)
            let deep =
                GAP_DEEP * strength(mark) * closes * open.max(0.35 * (1.0 - ahead / GAP_NOSE));
            Vec4::new(at.x, at.z, wide, deep)
        };
        let Some(newest) = self.marks.front() else {
            return points;
        };
        let mut behind = 0.0;
        let mut near = 0.0;
        if self.on {
            points.push(point(newest, GAP_NOSE, 0.0));
            points.push(point(newest, 0.0, 0.0));
            if let Some(open) = self.back(GAP_OPENS) {
                points.push(point(&open, 0.0, GAP_OPENS));
                near = GAP_OPENS;
            }
        } else {
            // Where it left the clouds, its gap stands open behind it.
            behind = GAP_OPENS;
            points.push(point(newest, 0.0, behind));
        }
        let mut last = None;
        for (newer, mark) in self.marks.iter().zip(self.marks.iter().skip(1)) {
            if !newer.joined {
                // It flew here from the mark before: between the two the
                // clouds are whole.
                if points.len() + 3 > PARTING_POINTS {
                    break;
                }
                points.push(point(newer, 0.0, behind).with_w(0.0));
                points.push(point(mark, 0.0, behind).with_w(0.0));
                last = None;
                near = behind;
                continue;
            }
            behind += mark.at.distance(newer.at);
            last = Some((mark, behind));
            let stays = mark.number.is_multiple_of(GAP_EVERY) && behind > near + 1.0;
            if stays && points.len() < PARTING_POINTS - 1 {
                points.push(point(mark, 0.0, behind));
                last = None;
            }
        }
        if let Some((mark, behind)) = last {
            points.push(point(mark, 0.0, behind));
        }
        points
    }

    /// The points across the wake, row after row from the bike back: where
    /// each is and its colour; and which rows go on from the one before.
    fn rows(&self, body: LinearRgba, foam: LinearRgba) -> (Vec<Foam>, Vec<bool>) {
        let mut points = Vec::with_capacity(ACROSS * (self.marks.len() + 1));
        let mut goes_on = Vec::with_capacity(self.marks.len() + 1);
        let mut row = |mark: &Mark, ahead: f32, behind: f32| {
            let at = mark.at + Vec3::Y.cross(mark.right) * ahead;
            let age = mark.age / life(mark);
            let stands = standing(behind, age);
            let tall = height(mark) * stands;
            let thick = stands.sqrt() * strength(mark).min(1.0).sqrt();
            let out = OUT + OPENS * behind.min(RISE) + SPREADS * mark.age;
            let wide = WIDE * (1.0 + 0.35 * mark.driven) + WIDENS * mark.age;
            let along = mark.along + ahead;
            let point = |lateral: f32, up: f32, alpha: f32, white: f32| {
                let place = at + mark.right * lateral + Vec3::Y * (up - FOOT);
                // (More foam, the faster.)
                let white = (white * (0.6 + 0.4 * strength(mark))).min(1.0);
                let color = body.mix(&foam, white).with_alpha(alpha * thick);
                (place, color, Vec2::new(lateral, along) / FOAM_COVERS)
            };
            let crest = |side: f32, k: usize| {
                let (across, up, alpha, white) = CREST[k];
                // Here and there higher or wider, one swell running into the
                // next: water holds together.
                let swell = |own: f32| {
                    let place = Vec2::new(along / SWELLS, own + 40.0 * side);
                    (2.0 * fbm(place, 2) - 1.0) * smoothstep(0.0, 2.0 * RISE, behind)
                };
                let ragged = 1.0 + RAGGED * swell(3.0);
                // (Its outside only; what faces the bike is not.)
                let torn = if across > 0.3 { 0.1 * swell(17.0) } else { 0.0 };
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
        // Next to the bike the rows go with it, always as far behind it one as
        // another, for its shape there to stand still; further back they stay
        // where they are on the water.
        let mut near = 0.0;
        if let Some(newest) = self.marks.front().filter(|_| self.on) {
            row(newest, NOSE, 0.0);
            goes_on.push(false);
            row(newest, 0.0, NOSE);
            goes_on.push(true);
            for k in 1..=NEAR_ROWS {
                let behind = k as f32 * NEAR_STEP;
                let Some(mark) = self.back(behind) else {
                    break;
                };
                row(&mark, 0.0, NOSE + behind);
                goes_on.push(true);
                near = behind;
            }
        }
        // (Once it has left the water, what it raised stands behind it.)
        let mut behind = if self.on { NOSE } else { RISE };
        let mut before = None::<&Mark>;
        let mut follows = self.on;
        for mark in &self.marks {
            let joined = before.is_some_and(|before| before.joined);
            behind += before.map_or(0.0, |before| mark.at.distance(before.at).min(JUMP));
            follows &= before.is_none() || joined;
            before = Some(mark);
            if follows && behind < NOSE + near + 0.05 {
                continue;
            }
            row(mark, 0.0, behind);
            goes_on.push(joined);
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
    circuit: (Option<Res<Circuits>>, Option<Res<CurrentCircuit>>),
    mut meshes: ResMut<Assets<Mesh>>,
    mut bikes: Query<(Entity, &BikeState, &Transform, Option<&mut Wake>)>,
) {
    let clouds = water_of(&circuit) == Water::Clouds;
    let dt = time.delta_secs();
    if dt <= 0.0 {
        return;
    }
    for (bike, state, drawn, wake) in &mut bikes {
        let over_water = state.grounded
            && state.ride.is_none()
            && track.surface_beside(&track.nearest_at(state.position, state.elevation))
                == Surface::Water;
        let Some(mut wake) = wake else {
            if over_water {
                commands.entity(bike).insert(Wake {
                    clouds,
                    ..default()
                });
                if clouds {
                    continue;
                }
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
            // (Where it is drawn, between two steps of its ride: were it where
            // the last one left it, the wake would shake about it.)
            let ahead = drawn.forward();
            let ride = Ride {
                at: drawn.translation - Vec3::Y * SURFACE_Y,
                ahead: Vec2::new(ahead.x, ahead.z).normalize_or(forward(state.heading)),
                speed: state.speed,
                driven: state.boost > 0.0,
            };
            wake.go_on(ride, over_water, dt);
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

/// What the water of the circuit is.
fn water_of(circuit: &(Option<Res<Circuits>>, Option<Res<CurrentCircuit>>)) -> Water {
    match circuit {
        (Some(circuits), Some(current)) => circuits.get(**current).scenery.water,
        _ => Water::Sea,
    }
}

/// Parts the sea of clouds where the bikes have gone over it.
fn part_clouds(
    wakes: Query<&Wake>,
    sea: Query<&MeshMaterial3d<CloudMaterial>, With<CloudSea>>,
    materials: Option<ResMut<Assets<CloudMaterial>>>,
) {
    let Some(mut materials) = materials else {
        return;
    };
    for material in &sea {
        let mut partings = Partings::default();
        let gaps = wakes.iter().filter(|wake| wake.clouds).map(Wake::gap);
        for (k, gap) in gaps.filter(|gap| gap.len() > 1).take(PARTINGS).enumerate() {
            let (low, high) = gap.iter().fold(
                (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN)),
                |(low, high), p| (low.min(p.xy()), high.max(p.xy())),
            );
            // (Its edges reach past how far it is open: see `parted`.)
            let widest = gap.iter().map(|p| p.z).fold(0.0, f32::max);
            let reach = low.distance(high) / 2.0 + 3.0 * widest;
            partings.round[k] = ((low + high) / 2.0).extend(reach).extend(gap.len() as f32);
            partings.points[k * PARTING_POINTS..][..gap.len()].copy_from_slice(&gap);
        }
        // (Only when there is something new: it goes to the graphics card.)
        let changed = (materials.get(&material.0)).is_some_and(|sea| sea.partings != partings);
        if changed && let Some(mut sea) = materials.get_mut(&material.0) {
            sea.partings = partings;
        }
    }
}

/// Makes the mesh of each wake anew.
fn draw_wakes(
    mut commands: Commands,
    circuit: (Option<Res<Circuits>>, Option<Res<CurrentCircuit>>),
    mut meshes: ResMut<Assets<Mesh>>,
    wakes: Query<&Wake>,
    mut drawn: Query<(Entity, &WakeMesh, &Mesh3d, &mut Visibility)>,
) {
    let (body, foam) = colors(water_of(&circuit));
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

    /// Where a bike in `state` is drawn.
    fn ride(state: &BikeState) -> Ride {
        Ride {
            at: Vec3::new(state.position.x, state.elevation, state.position.y),
            ahead: forward(state.heading),
            speed: state.speed,
            driven: state.boost > 0.0,
        }
    }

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
            wake.go_on(ride(&state), true, dt);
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
        assert!(top(&ridden(3.0, 2.0).0) < CHURNED.0 + 1e-3);
        let tops: Vec<f32> = [20.0, 60.0, 100.0, 150.0]
            .into_iter()
            .map(|speed| top(&ridden(speed, 2.0).0))
            .collect();
        assert!(tops.is_sorted(), "{tops:?}");
        // Hardly, slow; at full speed to the rider's knees, and each time
        // plainly more.
        assert!(tops[0] < 0.1, "{tops:?}");
        assert!((0.45..0.85).contains(&tops[3]), "{tops:?}");
        assert!(tops.windows(2).all(|two| two[1] > 1.4 * two[0]), "{tops:?}");
        // And more yet with the nitro.
        let (mut wake, mut state) = ridden(150.0, 1.0);
        state.boost = 1.0;
        for _ in 0..60 {
            state.position += forward(state.heading) * state.speed / 60.0;
            wake.go_on(ride(&state), true, 1.0 / 60.0);
        }
        assert!(top(&wake) > 1.4 * tops[3], "{} {tops:?}", top(&wake));
    }

    #[test]
    fn beside_the_bike_the_water_stands_still_whatever_the_frames_are() {
        // Frames of all lengths, as a computer draws them.
        let (mut wake, mut state) = ridden(150.0, 1.0);
        let mut before: Option<Vec<Vec3>> = None;
        for k in 0..200 {
            let dt = [0.008, 0.017, 0.012, 0.021][k % 4];
            state.position += forward(state.heading) * state.speed * dt;
            wake.go_on(ride(&state), true, dt);
            let (points, _) = wake.rows(LinearRgba::BLACK, LinearRgba::WHITE);
            let bike = ride(&state).at;
            let near: Vec<Vec3> = (points.iter().take(ACROSS * (2 + NEAR_ROWS)))
                .map(|(p, ..)| p - bike)
                .collect();
            if let Some(before) = &before {
                for (now, was) in near.iter().zip(before) {
                    // (3 m between one frame and the next.)
                    assert!(now.distance(*was) < 0.09, "{was} {now}");
                }
            }
            before = Some(near);
        }
    }

    #[test]
    fn over_clouds_a_bike_leaves_a_gap_that_opens_behind_it_and_closes() {
        let dt = 1.0 / 60.0;
        let mut wake = Wake {
            clouds: true,
            ..default()
        };
        let mut state = BikeState {
            speed: 150.0,
            ..BikeState::parked_at((Vec2::ZERO, 0.0))
        };
        for _ in 0..300 {
            // Round a bend.
            state.heading += 0.4 * dt;
            state.position += forward(state.heading) * state.speed * dt;
            wake.go_on(ride(&state), true, dt);
        }
        let gap = wake.gap();
        assert!((9..=PARTING_POINTS).contains(&gap.len()), "{}", gap.len());
        // From just ahead of the bike to far behind it, deep along most of the
        // way and shut at its end, and ever wider.
        assert!((gap[0].xy().distance(state.position) - GAP_NOSE).abs() < 0.1);
        let deepest = gap.iter().map(|p| p.w).fold(0.0, f32::max);
        assert!(deepest > 0.9 * GAP_DEEP, "{gap:?}");
        assert!(gap[0].w < 0.1 * deepest && gap[gap.len() - 1].w < 0.1 * deepest);
        assert!(gap.windows(2).all(|two| two[1].z > two[0].z), "{gap:?}");
        let long: f32 = gap
            .windows(2)
            .map(|two| two[0].xy().distance(two[1].xy()))
            .sum();
        assert!(long > 300.0, "{long}");
        // It follows the bend: none of it is far from where the bike went
        // (but its nose, where it has yet to be).
        for two in gap[1..].windows(2) {
            let middle = (two[0].xy() + two[1].xy()) / 2.0;
            let off = (wake.marks.iter())
                .map(|mark| Vec2::new(mark.at.x, mark.at.z).distance(middle))
                .fold(f32::MAX, f32::min);
            assert!(off < 2.0, "{off} m at {middle}");
        }
        // Off the clouds it closes, and is gone.
        for _ in 0..240 {
            wake.go_on(ride(&state), false, dt);
        }
        assert!(wake.gap().is_empty());
        // Slowly, it hardly parts them.
        let mut slow = Wake {
            clouds: true,
            ..default()
        };
        state.speed = 8.0;
        for _ in 0..60 {
            slow.go_on(ride(&state), true, dt);
        }
        assert!(slow.gap().iter().all(|p| p.w < 0.25));
        // Off a jump, the gap it left before is still there, whole clouds
        // between the two.
        let (mut wake, mut state) = ridden(150.0, 1.0);
        wake.clouds = true;
        for over in [false, true] {
            for _ in 0..30 {
                state.position += forward(state.heading) * state.speed / 60.0;
                wake.go_on(ride(&state), over, 1.0 / 60.0);
            }
        }
        let gap = wake.gap();
        let closed = gap
            .iter()
            .skip(1)
            .take(gap.len() - 2)
            .filter(|p| p.w == 0.0);
        assert_eq!(closed.count(), 2, "{gap:?}");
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
            wake.go_on(ride(&state), false, 1.0 / 60.0);
        }
        assert!(wake.marks.is_empty());
    }

    #[test]
    fn a_wake_is_broken_where_the_bike_flew() {
        let (mut wake, mut state) = ridden(100.0, 0.5);
        for _ in 0..12 {
            state.position += forward(state.heading) * 100.0 / 60.0;
            wake.go_on(ride(&state), false, 1.0 / 60.0);
        }
        for _ in 0..12 {
            state.position += forward(state.heading) * 100.0 / 60.0;
            wake.go_on(ride(&state), true, 1.0 / 60.0);
        }
        let (_, goes_on) = wake.rows(LinearRgba::BLACK, LinearRgba::WHITE);
        // The nose, and where it came down.
        assert_eq!(goes_on.iter().filter(|&&on| !on).count(), 2);
    }
}
