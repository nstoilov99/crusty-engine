// The light that comes from everywhere else than straight from the sun and the lamps: what the
// probes have, and outside of them the sky's. A scene without a sky has two colours for that.
// Needs `sky_light.glsl`, and gets the probes from the next one.
#include "hearth.glsl"

vec3 two_colors(vec3 towards, vec3 above, vec3 below) {
    // Not `mix`: with one colour for both the sum is exactly that.
    return below + (above - below) * (towards.z * 0.5 + 0.5);
}

// What a white surface sends to the eye where nothing is around it: the irradiance over pi.
vec3 outside_on_white(vec3 normal, vec3 above, vec3 below) {
    return sky_frame.exists != 0 ? sky_on_white(normal) : two_colors(normal, above, below);
}

// How much a surface mirrors of an even light from all around, by the surface model of the sun
// (`reflected`): this share for its colour at right angles, and this much on top at any. Fitted
// to the sums over that model, for metal and for paint to 3% up to 45 degrees from straight on,
// and beyond that to 0.05 and 0.015.
vec2 mirrored_share(float roughness, float cos_eye) {
    vec4 rough = vec4(1.0, roughness, roughness * roughness, roughness * roughness * roughness);
    vec4 eye = vec4(1.0, cos_eye, cos_eye * cos_eye, cos_eye * cos_eye * cos_eye);
    const mat4 SCALE = mat4(-0.106, 2.322, -1.321, 0.084,
                            -0.209, -1.218, 1.955, 0.023,
                            2.880, -8.683, 7.312, -3.589,
                            -2.001, 7.366, -8.175, 3.660);
    const mat3x4 BIAS = mat3x4(-0.051, 2.710, -6.129, 3.480,
                               0.314, -7.340, 18.481, -11.544,
                               -0.255, 4.853, -13.309, 9.052);
    float past = 1.0 - cos_eye;
    float bias = dot(eye * BIAS, rough.xyz) * past * past * past;
    return clamp(vec2(dot(eye * SCALE, rough), bias), 0.0, 1.0);
}

// Where the light that a surface mirrors comes from, V being towards the eye. The rougher it is,
// the more of that is from straight ahead of it.
vec3 mirrored_from(vec3 N, vec3 V, float roughness) {
    return normalize(mix(reflect(-V, N), N, roughness * roughness * roughness));
}

// What comes to a surface. `position` is from the corner `cell` of a cell (`hearth_cell`),
// as a place of the world loses digits far from the origin; `surface` is its own normal, which N is not
// where a texture bends that, and `towards` what `mirrored_from` says.
struct Indirect {
    vec3 on_white;  // what a white one sends to the eye
    vec3 mirrored;  // what comes from `towards`, over as wide a part as the roughness mirrors
};

Indirect indirect_light(bool has_probes, ivec3 cell, vec3 position, vec3 surface, vec3 N, vec3 towards,
                        float roughness, vec3 above, vec3 below) {
    Indirect light;
    light.on_white = outside_on_white(N, above, below);
    light.mirrored = sky_frame.exists != 0 ? sky_mirrored(towards, roughness)
                                           : two_colors(towards, above, below);
    if (has_probes) {
        Asks asks;
        asks.normal = surface;
        asks.towards = towards;
        hearth_harmonics(N, asks.on_white);
        hearth_harmonics(towards, asks.ahead);
        float outside;
        Arrives it = hearth_at(cell, position, asks, -1, outside);
        light.on_white = light.on_white * outside + it.on_white;
        // Four numbers do not say where the sky ends, so it starts before their half.
        float sky = mix(smoothstep(0.1, 0.5, it.sky / max(1.0 - outside, 1e-3)), 1.0, outside);
        light.mirrored = mix(it.ahead / max(1.0 - outside, 1e-3), light.mirrored, sky);
    }
    return light;
}

// What a surface sends to the eye of it, as `reflected` does of one light.
vec3 indirect_reflected(Indirect light, vec3 N, vec3 V, vec3 albedo, float roughness,
                        float metallic) {
    float cos_eye = clamp(dot(N, V), 0.0, 1.0);
    vec2 share = mirrored_share(roughness, cos_eye);
    vec3 mirrored = mix(vec3(0.04), albedo, metallic) * share.x + share.y;
    vec3 scattered = (1.0 - mirrored) * (1.0 - metallic) * albedo;
    return scattered * light.on_white + mirrored * light.mirrored;
}
