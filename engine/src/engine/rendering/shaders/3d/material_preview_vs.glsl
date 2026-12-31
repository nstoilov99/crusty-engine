#version 450

layout(location = 0) in vec3 position;
layout(location = 1) in vec3 normal;
layout(location = 2) in vec2 uv;
layout(location = 3) in vec4 tangent;

layout(push_constant) uniform PushConstants {
    mat4 view_projection;
    vec4 base_color_metallic;
    vec4 emissive_roughness;
    vec4 eye;
    vec4 light; // the rotation of the lights, a quaternion
} pc;

layout(location = 0) out vec3 frag_position;
layout(location = 1) out vec3 frag_normal;
layout(location = 2) out vec2 frag_uv;
layout(location = 3) out vec4 frag_tangent;

// The shape stands at the origin, so it needs no matrix of its own.
void main() {
    frag_position = position;
    frag_normal = normal;
    frag_uv = uv;
    frag_tangent = tangent;
    gl_Position = pc.view_projection * vec4(position, 1.0);
}
