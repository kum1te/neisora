import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Layouts
import QtQuick.Shapes
Button {
    id:control
    property bool expanded:false
    property color textColor:Theme.text
    padding:0;implicitHeight:contentItem.implicitHeight
    contentItem:RowLayout {spacing:4
        Shape {Behavior on rotation {enabled:Theme.motion;NumberAnimation {duration:Theme.enterDuration;onDurationChanged:if(duration===0 && running)complete();easing.type:Easing.OutCubic}}
            Layout.preferredWidth:10;Layout.preferredHeight:10;rotation:control.expanded ? 90 : 0;preferredRendererType:Shape.GeometryRenderer
            ShapePath {strokeWidth:0;fillColor:control.textColor;startX:1;startY:0
                PathLine {x:9;y:5} PathLine {x:1;y:10} PathLine {x:1;y:0}
            }
        }
        T {text:control.text;font.pixelSize:12;color:control.hovered ? Theme.accent : control.textColor}
    }
    background:Rectangle {color:"transparent";border.width:control.visualFocus ? 1 : 0;border.color:Theme.accent;radius:3}
}
