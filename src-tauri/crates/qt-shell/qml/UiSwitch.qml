import Neisora 1.0
import QtQuick
import QtQuick.Controls
Switch {
    id:control
    implicitWidth:44;implicitHeight:26;padding:0
    Accessible.name:text
    contentItem:Item {}
    indicator:Rectangle {
        width:44;height:26;radius:13;y:(control.height-height)/2
        color:control.checked ? Theme.accent : Qt.alpha(Theme.text,.12)
        Behavior on color {enabled:Theme.motion;ColorAnimation {duration:Theme.feedbackDuration;onDurationChanged:if(duration===0 && running)complete()}}
        opacity:control.enabled ? 1 : .5
        Rectangle {Behavior on x {enabled:Theme.motion;NumberAnimation {duration:Theme.enterDuration;onDurationChanged:if(duration===0 && running)complete();easing.type:Easing.OutCubic}}
Behavior on color {enabled:Theme.motion;ColorAnimation {duration:Theme.feedbackDuration;onDurationChanged:if(duration===0 && running)complete()}}
x:control.checked ? 21 : 3;y:3;width:20;height:20;radius:10;color:control.checked ? Theme.background : Theme.muted}
        Rectangle {anchors.fill:parent;anchors.margins:-6;radius:19;color:"transparent";border.width:2;border.color:Theme.accent;visible:control.visualFocus}
    }
}
