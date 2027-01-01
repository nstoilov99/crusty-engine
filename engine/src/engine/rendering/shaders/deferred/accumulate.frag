#version 460

layout(set = 0, binding = 0) uniform sampler2D source;

layout(push_constant) uniform Share {
    float share;
};

layout(location = 0) out vec4 out_color;

void main() {
    // Not a `texelFetch`: vulkano does not see that as a read, and the draw would not wait.
    out_color = share * textureLod(source, gl_FragCoord.xy / vec2(textureSize(source, 0)), 0.0);
}
