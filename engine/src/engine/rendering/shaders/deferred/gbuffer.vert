#version 460

// Input vertex attributes
layout(location = 0) in vec3 position;
layout(location = 1) in vec3 normal;
layout(location = 2) in vec2 uv;
layout(location = 3) in vec4 tangent;
layout(location = 4) in uvec4 joint_indices;
layout(location = 5) in vec4 joint_weights;

// The depth of what is drawn over the picture is without the jitter
// (`still_depth_pass.rs`, which uses no other output).
layout(constant_id = 0) const bool STILL = false;

// Bone palette SSBO ring region (LargeSsbo skinning backend). Flat-indexed
// by the instance's palette_base; element 0 is the identity (static meshes
// use base 0).
layout(set = 0, binding = 0) readonly buffer BonePalette {
    mat4 bones[];
} palette;

#define FRAME_SET 0
#define FRAME_BINDING 1
#include "frame_uniforms.glsl"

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
    uvec2 paint;
};
layout(set = 0, binding = 2) readonly buffer Instances {
    InstanceData data[];
} instances;
layout(set = 0, binding = 3) readonly buffer Visible {
    uint visible[];
};

const uint RECEIVES_SHADOWS = 2;  // `skinning::RECEIVES_SHADOWS`

// The regions of the last frame. An instance's `last` is its place in there.
const uint NO_LAST = 0xffffffff;
layout(set = 0, binding = 4) readonly buffer LastPalette {
    mat4 bones[];
} last_palette;
layout(set = 0, binding = 5) readonly buffer LastInstances {
    InstanceData data[];
} last_instances;

#define PROP_BINDING 6
#include "../props.glsl"
layout(set = 0, binding = 7) readonly buffer PropMaterials { uint prop_materials[]; };

// Output to fragment shader
layout(location = 0) out vec3 frag_world_normal;
layout(location = 1) out vec2 frag_uv;
layout(location = 2) out vec4 frag_world_tangent;
layout(location = 3) flat out uint frag_material;
// Where this point is on screen, and where it was in the last frame: pixels from
// the middle, times `z`. A last `z` of 0: it was nowhere.
layout(location = 4) out vec3 frag_on_screen;
layout(location = 5) out vec3 frag_last_on_screen;
layout(location = 6) flat out float frag_receives_shadows;  // 1 or 0
layout(location = 7) flat out uvec2 frag_paint;
layout(location = 8) flat out vec2 frag_origin;  // of the mesh, in the world

const uvec2 NO_PAINT = uvec2(0xffffffff);  // `ground_paint.rs`

mat4 clip_from_relative() {
    return STILL ? frame.still_clip_from_relative : frame.clip_from_relative;
}

vec3 on_screen(vec4 clip) {
    return vec3(clip.xy * 0.5 * frame.render_size, clip.w);
}

void main() {
    uint instance = visible[gl_InstanceIndex];
    if ((instance & PROP) != 0) {
        PropData prop = props[instance & PROP_INDEX];
        mat4 model = prop_model(prop);
        mat3 rotation = turn(prop.heading);
        frag_world_normal = normalize(rotation * normal);
        frag_world_tangent = vec4(normalize(rotation * tangent.xyz), tangent.w);
        frag_uv = uv;
        frag_material = prop_materials[prop.kind];
        frag_receives_shadows = 1.0;
        frag_paint = NO_PAINT;
        frag_origin = vec2(0.0);
        vec4 point = vec4(position, 1.0);
        gl_Position = clip_from_relative() * relative_from_model(model, point, frame.camera_position);
        frag_on_screen = on_screen(gl_Position);
        frag_last_on_screen = vec3(0.0);
        if (frame.has_last != 0 && (instance & NEW_PAGE) == 0) {
            frag_last_on_screen = on_screen(frame.last_clip_from_relative *
                relative_from_model(model, point, frame.last_camera_position));
        }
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
    vec3 skinned_normal = mat3(skin_matrix) * normal;
    vec3 skinned_tangent = mat3(skin_matrix) * tangent.xyz;

    // Transform normal to world space (use normal matrix for non-uniform scaling)
    mat3 normal_matrix = transpose(inverse(mat3(model)));
    frag_world_normal = normalize(normal_matrix * skinned_normal);
    frag_world_tangent = vec4(normalize(normal_matrix * skinned_tangent), tangent.w);

    // Pass through UV
    frag_uv = uv;
    frag_material = instances.data[instance].material;
    bool receives = (instances.data[instance].shadows & RECEIVES_SHADOWS) != 0;
    frag_receives_shadows = receives ? 1.0 : 0.0;
    frag_paint = instances.data[instance].paint;
    frag_origin = model[3].xy;

    // Final clip-space position. `outline_mask.vert` and `shadow.vert` place a mesh
    // in the same way: change them too.
    gl_Position = clip_from_relative() *
        relative_from_model(model, skinned_pos, frame.camera_position);

    frag_on_screen = on_screen(gl_Position);
    frag_last_on_screen = vec3(0.0);
    uint last = instances.data[instance].last;
    if (frame.has_last != 0 && last != NO_LAST) {
        uint last_base = last_instances.data[last].palette_base;
        mat4 last_skin =
            joint_weights.x * last_palette.bones[last_base + joint_indices.x] +
            joint_weights.y * last_palette.bones[last_base + joint_indices.y] +
            joint_weights.z * last_palette.bones[last_base + joint_indices.z] +
            joint_weights.w * last_palette.bones[last_base + joint_indices.w];
        frag_last_on_screen = on_screen(frame.last_clip_from_relative *
            relative_from_model(last_instances.data[last].model,
                last_skin * vec4(position, 1.0), frame.last_camera_position));
    }
}
