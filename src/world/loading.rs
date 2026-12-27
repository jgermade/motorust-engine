//! The circuits prepared, put in the world and let go as the menus, the
//! races and the map editor call for them.
//!
//! A circuit takes seconds to work out, so it is done away from the main
//! thread, whole ([`super::prepare_whole`]): its ground, its roads, what
//! stands beside them and the packs of props its themes place. Only then is
//! it put in the world and, if it is the one chosen, shown: never half of
//! it. Meanwhile the tracks menu says it is on its way ([`CircuitLoading`])
//! and draws a veil over the view (see [`crate::track_select`]).
//!
//! In the menus the circuits nearest the one chosen are prepared in the
//! background ([`queue_circuits`]), one at a time, so that going on to the
//! next is instant; those left far behind are let go, as all of them at
//! once would take gigabytes. The one chosen, if it is not there, is worked
//! on with every core once the menu has rested on it a moment ([`settle`]),
//! so that those gone past are not worked on at all.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use bevy::prelude::*;
use bevy::tasks::{Task, TaskPool, TaskPoolBuilder, block_on, poll_once};

use super::{
    Builder, Rest, Roadsides, Shown, Superseded, Whole, WorldRoot, build, finish, prepare_whole,
    prop_pack, put_whole, textures,
};
use crate::circuits::reload::CircuitsReloaded;
use crate::circuits::{Circuits, CurrentCircuit};
use crate::menu::GameState;
use crate::settings::WEB;
use crate::track::Track;

pub struct LoadingPlugin;

impl Plugin for LoadingPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Preparing>()
            .init_resource::<Placing>()
            .init_resource::<CircuitLoading>()
            .init_resource::<Settling>()
            .add_systems(
                PreUpdate,
                // (The circuits prepared are put there right after the track
                // is changed, not in `Update`: the menu chooses there, and
                // the one just chosen would give what lies beside its roads
                // to the track of the one left.)
                (
                    forget_reloaded_circuits,
                    rebuild_world,
                    settle,
                    put_prepared_circuit,
                )
                    .chain(),
            )
            .add_systems(Update, queue_circuits.run_if(preparing_in_the_menus))
            // The others go when a race starts (and in a championship,
            // which goes from track to track without choosing them, the one
            // left behind): the one raced on is there whole.
            .add_systems(
                OnEnter(GameState::Race),
                (unload_unused_circuits, complete_the_circuit).chain(),
            );
    }
}

/// How the work on a circuit goes, told to it as it is done: with all the
/// cores when it is needed now; with few of them in the background, so the
/// game and its menus keep their frame rate; or not at all any more.
#[derive(Clone)]
pub(super) struct Pace(Arc<AtomicU8>);

impl Pace {
    const NOW: u8 = 0;
    const BACKGROUND: u8 = 1;
    const STOPPED: u8 = 2;

    pub(super) fn now() -> Self {
        Self(Arc::new(AtomicU8::new(Self::NOW)))
    }

    fn background() -> Self {
        Self(Arc::new(AtomicU8::new(Self::BACKGROUND)))
    }

    fn become_(&self, pace: u8) {
        self.0.store(pace, Ordering::Relaxed);
    }

    fn is(&self, pace: u8) -> bool {
        self.0.load(Ordering::Relaxed) == pace
    }

    /// On how many threads the next piece of the work is done.
    pub(super) fn threads(&self) -> usize {
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        if self.is(Self::NOW) {
            cores
        } else {
            (cores / 2).saturating_sub(1).max(1)
        }
    }

    /// Asked between one piece of the work and the next: nothing once it is
    /// no longer wanted, and the work is given up.
    pub(super) fn wanted(&self) -> Option<()> {
        (!self.is(Self::STOPPED)).then_some(())
    }

    /// Two pieces of the work, side by side if it is needed now, or one
    /// after the other (on the web, which has no threads, always).
    pub(super) fn both<A, B: Send>(
        &self,
        one: impl FnOnce() -> A,
        other: impl FnOnce() -> B + Send,
    ) -> (A, B) {
        if WEB || !self.is(Self::NOW) {
            return (one(), other());
        }
        std::thread::scope(|scope| {
            let other = scope.spawn(other);
            let one = one();
            let other = other
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            (one, other)
        })
    }
}

/// The threads the circuits are prepared on: their own, not Bevy's async
/// compute pool. The render pipelines are compiled there, and behind a
/// circuit being prepared (seconds of work) they would wait: nothing new
/// would be drawn until it was ready. One for the circuit chosen, one for
/// the one in the background, and two more for those given up, which end
/// the piece of work they are at first.
fn circuit_pool() -> &'static TaskPool {
    static POOL: std::sync::OnceLock<TaskPool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        TaskPoolBuilder::new()
            .num_threads(4)
            .thread_name("Circuits".into())
            .build()
    })
}

/// A circuit being worked out on another thread.
struct Work {
    task: Task<Option<Whole>>,
    pace: Pace,
}

impl Work {
    fn start(
        circuits: Circuits,
        index: usize,
        textures: &textures::WorldTextures,
        packs: &prop_pack::PropPacks,
        pace: Pace,
    ) -> Self {
        let (textures, loaded, told) = (textures.clone(), packs.loaded(), pace.clone());
        let task = circuit_pool()
            .spawn(async move { prepare_whole(circuits, index, &textures, &loaded, &told) });
        Self { task, pace }
    }

    /// What has been worked out, waited for with every core at it; or
    /// nothing on the web, where it would be waited for on the one thread
    /// it is to be done on.
    fn wait(self) -> Option<Whole> {
        if WEB {
            return None;
        }
        self.pace.become_(Pace::NOW);
        block_on(self.task)
    }
}

/// The circuits being prepared, by index in [`Circuits`].
#[derive(Resource, Default)]
pub(super) struct Preparing(HashMap<usize, Work>);

impl Preparing {
    /// Gives up the work on all the circuits but those `kept`.
    fn keep(&mut self, kept: impl Fn(usize) -> bool) {
        self.0.retain(|&index, work| {
            let keep = kept(index);
            if !keep {
                work.pace.become_(Pace::STOPPED);
            }
            keep
        });
    }
}

/// The circuit whose first part is in the world, out of sight, and its rest
/// to be put there the next frame: making its entities takes a little while,
/// so it is not all done in one.
#[derive(Resource, Default)]
pub(super) struct Placing(Option<(usize, Shown, Rest)>);

impl Placing {
    fn is(&self, index: usize) -> bool {
        self.0
            .as_ref()
            .is_some_and(|(placing, ..)| *placing == index)
    }
}

/// Whether the circuit chosen is still being prepared, and cannot be shown
/// yet: in the tracks menu it is not waited for (the menu would stop for
/// seconds), it comes when ready.
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub struct CircuitLoading(pub bool);

/// How far apart two circuits are in the tracks menu of `count`, going
/// round it either way.
fn menu_distance(a: usize, b: usize, count: usize) -> usize {
    let apart = a.abs_diff(b);
    apart.min(count - apart)
}

/// How far from the one chosen (in the tracks menu, either way) the
/// circuits are prepared in the background, and how far they are kept: a
/// little farther, so that going to and fro lets none go. Each takes from
/// 25 to 250 MB of meshes.
const PREPARED: usize = 3;
const KEPT: usize = 4;

/// Whether the circuits are prepared in the background now: in every menu,
/// from the welcome screen on; not in a race. Never on the web: the work in
/// the background runs on the page's one thread there, and each circuit
/// stopped the menus (and their music) for seconds, one after another; there
/// the one chosen is built when the menu rests on it ([`settle`]).
fn preparing_in_the_menus(state: Option<Res<State<GameState>>>) -> bool {
    match state.as_deref().map(State::get) {
        Some(GameState::Race) | Some(GameState::Editor) | None => false,
        Some(_) => !WEB,
    }
}

/// The circuit chosen in the menu that is neither there nor worked on yet:
/// it is once the menu has rested on it a moment ([`SETTLE`]), so that going
/// past circuits does not start work on each.
#[derive(Resource, Default)]
struct Settling {
    index: Option<usize>,
    /// When the menu came to it (s, of real time).
    since: Option<f64>,
}

/// How long the menu rests on a circuit before it is worked on (s): longer
/// on the web, where the page stops meanwhile.
const SETTLE: f64 = if WEB { 0.4 } else { 0.12 };

/// Starts the work on the circuit the menu has rested on (see
/// [`Settling`]) on another thread, with every core; on the web, builds it
/// here and now: the page stops while it is, with the menu saying it loads
/// the moment before.
#[allow(clippy::too_many_arguments)]
fn settle(
    mut commands: Commands,
    time: Res<Time<Real>>,
    current: Res<CurrentCircuit>,
    mut settling: ResMut<Settling>,
    roots: Query<&WorldRoot, Without<Superseded>>,
    mut builder: Builder,
    mut preparing: ResMut<Preparing>,
    mut roadsides: ResMut<Roadsides>,
    mut track: ResMut<Track>,
    mut loading: ResMut<CircuitLoading>,
) {
    let Some(index) = settling.index else {
        return;
    };
    // Gone on to another one, or there meanwhile (a race begun from it).
    if index != current.0 || roots.iter().any(|root| root.0 == index) {
        *settling = Settling::default();
        return;
    }
    let now = time.elapsed_secs_f64();
    let since = *settling.since.get_or_insert(now);
    if now - since < SETTLE {
        return;
    }
    *settling = Settling::default();
    if WEB {
        let roadside = put_whole(&mut commands, &mut builder, index, None);
        roadside.apply(&mut track);
        roadsides.0.insert(index, roadside);
        loading.set_if_neq(CircuitLoading(false));
    } else {
        preparing.0.entry(index).or_insert_with(|| {
            Work::start(
                *builder.circuits,
                index,
                &builder.textures,
                &builder.packs,
                Pace::now(),
            )
        });
    }
}

/// In the menus (see [`preparing_in_the_menus`]), the circuits nearest the
/// one chosen that are not there are prepared in the background, one at a
/// time, the nearest first (and none while the chosen one is on its way, so
/// as not to take its cores), and those far from it are let go.
#[allow(clippy::too_many_arguments)]
fn queue_circuits(
    mut commands: Commands,
    current: Res<CurrentCircuit>,
    circuits: Res<Circuits>,
    loading: Res<CircuitLoading>,
    roots: Query<(Entity, &WorldRoot)>,
    textures: Res<textures::WorldTextures>,
    packs: Res<prop_pack::PropPacks>,
    mut preparing: ResMut<Preparing>,
    placing: Res<Placing>,
) {
    let away = |index: usize| menu_distance(index, current.0, circuits.len());
    for (entity, root) in &roots {
        if away(root.0) > KEPT && !placing.is(root.0) {
            commands.entity(entity).despawn();
        }
    }
    if loading.0 || !preparing.0.is_empty() || placing.0.is_some() {
        return;
    }
    let built: HashSet<usize> = roots.iter().map(|(_, root)| root.0).collect();
    let next = (0..circuits.len())
        .filter(|index| away(*index) <= PREPARED && !built.contains(index))
        .min_by_key(|&index| (away(index), index));
    if let Some(index) = next {
        let work = Work::start(*circuits, index, &textures, &packs, Pace::background());
        preparing.0.insert(index, work);
    }
}

/// Puts in the world a circuit prepared on another thread, the chosen one
/// first, out of sight, its rest the next frame; then, whole, the one chosen
/// is shown, and what lies beside its roads given to the track.
#[allow(clippy::too_many_arguments)]
fn put_prepared_circuit(
    mut commands: Commands,
    current: Res<CurrentCircuit>,
    mut preparing: ResMut<Preparing>,
    mut placing: ResMut<Placing>,
    superseded: Query<(Entity, &WorldRoot), With<Superseded>>,
    mut builder: Builder,
    mut roadsides: ResMut<Roadsides>,
    mut track: ResMut<Track>,
    mut loading: ResMut<CircuitLoading>,
) {
    if let Some((index, shown, rest)) = placing.0.take() {
        let (root, roadside) = (shown.root, shown.basis.roadside.clone());
        finish(&mut commands, shown, rest, &mut builder);
        // Whole: in place of the world it replaces, if it does.
        for (entity, old) in &superseded {
            if old.0 == index {
                commands.entity(entity).despawn();
            }
        }
        if index == current.0 {
            if let Ok(mut root) = commands.get_entity(root) {
                root.insert(Visibility::Inherited);
            }
            roadside.apply(&mut track);
            loading.set_if_neq(CircuitLoading(false));
        }
        roadsides.0.insert(index, roadside);
        return;
    }
    let mut indices: Vec<usize> = preparing.0.keys().copied().collect();
    indices.sort_by_key(|&index| index != current.0);
    for index in indices {
        let Some(work) = preparing.0.get_mut(&index) else {
            continue;
        };
        let Some(whole) = block_on(poll_once(&mut work.task)) else {
            continue;
        };
        preparing.0.remove(&index);
        if let Some(Whole {
            prepared,
            rest,
            packs,
        }) = whole
        {
            builder.put_packs(packs);
            let shown = build(&mut commands, prepared, &mut builder, Visibility::Hidden);
            placing.0 = Some((index, shown, rest));
            return;
        }
    }
}

/// The circuit chosen, whole, in the world and in sight now, as far as it is
/// not yet, waiting for the work on it under way, or doing it here; and what
/// lies beside its roads given to the track.
#[allow(clippy::too_many_arguments)]
fn complete_now(
    index: usize,
    built: bool,
    commands: &mut Commands,
    builder: &mut Builder,
    preparing: &mut Preparing,
    placing: &mut Placing,
    roadsides: &mut Roadsides,
    track: &mut Track,
) {
    if placing.is(index)
        && let Some((_, shown, rest)) = placing.0.take()
    {
        let root = shown.root;
        roadsides.0.insert(index, shown.basis.roadside.clone());
        finish(commands, shown, rest, builder);
        if let Ok(mut root) = commands.get_entity(root) {
            root.insert(Visibility::Inherited);
        }
    } else if !built {
        let whole = preparing.0.remove(&index).and_then(Work::wait);
        let roadside = put_whole(commands, builder, index, whole);
        roadsides.0.insert(index, roadside);
    }
    if let Some(roadside) = roadsides.0.get(&index) {
        roadside.apply(track);
    }
}

/// Going on to a race: the circuit chosen, whole, waited for if it has not
/// come yet.
#[allow(clippy::too_many_arguments)]
fn complete_the_circuit(
    mut commands: Commands,
    current: Res<CurrentCircuit>,
    roots: Query<&WorldRoot>,
    mut builder: Builder,
    mut preparing: ResMut<Preparing>,
    mut placing: ResMut<Placing>,
    mut roadsides: ResMut<Roadsides>,
    mut track: ResMut<Track>,
    mut loading: ResMut<CircuitLoading>,
) {
    let built = roots.iter().any(|root| root.0 == current.0);
    if !built || placing.is(current.0) {
        complete_now(
            current.0,
            built,
            &mut commands,
            &mut builder,
            &mut preparing,
            &mut placing,
            &mut roadsides,
            &mut track,
        );
    }
    loading.set_if_neq(CircuitLoading(false));
}

/// Going on to a race, the circuits prepared in the menus but the one
/// chosen go, to free their memory, and the work on them is given up.
fn unload_unused_circuits(
    mut commands: Commands,
    current: Res<CurrentCircuit>,
    roots: Query<(Entity, &WorldRoot)>,
    mut preparing: ResMut<Preparing>,
    mut placing: ResMut<Placing>,
) {
    for (entity, root) in &roots {
        if root.0 != current.0 {
            commands.entity(entity).despawn();
        }
    }
    // The one chosen, if it is still on its way, comes all the same.
    preparing.keep(|index| index == current.0);
    if !placing.is(current.0) {
        placing.0 = None;
    }
}

/// The circuits read again ([`CircuitsReloaded`], their files changed on
/// the disk) are forgotten: what was built of them goes, with what lies
/// beside their roads and the work on them; and the one chosen, if it is
/// among them, is built again ([`rebuild_world`]). The others are prepared
/// again in the menus as ever.
#[allow(clippy::too_many_arguments)]
pub(super) fn forget_reloaded_circuits(
    mut commands: Commands,
    mut reloaded: MessageReader<CircuitsReloaded>,
    mut current: ResMut<CurrentCircuit>,
    state: Option<Res<State<GameState>>>,
    roots: Query<(Entity, &WorldRoot), Without<Superseded>>,
    mut roadsides: ResMut<Roadsides>,
    mut preparing: ResMut<Preparing>,
    mut placing: ResMut<Placing>,
) {
    let editing = state.is_some_and(|state| *state.get() == GameState::Editor);
    for CircuitsReloaded(changed) in reloaded.read() {
        for (entity, root) in &roots {
            if changed.contains(&root.0) {
                // In the editor, the one edited kept in sight meanwhile
                // (but not one only half there, out of sight).
                if editing && root.0 == current.0 && !placing.is(root.0) {
                    commands.entity(entity).insert(Superseded);
                } else {
                    commands.entity(entity).despawn();
                }
            }
        }
        preparing.keep(|index| !changed.contains(&index));
        if placing
            .0
            .as_ref()
            .is_some_and(|(index, ..)| changed.contains(index))
        {
            placing.0 = None;
        }
        for index in changed {
            roadsides.0.remove(index);
        }
        if changed.contains(&current.0) {
            current.set_changed();
        }
    }
}

/// Al cambiar de pista: actualiza el trazado y conmuta la visibilidad entre
/// las pistas cargadas en caché, o, si no estuviera, la construye. In the
/// tracks menu it is not waited for: it is prepared on another thread, now
/// with every core if it was in the background, and comes when ready
/// ([`CircuitLoading`], [`put_prepared_circuit`]); elsewhere (a championship
/// going on to the next track) it is waited for.
#[allow(clippy::too_many_arguments)]
fn rebuild_world(
    mut commands: Commands,
    current: Res<CurrentCircuit>,
    circuits: Res<Circuits>,
    state: Option<Res<State<GameState>>>,
    mut roots: Query<(&WorldRoot, &mut Visibility), Without<Superseded>>,
    mut track: ResMut<Track>,
    mut builder: Builder,
    mut roadsides: ResMut<Roadsides>,
    mut preparing: ResMut<Preparing>,
    mut placing: ResMut<Placing>,
    mut loading: ResMut<CircuitLoading>,
    mut settling: ResMut<Settling>,
) {
    if !current.is_changed() || current.is_added() {
        return;
    }
    let index = current.0;
    let mut built = false;
    for (root, mut visibility) in &mut roots {
        // (One only half there stays out of sight till it is whole.)
        *visibility = if root.0 == index && !placing.is(index) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        built |= root.0 == index;
    }
    *track = Track::new(&circuits.get(*current).layout);
    // In the tracks menu, and in the map editor (which keeps the world it
    // replaces in sight meanwhile), it is not waited for.
    let in_menu =
        state.is_some_and(|state| matches!(state.get(), GameState::Tracks | GameState::Editor));
    if in_menu && (!built || placing.is(index)) {
        // Of the work on others, only that on the nearest goes on, out of
        // the way.
        let nearest = (preparing.0.keys().copied())
            .filter(|&other| other != index)
            .min_by_key(|&other| (menu_distance(other, index, circuits.len()), other));
        preparing.keep(|other| other == index || Some(other) == nearest);
        for (&other, work) in &preparing.0 {
            work.pace.become_(if other == index {
                Pace::NOW
            } else {
                Pace::BACKGROUND
            });
        }
        if !preparing.0.contains_key(&index) && !placing.is(index) {
            *settling = Settling {
                index: Some(index),
                since: None,
            };
        }
        loading.set_if_neq(CircuitLoading(true));
        return;
    }
    complete_now(
        index,
        built,
        &mut commands,
        &mut builder,
        &mut preparing,
        &mut placing,
        &mut roadsides,
        &mut track,
    );
    loading.set_if_neq(CircuitLoading(false));
}

#[cfg(any(test, feature = "testing"))]
pub mod tests {
    use super::*;
    use std::time::Instant;

    /// A world with the menu of tracks on, the first of `circuits` there.
    fn menu_app(circuits: Circuits) -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_plugins(bevy::state::app::StatesPlugin)
            .add_plugins(bevy::asset::AssetPlugin::default())
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .init_asset::<Image>()
            .init_state::<GameState>()
            .insert_resource(circuits)
            .add_plugins(super::super::WorldPlugin);
        app.update();
        go_to(&mut app, GameState::Tracks);
        app
    }

    fn go_to(app: &mut App, state: GameState) {
        app.world_mut()
            .resource_mut::<NextState<GameState>>()
            .set(state);
        app.update();
    }

    fn choose(app: &mut App, index: usize) {
        app.world_mut().resource_mut::<CurrentCircuit>().0 = index;
        app.update();
    }

    /// The circuits in the world, in order, with whether each is in sight.
    fn there(app: &mut App) -> Vec<(usize, bool)> {
        let mut roots = app.world_mut().query::<(&WorldRoot, &Visibility)>();
        let mut there: Vec<_> = roots
            .iter(app.world())
            .map(|(root, seen)| (root.0, *seen == Visibility::Inherited))
            .collect();
        there.sort_unstable();
        there
    }

    fn preparing(app: &App) -> Vec<usize> {
        let mut preparing: Vec<usize> = app
            .world()
            .resource::<Preparing>()
            .0
            .keys()
            .copied()
            .collect();
        preparing.sort_unstable();
        preparing
    }

    fn loading(app: &App) -> bool {
        app.world().resource::<CircuitLoading>().0
    }

    /// Frames till `done`, for a circuit to come. That it comes is what is
    /// checked, not how soon: prepared while every other test runs on a CI
    /// runner's few cores, one can take minutes (the bound only stops a test
    /// that would wait for ever).
    fn till(app: &mut App, mut done: impl FnMut(&mut App) -> bool) {
        let started = Instant::now();
        while !done(app) {
            assert!(started.elapsed().as_secs() < 600, "it never comes");
            app.update();
        }
    }

    pub fn circuits_are_prepared_in_the_menus_and_let_go_for_a_race_on(
        circuits: &'static Circuits,
    ) {
        // The menu does not wait for the other circuits, which are prepared
        // in the background, one at a time, the nearest first...
        let mut app = menu_app(*circuits);
        assert_eq!(there(&mut app), [(0, true)]);
        assert_eq!(preparing(&app), [1]);
        // ...and arrive, out of sight, those near the one chosen.
        let near = |chosen: usize, reach: usize| {
            (0..circuits.len())
                .filter(|&index| menu_distance(index, chosen, circuits.len()) <= reach)
                .collect::<Vec<_>>()
        };
        let wanted = near(0, PREPARED);
        till(&mut app, |app| there(app).len() >= wanted.len());
        app.update();
        let hidden = |chosen: usize, there: &[usize]| -> Vec<_> {
            there
                .iter()
                .map(|&index| (index, index == chosen))
                .collect()
        };
        assert_eq!(there(&mut app), hidden(0, &wanted));

        // On to the next one: there at once.
        choose(&mut app, 1);
        assert!(!loading(&app));
        assert!(there(&mut app).contains(&(1, true)));
        assert!(there(&mut app).contains(&(0, false)));

        // On to choosing a bike, they stay, for a way back to the tracks;
        // on to the race, only the one chosen is left.
        go_to(&mut app, GameState::Select);
        assert!(there(&mut app).len() >= wanted.len());
        go_to(&mut app, GameState::Race);
        app.update();
        assert_eq!(there(&mut app), [(1, true)]);
        assert!(preparing(&app).is_empty());
    }

    pub fn a_circuit_chosen_before_it_is_ready_comes_whole_without_stopping_the_menu_on(
        circuits: &'static Circuits,
        name: &str,
    ) {
        let mut app = menu_app(*circuits);
        let chosen = circuits
            .iter()
            .position(|circuit| circuit.name == name)
            .unwrap_or_else(|| panic!("{name} is a circuit"));
        // Chosen at once: the menu goes on, the circuit on its way, nothing
        // of it in sight till it is there whole.
        choose(&mut app, chosen);
        assert!(loading(&app));
        till(&mut app, |app| {
            let there = there(app);
            assert!(!loading(app) || there.iter().all(|&(_, seen)| !seen));
            !loading(app)
        });
        app.update();
        let seen: Vec<_> = there(&mut app)
            .into_iter()
            .filter(|(_, seen)| *seen)
            .collect();
        assert_eq!(seen, [(chosen, true)]);
        assert!(!app.world().resource::<Placing>().is(chosen));
        assert!(app.world().resource::<Roadsides>().0.contains_key(&chosen));
        // With all it has: as many pieces as when waited for.
        let pieces = |app: &mut App| {
            let mut roots = app.world_mut().query::<(&WorldRoot, &Children)>();
            roots
                .iter(app.world())
                .find(|(root, _)| root.0 == chosen)
                .map_or(0, |(_, children)| children.len())
        };
        let whole = pieces(&mut app);
        let mut raced = menu_app(*circuits);
        choose(&mut raced, chosen);
        go_to(&mut raced, GameState::Race);
        raced.update();
        assert!(!loading(&raced));
        assert_eq!(there(&mut raced), [(chosen, true)]);
        assert_eq!(pieces(&mut raced), whole);
    }

    pub fn circuits_gone_past_are_not_worked_on_on(circuits: &'static Circuits) {
        let mut app = menu_app(*circuits);
        // Past them all, quicker than the menu settles: only the last is
        // worked on, and at most one more, that was under way.
        let last = circuits.len() / 2;
        for index in 2..=last {
            choose(&mut app, index);
        }
        till(&mut app, |app| preparing(app).contains(&last));
        assert!(preparing(&app).len() <= 2, "{:?}", preparing(&app));
        let work = &app.world().resource::<Preparing>().0;
        for (&index, work) in work {
            assert_eq!(work.pace.is(Pace::NOW), index == last);
        }
    }

    /// Chooses, once, the circuit half there, in the very frame it is to be
    /// made whole.
    fn choose_the_one_placed(
        placing: Res<Placing>,
        mut current: ResMut<CurrentCircuit>,
        mut chosen: Local<bool>,
    ) {
        if let Some((index, ..)) = &placing.0
            && !*chosen
        {
            *chosen = true;
            current.0 = *index;
        }
    }

    pub fn a_circuit_chosen_as_it_is_put_there_gets_its_own_track_on(circuits: &'static Circuits) {
        let mut app = menu_app(*circuits);
        app.add_systems(Update, choose_the_one_placed);
        till(&mut app, |app| {
            app.world().resource::<CurrentCircuit>().0 != 0 && !loading(app)
        });
        app.update();
        app.update();
        let chosen = app.world().resource::<CurrentCircuit>().0;
        assert!(!loading(&app));
        assert!(there(&mut app).contains(&(chosen, true)));
        assert_eq!(
            app.world().resource::<Track>().centerline().len(),
            Track::new(&circuits.at(chosen).layout).centerline().len()
        );
    }

    pub fn circuits_far_from_the_one_chosen_are_let_go_on(circuits: &'static Circuits) {
        let mut app = menu_app(*circuits);
        // Stand-ins, empty, for all the others.
        for index in 1..circuits.len() {
            app.world_mut()
                .spawn((WorldRoot(index), Visibility::Hidden));
        }
        let chosen = circuits.len() / 2;
        choose(&mut app, chosen);
        app.update();
        let left: Vec<usize> = there(&mut app)
            .into_iter()
            .map(|(index, _)| index)
            .collect();
        let near: Vec<usize> = (0..circuits.len())
            .filter(|&index| menu_distance(index, chosen, circuits.len()) <= KEPT)
            .collect();
        assert_eq!(left, near);
    }

    #[test]
    fn the_menu_goes_round() {
        assert_eq!(menu_distance(0, 1, 9), 1);
        assert_eq!(menu_distance(0, 8, 9), 1);
        assert_eq!(menu_distance(1, 3, 9), 2);
        assert_eq!(menu_distance(3, 1, 9), 2);
    }

    #[test]
    fn work_no_longer_wanted_is_given_up() {
        let pace = Pace::background();
        assert!(pace.wanted().is_some());
        assert!(pace.threads() <= Pace::now().threads());
        pace.become_(Pace::STOPPED);
        assert!(pace.wanted().is_none());
        for pace in [Pace::now(), Pace::background()] {
            assert_eq!(pace.both(|| 1, || 2), (1, 2));
        }
    }

    #[test]
    fn a_circuit_read_again_is_built_again() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_plugins(bevy::state::app::StatesPlugin)
            .add_plugins(bevy::asset::AssetPlugin::default())
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .init_asset::<Image>()
            .init_state::<GameState>();
        crate::testing::demo_content(&mut app).add_plugins(super::super::WorldPlugin);
        app.update();
        let mut roots = app.world_mut().query::<(Entity, &WorldRoot)>();
        let built: Vec<(Entity, usize)> = roots
            .iter(app.world())
            .map(|(entity, root)| (entity, root.0))
            .collect();
        assert_eq!(built.len(), 1);
        assert_eq!(built[0].1, 0);

        // The demo circuit's file edited (its name), and read again.
        let text = crate::testing::demo_file("circuits/bahia.ron");
        let files = [(
            "circuits/bahia.ron".to_string(),
            &*String::leak(text.replacen("name: \"Bahía GP\"", "name: \"Bahía GP 2\"", 1)),
        )];
        let edited = Circuits::parse(&files).unwrap();
        app.insert_resource(edited)
            .world_mut()
            .write_message(CircuitsReloaded(vec![0]));
        app.update();
        app.update();
        let rebuilt: Vec<(Entity, usize)> = roots
            .iter(app.world())
            .map(|(entity, root)| (entity, root.0))
            .collect();
        assert_eq!(rebuilt.len(), 1, "built again, once");
        assert_eq!(rebuilt[0].1, 0);
        assert_ne!(rebuilt[0].0, built[0].0, "a new one");
        assert!(app.world().resource::<Roadsides>().0.contains_key(&0));
        assert_eq!(app.world().resource::<Circuits>().at(0).name, "Bahía GP 2");

        // One that was not built is forgotten with nothing to do.
        app.world_mut().write_message(CircuitsReloaded(vec![3]));
        app.update();
        let kept: Vec<Entity> = roots.iter(app.world()).map(|(entity, _)| entity).collect();
        assert_eq!(kept, [rebuilt[0].0], "the one chosen stays");
    }
}
