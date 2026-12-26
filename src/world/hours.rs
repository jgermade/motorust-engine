//! The hours of the day over the Earth of a split circuit: it goes through
//! several skies as a race goes on ([`Scenery::earth_hours`]), from the one
//! it begins under to the last of them over the whole of the last lap.
//!
//! The hour only changes while all who play are out on the Moon with no
//! portal in sight, so that nobody sees the light nor the shadows jump: one
//! comes back to the Earth a while later. The finish line may well be on the
//! Earth, then, in the middle of a visit to it: the visit the last lap begins
//! in is under the last sky already.

use bevy::prelude::*;

use super::lamps::Lamp;
use super::mirror::{MirrorLook, MirrorMaterial, deep, sky_map};
use super::props::row_points;
use super::realm::Gates;
use super::scenery::{Scenery, SkyStyle};
use super::sea::SeaWater;
use super::sky::Palette;
use super::terrain::{Terrain, is_earth_realm};
use super::{WorldRoot, sky};
use crate::bike::Player;
use crate::circuits::{Circuits, CurrentCircuit};
use crate::menu::GameState;
use crate::race::{Progress, Rules};
use crate::track::Track;

/// The light of a street lamp by night (lm), and its colour.
const STREET_LUMENS: f32 = 260_000.0;
const STREET_LIGHT: Color = Color::srgb(1.0, 0.86, 0.66);
/// Where a street lamp's light is: how high over its foot, and how far in
/// over the road (m).
const STREET_LAMP: (f32, f32) = (7.8, 2.6);

/// The sky over the Earth of the circuit in use, in place of its first one
/// ([`Scenery::earth_sky`]); nothing for that one, as out of a race.
#[derive(Resource, Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct EarthHour(pub Option<SkyStyle>);

impl EarthHour {
    /// The sky over the Earth of a circuit, if it has one of its own.
    pub fn over(&self, scenery: &Scenery) -> Option<SkyStyle> {
        scenery.split_sky().map(|first| self.0.unwrap_or(first))
    }
}

pub struct HoursPlugin;

impl Plugin for HoursPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<EarthHour>()
            .add_systems(
                Update,
                (
                    pass_the_day.run_if(in_state(GameState::Race)),
                    light_the_sea,
                )
                    .chain()
                    .before(sky::light_the_sky),
            )
            .add_systems(OnExit(GameState::Race), begin_again);
    }
}

/// The sky, of `first` and the `later` ones, over visit number `visit` to
/// the Earth (0 the one a race begins in) of a race of so many `laps`, or of
/// one with no end, which goes round them all again and again.
pub fn sky_of(first: SkyStyle, later: &[SkyStyle], visit: u32, laps: Option<u32>) -> SkyStyle {
    let last = later.len();
    let hour = match laps {
        // (Its only lap is its last one.)
        Some(0 | 1) => last,
        Some(laps) => {
            let share = visit as f32 / (laps - 1) as f32;
            (last as f32 * share.min(1.0)).round() as usize
        }
        None => visit as usize % (last + 1),
    };
    match hour {
        0 => first,
        hour => later[hour - 1],
    }
}

/// Moves the day on while all who play are far from the Earth, and puts it
/// back at its beginning as a race begins.
fn pass_the_day(
    current: Res<CurrentCircuit>,
    circuits: Res<Circuits>,
    rules: Option<Res<Rules>>,
    gates: Res<Gates>,
    track: Res<Track>,
    players: Query<(&Progress, &Transform), With<Player>>,
    mut hour: ResMut<EarthHour>,
) {
    let scenery = &circuits.get(*current).scenery;
    let (Some(first), later) = (scenery.split_sky(), scenery.earth_hours) else {
        hour.set_if_neq(EarthHour(None));
        return;
    };
    if later.is_empty() || players.is_empty() {
        return;
    }
    let laps = players.iter().map(|(progress, _)| progress.laps).max();
    let lap = track.lap_length();
    let begins = (players.iter()).all(|(progress, _)| progress.distance(lap) < lap / 6.0);
    let away = (players.iter()).all(|(_, at)| gates.far_from_the_earth(at.translation));
    let visit = match laps {
        _ if begins => 0,
        Some(laps) if away => laps + 1,
        _ => return,
    };
    let of = rules.and_then(|rules| rules.mode.laps(rules.laps));
    let sky = sky_of(first, later, visit, of);
    hour.set_if_neq(EarthHour((sky != first).then_some(sky)));
}

fn begin_again(mut hour: ResMut<EarthHour>) {
    hour.set_if_neq(EarthHour::default());
}

/// The sea mirrors the sky of the hour, its shores as light as that one
/// leaves them.
fn light_the_sea(
    (current, circuits, hour): (Res<CurrentCircuit>, Res<Circuits>, Res<EarthHour>),
    seas: Query<(&SeaWater, &ChildOf)>,
    roots: Query<&WorldRoot>,
    mut materials: ResMut<Assets<MirrorMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut lit: Local<EarthHour>,
) {
    if *lit == *hour {
        return;
    }
    *lit = *hour;
    let scenery = &circuits.get(*current).scenery;
    let (Some(first), Some(now)) = (scenery.split_sky(), hour.over(scenery)) else {
        return;
    };
    let (mapped, palette) = (Palette::of(first), Palette::of(now));
    for (sea, parent) in &seas {
        if !roots.get(parent.0).is_ok_and(|root| root.0 == current.0) {
            continue;
        }
        let mirror = sea.mirror.as_ref();
        if let Some(mut material) = mirror.and_then(|mirror| materials.get_mut(mirror)) {
            material.look = MirrorLook {
                shores: Vec4::splat(palette.brightness() / mapped.brightness()),
                ..MirrorLook::under(&palette, deep(scenery.water))
            };
            material.sky = images.add(sky_map(&palette));
        }
    }
}

/// The street lamps on the Earth of a circuit whose day goes by, which light
/// the road by night.
pub(super) fn street_lamps(track: &Track, terrain: &Terrain, scenery: &Scenery) -> Vec<Lamp> {
    if scenery.earth_hours.is_empty() {
        return Vec::new();
    }
    let (high, over) = STREET_LAMP;
    (scenery.lamps.iter())
        .flat_map(|row| {
            let inward = row.side.sign() * (row.lateral - over);
            row_points(track, row)
                .into_iter()
                .map(move |(index, foot)| {
                    let road = track.surface_point(index, 0.0).y;
                    let foot = terrain.height(foot).max(road - 1.0);
                    let at = track.offset_point(index, inward);
                    Vec3::new(at.x, foot + high, at.y)
                })
        })
        .filter(|at| is_earth_realm(at.xz()))
        .map(|at| Lamp {
            at,
            color: STREET_LIGHT,
            lumens: STREET_LUMENS,
        })
        .collect()
}

#[cfg(any(test, feature = "testing"))]
pub mod tests {
    use super::*;
    use crate::race::Mode;

    /// Every circuit whose day goes by is split, begins its race under its
    /// first sky, and ends it under its last one, which is the night; and
    /// the hour changes on the Moon alone, out of sight of its portals.
    pub fn the_day_goes_by_out_on_the_moon_on(circuits: &'static Circuits) {
        for index in 0..circuits.len() {
            let circuit = circuits.get(CurrentCircuit(index));
            let scenery = &circuit.scenery;
            let Some(&last) = scenery.earth_hours.last() else {
                continue;
            };
            let first = scenery.split_sky().expect("a sky for the Earth");
            assert_eq!(last, SkyStyle::Night, "{}", circuit.name);
            let track = Track::new(&circuit.layout);
            let lap = track.lap_length();
            let mut app = App::new();
            app.insert_resource(*circuits)
                .insert_resource(CurrentCircuit(index))
                .insert_resource(Rules {
                    mode: Mode::Race,
                    laps: 3,
                })
                .insert_resource(Gates::of(&track, scenery))
                .insert_resource(track)
                .init_resource::<EarthHour>()
                .add_systems(Update, pass_the_day);
            let rider = app
                .world_mut()
                .spawn((Player, Progress::default(), Transform::default()))
                .id();
            let mut before = first;
            for step in 0..(3.0 * lap / 10.0) as u32 {
                let along = step as f32 * 10.0;
                let track = app.world().resource::<Track>();
                let at = track.surface_point(track.index_at(along % lap), 0.0);
                *app.world_mut().get_mut::<Transform>(rider).unwrap() =
                    Transform::from_translation(at);
                let mut progress = app.world_mut().get_mut::<Progress>(rider).unwrap();
                progress.laps = (along / lap) as u32;
                progress.along = along % lap;
                app.update();
                let sky = app.world().resource::<EarthHour>().over(scenery).unwrap();
                if sky != before {
                    let gates = app.world().resource::<Gates>();
                    assert!(gates.far_from_the_earth(at), "{along} m");
                }
                if along >= 2.0 * lap {
                    assert_eq!(sky, last, "{along} m into the race");
                }
                if step == 0 {
                    assert_eq!(sky, first);
                }
                before = sky;
            }
        }
    }

    const LATER: [SkyStyle; 4] = [
        SkyStyle::Temperate,
        SkyStyle::GoldenHour,
        SkyStyle::Dusk,
        SkyStyle::Night,
    ];

    fn over(visit: u32, laps: Option<u32>) -> SkyStyle {
        sky_of(SkyStyle::Daybreak, &LATER, visit, laps)
    }

    #[test]
    fn the_whole_of_the_last_lap_is_by_night_however_many_there_are() {
        for laps in 1..=9 {
            // It begins in the visit its lap line is in, and ends in the next.
            assert_eq!(over(laps - 1, Some(laps)), SkyStyle::Night, "{laps} laps");
            assert_eq!(over(laps, Some(laps)), SkyStyle::Night, "{laps} laps");
        }
    }

    #[test]
    fn the_day_goes_by_from_its_beginning_and_never_back() {
        for laps in 2..=9 {
            assert_eq!(over(0, Some(laps)), SkyStyle::Daybreak);
            let hour = |visit| {
                let sky = over(visit, Some(laps));
                LATER.iter().position(|&later| later == sky)
            };
            assert!((0..laps).all(|visit| hour(visit) <= hour(visit + 1)));
        }
        // In five laps, an hour to each.
        let day: Vec<SkyStyle> = (0..5).map(|visit| over(visit, Some(5))).collect();
        assert_eq!(day[1..], LATER);
    }

    #[test]
    fn a_race_with_no_end_goes_through_one_day_after_another() {
        assert_eq!(over(4, None), SkyStyle::Night);
        assert_eq!(over(5, None), SkyStyle::Daybreak);
    }
}
