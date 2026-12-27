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

// How much of the sun reaches a point: 0 to 1. The point is relative to the
// camera. It is looked up off its surface, so that the surface does not shade
// itself: `normal_offset` texels at most, and the less the more it faces the sun.
float sun_shadow(vec3 relative_pos, vec3 normal, vec3 to_sun, float normal_offset) {
    float facing = dot(normal, to_sun);
    vec3 offset = normal * normal_offset * sqrt(max(1.0 - facing * facing, 0.0));
    float lit = 0.0;
    float rest = 1.0;
    for (int cascade = 0; cascade < 4 && rest > 0.0; ++cascade) {
        vec3 point = relative_pos + offset * frame.shadow_texels[cascade];
        vec3 clip = (frame.shadow_from_relative[cascade] * vec4(point, 1.0)).xyz;
        float weight = rest * cascade_weight(cascade, clip);
        if (weight > 0.0) {
            lit += weight * filtered_shadow(cascade, clip);
            rest -= weight;
        }
    }
    // Past the last cascade nothing casts a shadow.
    return lit + rest;
}
