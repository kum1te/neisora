import Neisora 1.0
import QtQuick
import QtQuick.Controls
TextField {
    id:control
    implicitHeight:38
    leftPadding:13; rightPadding:13
    color:Theme.text; placeholderTextColor:Theme.muted
    selectByMouse:true; selectionColor:Theme.accent; selectedTextColor:Theme.background
    font.family:Theme.fontFamily; font.pixelSize:12
    background:Rectangle {radius:9;color:Theme.background;border.width:1;border.color:Theme.line}
    Rectangle {anchors.fill:parent;anchors.margins:-6;radius:(control.background && control.background.radius || 9)+6;color:"transparent";border.width:2;border.color:Theme.accent;visible:control.activeFocus}
}
