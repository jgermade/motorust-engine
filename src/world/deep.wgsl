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
    mouth: vec4<f32>,
    way: vec4<f32>,
    up: vec4<f32>,
}
@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> surface: Surface;
// The ripples, one tile of them over and over: red and green, which way they
// lean; blue, how high they are; alpha, how torn the foam is.
@group(#{MATERIAL_BIND_GROUP}) @binding(1) var ripples: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(2) var ripples_sampler: sampler;

// How wide a tile of them is over the open sea (m), the swell's and the
// ripples' on it, and which way each drifts (m/s).
const TILES: vec2<f32> = vec2(115.0, 41.0);
const DRIFTS: vec4<f32> = vec4(1.5, 0.7, -0.9, 1.1);
// Round the whirlpool the water turns all as one, so that nothing in it is
// torn nor begins again: how fast (rad/s), how many tiles go round it, how
// wide each is towards its eye (m), and how far round it winds as it nears
// it (tiles for each metre); for its long bands and its ripples.
const TURNS: vec2<f32> = vec2(0.05, 0.062);
const ROUND: vec2<f32> = vec2(7.0, 23.0);
const DEEP: vec2<f32> = vec2(74.0, 27.0);
const WINDS: vec2<f32> = vec2(0.011, 0.03);
const TAU: f32 = 6.2831853;
// How wide the foam is round the way in through the water (m).
const LIP: f32 = 2.2;

struct Water {
    // Which way it leans (x and z).
    lean: vec2<f32>,
    height: f32,
    foam: f32,
}

// The open sea, from two tiles drifting over each other.
fn open_sea(at: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, t: f32) -> Water {
    let a = textureSampleGrad(ripples, ripples_sampler, (at + DRIFTS.xy * t) / TILES.x, dx / TILES.x, dy / TILES.x);
    let b = textureSampleGrad(ripples, ripples_sampler, (at + DRIFTS.zw * t) / TILES.y, dx / TILES.y, dy / TILES.y);
    let lean = (a.rg * 2.0 - 1.0) * 0.6 + (b.rg * 2.0 - 1.0) * 0.4;
    return Water(lean, 0.6 * a.b + 0.4 * b.b, 0.0);
}

// The whirlpool, from two tiles laid round its eye, long the way it turns.
fn whirling(from_eye: vec2<f32>, far: f32, dx: vec2<f32>, dy: vec2<f32>, t: f32) -> Water {
    let out = from_eye / far;
    let on = vec2(-out.y, out.x);
    // (How the angle and the distance change from pixel to pixel, worked out:
    // the angle itself jumps where it ends.)
    let angle = atan2(from_eye.y, from_eye.x) / TAU;
    let round_by = vec2(dot(on, dx), dot(on, dy)) / (TAU * far);
    let out_by = vec2(dot(out, dx), dot(out, dy));
    var tiles: array<vec4<f32>, 2>;
    for (var k = 0; k < 2; k++) {
        let place = vec2(ROUND[k] * (angle - TURNS[k] * t / TAU) + WINDS[k] * far, far / DEEP[k]);
        let step_x = vec2(ROUND[k] * round_by.x + WINDS[k] * out_by.x, out_by.x / DEEP[k]);
        let step_y = vec2(ROUND[k] * round_by.y + WINDS[k] * out_by.y, out_by.y / DEEP[k]);
        tiles[k] = textureSampleGrad(ripples, ripples_sampler, place, step_x, step_y);
    }
    // Low and long: hardly any slope the way they go.
    let slope = (tiles[0].rg * 2.0 - 1.0) * 0.55 + (tiles[1].rg * 2.0 - 1.0) * 0.45;
    let lean = on * slope.x * 0.3 + out * slope.y;
    let torn = 0.6 * tiles[0].a + 0.4 * tiles[1].a;
    return Water(lean, 0.6 * tiles[0].b + 0.4 * tiles[1].b, smoothstep(0.52, 0.8, torn));
}

fn sky(way: vec3<f32>) -> vec3<f32> {
    let up = clamp(way.y, 0.0, 1.0);
    return mix(surface.horizon.rgb, surface.zenith.rgb, pow(up, 0.55));
}

// How far out of the way in through the water a point of it is (m), below
// nought in it: large where there is none.
fn past_the_mouth(at: vec3<f32>) -> f32 {
    if (surface.mouth.w <= 0.0) {
        return 1e3;
    }
    let from_it = at - surface.mouth.xyz;
    let into = dot(from_it, surface.way.xyz);
    if (into < -4.0 || into > surface.way.w || dot(from_it, surface.up.xyz) < surface.up.w) {
        return 1e3;
    }
    let share = max(into, 0.0) / surface.way.w;
    return length(from_it - surface.way.xyz * into) - surface.mouth.w * (1.0 - 0.4 * share);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    let t = globals.time;
    let at = in.world_position.xyz;
    let dx = dpdx(at.xz);
    let dy = dpdy(at.xz);
    // The way into the glass is open.
    let past = past_the_mouth(at);
    if (past < 0.0) {
        discard;
    }
    let look = normalize(view.world_position.xyz - at);

    let from_eye = at.xz - surface.eye.xy;
    let far = max(length(from_eye), 1.0);
    let pool = select(0.0, 1.0 - smoothstep(0.72, 1.0, far / max(surface.eye.z, 1.0)), surface.eye.z > 0.0);
    var water = Water(vec2(0.0), 0.0, 0.0);
    if (pool < 1.0) {
        water = open_sea(at.xz, dx, dy, t);
    }
    if (pool > 0.0) {
        let round = whirling(from_eye, far, dx, dy, t);
        water = Water(mix(water.lean, round.lean, pool), mix(water.height, round.height, pool), pool * round.foam);
    }
    let base = normalize(in.world_normal);
    let normal = normalize(base - vec3(water.lean.x, 0.0, water.lean.y) * 0.55);

    var color: vec3<f32>;
    if (is_front) {
        // From the air: the sky in it, the more the lower it is looked at,
        // the sun's glitter, and the water's own colour.
        let facing = clamp(dot(normal, look), 0.0, 1.0);
        let mirror = 0.02 + 0.5 * pow(1.0 - facing, 5.0);
        let back = reflect(-look, normal);
        let glint = clamp(dot(back, surface.sun.xyz), 0.0, 1.0);
        let glitter = pow(glint, 130.0) * 1.6 + pow(glint, 18.0) * 0.16;
        // (Lighter where a crest is thin, darker down towards the eye.)
        let down = clamp((surface.eye.w - at.y) / 55.0, 0.0, 1.0);
        let body = surface.water.rgb * (0.65 + 0.9 * water.height) * mix(1.25, 0.8, down);
        color = mix(body, sky(back), mirror) + surface.sunlight.rgb * glitter;
        let light = 0.35 * surface.zenith.rgb + 0.55 * surface.sunlight.rgb;
        let lip = 1.0 - smoothstep(0.0, LIP, past);
        color = mix(color, light, max(0.42 * water.foam, 0.8 * lip));
    } else {
        // From under it: overhead, the sky through a round window; past its
        // edge, only the deep mirrored; and the light it throws all over.
        let up = clamp(dot(-normal, look), 0.0, 1.0);
        let window = smoothstep(0.6, 0.8, up);
        let deep = vec3(0.012, 0.12, 0.17);
        let bright = 0.5 * surface.zenith.rgb + 0.35 * surface.horizon.rgb + vec3(0.08, 0.32, 0.34);
        // A net of bright threads: where two heights cross.
        let other = textureSample(ripples, ripples_sampler, (at.zx - DRIFTS.xy * t) / 67.0).b;
        let threads = pow(clamp(1.0 - 5.0 * abs(water.height - other), 0.0, 1.0), 4.0);
        color = mix(deep, bright, window) + vec3(0.28, 0.62, 0.6) * threads * (0.2 + 0.7 * window);
        // The sun, broken up.
        let through = pow(clamp(dot(-look, normalize(surface.sun.xyz + vec3(water.lean.x, 0.6, water.lean.y))), 0.0, 1.0), 40.0);
        color += surface.sunlight.rgb * through * 1.4;
    }

    var pbr_input = pbr_types::pbr_input_new();
    pbr_input.frag_coord = in.position;
    pbr_input.world_position = in.world_position;
    pbr_input.material.flags = pbr_types::STANDARD_MATERIAL_FLAGS_FOG_ENABLED_BIT
        | pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT;
    return main_pass_post_lighting_processing(pbr_input, vec4(color, 1.0));
}
