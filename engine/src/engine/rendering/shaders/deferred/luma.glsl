// How bright a colour counts as in the resolve. What a particle adds is in the picture's
// alpha by the same measure.
float luma(vec3 color) {
    return dot(color, vec3(0.25, 0.5, 0.25));
}
