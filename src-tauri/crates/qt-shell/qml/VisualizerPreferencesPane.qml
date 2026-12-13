import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
ColumnLayout {
    id:pane
    property bool compact:false
    readonly property var preferences:backend.state.appearance ? backend.state.appearance.preferences.visualizer : ({mode:"ribbon",intensity:.55,speed:1})
    Layout.fillWidth:true;Layout.topMargin:10;spacing:0
    function save(mode) {
        backend.command("visualizer-preferences", {mode:mode, intensity:intensityControl.value,
                        sensitivity:sensitivityControl.value, speed:speedControl.value})
    }
    Rectangle {Layout.fillWidth:true;height:1;color:Theme.line}
    Item {Layout.preferredHeight:25}
    T {text:Theme.t("Фон большого плеера");font.pixelSize:15;font.weight:Theme.cssWeight(550)}
    T {Layout.fillWidth:true;Layout.topMargin:10;text:Theme.t("Реагирует на уровень звука. Цвет берётся из выбранной темы.");font.pixelSize:11;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.7}
    Flow {Layout.fillWidth:true;Layout.topMargin:17;spacing:7
        Repeater {model:[{mode:"off",name:Theme.t("Выключен")},{mode:"ribbon",name:Theme.t("Лента")},{mode:"rings",name:Theme.t("Кольца")},{mode:"waves",name:Theme.t("Волны")},{mode:"orbit",name:Theme.t("Орбиты")},{mode:"dunes",name:Theme.t("Дюны")}]
            Button {
                id:option
                required property var modelData
                property bool chosen:pane.preferences.mode===modelData.mode
                text:modelData.name;padding:10;leftPadding:18;rightPadding:18
                contentItem:T {text:option.text;font.pixelSize:12;color:option.chosen ? Theme.accent : Theme.muted}
                background:Rectangle {radius:9;color:option.chosen ? Qt.alpha(Theme.accent,.08) : "transparent";border.width:1;border.color:option.chosen || option.activeFocus ? Theme.accent : Theme.line}
                onClicked:pane.save(modelData.mode)
            }
        }
    }
    GridLayout {uniformCellWidths:true;Layout.fillWidth:true;Layout.topMargin:24;columns:pane.compact || width<560 ? 1 : 3;columnSpacing:32;rowSpacing:22
        ColumnLayout {Layout.fillWidth:true;spacing:10
            RowLayout {Layout.fillWidth:true
                T {text:Theme.t("Интенсивность");font.pixelSize:11;color:Theme.muted;Layout.fillWidth:true}
                T {text:Math.round(intensityControl.value*100)+"%";font.pixelSize:11}
            }
            MusicSlider {id:intensityControl;Layout.fillWidth:true;from:0;to:1;stepSize:.05;modelValue:pane.preferences.intensity;onCommitted:value=>pane.save(pane.preferences.mode)}
        }
        ColumnLayout {Layout.fillWidth:true;spacing:10
            RowLayout {Layout.fillWidth:true
                T {text:Theme.t("Чувствительность");font.pixelSize:11;color:Theme.muted;Layout.fillWidth:true}
                T {text:Math.round(sensitivityControl.value*100)+"%";font.pixelSize:11}
            }
            MusicSlider {
                id:sensitivityControl
                objectName:"sensitivitySlider"
                Accessible.name:Theme.t("Чувствительность")
                Layout.fillWidth:true
                from:0;to:1;stepSize:.05
                modelValue:pane.preferences.sensitivity ?? .45
                onCommitted:pane.save(pane.preferences.mode)
            }
        }
        ColumnLayout {Layout.fillWidth:true;spacing:10
            RowLayout {Layout.fillWidth:true
                T {text:Theme.t("Скорость");font.pixelSize:11;color:Theme.muted;Layout.fillWidth:true}
                T {text:Number(speedControl.value).toFixed(1)+"×";font.pixelSize:11}
            }
            MusicSlider {id:speedControl;Layout.fillWidth:true;from:.5;to:2;stepSize:.1;modelValue:pane.preferences.speed;onCommitted:value=>pane.save(pane.preferences.mode)}
        }
    }
}
