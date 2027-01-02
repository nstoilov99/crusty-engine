// The matrices of one frame. The includer defines FRAME_SET and FRAME_BINDING.
// Rust uses the struct generated from this block (`frame_uniforms.rs`).
//
// Relative means world axes around the camera's position, so that no large
// numbers meet far from the origin.
#define SHADOW_CASCADES 4  // `shadow::CASCADES`

layout(set = FRAME_SET, binding = FRAME_BINDING) uniform FrameUniforms {
    mat4 clip_from_relative;
    mat4 relative_from_clip;
    // `clip_from_relative` without the jitter: for what is drawn over the finished picture.
    mat4 still_clip_from_relative;
    // To the clip space of each cascade of the shadow map (`shadow::Cascade`).
    mat4 shadow_from_relative[SHADOW_CASCADES];
    // How wide a texel of each cascade is, in metres. 0 if there is no shadow.
    vec4 shadow_texels;
    // From that clip space to texels from the middle of the box, a cube: `clip * xyz`,
    // and `w` more in depth. `x` and `y` are half the map's width, in every cascade.
    vec4 shadow_texels_from_clip[SHADOW_CASCADES];
    // The last frame's `clip_from_relative`, with this frame's jitter: the jitter
    // is then no motion.
    mat4 last_clip_from_relative;
    // What the ground is painted with, by the layers of the weights: each one's place in
    // Materials, and how many metres one picture of it is wide. 0 for a layer without one.
    uvec4 paint_materials;
    vec4 paint_metres;
    vec3 camera_position;       // world space
    uint has_last;              // 0: nothing is known of the last frame
    vec3 last_camera_position;
    uint has_probes;            // 0: nothing of `hearth.glsl` is to be read
    vec2 render_size;           // of what the scene is drawn to, in pixels
    vec2 jitter;                // so many of those pixels to the right and down
    vec2 output_size;           // of the finished picture, in its pixels
} frame;

// Where the pixel at `uv` is, from the camera, given its stored depth.
vec3 relative_position(vec2 uv, float depth) {
    vec4 p = frame.relative_from_clip * vec4(uv * 2.0 - 1.0, depth, 1.0);
    return p.xyz / p.w;
}

// How far ahead of the camera that is, along the view. Not from the position: at the edge
// of a wide picture that is long, and the small number would be lost in it.
float distance_ahead(vec2 uv, float depth) {
    return 1.0 / (frame.relative_from_clip * vec4(uv * 2.0 - 1.0, depth, 1.0)).w;
}

// A mesh's position, from a camera. The camera goes from the instance's
// position first: at 4 km a float steps by a quarter of a millimetre, and this
// difference is exact. `w` is the sum of the joint weights, which a mesh file
// may leave at another number than 1; the perspective divide takes it out.
vec4 relative_from_model(mat4 model, vec4 position, vec3 camera_position) {
    vec3 origin = model[3].xyz - camera_position;
    return vec4(mat3(model) * position.xyz + position.w * origin, position.w);
}
