#version 460

// Which pixels the outlined objects cover. The target keeps the largest value of each
// channel, so that an object's far side does not undo its near one:
//   r: the first object, g: where nothing is in front of it
//   b: the others,       a: where nothing is in front of them
layout(set = 1, binding = 0) uniform sampler2D scene_depth;

layout(push_constant) uniform OutlineMaskParams {
    uint is_first;
} params;

layout(location = 0) out vec4 covered;

// The object is in the scene's depth too, from another shader: a hair further away than
// itself is still in front. A share of this depth is the same share of the distance, which
// makes it 1 cm at 100 m.
const float SAME = 0.9999;

void main() {
    // Reversed: nearer is larger.
    float scene = texelFetch(scene_depth, ivec2(gl_FragCoord.xy), 0).r;
    float seen = gl_FragCoord.z >= scene * SAME ? 1.0 : 0.0;
    covered = params.is_first != 0 ? vec4(1.0, seen, 0.0, 0.0) : vec4(0.0, 0.0, 1.0, seen);
}
