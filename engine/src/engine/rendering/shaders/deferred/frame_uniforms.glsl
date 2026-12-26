// The matrices of one frame. The includer defines FRAME_SET and FRAME_BINDING.
// Rust uses the struct generated from this block (`frame_uniforms.rs`).
//
// Relative means world axes around the camera's position, so that no large
// numbers meet far from the origin.
layout(set = FRAME_SET, binding = FRAME_BINDING) uniform FrameUniforms {
    mat4 clip_from_relative;
    mat4 relative_from_clip;
    mat4 shadow_from_relative;  // to the shadow map's clip space
    vec3 camera_position;       // world space
} frame;

// Where the pixel at `uv` is, from the camera, given its stored depth.
vec3 relative_position(vec2 uv, float depth) {
    vec4 p = frame.relative_from_clip * vec4(uv * 2.0 - 1.0, depth, 1.0);
    return p.xyz / p.w;
}
