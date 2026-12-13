#version 440

layout(location = 0) in vec2 qt_TexCoord0;
layout(location = 0) out vec4 fragColor;
layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    vec2 imageExtent;
    float radius;
    float saturation;
    vec2 imagePosition;
    float imageZoom;
} ubuf;
layout(binding = 1) uniform sampler2D source;

void main()
{
    vec2 extent = max(ubuf.imageExtent, vec2(1.0));
    vec2 pixels = vec2(max(textureSize(source, 0), ivec2(1)));
    float imageAspect = pixels.x / pixels.y;
    float frameAspect = extent.x / extent.y;
    vec2 uv = (qt_TexCoord0 - 0.5) / max(ubuf.imageZoom, 1.0) + 0.5;
    if (imageAspect > frameAspect)
        uv.x = uv.x * frameAspect / imageAspect + (1.0 - frameAspect / imageAspect) * ubuf.imagePosition.x;
    else
        uv.y = uv.y * imageAspect / frameAspect + (1.0 - imageAspect / frameAspect) * ubuf.imagePosition.y;

    float radius = clamp(ubuf.radius, 0.0, min(extent.x, extent.y) * 0.5);
    vec2 q = abs((qt_TexCoord0 - 0.5) * extent) - extent * 0.5 + radius;
    float distance = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - radius;
    float aa = max(fwidth(distance), 0.001) * 0.5;
    float coverage = 1.0 - smoothstep(-aa, aa, distance);
    vec4 color = texture(source, uv);
    float gray = dot(color.rgb, vec3(0.2126, 0.7152, 0.0722));
    color.rgb = mix(vec3(gray), color.rgb, 1.0 + ubuf.saturation);
    fragColor = color * coverage * ubuf.qt_Opacity;
}
