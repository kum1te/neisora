import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Layouts
import QtQuick.Templates as Templates
UiDialog {
    id:dialog
    initialFocusItem:closeButton
    required property var app
    property var vm:backend.state
    property var timerState:vm.sleep || ({mode:"off"})
    property bool submitted:false
    property real now:Date.now()
    property int remaining:timerState.deadlineMs ? Math.max(0,Math.ceil((timerState.deadlineMs-now)/1000)) : 0
    maximumWidth:450
    closePolicy:vm.sleepBusy ? Popup.NoAutoClose : Popup.CloseOnEscape
    Timer {interval:1000;running:dialog.visible && dialog.timerState.mode==="minutes";repeat:true;onTriggered:dialog.now=Date.now()}
    onOpened:{submitted=false;minutes.value=30;minutesInput.text=Qt.binding(function(){return minutes.displayText});now=Date.now();scroll.contentY=0}
    function setTimer(mode,duration){if(vm.sleepBusy)return;submitted=true;backend.command("sleep",{mode:mode,minutes:duration || 0})}
    contentItem:DialogScroll {
        id:scroll
        objectName:"sleepScroll"
        implicitHeight:Math.min(form.implicitHeight+contentPadding*2,dialog.maximumContentHeight)
        contentHeight:form.implicitHeight+contentPadding*2
        ColumnLayout {
        id:form;width:scroll.availableContentWidth;spacing:0
        RowLayout {
            Layout.fillWidth:true;Layout.bottomMargin:18;spacing:12
            ColumnLayout {Layout.fillWidth:true;Layout.preferredWidth:1;spacing:10
                T {Layout.fillWidth:true;text:Theme.t("ОТДЫХАЙ ПОД МУЗЫКУ");font.pixelSize:9;font.weight:Theme.cssWeight(600);font.letterSpacing:2.1;color:Theme.eyebrowColor}
                RowLayout {Layout.fillWidth:true;spacing:10
                    IconLabel {width:22;height:22;icon.source:"qrc:/icons/moon.svg";icon.width:22;icon.height:22;icon.color:Theme.text}
                    T {Layout.fillWidth:true;text:Theme.t("Таймер сна");font.pixelSize:23;font.weight:Font.Bold}
                }
            }
            IconButton {id:closeButton;Layout.alignment:Qt.AlignTop;glyph:"close";text:Theme.t("Закрыть таймер сна");enabled:!dialog.vm.sleepBusy;onClicked:dialog.close()}
        }
        T {Layout.fillWidth:true;Layout.topMargin:10;Layout.bottomMargin:18;Layout.preferredHeight:font.pixelSize*1.7*lineCount;text:Theme.t("Музыка встанет на паузу. Громкость останется прежней.");font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.7}
        T {Layout.fillWidth:true;Layout.bottomMargin:12;Layout.preferredHeight:font.pixelSize*1.5*lineCount;text:dialog.timerState.mode==="track" ? Theme.t("Остановимся после ближайшего завершившегося трека") : Theme.t("Осталось ")+dialog.app.time(dialog.remaining);visible:dialog.timerState.mode!=="off";font.pixelSize:14;color:Theme.accent;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.5}
        T {Layout.fillWidth:true;text:dialog.submitted ? Theme.t(dialog.vm.sleepError) || "" : "";visible:text.length>0;font.pixelSize:12;color:"#ffaaaa";wrapMode:Text.WordWrap;elide:Text.ElideNone}
        GridLayout {Layout.fillWidth:true;columns:3;uniformCellWidths:true;columnSpacing:8;rowSpacing:8
            Repeater {model:[15,30,45,60,90,120];UiButton {required property int modelData;Layout.fillWidth:true;Layout.preferredWidth:1;Layout.preferredHeight:37;text:modelData+Theme.t(" мин");enabled:!dialog.vm.sleepBusy;onClicked:dialog.setTimer("minutes",modelData)}}
        }
        RowLayout {Layout.fillWidth:true;Layout.topMargin:20;Layout.bottomMargin:20;spacing:12
            ColumnLayout {Layout.fillWidth:true;spacing:8
                T {Layout.preferredHeight:14;text:Theme.t("Своё время, минут");font.pixelSize:12;color:Theme.muted}
                // All visuals are custom. Avoid instantiating the style's deferred
                // indicators alongside ours when this dialog is loaded on demand.
                Templates.SpinBox {
                    id:minutes
                    objectName:"sleepMinutes"
                    Layout.fillWidth:true;Layout.preferredHeight:38
                    from:1;to:1440;value:30;editable:true;wheelEnabled:true
                    enabled:!dialog.vm.sleepBusy
                    leftPadding:11;rightPadding:39;topPadding:0;bottomPadding:0
                    textFromValue:function(value,locale){return String(value)}
                    validator:IntValidator {locale:minutes.locale.name;bottom:minutes.from;top:minutes.to}
                    contentItem:TextInput {
                        id:minutesInput
                        text:minutes.displayText
                        font.family:Theme.fontFamily;font.pixelSize:12
                        color:Theme.text;selectionColor:Theme.accent;selectedTextColor:Theme.background
                        selectByMouse:true;verticalAlignment:Text.AlignVCenter
                        readOnly:!minutes.editable
                        inputMethodHints:Qt.ImhDigitsOnly
                        validator:minutes.validator
                        onAccepted:if(acceptableInput)dialog.setTimer("minutes",minutes.valueFromText(text,minutes.locale))
                        Accessible.name:Theme.t("Время таймера в минутах")
                    }
                    up.indicator:Rectangle {
                        x:minutes.width-width-4;y:2;width:30;height:16;radius:4
                        color:minutes.up.pressed ? Theme.muted : Qt.alpha(Theme.text,.12)
                        opacity:minutes.value<minutes.to ? 1 : .35
                        IconLabel {anchors.centerIn:parent;width:11;height:11;icon.source:"qrc:/icons/chevron-right.svg";icon.width:11;icon.height:11;icon.color:Theme.text;rotation:-90}
                    }
                    down.indicator:Rectangle {
                        x:minutes.width-width-4;y:20;width:30;height:16;radius:4
                        color:minutes.down.pressed ? Theme.muted : Qt.alpha(Theme.text,.12)
                        opacity:minutes.value>minutes.from ? 1 : .35
                        IconLabel {anchors.centerIn:parent;width:11;height:11;icon.source:"qrc:/icons/chevron-right.svg";icon.width:11;icon.height:11;icon.color:Theme.text;rotation:90}
                    }
                    background:Rectangle {radius:10;color:Theme.background;border.width:1;border.color:minutes.activeFocus || minutesInput.activeFocus ? Theme.accent : Theme.line}
                }
            }
            UiButton {Layout.alignment:Qt.AlignBottom;Layout.preferredHeight:40;text:dialog.vm.sleepBusy ? Theme.t("Сохраняем…") : Theme.t("Включить");primary:true;enabled:!dialog.vm.sleepBusy && minutesInput.acceptableInput;onClicked:dialog.setTimer("minutes",minutes.valueFromText(minutesInput.text,minutes.locale))}
        }
        UiButton {Layout.fillWidth:true;Layout.preferredHeight:37;text:Theme.t("После текущего трека");enabled:!dialog.vm.sleepBusy && !!dialog.app.current.id;onClicked:dialog.setTimer("track")}
        T {Layout.fillWidth:true;Layout.topMargin:10;Layout.bottomMargin:18;Layout.preferredHeight:font.pixelSize*1.7*lineCount;text:Theme.t("Если пропустишь трек, таймер дождётся естественного окончания следующего. После перезапуска приложения таймер выключен.");font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.7}
        UiButton {Layout.fillWidth:true;Layout.preferredHeight:37;text:Theme.t("Выключить таймер");palette.buttonText:Theme.accent;visible:dialog.timerState.mode!=="off";enabled:!dialog.vm.sleepBusy;onClicked:dialog.setTimer("off")}
        }
    }
}
