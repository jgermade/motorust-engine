//! Mandos en macOS con GameController, el framework de Apple: el que mejor
//! conoce los mandos de PlayStation (DualSense, DualShock 4), Xbox, Switch
//! Pro y MFi. macOS pone el DualSense en un modo en el que gilrs lo ve
//! conectado pero no le llega ni un botón; con GameController sí.
//!
//! Cada fotograma se mira qué mandos hay y cómo están sus botones y sus
//! sticks, y lo que cambia se lleva a Bevy como si viniera de gilrs. Los
//! mandos que lee GameController no los cuenta gilrs ([`ClaimedPads`]).

use core::ffi::c_float;

use bevy::input::gamepad::{
    GamepadAxis, GamepadButton, GamepadConnection, GamepadConnectionEvent,
    RawGamepadAxisChangedEvent, RawGamepadButtonChangedEvent, RawGamepadEvent,
};
use bevy::prelude::*;
use objc2::rc::Retained;
use objc2_game_controller::{
    GCController, GCControllerButtonInput, GCControllerDirectionPad, GCDevice,
    GCDualSenseAdaptiveTrigger, GCDualSenseAdaptiveTriggerMode,
    GCDualSenseAdaptiveTriggerPositionalAmplitudes, GCDualSenseGamepad, GCExtendedGamepad,
};

use super::hid::{DeviceId, DualSenses};
use super::reports::{Held, Pairing};
use super::triggers::{Keeper, Mode, TriggerEffect, Why, bike_effects};
use super::{ActiveController, ClaimedPads, vibration_zones};
use crate::bike::{BikeState, CollisionImpact, LocalPlayer, Player};
use crate::lobby::{ControllerBinding, LocalPlayersConfig};
use crate::menu::GameState;
use crate::pause::Pause;
use crate::welcome::GameMode;

/// Los botones, en el orden en que se leen: con los nombres de Bevy, que son
/// los de su sitio en el mando (A, abajo; B, a la derecha...).
const BUTTONS: [GamepadButton; 17] = [
    GamepadButton::South,
    GamepadButton::East,
    GamepadButton::West,
    GamepadButton::North,
    GamepadButton::LeftTrigger,
    GamepadButton::RightTrigger,
    GamepadButton::LeftTrigger2,
    GamepadButton::RightTrigger2,
    GamepadButton::Start,
    GamepadButton::Select,
    GamepadButton::Mode,
    GamepadButton::LeftThumb,
    GamepadButton::RightThumb,
    GamepadButton::DPadUp,
    GamepadButton::DPadDown,
    GamepadButton::DPadLeft,
    GamepadButton::DPadRight,
];
const AXES: [GamepadAxis; 4] = [
    GamepadAxis::LeftStickX,
    GamepadAxis::LeftStickY,
    GamepadAxis::RightStickX,
    GamepadAxis::RightStickY,
];
/// Cambios más pequeños que esto no se mandan.
const CHANGE: f32 = 1e-3;

/// The two adaptive triggers of a connected DualSense, each kept at the
/// effect it should have (see [`Keeper`]): set in the controller's own
/// reports ([`DualSenses`]) or, where they cannot be read, by GameController,
/// that some versions of macOS take no notice of.
struct DualSenseTriggers {
    left: Trigger,
    right: Trigger,
}

struct Trigger {
    trigger: Retained<GCDualSenseAdaptiveTrigger>,
    keeper: Keeper,
}

impl Trigger {
    fn new(trigger: Retained<GCDualSenseAdaptiveTrigger>) -> Self {
        let keeper = Keeper::default();
        Self { trigger, keeper }
    }

    /// The mode GameController says it is in.
    fn mode(&self) -> Mode {
        // SAFETY: GameController, from the main thread.
        match unsafe { self.trigger.mode() } {
            GCDualSenseAdaptiveTriggerMode::Off => Mode::Off,
            GCDualSenseAdaptiveTriggerMode::Feedback => Mode::Feedback,
            GCDualSenseAdaptiveTriggerMode::Weapon => Mode::Weapon,
            GCDualSenseAdaptiveTriggerMode::Vibration => Mode::Vibration,
            GCDualSenseAdaptiveTriggerMode::SlopeFeedback => Mode::SlopeFeedback,
            _ => Mode::Unknown,
        }
    }

    /// `target`, if the trigger, in the mode `has`, is to be given it (`dt`:
    /// since the frame before, s).
    fn due(
        &mut self,
        target: TriggerEffect,
        has: Mode,
        dt: f32,
        which: &str,
    ) -> Option<TriggerEffect> {
        let answered = self.keeper.answers;
        let why = self.keeper.step(target, has, dt);
        if self.keeper.answers && !answered {
            info!("DualSense: the {which} trigger says it has its effect ({has:?})");
        }
        let why = why?;
        if why == Why::Lost && self.keeper.lost <= LOSSES_TOLD {
            info!(
                "DualSense: the {which} trigger had lost its effect (in {has:?}, wanted {:?}); \
                 sent again ({})",
                target.mode(),
                self.keeper.lost,
            );
        }
        Some(target)
    }
}

/// How many times, at most, a trigger's losing its effect is told in the log.
const LOSSES_TOLD: u32 = 5;

impl DualSenseTriggers {
    /// By GameController.
    fn update(&mut self, (left, right): (TriggerEffect, TriggerEffect), dt: f32) {
        for (trigger, target, which) in [
            (&mut self.left, left, "left"),
            (&mut self.right, right, "right"),
        ] {
            let has = trigger.mode();
            if let Some(effect) = trigger.due(target, has, dt, which) {
                // SAFETY: GameController, from the main thread.
                unsafe { apply_effect(&trigger.trigger, effect) };
            }
        }
    }

    /// In the reports of `device`, one of `all`.
    fn tell(
        &mut self,
        (left, right): (TriggerEffect, TriggerEffect),
        dt: f32,
        all: &DualSenses,
        device: DeviceId,
    ) {
        let Some(said) = all.said(device) else {
            return;
        };
        // (A slope is told zone by zone, and said to be feedback.)
        let has = |mode: Mode, target: TriggerEffect| match (mode, target.mode()) {
            (Mode::Feedback, Mode::SlopeFeedback) => Mode::SlopeFeedback,
            _ => mode,
        };
        let left = self.left.due(left, has(said.modes.0, left), dt, "left");
        let right = (self.right).due(right, has(said.modes.1, right), dt, "right");
        if left.is_some() || right.is_some() {
            all.tell(device, left, right);
        }
    }

    /// Both free at once, whatever they had.
    fn turn_off(&mut self) {
        for held in [&mut self.left, &mut self.right] {
            // SAFETY: GameController, from the main thread.
            unsafe { held.trigger.setModeOff() };
            held.keeper = Keeper::default();
        }
    }
}

/// `controller`'s adaptive triggers, if it is a DualSense: by its extended
/// profile or, where the system gives it a plain one, its physical one.
fn dualsense(
    controller: &GCController,
    extended: Retained<GCExtendedGamepad>,
) -> Option<DualSenseTriggers> {
    let found = extended
        .downcast::<GCDualSenseGamepad>()
        .ok()
        // SAFETY: GameController, from the main thread.
        .or_else(|| unsafe { controller.physicalInputProfile() }.downcast().ok());
    let Some(pad) = found else {
        // SAFETY: as above.
        let category = unsafe { controller.productCategory() };
        info!("Without adaptive triggers: macOS calls it \"{category}\"");
        return None;
    };
    info!("DualSense detectado con gatillos adaptativos");
    // SAFETY: as above.
    let (left, right) = unsafe { (pad.leftTrigger(), pad.rightTrigger()) };
    Some(DualSenseTriggers {
        left: Trigger::new(left),
        right: Trigger::new(right),
    })
}

/// Applies an effect to a DualSense adaptive trigger.
unsafe fn apply_effect(trigger: &GCDualSenseAdaptiveTrigger, effect: TriggerEffect) {
    match effect {
        TriggerEffect::Off => {
            unsafe { trigger.setModeOff() };
        }
        TriggerEffect::Feedback {
            start_position,
            resistive_strength,
        } => unsafe {
            trigger.setModeFeedbackWithStartPosition_resistiveStrength(
                start_position.clamp(0.0, 1.0) as c_float,
                resistive_strength.clamp(0.0, 1.0) as c_float,
            );
        },
        TriggerEffect::SlopeFeedback {
            start_position,
            end_position,
            start_strength,
            end_strength,
        } => {
            let start = start_position.clamp(0.0, 1.0);
            let end = end_position.clamp(start, 1.0);
            unsafe {
                trigger
                    .setModeSlopeFeedbackWithStartPosition_endPosition_startStrength_endStrength(
                        start as c_float,
                        end as c_float,
                        start_strength.clamp(0.0, 1.0) as c_float,
                        end_strength.clamp(0.0, 1.0) as c_float,
                    );
            }
        }
        TriggerEffect::Vibration {
            start_position,
            amplitude,
            frequency,
        } => unsafe {
            // Only from `start_position` on: vibrating at rest, the trigger
            // would read as pressed (see `vibration_zones`).
            let amp = amplitude.clamp(0.0, 1.0) as c_float;
            let freq = frequency.clamp(0.0, 1.0) as c_float;
            let amplitudes = GCDualSenseAdaptiveTriggerPositionalAmplitudes {
                values: vibration_zones(start_position, amp),
            };
            trigger.setModeVibrationWithAmplitudes_frequency(amplitudes, freq);
        },
        TriggerEffect::Weapon {
            start_position,
            end_position,
            resistive_strength,
        } => {
            let start = start_position.clamp(0.0, 1.0);
            let end = end_position.clamp(start, 1.0);
            unsafe {
                trigger.setModeWeaponWithStartPosition_endPosition_resistiveStrength(
                    start as c_float,
                    end as c_float,
                    resistive_strength.clamp(0.0, 1.0) as c_float,
                );
            }
        }
    }
}

/// Los mandos que lee GameController. Solo se puede tocar desde el hilo
/// principal, así que va como recurso no `Send`.
pub struct ApplePads {
    pads: Vec<Pad>,
    /// The DualSenses' own reports, and which of them is each pad.
    dualsenses: Option<DualSenses>,
    pairing: Pairing<Entity, DeviceId>,
}

impl Default for ApplePads {
    fn default() -> Self {
        Self {
            pads: Vec::new(),
            dualsenses: DualSenses::new(),
            pairing: Pairing::default(),
        }
    }
}

impl Drop for ApplePads {
    fn drop(&mut self) {
        for pad in &mut self.pads {
            let Some(ds) = &mut pad.dualsense else {
                continue;
            };
            match &self.dualsenses {
                Some(all) => {
                    let off = Some(TriggerEffect::Off);
                    if let Some(device) = self.pairing.of(pad.entity) {
                        all.tell(device, off, off);
                    }
                }
                None => ds.turn_off(),
            }
        }
    }
}

struct Pad {
    controller: Retained<GCController>,
    entity: Entity,
    name: String,
    buttons: [f32; BUTTONS.len()],
    axes: [f32; AXES.len()],
    dualsense: Option<DualSenseTriggers>,
}

impl Pad {
    /// How its sticks and triggers are.
    fn held(&self) -> Held {
        let [lx, ly, rx, ry] = self.axes;
        let pulled = |trigger| {
            let at = BUTTONS.iter().position(|&button| button == trigger);
            at.map_or(0.0, |at| self.buttons[at])
        };
        let (left, right) = (GamepadButton::LeftTrigger2, GamepadButton::RightTrigger2);
        [lx, ly, rx, ry, pulled(left), pulled(right)]
    }
}

/// Los mensajes de los mandos, como los manda `bevy::gilrs`.
#[derive(bevy::ecs::system::SystemParam)]
pub struct PadMessages<'w> {
    events: MessageWriter<'w, RawGamepadEvent>,
    connections: MessageWriter<'w, GamepadConnectionEvent>,
    buttons: MessageWriter<'w, RawGamepadButtonChangedEvent>,
    axes: MessageWriter<'w, RawGamepadAxisChangedEvent>,
}

impl PadMessages<'_> {
    fn connection(&mut self, event: GamepadConnectionEvent) {
        self.events.write(event.clone().into());
        self.connections.write(event);
    }
}

/// Mira qué mandos hay y lleva a Bevy lo que ha cambiado en cada uno.
pub fn read_apple_pads(
    mut apple: NonSendMut<ApplePads>,
    mut names: ResMut<ClaimedPads>,
    mut commands: Commands,
    mut messages: PadMessages,
) {
    // SAFETY: GameController se usa desde el hilo principal (el recurso no
    // es `Send`, así que Bevy corre este sistema en él).
    let controllers = unsafe { GCController::controllers() };
    let same = |a: &Retained<GCController>, b: &Retained<GCController>| {
        Retained::as_ptr(a) == Retained::as_ptr(b)
    };

    // Los que se han desconectado.
    apple.pads.retain(|pad| {
        let still = controllers.iter().any(|c| same(&c, &pad.controller));
        if !still {
            info!("Mando desconectado: {}", pad.name);
            if let Some(ds) = &pad.dualsense {
                unsafe {
                    ds.left.trigger.setModeOff();
                    ds.right.trigger.setModeOff();
                }
            }
            messages.connection(GamepadConnectionEvent::new(
                pad.entity,
                GamepadConnection::Disconnected,
            ));
            commands.entity(pad.entity).despawn();
        }
        still
    });

    // Los nuevos, si son mandos completos (con dos sticks y gatillos).
    for controller in controllers.iter() {
        if apple
            .pads
            .iter()
            .any(|pad| same(&pad.controller, &controller))
        {
            continue;
        }
        // SAFETY: como arriba.
        let Some(extended) = (unsafe { controller.extendedGamepad() }) else {
            continue;
        };
        let dualsense = dualsense(&controller, extended);
        let name = unsafe { controller.vendorName() }
            .map_or_else(|| "Mando".to_string(), |name| name.to_string());
        info!("Mando: {name} (leído con GameController de macOS)");
        let entity = commands.spawn_empty().id();
        messages.connection(GamepadConnectionEvent::new(
            entity,
            GamepadConnection::Connected {
                name: name.clone(),
                vendor_id: None,
                product_id: None,
            },
        ));
        apple.pads.push(Pad {
            controller,
            entity,
            name,
            buttons: [0.0; BUTTONS.len()],
            axes: [0.0; AXES.len()],
            dualsense,
        });
    }

    // Lo que ha cambiado en cada uno.
    for pad in &mut apple.pads {
        // SAFETY: como arriba.
        let Some(gamepad) = (unsafe { pad.controller.extendedGamepad() }) else {
            continue;
        };
        for ((&button, last), now) in BUTTONS.iter().zip(&mut pad.buttons).zip(buttons(&gamepad)) {
            if (now - *last).abs() > CHANGE {
                *last = now;
                let event = RawGamepadButtonChangedEvent::new(pad.entity, button, now);
                messages.events.write(event.into());
                messages.buttons.write(event);
            }
        }
        for ((&axis, last), now) in AXES.iter().zip(&mut pad.axes).zip(axes(&gamepad)) {
            if (now - *last).abs() > CHANGE {
                *last = now;
                let event = RawGamepadAxisChangedEvent::new(pad.entity, axis, now);
                messages.events.write(event.into());
                messages.axes.write(event);
            }
        }
    }

    let current: Vec<(Entity, String)> = apple
        .pads
        .iter()
        .map(|pad| (pad.entity, pad.name.clone()))
        .collect();
    if names.0 != current {
        names.0 = current;
    }
}

/// Cómo están los botones, en el orden de [`BUTTONS`] (de 0 a 1; los
/// gatillos, según lo que se aprieten).
fn buttons(gamepad: &GCExtendedGamepad) -> [f32; BUTTONS.len()] {
    let value = |button: Retained<GCControllerButtonInput>| unsafe { button.value() };
    let optional = |button: Option<Retained<GCControllerButtonInput>>| button.map_or(0.0, value);
    // SAFETY: GameController desde el hilo principal.
    unsafe {
        let dpad: Retained<GCControllerDirectionPad> = gamepad.dpad();
        let dpad_val = |b: Retained<GCControllerButtonInput>| {
            if b.isPressed() { 1.0 } else { 0.0 }
        };
        [
            value(gamepad.buttonA()),
            value(gamepad.buttonB()),
            value(gamepad.buttonX()),
            value(gamepad.buttonY()),
            value(gamepad.leftShoulder()),
            value(gamepad.rightShoulder()),
            value(gamepad.leftTrigger()),
            value(gamepad.rightTrigger()),
            value(gamepad.buttonMenu()),
            optional(gamepad.buttonOptions()),
            optional(gamepad.buttonHome()),
            optional(gamepad.leftThumbstickButton()),
            optional(gamepad.rightThumbstickButton()),
            dpad_val(dpad.up()),
            dpad_val(dpad.down()),
            dpad_val(dpad.left()),
            dpad_val(dpad.right()),
        ]
    }
}

/// Cómo están los sticks, en el orden de [`AXES`] (de -1 a 1, arriba
/// positivo, como en Bevy).
fn axes(gamepad: &GCExtendedGamepad) -> [f32; AXES.len()] {
    // SAFETY: GameController desde el hilo principal.
    unsafe {
        let (left, right) = (gamepad.leftThumbstick(), gamepad.rightThumbstick());
        [
            left.xAxis().value(),
            left.yAxis().value(),
            right.xAxis().value(),
            right.yAxis().value(),
        ]
    }
}

/// Updates DualSense adaptive triggers based on the current race state.
#[allow(clippy::too_many_arguments)]
pub fn update_dualsense_triggers(
    mut apple: NonSendMut<ApplePads>,
    time: Res<Time<Real>>,
    game_state: Option<Res<State<GameState>>>,
    pause: Option<Res<Pause>>,
    game_mode: Option<Res<GameMode>>,
    local_players: Option<Res<LocalPlayersConfig>>,
    active_controller: Option<Res<ActiveController>>,
    p1_bike: Query<(&BikeState, Option<&CollisionImpact>), With<Player>>,
    other_bikes: Query<(&BikeState, Option<&CollisionImpact>, &LocalPlayer), Without<Player>>,
) {
    let free = (TriggerEffect::Off, TriggerEffect::Off);
    let racing = game_state.is_some_and(|s| *s.get() == GameState::Race)
        && !pause.is_some_and(|p| p.is_open());
    let split = game_mode.is_some_and(|m| *m == GameMode::SplitScreen);
    let first = p1_bike.iter().next().map(|(s, i)| bike_effects(s, i));
    let second = (other_bikes.iter())
        .find(|(_, _, local)| local.0 == 1)
        .map(|(s, i, _)| bike_effects(s, i));
    // With one player, only the controller in use feels the bike.
    let rides = |pad: Entity| {
        let bound = Some(ControllerBinding::Gamepad(pad));
        if !racing {
            None
        } else if !split {
            let active = active_controller.as_ref().and_then(|ac| ac.gamepad);
            first.filter(|_| active == Some(pad))
        } else if local_players.as_ref().is_some_and(|l| l.p1 == bound) {
            first
        } else if local_players.as_ref().is_some_and(|l| l.p2 == bound) {
            second
        } else {
            None
        }
    };
    let dt = time.delta_secs();
    let ApplePads {
        pads,
        dualsenses,
        pairing,
    } = &mut *apple;
    if let Some(all) = dualsenses {
        let held: Vec<_> = (pads.iter())
            .filter(|pad| pad.dualsense.is_some())
            .map(|pad| (pad.entity, pad.held()))
            .collect();
        pairing.look(&held, &all.held(), dt);
    }
    for pad in pads {
        let Some(ds) = &mut pad.dualsense else {
            continue;
        };
        let effects = rides(pad.entity).unwrap_or(free);
        match dualsenses {
            Some(all) => {
                if let Some(device) = pairing.of(pad.entity) {
                    ds.tell(effects, dt, all, device);
                }
            }
            None => ds.update(effects, dt),
        }
    }
}
