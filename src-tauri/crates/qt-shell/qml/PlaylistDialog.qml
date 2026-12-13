import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Shapes
UiDialog {
    id: dialog
    objectName:"playlistDialog"
    initialFocusItem:closeButton
    required property var app
    property var vm: backend.state
    property string mode: "create"
    property string source: ""
    property var collection: ({})
    property string generation: ""
    property string sourceGeneration: ""
    property string trackId: ""
    property int exportCount:0
    property int localCount:0
    property bool partial:false
    property bool submitted:false
    property string validationError:""
    property string playlistTitle:""
    property real descriptionHeight:71
    function show(operation, from) {
        submitted=false;validationError="";descriptionHeight=71;playlistTitle=app.heading
        mode=operation; source=from || ""
        exportCount=vm.queueExportCount || 0;localCount=vm.queueLocalCount || 0;partial=!!vm.queuePartial
        collection=vm.collection || ({})
        generation=vm.pageGeneration || "0"
        sourceGeneration=from==="choice" ? String(vm.choicesContext || "0") : vm.queueGeneration || "0"
        trackId=app.current.id || ""
        name.text=operation==="edit" ? app.heading : from==="queue" ? vm.queueTitle || Theme.t("Твоя очередь") : ""
        description.text=operation==="edit" ? collection.description || "" : ""
        privacy.value=operation==="edit" ? collection.privacy || "PRIVATE" : "PRIVATE"
        scroll.contentY=0
        open()
    }
    function save() {
        if(vm.playlistBusy)return
        submitted=true
        validationError=""
        if(mode!=="delete" && /[<>\u0000-\u001f\u007f-\u009f]/.test(name.text.trim())){
            validationError=Theme.t("Название не должно содержать <, > и управляющие символы.")
            return
        }
        if(mode==="create") backend.command("playlist-create",{title:name.text.trim(),description:description.text,privacy:privacy.value,source:source,generation:sourceGeneration,trackId:trackId})
        else backend.command("playlist-change",{generation:generation,change:mode==="delete" ? {action:"delete",playlistId:collection.playlistId} : {action:"update",playlistId:collection.playlistId,title:name.text.trim(),description:description.text,privacy:privacy.value}})
    }
    onClosed:if(source==="choice")backend.command("playlist-close",{generation:sourceGeneration})
    closePolicy: vm.playlistBusy ? Popup.NoAutoClose : Popup.CloseOnEscape
    contentItem:DialogScroll {
        id:scroll
        implicitHeight:Math.min(form.implicitHeight+contentPadding*2,dialog.maximumContentHeight)
        contentHeight:form.implicitHeight+contentPadding*2
        ColumnLayout {id:form;width:scroll.availableContentWidth;spacing:0
            RowLayout {Layout.fillWidth:true;Layout.bottomMargin:20;spacing:12
                ColumnLayout {Layout.fillWidth:true;spacing:10
                    T {text:"YOUTUBE MUSIC";font.pixelSize:9;font.weight:Theme.cssWeight(600);font.letterSpacing:2.1;color:Theme.eyebrowColor}
                    T {text:dialog.mode==="edit" ? Theme.t("Изменить плейлист") : dialog.mode==="delete" ? Theme.t("Удалить плейлист?") : dialog.source==="queue" ? Theme.t("Сохранить очередь") : Theme.t("Новый плейлист");font.pixelSize:23;font.weight:Font.Bold;Layout.fillWidth:true;wrapMode:Text.WordWrap;elide:Text.ElideNone}
                }
                IconButton {id:closeButton;objectName:"playlistClose";Layout.alignment:Qt.AlignTop;glyph:"close";text:Theme.t("Закрыть");enabled:!dialog.vm.playlistBusy;onClicked:dialog.close()}
            }
            T {Layout.fillWidth:true;Layout.preferredHeight:font.pixelSize*cssLineHeight*lineCount;text:dialog.validationError || (dialog.submitted ? Theme.t(dialog.vm.playlistError) || "" : "");color:"#ffaaaa";font.pixelSize:13;visible:text.length>0;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.6}
            T {Layout.fillWidth:true;Layout.preferredHeight:font.pixelSize*cssLineHeight*lineCount;cssLineHeight:19/16;text:"«"+dialog.playlistTitle+Theme.t("» будет удалён из YouTube Music на всех устройствах. Вернуть плейлист через neisora не получится.");font.pixelSize:16;wrapMode:Text.WordWrap;elide:Text.ElideNone;visible:dialog.mode==="delete"}
            T {Layout.fillWidth:true;Layout.preferredHeight:font.pixelSize*cssLineHeight*lineCount;text:Theme.t("В новый плейлист YouTube Music: ")+dialog.exportCount+Theme.t(" треков из загруженной очереди, в текущем порядке.")+(dialog.localCount ? Theme.t(" Локальные файлы (")+dialog.localCount+Theme.t(") останутся на компьютере.") : "")+(dialog.partial ? Theme.t(" Продолжение очереди пока не загружено и не войдёт в плейлист.") : "");font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.6;visible:dialog.mode!=="delete" && dialog.source==="queue"}
            T {Layout.fillWidth:true;Layout.preferredHeight:font.pixelSize*cssLineHeight*lineCount;visible:dialog.source==="queue" && (dialog.exportCount===0 || dialog.exportCount>2000);text:dialog.exportCount===0 ? Theme.t("В очереди нет треков YouTube Music для сохранения.") : Theme.t("За один раз можно сохранить до 2000 треков. Сократи очередь перед сохранением.");color:"#ffaaaa";font.pixelSize:13;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.6}
            ColumnLayout {Layout.fillWidth:true;visible:dialog.mode!=="delete";spacing:18
                ColumnLayout {Layout.fillWidth:true;spacing:10
                    T {text:Theme.t("Название");font.pixelSize:13;color:Theme.muted;Layout.preferredHeight:15}
                    UiTextField {id:name;Layout.preferredHeight:41;Layout.fillWidth:true;leftPadding:13;rightPadding:13;font.pixelSize:13;Accessible.name:Theme.t("Название плейлиста");placeholderText:Theme.t("Музыка для…");maximumLength:150;onTextEdited:dialog.validationError="";onAccepted:if(submit.enabled)dialog.save()
                        background:Rectangle {radius:10;color:Theme.background;border.width:1;border.color:Theme.line}
                    }
                }
                ColumnLayout {Layout.fillWidth:true;spacing:10
                    T {text:Theme.t("Описание");font.pixelSize:13;color:Theme.muted;Layout.preferredHeight:15}
                    Item {Layout.fillWidth:true;Layout.preferredHeight:dialog.descriptionHeight
                        UiScrollView {anchors.fill:parent;contentWidth:availableWidth
                            TextArea {id:description;onTextChanged:if(length>5000)remove(5000,length);Accessible.name:Theme.t("Описание плейлиста");placeholderText:Theme.t("Необязательно");padding:13;color:Theme.text;placeholderTextColor:Theme.muted;textFormat:TextEdit.PlainText;wrapMode:TextEdit.Wrap;selectByMouse:true;font.family:Theme.fontFamily;font.pixelSize:13
                                background:Rectangle {radius:10;color:Theme.background;border.width:1;border.color:description.activeFocus ? Theme.accent : Theme.line}
                            }
                        }
                        Shape {anchors.right:parent.right;anchors.bottom:parent.bottom;width:12;height:12;opacity:.5
                            ShapePath {strokeColor:Theme.muted;strokeWidth:1;fillColor:"transparent"
                                PathMove {x:4;y:10} PathLine {x:10;y:4}
                                PathMove {x:7;y:10} PathLine {x:10;y:7}
                            }
                        }
                        MouseArea {anchors.right:parent.right;anchors.bottom:parent.bottom;width:14;height:14;cursorShape:Qt.SizeFDiagCursor
                            property real originY:0
                            property real originHeight:71
                            onPressed:mouse=>{originY=mapToGlobal(mouse.x,mouse.y).y;originHeight=dialog.descriptionHeight}
                            onPositionChanged:mouse=>{if(pressed)dialog.descriptionHeight=Math.max(41,Math.min(1440,originHeight+mapToGlobal(mouse.x,mouse.y).y-originY))}
                        }
                    }
                }
                PrivacySelector {id:privacy;Layout.fillWidth:true;Layout.leftMargin:2;Layout.rightMargin:2;enabled:!dialog.vm.playlistBusy}
            }
            RowLayout {Layout.fillWidth:true;Layout.topMargin:dialog.mode==="delete" ? 10 : 28;Layout.bottomMargin:0;spacing:10
                Item {Layout.fillWidth:true}
                UiButton {text:Theme.t("Отмена");Layout.preferredHeight:submit.implicitHeight;enabled:!dialog.vm.playlistBusy;onClicked:dialog.close()}
                UiBusyButton {id:submit;objectName:"playlistSubmit";busy:!!dialog.vm.playlistBusy;text:dialog.mode==="delete" ? Theme.t("Удалить") : dialog.mode==="edit" ? Theme.t("Сохранить") : Theme.t("Создать");primary:true;destructive:dialog.mode==="delete";enabled:!busy && (dialog.mode==="delete" || name.text.trim().length>0 && description.text.length<=5000 && (dialog.source!=="queue" || dialog.exportCount>0 && dialog.exportCount<=2000));onClicked:dialog.save()}
            }
        }
    }
}
