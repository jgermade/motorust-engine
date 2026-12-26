//! Imported 3D models: the bikes and their riders made with Meshy, already
//! prepared for the game by its importer, each in its folder
//! of `assets/models/` in the content pack, its measures in its
//! `model.ron`. The roster names one by its folder (`design:
//! Model("racer")`, see [`super::Design`]).
//!
//! El script deja cada moto en cuatro piezas (chasis, dirección y ruedas) en
//! el espacio de la moto, más las bocas de sus escapes, y su piloto con sus
//! pesos y su esqueleto en reposo. El formato está descrito en el script.

use bevy::{
    asset::RenderAssetUsages,
    image::{
        CompressedImageFormats, ImageAddressMode, ImageFilterMode, ImageSampler,
        ImageSamplerDescriptor, ImageType,
    },
    mesh::{Indices, PrimitiveTopology, VertexAttributeValues},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

use super::{Geometry, Mount, Parts, running_gear, running_gear::RunningGear, tyre};
use crate::world::generate_mipmaps;

/// Una moto de Meshy ya preparada: sus cuatro piezas, sus texturas, su
/// piloto y sus medidas. Read from its folder's `model.ron` the first time
/// it is named ([`model`]), and kept for as long as the game runs.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub geometry: Geometry,
    /// Si la horquilla y el manillar giran con la dirección. En las motos con
    /// la horquilla soldada al carenado no se pueden separar, y no giran.
    #[serde(default = "turns")]
    pub steers: bool,
    /// A motocross bike's, whose wheels are made in code and whose fork and
    /// swingarm are parts of their own.
    #[serde(default)]
    pub running_gear: Option<RunningGear>,
    /// The tyres it wears: its slicks, or `Knobby` on a motocross bike.
    #[serde(default)]
    pub tyres: tyre::Compound,
    /// If it hovers over the road instead of rolling on it (see
    /// [`super::hover::Hover`]): it has no wheels, its `front_axle` and
    /// `rear_axle` are the middles of its pads and their radii the pads'.
    #[serde(default)]
    pub hover: Option<super::hover::Hover>,
    /// Whose rider it carries, by that model's folder, if not one of its
    /// own (`pilot.bin` and `pilot_color.jpg` are then read from there):
    /// another version of a bike is ridden by the same rider.
    #[serde(default, deserialize_with = "crate::circuits::data::optional_text")]
    rider: Option<&'static str>,
    /// Whether it has lights of its own, lit whatever light falls on it:
    /// `emissive.jpg` in its folder, black where it has none.
    #[serde(default)]
    pub emissive: bool,
    /// Its folder in `assets/models/`, in the content pack.
    #[serde(skip)]
    folder: &'static str,
    /// Its place among the models named so far (see [`models`]).
    #[serde(skip)]
    index: usize,
}

fn turns() -> bool {
    true
}

/// Each model is read once, so two names of the same folder are the same
/// model.
impl PartialEq for Model {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Eq for Model {}

impl Model {
    /// Its place among the models named so far, in the order they were.
    pub fn index(&self) -> usize {
        self.index
    }

    /// A file of its folder, from the content pack.
    fn file(&self, name: &str) -> &'static [u8] {
        crate::content::file(&format!("models/{}/{name}", self.folder))
    }

    fn bike(&self) -> &'static [u8] {
        self.file("bike.bin")
    }

    fn base_color(&self) -> &'static [u8] {
        self.file("base_color.jpg")
    }

    fn metallic_roughness(&self) -> &'static [u8] {
        self.file("metallic_roughness.jpg")
    }

    fn normal(&self) -> &'static [u8] {
        self.file("normal.jpg")
    }

    fn emissive(&self) -> &'static [u8] {
        self.file("emissive.jpg")
    }

    /// The folder its rider is in: its own, or that of the model whose
    /// rider it carries.
    pub fn rider_folder(&self) -> &'static str {
        self.rider.unwrap_or(self.folder)
    }

    /// A file of its rider's folder, from the content pack.
    fn rider_file(&self, name: &str) -> &'static [u8] {
        crate::content::file(&format!("models/{}/{name}", self.rider_folder()))
    }

    pub fn pilot(&self) -> &'static [u8] {
        self.rider_file("pilot.bin")
    }

    pub fn pilot_color(&self) -> &'static [u8] {
        self.rider_file("pilot_color.jpg")
    }
}

/// The models named so far, in the order they were.
static MODELS: std::sync::Mutex<Vec<&'static Model>> = std::sync::Mutex::new(Vec::new());

/// The model in `assets/models/FOLDER/`, read from its `model.ron` the
/// first time it is named, the same one after; or what is wrong.
pub fn model(folder: &str) -> Result<&'static Model, String> {
    let mut models = MODELS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(&model) = models.iter().find(|model| model.folder == folder) {
        return Ok(model);
    }
    if folder.is_empty() || folder.contains(['/', '\\', '.']) {
        return Err(format!("`{folder}` is not a folder of assets/models/"));
    }
    let path = format!("models/{folder}/model.ron");
    let mut model: Model = crate::circuits::data::parse(&path, crate::content::try_text(&path)?)?;
    if let Some(rider) = model.rider
        && (rider.is_empty() || rider.contains(['/', '\\', '.']))
    {
        return Err(format!(
            "{path}: its rider, `{rider}`, is not a folder of assets/models/"
        ));
    }
    model.folder = String::leak(folder.to_string());
    model.index = models.len();
    let model: &'static Model = Box::leak(Box::new(model));
    models.push(model);
    Ok(model)
}

/// Every model named so far, in the order they were (their [`Model::index`]).
pub fn models() -> Vec<&'static Model> {
    MODELS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// Una malla de un paquete, con su nombre.
pub struct PackedMesh {
    pub name: String,
    pub mesh: Mesh,
}

/// Un hueso del esqueleto en reposo, en el espacio de su malla.
#[derive(Clone, Debug)]
pub struct Joint {
    pub name: String,
    pub parent: Option<usize>,
    pub position: Vec3,
    pub rotation: Quat,
}

/// What a model's `.bin`, as the importer writes it, holds.
pub struct Pack {
    pub meshes: Vec<PackedMesh>,
    pub skeleton: Vec<Joint>,
}

/// Lector de los datos en orden, sin copias.
struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> &'a [u8] {
        let (head, rest) = self.bytes.split_at(count);
        self.bytes = rest;
        head
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().unwrap())
    }

    fn i32(&mut self) -> i32 {
        i32::from_le_bytes(self.take(4).try_into().unwrap())
    }

    fn f32s(&mut self, count: usize) -> Vec<f32> {
        self.take(count * 4)
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&b| f32::from_le_bytes(b))
            .collect()
    }

    fn name(&mut self) -> String {
        let length = self.u32() as usize;
        String::from_utf8_lossy(self.take(length)).into_owned()
    }

    fn vec3s(&mut self, count: usize) -> Vec<[f32; 3]> {
        self.f32s(count * 3).as_chunks::<3>().0.to_vec()
    }
}

/// Reads a pack of meshes as the importers write it: `MRMESH01`, how many,
/// and each: its name, how many vertices and indices, its flags, its
/// positions, normals and texture coordinates, then what its flags say it
/// has (1: joints and weights, for a rider's skeleton; 2: a second set of
/// coordinates, `UV_1`, as a theme's own shader reads them: a city's walls
/// measured in metres, for its windows), then its indices.
pub fn read(bytes: &[u8]) -> Pack {
    let mut reader = Reader { bytes };
    assert_eq!(reader.take(8), b"MRMESH01", "no es un paquete de mallas");
    let count = reader.u32();
    let meshes = (0..count)
        .map(|_| {
            let name = reader.name();
            let (vertices, indices, flags) =
                (reader.u32() as usize, reader.u32() as usize, reader.u32());
            let positions = reader.vec3s(vertices);
            let normals = reader.vec3s(vertices);
            let uvs: Vec<[f32; 2]> = reader.f32s(vertices * 2).as_chunks::<2>().0.to_vec();
            let mut mesh = Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::default(),
            )
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
            if flags & 1 != 0 {
                let joints: Vec<[u16; 4]> = reader
                    .take(vertices * 8)
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .map(|b| [0, 2, 4, 6].map(|i| u16::from_le_bytes([b[i], b[i + 1]])))
                    .collect();
                let weights: Vec<[f32; 4]> = reader.f32s(vertices * 4).as_chunks::<4>().0.to_vec();
                mesh.insert_attribute(
                    Mesh::ATTRIBUTE_JOINT_INDEX,
                    VertexAttributeValues::Uint16x4(joints),
                );
                mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, weights);
            }
            if flags & 2 != 0 {
                let second: Vec<[f32; 2]> = reader.f32s(vertices * 2).as_chunks::<2>().0.to_vec();
                mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, second);
            }
            let indices = reader
                .take(indices * 4)
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&b| u32::from_le_bytes(b))
                .collect();
            mesh.insert_indices(Indices::U32(indices));
            PackedMesh { name, mesh }
        })
        .collect();

    let mut skeleton = Vec::new();
    if !reader.bytes.is_empty() {
        assert_eq!(reader.take(8), b"MRSKEL01", "esqueleto mal formado");
        for _ in 0..reader.u32() {
            let name = reader.name();
            let parent = usize::try_from(reader.i32()).ok();
            let position = Vec3::from_slice(&reader.f32s(3));
            let rotation = Quat::from_slice(&reader.f32s(4)).normalize();
            skeleton.push(Joint {
                name,
                parent,
                position,
                rotation,
            });
        }
    }
    Pack { meshes, skeleton }
}

/// Textura de un JPEG incrustado, con mipmaps. Las de color van en sRGB; las
/// de datos (normales, metal y rugosidad), en lineal.
pub fn texture(bytes: &[u8], srgb: bool) -> Image {
    let sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 8,
        ..default()
    });
    let mut image = Image::from_buffer(
        bytes,
        ImageType::Extension("jpg"),
        CompressedImageFormats::NONE,
        srgb,
        sampler,
        RenderAssetUsages::RENDER_WORLD,
    )
    .expect("las texturas incrustadas son JPEG válidos");
    generate_mipmaps(&mut image);
    image
}

/// How bright a model's own lights are (see [`Model::emissive`]): well over
/// the daylight on its paint, so that they read as lit by day too.
const LIGHTS: f32 = 6.0;

/// Material de una moto: color, metal y rugosidad, y relieve; and its own
/// lights, if it has any.
pub(super) fn material(model: &Model, images: &mut Assets<Image>) -> StandardMaterial {
    let lights = model
        .emissive
        .then(|| images.add(texture(model.emissive(), true)));
    StandardMaterial {
        base_color_texture: Some(images.add(texture(model.base_color(), true))),
        metallic_roughness_texture: Some(images.add(texture(model.metallic_roughness(), false))),
        normal_map_texture: Some(images.add(texture(model.normal(), false))),
        metallic: 1.0,
        perceptual_roughness: 1.0,
        emissive: match lights {
            Some(_) => LinearRgba::rgb(LIGHTS, LIGHTS, LIGHTS),
            None => LinearRgba::BLACK,
        },
        emissive_texture: lights,
        ..default()
    }
}

/// Tono de las bocas de los escapes según lo de dentro que esté cada punto
/// (de 0, el canto del labio, a 1, el centro del fondo), en sRGB: el labio del
/// tubo es de metal y por dentro se va oscureciendo, con hollín, hasta el
/// negro.
fn exhaust_shade(depth: f32) -> f32 {
    const METAL: f32 = 0.62;
    const SOOT: f32 = 0.2;
    const DARK: f32 = 0.06;
    const BLACK: f32 = 0.02;
    if depth < 0.02 {
        METAL
    } else if depth < 0.1 {
        METAL.lerp(SOOT, (depth - 0.02) / 0.08)
    } else if depth < 0.6 {
        SOOT.lerp(DARK, (depth - 0.1) / 0.5)
    } else {
        DARK.lerp(BLACK, ((depth - 0.6) / 0.4).min(1.0))
    }
}

/// Material de las bocas de los escapes: la coordenada u de su pieza dice lo
/// de dentro que está cada punto, y una textura de una fila le da el tono.
pub(super) fn exhaust_material(images: &mut Assets<Image>) -> StandardMaterial {
    const WIDTH: u32 = 64;
    let data = (0..WIDTH)
        .flat_map(|i| {
            let shade = (exhaust_shade((i as f32 + 0.5) / WIDTH as f32) * 255.0).round() as u8;
            [shade, shade, shade, 255]
        })
        .collect();
    let mut image = Image::new(
        Extent3d {
            width: WIDTH,
            height: 1,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..default()
    });
    // Sin reflejos: el brillo de la luz ambiente aclararía el hueco y dejaría
    // de parecer hondo.
    StandardMaterial {
        base_color_texture: Some(images.add(image)),
        perceptual_roughness: 0.6,
        reflectance: 0.0,
        ..default()
    }
}

/// Los materiales de una moto importada: el suyo y el de las bocas de los
/// escapes, que es el mismo para todas, that of its tyres' pattern and that
/// of a motocross bike's running gear.
pub(super) struct Materials {
    pub body: Dressed,
    pub gear: Dressed,
    pub exhaust: Dressed,
    pub tyres: Dressed,
}

/// A material, and the same with dirt over it if what is of it gets dirty
/// (see [`super::muck`]).
pub(super) struct Dressed {
    pub clean: Handle<StandardMaterial>,
    pub mucky: Option<Handle<super::muck::MuckMaterial>>,
}

/// Añade las piezas de una moto, cada una en su punto de montaje. The
/// wheels lose their Meshy tyres for round ones (see [`tyre`]).
pub(super) fn build(parts: &mut Parts, model: &Model, materials: &Materials) {
    let geometry = model.geometry;
    for PackedMesh { name, mesh } in read(model.bike()).meshes {
        let mount = match name.as_str() {
            "chassis" | "exhaust" => Mount::Chassis,
            "steering" => Mount::Steering,
            "fork_legs" => Mount::ForkLegs,
            "swingarm" => Mount::Swingarm,
            "front_wheel" => Mount::FrontWheel,
            "rear_wheel" => Mount::RearWheel,
            other => panic!("pieza desconocida en una moto importada: {other}"),
        };
        let wheel = match mount {
            Mount::FrontWheel => Some((geometry.front_axle, geometry.front_radius)),
            Mount::RearWheel => Some((geometry.rear_axle, geometry.rear_radius)),
            _ => None,
        };
        let mesh = match wheel {
            Some((axle, radius)) => {
                let (rim, half_width) = tyre::strip(mesh, axle, radius, model.tyres.shape());
                let mut round = tyre::mesh(radius, half_width, model.tyres).translated_by(axle);
                // Kept here too, to be made lighter (see [`super::levels`]).
                round.asset_usage = RenderAssetUsages::default();
                let round = parts.meshes.add(round);
                parts.add_textured(mount, round, &materials.tyres);
                rim
            }
            None => match (&model.running_gear, mount) {
                (Some(gear), Mount::Swingarm) => mesh.translated_by(-gear.pivot),
                _ => mesh,
            },
        };
        // Las bocas no llevan relieve: no les hacen falta tangentes.
        let (mesh, material) = if name == "exhaust" {
            (mesh, &materials.exhaust)
        } else {
            let mesh = mesh
                .with_generated_tangents()
                .expect("las piezas tienen normales y coordenadas de textura");
            (mesh, &materials.body)
        };
        let mesh = parts.meshes.add(mesh);
        parts.add_textured(mount, mesh, material);
    }
    if let Some(gear) = &model.running_gear {
        build_running_gear(parts, model, gear, materials);
    }
}

/// A motocross bike's: the wheels, their tyres and what goes with the fork's
/// legs and the swingarm.
fn build_running_gear(parts: &mut Parts, model: &Model, gear: &RunningGear, materials: &Materials) {
    let geometry = &model.geometry;
    let (front, rear) = (geometry.front_axle, geometry.rear_axle);
    for (mount, mesh) in [
        (
            Mount::FrontWheel,
            gear.front_wheel(geometry).translated_by(front),
        ),
        (
            Mount::RearWheel,
            gear.rear_wheel(geometry).translated_by(rear),
        ),
        (Mount::ForkLegs, gear.on_the_legs(geometry)),
        (Mount::Swingarm, gear.on_the_swingarm(geometry)),
    ] {
        let mesh = parts.meshes.add(mesh);
        parts.add_textured(mount, mesh, &materials.gear);
    }
    let (front_width, rear_width) = running_gear::TYRES;
    for (mount, axle, radius, half_width) in [
        (Mount::FrontWheel, front, geometry.front_radius, front_width),
        (Mount::RearWheel, rear, geometry.rear_radius, rear_width),
    ] {
        let mut round = tyre::mesh(radius, half_width, model.tyres).translated_by(axle);
        round.asset_usage = RenderAssetUsages::default();
        let round = parts.meshes.add(round);
        parts.add_textured(mount, round, &materials.tyres);
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod tests {
    use super::*;
    use crate::bike::model::tyre::Compound;

    /// The roster's models.
    pub fn roster_models(roster: &'static crate::bike::Roster) -> Vec<&'static Model> {
        super::super::designs::every(roster)
            .into_iter()
            .filter_map(super::super::Design::model)
            .collect()
    }

    pub fn bikes_have_their_parts_and_wheels_on_the_ground_on(
        roster: &'static crate::bike::Roster,
    ) {
        for model in roster_models(roster) {
            let pack = read(model.bike());
            let names: Vec<&str> = pack.meshes.iter().map(|m| m.name.as_str()).collect();
            // One that hovers is its body alone, floating: its lowest
            // point well over the ground, and its pads under its ends.
            if model.hover.is_some() {
                assert_eq!(names, ["chassis"]);
                let Some(VertexAttributeValues::Float32x3(positions)) =
                    pack.meshes[0].mesh.attribute(Mesh::ATTRIBUTE_POSITION)
                else {
                    panic!("sin posiciones");
                };
                let lowest = positions.iter().map(|p| p[1]).fold(f32::MAX, f32::min);
                assert!((0.1..0.4).contains(&lowest), "it floats: {lowest}");
                let geometry = &model.geometry;
                assert!(geometry.front_axle.z < -0.3 && geometry.rear_axle.z > 0.3);
                assert!(!model.steers, "a hover bike has no fork to turn");
                continue;
            }
            assert!(pack.skeleton.is_empty());
            // A motocross bike has no wheels in it, whole nor in bits: they
            // are made in code. Its swingarm and its fork's legs come apart.
            // (Its silencer may end out of sight, with no mouth.)
            if let Some(gear) = &model.running_gear {
                assert_eq!(names[..4], ["chassis", "steering", "swingarm", "fork_legs"]);
                assert!(names.len() == 4 || names[4..] == ["exhaust"]);
                assert_eq!(model.tyres, Compound::Knobby);
                gear_fits(model, gear, &pack);
                continue;
            }
            let parts = [
                "chassis",
                "steering",
                "front_wheel",
                "rear_wheel",
                "exhaust",
            ];
            assert_eq!(names, parts);
            // Cada rueda está alrededor de su eje y toca el suelo.
            let geometry = &model.geometry;
            for (part, axle, radius) in [
                (2, geometry.front_axle, geometry.front_radius),
                (3, geometry.rear_axle, geometry.rear_radius),
            ] {
                let Some(VertexAttributeValues::Float32x3(positions)) =
                    pack.meshes[part].mesh.attribute(Mesh::ATTRIBUTE_POSITION)
                else {
                    panic!("sin posiciones");
                };
                let lowest = positions.iter().map(|p| p[1]).fold(f32::MAX, f32::min);
                assert!(lowest.abs() < 0.02, "apoya en el suelo: {lowest}");
                let farthest = positions
                    .iter()
                    .map(|&p| Vec3::from(p).distance(axle))
                    .fold(0.0, f32::max);
                assert!(
                    (farthest - radius).abs() < 0.03,
                    "radio {farthest} frente a {radius}"
                );
            }
        }
    }

    /// A motocross bike's running gear is where its measures say, and
    /// nothing else of the bike where its wheels are.
    fn gear_fits(model: &Model, gear: &RunningGear, pack: &Pack) {
        let geometry = &model.geometry;
        let points = |name: &str| -> Vec<Vec3> {
            let part = pack.meshes.iter().find(|part| part.name == name);
            let mesh = &part.expect("it has it").mesh;
            let Some(VertexAttributeValues::Float32x3(positions)) =
                mesh.attribute(Mesh::ATTRIBUTE_POSITION)
            else {
                panic!("sin posiciones");
            };
            positions.iter().map(|&p| Vec3::from(p)).collect()
        };
        let folder = model.folder;
        // The wheels stand on the ground, sunk a little: they are knobbly.
        for (axle, radius) in [
            (geometry.front_axle, geometry.front_radius),
            (geometry.rear_axle, geometry.rear_radius),
        ] {
            let sunk = radius - axle.y;
            assert!((-0.045..0.045).contains(&sunk), "{folder}: {sunk}");
            // Between the tyre and its hub, the wheel's alone, but for what
            // goes with it: neither knobs nor spokes left behind.
            for name in ["chassis", "steering"] {
                for point in points(name) {
                    let out = (point - axle).yz().length() / radius;
                    assert!(
                        out > 0.95 || point.x.abs() > 0.03,
                        "{folder}: {point} of the {name} is in a wheel"
                    );
                }
            }
        }
        // The arm goes from its pivot to the rear axle, clear of the tyre.
        let length = (geometry.rear_axle - gear.pivot).length();
        assert!((0.5..0.65).contains(&length), "{folder}: {length}");
        let arm = points("swingarm");
        let (front, back) = arm.iter().fold((f32::MAX, f32::MIN), |(low, high), p| {
            (low.min(p.z), high.max(p.z))
        });
        assert!((front - gear.pivot.z).abs() < 0.02, "{folder}: {front}");
        assert!(back > geometry.rear_axle.z, "{folder}: {back}");
        // The legs, from the axle up to where the tubes begin.
        let fork = gear.fork();
        let up = |p: &Vec3| (*p - geometry.front_axle).dot(fork);
        let legs = points("fork_legs");
        assert!(
            legs.iter().all(|p| up(p) < gear.tubes.from + 1e-3),
            "{folder}"
        );
        assert!(legs.iter().any(|p| up(p) < 0.03), "{folder}: to the axle");
        assert!((0.3..0.4).contains(&gear.tubes.from), "{folder}");
    }

    #[test]
    fn bikes_have_their_parts_and_wheels_on_the_ground() {
        bikes_have_their_parts_and_wheels_on_the_ground_on(&crate::testing::DEMO_ROSTER);
    }

    pub fn exhausts_open_at_the_back_of_the_silencers_on(roster: &'static crate::bike::Roster) {
        // Those with an engine: one that hovers has no silencer.
        for model in roster_models(roster)
            .into_iter()
            .filter(|model| model.hover.is_none())
        {
            let pack = read(model.bike());
            let Some(exhaust) = pack.meshes.iter().find(|part| part.name == "exhaust") else {
                assert_eq!(model.tyres, Compound::Knobby, "no mouth");
                continue;
            };
            let exhaust = &exhaust.mesh;
            let Some(VertexAttributeValues::Float32x3(positions)) =
                exhaust.attribute(Mesh::ATTRIBUTE_POSITION)
            else {
                panic!("sin posiciones");
            };
            assert!(!positions.is_empty(), "cada moto tiene al menos una boca");
            for &[x, y, z] in positions {
                // Detrás del asiento, por encima del suelo y a un lado o bajo
                // el colín.
                assert!(
                    z > 0.25 && y > 0.2 && (x.abs() > 0.05 || y > 0.7),
                    "boca en {x} {y} {z}"
                );
            }
        }
    }

    #[test]
    fn exhausts_open_at_the_back_of_the_silencers() {
        exhausts_open_at_the_back_of_the_silencers_on(&crate::testing::DEMO_ROSTER);
    }

    #[test]
    fn exhaust_lips_are_metal_and_their_insides_dark() {
        assert!(exhaust_shade(0.0) > 0.5);
        assert!(exhaust_shade(1.0) < 0.05);
        let shades: Vec<f32> = (0..=20).map(|i| exhaust_shade(i as f32 / 20.0)).collect();
        assert!(shades.windows(2).all(|pair| pair[1] <= pair[0]));
    }

    pub fn pilots_have_a_rigged_body_on(roster: &'static crate::bike::Roster) {
        for model in roster_models(roster) {
            let pack = read(model.pilot());
            assert_eq!(pack.meshes.len(), 1);
            assert!(
                pack.meshes[0]
                    .mesh
                    .attribute(Mesh::ATTRIBUTE_JOINT_INDEX)
                    .is_some()
            );
            assert_eq!(pack.skeleton.len(), 23);
            assert_eq!(pack.skeleton[0].name, "Hips");
            assert!(pack.skeleton[0].parent.is_none());
            for (index, joint) in pack.skeleton.iter().enumerate().skip(1) {
                let parent = joint.parent.expect("todos menos la cadera tienen padre");
                assert!(parent < index, "los padres van antes que los hijos");
            }
        }
    }

    #[test]
    fn pilots_have_a_rigged_body() {
        pilots_have_a_rigged_body_on(&crate::testing::DEMO_ROSTER);
    }
}
