// Drawn in ink (see `ink.rs`): the picture of a rider's camera as a cartoon
// is: its light in a few flat bands, and a dark line round what stands before
// something farther. The rest of the picture is copied as it is.

#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput

@group(0) @binding(0) var screen: texture_2d<f32>;
@group(0) @binding(1) var screen_sampler: sampler;

struct Ink {
    // The camera's part of the picture: its corner and its size (pixels).
    viewport: vec4<f32>,
    // How near the camera begins to see (m), how wide a line is (pixels),
    // and to a whole number of 16 bytes.
    near: f32,
    line: f32,
    padding: vec2<f32>,
}

@group(0) @binding(2) var<uniform> ink: Ink;

#ifdef DEPTH
#ifdef DEPTH_MULTISAMPLED
@group(0) @binding(3) var depth: texture_depth_multisampled_2d;
#else
@group(0) @binding(3) var depth: texture_depth_2d;
#endif
#endif

// How many bands of light there are, how soft the step from one to the next
// is (as a share of a band), and how much of the light's own play is left.
const BANDS: f32 = 6.0;
const SOFT: f32 = 0.2;
const KEPT: f32 = 0.35;
// How much purer the colours are.
const PURER: f32 = 1.1;
// How far a point must stand before what is beside it for a line, as a share
// of how far it is, and where it is all of the line.
const STEP: vec2<f32> = vec2(0.035, 0.09);
// From how far (m) the lines fade, and where there are none.
const FADES: vec2<f32> = vec2(70.0, 320.0);
// The ink: how dark a line is, and its colour.
const DARK: f32 = 0.75;
const INK: vec3<f32> = vec3(0.012, 0.012, 0.022);

// The shade as cartoons paint it: a second colour, leaning to lilac, never
// black. Up to what light, seen, it is the shade, and what is added to it.
const SHADE: f32 = 0.42;
const SHADE_TINT: vec3<f32> = vec3(0.95, 0.95, 1.12);
const SHADE_LIFT: vec3<f32> = vec3(0.012, 0.011, 0.02);

const LUMA: vec3<f32> = vec3(0.2126, 0.7152, 0.0722);

#ifdef DEPTH
// The depth at a pixel of the camera's part of the picture: how near it is,
// as a share of the nearest it sees (0, the sky). Across a flat face it
// changes evenly from one pixel to the next.
fn nearness(pixel: vec2<f32>) -> f32 {
    let inside = clamp(pixel, ink.viewport.xy, ink.viewport.xy + ink.viewport.zw - 1.0);
    return textureLoad(depth, vec2<i32>(inside), 0);
}

// How much of a line there is at `pixel`: where a thing ends before another,
// on the nearer of the two; none along a flat face, however it slopes.
fn line(pixel: vec2<f32>) -> f32 {
    let here = nearness(pixel);
    if here <= 0.0 {
        return 0.0;
    }
    let reach = ink.line;
    let across = 2.0 * here - nearness(pixel - vec2(reach, 0.0)) - nearness(pixel + vec2(reach, 0.0));
    let down = 2.0 * here - nearness(pixel - vec2(0.0, reach)) - nearness(pixel + vec2(0.0, reach));
    let before = max(across, down) / here;
    let far = ink.near / here;
    return smoothstep(STEP.x, STEP.y, before) * (1.0 - smoothstep(FADES.x, FADES.y, far));
}
#endif

// The colour round `uv`, its grain smoothed away but not its edges.
fn smoothed(uv: vec2<f32>, color: vec3<f32>, texel: vec2<f32>) -> vec3<f32> {
    var sum = color;
    var weight = 1.0;
    for (var i = 0; i < 8; i += 1) {
        let round = 0.785398 * f32(i);
        let reach = select(1.4, 2.8, i % 2 == 0) * ink.line;
        let other = textureSampleLevel(
            screen, screen_sampler, uv + vec2(cos(round), sin(round)) * reach * texel, 0.0).rgb;
        let apart = length(other - color) / (0.08 + dot(color, LUMA));
        let share = exp(-6.0 * apart * apart);
        sum += other * share;
        weight += share;
    }
    return sum / weight;
}

// The colour with its light in bands.
fn banded(color: vec3<f32>) -> vec3<f32> {
    let light = max(dot(color, LUMA), 1e-4);
    let seen = pow(min(light, 1.0), 1.0 / 2.2) * BANDS;
    let band = floor(seen) + smoothstep(0.5 - SOFT, 0.5 + SOFT, fract(seen));
    let flat_light = pow(mix(band, seen, KEPT) / BANDS, 2.2);
    let flat_color = color * flat_light / light;
    let pure = max(mix(vec3(flat_light), flat_color, PURER), vec3(0.0));
    let shade = 1.0 - smoothstep(0.5 * SHADE, SHADE, band / BANDS);
    return mix(pure, pure * SHADE_TINT + SHADE_LIFT, shade);
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let color = textureSampleLevel(screen, screen_sampler, in.uv, 0.0);
    let local = (in.position.xy - ink.viewport.xy) / ink.viewport.zw;
    if any(local < vec2(0.0)) || any(local > vec2(1.0)) {
        return color;
    }
    let texel = 1.0 / vec2<f32>(textureDimensions(screen));
#ifdef DEPTH
    // The sky as it is.
    if nearness(in.position.xy) <= 0.0 {
        return color;
    }
    let dark = DARK * line(in.position.xy);
#else
    let dark = 0.0;
#endif
    let flat_color = banded(smoothed(in.uv, color.rgb, texel));
    return vec4(mix(flat_color, INK, dark), color.a);
}
