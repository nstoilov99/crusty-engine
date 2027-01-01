#version 460

// The geometry pass, drawn as lines: they glow evenly, whatever their material.

#include "normals.glsl"

layout(location = 0) in vec3 frag_world_normal;

layout(location = 0) out vec4 out_normal;
layout(location = 1) out vec4 out_albedo;
layout(location = 2) out vec4 out_material;
layout(location = 3) out vec4 out_emissive;
layout(location = 4) out vec2 out_velocity;

void main() {
    out_normal   = folded(normalize(frag_world_normal)).xyxy;
    out_albedo   = vec4(0.0, 0.0, 0.0, 1.0);
    out_material = vec4(0.0, 1.0, 0.0, 1.0);
    out_emissive = vec4(0.45, 0.62, 0.85, 0.0);
    out_velocity = vec2(0.0);
}
