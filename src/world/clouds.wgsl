// Clouds seen from close by: the sea of them under a circuit high in the sky,
// heaped by the vertex shader round each camera, and the body of a storm the
// road goes into, a mesh of its own. Puffs of three sizes over one another,
// lit from the side by a low sun, blue in their shade (see
// src/world/clouds.rs).

#import bevy_pbr::{
    forward_io::{Vertex, VertexOutput},
    mesh_functions,
    mesh_view_bindings as view_bindings,
    mesh_view_bindings::{globals, view},
    pbr_functions::main_pass_post_lighting_processing,
    pbr_types,
    view_transformations::position_world_to_clip,
}

struct Clouds {
    // The colour of the clouds in the sun and in the shade (linear light).
    lit: vec4<f32>,
    shade: vec4<f32>,
    // xyz: towards the sun, or nothing where it does not come in; w: how much
    // lightning lights them now.
    sun: vec4<f32>,
    // Of a storm's: x: how long it is; y: 0 for its inside, 1 for the puffs
    // outside, 2 for the veils across its mouths, 3 for the mist round its
    // puffs; zw: how high it is where
    // the sun begins to reach it, and at its top (m).
    // Of a sea: x: how high it reaches; y: how deep the hollows between its
    // puffs; zw: how far from the lap's middle the banks begin to rise out of
    // it, and where they are at their highest (m).
    sea: vec4<f32>,
    // xy: the lap's middle; z: 1 for a sea, 0 for a mesh; w: how fast they
    // drift (m/s).
    lap: vec4<f32>,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> clouds: Clouds;

// How wide the puffs are (m), and how much of the height is of each.
const PUFFS: vec3<f32> = vec3(64.0, 21.0, 7.5);
const HEIGHTS: vec3<f32> = vec3(0.56, 0.3, 0.14);
// The banks on the horizon: how wide and how high (m).
const BANK: vec2<f32> = vec2(520.0, 150.0);
// How far from the camera the smallest puffs are smoothed away (m).
const SMALL_FADE: vec2<f32> = vec2(120.0, 500.0);
// And the middling ones, partly: far off, a sea of them looks choppy.
const MIDDLE_FADE: vec2<f32> = vec2(220.0, 1300.0);
// The broad swells, seen from high up: how wide (m), and how much darker the
// hollows between them are.
const SWELL: f32 = 310.0;
const SWELL_SHADE: f32 = 0.3;

// Which way the outside of a storm faces at `here` as a whole, level: broad
// folds, for its puffs not to be lit each as a ball of its own.
fn sun_side(here: vec3<f32>) -> vec3<f32> {
    let fold = heaps(vec2(here.x + 0.4 * here.y, here.z - 0.4 * here.y) / 150.0 + 71.0);
    return vec3(-fold.y, 0.0, -fold.z);
}

fn hash2(p: vec2<f32>) -> vec2<f32> {
    let q = vec2(dot(p, vec2(127.1, 311.7)), dot(p, vec2(269.5, 183.3)));
    return fract(sin(q) * 43758.5453);
}

// Round heaps, one to each unit square, running softly into one another:
// how high they are at `p` (0 to 1, about), and how it changes along x and y.
fn heaps(p: vec2<f32>) -> vec3<f32> {
    let cell = floor(p);
    let f = p - cell;
    var sum = vec3(0.0);
    var weight = 0.0;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let step = vec2(f32(i), f32(j));
            let r = hash2(cell + step);
            let to = step + 0.5 + 0.7 * (r - 0.5) - f;
            let tall = 0.65 + 0.35 * fract(r.x * 7.0 + r.y);
            let flat = 1.25 + 0.6 * r.y;
            let high = tall - dot(to, to) * flat;
            let w = exp2(16.0 * high);
            sum += w * vec3(high, 2.0 * flat * to);
            weight += w;
        }
    }
    return sum / weight;
}

// The heaps of all sizes at `p` (m): how high (0 to 1, about), and the slope
// of it (a metre). How much there is of the small ones and the middling.
fn billows(p: vec2<f32>, small: f32, middling: f32) -> vec3<f32> {
    let t = globals.time * clouds.lap.w;
    let a = heaps((p + vec2(1.0, 0.3) * t) / PUFFS.x);
    let b = heaps((p + vec2(0.7, 0.75) * t) / PUFFS.y + 13.0);
    // (Where the middling ones are smoothed away, as high as on the average.)
    var sum = HEIGHTS.x * vec3(a.x, a.yz / PUFFS.x)
        + HEIGHTS.y * mix(vec3(0.55, 0.0, 0.0), vec3(b.x, b.yz / PUFFS.y), middling);
    if (small > 0.0) {
        let c = heaps((p + vec2(1.3, -0.2) * t) / PUFFS.z + 29.0);
        sum += small * HEIGHTS.z * vec3(c.x, c.yz / PUFFS.z);
    }
    return sum;
}

// How much there is of the middling puffs, `far` from the camera.
fn middling(far: f32) -> f32 {
    return 1.0 - 0.8 * smoothstep(MIDDLE_FADE.x, MIDDLE_FADE.y, far);
}

// How high the banks far out stand over the sea at `p` (m).
fn banks(p: vec2<f32>) -> f32 {
    let out = smoothstep(clouds.sea.z, clouds.sea.w, distance(p, clouds.lap.xy));
    if (out <= 0.0) {
        return 0.0;
    }
    let t = globals.time * clouds.lap.w;
    let high = heaps((p + vec2(1.0, 0.3) * t) / BANK.x + 5.0).x;
    return out * BANK.y * max(high - 0.12, 0.0);
}

// How far from the nearest of its mouths a storm's body is, `along` it (m).
fn from_mouth(along: f32) -> f32 {
    return min(along, clouds.sea.x - along);
}

@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    var at = mesh_functions::mesh_position_local_to_world(
        world_from_local, vec4(vertex.position, 1.0));
    if (clouds.lap.z > 0.5) {
        // The sea goes with each camera, and its heaps stay where they are.
        let xz = vertex.position.xz + view.world_position.xz;
        let far = length(vertex.position.xz);
        let puff = billows(xz, 1.0 - smoothstep(SMALL_FADE.x, SMALL_FADE.y, far), middling(far)).x;
        let y = clouds.sea.x + clouds.sea.y * (puff - 1.0) + banks(xz) * (0.6 + 0.6 * puff);
        at = vec4(xz.x, y, xz.y, 1.0);
    }
#ifdef VERTEX_NORMALS
#ifdef VERTEX_UVS_A
    if (clouds.lap.z < 0.5 && clouds.sea.y > 2.5) {
        // The mist round a puff: a square that faces the camera, in front of
        // most of the puff.
        let to = view.world_position.xyz - at.xyz;
        let near = min(0.45 * vertex.normal.x, 0.5 * length(to));
        at = vec4(at.xyz + near * normalize(to)
            + view.world_from_view[0].xyz * vertex.uv.x * vertex.normal.x
            + view.world_from_view[1].xyz * vertex.uv.y * vertex.normal.y, 1.0);
    }
#endif
#endif
    out.world_position = at;
    out.position = position_world_to_clip(at.xyz);
#ifdef VERTEX_NORMALS
    out.world_normal = mesh_functions::mesh_normal_local_to_world(
        vertex.normal, vertex.instance_index);
#endif
#ifdef VERTEX_UVS_A
    out.uv = vertex.uv;
#endif
#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    out.instance_index = vertex.instance_index;
#endif
    return out;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let here = in.world_position.xyz;
    let away = here - view.world_position.xyz;
    let far = length(away);
    let small = 1.0 - smoothstep(SMALL_FADE.x, SMALL_FADE.y, far);
    var alpha = 1.0;
#ifdef VERTEX_UVS_A
    // Mist: thick in the middle of its puff and torn at its edge. First of
    // all, and nothing more where there is none of it: there are many sheets
    // of it one behind another.
    let is_mist = clouds.lap.z < 0.5 && clouds.sea.y > 2.5;
    let mist_out = length(in.uv);
    if (is_mist) {
        let p = vec2(here.x + 0.5 * here.y, here.z - 0.8 * here.y);
        alpha = smoothstep(1.0, 0.78, mist_out) * smoothstep(20.0, 60.0, far);
        if (alpha > 0.0) {
            let torn = heaps((p + globals.time * vec2(1.5, 0.6)) / 17.0).x;
            alpha *= 0.95 * smoothstep(1.02, 0.5, mist_out + 0.75 * (0.5 - torn));
        }
    }
#endif
    // The way the mesh faces, for the banks and the storm's body.
    let across = dpdx(here);
    let down = dpdy(here);
    var flat = normalize(cross(down, across));
    if (dot(flat, away) > 0.0) {
        flat = -flat;
    }
#ifdef VERTEX_UVS_A
    // (After the derivatives, which are not to be taken past a discard.)
    if (is_mist && alpha < 0.004) {
        discard;
    }
#endif

    var normal: vec3<f32>;
    var high: f32;
    if (clouds.lap.z > 0.5) {
        let puff = billows(here.xz, small, middling(far));
        let out = smoothstep(clouds.sea.z, clouds.sea.w, distance(here.xz, clouds.lap.xy));
        let steep = clouds.sea.y * 1.5 + out * 60.0;
        let own = normalize(vec3(-puff.y * steep, 1.0, -puff.z * steep));
        // (The far banks' own shape, under their puffs.)
        normal = normalize(own + 0.9 * out * flat);
        high = puff.x;
    } else if (clouds.sea.y > 0.5) {
        // The puffs outside a storm: round, a little lumpy.
        let p = vec2(here.x + 0.7 * here.y, here.z - 0.6 * here.y);
        let puff = billows(p, 0.0, 1.0);
        high = 0.35 + 0.65 * puff.x;
#ifdef VERTEX_NORMALS
        var round = in.world_normal;
#ifdef VERTEX_UVS_A
        if (clouds.sea.y > 2.5) {
            // (As if it were a ball.)
            round = view.world_from_view[0].xyz * in.uv.x
                + view.world_from_view[1].xyz * in.uv.y
                + view.world_from_view[2].xyz * 0.7;
        }
#endif
        normal = normalize(normalize(round)
            - 5.0 * vec3(puff.y, 0.7 * puff.y - 0.6 * puff.z, puff.z));
#else
        normal = flat;
#endif
    } else {
#ifdef VERTEX_UVS_A
        // (Its smallest puffs hardly show: many, they look like rock.)
        let puff = billows(in.uv, 0.35 * small, 1.0);
        high = puff.x;
        // Its mouths are ragged: they end in puffs.
        if (from_mouth(in.uv.x) < 46.0 * (0.72 - high)) {
            discard;
        }
        // The mesh's own axes on its surface.
        var facing = normalize(in.world_normal);
        if (dot(facing, away) > 0.0) {
            facing = -facing;
        }
        let du = dpdx(in.uv);
        let dv = dpdy(in.uv);
        let across_p = cross(down, facing);
        let down_p = cross(facing, across);
        let tangent = across_p * du.x + down_p * dv.x;
        let bitangent = across_p * du.y + down_p * dv.y;
        let scale = inverseSqrt(max(max(dot(tangent, tangent), dot(bitangent, bitangent)), 1e-12));
        normal = normalize(
            facing - 11.0 * scale * (tangent * puff.y + bitangent * puff.z));
#endif
    }

    if (clouds.lap.z < 0.5 && clouds.sea.y > 0.5) {
        // One puff's shade runs into the next one's.
        normal = normalize(normal + 0.9 * vec3(0.0, clamp((here.y - clouds.sea.z) / 180.0, -0.6, 1.0), 0.0)
            + 0.7 * sun_side(here));
    }

    let sun = clouds.sun.xyz;
    // The body of a storm is softer than the heaps of the sea.
    let soft = 1.0 - clouds.lap.z;
    let light = smoothstep(-0.35 - 0.4 * soft, 0.85 + 0.3 * soft, dot(normal, sun));
    var color = mix(clouds.shade.rgb, clouds.lit.rgb, light);
    if (clouds.lap.z > 0.5) {
        let swell = heaps((here.xz + vec2(1.0, 0.3) * globals.time * clouds.lap.w) / SWELL + 47.0).x;
        color *= 1.0 - SWELL_SHADE * (1.0 - smoothstep(0.15, 0.7, swell));
    }
    let outside = clouds.lap.z < 0.5 && clouds.sea.y > 0.5;
    if (outside) {
        // The sun is on its top, and hardly on its foot, which is dark.
        let up = smoothstep(clouds.sea.z - 40.0, clouds.sea.w, here.y);
        color = mix(clouds.shade.rgb * (0.75 + 0.5 * up), clouds.lit.rgb,
            light * (0.14 + 0.86 * up * up));
        // (Seen from within, through its mouths: dark.)
        if (clouds.sea.y < 1.5 && dot(in.world_normal, away) > 0.0) {
            color = 0.3 * clouds.shade.rgb;
        }
    }
    // Darker down between the puffs, whose light comes from above.
    color *= mix(mix(0.66, 0.8, soft), 1.06, smoothstep(0.1, 0.85, high));
    // Towards the sun, the light comes through their edges.
    let way = away / max(far, 1.0);
    let through = pow(max(dot(way, sun), 0.0), 5.0)
        * pow(1.0 - abs(dot(way, normal)), 2.0);
    color += 0.5 * through * clouds.lit.rgb;
    // Soft at their edges, where the light goes round them.
    let edge = pow(1.0 - abs(dot(way, normal)), 3.0);
    color = mix(color, clouds.lit.rgb, (0.3 - 0.2 * soft) * edge * (0.4 + 0.6 * light));
#ifdef DISTANCE_FOG
    // In a storm the sun does not reach the sea either: a camera is in one
    // where its haze is close.
    if (clouds.lap.z > 0.5) {
        let dark = 1.0 - smoothstep(300.0, 2600.0, view_bindings::fog.be.y);
        let gloom = view_bindings::fog.base_color.rgb * (0.45 + 0.9 * light * high);
        color = mix(color, gloom, dark);
    }
#endif
    // Lightning, from within: some puffs more than others.
    let struck = clouds.sun.w * (0.25 + 0.75 * smoothstep(0.35, 0.9, high));
    color += struck * vec3(0.5, 0.58, 0.85);

    var pbr_input = pbr_types::pbr_input_new();
    pbr_input.frag_coord = in.position;
    pbr_input.world_position = in.world_position;
    pbr_input.material.flags = pbr_types::STANDARD_MATERIAL_FLAGS_FOG_ENABLED_BIT
        | pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT;
#ifdef VERTEX_UVS_A
    if (outside && clouds.sea.y > 1.5 && clouds.sea.y < 2.5) {
        // A veil: torn at its edge, and it parts as one comes to it.
        let p = in.uv * 58.0 + vec2(0.0, 40.0) + 0.3 * here.xz;
        let torn = heaps((p + globals.time * vec2(3.0, 1.0)) / 23.0).x;
        alpha = 0.72 * smoothstep(1.0, 0.45, length(in.uv) + 0.5 * (0.5 - torn));
        alpha *= smoothstep(14.0, 95.0, far) * (0.7 + 0.5 * torn);
        color = clouds.shade.rgb * (0.55 + 0.45 * torn) + struck * vec3(0.4, 0.46, 0.7);
        alpha = clamp(alpha, 0.0, 1.0);
    }
#endif
    return main_pass_post_lighting_processing(pbr_input, vec4(color, alpha));
}
