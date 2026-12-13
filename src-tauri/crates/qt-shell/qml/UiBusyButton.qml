import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl

UiButton {
    id:control
    property bool busy:false
    readonly property color foreground:destructive ? "white" : primary ? Theme.accentText : Theme.frosted ? Theme.text : Theme.muted
    implicitHeight:busy ? 40 : 38
    contentItem:Item {
        implicitWidth:row.implicitWidth;implicitHeight:row.implicitHeight
        Row {
            id:row
            anchors.centerIn:parent
            spacing:control.spacing
            UiBusyIndicator {anchors.verticalCenter:parent.verticalCenter;width:16;height:16;visible:control.busy;running:visible;palette.dark:control.foreground}
            IconLabel {anchors.verticalCenter:parent.verticalCenter;visible:!control.busy && control.icon.source.toString().length>0;icon:control.icon;display:AbstractButton.IconOnly}
            Label {anchors.verticalCenter:parent.verticalCenter;text:control.text;font:control.font;color:control.foreground}
        }
    }
}
