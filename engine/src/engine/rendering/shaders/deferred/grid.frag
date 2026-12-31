#version 460

// Calm Godot-style infinite grid:
//   - logarithmic LOD blending (cells stay roughly constant on screen)
//   - low-contrast lines, muted axis tints
//   - soft, wide horizon fade — no hard ring
//   - camera-height aware outer fade keeps the visible disc consistent

layout(location = 0) in vec3 relative;
layout(location = 0) out vec4 out_color;

#define FRAME_SET 0
#define FRAME_BINDING 0
#include "frame_uniforms.glsl"
#include "scene_depth.glsl"

// In metres: between two lines at the closest, and where the grid starts and ends to fade.
const float SPACING = 1.0;
const float FADE_START = 50.0;
const float FADE_END = 100.0;

// Whether the scene is in front, or on the ground itself: a floor there hides the grid, and
// does not flicker with it. So the grid counts as further away than it is, by as much as its
// depth changes in a pixel.
bool is_hidden() {
    float slope = max(abs(dFdx(gl_FragCoord.z)), abs(dFdy(gl_FragCoord.z)));
    return gl_FragCoord.z * (1.0 - 1e-6) - slope <= scene_depth_here(vec2(0.0));
}

// Anti-aliased grid line coverage for a given world-space spacing. `coord` is from the
// camera: only the camera's place between two lines is added, so that far from the
// origin nothing is rounded.
float grid_lines(vec2 coord, float spacing) {
    vec2 g = (mod(frame.camera_position.xy, spacing) + coord) / spacing;
    vec2 d = fwidth(g);
    vec2 a = abs(fract(g - 0.5) - 0.5) / max(d, vec2(1e-6));
    return 1.0 - min(min(a.x, a.y), 1.0);
}

// Anti-aliased single-line coverage at value = 0 along one axis.
float axis_line(float coord_v, float camera_v, float width_px) {
    float d = fwidth(coord_v);
    return 1.0 - smoothstep(0.0, d * width_px, abs(coord_v + camera_v));
}

void main() {
    bool hidden = is_hidden();
    vec2 coord = relative.xy;

    // Camera-height aware outer fade.
    float cam_height = max(abs(frame.camera_position.z), 1.0);
    float fade_start = FADE_START + cam_height * 0.5;
    float fade_end   = FADE_END + cam_height * 2.0;
    float dist = length(coord);
    float dist_fade = 1.0 - smoothstep(fade_start, fade_end, dist);
    // Soften the falloff curve so the outer edge dissolves rather than
    // forming a hard ring.
    dist_fade = dist_fade * dist_fade;

    // Wide horizon fade — gradual transition, no visible band.
    vec3 view_dir = normalize(relative);
    float horizon_fade = smoothstep(0.0, 0.35, abs(view_dir.z));

    // Logarithmic LOD selection.
    float deriv = max(max(fwidth(coord).x, fwidth(coord).y), 1e-6);
    const float TARGET_PX = 10.0;
    float lod = max(0.0, log(deriv * TARGET_PX / SPACING) / log(10.0));
    float lod_fract = fract(lod);
    float lod_floor = floor(lod);

    float s0 = SPACING * pow(10.0, lod_floor);
    float s1 = s0 * 10.0;

    float l0 = grid_lines(coord, s0);
    float l1 = grid_lines(coord, s1);
    // Godot-style two-tier weighting: minor lines stay quiet, major lines
    // (every 10 minor cells) read clearly so the eye gets a coarse rhythm.
    float minor_alpha = l0 * (1.0 - lod_fract) * 0.18;
    float major_alpha = l1 * 0.50;
    float grid_alpha = max(minor_alpha, major_alpha);

    // Axis lines, ~1.4 px wide regardless of zoom — drawn at full opacity.
    float x_axis = axis_line(coord.y, frame.camera_position.y, 1.4); // line where y == 0
    float y_axis = axis_line(coord.x, frame.camera_position.x, 1.4); // line where x == 0

    vec3 grid_color = vec3(0.55);
    vec3 x_color = vec3(1.0, 0, 0);
    vec3 y_color = vec3(0, 1.0, 0);

    // Grid lines are faded by distance and horizon; axis lines are NOT —
    // they stay fully opaque everywhere on the visible plane.
    float faded_grid_alpha = grid_alpha * dist_fade * horizon_fade;
    float axis_alpha = max(x_axis, y_axis);

    // Blend grid colour first, then overlay the axis colour on top so the
    // axis pixels keep their saturated red/green regardless of grid state.
    vec3 final_color = grid_color;
    if (x_axis > 0.0) {
        final_color = mix(final_color, x_color, x_axis);
    }
    if (y_axis > 0.0) {
        final_color = mix(final_color, y_color, y_axis);
    }

    float final_alpha = max(faded_grid_alpha, axis_alpha);

    if (hidden || final_alpha < 0.001) {
        discard;
    }

    out_color = vec4(final_color, final_alpha);
}
