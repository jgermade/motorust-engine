//! What the hands ask of a bike, as the turn they want and not as the
//! steering that gives it. The steering's last stretch grips far harder than
//! the rest (see `CORNER_GRIP`): fast, 0.7 of it turns 0.7 and all of it
//! 2.4, so a hand that sets the steering has nearly all the turn in the
//! last of its travel. Here half as much asked for turns half as much, all
//! the way ([`steering_for`]). A turn of 1 is all a bike turns at its speed
//! without that last stretch.
//!
//! The stick steers so in its natural behaviour ([`StickMode::Natural`], the
//! default), and the keys and the stick in the ways of steering tried while
//! playing (see [`super::live_controls`]).

use serde::{Deserialize, Serialize};

use super::{BikeTuning, move_toward};
use crate::locale::Language;

/// How the stick steers, as Options > Control says: by the turn it asks for
/// (calmly, for most players, or quickly, which asks for a finer hand), by
/// its response and its limit with speed as it did at first (or the same,
/// quicker), or by the curves (see [`super::curves`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum StickMode {
    #[default]
    Natural,
    NaturalQuick,
    Classic,
    ClassicQuick,
    Bezier,
}

pub const STICK_MODES: [StickMode; 5] = [
    StickMode::Natural,
    StickMode::NaturalQuick,
    StickMode::Classic,
    StickMode::ClassicQuick,
    StickMode::Bezier,
];

/// How much sooner the bike follows the stick in its quick modes.
pub const QUICKER: f32 = 1.4;

impl StickMode {
    pub fn name(self, lang: Language) -> &'static str {
        match (self, lang) {
            (StickMode::Natural, _) => "Natural",
            (StickMode::NaturalQuick, Language::Spanish) => "Natural rápido",
            (StickMode::NaturalQuick, Language::English) => "Quick natural",
            (StickMode::Classic, Language::Spanish) => "Clásico",
            (StickMode::Classic, Language::English) => "Classic",
            (StickMode::ClassicQuick, Language::Spanish) => "Clásico rápido",
            (StickMode::ClassicQuick, Language::English) => "Quick classic",
            (StickMode::Bezier, _) => "Bézier",
        }
    }

    /// How the stick turns the bike with it, if by the turn it asks for.
    pub fn turns(self) -> Option<StickTurns> {
        match self {
            StickMode::Natural => Some(StickTurns::default()),
            StickMode::NaturalQuick => Some(StickTurns {
                follow: 7.0,
                back: 11.0,
                ..StickTurns::default()
            }),
            StickMode::Classic | StickMode::ClassicQuick | StickMode::Bezier => None,
        }
    }
}

/// How the keys turn the bike: how much at most, how fast the turn comes
/// (1/s) and how much faster it does the longer they are held (1/s²), the
/// same for how it goes once let go, and how fast it comes back to the
/// middle with the other side pressed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeysTurn {
    pub max: f32,
    pub start: f32,
    pub accel: f32,
    pub back_start: f32,
    pub back_accel: f32,
    pub through: f32,
}

impl Default for KeysTurn {
    fn default() -> Self {
        Self {
            max: 1.9,
            start: 2.0,
            accel: 4.0,
            back_start: 2.0,
            back_accel: 6.0,
            through: 14.0,
        }
    }
}

/// How the stick turns the bike: how much all the way over, the exponent of
/// its curve (1: as far as it is pushed), and how fast the turn follows it
/// into a bend and back out (1/s).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StickTurns {
    pub max: f32,
    pub curve: f32,
    pub follow: f32,
    pub back: f32,
}

impl Default for StickTurns {
    fn default() -> Self {
        Self {
            max: 1.9,
            curve: 2.1,
            follow: 5.0,
            back: 8.0,
        }
    }
}

/// The turn a hand is asking for, as it comes and goes (to the left).
#[derive(Clone, Copy, Debug, Default)]
pub struct HandTurn {
    turn: f32,
    pressed: f32,
    time: f32,
}

impl HandTurn {
    /// Goes on `dt` seconds with the keys at `pressed` (-1, 0 or 1).
    pub fn keys(&mut self, pressed: f32, how: &KeysTurn, dt: f32) -> f32 {
        if pressed != self.pressed {
            (self.pressed, self.time) = (pressed, 0.0);
        }
        // A millisecond at a time: the same at any frame rate.
        let steps = (dt * 1000.0).ceil().max(1.0);
        let dt = dt / steps;
        for _ in 0..steps as usize {
            if pressed != 0.0 && self.turn * pressed < 0.0 {
                // First back to the middle: the hold counts from there.
                self.turn = move_toward(self.turn, 0.0, how.through * dt);
                continue;
            }
            let (start, accel) = if pressed == 0.0 {
                (how.back_start, how.back_accel)
            } else {
                (how.start, how.accel)
            };
            let rate = start + accel * (self.time + 0.5 * dt);
            self.turn = move_toward(self.turn, pressed * how.max, rate * dt);
            self.time += dt;
        }
        self.turn
    }

    /// Goes on `dt` seconds with the stick pushed `travel` past its dead
    /// zone (-1 to 1).
    pub fn stick(&mut self, travel: f32, how: &StickTurns, dt: f32) -> f32 {
        let travel = travel.clamp(-1.0, 1.0);
        let target = how.max * travel.abs().powf(how.curve).copysign(travel);
        let further = target * self.turn >= 0.0 && target.abs() > self.turn.abs();
        let rate = if further { how.follow } else { how.back };
        self.turn = move_toward(self.turn, target, rate * dt);
        self.turn
    }
}

/// The steering (-1 to 1) with which a bike at `speed` (m/s) turns `turn`,
/// or all of it if it cannot turn so much.
pub fn steering_for(turn: f32, speed: f32, tuning: &BikeTuning) -> f32 {
    let asked = turn.abs();
    if tuning.turn_given(1.0, speed) <= asked {
        return 1f32.copysign(turn);
    }
    // It only ever turns more with more steering: halved in on.
    let (mut less, mut more) = (0.0, 1.0);
    for _ in 0..16 {
        let middle = 0.5 * (less + more);
        if tuning.turn_given(middle, speed) < asked {
            less = middle;
        } else {
            more = middle;
        }
    }
    (0.5 * (less + more)).copysign(turn) * f32::from(asked > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quick_stick_only_gets_there_sooner() {
        let (calm, quick) = (
            StickMode::Natural.turns().unwrap(),
            StickMode::NaturalQuick.turns().unwrap(),
        );
        assert_eq!((calm.max, calm.curve), (quick.max, quick.curve));
        let after = |how: &StickTurns, seconds: f32| {
            let mut hand = HandTurn::default();
            (0..(seconds * 100.0) as usize).fold(0.0, |_, _| hand.stick(1.0, how, 0.01))
        };
        assert!(after(&quick, 0.1) > 1.3 * after(&calm, 0.1));
        assert_eq!(after(&quick, 1.0), after(&calm, 1.0));
        assert!(
            [
                StickMode::Classic,
                StickMode::ClassicQuick,
                StickMode::Bezier
            ]
            .iter()
            .all(|mode| mode.turns().is_none())
        );
        assert_eq!(StickMode::default(), StickMode::Natural);
    }

    #[test]
    fn half_as_much_asked_for_turns_half_as_much() {
        for tuning in [
            BikeTuning::default(),
            BikeTuning::hovering(),
            BikeTuning::motocross(),
        ] {
            for speed in [8.0, 20.0, 45.0, tuning.max_speed] {
                let most = tuning.turn_given(1.0, speed);
                for turn in [0.0, 0.2, 0.7, 0.9, 1.4] {
                    let given = tuning.turn_given(steering_for(turn, speed, &tuning), speed);
                    assert!((given - turn.min(most)).abs() < 2e-3, "{turn} {given}");
                    assert_eq!(
                        steering_for(-turn, speed, &tuning),
                        -steering_for(turn, speed, &tuning)
                    );
                }
                assert_eq!(steering_for(9.0, speed, &tuning), 1.0);
            }
        }
    }

    #[test]
    fn a_dab_of_the_keys_turns_little_and_a_hold_all_there_is() {
        let how = KeysTurn::default();
        let after = |seconds: f32, dt: f32| {
            let mut hand = HandTurn::default();
            (0..(seconds / dt).round() as usize).fold(0.0, |_, _| hand.keys(1.0, &how, dt))
        };
        assert!(after(0.1, 0.01) < 0.3);
        assert_eq!(after(1.5, 0.01), how.max);
        // The same at any frame rate.
        assert!((after(0.3, 1.0 / 30.0) - after(0.3, 0.01)).abs() < 0.01);
    }

    #[test]
    fn the_other_side_pressed_goes_through_the_middle() {
        let how = KeysTurn::default();
        let mut hand = HandTurn::default();
        for _ in 0..100 {
            hand.keys(1.0, &how, 0.01);
        }
        let first = hand.keys(-1.0, &how, 0.01);
        assert!(first > 0.0 && first < how.max, "no jump: {first}");
        for _ in 0..30 {
            hand.keys(-1.0, &how, 0.01);
        }
        assert!(hand.turn < 0.0);
    }

    #[test]
    fn the_stick_goes_all_the_way_and_stops_where_it_is_held() {
        let how = StickTurns::default();
        let mut hand = HandTurn::default();
        for _ in 0..100 {
            hand.stick(-1.0, &how, 0.01);
        }
        assert_eq!(hand.turn, -how.max);
        for _ in 0..100 {
            hand.stick(0.5, &how, 0.01);
        }
        assert!((hand.turn - how.max * 0.5f32.powf(how.curve)).abs() < 1e-5);
    }
}
