//! Pilotos rivales: siguen su carril a lo largo del circuito, frenan antes de
//! las curvas y aceleran a la salida. Si alcanzan a otra moto que va por su
//! trazada, se abren hacia el lado con sitio para adelantarla, y si no caben,
//! levantan el gas en vez de embestirla; luego vuelven a su carril. Conducen
//! con los mismos mandos ([`BikeInput`]) y la misma física que el jugador.
//! Some take the branches off the lap (see [`crate::track::Branch`]) and go
//! round their loops, flat out, keeping to their line across the running
//! surface; a rival pushed onto a branch it does not take follows it too,
//! back to the lap. Where the road splits without a loop, each rival rides
//! the branch on the side of its lane, or the lap. Hover bikes' rivals drift
//! the long bends, the better they are the more of them, and those on wheels
//! pull wheelies on the straights, the longer the better they are.

use bevy::prelude::*;

use super::{BikeInput, BikeState, BikeTuning, Race, Ride, move_toward};
use crate::geometry::{heading_of, wrap_angle};
use crate::track::{Fork, SAMPLE_SPACING, Track};

/// Distancia a la que mira por delante para apuntar: fija más la que recorre
/// en este tiempo. Mirar más lejos a más velocidad evita los eses.
const LOOK_AHEAD_DISTANCE: f32 = 8.0;
const LOOK_AHEAD_TIME: f32 = 0.4;
/// Where the road grips harder (see [`Track::grip_at`]), the most of it a
/// rival plans its speed round a bend with.
const PLANNED_GRIP: f32 = 1.6;
/// And how much of what it grips over a road's.
const GRIP_SHARE: f32 = 0.6;
/// How much more of the grip they plan their bends with (a share of it) for
/// each bit of skill past 1, and how much more at most: what a bike has with
/// its steering near the stop (see [`BikeTuning::steer_for`]), less some to
/// hold its line with.
const DARING_GRIP: f32 = 15.0;
const MOST_DARING_GRIP: f32 = 1.15;
/// And the share of that for this long (m) where a road parts from the lap
/// and where it is back on it: the two part and meet in an S, with no time in
/// it to go from one side to the other as hard as in a bend.
const SPLIT_DARING: f32 = 0.35;
const SPLIT_REACH: f32 = 160.0;
/// Fracción del freno con la que planea las frenadas, para llegar con margen.
const PLANNED_BRAKING: f32 = 0.6;
/// How much more of the brakes a rival plans with for each bit of skill
/// past 1 (only on very hard): it brakes later.
const DARING_BRAKING: f32 = 2.0;
/// Metros extra que revisa por delante además de su distancia de frenado.
const EXTRA_HORIZON: f32 = 25.0;
/// Puntos a cada lado con los que suaviza la curvatura del trazado.
const CURVATURE_WINDOW: usize = 3;
/// Ve a las motos de delante a esta distancia más lo que recorre en este
/// tiempo (m, s).
const TRAFFIC_DISTANCE: f32 = 6.0;
const TRAFFIC_TIME: f32 = 1.6;
/// Separación de lado a lado para pasar junto a otra moto (m), y lo que deja
/// hasta el borde del asfalto.
const CLEARANCE: f32 = 2.1;
const EDGE_MARGIN: f32 = 1.0;
/// Lo deprisa que cambia de trazada (m/s), más cuanto más deprisa va.
const LINE_RATE: f32 = 2.0;
const LINE_RATE_PER_SPEED: f32 = 0.03;
/// Si no puede pasar, se queda a esta distancia de la de delante (m).
const FOLLOW_GAP: f32 = 4.0;
/// A bike from this far behind to this far ahead (m) is beside a rival: it
/// does not move across into it. Off the grid, where the bikes set off side
/// by side, it keeps to its side of the road until there is room.
const BESIDE: f32 = 6.0;
/// A hover bike's rivals, at up to twice the speeds of those on wheels,
/// swing further off their lines and close in on each other faster: from
/// the first of these speeds to the second (m/s), they leave as much more
/// as this to the side, behind the one ahead, and either way of the bikes
/// beside them (m).
const HOVER_ROOM_FROM: (f32, f32) = (80.0, 150.0);
const HOVER_ROOM: (f32, f32, f32) = (0.8, 6.0, 8.0);
/// Over the last this many metres of a branch without a loop (m), a rival
/// gives way to a bike on the lap from this far behind to this far ahead
/// (m), from where it is now to where it will be by the time the rival
/// gets to the lap (so that one catching it up from further behind counts
/// too), and within this much more than the clearance across (m): going
/// this much slower than it (m/s), or slower still for it to be that far
/// ahead by then, though no more than twice as much slower.
const MERGE_ZONE: f32 = 120.0;
const MERGE_BEHIND: f32 = 4.0;
const MERGE_AHEAD: f32 = 15.0;
const MERGE_MARGIN: f32 = 1.5;
const MERGE_YIELD: f32 = 8.0;
/// Past a road bike's top speed it does so from further back, up to this many
/// times: the same metres go by in no time (see [`HOVER_ROOM_FROM`]).
const HOVER_MERGE_ZONE: f32 = 3.5;
/// Over this long before it leaves the lap by a branch without a loop (s), a
/// rival gives way as much to a bike about level with it on the side the
/// branch leaves from: that one may well keep to the lap, and their ways
/// would cross.
const SPLIT_TIME: f32 = 2.5;
/// Not to one slower than this (m/s): it would end up standing beside a bike
/// that has fallen there.
const SPLIT_SPEED: f32 = 2.0 * MERGE_YIELD;
/// Round a loop, how long a rival takes to get back to its line across the
/// running surface (s), how far it turns for that at most (rad), and how
/// long it takes to point the way it wants to (s).
const LOOP_LINE_TIME: f32 = 1.0;
const LOOP_MAX_YAW: f32 = 0.15;
const LOOP_TURN_TIME: f32 = 0.3;

/// Un rival controlado por la máquina.
#[derive(Component, Clone, Copy, Debug)]
pub struct Rival {
    /// Fracción de la punta y del agarre de la moto que se atreve a usar (0..1];
    /// past 1 only on very hard (see [`decide`]).
    pub skill: f32,
    /// Distancia a la izquierda de la línea central por la que va (m).
    pub lane: f32,
    /// Whether it takes the branches off the lap and rides their loops (and
    /// every branch without one).
    pub loops: bool,
}

/// How far to the side of the middle of the lap a rival's lane must be for
/// it to take a branch without a loop on that side (m).
const FORK_LANE: f32 = 2.0;

impl Rival {
    /// Whether it rides `fork` rather than the lap beside it: if it takes
    /// the branches, or if its lane is on that side.
    pub fn takes(&self, fork: &Fork) -> bool {
        self.loops || self.lane * fork.side >= FORK_LANE
    }

    /// Whether it rides road `road` (see [`crate::track::Nearest::road`])
    /// where it shares the lap's.
    fn rides(&self, track: &Track, road: usize) -> bool {
        match track.forks().iter().find(|fork| fork.road == road) {
            Some(fork) => self.takes(fork),
            None => self.loops,
        }
    }
}

/// A point of a rival's way ahead.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Waypoint {
    /// Point `index` of the centre line of road `road` (see
    /// [`crate::track::Nearest::road`]).
    Road(usize, usize),
    /// Straight on into loop `loop` (see [`Track::loops`]), this many metres
    /// past its mouth: round it, it keeps to its line (see [`loop_steer`]).
    Into(usize, f32),
}

impl Waypoint {
    /// Whether it is by where a branch without a loop leaves the lap or joins
    /// it, on either of the two (see [`SPLIT_REACH`]).
    fn at_a_split(self, track: &Track) -> bool {
        let Waypoint::Road(road, index) = self else {
            return false;
        };
        let line = track.road(road);
        let reach = (SPLIT_REACH / line.step_length()) as usize;
        if road != 0 {
            let forked = track.forks().iter().any(|fork| fork.road == road);
            return forked && (index < reach || index + reach > line.sample_count());
        }
        let n = track.sample_count();
        track
            .forks()
            .iter()
            .any(|fork| (index + n - fork.fork) % n < reach || (fork.join + n - index) % n < reach)
    }

    /// Where a rival riding `state` is on its way: the point of the road it
    /// rides nearest to it. A rival that does not take the branches keeps
    /// to the lap where they share its road.
    fn start(track: &Track, state: &BikeState, rival: &Rival) -> Self {
        let lap = track.nearest_index_at(state.position, state.elevation);
        let nearest = track.nearest_at(state.position, state.elevation);
        let off_lap = state.position.distance(track.centerline()[lap]) > track.wall_at(lap);
        if nearest.road != 0 && (rival.rides(track, nearest.road) || off_lap) {
            Waypoint::Road(nearest.road, nearest.index)
        } else {
            Waypoint::Road(0, lap)
        }
    }

    /// The next point on the way, about [`SAMPLE_SPACING`] further on.
    fn next(self, track: &Track, rival: &Rival) -> Self {
        match self {
            Waypoint::Road(0, index) => {
                let index = (index + 1) % track.sample_count();
                let looped = track.loops().iter().find(|looped| looped.fork == index);
                let fork = track
                    .forks()
                    .iter()
                    .find(|fork| fork.fork == index && rival.takes(fork));
                match (looped, fork) {
                    (Some(looped), _) if rival.loops => Waypoint::Road(looped.approach, 0),
                    (_, Some(fork)) => Waypoint::Road(fork.road, 0),
                    _ => Waypoint::Road(0, index),
                }
            }
            Waypoint::Road(road, index) if index + 1 < track.road(road).sample_count() => {
                Waypoint::Road(road, index + 1)
            }
            Waypoint::Road(road, _) => {
                let loops = track.loops();
                match loops.iter().position(|looped| looped.approach == road) {
                    Some(looped) => Waypoint::Into(looped, SAMPLE_SPACING),
                    None => {
                        let join = loops
                            .iter()
                            .find(|looped| looped.exit == road)
                            .map(|looped| looped.join)
                            .or_else(|| {
                                let forks = track.forks();
                                forks.iter().find(|fork| fork.road == road).map(|f| f.join)
                            });
                        Waypoint::Road(0, join.unwrap_or(0))
                    }
                }
            }
            Waypoint::Into(looped, past) => Waypoint::Into(looped, past + SAMPLE_SPACING),
        }
    }

    /// The point `lateral` metres to the left of the middle of the road here.
    fn point(self, track: &Track, lateral: f32) -> Vec2 {
        match self {
            Waypoint::Road(road, index) => track.road(road).offset_point(index, lateral),
            Waypoint::Into(looped, past) => {
                let looped = &track.loops()[looped];
                looped.mouth + looped.ahead * past + looped.left() * lateral
            }
        }
    }

    /// How sharp the road is here (1/m, see [`Track::smoothed_curvature`]).
    fn curvature(self, track: &Track) -> f32 {
        match self {
            Waypoint::Road(road, index) => {
                track.road(road).smoothed_curvature(index, CURVATURE_WINDOW)
            }
            Waypoint::Into(..) => 0.0,
        }
    }

    /// How the road bends here (1/m, positive to the left, see
    /// [`Track::bend_beside`]).
    fn bend(self, track: &Track) -> f32 {
        match self {
            Waypoint::Road(road, index) => track.road(road).bend_at(index),
            Waypoint::Into(..) => 0.0,
        }
    }

    /// How much harder than usual the road grips across here (see
    /// [`Track::grip_at`]).
    fn grip(self, track: &Track) -> f32 {
        match self {
            Waypoint::Road(road, index) => track.grip_at(road, index),
            Waypoint::Into(..) => 1.0,
        }
    }

    /// Half the width of the asphalt here (m), short of the walls where they
    /// close in on it.
    fn half_width(self, track: &Track) -> f32 {
        match self {
            Waypoint::Road(road, index) => track.road(road).half_width_at(index),
            Waypoint::Into(looped, _) => track.road(track.loops()[looped].approach).half_width(),
        }
    }

    /// The way ahead of a rival riding `state`, `count` points of it.
    fn ahead(track: &Track, state: &BikeState, rival: &Rival, count: usize) -> Vec<Self> {
        let mut way = Vec::with_capacity(count);
        let mut here = Self::start(track, state, rival);
        for _ in 0..count {
            way.push(here);
            here = here.next(track, rival);
        }
        way
    }
}

/// Por dónde va un rival ahora mismo (m a la izquierda de la línea central):
/// su carril o, para adelantar, a un lado.
#[derive(Component, Clone, Copy, Debug)]
pub struct Line(pub f32);

/// Otra moto de la carrera, como la ve un rival.
#[derive(Clone, Copy, Debug)]
pub struct Traffic {
    pub position: Vec2,
    /// How high it is (m): where the track passes over itself, a bike on
    /// the other stretch is not in the way.
    pub elevation: f32,
    pub speed: f32,
}

#[allow(clippy::type_complexity)]
pub fn drive_rivals(
    time: Res<Time>,
    race: Res<Race>,
    tuning: Res<BikeTuning>,
    track: Res<Track>,
    bikes: Query<(Entity, &BikeState)>,
    mut rivals: Query<(
        Entity,
        &Rival,
        &BikeState,
        &mut Line,
        &mut BikeInput,
        &super::CrashState,
    )>,
) {
    let traffic: Vec<(Entity, Traffic)> = bikes
        .iter()
        .map(|(entity, state)| {
            let traffic = Traffic {
                position: state.position,
                elevation: state.elevation,
                speed: state.speed,
            };
            (entity, traffic)
        })
        .collect();
    let tuning = tuning.for_rivals();
    for (entity, rival, state, mut line, mut input, crash) in &mut rivals {
        // Down on the track, the rider lets go of everything.
        if !race.started || crash.is_down() {
            *input = BikeInput::default();
            continue;
        }
        let others: Vec<Traffic> = traffic
            .iter()
            .filter(|(other, _)| *other != entity)
            .map(|(_, traffic)| *traffic)
            .collect();
        let (target, limit) = plan_line(rival, line.0, state, &track, &others);
        let rate = LINE_RATE + LINE_RATE_PER_SPEED * state.speed.abs();
        line.0 = move_toward(line.0, target, rate * time.delta_secs());
        *input = decide(rival, line.0, limit, state, &track, &tuning);
    }
}

/// Hacia qué trazada ir con el tráfico que tiene delante, y a qué velocidad
/// como mucho. Si su carril está libre, vuelve a él; si no, sigue por donde
/// va mientras esté libre; si no, se abre al hueco libre más cercano junto a
/// las motos que le estorban. Si no hay hueco, sigue a la de delante.
/// (Up to a great jump and over it, straight on where it is: in the air
/// nobody steers clear of who flies beside.)
pub fn plan_line(
    rival: &Rival,
    line: f32,
    state: &BikeState,
    track: &Track,
    traffic: &[Traffic],
) -> (f32, f32) {
    let (target, limit) = plan_line_on_the_ground(rival, line, state, track, traffic);
    let on = track.nearest_at(state.position, state.elevation);
    let reach = (state.speed.max(0.0) * STRAIGHTENS_UP / track.step_length()).ceil() as usize;
    // Its lip: high, and the end of the way up.
    let great = (on.index..on.index + reach).any(|index| {
        let [before, lip, past] = [0, 1, 2].map(|k| track.jump_at(index + k));
        lip > GREAT_JUMP && lip - before > 0.1 && past - lip < 0.5 * (lip - before)
    });
    // (And in the air: it comes down on the line it flies on.)
    let great = great || !state.grounded && state.stunt.flight > LONG_FLIGHT;
    if great && on.road == 0 && limit.is_infinite() {
        return (on.lateral, limit);
    }
    (target, limit)
}

/// Which line to take, and how fast at most, on the ground.
fn plan_line_on_the_ground(
    rival: &Rival,
    line: f32,
    state: &BikeState,
    track: &Track,
    traffic: &[Traffic],
) -> (f32, f32) {
    let n = track.sample_count() as i64;
    let here = track.nearest_index_at(state.position, state.elevation) as i64;
    let speed = state.speed.max(0.0);
    // Past a road bike's top speed, more room for the others.
    let faster =
        ((speed - HOVER_ROOM_FROM.0) / (HOVER_ROOM_FROM.1 - HOVER_ROOM_FROM.0)).clamp(0.0, 1.0);
    let clearance = CLEARANCE + HOVER_ROOM.0 * faster;
    let follow_gap = FOLLOW_GAP + HOVER_ROOM.1 * faster;
    let beside = BESIDE + HOVER_ROOM.2 * faster;
    let horizon = TRAFFIC_DISTANCE + speed * TRAFFIC_TIME;
    // Las motos que tiene delante (o al lado) y a las que se acerca: cuánto
    // por delante, por dónde van y a qué velocidad.
    // Where they are across the road it rides, so that one coming off
    // another road where the two meet is seen where it is.
    let way = Waypoint::start(track, state, rival);
    let across = |other: &Traffic| match way {
        Waypoint::Road(road, index) => {
            let line = track.road(road);
            let reach = (horizon / line.step_length()).ceil() as usize + 2;
            // From a little behind, for the bikes beside it.
            let behind = (beside / line.step_length()).ceil() as usize + 1;
            let (from, count) = if line.is_closed() {
                (
                    (index + line.sample_count() - behind) % line.sample_count(),
                    reach + behind,
                )
            } else {
                let from = index.saturating_sub(behind).min(line.segment_count() - 1);
                (from, (reach + behind).min(line.segment_count() - from))
            };
            line.nearest_among(other.position, from, count).lateral
        }
        Waypoint::Into(..) => track.nearest_at(other.position, other.elevation).lateral,
    };
    let gap_to = |other: &Traffic| {
        let index = track.nearest_index_at(other.position, other.elevation) as i64;
        ((index - here + n + n / 2) % n - n / 2) as f32 * SAMPLE_SPACING
    };
    let ahead: Vec<(f32, f32, f32)> = traffic
        .iter()
        .filter_map(|other| {
            let gap = gap_to(other);
            let closing = speed - other.speed;
            (gap > -SAMPLE_SPACING && gap < horizon && (closing > 0.5 || gap < TRAFFIC_DISTANCE))
                .then(|| (gap, across(other), other.speed))
        })
        .collect();
    // Where the bikes beside it are across the road.
    let alongside: Vec<f32> = traffic
        .iter()
        .filter(|other| gap_to(other).abs() <= beside)
        .map(across)
        .collect();
    // Coming off a branch without a loop, it joins the lap on its line
    // there: it gives way to the bikes on the lap about level with it on
    // that line or anywhere it crosses to get to it, dropping in behind them.
    if let Waypoint::Road(road, index) = way
        && track.forks().iter().any(|fork| fork.road == road)
    {
        let zone = MERGE_ZONE * (1.0 + (HOVER_MERGE_ZONE - 1.0) * faster);
        let branch = track.road(road);
        let last = branch.sample_count() - 1;
        let to_join = (last - index.min(last)) as f32 * branch.step_length();
        // How far ahead of it (m, behind if negative) a bike on the lap
        // `gap` ahead now will be when it gets to the lap.
        let joining = to_join / speed.max(1.0);
        let at_join = |gap: f32, other: &Traffic| gap + (other.speed - speed) * joining;
        let quickest = traffic
            .iter()
            .map(|other| other.speed)
            .fold(speed, f32::max);
        let back = MERGE_BEHIND + (quickest - speed) * joining.min(zone / speed.max(1.0));
        let before = (back / track.step_length()).ceil() as usize + 4;
        let before = before.min(track.sample_count() / 2);
        let reach = (horizon / track.step_length()).ceil() as usize + before;
        let on_lap = |other: &Traffic| {
            let from = (here as usize + track.sample_count() - before) % track.sample_count();
            track.nearest_among(other.position, from, reach).lateral
        };
        let mine = on_lap(&Traffic {
            position: state.position,
            elevation: state.elevation,
            speed,
        });
        let room = clearance + MERGE_MARGIN;
        let crossed = mine.min(line) - room..mine.max(line) + room;
        let yielding = traffic
            .iter()
            .filter_map(|other| {
                let index = track.nearest_index_at(other.position, other.elevation) as i64;
                let gap = ((index - here + n + n / 2) % n - n / 2) as f32 * SAMPLE_SPACING;
                // Level with it at any time until then, on the lap (one on
                // this branch with it is traffic like any other).
                let (near, far) = (gap.min(at_join(gap, other)), gap.max(at_join(gap, other)));
                let level = far > -MERGE_BEHIND
                    && near < MERGE_AHEAD
                    && track.nearest_at(other.position, other.elevation).road != road
                    && crossed.contains(&on_lap(other));
                // Slow enough that it is far enough ahead by then, though
                // no more than twice as much slower as by default.
                let clear = other.speed * to_join / (MERGE_AHEAD + to_join - gap).max(1.0);
                level.then(|| {
                    (other.speed - MERGE_YIELD)
                        .min(clear)
                        .max(other.speed - 2.0 * MERGE_YIELD)
                })
            })
            .reduce(f32::min);
        if let (true, Some(yielding)) = (to_join < zone, yielding) {
            return (line, yielding.max(0.0));
        }
    }
    if let Waypoint::Road(0, index) = way {
        let count = (speed * SPLIT_TIME / track.step_length()).ceil() as usize;
        let leaving = track.forks().iter().find(|fork| {
            rival.takes(fork)
                && (fork.fork + track.sample_count() - index) % track.sample_count() <= count
        });
        if let Some(fork) = leaving {
            let mine = across(&Traffic {
                position: state.position,
                elevation: state.elevation,
                speed,
            });
            let yielding = traffic
                .iter()
                .filter(|other| {
                    (-MERGE_BEHIND..MERGE_AHEAD).contains(&gap_to(other))
                        && (across(other) - mine) * fork.side > 0.0
                        && other.speed > SPLIT_SPEED
                })
                .map(|other| other.speed - MERGE_YIELD)
                .reduce(f32::min);
            if let Some(yielding) = yielding {
                return (line, yielding.max(0.0));
            }
        }
    }
    let limit = way.half_width(track) - EDGE_MARGIN;
    let free = |lateral: f32| {
        lateral.abs() <= limit
            && ahead
                .iter()
                .all(|&(_, other, _)| (other - lateral).abs() >= clearance)
    };
    let wanted = if free(rival.lane) {
        rival.lane
    } else if free(line) {
        line
    } else {
        ahead
            .iter()
            .flat_map(|&(_, other, _)| [other + clearance, other - clearance])
            .filter(|&lateral| free(lateral))
            .min_by(|a, b| (a - line).abs().total_cmp(&(b - line).abs()))
            .unwrap_or(line)
    };
    // Only as far across as the bikes beside it leave room for.
    let target = across_to(line, wanted, &alongside, clearance);
    if free(target) {
        return (target, f32::INFINITY);
    }
    // Sin hueco: se pone a la velocidad de la que tiene delante.
    let leader = ahead
        .iter()
        .filter(|&&(gap, other, _)| gap > 0.0 && (other - target).abs() < clearance)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    match leader {
        Some(&(gap, _, leader_speed)) => {
            (target, leader_speed.max(0.0) + (gap - follow_gap).max(0.0))
        }
        None => (target, f32::INFINITY),
    }
}

/// How far a rival on `line` gets towards `wanted` (m to the left of the
/// middle of the road) with bikes beside it at `alongside`: up to the
/// clearance short of the first one on that side, and never back.
fn across_to(line: f32, wanted: f32, alongside: &[f32], clearance: f32) -> f32 {
    let way = wanted - line;
    alongside.iter().fold(wanted, |to, &other| {
        let off = other - line;
        if off * way <= 0.0 || off.abs() >= way.abs() + clearance {
            return to;
        }
        let short = other - clearance * way.signum();
        if way > 0.0 {
            to.min(short.max(line))
        } else {
            to.max(short.min(line))
        }
    })
}

/// Lo que hace un rival en este paso, yendo por `line` (m a la izquierda de
/// la línea central) sin pasar de `limit` (m/s). Es una función pura: se
/// puede probar sin ECS y da siempre lo mismo para la misma situación.
pub fn decide(
    rival: &Rival,
    line: f32,
    limit: f32,
    state: &BikeState,
    track: &Track,
    tuning: &BikeTuning,
) -> BikeInput {
    // Round a loop, flat out, keeping to its line.
    if let Some(ride) = state.ride {
        return BikeInput {
            throttle: 1.0,
            steer: loop_steer(&ride, line, state.speed, track, tuning),
            ..default()
        };
    }
    let speed = state.speed.max(0.0);
    // Past 1, the corners harder (the bike grips more with the steering near
    // its stop) and the brakes later; never faster than the bike goes.
    let daring = (rival.skill - 1.0).max(0.0);
    let grip = tuning.max_lateral_accel * rival.skill;
    let more_grip = (DARING_GRIP * daring).min(MOST_DARING_GRIP);
    let braking = tuning.brake_decel * (PLANNED_BRAKING + DARING_BRAKING * daring);
    let horizon = speed * speed / (2.0 * braking) + EXTRA_HORIZON;
    let ahead = ((LOOK_AHEAD_DISTANCE + speed * LOOK_AHEAD_TIME) / SAMPLE_SPACING).round() as usize;
    let steps = (horizon / SAMPLE_SPACING) as usize;
    let far = ahead.max(steps).max(wheelie_reach(rival, state, tuning));
    let way = Waypoint::ahead(track, state, rival, far + 1);

    // Dirección: persecución pura de un punto de su carril por delante. La
    // curvatura que lleva hasta él, dividida entre la máxima que permite la
    // física a esta velocidad, es la dirección a aplicar.
    let target = way[ahead];
    let line = line.clamp(
        EDGE_MARGIN - target.half_width(track),
        target.half_width(track) - EDGE_MARGIN,
    );
    let to_target = target.point(track, line) - state.position;
    let angle = wrap_angle(heading_of(to_target) - state.heading);
    let wanted_curvature = 2.0 * angle.sin() / to_target.length().max(1.0);
    // In a tube the bike turns with it on its own: steering only does the
    // rest. (Else it would cut in, and never get to its line.)
    let wanted_curvature = match way[0] {
        Waypoint::Road(0, index) => wanted_curvature - super::led_round(track, index, speed),
        _ => wanted_curvature,
    };
    // Where the road grips harder (the toy cars' banked track), the same
    // steering turns it more, as the physics has it.
    let held = way[0].grip(track);
    let max_curvature = (1.0 / tuning.min_turn_radius)
        .min(tuning.max_lateral_accel * held / speed.max(0.1).powi(2));
    // In the S of a split, late from one side to the other, all the turn it
    // can get: near the stop that is more than it asks for.
    let asked = wanted_curvature / max_curvature;
    let steer = if way[0].at_a_split(track) {
        asked.clamp(-1.0, 1.0)
    } else {
        tuning.steer_for(asked, speed)
    };
    let drifts = drifts(rival, limit, state, &way, held, track, tuning);
    // Drifting, the slide turns the bike, and part of the turn is the road's
    // own: the steering does the rest, as the physics has it.
    let bend = way[0].bend(track);
    let steer = if tuning.hover && steer * state.drift > 0.0 && bend * state.drift > 0.0 {
        let tighter = max_curvature * (1.0 + super::DRIFT_TURN * state.sliding());
        let led = super::DRIFT_FOLLOWS * state.sliding();
        let round = bend.clamp(-tighter, tighter);
        ((wanted_curvature - led * round) / ((1.0 - led) * tighter)).clamp(-1.0, 1.0)
    } else {
        steer
    };
    // With its front wheel in the air a bike hardly turns: it is steered
    // that much more.
    let steer = if !tuning.hover && state.chassis.wheelie > WHEELIE_LIFTED {
        (steer / state.chassis.steering_grip()).clamp(-1.0, 1.0)
    } else {
        steer
    };

    // Velocidad: la más baja que exijan las curvas de delante, contando con
    // que le dé tiempo a frenar hasta ellas.
    let cruise = tuning.max_speed * rival.skill.min(1.0);
    let mut road_speed = limit;
    for (step, waypoint) in way.iter().enumerate().take(steps) {
        let curvature = waypoint.curvature(track);
        if curvature < 1e-4 {
            continue;
        }
        // Where the road grips harder, faster, but with room: their
        // steering turns in late into a tight bend taken flat out, and side
        // by side in one with all it grips they swing into each other.
        let held = 1.0 + (waypoint.grip(track).min(PLANNED_GRIP) - 1.0) * GRIP_SHARE;
        let dared = if waypoint.at_a_split(track) {
            SPLIT_DARING * more_grip
        } else {
            more_grip
        };
        let corner_speed = (grip * (1.0 + dared) * held / curvature).sqrt();
        let distance = step as f32 * SAMPLE_SPACING;
        road_speed = road_speed.min((corner_speed.powi(2) + 2.0 * braking * distance).sqrt());
    }

    let target_speed = road_speed.min(cruise);
    let wheelies = road_speed > cruise
        && limit.is_infinite()
        && wheelies(rival, line, steer, state, &way, track, tuning);
    // What drives a hover bike on past the speed it keeps to (the nitro, a
    // drift let go) is not braked away, only when the road asks for it.
    let driven = tuning.hover;
    let gas_to = if driven && state.boost > 0.0 || wheelies {
        road_speed
    } else {
        target_speed
    };
    // (Nor what it gained in a wheelie.)
    let gained = !tuning.hover && state.pulled > -WHEELIE_FADES;
    let brake_to = if driven || gained {
        road_speed
    } else {
        target_speed
    };

    // One that is not that good gives back sooner what it was driven on by.
    let eases = if driven && state.boost <= 0.0 && speed > cruise + 1.0 {
        RIVAL_EASES * (1.0 - skilled(rival))
    } else {
        0.0
    };
    // No nitro where its way forks: they are close to each other there.
    let forks = way
        .iter()
        .any(|&point| !matches!(point, Waypoint::Road(0, _)));

    // In the air off a big jump, a motocross bike's rider shows off.
    // (Not with somebody close ahead to mind.)
    let shown = shows_off(rival, state, tuning).filter(|_| limit.is_infinite());
    if let Some(shown) = shown {
        return BikeInput {
            throttle: 1.0,
            steer: shown.steer.unwrap_or(steer),
            plain_grip: true,
            ..shown.input
        };
    }

    BikeInput {
        throttle: ((gas_to - speed) / 2.0).clamp(0.0, 1.0),
        brake: ((speed - brake_to - 1.0) / 3.0).clamp(eases, 1.0),
        steer,
        steer_direct: 0.0,
        // The nitro they get (drifting, and on the stretches that fill it)
        // they burn on a straight, flat out, with plenty of road ahead.
        wheelie: if drifts || wheelies { 1.0 } else { 0.0 },
        nitro: if state.nitro > RIVAL_NITRO.0.lerp(RIVAL_NITRO.1, dares(rival))
            && !(driven && forks)
            && (!driven || speed < cruise * (1.0 + super::BOOST_TOP_SPEED * skilled(rival)) - 0.5)
            && steer.abs() < RIVAL_NITRO_STEER
            && target_speed >= tuning.max_speed * rival.skill.min(1.0) - 0.5
        {
            1.0
        } else {
            0.0
        },
        trick: 0.0,
        pivot_slowing: 0.0,
        lean: None,
        // Its steering does not reckon with the front's extra grip braking.
        plain_grip: true,
        look: super::curves::LeanLook::Real,
        hands: super::Hands::default(),
    }
}

/// A hover bike's rival drifts the bends that ask for this much of the grip
/// it has or more (the first, and the second for the most daring), for as long still to come as this (s), for one of the
/// first of these skills to one of the second: the better it is, the shorter
/// the bends it drifts. It lets go when the bend asks for less than the last
/// of these, this long before it gets there (s).
const RIVAL_DRIFT_ASKS: (f32, f32) = (0.5, 0.4);
const RIVAL_DRIFT_SKILLS: (f32, f32) = (0.9, 1.02);
const RIVAL_DRIFT_TIMES: (f32, f32) = (2.4, 1.0);
const RIVAL_DRIFT_ENDS: f32 = 0.35;
const RIVAL_DRIFT_EASES: f32 = 0.15;
/// And how much of the brakes one of the first of those skills uses to get
/// back to its own pace.
const RIVAL_EASES: f32 = 0.2;

/// The wheelies of a rival on wheels, on the straights: how long it holds one
/// (s), for a skill of the first of these and of the second (the harder the
/// race, the longer), from what speed (m/s), and with how much of the grip
/// asked for, by the road and by its own steering, at most.
const WHEELIE_SKILLS: (f32, f32) = (0.8, 1.07);
const WHEELIE_TIMES: (f32, f32) = (1.1, 2.4);
const WHEELIE_FROM: f32 = 30.0;
const WHEELIE_ASKS: f32 = 0.14;
/// How far off its line it may be to pull one, and to go on with it (m).
const WHEELIE_OFF: (f32, f32) = (0.8, 1.5);
/// How high its wheel is in one (rad, more than setting off lifts it), how
/// long before a bend it has to be down (s), and how long what it gained in
/// it lasts.
const WHEELIE_LIFTED: f32 = 0.13;
const WHEELIE_ENDS: f32 = 0.8;
const WHEELIE_FADES: f32 = 3.0;
/// How long it rides on both wheels between one and the next (s), and up to
/// how much longer, each rival its own.
const WHEELIE_RESTS: (f32, f32) = (4.0, 6.0);

/// How high a jump is that rivals take side by side without changing lines
/// (m), and how long before it they straighten up (s).
const GREAT_JUMP: f32 = 2.2;
const STRAIGHTENS_UP: f32 = 1.4;
/// How long a flight is that it does not change lines in (s).
const LONG_FLIGHT: f32 = 1.0;

/// A rival's tricks (see [`super::stunts`]): how long a flight they do one
/// in (s), and turn over in; what share of those flights; how long into it
/// they begin, and how long before its end they are done with it (s).
const TRICK_FLIGHT: f32 = 1.25;
const SPIN_FLIGHT: f32 = 1.7;
const TRICK_CHANCE: f32 = 0.6;
const TRICK_BEGINS: f32 = 0.12;
const TRICK_ENDS: f32 = 0.55;

/// What a rival in a trick does with its controls.
struct ShowsOff {
    input: BikeInput,
    /// Where it steers, if it is part of it.
    steer: Option<f32>,
}

/// What a rival in the air does to show off, if it does: which trick, or
/// which turn, is by its flight and its own ways, the same all along it.
fn shows_off(rival: &Rival, state: &BikeState, tuning: &BikeTuning) -> Option<ShowsOff> {
    use super::stunts::Spin;
    let stunt = &state.stunt;
    if !tuning.motocross || state.grounded || stunt.flight < TRICK_FLIGHT {
        return None;
    }
    let dice = |salt: f32| {
        let mixed = (stunt.flight * 91.7 + rival.lane * 3.1 + rival.skill * 57.0 + salt).sin();
        (mixed * 43_758.547).rem_euclid(1.0)
    };
    if dice(0.0) > TRICK_CHANCE {
        return None;
    }
    let (begun, left) = (state.air > TRICK_BEGINS, stunt.flight - state.air);
    // As it begins, what says which one.
    let choosing = state.air < TRICK_BEGINS + 0.05;
    let side = if dice(1.0) < 0.5 { -0.6 } else { 0.6 };
    let kind = dice(2.0);
    let mut input = BikeInput::default();
    let mut steer = None;
    if stunt.flight > SPIN_FLIGHT && kind < 0.45 {
        // Over, or round: once, let go on the way.
        let spin = match kind {
            _ if kind < 0.27 => Spin::Back,
            _ if kind < 0.35 => Spin::Front,
            _ => Spin::Round,
        };
        let going = begun && stunt.turned < 0.6 * std::f32::consts::TAU;
        input.nitro = if going { 1.0 } else { 0.0 };
        match spin {
            Spin::Front if choosing => input.brake = 1.0,
            Spin::Round if choosing => steer = Some(side),
            _ => {}
        }
    } else {
        let held = begun && left > TRICK_ENDS;
        input.trick = if held { 1.0 } else { 0.0 };
        if choosing && kind > 0.8 {
            input.brake = 1.0;
        } else if choosing && kind > 0.62 {
            steer = Some(side);
        }
    }
    Some(ShowsOff { input, steer })
}

/// How long a rival holds a wheelie (s).
fn wheelie_time(rival: &Rival) -> f32 {
    let (from, to) = WHEELIE_SKILLS;
    let share = ((rival.skill - from) / (to - from)).clamp(0.0, 1.0);
    WHEELIE_TIMES.0.lerp(WHEELIE_TIMES.1, share)
}

/// How long a rival rides on both wheels from one wheelie to the next (s).
fn wheelie_rest(rival: &Rival) -> f32 {
    WHEELIE_RESTS.0 + WHEELIE_RESTS.1 * (rival.lane * 0.37 + rival.skill * 23.0).rem_euclid(1.0)
}

/// How far ahead a rival riding `state` has to look to pull a wheelie, or to
/// go on with it (points of its way): nought if it is not about to.
fn wheelie_reach(rival: &Rival, state: &BikeState, tuning: &BikeTuning) -> usize {
    let resting = state.pulled <= 0.0 && -state.pulled < wheelie_rest(rival);
    if tuning.hover || resting || state.speed < WHEELIE_FROM {
        return 0;
    }
    let left = (wheelie_time(rival) - state.pulled.max(0.0)).max(0.0) + WHEELIE_ENDS;
    (state.speed * left / SAMPLE_SPACING).ceil() as usize
}

/// Whether a rival on wheels riding `state` pulls a wheelie, or goes on with
/// the one it is in: with the road clear, straight and with no jump for as
/// long as it lasts and until its wheel is down. Not with a bike in its way,
/// which [`decide`] sees to.
fn wheelies(
    rival: &Rival,
    line: f32,
    steer: f32,
    state: &BikeState,
    way: &[Waypoint],
    track: &Track,
    tuning: &BikeTuning,
) -> bool {
    let reach = wheelie_reach(rival, state, tuning);
    if reach == 0 || state.pulled >= wheelie_time(rival) {
        return false;
    }
    // On its line, not going over to it: the wheel up, it barely steers.
    let off = (track.nearest_at(state.position, state.elevation).lateral - line).abs();
    let (from, to) = WHEELIE_OFF;
    if off > if state.pulled > 0.0 { to } else { from }
        || (state.pulled <= 0.0
            && (!state.grounded
                || steer.abs() > WHEELIE_ASKS
                // Nor passing somebody, or going back to its lane after it.
                || (line - rival.lane).abs() > from))
    {
        return false;
    }
    way.iter().take(reach + 1).all(|&point| {
        let clear = match point {
            Waypoint::Road(0, index) => track.jump_at(index) <= 0.0,
            Waypoint::Road(..) => true,
            Waypoint::Into(..) => false,
        };
        clear
            && point.curvature(track) * state.speed.powi(2)
                < WHEELIE_ASKS * tuning.max_lateral_accel
    })
}

/// How far a rival's skill is from the first of [`RIVAL_DRIFT_SKILLS`] to the
/// second (0 to 1).
fn skilled(rival: &Rival) -> f32 {
    let (from, to) = RIVAL_DRIFT_SKILLS;
    ((rival.skill - from) / (to - from)).clamp(0.0, 1.0)
}

/// How daring a rival is (0 to 1): past all its skill, as only very hard's
/// best are.
fn dares(rival: &Rival) -> f32 {
    ((rival.skill - 1.0) / 0.07).clamp(0.0, 1.0)
}

/// Whether a rival riding `state` holds a drift: into a bend worth it, with
/// nobody in its way, and until it ends.
fn drifts(
    rival: &Rival,
    limit: f32,
    state: &BikeState,
    way: &[Waypoint],
    held: f32,
    track: &Track,
    tuning: &BikeTuning,
) -> bool {
    if !tuning.hover {
        return false;
    }
    // How much of its grip the bend `time` seconds on asks for, to which side.
    let asks = |time: f32| {
        let step = (state.speed.max(0.0) * time / SAMPLE_SPACING) as usize;
        way[step.min(way.len() - 1)].bend(track) * state.speed.powi(2)
            / (tuning.max_lateral_accel * held)
    };
    if state.charge > 0.0 || state.sliding() > 0.02 {
        // (Off a jump in the middle of one, it is not let go in the air.)
        let ahead = asks(RIVAL_DRIFT_EASES) * state.drift.signum();
        return !state.grounded || ahead > RIVAL_DRIFT_ENDS;
    }
    if limit.is_finite() || !state.grounded {
        return false;
    }
    let time = RIVAL_DRIFT_TIMES
        .0
        .lerp(RIVAL_DRIFT_TIMES.1, skilled(rival));
    let least = RIVAL_DRIFT_ASKS.0.lerp(RIVAL_DRIFT_ASKS.1, dares(rival));
    let side = asks(0.0).signum();
    (0..=8).all(|k| asks(time * k as f32 / 8.0) * side > least)
}

/// How much nitro a rival waits to have before it burns it (the first, and the
/// second for the most daring), and how little
/// it may be steering then (a straight).
const RIVAL_NITRO: (f32, f32) = (0.3, 0.15);
const RIVAL_NITRO_STEER: f32 = 0.1;

/// How a rival riding round a loop as `ride` says at `speed` steers to get
/// to its `line` (m to the left of the middle of the running surface, as on
/// the road in): it points towards it, gently, and straight on again as it
/// gets there.
fn loop_steer(ride: &Ride, line: f32, speed: f32, track: &Track, tuning: &BikeTuning) -> f32 {
    let half = Waypoint::Into(ride.index, 0.0).half_width(track) - EDGE_MARGIN;
    let speed = speed.max(1.0);
    let wanted = ((line.clamp(-half, half) - ride.lateral) / (speed * LOOP_LINE_TIME))
        .clamp(-LOOP_MAX_YAW, LOOP_MAX_YAW);
    ((wanted - ride.yaw) / (LOOP_TURN_TIME * tuning.max_yaw_rate(speed))).clamp(-1.0, 1.0)
}

#[cfg(any(test, feature = "testing"))]
pub mod tests {
    use super::*;
    use crate::bike::crash::{
        CrashState, fall, fall_against_wall, rejoin_pose, slide, wall_knocks_down,
    };
    use crate::bike::{BikeState, Body, Knock, Machines, advance, advance_hitting_walls};
    use crate::settings::Difficulty;

    pub fn rival_laps_the_track_without_leaving_it_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        for circuit in circuits.iter() {
            let track = Track::new(&circuit.layout);
            let tuning = BikeTuning::on(circuit);
            let rival = Rival {
                skill: 0.95,
                lane: 2.0,
                loops: false,
            };
            let mut state = BikeState::parked_on(&track, track.grid_pose(0, rival.lane));
            let dt = 1.0 / 120.0;
            let n = track.sample_count() as i64;
            let mut progress = 0;
            let mut last_index = track.nearest_index_at(state.position, state.elevation) as i64;
            for _ in 0..(90.0 / dt) as usize {
                let input = decide(&rival, rival.lane, f32::INFINITY, &state, &track, &tuning);
                state = advance(&state, &input, &track, &tuning, dt);
                assert!(
                    track.nearest_at(state.position, state.elevation).distance < 8.5,
                    "se ha salido de {} en {:?}",
                    circuit.name,
                    state.position
                );
                // Avance con signo, teniendo en cuenta que el índice da la vuelta.
                let index = track.nearest_index_at(state.position, state.elevation) as i64;
                progress += (index - last_index + n + n / 2) % n - n / 2;
                last_index = index;
            }
            assert!(
                progress > n,
                "debería dar al menos una vuelta a {} en 90 s",
                circuit.name
            );
        }
    }

    #[test]
    fn rival_laps_the_track_without_leaving_it() {
        rival_laps_the_track_without_leaving_it_on(&crate::testing::DEMO);
    }

    /// The bikes of a race of the usual length on `circuit`.
    fn raced(circuit: &crate::circuits::Circuit, difficulty: Difficulty) -> BikeTuning {
        let laps = Some(crate::race::DEFAULT_LAPS);
        BikeTuning {
            rival_pace: circuit.rivals * difficulty.rival_pace(laps, circuit.machines()),
            ..BikeTuning::on(circuit)
        }
    }

    /// Rides a rival of `skill` round `circuit` from the grid for `laps`
    /// laps: the seconds it takes over each stretch between checkpoints
    /// (see [`crate::race::checkpoints`]), the first from the start.
    fn checkpoint_times(
        circuit: &crate::circuits::Circuit,
        tuning: &BikeTuning,
        skill: f32,
        laps: usize,
    ) -> Vec<f32> {
        let track = Track::new(&circuit.layout);
        let lap = track.lap_length();
        let points = crate::race::checkpoints(&circuit.checkpoints(), lap);
        let rival = Rival {
            skill,
            lane: 0.0,
            loops: false,
        };
        let mut state = BikeState::parked_on(&track, track.grid_pose(0, rival.lane));
        let mut progress = crate::race::Progress::default();
        let dt = 1.0 / 120.0;
        // From a standing start on the grid, as against the clock.
        let (mut clock, mut since) = (0.0, 0.0);
        let mut times = Vec::new();
        while times.len() < laps * points.len() && clock < 600.0 {
            let input = decide(&rival, rival.lane, f32::INFINITY, &state, &track, tuning);
            state = advance(&state, &input, &track, tuning, dt);
            clock += dt;
            let nearest = track.nearest_at(state.position, state.elevation);
            if progress
                .pass(track.along(&nearest), lap, &points)
                .checkpoint
            {
                times.push(clock - since);
                since = clock;
            }
        }
        times
    }

    pub fn against_the_clock_a_good_ride_earns_a_little_time_at_each_checkpoint_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        use crate::race::{CheckpointTimes, checkpoints, stretch_after};
        for circuit in circuits.iter() {
            let lap = Track::new(&circuit.layout).lap_length();
            let points = checkpoints(&circuit.checkpoints(), lap);
            let tuning = BikeTuning::on(circuit);
            let times = checkpoint_times(circuit, &tuning, 0.9, 1);
            assert_eq!(times.len(), points.len(), "{}", circuit.name);
            // On very hard, a ride as good as its rivals'. (With its drifts
            // or its wheelies, which earn half a second more here and there.)
            let skill = Difficulty::VeryHard.rival_skill(0.9, circuit.machines());
            let very_hard = checkpoint_times(circuit, &tuning, skill, 1);
            for (difficulty, earns) in [
                (Difficulty::Medium, 1.0..5.6),
                (Difficulty::Hard, 0.2..4.0),
                (Difficulty::Easy, 2.5..9.5),
                // (About as much as it takes, the hardest.)
                (Difficulty::VeryHard, -0.1..5.0),
            ] {
                let times = if difficulty == Difficulty::VeryHard {
                    &very_hard
                } else {
                    &times
                };
                let given = CheckpointTimes::on(difficulty).at(circuit.pace);
                let mut left = given.starting(&points);
                for (index, time) in times.iter().enumerate() {
                    let name = circuit.name;
                    // A rival's ride (a good one) never runs short of time,
                    // even on hard...
                    left -= time;
                    assert!(
                        left > 0.5,
                        "{name}, {difficulty:?}: {left} s left at checkpoint {index}"
                    );
                    // ...but it earns only a few seconds at each checkpoint:
                    // what the stretch to the next one takes it, and a
                    // little more.
                    let bonus = given.bonus(stretch_after(&points, index));
                    left += bonus;
                    if let Some(next) = times.get(index + 1) {
                        let earned = bonus - next;
                        assert!(
                            earns.contains(&earned),
                            "{name}, {difficulty:?}: {earned} s earned at checkpoint {index}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn against_the_clock_a_good_ride_earns_a_little_time_at_each_checkpoint() {
        against_the_clock_a_good_ride_earns_a_little_time_at_each_checkpoint_on(
            &crate::testing::DEMO,
        );
    }

    pub fn rivals_that_take_the_branches_ride_round_the_loops_and_back_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        for circuit in circuits.iter() {
            let track = Track::new(&circuit.layout);
            if track.loops().is_empty() {
                continue;
            }
            let tuning = BikeTuning::on(circuit);
            let rival = Rival {
                skill: 0.9,
                lane: -1.0,
                loops: true,
            };
            let mut state = BikeState::parked_on(&track, track.grid_pose(0, rival.lane));
            let dt = 1.0 / 120.0;
            let n = track.sample_count() as i64;
            let (mut progress, mut last) = (
                0,
                track.nearest_index_at(state.position, state.elevation) as i64,
            );
            let (mut rounds, mut riding) = (0, false);
            for _ in 0..(90.0 / dt) as usize {
                let input = decide(&rival, rival.lane, f32::INFINITY, &state, &track, &tuning);
                state = advance(&state, &input, &track, &tuning, dt);
                if riding && state.ride.is_none() {
                    // Out of the way out, on the road back.
                    let looped = &track.loops()[0];
                    assert!(
                        state.position.distance(looped.way_out()) < 2.0,
                        "{}: came off the loop at {:?}",
                        circuit.name,
                        state.position
                    );
                    rounds += 1;
                }
                riding = state.ride.is_some();
                if !riding {
                    let nearest = track.nearest_at(state.position, state.elevation);
                    assert!(
                        nearest.distance < track.edge_beside(&nearest) - 0.5,
                        "{}: off the road at {:?}",
                        circuit.name,
                        state.position
                    );
                }
                let index = track.nearest_index_at(state.position, state.elevation) as i64;
                progress += (index - last + n + n / 2) % n - n / 2;
                last = index;
            }
            assert!(rounds >= 1, "{}: never went round the loop", circuit.name);
            assert!(progress > n, "{}: {progress} of {n}", circuit.name);
        }
    }

    #[test]
    fn rivals_that_take_the_branches_ride_round_the_loops_and_back() {
        rivals_that_take_the_branches_ride_round_the_loops_and_back_on(&crate::testing::DEMO);
    }

    pub fn rivals_ride_the_forks_on_their_side_and_back_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        for circuit in circuits.iter() {
            let track = Track::new(&circuit.layout);
            let tuning = BikeTuning::on(circuit);
            let dt = 1.0 / 120.0;
            let name = circuit.name;
            for fork in track.forks() {
                for lane in [3.0 * fork.side, 0.0] {
                    let rival = Rival {
                        skill: 0.9,
                        lane,
                        loops: false,
                    };
                    // From a little before the fork, at speed.
                    let start = (fork.fork + track.sample_count() - 40) % track.sample_count();
                    let mut state = BikeState {
                        speed: 40.0,
                        ..BikeState::parked_on(&track, track.pose_at(start))
                    };
                    let mut rode = false;
                    // Until it is back on the lap a little way past the
                    // join (before the next split, where the splits come one
                    // after another).
                    let past = fork.join as f32 * track.step_length() + 50.0;
                    let mut back = false;
                    for _ in 0..(20.0 / dt) as usize {
                        let input = decide(&rival, lane, f32::INFINITY, &state, &track, &tuning);
                        state = advance(&state, &input, &track, &tuning, dt);
                        let nearest = track.nearest_at(state.position, state.elevation);
                        assert!(
                            nearest.distance < track.edge_beside(&nearest) - 0.5,
                            "{name}: off the road at {:?}",
                            state.position
                        );
                        // Well away from the lap: past where their walls part.
                        let lap = track.centerline()[track.nearest_index(state.position)];
                        let parted = state.position.distance(lap) > 2.0 * track.wall() + 2.0;
                        rode |= nearest.road == fork.road && parted;
                        let along = track.along(&nearest);
                        if (past..past + 100.0).contains(&along) {
                            assert_eq!(nearest.road, 0, "{name}: not back on the lap");
                            back = true;
                            break;
                        }
                    }
                    assert_eq!(rode, rival.takes(fork), "{name}: lane {lane}");
                    assert!(back, "{name}: never got past the join, lane {lane}");
                }
            }
        }
    }

    #[test]
    fn rivals_ride_the_forks_on_their_side_and_back() {
        rivals_ride_the_forks_on_their_side_and_back_on(&crate::testing::DEMO);
    }

    pub fn no_way_through_a_split_is_clearly_the_quickest_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        // Where the road splits three ways, a rival on each way (the one to
        // the left, the lap, the one to the right) takes about as long from
        // before the split to after it.
        for circuit in circuits.iter() {
            let track = Track::new(&circuit.layout);
            let forks = track.forks();
            let step = track.step_length();
            let tuning = BikeTuning::on(circuit);
            let dt = 1.0 / 120.0;
            for left in forks.iter().filter(|fork| fork.side > 0.0) {
                let Some(right) = forks
                    .iter()
                    .find(|fork| fork.side < 0.0 && fork.fork.abs_diff(left.fork) < 20)
                else {
                    continue;
                };
                let from = left.fork.min(right.fork) as f32 * step - 60.0;
                let to = left.join.max(right.join) as f32 * step + 50.0;
                let times: Vec<f32> = [3.0, 0.0, -3.0]
                    .into_iter()
                    .map(|lane| {
                        let rival = Rival {
                            skill: 1.0,
                            lane,
                            loops: false,
                        };
                        let start = track.index_at(from - 150.0);
                        let mut state = BikeState::parked_on(&track, track.pose_at(start));
                        let (mut time, mut started) = (0.0, None);
                        for _ in 0..(40.0 / dt) as usize {
                            let input =
                                decide(&rival, lane, f32::INFINITY, &state, &track, &tuning);
                            state = advance(&state, &input, &track, &tuning, dt);
                            time += dt;
                            let nearest = track.nearest_at(state.position, state.elevation);
                            let along = track.along(&nearest);
                            if started.is_none() && (from..from + 50.0).contains(&along) {
                                started = Some(time);
                            }
                            if let Some(start) = started
                                && (to..to + 50.0).contains(&along)
                            {
                                return time - start;
                            }
                        }
                        panic!("{}: lane {lane} never got through", circuit.name)
                    })
                    .collect();
                let quickest = times.iter().copied().fold(f32::MAX, f32::min);
                let slowest = times.iter().copied().fold(0.0, f32::max);
                assert!(
                    slowest < 1.05 * quickest,
                    "{}: {times:?} s through the split at {from} m",
                    circuit.name
                );
            }
        }
    }

    #[test]
    fn no_way_through_a_split_is_clearly_the_quickest() {
        no_way_through_a_split_is_clearly_the_quickest_on(&crate::testing::DEMO);
    }

    pub fn round_a_loop_is_about_as_quick_as_the_lap_beside_it_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        // A rival round the loop and one on the lap beside it take about as
        // long from before the fork to after the join: the way round the
        // loop goes straight to it, the lap swings away, and each has a
        // booster, if they have any.
        for circuit in circuits.iter() {
            let track = Track::new(&circuit.layout);
            let Some(&looped) = track.loops().first() else {
                continue;
            };
            let step = track.step_length();
            let tuning = BikeTuning::on(circuit);
            let dt = 1.0 / 120.0;
            let from = looped.fork as f32 * step - 60.0;
            let to = looped.join as f32 * step + 50.0;
            let times: Vec<f32> = [true, false]
                .into_iter()
                .map(|loops| {
                    let rival = Rival {
                        skill: 1.0,
                        lane: 0.0,
                        loops,
                    };
                    let start = track.index_at(from - 150.0);
                    let mut state = BikeState::parked_on(&track, track.pose_at(start));
                    let (mut time, mut started) = (0.0, None);
                    for _ in 0..(60.0 / dt) as usize {
                        let input = decide(&rival, 0.0, f32::INFINITY, &state, &track, &tuning);
                        state = advance(&state, &input, &track, &tuning, dt);
                        time += dt;
                        if state.ride.is_some() {
                            continue;
                        }
                        let nearest = track.nearest_at(state.position, state.elevation);
                        let along = track.along(&nearest);
                        if started.is_none() && (from..from + 50.0).contains(&along) {
                            started = Some(time);
                        }
                        if let Some(start) = started
                            && nearest.road == 0
                            && (to..to + 50.0).contains(&along)
                        {
                            return time - start;
                        }
                    }
                    panic!("{}: never got through (loops {loops})", circuit.name)
                })
                .collect();
            assert!(
                times[0] < 1.05 * times[1] && times[1] < 1.05 * times[0],
                "{}: round the loop {} s, the lap {} s",
                circuit.name,
                times[0],
                times[1]
            );
        }
    }

    #[test]
    fn round_a_loop_is_about_as_quick_as_the_lap_beside_it() {
        round_a_loop_is_about_as_quick_as_the_lap_beside_it_on(&crate::testing::DEMO);
    }

    pub fn out_of_a_loop_the_road_back_keeps_the_wheels_on_the_ground_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        for circuit in circuits.iter() {
            let track = Track::new(&circuit.layout);
            let Some(&looped) = track.loops().first() else {
                continue;
            };
            let tuning = BikeTuning::on(circuit);
            let rival = Rival {
                skill: 1.0,
                lane: 0.0,
                loops: true,
            };
            let dt = 1.0 / 120.0;
            for speed in [30.0, 50.0, 70.0] {
                // About to come out of the way out, flat out, with the
                // suspension pressed down by the loop.
                let mut state = BikeState {
                    speed,
                    ride: Some(crate::bike::Ride {
                        index: 0,
                        angle: std::f32::consts::TAU - 0.05,
                        lateral: 0.0,
                        yaw: 0.0,
                    }),
                    ..BikeState::parked_at((looped.way_out(), looped.heading))
                };
                state.chassis.heave = -0.12;
                let name = circuit.name;
                // Until a little way along the lap past the join.
                let beyond = looped.join as f32 * track.step_length() + 30.0;
                let mut out = 0.0;
                for _ in 0..(10.0 / dt) as usize {
                    let input = decide(&rival, rival.lane, f32::INFINITY, &state, &track, &tuning);
                    state = advance(&state, &input, &track, &tuning, dt);
                    if state.ride.is_some() {
                        continue;
                    }
                    out += dt;
                    let nearest = track.nearest_at(state.position, state.elevation);
                    if nearest.road == 0 && track.along(&nearest) > beyond {
                        break;
                    }
                    // No jumps and no dips that bottom out the suspension,
                    // once it has come back up from the loop.
                    assert!(state.grounded, "{name}: flies at {speed} m/s, {out} s out");
                    if out > 0.5 {
                        assert!(
                            state.chassis.heave > -0.08,
                            "{name}: bottoms out at {speed} m/s, {out} s out"
                        );
                    }
                }
                let nearest = track.nearest_at(state.position, state.elevation);
                assert_eq!(nearest.road, 0, "{name}: not back on the lap");
            }
        }
    }

    #[test]
    fn out_of_a_loop_the_road_back_keeps_the_wheels_on_the_ground() {
        out_of_a_loop_the_road_back_keeps_the_wheels_on_the_ground_on(&crate::testing::DEMO);
    }

    pub fn round_a_loop_a_rival_gets_to_its_line_clear_of_the_walls_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        for circuit in circuits.iter() {
            let track = Track::new(&circuit.layout);
            let Some(&looped) = track.loops().first() else {
                continue;
            };
            let tuning = BikeTuning::on(circuit);
            let rival = Rival {
                skill: 1.0,
                lane: -2.0,
                loops: true,
            };
            let dt = 1.0 / 120.0;
            // Just in at the mouth, on the other side of the running surface
            // and turned away from its line.
            let mut state = BikeState {
                speed: 35.0,
                ride: Some(crate::bike::Ride {
                    index: 0,
                    angle: 0.0,
                    lateral: 3.0,
                    yaw: 0.1,
                }),
                ..BikeState::parked_at((looped.mouth, looped.heading))
            };
            let name = circuit.name;
            let mut out = false;
            for _ in 0..(10.0 / dt) as usize {
                let input = decide(&rival, rival.lane, f32::INFINITY, &state, &track, &tuning);
                let before = state;
                state = advance(&state, &input, &track, &tuning, dt);
                let Some(ride) = state.ride else {
                    // Out of the way out, on its line and straight on.
                    let lateral = (state.position - looped.way_out()).dot(looped.left());
                    assert!((lateral - rival.lane).abs() < 0.3, "{name}: {lateral} m");
                    let yaw = before.ride.unwrap().yaw;
                    assert!(yaw.abs() < 0.02, "{name}: turned {yaw} rad");
                    out = true;
                    break;
                };
                assert!(
                    ride.lateral.abs() < 4.5,
                    "{name}: near the wall at {ride:?}"
                );
            }
            assert!(out, "{name}: never came out of the loop");
        }
    }

    #[test]
    fn round_a_loop_a_rival_gets_to_its_line_clear_of_the_walls() {
        round_a_loop_a_rival_gets_to_its_line_clear_of_the_walls_on(&crate::testing::DEMO);
    }

    #[test]
    fn rival_goes_round_a_stopped_bike_in_its_lane() {
        let track = Track::default();
        let tuning = BikeTuning::default();
        let rival = Rival {
            skill: 0.95,
            lane: 0.0,
            loops: false,
        };
        let dt = 1.0 / 120.0;
        let mut state = BikeState::parked_on(&track, track.grid_pose(5, rival.lane));
        // Una moto parada en su carril, 50 m por delante.
        let mut stopped = BikeState::parked_on(&track, track.grid_pose(0, rival.lane));
        let mut line = Line(rival.lane);
        let (mut knock, mut stopped_knock) = (Knock::default(), Knock::default());
        let n = track.sample_count() as i64;
        let gap = |a: &BikeState, b: &BikeState| {
            let (a, b) = (
                track.nearest_index(a.position) as i64,
                track.nearest_index(b.position) as i64,
            );
            (b - a + n + n / 2) % n - n / 2
        };
        let mut closest = f32::MAX;
        for _ in 0..(8.0 / dt) as usize {
            let traffic = [Traffic {
                position: stopped.position,
                elevation: stopped.elevation,
                speed: stopped.speed,
            }];
            let (target, limit) = plan_line(&rival, line.0, &state, &track, &traffic);
            let rate = LINE_RATE + LINE_RATE_PER_SPEED * state.speed;
            line.0 = move_toward(line.0, target, rate * dt);
            let input = decide(&rival, line.0, limit, &state, &track, &tuning);
            state = advance(&state, &input, &track, &tuning, dt);
            crate::bike::carry(&mut state, &mut knock, &track, dt);
            let contact = crate::bike::collide(
                Body {
                    state: &mut state,
                    knock: &mut knock,
                    down: false,
                    tolerance: 1.0,
                },
                Body {
                    state: &mut stopped,
                    knock: &mut stopped_knock,
                    down: false,
                    tolerance: 1.0,
                },
            );
            assert!(contact.is_none(), "no la toca: {contact:?}");
            closest = closest.min(state.position.distance(stopped.position));
        }
        assert!(gap(&state, &stopped) < -10, "la ha adelantado");
        assert!(closest > 1.5, "sin tocarla: {closest} m");
        assert!(state.speed > 30.0, "y sigue lanzado: {}", state.speed);
    }

    /// One rider of the pack in [`pack_race`] and
    /// [`the_grid_gets_away_without_a_touch`].
    struct Racer {
        rival: Rival,
        line: Line,
        state: BikeState,
        knock: Knock,
        crash: CrashState,
    }

    impl Racer {
        /// On grid slot `slot` of `track`, on its line.
        fn on_grid(track: &Track, slot: usize, rival: Rival) -> Self {
            Racer {
                rival,
                line: Line(Track::grid_lane(slot)),
                state: BikeState::parked_on(track, track.grid_slot(slot)),
                knock: Knock::default(),
                crash: CrashState::default(),
            }
        }
    }

    /// What happened riding a pack for a while.
    #[derive(Default)]
    struct Ridden {
        falls: usize,
        touches: usize,
        /// Where along the lap each fall was (m).
        fell_at: Vec<f32>,
    }

    /// Rides `pack` round `track` for `seconds` as the game does, step by
    /// step: each rider plans its line, rides it against the walls and the
    /// others, and gets up again after a fall; `after` sees the pack after
    /// every step.
    fn ride_pack(
        track: &Track,
        tuning: &BikeTuning,
        pack: &mut [Racer],
        seconds: f32,
        mut after: impl FnMut(&[Racer]),
    ) -> Ridden {
        let tuning = tuning.for_rivals();
        let dt = 1.0 / 120.0;
        let mut ridden = Ridden::default();
        for _ in 0..(seconds / dt) as usize {
            let traffic: Vec<Traffic> = pack
                .iter()
                .map(|racer| Traffic {
                    position: racer.state.position,
                    elevation: racer.state.elevation,
                    speed: racer.state.speed,
                })
                .collect();
            for (i, racer) in pack.iter_mut().enumerate() {
                if racer.crash.is_down() {
                    slide(
                        &mut racer.state,
                        &mut racer.knock,
                        &mut racer.crash,
                        track,
                        dt,
                    );
                    if racer.crash.is_over() {
                        let (position, heading, lateral) =
                            rejoin_pose(track, racer.state.position, racer.state.elevation, &[]);
                        racer.state = BikeState {
                            nitro: racer.state.nitro,
                            ..BikeState::parked_at_level(
                                track,
                                (position, heading),
                                racer.state.elevation,
                            )
                        };
                        racer.knock = Knock::default();
                        racer.crash = CrashState::rejoined();
                        racer.line.0 = lateral;
                    }
                    continue;
                }
                let others: Vec<Traffic> = traffic
                    .iter()
                    .enumerate()
                    .filter(|&(j, _)| j != i)
                    .map(|(_, other)| *other)
                    .collect();
                let (target, limit) =
                    plan_line(&racer.rival, racer.line.0, &racer.state, track, &others);
                let rate = LINE_RATE + LINE_RATE_PER_SPEED * racer.state.speed.abs();
                racer.line.0 = move_toward(racer.line.0, target, rate * dt);
                let input = decide(
                    &racer.rival,
                    racer.line.0,
                    limit,
                    &racer.state,
                    track,
                    &tuning,
                );
                // Round a loop, along its running surface.
                if racer.state.ride.is_some() {
                    racer.state = advance(&racer.state, &input, track, &tuning, dt);
                    continue;
                }
                let wall;
                (racer.state, wall) =
                    advance_hitting_walls(&racer.state, &input, track, &tuning, dt);
                if let Some(hit) = wall.filter(|hit| wall_knocks_down(hit, tuning.wall_tolerance()))
                {
                    racer.crash = fall_against_wall(&mut racer.state, &mut racer.knock, &hit);
                    ridden.falls += 1;
                    let here = track.nearest_at(racer.state.position, racer.state.elevation);
                    ridden.fell_at.push(track.along(&here));
                }
                crate::bike::carry(&mut racer.state, &mut racer.knock, track, dt);
            }
            let at: Vec<Vec2> = pack.iter().map(|racer| racer.state.position).collect();
            for (i, racer) in pack.iter_mut().enumerate() {
                let near = (at.iter().enumerate().filter(|&(j, _)| j != i))
                    .map(|(_, there)| there.distance(at[i]))
                    .fold(f32::INFINITY, f32::min);
                racer.crash.recover(near, dt);
            }
            for j in 1..pack.len() {
                let (before, after) = pack.split_at_mut(j);
                let b = &mut after[0];
                for a in before.iter_mut() {
                    if a.state.ride.is_some() || b.state.ride.is_some() {
                        continue;
                    }
                    if a.crash.is_spared() || b.crash.is_spared() {
                        continue;
                    }
                    let contact = crate::bike::collide(
                        Body {
                            state: &mut a.state,
                            knock: &mut a.knock,
                            down: a.crash.is_down(),
                            tolerance: tuning.knock_tolerance(),
                        },
                        Body {
                            state: &mut b.state,
                            knock: &mut b.knock,
                            down: b.crash.is_down(),
                            tolerance: tuning.knock_tolerance(),
                        },
                    );
                    let Some(contact) = contact else {
                        continue;
                    };
                    ridden.touches += 1;
                    if contact.a.falls || contact.b.falls {
                        let here = track.nearest_at(a.state.position, a.state.elevation);
                        ridden.fell_at.push(track.along(&here));
                    }
                    if contact.a.falls {
                        a.crash = fall(&mut a.state, &mut a.knock, &contact.a);
                        ridden.falls += 1;
                    } else {
                        tuning.steady(&mut a.knock);
                    }
                    if contact.b.falls {
                        b.crash = fall(&mut b.state, &mut b.knock, &contact.b);
                        ridden.falls += 1;
                    } else {
                        tuning.steady(&mut b.knock);
                    }
                }
            }
            after(pack);
        }
        ridden
    }

    pub fn a_pack_of_rivals_races_without_wrecking_each_other_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        // With the rivals that take the branches going round the loops, and
        // through the forks. A touch at most (two down): where a pack comes
        // back together after a split, whether two of them meet is down to
        // the last decimal of the sines, which each system has its own of.
        for circuit in circuits.iter() {
            pack_race(
                &Track::new(&circuit.layout),
                circuit.name,
                &raced(circuit, Difficulty::Medium),
                Difficulty::Medium,
                2,
            );
        }
    }

    #[test]
    fn a_pack_of_rivals_races_without_wrecking_each_other() {
        a_pack_of_rivals_races_without_wrecking_each_other_on(&crate::testing::DEMO);
    }

    pub fn a_very_hard_pack_races_without_wrecking_each_other_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        // Braking later and riding the corners harder, near enough clean:
        // a touch at most a lap (two down), where a rival riding the lap on
        // the side a branch leaves from is crossed by one taking it.
        for circuit in circuits.iter() {
            pack_race(
                &Track::new(&circuit.layout),
                circuit.name,
                &raced(circuit, Difficulty::VeryHard),
                Difficulty::VeryHard,
                2,
            );
        }
    }

    #[test]
    fn a_very_hard_pack_races_without_wrecking_each_other() {
        a_very_hard_pack_races_without_wrecking_each_other_on(&crate::testing::DEMO);
    }

    pub fn on_very_hard_the_rivals_are_quicker_than_on_hard_and_keep_to_the_road_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        // The quickest rival of the grid, a lap from the grid, each way.
        for circuit in circuits.iter() {
            let times = |difficulty: Difficulty| -> f32 {
                let skill = difficulty.rival_skill(0.95, circuit.machines());
                let tuning = raced(circuit, difficulty).for_rivals();
                checkpoint_times(circuit, &tuning, skill, 1).iter().sum()
            };
            let (hard, very_hard) = (times(Difficulty::Hard), times(Difficulty::VeryHard));
            assert!(
                very_hard < hard && very_hard > 0.95 * hard,
                "{}: {very_hard} s against {hard} s",
                circuit.name
            );
        }
    }

    #[test]
    fn a_rivals_pace_takes_that_much_off_its_lap() {
        let track = long_bends(&[]);
        let gone = |rival_pace: f32| {
            let tuning = BikeTuning {
                rival_pace,
                ..BikeTuning::default()
            };
            let ride = rides(&track, &tuning.for_rivals(), 0.95, 80.0);
            ride.iter()
                .map(|(state, _)| state.speed / 120.0)
                .sum::<f32>()
        };
        let quicker = gone(1.02) / gone(1.0);
        assert!((1.01..1.03).contains(&quicker), "{quicker}");
        // A player's bike is what it is.
        let tuning = BikeTuning {
            rival_pace: 1.02,
            ..BikeTuning::default()
        };
        assert_eq!(tuning.max_speed, BikeTuning::default().max_speed);
    }

    #[test]
    fn on_very_hard_the_rivals_are_quicker_than_on_hard_and_keep_to_the_road() {
        on_very_hard_the_rivals_are_quicker_than_on_hard_and_keep_to_the_road_on(
            &crate::testing::DEMO,
        );
    }

    /// Two level straights of 600 m, a jump with these on it if any, and two
    /// bends of 180 m of radius, between walls far apart.
    fn long_bends(jumps: &[crate::track::Jump]) -> Track {
        let end = |z: f32, turn: f32| {
            (0..=6).map(move |k| {
                let angle = turn + k as f32 * std::f32::consts::PI / 6.0;
                Vec2::new(180.0 - 180.0 * angle.cos(), z - 180.0 * angle.sin())
            })
        };
        let straight = |x: f32, from: f32, to: f32| {
            (1..6).map(move |k| Vec2::new(x, from + (to - from) * k as f32 / 6.0))
        };
        let line: Vec<Vec2> = std::iter::once(Vec2::ZERO)
            .chain(straight(0.0, 0.0, -600.0))
            .chain(end(-600.0, 0.0))
            .chain(straight(360.0, -600.0, 0.0))
            .chain(end(0.0, std::f32::consts::PI).take(6))
            .collect();
        Track::new(&crate::track::Layout {
            control_points: Vec::leak(line),
            wall: 14.0,
            ..crate::testing::motocross_oval(jumps)
        })
    }

    /// A rival of this skill alone on `track` for `seconds`: each step of it,
    /// with what it did.
    fn rides(
        track: &Track,
        tuning: &BikeTuning,
        skill: f32,
        seconds: f32,
    ) -> Vec<(BikeState, BikeInput)> {
        let rival = Rival {
            skill,
            lane: 0.0,
            loops: false,
        };
        let dt = 1.0 / 120.0;
        let mut state = BikeState::parked_on(track, track.grid_pose(0, 0.0));
        (0..(seconds / dt) as usize)
            .map(|_| {
                let input = decide(&rival, 0.0, f32::INFINITY, &state, track, tuning);
                let (next, wall) = advance_hitting_walls(&state, &input, track, tuning, dt);
                assert!(wall.is_none(), "{skill}: a wall");
                state = next;
                (state, input)
            })
            .collect()
    }

    #[test]
    fn a_hover_rival_drifts_a_long_bend_and_is_kicked_on_out_of_it() {
        let track = long_bends(&[]);
        let hover = BikeTuning::hovering();
        for skill in [0.88, 0.95, 1.0] {
            let ride = rides(&track, &hover, skill, 40.0);
            let kicks = ride
                .windows(2)
                .filter(|w| w[1].0.kick > w[0].0.kick)
                .count();
            assert!(kicks >= 3, "{skill}: {kicks} drifts that paid");
            // It keeps to its line in them.
            let off = (ride.iter())
                .map(|(state, _)| track.nearest(state.position).lateral.abs())
                .fold(0.0, f32::max);
            assert!(off < 6.0, "{skill}: {off} m off its line");
            // What drives it on is not braked away.
            for (state, input) in &ride {
                assert!(
                    state.boost <= 0.0 || input.brake < 0.5 || state.sliding() > 0.0,
                    "{skill}: braking at {} m/s with a boost",
                    state.speed
                );
            }
        }
        // The better it is, the more of its time it drifts.
        let drifting = |skill: f32| {
            (rides(&track, &hover, skill, 40.0).iter())
                .filter(|(state, _)| state.sliding() > 0.1)
                .count()
        };
        assert!(drifting(1.0) > drifting(0.88));
    }

    #[test]
    fn a_rival_on_wheels_pulls_longer_wheelies_the_harder_the_race() {
        let track = long_bends(&[]);
        let tuning = BikeTuning::default();
        let mut longest = 0.0;
        for difficulty in [
            Difficulty::Easy,
            Difficulty::Medium,
            Difficulty::Hard,
            Difficulty::VeryHard,
        ] {
            let ride = rides(
                &track,
                &tuning,
                difficulty.rival_skill(0.92, Machines::Road),
                80.0,
            );
            let held = ride.iter().map(|(s, _)| s.pulled).fold(0.0, f32::max);
            assert!(held > longest + 0.1, "{difficulty:?}: {held} s");
            longest = held;
            let highest = ride
                .iter()
                .map(|(s, _)| s.chassis.wheelie)
                .fold(0.0, f32::max);
            assert!(highest > 0.25, "{difficulty:?}: {highest} rad");
            // Its wheel is down in the bends.
            for (state, _) in &ride {
                let here = track.nearest(state.position);
                if track.bend_beside(&here).abs() > 0.8 / 180.0 {
                    assert!(state.chassis.wheelie < 0.1, "{difficulty:?}: in a bend");
                }
            }
        }
        assert!((1.5..2.6).contains(&longest), "{longest} s");
    }

    #[test]
    fn no_rival_pulls_a_wheelie_into_a_jump_nor_a_hover_bike_any() {
        let jump = crate::track::Jump {
            along: 420.0,
            height: 2.0,
            up: 20.0,
            top: 0.0,
            down: 25.0,
            count: 1,
            every: 0.0,
            ledge: 0.0,
        };
        let track = long_bends(&[jump]);
        let mut pulled = false;
        for (state, input) in rides(&track, &BikeTuning::default(), 0.95, 80.0) {
            let along = track.along(&track.nearest(state.position));
            pulled |= input.wheelie > 0.0;
            assert!(
                input.wheelie == 0.0 || !(jump.along - 40.0..jump.along).contains(&along),
                "at {along} m"
            );
        }
        assert!(pulled, "on the other straight it does");
        let hover = BikeTuning::hovering();
        for (state, input) in rides(&track, &hover, 0.95, 20.0) {
            let here = track.nearest(state.position);
            assert!(input.wheelie == 0.0 || track.bend_beside(&here) != 0.0 || !state.grounded);
        }
    }

    /// The rivals of [`crate::bike::GRID`], as fast as `difficulty` asks,
    /// race a lap of `track` from the grid: they all get round, no more
    /// than `most_falls` falls, and nobody leaves the road. Those that take
    /// the branches go round the loops.
    fn pack_race(
        track: &Track,
        name: &str,
        tuning: &BikeTuning,
        difficulty: Difficulty,
        most_falls: usize,
    ) {
        let mut pack: Vec<Racer> = crate::bike::GRID
            .iter()
            .enumerate()
            .filter_map(|(slot, rival)| {
                rival.map(|rival| {
                    let skill = difficulty.rival_skill(rival.skill, tuning.machines());
                    Racer::on_grid(track, slot, Rival { skill, ..rival })
                })
            })
            .collect();
        let n = track.sample_count() as i64;
        // On the stretch it is on, where the lap passes over itself.
        let here = |racer: &Racer| {
            (track.nearest_at(racer.state.position, racer.state.elevation)).index as i64
        };
        let mut last: Vec<i64> = pack.iter().map(here).collect();
        let mut progress = vec![0; pack.len()];
        // Long enough for a lap of the longest track.
        let ridden = ride_pack(track, tuning, &mut pack, 100.0, |pack| {
            for (i, racer) in pack.iter().enumerate() {
                // Between its walls, whichever they are.
                assert!(
                    racer.state.ride.is_some()
                        || track.distance_to_centerline(racer.state.position)
                            < track.wall().max(11.5),
                    "el rival {i} se ha salido de {name} en {:?}",
                    racer.state.position
                );
                let index = here(racer);
                progress[i] += (index - last[i] + n + n / 2) % n - n / 2;
                last[i] = index;
            }
        });
        assert!(
            ridden.falls <= most_falls,
            "se caen {} veces en {name}: {:?}",
            ridden.falls,
            ridden.fell_at
        );
        for (i, progress) in progress.iter().enumerate() {
            assert!(
                *progress > n,
                "el rival {i} no da la vuelta a {name}: {progress} de {n}"
            );
        }
    }

    pub fn the_grid_gets_away_without_a_touch_on(circuits: &'static crate::circuits::Circuits) {
        // The rivals set off side by side, three to a row, most of them
        // wanting a lane on the other side of the road. With the player on
        // its slot too, keeping to its line and not riding into anyone, on
        // every difficulty: nobody so much as touches another bike.
        use crate::settings::DIFFICULTIES;
        for circuit in circuits.iter() {
            let track = Track::new(&circuit.layout);
            for difficulty in DIFFICULTIES {
                let mut pack: Vec<Racer> = crate::bike::GRID
                    .iter()
                    .enumerate()
                    .map(|(slot, rival)| {
                        let rival = match rival {
                            Some(rival) => Rival {
                                skill: difficulty.rival_skill(rival.skill, circuit.machines()),
                                ..*rival
                            },
                            None => Rival {
                                skill: 0.97,
                                lane: Track::grid_lane(slot),
                                loops: false,
                            },
                        };
                        Racer::on_grid(&track, slot, rival)
                    })
                    .collect();
                let tuning = raced(circuit, difficulty);
                let ridden = ride_pack(&track, &tuning, &mut pack, 10.0, |_| {});
                assert_eq!(
                    ridden.touches, 0,
                    "{}, {difficulty:?}: {} touches",
                    circuit.name, ridden.touches
                );
            }
        }
    }

    #[test]
    fn the_grid_gets_away_without_a_touch() {
        the_grid_gets_away_without_a_touch_on(&crate::testing::DEMO);
    }

    #[test]
    fn a_rival_moves_across_only_as_far_as_the_bikes_beside_it_leave_room() {
        // Nobody beside: all the way.
        assert_eq!(across_to(-4.5, 4.0, &[], CLEARANCE), 4.0);
        // One beside, between it and where it goes: up to the clearance
        // short of it, and no further while it is there.
        assert_eq!(across_to(-4.5, 4.0, &[0.0], CLEARANCE), -CLEARANCE);
        assert_eq!(across_to(-CLEARANCE, 4.0, &[0.0], CLEARANCE), -CLEARANCE);
        // Too close already: it stays where it is, never back.
        assert_eq!(across_to(-1.0, 4.0, &[0.0], CLEARANCE), -1.0);
        // One on the other side, or past where it goes and the clearance:
        // no matter.
        assert_eq!(across_to(-4.5, 0.0, &[-6.0, 3.0], CLEARANCE), 0.0);
        // The nearest of those in the way, either way across.
        assert_eq!(
            across_to(4.5, -4.0, &[0.0, 2.0], CLEARANCE),
            2.0 + CLEARANCE
        );
    }

    pub fn jumps_on_the_track_are_short_on(circuits: &'static crate::circuits::Circuits) {
        jumps_are_short_but_down_stepped_streets_on(circuits, &[]);
    }

    /// As [`jumps_on_the_track_are_short_on`], where the road circuits
    /// `stepped` run down in steps (the streets of a hilly city, level at each
    /// crossing; a mountain road, from brow to brow) that throw the bikes
    /// higher and further than any other road.
    pub fn jumps_are_short_but_down_stepped_streets_on(
        circuits: &'static crate::circuits::Circuits,
        stepped: &[&str],
    ) {
        for circuit in circuits.iter() {
            let track = Track::new(&circuit.layout);
            let tuning = BikeTuning::on(circuit);
            let rival = Rival {
                skill: 1.0,
                lane: 0.0,
                loops: false,
            };
            let mut state = BikeState::parked_on(&track, track.grid_pose(0, rival.lane));
            let dt = 1.0 / 120.0;
            let (mut flights, mut air) = (0, 0usize);
            let name = circuit.name;
            // On a motocross track they are what it is about: higher (m)
            // and longer (s), the great ones for turning over in the air,
            // though not for ever.
            // (And bikes that hover, three times as fast, over those of a
            // lap that has them, off the lip of a frozen fall into the sea.)
            let leaping = circuit.hover && !circuit.layout.jumps.is_empty();
            // (Off a ledge, its height and what they climb over it.)
            let ledges = circuit.layout.jumps.iter().filter(|jump| jump.ledge > 0.0);
            let ledge = ledges.map(|jump| jump.height + 2.0).fold(9.0, f32::max);
            let (highest, longest) = match (circuit.motocross, leaping) {
                (true, _) => (ledge, 2.7),
                (_, true) => (21.0, 2.9),
                _ if stepped.contains(&name) => (3.5, 1.35),
                _ => (1.4, 0.75),
            };
            // Long enough for a jump on two laps of the longest track, whose
            // only jump flat out may be on a single stretch.
            for _ in 0..(90.0 / dt) as usize {
                let input = decide(&rival, rival.lane, f32::INFINITY, &state, &track, &tuning);
                state = advance(&state, &input, &track, &tuning, dt);
                if !state.grounded {
                    air += 1;
                    let height =
                        state.elevation - track.road_height_at(state.position, state.elevation);
                    assert!(height < highest, "vuela muy alto en {name}: {height} m");
                } else if air > 0 {
                    flights += 1;
                    assert!(
                        air as f32 * dt < longest,
                        "vuela {} s en {name}",
                        air as f32 * dt
                    );
                    air = 0;
                }
            }
            assert!(
                flights >= 2,
                "a fondo, en los cambios de rasante de {name} se vuela"
            );
        }
    }

    #[test]
    fn jumps_on_the_track_are_short() {
        jumps_on_the_track_are_short_on(&crate::testing::DEMO);
    }

    pub fn a_seafront_runs_into_its_first_bend_with_no_crest_on(
        circuits: &'static crate::circuits::Circuits,
        name: &str,
    ) {
        // Flat out to the end of the seafront and braking for the banked
        // right-hander at the water's edge, the bike stays on the road: no
        // crest throws it off, even at top speed.
        let circuit = circuits
            .iter()
            .find(|circuit| circuit.name == name)
            .unwrap_or_else(|| panic!("{name} is a circuit"));
        let track = Track::new(&circuit.layout);
        let top = BikeTuning::on(circuit).max_speed;
        for along in (100..480).step_by(2) {
            let index = track.index_at(along as f32);
            let crest = track.crest(&crate::track::Nearest {
                point: track.centerline()[index],
                distance: 0.0,
                index,
                t: 0.0,
                lateral: 0.0,
                road: 0,
            });
            assert!(
                crest * top * top < crate::bike::GRAVITY,
                "a crest of {:.0} m at {along} m",
                1.0 / crest
            );
        }
    }

    pub fn crests_only_throw_the_bikes_into_the_air_on_the_straights_on(
        circuits: &'static crate::circuits::Circuits,
    ) {
        // Flying, a bike neither turns nor leans: a crest in a bend, or one
        // that lands in a bend, would straighten it up (as a mountain road
        // once did over its top into a dive, a forest road over a hump, a
        // rock pass over a bump and a start straight where a branch turns
        // off it).
        for circuit in circuits.iter() {
            let track = Track::new(&circuit.layout);
            let tuning = BikeTuning::on(circuit);
            for (skill, lane) in [(0.9, 4.0), (0.95, 2.0), (1.0, -3.0)] {
                let rival = Rival {
                    skill,
                    lane,
                    loops: false,
                };
                let mut state = BikeState::parked_on(&track, track.grid_pose(0, lane));
                let dt = 1.0 / 120.0;
                for _ in 0..(70.0 / dt) as usize {
                    let input = decide(&rival, lane, f32::INFINITY, &state, &track, &tuning);
                    let before = state;
                    state = advance(&state, &input, &track, &tuning, dt);
                    if before.grounded != state.grounded {
                        let index = track.nearest_index_at(state.position, state.elevation);
                        let radius = 1.0 / track.smoothed_curvature(index, 6).abs().max(1e-6);
                        let along = index as f32 * track.step_length();
                        // (A motocross bike, as much slower, less so; nor one
                        // that hovers over jumps, steered in the air: with its
                        // nitro it lands further on, into the bend.)
                        let leaping = circuit.hover && !circuit.layout.jumps.is_empty();
                        let straight = match (circuit.motocross, leaping) {
                            (true, _) => 70.0,
                            (_, true) => 190.0,
                            _ => 600.0,
                        };
                        assert!(
                            radius > straight,
                            "{} takes off or lands in a bend of {radius:.0} m at {along:.0} m",
                            circuit.name,
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn crests_only_throw_the_bikes_into_the_air_on_the_straights() {
        crests_only_throw_the_bikes_into_the_air_on_the_straights_on(&crate::testing::DEMO);
    }
}
