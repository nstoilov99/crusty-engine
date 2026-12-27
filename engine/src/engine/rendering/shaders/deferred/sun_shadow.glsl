// The sun's shadow. The includer defines SHADOW_SET, and has `frame_uniforms.glsl`
// before this.
#include "shadow_cascades.glsl"

layout(set = SHADOW_SET, binding = 0) uniform sampler2DArrayShadow shadow_map;

// 5x5 taps, 1.5 texels apart. The sampler compares and blends 2x2 texels at each,
// so the edge of a shadow is about 8 texels wide.
float filtered_shadow(int cascade, vec3 clip) {
    vec2 uv = clip.xy * 0.5 + 0.5;
    float lit = 0.0;
    for (int x = -2; x <= 2; ++x) {
        for (int y = -2; y <= 2; ++y) {
            vec2 offset = vec2(x, y) * 1.5 / frame.shadow_map_size;
            lit += texture(shadow_map, vec4(uv + offset, cascade, clip.z));
        }
    }
    return lit / 25.0;
}

// How far off its surface a point's shadow is looked up, in texels, so that the
// surface does not shade itself: `normal_offset` at most, and the less the more
// it faces the sun.
vec3 shadow_offset(vec3 normal, vec3 to_sun, float normal_offset) {
    float facing = dot(normal, to_sun);
    return normal * normal_offset * sqrt(max(1.0 - facing * facing, 0.0));
}

// How much of the sun reaches a point: 0 to 1. The point is relative to the
// camera, and is looked up off its surface (`shadow_offset`).
float sun_shadow(vec3 relative_pos, vec3 normal, vec3 to_sun, float normal_offset) {
    CascadeShares shares = cascade_shares(relative_pos, shadow_offset(normal, to_sun, normal_offset));
    float lit = 0.0;
    for (int cascade = 0; cascade < SHADOW_CASCADES; ++cascade) {
        if (shares.of[cascade] > 0.0) {
            lit += shares.of[cascade] * filtered_shadow(cascade, shares.clip[cascade]);
        }
    }
    // Past the last cascade nothing casts a shadow.
    return lit + shares.none;
}
