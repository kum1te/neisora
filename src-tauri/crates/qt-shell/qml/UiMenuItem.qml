import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Layouts
MenuItem {
    id:item
    property bool shown:true
    property color textColor:Theme.text
    visible:shown
    implicitHeight:shown ? 38 : 0;height:implicitHeight
    leftPadding:10;rightPadding:10
    font.family:Theme.fontFamily;font.pixelSize:12
    opacity:enabled ? 1 : .35
    contentItem:RowLayout {spacing:10
        IconLabel {visible:item.icon.source.toString().length>0;Layout.preferredWidth:16;Layout.preferredHeight:16;icon:item.icon}
        T {Layout.fillWidth:true;Layout.minimumWidth:0;text:item.text;color:item.textColor;font:item.font;verticalAlignment:Text.AlignVCenter}
    }
    icon.color:textColor;icon.width:16;icon.height:16
    background:Rectangle {Behavior on color {enabled:Theme.motion;ColorAnimation {duration:Theme.feedbackDuration;onDurationChanged:if(duration===0 && running)complete()}}
radius:7;color:item.highlighted ? Qt.alpha(Theme.text,.03) : "transparent"}
}
