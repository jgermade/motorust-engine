//! The lamps of the tunnels and the lanterns of a mine's excavation light
//! what passes under them. Their light on the floor and the walls is drawn
//! into the tunnels (see [`super::structures`]) so it shows from afar; here
//! a few real point lights go to the lamps nearest the cameras, so the
//! bikes and their riders are lit as they ride under them, and the road
//! and walls round them with it. Each light fades in as its lamp comes
//! near and out as it falls behind, so none pops on or off.

use bevy::prelude::*;

use super::WorldRoot;
use super::hours::EarthHour;
use super::scenery::SkyStyle;
use crate::circuits::CurrentCircuit;
use crate::geometry::smoothstep;

/// A lamp: where it is, the colour of its light and how bright it is
/// (lm).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    pub at: Vec3,
    pub color: Color,
    pub lumens: f32,
}

/// The lamps of a circuit, on its root entity: those lit always, and those
/// lit by night too, where the day goes by (see [`super::hours`]).
#[derive(Component, Clone, Debug, Default)]
pub struct Lamps {
    pub always: Vec<Lamp>,
    pub by_night: Vec<Lamp>,
}

/// One of the point lights that go to the lamps nearest the cameras.
#[derive(Component)]
struct LampLight;

/// How many point lights there are, how far from the camera a lamp gets
/// one (m), fading in over the last stretch of that (m), and how far each
/// one's light reaches (m).
const LIGHTS: usize = 12;
const REACH: f32 = 34.0;
const FADE: f32 = 14.0;
const RANGE: f32 = 13.0;
/// By night, how far ahead the street lamps are lit, fading in over the
/// last stretch of that (m), and how far their light reaches (m).
const REACH_BY_NIGHT: f32 = 85.0;
const FADE_BY_NIGHT: f32 = 30.0;
const RANGE_BY_NIGHT: f32 = 19.0;

pub struct LampsPlugin;

impl Plugin for LampsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_lamp_lights)
            .add_systems(PostUpdate, light_the_lamps);
    }
}

fn spawn_lamp_lights(mut commands: Commands) {
    for _ in 0..LIGHTS {
        commands.spawn((
            LampLight,
            PointLight {
                intensity: 0.0,
                range: RANGE,
                radius: 0.3,
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::default(),
            Visibility::Hidden,
        ));
    }
}

/// How bright a lamp's light is (0..1) when the nearest camera is
/// `distance` m from it: fully near, fading out over the last `fade` m of
/// `reach`.
fn fading(distance: f32, reach: f32, fade: f32) -> f32 {
    1.0 - smoothstep(reach - fade, reach, distance)
}

/// The lamps of `lamps` that get a light with cameras at `eyes`, nearest
/// first, at most `count`, each with how bright its light is (0..1).
pub fn lit_lamps(lamps: &[Lamp], eyes: &[Vec3], count: usize) -> Vec<(Lamp, f32)> {
    lit_within(lamps, eyes, count, (REACH, FADE))
}

fn lit_within(
    lamps: &[Lamp],
    eyes: &[Vec3],
    count: usize,
    (reach, fade): (f32, f32),
) -> Vec<(Lamp, f32)> {
    let mut near: Vec<(Lamp, f32)> = lamps
        .iter()
        .filter_map(|lamp| {
            let distance = eyes
                .iter()
                .map(|eye| eye.distance(lamp.at))
                .fold(f32::MAX, f32::min);
            (distance < reach).then_some((*lamp, distance))
        })
        .collect();
    near.sort_by(|a, b| a.1.total_cmp(&b.1));
    near.truncate(count);
    near.into_iter()
        .map(|(lamp, distance)| (lamp, fading(distance, reach, fade)))
        .collect()
}

/// Puts the point lights on the lamps of the circuit in use nearest the
/// cameras.
fn light_the_lamps(
    current: Res<CurrentCircuit>,
    hour: Res<EarthHour>,
    cameras: Query<&GlobalTransform, With<Camera3d>>,
    roots: Query<(&WorldRoot, &Lamps)>,
    mut lights: Query<(&mut Transform, &mut PointLight, &mut Visibility), With<LampLight>>,
) {
    let eyes: Vec<Vec3> = cameras.iter().map(GlobalTransform::translation).collect();
    let lamps = (roots.iter())
        .find(|(root, _)| root.0 == current.0)
        .map(|(_, lamps)| lamps);
    let mut lit = Vec::new();
    if let Some(lamps) = lamps {
        let always = lit_lamps(&lamps.always, &eyes, LIGHTS);
        lit.extend(always.into_iter().map(|lamp| (lamp, RANGE)));
        if hour.0 == Some(SkyStyle::Night) {
            let far = (REACH_BY_NIGHT, FADE_BY_NIGHT);
            let more = lit_within(&lamps.by_night, &eyes, LIGHTS - lit.len(), far);
            lit.extend(more.into_iter().map(|lamp| (lamp, RANGE_BY_NIGHT)));
        }
    }
    let mut lit = lit.into_iter();
    for (mut transform, mut light, mut visibility) in &mut lights {
        match lit.next() {
            Some(((lamp, brightness), range)) => {
                transform.translation = lamp.at;
                light.range = range;
                light.color = lamp.color;
                light.intensity = lamp.lumens * brightness;
                visibility.set_if_neq(Visibility::Inherited);
            }
            None => {
                visibility.set_if_neq(Visibility::Hidden);
            }
        }
    }
}

#[cfg(any(test, feature = "testing"))]
mod tests {
    use super::*;

    fn lamp(z: f32) -> Lamp {
        Lamp {
            at: Vec3::new(0.0, 6.0, z),
            color: Color::WHITE,
            lumens: 1000.0,
        }
    }

    #[test]
    fn lamps_light_up_as_they_come_near() {
        assert_eq!(fading(0.0, REACH, FADE), 1.0);
        assert_eq!(fading(REACH - FADE, REACH, FADE), 1.0);
        assert!(
            fading(REACH - FADE / 2.0, REACH, FADE) > 0.3
                && fading(REACH - FADE / 2.0, REACH, FADE) < 0.7
        );
        assert_eq!(fading(REACH, REACH, FADE), 0.0);
    }

    #[test]
    fn the_lights_go_to_the_lamps_nearest_the_cameras() {
        let lamps: Vec<Lamp> = (0..60).map(|k| lamp(k as f32 * -4.0)).collect();
        let eye = Vec3::new(0.0, 2.0, -60.0);
        let lit = lit_lamps(&lamps, &[eye], LIGHTS);
        assert_eq!(lit.len(), LIGHTS);
        // Nearest first, all within reach, the nearest fully bright.
        assert!((lit[0].0.at.z + 60.0).abs() < 1e-3);
        assert_eq!(lit[0].1, 1.0);
        for pair in lit.windows(2) {
            assert!(eye.distance(pair[0].0.at) <= eye.distance(pair[1].0.at));
        }
        assert!(lit.iter().all(|(lamp, _)| eye.distance(lamp.at) < REACH));
        // Far from every lamp, none.
        assert!(lit_lamps(&lamps, &[Vec3::new(500.0, 0.0, 0.0)], LIGHTS).is_empty());
        // With two cameras, lamps near either.
        let two = lit_lamps(&lamps, &[eye, Vec3::new(0.0, 2.0, -200.0)], 40);
        assert!(two.iter().any(|(lamp, _)| lamp.at.z > -90.0));
        assert!(two.iter().any(|(lamp, _)| lamp.at.z < -170.0));
    }
}
