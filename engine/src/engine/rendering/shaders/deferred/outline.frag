#version 460

// A line around what `outline_mask.frag` marked, on the outside: about two pixels at a
// scale of 1. Pale where something is in front of the object.
layout(set = 0, binding = 0) uniform sampler2D mask;

layout(push_constant) uniform OutlineParams {
    vec4 first;     // linear rgb
    vec4 others;    // linear rgb
    float scale;    // physical pixels per point
} params;

layout(location = 0) out vec4 out_color;

// How much of the line is left behind something.
const float BEHIND = 0.5;
const int RADIUS = 3;
// Of the blur, in points.
const float SIGMA = 1.3;

// `near` is how much around the pixel the object covers, and how much of it is seen.
float line(vec2 near, float inside) {
    float strength = smoothstep(0.0, 0.13, near.x) * (1.0 - inside);
    float seen = near.y / max(near.x, 1e-4);
    return strength * mix(BEHIND, 1.0, smoothstep(0.35, 0.65, seen));
}

void main() {
    vec2 texel = 1.0 / vec2(textureSize(mask, 0));
    vec2 uv = gl_FragCoord.xy * texel;
    vec4 near = vec4(0.0);
    float total = 0.0;
    for (int y = -RADIUS; y <= RADIUS; y++) {
        for (int x = -RADIUS; x <= RADIUS; x++) {
            float weight = exp(-float(x * x + y * y) / (2.0 * SIGMA * SIGMA));
            near += weight * textureLod(mask, uv + vec2(x, y) * params.scale * texel, 0.0);
            total += weight;
        }
    }
    near /= total;
    vec4 here = texelFetch(mask, ivec2(gl_FragCoord.xy), 0);

    // The first object's line over that of the others.
    float first = line(near.rg, here.r);
    float others = line(near.ba, here.b) * (1.0 - first);
    float alpha = first + others;
    if (alpha < 0.004) {
        discard;
    }
    out_color = vec4((params.first.rgb * first + params.others.rgb * others) / alpha, alpha);
}
