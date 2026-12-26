//! The voice of a bike that hovers, in the manner of the speeders of space
//! films: those were made of old fighters' engines, two recordings one over
//! the other. So here there are two big engines of many cylinders, one
//! turning a little faster than the other, so that they beat together,
//! slowly standing still and as a flutter flat out; the scream of their
//! superchargers, torn by the explosions; and the whole through a short
//! echo of itself that sweeps with the speed, as a machine heard passing
//! close over the ground. It has no gears: one long climb from standing
//! still to flat out. Nothing is a recording: it is all worked out here.

use std::f32::consts::TAU;

use super::synth::{BandPass, Noise, SAMPLE_RATE, one_pole};

/// How often its engines fire, standing still and flat out (Hz), and how
/// much faster the second turns than the first.
const FIRES: (f32, f32) = (46.0, 205.0);
const SECOND: f32 = 1.043;
/// How hard each of an engine's cylinders fires: unlike, or it would be a
/// plain note and no growl.
const CYLINDERS: [f32; 6] = [1.0, 0.72, 1.12, 0.84, 1.2, 0.66];
/// How long the push of each explosion lasts, and its burst of noise (s).
const PUSH_TIME: f32 = 0.0011;
const BURST_TIME: f32 = 0.0024;
/// What the engines sound through: where, standing still and flat out (Hz),
/// how narrow and how loud. They climb far less than the engines do, which
/// is what gives the climb a voice.
const THROATS: [(f32, f32, f32, f32); 3] = [
    (105.0, 190.0, 1.1, 1.3),
    (330.0, 640.0, 2.6, 1.5),
    (900.0, 1750.0, 3.5, 0.75),
];
/// The scream: how many times higher than the engines fire, how far they
/// bend it, and how loud it is standing still and flat out.
const SCREAM_OVER: f32 = 7.18;
const SCREAM_BEND: f32 = 1.7;
const SCREAM: (f32, f32) = (0.05, 0.34);
/// The echo of itself: how late, standing still and flat out (s), how far
/// and how often it wanders (as a share, Hz), how much of it comes round
/// again and how much is heard.
const ECHO: (f32, f32) = (0.0046, 0.0011);
const ECHO_WANDERS: (f32, f32) = (0.16, 0.13);
const ECHO_AGAIN: f32 = 0.42;
const ECHO_HEARD: f32 = 0.7;
const ECHO_ROOM: usize = 512;
/// The tearing of a drift: how often (Hz), and how deep.
const TEARS: (f32, f32) = (27.0, 0.55);
/// How much higher everything sounds with the nitro.
const BOOST_HIGHER: f32 = 0.14;
/// What it is all darkened from, standing still and flat out (Hz).
const DARKEN: (f32, f32) = (1500.0, 5200.0);
/// How loud it is over the whole.
const GAIN: f32 = 1.45;
/// Every how many samples what sweeps slowly is worked out again.
const SWEEP_EVERY: u32 = 64;

/// What is asked of it, from one sample to the next: how fast it turns (0
/// to 1, a little over with the nitro), and how much gas, drift and nitro
/// it has (0 to 1).
#[derive(Clone, Copy, Default)]
pub(super) struct Push {
    pub spin: f32,
    pub load: f32,
    pub drift: f32,
    pub boost: f32,
}

/// One of its two engines.
#[derive(Default)]
struct Rotor {
    cycle: f32,
    cylinder: usize,
    push: f32,
    burst: f32,
    scream: f32,
}

/// What it keeps from one sample to the next.
pub(super) struct Thruster {
    rotors: [Rotor; 2],
    throats: [BandPass; 3],
    tear: BandPass,
    sub: f32,
    wander: f32,
    tearing: f32,
    echo: [f32; ECHO_ROOM],
    at: usize,
    dark: [f32; 2],
    keep: f32,
    late: f32,
    still: f32,
    settle: f32,
    until_sweep: u32,
    push_decay: f32,
    burst_decay: f32,
}

impl Default for Thruster {
    fn default() -> Self {
        let dt = 1.0 / SAMPLE_RATE as f32;
        Self {
            rotors: [
                Rotor::default(),
                Rotor {
                    cycle: 0.4,
                    cylinder: 3,
                    ..Rotor::default()
                },
            ],
            throats: THROATS.map(|(low, _, narrow, _)| BandPass::tuned(low, narrow)),
            tear: BandPass::tuned(1700.0, 0.8),
            sub: 0.0,
            wander: 0.0,
            tearing: 0.0,
            echo: [0.0; ECHO_ROOM],
            at: 0,
            dark: [0.0; 2],
            keep: 0.2,
            late: ECHO.0,
            still: 0.0,
            settle: one_pole(25.0),
            until_sweep: 0,
            push_decay: (-dt / PUSH_TIME).exp(),
            burst_decay: (-dt / BURST_TIME).exp(),
        }
    }
}

fn between(ends: (f32, f32), share: f32) -> f32 {
    ends.0 + (ends.1 - ends.0) * share
}

impl Thruster {
    pub(super) fn sample(&mut self, push: Push, noise: &mut Noise) -> f32 {
        let dt = 1.0 / SAMPLE_RATE as f32;
        let Push {
            spin,
            load,
            drift,
            boost,
        } = push;
        let share = spin.clamp(0.0, 1.0);
        self.wander = (self.wander + ECHO_WANDERS.1 * dt).fract();
        if self.until_sweep == 0 {
            self.until_sweep = SWEEP_EVERY;
            for (throat, &(low, high, narrow, _)) in self.throats.iter_mut().zip(&THROATS) {
                let center = between((low, high), share) * (1.0 + 0.5 * BOOST_HIGHER * boost);
                throat.tune(center, narrow);
            }
            self.keep = one_pole(between(DARKEN, share) * (0.75 + 0.25 * load));
            // Never quite the same twice in a row.
            let turn = TAU * self.wander;
            let wander = 1.0 + ECHO_WANDERS.0 * (0.6 * turn.sin() + 0.4 * (3.0 * turn + 1.0).sin());
            self.late = between(ECHO, share) * wander * SAMPLE_RATE as f32;
        }
        self.until_sweep -= 1;

        let fires = between(FIRES, spin.max(0.0)) * (1.0 + BOOST_HIGHER * boost);
        let (mut pushed, mut burst, mut scream) = (0.0, 0.0, 0.0);
        for (k, rotor) in self.rotors.iter_mut().enumerate() {
            let rate = fires * if k == 0 { 1.0 } else { SECOND };
            rotor.cycle += rate * dt;
            if rotor.cycle >= 1.0 {
                rotor.cycle -= 1.0;
                rotor.cylinder = (rotor.cylinder + 1) % CYLINDERS.len();
                let hard =
                    CYLINDERS[rotor.cylinder] * (0.45 + 0.55 * load) * (1.0 + 0.08 * noise.next());
                // It fired a little before this sample.
                rotor.push += hard * self.push_decay.powf(rotor.cycle / (rate * dt));
                rotor.burst += hard * (0.2 + 0.8 * load);
            }
            let bend = SCREAM_BEND * (TAU * rotor.cycle).sin();
            rotor.scream = (rotor.scream + rate * SCREAM_OVER * dt).fract();
            scream += (TAU * rotor.scream + bend).sin() * (0.35 + 0.65 * rotor.push.min(1.5));
            pushed += rotor.push;
            burst += rotor.burst;
            rotor.push *= self.push_decay;
            rotor.burst *= self.burst_decay;
        }
        self.sub = (self.sub + fires * dt).fract();
        let hiss = noise.next();

        let struck = pushed + 0.45 * hiss * burst;
        let mut out = 0.35 * pushed;
        for (throat, &(.., loud)) in self.throats.iter_mut().zip(&THROATS) {
            out += loud * throat.process(struck);
        }
        out += 0.22 * (TAU * self.sub).sin() * (0.6 + 0.4 * load);
        out += between(SCREAM, share) * scream * (0.45 + 0.55 * load + 0.35 * boost);
        let tear = self.tear.process(hiss * (0.3 + burst));
        out += tear * (0.35 * load * share + 0.9 * drift + 0.9 * boost);
        self.tearing = (self.tearing + TEARS.0 * dt).fract();
        out *= 1.0 - TEARS.1 * drift * (0.5 + 0.5 * (TAU * self.tearing).sin());

        // The echo of itself, between two of the samples it keeps.
        let late = self.late.clamp(1.0, ECHO_ROOM as f32 - 2.0);
        let (whole, part) = (late as usize, late.fract());
        let before = |back: usize| self.echo[(self.at + ECHO_ROOM - back) % ECHO_ROOM];
        let echo = before(whole) * (1.0 - part) + before(whole + 1) * part;
        self.echo[self.at] = out + ECHO_AGAIN * echo;
        self.at = (self.at + 1) % ECHO_ROOM;
        out += ECHO_HEARD * echo;

        // The explosions only push: what they push on average is not sound.
        self.still += (out - self.still) * self.settle;
        let out = ((out - self.still) * (1.1 + 0.7 * load + 0.4 * boost)).tanh();
        self.dark[0] += (out - self.dark[0]) * self.keep;
        self.dark[1] += (self.dark[0] - self.dark[1]) * self.keep;
        let loud = (0.32 + 0.3 * load + 0.16 * share) * (1.0 + 0.15 * drift + 0.2 * boost);
        GAIN * loud * self.dark[1]
    }
}
