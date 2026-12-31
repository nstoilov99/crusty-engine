#version 460

// An instance as `gbuffer.vert` draws it, but only its place on screen.

layout(location = 0) in vec3 position;
layout(location = 4) in uvec4 joint_indices;
layout(location = 5) in vec4 joint_weights;
// Of the frame's instances. One for each instance of the draw.
layout(location = 6) in uint instance;

layout(set = 0, binding = 0) readonly buffer BonePalette {
    mat4 bones[];
} palette;

#define FRAME_SET 0
#define FRAME_BINDING 1
#include "frame_uniforms.glsl"

// `skinning::InstanceData` on the Rust side.
struct InstanceData {
    mat4 model;
    uint palette_base;
    uint material;
    uint mesh;
    uint rank;
    uint last;
    uint shadows;
};
layout(set = 0, binding = 2) readonly buffer Instances {
    InstanceData data[];
} instances;

void main() {
    mat4 model = instances.data[instance].model;
    uint palette_base = instances.data[instance].palette_base;
    mat4 skin_matrix =
        joint_weights.x * palette.bones[palette_base + joint_indices.x] +
        joint_weights.y * palette.bones[palette_base + joint_indices.y] +
        joint_weights.z * palette.bones[palette_base + joint_indices.z] +
        joint_weights.w * palette.bones[palette_base + joint_indices.w];
    vec4 skinned_pos = skin_matrix * vec4(position, 1.0);
    gl_Position = frame.still_clip_from_relative *
        relative_from_model(model, skinned_pos, frame.camera_position);
}
