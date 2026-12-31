// For what is drawn over the finished picture. It has no jitter, and the scene had one, so
// it reads the scene's depth here instead of being tested against it. Needs
// `frame_uniforms.glsl` before it.
layout(set = 1, binding = 0) uniform sampler2D scene_depth;

// Two texels are not of one surface if this share of the depth is between them.
const float A_STEP = 0.1;

// The depth of the scene behind this pixel. A jitter puts the pixel between four texels, and so
// does a scene that is drawn smaller. On screen the depth of a flat surface is linear, so
// between them it is exact. Beside an edge it would be a depth that nothing has. There it is
// that of the texel that the pixel is in, which shows a place a little away: `slope` is how
// much the depth of what is drawn changes in a pixel to the right and down, if it can be the
// surface itself.
float scene_depth_here(vec2 slope) {
    vec2 pixels_of_texel = frame.output_size / frame.render_size;
    vec2 place = gl_FragCoord.xy / pixels_of_texel + frame.jitter;
    vec2 middle = clamp(floor(place), vec2(0.0), frame.render_size - 1.0) + 0.5;
    // Not a `texelFetch`: vulkano does not see that as a read, and the draw would not wait.
    float own = textureLod(scene_depth, middle / frame.render_size, 0.0).r;
    if (place == middle) {
        return own;
    }
    vec2 at = place - 0.5;
    ivec2 last = textureSize(scene_depth, 0) - 1;
    // At the border the surface goes on from the last two texels.
    ivec2 first = clamp(ivec2(floor(at)), ivec2(0), max(last - 1, ivec2(0)));
    ivec2 next = min(first + 1, last);
    vec2 part = at - vec2(first);
    vec4 texels = vec4(texelFetch(scene_depth, first, 0).r,
                       texelFetch(scene_depth, ivec2(next.x, first.y), 0).r,
                       texelFetch(scene_depth, ivec2(first.x, next.y), 0).r,
                       texelFetch(scene_depth, next, 0).r);
    float nearest = max(max(texels.x, texels.y), max(texels.z, texels.w));
    float farthest = min(min(texels.x, texels.y), min(texels.z, texels.w));
    if (nearest - farthest > A_STEP * nearest) {
        // The sky has no slope, and nothing is behind it.
        return own > 0.0 ? own + dot((place - middle) * pixels_of_texel, slope) : own;
    }
    vec2 rows = mix(texels.xz, texels.yw, part.x);
    return mix(rows.x, rows.y, part.y);
}

// By how much of a pixel a corner's place is rounded, and the depth of a slope with it. At
// the horizon that is more than any share of the depth.
const float ROUNDING = 1.0 / 256.0;

// Whether nothing of the scene is in front of this pixel, or by this share of the depth at
// most: what is on a surface is rounded in another way than the surface. Reversed: nearer is
// larger.
bool is_in_front(float share, vec2 slope) {
    float rounded = ROUNDING * (abs(slope.x) + abs(slope.y));
    return gl_FragCoord.z >= scene_depth_here(slope) * (1.0 - share) - rounded;
}
