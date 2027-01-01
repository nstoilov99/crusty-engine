// Spike of M20.2, thrown away: the probes (`world/pool.rs`). The includer defines HEARTH_SET.
const uint HEARTH_DIRECTIONS = 64;
const uint HEARTH_SKY = 0xffffu;
const float HEARTH_FAR = 192.0;
const float HEARTH_OFF = 0.03;
const float HEARTH_BEHIND = 0.1;

layout(set = HEARTH_SET, binding = 0) readonly buffer HearthTable {
    ivec3 origin;       // blocks of 4 m
    uint on;
    ivec3 blocks;
    uint count;         // of probes
    vec4 directions[64];
    vec4 sky[64];       // what comes from there
    uint nearest[1024]; // the three nearest directions, 8 bits each, by the octahedron
    uint table[];
} hearth;
layout(set = HEARTH_SET, binding = 1) readonly buffer HearthRecords { uint hearth_records[]; };
layout(set = HEARTH_SET, binding = 2) readonly buffer HearthPlaces { uint hearth_places[]; };
layout(set = HEARTH_SET, binding = 3) readonly buffer HearthHits { uvec2 hearth_hits[]; };
layout(set = HEARTH_SET, binding = 4) readonly buffer HearthSun { uint hearth_sun[]; };
#ifndef HEARTH_LIGHT
#define HEARTH_LIGHT readonly
#endif
layout(set = HEARTH_SET, binding = 5) HEARTH_LIGHT buffer HearthLight { uint hearth_light[]; };

vec2 hearth_fold(vec3 d) {
    d /= abs(d.x) + abs(d.y) + abs(d.z);
    vec2 signs = vec2(d.x < 0.0 ? -1.0 : 1.0, d.y < 0.0 ? -1.0 : 1.0);
    return (d.z < 0.0 ? (1.0 - abs(d.yx)) * signs : d.xy) * 0.5 + 0.5;
}

vec3 hearth_unfold(vec2 at) {
    at = at * 2.0 - 1.0;
    float z = 1.0 - abs(at.x) - abs(at.y);
    vec2 signs = vec2(at.x < 0.0 ? -1.0 : 1.0, at.y < 0.0 ? -1.0 : 1.0);
    return normalize(vec3(z < 0.0 ? (1.0 - abs(at.yx)) * signs : at, z));
}

vec3 hearth_normal(uvec2 hit) {
    return hearth_unfold(vec2(hit.x >> 16 & 255u, hit.x >> 24) / 255.0);
}

float hearth_distance(uvec2 hit) {
    return float(hit.x & 0xffffu) / 65534.0 * HEARTH_FAR;
}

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

// Where the record of the block around a lattice place starts, or -1.
int hearth_record(ivec3 place) {
    ivec3 block = (place >> 2) - hearth.origin;
    if (any(lessThan(block, ivec3(0))) || any(greaterThanEqual(block, hearth.blocks))) {
        return -1;
    }
    uint number = hearth.table[(block.z * hearth.blocks.y + block.y) * hearth.blocks.x + block.x];
    return int(number) * 6 - 6;
}

uint hearth_bit(ivec3 place) {
    place &= 3;
    return uint(place.x + place.y * 4 + place.z * 16);
}

// How far apart the probes around a place are, in metres. 0 without any.
int hearth_apart(vec3 at) {
    ivec3 cell = ivec3(floor(at));
    int record = hearth_record(cell);
    if (record < 0) {
        return 0;
    }
    uint bit = hearth_bit(cell);
    if ((hearth_records[record + 3 + (bit >> 5)] >> (bit & 31u) & 1u) != 0) {
        return 1;
    }
    uint wider = hearth_records[record + 5];
    ivec3 middle = (cell & 3) >> 1;
    if ((wider >> (middle.x + middle.y * 2 + middle.z * 4) & 1u) != 0) {
        return 2;
    }
    return (wider >> 8 & 1u) != 0 ? 4 : 0;
}

// The number of the probe there, or -1.
int hearth_find(ivec3 place) {
    int record = hearth_record(place);
    if (record < 0) {
        return -1;
    }
    uint bit = hearth_bit(place);
    uint low = hearth_records[record + 1];
    uint word = bit < 32 ? low : hearth_records[record + 2];
    uint within = bit & 31u;
    if ((word >> within & 1u) == 0) {
        return -1;
    }
    uint before = bitCount(word & ((1u << within) - 1u)) + (bit < 32 ? 0 : bitCount(low));
    return int(hearth_records[record] + before);
}

// Whether a probe sees a place: it lies before the planes of what the nearest directions met.
bool hearth_sees(uint probe, vec3 way, float behind) {
    vec2 texel = hearth_fold(way) * 32.0;
    uvec2 at = min(uvec2(texel), uvec2(31));
    uint three = hearth.nearest[at.y * 32 + at.x];
    for (int i = 0; i < 3; ++i) {
        uint direction = three >> (i * 8) & 255u;
        uvec2 hit = hearth_hits[probe * HEARTH_DIRECTIONS + direction];
        if ((hit.x & 0xffffu) == HEARTH_SKY) {
            continue;
        }
        vec3 met = hearth.directions[direction].xyz * hearth_distance(hit);
        if (dot(hearth_normal(hit), way - met) <= -behind) {
            return false;
        }
    }
    return true;
}

// The light that a probe has for a surface, `before` metres behind it.
vec3 hearth_from(uint probe, float harmonics[9], vec3 axes, bvec3 down, float before) {
    uint first = probe * 16;
    vec3 sum = vec3(0.0);
    // Pairs of halves, red, green and blue one after another.
    float all[28];
    for (uint i = 0; i < 14; ++i) {
        vec2 two = unpackHalf2x16(hearth_light[first + i]);
        all[i * 2] = two.x;
        all[i * 2 + 1] = two.y;
    }
    for (uint i = 0; i < 9; ++i) {
        sum += vec3(all[i * 3], all[i * 3 + 1], all[i * 3 + 2]) * harmonics[i];
    }
    // How much of it is left half a metre farther back, by the axes: 5 bits each.
    uint less = hearth_light[first + 14];
    vec3 left = vec3(less >> (down.x ? 5 : 0) & 31u, less >> (down.y ? 15 : 10) & 31u,
                     less >> (down.z ? 25 : 20) & 31u);
    float steep = dot(log2((left + 1.0) / 32.0), axes);
    return max(sum, vec3(0.0)) * exp2(steep * clamp(before, -1.0, 1.0) * 2.0);
}

// What `indirect_light` gives. With `seen_by` at least 0 these bits say which of the eight see
// the place. `w` is 0 where there are no probes at all.
vec4 hearth_at(vec3 position, vec3 normal, int seen_by) {
    vec3 at = position + normal * HEARTH_OFF;
    int apart = hearth_apart(at);
    if (apart == 0) {
        return vec4(0.0);
    }
    vec3 cell = floor(at / float(apart));
    vec3 within = at / float(apart) - cell;
    float harmonics[9];
    hearth_harmonics(normal, harmonics);
    vec3 axes = normal * normal;
    bvec3 down = lessThan(normal, vec3(0.0));
    vec3 sum = vec3(0.0);
    float weights = 0.0;
    for (int i = 0; i < 8; ++i) {
        if (seen_by >= 0 && (seen_by >> i & 1) == 0) {
            continue;
        }
        ivec3 corner = ivec3(i & 1, i >> 1 & 1, i >> 2);
        ivec3 place = (ivec3(cell) + corner) * apart;
        vec3 share = mix(1.0 - within, within, vec3(corner));
        vec3 way = at - vec3(place);
        float facing = -dot(normalize(way + vec3(1e-6)), normal) * 0.5 + 0.5;
        float weight = share.x * share.y * share.z * (facing * facing + 0.05);
        if (weight < 1e-5) {
            continue;
        }
        int probe = hearth_find(place);
        if (probe < 0 || (seen_by < 0 && !hearth_sees(uint(probe), way, apart == 4 ? 0.5 : HEARTH_BEHIND))) {
            continue;
        }
        float before = HEARTH_OFF - dot(way, normal);
        sum += hearth_from(uint(probe), harmonics, axes, down, before) * weight;
        weights += weight;
    }
    return vec4(weights > 1e-4 ? sum / weights : vec3(0.0), 1.0);
}
