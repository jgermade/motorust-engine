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
    // Of a storm's body: x: how long it is; y: how far its puffs stand out.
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
const SMALL_FADE: vec2<f32> = vec2(250.0, 900.0);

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
// of it (a metre).
fn billows(p: vec2<f32>, small: f32) -> vec3<f32> {
    let t = globals.time * clouds.lap.w;
    let a = heaps((p + vec2(1.0, 0.3) * t) / PUFFS.x);
    let b = heaps((p + vec2(0.7, 0.75) * t) / PUFFS.y + 13.0);
    var sum = HEIGHTS.x * vec3(a.x, a.yz / PUFFS.x) + HEIGHTS.y * vec3(b.x, b.yz / PUFFS.y);
    if (small > 0.0) {
        let c = heaps((p + vec2(1.3, -0.2) * t) / PUFFS.z + 29.0);
        sum += small * HEIGHTS.z * vec3(c.x, c.yz / PUFFS.z);
    }
    return sum;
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
        let puff = billows(xz, 1.0 - smoothstep(SMALL_FADE.x, SMALL_FADE.y, far)).x;
        let y = clouds.sea.x + clouds.sea.y * (puff - 1.0) + banks(xz) * (0.6 + 0.6 * puff);
        at = vec4(xz.x, y, xz.y, 1.0);
    }
#ifdef VERTEX_UVS_A
#ifdef VERTEX_NORMALS
    if (clouds.lap.z < 0.5 && clouds.sea.y > 0.0) {
        // A storm heaps up outside, but for its mouths.
        let grown = smoothstep(4.0, 45.0, from_mouth(vertex.uv.x));
        let out = mesh_functions::mesh_normal_local_to_world(
            vertex.normal, vertex.instance_index);
        at += vec4(out * clouds.sea.y * grown * (billows(vertex.uv, 0.0).x - 0.4), 0.0);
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
    // The way the mesh faces, for the banks and the storm's body.
    let across = dpdx(here);
    let down = dpdy(here);
    var flat = normalize(cross(down, across));
    if (dot(flat, away) > 0.0) {
        flat = -flat;
    }

    var normal: vec3<f32>;
    var high: f32;
    if (clouds.lap.z > 0.5) {
        let puff = billows(here.xz, small);
        let out = smoothstep(clouds.sea.z, clouds.sea.w, distance(here.xz, clouds.lap.xy));
        let steep = clouds.sea.y * 1.5 + out * 60.0;
        let own = normalize(vec3(-puff.y * steep, 1.0, -puff.z * steep));
        // (The far banks' own shape, under their puffs.)
        normal = normalize(own + 0.9 * out * flat);
        high = puff.x;
    } else {
#ifdef VERTEX_UVS_A
        // (Its smallest puffs hardly show: many, they look like rock.)
        let puff = billows(in.uv, 0.35 * small);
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
            facing - (11.0 + 0.1 * clouds.sea.y) * scale * (tangent * puff.y + bitangent * puff.z));
#endif
    }

    let sun = clouds.sun.xyz;
    // The body of a storm is softer than the heaps of the sea.
    let soft = 1.0 - clouds.lap.z;
    let light = smoothstep(-0.35 - 0.4 * soft, 0.85 + 0.3 * soft, dot(normal, sun));
    var color = mix(clouds.shade.rgb, clouds.lit.rgb, light);
    // The outside of a storm seen from within, through its mouths: dark.
    if (clouds.sea.y > 0.0 && clouds.lap.z < 0.5 && dot(in.world_normal, away) > 0.0) {
        color = 0.3 * clouds.shade.rgb;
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
    return main_pass_post_lighting_processing(pbr_input, vec4(color, 1.0));
}
