import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
Button {
    id: control
    property string glyph: "play-filled"
    property bool prominent: false
    property bool busy: false
    property bool selected: false
    property bool selectedBackground:true
    property bool brightenOnHover:false
    property bool hoverBackground:true
    property real focusOutlineWidth:2
    property real focusOutlineOffset:4
    property int iconSize:18
    property real buttonRadius:width/2
    implicitWidth: prominent ? 38 : 32
    implicitHeight: implicitWidth
    icon.source: busy ? "" : "qrc:/icons/" + glyph + ".svg"
    icon.width: iconSize
    icon.height: iconSize
    icon.color:prominent ? Theme.accentText : selected ? Theme.accent : hovered ? Theme.text : Theme.muted
    display: AbstractButton.IconOnly
    padding: 0
    opacity:enabled || busy ? 1 : .35
    Behavior on opacity {enabled:Theme.motion;NumberAnimation {duration:Theme.feedbackDuration;onDurationChanged:if(duration===0 && running)complete()}}
    hoverEnabled: true
    contentItem:IconLabel {icon:control.icon;display:control.display;alignment:Qt.AlignCenter}
    background: Rectangle {
        Behavior on color {enabled:Theme.motion;ColorAnimation {duration:Theme.feedbackDuration;onDurationChanged:if(duration===0 && running)complete()}}
        radius:control.buttonRadius
        color: control.prominent ? (control.down ? Qt.darker(Theme.accent,1.1) : control.hovered && control.brightenOnHover ? Theme.mix(Theme.accent,Qt.rgba(1,1,1,1),.85) : Theme.accent) : control.selected && control.selectedBackground ? Qt.alpha(Theme.accent,.05) : control.hovered && control.hoverBackground ? Qt.alpha(Theme.text,.04) : "transparent"
        border.width:0
        border.color: Theme.accent
    }
    Loader {
        anchors.centerIn:parent
        active:control.busy && control.visible
        sourceComponent:UiBusyIndicator {width:control.iconSize+4;height:width;running:true;palette.dark:control.prominent ? Theme.accentText : Theme.accent}
    }
    Loader {
        active:control.hovered && control.text.length>0
        sourceComponent:UiToolTip {parent:control;visible:true;text:control.text}
    }
    Accessible.name: text
    Rectangle {anchors.fill:parent;anchors.margins:-(control.focusOutlineWidth+control.focusOutlineOffset);radius:control.buttonRadius+control.focusOutlineWidth+control.focusOutlineOffset;color:"transparent";border.width:control.focusOutlineWidth;border.color:Theme.accent;visible:control.visualFocus}
}
