import QtQuick
ShaderEffect {
    property real radius:10
    property real strokeWidth:1
    property color strokeColor:"white"
    property real dashLength:3
    property real dashGap:3
    property real dashOffset:0
    readonly property vector2d imageExtent:Qt.vector2d(width,height)
    readonly property vector4d gradientParameters:Qt.vector4d(dashLength,dashGap,strokeWidth,dashOffset)
    readonly property real paintMode:3
    readonly property color fromColor:strokeColor
    readonly property color toColor:"transparent"
    vertexShader:"qrc:/shaders/gradient.vert.qsb"
    fragmentShader:"qrc:/shaders/gradient.frag.qsb"
}
