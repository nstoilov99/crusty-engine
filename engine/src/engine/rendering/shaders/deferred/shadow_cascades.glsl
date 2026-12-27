// Which cascades of the sun's shadow map a point gets its shadow from. The
// includer has `frame_uniforms.glsl` before this.

// How far from a point its shadow is filtered, in texels.
const float SHADOW_FILTER = 4.0;
// The texels along the inside of a box over which its cascade fades out.
const float SHADOW_FADE = 128.0;

// How much of the shadow at `clip`, in a cascade's clip space, that cascade
// gives: 1 well inside its box, 0 outside. The next one gives the rest.
float cascade_weight(int cascade, vec3 clip) {
    float texel = frame.shadow_texels[cascade];
    float half_size = 0.5 * frame.shadow_map_size;
    // The clip space also holds the casters between the box and the sun.
    float depth_range = texel * frame.shadow_map_size + frame.shadow_caster_reach;
    float depth = (clip.z - 1.0) * depth_range / texel + half_size;
    vec3 from_middle = abs(vec3(clip.xy * half_size, depth));
    float farthest = max(max(from_middle.x, from_middle.y), from_middle.z);
    return clamp((half_size - SHADOW_FILTER - farthest) / SHADOW_FADE, 0.0, 1.0);
}

// How a point's shadow is split between the cascades. The shares and `none`
// sum to 1.
struct CascadeShares {
    // Each cascade's share: the smallest box that holds the point gives it,
    // fading into the next one along its inside.
    float of[SHADOW_CASCADES];
    // The point in each cascade's clip space. Only set where the share is.
    vec3 clip[SHADOW_CASCADES];
    // What is past the last cascade, where nothing casts a shadow.
    float none;
};

// The shares of a point relative to the camera, looked up `offset` texels off
// it: in each cascade, that many of its own texels. Every shader that names a
// point's cascades walks them through this, so that they agree.
CascadeShares cascade_shares(vec3 relative_pos, vec3 offset) {
    CascadeShares shares;
    for (int i = 0; i < SHADOW_CASCADES; ++i) {
        shares.of[i] = 0.0;
        shares.clip[i] = vec3(0.0);
    }
    shares.none = 1.0;
    // Nothing is left past a box that holds the point well inside; a texel of 0
    // is a frame without a shadow.
    for (int i = 0; i < SHADOW_CASCADES && shares.none > 0.0 && frame.shadow_texels[i] > 0.0;
         ++i) {
        vec3 point = relative_pos + offset * frame.shadow_texels[i];
        shares.clip[i] = (frame.shadow_from_relative[i] * vec4(point, 1.0)).xyz;
        shares.of[i] = shares.none * cascade_weight(i, shares.clip[i]);
        shares.none -= shares.of[i];
    }
    return shares;
}
