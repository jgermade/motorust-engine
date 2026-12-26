//! The controls tuned while the game is played: with `MOTORUST_CONTROLS`
//! naming a file, how the keys and the stick steer is read from it, and read
//! again each time it changes, so that one way of steering can be tried after
//! another without leaving the race. What changed is said on screen, and it
//! takes hold a few seconds after ([`WARNING`]), not in the middle of the
//! bend it was read in. For development, on the desktop only; without the
//! variable nothing here does anything.
//!
//! The file has a `key=value` on each line (`#` begins a comment):
//!
//! ```text
//! name=Proportional 1
//! say=Half the stick, half the turn
//! # The keys (left out, they steer as the options say).
//! keys_max=1.9
//! keys_start=2
//! keys_accel=4
//! # The stick (the same).
//! stick_max=2.1
//! stick_curve=1.3
//! # The players ride through the other bikes: what would have been a hit is
//! # only written down, so that a fall is always the riding's.
//! bikes=through
//! ```
//!
//! While it is on, each moment marked (see [`crate::ride_log`]) also leaves
//! pictures of the game beside the file, in `pictures/`: two frames, one
//! after the other, so that what flickers can be told.
//!
//! What is asked is the turn, and not the steering that gives it (see
//! [`super::hands`]).

use std::path::PathBuf;
use std::time::SystemTime;

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};

use super::hands::{KeysTurn, StickTurns};

use crate::hud::UiFont;

/// The variable that names the file.
const VAR: &str = "MOTORUST_CONTROLS";
/// How often the file is looked at (s).
const LOOK_EVERY: f32 = 0.5;
/// How long after it is said on screen a change takes hold (s), and how long
/// it stays said once it has.
const WARNING: f32 = 3.0;
const SAID_FOR: f32 = 7.0;

/// A way of steering to try: its name, what is said of it, and how the keys
/// and the stick steer with it (as the options say, where it has none).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trial {
    pub name: String,
    pub say: String,
    pub keys: Option<KeysTurn>,
    pub stick: Option<StickTurns>,
    /// Whether the players ride through the other bikes.
    pub through: bool,
}

impl Trial {
    /// Reads one from the text of a file, or says what is wrong with it.
    pub fn read(text: &str) -> Result<Self, String> {
        let mut trial = Self::default();
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| format!("no `=` in {line:?}"))?;
            let (key, value) = (key.trim(), value.trim());
            match key {
                "name" => trial.name = value.to_string(),
                "say" => trial.say = value.to_string(),
                "bikes" => {
                    trial.through = match value {
                        "through" => true,
                        "solid" => false,
                        _ => return Err(format!("bikes are through or solid, not {value:?}")),
                    }
                }
                _ => {
                    let number = value
                        .parse::<f32>()
                        .ok()
                        .filter(|number| number.is_finite() && *number > 0.0)
                        .ok_or_else(|| format!("{key}: {value:?} is no number over 0"))?;
                    trial.set(key, number)?;
                }
            }
        }
        if trial.name.is_empty() {
            return Err("it has no name".into());
        }
        Ok(trial)
    }

    fn set(&mut self, key: &str, number: f32) -> Result<(), String> {
        let place = if let Some(key) = key.strip_prefix("keys_") {
            let keys = self.keys.get_or_insert_default();
            match key {
                "max" => &mut keys.max,
                "start" => &mut keys.start,
                "accel" => &mut keys.accel,
                "back_start" => &mut keys.back_start,
                "back_accel" => &mut keys.back_accel,
                "through" => &mut keys.through,
                _ => return Err(format!("no such thing as keys_{key}")),
            }
        } else if let Some(key) = key.strip_prefix("stick_") {
            let stick = self.stick.get_or_insert_default();
            match key {
                "max" => &mut stick.max,
                "curve" => &mut stick.curve,
                "follow" => &mut stick.follow,
                "back" => &mut stick.back,
                _ => return Err(format!("no such thing as stick_{key}")),
            }
        } else {
            return Err(format!("no such thing as {key}"));
        };
        *place = number;
        Ok(())
    }
}

/// A player's bike where another is, ridden through: how hard a hit it would
/// have been (0 to 1), and whether the player would have gone down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    pub player: Entity,
    pub other: Entity,
    pub strength: f32,
    pub falls: bool,
}

/// The way of steering being tried, and the one about to be.
#[derive(Resource, Default)]
pub struct LiveControls {
    path: Option<PathBuf>,
    changed: Option<SystemTime>,
    since: f32,
    trial: Option<Trial>,
    next: Option<(Trial, f32)>,
    /// How much longer the one being tried stays said (s).
    said: f32,
    /// The bikes the players are riding through in this step.
    pub touches: Vec<Touch>,
}

impl LiveControls {
    /// Whether the players ride through the other bikes.
    pub fn through(&self) -> bool {
        self.trial.as_ref().is_some_and(|trial| trial.through)
    }

    pub fn trial(&self) -> Option<&Trial> {
        self.trial.as_ref()
    }

    /// A trial read: the first at once, the others after their warning.
    pub(super) fn take(&mut self, trial: Trial) {
        if self.trial.is_none() {
            (self.trial, self.said) = (Some(trial), SAID_FOR);
        } else if self.trial.as_ref() != Some(&trial) {
            self.next = Some((trial, WARNING));
        } else {
            self.next = None;
        }
    }

    /// `dt` seconds go by. Whether the trial changed.
    fn goes_on(&mut self, dt: f32) -> bool {
        self.said = (self.said - dt).max(0.0);
        let Some((_, left)) = &mut self.next else {
            return false;
        };
        *left -= dt;
        if *left > 0.0 {
            return false;
        }
        self.trial = self.next.take().map(|(trial, _)| trial);
        self.said = SAID_FOR;
        true
    }

    /// What is said on screen: the headline, and the line under it.
    fn words(&self) -> (String, String) {
        if let Some((next, left)) = &self.next {
            let headline = format!("{} · {:.0}", next.name, left.ceil().max(1.0));
            return (headline, next.say.clone());
        }
        match &self.trial {
            Some(trial) if self.said > 0.0 => (trial.name.clone(), trial.say.clone()),
            Some(trial) => (String::new(), trial.name.clone()),
            None => default(),
        }
    }
}

pub struct LiveControlsPlugin;

impl Plugin for LiveControlsPlugin {
    fn build(&self, app: &mut App) {
        let path = std::env::var_os(VAR)
            .filter(|_| !cfg!(target_arch = "wasm32"))
            .map(PathBuf::from);
        let on = path.is_some();
        app.insert_resource(LiveControls { path, ..default() });
        if on {
            app.add_systems(Update, ((look, say).chain(), take_pictures));
        }
    }
}

/// Reads the file when it has changed.
fn look(time: Res<Time<Real>>, mut live: ResMut<LiveControls>) {
    let dt = time.delta_secs();
    if live.goes_on(dt) {
        info!("Controls tried: {:?}", live.trial);
    }
    live.since += dt;
    if live.since < LOOK_EVERY && live.changed.is_some() {
        return;
    }
    live.since = 0.0;
    let Some(path) = live.path.clone() else {
        return;
    };
    let changed = std::fs::metadata(&path).and_then(|about| about.modified());
    let Ok(changed) = changed else { return };
    if live.changed == Some(changed) {
        return;
    }
    live.changed = Some(changed);
    let read = std::fs::read_to_string(&path).map_err(|error| error.to_string());
    match read.and_then(|text| Trial::read(&text)) {
        Ok(trial) => live.take(trial),
        Err(error) => warn!("{}: {error}", path.display()),
    }
}

/// Takes the pictures of a moment marked: this frame's and the next one's.
fn take_pictures(
    live: Res<LiveControls>,
    keyboard: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    mut left: Local<u32>,
    mut stamp: Local<u64>,
    mut commands: Commands,
) {
    if crate::ride_log::marked(&keyboard, &gamepads) {
        *left = 2;
        *stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
    }
    let Some(folder) = live.path.as_ref().and_then(|path| path.parent()) else {
        return;
    };
    if *left == 0 {
        return;
    }
    *left -= 1;
    let folder = folder.join("pictures");
    let path = folder.join(format!("{}-{}.png", *stamp, 2 - *left));
    commands
        .spawn(Screenshot::primary_window())
        .observe(move |taken: On<ScreenshotCaptured>| {
            // (Written down apart: it takes several frames' time.)
            let (image, folder, path) = (taken.image.clone(), folder.clone(), path.clone());
            std::thread::spawn(move || {
                let written = std::fs::create_dir_all(&folder)
                    .map_err(|error| error.to_string())
                    .and_then(|()| image.try_into_dynamic().map_err(|error| error.to_string()))
                    .and_then(|image| {
                        let image = image.to_rgb8();
                        image.save(&path).map_err(|error| error.to_string())
                    });
                match written {
                    Ok(()) => info!("Picture taken: {}", path.display()),
                    Err(error) => warn!("{}: {error}", path.display()),
                }
            });
        });
}

/// The two lines on screen.
#[derive(Component, Clone, Copy, PartialEq)]
enum Said {
    Headline,
    Under,
}

/// Says on screen what is being tried, over whatever is there.
fn say(
    live: Res<LiveControls>,
    font: Option<Res<UiFont>>,
    mut lines: Query<(&Said, &mut Text)>,
    mut commands: Commands,
) {
    if lines.is_empty() {
        let font = font.map_or_else(default, |font| font.0.clone());
        commands
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    top: percent(9),
                    width: percent(100),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    ..default()
                },
                GlobalZIndex(900),
                Pickable::IGNORE,
            ))
            .with_children(|parent| {
                for (said, size) in [(Said::Headline, 30.0), (Said::Under, 17.0)] {
                    parent.spawn((
                        said,
                        Text::default(),
                        TextFont {
                            font: font.clone().into(),
                            font_size: FontSize::Px(size),
                            ..default()
                        },
                        TextColor(Color::srgb(1.0, 0.78, 0.25)),
                        TextShadow::default(),
                    ));
                }
            });
        return;
    }
    let (headline, under) = live.words();
    for (said, mut text) in &mut lines {
        let words = match said {
            Said::Headline => &headline,
            Said::Under => &under,
        };
        if text.0 != *words {
            text.0.clone_from(words);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_read_and_a_wrong_one_refused() {
        let trial = Trial::read("# a try\nname=One\nsay=a = b\nkeys_max=1.5\n").unwrap();
        assert_eq!((trial.name.as_str(), trial.say.as_str()), ("One", "a = b"));
        assert_eq!(trial.keys.unwrap().max, 1.5);
        assert_eq!(trial.keys.unwrap().start, KeysTurn::default().start);
        assert_eq!(trial.stick, None);
        assert!(!trial.through);
        assert!(Trial::read("name=a\nbikes=through").unwrap().through);
        for wrong in [
            "keys_max=1",
            "name=a\nkeys_max=x",
            "name=a\nkeys_max=0",
            "name=a\nkeys_nothing=1",
            "name=a\nnothing",
            "name=a\nbikes=1",
        ] {
            assert!(Trial::read(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_change_is_said_before_it_takes_hold() {
        let trial = |name: &str| Trial {
            name: name.into(),
            ..default()
        };
        let mut live = LiveControls::default();
        live.take(trial("one"));
        assert_eq!(live.trial().unwrap().name, "one", "the first at once");
        live.take(trial("two"));
        assert!(!live.goes_on(WARNING - 0.5));
        assert_eq!(live.trial().unwrap().name, "one");
        assert_eq!(live.words().0, "two · 1");
        assert!(live.goes_on(1.0));
        assert_eq!(live.trial().unwrap().name, "two");
        live.goes_on(SAID_FOR + 1.0);
        assert_eq!(live.words(), (String::new(), "two".into()));
    }
}
