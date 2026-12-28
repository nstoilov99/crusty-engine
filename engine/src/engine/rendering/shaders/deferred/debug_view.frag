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
} params;

layout(location = 0) out vec4 out_color;

// `DebugView`'s numbers. A test keeps them in this order.
const uint VIEW_NORMAL = 1u;
const uint VIEW_ALBEDO = 2u;
const uint VIEW_MATERIAL = 3u;
const uint VIEW_DEPTH = 4u;
const uint VIEW_VELOCITY = 5u;
const uint VIEW_OCCLUSION = 6u;

// The target encodes what it gets as sRGB. This undoes it: the byte in the
// picture is then the value times 255.
vec3 as_byte(vec3 value) {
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
    case VIEW_NORMAL:
        color = as_byte(texture(g_normal, frag_uv).rgb * 0.5 + 0.5);
        break;
    case VIEW_ALBEDO:
        // A colour, so the usual encoding is right.
        color = albedo.rgb;
        break;
    case VIEW_MATERIAL:
        // Metallic, occlusion map, roughness.
        color = as_byte(vec3(texture(g_material, frag_uv).rg, albedo.a));
        break;
    case VIEW_DEPTH: {
        // The distance along the view: each doubling is one step, from black at
        // the near plane to white at the far one.
        float distance = params.near * params.far
            / (params.near + (params.far - params.near) * depth);
        color = as_byte(vec3(log(distance / params.near) / log(params.far / params.near)));
        break;
    }
    case VIEW_VELOCITY:
        // Grey stands still. 32 pixels to the right are full red, down full green.
        color = as_byte(vec3(texture(g_velocity, frag_uv).rg / 64.0 + 0.5, 0.5));
        break;
    case VIEW_OCCLUSION:
        color = as_byte(texture(occlusion_map, frag_uv).rrr);
        break;
    }
    // What the surface views show where there is no surface.
    bool surface = params.view == VIEW_NORMAL || params.view == VIEW_ALBEDO
        || params.view == VIEW_MATERIAL;
    if (depth == 0.0 && surface) {
        color = vec3(0.0);
    }
    out_color = vec4(color, 1.0);
}
