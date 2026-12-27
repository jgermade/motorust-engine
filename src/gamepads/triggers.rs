//! What a DualSense's adaptive triggers feel like on a bike, and keeping them
//! so: the controller's own side of it, sending the effects, is
//! `super::apple`'s, on macOS.
//!
//! An effect is not sent once and taken for granted: the system drops it
//! when the game's window is left or the controller sleeps, and says nothing.
//! A [`Keeper`] looks at the mode each trigger says it is in, and sends its
//! effect again when it has lost it, and only then: sent again to a trigger
//! held down, an effect is felt as a step.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use super::VIBRATION_START;
use crate::bike::{BikeState, CollisionImpact};

/// The mode a trigger says it is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    Feedback,
    Weapon,
    Vibration,
    SlopeFeedback,
    /// It does not say.
    Unknown,
}

/// Why an effect is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// It is another one.
    Changed,
    /// The trigger is no longer in its mode.
    Lost,
}

/// The least between two effects sent to a trigger (s): a bike over bumps is
/// on the ground and off it from frame to frame, and a controller sent more
/// than it can take drops them.
const APART: f32 = 0.1;
/// How long a trigger has to say it is in its effect's mode (s): it only does
/// once the controller answers.
const ANSWERS: f32 = 0.4;

/// Keeps a trigger at the effect wanted.
#[derive(Default)]
pub struct Keeper {
    /// What it was last sent, and how long ago (s).
    sent: Option<TriggerEffect>,
    since: f32,
    /// Whether the trigger has said since that it has it: one that never
    /// says so has not lost it.
    seen: bool,
    /// How many times it has lost its effect.
    pub lost: u32,
    /// Whether it has ever said it had one: proof that they reach it.
    pub answers: bool,
}

impl Keeper {
    /// Whether `target` is to be sent to the trigger, that says it is in the
    /// mode `has`, `dt` seconds after the last call; and why.
    pub fn step(&mut self, target: TriggerEffect, has: Mode, dt: f32) -> Option<Why> {
        self.since += dt;
        self.seen |= self.sent.is_some_and(|sent| has == sent.mode());
        self.answers |= self.seen && has != Mode::Off;
        let why = match self.sent {
            None => Why::Changed,
            Some(_) if self.since < APART => return None,
            Some(sent) if !sent.is_substantially_equal(&target) => Why::Changed,
            Some(_) if self.since < ANSWERS => return None,
            Some(_) if self.seen && has != Mode::Unknown && has != target.mode() => Why::Lost,
            Some(_) => return None,
        };
        self.lost += (why == Why::Lost) as u32;
        self.sent = Some(target);
        self.since = 0.0;
        self.seen = false;
        Some(why)
    }

    /// What it was last sent.
    #[cfg(any(test, feature = "testing"))]
    pub fn sent(&self) -> Option<TriggerEffect> {
        self.sent
    }
}

/// Target effect configuration for a DualSense adaptive trigger.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(dead_code)]
pub enum TriggerEffect {
    /// Effect is turned off (normal free trigger travel).
    Off,
    /// Constant resistance from `start_position` onwards.
    Feedback {
        start_position: f32,
        resistive_strength: f32,
    },
    /// Linear slope resistance between start and end positions.
    SlopeFeedback {
        start_position: f32,
        end_position: f32,
        start_strength: f32,
        end_strength: f32,
    },
    /// Haptic vibration directly inside the trigger motor.
    Vibration {
        start_position: f32,
        amplitude: f32,
        frequency: f32,
    },
    /// Weapon-style resistance with a break point.
    Weapon {
        start_position: f32,
        end_position: f32,
        resistive_strength: f32,
    },
}

impl TriggerEffect {
    /// The mode a trigger is in with it.
    pub fn mode(&self) -> Mode {
        match self {
            TriggerEffect::Off => Mode::Off,
            TriggerEffect::Feedback { .. } => Mode::Feedback,
            TriggerEffect::SlopeFeedback { .. } => Mode::SlopeFeedback,
            TriggerEffect::Vibration { .. } => Mode::Vibration,
            TriggerEffect::Weapon { .. } => Mode::Weapon,
        }
    }

    /// Checks whether two effects are close enough in values to skip re-sending redundant HID packets.
    pub fn is_substantially_equal(&self, other: &Self) -> bool {
        match (self, other) {
            (TriggerEffect::Off, TriggerEffect::Off) => true,
            (
                TriggerEffect::Feedback {
                    start_position: s1,
                    resistive_strength: r1,
                },
                TriggerEffect::Feedback {
                    start_position: s2,
                    resistive_strength: r2,
                },
            ) => (s1 - s2).abs() < 0.04 && (r1 - r2).abs() < 0.04,
            (
                TriggerEffect::SlopeFeedback {
                    start_position: s1,
                    end_position: e1,
                    start_strength: st1,
                    end_strength: et1,
                },
                TriggerEffect::SlopeFeedback {
                    start_position: s2,
                    end_position: e2,
                    start_strength: st2,
                    end_strength: et2,
                },
            ) => {
                (s1 - s2).abs() < 0.04
                    && (e1 - e2).abs() < 0.04
                    && (st1 - st2).abs() < 0.04
                    && (et1 - et2).abs() < 0.04
            }
            (
                TriggerEffect::Vibration {
                    start_position: s1,
                    amplitude: a1,
                    frequency: f1,
                },
                TriggerEffect::Vibration {
                    start_position: s2,
                    amplitude: a2,
                    frequency: f2,
                },
            ) => (s1 - s2).abs() < 0.04 && (a1 - a2).abs() < 0.04 && (f1 - f2).abs() < 0.04,
            (
                TriggerEffect::Weapon {
                    start_position: s1,
                    end_position: e1,
                    resistive_strength: r1,
                },
                TriggerEffect::Weapon {
                    start_position: s2,
                    end_position: e2,
                    resistive_strength: r2,
                },
            ) => (s1 - s2).abs() < 0.04 && (e1 - e2).abs() < 0.04 && (r1 - r2).abs() < 0.04,
            _ => false,
        }
    }
}

/// Computes realistic adaptive trigger sensations based on the bike's physical state, inputs, and collision impact.
/// Both triggers offer gradual resistance (zero at the beginning, subtle resistance at the end of the stroke),
/// with a soft vibration pulse upon colliding with other bikes.
/// Returns (LeftTrigger / Brake, RightTrigger / Throttle).
pub fn bike_effects(
    state: &BikeState,
    impact: Option<&CollisionImpact>,
) -> (TriggerEffect, TriggerEffect) {
    if !state.grounded {
        // Airborne: free triggers without resistance.
        return (TriggerEffect::Off, TriggerEffect::Off);
    }

    // Soft vibration when colliding with other bikes.
    if let Some(imp) = impact.filter(|i| i.timer > 0.0) {
        let amplitude = (0.35 + 0.35 * imp.intensity).clamp(0.40, 0.75);
        let collision_vibe = TriggerEffect::Vibration {
            start_position: VIBRATION_START,
            amplitude,
            frequency: 0.45,
        };
        return (collision_vibe, collision_vibe);
    }

    // Right trigger (Throttle) and Left trigger (Brake): equalized gradual profile.
    // Free for initial travel, transitioning with a very gentle slope to a soft, light resistance at the end.
    let gradual_profile = TriggerEffect::SlopeFeedback {
        start_position: 0.35,
        end_position: 1.0,
        start_strength: 0.0,
        end_strength: 0.16,
    };

    (gradual_profile, gradual_profile)
}

#[cfg(any(test, feature = "testing"))]
mod tests {
    use super::*;
    use bevy::math::Vec2;

    #[test]
    fn trigger_effect_substantially_equal_detects_tolerances() {
        let e1 = TriggerEffect::SlopeFeedback {
            start_position: 0.10,
            end_position: 1.0,
            start_strength: 0.0,
            end_strength: 0.25,
        };
        let e2 = TriggerEffect::SlopeFeedback {
            start_position: 0.11,
            end_position: 1.0,
            start_strength: 0.0,
            end_strength: 0.26,
        };
        assert!(e1.is_substantially_equal(&e2));

        let e3 = TriggerEffect::SlopeFeedback {
            start_position: 0.10,
            end_position: 1.0,
            start_strength: 0.0,
            end_strength: 0.40,
        };
        assert!(!e1.is_substantially_equal(&e3));

        assert!(TriggerEffect::Off.is_substantially_equal(&TriggerEffect::Off));
        assert!(!TriggerEffect::Off.is_substantially_equal(&e1));
    }

    #[test]
    fn airborne_bike_disables_throttle_resistance() {
        let mut state = BikeState::parked_at((Vec2::ZERO, 0.0));
        state.grounded = false;
        state.speed = 30.0;

        let (left, right) = bike_effects(&state, None);
        assert_eq!(right, TriggerEffect::Off);
        assert_eq!(left, TriggerEffect::Off);
    }

    #[test]
    fn grounded_triggers_provide_gradual_soft_resistance_without_vibration() {
        let mut state = BikeState::parked_at((Vec2::ZERO, 0.0));
        state.grounded = true;
        state.speed = 40.0;
        state.grass = 1.0;

        let (left, right) = bike_effects(&state, None);

        // Right trigger (Throttle): gradual slope resistance starting at zero.
        match right {
            TriggerEffect::SlopeFeedback {
                start_strength,
                end_strength,
                start_position,
                end_position,
            } => {
                assert_eq!(start_strength, 0.0);
                assert!((0.12..=0.20).contains(&end_strength));
                assert!((0.30..=0.40).contains(&start_position));
                assert_eq!(end_position, 1.0);
            }
            _ => panic!("Expected SlopeFeedback on right trigger"),
        }

        // Left trigger (Brake): gradual slope resistance starting at zero, no vibration.
        match left {
            TriggerEffect::SlopeFeedback {
                start_strength,
                end_strength,
                start_position,
                end_position,
            } => {
                assert_eq!(start_strength, 0.0);
                assert!((0.12..=0.20).contains(&end_strength));
                assert!((0.30..=0.40).contains(&start_position));
                assert_eq!(end_position, 1.0);
            }
            _ => panic!("Expected SlopeFeedback on left trigger without vibration"),
        }
    }

    #[test]
    fn collision_impact_triggers_soft_vibration() {
        let mut state = BikeState::parked_at((Vec2::ZERO, 0.0));
        state.grounded = true;
        state.speed = 35.0;
        let impact = CollisionImpact {
            timer: 0.15,
            intensity: 0.6,
            ..Default::default()
        };

        let (left, right) = bike_effects(&state, Some(&impact));
        match (left, right) {
            (
                TriggerEffect::Vibration {
                    amplitude: a1,
                    start_position: s1,
                    ..
                },
                TriggerEffect::Vibration {
                    amplitude: a2,
                    start_position: s2,
                    ..
                },
            ) => {
                assert!((0.40..=0.75).contains(&a1));
                assert!((0.40..=0.75).contains(&a2));
                // Never at rest: the trigger would read as pressed.
                assert_eq!((s1, s2), (VIBRATION_START, VIBRATION_START));
            }
            _ => panic!("Expected soft vibration during collision impact"),
        }
    }

    const SLOPE: TriggerEffect = TriggerEffect::SlopeFeedback {
        start_position: 0.35,
        end_position: 1.0,
        start_strength: 0.0,
        end_strength: 0.16,
    };
    const FRAME: f32 = 1.0 / 60.0;

    /// The times an effect is sent in `frames`, the trigger's own mode and
    /// the effect wanted at each frame `at(frame)`.
    fn sent(keeper: &mut Keeper, frames: u32, at: impl Fn(u32) -> (TriggerEffect, Mode)) -> u32 {
        (0..frames)
            .filter(|&frame| {
                let (target, has) = at(frame);
                keeper.step(target, has, FRAME).is_some()
            })
            .count() as u32
    }

    #[test]
    fn a_trigger_gets_its_effect_at_once_and_only_once() {
        // Sent again to a trigger held down, it is felt as a step. Nor to one
        // that says it has it, nor to one that says nothing of it or never
        // says the mode it was sent.
        for has in [Mode::SlopeFeedback, Mode::Unknown, Mode::Off] {
            let mut keeper = Keeper::default();
            assert_eq!(keeper.step(SLOPE, Mode::Off, FRAME), Some(Why::Changed));
            assert_eq!(sent(&mut keeper, 6000, |_| (SLOPE, has)), 0, "{has:?}");
            assert_eq!(keeper.lost, 0);
        }
    }

    #[test]
    fn a_trigger_that_loses_its_effect_gets_it_back_soon() {
        let mut keeper = Keeper::default();
        keeper.step(SLOPE, Mode::Off, FRAME);
        sent(&mut keeper, 60, |_| (SLOPE, Mode::SlopeFeedback));
        // The system has taken it: back within half a second, once.
        let back = (0..60).find(|_| keeper.step(SLOPE, Mode::Off, FRAME) == Some(Why::Lost));
        assert!(back.is_some_and(|frame| frame < 30), "{back:?}");
        assert_eq!(keeper.lost, 1);
        assert_eq!(sent(&mut keeper, 600, |_| (SLOPE, Mode::Off)), 0);
    }

    #[test]
    fn a_bike_over_bumps_does_not_flood_the_controller() {
        let mut keeper = Keeper::default();
        // On the ground a frame, off it the next.
        let bumps = sent(&mut keeper, 600, |frame| match frame % 2 {
            0 => (SLOPE, Mode::Unknown),
            _ => (TriggerEffect::Off, Mode::Unknown),
        });
        assert!(bumps <= 110, "{bumps} times in 10 s");
        // And what it is left with is what is wanted in the end.
        sent(&mut keeper, 30, |_| (SLOPE, Mode::Unknown));
        assert_eq!(keeper.sent(), Some(SLOPE));
    }
}
