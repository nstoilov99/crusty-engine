#version 460

layout(set = 0, binding = 0) uniform sampler2D source;

layout(push_constant) uniform Share {
    float share;
};

layout(location = 0) out vec4 out_color;

void main() {
    out_color = share * texelFetch(source, ivec2(gl_FragCoord.xy), 0);
}
