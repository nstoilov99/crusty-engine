#version 460

// Unreal-style infinite grid using a camera-centered ground plane quad

#define FRAME_SET 0
#define FRAME_BINDING 0
#include "frame_uniforms.glsl"

// How far the plane goes, in metres.
const float EXTENT = 500.0;

layout(location = 0) out vec3 relative;  // to the camera, along the world's axes

// 4 vertices for a quad (triangle strip order)
const vec2 verts[4] = vec2[](
    vec2(-1.0, -1.0),
    vec2( 1.0, -1.0),
    vec2(-1.0,  1.0),
    vec2( 1.0,  1.0)
);

void main() {
    vec2 v = verts[gl_VertexIndex];
    // Large ground plane centered on camera, at Z = 0
    relative = vec3(v * EXTENT, -frame.camera_position.z);

    gl_Position = frame.still_clip_from_relative * vec4(relative, 1.0);
}
