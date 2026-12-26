// The dirt on a motocross bike (see src/bike/model/muck.rs): the bike's own
// material, and over it the track's earth, in blotches that spread and join
// as it gets dirtier, and wet mud. How dirty the bike is comes in its mesh's
// tag, so all of a model share one material.

#import bevy_pbr::{
    forward_io::{FragmentOutput, VertexOutput},
    mesh_functions,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing},
}

// Must match MuckLook in src/bike/model/muck.rs.
struct MuckLook {
    dry: vec4<f32>,
    wet: vec4<f32>,
    front: vec4<f32>,
    rear: vec4<f32>,
    wheels: f32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100) var<uniform> look: MuckLook;

// Must match STEPS in src/bike/model/muck.rs.
const STEPS: f32 = 64.0;

fn hash(p: vec3<f32>) -> f32 {
    var q = fract(p * vec3(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let below = mix(
        mix(hash(i), hash(i + vec3(1.0, 0.0, 0.0)), u.x),
        mix(hash(i + vec3(0.0, 1.0, 0.0)), hash(i + vec3(1.0, 1.0, 0.0)), u.x),
        u.y,
    );
    let above = mix(
        mix(hash(i + vec3(0.0, 0.0, 1.0)), hash(i + vec3(1.0, 0.0, 1.0)), u.x),
        mix(hash(i + vec3(0.0, 1.0, 1.0)), hash(i + vec3(1.0, 1.0, 1.0)), u.x),
        u.y,
    );
    return mix(below, above, u.z);
}

// How much of a point is covered, whose own threshold is `grain`, where
// there is `much` of it (0 to 1).
fn covered(grain: f32, much: f32) -> f32 {
    return smoothstep(grain - 0.12, grain + 0.18, much * 1.25 - 0.1) * step(0.001, much);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    let tag = mesh_functions::get_tag(in.instance_index);
    if tag != 0u {
        let dry = f32(tag & 255u) / STEPS;
        let wet = f32((tag >> 8u) & 255u) / STEPS;
        // Where it is on the bike at rest (m; a wheel's turns with it).
        let placed = mesh_functions::get_world_from_local(in.instance_index);
        let off = in.world_position.xyz - placed[3].xyz;
        let size = max(dot(placed[0].xyz, placed[0].xyz), 1e-6);
        let at = vec3(
            dot(off, placed[0].xyz),
            dot(off, placed[1].xyz),
            dot(off, placed[2].xyz),
        ) / size;
        let coarse = noise(at * 21.0);
        let fine = noise(at * 75.0 + 11.0);
        let grain = 0.6 * coarse + 0.4 * fine;
        var reach = 1.0;
        if look.wheels > 0.5 {
            // The top of the tyre's blocks wears it off against the ground.
            let wheel = select(look.rear, look.front,
                abs(at.z - look.front.y) < abs(at.z - look.rear.y));
            let radius = length(at.yz - wheel.xy);
            reach = 1.0 - 0.5 * smoothstep(wheel.z - 0.011, wheel.z - 0.003, radius);
        } else {
            // Splashed up from below: less of it the higher.
            reach = mix(0.95, 0.12, smoothstep(0.2, 0.95, at.y));
        }
        let haze = 0.45 * dry * reach;
        let caked = covered(grain, dry * reach);
        let muddy = covered(0.75 * grain + 0.25 * noise(at * 9.0 + 5.0), wet * reach);
        // Speckled further up than it covers.
        let specks = step(0.8, noise(at * 130.0)) * step(0.62, coarse) * wet * (1.0 - muddy);
        let on = max(haze, 0.92 * caked);
        let mud = max(0.95 * muddy, 0.85 * specks);
        var color = pbr_input.material.base_color.rgb;
        color = mix(color, look.dry.rgb * (0.7 + 0.6 * fine), on);
        color = mix(color, look.wet.rgb * (0.65 + 0.7 * fine), mud);
        pbr_input.material.base_color = vec4(color, pbr_input.material.base_color.a);
        let rough = mix(pbr_input.material.perceptual_roughness, 0.95, on);
        pbr_input.material.perceptual_roughness = mix(rough, 0.38, mud);
        pbr_input.material.metallic *= 1.0 - max(on, mud);
    }
#endif

    pbr_input.material.base_color = alpha_discard(pbr_input.material, pbr_input.material.base_color);
    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
