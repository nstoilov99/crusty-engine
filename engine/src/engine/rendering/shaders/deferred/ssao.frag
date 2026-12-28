#version 460

layout(location = 0) in vec2 frag_uv;

layout(set = 0, binding = 0) uniform sampler2D g_depth;
layout(set = 0, binding = 1) uniform sampler2D g_normal;
layout(set = 0, binding = 2) uniform sampler2D noise_texture;

// They go around seven times (`generate_kernel`): not a multiple of seven, or they
// would lie in few directions.
const int SAMPLES = 55;
layout(set = 1, binding = 0) uniform SsaoKernel {
    vec4 samples[SAMPLES];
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

    // What is the same for all samples is worked out here, once.
    //
    // From the kernel to x, y and w of clip space. The w is the distance along the view.
    mat3 clip = mat3(frame.clip_from_relative[0].xyw, frame.clip_from_relative[1].xyw,
        frame.clip_from_relative[2].xyw);
    vec3 here = clip * relative_pos;
    mat3 clip_from_kernel = clip * TBN * params.radius;
    // `relative_position` in two parts. A point is its distance along the view times
    // `ray`, which goes through its pixel, and `1 / dot(to_distance, vec2(depth, 1))` is
    // that distance. Of the ray only what it rises along the normal is needed: for the
    // middle of a pixel, `dot(rise, vec3(pixel, 1))`.
    vec2 to_distance = vec2(frame.relative_from_clip[2].w, frame.relative_from_clip[3].w);
    mat3 ray = mat3(frame.relative_from_clip[0].xyz, frame.relative_from_clip[1].xyz,
        frame.relative_from_clip[3].xyz);
    vec3 rise = world_normal * ray;
    rise.xy *= 2.0 / params.screen_size;
    rise.z += dot(rise.xy, 0.5 - 0.5 * params.screen_size);
    float plane = dot(relative_pos, world_normal) + params.bias;

    float occlusion = 0.0;
    for (int i = 0; i < SAMPLES; ++i) {
        vec3 at = here + clip_from_kernel * kernel.samples[i].xyz;
        // Nothing is known of what is behind the camera or beside the picture.
        if (!(at.z > 0.0)) {
            continue;
        }
        vec2 pixel = (at.xy / at.z * 0.5 + 0.5) * params.screen_size;
        if (!(all(greaterThanEqual(pixel, vec2(0.0))) &&
                all(lessThan(pixel, params.screen_size)))) {
            continue;
        }
        ivec2 texel = ivec2(pixel);
        float surface_depth = texelFetch(g_depth, texel, 0).r;
        if (surface_depth == 0.0) {
            continue;
        }

        // The surface seen there hides the sample if it is nearer. It also has to
        // rise out of the plane through this pixel: seen at a low angle, a floor is
        // metres nearer in the next pixel, and does not occlude itself. The plane
        // is the normal map's, so one that tilts it far darkens a flat surface.
        float there = 1.0 / (to_distance.x * surface_depth + to_distance.y);
        if (there < at.z && there * (dot(rise.xy, vec2(texel)) + rise.z) > plane) {
            occlusion += smoothstep(0.0, 1.0, params.radius / max(abs(here.z - there), 0.001));
        }
    }

    out_occlusion = 1.0 - occlusion / float(SAMPLES);
}
