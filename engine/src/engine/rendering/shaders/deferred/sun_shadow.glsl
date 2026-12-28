// The sun's shadow. The includer defines SHADOW_SET, and has `frame_uniforms.glsl`
// before this.
#include "shadow_cascades.glsl"

layout(set = SHADOW_SET, binding = 0) uniform sampler2DArrayShadow shadow_map;

// The filter along one axis: the mean of 5 taps, 1.5 texels apart, that each blend
// the 2 texels beside them. That is 8 texels, from 3 before the one at or before the
// point to 4 after it. They are read as 4 pairs, and one tap between the two of a
// pair blends them as the 5 taps would.
//
// `along` is how far the point is on the way to the next texel. Gives what each pair
// counts, and how far its tap is from its first texel.
void filter_pairs(float along, out vec4 weights, out vec4 between) {
    // Three of the 5 taps lie as the point does, two lie half a texel off.
    float here = 1.0 - along;
    float before_half = max(0.5 - along, 0.0);
    float after_half = max(along - 0.5, 0.0);
    float at_half = 1.0 - before_half - after_half;
    vec4 first = vec4(here, at_half, along + before_half, here + after_half);
    vec4 second = vec4(along + before_half, here + after_half, at_half, along);
    weights = first + second;
    between = second / weights;
}

// The mean of 5x5 taps, so the edge of a shadow is about 8 texels wide, read with 16.
// The sampler compares and blends 2x2 texels at each.
float filtered_shadow(int cascade, vec3 clip) {
    vec2 size = vec2(textureSize(shadow_map, 0).xy);
    vec2 texel = (clip.xy * 0.5 + 0.5) * size - 0.5;
    vec2 base = floor(texel);
    vec4 columns, rows, across, down;
    filter_pairs(texel.x - base.x, columns, across);
    filter_pairs(texel.y - base.y, rows, down);
    // To the middle of each pair's first texel. No texel that is read may be farther
    // than `SHADOW_FILTER`: a cascade fades out by where the filter ends.
    const vec4 PAIRS = vec4(-3.0, -1.0, 1.0, 3.0) + 0.5;
    across = (base.x + PAIRS + across) / size.x;
    down = (base.y + PAIRS + down) / size.y;
    float lit = 0.0;
    for (int y = 0; y < 4; ++y) {
        for (int x = 0; x < 4; ++x) {
            // Neighbours may be in other cascades, so the derivatives mean nothing.
            // They would only choose a mip level, and the map has one. `textureGrad`
            // is slow.
            lit += columns[x] * rows[y]
                * texture(shadow_map, vec4(across[x], down[y], cascade, clip.z));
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
