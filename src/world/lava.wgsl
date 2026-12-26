// Lava: plates of dark crust drifting on the melt, which shows in the cracks
// between them and, here and there, in open pools; hotter along the shore,
// and down a fall drawn out into streaks with little crust left. It gives its
// own light, and takes none (see src/world/lava.rs).

#import bevy_pbr::{
    forward_io::VertexOutput,
    mesh_view_bindings::{globals, view},
    pbr_functions::main_pass_post_lighting_processing,
    pbr_types,
}

// xy: corner of the shore map (m, x and z); zw: its size (m), 0 without one.
@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> shore_area: vec4<f32>;
// Red: how far the shore is (see src/world/sea.rs, `ShoreMap`).
@group(#{MATERIAL_BIND_GROUP}) @binding(1) var shore_map: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(2) var shore_sampler: sampler;
// x: how fast it runs (m/s); y: 1 where it runs down the mesh's own
// coordinates (a stream, a fall), 0 where it lies on the world's (a lake);
// z: how open it is, without crust (0 to 1); w: metres to each unit of the
// mesh's coordinates.
@group(#{MATERIAL_BIND_GROUP}) @binding(3) var<uniform> flow: vec4<f32>;

// What the shore map holds in red. Must match src/world/sea.rs.
const SHORE_NEAR: f32 = -10.0;
const SHORE_FAR: f32 = 40.0;

// How wide the plates are (m), and the smaller ones they break into.
const PLATE: f32 = 13.0;
const CRUMB: f32 = 3.6;
// How far from the camera the cracks blend into their average (m), where
// they would shimmer.
const CRACK_FADE: vec2<f32> = vec2(260.0, 900.0);

fn hash2(p: vec2<f32>) -> vec2<f32> {
    let q = vec2(dot(p, vec2(127.1, 311.7)), dot(p, vec2(269.5, 183.3)));
    return fract(sin(q) * 43758.5453);
}

fn noise(p: vec2<f32>) -> f32 {
    let cell = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash2(cell).x;
    let b = hash2(cell + vec2(1.0, 0.0)).x;
    let c = hash2(cell + vec2(0.0, 1.0)).x;
    let d = hash2(cell + vec2(1.0, 1.0)).x;
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// How far `p` is from the nearest edge between plates one unit wide (x), and
// a number of its plate's own (y). The plates sway where they float.
fn plates(p: vec2<f32>, t: f32) -> vec2<f32> {
    let cell = floor(p);
    let f = fract(p);
    var nearest = 8.0;
    var second = 8.0;
    var own = 0.0;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let step = vec2(f32(i), f32(j));
            let r = hash2(cell + step);
            let at = step + 0.5 + 0.36 * sin(t * (0.5 + r.y) + 6.2832 * r) - f;
            let d = length(at);
            if (d < nearest) {
                second = nearest;
                nearest = d;
                own = r.x;
            } else if (d < second) {
                second = d;
            }
        }
    }
    return vec2(second - nearest, own);
}

// The colour of rock as hot as `heat` (linear light): black, a dull red,
// orange, and at the hottest a pale yellow.
fn glow(heat: f32) -> vec3<f32> {
    let red = vec3(0.3, 0.012, 0.001) * smoothstep(0.05, 0.4, heat);
    let orange = vec3(1.0, 0.17, 0.004) * smoothstep(0.35, 0.8, heat);
    let yellow = vec3(0.7, 0.5, 0.06) * smoothstep(0.76, 1.1, heat);
    return red + orange + yellow;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let t = globals.time;
    let runs = flow.y > 0.5;
    var at = in.world_position.xz;
#ifdef VERTEX_UVS_A
    if (runs) {
        at = in.uv * flow.w;
    }
#endif
    // A lake's drifts slowly one way; what runs does so down its length, its
    // plates drawn out.
    var p = at - vec2(0.55, 0.35) * t * flow.x;
    if (runs) {
        p = vec2(at.x, (at.y - t * flow.x) * mix(0.75, 0.22, flow.z));
    }
    // (Bent, so that no crack is straight.)
    p += (vec2(noise(p * 0.11), noise(p * 0.11 + 37.0)) - 0.5) * 9.0;
    p += (vec2(noise(p * 0.6), noise(p * 0.6 + 11.0)) - 0.5) * 1.3;

    // Hot and cold stretches, wandering.
    let warmth = noise(at / 70.0 + vec2(0.021, -0.013) * t);
    let plate = plates(p / PLATE, t * 0.05);
    let crumb = plates(p / CRUMB, t * 0.09);
    let distance = length(in.world_position.xyz - view.world_position.xyz);
    let far = smoothstep(CRACK_FADE.x, CRACK_FADE.y, distance);
    let blur = clamp(fwidth(p.x) + fwidth(p.y), 0.0, PLATE);

    // The cracks between the great plates, wide and bright, and the thin
    // ones that break them, only where it is warm.
    let wide = mix(0.045, 0.15, warmth) + 0.3 * flow.z;
    // (Pale at their middle, a dull red at their edges.)
    let crack = pow(1.0 - smoothstep(0.0, wide + blur / PLATE, plate.x), 1.6);
    let thin = (1.0 - smoothstep(0.0, 0.12 + blur / CRUMB, crumb.x))
        * smoothstep(0.35, 0.75, warmth + 0.35 * flow.z);
    // Open melt, where a plate has sunk.
    let sunk = smoothstep(0.86 - 0.5 * flow.z, 0.98, plate.y + 0.12 * (warmth - 0.5));
    var heat = max(
        max(1.05 * crack, 0.5 * thin),
        sunk * (0.32 + 0.4 * noise(p * 0.5 + 5.0) + 0.3 * noise(p * 1.9)),
    );
    // From afar, what they come to all together.
    heat = mix(heat, 0.22 + 0.26 * warmth + 0.4 * flow.z, far);

    // Hotter against the shore, where the crust breaks on it.
    let uv = (at - shore_area.xy) / max(shore_area.zw, vec2(1.0));
    let stored = textureSample(shore_map, shore_sampler, clamp(uv, vec2(0.0), vec2(1.0)));
    let mapped = !runs && shore_area.z > 1.0
        && all(uv >= vec2(0.0)) && all(uv <= vec2(1.0));
    if (mapped) {
        let shore = mix(SHORE_NEAR, SHORE_FAR, stored.r) + 2.5 * (noise(at * 0.3) - 0.5);
        heat = max(heat, 0.98 * (1.0 - smoothstep(0.6, 5.0, shore)));
    }
    // A slow breath, stretch by stretch.
    heat *= 0.93 + 0.12 * sin(t * 0.7 + 12.0 * warmth);

    // The crust: near black, a little lighter in patches, warmed from under
    // its edges.
    let grain = noise(p * 1.7) * 0.6 + noise(p * 5.1) * 0.4;
    let crust = vec3(0.017, 0.014, 0.014) * (0.55 + 1.1 * grain)
        + vec3(0.05, 0.007, 0.001) * (1.0 - smoothstep(0.0, 0.5, plate.x));
    let color = crust + glow(heat);

    var pbr_input = pbr_types::pbr_input_new();
    pbr_input.frag_coord = in.position;
    pbr_input.world_position = in.world_position;
    pbr_input.material.flags = pbr_types::STANDARD_MATERIAL_FLAGS_FOG_ENABLED_BIT
        | pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT;
    return main_pass_post_lighting_processing(pbr_input, vec4(color, 1.0));
}
