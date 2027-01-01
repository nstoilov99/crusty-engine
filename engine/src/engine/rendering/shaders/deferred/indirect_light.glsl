// The light that comes from everywhere else than straight from the sun and the lamps. A scene
// with a sky has the sky's, another one two colours. Needs `sky_light.glsl`.

vec3 two_colors(vec3 towards, vec3 above, vec3 below) {
    // Not `mix`: with one colour for both the sum is exactly that.
    return below + (above - below) * (towards.z * 0.5 + 0.5);
}

// What a white surface sends to the eye: the irradiance over pi. Before the surface's colour
// and what is hidden from it close by.
vec3 indirect_light(vec3 normal, vec3 above, vec3 below) {
    return sky_frame.exists != 0 ? sky_on_white(normal) : two_colors(normal, above, below);
}

// How much a surface mirrors of an even light from all around, by the surface model of the sun
// (`reflected`): this share for its colour at right angles, and this much on top at any. Fitted
// to the sums over that model, for metal and for paint to 2.5% up to 45 degrees from straight on,
// and beyond that to 0.04 and 0.01.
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

// What a surface sends to the eye of it, as `reflected` does of one light.
vec3 indirect_reflected(vec3 N, vec3 V, vec3 albedo, float roughness, float metallic, vec3 above,
                        vec3 below) {
    float cos_eye = clamp(dot(N, V), 0.0, 1.0);
    vec2 share = mirrored_share(roughness, cos_eye);
    vec3 mirrored = mix(vec3(0.04), albedo, metallic) * share.x + share.y;
    // The rougher, the more of it comes from straight ahead of the surface.
    vec3 towards =
        normalize(mix(reflect(-V, N), N, roughness * roughness * roughness));
    vec3 around = sky_frame.exists != 0 ? sky_mirrored(towards, roughness)
                                        : two_colors(towards, above, below);
    vec3 scattered = (1.0 - mirrored) * (1.0 - metallic) * albedo;
    return scattered * indirect_light(N, above, below) + mirrored * around;
}
