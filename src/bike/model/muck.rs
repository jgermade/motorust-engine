//! The dirt a motocross bike gathers as it is ridden: its wheels, and less of
//! it the higher up the bike, turn the colour of the track's earth, little
//! by little on dry earth, in a hundred metres through mud (see
//! [`crate::track::Layout::mud`]), which then dries on it. The blocks of the
//! tyres, which wear it off against the ground, stay darker than what lies
//! between them.
//!
//! Every bike's pieces share their model's materials ([`MuckMaterial`]:
//! their own, with `muck.wgsl` over it); how dirty each bike is goes with
//! its pieces, in their mesh's tag ([`Muck::tag`]), so the bikes are still
//! drawn in batches. A piece with no tag (in the menus) is clean. It is only
//! looks: nothing of how a bike rides depends on it.

use bevy::{
    mesh::MeshTag,
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
    render::render_resource::{AsBindGroup, ShaderType},
    shader::ShaderRef,
};

use super::Geometry;
use crate::bike::BikeState;
use crate::circuits::{Circuits, CurrentCircuit};
use crate::menu::GameState;
use crate::track::{Dust, Surface, Track};
use crate::world::{road::earth_color, scenery::Paving};

/// Over how many metres of dry earth a clean bike gets two thirds of the way
/// to being as dirty as it gets, and of mud.
const DRY_REACH: f32 = 1100.0;
const WET_REACH: f32 = 75.0;
/// How dirty dry earth alone leaves a bike (0 to 1).
const DRY_MOST: f32 = 0.8;
/// Over how many metres out of the mud two thirds of it falls off or dries.
const DRIES_OVER: f32 = 900.0;
/// How many steps there are from clean to as dirty as it gets: a piece's tag
/// changes no more often.
const STEPS: f32 = 64.0;

/// How dirty a bike is.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct Muck {
    /// Dry earth on it, 0 to 1.
    pub dry: f32,
    /// Wet mud on it, 0 to 1.
    pub wet: f32,
}

impl Muck {
    /// What it is after so many metres over `surface`.
    pub fn ridden(self, surface: Surface, metres: f32) -> Self {
        let towards = |from: f32, to: f32, reach: f32| to + (from - to) * (-metres / reach).exp();
        match surface {
            Surface::Trail(Dust::Mud) => Self {
                dry: towards(self.dry, 1.0, WET_REACH),
                wet: towards(self.wet, 1.0, WET_REACH),
            },
            Surface::Trail(_) | Surface::Dirt(_) => Self {
                dry: match self.dry < DRY_MOST {
                    true => towards(self.dry, DRY_MOST, DRY_REACH),
                    false => self.dry,
                },
                wet: towards(self.wet, 0.0, DRIES_OVER),
            },
            _ => Self {
                wet: towards(self.wet, 0.0, DRIES_OVER),
                ..self
            },
        }
    }

    /// Both in one number, for the shader: the dry earth in its low byte,
    /// the mud in the next.
    pub fn tag(self) -> u32 {
        let step = |share: f32| (share.clamp(0.0, 1.0) * STEPS).round() as u32;
        step(self.dry) | step(self.wet) << 8
    }
}

/// On a piece of a bike that gets dirty: whose it is.
#[derive(Component, Clone, Copy, Debug)]
pub struct Mucky {
    pub bike: Entity,
}

/// A bike's own material with the dirt over it.
pub type MuckMaterial = ExtendedMaterial<StandardMaterial, MuckLayer>;

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct MuckLayer {
    #[uniform(100)]
    pub look: MuckLook,
}

/// What `muck.wgsl` reads.
#[derive(Clone, Copy, Debug, ShaderType)]
pub struct MuckLook {
    /// The colour (linear) of the dry earth of the track, and of mud.
    pub dry: Vec4,
    pub wet: Vec4,
    /// Its wheels: how high the axle is (m), how far back, and the radius.
    pub front: Vec4,
    pub rear: Vec4,
    /// 1 on what is of the wheels, dirty all round; 0 on what is dirtier the
    /// lower it is.
    pub wheels: f32,
}

impl MaterialExtension for MuckLayer {
    fn fragment_shader() -> ShaderRef {
        "embedded://motorust_engine/bike/model/muck.wgsl".into()
    }
}

/// `base` with the dirt over it, on a bike of these measures: on its wheels
/// or on the rest of it.
pub fn over(base: StandardMaterial, geometry: &Geometry, wheels: bool) -> MuckMaterial {
    let wheel = |axle: Vec3, radius: f32| Vec4::new(axle.y, axle.z, radius, 0.0);
    ExtendedMaterial {
        base,
        extension: MuckLayer {
            look: MuckLook {
                dry: color(Dust::Earth),
                wet: color(Dust::Mud),
                front: wheel(geometry.front_axle, geometry.front_radius),
                rear: wheel(geometry.rear_axle, geometry.rear_radius),
                wheels: if wheels { 1.0 } else { 0.0 },
            },
        },
    }
}

/// The colour of `dust` on a bike (linear): dry, paler than on the ground.
fn color(dust: Dust) -> Vec4 {
    let earth = earth_color(dust).to_linear();
    let paler = if dust == Dust::Mud { 1.0 } else { 1.25 };
    Vec4::new(earth.red, earth.green, earth.blue, 1.0) * Vec4::new(paler, paler, paler, 1.0)
}

pub struct MuckPlugin;

impl Plugin for MuckPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "muck.wgsl");
        // Without the renderer (in the tests), only an asset.
        if app.is_plugin_added::<bevy::pbr::PbrPlugin>() {
            app.add_plugins(MaterialPlugin::<MuckMaterial>::default());
        } else {
            app.init_asset::<MuckMaterial>();
        }
        app.add_systems(OnEnter(GameState::Race), earth_of_the_circuit)
            .add_systems(
                Update,
                (gather_muck, show_muck)
                    .chain()
                    .run_if(in_state(GameState::Race)),
            );
    }
}

/// The dirt in the colour of the circuit's earth.
fn earth_of_the_circuit(
    circuits: Option<Res<Circuits>>,
    current: Option<Res<CurrentCircuit>>,
    mut materials: ResMut<Assets<MuckMaterial>>,
) {
    let (Some(circuits), Some(current)) = (circuits, current) else {
        return;
    };
    let dust = match circuits.get(*current).scenery.paving {
        Paving::Dirt(dust) => dust,
        _ => Dust::Earth,
    };
    for (_, material) in materials.iter_mut() {
        material.extension.look.dry = color(dust);
    }
}

fn gather_muck(
    time: Res<Time>,
    track: Option<Res<Track>>,
    mut bikes: Query<(&BikeState, &mut Muck)>,
) {
    let Some(track) = track else { return };
    for (state, mut muck) in &mut bikes {
        if !state.grounded || state.ride.is_some() {
            continue;
        }
        let nearest = track.nearest_at(state.position, state.elevation);
        let metres = state.speed.abs() * time.delta_secs();
        *muck = muck.ridden(track.surface_beside(&nearest), metres);
    }
}

fn show_muck(bikes: Query<&Muck>, mut pieces: Query<(&Mucky, &mut MeshTag)>) {
    for (piece, mut tag) in &mut pieces {
        if let Ok(muck) = bikes.get(piece.bike) {
            tag.set_if_neq(MeshTag(muck.tag()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bike_gets_dirty_as_it_is_ridden_and_sooner_through_mud() {
        let earth = Surface::Trail(Dust::Earth);
        let mud = Surface::Trail(Dust::Mud);
        let clean = Muck::default();
        assert_eq!(clean.tag(), 0);
        let lap = clean.ridden(earth, 2500.0);
        assert!(clean.ridden(earth, 300.0).dry < 0.3 && lap.dry > 0.65);
        assert_eq!(lap.wet, 0.0);
        // A step at a time or all at once, the same.
        let steps = (0..100).fold(clean, |muck, _| muck.ridden(earth, 25.0));
        assert!((steps.dry - lap.dry).abs() < 1e-3);
        let through = clean.ridden(mud, 200.0);
        assert!(through.wet > 0.9 && through.dry > 0.9);
        // The mud dries on it, and it is no cleaner for that.
        let after = through.ridden(earth, 2500.0);
        assert!(after.wet < 0.1 && after.dry >= through.dry);
        // On planks or slabs nothing is added.
        assert_eq!(lap.ridden(Surface::Paved, 100.0).dry, lap.dry);
    }

    #[test]
    fn the_tag_carries_both() {
        let muck = Muck { dry: 0.5, wet: 1.0 };
        assert_eq!(muck.tag(), 32 | 64 << 8);
    }
}
