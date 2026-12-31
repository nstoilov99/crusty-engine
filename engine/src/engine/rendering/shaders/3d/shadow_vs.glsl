#version 450

// Input vertex attributes
layout(location = 0) in vec3 position;
layout(location = 1) in vec3 normal;
layout(location = 2) in vec2 uv;
layout(location = 3) in vec4 tangent;
layout(location = 4) in uvec4 joint_indices;
layout(location = 5) in vec4 joint_weights;

// Bone palette SSBO ring region (LargeSsbo skinning backend). Flat-indexed
// by the instance's palette_base; element 0 is the identity (static meshes
// use base 0).
layout(set = 0, binding = 0) readonly buffer BonePalette {
    mat4 bones[];
} palette;

#define FRAME_SET 0
#define FRAME_BINDING 1
#include "../deferred/frame_uniforms.glsl"

// The frame's instances, 96 bytes each: `skinning::InstanceData` on the Rust
// side. `visible` has those this view draws, in the order of the draws
// (`cull/cull.glsl`).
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
layout(set = 0, binding = 3) readonly buffer Visible {
    uint visible[];
};

#define PROP_BINDING 4
#include "../props.glsl"

layout(push_constant) uniform Target {
    uint cascade;
} target;

void main() {
    uint instance = visible[gl_InstanceIndex];
    if ((instance & PROP) != 0) {
        mat4 model = prop_model(props[instance & PROP_INDEX]);
        gl_Position = frame.shadow_from_relative[target.cascade]
            * relative_from_model(model, vec4(position, 1.0), frame.camera_position);
        return;
    }
    mat4 model = instances.data[instance].model;
    uint palette_base = instances.data[instance].palette_base;

    // Skinning: compute blended bone matrix
    mat4 skin_matrix =
        joint_weights.x * palette.bones[palette_base + joint_indices.x] +
        joint_weights.y * palette.bones[palette_base + joint_indices.y] +
        joint_weights.z * palette.bones[palette_base + joint_indices.z] +
        joint_weights.w * palette.bones[palette_base + joint_indices.w];

    vec4 skinned_pos = skin_matrix * vec4(position, 1.0);

    // Transform vertex to light space
    gl_Position = frame.shadow_from_relative[target.cascade]
        * relative_from_model(model, skinned_pos, frame.camera_position);
}
