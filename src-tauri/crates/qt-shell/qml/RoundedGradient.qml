import QtQuick
ShaderEffect {
    id:panel
    property color fromColor:"transparent"
    property color toColor:"transparent"
    property real angle:115
    property real radius:0
    readonly property real dx:Math.sin(angle*Math.PI/180)
    readonly property real dy:-Math.cos(angle*Math.PI/180)
    readonly property real extent:Math.abs(width*dx)+Math.abs(height*dy)
    readonly property vector2d imageExtent:Qt.vector2d(width,height)
    readonly property vector4d gradientParameters:Qt.vector4d(width/2-dx*extent/2,height/2-dy*extent/2,width/2+dx*extent/2,height/2+dy*extent/2)
    readonly property real paintMode:0
    vertexShader:"qrc:/shaders/gradient.vert.qsb"
    fragmentShader:"qrc:/shaders/gradient.frag.qsb"
}
