#version 460
#extension GL_EXT_nonuniform_qualifier : require

layout(location = 0) in vec3 frag_world_normal;
layout(location = 1) in vec2 frag_uv;
layout(location = 2) in vec4 frag_world_tangent;
layout(location = 3) flat in uint frag_material;
layout(location = 4) in vec3 frag_on_screen;
layout(location = 5) in vec3 frag_last_on_screen;
layout(location = 6) flat in float frag_receives_shadows;

// Every material there is (`material.rs`). An instance names its own.
struct Material {
    vec4  base_color_factor;
    vec3  emissive_factor;
    float metallic_factor;
    float roughness_factor;
    uint  albedo;
    uint  normal;
    uint  metallic_roughness;
    uint  ao;
};
layout(set = 1, binding = 0) uniform sampler material_sampler;
layout(set = 1, binding = 1) readonly buffer Materials {
    Material data[];
} materials;
layout(set = 1, binding = 2) uniform texture2D textures[];

// One draw has instances of several materials, so the slot differs within it.
vec4 sample_slot(uint slot) {
    return texture(sampler2D(textures[nonuniformEXT(slot)], material_sampler), frag_uv);
}

layout(location = 0) out vec4 out_normal;
layout(location = 1) out vec4 out_albedo;
layout(location = 2) out vec4 out_material;
layout(location = 3) out vec4 out_emissive;
layout(location = 4) out vec2 out_velocity;

void main() {
    Material material = materials.data[frag_material];
    vec4 albedo_s = sample_slot(material.albedo) * material.base_color_factor;
    vec3 mr_s    = sample_slot(material.metallic_roughness).rgb;
    float rough  = mr_s.g * material.roughness_factor;
    float metal  = mr_s.b * material.metallic_factor;
    float ao     = sample_slot(material.ao).r;

    // Build TBN from interpolated tangent/bitangent/normal, sample tangent-space normal.
    vec3 N  = normalize(frag_world_normal);
    vec3 T  = normalize(frag_world_tangent.xyz);
    vec3 B  = cross(N, T) * frag_world_tangent.w;
    mat3 TBN = mat3(T, B, N);
    // A cooked one has no blue, and what the two leave for z says it as well.
    vec3 n_tan  = vec3(sample_slot(material.normal).rg * 2.0 - 1.0, 0.0);
    n_tan.z     = sqrt(max(1.0 - dot(n_tan.xy, n_tan.xy), 0.0));
    vec3 world_n = normalize(TBN * n_tan);

    out_normal   = vec4(world_n, 1.0);
    out_albedo   = vec4(albedo_s.rgb, rough);
    out_material = vec4(metal, ao, frag_receives_shadows, 1.0);
    out_emissive = vec4(material.emissive_factor, 0.0);

    // What was behind the camera, or not there, was nowhere on screen. The limit is
    // what the half floats of the target hold. `precise`, so that what stands still has
    // 0: else a GPU may round one of the two quotients and not the other.
    precise vec2 moved = vec2(0.0);
    if (frag_last_on_screen.z > 0.0) {
        moved = frag_on_screen.xy / frag_on_screen.z -
            frag_last_on_screen.xy / frag_last_on_screen.z;
    }
    out_velocity = clamp(moved, vec2(-65504.0), vec2(65504.0));
}
