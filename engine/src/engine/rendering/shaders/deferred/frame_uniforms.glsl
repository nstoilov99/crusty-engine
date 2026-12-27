// The matrices of one frame. The includer defines FRAME_SET and FRAME_BINDING.
// Rust uses the struct generated from this block (`frame_uniforms.rs`).
//
// Relative means world axes around the camera's position, so that no large
// numbers meet far from the origin.

// The cascades of the sun's shadow map: `shadow::CASCADES`. Rust fills the arrays
// below from that constant, so the two cannot differ and compile.
#define SHADOW_CASCADES 4

layout(set = FRAME_SET, binding = FRAME_BINDING) uniform FrameUniforms {
    mat4 clip_from_relative;
    mat4 relative_from_clip;
    // To the clip space of each cascade of the shadow map (`shadow::Cascade`).
    mat4 shadow_from_relative[SHADOW_CASCADES];
    // How wide a texel of each cascade is, in metres. 0 if there is no shadow.
    vec4 shadow_texels;  // SHADOW_CASCADES of them
    // The last frame's `clip_from_relative`, with this frame's jitter: the jitter
    // is then no motion.
    mat4 last_clip_from_relative;
    vec3 camera_position;       // world space
    uint has_last;              // 0: nothing is known of the last frame
    vec3 last_camera_position;
    float shadow_map_size;      // in texels
    vec2 render_size;           // in pixels
    float shadow_caster_reach;  // `shadow::CASTER_REACH`
} frame;

// Where the pixel at `uv` is, from the camera, given its stored depth.
vec3 relative_position(vec2 uv, float depth) {
    vec4 p = frame.relative_from_clip * vec4(uv * 2.0 - 1.0, depth, 1.0);
    return p.xyz / p.w;
}

// A mesh's position, from a camera. The camera goes from the instance's
// position first: at 4 km a float steps by a quarter of a millimetre, and this
// difference is exact. `w` is the sum of the joint weights, which a mesh file
// may leave at another number than 1; the perspective divide takes it out.
vec4 relative_from_model(mat4 model, vec4 position, vec3 camera_position) {
    vec3 origin = model[3].xyz - camera_position;
    return vec4(mat3(model) * position.xyz + position.w * origin, position.w);
}
