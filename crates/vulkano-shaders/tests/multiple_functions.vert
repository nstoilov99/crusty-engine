#version 460

layout(set = 1, binding = 0) buffer Buffer {
    vec3 data;
} bo;

layout(set = 2, binding = 0) uniform Uniform {
    float data;
} ubo;

layout(set = 3, binding = 1) uniform sampler textureSampler;
layout(set = 3, binding = 2) uniform texture2D imageTexture;

float withMagicSparkles(float data) {
    return texture(sampler2D(imageTexture, textureSampler), vec2(data, data)).x;
}

vec3 makeSecretSauce() {
    return vec3(withMagicSparkles(ubo.data));
}

void main() {
    bo.data = makeSecretSauce();
}
