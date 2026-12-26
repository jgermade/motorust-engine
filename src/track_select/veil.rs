//! The veil over the view of the tracks menu while the circuit chosen comes:
//! a sheet of the colours of its sky, drawn at once as it is chosen, under
//! the menu's card, and lifted once the circuit is there whole and its
//! shaders are ready. Without it, its houses, trees and props came one after
//! another before one's eyes: as they were put in the world, and, all of
//! them there, as the pipelines each is drawn with were compiled.

use bevy::camera::visibility::NoCpuCulling;
use bevy::prelude::*;

use crate::camera::CameraPlayer;
use crate::camera::warm_up::{Pipelines, WarmUp};
use crate::circuits::{Circuits, CurrentCircuit};
use crate::menu::GameState;
use crate::world::CircuitLoading;
use crate::world::scenery::SkyStyle;
use crate::world::sky::Palette;

/// How long the veil takes to lift (s).
const LIFTS: f32 = 0.35;
/// The longest step (s) one frame counts for: those the circuit is put in
/// the world in are long, and the veil would be gone in one.
const MAX_STEP: f32 = 0.05;

/// The veil: over which circuit, how thick (1, nothing is seen through it;
/// 0, it is not there), and, the circuit there behind it, its shaders being
/// made ready.
#[derive(Component)]
pub struct Veil {
    of: usize,
    thickness: f32,
    warm: Option<WarmUp>,
}

impl Veil {
    /// The veil as the menu opens on circuit `of`: over it if it is still
    /// on its way.
    fn over(of: usize, loading: bool) -> Self {
        Self {
            of,
            thickness: if loading { 1.0 } else { 0.0 },
            warm: None,
        }
    }

    /// A frame of `dt` s later, `chosen` the circuit chosen, `loading` if it
    /// is on its way, `ready` telling, once it is there, whether its shaders
    /// are.
    fn step(
        &mut self,
        dt: f32,
        chosen: usize,
        loading: bool,
        ready: impl FnOnce(&mut WarmUp) -> bool,
    ) {
        if chosen != self.of || loading {
            *self = Self::over(chosen, true);
            return;
        }
        if self.thickness >= 1.0 && !ready(self.warm.get_or_insert_with(WarmUp::of_a_look)) {
            return;
        }
        self.warm = None;
        self.thickness = (self.thickness - dt.min(MAX_STEP) / LIFTS).max(0.0);
    }

    /// Whether the camera is to see all of the circuit behind it, wherever
    /// it looks, for all its shaders to be made ready (see
    /// [`crate::camera::warm_up`]).
    fn sees_all(&self) -> bool {
        self.warm.is_some()
    }
}

/// The colours of the veil over a circuit under `sky`.
fn colors(sky: SkyStyle, thickness: f32) -> BackgroundGradient {
    // As it eases off, not at the same pace all along.
    let alpha = thickness * thickness * (3.0 - 2.0 * thickness);
    let [top, middle, bottom] = Palette::of(sky)
        .veil()
        .map(|color| color.with_alpha(color.alpha() * alpha));
    BackgroundGradient::from(LinearGradient {
        angle: LinearGradient::TO_BOTTOM,
        stops: vec![
            ColorStop::percent(top, 0.0),
            ColorStop::percent(middle, 45.0),
            ColorStop::percent(bottom, 75.0),
        ],
        ..default()
    })
}

pub(super) fn hang(
    mut commands: Commands,
    choice: Res<CurrentCircuit>,
    circuits: Res<Circuits>,
    loading: Res<CircuitLoading>,
) {
    let veil = Veil::over(choice.0, loading.0);
    let colors = colors(circuits.get(*choice).scenery.sky, veil.thickness);
    commands.spawn((
        DespawnOnExit(GameState::Tracks),
        veil,
        colors,
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            ..default()
        },
        // Under the rest of the screen.
        GlobalZIndex(-1),
    ));
}

/// Draws the veil as another circuit is chosen, and lifts it as it comes.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    mut commands: Commands,
    real: Res<Time<Real>>,
    choice: Res<CurrentCircuit>,
    circuits: Res<Circuits>,
    loading: Res<CircuitLoading>,
    pipelines: Option<Res<Pipelines>>,
    veil: Single<(&mut Veil, &mut BackgroundGradient)>,
    cameras: Query<(Entity, Has<NoCpuCulling>), With<CameraPlayer>>,
) {
    let (mut veil, mut gradient) = veil.into_inner();
    let (of, thickness) = (veil.of, veil.thickness);
    let count = pipelines
        .map(|pipelines| pipelines.read())
        .unwrap_or_default();
    let dt = real.delta_secs();
    veil.step(dt, choice.0, loading.0, |warm| warm.step(dt, count));
    if (of, thickness) != (veil.of, veil.thickness) {
        *gradient = colors(circuits.get(*choice).scenery.sky, veil.thickness);
    }
    for (camera, seeing_all) in &cameras {
        if veil.sees_all() && !seeing_all {
            commands.entity(camera).insert(NoCpuCulling);
        } else if !veil.sees_all() && seeing_all {
            commands.entity(camera).remove::<NoCpuCulling>();
        }
    }
}

/// Going on from the menu, the camera sees only what it looks at again.
pub(super) fn take_away(
    mut commands: Commands,
    cameras: Query<Entity, (With<CameraPlayer>, With<NoCpuCulling>)>,
) {
    for camera in &cameras {
        commands.entity(camera).remove::<NoCpuCulling>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 60.0;

    #[test]
    fn it_covers_the_view_till_the_circuit_is_there_and_ready() {
        let mut veil = Veil::over(0, false);
        veil.step(FRAME, 0, false, |_| unreachable!("there is no veil"));
        assert_eq!(veil.thickness, 0.0);
        // Another one chosen: covered at once, and as long as it takes.
        veil.step(FRAME, 1, false, |_| unreachable!("not there yet"));
        assert_eq!(veil.thickness, 1.0);
        for _ in 0..100 {
            veil.step(FRAME, 1, true, |_| unreachable!("not there yet"));
            assert_eq!(veil.thickness, 1.0);
        }
        // There, its shaders not ready.
        for _ in 0..5 {
            veil.step(FRAME, 1, false, |_| false);
            assert!(veil.sees_all());
            assert_eq!(veil.thickness, 1.0);
        }
        // Ready: it lifts, little by little, however long a frame takes.
        veil.step(0.5, 1, false, |_| true);
        assert!(!veil.sees_all());
        assert!(veil.thickness > 0.5 && veil.thickness < 1.0);
        for _ in 0..(LIFTS / FRAME).ceil() as usize {
            veil.step(FRAME, 1, false, |_| unreachable!("ready already"));
        }
        assert_eq!(veil.thickness, 0.0);
    }

    #[test]
    fn a_circuit_there_already_is_seen_in_a_moment() {
        let mut veil = Veil::over(0, false);
        veil.step(FRAME, 1, false, |_| false);
        let ready = crate::camera::warm_up::Count::default();
        let frames = (0..200)
            .position(|_| {
                veil.step(FRAME, 1, false, |warm| warm.step(FRAME, ready));
                veil.thickness < 1.0
            })
            .expect("it lifts");
        assert!(frames as f32 * FRAME < 0.25, "{frames}");
    }
}
