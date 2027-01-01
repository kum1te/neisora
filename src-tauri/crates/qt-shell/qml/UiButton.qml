import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Effects
Button {
    id: control
    property bool primary:false
    property bool destructive:false
    property bool iconOnRight:false
    implicitHeight:contentItem.implicitHeight+24
    leftPadding:primary ? 22 : 18
    rightPadding:primary ? 22 : 18
    font.family:Theme.fontFamily
    font.pixelSize:primary ? 12 : 11
    font.weight:primary ? Theme.cssWeight(650) : Font.Normal
    palette.buttonText:destructive ? "white" : primary ? Theme.accentText : Theme.frosted ? Theme.text : Theme.muted
    icon.color: palette.buttonText
    icon.width: 16
    icon.height: 16
    Behavior on opacity {enabled:Theme.motion;NumberAnimation {duration:Theme.feedbackDuration;onDurationChanged:if(duration===0 && running)complete()}}
    hoverEnabled: true
    opacity:enabled ? 1 : .35
    // CSS opacity composites the complete button, including overlapping text.
    layer.enabled:!enabled
    spacing:primary ? 9 : 8
    contentItem:IconLabel {mirrored:control.iconOnRight;icon:control.icon;text:control.text;font:control.font;display:control.display;spacing:control.spacing;alignment:Qt.AlignCenter;color:control.palette.buttonText}
    background: Rectangle {
        layer.enabled:control.primary && Theme.frosted && !control.destructive
        layer.effect:MultiEffect {shadowEnabled:true;shadowColor:Theme.accent;shadowOpacity:.16;shadowBlur:.625;blurMax:32;shadowHorizontalOffset:0;shadowVerticalOffset:4}
        Behavior on color {enabled:Theme.motion;ColorAnimation {duration:Theme.feedbackDuration;onDurationChanged:if(duration===0 && running)complete()}}
        radius: height / 2
        color:control.destructive ? (control.down ? Qt.darker("#b9324b",1.1) : "#b9324b") : control.primary ? (control.down ? Qt.darker(Theme.accent,1.1) : control.hovered ? Theme.mix(Theme.accent,Qt.rgba(1,1,1,1),.85) : Theme.accent) : control.hovered ? Qt.alpha(Theme.text,.035) : Theme.frosted ? Qt.alpha(Theme.surface,.38) : Qt.alpha(Theme.text,.012)
        border.width:control.destructive || control.primary && !Theme.frosted ? 0 : 1
        border.color:Theme.frosted ? (control.primary ? Theme.mix(Theme.accent,Qt.rgba(1,1,1,1),.5) : Theme.glassEdge) : Qt.alpha(Theme.text,.07)
        RoundedGradient {anchors.fill:parent;anchors.margins:1;radius:parent.radius-1;visible:control.primary && Theme.frosted && !control.destructive;angle:135;fromColor:Theme.mix(Theme.accent,Qt.rgba(1,1,1,1),.78);toColor:Theme.accent}
    }
    Rectangle {anchors.fill:parent;anchors.margins:-6;radius:height/2;color:"transparent";border.width:2;border.color:Theme.accent;visible:control.visualFocus}
}
