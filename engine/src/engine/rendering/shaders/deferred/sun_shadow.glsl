// The sun's shadow. The includer defines SHADOW_SET, and has `frame_uniforms.glsl`
// before this.
#include "shadow_cascades.glsl"

layout(set = SHADOW_SET, binding = 0) uniform sampler2DArrayShadow shadow_map;

// 5x5 taps (`SHADOW_TAPS`). The sampler compares and blends 2x2 texels at each,
// so the edge of a shadow is about 8 texels wide.
float filtered_shadow(int cascade, vec3 clip) {
    vec2 uv = clip.xy * 0.5 + 0.5;
    vec2 step = SHADOW_TAP_STEP / vec2(textureSize(shadow_map, 0).xy);
    float lit = 0.0;
    for (int x = -SHADOW_TAPS; x <= SHADOW_TAPS; ++x) {
        for (int y = -SHADOW_TAPS; y <= SHADOW_TAPS; ++y) {
            vec2 offset = vec2(x, y) * step;
            // No implicit derivatives: neighbours may be in other cascades.
            lit += textureGrad(
                shadow_map, vec4(uv + offset, cascade, clip.z), vec2(0.0), vec2(0.0));
        }
    }
    int across = 2 * SHADOW_TAPS + 1;
    return lit / float(across * across);
}

// How much of the sun reaches a point: 0 to 1. The point is relative to the
// camera. It is looked up off its surface, so that the surface does not shade
// itself: `normal_offset` texels at most, and the less the more it faces the sun.
float sun_shadow(vec3 relative_pos, vec3 normal, vec3 to_sun, float normal_offset) {
    float facing = dot(normal, to_sun);
    vec3 offset = normal * normal_offset * sqrt(max(1.0 - facing * facing, 0.0));
    vec4 weights = cascade_weights(relative_pos);
    float shade = 0.0;
    for (int cascade = 0; cascade < SHADOW_CASCADES; ++cascade) {
        if (weights[cascade] > 0.0) {
            vec3 point = relative_pos + offset * frame.shadow_texels[cascade];
            vec3 clip = (frame.shadow_from_relative[cascade] * vec4(point, 1.0)).xyz;
            shade += weights[cascade] * (1.0 - filtered_shadow(cascade, clip));
        }
    }
    return 1.0 - shade;
}
