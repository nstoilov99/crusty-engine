// What the culling passes share. `gpu_cull.rs` says how they work together.

#define PROP_BINDING 9
#include "../props.glsl"

struct InstanceData {
    mat4 model;
    uint palette_base;  // 0 for a mesh that is not skinned
    uint material;
    uint mesh;          // in Meshes
    uint rank;          // among the instances of its mesh
    uint last;          // for the camera's draws
    uint shadows;       // CASTS_SHADOWS and what `gbuffer.vert` reads
};
struct Mesh {
    vec3 center;        // of its box, in its own space
    uint first_index;
    vec3 half_size;
    uint first_slot;
    // The whole mesh, then coarser levels: where the indices of each end, counted from
    // first_index, and how far it is off the whole mesh, in the mesh's metres. Infinite for
    // one that does not exist.
    uvec4 level_ends;
    vec4 errors;
    int vertex_offset;
    uint instance_count;
    uint command;       // that of the whole mesh; those of its other levels follow
    uint block;
    uint block_first_command;
    uint level_count;   // up to the coarsest that exists
    vec2 camera;        // `Limits`, in pixels: how far off a level may be, and what is not drawn
    vec2 cascade;       // the same in texels
    uint _pad0;
    uint _pad1;
};
struct View {
    vec4 planes[6];     // a point, relative to the camera, is inside if dot(xyz, p) + w >= 0
    vec3 camera_position;
    float pixel;        // how large one of the camera's is a metre ahead
    vec3 looks;         // where the camera does
    float far;          // from here on a pixel counts as no larger
    float texel;        // a cascade's, and 0 for the camera. A cascade sees what casts a shadow,
                        // and every skinned one of those: their boxes do not follow the animation
};
struct Command {
    uint index_count;
    uint instance_count;
    uint first_index;
    int vertex_offset;
    uint first_instance;
};

layout(set = 0, binding = 0) readonly buffer Instances { InstanceData instances[]; };
layout(set = 0, binding = 1) readonly buffer Meshes { Mesh meshes[]; };
layout(set = 0, binding = 2) readonly buffer Views { View views[]; };

// For each view one after another, each of the size in the push constants.
layout(set = 0, binding = 3) buffer Seen { uint seen[]; };            // a bit for each slot: an instance has one at most
layout(set = 0, binding = 4) buffer Before { uint before[]; };        // for each word of `seen`: bits set before it in its chunk
layout(set = 0, binding = 5) buffer Chunks { uint chunk_before[]; };  // bits set before each chunk
layout(set = 0, binding = 6) writeonly buffer Visible { uint visible[]; };
layout(set = 0, binding = 7) writeonly buffer Commands { Command commands[]; };
layout(set = 0, binding = 8) buffer Counts { uint counts[]; };

layout(set = 0, binding = 10) readonly buffer Groups { uvec2 groups[]; };
// For each invocation of the test, those over the ring first: three bits for each view, which
// are the level that it draws and one, or 0. Most are seen by no view, and the list is done with
// them after one look.
layout(set = 0, binding = 11) buffer Chosen { uint chosen[]; };

layout(push_constant) uniform Push {
    uint view_count;
    uint instance_count;
    uint mesh_count;
    uint words;     // of `seen`, for each view
    uint chunks;    // for each view
    uint visible_stride;
    uint command_stride;
    uint block_count;
    uint kinds;       // at the front of meshes, before those of the ring
    uint prop_groups; // 0 for a dispatch over the ring
} push;

const uint WORDS_PER_CHUNK = 256;
const uint CASTS_SHADOWS = 1;  // `skinning::CASTS_SHADOWS`

// The invocation's place in a dispatch that `groups_of_64` in `gpu_cull.rs`
// laid out along two dimensions, when one has room for too few groups. Not
// gl_WorkGroupSize: it is 1 here, before the shader has declared its own.
uint invocation_index() {
    return gl_GlobalInvocationID.x + gl_GlobalInvocationID.y * gl_NumWorkGroups.x * 64;
}

// Only test and list run twice. Their second dispatch follows the pages of this frame.
bool item(out uint index, out InstanceData instance) {
    uint i = invocation_index();
    if (push.prop_groups == 0) {
        if (i >= push.instance_count) return false;
        index = i;
        instance = instances[i];
        instance.mesh += push.kinds;
    } else {
        if (i / 64 >= push.prop_groups) return false;
        uvec2 group = groups[i / 64];
        if (i % 64 >= group.y) return false;
        index = group.x + i % 64;
        PropData prop = props[index & PROP_INDEX];
        instance = InstanceData(prop_model(prop), 0, 0, prop.kind, prop.rank, 0, CASTS_SHADOWS);
    }
    return true;
}

uint chosen_at() {
    return invocation_index() + (push.prop_groups == 0 ? 0 : push.instance_count);
}

// A mesh has a slot for each of its instances at each of its levels.
uint slot_of(InstanceData instance, uint level) {
    Mesh mesh = meshes[instance.mesh];
    return mesh.first_slot + level * mesh.instance_count + instance.rank;
}

// How many slots before `slot` the view sees. After the prefix passes.
uint seen_before(uint view, uint slot) {
    uint word = slot / 32;
    uint at = view * push.words + word;
    uint below = seen[at] & ((1u << (slot % 32)) - 1u);
    return chunk_before[view * push.chunks + word / WORDS_PER_CHUNK] + before[at] + bitCount(below);
}
