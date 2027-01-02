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
#include "../deferred/normals.glsl"
#include "../deferred/hearth.glsl"

layout(push_constant) uniform RenderParams {
    vec4 camera_right;          // .xyz = camera right vector, .w unused
    vec4 screen_down;           // .xyz = down on the screen, as Y in clip space, .w = soft_fade_distance
    vec4 emitter;               // .xyz = from the camera, .w unused
    vec4 light;                 // .rgb = what the colour is multiplied by, .w = 1 if the next one is too
    vec4 outside;               // .rgb = the light where nothing is around, .w unused
} params;

layout(location = 0) out vec4 frag_color;
layout(location = 1) out vec2 frag_uv;

// The mean of what comes to a particle from all around, as it has no side of its own. Without the
// sun, which is in `params.light`.
vec3 light_from_around(vec3 center) {
    vec3 light = params.outside.rgb;
    if (frame.has_probes != 0) {
        ivec3 cell = hearth_cell(frame.camera_position + center);
        Asks asks;
        asks.normal = vec3(0.0);
        asks.towards = vec3(0.0);
        for (int i = 0; i < 9; ++i) {
            // The first of them is the mean.
            asks.on_white[i] = i == 0 ? 0.282095 : 0.0;
            asks.ahead[i] = 0.0;
        }
        float outside;
        Arrives it = hearth_at(cell, (frame.camera_position - vec3(cell)) + center, asks, -1, outside);
        light = light * outside + it.on_white;
    }
    return light;
}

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
    vec3 light = params.light.rgb;
    if (params.light.w > 0.0) {
        light += light_from_around(center);
    }
    frag_color = vec4(p.color.rgb * light, p.color.a);
    // The fog's own colour is in the picture already: particles are added to it.
    if (sky_frame.exists != 0 && sky_frame.fog > 0.0) {
        frag_color.rgb *= left_by_fog(frame.camera_position.z, center);
    }
    frag_uv = uvs[vertex_id];
}
