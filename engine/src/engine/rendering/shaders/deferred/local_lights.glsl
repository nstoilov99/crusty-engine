// The point and spot lights of a frame, and which of them reach each part of the view.
// The includer defines FRAME_SET, and CLUSTER_ACCESS if it does more than read them.
// Rust uses the structs generated from these blocks (`light_clusters.rs`, `light_clusters_cs`).
#ifndef CLUSTER_ACCESS
#define CLUSTER_ACCESS readonly
#endif

// `frame_uniforms::LOCAL_LIGHTS_BINDING` and `LIGHT_CLUSTERS_BINDING`.
#define LOCAL_LIGHTS_BINDING 1
#define LIGHT_CLUSTERS_BINDING 2

struct LocalLight {
    vec3 position; // relative to the camera
    float radius;
    vec3 color; // times the intensity
    uint falloff;
    vec3 direction; // of a spot light, unit length
    float outer_cos;
    float cone_scale; // 1 / (inner_cos - outer_cos)
    // The sphere around all that it lights: how far along `direction`, and its radius.
    float sphere_offset;
    float sphere_radius;
};

layout(std430, set = FRAME_SET, binding = LOCAL_LIGHTS_BINDING) readonly buffer LocalLights {
    uint count;
    uint has_clusters; // 0: no pass wrote them, and a pixel goes through all lights
    LocalLight lights[];
} local_lights;

// A cluster is a tile of the picture between two depths. Rust has the same numbers
// (`light_clusters.rs`), and a test there checks them against this text.
const uvec3 CLUSTERS = uvec3(16, 9, 24);
#define LIGHT_WORDS 32 // for 32 lights each, `MAX_LOCAL_LIGHTS` in all; Rust asserts it

struct LightCluster {
    uint words; // a bit for each word below that is not 0
    uint lights[LIGHT_WORDS]; // a bit for each light
};

layout(std430, set = FRAME_SET, binding = LIGHT_CLUSTERS_BINDING) CLUSTER_ACCESS buffer LightClusters {
    LightCluster light_clusters[];
};

// The first slice ends 1 m from the camera, and each next one is 1.35 times as deep.
// The last begins at 757 m and ends at the camera's far plane.
const float SLICES_PER_DOUBLING = 2.3;

// Where a slice begins. Not for the first, which begins at the camera.
float slice_start(uint slice) {
    return exp2(float(slice - 1) / SLICES_PER_DOUBLING);
}

// The cluster of a pixel. `depth` is its distance along the view. `clusters_of` in
// `light_clusters.rs` is the same for the check of a captured frame: change both.
uint light_cluster(vec2 uv, float depth) {
    uvec2 tile = min(uvec2(uv * vec2(CLUSTERS.xy)), CLUSTERS.xy - 1);
    float after_first = max(log2(max(depth, 1e-4)) * SLICES_PER_DOUBLING, -1.0);
    uint slice = min(uint(floor(after_first) + 1.0), CLUSTERS.z - 1);
    return (slice * CLUSTERS.y + tile.y) * CLUSTERS.x + tile.x;
}
