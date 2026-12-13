import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Layouts
ColumnLayout {
    id:selector
    property string value:"PRIVATE"
    readonly property var options:[{value:"PRIVATE",label:Theme.t("Личный"),hint:Theme.t("Виден только тебе"),icon:"lock"},{value:"UNLISTED",label:Theme.t("По ссылке"),hint:Theme.t("Доступен тем, у кого есть ссылка"),icon:"link"},{value:"PUBLIC",label:Theme.t("Открытый"),hint:Theme.t("Доступен всем пользователям YouTube"),icon:"globe"}]
    spacing:0
    opacity:enabled ? 1 : .6
    layer.enabled:!enabled
    T {text:Theme.t("Доступ");font.pixelSize:13;color:Theme.muted;Layout.leftMargin:2;Layout.bottomMargin:10;Layout.preferredHeight:15}
    ButtonGroup {id:group}
    RowLayout {
        Layout.fillWidth:true;spacing:8
        Repeater {
            id:optionsRow
            model:selector.options
            RadioButton {
                id:option
                required property var modelData
                required property int index
                Layout.fillWidth:true;Layout.preferredWidth:1;implicitHeight:72;padding:13
                ButtonGroup.group:group
                activeFocusOnTab:checked
                Keys.onPressed:event=>{
                    const step=event.key===Qt.Key_Right || event.key===Qt.Key_Down ? 1 : event.key===Qt.Key_Left || event.key===Qt.Key_Up ? -1 : 0
                    if(!step){event.accepted=false;return}
                    const next=optionsRow.itemAt((index+step+selector.options.length)%selector.options.length)
                    selector.value=next.modelData.value
                    next.forceActiveFocus(Qt.TabFocusReason)
                    event.accepted=true
                }
                checked:selector.value===modelData.value
                onToggled:if(checked)selector.value=modelData.value
                text:modelData.label
                indicator:null
                contentItem:Item {
                    Column {anchors.centerIn:parent;width:parent.width;spacing:8
                        IconLabel {anchors.horizontalCenter:parent.horizontalCenter;width:18;height:18;icon.source:"qrc:/icons/"+option.modelData.icon+".svg";icon.width:18;icon.height:18;icon.color:option.checked ? Theme.accent : Theme.muted}
                        T {width:parent.width;height:14;text:option.text;horizontalAlignment:Text.AlignHCenter;font.pixelSize:12;color:option.checked ? Theme.accent : Theme.muted}
                    }
                }
                background:Rectangle {radius:12;color:option.checked ? Theme.mix(Theme.accent,Theme.background,.09) : Theme.background;border.width:1;border.color:option.checked ? Theme.accent : Theme.line
                    Rectangle {anchors.fill:parent;anchors.margins:-5;radius:17;color:"transparent";border.width:2;border.color:Theme.accent;visible:option.visualFocus}
                }
            }
        }
    }
    T {Layout.fillWidth:true;Layout.topMargin:9;Layout.preferredHeight:font.pixelSize*cssLineHeight*lineCount;text:(selector.options.find(option=>option.value===selector.value) || selector.options[0]).hint;font.pixelSize:11;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.5}
}
