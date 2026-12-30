#version 460

// Unreal-style infinite grid using a camera-centered ground plane quad
// Hardware depth testing handles occlusion (no manual depth sampling needed)

layout(push_constant) uniform PushConstants {
    mat4 clip_from_relative;
    vec4 camera_pos;     // xyz = camera position, w = grid_extent
    vec4 grid_params;    // x = grid_size1, y = grid_size2, z = fade_start, w = fade_end
} pc;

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
    float grid_extent = pc.camera_pos.w;

    // Large ground plane centered on camera, at Z = 0
    relative = vec3(v * grid_extent, -pc.camera_pos.z);

    gl_Position = pc.clip_from_relative * vec4(relative, 1.0);
}
