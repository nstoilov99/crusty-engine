#version 460

// Which pixels the outlined objects cover. The target keeps the largest value of each
// channel, so that an object's far side does not undo its near one:
//   r: the first object, g: where nothing is in front of it
//   b: the others,       a: where nothing is in front of them
#define FRAME_SET 0
#define FRAME_BINDING 1
#include "frame_uniforms.glsl"
#include "scene_depth.glsl"

layout(push_constant) uniform OutlineMaskParams {
    uint is_first;
} params;

layout(location = 0) out vec4 covered;

void main() {
    // The object is in the scene's depth too. At 100 m this is about 1 cm.
    vec2 slope = vec2(dFdx(gl_FragCoord.z), dFdy(gl_FragCoord.z));
    float seen = is_in_front(1e-4, slope) ? 1.0 : 0.0;
    covered = params.is_first != 0 ? vec4(1.0, seen, 0.0, 0.0) : vec4(0.0, 0.0, 1.0, seen);
}
