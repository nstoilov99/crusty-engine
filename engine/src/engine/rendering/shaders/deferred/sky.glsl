// The sky of a frame. The includer defines FRAME_SET, and SKY_WRITER if it writes the view
// instead of reading it. Rust uses the struct generated from the block (`sky_pass.rs`).
// `frame_uniforms::SKY_BINDING` and `SKY_VIEW_BINDING`.
#define SKY_BINDING 3
#define SKY_VIEW_BINDING 4

layout(set = FRAME_SET, binding = SKY_BINDING) uniform Sky {
    vec3 to_sun;
    uint exists;          // 0: the scene has no sky, and nothing else here counts
    vec3 above_air;       // the sun's light before the air takes some
    float haze_scatters;  // by the kilometre at the ground, as the next ones
    vec3 disc;            // the colour of the sun itself
    float haze_lost;
    vec3 night;           // what is always there
    float fog;            // how much of the light a metre of it takes, up to the base
    vec3 air_scatters;
    float fog_base;       // a height in the world
    vec3 ozone_absorbs;
    float fog_falloff;     // the metres over which it thins to 1/e, from the base up
    vec3 extra;           // what surfaces get more than the sky has, so that one sees at night
    float brightness;     // the pictures of the sky are to be multiplied with this
    vec3 ground;          // what sunny ground sends up, from below the horizon
} sky_frame;

// The sky by direction: across, how far around from the sun, half the way; up, from the
// horizon to straight above. Both closer together at the start, and up most: just after
// sunset the edge of the ground's shadow is a narrow band over the horizon.
const uvec2 SKY_VIEW = uvec2(128, 128);

#ifdef SKY_WRITER
layout(rgba16f, set = FRAME_SET, binding = SKY_VIEW_BINDING) writeonly uniform image2D sky_view;
#else
layout(set = FRAME_SET, binding = SKY_VIEW_BINDING) uniform sampler2D sky_view;
#endif

const float SKY_PI = 3.14159265359;
// In radians, seen from the ground.
const float SUN_RADIUS = 0.0047;

// The horizontal part of a direction, with unit length. Any for one that has none.
vec2 sky_side(vec3 towards) {
    float side = length(towards.xy);
    return side > 1e-6 ? towards.xy / side : vec2(1.0, 0.0);
}

#ifndef SKY_WRITER
// The colour of the sky towards a direction of unit length, in linear light and without
// the sun's disc. Below the horizon it is the horizon's on that side.
vec3 sky(vec3 towards) {
    float around = acos(clamp(dot(sky_side(towards), sky_side(sky_frame.to_sun)), -1.0, 1.0));
    float up = asin(clamp(towards.z, 0.0, 1.0));
    vec2 at = vec2(sqrt(around / SKY_PI), pow(up / (SKY_PI / 2.0), 1.0 / 3.0));
    // From the middle of the first texel to that of the last.
    at = (at * vec2(SKY_VIEW - 1) + 0.5) / vec2(SKY_VIEW);
    return textureLod(sky_view, at, 0.0).rgb * sky_frame.brightness;
}
#endif

// The sun itself, to add to the sky.
vec3 sun_disc(vec3 towards) {
    // As good as the angle for one this small, where a cosine has few digits left.
    float away = distance(towards, sky_frame.to_sun);
    float share = towards.z < 0.0 ? 0.0 : 1.0 - smoothstep(SUN_RADIUS - 0.0003, SUN_RADIUS + 0.0003, away);
    return sky_frame.disc * share;
}

// How much the fog leaves of the light along `ray`, 0 to 1. `start` is the height the ray
// starts at. The sum along the ray, as a formula: up to the base the fog is even, over
// it `exp(-height)`.
float left_by_fog(float start, vec3 ray) {
    // Heights over the base from here on, in `fog_falloff`s.
    float low = (start - sky_frame.fog_base + min(ray.z, 0.0)) / sky_frame.fog_falloff;
    float rise = abs(ray.z) / sky_frame.fog_falloff;
    float even = clamp(-low, 0.0, rise);
    float thinning = rise - even;
    // The mean of exp(-h) for h from 0 to `thinning`: near 0 its digits cancel out.
    float mean = thinning < 0.01 ? 1.0 - thinning * (0.5 - thinning / 6.0)
                                 : (1.0 - exp(-thinning)) / thinning;
    float over = exp(-max(low, 0.0)) * mean;
    float share = rise > 1e-9 ? (even + thinning * over) / rise : over;
    return exp(-sky_frame.fog * length(ray) * share);
}
