//! The ride log: how each player's ride goes, to find out afterwards what is
//! wrong with a track or with how its bikes ride. In a race, for each
//! player: ten times a second where the bike is and what is asked of it, and
//! what happens as it happens: every bend (how fast in, at its slowest and
//! out, how long with the steering at its stop or on the brakes), every
//! flight, hit, fall and ride off the road, every stretch ridden slowly,
//! frames that came late, and, lap by lap, how fast it was ([`Tally`]). Also
//! how the controls feel: the options they are on, forty times a second what
//! the hands do and what the bike makes of it while it is steered, how much
//! of its grip each bend asks for and is given, how often the steering goes
//! back on itself, and, every few seconds, how evenly the frames came. The
//! player marks a moment that feels wrong with the B key or the right stick
//! pressed in: a line of its own, and a word on screen to say it was noted.
//! And, once a second, how far every bike of the race has gone (`pack`), the
//! rivals' too, until the player leaves the race: the margins it was won or
//! lost by, to tell how hard the rivals are.
//!
//! Written as lines of `key=value` pairs, each after what it is of (`ride`,
//! `controls`, `at`, `hand`, `bend`, `flight`, `hit`, `fall`, `off`, `slow`,
//! `late`, `frames`, `mark`, `lap`, `pack`, `end`), to a file of its own for each session (`*.ride.log`)
//! beside the performance log's and while that is on (see
//! [`crate::perf_log`]). `tools/ride_report.py` reads it.

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::Write;

use bevy::diagnostic::SystemInfo;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;

use crate::bike::crash::CrashState;
use crate::bike::curves::KeyboardMode;
use crate::bike::hands::StickMode;
use crate::bike::live_controls::LiveControls;
use crate::bike::stunts::{Done, Landed};
use crate::bike::{
    Autopilot, BikeInput, BikeState, BikeTuning, CollisionImpact, Hands, LocalPlayer, Player, Race,
    Retired, Rider,
};
use crate::circuits::{Circuits, CurrentCircuit};
use crate::geometry::wrap_angle;
use crate::hud::UiFont;
use crate::menu::GameState;
use crate::pause::DebugOptions;
use crate::perf_log::{folder, log_name};
use crate::race::{Progress, Rules, Standing};
use crate::settings::{SHORTCUT_HELD, Settings};
use crate::track::Track;

/// What marks a moment: this key, or this button of a gamepad (alone: with
/// Select held it switches fullscreen).
const MARK_KEY: KeyCode = KeyCode::KeyB;
const MARK_BUTTON: GamepadButton = GamepadButton::RightThumb;
/// How long the word that it was noted stays on screen (s).
const NOTED_FOR: f32 = 1.2;
/// Riding through the same bike again after this long (s) is another touch.
const TOUCH_AGAIN: f32 = 0.5;

/// How often where the bike is is written (s).
const SAMPLE_EVERY: f32 = 0.1;
/// How often what the hands do is, while the bike is steered (s).
const HAND_EVERY: f32 = 0.025;
/// How often how far every bike has gone is written (s).
const PACK_EVERY: f32 = 1.0;
/// How long the frames are counted for before how they came is written (s).
const FRAMES_FOR: f32 = 5.0;
/// A frame this many times as long as the middling one is a hitch.
const HITCH: f32 = 1.7;
/// The steering has gone back on itself once it is this far back.
const SWING: f32 = 0.15;
/// A frame this long is a late one (s).
const LATE_FRAME: f32 = 0.045;
/// The road bends where it is tighter than the first (1/m), until it is
/// wider than the second; shorter than this (m) it does not count.
const BEND: (f32, f32) = (1.0 / 260.0, 1.0 / 420.0);
const BEND_LENGTH: f32 = 15.0;
/// Points either side the road's curvature is smoothed over.
const BEND_WINDOW: usize = 6;
/// The steering is at its stop from here on, and the throttle or the brake
/// pressed.
const AT_STOP: f32 = 0.97;
const PRESSED: f32 = 0.2;
/// Fast and slow, as shares of the bike's top speed.
const FAST: f32 = 0.75;
const SLOW: f32 = 0.35;
/// Slow for this long (s) is worth a line; so is a flight or a ride off the
/// road this long.
const SLOW_FOR: f32 = 1.5;
const FLIGHT_FOR: f32 = 0.15;
const OFF_FOR: f32 = 0.2;

pub struct RideLogPlugin;

impl Plugin for RideLogPlugin {
    fn build(&self, app: &mut App) {
        if cfg!(target_arch = "wasm32") {
            return;
        }
        app.init_resource::<RideLog>()
            .add_systems(
                FixedPostUpdate,
                (log_rides, log_pack)
                    .chain()
                    .run_if(in_state(GameState::Race)),
            )
            .add_systems(
                Update,
                (note_frames, mark, fade_noted).run_if(in_state(GameState::Race)),
            )
            .add_systems(OnExit(GameState::Race), end_rides);
    }
}

/// How a bike is and what is asked of it at a moment of a ride.
#[derive(Clone, Copy, Debug, Default)]
pub struct Moment {
    /// Along the lap (m), to the left of the middle of the road (m), and how
    /// far its walls are from there (m).
    pub along: f32,
    pub lateral: f32,
    pub wall: f32,
    /// How much the road bends (1/m, to the left positive).
    pub curve: f32,
    pub speed: f32,
    pub throttle: f32,
    pub brake: f32,
    /// The steering asked for, and as it is.
    pub asked: f32,
    pub steer: f32,
    /// Where the bike points (rad), and how hard its tyres grip across there
    /// (m/s², the steering short of its stop; at it, up to 2.4 times that).
    pub heading: f32,
    pub grip: f32,
    /// What the player steers with.
    pub hands: Hands,
    pub grounded: bool,
    /// Over the road (m).
    pub height: f32,
    /// Off the road, on what slows it down.
    pub rough: bool,
    pub down: bool,
    /// A hit just now, and how hard (0 to 1).
    pub hit: Option<f32>,
    /// The last flight with a trick in it.
    pub tricks: Landed,
}

/// What a bend is steered with.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum By {
    #[default]
    Nobody,
    Keys,
    Stick,
}

impl fmt::Display for By {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Nobody => "none",
            Self::Keys => "keys",
            Self::Stick => "stick",
        })
    }
}

/// What happens on a ride worth a line of its own. The places are metres
/// along the lap; the times, seconds; the speeds, m/s.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Bend {
        from: f32,
        to: f32,
        /// Its tightest radius (m), positive to the left.
        radius: f32,
        entry: f32,
        slowest: f32,
        exit: f32,
        secs: f32,
        /// How long with the steering at its stop, and on the brakes.
        at_stop: f32,
        braking: f32,
        /// How near its walls it came (m, from the bike's middle).
        nearest: f32,
        /// The most of its grip that the road's curve asked for at the speed
        /// it was ridden, and the most the bike turned with (1: all of it
        /// with the steering short of its stop).
        need: f32,
        used: f32,
        /// How many times the steering went back on itself: once, in and out
        /// again, is a bend ridden clean.
        swings: u32,
        /// How far towards its outside the bike went (1: to its wall; under
        /// 0, never past the middle).
        wide: f32,
        /// What it was steered with, most of it.
        by: By,
    },
    Flight {
        from: f32,
        to: f32,
        secs: f32,
        height: f32,
        speed: f32,
        /// Landing: how far left of the middle of the road, how near its
        /// wall (m) and the steering asked for.
        lateral: f32,
        gap: f32,
        asked: f32,
    },
    Hit {
        along: f32,
        speed: f32,
        strength: f32,
        /// Against a wall, or another bike.
        wall: bool,
    },
    Fall {
        along: f32,
        speed: f32,
        /// What it was doing: in the air just before, at the steering's
        /// stop.
        landing: bool,
        at_stop: bool,
        wall: bool,
    },
    Off {
        from: f32,
        to: f32,
        secs: f32,
        entry: f32,
        exit: f32,
    },
    Slow {
        from: f32,
        to: f32,
        secs: f32,
        slowest: f32,
    },
    /// A flight with a trick in it, landed.
    Trick {
        along: f32,
        landed: Landed,
    },
    Lap(Tally),
}

impl fmt::Display for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Bend {
                from,
                to,
                radius,
                entry,
                slowest,
                exit,
                secs,
                at_stop,
                braking,
                nearest,
                need,
                used,
                swings,
                wide,
                by,
            } => write!(
                f,
                "bend from={from:.0} to={to:.0} radius={radius:.0} in={entry:.1} \
                 min={slowest:.1} out={exit:.1} secs={secs:.2} at_stop={at_stop:.2} \
                 braking={braking:.2} wall_gap={nearest:.1} need={need:.2} used={used:.2} \
                 swings={swings} wide={wide:.2} by={by}"
            ),
            Self::Flight {
                from,
                to,
                secs,
                height,
                speed,
                lateral,
                gap,
                asked,
            } => write!(
                f,
                "flight from={from:.0} to={to:.0} secs={secs:.2} height={height:.1} \
                 speed={speed:.1} lateral={lateral:.1} wall_gap={gap:.1} asked={asked:.2}"
            ),
            Self::Hit {
                along,
                speed,
                strength,
                wall,
            } => write!(
                f,
                "hit along={along:.0} speed={speed:.1} strength={strength:.2} on={}",
                if wall { "wall" } else { "bike" }
            ),
            Self::Fall {
                along,
                speed,
                landing,
                at_stop,
                wall,
            } => write!(
                f,
                "fall along={along:.0} speed={speed:.1} on={} landing={landing} \
                 at_stop={at_stop}",
                if wall { "wall" } else { "bike" }
            ),
            Self::Off {
                from,
                to,
                secs,
                entry,
                exit,
            } => write!(
                f,
                "off from={from:.0} to={to:.0} secs={secs:.2} in={entry:.1} out={exit:.1}"
            ),
            Self::Slow {
                from,
                to,
                secs,
                slowest,
            } => write!(
                f,
                "slow from={from:.0} to={to:.0} secs={secs:.2} min={slowest:.1}"
            ),
            Self::Trick { along, landed } => {
                let Done {
                    back,
                    front,
                    round,
                    stretch,
                    heel_click,
                    leg_over,
                    whip,
                } = landed.done;
                write!(
                    f,
                    "trick along={along:.0} landing={:?} boost={:.2} back={back} front={front} \
                     round={round} stretch={stretch} heel_click={heel_click} \
                     leg_over={leg_over} whip={whip}",
                    landed.landing, landed.boost
                )
            }
            Self::Lap(tally) => write!(f, "lap {tally}"),
        }
    }
}

/// How a lap was ridden: its times (s) and what happened.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tally {
    pub secs: f32,
    pub metres: f32,
    /// The bike's top speed (m/s), and the fastest it went.
    pub top: f32,
    pub fastest: f32,
    /// Going fast ([`FAST`]) and slow ([`SLOW`]) for the bike, down not
    /// counting.
    pub fast: f32,
    pub slow: f32,
    /// With the throttle open, on the brakes, with the steering at its
    /// stop, in the air, down.
    pub throttle: f32,
    pub braking: f32,
    pub at_stop: f32,
    pub air: f32,
    pub down: f32,
    /// The longest with nothing to do: no bend, no flight, no hit.
    pub idle: f32,
    /// Walls gone by, one after another as far apart as the road is wide
    /// to them: the metres ridden over how far off its walls stand. A narrow
    /// road ridden as fast goes by faster.
    pub flow: f32,
    pub bends: u32,
    pub flights: u32,
    pub hits: u32,
    pub falls: u32,
    pub offs: u32,
    /// How many times the steering went back on itself.
    pub swings: u32,
}

impl Tally {
    /// Its mean speed (m/s).
    pub fn mean(&self) -> f32 {
        self.metres / self.secs.max(1e-3)
    }

    /// `part` of its time, as a share of it (%).
    fn share(&self, part: f32) -> f32 {
        100.0 * part / self.secs.max(1e-3)
    }

    /// The share of it ridden fast (0 to 1).
    pub fn fast_share(&self) -> f32 {
        self.share(self.fast) / 100.0
    }

    /// How fast the road's walls go by (a second, see [`Self::flow`]).
    pub fn flow_rate(&self) -> f32 {
        self.flow / self.secs.max(1e-3)
    }
}

impl fmt::Display for Tally {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "secs={:.2} metres={:.0} mean={:.1} mean_share={:.0}% fastest={:.1} top={:.1} \
             fast={:.0}% slow={:.0}% throttle={:.0}% braking={:.0}% at_stop={:.0}% air={:.0}% \
             down={:.1} idle={:.1} flow={:.1} bends={} flights={} hits={} falls={} offs={} swings={}",
            self.secs,
            self.metres,
            self.mean(),
            100.0 * self.mean() / self.top.max(1e-3),
            self.fastest,
            self.top,
            self.share(self.fast),
            self.share(self.slow),
            self.share(self.throttle),
            self.share(self.braking),
            self.share(self.at_stop),
            self.share(self.air),
            self.down,
            self.idle,
            self.flow_rate(),
            self.bends,
            self.flights,
            self.hits,
            self.falls,
            self.offs,
            self.swings,
        )
    }
}

/// Something going on that is only written once over: since where (m) and
/// how long (s), the speeds (m/s) as it began, at the slowest and now, and
/// what each kind of it notes besides.
#[derive(Clone, Copy, Debug, Default)]
struct Spell {
    from: f32,
    secs: f32,
    entry: f32,
    slowest: f32,
    metres: f32,
    at_stop: f32,
    braking: f32,
    /// The tightest the road bends (1/m, signed), the highest over it and
    /// the nearest to a wall (m).
    curve: f32,
    height: f32,
    nearest: f32,
    need: f32,
    used: f32,
    swings: u32,
    /// How far across it went, towards the left and the right (1: to the
    /// wall).
    left: f32,
    right: f32,
    /// How long it was steered with the keys and with the stick.
    keys: f32,
    stick: f32,
}

impl Spell {
    fn begins(m: &Moment) -> Self {
        Self {
            from: m.along,
            entry: m.speed,
            slowest: m.speed,
            nearest: f32::MAX,
            left: f32::MIN,
            right: f32::MIN,
            ..default()
        }
    }

    fn goes_on(&mut self, m: &Moment, dt: f32) {
        self.secs += dt;
        self.metres += m.speed.abs() * dt;
        self.slowest = self.slowest.min(m.speed);
        self.at_stop += if m.steer.abs() > AT_STOP { dt } else { 0.0 };
        self.braking += if m.brake > PRESSED { dt } else { 0.0 };
        if m.curve.abs() > self.curve.abs() {
            self.curve = m.curve;
        }
        self.height = self.height.max(m.height);
        self.nearest = self.nearest.min(m.wall - m.lateral.abs());
        if m.grounded && m.grip > 0.0 {
            self.need = self.need.max(m.speed * m.speed * m.curve.abs() / m.grip);
        }
        let across = m.lateral / m.wall.max(1.0);
        self.left = self.left.max(across);
        self.right = self.right.max(-across);
        self.keys += if m.hands.keys != 0.0 { dt } else { 0.0 };
        self.stick += if m.hands.stick != 0.0 { dt } else { 0.0 };
    }

    /// What it was steered with, most of it.
    fn by(&self) -> By {
        if self.keys == 0.0 && self.stick == 0.0 {
            By::Nobody
        } else if self.keys > self.stick {
            By::Keys
        } else {
            By::Stick
        }
    }
}

/// Counts how many times the steering goes back on itself, by more than
/// [`SWING`]: which way it was going, and how far it had got.
#[derive(Clone, Copy, Debug, Default)]
struct Swings {
    way: f32,
    far: f32,
}

impl Swings {
    /// The steering is at `asked` now: whether it has just turned back.
    fn turns_back(&mut self, asked: f32) -> bool {
        let gone = asked - self.far;
        if self.way == 0.0 {
            if gone.abs() > SWING {
                (self.way, self.far) = (gone.signum(), asked);
            }
            return false;
        }
        if gone * self.way >= 0.0 {
            self.far = asked;
            return false;
        }
        if gone.abs() < SWING {
            return false;
        }
        (self.way, self.far) = (-self.way, asked);
        true
    }
}

/// A player's ride, from its start: told of each moment of it, it says what
/// happens.
#[derive(Clone, Debug)]
pub struct Ride {
    /// How long the lap is (m), and how fast the bike goes flat out (m/s).
    lap: f32,
    pub clock: f32,
    tally: Tally,
    last: Option<Moment>,
    bend: Option<Spell>,
    flight: Option<Spell>,
    off: Option<Spell>,
    slow: Option<Spell>,
    swings: Swings,
    /// How long nothing has happened, and since the last landing (s).
    idle: f32,
    landed: f32,
    /// Whether it has got up to speed since the start or the last fall:
    /// setting off is no slow stretch.
    going: bool,
}

impl Ride {
    pub fn new(lap: f32, top: f32) -> Self {
        Self {
            lap,
            clock: 0.0,
            tally: Tally { top, ..default() },
            last: None,
            bend: None,
            flight: None,
            off: None,
            slow: None,
            swings: Swings::default(),
            idle: 0.0,
            landed: f32::MAX,
            going: false,
        }
    }

    /// The lap under way so far.
    pub fn tally(&self) -> &Tally {
        &self.tally
    }

    /// The next moment of it, `dt` seconds after the one before.
    pub fn goes_on(&mut self, m: &Moment, dt: f32) -> Vec<Event> {
        let mut events = Vec::new();
        self.clock += dt;
        let top = self.tally.top;
        let time = |counts: bool| if counts { dt } else { 0.0 };
        let was = self.last.replace(*m).unwrap_or(*m);

        // Over the line, with a lap ridden: its tally.
        let crossed = was.along > 0.75 * self.lap && m.along < 0.25 * self.lap;
        if crossed {
            if self.tally.metres > 0.5 * self.lap {
                events.push(Event::Lap(self.tally));
            }
            if self.tally.metres > 0.5 * self.lap || self.clock < 15.0 {
                self.tally = Tally { top, ..default() };
            }
        }

        let tally = &mut self.tally;
        tally.secs += dt;
        tally.metres += m.speed.abs() * dt;
        tally.fastest = tally.fastest.max(m.speed);
        tally.flow += m.speed.abs() * dt / m.wall.max(1.0);
        tally.fast += time(m.speed > FAST * top);
        tally.throttle += time(m.throttle > PRESSED);
        tally.braking += time(m.brake > PRESSED);
        tally.at_stop += time(m.steer.abs() > AT_STOP);
        tally.air += time(!m.grounded && !m.down);
        tally.down += time(m.down);

        let wall = m.wall - m.lateral.abs() < 1.6;
        if let Some(strength) = m.hit {
            tally.hits += 1;
            events.push(Event::Hit {
                along: m.along,
                speed: was.speed,
                strength,
                wall,
            });
        }
        if m.down && !was.down {
            tally.falls += 1;
            events.push(Event::Fall {
                along: m.along,
                speed: was.speed,
                landing: !was.grounded || self.landed < 0.6,
                at_stop: was.steer.abs() > AT_STOP,
                wall,
            });
            self.going = false;
        }
        self.landed = if m.grounded { self.landed + dt } else { 0.0 };

        if m.tricks.count != was.tricks.count {
            events.push(Event::Trick {
                along: m.along,
                landed: m.tricks,
            });
        }

        // Going down ends whatever was going on, unwritten.
        if m.down {
            (self.bend, self.flight, self.off, self.slow) = (None, None, None, None);
            self.idle = 0.0;
            return events;
        }

        // How much of its grip it turns with, and whether the steering has
        // just gone back on itself: of the bend under way, and the lap.
        let swung = self.swings.turns_back(m.asked);
        self.tally.swings += u32::from(swung);
        if let Some(bend) = &mut self.bend {
            bend.swings += u32::from(swung);
            if m.grounded && was.grounded && m.grip > 0.0 {
                let turn = wrap_angle(m.heading - was.heading) / dt;
                bend.used = bend.used.max((m.speed * turn).abs() / m.grip);
            }
        }

        // In a bend, as long as the road turns the same way.
        let turns = match &self.bend {
            Some(bend) => m.curve.abs() > BEND.1 && m.curve * bend.curve >= 0.0,
            None => m.curve.abs() > BEND.0,
        };
        if let Some(bend) = spell(&mut self.bend, turns, m, dt)
            && bend.metres > BEND_LENGTH
        {
            self.tally.bends += 1;
            events.push(Event::Bend {
                from: bend.from,
                to: m.along,
                radius: 1.0 / bend.curve,
                entry: bend.entry,
                slowest: bend.slowest,
                exit: m.speed,
                secs: bend.secs,
                at_stop: bend.at_stop,
                braking: bend.braking,
                nearest: bend.nearest,
                need: bend.need,
                used: bend.used,
                swings: bend.swings,
                wide: if bend.curve > 0.0 {
                    bend.right
                } else {
                    bend.left
                },
                by: bend.by(),
            });
        }
        if let Some(flight) = spell(&mut self.flight, !m.grounded, m, dt)
            && flight.secs > FLIGHT_FOR
        {
            self.tally.flights += 1;
            events.push(Event::Flight {
                from: flight.from,
                to: m.along,
                secs: flight.secs,
                height: flight.height,
                speed: flight.entry,
                lateral: m.lateral,
                gap: m.wall - m.lateral.abs(),
                asked: m.asked,
            });
        }
        if let Some(off) = spell(&mut self.off, m.rough && m.grounded, m, dt)
            && off.secs > OFF_FOR
        {
            self.tally.offs += 1;
            events.push(Event::Off {
                from: off.from,
                to: m.along,
                secs: off.secs,
                entry: off.entry,
                exit: m.speed,
            });
        }
        self.going |= m.speed > SLOW * top;
        let slow = self.going && m.speed < SLOW * top;
        self.tally.slow += time(slow);
        if let Some(slow) = spell(&mut self.slow, slow, m, dt)
            && slow.secs > SLOW_FOR
        {
            events.push(Event::Slow {
                from: slow.from,
                to: m.along,
                secs: slow.secs,
                slowest: slow.slowest,
            });
        }

        let busy = self.bend.is_some() || !m.grounded || m.hit.is_some();
        self.idle = if busy { 0.0 } else { self.idle + dt };
        self.tally.idle = self.tally.idle.max(self.idle);
        events
    }
}

/// Carries on a spell under way while it `lasts`, begins it, or ends it: it
/// is handed back once over.
fn spell(under_way: &mut Option<Spell>, lasts: bool, m: &Moment, dt: f32) -> Option<Spell> {
    if !lasts {
        return under_way.take();
    }
    under_way
        .get_or_insert_with(|| Spell::begins(m))
        .goes_on(m, dt);
    None
}

/// How `state` is on `track`, asked what `input` says.
fn moment(state: &BikeState, input: &BikeInput, track: &Track, tuning: &BikeTuning) -> Moment {
    let nearest = track.nearest_at(state.position, state.elevation);
    let road = track.road(nearest.road);
    let height = if state.grounded || state.ride.is_some() {
        0.0
    } else {
        state.elevation - track.height_beside(&nearest)
    };
    Moment {
        along: track.along(&nearest),
        lateral: nearest.lateral,
        wall: road.wall_at(nearest.index),
        curve: road.smoothed_curvature(nearest.index, BEND_WINDOW),
        speed: state.speed,
        throttle: input.throttle,
        brake: input.brake,
        asked: (input.steer + input.steer_direct).clamp(-1.0, 1.0),
        steer: state.steer,
        heading: state.heading,
        grip: tuning.max_lateral_accel * track.grip_beside(&nearest),
        hands: input.hands,
        grounded: state.grounded || state.ride.is_some(),
        height,
        rough: track.surface_beside(&nearest).is_rough(),
        down: false,
        hit: None,
        tricks: state.stunt.last,
    }
}

/// A player's ride being logged.
struct Logged {
    ride: Ride,
    /// The player's number, from 1.
    number: usize,
    /// Since the last sample, and since the last hit counted (s): what is
    /// felt of one lasts as long.
    since: f32,
    hitting: bool,
    /// The bikes ridden through lately (see [`LiveControls::touches`]), and
    /// for how long not (s).
    touching: Vec<(Entity, f32)>,
    marks: u32,
    /// Since what the hands do was last written (s), and whether the bike
    /// was being steered then.
    hand: f32,
    steered: bool,
    /// The options its controls are on, as last written.
    controls: String,
}

/// The rides under way and the file they are written to.
#[derive(Resource, Default)]
struct RideLog {
    file: Option<File>,
    failed: bool,
    rides: HashMap<Entity, Logged>,
    /// The longest frame since the last sample (s).
    frame: f32,
    /// The frames since how they came was last written (s).
    frames: Vec<f32>,
}

/// How a run of frames came (ms): their middling one and the slowest of
/// each hundred, how much one differs from the next, and how many were
/// hitches ([`HITCH`]).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pace {
    middling: f32,
    slow: f32,
    jitter: f32,
    hitches: usize,
}

impl Pace {
    /// `frames`: how long each took (s).
    fn of(frames: &[f32]) -> Option<Self> {
        let mut sorted = frames.to_vec();
        sorted.sort_by(f32::total_cmp);
        let middling = *sorted.get(sorted.len() / 2)?;
        let slow = sorted[(sorted.len() * 99 / 100).min(sorted.len() - 1)];
        let steps = frames.windows(2).map(|pair| (pair[1] - pair[0]).abs());
        Some(Self {
            middling: middling * 1000.0,
            slow: slow * 1000.0,
            jitter: steps.sum::<f32>() / (frames.len() - 1).max(1) as f32 * 1000.0,
            hitches: (frames.iter())
                .filter(|&&frame| frame > HITCH * middling)
                .count(),
        })
    }
}

/// The options the controls are on, as the log says them: how the keys and
/// the stick steer, and their curves where they steer by them.
fn controls_on(settings: &Settings, options: &DebugOptions) -> String {
    let mut said = format!(
        "keys={:?} keys_limit={:?} keys_rate={:?} keys_return={:?} keys_reverse={:?} \
         stick={:?} stick_limit={:?} stick_curve={:?}",
        settings.keyboard_mode,
        options.keyboard_limit,
        options.keyboard_rate,
        options.keyboard_return,
        options.keyboard_reverse,
        settings.stick_handling,
        options.stick_limit,
        options.stick_curve,
    );
    for (name, by_curves, shapes) in [
        (
            "keys",
            settings.keyboard_mode == KeyboardMode::Bezier,
            &settings.keyboard_shapes,
        ),
        (
            "stick",
            settings.stick_handling == StickMode::Bezier,
            &settings.stick_shapes,
        ),
    ] {
        if by_curves {
            // (In quotes, as one value.)
            said += &format!(" {name}_shapes={:?}", format!("{shapes:?}"));
        }
    }
    said
}

impl RideLog {
    /// Writes `line`, opening the session's file first.
    fn write(&mut self, line: fmt::Arguments, system: Option<&SystemInfo>) {
        if self.failed {
            return;
        }
        if self.file.is_none() {
            let since = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs());
            let opened = folder().and_then(|folder| {
                std::fs::create_dir_all(&folder).ok()?;
                let path = folder.join(format!("{}.ride.log", log_name(since, system, None)));
                let file = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
                    .ok()?;
                info!("Ride log: {}", path.display());
                Some(file)
            });
            let Some(mut file) = opened else {
                warn!("The ride log cannot be written");
                self.failed = true;
                return;
            };
            let _ = writeln!(
                file,
                "# {} {} ride log, unix time {since}",
                crate::game_info::info().folder,
                crate::build()
            );
            self.file = Some(file);
        }
        if let Some(file) = &mut self.file
            // In one go: written piece by piece, each would be a call to
            // the system.
            && file.write_all(format!("{line}\n").as_bytes()).is_err()
        {
            self.failed = true;
        }
    }

    /// Ends the ride of `bike`, with how its last lap went so far.
    fn end(&mut self, bike: Entity, system: Option<&SystemInfo>) {
        if let Some(logged) = self.rides.remove(&bike) {
            self.write(
                format_args!(
                    "end t={:.2} p={} {}",
                    logged.ride.clock,
                    logged.number,
                    logged.ride.tally()
                ),
                system,
            );
        }
    }
}

/// Follows each player's ride, step by step of the simulation.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn log_rides(
    time: Res<Time>,
    (settings, options, live): (Res<Settings>, Res<DebugOptions>, Res<LiveControls>),
    race: Res<Race>,
    rules: Res<Rules>,
    track: Res<Track>,
    tuning: Res<BikeTuning>,
    (current, circuits): (Res<CurrentCircuit>, Res<Circuits>),
    system: Option<Res<SystemInfo>>,
    bikes: Query<
        (
            Entity,
            &BikeState,
            &BikeInput,
            &CrashState,
            Option<&CollisionImpact>,
            Option<&LocalPlayer>,
            Option<&Rider>,
            Has<Retired>,
            Has<Autopilot>,
        ),
        Or<(With<Player>, With<LocalPlayer>)>,
    >,
    mut log: ResMut<RideLog>,
) {
    let system = system.as_deref();
    let dt = time.delta_secs();
    let log = &mut *log;
    for (bike, state, input, crash, impact, local, rider, retired, autopilot) in &bikes {
        let riding = settings.performance_log && race.started && !retired && !autopilot;
        if !riding {
            log.end(bike, system);
            continue;
        }
        if !log.rides.contains_key(&bike) {
            let circuit = circuits.get(*current);
            let number = local.map_or(0, |local| local.0) + 1;
            log.write(
                format_args!(
                    "ride p={number} track={:?} machines={:?} bike={} mode={:?} difficulty={:?} \
                     laps={} lap={:.0} top={:.1} wall={:.1} gears={} build={}",
                    circuit.name,
                    tuning.machines(),
                    rider.map_or(0, |rider| rider.0),
                    rules.mode,
                    settings.difficulty,
                    rules.laps,
                    track.lap_length(),
                    tuning.max_speed,
                    track.wall(),
                    tuning.gears,
                    if cfg!(debug_assertions) {
                        "debug"
                    } else {
                        "release"
                    },
                ),
                system,
            );
            log.rides.insert(
                bike,
                Logged {
                    ride: Ride::new(track.lap_length(), tuning.max_speed),
                    number,
                    since: SAMPLE_EVERY,
                    hitting: false,
                    touching: Vec::new(),
                    marks: 0,
                    hand: HAND_EVERY,
                    steered: false,
                    controls: String::new(),
                },
            );
        }
        let Some(mut logged) = log.rides.remove(&bike) else {
            continue;
        };
        // What is felt of a hit lasts a while: a new one is one after none.
        let felt = impact.filter(|impact| impact.timer > 0.0);
        let hit = felt
            .filter(|_| !logged.hitting)
            .map(|impact| impact.intensity);
        logged.hitting = felt.is_some();
        let now = Moment {
            down: crash.is_down(),
            hit,
            ..moment(state, input, &track, &tuning)
        };
        let events = logged.ride.goes_on(&now, dt);
        let (t, p) = (logged.ride.clock, logged.number);
        for event in events {
            log.write(format_args!("{event} t={t:.2} p={p}"), system);
        }
        for (_, since) in &mut logged.touching {
            *since += dt;
        }
        logged.touching.retain(|(_, since)| *since < TOUCH_AGAIN);
        for touch in live.touches.iter().filter(|touch| touch.player == bike) {
            let known = logged.touching.iter_mut();
            if let Some((_, since)) = known.into_iter().find(|(other, _)| *other == touch.other) {
                *since = 0.0;
                continue;
            }
            logged.touching.push((touch.other, 0.0));
            log.write(
                format_args!(
                    "touch along={:.0} speed={:.1} strength={:.2} falls={} t={t:.2} p={p}",
                    now.along, now.speed, touch.strength, touch.falls,
                ),
                system,
            );
        }
        // (The way of steering being tried is looked at each time: what
        // holds it changes with every frame.)
        let live = live.trial();
        if logged.ride.clock <= dt
            || settings.is_changed()
            || options.is_changed()
            || live.is_some()
        {
            let mut controls = controls_on(&settings, &options);
            if let Some(trial) = live {
                // (Before the rest it takes the place of.)
                controls = format!(
                    "live={:?} live_bikes={} live_keys={:?} live_stick={:?} {controls}",
                    trial.name,
                    if trial.through { "through" } else { "solid" },
                    format!("{:?}", trial.keys),
                    format!("{:?}", trial.stick),
                );
            }
            if controls != logged.controls {
                log.write(format_args!("controls t={t:.2} p={p} {controls}"), system);
                logged.controls = controls;
            }
        }
        // While it is steered, and once more as it stops being.
        logged.hand += dt;
        let steered = now.hands != Hands::default() || now.steer.abs() > 0.02;
        if logged.hand >= HAND_EVERY - 0.5 * dt && (steered || logged.steered) {
            logged.hand = 0.0;
            logged.steered = steered;
            log.write(
                format_args!(
                    "hand t={t:.3} p={p} stick={:.2} keys={:.0} asked={:.2} steer={:.2} \
                     lean={:.2} speed={:.1}",
                    now.hands.stick, now.hands.keys, now.asked, now.steer, state.lean, now.speed,
                ),
                system,
            );
        }
        logged.since += dt;
        if logged.since >= SAMPLE_EVERY {
            logged.since = 0.0;
            log.write(
                format_args!(
                    "at t={t:.2} p={p} along={:.0} lateral={:.1} speed={:.1} throttle={:.2} \
                     brake={:.2} asked={:.2} steer={:.2} air={:.1} rough={} down={} frame={:.1}",
                    now.along,
                    now.lateral,
                    now.speed,
                    now.throttle,
                    now.brake,
                    now.asked,
                    now.steer,
                    now.height,
                    u8::from(now.rough),
                    u8::from(now.down),
                    log.frame * 1000.0,
                ),
                system,
            );
            log.frame = 0.0;
        }
        log.rides.insert(bike, logged);
    }
}

/// How far each bike of a race has gone, as the log says it: the bike of the
/// roster, how far (m), a `!` if it is down, and, over the line for good,
/// when it crossed it (s on the clock).
fn pack_said(mut bikes: Vec<(usize, &Progress, bool)>, lap: f32) -> String {
    bikes.sort_by_key(|(rider, ..)| *rider);
    let each = bikes.iter().map(|(rider, progress, down)| {
        let done = (progress.finished).map_or_else(String::new, |time| format!("@{time:.2}"));
        let down = if *down { "!" } else { "" };
        format!("{rider}:{:.1}{down}{done}", progress.distance(lap))
    });
    each.collect::<Vec<_>>().join(",")
}

/// Writes down how far every bike has gone, the rivals' too, once a second
/// from the start until the race is left: the players' rides are over at the
/// line, but the others are still to come in.
fn log_pack(
    (race, standing): (Res<Race>, Res<Standing>),
    settings: Res<Settings>,
    track: Res<Track>,
    system: Option<Res<SystemInfo>>,
    bikes: Query<(&Rider, &Progress, &CrashState)>,
    mut log: ResMut<RideLog>,
    mut next: Local<f32>,
) {
    if !race.started {
        *next = 0.0;
        return;
    }
    if !settings.performance_log || standing.clock < *next || bikes.iter().len() < 2 {
        return;
    }
    *next = standing.clock + PACK_EVERY;
    let pack = (bikes.iter())
        .map(|(rider, progress, crash)| (rider.0, progress, crash.is_down()))
        .collect();
    let said = pack_said(pack, track.lap_length());
    log.write(
        format_args!("pack t={:.2} bikes={said}", standing.clock),
        system.as_deref(),
    );
}

/// Keeps the longest frame for the samples, and writes down the late ones.
fn note_frames(time: Res<Time<Real>>, system: Option<Res<SystemInfo>>, mut log: ResMut<RideLog>) {
    let frame = time.delta_secs();
    log.frame = log.frame.max(frame);
    if log.rides.is_empty() {
        log.frames.clear();
    } else {
        log.frames.push(frame);
    }
    if log.frames.iter().sum::<f32>() >= FRAMES_FOR {
        let frames = std::mem::take(&mut log.frames);
        // (The first player's place: with two, the frames are both's.)
        let first = log.rides.values().min_by_key(|logged| logged.number);
        let at = first.map(|logged| {
            let along = logged.ride.last.map_or(0.0, |last| last.along);
            (logged.ride.clock, logged.number, along)
        });
        if let (Some((t, p, along)), Some(pace)) = (at, Pace::of(&frames)) {
            log.write(
                format_args!(
                    "frames t={t:.2} p={p} along={along:.0} count={} ms={:.2} slow={:.2} \
                     jitter={:.2} hitches={}",
                    frames.len(),
                    pace.middling,
                    pace.slow,
                    pace.jitter,
                    pace.hitches,
                ),
                system.as_deref(),
            );
        }
    }
    if frame < LATE_FRAME {
        return;
    }
    let riding: Vec<(f32, usize, f32)> = log
        .rides
        .values()
        .map(|logged| {
            let along = logged.ride.last.map_or(0.0, |last| last.along);
            (logged.ride.clock, logged.number, along)
        })
        .collect();
    for (t, p, along) in riding {
        log.write(
            format_args!(
                "late along={along:.0} ms={:.0} t={t:.2} p={p}",
                frame * 1000.0
            ),
            system.as_deref(),
        );
    }
}

/// The word on screen that a mark was noted, and how long it has left (s).
#[derive(Component)]
struct Noted(f32);

/// Whether a moment is being marked now.
pub fn marked(keyboard: &ButtonInput<KeyCode>, gamepads: &Query<&Gamepad>) -> bool {
    keyboard.just_pressed(MARK_KEY)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(MARK_BUTTON) && !gamepad.pressed(SHORTCUT_HELD))
}

/// The player marks this moment: something feels wrong, or is worth a look.
fn mark(
    keyboard: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    system: Option<Res<SystemInfo>>,
    font: Option<Res<UiFont>>,
    mut log: ResMut<RideLog>,
    mut commands: Commands,
) {
    if !marked(&keyboard, &gamepads) {
        return;
    }
    let mut lines = Vec::new();
    for logged in log.rides.values_mut() {
        logged.marks += 1;
        let Some(m) = logged.ride.last else { continue };
        lines.push((
            logged.marks,
            format!(
                "mark n={} along={:.0} lateral={:.1} speed={:.1} steer={:.2} grounded={} \
                 t={:.2} p={}",
                logged.marks,
                m.along,
                m.lateral,
                m.speed,
                m.steer,
                m.grounded,
                logged.ride.clock,
                logged.number
            ),
        ));
    }
    for (number, line) in lines {
        log.write(format_args!("{line}"), system.as_deref());
        commands.spawn((
            Noted(NOTED_FOR),
            DespawnOnExit(GameState::Race),
            Text::new(format!("· {number} ·")),
            TextFont {
                font: font
                    .as_ref()
                    .map_or_else(default, |font| font.0.clone())
                    .into(),
                font_size: FontSize::Px(22.0),
                ..default()
            },
            TextColor(Color::srgb(1.0, 0.78, 0.25)),
            Node {
                position_type: PositionType::Absolute,
                top: percent(18),
                left: percent(48),
                ..default()
            },
        ));
    }
}

fn fade_noted(
    time: Res<Time<Real>>,
    mut noted: Query<(Entity, &mut Noted)>,
    mut commands: Commands,
) {
    for (entity, mut noted) in &mut noted {
        noted.0 -= time.delta_secs();
        if noted.0 <= 0.0 {
            commands.entity(entity).despawn();
        }
    }
}

/// Out of the race: every ride ends.
fn end_rides(system: Option<Res<SystemInfo>>, mut log: ResMut<RideLog>) {
    let bikes: Vec<Entity> = log.rides.keys().copied().collect();
    for bike in bikes {
        log.end(bike, system.as_deref());
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod tests {
    use super::*;
    use crate::bike::advance;
    use crate::bike::ai::{Rival, decide};
    use crate::circuits::Circuit;

    #[test]
    fn the_pack_is_said_bike_by_bike() {
        let ridden = |laps, along, finished| {
            let mut progress = Progress::default();
            (progress.laps, progress.along) = (laps, along);
            progress.finished = finished;
            progress
        };
        let (first, second) = (ridden(2, 10.0, Some(61.5)), ridden(1, 400.25, None));
        assert_eq!(
            pack_said(vec![(3, &second, true), (0, &first, false)], 1000.0),
            "0:2010.0@61.50,3:1400.2!"
        );
    }

    /// How a rival of `skill`, alone, rides `circuit`: its second lap, and
    /// what happens on it; `None` if it is not round in time.
    pub fn ridden(circuit: &Circuit, skill: f32) -> Option<(Tally, Vec<Event>)> {
        let track = Track::new(&circuit.layout);
        let tuning = BikeTuning::on(circuit);
        let rival = Rival {
            skill,
            lane: 0.0,
            loops: false,
        };
        let mut state = BikeState::parked_on(&track, track.grid_pose(0, rival.lane));
        let mut ride = Ride::new(track.lap_length(), tuning.max_speed);
        let (dt, mut laps, mut happened) = (1.0 / 120.0, 0, Vec::new());
        for _ in 0..(400.0 / dt) as usize {
            let input = decide(&rival, rival.lane, f32::INFINITY, &state, &track, &tuning);
            state = advance(&state, &input, &track, &tuning, dt);
            for event in ride.goes_on(&moment(&state, &input, &track, &tuning), dt) {
                if let Event::Lap(tally) = event {
                    laps += 1;
                    if laps == 2 {
                        return Some((tally, happened));
                    }
                } else if laps == 1 {
                    happened.push(event);
                }
            }
        }
        None
    }

    /// Every track is ridden fast by a good rival: a share of the bike's
    /// top speed on average, no long crawl, and always something to do.
    /// Writes how each goes (`--nocapture`), as the log does.
    pub fn every_track_is_ridden_fast_on(circuits: &'static Circuits) {
        for circuit in circuits.iter() {
            let (tally, events) =
                ridden(circuit, 0.95).unwrap_or_else(|| panic!("{} takes too long", circuit.name));
            eprintln!("{}: {tally}", circuit.name);
            for event in &events {
                eprintln!("  {event}");
            }
            let mean = tally.mean() / tally.top;
            assert!(
                mean > 0.45,
                "{} is ridden at {mean} of its top",
                circuit.name
            );
            assert!(
                tally.slow < 0.12 * tally.secs,
                "{} crawls for {} s a lap",
                circuit.name,
                tally.slow
            );
        }
    }

    #[test]
    fn every_track_is_ridden_fast() {
        every_track_is_ridden_fast_on(&crate::testing::DEMO);
    }

    const DT: f32 = 0.01;

    /// A lap of 1000 m ridden from 100 m at 50 m/s for `secs` seconds,
    /// each moment changed by `change` (given the time).
    fn rode(secs: f32, change: impl Fn(f32, &mut Moment)) -> (Ride, Vec<Event>) {
        let mut ride = Ride::new(1000.0, 60.0);
        let mut events = Vec::new();
        let mut along = 100.0;
        for step in 0..(secs / DT) as usize {
            let mut m = Moment {
                speed: 50.0,
                throttle: 1.0,
                wall: 10.0,
                grounded: true,
                ..default()
            };
            change(step as f32 * DT, &mut m);
            along = (along + m.speed * DT) % 1000.0;
            m.along = along;
            events.extend(ride.goes_on(&m, DT));
        }
        (ride, events)
    }

    #[test]
    fn a_lap_is_tallied_from_line_to_line() {
        // Its first lap from 100 m on (900 m), then a whole one.
        let (ride, events) = rode(40.0, |_, _| {});
        let laps: Vec<&Tally> = events
            .iter()
            .filter_map(|event| match event {
                Event::Lap(tally) => Some(tally),
                _ => None,
            })
            .collect();
        assert_eq!(laps.len(), 2);
        assert!((laps[1].secs - 20.0).abs() < 0.05, "{:?}", laps[1]);
        assert!((laps[1].mean() - 50.0).abs() < 0.1);
        assert!((laps[1].fast_share() - 1.0).abs() < 1e-3);
        assert!((laps[1].flow_rate() - 5.0).abs() < 0.01);
        // Nothing to do all the way.
        assert!((laps[1].idle - 38.0).abs() < 2.5, "{}", laps[1].idle);
        assert!(ride.tally().secs < 3.0);
    }

    #[test]
    fn a_bend_a_flight_and_a_slow_stretch_are_told_once_over() {
        let (_, events) = rode(12.0, |t, m| {
            if (2.0..4.0).contains(&t) {
                m.curve = -1.0 / 50.0;
                m.steer = -1.0;
                m.speed = 30.0;
                m.brake = if t < 2.5 { 1.0 } else { 0.0 };
                m.lateral = 6.0;
            }
            if (5.0..6.0).contains(&t) {
                m.grounded = false;
                m.height = 3.0;
            }
            if (7.0..9.0).contains(&t) {
                m.speed = 10.0;
            }
        });
        assert_eq!(events.len(), 3, "{events:?}");
        let Event::Bend {
            radius,
            slowest,
            at_stop,
            braking,
            nearest,
            ..
        } = events[0]
        else {
            panic!("{events:?}");
        };
        assert_eq!((radius, slowest, nearest), (-50.0, 30.0, 4.0));
        assert!((at_stop - 2.0).abs() < 0.03 && (braking - 0.5).abs() < 0.03);
        assert!(matches!(events[1], Event::Flight { height, secs, .. }
            if height == 3.0 && (secs - 1.0).abs() < 0.03));
        assert!(matches!(events[2], Event::Slow { secs, slowest, .. }
            if slowest == 10.0 && (secs - 2.0).abs() < 0.03));
        assert_eq!(
            events[1].to_string().split(' ').next(),
            Some("flight"),
            "each says first what it is"
        );
    }

    #[test]
    fn a_bend_says_how_much_grip_it_asked_for_and_how_it_was_steered() {
        let bend = |asked: fn(f32) -> f32| {
            let (_, events) = rode(8.0, |t, m| {
                let into = t - 2.0;
                m.grip = 25.0;
                if (0.0..4.0).contains(&into) {
                    // 50 m/s round 100 m to the left: 25 m/s² across. The
                    // bike turns half as much.
                    m.curve = 1.0 / 100.0;
                    m.heading = 0.25 * into;
                    m.lateral = -5.0;
                    m.asked = asked(into);
                    m.hands.keys = 1.0;
                } else if into >= 4.0 {
                    m.heading = 1.0;
                }
            });
            match events[..] {
                [
                    Event::Bend {
                        need,
                        used,
                        swings,
                        wide,
                        by,
                        ..
                    },
                ] => (need, used, swings, wide, by),
                _ => panic!("{events:?}"),
            }
        };
        // In, and out again.
        let (need, used, swings, wide, by) = bend(|t| if t < 3.0 { 0.6 } else { 0.0 });
        assert!((need - 1.0).abs() < 0.01, "{need}");
        assert!((used - 0.5).abs() < 0.02, "{used}");
        assert_eq!((swings, by), (1, By::Keys));
        assert!((wide - 0.5).abs() < 0.01, "to the outside: {wide}");
        // In four bites; less than a swing back does not count.
        let (_, _, swings, ..) = bend(|t| if t % 1.0 < 0.5 { 0.6 } else { 0.2 });
        assert_eq!(swings, 7);
        // (The one is letting go of it, out of the bend.)
        let (_, _, swings, ..) = bend(|t| 0.6 - if t % 1.0 < 0.5 { 0.1 } else { 0.0 });
        assert_eq!(swings, 1);
    }

    #[test]
    fn the_pace_of_the_frames_tells_even_ones_from_uneven() {
        assert_eq!(Pace::of(&[]), None);
        let even = Pace::of(&[0.01; 200]).unwrap();
        assert!((even.middling - 10.0).abs() < 1e-3 && even.jitter < 1e-3);
        assert_eq!(even.hitches, 0);
        // As many a second, but by turns short and long.
        let uneven: Vec<f32> = (0..200)
            .map(|k| if k % 2 == 0 { 0.006 } else { 0.014 })
            .collect();
        assert!((Pace::of(&uneven).unwrap().jitter - 8.0).abs() < 0.01);
        let mut hitching = [0.01; 200];
        hitching[50] = 0.03;
        let hitching = Pace::of(&hitching).unwrap();
        assert_eq!(hitching.hitches, 1);
        assert!((hitching.middling - 10.0).abs() < 1e-3);
    }

    #[test]
    fn a_fall_says_how_it_came_and_ends_what_was_going_on() {
        let (ride, events) = rode(8.0, |t, m| {
            m.lateral = 9.2;
            m.grounded = !(3.0..4.0).contains(&t);
            m.hit = ((t - 4.1).abs() < 0.5 * DT).then_some(0.8);
            m.down = (4.1..6.0).contains(&t);
            m.steer = 1.0;
        });
        let falls: Vec<&Event> = events
            .iter()
            .filter(|event| matches!(event, Event::Fall { .. } | Event::Hit { .. }))
            .collect();
        assert_eq!(falls.len(), 2, "{events:?}");
        assert!(matches!(falls[0], Event::Hit { wall: true, .. }));
        assert!(matches!(
            falls[1],
            Event::Fall {
                wall: true,
                landing: true,
                at_stop: true,
                ..
            }
        ));
        assert!((ride.tally().down - 1.9).abs() < 0.03);
    }
}
