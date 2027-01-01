// What a white surface sends to the eye of the light that comes from everywhere else than
// straight from the sun and the lamps: the irradiance over pi. Before the surface's color and
// what is hidden from it close by.
vec3 indirect_light(vec3 normal, vec3 above, vec3 below) {
    // Not `mix`: with one colour for both the sum is exactly that.
    return below + (above - below) * (normal.z * 0.5 + 0.5);
}
