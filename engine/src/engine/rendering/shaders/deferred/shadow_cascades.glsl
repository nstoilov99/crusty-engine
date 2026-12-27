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
