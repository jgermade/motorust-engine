//! What a motocross player did in the air, told as they land it, under the
//! notices' place: the tricks' names, and how long a boost they gave; or
//! that they landed it badly. It pops as it comes, and fades.

use bevy::prelude::*;

use super::Outcome;
use super::hud::pop;
use crate::bike::stunts::{Done, Landed, Landing};
use crate::bike::{BikeState, LocalPlayer, Player, ridden_by};
use crate::locale::Language;
use crate::menu::GameState;
use crate::settings::Settings;

/// How long it is shown for, and how long of that it fades (s).
const SHOWN: f32 = 1.9;
const FADES: f32 = 0.5;
const GOLD: Color = Color::srgb(1.0, 0.82, 0.2);
const RED: Color = Color::srgb(1.0, 0.42, 0.3);

pub(super) struct StylePlugin;

impl Plugin for StylePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, tell_style.run_if(in_state(GameState::Race)));
    }
}

/// The text of a player's (0 or 1) tricks: the last flight told, and since
/// when (s).
#[derive(Component, Default)]
pub(super) struct Style {
    player: usize,
    size: f32,
    told: Option<u32>,
    since: f32,
}

impl Style {
    pub(super) fn of(player: usize, size: f32) -> Self {
        Self {
            player,
            size,
            told: None,
            since: SHOWN,
        }
    }
}

/// The names of what was `done`, one after another.
fn names(done: &Done, lang: Language) -> String {
    let spanish = lang == Language::Spanish;
    let times = |turns: u8, one: &str, more: [&str; 2]| match turns {
        0 => None,
        1 => Some(one.to_string()),
        2 => Some(format!("{} {one}", more[0])),
        _ => Some(format!("{} {one}", more[1])),
    };
    let more = if spanish {
        ["DOBLE", "TRIPLE"]
    } else {
        ["DOUBLE", "TRIPLE"]
    };
    let named =
        |done: bool, es: &str, en: &str| done.then(|| if spanish { es } else { en }.to_string());
    let turned = Some(u32::from(done.round) * 360).filter(|&round| round > 0);
    let back = if spanish { "MORTAL ATRÁS" } else { "BACKFLIP" };
    let front = if spanish {
        "MORTAL ADELANTE"
    } else {
        "FRONTFLIP"
    };
    let tricks = [
        times(done.back, back, more),
        times(done.front, front, more),
        turned.map(|round| round.to_string()),
        named(done.stretch, "PLANCHA", "STRETCH"),
        named(done.heel_click, "TALONES", "HEEL CLICK"),
        named(done.leg_over, "PIERNA FUERA", "LEG OVER"),
    ];
    let tricks: Vec<String> = tricks.into_iter().flatten().collect();
    if tricks.is_empty() && done.whip {
        return if spanish { "LÁTIGO" } else { "WHIP" }.into();
    }
    tricks.join(" + ")
}

/// What is told of a flight that has landed.
fn told(landed: &Landed, lang: Language) -> (String, Color) {
    let names = names(&landed.done, lang);
    match landed.landing {
        Landing::Clean if !names.is_empty() => (format!("{names}  +{:.1} s", landed.boost), GOLD),
        Landing::Bad => (
            match lang {
                Language::Spanish => "¡Mal aterrizaje!",
                Language::English => "Bad landing!",
            }
            .into(),
            RED,
        ),
        _ => (String::new(), GOLD),
    }
}

fn tell_style(
    time: Res<Time>,
    settings: Res<Settings>,
    outcome: Option<Res<Outcome>>,
    bikes: Query<(&BikeState, Has<Player>, Option<&LocalPlayer>)>,
    mut texts: Query<(&mut Style, &mut Text, &mut TextColor, &mut TextFont)>,
) {
    for (mut style, mut text, mut color, mut font) in &mut texts {
        let player = bikes
            .iter()
            .find(|(_, player, local)| ridden_by(*player, *local) == Some(style.player));
        let Some((state, ..)) = player else { continue };
        let landed = &state.stunt.last;
        // (What was landed before it was first looked at is not told.)
        let known = *style.told.get_or_insert(landed.count);
        if known != landed.count {
            style.told = Some(landed.count);
            style.since = 0.0;
            let (what, tint) = told(landed, settings.language);
            text.0 = what;
            color.0 = tint;
        } else if style.since > SHOWN {
            if !text.0.is_empty() {
                text.0.clear();
            }
            continue;
        }
        style.since += time.delta_secs();
        let left = ((SHOWN - style.since) / FADES).clamp(0.0, 1.0);
        let left = if outcome.is_some() { 0.0 } else { left };
        color.0.set_alpha(left);
        font.font_size = FontSize::Px((style.size * (1.0 + 0.35 * pop(style.since))).round());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flight_is_told_by_what_was_done_in_it() {
        let done = Done {
            back: 2,
            stretch: true,
            whip: true,
            ..default()
        };
        assert_eq!(names(&done, Language::English), "DOUBLE BACKFLIP + STRETCH");
        assert_eq!(
            names(&done, Language::Spanish),
            "DOBLE MORTAL ATRÁS + PLANCHA"
        );
        let round = Done {
            round: 2,
            ..default()
        };
        assert_eq!(names(&round, Language::English), "720");
        let whipped = Done {
            whip: true,
            ..default()
        };
        let landed = |done, landing| Landed {
            count: 1,
            done,
            landing,
            boost: 1.24,
        };
        let clean = told(&landed(whipped, Landing::Clean), Language::English);
        assert_eq!(clean.0, "WHIP  +1.2 s");
        // Landed badly it is all lost, whatever it was; a fall is seen.
        let bad = told(&landed(done, Landing::Bad), Language::English);
        assert_eq!(bad.0, "Bad landing!");
        assert!(
            told(&landed(done, Landing::Fall), Language::English)
                .0
                .is_empty()
        );
    }

    #[test]
    fn a_rival_s_tricks_are_not_told_to_the_second_player() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Settings>()
            .add_systems(Update, tell_style);
        let state = || BikeState::parked_at((Vec2::ZERO, 0.0));
        // The rivals first, as on the grid.
        let rival = app.world_mut().spawn(state()).id();
        let second = app.world_mut().spawn((state(), LocalPlayer(1))).id();
        app.world_mut().spawn((state(), Player, LocalPlayer(0)));
        let text = (Text::new(""), TextColor(GOLD), TextFont::default());
        let told = app.world_mut().spawn((Style::of(1, 20.0), text)).id();
        app.update();
        let mut land = |bike: Entity| {
            let mut state = app.world_mut().get_mut::<BikeState>(bike).unwrap();
            state.stunt.last = Landed {
                count: state.stunt.last.count + 1,
                done: Done {
                    back: 1,
                    ..default()
                },
                landing: Landing::Clean,
                boost: 1.0,
            };
            app.update();
            app.world().get::<Text>(told).unwrap().0.clone()
        };
        assert_eq!(land(rival), "");
        assert!(land(second).contains("+1.0 s"));
    }
}
