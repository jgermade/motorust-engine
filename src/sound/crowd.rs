//! The people who watch a race: how excited each lot of them is
//! ([`Watching`]) and how they sound, from the cameras.
//!
//! Synthesised like everything else: the murmur of many is noise through the
//! resonances of a mouth, coming and going as talk does; over it, a few
//! voices close enough to be told apart, which call out more often, longer
//! and higher the more excited they are; and clapping, whistles and the roar
//! of them all when a bike goes by in the air, at the start and at the
//! finish.

use std::f32::consts::{PI, TAU};

use bevy::prelude::*;

use super::synth::{BandPass, Noise, Param, SAMPLE_RATE, one_pole, pan};
use crate::bike::{BikeState, LocalPlayer, Player};
use crate::geometry::{approach, smoothstep};
use crate::race::RaceCue;
use crate::race::lights::StartBeep;

/// People watching the race from where this is (a row by the road, a
/// stand): they get excited as the bikes go by, and are heard. Whatever
/// builds a circuit's scenery puts one where it puts people.
#[derive(Component, Clone, Copy, Debug)]
#[require(Transform)]
pub struct Watching {
    /// How many there are, more or less: the more, the louder.
    pub people: f32,
    /// How excited they are, from 0 to 1: kept here ([`excite`]), for what
    /// moves them to read.
    pub excited: f32,
}

impl Watching {
    pub fn new(people: f32) -> Self {
        Self {
            people,
            excited: 0.0,
        }
    }
}

/// How near a bike excites them wholly, and how near at all (m).
const SEEN: (f32, f32) = (18.0, 60.0);
/// How much a bike going by does, one in the air, and how much of it a
/// rival's does; and how fast a bike goes by for all of it (m/s).
const GOING_BY: f32 = 0.55;
const FLYING: f32 = 1.0;
const A_RIVAL: f32 = 0.75;
const FAST: f32 = 30.0;
/// How long it has to be in the air to be a jump and not a bump (s).
const A_JUMP: f32 = 0.2;
/// How fast they get excited and calm down (1/s).
const EXCITED_IN: f32 = 5.0;
const CALM_IN: f32 = 0.45;
/// How long they all cheer the start, and a finish or a record (s).
const START_CHEER: f32 = 2.5;
const FINISH_CHEER: f32 = 5.0;

/// How many people sound at full volume right beside the camera, and how
/// far off they sound half as loud (m).
const FULL: f32 = 120.0;
const HALF: f32 = 28.0;
/// How far they are heard at all (m).
const HEARD: f32 = 260.0;

/// How much a bike excites who is `distance` metres from it.
fn stirred(distance: f32, speed: f32, air: f32, rival: bool) -> f32 {
    let near = 1.0 - smoothstep(SEEN.0, SEEN.1, distance);
    let what = match air > A_JUMP {
        true => FLYING,
        false => GOING_BY * smoothstep(0.2 * FAST, FAST, speed.abs()),
    };
    near * what * if rival { A_RIVAL } else { 1.0 }
}

/// How loud `people` are from `distance` metres off, from 0 to 1.
fn loudness(people: f32, distance: f32) -> f32 {
    let far = 1.0 / (1.0 + (distance / HALF).powi(2)).sqrt();
    let faded = 1.0 - smoothstep(0.7 * HEARD, HEARD, distance);
    (people / FULL).sqrt().min(1.0) * far * faded
}

/// The people get excited and calm down as the bikes go by, and all of them
/// at once at the moments of a race.
pub(super) fn excite(
    time: Res<Time>,
    mut starts: MessageReader<StartBeep>,
    mut cues: MessageReader<RaceCue>,
    mut cheering: Local<f32>,
    bikes: Query<(&BikeState, &GlobalTransform, Has<Player>, Has<LocalPlayer>)>,
    mut crowds: Query<(&mut Watching, &GlobalTransform), Without<BikeState>>,
) {
    let dt = time.delta_secs();
    *cheering = (*cheering - dt).max(0.0);
    if starts.read().any(|beep| matches!(beep, StartBeep::Go)) {
        *cheering = cheering.max(START_CHEER);
    }
    for cue in cues.read() {
        if matches!(cue, RaceCue::Won | RaceCue::Finished | RaceCue::Record) {
            *cheering = cheering.max(FINISH_CHEER);
        }
    }
    for (mut crowd, at) in &mut crowds {
        let at = at.translation();
        let stirred = bikes
            .iter()
            .map(|(bike, place, player, other_player)| {
                let distance = place.translation().distance(at);
                stirred(distance, bike.speed, bike.air, !(player || other_player))
            })
            .fold(if *cheering > 0.0 { 0.9 } else { 0.0 }, f32::max);
        let rate = match stirred > crowd.excited {
            true => EXCITED_IN,
            false => CALM_IN,
        };
        let now = approach(crowd.excited, stirred, rate, dt);
        if (now - crowd.excited).abs() > 1e-4 {
            crowd.excited = now;
        }
    }
}

/// How `crowds` (each where it is) sound from `listeners` (each where it is
/// and its right): in the left ear, in the right, and how excited.
pub(super) fn heard(listeners: &[(Vec3, Vec3)], crowds: &[(Vec3, Watching)]) -> (f32, f32, f32) {
    let (mut left, mut right, mut excited, mut all) = (0.0, 0.0, 0.0, 0.0);
    for (at, crowd) in crowds {
        let Some((ear, side)) = listeners
            .iter()
            .min_by(|a, b| a.0.distance(*at).total_cmp(&b.0.distance(*at)))
        else {
            continue;
        };
        let offset = *at - *ear;
        let loud = loudness(crowd.people, offset.length());
        // Right beside the camera they are all round it, not at one ear.
        let aside = offset.dot(*side) / offset.length().max(12.0);
        let (l, r) = pan(loud, 0.85 * aside);
        // (Each its own noise: what adds up is their power.)
        left += l * l;
        right += r * r;
        excited += loud * loud * crowd.excited;
        all += loud * loud;
    }
    let loudest = f32::sqrt(left + right).max(1.0);
    (
        left.sqrt() / loudest,
        right.sqrt() / loudest,
        excited / all.max(1e-6),
    )
}

/// What the game says of the people: how loud in each ear, and how excited,
/// from 0 to 1.
#[derive(Default)]
pub struct CrowdParams {
    pub left: Param,
    pub right: Param,
    pub excited: Param,
}

/// How loud the whole of it is: with the engine at full throttle, under it.
const LEVEL: f32 = 0.85;
/// Seconds the excitement and the volume take to follow the game's.
const FOLLOWS: f32 = 0.12;
/// The resonances of many mouths at once: their pitch (Hz), width (Q) and
/// weight.
const MOUTHS: [(f32, f32, f32); 3] = [(520.0, 1.1, 1.0), (1050.0, 1.3, 0.75), (2300.0, 1.6, 0.22)];
/// The vowels called out: their two first resonances (Hz).
const VOWELS: [(f32, f32); 5] = [
    (760.0, 1180.0),
    (560.0, 1750.0),
    (480.0, 860.0),
    (660.0, 1040.0),
    (360.0, 780.0),
];
/// How many voices can be told apart, and how loud they and the whistles are
/// over the rest.
const VOICES: usize = 12;
const CALLS: f32 = 0.85;
const WHISTLES: f32 = 0.07;

/// Someone calling out, over and over.
#[derive(Default)]
struct Voice {
    /// Seconds to the next call, how long this one is and how far into it.
    wait: f32,
    length: f32,
    time: f32,
    /// Its pitch (Hz), how far it rises, and its place in its cycle.
    pitch: f32,
    rise: f32,
    phase: f32,
    waver: f32,
    /// How loud, and where.
    near: f32,
    pan: f32,
    mouth: [BandPass; 2],
}

impl Voice {
    fn sample(&mut self, excited: f32, noise: &mut Noise, dt: f32) -> (f32, f32) {
        if self.time >= self.length {
            self.wait -= dt * (0.25 + 2.2 * excited);
            if self.wait > 0.0 {
                return (0.0, 0.0);
            }
            // Calm, a word; excited, a cheer held.
            let high = noise.chance() < 0.4;
            let base = if high { 235.0 } else { 135.0 };
            self.length = 0.16 + 0.2 * noise.chance() + excited * (0.4 + 0.8 * noise.chance());
            self.wait = 0.3 + 1.6 * noise.chance();
            self.time = 0.0;
            self.pitch = base * (0.85 + 0.35 * noise.chance()) * (1.0 + 0.7 * excited);
            self.rise = 0.06 + 0.22 * excited * noise.chance();
            self.waver = 4.5 + 2.5 * noise.chance();
            self.near = (0.35 + 0.65 * noise.chance()) * (0.35 + 0.65 * excited);
            self.pan = noise.next();
            let vowel = VOWELS[(noise.chance() * VOWELS.len() as f32) as usize % VOWELS.len()];
            let mouth = if high { 1.14 } else { 1.0 };
            self.mouth = [
                BandPass::tuned(vowel.0 * mouth, 4.5),
                BandPass::tuned(vowel.1 * mouth, 6.0),
            ];
        }
        let along = self.time / self.length;
        self.time += dt;
        // Up, and falling away at the end.
        let sweep = self.rise * (PI * along.powf(0.6)).sin() - 0.08 * along;
        let waver = 0.018 * (TAU * self.waver * self.time).sin();
        self.phase = (self.phase + self.pitch * (1.0 + sweep + waver) * dt).fract();
        // The throat's pulses, and some breath.
        let throat = (1.0 - self.phase).powi(3) - 0.25 + 0.12 * noise.next();
        let [low, high] = &mut self.mouth;
        let voice = low.process(throat) + 0.7 * high.process(throat);
        let envelope =
            smoothstep(0.0, 0.05 / self.length, along) * (1.0 - smoothstep(0.55, 1.0, along));
        pan(voice * envelope * self.near, self.pan)
    }
}

/// A whistle, two fingers in the mouth.
#[derive(Default)]
struct Whistle {
    wait: f32,
    time: f32,
    length: f32,
    pitch: f32,
    phase: f32,
    pan: f32,
}

impl Whistle {
    fn sample(&mut self, excited: f32, noise: &mut Noise, dt: f32) -> (f32, f32) {
        if self.time >= self.length {
            self.wait -= dt * smoothstep(0.35, 0.9, excited);
            if self.wait > 0.0 {
                return (0.0, 0.0);
            }
            self.wait = 0.8 + 2.5 * noise.chance();
            self.length = 0.3 + 0.35 * noise.chance();
            self.time = 0.0;
            self.pitch = 1900.0 + 700.0 * noise.chance();
            self.pan = noise.next();
        }
        let along = self.time / self.length;
        self.time += dt;
        let pitch = self.pitch * (0.85 + 0.3 * (PI * along).sin());
        self.phase = (self.phase + pitch * dt).fract();
        let envelope = smoothstep(0.0, 0.15, along) * (1.0 - smoothstep(0.7, 1.0, along));
        let breath = 1.0 + 0.3 * noise.next();
        pan((TAU * self.phase).sin() * envelope * breath, self.pan)
    }
}

/// One ear's murmur, roar and claps: each hears its own, so that the people
/// are all round and not in one point.
struct Ear {
    mouths: [BandPass; 3],
    /// How loud the talk is, wandering, and where to.
    talk: f32,
    to: f32,
    until: f32,
    clap: f32,
    hands: BandPass,
}

impl Default for Ear {
    fn default() -> Self {
        Self {
            mouths: MOUTHS.map(|(pitch, q, _)| BandPass::tuned(pitch, q)),
            talk: 0.5,
            to: 0.5,
            until: 0.0,
            clap: 0.0,
            hands: BandPass::tuned(1350.0, 1.3),
        }
    }
}

impl Ear {
    fn sample(&mut self, excited: f32, noise: &mut Noise, follow: f32, dt: f32) -> f32 {
        self.until -= dt;
        if self.until <= 0.0 {
            self.until = 0.09 + 0.16 * noise.chance();
            self.to = noise.chance();
        }
        self.talk += (self.to - self.talk) * follow;
        let hiss = noise.next();
        let murmur: f32 = (self.mouths.iter_mut().zip(MOUTHS))
            .map(|(mouth, (_, _, weight))| weight * mouth.process(hiss))
            .sum();
        // Talk comes and goes; a roar is steady.
        let steady = smoothstep(0.2, 0.9, excited);
        let swell = (0.45 + 0.75 * self.talk) * (1.0 - steady) + steady;
        let roar = murmur * swell * (0.22 + 0.7 * excited * excited);
        // Each clap a crack that dies in a hundredth of a second.
        let claps = 6.0 + 95.0 * smoothstep(0.15, 0.8, excited);
        if noise.chance() < claps * smoothstep(0.03, 0.3, excited) * dt {
            self.clap = self.clap.max(0.3 + 0.7 * noise.chance());
        }
        self.clap *= 1.0 - 130.0 * dt;
        roar + 1.1 * self.hands.process(self.clap * noise.next())
    }
}

/// The people as they sound.
pub(super) struct Crowd {
    left: f32,
    right: f32,
    excited: f32,
    follow: f32,
    wander: f32,
    ears: [Ear; 2],
    voices: [Voice; VOICES],
    whistles: [Whistle; 2],
}

impl Default for Crowd {
    fn default() -> Self {
        Self {
            left: 0.0,
            right: 0.0,
            excited: 0.0,
            follow: 1.0 - (-1.0 / (SAMPLE_RATE as f32 * FOLLOWS)).exp(),
            wander: one_pole(2.5),
            ears: Default::default(),
            voices: Default::default(),
            whistles: Default::default(),
        }
    }
}

impl Crowd {
    /// A stereo sample of the people `params` tells of.
    pub(super) fn sample(&mut self, params: &CrowdParams, noise: &mut Noise) -> (f32, f32) {
        self.left += (params.left.get() - self.left) * self.follow;
        self.right += (params.right.get() - self.right) * self.follow;
        self.excited += (params.excited.get() - self.excited) * self.follow;
        if self.left + self.right < 1e-3 {
            return (0.0, 0.0);
        }
        let dt = 1.0 / SAMPLE_RATE as f32;
        let excited = self.excited;
        let [one, other] = &mut self.ears;
        let mut left = one.sample(excited, noise, self.wander, dt);
        let mut right = other.sample(excited, noise, self.wander, dt);
        for voice in &mut self.voices {
            let (l, r) = voice.sample(excited, noise, dt);
            left += CALLS * l;
            right += CALLS * r;
        }
        for whistle in &mut self.whistles {
            let (l, r) = whistle.sample(excited, noise, dt);
            left += WHISTLES * l;
            right += WHISTLES * r;
        }
        (left * self.left * LEVEL, right * self.right * LEVEL)
    }
}

#[cfg(any(test, feature = "testing"))]
mod tests {
    use super::*;

    /// `seconds` of people right by the camera, as excited as said, once
    /// they have settled.
    fn render(volume: f32, excited: f32, seconds: f32) -> Vec<(f32, f32)> {
        let params = CrowdParams::default();
        params.left.set(volume);
        params.right.set(volume);
        params.excited.set(excited);
        let (mut crowd, mut noise) = (Crowd::default(), Noise(0x1234_5678));
        for _ in 0..SAMPLE_RATE {
            crowd.sample(&params, &mut noise);
        }
        (0..(seconds * SAMPLE_RATE as f32) as usize)
            .map(|_| crowd.sample(&params, &mut noise))
            .collect()
    }

    fn rms(samples: &[(f32, f32)]) -> f32 {
        let power: f32 = samples.iter().map(|(l, r)| l * l + r * r).sum();
        (power / (2 * samples.len()) as f32).sqrt()
    }

    #[test]
    fn nobody_near_makes_no_sound() {
        assert!(render(0.0, 1.0, 1.0).iter().all(|s| *s == (0.0, 0.0)));
    }

    #[test]
    fn excited_people_roar_and_calm_ones_murmur() {
        let (calm, wild) = (render(0.7, 0.0, 6.0), render(0.7, 1.0, 6.0));
        let (low, high) = (rms(&calm), rms(&wild));
        println!("murmur {low}, roar {high}");
        assert!(low > 0.004, "the murmur is heard: {low}");
        assert!(high > 2.5 * low, "a roar: {high} against {low}");
        assert!(high < 0.35, "not deafening: {high}");
        for (left, right) in calm.iter().chain(&wild) {
            assert!(left.abs() < 1.5 && right.abs() < 1.5 && left.is_finite());
        }
        // All round, not in one point: the ears do not hear the same.
        let both: f32 = wild.iter().map(|(l, r)| l * r).sum::<f32>() / wild.len() as f32;
        assert!(both < 0.7 * high * high, "{both} of {}", high * high);
    }

    #[test]
    fn a_bike_in_the_air_excites_them_more_than_one_going_by() {
        let (by, over) = (
            stirred(12.0, 40.0, 0.0, false),
            stirred(12.0, 40.0, 0.6, false),
        );
        assert!(over > by && by > 0.3, "{over} and {by}");
        assert!(stirred(12.0, 40.0, 0.6, true) < over, "a player's more");
        assert_eq!(stirred(12.0, 0.0, 0.0, false), 0.0, "nor one that stands");
        assert_eq!(stirred(90.0, 40.0, 0.6, false), 0.0, "nor far off");
    }

    #[test]
    fn the_people_are_heard_from_where_they_are() {
        let ear = [(Vec3::ZERO, Vec3::X)];
        let crowd = |x: f32, people: f32| (Vec3::new(x, 0.0, -10.0), Watching::new(people));
        let (left, right, _) = heard(&ear, &[crowd(30.0, 100.0)]);
        assert!(right > 1.5 * left, "on the right: {left} {right}");
        let near = heard(&ear, &[crowd(10.0, 100.0)]);
        assert!(near.0 + near.1 > left + right, "nearer, louder");
        assert_eq!(heard(&ear, &[crowd(400.0, 5000.0)]), (0.0, 0.0, 0.0));
        assert_eq!(heard(&ear, &[]), (0.0, 0.0, 0.0));
        // A whole stadium is no louder than the most there is.
        let stadium: Vec<_> = (0..40)
            .map(|k| crowd(k as f32 * 4.0 - 80.0, 2000.0))
            .collect();
        let (left, right, _) = heard(&ear, &stadium);
        assert!(left.hypot(right) < 1.001, "{left} {right}");
        // With two players, from the nearer.
        let two = [ear[0], (Vec3::new(400.0, 0.0, 0.0), Vec3::X)];
        assert!(heard(&two, &[crowd(400.0, 100.0)]).0 > 0.3);
    }
}
