#version 460

layout(location = 0) in vec2 frag_uv;

layout(set = 0, binding = 0) uniform sampler2D g_depth;
layout(set = 0, binding = 1) uniform sampler2D g_normal;
layout(set = 0, binding = 2) uniform sampler2D noise_texture;

layout(set = 1, binding = 0) uniform SsaoKernel {
    vec4 samples[64];
} kernel;

layout(push_constant) uniform SsaoParams {
    vec2 screen_size;
    float radius;  // in metres
    float bias;    // in metres
} params;

#define FRAME_SET 2
#define FRAME_BINDING 0
#include "frame_uniforms.glsl"

layout(location = 0) out float out_occlusion;

void main() {
    // Reversed depth: 0 is where nothing was drawn, and nothing occludes that.
    float depth = texture(g_depth, frag_uv).r;
    if (depth == 0.0) {
        out_occlusion = 1.0;
        return;
    }
    vec3 relative_pos = relative_position(frag_uv, depth);
    vec3 world_normal = normalize(texture(g_normal, frag_uv).rgb);

    // The kernel is turned about the normal by another angle in each pixel of a
    // 4x4 tile; the blur takes the pattern out.
    vec3 aside = abs(world_normal.z) < 0.9 ? vec3(0.0, 0.0, 1.0) : vec3(1.0, 0.0, 0.0);
    vec3 u = normalize(cross(aside, world_normal));
    vec3 v = cross(world_normal, u);
    vec2 turn = normalize(texelFetch(noise_texture, ivec2(gl_FragCoord.xy) % 4, 0).rg * 2.0 - 1.0);
    vec3 tangent = u * turn.x + v * turn.y;
    vec3 bitangent = cross(tangent, world_normal);
    mat3 TBN = mat3(tangent, bitangent, world_normal);

    // A point's distance along the view is `dot(ahead, point)`: the last row of
    // a perspective matrix.
    mat4 clip = frame.clip_from_relative;
    vec3 ahead = vec3(clip[0].w, clip[1].w, clip[2].w);
    float here = dot(ahead, relative_pos);

    float occlusion = 0.0;
    for (int i = 0; i < 64; ++i) {
        vec3 sample_offset = TBN * kernel.samples[i].xyz;
        vec4 sample_clip = clip * vec4(relative_pos + sample_offset * params.radius, 1.0);
        // Nothing is known of what is behind the camera or beside the picture.
        if (!(sample_clip.w > 0.0)) {
            continue;
        }
        vec2 uv = sample_clip.xy / sample_clip.w * 0.5 + 0.5;
        if (!(all(greaterThanEqual(uv, vec2(0.0))) && all(lessThan(uv, vec2(1.0))))) {
            continue;
        }
        ivec2 texel = ivec2(uv * params.screen_size);
        float surface_depth = texelFetch(g_depth, texel, 0).r;
        if (surface_depth == 0.0) {
            continue;
        }

        // The surface seen there hides the sample if it is nearer. It also has to
        // rise out of the plane through this pixel: seen at a low angle, a floor is
        // metres nearer in the next pixel, and does not occlude itself. The plane
        // is the normal map's, so one that tilts it far darkens a flat surface.
        vec3 surface = relative_position((vec2(texel) + 0.5) / params.screen_size, surface_depth);
        float there = dot(ahead, surface);
        if (there < sample_clip.w && dot(surface - relative_pos, world_normal) > params.bias) {
            occlusion += smoothstep(0.0, 1.0, params.radius / max(abs(here - there), 0.001));
        }
    }

    out_occlusion = 1.0 - occlusion / 64.0;
}
