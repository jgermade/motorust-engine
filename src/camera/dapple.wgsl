// The light under water (see `dapple.rs`): the net of bright threads its
// rippled surface throws, on all that a rider's camera sees under it.

#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput

@group(0) @binding(0) var screen: texture_2d<f32>;
@group(0) @binding(1) var screen_sampler: sampler;

struct Dapple {
    world_from_clip: mat4x4<f32>,
    // The camera's part of the picture: its corner and its size (pixels).
    viewport: vec4<f32>,
    // xyz: towards the sun; w: how high the surface is (m).
    sun: vec4<f32>,
    bright: f32,
    now: f32,
    padding: vec2<f32>,
}

@group(0) @binding(2) var<uniform> dapple: Dapple;

#ifdef DEPTH
#ifdef DEPTH_MULTISAMPLED
@group(0) @binding(3) var depth: texture_depth_multisampled_2d;
#else
@group(0) @binding(3) var depth: texture_depth_2d;
#endif
#endif

// How wide the pattern is before it repeats (m), and how long a turn of it
// takes (s).
const TILE: f32 = 13.0;
const TURN: f32 = 1.6;
// From how far (m) it fades, and where there is none: nearer than the haze.
const FADES: vec2<f32> = vec2(45.0, 170.0);
// How deep it fades from the surface down, and how much is left of it there.
const DEEP: vec2<f32> = vec2(8.0, 75.0);
const LEFT: f32 = 0.6;
const LIGHT: vec3<f32> = vec3(0.78, 1.0, 0.94);

// The net of threads at a point: waves folded into one another a few times
// over, bright where they gather.
fn net(at: vec2<f32>, now: f32) -> f32 {
    let p = (at / TILE - floor(at / TILE)) * 6.2831853 - 250.0;
    var i = p;
    var c = 1.0;
    for (var n = 0; n < 4; n += 1) {
        let t = now * (1.0 - 3.5 / f32(n + 1));
        i = p + vec2(cos(t - i.x) + sin(t + i.y), sin(t - i.y) + cos(t + i.x));
        c += 1.0 / length(vec2(p.x / (sin(i.x + t) / 0.005), p.y / (cos(i.y + t) / 0.005)));
    }
    c = 1.17 - pow(c / 4.0, 1.4);
    return clamp(pow(abs(c), 8.0), 0.0, 1.6);
}

#ifdef DEPTH
// Where in the world what is seen at a pixel is.
fn world_at(pixel: vec2<f32>, near: f32) -> vec3<f32> {
    let share = (pixel - dapple.viewport.xy) / dapple.viewport.zw;
    let clip = vec4(share.x * 2.0 - 1.0, 1.0 - share.y * 2.0, near, 1.0);
    let world = dapple.world_from_clip * clip;
    return world.xyz / world.w;
}
#endif

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let color = textureSampleLevel(screen, screen_sampler, in.uv, 0.0);
#ifdef DEPTH
    let pixel = in.position.xy;
    let local = (pixel - dapple.viewport.xy) / dapple.viewport.zw;
    let near = textureLoad(depth, vec2<i32>(pixel), 0);
    let at = world_at(pixel, max(near, 1e-6));
    // (Before any way out, as a derivative wants.)
    let facing = normalize(cross(dpdy(at), dpdx(at)) + vec3(0.0, 1e-9, 0.0));
    let outside = any(local < vec2(0.0)) || any(local > vec2(1.0));
    let eye = world_at(dapple.viewport.xy + 0.5 * dapple.viewport.zw, 1.0);
    let far = distance(at, eye);
    let under = dapple.sun.w - at.y;
    if outside || near <= 0.0 || far > FADES.y || under < 0.5 {
        return color;
    }
    // Down along the sun's light, and most on what faces up.
    let slant = dapple.sun.xz / max(dapple.sun.y, 0.6);
    let point = at.xz + slant * under;
    let lit = mix(0.22, 1.0, smoothstep(0.05, 0.75, abs(facing.y)));
    let shown = lit * (1.0 - smoothstep(FADES.x, FADES.y, far))
        * mix(1.0, LEFT, smoothstep(DEEP.x, DEEP.y, under));
    // Two of them, one wider than the other, for it not to be seen to repeat.
    let threads = net(point, dapple.now / TURN + 23.0) * 0.65
        + net(point.yx * 0.43 + 3.1, dapple.now / (1.7 * TURN)) * 0.5;
    // As much light as it takes from between them, near enough.
    return vec4(color.rgb * (1.0 + shown * dapple.bright * (threads * LIGHT - 0.12)), color.a);
#else
    return color;
#endif
}
