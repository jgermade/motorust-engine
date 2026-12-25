// The surface of the sea over a circuit that goes under it, from the air and
// from under the water, and its whirlpool (see src/world/deep.rs).

#import bevy_pbr::{
    forward_io::VertexOutput,
    mesh_view_bindings::{globals, view},
    pbr_functions::main_pass_post_lighting_processing,
    pbr_types,
}

struct Surface {
    eye: vec4<f32>,
    sun: vec4<f32>,
    zenith: vec4<f32>,
    horizon: vec4<f32>,
    sunlight: vec4<f32>,
    water: vec4<f32>,
}
@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> surface: Surface;

// How fast the whirlpool turns at its wall (m/s), and how long its pattern is
// carried along before it begins again (s): two of them, one fading out as
// the other comes in.
const SWIRL: f32 = 46.0;
const CARRIED: f32 = 5.0;
// How far the ripples and the foam are seen (m).
const RIPPLES: vec2<f32> = vec2(60.0, 900.0);

fn hash(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2(0.1031, 0.1030));
    let r = q + dot(q, q.yx + 33.33);
    return fract((r.x + r.y) * r.x);
}

fn noise(p: vec2<f32>) -> f32 {
    let cell = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash(cell), hash(cell + vec2(1.0, 0.0)), u.x),
        mix(hash(cell + vec2(0.0, 1.0)), hash(cell + vec2(1.0, 1.0)), u.x),
        u.y,
    );
}

// How high the ripples are at a point of the water.
fn ripples(p: vec2<f32>, t: f32) -> f32 {
    return 0.55 * noise(p * 0.085 + vec2(0.31, 0.12) * t)
        + 0.3 * noise(p * 0.21 + vec2(-0.42, 0.37) * t)
        + 0.15 * noise(p * 0.6 + vec2(0.7, -0.9) * t);
}

fn tilt(p: vec2<f32>, t: f32) -> vec2<f32> {
    let e = 0.9;
    let here = ripples(p, t);
    return vec2(ripples(p + vec2(e, 0.0), t) - here, ripples(p + vec2(0.0, e), t) - here) / e;
}

// The pattern of light a rippled surface throws: a net of bright threads.
fn net(p: vec2<f32>, t: f32) -> f32 {
    let a = noise(p * 0.16 + vec2(0.35, 0.2) * t);
    let b = noise(p * 0.19 + vec2(-0.3, 0.33) * t + 17.0);
    let threads = 1.0 - abs(a - b) * 3.2;
    return pow(clamp(threads, 0.0, 1.0), 5.0);
}

// A point of the whirlpool carried round for `s` seconds.
fn carried(from_eye: vec2<f32>, far: f32, s: f32) -> vec2<f32> {
    let turn = SWIRL * s / max(far, 40.0);
    let c = cos(turn);
    let n = sin(turn);
    return vec2(from_eye.x * c - from_eye.y * n, from_eye.x * n + from_eye.y * c);
}

// The foam of the whirlpool: long streaks round it.
fn streaks(from_eye: vec2<f32>, far: f32, s: f32) -> f32 {
    let p = carried(from_eye, far, s);
    let round = atan2(p.y, p.x);
    // (Whole times round, for the streaks to meet where the angle ends.)
    let a = vec2(cos(round), sin(round)) * 5.0;
    let long = noise(vec2(far * 0.16, 0.0) + a * 1.3);
    let fine = noise(vec2(far * 0.55, 9.0) + a * 3.1);
    return smoothstep(0.52, 0.86, 0.62 * long + 0.38 * fine + 0.06);
}

fn sky(way: vec3<f32>) -> vec3<f32> {
    let up = clamp(way.y, 0.0, 1.0);
    return mix(surface.horizon.rgb, surface.zenith.rgb, pow(up, 0.55));
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    let t = globals.time;
    let at = in.world_position.xyz;
    let to_eye = view.world_position.xyz - at;
    let distance = length(to_eye);
    let look = to_eye / max(distance, 1e-3);
    let near = 1.0 - smoothstep(RIPPLES.x, RIPPLES.y, distance);

    let from_eye = at.xz - surface.eye.xy;
    let far = length(from_eye);
    let pool = select(0.0, 1.0 - smoothstep(0.72, 1.0, far / max(surface.eye.z, 1.0)), surface.eye.z > 0.0);

    // Carried round, twice over, out of step.
    let phase = fract(t / CARRIED);
    let other = fract(phase + 0.5);
    let share = abs(phase * 2.0 - 1.0);
    let first = mix(at.xz, carried(from_eye, far, phase * CARRIED), pool);
    let second = mix(at.xz, carried(from_eye, far, other * CARRIED), pool);
    let lean = mix(tilt(first, t), tilt(second, t), share) * mix(0.35, 1.0, near);
    let base = normalize(in.world_normal);
    let normal = normalize(base + vec3(-lean.x, 0.0, -lean.y) * 1.5);

    var color: vec3<f32>;
    if (is_front) {
        // From the air: the sky in it, the more the lower it is looked at,
        // the sun's glitter, and the water's own colour.
        let facing = clamp(dot(normal, look), 0.0, 1.0);
        let mirror = 0.03 + 0.97 * pow(1.0 - facing, 5.0);
        let back = reflect(-look, normal);
        let glitter = pow(clamp(dot(back, surface.sun.xyz), 0.0, 1.0), 220.0) * 9.0
            + pow(clamp(dot(back, surface.sun.xyz), 0.0, 1.0), 24.0) * 0.35;
        // (Lighter where a crest is thin.)
        let thin = clamp(lean.x * surface.sun.x + lean.y * surface.sun.z, 0.0, 0.5);
        let body = surface.water.rgb * (1.0 + 2.2 * thin + 0.5 * pool);
        color = mix(body, sky(back), mirror) + surface.sunlight.rgb * glitter;
        let foam = mix(streaks(from_eye, far, phase * CARRIED),
            streaks(from_eye, far, other * CARRIED), share) * pool;
        let light = 0.35 * surface.zenith.rgb + 0.55 * surface.sunlight.rgb;
        color = mix(color, light, 0.75 * foam);
    } else {
        // From under it: overhead, the sky through a round window; past its
        // edge, only the deep mirrored; and the light it throws all over.
        let up = clamp(dot(-normal, look), 0.0, 1.0);
        let window = smoothstep(0.6, 0.8, up);
        let deep = vec3(0.012, 0.12, 0.17);
        let bright = 0.5 * surface.zenith.rgb + 0.35 * surface.horizon.rgb + vec3(0.08, 0.32, 0.34);
        let threads = mix(net(first, t), net(second, t), share) * near;
        color = mix(deep, bright, window) + vec3(0.28, 0.62, 0.6) * threads * (0.25 + 0.9 * window);
        // The sun, broken up.
        let through = pow(clamp(dot(-look, normalize(surface.sun.xyz + vec3(lean.x, 0.6, lean.y))), 0.0, 1.0), 40.0);
        color += surface.sunlight.rgb * through * 1.4;
    }

    var pbr_input = pbr_types::pbr_input_new();
    pbr_input.frag_coord = in.position;
    pbr_input.world_position = in.world_position;
    pbr_input.material.flags = pbr_types::STANDARD_MATERIAL_FLAGS_FOG_ENABLED_BIT
        | pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT;
    return main_pass_post_lighting_processing(pbr_input, vec4(color, 1.0));
}
