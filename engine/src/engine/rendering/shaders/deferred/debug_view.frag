#version 460

// One target of the frame instead of the picture (`DebugView`).

layout(location = 0) in vec2 frag_uv;

layout(set = 0, binding = 0) uniform sampler2D g_normal;
layout(set = 0, binding = 1) uniform sampler2D g_albedo;
layout(set = 0, binding = 2) uniform sampler2D g_material;
layout(set = 0, binding = 3) uniform sampler2D g_depth;
layout(set = 0, binding = 4) uniform sampler2D g_velocity;
layout(set = 0, binding = 5) uniform sampler2D occlusion_map;

layout(push_constant) uniform DebugViewParams {
    uint view;  // `DebugView` as a number
    float near;
    float far;
    vec3 ambient_above;     // as in `lighting.frag`
    vec3 ambient_below;
} params;

layout(location = 0) out vec4 out_color;

#define FRAME_SET 1
#define FRAME_BINDING 0
#include "frame_uniforms.glsl"
#include "shadow_cascades.glsl"
#include "local_lights.glsl"
#include "sky.glsl"
#include "normals.glsl"
#include "sky_light.glsl"
#include "indirect_light.glsl"

// `DebugView`'s numbers. With another one here a view shows the wrong thing, and the test
// `a_debug_view_shows_the_values_of_the_scene` fails.
const uint VIEW_NORMAL = 1u;
const uint VIEW_ALBEDO = 2u;
const uint VIEW_MATERIAL = 3u;
const uint VIEW_DEPTH = 4u;
const uint VIEW_VELOCITY = 5u;
const uint VIEW_OCCLUSION = 6u;
const uint VIEW_CASCADES = 7u;
const uint VIEW_LIGHTS = 8u;
const uint VIEW_INDIRECT = 9u;

const vec3 CASCADE_COLORS[SHADOW_CASCADES] = vec3[](
    vec3(0.8, 0.2, 0.2), vec3(0.2, 0.7, 0.2), vec3(0.2, 0.4, 0.9), vec3(0.8, 0.7, 0.2));

// The cascades that shade a point, blended as their shadows are. Dark grey is a point
// that none shades.
vec3 cascade_color(vec3 relative_pos) {
    vec4 weights = cascade_weights(relative_pos);
    vec3 color = (1.0 - dot(weights, vec4(1.0))) * vec3(0.1);
    for (int cascade = 0; cascade < SHADOW_CASCADES; ++cascade) {
        color += weights[cascade] * CASCADE_COLORS[cascade];
    }
    return color;
}

// How many lights the cluster of a pixel has: from black for none over blue, green and
// red to white for 64 and more.
vec3 lights_color(float depth) {
    if (local_lights.count == 0) {
        return vec3(0.0);
    }
    uint cluster = light_cluster(frag_uv, distance_ahead(frag_uv, depth));
    int lights = 0;
    for (int word = 0; word < LIGHT_WORDS; word++) {
        lights += bitCount(light_clusters[cluster].lights[word]);
    }
    const vec3 COLORS[] = vec3[](
        vec3(0.0), vec3(0.0, 0.0, 1.0), vec3(0.0, 1.0, 0.0), vec3(1.0, 0.0, 0.0), vec3(1.0));
    float at = min(float(lights) / 16.0, 4.0);
    int from = min(int(at), 3);
    return mix(COLORS[from], COLORS[from + 1], at - float(from));
}

// What a white surface at a pixel sends to the eye of all light but the sun's and the lamps': in
// its color, and 1 in the middle between black and white.
vec3 indirect_color(float depth) {
    vec3 relative_pos = relative_position(frag_uv, depth);
    vec4 normals = texture(g_normal, frag_uv);
    vec3 N = unfolded(normals.xy);
    ivec3 cell = hearth_cell(frame.camera_position + relative_pos);
    vec3 light = indirect_light(frame.has_probes != 0, cell,
                                (frame.camera_position - vec3(cell)) + relative_pos,
                                unfolded(normals.zw), N, N, 1.0, params.ambient_above,
                                params.ambient_below).on_white;
    return light / (1.0 + light);
}

// The target encodes what it gets as sRGB. This undoes it: the byte in the
// picture is then the value times 255.
vec3 srgb_to_linear(vec3 value) {
    value = clamp(value, 0.0, 1.0);
    vec3 low = value / 12.92;
    vec3 high = pow((value + 0.055) / 1.055, vec3(2.4));
    return mix(high, low, lessThanEqual(value, vec3(0.04045)));
}

void main() {
    // Reversed depth: 0 is where nothing was drawn.
    float depth = texture(g_depth, frag_uv).r;
    vec4 albedo = texture(g_albedo, frag_uv);
    vec3 color = vec3(0.0);
    switch (params.view) {
    case VIEW_NORMAL: {
        // The one that light is reflected by.
        vec3 normal = unfolded(texture(g_normal, frag_uv).xy);
        color = srgb_to_linear(normal * 0.5 + 0.5);
        break;
    }
    case VIEW_ALBEDO:
        // A colour, so the usual encoding is right.
        color = albedo.rgb;
        break;
    case VIEW_MATERIAL:
        // Metallic, occlusion map, roughness.
        color = srgb_to_linear(vec3(texture(g_material, frag_uv).rg, albedo.a));
        break;
    case VIEW_DEPTH: {
        // The distance along the view: each doubling is one step, from black at
        // the near plane to white at the far one.
        float distance = params.near * params.far
            / (params.near + (params.far - params.near) * depth);
        color = srgb_to_linear(vec3(log(distance / params.near) / log(params.far / params.near)));
        break;
    }
    case VIEW_VELOCITY:
        // Grey stands still. 32 pixels to the right are full red, down full green.
        color = srgb_to_linear(vec3(texture(g_velocity, frag_uv).rg / 64.0 + 0.5, 0.5));
        break;
    case VIEW_OCCLUSION:
        color = srgb_to_linear(texture(occlusion_map, frag_uv).rrr);
        break;
    case VIEW_CASCADES:
        // Red, green, blue and yellow, from the smallest box on.
        color = srgb_to_linear(cascade_color(relative_position(frag_uv, depth)));
        break;
    case VIEW_LIGHTS:
        color = srgb_to_linear(lights_color(depth));
        break;
    case VIEW_INDIRECT:
        // A colour too.
        color = depth > 0.0 ? indirect_color(depth) : vec3(0.0);
        break;
    }
    // What the surface views show where there is no surface.
    bool surface = params.view == VIEW_NORMAL || params.view == VIEW_ALBEDO
        || params.view == VIEW_MATERIAL || params.view == VIEW_CASCADES
        || params.view == VIEW_LIGHTS;
    if (depth == 0.0 && surface) {
        color = vec3(0.0);
    }
    out_color = vec4(color, 1.0);
}
