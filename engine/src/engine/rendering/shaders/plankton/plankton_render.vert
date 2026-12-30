#version 460

struct Plankton {
    vec3 position; float lifetime;  // from the emitter, along the world's axes
    vec3 velocity; float age;
    vec4 color;
    float size; float seed; vec2 _reserved;
};

layout(std430, set = 0, binding = 0) readonly buffer Particles {
    Plankton particles[];
};

#define FRAME_SET 2
#define FRAME_BINDING 0
#include "../deferred/frame_uniforms.glsl"
#include "../deferred/sky.glsl"

layout(push_constant) uniform RenderParams {
    vec4 camera_right;          // .xyz = camera right vector, .w unused
    vec4 screen_down;           // .xyz = down on the screen, as Y in clip space, .w = soft_fade_distance
    vec4 emitter;               // .xyz = from the camera, .w unused
    vec4 light;                 // .rgb = what the colour is multiplied by, .w unused
} params;

layout(location = 0) out vec4 frag_color;
layout(location = 1) out vec2 frag_uv;

void main() {
    uint particle_id = gl_InstanceIndex;
    uint vertex_id = gl_VertexIndex;

    Plankton p = particles[particle_id];

    // Dead-slot discard: push off-screen deterministically
    if (p.lifetime <= 0.0) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        frag_color = vec4(0.0);
        frag_uv = vec2(0.0);
        return;
    }

    // Billboard quad corners (triangle strip: 0=BL, 1=BR, 2=TL, 3=TR)
    vec2 offsets[4] = vec2[4](
        vec2(-0.5, -0.5),
        vec2( 0.5, -0.5),
        vec2(-0.5,  0.5),
        vec2( 0.5,  0.5)
    );

    vec2 uvs[4] = vec2[4](
        vec2(0.0, 1.0),
        vec2(1.0, 1.0),
        vec2(0.0, 0.0),
        vec2(1.0, 0.0)
    );

    vec2 offset = offsets[vertex_id];
    vec3 center = params.emitter.xyz + p.position;  // from the camera
    vec3 corner = center
                + params.camera_right.xyz * offset.x * p.size
                + params.screen_down.xyz  * offset.y * p.size;

    gl_Position = frame.clip_from_relative * vec4(corner, 1.0);
    frag_color = vec4(p.color.rgb * params.light.rgb, p.color.a);
    // The fog's own colour is in the picture already: particles are added to it.
    if (sky_frame.exists != 0 && sky_frame.fog > 0.0) {
        frag_color.rgb *= left_by_fog(frame.camera_position.z, center);
    }
    frag_uv = uvs[vertex_id];
}
