import Neisora 1.0
import QtQuick
import QtQuick.Controls

ProgressBar {
    id:control
    implicitHeight:5
    background:Rectangle {color:Theme.line;radius:height/2}
    contentItem:Item {
        Rectangle {
            height:parent.height
            width:parent.width*control.visualPosition
            radius:height/2;color:Theme.accent
            Behavior on width {enabled:control.visible && !Theme.reducedMotion;NumberAnimation {duration:120}}
        }
    }
}
