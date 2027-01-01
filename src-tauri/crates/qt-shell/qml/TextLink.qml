import QtQuick
import QtQuick.Controls

AbstractButton {
    id:control
    property color textColor:Theme.text
    property real cssLineHeight:1.2
    property int maximumLineCount:1
    property int wrapMode:Text.NoWrap
    hoverEnabled:true
    padding:0
    implicitWidth:label.implicitWidth
    implicitHeight:label.implicitHeight
    font.family:Theme.fontFamily
    font.pixelSize:12
    Accessible.role:Accessible.Link
    Accessible.name:text
    contentItem:T {
        id:label
        text:control.text
        cssLineHeight:control.cssLineHeight
        font:Qt.font({family:control.font.family,pixelSize:control.font.pixelSize,weight:control.font.weight,letterSpacing:control.font.letterSpacing,italic:control.font.italic,underline:control.hovered || control.visualFocus})
        color:control.enabled && (control.hovered || control.visualFocus) ? Theme.accent : control.textColor
        wrapMode:control.wrapMode
        maximumLineCount:control.maximumLineCount
        Behavior on color {enabled:Theme.motion;ColorAnimation {duration:Theme.feedbackDuration;onDurationChanged:if(duration===0 && running)complete()}}
    }
    background:Item {}
    HoverHandler {cursorShape:Qt.PointingHandCursor;enabled:control.enabled}
}
