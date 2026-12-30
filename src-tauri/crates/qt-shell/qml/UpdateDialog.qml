import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

UiDialog {
    id:dialog
    maximumWidth:560
    initialFocusItem:closeButton
    property var model:backend.state.updates || ({})
    readonly property var release:model.available || null
    readonly property bool busy:model.stage==="downloading" || model.stage==="installing"
    readonly property bool installing:model.stage==="installing"
    readonly property bool compact:width<480
    readonly property string noteText:(release?.notes || "").replace(/^#{1,6}\s+/gm,"").replace(/\*\*/g,"").replace(/\[([^\]]+)\]\([^)]+\)/g,"$1").replace(/^\s*[-*]\s+/gm,"• ")
    onBusyChanged:if(busy)optionsMenu.close()
    onClosed:optionsMenu.close()
    contentItem:Item {
        implicitHeight:Math.min(dialog.maximumContentHeight,
            header.implicitHeight+notes.desiredHeight+footer.implicitHeight+layout.anchors.topMargin*2+layout.spacing*2)
        ColumnLayout {
            id:layout
            anchors.fill:parent;anchors.margins:dialog.compact ? 22 : 28
            spacing:22
            ColumnLayout {
                id:header
                Layout.fillWidth:true;spacing:9
                RowLayout {
                    Layout.fillWidth:true;spacing:12
                    T {
                        Layout.fillWidth:true
                        text:dialog.release ? "neisora "+dialog.release.version : Theme.t("Обновление neisora")
                        font.pixelSize:dialog.compact ? 22 : 24;font.weight:Font.DemiBold
                        wrapMode:Text.Wrap;elide:Text.ElideNone
                    }
                    IconButton {id:closeButton;Layout.alignment:Qt.AlignTop;glyph:"close";text:Theme.t("Закрыть");onClicked:dialog.close()}
                }
                T {
                    Layout.fillWidth:true
                    text:Theme.t("Сейчас")+" "+(backend.state.version || "")+"  ·  "+Math.ceil((dialog.release?.size || 0)/1048576)+" "+Theme.t("МБ")
                    font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone
                }
            }
            ScrollView {
                id:notes
                readonly property real desiredHeight:Math.min(280,copy.implicitHeight)
                Layout.fillWidth:true;Layout.fillHeight:true
                Layout.preferredHeight:desiredHeight
                Layout.minimumHeight:40
                clip:true
                contentWidth:availableWidth
                ScrollBar.horizontal.policy:ScrollBar.AlwaysOff
                ScrollBar.vertical:UiScrollBar {}
                ColumnLayout {
                    id:copy
                    width:notes.availableWidth;spacing:12
                    RowLayout {
                        Layout.fillWidth:true
                        T {Layout.fillWidth:true;text:Theme.t("Что нового");font.pixelSize:14;font.weight:Font.Medium}
                        IconButton {
                            objectName:"updateReleasePage"
                            visible:!!dialog.model.supported
                            glyph:"arrow-up-right";text:Theme.t("Страница выпуска")
                            enabled:!!dialog.release
                            onClicked:Qt.openUrlExternally(dialog.release.page)
                        }
                    }
                    T {
                        Layout.fillWidth:true
                        text:dialog.noteText || Theme.t("Описание доступно на странице выпуска.")
                        font.pixelSize:13;cssLineHeight:1.55
                        wrapMode:Text.Wrap;elide:Text.ElideNone
                    }
                    T {
                        Layout.fillWidth:true
                        visible:!dialog.model.supported
                        text:Theme.t("Эта сборка обновляется вручную. Скачай подходящий пакет со страницы выпуска.")
                        font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone
                    }
                }
            }
            ColumnLayout {
                id:footer
                Layout.fillWidth:true;spacing:14
                ColumnLayout {
                    visible:dialog.model.stage==="downloading"
                    Layout.fillWidth:true;spacing:9
                    RowLayout {
                        Layout.fillWidth:true
                        T {Layout.fillWidth:true;text:Theme.t("Загрузка обновления");font.pixelSize:12;color:Theme.muted}
                        T {text:Math.floor((dialog.model.downloaded || 0)/1048576)+" / "+Math.ceil((dialog.model.total || 0)/1048576)+" "+Theme.t("МБ");font.pixelSize:12;color:Theme.muted}
                    }
                    UiProgressBar {
                        Layout.fillWidth:true
                        from:0;to:Math.max(1,dialog.model.total || 1);value:dialog.model.downloaded || 0
                        Accessible.name:Theme.t("Загрузка обновления")
                    }
                }
                Control {
                    Layout.fillWidth:true
                    visible:!!dialog.model.error || dialog.installing
                    padding:12
                    implicitHeight:contentItem.implicitHeight+topPadding+bottomPadding
                    background:Rectangle {radius:9;color:dialog.model.error ? Qt.alpha("#ffaaaa",.06) : Qt.alpha(Theme.accent,.06)}
                    contentItem:T {
                        text:dialog.installing ? Theme.t("Сохраняем очередь и перезапускаем приложение…") : Theme.t(dialog.model.error)
                        color:dialog.model.error ? "#ffb4b4" : Theme.accent
                        font.pixelSize:12;wrapMode:Text.Wrap;elide:Text.ElideNone;cssLineHeight:1.4
                    }
                }
                Rectangle {Layout.fillWidth:true;implicitHeight:1;color:Theme.line}
                GridLayout {
                    Layout.fillWidth:true
                    columns:dialog.compact ? 1 : 2
                    columnSpacing:12;rowSpacing:10
                    RowLayout {
                        Layout.row:dialog.compact ? 1 : 0
                        Layout.column:0
                        Layout.fillWidth:true;spacing:8
                        Button {
                            id:later
                            visible:!dialog.busy
                            implicitHeight:36;padding:0;hoverEnabled:true
                            text:Theme.t("Напомнить завтра")
                            contentItem:T {text:later.text;font.pixelSize:12;color:later.hovered ? Theme.text : Theme.muted;verticalAlignment:Text.AlignVCenter}
                            background:Rectangle {radius:6;color:"transparent";border.width:later.visualFocus ? 2 : 0;border.color:Theme.accent}
                            onClicked:{backend.command("update-dismiss",{operation:"later"});dialog.close()}
                        }
                        Button {
                            id:cancelDownload
                            visible:dialog.model.stage==="downloading"
                            implicitHeight:36;padding:0;hoverEnabled:true
                            text:Theme.t("Отменить загрузку")
                            contentItem:T {text:cancelDownload.text;font.pixelSize:12;color:cancelDownload.hovered ? Theme.text : Theme.muted;verticalAlignment:Text.AlignVCenter}
                            background:Rectangle {radius:6;color:"transparent";border.width:cancelDownload.visualFocus ? 2 : 0;border.color:Theme.accent}
                            onClicked:backend.command("update-cancel")
                        }
                        Item {Layout.fillWidth:true}
                        IconButton {
                            id:more;objectName:"updateOptions"
                            visible:!dialog.busy
                            glyph:"more";text:Theme.t("Другие действия")
                            enabled:!!dialog.release
                            onClicked:optionsMenu.openBelow(more,6)
                        }
                    }
                    UiBusyButton {
                        objectName:"updateInstall"
                        Layout.row:0;Layout.column:dialog.compact ? 0 : 1
                        Layout.fillWidth:dialog.compact
                        implicitHeight:42
                        visible:!!dialog.release && !!dialog.model.supported
                        text:dialog.installing ? Theme.t("Устанавливаем…") : dialog.model.stage==="downloading" ? Theme.t("Загружаем…") : Theme.t("Обновить и перезапустить")
                        busy:dialog.busy
                        primary:true;enabled:!dialog.busy
                        opacity:enabled || busy ? 1 : .35
                        onClicked:backend.command("update-install",{version:dialog.release.version})
                    }
                    UiButton {
                        objectName:"updateManual"
                        Layout.row:0;Layout.column:dialog.compact ? 0 : 1
                        Layout.fillWidth:dialog.compact
                        implicitHeight:42
                        visible:!!dialog.release && !dialog.model.supported
                        text:Theme.t("Страница выпуска");primary:true
                        onClicked:Qt.openUrlExternally(dialog.release.page)
                    }
                }
                T {
                    Layout.fillWidth:true
                    text:Theme.t("Настройки и очередь сохранятся.")
                    font.pixelSize:11;color:Theme.muted;wrapMode:Text.WordWrap
                }
            }
        }
    }
    UiMenu {
        id:optionsMenu
        parent:dialog.contentItem
        UiMenuItem {
            text:Theme.t("Пропустить эту версию")
            onTriggered:{backend.command("update-dismiss",{operation:"skip"});dialog.close()}
        }
        UiMenuItem {
            text:Theme.t("Больше не уведомлять")
            onTriggered:{backend.command("update-dismiss",{operation:"mute"});dialog.close()}
        }
    }
}
