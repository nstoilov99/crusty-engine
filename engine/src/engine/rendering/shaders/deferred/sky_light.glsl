// The light of the sky and of the ground below it, as surfaces get it: what a white one sends
// back, and what one of some roughness mirrors. The sky is the same on both sides of the sun,
// so half of the way around is enough. Needs `sky.glsl`, and SKY_LIGHT_WRITER to write it.

// `frame_uniforms::SKY_LIGHT_BINDING`.
#define SKY_LIGHT_BINDING 6

// Across, how far around from the sun, half the way; up, from straight below to straight
// above. Closer together at the sun and at the horizon.
const uvec2 SKY_LIGHT = uvec2(24, 32);
// The first is for white surfaces, the others for a roughness of 1/5, 2/5 and so on.
const uint SKY_LIGHT_LAYERS = 6;

#ifdef SKY_LIGHT_WRITER
layout(rgba16f, set = FRAME_SET, binding = SKY_LIGHT_BINDING) writeonly uniform image3D sky_light;
#else
layout(set = FRAME_SET, binding = SKY_LIGHT_BINDING) uniform sampler3D sky_light;
#endif

#ifndef SKY_WRITER
// What comes from a direction, without the sun: below the horizon from sunny ground.
vec3 from_around(vec3 towards) {
    return towards.z < 0.0 ? sky_frame.ground : sky(towards) + sky_frame.extra;
}
#endif

#ifndef SKY_LIGHT_WRITER
// Where a direction is in a layer, from 0 to 1.
vec2 sky_light_place(vec3 towards) {
    float around = acos(clamp(dot(sky_side(towards), sky_side(sky_frame.to_sun)), -1.0, 1.0));
    float up = asin(clamp(towards.z, -1.0, 1.0)) / (SKY_PI / 2.0);
    vec2 at = vec2(sqrt(around / SKY_PI), sign(up) * sqrt(abs(up)) * 0.5 + 0.5);
    // From the middle of the first texel to that of the last.
    return (at * vec2(SKY_LIGHT - 1) + 0.5) / vec2(SKY_LIGHT);
}

// `layer` may be between two.
vec3 sky_light_at(float layer, vec2 place) {
    vec3 at = vec3(place, (layer + 0.5) / float(SKY_LIGHT_LAYERS));
    return textureLod(sky_light, at, 0.0).rgb * sky_frame.brightness;
}

// What a white surface sends to the eye: the irradiance over pi.
vec3 sky_on_white(vec3 normal) {
    return sky_light_at(0.0, sky_light_place(normal));
}

// What comes from around a direction, over as wide a part as the roughness mirrors.
vec3 sky_mirrored(vec3 towards, float roughness) {
    float layer = roughness * float(SKY_LIGHT_LAYERS - 1);
    vec2 place = sky_light_place(towards);
    vec3 color = sky_light_at(max(layer, 1.0), place);
    // What is mirrored is as wide as the square of the roughness.
    return layer < 1.0 ? mix(from_around(towards), color, layer * layer) : color;
}
#endif
