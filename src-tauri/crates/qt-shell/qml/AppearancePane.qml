import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Layouts
import QtQuick.Dialogs as Dialogs

ColumnLayout {
    id: pane
    property var vm: backend.state
    property var preferences:vm.appearance ? vm.appearance.preferences : ({interfaceStyle:"classic",custom:[],followWallpaper:false})
    property bool compact:false
    property bool mobile:compact
    property bool routeActive:true
    readonly property bool modalOpen:colorPicker.visible
    property bool editing:false
    onRouteActiveChanged:if(!routeActive){editing=false;colorPicker.close()}
    onVisibleChanged:if(!visible)colorPicker.close()
    property var draft:({name:Theme.t("Моя тема"),accent:"#d5c6ff",background:"#0c0d10",surface:"#141318",text:"#f4f3f6"})
    spacing:18
    Layout.fillWidth:true
    function createTheme() { const selected=(vm.themes || []).find(theme=>theme.id===preferences.selected) || (vm.themes || [])[0] || vm.theme || {};draft=Object.assign({},selected,{id:"custom-"+Date.now(),name:Theme.t("Моя тема")});themeName.text=draft.name;editing=true }
    function saveTheme(){const theme=Object.assign({},draft,{name:themeName.text.trim() || Theme.t("Моя тема")});backend.command("theme-save",{theme:theme});editing=false}
    function updateColor(key,color) { let value=Object.assign({},draft);value[key]=color;draft=value }

    T {text:Theme.t("Цветовая палитра");Layout.bottomMargin:-1;font.pixelSize:12;color:Theme.muted}
    GridLayout {
        Layout.fillWidth:true;columns:pane.compact ? 2 : 3;columnSpacing:pane.compact ? 12 : 18;rowSpacing:pane.compact ? 16 : 22
        Repeater {model:pane.vm.themes || []
            Column {
                required property var modelData
                Layout.fillWidth:true;Layout.preferredWidth:1;Layout.alignment:Qt.AlignTop;spacing:9
                Button {
                    id:paletteButton;width:parent.width;height:105;padding:2;hoverEnabled:true
                    property var paletteData:parent.modelData || ({})
                    property bool chosen:pane.preferences.selected===modelData.id && !pane.preferences.followWallpaper
                    background:Rectangle {radius:10;color:paletteButton.paletteData.background;border.width:2;border.color:paletteButton.chosen || paletteButton.hovered ? Theme.accent : "transparent"}
                    contentItem:Rectangle {radius:8;color:paletteButton.paletteData.background;clip:true
                        Rectangle {width:parent.width*.22;height:parent.height;topLeftRadius:8;bottomLeftRadius:8;color:paletteButton.paletteData.surface}
                        Rectangle {x:parent.width*.29;y:parent.height*.16;width:parent.width*.63;height:parent.height*.32;radius:4;color:paletteButton.paletteData.accent;opacity:.6}
                        Row {x:parent.width*.29;y:parent.height*.58;width:parent.width*.63;height:parent.height*.28;spacing:5
                            Repeater {model:3;Rectangle {width:(parent.width-10)/3;height:parent.height;radius:3;color:paletteButton.paletteData.accent;opacity:.17}}
                        }
                        Rectangle {anchors.right:parent.right;anchors.bottom:parent.bottom;anchors.margins:7;width:22;height:22;radius:11;color:paletteButton.paletteData.accent;visible:paletteButton.chosen
                            IconLabel {anchors.centerIn:parent;width:15;height:15;icon.source:"qrc:/icons/check.svg";icon.width:15;icon.height:15;icon.color:"#16131d"}
                        }
                    }
                    onClicked:backend.command("theme",{id:modelData.id})
                    Accessible.name:Theme.t("Тема ")+Theme.t(modelData.name)
                }
                Item {width:parent.width;height:paletteName.implicitHeight
                    T {id:paletteName;width:parent.width-20;text:Theme.t(modelData.name);font.pixelSize:11;color:Theme.muted}
                    IconButton {anchors.right:parent.right;y:parent.height+5-height;width:25;height:25;iconSize:12;glyph:"trash";text:Theme.t("Удалить ")+Theme.t(modelData.name);visible:modelData.id.startsWith("custom-");onClicked:backend.command("theme-delete",{id:modelData.id})}
                }
            }
        }
        Button {id:newTheme;objectName:"createThemeButton";Layout.fillWidth:true;Layout.preferredWidth:1;Layout.alignment:Qt.AlignTop;implicitWidth:100;implicitHeight:105;padding:12
            background:DashedBorder {radius:10;strokeColor:newTheme.hovered ? Theme.accent : Theme.line}
            contentItem:Item {
                Column {anchors.centerIn:parent;width:parent.width;spacing:9
                IconLabel {anchors.horizontalCenter:parent.horizontalCenter;width:23;height:23;icon.source:"qrc:/icons/plus.svg";icon.width:23;icon.height:23;icon.color:newTheme.hovered ? Theme.accent : Theme.muted}
                T {width:parent.width;text:Theme.t("Своя тема");horizontalAlignment:Text.AlignHCenter;font.pixelSize:10;color:newTheme.hovered ? Theme.accent : Theme.muted}
                }
            }
            onClicked:pane.createTheme()
        }
    }
    Rectangle {Layout.fillWidth:true;Layout.topMargin:7;height:1;color:Theme.line}
    CheckBox {id:wallpaperCheck;Layout.fillWidth:true;Layout.topMargin:5;text:Theme.t("В цвет обоев");Accessible.name:text
        implicitHeight:Math.max(18,contentItem.implicitHeight);padding:0;rightPadding:33
        checked:!!pane.preferences.followWallpaper;enabled:!!(pane.vm.appearance && pane.vm.appearance.wallpaper) || checked
        contentItem:RowLayout {spacing:pane.compact ? 8 : 12
            IconLabel {width:20;height:20;icon.source:"qrc:/icons/image.svg";icon.width:20;icon.height:20;icon.color:Theme.accent}
            ColumnLayout {Layout.fillWidth:true;spacing:6
                T {text:Theme.t("В цвет обоев");font.pixelSize:12;font.weight:Theme.cssWeight(550)}
                T {Layout.fillWidth:true;text:pane.vm.appearance && pane.vm.appearance.wallpaper ? Theme.t("Палитра меняется вместе с рабочим столом") : Theme.t("Не удалось определить текущие обои");font.pixelSize:10;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone}
            }
        }
        indicator:Rectangle {x:wallpaperCheck.width-width;y:(wallpaperCheck.height-height)/2;width:18;height:18;radius:3;color:wallpaperCheck.checked ? Theme.accent : Theme.background;border.width:1;border.color:wallpaperCheck.checked ? Theme.accent : Theme.muted;opacity:wallpaperCheck.enabled ? 1 : .5
            IconLabel {anchors.centerIn:parent;width:14;height:14;icon.source:"qrc:/icons/check.svg";icon.width:14;icon.height:14;icon.color:Theme.accentText;visible:wallpaperCheck.checked}
            Rectangle {anchors.fill:parent;anchors.margins:-6;radius:5;color:"transparent";border.width:2;border.color:Theme.accent;visible:wallpaperCheck.visualFocus}
        }
        onToggled:backend.command("follow-wallpaper",{enabled:checked})
    }
    VisualizerPreferencesPane {compact:pane.compact}
    ColumnLayout {
        id:editor;objectName:"themeEditor"
        visible:pane.editing;Layout.fillWidth:true;spacing:0;Layout.topMargin:6
        Rectangle {Layout.fillWidth:true;height:1;color:Theme.line}
        Item {Layout.preferredHeight:24}
        T {text:Theme.t("Название");font.pixelSize:10;color:Theme.muted}
        UiTextField {id:themeName;Layout.fillWidth:true;Layout.topMargin:8;implicitHeight:36;maximumLength:40;placeholderText:Theme.t("Моя тема");onAccepted:pane.saveTheme()
            background:Rectangle {radius:8;color:Theme.background;border.width:1;border.color:Theme.line}
        }
        Item {Layout.fillWidth:true;Layout.topMargin:18;implicitHeight:colorFields.implicitHeight
            GridLayout {
                id:colorFields
                columns:pane.mobile ? Math.max(1,Math.min(4,Math.floor((parent.width+15)/85))) : 4
                width:pane.mobile ? columns*70+(columns-1)*15 : parent.width
                columnSpacing:pane.mobile ? 15 : Math.max(15,(width-280)/3);rowSpacing:15
            Repeater {model:[{key:"accent",label:Theme.t("Акцент")},{key:"background",label:Theme.t("Фон")},{key:"surface",label:Theme.t("Панели")},{key:"text",label:Theme.t("Текст")}]
                Column {required property var modelData;Layout.preferredWidth:70;Layout.minimumWidth:70;Layout.maximumWidth:70;Layout.alignment:Qt.AlignLeft | Qt.AlignTop;spacing:8
                    Button {width:70;height:35;padding:3;Accessible.name:modelData.label
                        background:Rectangle {radius:7;color:Theme.background;border.width:1;border.color:Theme.line}
                        contentItem:Rectangle {radius:3;color:pane.draft[modelData.key]}
                        onClicked:{colorPicker.field=modelData.key;colorPicker.selectedColor=pane.draft[modelData.key];colorPicker.open()}
                    }
                    T {text:modelData.label;font.pixelSize:10;color:Theme.muted}
                }
            }
            }
        }
        RowLayout {Layout.fillWidth:true;Layout.topMargin:22;spacing:10
            Item {Layout.fillWidth:true}
            UiButton {text:Theme.t("Отмена");Layout.preferredHeight:38;onClicked:pane.editing=false}
            UiButton {text:Theme.t("Сохранить тему");Layout.preferredHeight:38;primary:true;onClicked:pane.saveTheme()}
        }
    }
    Dialogs.ColorDialog {id:colorPicker;options:Dialogs.ColorDialog.DontUseNativeDialog;property string field:"accent";title:Theme.t("Цвет темы");onAccepted:pane.updateColor(field,Qt.rgba(selectedColor.r,selectedColor.g,selectedColor.b,1).toString())}
    component ThemePreview:Rectangle {
        id:preview
        property var paletteData:({})
        property bool glass:false
        radius:9;color:paletteData.background || Theme.background;clip:true;border.width:1;border.color:Theme.line
        Item {anchors.fill:parent;anchors.margins:1
            RadialGlow {anchors.fill:parent;visible:preview.glass;radius:8;cx:.2;cy:0;strength:.65;stop:.8;tint:preview.paletteData.accent || Theme.accent}
            Rectangle {
                x:preview.glass ? 5 : 0;y:preview.glass ? 5 : 0;width:parent.width*(preview.glass ? .2 : .22);height:parent.height-(preview.glass ? 31 : 17)
                topLeftRadius:preview.glass ? 5 : 8;topRightRadius:preview.glass ? 5 : 0;bottomLeftRadius:preview.glass ? 5 : 0;bottomRightRadius:preview.glass ? 5 : 0;color:preview.glass ? Qt.alpha(Theme.surface,.6) : Theme.surface
                border.width:preview.glass ? 1 : 0;border.color:Qt.alpha(Theme.accent,.35)
                Rectangle {visible:!preview.glass;anchors.right:parent.right;width:1;height:parent.height;color:Theme.line}
            }
            Rectangle {
                id:miniContent
                x:parent.width*(preview.glass ? .28 : .22);y:preview.glass ? 5 : 0
                width:parent.width-x-(preview.glass ? 5 : 0);height:parent.height-(preview.glass ? 31 : 17)
                topLeftRadius:preview.glass ? 5 : 0;topRightRadius:preview.glass ? 5 : 8;bottomLeftRadius:preview.glass ? 5 : 0;bottomRightRadius:preview.glass ? 5 : 0;color:preview.glass ? Qt.alpha(Theme.surface,.65) : Theme.surface
                border.width:preview.glass ? 1 : 0;border.color:Theme.line
                Column {x:10+miniContent.border.width;y:10+miniContent.border.width;width:parent.width-20-miniContent.border.width*2;spacing:7
                    Rectangle {width:parent.width;height:28;radius:4;color:Theme.mix(Theme.accent,Theme.surface,.28)}
                    Row {width:parent.width;spacing:parent.width*.06
                        Repeater {model:3;Rectangle {width:parent.width*.27;height:17;radius:3;color:Theme.mix(Theme.accent,Theme.surface,.12)}}
                    }
                }
            }
            Rectangle {x:preview.glass ? 5 : 0;y:parent.height-(preview.glass ? 21 : 17);width:parent.width-(preview.glass ? 10 : 0);height:preview.glass ? 16 : 17;topLeftRadius:preview.glass ? 5 : 0;topRightRadius:preview.glass ? 5 : 0;bottomLeftRadius:preview.glass ? 5 : 8;bottomRightRadius:preview.glass ? 5 : 8;color:preview.glass ? Qt.alpha(Theme.surface,.65) : Theme.surface;border.width:preview.glass ? 1 : 0;border.color:Qt.alpha(Theme.accent,.35)
                Rectangle {visible:!preview.glass;width:parent.width;height:1;color:Theme.line}
            }
        }
    }
}
