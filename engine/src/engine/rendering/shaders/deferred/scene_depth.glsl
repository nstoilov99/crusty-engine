// For what is drawn over the finished picture. It has no jitter, and the scene had one, so
// it reads the scene's depth here instead of being tested against it. Needs
// `frame_uniforms.glsl` before it.
layout(set = 1, binding = 0) uniform sampler2D scene_depth;

// The depth of the scene behind this pixel. A jitter puts the pixel between four texels: on
// a flat surface the depth between them is that of the surface, for on screen it is linear.
float scene_depth_here() {
    vec2 at = gl_FragCoord.xy + frame.jitter - 0.5;
    vec2 first = floor(at);
    vec2 part = at - first;
    ivec2 last = textureSize(scene_depth, 0) - 1;
    ivec2 a = clamp(ivec2(first), ivec2(0), last);
    ivec2 b = clamp(ivec2(first) + 1, ivec2(0), last);
    float above = mix(texelFetch(scene_depth, a, 0).r,
                      texelFetch(scene_depth, ivec2(b.x, a.y), 0).r, part.x);
    float below = mix(texelFetch(scene_depth, ivec2(a.x, b.y), 0).r,
                      texelFetch(scene_depth, b, 0).r, part.x);
    return mix(above, below, part.y);
}

// What lies on a surface is rounded in another way than the surface: a hair further away
// is still in front. A share of this depth is the same share of the distance, which makes
// it 1 cm at 100 m.
const float SAME = 0.9999;

// Whether nothing of the scene is in front of this pixel. Reversed: nearer is larger.
bool is_in_front() {
    return gl_FragCoord.z >= scene_depth_here() * SAME;
}
