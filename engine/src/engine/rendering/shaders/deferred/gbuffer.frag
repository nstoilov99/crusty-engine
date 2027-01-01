#version 460
#extension GL_EXT_nonuniform_qualifier : require

layout(location = 0) in vec3 frag_world_normal;
layout(location = 1) in vec2 frag_uv;
layout(location = 2) in vec4 frag_world_tangent;
layout(location = 3) flat in uint frag_material;
layout(location = 4) in vec3 frag_on_screen;
layout(location = 5) in vec3 frag_last_on_screen;
layout(location = 6) flat in float frag_receives_shadows;
layout(location = 7) flat in uvec2 frag_paint;
layout(location = 8) flat in vec2 frag_origin;

#define FRAME_SET 0
#define FRAME_BINDING 1
#include "frame_uniforms.glsl"
#include "normals.glsl"
layout(set = 0, binding = 8) readonly buffer Paint { uint paint_texels[]; };

// Every material there is (`material.rs`). An instance names its own.
struct Material {
    vec4  base_color_factor;
    vec3  emissive_factor;
    float metallic_factor;
    float roughness_factor;
    uint  albedo;
    uint  normal;
    uint  metallic_roughness;
    uint  ao;
};
layout(set = 1, binding = 0) uniform sampler material_sampler;
layout(set = 1, binding = 1) readonly buffer Materials {
    Material data[];
} materials;
layout(set = 1, binding = 2) uniform texture2D textures[];

// How large a pixel of the picture is in the scene's: a texture is as fine as the picture shows
// it.
vec2 finer() {
    return frame.render_size / frame.output_size;
}

// One draw has instances of several materials, so the slot differs within it.
vec4 sample_slot(uint slot) {
    return texture(sampler2D(textures[nonuniformEXT(slot)], material_sampler), frag_uv,
                   log2(finer().y));
}

// What the ground, or anything else, is made of at one place.
struct Surface {
    vec3 albedo;
    vec3 emissive;
    vec2 normal;  // x and y of the normal, in tangent space
    float rough;
    float metal;
    float ao;
};

Surface of_material(Material material) {
    vec4 albedo_s = sample_slot(material.albedo) * material.base_color_factor;
    vec3 mr_s = sample_slot(material.metallic_roughness).rgb;
    return Surface(
        albedo_s.rgb,
        material.emissive_factor,
        // A cooked one has no blue, and what the two leave for z says it as well.
        sample_slot(material.normal).rg * 2.0 - 1.0,
        mr_s.g * material.roughness_factor,
        mr_s.b * material.metallic_factor,
        sample_slot(material.ao).r);
}

// The pages of `ground_paint.rs`: first those of the two finest levels, with a texel for each
// 1 and 2 m, then those of the coarser ones up to 256 m.
const uint NEAR_PAGES = 48 + 24;
const uint NEAR_TEXELS = 257 * 257 + 129 * 129;
const uint FAR_TEXELS = 5722;
const uint FIRST_TEXEL[9] = uint[](0, 257 * 257, 0, 4225, 5314, 5603, 5684, 5709, 5718);
const uint NO_PAINT = 0xffffffff;
const uint NO_NEAR = 0xffff;

// The weights at `place`, in metres from the sector's corner.
vec4 weights_at(vec2 place, int level) {
    uint first = FIRST_TEXEL[level] + (level < 2
        ? (frag_paint.y & 0xffff) * NEAR_TEXELS
        : NEAR_PAGES * NEAR_TEXELS + frag_paint.x * FAR_TEXELS);
    int side = (256 >> level) + 1;
    vec2 at = clamp(place / float(1 << level), 0.0, float(side - 1));
    ivec2 texel = min(ivec2(at), side - 2);
    vec2 part = at - vec2(texel);
    uint row = first + texel.y * side + texel.x;
    vec4 low = mix(unpackUnorm4x8(paint_texels[row]),
                   unpackUnorm4x8(paint_texels[row + 1]), part.x);
    vec4 high = mix(unpackUnorm4x8(paint_texels[row + side]),
                    unpackUnorm4x8(paint_texels[row + side + 1]), part.x);
    return mix(low, high, part.y);
}

// From here to twice as far the weights become as coarse as those that are always there. The
// finest ones come in before (`world/paint.rs`), so that nobody sees it.
const float FINE_UNTIL = 240.0;

vec4 weights(vec2 place, vec2 along_x, vec2 along_y) {
    float away = length(relative_position(gl_FragCoord.xy / frame.render_size, gl_FragCoord.z));
    float level = clamp(away / FINE_UNTIL - 1.0, 0.0, 1.0) * 2.0;
    // As wide as a pixel is there. Seen flat it is far longer than wide: between the two, but an
    // eighth of the length at least, or a path across the view would flicker.
    float one = length(along_x), other = length(along_y);
    float wide = max(sqrt(one * other), max(one, other) / 8.0);
    level = max(level, log2(max(wide, 1.0)));
    if ((frag_paint.y & 0xffff) == NO_NEAR) {
        level = max(level, 2.0);
    }
    level = clamp(level, 0.0, 8.0);
    int fine = int(level);
    vec4 is = weights_at(place, fine);
    if (level > float(fine)) {
        is = mix(is, weights_at(place, fine + 1), level - float(fine));
    }
    return is / dot(is, vec4(1.0));
}

Surface of_ground() {
    vec2 cell = vec2(frag_paint.y >> 16 & 0xff, frag_paint.y >> 24);
    vec2 place = (frag_uv + cell) * 64.0;
    vec2 along_x = dFdx(place) * finer().x, along_y = dFdy(place) * finer().y;
    vec4 weights = weights(place, along_x, along_y);
    // Where the sector begins in the world, so that a picture goes on in the next one.
    vec2 corner = frag_origin - cell * 64.0;
    Surface sum = Surface(vec3(0.0), vec3(0.0), vec2(0.0), 0.0, 0.0, 0.0);
    for (int layer = 0; layer < 4; layer++) {
        float weight = weights[layer];
        if (weight <= 0.0) {
            continue;
        }
        float times = 1.0 / frame.paint_metres[layer];
        vec2 uv = place * times + fract(corner * times);
        vec2 dx = along_x * times, dy = along_y * times;
        Material material = materials.data[frame.paint_materials[layer]];
#define LAYER_SLOT(slot) \
    textureGrad(sampler2D(textures[nonuniformEXT(slot)], material_sampler), uv, dx, dy)
        vec3 mr_s = LAYER_SLOT(material.metallic_roughness).rgb;
        sum.albedo += weight * (LAYER_SLOT(material.albedo) * material.base_color_factor).rgb;
        sum.emissive += weight * material.emissive_factor;
        sum.normal += weight * (LAYER_SLOT(material.normal).rg * 2.0 - 1.0);
        sum.rough += weight * mr_s.g * material.roughness_factor;
        sum.metal += weight * mr_s.b * material.metallic_factor;
        sum.ao += weight * LAYER_SLOT(material.ao).r;
    }
    return sum;
}

layout(location = 0) out vec4 out_normal;
layout(location = 1) out vec4 out_albedo;
layout(location = 2) out vec4 out_material;
layout(location = 3) out vec4 out_emissive;
layout(location = 4) out vec2 out_velocity;

void main() {
    Surface surface;
    if (frag_paint.x == NO_PAINT) {
        surface = of_material(materials.data[frag_material]);
    } else {
        surface = of_ground();
    }

    // Build TBN from interpolated tangent/bitangent/normal, sample tangent-space normal.
    vec3 N  = normalize(frag_world_normal);
    vec3 T  = normalize(frag_world_tangent.xyz);
    vec3 B  = cross(N, T) * frag_world_tangent.w;
    mat3 TBN = mat3(T, B, N);
    vec3 n_tan  = vec3(surface.normal, 0.0);
    n_tan.z     = sqrt(max(1.0 - dot(n_tan.xy, n_tan.xy), 0.0));
    vec3 world_n = normalize(TBN * n_tan);

    out_normal   = vec4(folded(world_n), folded(N));
    out_albedo   = vec4(surface.albedo, surface.rough);
    out_material = vec4(surface.metal, surface.ao, frag_receives_shadows, 1.0);
    out_emissive = vec4(surface.emissive, 0.0);

    // What was behind the camera, or not there, was nowhere on screen. The limit is
    // what the half floats of the target hold. `precise`, so that what stands still has
    // 0: else a GPU may round one of the two quotients and not the other.
    precise vec2 moved = vec2(0.0);
    if (frag_last_on_screen.z > 0.0) {
        moved = frag_on_screen.xy / frag_on_screen.z -
            frag_last_on_screen.xy / frag_last_on_screen.z;
    }
    out_velocity = clamp(moved, vec2(-65504.0), vec2(65504.0));
}
