//! What becomes of a bike and its rider that go down over the water (see
//! [`Surface::Water`]) instead of over a road: they skip along it, plough in
//! as they slow down, and sink. In water, quickly, after bobbing for a
//! moment; into a sea of clouds, falling through it; into lava, which is as
//! thick as mud and far denser than they are, slowly, charring as they go,
//! with embers along whatever still shows.
//!
//! The crash simulation (see [`super::crash`]) only counts for how long each
//! has been sinking ([`Sunk`]); how deep that is, how it tips and how burnt
//! it looks is worked out here, for the drawing.
//!
//! [`Surface::Water`]: crate::track::Surface::Water

use std::f32::consts::TAU;

use bevy::{light::NotShadowCaster, platform::collections::HashMap, prelude::*};

use super::{
    BikeState, CrashState, DespawnOnExit, GameState, Knock,
    grass_kickup::{DustAssets, DustPuff, Puff},
};
use crate::circuits::{Circuits, CurrentCircuit};
use crate::geometry::{smoothstep, to_world};
use crate::world::scenery::Water;

/// What they sink into.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Liquid {
    #[default]
    Water,
    Lava,
    Clouds,
}

impl Liquid {
    /// What a circuit's water is.
    pub(super) fn of(circuits: Option<&Circuits>, current: Option<&CurrentCircuit>) -> Self {
        match (circuits, current) {
            (Some(circuits), Some(current)) => match circuits.get(*current).scenery.water {
                Water::Lava => Self::Lava,
                Water::Clouds => Self::Clouds,
                Water::Sea | Water::Clear | Water::Iron | Water::River => Self::Water,
            },
            _ => Self::Water,
        }
    }

    /// How long a bike takes to be gone (s): then it is put back on the
    /// track.
    pub fn swallows_in(self) -> f32 {
        match self {
            Self::Water => 1.5,
            Self::Lava => 2.6,
            Self::Clouds => 1.0,
        }
    }

    /// How deep a bike is `time` seconds after it started to sink (m).
    pub fn bike_depth(self, time: f32) -> f32 {
        match self {
            // The air in it holds it up for a moment, awash.
            Self::Water => {
                0.25 * smoothstep(0.0, 0.3, time) + 0.9 * (time - 0.35).max(0.0).powf(1.6)
            }
            Self::Lava => 0.34 * time,
            Self::Clouds => 3.0 * time * time,
        }
    }

    /// The same for a rider, who floats a little longer.
    pub fn rider_depth(self, time: f32) -> f32 {
        match self {
            Self::Water => {
                0.12 * smoothstep(0.0, 0.3, time) + 0.85 * (time - 0.5).max(0.0).powf(1.5)
            }
            Self::Lava => 0.21 * time,
            Self::Clouds => 3.0 * time * time,
        }
    }

    /// How far a bike has tipped nose up (rad): its tail, with the weight of
    /// the thrusters, goes first.
    pub fn bike_tip(self, time: f32) -> f32 {
        0.45 * smoothstep(0.25, self.swallows_in(), time)
    }

    /// And a rider, legs first.
    pub fn rider_tip(self, time: f32) -> f32 {
        0.6 * smoothstep(0.2, self.swallows_in(), time)
    }

    /// How burnt they are, from 0 to 1.
    pub fn char(self, time: f32) -> f32 {
        match self {
            Self::Lava => smoothstep(0.0, 1.3, time),
            Self::Water | Self::Clouds => 0.0,
        }
    }
}

/// How a bike or a rider that is down is sinking.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sunk {
    /// Whether it lies on the liquid.
    pub touching: bool,
    /// How long it has been sinking (s), and how long it had in the step
    /// before, to interpolate the drawing. It counts slower while it still
    /// skips along the top of it.
    pub time: f32,
    pub before: f32,
}

/// Above the second of these speeds (m/s) it skips along without sinking;
/// below the first one it sinks at its pace.
const SKIPS: (f32, f32) = (4.0, 16.0);
/// What lying on it slows them down, in g: something constant, and more for
/// each m/s: they plough into it.
const PLOUGH: (f32, f32) = (0.5, 0.16);

impl Sunk {
    /// One step of something at `speed` that lies on the liquid or not.
    pub(super) fn step(&mut self, touching: bool, speed: f32, dt: f32) {
        self.before = self.time;
        self.touching = touching;
        if touching {
            self.time += dt * (1.0 - smoothstep(SKIPS.0, SKIPS.1, speed));
        }
    }

    /// How long it has been sinking, `alpha` of the way from the step before.
    pub fn at(&self, alpha: f32) -> f32 {
        self.before.lerp(self.time, alpha)
    }
}

/// The drag factor of something sliding over the liquid at `speed`.
pub(super) fn plough(speed: f32) -> f32 {
    PLOUGH.0 + PLOUGH.1 * speed
}

pub struct SinkingPlugin;

impl Plugin for SinkingPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (char_the_burning, throw_up_what_they_sink_in).run_if(in_state(GameState::Race)),
        );
    }
}

/// How many steps the charring goes through: each is an upload of the bike's
/// materials.
const CHAR_STEPS: f32 = 24.0;
/// The colour of what is burnt (linear), and of its embers as it catches fire
/// and, hardly any, once it is burnt out: it is to go black, not to shine.
const CHARCOAL: Vec3 = Vec3::new(0.012, 0.0105, 0.01);
const EMBERS: LinearRgba = LinearRgba::rgb(0.42, 0.06, 0.006);
const EMBERS_LEFT: LinearRgba = LinearRgba::rgb(0.02, 0.003, 0.0004);

/// On a bike that burns: the materials its pieces had, and the ones they
/// have meanwhile, with what they were made from.
#[derive(Component)]
pub(super) struct Burning {
    pieces: Vec<(Entity, Handle<StandardMaterial>)>,
    burnt: Vec<(Handle<StandardMaterial>, LinearRgba)>,
    step: f32,
}

/// `material` as it is once it starts to burn: all of its own colour yet,
/// but matt, and lit by nothing it had.
fn catches_fire(material: &StandardMaterial) -> StandardMaterial {
    StandardMaterial {
        emissive: LinearRgba::BLACK,
        emissive_texture: None,
        ..material.clone()
    }
}

/// Burns `material`, which was of `color`, up to `burnt` (0..1).
fn burn(material: &mut StandardMaterial, color: LinearRgba, burnt: f32) {
    // The paint goes first.
    let paint = (1.0 - burnt).powi(2);
    let left = color.to_vec3() * paint + CHARCOAL * (1.0 - paint);
    material.base_color = LinearRgba::from_vec3(left).with_alpha(color.alpha).into();
    material.perceptual_roughness = material.perceptual_roughness.lerp(0.97, burnt);
    material.metallic *= 1.0 - burnt;
    material.reflectance = material.reflectance.lerp(0.1, burnt);
    let glow = smoothstep(0.0, 0.15, burnt) * (1.0 - smoothstep(0.15, 0.7, burnt));
    material.emissive = EMBERS * glow + EMBERS_LEFT * burnt;
}

/// Chars the bikes and riders that sink into lava, piece by piece of their
/// own (the bikes share their materials), and gives them back what they were
/// once they are back in the race.
#[allow(clippy::type_complexity)]
fn char_the_burning(
    mut commands: Commands,
    mut bikes: Query<(Entity, &CrashState, Option<&mut Burning>)>,
    children: Query<&Children>,
    mut pieces: Query<&mut MeshMaterial3d<StandardMaterial>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    for (bike, crash, burning) in &mut bikes {
        let time = crash.sinking_bike.time.max(crash.sinking_rider.time);
        let burnt = match crash.is_down() {
            true => crash.liquid.char(time),
            false => 0.0,
        };
        let step = (burnt * CHAR_STEPS).floor();
        match burning {
            None if step >= 1.0 => {
                let mut own: HashMap<AssetId<StandardMaterial>, Handle<StandardMaterial>> =
                    HashMap::default();
                let mut burning = Burning {
                    pieces: Vec::new(),
                    burnt: Vec::new(),
                    step: 0.0,
                };
                for entity in children.iter_descendants(bike) {
                    let Ok(mut piece) = pieces.get_mut(entity) else {
                        continue;
                    };
                    let handle = match own.get(&piece.0.id()) {
                        Some(handle) => handle.clone(),
                        None => {
                            let Some(material) = materials.get(&piece.0) else {
                                continue;
                            };
                            // What only shines (the glow under it, its
                            // trail) has nothing to burn.
                            if material.unlit || material.alpha_mode != AlphaMode::Opaque {
                                continue;
                            }
                            let color = material.base_color.to_linear();
                            let own_one = catches_fire(material);
                            let handle = materials.add(own_one);
                            own.insert(piece.0.id(), handle.clone());
                            burning.burnt.push((handle.clone(), color));
                            handle
                        }
                    };
                    burning.pieces.push((entity, piece.0.clone()));
                    piece.0 = handle;
                }
                commands.entity(bike).insert(burning);
            }
            Some(mut burning) if burnt > 0.0 => {
                if burning.step == step {
                    continue;
                }
                burning.step = step;
                for (handle, color) in &burning.burnt {
                    if let Some(mut material) = materials.get_mut(handle) {
                        burn(&mut material, *color, step / CHAR_STEPS);
                    }
                }
            }
            Some(burning) => {
                for (entity, handle) in &burning.pieces {
                    if let Ok(mut piece) = pieces.get_mut(*entity) {
                        piece.0 = handle.clone();
                    }
                }
                commands.entity(bike).remove::<Burning>();
            }
            None => {}
        }
    }
}

/// How many puffs a splash throws up, how many a second while they plough
/// along (for each m/s), and while they sink.
const SPLASH: usize = 26;
const PLOUGHED_UP: f32 = 2.2;
const BUBBLES: f32 = 22.0;

/// What a bike or a rider throws up as it falls in and goes down: a crown of
/// spray and then bubbles, in water; sparks, flames and smoke, off lava; and
/// wisps, off clouds.
#[allow(clippy::type_complexity)]
fn throw_up_what_they_sink_in(
    time: Res<Time>,
    assets: Option<Res<DustAssets>>,
    mut commands: Commands,
    mut touched: Local<HashMap<Entity, [bool; 2]>>,
    bikes: Query<(Entity, &BikeState, &Knock, &CrashState)>,
) {
    let (dt, Some(assets)) = (time.delta_secs(), assets) else {
        return;
    };
    if dt <= 0.0 {
        return;
    }
    let mut seed = (time.elapsed_secs_wrapped() * 1000.0) as u32;
    let mut random = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 16) as f32 / 65535.0
    };
    for (bike, state, knock, crash) in &bikes {
        if !crash.is_down() {
            touched.remove(&bike);
            continue;
        }
        let before = touched.entry(bike).or_default();
        let level = crash.rider.ground;
        let both = [
            (state.position, knock.velocity, crash.sinking_bike, 1.0),
            (
                crash.rider.position,
                crash.rider.velocity,
                crash.sinking_rider,
                0.7,
            ),
        ];
        for (k, (position, velocity, sunk, size)) in both.into_iter().enumerate() {
            if !sunk.touching {
                continue;
            }
            let at = to_world(position, level + 0.1);
            let along = Vec3::new(velocity.x, 0.0, velocity.y);
            let mut count = 0;
            if !std::mem::replace(&mut before[k], true) {
                count += (SPLASH as f32 * size) as usize;
            }
            let speed = velocity.length();
            let sinks = sunk.time < crash.liquid.swallows_in();
            let rate = PLOUGHED_UP * speed + if sinks { BUBBLES } else { 0.0 };
            // By chance, as many as there should be on average.
            count += (rate * size * dt + random()).floor() as usize;
            let strength = size * (0.45 + (speed / 40.0).min(1.0));
            for _ in 0..count {
                let puff = thrown(crash.liquid, &mut random);
                spawn_puff(
                    (at, along, strength),
                    puff,
                    &mut random,
                    &assets,
                    &mut commands,
                );
            }
        }
    }
}

/// What a puff off `liquid` is of.
fn thrown(liquid: Liquid, random: &mut impl FnMut() -> f32) -> Puff {
    match liquid {
        Liquid::Water => Puff::Spray,
        Liquid::Clouds => Puff::Wisp,
        Liquid::Lava if random() < 0.35 => Puff::Smoke,
        Liquid::Lava => Puff::Sparks,
    }
}

/// Throws up a puff from about `at`, off something that goes `along`, as hard
/// as `strength` says.
fn spawn_puff(
    (at, along, strength): (Vec3, Vec3, f32),
    puff: Puff,
    random: &mut impl FnMut() -> f32,
    assets: &DustAssets,
    commands: &mut Commands,
) {
    let angle = random() * TAU;
    let out = Vec3::new(angle.cos(), 0.0, angle.sin());
    // (Its size at first and at last, how fast up, out, and its life.)
    let (size, up, spread, life) = match puff {
        Puff::Sparks => ((0.05, 0.14), 4.5, 1.6, 0.7),
        Puff::Smoke => ((0.35, 1.5), 1.6, 0.5, 1.3),
        Puff::Wisp => ((0.5, 1.8), 1.4, 1.6, 0.9),
        _ => ((0.14, 0.6), 5.0, 1.8, 0.65),
    };
    let grown = 0.7 + 0.6 * random();
    commands.spawn((
        Mesh3d(assets.mesh.clone()),
        MeshMaterial3d(assets.thinnest(puff)),
        Transform::from_translation(at + out * (0.2 + 0.5 * random()))
            .with_rotation(Quat::from_rotation_y(random() * TAU))
            .with_scale(Vec3::splat(size.0)),
        Visibility::default(),
        NotShadowCaster,
        DustPuff {
            velocity: along * (0.4 + 0.4 * random())
                + out * spread * strength * (0.4 + 0.9 * random())
                + Vec3::Y * up * strength * (0.35 + 0.75 * random()),
            spin: (random() - 0.5) * 2.0,
            lifetime: 0.0,
            max_lifetime: life * (0.7 + 0.6 * random()),
            size: (size.0, size.1 * grown),
            thick: 1.0,
            puff,
            level: DustAssets::THINNEST,
        },
        DespawnOnExit(GameState::Race),
    ));
}

#[cfg(any(test, feature = "testing"))]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;

    const LIQUIDS: [Liquid; 3] = [Liquid::Water, Liquid::Lava, Liquid::Clouds];

    #[test]
    fn they_only_go_down_and_are_gone_when_they_should_be() {
        for liquid in LIQUIDS {
            for k in 1..60 {
                let (from, to) = ((k - 1) as f32 * 0.05, k as f32 * 0.05);
                assert!(liquid.bike_depth(to) >= liquid.bike_depth(from));
                assert!(liquid.rider_depth(to) >= liquid.rider_depth(from));
                assert!(liquid.char(to) >= liquid.char(from));
            }
            assert_eq!(liquid.bike_depth(0.0), 0.0);
            assert_eq!(liquid.rider_depth(0.0), 0.0);
            let end = liquid.swallows_in();
            // Lying on its side a bike stands some 0.8 m high, and a rider
            // on the back, half of it.
            assert!(liquid.bike_depth(end) > 0.8, "{liquid:?}");
            assert!(liquid.rider_depth(end) > 0.45, "{liquid:?}");
        }
    }

    #[test]
    fn lava_swallows_slowly_and_burns() {
        let half = |liquid: Liquid| {
            (0..400)
                .map(|k| k as f32 * 0.01)
                .find(|&time| liquid.bike_depth(time) > 0.7)
                .expect("it sinks")
        };
        assert!(half(Liquid::Lava) > 1.7 * half(Liquid::Water));
        assert!(Liquid::Lava.char(Liquid::Lava.swallows_in()) >= 1.0);
        assert_eq!(Liquid::Water.char(9.0), 0.0);
        assert_eq!(Liquid::Clouds.char(9.0), 0.0);
    }

    #[test]
    fn at_speed_they_skip_along_before_they_sink() {
        let mut sunk = Sunk::default();
        sunk.step(true, 30.0, 0.1);
        assert!(sunk.touching && sunk.time == 0.0);
        sunk.step(true, 1.0, 0.1);
        assert!((sunk.time - 0.1).abs() < 1e-6 && sunk.before == 0.0);
        sunk.step(false, 1.0, 0.1);
        assert!(!sunk.touching && sunk.at(0.5) == 0.1);
    }

    #[test]
    fn a_bike_in_lava_chars_on_its_own_and_comes_back_as_it_was() {
        let mut world = World::new();
        let mut materials = Assets::<StandardMaterial>::default();
        let red = materials.add(StandardMaterial::from(Color::srgb(0.9, 0.1, 0.1)));
        let glow = materials.add(StandardMaterial {
            unlit: true,
            ..default()
        });
        world.insert_resource(materials);
        let piece = |world: &mut World, bike: Entity, material: &Handle<StandardMaterial>| {
            world
                .spawn((MeshMaterial3d(material.clone()), ChildOf(bike)))
                .id()
        };
        let burning = CrashState {
            down: true,
            liquid: Liquid::Lava,
            sinking_bike: Sunk {
                touching: true,
                time: 5.0,
                before: 5.0,
            },
            ..default()
        };
        let bike = world.spawn(burning).id();
        let other = world.spawn(CrashState::default()).id();
        let own = piece(&mut world, bike, &red);
        let glows = piece(&mut world, bike, &glow);
        let theirs = piece(&mut world, other, &red);
        // It catches fire, and then burns.
        for _ in 0..2 {
            world.run_system_once(char_the_burning).unwrap();
        }
        let of = |world: &World, piece: Entity| {
            world
                .get::<MeshMaterial3d<StandardMaterial>>(piece)
                .unwrap()
                .0
                .clone()
        };
        let burnt = of(&world, own);
        assert_ne!(burnt, red);
        let color = |world: &World, handle: &Handle<StandardMaterial>| {
            let materials = world.resource::<Assets<StandardMaterial>>();
            materials.get(handle).unwrap().base_color.to_linear().red
        };
        assert!(color(&world, &burnt) < 0.03, "it is charcoal");
        assert_eq!(of(&world, glows), glow);
        assert_eq!(of(&world, theirs), red, "the others' stay as they are");
        assert!(color(&world, &red) > 0.7);
        // Back in the race, it is red again.
        *world.get_mut::<CrashState>(bike).unwrap() = CrashState::default();
        world.run_system_once(char_the_burning).unwrap();
        assert_eq!(of(&world, own), red);
        assert!(world.get::<Burning>(bike).is_none());
    }
}
