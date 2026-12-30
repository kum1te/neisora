import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

ColumnLayout {
    id:pane
    property var model:backend.state.updates || ({})
    property var preferences:model.preferences || ({automatic:true,notifications:true,previews:false})
    readonly property bool busy:model.stage==="checking" || model.stage==="downloading" || model.stage==="installing"
    readonly property bool downloading:model.stage==="downloading"
    readonly property var release:model.available || null
    signal showDetails()
    spacing:16
    function preference(name,value){
        const next=Object.assign({},preferences)
        next[name]=value
        backend.command("update-preferences",{automatic:!!next.automatic,notifications:!!next.notifications,previews:!!next.previews})
    }
    component Option:RowLayout {
        id:option
        required property string label
        required property string key
        Layout.fillWidth:true
        T {Layout.fillWidth:true;text:option.label;font.pixelSize:13;wrapMode:Text.WordWrap}
        UiSwitch {
            text:option.label
            enabled:pane.model.stage!=="installing"
            checked:!!pane.preferences[option.key]
            onToggled:{
                pane.preference(option.key,checked)
                checked=Qt.binding(()=>!!pane.preferences[option.key])
            }
        }
    }
    Option {label:Theme.t("Проверять обновления автоматически");key:"automatic"}
    Option {label:Theme.t("Показывать уведомления об обновлениях");key:"notifications"}
    Option {label:Theme.t("Получать предварительные версии");key:"previews"}
    T {
        Layout.fillWidth:true
        text:Theme.t("Проверка выполняется раз в сутки. Скачивание и установка начинаются только по твоей кнопке.")
        font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone
    }
    T {
        Layout.fillWidth:true
        text:pane.model.stage==="checking" ? Theme.t("Проверяем обновления…") :
             pane.model.stage==="current" ? Theme.t("Новых версий нет.") :
             pane.model.stage==="installing" ? Theme.t("Сохраняем очередь и перезапускаем приложение…") :
             pane.release ? Theme.t("Доступна версия")+" "+pane.release.version : ""
        visible:text.length>0;font.pixelSize:13;wrapMode:Text.WordWrap
    }
    UiProgressBar {
        visible:pane.downloading
        Layout.fillWidth:true
        from:0;to:Math.max(1,pane.model.total || 1);value:pane.model.downloaded || 0
        Accessible.name:Theme.t("Загрузка обновления")
    }
    T {
        visible:pane.downloading
        Layout.fillWidth:true
        text:Math.floor((pane.model.downloaded || 0)/1048576)+" / "+Math.ceil((pane.model.total || 0)/1048576)+" "+Theme.t("МБ")
        font.pixelSize:12;color:Theme.muted
    }
    Flow {
        Layout.fillWidth:true;spacing:8
        UiBusyButton {
            objectName:"updateCheck"
            text:Theme.t("Проверить сейчас")
            busy:pane.model.stage==="checking"
            enabled:!pane.busy
            onClicked:backend.command("update-check")
        }
        UiButton {
            objectName:"updateDetails"
            visible:!!pane.release
            text:Theme.t("Подробнее")
            onClicked:pane.showDetails()
        }
        UiButton {
            objectName:"updateCancel"
            visible:pane.downloading
            text:Theme.t("Отменить загрузку")
            onClicked:backend.command("update-cancel")
        }
    }
    T {
        Layout.fillWidth:true
        visible:!!pane.model.outcome
        text:Theme.t(pane.model.outcome)
        font.pixelSize:12;color:Theme.accent;wrapMode:Text.WordWrap;elide:Text.ElideNone
    }
    T {
        Layout.fillWidth:true
        visible:!!pane.model.error
        text:Theme.t(pane.model.error)
        font.pixelSize:12;color:"#ffaaaa";wrapMode:Text.WordWrap;elide:Text.ElideNone
    }
}
