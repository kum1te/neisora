#version 440
layout(location = 0) in vec2 vertex;
layout(location = 1) in float edge;
layout(location = 0) out float strokeEdge;
layout(std140, binding = 0) uniform Parameters {
    mat4 qt_Matrix;
    float qt_Opacity;
    float halfWidth;
    float feather;
    vec4 color;
} params;
void main() {
    gl_Position = params.qt_Matrix * vec4(vertex, 0.0, 1.0);
    strokeEdge = edge;
}
