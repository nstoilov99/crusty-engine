#version 460

#define FRAME_SET 0
#define FRAME_BINDING 0
#include "frame_uniforms.glsl"
#include "scene_depth.glsl"

layout(push_constant) uniform DebugLineParams {
    uint is_hidden;  // 1: by what is in front of it
} params;

layout(location = 0) in vec4 v_color;

layout(location = 0) out vec4 f_color;

void main() {
    if (params.is_hidden != 0 && !is_in_front(1e-6, vec2(0.0))) {
        discard;
    }
    f_color = v_color;
}
