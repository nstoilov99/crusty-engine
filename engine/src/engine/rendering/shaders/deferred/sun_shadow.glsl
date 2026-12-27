// The sun's shadow. The includer defines SHADOW_SET, and has `frame_uniforms.glsl`
// before this.
layout(set = SHADOW_SET, binding = 0) uniform sampler2DShadow shadow_map;

// How much of the sun reaches a point: 0 to 1. The point is relative to the
// camera.
float sun_shadow(vec3 relative_pos, vec3 normal, vec3 to_sun, float shadow_bias) {
    vec3 proj_coords = (frame.shadow_from_relative * vec4(relative_pos, 1.0)).xyz;
    // glam's orthographic_rh produces NDC.z in [0, 1] (Vulkan convention),
    // so only XY need the [-1,1] -> [0,1] remap. Z is already a depth value.
    proj_coords.xy = proj_coords.xy * 0.5 + 0.5;

    if (proj_coords.z > 1.0 || proj_coords.z < 0.0 ||
        proj_coords.x < 0.0 || proj_coords.x > 1.0 ||
        proj_coords.y < 0.0 || proj_coords.y > 1.0) {
        return 1.0;
    }

    float bias = max(shadow_bias * (1.0 - dot(normal, to_sun)), shadow_bias * 0.1);
    float current_depth = proj_coords.z - bias;

    // 5x5 PCF with a 1.5-texel stride. The hardware shadow sampler already
    // does a 2x2 bilinear compare per tap, so effective filter footprint is
    // ~8 texels — soft enough to read as a real shadow without looking blurry.
    float shadow = 0.0;
    vec2 texel_size = 1.0 / textureSize(shadow_map, 0);
    for(int x = -2; x <= 2; ++x) {
        for(int y = -2; y <= 2; ++y) {
            vec2 offset = vec2(x, y) * texel_size * 1.5;
            shadow += texture(shadow_map, vec3(proj_coords.xy + offset, current_depth));
        }
    }
    return shadow / 25.0;
}
