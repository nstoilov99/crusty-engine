#version 460

// Temporal anti-aliasing: the picture of this frame, which a jitter moved by a part of a
// pixel, joins the mean of the last ones. The mean is taken from where the surface was,
// held to the colours around the pixel, and thrown away where something else was there.
//
// The mean may have more pixels than a frame. "Pixel" is then one of the mean, and "texel" one
// of the frame.

layout(set = 0, binding = 0) uniform sampler2D picture;       // a: what particles added
layout(set = 0, binding = 1) uniform sampler2D velocity;
layout(set = 0, binding = 2) uniform sampler2D scene_depth;
layout(set = 0, binding = 3) uniform sampler2D last_picture;  // a: how much of it is particles
layout(set = 0, binding = 4) uniform sampler2D last_surface;  // as out_surface

#define FRAME_SET 1
#define FRAME_BINDING 0
#include "frame_uniforms.glsl"
#include "luma.glsl"

layout(push_constant) uniform ResolveParams {
    uint has_last;  // 0: the last pictures are not of the frame before
} params;

layout(location = 0) out vec4 out_picture;
// r: the farthest that the scene is around the pixel, g: what the frames in the mean are worth,
// below zero if it was the edge of something that moves against what is behind it,
// ba: how much a thin thing stood out here, in brightness and in tint. In a smaller scene b is
// below zero if something that stands still was here before something that moves.
layout(location = 1) out vec4 out_surface;

// What moves and what stands still. More frames than this are not worth more: the mean has
// to follow the light. The fewer they are, the more a still edge flickers.
const vec2 MOST_FRAMES = vec2(10.0, 20.0);
// How far from the mean of the pixels around it a colour may be, in their standard deviations.
const vec2 MOST_SPREAD = vec2(1.0, 1.5);
// A wire thinner than a pixel is missed by some frames, and then nothing around the pixel has
// its colour. What stood out may stay in the mean, by so much less with each frame.
const float HOLD = 0.7;
// It is forgotten once it stands out by no more than this, in parts of the brightness.
const float FAINT = 0.1;
// It stands still if it moves by less than about this share of a pixel.
const float STILL = 0.25;
// An edge moves against what is behind it if more than this is between them, in pixels.
const float APART = 0.1;
// Something else was there if all of it was so much nearer than what is there now.
const float NEARER = 0.9;
// Two depths are of one side of an edge if one is at least so much of the other.
const float SAME = 0.97;
// How much faster than its share of the mean what particles added goes, once they are gone. With
// less a spark leaves a trail, and with more an edge beside a spark that stands flickers.
const float GONE = 4.0;
// How far rounding may put a tint off, in parts of the brightness.
const float ROUNDING = 0.005;
// The largest number that a half float has, and the sky's distance.
const float MOST = 65504.0;
const float SKY = MOST;

// A bright pixel counts less, or a single one would flicker through the whole mean. By more
// than this the edges of all that is bright would be too dark.
const float LESS_BY_LUMA = 0.25;

vec3 weighted(vec3 color) {
    return color / (1.0 + LESS_BY_LUMA * luma(color));
}

vec3 unweighted(vec3 color) {
    return color / max(1.0 - LESS_BY_LUMA * luma(color), 1e-4);
}

// Bright particles over each other may be more than the picture can hold.
vec4 light(vec4 color) {
    return clamp(color, 0.0, MOST);
}

// How much the middle is above, or below, both of two that lie across from each other.
vec3 above_both(vec3 middle, vec3 a, vec3 b) {
    a = middle - a;
    b = middle - b;
    return step(vec3(0.0), a * b) * min(abs(a), abs(b));
}

// What of `off` is left on the way to the middle of the box, once it is inside.
float into_box(vec3 off, vec3 box) {
    vec3 over = abs(off) / box;
    return 1.0 / max(max(over.x, max(over.y, over.z)), 1.0);
}

vec3 to_ycocg(vec3 c) {
    return vec3(luma(c), 0.5 * (c.r - c.b), 0.5 * c.g - 0.25 * (c.r + c.b));
}

vec3 from_ycocg(vec3 c) {
    float t = c.x - c.z;
    return vec3(t + c.y, c.x + c.z, t - c.y);
}

float distance_of(vec2 uv, float depth) {
    return depth > 0.0 ? min(distance_ahead(uv, depth), SKY) : SKY;
}

// Between the pixels without the blur that a linear filter adds in each frame:
// Catmull-Rom, whose 16 pixels take 5 reads. The corners count for nearly nothing.
vec3 sharp(sampler2D source, vec2 uv, vec2 size) {
    vec2 at = uv * size;
    vec2 middle = floor(at - 0.5) + 0.5;
    vec2 f = at - middle;
    vec2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    vec2 w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    vec2 w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    vec2 w3 = f * f * (-0.5 + 0.5 * f);
    vec2 w12 = w1 + w2;
    vec2 p0 = (middle - 1.0) / size;
    vec2 p3 = (middle + 2.0) / size;
    vec2 p12 = (middle + w2 / w12) / size;
    vec4 sum = vec4(textureLod(source, vec2(p12.x, p0.y), 0.0).rgb, 1.0) * (w12.x * w0.y);
    sum += vec4(textureLod(source, vec2(p0.x, p12.y), 0.0).rgb, 1.0) * (w0.x * w12.y);
    sum += vec4(textureLod(source, p12, 0.0).rgb, 1.0) * (w12.x * w12.y);
    sum += vec4(textureLod(source, vec2(p3.x, p12.y), 0.0).rgb, 1.0) * (w3.x * w12.y);
    sum += vec4(textureLod(source, vec2(p12.x, p3.y), 0.0).rgb, 1.0) * (w12.x * w3.y);
    return max(sum.rgb / sum.a, vec3(0.0));
}

// How much of it is particles.
float particles_in(vec4 color) {
    return min(color.a / max(luma(color.rgb), 1e-4), 1.0);
}

// Not `texelFetch`: vulkano does not see that as a read, and the draw would not wait for it.
#define TEXEL(image, at, size) textureLod(image, (vec2(at) + 0.5) / size, 0.0)

// What a texel counts for a pixel that is so far from it, in pixels.
float share_at(vec2 away) {
    return exp(-2.5 * dot(away, away));
}

void main() {
    vec2 size = frame.render_size;
    vec2 pixels = frame.output_size;
    // Where the pixel is among the texels. With as many of them it takes its own, and the
    // jitter is what makes the edges smooth.
    bool is_larger = pixels != size;
    vec2 place = is_larger ? gl_FragCoord.xy / pixels * size + frame.jitter : gl_FragCoord.xy;
    vec2 uv = place / size;
    ivec2 last = ivec2(size) - 1;
    ivec2 texel = clamp(ivec2(place), ivec2(0), last);

    vec4 here = light(TEXEL(picture, texel, size));
    vec3 now = to_ycocg(weighted(here.rgb));
    vec3 mean = vec3(0.0);
    vec3 squares = vec3(0.0);
    vec3 around[9];
    vec4 smooth_sum = vec4(0.0);  // a: the light of particles in it
    float most_particles = 0.0;
    float shares = 0.0;
    float nearest = 0.0;
    ivec2 nearest_at = texel;
    float farthest = 1.0;
    ivec2 farthest_at = texel;
    for (int y = -1; y <= 1; y++) {
        for (int x = -1; x <= 1; x++) {
            ivec2 at = clamp(texel + ivec2(x, y), ivec2(0), last);
            vec4 other = light(TEXEL(picture, at, size));
            vec3 color = to_ycocg(weighted(other.rgb));
            around[3 * y + x + 4] = color;
            mean += color;
            squares += color * color;
            if (is_larger) {
                float share = share_at((vec2(at) + 0.5 - place) / size * pixels);
                smooth_sum += share * vec4(color, particles_in(other) * color.x);
                most_particles = max(most_particles, particles_in(other));
                shares += share;
            }
            float depth = TEXEL(scene_depth, at, size).r;  // reversed: nearer is larger
            if (depth > nearest) {
                nearest = depth;
                nearest_at = at;
            }
            if (depth < farthest) {
                farthest = depth;
                farthest_at = at;
            }
        }
    }
    mean /= 9.0;
    vec3 spread = sqrt(max(squares / 9.0 - mean * mean, vec3(0.0)));

    // A line stands out in two directions at least, and the corner of a step in one.
    vec3 most = vec3(0.0);
    vec3 out_by = vec3(0.0);
    for (int i = 0; i < 4; i++) {
        vec3 above = above_both(now, around[i], around[8 - i]);
        out_by = max(out_by, min(most, above));
        most = max(most, above);
    }

    // What the nearest surface did, so that an edge moves with it and not with what is behind.
    // The sky has no velocity and no place: only the turn of the camera moves it. Its direction
    // is that of the farthest point: the editor's camera is not quite at zero.
    vec4 sky = frame.last_clip_from_relative * vec4(relative_position(uv, 0.0), 0.0);
    vec2 sky_moved = place - (sky.xy / sky.w * 0.5 + 0.5) * size;
    vec2 moved = nearest > 0.0 ? TEXEL(velocity, nearest_at, size).rg : sky_moved;
    vec2 behind = farthest > 0.0 ? TEXEL(velocity, farthest_at, size).rg : sky_moved;
    // In pixels from here on.
    moved *= pixels / size;
    behind *= pixels / size;
    // At an edge the texel has one of the two depths, and on a slope, such as the ground at the
    // horizon, one between them.
    float middle = TEXEL(scene_depth, texel, size).r;
    bool is_edge = farthest < NEARER * nearest
        && (middle > SAME * nearest || farthest >= SAME * middle);
    // The velocity's own steps are a thousandth of it.
    bool slides = distance(moved, behind) > APART + 0.002 * length(moved);
    bool moves = is_edge && slides;
    float was_ahead = SKY;
    bool stands = false;  // something that does not move by itself, before something that does
    bool is_own = true;  // the nearest surface moves by itself, and not only with the camera
    bool is_known = params.has_last != 0 && (nearest > 0.0 || sky.w > 0.0);
    if (nearest > 0.0) {
        vec3 from_last =
            relative_position(uv, nearest) + (frame.camera_position - frame.last_camera_position);
        vec4 was_at = frame.last_clip_from_relative * vec4(from_last, 1.0);
        was_ahead = was_at.w;
        vec2 by_camera = (place - (was_at.xy / was_at.w * 0.5 + 0.5) * size) / size * pixels;
        is_own = distance(moved, by_camera) > APART + 0.002 * length(moved);
        stands = is_larger && moves && !is_own;
        if (is_larger && is_own && !slides && params.has_last != 0) {
            // Many frames miss something thin, and see only what moves behind it.
            vec2 there = (gl_FragCoord.xy - by_camera) / pixels;
            vec4 surface = textureLod(last_surface, there, 0.0);
            float ahead = distance_of(uv, nearest);
            stands = surface.b < -max(FAINT * mean.x, 2e-4)
                && min(surface.r, ahead) >= SAME * max(surface.r, ahead);
            moved = stands ? by_camera : moved;
        }
    }
    vec2 last_uv = gl_FragCoord.xy / pixels - moved / pixels;
    is_known = is_known && all(greaterThanEqual(last_uv, vec2(0.0)))
        && all(lessThanEqual(last_uv, vec2(1.0)));

    float particles = particles_in(here);
    // How much this frame knows of the pixel: less if no texel is close to it.
    float worth = 1.0;
    if (is_larger) {
        vec4 smoothed = smooth_sum / shares;
        now = smoothed.rgb;
        // Beside the black a little of them would be all that is there.
        particles = smoothed.a / max(max(now.x, mean.x), 1e-4);
        worth = share_at((vec2(texel) + 0.5 - place) / size * pixels);
    }
    // A spark is thin too, but it does not stay. In a smaller scene the corner of something that
    // moves would show for too long: what is thin is kept for longer there.
    bool is_kept = !(is_larger && slides && is_own);
    // And what only moves behind a thin thing is not it, or the thing would never be gone.
    bool is_new = is_kept && (moves || !stands);
    vec2 thin = is_new ? vec2(out_by.x, max(out_by.y, out_by.z)) * (1.0 - particles) : vec2(0.0);
    bool is_marked = moves;
    float frames = worth;
    vec3 result = now;
    if (is_known) {
        ivec2 last_pixel = clamp(ivec2(last_uv * pixels), ivec2(0), ivec2(pixels) - 1);
        vec4 surface = TEXEL(last_surface, last_pixel, pixels);
        // What moved and is not here any more has left its colours in the mean.
        is_marked = moves || stands;
        bool is_gone = surface.g < 0.0 && !is_marked;
        if (surface.r >= NEARER * min(was_ahead, SKY) && !is_gone) {
            vec3 before = to_ycocg(weighted(sharp(last_picture, last_uv, pixels)));
            // Along the line to the colours of now, up to the box around them.
            vec3 off = before - mean;
            float still = max(1.0 - length(moved) / STILL, 0.0);
            float most_spread = mix(MOST_SPREAD.x, MOST_SPREAD.y, still);
            // A smaller frame misses it more often.
            float hold = is_larger ? pow(HOLD, size.x * size.y / (pixels.x * pixels.y)) : HOLD;
            thin = !is_kept || (moves && !is_larger) ? vec2(0.0) : max(thin, hold * abs(surface.ba));
            vec3 box = max(most_spread * spread + thin.xyy, vec3(1e-5));
            float inside = into_box(off, box);
            // A wrong tint means that the brightness is wrong too. But where all is grey a rounding
            // error is a wrong tint, and it must not move the brightness of what stands still.
            box.yz = max(box.yz, vec2(ROUNDING * max(before.x, mean.x)));
            before = mean + off * vec3(mix(inside, into_box(off, box), still), vec2(inside));
            frames = min(abs(surface.g) + worth, mix(MOST_FRAMES.x, MOST_FRAMES.y, still));
            // Particles have no velocity, so where they are or were the mean is of little use.
            // In a smaller scene the pixel has a part of those around it. If they are gone the mean
            // has to go too, but a jitter also moves them out of sight for a frame.
            float shone = textureLod(last_picture, last_uv, 0.0).a;
            float gone = min(GONE * (shone - most_particles), 1.0);
            float shine = max(particles, is_larger ? gone : shone);
            frames = min(frames, worth / max(shine, 1e-4));
            result = mix(before, now, worth / frames);
            particles = is_larger ? mix(shone, particles, worth / frames) : particles;
        }
    }
    thin.x = stands ? -max(thin.x, 1e-4) : thin.x;
    out_picture = light(vec4(unweighted(from_ycocg(result)), particles));
    out_surface = vec4(distance_of(uv, farthest), is_marked ? -frames : frames, thin);
}
