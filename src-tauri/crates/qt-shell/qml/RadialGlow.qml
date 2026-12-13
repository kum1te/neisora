import QtQuick
ShaderEffect {
    id:glow
    property real cx:.5
    property real cy:.5
    property real strength:.1
    property real stop:.65
    property color tint:"white"
    property real radius:0
    readonly property real rx:Math.max(cx,1-cx)*width*Math.SQRT2*stop
    readonly property real ry:Math.max(cy,1-cy)*height*Math.SQRT2*stop
    readonly property vector2d imageExtent:Qt.vector2d(width,height)
    readonly property vector4d gradientParameters:Qt.vector4d(width*cx,height*cy,rx,ry)
    readonly property real paintMode:1
    readonly property color fromColor:Qt.alpha(tint,strength)
    readonly property color toColor:"transparent"
    vertexShader:"qrc:/shaders/gradient.vert.qsb"
    fragmentShader:"qrc:/shaders/gradient.frag.qsb"
}
