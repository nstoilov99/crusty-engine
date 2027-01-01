// The light of the sky and of the ground below it, as surfaces get it: what a white one sends
// back, and what one of some roughness mirrors. The sky is the same on both sides of the sun,
// so half of the way around is enough. Needs `sky.glsl`, and SKY_LIGHT_WRITER to write it.
#ifdef SKY_LIGHT_WRITER
#define SKY_LIGHT_ACCESS writeonly
#else
#define SKY_LIGHT_ACCESS readonly
#endif

// `frame_uniforms::SKY_LIGHT_BINDING`.
#define SKY_LIGHT_BINDING 6

// Across, how far around from the sun, half the way; up, from straight below to straight
// above. Closer together at the sun and at the horizon.
const uvec2 SKY_LIGHT = uvec2(24, 32);
// The first is for white surfaces, the others for a roughness of 1/5, 2/5 and so on.
const uint SKY_LIGHT_LAYERS = 6;

layout(std430, set = FRAME_SET, binding = SKY_LIGHT_BINDING) SKY_LIGHT_ACCESS buffer SkyLight {
    vec4 colors[SKY_LIGHT.x * SKY_LIGHT.y * SKY_LIGHT_LAYERS];
} sky_light;

#ifndef SKY_WRITER
// What comes from a direction, without the sun: below the horizon from sunny ground.
vec3 from_around(vec3 towards) {
    return towards.z < 0.0 ? sky_frame.ground : sky(towards) + sky_frame.extra;
}
#endif

#ifndef SKY_LIGHT_WRITER
// Where a direction is in a layer.
vec2 sky_light_place(vec3 towards) {
    float around = acos(clamp(dot(sky_side(towards), sky_side(sky_frame.to_sun)), -1.0, 1.0));
    float up = asin(clamp(towards.z, -1.0, 1.0)) / (SKY_PI / 2.0);
    return vec2(sqrt(around / SKY_PI), sign(up) * sqrt(abs(up)) * 0.5 + 0.5)
        * vec2(SKY_LIGHT - 1);
}

vec3 sky_light_row(uint i, float along) {
    return mix(sky_light.colors[i].rgb, sky_light.colors[i + 1].rgb, along);
}

vec3 sky_light_at(uint layer, vec2 place) {
    uvec2 corner = min(uvec2(place), SKY_LIGHT - 2);
    vec2 past = place - vec2(corner);
    uint i = (layer * SKY_LIGHT.y + corner.y) * SKY_LIGHT.x + corner.x;
    return mix(sky_light_row(i, past.x), sky_light_row(i + SKY_LIGHT.x, past.x), past.y);
}

// What a white surface sends to the eye: the irradiance over pi.
vec3 sky_on_white(vec3 normal) {
    return sky_light_at(0, sky_light_place(normal));
}

// What comes from around a direction, over as wide a part as the roughness mirrors.
vec3 sky_mirrored(vec3 towards, float roughness) {
    float layer = roughness * float(SKY_LIGHT_LAYERS - 1);
    vec2 place = sky_light_place(towards);
    if (layer < 1.0) {
        // What is mirrored is as wide as the square of the roughness.
        return mix(from_around(towards), sky_light_at(1, place), layer * layer);
    }
    uint low = min(uint(layer), SKY_LIGHT_LAYERS - 2);
    return mix(sky_light_at(low, place), sky_light_at(low + 1, place), layer - float(low));
}
#endif
