#version 440

layout(location = 0) in vec2 qt_TexCoord0;
layout(location = 0) out vec4 fragColor;
layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    float radius;
    vec2 imageExtent;
    vec4 fromColor;
    vec4 toColor;
    vec4 gradientParameters;
    float paintMode;
} ubuf;

float roundedDistance(vec2 position, vec2 halfExtent, float radius)
{
    vec2 q = abs(position) - halfExtent + radius;
    return length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

float coverageFor(float distance)
{
    float aa = max(fwidth(distance), 0.001) * 0.5;
    return 1.0 - smoothstep(-aa, aa, distance);
}

void main()
{
    vec2 extent = max(ubuf.imageExtent, vec2(0.001));
    vec2 position = qt_TexCoord0 * extent;
    if (ubuf.paintMode > 2.5) {
        // A rounded dashed border with square caps, matching ShapePath's
        // pen-width-based dash pattern without retaining renderer resources.
        float stroke = max(ubuf.gradientParameters.z, 0.001);
        float radius = clamp(ubuf.radius, 0.0, max(0.0, min(extent.x, extent.y) * 0.5 - stroke * 0.5));
        vec2 halfExtent = max(extent * 0.5 - stroke * 0.5, vec2(0.001));
        vec2 p = position - extent * 0.5;
        vec2 edge = max(halfExtent - radius, vec2(0.0));
        float horizontal = edge.x * 2.0;
        float vertical = edge.y * 2.0;
        float quarterArc = radius * 1.57079632679;
        float along;
        if (abs(p.x) > edge.x && abs(p.y) > edge.y) {
            float angle = atan(abs(p.y) - edge.y, abs(p.x) - edge.x);
            if (p.x >= 0.0 && p.y < 0.0)
                along = horizontal + quarterArc - radius * angle;
            else if (p.x >= 0.0)
                along = horizontal + quarterArc + vertical + radius * angle;
            else if (p.y >= 0.0)
                along = 2.0 * horizontal + 3.0 * quarterArc + vertical - radius * angle;
            else
                along = 2.0 * horizontal + 3.0 * quarterArc + 2.0 * vertical + radius * angle;
        } else if (p.y < 0.0 && abs(p.x) <= edge.x) {
            along = p.x + edge.x;
        } else if (p.x > 0.0 && abs(p.y) <= edge.y) {
            along = horizontal + quarterArc + p.y + edge.y;
        } else if (p.y >= 0.0 && abs(p.x) <= edge.x) {
            along = horizontal + 2.0 * quarterArc + vertical + edge.x - p.x;
        } else {
            along = 2.0 * horizontal + 3.0 * quarterArc + vertical + edge.y - p.y;
        }
        float dash = max(ubuf.gradientParameters.x * stroke, 0.001);
        float period = dash + max(ubuf.gradientParameters.y * stroke, 0.001);
        float phase = along + ubuf.gradientParameters.w * stroke - dash * 0.5;
        float dashDistance = abs(mod(phase + period * 0.5, period) - period * 0.5) - (dash + stroke) * 0.5;
        float dashAa = max(min(fwidth(along), length(fwidth(position))), 0.001) * 0.5;
        float dashCoverage = 1.0 - smoothstep(-dashAa, dashAa, dashDistance);
        float border = abs(roundedDistance(p, halfExtent, radius)) - stroke * 0.5;
        fragColor = ubuf.fromColor * coverageFor(border) * dashCoverage * ubuf.qt_Opacity;
        return;
    }
    if (ubuf.paintMode > 1.5) {
        float distance = abs(length(position - ubuf.gradientParameters.xy) - ubuf.gradientParameters.z)
                         - ubuf.gradientParameters.w * 0.5;
        fragColor = ubuf.fromColor * coverageFor(distance) * ubuf.qt_Opacity;
        return;
    }
    float t;
    if (ubuf.paintMode > 0.5) {
        t = length((position - ubuf.gradientParameters.xy)
                   / max(ubuf.gradientParameters.zw, vec2(0.001)));
    } else {
        vec2 direction = ubuf.gradientParameters.zw - ubuf.gradientParameters.xy;
        t = dot(position - ubuf.gradientParameters.xy, direction)
            / max(dot(direction, direction), 0.001);
    }
    float radius = clamp(ubuf.radius, 0.0, min(extent.x, extent.y) * 0.5);
    // Rectangular fills already end at the quad. Only rounded corners need an SDF.
    float coverage = radius == 0.0 ? 1.0 : coverageFor(roundedDistance(position - extent * 0.5, extent * 0.5, radius));
    // ShaderEffect supplies premultiplied colors; interpolate in that space.
    fragColor = mix(ubuf.fromColor, ubuf.toColor, clamp(t, 0.0, 1.0))
                * coverage * ubuf.qt_Opacity;
}
