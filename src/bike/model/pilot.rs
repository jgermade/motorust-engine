//! Los pilotos de Meshy: cada uno, una malla con esqueleto de Mixamo (cadera,
//! tres vértebras, cuello, cabeza y brazos y piernas de tres tramos) que se
//! coloca en postura de carrera cada fotograma.
//!
//! La postura se calcula a partir del esqueleto en reposo (de pie):
//!
//! - La cadera va sobre el asiento, se descuelga en las curvas y se mueve con
//!   la inercia.
//! - La espalda se dobla hacia delante sobre el depósito (menos al frenar o
//!   ir despacio, y más en los caballitos) y el cuello y la cabeza se levantan
//!   para mirar al frente.
//! - La cabeza no sigue al tronco: gira sobre el cuello hacia donde va la moto
//!   y se endereza para llevar la vista más cerca del horizonte.
//! - Brazos y piernas usan cinemática inversa de dos tramos: las manos van a
//!   los puños, que giran con la dirección, y los pies a las estriberas; en las
//!   curvas, la rodilla de dentro sale hacia el suelo.

use bevy::{
    camera::visibility::DynamicSkinnedMeshBounds,
    mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    prelude::*,
};

use super::imported::{self, Joint, Model};
use super::{ChassisRig, Design, Geometry};
use crate::bike::stunts::{self, Spin, Trick};
use crate::bike::{BikeInput, BikeState, BikeTuning};
use crate::geometry::{approach, smoothstep};

/// Cuánto se inclina la pelvis hacia delante sobre el asiento (rad).
const PELVIS_PITCH: f32 = 0.9;
/// Cuánto se dobla cada vértebra hacia delante, de abajo arriba (rad).
const SPINE_BEND: [f32; 3] = [0.2, 0.17, 0.12];
/// Cuánto se levantan el cuello y la cabeza para mirar al frente (rad).
const NECK_LIFT: f32 = 0.6;
const HEAD_LIFT: f32 = 0.5;
/// Qué parte del giro de la cabeza hace el cuello, y cuánto se acerca el
/// cuello a la postura de la cabeza en vez de a la del tronco.
const NECK_TURN: f32 = 0.35;
const NECK_FOLLOW: f32 = 0.5;
/// Qué parte de la espalda se endereza al incorporarse, y cuánto más se
/// dobla al agacharse del todo en las rectas.
const SIT_UP: f32 = 0.45;
const TUCK: f32 = 0.35;
/// Lo más que se dobla la espalda para llegar a los puños (1 es agachado) y
/// lo que les falta a los brazos para ir estirados del todo (m).
const MAX_BEND: f32 = 1.8;
const REACH_MARGIN: f32 = 0.01;
/// Cuánto se desplaza la cadera hacia dentro de la curva (m) y cuánto se
/// tumba el tronco hacia ese lado (rad), con la moto tumbada del todo.
const HANG_OFF: f32 = 0.21;
const HANG_OFF_LEAN: f32 = 0.34;
/// Torsión del tronco hacia dentro de la curva, con la moto tumbada del todo
/// (rad): el hombro de fuera se adelanta hacia su puño.
const HANG_OFF_TWIST: f32 = 0.5;
/// Giro de la rodilla de dentro hacia fuera, con la moto tumbada del todo (rad).
const KNEE_OUT: f32 = 1.1;
/// Hacia dónde apuntan los dedos de la mano derecha al agarrar el puño
/// (la izquierda es su reflejo): hacia delante, algo hacia abajo y hacia
/// dentro, con la palma encima del puño.
const FINGERS: Vec3 = Vec3::new(-0.2, -0.5, -1.0);
/// De la muñeca al centro de la palma (m) y altura de la palma sobre el eje
/// del puño.
const PALM_FROM_WRIST: f32 = 0.07;
/// Off the bike, how far a relaxed hand bends in at the wrist (the tangent of
/// the angle).
const RELAXED_WRIST: f32 = 0.9;
const PALM_ABOVE_GRIP: f32 = 0.03;
/// La inercia desplaza la cadera (m por cada m/s²) entre estos topes.
const SURGE_PER_ACCEL: f32 = 0.003;
const SURGE: (f32, f32) = (-0.05, 0.035);
const CRUISING_SPEED: f32 = 8.0;
const POSE_RESPONSE: f32 = 6.0;

/// Índices de los huesos que mueve la postura.
#[derive(Clone, Debug)]
pub(super) struct Bones {
    hips: usize,
    spine: [usize; 3],
    neck: usize,
    head: usize,
    /// Brazo, antebrazo y mano; derecho e izquierdo.
    arms: [[usize; 3]; 2],
    /// Muslo, pierna, pie y puntera; derecha e izquierda.
    legs: [[usize; 4]; 2],
}

/// Esqueleto en reposo y lo que hace falta para posarlo.
#[derive(Clone)]
pub(super) struct Skeleton {
    joints: Vec<Joint>,
    bones: Bones,
    /// Por hueso: posición respecto a su padre y giro respecto a él, en reposo.
    offsets: Vec<Vec3>,
    local_rotations: Vec<Quat>,
}

impl Skeleton {
    fn new(joints: Vec<Joint>) -> Self {
        let find = |name: &str| {
            joints
                .iter()
                .position(|j| j.name == name)
                .unwrap_or_else(|| panic!("al esqueleto le falta {name}"))
        };
        let side = |s: &str| {
            (
                [
                    find(&format!("{s}Arm")),
                    find(&format!("{s}ForeArm")),
                    find(&format!("{s}Hand")),
                ],
                [
                    find(&format!("{s}UpLeg")),
                    find(&format!("{s}Leg")),
                    find(&format!("{s}Foot")),
                    find(&format!("{s}ToeBase")),
                ],
            )
        };
        let ((right_arm, right_leg), (left_arm, left_leg)) = (side("Right"), side("Left"));
        let bones = Bones {
            hips: find("Hips"),
            spine: [find("Spine"), find("Spine1"), find("Spine2")],
            neck: find("Neck"),
            head: find("Head"),
            arms: [right_arm, left_arm],
            legs: [right_leg, left_leg],
        };
        let (offsets, local_rotations) = joints
            .iter()
            .map(|joint| match joint.parent {
                Some(p) => {
                    let parent = &joints[p];
                    let inverse = parent.rotation.inverse();
                    (
                        inverse * (joint.position - parent.position),
                        inverse * joint.rotation,
                    )
                }
                None => (joint.position, joint.rotation),
            })
            .unzip();
        Self {
            joints,
            bones,
            offsets,
            local_rotations,
        }
    }

    /// Inversas de la postura de reposo de cada hueso.
    fn inverse_bindposes(&self) -> SkinnedMeshInverseBindposes {
        self.joints
            .iter()
            .map(|j| {
                Transform::from_translation(j.position)
                    .with_rotation(j.rotation)
                    .to_matrix()
                    .inverse()
            })
            .collect::<Vec<_>>()
            .into()
    }
}

/// Malla, material y esqueleto del piloto de una moto, compartidos por todas
/// las motos de ese modelo.
#[derive(Clone)]
pub(super) struct PilotBlueprint {
    mesh: Handle<Mesh>,
    material: Handle<StandardMaterial>,
    bindposes: Handle<SkinnedMeshInverseBindposes>,
    pub(super) skeleton: Skeleton,
}

impl PilotBlueprint {
    pub(super) fn new(world: &mut World, model: &Model) -> Self {
        let mut pack = imported::read(model.pilot());
        let skeleton = Skeleton::new(pack.skeleton);
        let mesh = pack
            .meshes
            .pop()
            .expect("el paquete del piloto tiene su malla")
            .mesh
            .with_generated_skinned_mesh_bounds()
            .expect("la malla del piloto tiene huesos");
        let texture = imported::texture(model.pilot_color(), true);
        let texture = world.resource_mut::<Assets<Image>>().add(texture);
        let material = world
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial {
                base_color_texture: Some(texture),
                perceptual_roughness: 0.55,
                ..default()
            });
        let bindposes = world
            .resource_mut::<Assets<SkinnedMeshInverseBindposes>>()
            .add(skeleton.inverse_bindposes());
        let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh);
        Self {
            mesh,
            material,
            bindposes,
            skeleton,
        }
    }
}

/// A bike whose bars stand higher than its seat, a motocross one, is ridden
/// upright: how high over (or under) the seat they begin to count, and where
/// they do altogether (m).
const UPRIGHT_BARS: (f32, f32) = (0.0, 0.1);
/// Upright, the back is bent this much of the way.
const UPRIGHT_BEND: f32 = 0.55;
/// Upright, how much of the bend is taken off sitting up, braking or stopped:
/// on the grid, too, the rider leans over the bars.
const UPRIGHT_SIT_UP: f32 = 0.15;
/// Upright, how straight the leg with its foot on the ground is.
const STRAIGHT_LEG: f32 = 0.975;
/// Upright, how far behind the grips the hips are (m), as measured on
/// photographs of races: sat, stood on the pegs, and in a bend, up by the
/// tank.
const HIPS_BEHIND_SAT: f32 = 0.48;
const HIPS_BEHIND_STANDING: f32 = 0.58;
const HIPS_BEHIND_IN_A_BEND: f32 = 0.42;
/// The rider of an upright bike leans it under them, the body to the other
/// side a little, instead of hanging off it.
const LEANS_IT_UNDER: f32 = -0.3;
/// Standing on the pegs, how far up the hips go (m), and how much of it on
/// the ground, fast.
const STANDING: f32 = 0.24;
const STANDS_ON_THE_GROUND: f32 = 0.45;
/// How straight a leg gets, stood up: never locked.
const SOFT_LEG: f32 = 0.965;
/// The rider's body is no part of the bike: it hangs from it by the knees
/// and the elbows, as from a spring (rad/s, and how damped). So it sinks up
/// the face of a jump and as the bike lands, by this much at most (m), and
/// comes up off the seat over a brow and as the bike falls.
const BODY_SPRING: (f32, f32) = (11.5, 0.42);
const BODY_SINKS: f32 = 0.22;
const BODY_FLOATS: f32 = 0.12;
/// How much more the back bends for each metre the body sinks.
const SINKING_BENDS: f32 = 2.2;
/// How the body follows the bike's lean to a side: the same.
const SWAY_SPRING: (f32, f32) = (10.0, 0.5);
/// The bike pitches under its rider, who stays level: how much of its pitch
/// (rad, at most this) the body does not follow, and how fast (1/s).
const STAYS_LEVEL: f32 = 0.6;
const MOST_PITCHED: f32 = 0.55;
const LEVEL_RESPONSE: f32 = 7.0;
/// Turning over with the bike the rider draws in: how much further the back
/// bends, how far they are stood up, and how far the head goes ahead of the
/// turn (rad).
const DRAWN_IN_BENDS: f32 = 0.35;
const DRAWN_IN_STANDS: f32 = 0.3;
const HEAD_LEADS: f32 = 0.55;
/// How fast the rider stands up as the bike takes off, and sits.
const STAND_RESPONSE: f32 = 9.0;
/// How far the upper arms of the rider of an upright bike drop from the
/// shoulders (degrees under the horizontal), as measured on photographs of
/// races: stopped, sat, stood on the pegs, and leant into a bend the arm of
/// the outside, held up, and that of the inside, almost straight.
const ARM_DROPS_STOPPED: f32 = 38.0;
const ARM_DROPS_SAT: f32 = 40.0;
const ARM_DROPS_STANDING: f32 = 34.0;
const ARM_DROPS_IN_A_BEND: [f32; 2] = [10.0, 55.0];
/// The lean (rad) at which the rider is altogether as in a bend.
const IN_A_BEND: f32 = 0.8;
/// Where the foot of the inside of a bend goes, off its peg, on an upright
/// bike leant this much of the most: out and ahead of the hips (m), and how
/// high.
const FOOT_OUT: Vec3 = Vec3::new(0.36, 0.52, -0.36);
const FOOT_OUT_LEAN: (f32, f32) = (0.55, 0.9);

/// How upright a bike is ridden, from its bars: 0 bent over the tank, 1 sat
/// up behind them with the elbows out.
fn uprightness(geometry: &Geometry) -> f32 {
    smoothstep(
        UPRIGHT_BARS.0,
        UPRIGHT_BARS.1,
        geometry.grip.y - geometry.seat.y,
    )
}

/// How tall a bike is for its rider's legs, from 0 (a road bike) to 1.
fn tallness(seat: Vec3) -> f32 {
    ((seat.y - 0.97) / 0.13).clamp(0.0, 1.0)
}

/// Where the ankle goes, stopped, with the foot on the ground: on tiptoe and
/// nearer the bike on a tall one.
fn foot_on_the_ground(geometry: &Geometry) -> Vec3 {
    let tall = tallness(geometry.seat);
    Vec3::new(0.38 - 0.1 * tall, 0.19 + 0.06 * tall, geometry.seat.z)
}

/// How far into a bend an upright bike is, from its lean: 0 to 1.
fn into_a_bend(stance: &Stance) -> f32 {
    (stance.lean.abs() / IN_A_BEND).min(1.0)
}

/// How far back from the seat's place the hips of the rider of an upright
/// bike go, to be as far from its bars as they are in a race.
fn hips_back(stance: &Stance) -> f32 {
    let behind = HIPS_BEHIND_SAT
        .lerp(HIPS_BEHIND_STANDING, stance.stand)
        .lerp(
            HIPS_BEHIND_IN_A_BEND,
            into_a_bend(stance) * (1.0 - stance.stand),
        );
    (behind - stance.bars_ahead) * stance.upright * (1.0 - stance.down)
}

/// Where the foot of the inside of a bend (`side`, 1 the right) goes, off
/// its peg: ahead of the hips, up by the tank then.
fn foot_out(grip: Vec3, side: f32) -> Vec3 {
    FOOT_OUT * Vec3::new(side, 1.0, 1.0) + Vec3::Z * (grip.z + HIPS_BEHIND_IN_A_BEND)
}

/// How far the hips come down (m) for the foot to reach the ground.
fn foot_down_drop(stance: &Stance) -> f32 {
    (0.06 + 0.06 * tallness(stance.seat)) * stance.foot_down
}

/// How much of [`foot_down_drop`] the rider of an upright bike does not need
/// (m), standing with that leg almost straight, so as not to sink behind the
/// bars; from the hips' place and rotation with all of it.
fn hips_spared(skeleton: &Skeleton, stance: &Stance, position: &[Vec3], rotation: &[Quat]) -> f32 {
    let [thigh, shin, foot, _] = skeleton.bones.legs[0];
    let hips = skeleton.bones.hips;
    let to_hip = position[hips] + rotation[hips] * skeleton.offsets[thigh] - stance.pegs[0];
    let leg = STRAIGHT_LEG * (skeleton.offsets[shin].length() + skeleton.offsets[foot].length());
    let height = (leg * leg - to_hip.xz().length_squared()).max(0.0).sqrt();
    (height - to_hip.y).clamp(0.0, foot_down_drop(stance)) * stance.upright
}

/// How much too high the hips of the rider of an upright bike are (m) for
/// both feet to be on its pegs, the legs never quite straight.
fn hips_too_high(
    skeleton: &Skeleton,
    stance: &Stance,
    position: &[Vec3],
    rotation: &[Quat],
) -> f32 {
    if stance.upright == 0.0 || stance.down > 0.0 || stance.trick.is_some() {
        return 0.0;
    }
    let hips = skeleton.bones.hips;
    let over = |side: usize| {
        let [thigh, shin, foot, _] = skeleton.bones.legs[side];
        let to_hip = position[hips] + rotation[hips] * skeleton.offsets[thigh] - stance.pegs[side];
        let leg = skeleton.offsets[shin].length() + skeleton.offsets[foot].length();
        let straight = SOFT_LEG.lerp(STRAIGHT_LEG, stance.foot_down) * leg;
        let height = (straight * straight - to_hip.xz().length_squared()).max(0.0);
        (to_hip.y - height.sqrt()).max(0.0)
    };
    over(0).max(over(1)) * stance.upright
}

/// Which way the elbow of an arm (from its shoulder to its wrist, with its
/// two lengths) goes on an upright bike: out to its side, with the upper arm
/// dropping from the shoulder as it does in a race, to the eyes of who
/// watches it, however much the bike leans; or as near as the arm can.
fn elbow_out(shoulder: Vec3, wrist: Vec3, lengths: [f32; 2], stance: &Stance, side: f32) -> Vec3 {
    let bend = into_a_bend(stance);
    let inside = usize::from(stance.lean * side < 0.0);
    let drop = ARM_DROPS_SAT
        .lerp(ARM_DROPS_STANDING, stance.stand)
        .lerp(ARM_DROPS_IN_A_BEND[inside], bend)
        .lerp(ARM_DROPS_STOPPED, stance.foot_down);
    // The elbow can be anywhere on a circle round the line from the shoulder
    // to the wrist: where it is as high as wanted, on the outside.
    let up = Quat::from_rotation_z(-stance.lean) * Vec3::Y;
    let to_wrist = wrist - shoulder;
    let axis = to_wrist.normalize_or(Vec3::NEG_Z);
    let [upper, lower] = lengths;
    let reach = to_wrist.length().clamp(1e-3, upper + lower);
    let along = (upper * upper - lower * lower + reach * reach) / (2.0 * reach);
    let radius = (upper * upper - along * along).max(0.0).sqrt();
    let top = up.reject_from_normalized(axis).normalize_or(up);
    let outward = Vec3::new(side, 0.0, 0.5);
    let level = axis.cross(up).normalize_or(outward);
    let level = level * level.dot(outward).signum();
    let height = -upper * drop.to_radians().sin() - along * axis.dot(up);
    let cos = (height / (radius * top.dot(up)).max(1e-3)).clamp(-1.0, 1.0);
    top * cos + level * (1.0 - cos * cos).sqrt()
}

/// En la moto: los huesos de su piloto y su postura suavizada.
#[derive(Component)]
pub(super) struct Pilot {
    /// El diseño de la moto, que dice de qué piloto es el esqueleto.
    design: Design,
    joints: Vec<Entity>,
    hang: f32,
    sit_up: f32,
    tuck: f32,
    surge: f32,
    look: f32,
    foot_down: f32,
    /// Standing on the pegs, from 0 to 1.
    stand: f32,
    /// How fast `hang` changes (1/s), on an upright bike.
    swaying: f32,
    /// The bike's height as last drawn, and the body's own over it and how
    /// fast that changes (m, m/s; see [`BODY_SPRING`]).
    bike_height: Option<f32>,
    rise: f32,
    rising: f32,
    bike_climb: f32,
    /// How far the bike is pitched up under the rider (rad).
    pitched: f32,
    /// How drawn in the rider is, turning over (0 to 1).
    drawn_in: f32,
}

impl Pilot {
    /// The body goes on by itself as the bike goes up and down under it.
    fn ride_on(&mut self, height: f32, dt: f32) {
        let before = self.bike_height.replace(height);
        let went = height - before.unwrap_or(height);
        // (Put somewhere else, or paused.)
        if dt <= 0.0 || went.abs() > 2.0 {
            (self.rise, self.rising) = (0.0, 0.0);
            return;
        }
        let climb = went / dt;
        // In the bike's own frame, what it does the body does the other way.
        self.rising -= climb - self.bike_climb;
        self.bike_climb = climb;
        let (rate, damping) = BODY_SPRING;
        let mut left = dt.min(0.1);
        while left > 0.0 {
            let step = left.min(1.0 / 120.0);
            let back = rate * rate * self.rise + 2.0 * damping * rate * self.rising;
            self.rising -= back * step;
            self.rise += self.rising * step;
            left -= step;
        }
        let within = self.rise.clamp(-BODY_SINKS, BODY_FLOATS);
        if within != self.rise {
            self.rise = within;
            self.rising = 0.0;
        }
    }

    fn sway_to(&mut self, hang: f32, dt: f32) {
        let (rate, damping) = SWAY_SPRING;
        let mut left = dt.min(0.1);
        while left > 0.0 {
            let step = left.min(1.0 / 120.0);
            let pull = rate * rate * (hang - self.hang) - 2.0 * damping * rate * self.swaying;
            self.swaying += pull * step;
            self.hang += self.swaying * step;
            left -= step;
        }
    }
}

/// Crea los huesos (hijos de `body`, en el espacio de la moto) y la malla.
pub(super) fn spawn(
    commands: &mut Commands,
    bike: Entity,
    body: Entity,
    blueprint: &PilotBlueprint,
    design: Design,
) {
    let joints: Vec<Entity> = blueprint
        .skeleton
        .joints
        .iter()
        .map(|joint| {
            commands
                .spawn((
                    Transform::from_translation(joint.position).with_rotation(joint.rotation),
                    Visibility::default(),
                    ChildOf(body),
                ))
                .id()
        })
        .collect();
    commands.spawn((
        Mesh3d(blueprint.mesh.clone()),
        MeshMaterial3d(blueprint.material.clone()),
        SkinnedMesh {
            inverse_bindposes: blueprint.bindposes.clone(),
            joints: joints.clone(),
        },
        DynamicSkinnedMeshBounds,
        super::levels::BikeLevels::new(blueprint.mesh.clone()),
        Transform::default(),
        ChildOf(body),
    ));
    commands.entity(bike).insert(Pilot {
        design,
        joints,
        hang: 0.0,
        sit_up: 0.0,
        tuck: 0.0,
        surge: 0.0,
        look: 0.0,
        foot_down: 1.0,
        stand: 0.0,
        swaying: 0.0,
        bike_height: None,
        rise: 0.0,
        rising: 0.0,
        bike_climb: 0.0,
        pitched: 0.0,
        drawn_in: 0.0,
    });
}

/// Lo que decide la postura en un instante, en el espacio de la moto.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Stance {
    pub seat: Vec3,
    /// Puños derecho e izquierdo, ya girados con la dirección.
    pub grips: [Vec3; 2],
    /// Tobillos derecho e izquierdo, sobre las estriberas.
    pub pegs: [Vec3; 2],
    /// Descolgarse: de -1 (a la derecha) a 1 (a la izquierda).
    pub hang: f32,
    /// Incorporarse, de 0 a 1.
    pub sit_up: f32,
    /// Agacharse sobre el depósito, de 0 a 1.
    pub tuck: f32,
    /// Desplazamiento de la cadera por la inercia (+Z, hacia atrás).
    pub surge: f32,
    /// Caballito (rad): el piloto se echa sobre el manillar.
    pub wheelie: f32,
    /// Giro de la cabeza (rad), positivo hacia la izquierda.
    pub look: f32,
    /// Inclinación de la moto (rad), positiva hacia la izquierda.
    pub lean: f32,
    /// Bajar el pie al suelo en parado, de 0 a 1.
    pub foot_down: f32,
    /// How upright the bike is ridden (see [`uprightness`]).
    pub upright: f32,
    /// How far ahead of the seat's place the grips are (m).
    pub bars_ahead: f32,
    /// Standing on the pegs, from 0 to 1.
    pub stand: f32,
    /// Off the bike, from 0 to 1: the back straightens up over the hips, so
    /// the body lies flat once laid on its back.
    pub down: f32,
    /// How far the body is off its place, up or down (m, see
    /// [`BODY_SPRING`]).
    pub rise: f32,
    /// How far the bike is pitched up under the rider, who stays level (rad).
    pub pitched: f32,
    /// Drawn in, turning over with the bike (0 to 1); and how far the head
    /// goes back ahead of it (rad).
    pub drawn_in: f32,
    pub head_back: f32,
    pub trick: Option<InTrick>,
}

/// A trick the rider is `out` in (0 to 1), to one side (1 the left).
#[derive(Clone, Copy, Debug)]
pub(super) struct InTrick {
    pub trick: Trick,
    pub side: f32,
    pub out: f32,
}

/// Where a trick takes the body, in the bike's frame, all the way out in it.
struct Out {
    hips: Vec3,
    /// How far the back leans forward (rad), and how much of the usual lift
    /// of the head goes with it.
    leans: f32,
    lift: f32,
    /// Where each foot goes, right and left, what by, and which way its knee
    /// points then.
    feet: [Option<(Vec3, Vec3, Vec3)>; 2],
}

impl InTrick {
    fn pose(&self, stance: &Stance) -> Out {
        let grip = 0.5 * (stance.grips[0] + stance.grips[1]);
        let sides = [1.0f32, -1.0];
        match self.trick {
            // Flat out behind the bars, the arms straight.
            Trick::Stretch => {
                let hips = grip + Vec3::new(0.0, 0.2, 0.98);
                let feet = sides.map(|side| {
                    let foot = hips + Vec3::new(0.13 * side, 0.1, 0.8);
                    let by = hips + Vec3::new(0.3 * side, -0.35, 0.35);
                    Some((by, foot, Vec3::new(0.25 * side, -1.0, -0.2)))
                });
                Out {
                    hips,
                    leans: 1.35,
                    lift: 1.05,
                    feet,
                }
            }
            // Both legs up outside the arms, the heels together ahead of
            // the bars.
            Trick::HeelClick => {
                let hips = stance.seat.with_z(grip.z + 0.56) + Vec3::Y * 0.2;
                let feet = sides.map(|side| {
                    let foot = grip + Vec3::new(0.05 * side, 0.3, -0.22);
                    let by = grip + Vec3::new(0.75 * side, 0.1, 0.1);
                    Some((by, foot, Vec3::new(side, 0.55, 0.1)))
                });
                Out {
                    hips,
                    leans: 0.35,
                    lift: 0.4,
                    feet,
                }
            }
            // The leg of the other side over the back of the bike.
            Trick::LegOver => {
                let seat = stance.seat;
                let hips = Vec3::new(-0.17 * self.side, seat.y + 0.2, grip.z + 0.62);
                let feet = sides.map(|side| {
                    let foot = Vec3::new(-0.62 * self.side, seat.y - 0.12, seat.z + 0.5);
                    let by = Vec3::new(0.1 * self.side, seat.y + 0.9, seat.z + 1.0);
                    (side == self.side).then_some((
                        by,
                        foot,
                        Vec3::new(-0.3 * self.side, -0.6, -0.5),
                    ))
                });
                Out {
                    hips,
                    leans: 0.75,
                    lift: 0.55,
                    feet,
                }
            }
        }
    }
}

/// From `from` to `to` by way of `by`, `t` of the way.
fn by_way_of(from: Vec3, by: Vec3, to: Vec3, t: f32) -> Vec3 {
    from.lerp(by, t).lerp(by.lerp(to, t), t)
}

/// Postura de cada hueso (posición y giro en el espacio de la moto).
pub(super) fn pose(skeleton: &Skeleton, stance: &Stance) -> Vec<Transform> {
    let joints = &skeleton.joints;
    let bones = &skeleton.bones;
    let fingers = [1.0, -1.0].map(|side| (FINGERS * Vec3::new(side, 1.0, 1.0)).normalize());
    // La palma va sobre el puño y la muñeca, detrás de ella. Off the bike
    // there is no grip: the wrist goes where the hand reaches for.
    let wrists = [0, 1].map(|side| {
        let gripping = palm_target(stance.grips[side]) - fingers[side] * PALM_FROM_WRIST;
        gripping.lerp(stance.grips[side], stance.down)
    });

    // La espalda se dobla lo que pide la postura y, si así los brazos no
    // llegan a los puños (al incorporarse o al descolgarse), lo justo más.
    let sit_up = SIT_UP.lerp(UPRIGHT_SIT_UP, stance.upright * (1.0 - stance.down));
    let wanted = ((1.0 - sit_up * stance.sit_up)
        + TUCK * stance.tuck * (1.0 - stance.sit_up)
        + 0.6 * stance.wheelie.max(0.0)
        + DRAWN_IN_BENDS * stance.drawn_in
        + SINKING_BENDS * (-stance.rise).max(0.0))
        * 1.0f32.lerp(UPRIGHT_BEND, stance.upright)
        * (1.0 - stance.down);
    let reaches = |bend: f32| {
        let (position, _) = torso(skeleton, stance, bend);
        bones
            .arms
            .iter()
            .zip(wrists)
            .all(|(&[arm, forearm, hand], wrist)| {
                let length = skeleton.offsets[forearm].length() + skeleton.offsets[hand].length();
                position[arm].distance(wrist) <= length - REACH_MARGIN
            })
    };
    // Off the bike the hands do not need to reach the grips.
    let bend = if stance.down > 0.0 || stance.trick.is_some() || reaches(wanted) {
        wanted
    } else {
        let (mut short, mut enough) = (wanted, MAX_BEND);
        for _ in 0..12 {
            let middle = 0.5 * (short + enough);
            if reaches(middle) {
                enough = middle;
            } else {
                short = middle;
            }
        }
        enough
    };
    let (mut position, mut rotation) = torso(skeleton, stance, bend);
    let trick = stance.trick.map(|trick| (trick.pose(stance), trick.out));
    if trick.is_some() {
        // Its hands on the bars, wherever the body goes.
        for _ in 0..3 {
            let mut pull = Vec3::ZERO;
            for (&[arm, forearm, hand], wrist) in bones.arms.iter().zip(wrists) {
                let length = skeleton.offsets[forearm].length() + skeleton.offsets[hand].length();
                let to_wrist = wrist - position[arm];
                let short = (to_wrist.length() - length + REACH_MARGIN).max(0.0);
                pull += 0.5 * to_wrist.normalize_or_zero() * short * 1.4;
            }
            position.iter_mut().for_each(|at| *at += pull);
        }
    }
    turn_head(skeleton, stance, bend, &mut position, &mut rotation);

    // Brazos a los puños y piernas a las estriberas.
    for (side_index, side) in [1.0f32, -1.0].into_iter().enumerate() {
        let [arm, forearm, hand] = bones.arms[side_index];
        // The elbows down by the tank, or out to the sides behind high bars.
        let lengths = [forearm, hand].map(|bone| skeleton.offsets[bone].length());
        let out = elbow_out(position[arm], wrists[side_index], lengths, stance, side);
        let pole = Vec3::new(side, -0.7, 0.5).lerp(out, stance.upright);
        reach(
            skeleton,
            &mut position,
            &mut rotation,
            [arm, forearm, hand],
            wrists[side_index],
            pole,
        );
        let gripping = grip_rotation(&joints[hand], fingers[side_index]);
        rotation[hand] = if stance.down > 0.0 {
            // Off the bike the hand hangs from the forearm, relaxed: bent a
            // little at the wrist towards the body, the palm facing it.
            let inward = Vec3::X * -side;
            let forearm_along =
                (position[hand] - position[forearm]).normalize_or(fingers[side_index]);
            let along = (forearm_along + inward * RELAXED_WRIST).normalize_or(forearm_along);
            let relaxed = hand_rotation(&joints[hand], along, inward);
            gripping.slerp(relaxed, stance.down)
        } else {
            gripping
        };

        let [thigh, shin, foot, toe] = bones.legs[side_index];
        let hip = position[thigh];
        let peg = stance.pegs[side_index];
        let away =
            (trick.as_ref()).and_then(|(way, out)| way.feet[side_index].map(|foot| (foot, *out)));
        let ankle = match away {
            Some(((by, foot, _), out)) => by_way_of(peg, by, foot, out),
            None => peg,
        };
        // Rodilla hacia delante y algo hacia fuera; la de dentro de la curva, al suelo.
        let inside = (-stance.hang * side).max(0.0);
        let axis = (ankle - hip).normalize();
        let forward = Vec3::new(side * 0.35, 0.0, -1.0).reject_from_normalized(axis);
        let pole = Quat::from_axis_angle(axis, KNEE_OUT * inside * side) * forward;
        let pole = match away {
            Some(((_, _, knee), out)) => {
                let knee = knee.reject_from_normalized(axis).normalize_or(forward);
                pole.normalize_or(knee).lerp(knee, out)
            }
            None => pole,
        };
        reach(
            skeleton,
            &mut position,
            &mut rotation,
            [thigh, shin, foot],
            ankle,
            pole,
        );
        position[toe] = position[foot] + rotation[foot] * skeleton.offsets[toe];
        rotation[toe] = rotation[foot] * skeleton.local_rotations[toe];
    }

    position
        .into_iter()
        .zip(rotation)
        .map(|(t, r)| Transform::from_translation(t).with_rotation(r))
        .collect()
}

/// Cadera, espalda, cabeza y el resto del esqueleto colgando de ellas, con la
/// espalda doblada hacia delante según `bend` (1 es agachado sobre el depósito).
fn torso(skeleton: &Skeleton, stance: &Stance, bend: f32) -> (Vec<Vec3>, Vec<Quat>) {
    let joints = &skeleton.joints;
    let bones = &skeleton.bones;
    let mut position = vec![Vec3::ZERO; joints.len()];
    let mut rotation = vec![Quat::IDENTITY; joints.len()];
    let pitch = |angle: f32| Quat::from_rotation_x(-angle);
    let tall = tallness(stance.seat);
    let hang = stance.hang * 1.0f32.lerp(LEANS_IT_UNDER, stance.upright);
    let hip_shift = Vec3::new(
        -HANG_OFF * hang + (0.05 + 0.03 * tall) * stance.foot_down,
        -foot_down_drop(stance),
        stance.surge,
    ) + Vec3::Y * (STANDING * stance.stand + stance.rise)
        + Vec3::Z * hips_back(stance);
    // The bike pitched under them, the hips stay over the pegs.
    let level = stance.pitched * STAYS_LEVEL;
    let pegs = (0.5 * (stance.pegs[0] + stance.pegs[1])).with_x(0.0);
    position[bones.hips] = pegs + pitch(level) * (stance.seat + hip_shift - pegs);
    let mut leans = PELVIS_PITCH * bend + level;
    let mut lift = bend;
    let mut spine = bend;
    if let Some(trick) = stance.trick {
        let way = trick.pose(stance);
        position[bones.hips] = position[bones.hips].lerp(way.hips, trick.out);
        leans = leans.lerp(way.leans, trick.out);
        lift = lift.lerp(way.lift, trick.out);
        spine = spine.lerp(0.12, trick.out);
    }
    rotation[bones.hips] = Quat::from_rotation_z(HANG_OFF_LEAN * 0.5 * hang)
        * pitch(leans)
        * joints[bones.hips].rotation;
    position[bones.hips].y += hips_spared(skeleton, stance, &position, &rotation);
    position[bones.hips].y -= hips_too_high(skeleton, stance, &position, &rotation);

    // Cinemática directa desde la cadera, doblando la espalda y levantando la
    // cabeza: cada giro se aplica en el hueso y arrastra a sus hijos.
    for index in 0..joints.len() {
        let Some(parent) = joints[index].parent else {
            continue;
        };
        position[index] = position[parent] + rotation[parent] * skeleton.offsets[index];
        let mut world = rotation[parent] * skeleton.local_rotations[index];
        if let Some(level) = bones.spine.iter().position(|&s| s == index) {
            world = pitch(SPINE_BEND[level] * spine) * world;
            if level == 2 {
                world = Quat::from_rotation_z(HANG_OFF_LEAN * 0.5 * hang) * world;
            }
            if level > 0 {
                // Torsión sobre la propia espalda (el eje Y de los huesos).
                world *= Quat::from_rotation_y(0.5 * HANG_OFF_TWIST * hang);
            }
        } else if index == bones.neck {
            world = pitch(-NECK_LIFT * lift) * world;
        } else if index == bones.head {
            world = pitch(-HEAD_LIFT * lift) * world;
        }
        rotation[index] = world;
    }
    (position, rotation)
}

/// Coloca la cabeza a partir de cómo iría con el tronco sin descolgar: la
/// endereza respecto a la moto y la gira alrededor de la coronilla, como al
/// mirar a un lado, sin ladearla. El cuello queda a medias entre el tronco y
/// la cabeza.
fn turn_head(
    skeleton: &Skeleton,
    stance: &Stance,
    bend: f32,
    position: &mut [Vec3],
    rotation: &mut [Quat],
) {
    let bones = &skeleton.bones;
    let (_, upright) = torso(
        skeleton,
        &Stance {
            hang: 0.0,
            ..*stance
        },
        bend,
    );
    // Level across and, the bike pitched, along too; ahead of a turn over.
    let along = stance.pitched * (1.0 - STAYS_LEVEL) - stance.head_back;
    let level =
        Quat::from_rotation_z(-super::HEAD_LEVEL * stance.lean) * Quat::from_rotation_x(-along);
    // La coronilla es lo que en reposo (de pie) apunta hacia arriba. Girar
    // en positivo alrededor de ella lleva la vista hacia la izquierda.
    let rest = skeleton.joints[bones.head].rotation;
    let crown = upright[bones.head] * (rest.inverse() * Vec3::Y);
    let turn = |share: f32| level * Quat::from_axis_angle(crown, share * stance.look);
    let neck = turn(NECK_TURN) * upright[bones.neck];
    rotation[bones.neck] = rotation[bones.neck].slerp(neck, NECK_FOLLOW);
    rotation[bones.head] = turn(1.0) * upright[bones.head];

    // La cabeza y lo que cuelga de ella siguen al cuello.
    let mut moved = vec![false; skeleton.joints.len()];
    for (index, joint) in skeleton.joints.iter().enumerate() {
        let Some(parent) = joint.parent else {
            continue;
        };
        if index == bones.head || moved[parent] {
            moved[index] = true;
            position[index] = position[parent] + rotation[parent] * skeleton.offsets[index];
            if index != bones.head {
                rotation[index] = rotation[parent] * skeleton.local_rotations[index];
            }
        }
    }
}

/// Centro de la palma al agarrar un puño.
fn palm_target(grip: Vec3) -> Vec3 {
    grip + Vec3::Y * PALM_ABOVE_GRIP
}

/// Giro de la mano para que los dedos apunten hacia `fingers` con la palma
/// hacia abajo, sobre el puño. En reposo (los brazos en cruz) la mano apunta
/// por su eje Y, como todos los huesos de Mixamo, con la palma hacia el suelo.
fn grip_rotation(rest: &Joint, fingers: Vec3) -> Quat {
    hand_rotation(rest, fingers, Vec3::NEG_Y)
}

/// Giro de una mano con los dedos hacia `fingers` y la palma, en lo posible,
/// hacia `palm`.
fn hand_rotation(rest: &Joint, fingers: Vec3, palm: Vec3) -> Quat {
    let local_palm = rest.rotation.inverse() * Vec3::NEG_Y;
    let frame = |along: Vec3, palm: Vec3| {
        let palm = palm
            .reject_from_normalized(along)
            .try_normalize()
            .unwrap_or_else(|| along.any_orthonormal_vector());
        Mat3::from_cols(along, palm, along.cross(palm))
    };
    let local = frame(Vec3::Y, local_palm);
    let world = frame(fingers, palm);
    Quat::from_mat3(&(world * local.transpose())).normalize()
}

/// Cinemática inversa de dos tramos: gira `upper` y `lower` para que el
/// extremo `end` llegue a `target`, con el codo (o la rodilla) hacia `pole`.
/// Cada tramo gira lo mínimo desde su postura anterior, así no se retuerce.
fn reach(
    skeleton: &Skeleton,
    position: &mut [Vec3],
    rotation: &mut [Quat],
    [upper, lower, end]: [usize; 3],
    target: Vec3,
    pole: Vec3,
) {
    let root = position[upper];
    let (upper_length, lower_length) = (
        skeleton.offsets[lower].length(),
        skeleton.offsets[end].length(),
    );
    let joint = bend_point(root, target, upper_length, lower_length, pole);

    let current = rotation[upper] * skeleton.offsets[lower];
    rotation[upper] =
        Quat::from_rotation_arc(current.normalize(), (joint - root).normalize()) * rotation[upper];
    position[lower] = root + rotation[upper] * skeleton.offsets[lower];
    rotation[lower] = rotation[upper] * skeleton.local_rotations[lower];

    let current = rotation[lower] * skeleton.offsets[end];
    rotation[lower] =
        Quat::from_rotation_arc(current.normalize(), (target - position[lower]).normalize())
            * rotation[lower];
    position[end] = position[lower] + rotation[lower] * skeleton.offsets[end];
    rotation[end] = rotation[lower] * skeleton.local_rotations[end];
}

/// Punto de doblez (codo o rodilla) de dos tramos que van de `root` a `target`,
/// doblados hacia `pole`. Si no llega, se estira hacia el objetivo.
fn bend_point(root: Vec3, target: Vec3, upper: f32, lower: f32, pole: Vec3) -> Vec3 {
    let to_target = target - root;
    let direction = to_target.normalize();
    let distance = to_target.length().clamp(1e-4, upper + lower - 1e-4);
    let along = (upper * upper - lower * lower + distance * distance) / (2.0 * distance);
    let out = (upper * upper - along * along).max(0.0).sqrt();
    let bend = pole.reject_from_normalized(direction).normalize_or_zero();
    root + direction * along + bend * out
}

/// Coloca cada fotograma los huesos de los pilotos.
#[allow(clippy::type_complexity)]
pub(super) fn pose_pilots(
    time: Res<Time>,
    tuning: Res<BikeTuning>,
    blueprint: Res<super::BikeBlueprint>,
    mut bikes: Query<(
        Entity,
        &BikeState,
        &BikeInput,
        &Geometry,
        &ChassisRig,
        &mut Pilot,
        Option<&super::super::CrashState>,
        Has<super::hover::Hovering>,
    )>,
    mut transforms: Query<&mut Transform>,
) {
    let dt = time.delta_secs();
    for (bike, state, input, geometry, rig, mut pilot, crash, hovering) in &mut bikes {
        let Some(pilot_blueprint) = &blueprint.bodies[pilot.design.index()].pilot else {
            continue;
        };
        let is_crashing = crash.is_some_and(|c| c.is_down());
        let hang = if is_crashing {
            0.0
        } else {
            ((state.lean + state.stunt.lay) / tuning.max_lean).clamp(-1.0, 1.0)
        };
        let upright = if hovering { 0.0 } else { uprightness(geometry) };
        if upright > 0.0 && !is_crashing {
            pilot.sway_to(hang, dt);
            let at = transforms.get(bike).map_or(Transform::IDENTITY, |at| *at);
            pilot.ride_on(at.translation.y, dt);
            let nose = at.forward().y.clamp(-1.0, 1.0).asin();
            let nose = nose.clamp(-MOST_PITCHED, MOST_PITCHED);
            pilot.pitched = approach(pilot.pitched, nose, LEVEL_RESPONSE, dt);
        } else {
            pilot.hang = approach(pilot.hang, hang, POSE_RESPONSE, dt);
            (pilot.rise, pilot.rising, pilot.pitched) = (0.0, 0.0, 0.0);
        }
        let slow = 1.0 - (state.speed.abs() / CRUISING_SPEED).min(1.0);
        // Down, the torso straightens: laid on the back it lies flat.
        let sit_up_target = if is_crashing {
            1.0
        } else {
            input.brake.max(slow)
        };
        pilot.sit_up = approach(pilot.sit_up, sit_up_target, POSE_RESPONSE, dt);
        let tuck = if is_crashing {
            0.0
        } else {
            super::tuck_amount(state, &tuning)
        };
        pilot.tuck = approach(pilot.tuck, tuck, POSE_RESPONSE, dt);
        let surge = if is_crashing {
            0.0
        } else {
            (state.accel * SURGE_PER_ACCEL).clamp(SURGE.0, SURGE.1)
        };
        pilot.surge = approach(pilot.surge, surge, POSE_RESPONSE * 1.5, dt);
        let look = if is_crashing {
            0.0
        } else {
            super::look_angle(state, &tuning)
        };
        pilot.look = approach(pilot.look, look, POSE_RESPONSE, dt);
        // Stopped, a foot goes down to hold the bike up; not off one that
        // hovers, which stands level by itself.
        let stopped = if state.grounded && !is_crashing && !hovering {
            (1.0 - state.speed.abs() / crate::bike::STOPPED_SPEED).clamp(0.0, 1.0)
        } else {
            0.0
        };
        pilot.foot_down = approach(pilot.foot_down, stopped, POSE_RESPONSE, dt);
        // Up on the pegs over the jumps, and half way along the straights.
        let stand = if is_crashing {
            0.0
        } else if state.grounded {
            upright * STANDS_ON_THE_GROUND * tuck
        } else {
            upright * 1.0f32.lerp(DRAWN_IN_STANDS, pilot.drawn_in)
        };
        let over = match state.stunt.spin {
            Some(Spin::Back) => HEAD_LEADS,
            Some(Spin::Front) => -HEAD_LEADS,
            _ => 0.0,
        };
        let turning = !is_crashing && state.stunt.spin.is_some() && state.stunt.rate.abs() > 1.5;
        let drawn_in = if turning { 1.0 } else { 0.0 };
        pilot.drawn_in = approach(pilot.drawn_in, drawn_in, STAND_RESPONSE, dt);
        pilot.stand = approach(pilot.stand, stand, STAND_RESPONSE, dt);

        let steering = transforms
            .get(rig.steering)
            .map_or(Transform::IDENTITY, |t| *t);
        let grip = |side: f32| {
            let mirror = Vec3::new(side, 1.0, 1.0);
            steering.transform_point((geometry.grip - geometry.steering_head) * mirror)
        };
        let peg = |side: f32| {
            let out = foot_out(geometry.grip, side);
            let inside = smoothstep(FOOT_OUT_LEAN.0, FOOT_OUT_LEAN.1, -pilot.hang * side);
            let off = if state.grounded {
                upright * inside
            } else {
                0.0
            };
            (geometry.peg * Vec3::new(side, 1.0, 1.0)).lerp(out, off)
        };
        let right_peg = peg(1.0).lerp(foot_on_the_ground(geometry), pilot.foot_down);

        let (grips, pegs) = if let Some(c) = crash.filter(|c| c.is_down()) {
            // Off the bike, hands and feet move as the fall goes (see
            // `ThrownRider::limbs`).
            let let_go = c.let_go();
            let limbs = c.rider.limbs;
            let off = |offset: Vec3| geometry.seat + offset;
            (
                [
                    grip(1.0).lerp(off(limbs.hands[0]), let_go),
                    grip(-1.0).lerp(off(limbs.hands[1]), let_go),
                ],
                [
                    right_peg.lerp(off(limbs.feet[0]), let_go),
                    peg(-1.0).lerp(off(limbs.feet[1]), let_go),
                ],
            )
        } else {
            ([grip(1.0), grip(-1.0)], [right_peg, peg(-1.0)])
        };

        let stance = Stance {
            seat: geometry.seat,
            grips,
            pegs,
            hang: pilot.hang,
            sit_up: pilot.sit_up,
            tuck: pilot.tuck,
            surge: pilot.surge,
            wheelie: if is_crashing {
                0.0
            } else {
                state.chassis.wheelie
            },
            look: pilot.look,
            lean: if is_crashing {
                0.0
            } else {
                state.lean + state.stunt.lay
            },
            foot_down: pilot.foot_down,
            upright,
            bars_ahead: geometry.seat.z - geometry.grip.z,
            stand: pilot.stand,
            down: crash.map_or(0.0, |c| c.let_go()),
            rise: pilot.rise,
            pitched: pilot.pitched,
            drawn_in: pilot.drawn_in,
            head_back: over * pilot.drawn_in,
            trick: state
                .stunt
                .trick
                .filter(|_| !is_crashing)
                .map(|trick| InTrick {
                    trick,
                    side: state.stunt.side,
                    out: stunts::eased(state.stunt.out),
                }),
        };
        for (entity, transform) in pilot
            .joints
            .iter()
            .zip(pose(&pilot_blueprint.skeleton, &stance))
        {
            if let Ok(mut joint) = transforms.get_mut(*entity) {
                *joint = transform;
            }
        }
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod tests {
    use super::super::MAX_LOOK;
    use super::*;

    /// The roster's models (the first, the measures' reference).
    pub fn models(roster: &'static crate::bike::Roster) -> Vec<&'static Model> {
        super::super::designs::every(roster)
            .into_iter()
            .filter_map(Design::model)
            .collect()
    }

    fn skeleton(roster: &'static crate::bike::Roster) -> Skeleton {
        skeleton_of(models(roster)[0])
    }

    fn skeleton_of(model: &Model) -> Skeleton {
        Skeleton::new(imported::read(model.pilot()).skeleton)
    }

    fn stance(roster: &'static crate::bike::Roster) -> Stance {
        stance_on(models(roster)[0])
    }

    fn stance_on(model: &Model) -> Stance {
        let geometry = model.geometry;
        let mirror = |p: Vec3, side: f32| p * Vec3::new(side, 1.0, 1.0);
        Stance {
            seat: geometry.seat,
            grips: [mirror(geometry.grip, 1.0), mirror(geometry.grip, -1.0)],
            pegs: [mirror(geometry.peg, 1.0), mirror(geometry.peg, -1.0)],
            hang: 0.0,
            sit_up: 0.0,
            tuck: 0.0,
            surge: 0.0,
            wheelie: 0.0,
            look: 0.0,
            lean: 0.0,
            foot_down: 0.0,
            upright: uprightness(&geometry),
            bars_ahead: geometry.seat.z - geometry.grip.z,
            stand: 0.0,
            ..default()
        }
    }

    pub fn hands_reach_the_grips_and_feet_the_pegs_on_every_bike_on(
        roster: &'static crate::bike::Roster,
    ) {
        for model in models(roster) {
            let skeleton = skeleton_of(model);
            for (hang, look, sit_up, tuck) in [
                (0.0, 0.0, 0.0, 0.0),
                (0.0, 0.0, 0.0, 1.0),
                (0.0, 0.0, 1.0, 0.0),
                (1.0, MAX_LOOK, 0.0, 0.0),
                (-1.0, -MAX_LOOK, 0.0, 0.0),
            ] {
                let stance = Stance {
                    hang,
                    look,
                    sit_up,
                    tuck,
                    ..stance_on(model)
                };
                hands_and_feet_reach(&skeleton, &stance);
                // Stood up on the pegs of an upright one, and with the foot
                // of the inside out in a bend.
                let standing = Stance {
                    stand: stance.upright,
                    ..stance
                };
                hands_and_feet_reach(&skeleton, &standing);
                let mut bend = Stance {
                    lean: IN_A_BEND * hang,
                    ..stance
                };
                for (side, peg) in [1.0f32, -1.0].into_iter().zip(&mut bend.pegs) {
                    if hang * side < 0.0 && stance.upright > 0.0 {
                        *peg = foot_out(model.geometry.grip, side);
                    }
                }
                hands_and_feet_reach(&skeleton, &bend);
            }
        }
    }

    /// How far (degrees) each upper arm drops from the shoulder under the
    /// horizontal, right and left, to the eyes of who watches the race; and
    /// how far the back leans forward over the hips.
    fn arms_and_back(skeleton: &Skeleton, stance: &Stance) -> ([f32; 2], f32) {
        let posed = pose(skeleton, stance);
        let at = |bone: usize| posed[bone].translation;
        let bones = &skeleton.bones;
        let up = Quat::from_rotation_z(-stance.lean) * Vec3::Y;
        let drops = bones.arms.map(|[arm, forearm, _]| {
            (at(arm) - at(forearm))
                .normalize()
                .dot(up)
                .asin()
                .to_degrees()
        });
        let shoulders = 0.5 * (at(bones.arms[0][0]) + at(bones.arms[1][0]));
        let back = shoulders - at(bones.hips);
        (drops, (-back.z).atan2(back.y).to_degrees())
    }

    /// As on photographs of races: the elbows out and well under the
    /// shoulders, the back over the bars, and in a bend the elbow of the
    /// outside as high as the shoulder, no more.
    fn rides_as_in_a_motocross_race(skeleton: &Skeleton, sat: &Stance) {
        let riding = |stand: f32, tuck: f32| Stance {
            stand,
            tuck,
            ..*sat
        };
        let ways = [
            ("sat", riding(0.0, 0.0)),
            ("fast", riding(STANDS_ON_THE_GROUND, 1.0)),
            ("in the air", riding(1.0, 0.0)),
        ];
        for (name, stance) in ways {
            let (drops, back) = arms_and_back(skeleton, &stance);
            for drop in drops {
                assert!((25.0..50.0).contains(&drop), "{name}, an arm at {drop}");
            }
            assert!((25.0..50.0).contains(&back), "{name}, the back at {back}");
            let posed = pose(skeleton, &stance);
            for [arm, forearm, _] in skeleton.bones.arms {
                let out = posed[forearm].translation.x.abs() - posed[arm].translation.x.abs();
                // (In the air the arms give, straighter.)
                let least = if stance.stand == 1.0 { 0.08 } else { 0.1 };
                assert!(out > least, "{name}, an elbow {out} m out");
            }
        }
        let lean = IN_A_BEND;
        let bend = Stance {
            lean,
            hang: 0.8,
            ..*sat
        };
        let ([outside, inside], _) = arms_and_back(skeleton, &bend);
        assert!((0.0..25.0).contains(&outside), "the outside at {outside}");
        assert!(inside > outside + 20.0, "{inside} and {outside}");
    }

    pub fn motocross_riders_ride_as_in_a_race_on(roster: &'static crate::bike::Roster) {
        let mut ridden = 0;
        for model in models(roster) {
            let stance = stance_on(model);
            if stance.upright < 1.0 {
                continue;
            }
            ridden += 1;
            let skeleton = skeleton_of(model);
            rides_as_in_a_motocross_race(&skeleton, &stance);
            // On the grid too, with a foot down.
            let stopped = Stance {
                lean: crate::bike::STOPPED_LEAN,
                foot_down: 1.0,
                sit_up: 1.0,
                pegs: [foot_on_the_ground(&model.geometry), stance.pegs[1]],
                ..stance
            };
            let (drops, back) = arms_and_back(&skeleton, &stopped);
            for drop in drops {
                assert!((20.0..50.0).contains(&drop), "stopped, an arm at {drop}");
            }
            assert!((18.0..45.0).contains(&back), "stopped, the back at {back}");
        }
        assert!(ridden > 0, "no motocross bikes in the roster");
    }

    #[test]
    fn the_elbows_of_an_upright_rider_go_out_as_low_as_told() {
        let lengths = [0.28, 0.26];
        for side in [1.0, -1.0] {
            let shoulder = Vec3::new(0.18 * side, 1.35, 0.05);
            let wrist = Vec3::new(0.36 * side, 1.17, -0.25);
            for (lean, foot_down, stand, drop) in [
                (0.0, 0.0, 0.0, ARM_DROPS_SAT),
                (0.0, 0.0, 1.0, ARM_DROPS_STANDING),
                (0.0, 1.0, 0.0, ARM_DROPS_STOPPED),
                (IN_A_BEND * side, 0.0, 0.0, ARM_DROPS_IN_A_BEND[0]),
            ] {
                let stance = Stance {
                    lean,
                    foot_down,
                    stand,
                    ..Stance::default()
                };
                let pole = elbow_out(shoulder, wrist, lengths, &stance, side);
                let elbow = bend_point(shoulder, wrist, lengths[0], lengths[1], pole);
                let up = Quat::from_rotation_z(-lean) * Vec3::Y;
                let dropped = ((shoulder - elbow).dot(up) / lengths[0])
                    .asin()
                    .to_degrees();
                assert!((dropped - drop).abs() < 0.5, "{dropped} for {drop}");
                assert!(elbow.x * side > 0.18 + 0.05, "out to its side: {elbow}");
            }
            // One it cannot reach: as near as the arm goes.
            let far = Vec3::new(0.36 * side, 1.35, -0.46);
            let pole = elbow_out(shoulder, far, lengths, &Stance::default(), side);
            assert!(pole.is_finite() && pole.length() > 0.9);
        }
    }

    #[test]
    fn hands_reach_the_grips_and_feet_the_pegs_on_every_bike() {
        hands_reach_the_grips_and_feet_the_pegs_on_every_bike_on(&crate::testing::DEMO_ROSTER);
    }

    pub fn right_foot_reaches_the_ground_when_stopped_on(roster: &'static crate::bike::Roster) {
        for model in models(roster) {
            let skeleton = skeleton_of(model);
            let geometry = model.geometry;
            let foot_ground = foot_on_the_ground(&geometry);
            let mut stance = stance_on(model);
            stance.lean = crate::bike::STOPPED_LEAN;
            stance.foot_down = 1.0;
            stance.pegs[0] = foot_ground;
            let posed = pose(&skeleton, &stance);
            let right_foot = posed[skeleton.bones.legs[0][2]].translation;
            assert!(
                right_foot.distance(foot_ground) < 0.01,
                "pie derecho en el suelo a {}",
                right_foot.distance(foot_ground)
            );
        }
    }

    #[test]
    fn right_foot_reaches_the_ground_when_stopped() {
        right_foot_reaches_the_ground_when_stopped_on(&crate::testing::DEMO_ROSTER);
    }

    fn hands_and_feet_reach(skeleton: &Skeleton, stance: &Stance) {
        let posed = pose(skeleton, stance);
        for side in 0..2 {
            // La palma está sobre el puño.
            let hand = posed[skeleton.bones.arms[side][2]];
            let palm = hand.translation + hand.rotation * Vec3::Y * PALM_FROM_WRIST;
            let target = palm_target(stance.grips[side]);
            assert!(
                palm.distance(target) < 0.01,
                "palma a {}",
                palm.distance(target)
            );
            // Con los dedos hacia delante y la palma hacia abajo.
            assert!((hand.rotation * Vec3::Y).z < -0.7);
            let palm_normal = hand.rotation
                * (skeleton.joints[skeleton.bones.arms[side][2]]
                    .rotation
                    .inverse()
                    * Vec3::NEG_Y);
            assert!(palm_normal.y < -0.6, "palma hacia abajo: {palm_normal}");
            let foot = posed[skeleton.bones.legs[side][2]].translation;
            assert!(
                foot.distance(stance.pegs[side]) < 0.01,
                "pie a {}",
                foot.distance(stance.pegs[side])
            );
        }
    }

    pub fn bones_keep_their_lengths_on(roster: &'static crate::bike::Roster) {
        let skeleton = skeleton(roster);
        let mut stance = stance(roster);
        stance.hang = 1.0;
        let posed = pose(&skeleton, &stance);
        for (index, joint) in skeleton.joints.iter().enumerate() {
            if let Some(parent) = joint.parent {
                let length = posed[index].translation.distance(posed[parent].translation);
                assert!(
                    (length - skeleton.offsets[index].length()).abs() < 1e-3,
                    "{}",
                    joint.name
                );
            }
        }
    }

    pub fn tucked_pilot_lies_over_the_tank_and_looks_ahead_on(
        roster: &'static crate::bike::Roster,
    ) {
        let skeleton = skeleton(roster);
        let posed = pose(&skeleton, &stance(roster));
        let bones = &skeleton.bones;
        let (hips, chest) = (
            posed[bones.hips].translation,
            posed[bones.spine[2]].translation,
        );
        let back = (chest - hips).normalize();
        assert!(back.z < -0.6, "tumbado hacia delante: {back}");
        assert!(chest.y > hips.y, "con los hombros por encima de la cadera");
        // La cabeza mira al frente, no al suelo.
        let head = posed[bones.head].rotation;
        let face = head * (skeleton.joints[bones.head].rotation.inverse() * Vec3::NEG_Z);
        assert!(face.z < -0.5 && face.y > -0.6, "mira al frente: {face}");
    }

    pub fn head_turns_towards_the_corner_without_tilting_on(roster: &'static crate::bike::Roster) {
        let skeleton = skeleton(roster);
        let bones = &skeleton.bones;
        let rest = skeleton.joints[bones.head].rotation.inverse();
        // Hacia dónde mira la cara y hacia dónde apunta la coronilla.
        let head = |look: f32, lean: f32| {
            let stance = Stance {
                look,
                lean,
                hang: lean / 0.96,
                ..stance(roster)
            };
            let rotation = pose(&skeleton, &stance)[bones.head].rotation;
            (rotation * (rest * Vec3::NEG_Z), rotation * (rest * Vec3::Y))
        };
        let (ahead, up) = head(0.0, 0.0);
        let (left, turned_up) = head(MAX_LOOK, 0.0);
        assert!(left.x < ahead.x - 0.3, "mira a la izquierda: {left}");
        assert!((left.y - ahead.y).abs() < 0.15, "sin cabecear: {left}");
        assert!(turned_up.distance(up) < 0.02, "sin ladearse: {turned_up}");
        assert!(head(-MAX_LOOK, 0.0).0.x > ahead.x + 0.3);
        // Con la moto tumbada a la izquierda, la cabeza se tumba menos que ella:
        // en la moto, la coronilla se va hacia la derecha.
        let lean = 0.9;
        let (_, leaning_up) = head(0.0, lean);
        let world_up = Quat::from_rotation_z(lean) * leaning_up;
        let tilt = world_up.x.atan2(world_up.y).abs();
        assert!(tilt < 0.7 * lean, "inclinación de la cabeza: {tilt}");
    }

    pub fn on_the_straight_the_pilot_tucks_in_behind_the_screen_on(
        roster: &'static crate::bike::Roster,
    ) {
        let skeleton = skeleton(roster);
        let bones = &skeleton.bones;
        let head = |tuck| {
            pose(
                &skeleton,
                &Stance {
                    tuck,
                    ..stance(roster)
                },
            )[bones.head]
        };
        let (riding, tucked) = (head(0.0), head(1.0));
        assert!(
            tucked.translation.y < riding.translation.y - 0.04,
            "agacha la cabeza: {} y {}",
            riding.translation.y,
            tucked.translation.y
        );
        // Y sigue mirando al frente.
        let rest = skeleton.joints[bones.head].rotation.inverse();
        let face = tucked.rotation * (rest * Vec3::NEG_Z);
        assert!(face.z < -0.7 && face.y > -0.5, "mira al frente: {face}");
    }

    pub fn inner_knee_goes_out_in_a_corner_on(roster: &'static crate::bike::Roster) {
        let skeleton = skeleton(roster);
        let mut stance = stance(roster);
        let straight = pose(&skeleton, &stance);
        stance.hang = 1.0;
        let leaning = pose(&skeleton, &stance);
        // Tumbado a la izquierda: la rodilla izquierda (-X) sale hacia fuera.
        let knee = skeleton.bones.legs[1][1];
        assert!(leaning[knee].translation.x < straight[knee].translation.x - 0.08);
    }
}
