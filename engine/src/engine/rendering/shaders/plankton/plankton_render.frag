#version 460

layout(set = 0, binding = 1) uniform sampler2D particle_texture;
layout(set = 1, binding = 0) uniform sampler2D gbuffer_depth;

#define FRAME_SET 2
#define FRAME_BINDING 0
#include "../deferred/frame_uniforms.glsl"
#include "../deferred/luma.glsl"

layout(push_constant) uniform RenderParams {
    vec4 camera_right;          // .xyz = camera right vector, .w unused
    vec4 screen_down;           // .xyz = down on the screen, .w = soft_fade_distance
    vec4 emitter;               // .xyz = from the camera, .w unused
    vec4 light;                 // .rgb = what the colour is multiplied by, .w = 1 if the next one is too
    vec4 outside;               // .rgb = the light where nothing is around, .w unused
} params;

layout(location = 0) in vec4 frag_color;
layout(location = 1) in vec2 frag_uv;

layout(location = 0) out vec4 out_color;

void main() {
    vec4 tex = texture(particle_texture, frag_uv);
    vec4 color = tex * frag_color;

    vec2 screen_uv = gl_FragCoord.xy / vec2(textureSize(gbuffer_depth, 0));
    float scene_ndc_z = texture(gbuffer_depth, screen_uv).r;
    float particle_ndc_z = gl_FragCoord.z;

    // The plankton pass composites into HDR without a hardware depth attachment,
    // so manually reject particles hidden behind opaque G-buffer geometry.
    const float depth_epsilon = 0.00001;
    if (scene_ndc_z > particle_ndc_z + depth_epsilon) {
        discard;
    }

    float soft_fade_distance = params.screen_down.w;
    if (soft_fade_distance > 0.0) {
        float behind = distance_ahead(screen_uv, scene_ndc_z) - 1.0 / gl_FragCoord.w;
        float fade = smoothstep(0.0, soft_fade_distance, behind);
        color.a *= fade;
    }

    // Additive blending uses src * ONE, so alpha must be applied before output.
    color.rgb *= color.a;
    if (color.a <= 0.001) {
        discard;
    }

    // How much of the picture is particles, for the resolve.
    out_color = vec4(color.rgb, luma(color.rgb));
}
