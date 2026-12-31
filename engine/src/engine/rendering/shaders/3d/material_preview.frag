#version 450

// A material as `gbuffer.frag` and `lighting.frag` show it, in one pass and with lights
// that stay where they are unless the user turns them.

layout(location = 0) in vec3 frag_position;
layout(location = 1) in vec3 frag_normal;
layout(location = 2) in vec2 frag_uv;
layout(location = 3) in vec4 frag_tangent;

layout(set = 0, binding = 0) uniform sampler2D albedo_map;
layout(set = 0, binding = 1) uniform sampler2D normal_map;
layout(set = 0, binding = 2) uniform sampler2D metal_rough_map;
layout(set = 0, binding = 3) uniform sampler2D occlusion_map;

layout(push_constant) uniform PushConstants {
    mat4 view_projection;
    vec4 base_color_metallic;
    vec4 emissive_roughness;
    vec4 eye;
    vec4 light; // the rotation of the lights, a quaternion
} pc;

layout(location = 0) out vec4 out_color;

const float PI = 3.14159265359;
const float MIN_ROUGHNESS = 0.045;

vec3 reflected(vec3 N, vec3 V, vec3 L, vec3 radiance, vec3 albedo, float roughness, float metallic) {
    float n_l = dot(N, L);
    if (n_l <= 0.0) {
        return vec3(0.0);
    }
    vec3 H = normalize(V + L);
    float n_h = max(dot(N, H), 0.0);
    float n_v = max(dot(N, V), 0.0);
    float a2 = pow(roughness, 4.0);
    float d = n_h * n_h * (a2 - 1.0) + 1.0;
    float k = (roughness + 1.0) * (roughness + 1.0) / 8.0;
    float g = n_v / (n_v * (1.0 - k) + k) * n_l / (n_l * (1.0 - k) + k);
    vec3 f0 = mix(vec3(0.04), albedo, metallic);
    vec3 f = f0 + (1.0 - f0) * pow(clamp(1.0 - max(dot(H, V), 0.0), 0.0, 1.0), 5.0);
    vec3 specular = a2 / (PI * d * d) * g * f / (4.0 * n_v * n_l + 0.0001);
    vec3 diffuse = (vec3(1.0) - f) * (1.0 - metallic) * albedo / PI;
    return (diffuse + specular) * radiance * n_l;
}

vec3 light_from(vec3 direction) {
    vec3 L = normalize(direction);
    vec4 q = pc.light;
    return L + 2.0 * cross(q.xyz, cross(q.xyz, L) + q.w * L);
}

vec3 aces_film(vec3 x) {
    return clamp(x * (2.51 * x + 0.03) / (x * (2.43 * x + 0.59) + 0.14), 0.0, 1.0);
}

void main() {
    vec3 albedo = texture(albedo_map, frag_uv).rgb * pc.base_color_metallic.rgb;
    vec3 metal_rough = texture(metal_rough_map, frag_uv).rgb;
    float roughness = max(metal_rough.g * pc.emissive_roughness.w, MIN_ROUGHNESS);
    float metallic = metal_rough.b * pc.base_color_metallic.w;
    float occlusion = texture(occlusion_map, frag_uv).r;

    vec3 N = normalize(frag_normal);
    vec3 T = normalize(frag_tangent.xyz);
    vec3 B = cross(N, T) * frag_tangent.w;
    vec3 bump = vec3(texture(normal_map, frag_uv).rg * 2.0 - 1.0, 0.0);
    bump.z = sqrt(max(1.0 - dot(bump.xy, bump.xy), 0.0));
    N = normalize(mat3(T, B, N) * bump);

    vec3 V = normalize(pc.eye.xyz - frag_position);
    vec3 color = mix(vec3(0.10, 0.10, 0.11), vec3(0.34, 0.38, 0.45), N.z * 0.5 + 0.5)
        * albedo * occlusion;
    color += reflected(N, V, light_from(vec3(-0.55, -0.25, 0.75)), vec3(3.2, 3.1, 2.9), albedo, roughness, metallic);
    color += reflected(N, V, light_from(vec3(-0.2, 0.95, 0.15)), vec3(0.7, 0.8, 1.0), albedo, roughness, metallic);
    color += reflected(N, V, light_from(vec3(0.9, 0.1, 0.35)), vec3(1.0, 1.05, 1.2), albedo, roughness, metallic);
    out_color = vec4(aces_film(color + pc.emissive_roughness.rgb), 1.0);
}
