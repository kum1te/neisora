import QtQuick
ShaderEffect {
    property real centerX:width/2
    property real centerY:height/2
    property real circleRadius:Math.min(width,height)/2
    property real strokeWidth:1
    property color strokeColor:"white"
    readonly property real radius:0
    readonly property vector2d imageExtent:Qt.vector2d(width,height)
    readonly property vector4d gradientParameters:Qt.vector4d(centerX,centerY,circleRadius,strokeWidth)
    readonly property real paintMode:2
    readonly property color fromColor:strokeColor
    readonly property color toColor:"transparent"
    vertexShader:"qrc:/shaders/gradient.vert.qsb"
    fragmentShader:"qrc:/shaders/gradient.frag.qsb"
}
