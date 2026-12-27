#version 460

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
#include "frame_uniforms.glsl"

// Per-instance metadata SSBO ring region (instanced draws, Task 41.5 P7).
// std430: mat4 (64 B) + 2 uints (8 B) + 8 B pad = 80 B stride — must match
// `skinning::InstanceData` on the Rust side. Indexed by gl_InstanceIndex,
// which in Vulkan starts at the draw's first_instance.
struct InstanceData {
    mat4 model;
    uint palette_base;
    uint material;
    uint _pad0;
    uint _pad1;
};
layout(set = 0, binding = 2) readonly buffer Instances {
    InstanceData data[];
} instances;

// Output to fragment shader
layout(location = 0) out vec3 frag_world_normal;
layout(location = 1) out vec2 frag_uv;
layout(location = 2) out vec4 frag_world_tangent;
layout(location = 3) flat out uint frag_material;

void main() {
    mat4 model = instances.data[gl_InstanceIndex].model;
    uint palette_base = instances.data[gl_InstanceIndex].palette_base;

    // Skinning: compute blended bone matrix
    mat4 skin_matrix =
        joint_weights.x * palette.bones[palette_base + joint_indices.x] +
        joint_weights.y * palette.bones[palette_base + joint_indices.y] +
        joint_weights.z * palette.bones[palette_base + joint_indices.z] +
        joint_weights.w * palette.bones[palette_base + joint_indices.w];

    vec4 skinned_pos = skin_matrix * vec4(position, 1.0);
    vec3 skinned_normal = mat3(skin_matrix) * normal;
    vec3 skinned_tangent = mat3(skin_matrix) * tangent.xyz;

    // Transform normal to world space (use normal matrix for non-uniform scaling)
    mat3 normal_matrix = transpose(inverse(mat3(model)));
    frag_world_normal = normalize(normal_matrix * skinned_normal);
    frag_world_tangent = vec4(normalize(normal_matrix * skinned_tangent), tangent.w);

    // Pass through UV
    frag_uv = uv;
    frag_material = instances.data[gl_InstanceIndex].material;

    // Final clip-space position
    gl_Position = frame.clip_from_relative * relative_from_model(model, skinned_pos);
}
