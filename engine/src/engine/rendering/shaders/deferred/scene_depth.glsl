// For what is drawn over the finished picture, which has no jitter: it reads the depth of
// the scene here instead of being tested against it. Where the scene had a jitter or fewer
// pixels this is not its own depth but one drawn without either (`still_depth_pass.rs`). Needs
// `frame_uniforms.glsl` before it.
layout(set = 1, binding = 0) uniform sampler2D scene_depth;

// The depth of the scene behind this pixel.
float scene_depth_here() {
    // Not a `texelFetch`: vulkano does not see that as a read, and the draw would not wait.
    return textureLod(scene_depth, gl_FragCoord.xy / frame.output_size, 0.0).r;
}

// By how much of a pixel a corner's place is rounded, and the depth of a slope with it. At
// the horizon that is more than any share of the depth.
const float ROUNDING = 1.0 / 256.0;

// Whether nothing of the scene is in front of this pixel, or by this share of the depth at
// most: what is on a surface is rounded in another way than the surface. Reversed: nearer is
// larger.
bool is_in_front(float share, vec2 slope) {
    float rounded = ROUNDING * (abs(slope.x) + abs(slope.y));
    return gl_FragCoord.z >= scene_depth_here() * (1.0 - share) - rounded;
}
