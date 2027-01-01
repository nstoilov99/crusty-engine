#version 460

layout(location = 0) in vec2 frag_uv;

layout(set = 0, binding = 0) uniform sampler2D g_depth;
layout(set = 0, binding = 1) uniform sampler2D g_normal;
layout(set = 0, binding = 2) uniform sampler2D g_albedo;
layout(set = 0, binding = 3) uniform sampler2D g_material;
layout(set = 0, binding = 4) uniform sampler2D g_emissive;

layout(set = 2, binding = 0) uniform sampler2D ssao_map;

layout(push_constant) uniform LightData {
    vec3 directional_light_dir;
    float shadow_normal_offset;
    vec3 directional_light_color;
    float directional_light_intensity;
    vec3 ambient_above;
    float shadow_enabled;
    vec3 ambient_below;
} lights;

// `LightFalloff`, whose discriminants these are.
#define FALLOFF_LINEAR 0u
#define FALLOFF_QUADRATIC 1u
#define FALLOFF_INVERSE_SQUARE 2u

// The frame's set: the uniforms, the lights and their clusters (`FrameSetRing`).
#define FRAME_SET 3
#define FRAME_BINDING 0
#include "frame_uniforms.glsl"
#include "local_lights.glsl"
#include "sky.glsl"
#include "normals.glsl"
#include "sky_light.glsl"
#include "indirect_light.glsl"
#define HEARTH_SET 4
#include "hearth.glsl"
layout(constant_id = 0) const bool HEARTH = false;

#define SHADOW_SET 1
#include "sun_shadow.glsl"

layout(location = 0) out vec4 out_color;

const float PI = 3.14159265359;
// Smoother than this, a highlight is too bright and too small to calculate with.
const float MIN_ROUGHNESS = 0.045;
// How far fog reaches in front of the sky, in metres.
const float FOG_END = 1e5;
// The largest number the target holds. An infinite pixel would spread with the bloom.
const float MAX_COLOR = 65504.0;

float distribution_GGX(vec3 N, vec3 H, float roughness) {
    float a = roughness * roughness;
    float a2 = a * a;
    float NdotH = max(dot(N, H), 0.0);
    float NdotH2 = NdotH * NdotH;

    float num = a2;
    float denom = (NdotH2 * (a2 - 1.0) + 1.0);
    denom = PI * denom * denom;

    return num / denom;
}

float geometry_schlick_GGX(float NdotV, float roughness) {
    float r = (roughness + 1.0);
    float k = (r * r) / 8.0;

    float num = NdotV;
    float denom = NdotV * (1.0 - k) + k;

    return num / denom;
}

float geometry_smith(vec3 N, vec3 V, vec3 L, float roughness) {
    float NdotV = max(dot(N, V), 0.0);
    float NdotL = max(dot(N, L), 0.0);
    float ggx2 = geometry_schlick_GGX(NdotV, roughness);
    float ggx1 = geometry_schlick_GGX(NdotL, roughness);

    return ggx1 * ggx2;
}

vec3 fresnel_schlick(float cos_theta, vec3 F0) {
    return F0 + (1.0 - F0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

// What a surface sends to the eye of the light that comes from L.
vec3 reflected(vec3 N, vec3 V, vec3 L, vec3 radiance, vec3 albedo, float roughness, float metallic) {
    if (dot(N, L) <= 0.0) {
        return vec3(0.0);
    }
    roughness = max(roughness, MIN_ROUGHNESS);
    vec3 H = normalize(V + L);
    vec3 F0 = mix(vec3(0.04), albedo, metallic);

    float NDF = distribution_GGX(N, H, roughness);
    float G = geometry_smith(N, V, L, roughness);
    vec3 F = fresnel_schlick(max(dot(H, V), 0.0), F0);

    vec3 numerator = NDF * G * F;
    float NdotV = max(dot(N, V), 0.0);
    float NdotL = max(dot(N, L), 0.0);
    float denominator = 4.0 * NdotV * NdotL + 0.0001;
    vec3 specular = numerator / denominator;

    vec3 kS = F;
    vec3 kD = (vec3(1.0) - kS) * (1.0 - metallic);

    return (kD * albedo / PI + specular) * radiance * NdotL;
}

// The share of a light that is left at a distance, by its falloff (`LightFalloff`).
// Exactly 0 from the radius on.
float distance_share(LocalLight light, float distance) {
    float x = min(distance / light.radius, 1.0);
    if (light.falloff == FALLOFF_LINEAR) {
        return 1.0 - x;
    }
    if (light.falloff == FALLOFF_QUADRATIC) {
        return (1.0 - x) * (1.0 - x);
    }
    // FALLOFF_INVERSE_SQUARE
    float window = 1.0 - x * x * x * x;
    return window * window / (distance * distance + 1.0);
}

// The same for the angle: exactly 0 from the outer one on, 1 for a point light.
float cone_share(LocalLight light, vec3 L) {
    float x = clamp((dot(-L, light.direction) - light.outer_cos) * light.cone_scale, 0.0, 1.0);
    return x * x;
}

// What a surface sends to the eye of one light.
vec3 from_local_light(uint i, vec3 relative_pos, vec3 N, vec3 V, vec3 albedo, float roughness,
                      float metallic) {
    LocalLight light = local_lights.lights[i];
    vec3 to_light = light.position - relative_pos;
    float distance = length(to_light);
    if (distance >= light.radius) {
        return vec3(0.0);
    }
    vec3 L = to_light / max(distance, 1e-4);
    float share = distance_share(light, distance) * cone_share(light, L);
    if (share <= 0.0) {
        return vec3(0.0);
    }
    return reflected(N, V, L, light.color * share, albedo, roughness, metallic);
}

void main() {
    // Reversed depth: 0 is where nothing was drawn.
    float depth = texture(g_depth, frag_uv).r;
    if (depth == 0.0) {
        vec3 background = vec3(0.0);
        if (sky_frame.exists != 0) {
            vec3 towards = normalize(relative_position(frag_uv, depth));
            // Fog has the sky's colour, so it hides only the sun.
            float left = left_by_fog(frame.camera_position.z, towards * FOG_END);
            background = min(sky(towards) + sun_disc(towards) * left, vec3(MAX_COLOR));
        }
        out_color = vec4(background, 0.0);
        return;
    }
    vec3 relative_pos = relative_position(frag_uv, depth);
    vec4 normals = texture(g_normal, frag_uv);
    vec4 albedo_rough = texture(g_albedo, frag_uv);
    vec3 albedo = albedo_rough.rgb;
    float roughness = albedo_rough.a;
    vec4 material = texture(g_material, frag_uv);
    float metallic = material.r;
    float ao = material.g;

    vec3 N = unfolded(normals.xy);
    vec3 V = normalize(-relative_pos);
    vec3 L = normalize(-lights.directional_light_dir);
    vec3 radiance = lights.directional_light_color * lights.directional_light_intensity;
    vec3 Lo = reflected(N, V, L, radiance, albedo, roughness, metallic);

    // The filter is most of this shader's work: not for what the sun does not light.
    bool shadowed = lights.shadow_enabled > 0.5 && material.b > 0.5 && Lo != vec3(0.0);
    float shadow = shadowed
        ? sun_shadow(relative_pos, unfolded(normals.zw), L, lights.shadow_normal_offset)
        : 1.0;

    float ssao = texture(ssao_map, frag_uv).r;
    vec3 indirect = indirect_light(N, lights.ambient_above, lights.ambient_below);
    if (HEARTH) {
        vec4 found = hearth_at(relative_pos + frame.camera_position, unfolded(normals.zw), -1);
        indirect = mix(indirect, found.rgb, found.a);
    }
    vec3 ambient = indirect_reflected(indirect, N, V, albedo, roughness, metallic,
                                      lights.ambient_above, lights.ambient_below) * ao * ssao;

    // Emissive is added after shadow — it's a light source, not a shadow receiver.
    vec3 emissive = texture(g_emissive, frag_uv).rgb;

    vec3 color = ambient + shadow * Lo + emissive;

    if (local_lights.has_clusters == 0) {
        for (uint i = 0; i < local_lights.count; i++) {
            color += from_local_light(i, relative_pos, N, V, albedo, roughness, metallic);
        }
    } else if (local_lights.count > 0) {
        // The same order, so the same sum.
        uint cluster = light_cluster(frag_uv, distance_ahead(frag_uv, depth));
        uint words = light_clusters[cluster].words;
        while (words != 0) {
            uint word = findLSB(words);
            words &= words - 1;
            uint bits = light_clusters[cluster].lights[word];
            while (bits != 0) {
                uint i = word * 32 + findLSB(bits);
                bits &= bits - 1;
                color += from_local_light(i, relative_pos, N, V, albedo, roughness, metallic);
            }
        }
    }

    if (sky_frame.exists != 0 && sky_frame.fog > 0.0) {
        color = mix(sky(-V), color, left_by_fog(frame.camera_position.z, relative_pos));
    }

    out_color = vec4(min(color, vec3(MAX_COLOR)), 0.0);
}
