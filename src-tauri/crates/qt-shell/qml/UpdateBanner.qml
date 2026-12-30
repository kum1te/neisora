import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Layouts

Button {
    id:control
    property var model:backend.state.updates || ({})
    property bool compact:false
    readonly property bool downloading:model.stage==="downloading"
    implicitHeight:compact ? 44 : 64
    padding:compact ? 8 : 12
    hoverEnabled:true
    visible:!!model.show
    Accessible.name:Theme.t("Доступно обновление")+" "+(model.available?.version || "")
    ToolTip.visible:hovered
    ToolTip.text:Accessible.name
    contentItem:RowLayout {
        spacing:10
        Rectangle {
            Layout.preferredWidth:28;Layout.preferredHeight:28
            Layout.alignment:control.compact ? Qt.AlignCenter : Qt.AlignVCenter
            radius:8;color:Qt.alpha(Theme.accent,.1)
            IconLabel {
                anchors.centerIn:parent;width:16;height:16
                icon.source:control.downloading ? "qrc:/icons/arrow-down.svg" : "qrc:/icons/arrow-up.svg"
                icon.width:16;icon.height:16;icon.color:Theme.accent
            }
        }
        ColumnLayout {
            visible:!control.compact
            Layout.fillWidth:true;Layout.minimumWidth:0
            Layout.alignment:Qt.AlignVCenter
            spacing:4
            T {Layout.fillWidth:true;text:control.downloading ? Theme.t("Загрузка обновления") : Theme.t("Новая версия");font.pixelSize:12;font.weight:Font.Medium}
            T {Layout.fillWidth:true;text:control.model.available?.version || "";font.pixelSize:12;color:Theme.muted}
        }
        IconLabel {
            visible:!control.compact
            Layout.preferredWidth:12;Layout.preferredHeight:12
            Layout.alignment:Qt.AlignVCenter
            icon.source:"qrc:/icons/chevron-right.svg";icon.width:12;icon.height:12;icon.color:Theme.muted
        }
    }
    background:Rectangle {
        radius:12
        color:Qt.alpha(Theme.accent,control.down ? .12 : control.hovered ? .09 : .055)
        border.width:control.visualFocus ? 2 : 1
        border.color:control.visualFocus ? Theme.accent : Qt.alpha(Theme.accent,.09)
        Behavior on color {enabled:!Theme.reducedMotion;ColorAnimation {duration:120}}
    }
}
