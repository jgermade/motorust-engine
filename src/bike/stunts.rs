//! What a motocross bike's rider does in the air, off a jump that gives them
//! the time: tricks with the body, with the control that pulls a wheelie on
//! the ground, and turns of the whole bike, with the one that burns the
//! nitro where the bikes hover (and pulls a wheelie too on the ground).
//!
//! - **Tricks** ([`Trick`]): held, the rider goes out into it, and comes back
//!   when it is let go. Which one, by what else is held as it is pressed:
//!   nothing, the stretch, flat out behind the bars; the brake, the heels
//!   clicked together over them; the steering, a leg thrown over the back of
//!   the bike to that side, the bike whipped with it.
//! - **Turns** ([`Spin`]): backwards; forwards, with the brake; round, with
//!   the steering. Let go before a third of the way it comes back, later it
//!   goes on to the end of the turn; held on, it goes into another one.
//!
//! A trick is only begun by a control pressed in the air, or just before
//! ([`EARLY`]): a wheelie held over the lip of a jump is no trick. Nor is one
//! begun with no time left for it, as the flight is foreseen when the bike
//! takes off ([`foresee`]). What is up to the rider is to be back on the bike,
//! and the bike the right way up, when it lands: if it is not, the landing is
//! lost, or the rider falls ([`Landing`]). Landed well, what they did drives
//! the bike on, the longer the more it was ([`Stunt::style`]).

use std::f32::consts::TAU;

use bevy::prelude::*;

use super::{BikeInput, BikeState, BikeTuning};
use crate::geometry::{approach, forward, smoothstep};
use crate::track::Track;

/// What a rider does with their body in the air.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trick {
    /// Flat out behind the bars, holding on to them.
    Stretch,
    /// Both feet up over the bars, outside the arms, the heels together.
    HeelClick,
    /// A leg over the back of the bike, out to the other side.
    LegOver,
}

/// Which way the whole bike turns over, or round.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Spin {
    Back,
    Front,
    Round,
}

/// How long before the bike takes off a control may be pressed for a trick
/// to begin with it as it does (s).
const EARLY: f32 = 0.3;
/// How long the rider takes to go out into a trick, and to come back (s).
const OUT: f32 = 0.3;
const BACK: f32 = 0.26;
/// How much flight there has to be left for a trick to begin (s).
const TRICK_TAKES: f32 = 0.7;
/// How fast a turn goes at its fastest (rad/s), how fast it gets there and
/// back (1/s), and how it eases into its end (1/s).
const SPIN_RATE: f32 = 7.6;
const SPIN_RESPONSE: f32 = 9.0;
const SPIN_EASE: f32 = 6.5;
/// How much flight a whole turn takes, with room to land it (s).
const SPIN_TAKES: f32 = 1.05;
/// A second one is gone into with less by who dares.
const SPIN_DARES: f32 = 0.75;
/// Before this share of a turn, let go it comes back.
const COMMITTED: f32 = 0.33;
/// How far off the right way up (rad), or how far out in a trick (0 to 1),
/// the bike still lands well; and further than which, not at all.
const TURNED_OFF: (f32, f32) = (0.35, 0.8);
const STILL_OUT: (f32, f32) = (0.3, 0.6);
/// What each does for the landing's boost (s): a trick, for being out in it
/// and for each second there; a whole turn over, or round; and for each
/// second whipped. And, more than one thing in a flight, this much more.
const TRICK_PAYS: (f32, f32) = (0.3, 0.7);
const SPIN_PAYS: f32 = 0.9;
const ROUND_PAYS: f32 = 0.75;
const WHIP_PAYS: f32 = 0.5;
const COMBO: f32 = 1.25;
/// The most a flight pays (s).
const MOST: f32 = 3.0;
/// How much of its speed a bike landed badly keeps.
pub const BAD_LANDING: f32 = 0.86;
/// How far over a whipped bike lies, for each rad its nose is swung out.
const LAY: f32 = 1.25;
/// The time between the steps of a flight foreseen, and the longest (s).
const FORESEEN_STEP: f32 = 1.0 / 40.0;
const LONGEST: f32 = 5.0;

/// What was done in a flight.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Done {
    /// Whole turns.
    pub back: u8,
    pub front: u8,
    pub round: u8,
    /// Tricks gone all the way out into.
    pub stretch: bool,
    pub heel_click: bool,
    pub leg_over: bool,
    pub whip: bool,
}

impl Done {
    /// How many different things.
    pub fn kinds(&self) -> usize {
        [
            self.back > 0,
            self.front > 0,
            self.round > 0,
            self.stretch,
            self.heel_click,
            self.leg_over,
        ]
        .into_iter()
        .filter(|&done| done)
        .count()
    }

    fn mark(&mut self, trick: Trick) {
        match trick {
            Trick::Stretch => self.stretch = true,
            Trick::HeelClick => self.heel_click = true,
            Trick::LegOver => self.leg_over = true,
        }
    }

    fn turn(&mut self, spin: Spin) {
        let turns = match spin {
            Spin::Back => &mut self.back,
            Spin::Front => &mut self.front,
            Spin::Round => &mut self.round,
        };
        *turns = turns.saturating_add(1);
    }
}

/// How a flight with something done in it ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Landing {
    /// Back on the bike in time, the right way up.
    #[default]
    Clean,
    /// Almost: it pays nothing and costs some speed.
    Bad,
    /// Not at all: the rider falls.
    Fall,
}

/// The last flight that had something done in it, for who tells the player.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Landed {
    /// How many there have been: it goes up as each lands.
    pub count: u32,
    pub done: Done,
    pub landing: Landing,
    /// How long a boost it gave (s).
    pub boost: f32,
}

/// What a rider is doing in the air.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Stunt {
    /// The trick, to which side (1 the left), and how far out into it they
    /// are (0 to 1).
    pub trick: Option<Trick>,
    pub side: f32,
    pub out: f32,
    /// The turn, how far it has gone (rad, from the right way up), how fast
    /// it goes (rad/s) and how many whole ones it is going for.
    pub spin: Option<Spin>,
    pub turned: f32,
    pub rate: f32,
    pub aim: u8,
    /// How far over the bike lies, whipped (rad, positive to the left).
    pub lay: f32,
    /// How long the flight it is in was foreseen to last, as it took off (s).
    pub flight: f32,
    /// How long a boost it would give landed well now (s), but for the
    /// [`COMBO`], and what for.
    pub paid: f32,
    pub done: Done,
    /// How long each control has been held (s), nought let go; and whether
    /// what it began is over, held on.
    pub(super) trick_held: f32,
    pub(super) spin_held: f32,
    pub(super) trick_spent: bool,
    pub(super) spin_spent: bool,
    pub last: Landed,
}

impl Stunt {
    /// How long a boost what has been done would give landed well (s).
    pub fn style(&self) -> f32 {
        let combo = if self.done.kinds() > 1 { COMBO } else { 1.0 };
        (self.paid * combo).min(MOST)
    }

    /// How the bike is turned by it, about its middle: over, round, and laid
    /// over as it is whipped.
    pub fn rotation(&self) -> Quat {
        turned(self.spin, self.side, self.turned) * Quat::from_rotation_z(self.lay)
    }

    /// The stunt between one step (`self`) and the next (`to`), `alpha` of
    /// the way, as it is drawn.
    pub fn rotation_towards(&self, to: &Stunt, alpha: f32) -> Quat {
        // Landed, its whole turns are taken off: it is drawn where it is.
        let from = if (self.turned - to.turned).abs() > 1.0 {
            to
        } else {
            self
        };
        from.rotation().slerp(to.rotation(), alpha)
    }

    /// How far from the right way up it is (rad).
    fn off(&self) -> f32 {
        (self.turned - (self.turned / TAU).round() * TAU).abs()
    }

    /// One step in the air (`air` s into the flight) or on the ground.
    pub(super) fn step(
        &self,
        state: &BikeState,
        input: &BikeInput,
        tuning: &BikeTuning,
        dt: f32,
    ) -> Stunt {
        let mut next = *self;
        let held = |was: f32, pressed: bool| if pressed { was + dt } else { 0.0 };
        next.trick_held = held(self.trick_held, input.trick > 0.5);
        next.spin_held = held(self.spin_held, input.nitro > 0.5);
        next.trick_spent &= next.trick_held > 0.0;
        next.spin_spent &= next.spin_held > 0.0;
        if state.grounded || !tuning.motocross {
            // Down, what is left of it goes: a landing a little off.
            next.out = approach(self.out, 0.0, 12.0, dt);
            next.turned = approach(self.turned, 0.0, 12.0, dt);
            next.lay = approach(self.lay, 0.0, 10.0, dt);
            next.rate = 0.0;
            next.aim = 0;
            return next;
        }
        let left = self.flight - state.air;
        let steer = (input.steer + input.steer_direct).clamp(-1.0, 1.0);
        let fresh = |held: f32| held > 0.0 && held - state.air < EARLY;
        next.step_trick(fresh(next.trick_held), left, steer, input.brake, tuning, dt);
        next.step_spin(fresh(next.spin_held), left, steer, input.brake, tuning, dt);
        next.lay = approach(self.lay, LAY * state.drift, 7.0, dt);
        if state.drift.abs() > 0.7 * super::WHIP_ANGLE {
            next.done.whip = true;
            next.paid += WHIP_PAYS * dt;
        }
        next
    }

    fn step_trick(
        &mut self,
        fresh: bool,
        left: f32,
        steer: f32,
        brake: f32,
        tuning: &BikeTuning,
        dt: f32,
    ) {
        let free = self.trick.is_none() || self.out < 0.05;
        if fresh && free && !self.trick_spent && left > TRICK_TAKES {
            self.trick = Some(if steer.abs() > 0.4 {
                Trick::LegOver
            } else if brake > 0.4 {
                Trick::HeelClick
            } else {
                Trick::Stretch
            });
            // (A turn round has its side already.)
            if self.spin.is_none() || self.aim == 0 {
                self.side = if steer < 0.0 { -1.0 } else { 1.0 };
            }
            self.trick_spent = true;
        }
        // Who is helped comes back by themself.
        let on = self.trick_held > 0.0
            && self.trick_spent
            && self.trick.is_some()
            && !(tuning.stunt_help == Help::All && left < BACK + 0.08);
        let was = self.out;
        self.out = if on {
            (self.out + dt / OUT).min(1.0)
        } else {
            (self.out - dt / BACK).max(0.0)
        };
        let Some(trick) = self.trick else { return };
        if self.out >= 0.9 {
            if was < 0.9 && on {
                self.done.mark(trick);
                self.paid += TRICK_PAYS.0;
            }
            self.paid += TRICK_PAYS.1 * dt;
        }
        if self.out == 0.0 && !on {
            self.trick = None;
        }
    }

    fn step_spin(
        &mut self,
        fresh: bool,
        left: f32,
        steer: f32,
        brake: f32,
        tuning: &BikeTuning,
        dt: f32,
    ) {
        let whole = |turns: u8| f32::from(turns) * TAU;
        if fresh && self.aim == 0 && !self.spin_spent && left > SPIN_TAKES {
            self.spin = Some(if steer.abs() > 0.4 {
                self.side = steer.signum();
                Spin::Round
            } else if brake > 0.4 {
                Spin::Front
            } else {
                Spin::Back
            });
            self.aim = 1;
            self.turned = 0.0;
            self.spin_spent = true;
        }
        let Some(spin) = self.spin else { return };
        if self.aim == 0 && self.turned.abs() < 1e-3 {
            self.spin = None;
            return;
        }
        let begun = whole(self.aim.max(1) - 1);
        if self.spin_held == 0.0 && self.aim > 0 && self.turned - begun < COMMITTED * TAU {
            self.aim -= 1;
        }
        // Held on, nearly round, into another.
        let takes = match tuning.stunt_help {
            Help::None => SPIN_DARES,
            _ => SPIN_TAKES,
        };
        let nearly = whole(self.aim) - self.turned < 1.0;
        if self.spin_held > 0.0 && self.aim > 0 && nearly && left > takes {
            self.aim += 1;
        }
        let was = self.turned;
        let rate = (SPIN_EASE * (whole(self.aim) - self.turned)).clamp(-SPIN_RATE, SPIN_RATE);
        self.rate = approach(self.rate, rate, SPIN_RESPONSE, dt);
        self.turned += self.rate * dt;
        // One more, as good as whole.
        let turns = |angle: f32| ((angle + TURNED_OFF.0) / TAU).floor();
        if turns(self.turned) > turns(was) {
            self.done.turn(spin);
            self.paid += match spin {
                Spin::Round => ROUND_PAYS,
                _ => SPIN_PAYS,
            };
        }
    }

    /// The bike takes off, on a flight foreseen to last `flight` s.
    pub(super) fn take_off(&mut self, flight: f32) {
        *self = Stunt {
            flight,
            trick_held: self.trick_held,
            spin_held: self.spin_held,
            last: self.last,
            ..default()
        };
    }

    /// The bike lands: how, and how long a boost it gives.
    pub(super) fn land(&mut self, help: Help) -> (Landing, f32) {
        let (off, out) = (self.off(), self.out);
        let busy = self.done != Done::default() || self.aim > 0 || out > 0.0;
        // Helped, falling takes far more.
        let spared = if help == Help::None { 1.0 } else { 1.6 };
        let landing = if off > TURNED_OFF.1 * spared || out > STILL_OUT.1 * spared {
            Landing::Fall
        } else if off > TURNED_OFF.0 || out > STILL_OUT.0 {
            Landing::Bad
        } else {
            Landing::Clean
        };
        let boost = match landing {
            Landing::Clean => self.style(),
            _ => 0.0,
        };
        self.turned -= (self.turned / TAU).round() * TAU;
        self.aim = 0;
        self.rate = 0.0;
        // (A whip alone is told only if it was held.)
        if busy && (boost > 0.15 || landing != Landing::Clean) {
            self.last = Landed {
                count: self.last.count.wrapping_add(1),
                done: self.done,
                landing,
                boost,
            };
        }
        self.done = Done::default();
        self.paid = 0.0;
        (landing, boost)
    }
}

/// How the bike is turned `angle` rad into a turn to `side` (1 the left).
fn turned(spin: Option<Spin>, side: f32, angle: f32) -> Quat {
    match spin {
        None => Quat::IDENTITY,
        Some(Spin::Back) => Quat::from_rotation_x(angle),
        Some(Spin::Front) => Quat::from_rotation_x(-angle),
        // Round off its axis: laid over into it half way, not like a top.
        Some(Spin::Round) => {
            Quat::from_rotation_y(side * angle)
                * Quat::from_rotation_z(side * 0.7 * (0.5 * angle).sin().abs())
        }
    }
}

/// How much the race's difficulty helps with the landings of tricks.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Help {
    /// None: landed out in a trick, or half turned, the rider falls.
    #[default]
    None,
    /// Only what is landed far from right is a fall.
    Some,
    /// And the rider comes back from a trick in time by themself.
    All,
}

/// How long the flight of a bike that has just taken off will last (s): on
/// as it goes, down to the road.
pub(super) fn foresee(state: &BikeState, track: &Track, tuning: &BikeTuning) -> f32 {
    let (mut position, mut height, mut climb) = (state.position, state.elevation, state.climb);
    let way = forward(state.heading) * state.speed;
    let mut air = 0.0;
    while air < LONGEST {
        let gravity = if climb > 0.0 {
            tuning.rise_gravity
        } else {
            tuning.fall_gravity
        };
        climb -= gravity * FORESEEN_STEP;
        height += climb * FORESEEN_STEP;
        position += way * FORESEEN_STEP;
        air += FORESEEN_STEP;
        if climb < 0.0
            && height - tuning.suspension().extension <= track.road_height_at(position, height)
        {
            break;
        }
    }
    air
}

/// How much of a trick shows, eased in and out (0 to 1).
pub fn eased(out: f32) -> f32 {
    smoothstep(0.0, 1.0, out)
}

#[cfg(any(test, feature = "testing"))]
mod tests {
    use super::*;
    use crate::bike::advance;
    use crate::testing::motocross_oval;
    use crate::track::{Jump, Track};

    const DT: f32 = 1.0 / 120.0;

    /// A big jump, some two seconds of flight.
    fn track() -> Track {
        Track::new(&motocross_oval(&[Jump {
            along: 150.0,
            height: 5.0,
            up: 20.0,
            top: 45.0,
            down: 40.0,
            count: 1,
            every: 0.0,
            ledge: 0.0,
        }]))
    }

    fn tuning(help: Help) -> BikeTuning {
        BikeTuning {
            stunt_help: help,
            ..BikeTuning::motocross()
        }
    }

    /// Rides over the jump with `ride` saying, seconds into the flight and
    /// with the state, what the rider presses; until a while after landing,
    /// or until they should fall. Every step, and how long the flight was.
    fn fly(help: Help, ride: impl Fn(f32, &BikeState) -> BikeInput) -> (Vec<BikeState>, f32) {
        let (track, tuning) = (track(), tuning(help));
        let (position, heading) = track.pose_beside(
            &track.nearest(track.centerline()[track.index_at(110.0)]),
            0.0,
        );
        let mut state = BikeState {
            speed: 44.0,
            ..BikeState::parked_on(&track, (position, heading))
        };
        let (mut steps, mut air, mut landed) = (Vec::new(), 0.0, 0.0);
        while landed < 0.5 && steps.len() < 2000 {
            let input = BikeInput {
                throttle: 1.0,
                ..ride(state.air, &state)
            };
            state = advance(&state, &input, &track, &tuning, DT);
            if !state.grounded {
                air = state.air;
            } else if air > 1.0 {
                landed += DT;
            }
            steps.push(state);
        }
        (steps, air)
    }

    /// Pressing the trick's control, and the turn's, between two moments of
    /// the flight.
    fn between(air: f32, from: f32, to: f32) -> f32 {
        if air > from && air < to { 1.0 } else { 0.0 }
    }

    fn last(steps: &[BikeState]) -> Landed {
        steps.last().unwrap().stunt.last
    }

    #[test]
    fn a_flight_lasts_about_as_long_as_foreseen() {
        let (steps, air) = fly(Help::None, |_, _| BikeInput::default());
        let flight = steps.iter().map(|s| s.stunt.flight).fold(0.0, f32::max);
        assert!((1.6..2.6).contains(&air), "{air} s");
        assert!((flight - air).abs() < 0.12, "{flight} for {air}");
        assert_eq!(last(&steps).count, 0, "nothing was done");
    }

    #[test]
    fn a_turn_over_goes_round_once_and_pays_a_boost() {
        let turn = |air: f32, _: &BikeState| BikeInput {
            nitro: between(air, 0.1, 0.7),
            ..default()
        };
        let (steps, _) = fly(Help::None, turn);
        let landed = last(&steps);
        assert_eq!((landed.count, landed.landing), (1, Landing::Clean));
        assert_eq!((landed.done.back, landed.done.front), (1, 0));
        assert!(landed.boost > 0.8, "{}", landed.boost);
        assert!(steps.last().unwrap().boost > 0.3);
        // Upside down half way, and drawn so.
        let lowest = steps
            .iter()
            .map(|s| (s.stunt.rotation() * Vec3::Y).y)
            .fold(1.0, f32::min);
        assert!(lowest < -0.98, "{lowest}");
        // Nor is it seen turning back as it lands.
        for pair in steps.windows(2) {
            let (a, b) = (pair[0].stunt, pair[1].stunt);
            let turned = a.rotation_towards(&b, 0.5).angle_between(b.rotation());
            assert!(turned < 0.1, "{turned}");
        }
    }

    #[test]
    fn what_else_is_held_says_which_turn_and_which_trick() {
        let done = |brake: f32, steer: f32, turn: bool| {
            let (steps, _) = fly(Help::None, |air, _| {
                let on = between(air, 0.1, 0.8);
                BikeInput {
                    nitro: if turn { on } else { 0.0 },
                    trick: if turn { 0.0 } else { on },
                    brake: on * brake,
                    steer: on * steer,
                    ..default()
                }
            });
            assert_eq!(last(&steps).landing, Landing::Clean);
            last(&steps).done
        };
        assert_eq!(done(1.0, 0.0, true).front, 1);
        assert_eq!(done(0.0, 1.0, true).round, 1);
        assert!(done(0.0, 0.0, false).stretch);
        assert!(done(1.0, 0.0, false).heel_click);
        assert!(done(0.0, -1.0, false).leg_over);
    }

    #[test]
    fn a_turn_let_go_at_once_comes_back() {
        let (steps, _) = fly(Help::None, |air, _| BikeInput {
            nitro: between(air, 0.1, 0.25),
            ..default()
        });
        assert_eq!(last(&steps).done, Done::default());
        assert!(steps.last().unwrap().stunt.turned.abs() < 0.05);
    }

    #[test]
    fn a_trick_held_to_the_ground_is_a_fall_unless_helped() {
        let held = |air: f32, _: &BikeState| BikeInput {
            trick: between(air, 0.1, 9.0),
            ..default()
        };
        assert_eq!(last(&fly(Help::None, held).0).landing, Landing::Fall);
        let helped = last(&fly(Help::All, held).0);
        assert_eq!(helped.landing, Landing::Clean);
        assert!(helped.boost > 0.8, "{}", helped.boost);
    }

    #[test]
    fn a_control_held_since_long_before_the_lip_is_no_trick() {
        let (steps, _) = fly(Help::None, |_, _| BikeInput {
            trick: 1.0,
            nitro: 1.0,
            ..default()
        });
        assert!(
            steps
                .iter()
                .all(|s| s.stunt.trick.is_none() && s.stunt.spin.is_none())
        );
    }

    #[test]
    fn two_things_in_a_flight_pay_more_than_each() {
        let pays = |trick: f32, turn: f32| {
            let (steps, _) = fly(Help::None, |air, _| BikeInput {
                trick: trick * between(air, 0.1, 0.9),
                nitro: turn * between(air, 0.1, 0.7),
                ..default()
            });
            last(&steps).boost
        };
        assert!(pays(1.0, 1.0) > 1.1 * (pays(1.0, 0.0) + pays(0.0, 1.0)));
    }

    #[test]
    fn a_short_hop_gives_no_time_for_any() {
        let mut stunt = Stunt::default();
        stunt.take_off(0.6);
        let state = BikeState {
            grounded: false,
            ..BikeState::parked_at((Vec2::ZERO, 0.0))
        };
        let input = BikeInput {
            trick: 1.0,
            nitro: 1.0,
            ..default()
        };
        for _ in 0..60 {
            stunt = stunt.step(&state, &input, &tuning(Help::None), DT);
        }
        assert!(stunt.trick.is_none() && stunt.spin.is_none());
    }
}
