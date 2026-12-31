#version 460

#define FRAME_SET 0
#define FRAME_BINDING 0
#include "frame_uniforms.glsl"

layout(location = 0) in vec3 position;  // in the world
layout(location = 1) in vec4 color;

layout(location = 0) out vec4 v_color;

void main() {
    v_color = color;
    // The difference first, which is exact close to the camera.
    gl_Position = frame.still_clip_from_relative * vec4(position - frame.camera_position, 1.0);
}
