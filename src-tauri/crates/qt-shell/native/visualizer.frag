#version 440
layout(location = 0) in float strokeEdge;
layout(location = 0) out vec4 fragment;
layout(std140, binding = 0) uniform Parameters {
    mat4 qt_Matrix;
    float qt_Opacity;
    float halfWidth;
    float feather;
    vec4 color;
} params;
void main() {
    float coverage = 1.0 - smoothstep(params.halfWidth - params.feather,
                                    params.halfWidth + params.feather, abs(strokeEdge));
    float alpha = params.color.a * coverage * params.qt_Opacity;
    fragment = vec4(params.color.rgb * alpha, alpha);
}
