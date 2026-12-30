import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

UiDialog {
    id:dialog
    maximumWidth:580
    initialFocusItem:closeButton
    property var model:backend.state.updates || ({})
    readonly property var release:model.available || null
    readonly property bool busy:model.stage==="downloading" || model.stage==="installing"
    readonly property bool installing:model.stage==="installing"
    readonly property string noteText:(release?.notes || "").replace(/^#{1,6}\s+/gm,"").replace(/\*\*/g,"")
    contentItem:DialogScroll {
        id:scroll
        implicitHeight:Math.min(form.implicitHeight+contentPadding*2,dialog.maximumContentHeight)
        contentHeight:form.implicitHeight+contentPadding*2
        ColumnLayout {
            id:form;width:scroll.availableContentWidth;spacing:18
            RowLayout {
                Layout.fillWidth:true
                T {Layout.fillWidth:true;text:Theme.t("Обновление neisora");font.pixelSize:21;font.weight:Font.DemiBold;wrapMode:Text.WordWrap}
                IconButton {id:closeButton;glyph:"close";text:Theme.t("Закрыть");onClicked:dialog.close()}
            }
            T {
                Layout.fillWidth:true
                text:dialog.release ? (backend.state.version || "")+"  →  "+dialog.release.version : Theme.t("Проверяем обновления…")
                font.pixelSize:14;color:Theme.accent
            }
            T {
                Layout.fillWidth:true
                visible:!!dialog.release
                text:Math.ceil((dialog.release?.size || 0)/1048576)+" "+Theme.t("МБ")+" · "+Theme.t("Профиль и очередь сохранятся.")
                font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap
            }
            T {
                Layout.fillWidth:true
                text:dialog.noteText || Theme.t("Описание доступно на странице выпуска.")
                font.pixelSize:13;wrapMode:Text.Wrap;elide:Text.ElideNone
            }
            T {
                Layout.fillWidth:true
                text:dialog.model.supported ? Theme.t("После загрузки приложение установит обновление и перезапустится.") : Theme.t("Эта сборка обновляется вручную. Скачай подходящий пакет со страницы выпуска.")
                font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone
            }
            UiProgressBar {
                Layout.fillWidth:true;visible:dialog.model.stage==="downloading"
                from:0;to:Math.max(1,dialog.model.total || 1);value:dialog.model.downloaded || 0
                Accessible.name:Theme.t("Загрузка обновления")
            }
            T {
                Layout.fillWidth:true
                visible:dialog.model.stage==="downloading"
                text:Math.floor((dialog.model.downloaded || 0)/1048576)+" / "+Math.ceil((dialog.model.total || 0)/1048576)+" "+Theme.t("МБ")
                font.pixelSize:12;color:Theme.muted
            }
            T {
                Layout.fillWidth:true
                visible:!!dialog.model.error || dialog.installing
                text:dialog.installing ? Theme.t("Сохраняем очередь и перезапускаем приложение…") : Theme.t(dialog.model.error)
                color:dialog.model.error ? "#ffaaaa" : Theme.accent;font.pixelSize:12;wrapMode:Text.WordWrap;elide:Text.ElideNone
            }
            Flow {
                Layout.fillWidth:true;spacing:8
                UiButton {
                    objectName:"updateInstall"
                    visible:!!dialog.release && !!dialog.model.supported
                    text:Theme.t("Обновить и перезапустить")
                    primary:true;enabled:!dialog.busy
                    onClicked:backend.command("update-install",{version:dialog.release.version})
                }
                UiButton {
                    objectName:"updateReleasePage"
                    text:Theme.t("Страница выпуска")
                    enabled:!!dialog.release
                    onClicked:Qt.openUrlExternally(dialog.release.page)
                }
                UiButton {
                    visible:dialog.model.stage==="downloading"
                    text:Theme.t("Отменить загрузку")
                    onClicked:backend.command("update-cancel")
                }
            }
            Rectangle {Layout.fillWidth:true;implicitHeight:1;color:Theme.line}
            Flow {
                Layout.fillWidth:true;spacing:8
                enabled:!!dialog.release && !dialog.busy
                UiButton {text:Theme.t("Напомнить завтра");onClicked:{backend.command("update-dismiss",{operation:"later"});dialog.close()}}
                UiButton {text:Theme.t("Пропустить эту версию");onClicked:{backend.command("update-dismiss",{operation:"skip"});dialog.close()}}
                UiButton {text:Theme.t("Больше не уведомлять");onClicked:{backend.command("update-dismiss",{operation:"mute"});dialog.close()}}
            }
        }
    }
}
