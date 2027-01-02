// Hearth: the light that the probes around a place have for it (ADR 0009). `hearth_pass.rs`
// fills the buffers. The includer defines FRAME_SET. Needs `normals.glsl`.

// `frame_uniforms::HEARTH_BINDING` and the next two.
#define HEARTH_BINDING 7
#define HEARTH_SEEN_BINDING 8
#define HEARTH_LIGHT_BINDING 9

const uint HEARTH_DIRECTIONS = 64;
const int HEARTH_CELLS = 64;            // along each side of the grid
const int HEARTH_NEAREST = 32;          // `hearth::NEAREST`
const uint HEARTH_SKY = 0xffffu;
const float HEARTH_FAR = 192.0;
const uint HEARTH_LIGHT = 16;           // words for each probe

layout(set = FRAME_SET, binding = HEARTH_BINDING) readonly buffer HearthBlocks {
    vec4 directions[HEARTH_DIRECTIONS];
    // By the square of an unfolded octahedron: the three directions nearest to it.
    uint nearest[HEARTH_NEAREST * HEARTH_NEAREST];
    // The grid goes around in both directions: a cell is at the rest of its place. Which one it
    // is, its lowest block, how many are over each other, and where its words start.
    uvec4 cells[HEARTH_CELLS * HEARTH_CELLS];
    // `hearth::Packed::words` of each cell, whose numbers are of all of these here.
    uint words[];
} hearth;
// What each probe met (`hearth::Seen`).
layout(set = FRAME_SET, binding = HEARTH_SEEN_BINDING) readonly buffer HearthSeen {
    uvec2 hearth_seen[];
};
// What arrives at each probe: nine numbers for each colour in 16 bits and the power of two that
// they are shares of, how much less it is half a metre farther back in six directions (5 bits
// each), and how much of the sky it sees. Not in half floats: lavapipe crashes as it compiles
// their unpacking for the CPU that `verify` asks for.
layout(set = FRAME_SET, binding = HEARTH_LIGHT_BINDING) readonly buffer HearthLight {
    uint hearth_light[];
};

// What arrives at a place.
struct Arrives {
    vec3 on_white;  // what a white surface there sends to the eye: the irradiance over pi
    vec3 ahead;     // the same for one that faces another way
    float sky;      // how much of the sky is to be seen that way
};

vec3 hearth_normal(uvec2 seen) {
    return unfolded(vec2(seen.x >> 16 & 255u, seen.x >> 24) / 255.0 * 2.0 - 1.0);
}

bool hearth_is_sky(uvec2 seen) {
    return (seen.x & 0xffffu) == HEARTH_SKY;
}

float hearth_distance(uvec2 seen) {
    return float(seen.x & 0xffffu) * (HEARTH_FAR / 65534.0);
}

// The spherical harmonics in a direction.
void hearth_harmonics(vec3 d, out float all[9]) {
    all[0] = 0.282095;
    all[1] = 0.488603 * d.y;
    all[2] = 0.488603 * d.z;
    all[3] = 0.488603 * d.x;
    all[4] = 1.092548 * d.x * d.y;
    all[5] = 1.092548 * d.y * d.z;
    all[6] = 0.315392 * (3.0 * d.z * d.z - 1.0);
    all[7] = 1.092548 * d.x * d.z;
    all[8] = 0.546274 * (d.x * d.x - d.y * d.y);
}

// The corner of the cell that a place of the world is in.
ivec3 hearth_cell(vec3 position) {
    return ivec3(ivec2(floor(position.xy)) >> 6 << 6, 0);
}

// Where the record of the block around a place starts in the words, 0 without one.
uint hearth_record(ivec3 place) {
    ivec2 cell = place.xy >> 6;
    uvec4 it = hearth.cells[(cell.y & 63) * HEARTH_CELLS + (cell.x & 63)];
    uint name = uint(cell.x) & 0xffffu | uint(cell.y) << 16;
    int layer = (place.z >> 2) - int(it.y);
    if (it.x != name || layer < 0 || layer >= int(it.z)) {
        return 0;
    }
    ivec2 block = place.xy >> 2 & 15;
    return hearth.words[it.w + uint((layer * 16 + block.y) * 16 + block.x)];
}

uint hearth_bit(ivec3 place) {
    place &= 3;
    return uint(place.x + place.y * 4 + place.z * 16);
}

uint hearth_half_bit(ivec3 place) {
    place = (place & 3) >> 1;
    return uint(place.x + place.y * 2 + place.z * 4);
}

// Whether the cube of this size around a place has its probes.
bool hearth_is_filled(uint record, ivec3 place, int size) {
    if (size == 1) {
        uint bit = hearth_bit(place);
        return (hearth.words[record + 3 + (bit >> 5)] >> (bit & 31u) & 1u) != 0;
    }
    uint wide = hearth.words[record + 7];
    return (wide >> (size == 2 ? hearth_half_bit(place) : 8u) & 1u) != 0;
}

// Whether nothing in the cube of this size is shut off from its corners.
bool hearth_is_open(uint record, ivec3 place, int size) {
    if (size == 1) {
        uint bit = hearth_bit(place);
        return (hearth.words[record + 10 + (bit >> 5)] >> (bit & 31u) & 1u) != 0;
    }
    uint wide = hearth.words[record + 7] >> 18;
    return (wide >> (size == 2 ? hearth_half_bit(place) : 8u) & 1u) != 0;
}

// 1 where all eight cubes of this size around a place have them. Of the smallest ones it is half
// of that where the places beside it are not inside, as the light changes most from those to the
// next: it has two metres for it.
float hearth_inside(uint record, ivec3 place, int size) {
    if (size == 1) {
        uint bit = hearth_bit(place);
        uint word = record + (bit >> 5);
        uint both = (hearth.words[word + 5] >> (bit & 31u) & 1u)
                  + (hearth.words[word + 8] >> (bit & 31u) & 1u);
        return float(both) * 0.5;
    }
    uint wide = hearth.words[record + 7] >> 9;
    return float(wide >> (size == 2 ? hearth_half_bit(place) : 8u) & 1u);
}

// The number of the probe there, or -1.
int hearth_find(uint record, ivec3 place) {
    uint bit = hearth_bit(place);
    uint low = hearth.words[record + 1];
    uint places = bit < 32 ? low : hearth.words[record + 2];
    uint within = bit & 31u;
    if ((places >> within & 1u) == 0) {
        return -1;
    }
    uint before = bitCount(places & ((1u << within) - 1u)) + (bit < 32 ? 0 : bitCount(low));
    return int(hearth.words[record] + before);
}

// How much a probe counts for a place, `way` from it: all where the place lies at most `behind`
// the plane of each of the three things that the probe met nearest to that direction, and hardly
// where it is farther behind one.
float hearth_sees(uint probe, vec3 way, float behind) {
    // At the probe itself there is no direction.
    if (dot(way, way) < 1e-8) {
        return 1.0;
    }
    float most = behind;
    ivec2 at = min(ivec2((folded(way) * 0.5 + 0.5) * float(HEARTH_NEAREST)), HEARTH_NEAREST - 1);
    uint three = hearth.nearest[at.y * HEARTH_NEAREST + at.x];
    for (int i = 0; i < 3; ++i) {
        uint direction = three >> (i * 8) & 255u;
        uvec2 seen = hearth_seen[probe * HEARTH_DIRECTIONS + direction];
        if (hearth_is_sky(seen)) {
            continue;
        }
        vec3 met = hearth.directions[direction].xyz * hearth_distance(seen);
        most = max(most, dot(hearth_normal(seen), met - way));
    }
    float less = behind / most;
    less *= less;
    return most > behind ? less * less * less * 1e-3 : 1.0;
}

// Who asks: the normal of the surface, off which the probes are looked for, and the functions in
// the two directions of `Arrives`, the second of which is `towards`.
struct Asks {
    vec3 normal;
    vec3 towards;
    float on_white[9];
    float ahead[9];
};

// What one probe has for it, which is `before` metres in front of the surface.
Arrives hearth_from(uint probe, Asks asks, float before) {
    uint first = probe * HEARTH_LIGHT;
    // Red, green and blue one after another.
    float all[28];
    // By its exponent alone.
    float scale = uintBitsToFloat(hearth_light[first + 13] >> 16 << 23);
    for (uint i = 0; i < 14; ++i) {
        vec2 two = unpackSnorm2x16(hearth_light[first + i]) * scale;
        all[i * 2] = two.x;
        all[i * 2 + 1] = two.y;
    }
    Arrives sum = Arrives(vec3(0.0), vec3(0.0), 0.0);
    for (uint i = 0; i < 9; ++i) {
        vec3 color = vec3(all[i * 3], all[i * 3 + 1], all[i * 3 + 2]);
        sum.on_white += color * asks.on_white[i];
        sum.ahead += color * asks.ahead[i];
    }
    uint less = hearth_light[first + 14];
    bvec3 down = lessThan(asks.normal, vec3(0.0));
    vec3 left = vec3(less >> (down.x ? 5 : 0) & 31u, less >> (down.y ? 15 : 10) & 31u,
                     less >> (down.z ? 25 : 20) & 31u);
    float steep = dot(log2((left + 1.0) / 32.0), asks.normal * asks.normal);
    sum.on_white = max(sum.on_white, vec3(0.0)) * exp2(steep * clamp(before, -1.0, 1.0) * 2.0);
    sum.ahead = max(sum.ahead, vec3(0.0));
    // The mean of what it sees, and that in the directions of the axes.
    vec4 sky = unpackUnorm4x8(hearth_light[first + 15]);
    sum.sky = sky.x + 3.0 * dot(sky.yzw - 128.0 / 255.0, asks.towards);
    return sum;
}

// How far off a surface the place is that the probes around it are looked for.
const float HEARTH_OFF = 0.03;

// What the eight probes of a cube have for a place in it, `at` from a cell's corner, as far as
// they see it: those of `seen_by` if that is not negative. `inside` is how far the place is from the cubes without
// probes of this size, from 0 beside one to 1.
Arrives hearth_around(ivec3 cell, vec3 at, int size, Asks asks, int seen_by, out float inside) {
    vec3 cube = floor(at / float(size));
    // Right at a corner that alone sees it, its share would be none.
    vec3 within = clamp(at / float(size) - cube, 1e-4, 1.0 - 1e-4);
    float behind = size == 4 ? 0.5 : 0.02;
    Arrives sum = Arrives(vec3(0.0), vec3(0.0), 0.0);
    float weights = 0.0;
    inside = 0.0;
    bool is_open = false;
    for (int i = 0; i < 8; ++i) {
        ivec3 corner = ivec3(i & 1, i >> 1 & 1, i >> 2);
        ivec3 place = (ivec3(cube) + corner) * size;
        uint record = hearth_record(cell + place);
        if (record == 0) {
            continue;
        }
        if (i == 0) {
            is_open = hearth_is_open(record, place, size);
        }
        vec3 shares = mix(1.0 - within, within, vec3(corner));
        float share = shares.x * shares.y * shares.z;
        inside += hearth_inside(record, place, size) * share;
        vec3 way = at - vec3(place);
        float facing = 0.5 - 0.5 * dot(normalize(way + vec3(1e-6)), asks.normal);
        float weight = share * (facing * facing + 0.05);
        int probe = hearth_find(record, place);
        // The one probe of a room can be at the other end of the cube.
        if (weight <= 0.0 || probe < 0) {
            continue;
        }
        // Small things, such as a stair, are finer than what a probe can tell apart. Where the
        // capture found nothing hidden from all eight, the one that is hidden least has the word.
        float sees = seen_by < 0 ? hearth_sees(uint(probe), way, behind) : float(seen_by >> i & 1);
        weight *= is_open || sees == 1.0 ? sees : 0.0;
        if (weight > 0.0) {
            Arrives it = hearth_from(uint(probe), asks, HEARTH_OFF - dot(way, asks.normal));
            sum.on_white += it.on_white * weight;
            sum.ahead += it.ahead * weight;
            sum.sky += it.sky * weight;
            weights += weight;
        }
    }
    // Without a probe there is no light.
    float scale = weights > 0.0 ? 1.0 / weights : 0.0;
    return Arrives(sum.on_white * scale, sum.ahead * scale, sum.sky * scale);
}

// What the probes have for a surface. `outside` is how much of its light is that from outside of
// all probes, and the rest is in what this gives. From closer probes to wider ones, and from
// those to none, it goes over the length of a cube, and from the closest over two. `position` is
// from the corner `cell` of a cell, as it was when `seen_by` was made: far from the origin a
// place of the world can be in another cube.
Arrives hearth_at(ivec3 cell, vec3 position, Asks asks, int seen_by, out float outside) {
    // As the CPU adds it, without a step left out: both have to find the same cube.
    precise vec3 at = position + asks.normal * HEARTH_OFF;
    ivec3 place = cell + ivec3(floor(at));
    uint record = hearth_record(place);
    Arrives sum = Arrives(vec3(0.0), vec3(0.0), 0.0);
    outside = 1.0;
    if (record == 0) {
        return sum;
    }
    for (int size = 1; size <= 4; size *= 2) {
        if (!hearth_is_filled(record, place, size)) {
            continue;
        }
        float inside;
        Arrives it = hearth_around(cell, at, size, asks, seen_by, inside);
        // The bits are those of the closest probes alone.
        float share = seen_by < 0 ? outside * inside : 1.0;
        sum.on_white += it.on_white * share;
        sum.ahead += it.ahead * share;
        sum.sky += it.sky * share;
        outside -= share;
        // What is rounded off is no light.
        if (outside < 1e-3) {
            outside = 0.0;
            break;
        }
    }
    return sum;
}
