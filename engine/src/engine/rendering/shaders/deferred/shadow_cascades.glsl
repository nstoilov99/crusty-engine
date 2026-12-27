// Which cascades of the sun's shadow map a point gets its shadow from. The
// includer has `frame_uniforms.glsl` before this.

// The filter's taps to each side of a point (`sun_shadow.glsl`), and the texels from
// one to the next.
const int SHADOW_TAPS = 2;
const float SHADOW_TAP_STEP = 1.5;
// How far from a point its shadow is filtered, in texels: the sampler reads the
// texel beside each tap too.
const float SHADOW_FILTER = float(SHADOW_TAPS) * SHADOW_TAP_STEP + 1.0;
// The texels along the inside of a box over which its cascade fades out.
const float SHADOW_FADE = 128.0;

// How much of the shadow at `clip`, in a cascade's clip space, that cascade
// gives: 1 well inside its box, 0 outside. The next one gives the rest.
float cascade_weight(int cascade, vec3 clip) {
    vec4 box_from_clip = frame.shadow_box_from_clip[cascade];
    float half_size = box_from_clip.x;
    vec3 from_middle = abs(clip * box_from_clip.xyz + vec3(0.0, 0.0, box_from_clip.w));
    float farthest = max(max(from_middle.x, from_middle.y), from_middle.z);
    return clamp((half_size - SHADOW_FILTER - farthest) / SHADOW_FADE, 0.0, 1.0);
}

// How much of a point's shadow each cascade gives. What is missing to 1 has no
// shadow: nothing past the last cascade casts one, and in a frame without a shadow
// the boxes have no size. The point is relative to the camera, and on its surface,
// not off it (`sun_shadow`): that would move the edges of the boxes.
vec4 cascade_weights(vec3 relative_pos) {
    vec4 weights = vec4(0.0);
    float rest = 1.0;
    for (int cascade = 0; cascade < SHADOW_CASCADES; ++cascade) {
        vec3 clip = (frame.shadow_from_relative[cascade] * vec4(relative_pos, 1.0)).xyz;
        weights[cascade] = rest * cascade_weight(cascade, clip);
        rest -= weights[cascade];
    }
    return weights;
}
