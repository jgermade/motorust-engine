// The speed blur (see `speed_blur.rs`): under the bike, the road just
// ridden over, each pixel of a rider's camera's part of the picture as the
// average of a few samples taken from it towards where the road ahead
// vanishes, the lower and the faster, the further apart; over the bike and
// out to the sides it stays sharp, and the rest of the picture is copied as
// it is. Only the road, from one of its edges to the other as it bends,
// climbs and banks: the ground beside it, what is under it, what stands over
// it and the bikes near the camera (the rider's own and the others, by the
// shape of each, down to their tyres), told by their depth, stay sharp, and
// are left out of the samples of the road round them.

#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput

@group(0) @binding(0) var screen: texture_2d<f32>;
@group(0) @binding(1) var screen_sampler: sampler;

struct SpeedBlur {
    // The camera's part of the picture: its corner and its size (pixels).
    viewport: vec4<f32>,
    // Where the road ahead vanishes, and where the bike is, across and
    // down the viewport (0 to 1).
    center: vec2<f32>,
    keep: vec2<f32>,
    // How much it blurs (0 to 1), and the viewport's width over its height.
    strength: f32,
    aspect: f32,
    // How many of `bikes` there are.
    count: u32,
    padding: f32,
    // From the camera's clip space to the world, and from the world to the
    // road under the bike: across it to the right, up, and back along it.
    world_from_clip: mat4x4<f32>,
    road_from_world: mat4x4<f32>,
    // The road's edges, in that frame, every SPACING metres from ahead of
    // the bike to behind it: how far across and how high its left one is,
    // and its right one.
    sections: array<vec4<f32>, 16>,
    // The bikes nearest the camera, the rider's own among them.
    bikes: array<BikeShape, 8>,
}

// A bike, kept sharp: from the world to its own frame (across, up off its
// wheels as it leans, and back, from where it stands between its wheels),
// how far it reaches ahead of that and behind it, and how far under it its
// wheels hang, flying (m; the last unused).
struct BikeShape {
    local_from_world: mat4x4<f32>,
    reach: vec4<f32>,
}

@group(0) @binding(2) var<uniform> blur: SpeedBlur;

#ifdef DEPTH
#ifdef DEPTH_MULTISAMPLED
@group(0) @binding(3) var depth: texture_depth_multisampled_2d;
#else
@group(0) @binding(3) var depth: texture_depth_2d;
#endif
#endif

// How many samples each pixel is the average of.
const SAMPLES: i32 = 10;
// How far towards the vanishing point the samples reach at the most, a
// share of the way there.
const REACH: f32 = 0.12;
// How far out to either side of the bike (a share of the viewport's
// width) it blurs all it does, and from where on it stays sharp.
const WIDE: f32 = 0.28;
const WIDE_EDGE: f32 = 0.46;
// Where the depth cannot be read, how far round the bike (a share of the
// viewport's height) it stays sharp, and where it blurs as the rest under
// it (with the depth, the bike is told from the road by it instead).
const KEEP: f32 = 0.08;
const KEEP_EDGE: f32 = 0.24;
// How high over the road (m) what is drawn may be and still blur as the
// road, and from where on it stays sharp; and how far under it (the water,
// where the lap goes over it, is a little under its line).
const OVER_ROAD: f32 = 0.15;
const OVER_ROAD_EDGE: f32 = 0.35;
const UNDER_ROAD: f32 = 1.0;
const UNDER_ROAD_EDGE: f32 = 1.5;
// How far apart the sections of the road are (m), how far from its edges it
// blurs all it does, and over how much of it, at the ends of what the
// sections tell of it, it stops.
const SPACING: f32 = 2.0;
const EDGE: f32 = 0.2;
const ENDS: f32 = 3.0;
// A bike's shape, in its own frame (m): from a little under where its
// tyres touch the road up to over its rider's helmet; as wide as its tyres
// up to its axles (TYRES), and as its bars, its fairing and its rider's
// knees from a little higher (BODY, from LOW to HIGH); and how far past
// those it fades out (SOFT).
const BIKE_BOTTOM: f32 = -0.06;
const BIKE_TOP: f32 = 1.9;
const TYRES: f32 = 0.12;
const BODY: f32 = 0.55;
const LOW: f32 = 0.25;
const HIGH: f32 = 0.45;
const SOFT: f32 = 0.03;
// How far past its tyres a bike reaches behind (its tail, its exhausts)
// and ahead (m).
const TAIL_PAST: f32 = 0.3;
const NOSE_PAST: f32 = 0.1;

// How much of `local` (a point in a bike's frame) is the bike, 0 to 1.
fn in_bike(local: vec3<f32>, reach: vec4<f32>) -> f32 {
    let wide = mix(TYRES, BODY, smoothstep(LOW, HIGH, local.y));
    let along = max(-reach.x - NOSE_PAST - local.z, local.z - reach.y - TAIL_PAST);
    let past = max(max(along, abs(local.x) - wide), max(BIKE_BOTTOM - reach.z - local.y, local.y - BIKE_TOP));
    return 1.0 - smoothstep(0.0, SOFT, past);
}

// How much of `point` (in the world) is one of the bikes near the camera.
fn on_a_bike(point: vec3<f32>) -> f32 {
    var most = 0.0;
    for (var i = 0u; i < min(blur.count, 8u); i += 1u) {
        let shape = blur.bikes[i];
        let local = (shape.local_from_world * vec4(point, 1.0)).xyz;
        most = max(most, in_bike(local, shape.reach));
    }
    return most;
}

// The road's edges `back` metres behind the bike (ahead of it if negative).
fn edges(back: f32) -> vec4<f32> {
    let at = clamp(back / SPACING + 7.5, 0.0, 15.0);
    let first = min(i32(at), 14);
    return mix(blur.sections[first], blur.sections[first + 1], at - f32(first));
}

// How high the road between those `edges` is, `across` it.
fn road_height(edges: vec4<f32>, across: f32) -> f32 {
    let share = (across - edges.x) / max(edges.z - edges.x, 0.01);
    return mix(edges.y, edges.w, clamp(share, 0.0, 1.0));
}

// How much of `point` (in the world) is the road, 0 to 1.
fn on_road(point: vec3<f32>) -> f32 {
    let local = (blur.road_from_world * vec4(point, 1.0)).xyz;
    let sides = edges(local.z);
    let inside = min(local.x - sides.x, sides.z - local.x);
    let height = local.y - road_height(sides, local.x);
    return smoothstep(0.0, EDGE, inside)
        * (1.0 - smoothstep(OVER_ROAD, OVER_ROAD_EDGE, height))
        * (1.0 - smoothstep(UNDER_ROAD, UNDER_ROAD_EDGE, -height))
        * smoothstep(0.0, ENDS, 7.5 * SPACING - abs(local.z));
}

#ifndef DEPTH
// The point of the world at `clip` (across and up the viewport, -1 to 1),
// at the depth `z`.
fn world_at(clip: vec2<f32>, z: f32) -> vec3<f32> {
    let world = blur.world_from_clip * vec4(clip, z, 1.0);
    return world.xyz / world.w;
}
#endif

// How much of what is drawn at `at` (across and down the viewport, 0 to 1)
// is kept sharp: 0 on the road, 1 off it (the sky, the ground beside it, a
// wall) or on one of the bikes near the camera, its tyres too, wherever the
// road under it is. Where the depth cannot be read, the road is where it
// would be seen if nothing stood before it.
fn off_road(at: vec2<f32>, size: vec2<f32>) -> f32 {
#ifdef DEPTH
    let depth_size = vec2<f32>(textureDimensions(depth));
    let uv = (blur.viewport.xy + at * blur.viewport.zw) / size;
    let pixel = vec2<i32>(min(uv * depth_size, depth_size - 1.0));
    let z = textureLoad(depth, pixel, 0);
    // The sky, as far as it goes (Bevy's depth is 1 near, 0 at infinity).
    if z <= 0.0 {
        return 1.0;
    }
    let clip = vec4(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, z, 1.0);
    let world = blur.world_from_clip * clip;
    let point = world.xyz / world.w;
    return max(1.0 - on_road(point), on_a_bike(point));
#else
    let clip = vec2(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0);
    let near = (blur.road_from_world * vec4(world_at(clip, 1.0), 1.0)).xyz;
    let further = (blur.road_from_world * vec4(world_at(clip, 0.02), 1.0)).xyz;
    let way = further - near;
    if way.y >= -1e-6 {
        return 1.0;
    }
    // Down to the road's level under the bike, then to its level there.
    var local = near - way * (near.y / way.y);
    local = near + way * ((road_height(edges(local.z), local.x) - near.y) / way.y);
    let sides = edges(local.z);
    let inside = min(local.x - sides.x, sides.z - local.x);
    return 1.0 - smoothstep(0.0, EDGE, inside)
        * smoothstep(0.0, ENDS, 7.5 * SPACING - abs(local.z));
#endif
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let color = textureSampleLevel(screen, screen_sampler, in.uv, 0.0);
    let local = (in.position.xy - blur.viewport.xy) / blur.viewport.zw;
    if any(local < vec2(0.0)) || any(local > vec2(1.0)) {
        return color;
    }
    let shape = vec2(blur.aspect, 1.0);
    let bike = length((local - blur.keep) * shape);
    // Only under the bike, more the lower, all of it at the bottom; less
    // out to the sides, none at the edges.
    let under = smoothstep(blur.keep.y, 1.0, local.y);
    let side = 1.0 - smoothstep(WIDE, WIDE_EDGE, abs(local.x - blur.keep.x));
#ifdef DEPTH
    var amount = blur.strength * under * side;
#else
    var amount = blur.strength * under * side * smoothstep(KEEP, KEEP_EDGE, bike);
#endif
    if amount < 0.002 {
        return color;
    }
    let size = vec2<f32>(textureDimensions(screen));
    amount *= 1.0 - off_road(local, size);
    if amount < 0.002 {
        return color;
    }
    let step = (blur.center - local) * (amount * REACH / f32(SAMPLES - 1));
    // The samples of the road only, each as much as it is road.
    var sum = color.rgb;
    var weight = 1.0;
    for (var i = 1; i < SAMPLES; i += 1) {
        let at = clamp(local + step * f32(i), vec2(0.0), vec2(1.0));
        let uv = (blur.viewport.xy + at * blur.viewport.zw) / size;
        let road = 1.0 - off_road(at, size);
        sum += textureSampleLevel(screen, screen_sampler, uv, 0.0).rgb * road;
        weight += road;
    }
    return vec4(sum / weight, color.a);
}
