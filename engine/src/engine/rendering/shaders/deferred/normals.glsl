// The two normals of a pixel in the G-buffer, each as a place on an octahedron that is unfolded
// into a square from -1 to 1: `xy` is the one that the normal map bends and that light is
// reflected by, `zw` the surface's own. What lies on the surface goes by the second: where its
// shadow is looked up, and what rises above it.

vec2 folded(vec3 normal) {
    normal /= abs(normal.x) + abs(normal.y) + abs(normal.z);
    vec2 signs = vec2(normal.x < 0.0 ? -1.0 : 1.0, normal.y < 0.0 ? -1.0 : 1.0);
    return normal.z < 0.0 ? (1.0 - abs(normal.yx)) * signs : normal.xy;
}

vec3 unfolded(vec2 at) {
    vec3 normal = vec3(at, 1.0 - abs(at.x) - abs(at.y));
    vec2 signs = vec2(at.x < 0.0 ? -1.0 : 1.0, at.y < 0.0 ? -1.0 : 1.0);
    if (normal.z < 0.0) {
        normal.xy = (1.0 - abs(at.yx)) * signs;
    }
    return normalize(normal);
}
