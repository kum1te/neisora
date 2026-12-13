import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
UiDialog {
    closePolicy:vm.shareBusy ? Popup.NoAutoClose : Popup.CloseOnEscape
    id:dialog
    initialFocusItem:closeButton
    required property var app
    property var vm:backend.state
    readonly property bool youtube:(vm.shareUrl || "").startsWith("https://www.")
    onOpened:scroll.contentY=0
    contentItem:DialogScroll {
        id:scroll
        objectName:"shareScroll"
        implicitHeight:Math.min(form.implicitHeight+contentPadding*2,dialog.maximumContentHeight)
        contentHeight:form.implicitHeight+contentPadding*2
        ColumnLayout {
        id:form;width:scroll.availableContentWidth;spacing:0
        RowLayout {
            Layout.fillWidth:true;spacing:12
            T {text:Theme.t("Поделиться");font.pixelSize:23;font.weight:Font.Bold;Layout.fillWidth:true}
            IconButton {id:closeButton;glyph:"close";text:Theme.t("Закрыть окно ссылки");enabled:!dialog.vm.shareBusy;onClicked:dialog.close()}
        }
        T {Layout.fillWidth:true;Layout.topMargin:16;text:dialog.vm.shareTitle || "";font.pixelSize:15;wrapMode:Text.Wrap;elide:Text.ElideNone;cssLineHeight:1.6}
        RowLayout {
            Layout.fillWidth:true;Layout.topMargin:18;spacing:6
            Repeater {
                model:["YouTube Music","YouTube"]
                UiButton {
                    required property int index
                    required property string modelData
                    Layout.fillWidth:true;Layout.preferredWidth:1
                    text:modelData;primary:dialog.youtube===(index===1)
                    leftPadding:6;rightPadding:6
                    enabled:!dialog.vm.shareBusy && (!index || !(dialog.vm.shareUrl || "").includes("/browse/"))
                    onClicked:backend.command("share-service",{youtube:index===1})
                }
            }
        }
        T {Layout.fillWidth:true;Layout.topMargin:10;visible:(dialog.vm.shareUrl || "").includes("playlist?");text:Theme.t("Доступ к личному плейлисту определяется его настройками в YouTube.");font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.7}
        UiTextField {Layout.fillWidth:true;Layout.topMargin:18;implicitHeight:43;text:dialog.vm.shareUrl || "";readOnly:true;onPressed:selectAll();Accessible.name:dialog.youtube ? Theme.t("Ссылка YouTube") : Theme.t("Ссылка YouTube Music")}
        T {Layout.fillWidth:true;Layout.topMargin:14;visible:!!Theme.t(dialog.vm.shareError);text:Theme.t(dialog.vm.shareError) || "";font.pixelSize:12;color:"#ffaaaa";wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.6}
        Flow {Layout.fillWidth:true;Layout.topMargin:22;spacing:10
            UiButton {text:dialog.vm.shareCopied ? Theme.t("Скопировано") : Theme.t("Скопировать");enabled:!dialog.vm.shareBusy && !!dialog.vm.shareUrl;primary:true;icon.source:"qrc:/icons/copy.svg";onClicked:backend.command("copy-share")}
            UiButton {objectName:"openShare";text:Theme.t("Открыть в браузере");enabled:!dialog.vm.shareBusy && !!dialog.vm.shareUrl;icon.source:"qrc:/icons/external-link.svg";onClicked:backend.command("open-share")}
        }
        }
    }
}
